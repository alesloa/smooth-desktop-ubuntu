//! Notifications that other apps show.
//!
//! GNOME gathers them in its message tray, whoever sent them and by whichever way. The extension tells what is in
//! there, each time that something changes. GNOME keeps them, so nothing is lost when Smooth ends.
use crate::{bridge, util, Post};
use serde_json::{json, Value};
use smooth_core::toast::Face;
use std::collections::HashSet;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, MutexGuard, Once};

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub id: u32,
    pub app: String,
    /// The id of the app; empty when it is none that GNOME knows.
    pub aumid: String,
    pub title: String,
    pub body: String,
    /// Seconds since 1970, UTC.
    pub at: i64,
    pub face: Option<Face>,
    /// GNOME shows no banner for it, because it was told not to disturb or not to show those of this app.
    pub quiet: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The extension is not there, so nobody lets us read them.
    Denied,
    /// Everything there is, and which of it is new.
    All(Vec<Note>, Vec<u32>),
}
#[derive(Clone, Copy, Debug)]
pub enum Cmd {
    Look,
    Remove(u32),
    Clear,
    /// What a click on it is for: the sender does what it had in mind, or its window comes to the front. It is gone
    /// afterwards, unless the sender wants it to stay.
    Open(u32),
}

/// Words with the few tags and signs that a notification may have in them.
fn plain(markup: &str) -> String {
    let mut out = String::with_capacity(markup.len());
    let mut rest = markup;
    while let Some(i) = rest.find(['<', '&']) {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let (sign, n) = if rest.starts_with('<') { tag(rest).map(|n| (None, n)) } else { entity(rest).map(|(c, n)| (Some(c), n)) }.unwrap_or((rest.chars().next(), 1));
        out.extend(sign);
        rest = &rest[n..];
    }
    out + rest
}
/// How long the tag at the beginning is, if it is one that notifications may have.
fn tag(s: &str) -> Option<usize> {
    // No tag has another one in it. Looking further each time would take minutes for a text full of `<`.
    let end = 1 + s[1..].find(['<', '>'])?;
    let name = s[1..end].trim_start_matches('/').split([' ', '/']).next()?;
    (s[end..].starts_with('>') && ["b", "i", "u", "a", "img"].contains(&name)).then_some(end + 1)
}
fn entity(s: &str) -> Option<(char, usize)> {
    let end = s.bytes().take(12).position(|b| b == b';')?;
    let c = match &s[1..end] {
        "quot" => '"',
        "apos" => '\'',
        "lt" => '<',
        "gt" => '>',
        "amp" => '&',
        n => {
            let n = n.strip_prefix('#')?;
            char::from_u32(n.strip_prefix(['x', 'X']).map_or_else(|| n.parse().ok(), |h| u32::from_str_radix(h, 16).ok())?)?
        }
    };
    Some((c, end + 1))
}
fn note(v: &Value) -> Option<Note> {
    let all = |k: &str| v[k].as_str().unwrap_or_default();
    let text = |k: &str| util::beginning(all(k).trim()).to_string();
    Some(Note {
        id: v["id"].as_u64()? as u32,
        app: text("name"),
        aumid: text("app"),
        title: text("title"),
        body: if v["markup"] == true { util::beginning(plain(all("body")).trim()).into() } else { text("body") },
        at: v["at"].as_i64()?,
        // Nobody says that a picture is to be round.
        face: v["face"].as_str().map(|p| Face { path: p.into(), round: false }),
        quiet: v["quiet"] == true,
    })
}

/// A list that was on its way when the user removed or cleared something still has it, and it would reappear
/// for a moment. We remember the ids the user got rid of and leave them out until GNOME drops them.
/// `present` are the ids it lists now; `cleared` means the user just cleared everything.
fn still_gone(gone: &mut HashSet<u32>, present: &[u32], cleared: bool) {
    if cleared {
        gone.extend(present.iter().copied());
    }
    gone.retain(|id| present.contains(id));
}

struct Listener {
    /// Which `start` it belongs to.
    turn: u32,
    post: Post<Event>,
    last: Vec<Note>,
    /// All ids of the last list, words or not.
    present: Vec<u32>,
    gone: HashSet<u32>,
    /// The next list is worth telling even when nothing in it has changed.
    forced: bool,
}
impl Listener {
    fn hear(&mut self, list: &Value) {
        let mut now: Vec<Note> = list["all"].as_array().into_iter().flatten().filter_map(note).collect();
        self.present = now.iter().map(|n| n.id).collect();
        still_gone(&mut self.gone, &self.present, false);
        now.retain(|n| (!n.title.is_empty() || !n.body.is_empty()) && !self.gone.contains(&n.id));
        now.sort_by_key(|n| std::cmp::Reverse((n.at, n.id)));
        let mut new: Vec<u32> = list["fresh"].as_array().into_iter().flatten().filter_map(|i| Some(i.as_u64()? as u32)).collect();
        new.retain(|i| now.iter().any(|n| n.id == *i));
        if now != self.last || !new.is_empty() || std::mem::take(&mut self.forced) {
            self.last = now.clone();
            (self.post)(Event::All(now, new));
        }
    }
    fn obey(&mut self, c: Cmd) {
        match c {
            Cmd::Look => bridge::tell("notify.look", Value::Null),
            Cmd::Remove(id) => {
                self.gone.insert(id);
                bridge::tell("notify.remove", json!([id]));
            }
            Cmd::Clear => {
                still_gone(&mut self.gone, &self.present, true);
                bridge::tell("notify.remove", json!(self.present));
            }
            Cmd::Open(id) => {
                self.forced = true;
                bridge::tell("notify.open", json!(id));
            }
        }
    }
}
fn listener() -> MutexGuard<'static, Option<Listener>> {
    static ONE: Mutex<Option<Listener>> = Mutex::new(None);
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

/// GNOME's own banners stay away from now on, until the sender is dropped.
pub fn start(post: Post<Event>) -> Sender<Cmd> {
    static HEAR: Once = Once::new();
    HEAR.call_once(|| {
        bridge::on("notify.list", |_, v| {
            if let Some(l) = listener().as_mut() {
                l.hear(v);
            }
        });
    });
    let (tx, rx) = channel();
    if !bridge::connected() {
        post(Event::Denied);
        return tx;
    }
    // One after the other: an end that comes late must not end what has begun since.
    let mut one = listener();
    let turn = one.as_ref().map_or(1, |l| l.turn + 1);
    *one = Some(Listener { turn, post, last: vec![], present: vec![], gone: HashSet::new(), forced: false });
    bridge::tell("notify.start", json!(bridge::socket().parent()));
    drop(one);
    crate::util::thread("notifications", move || {
        for c in rx {
            if let Some(l) = listener().as_mut().filter(|l| l.turn == turn) {
                l.obey(c);
            }
        }
        let mut one = listener();
        if one.as_ref().is_some_and(|l| l.turn == turn) {
            *one = None;
            bridge::tell("notify.stop", Value::Null);
        }
    });
    tx
}
/// Whether GNOME shows its banners all the same, for whoever does not want them in the pill.
pub fn banners(on: bool) {
    bridge::tell("notify.banners", json!(on));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn cleared_notifications_stay_gone_until_gnome_drops_them() {
        let mut gone = HashSet::new();
        // The user clears while 1, 2 and 3 are listed: all are remembered.
        still_gone(&mut gone, &[1, 2, 3], true);
        assert_eq!(gone, HashSet::from([1, 2, 3]));
        // A list from before that still has them: left out, so the reopened panel is empty.
        still_gone(&mut gone, &[3, 2, 1], false);
        assert_eq!(gone, HashSet::from([1, 2, 3]));
        // GNOME drops 2: forgotten, the other two stay out.
        still_gone(&mut gone, &[1, 3], false);
        assert_eq!(gone, HashSet::from([1, 3]));
        // A genuinely new notification is not held back.
        still_gone(&mut gone, &[1, 3, 4], false);
        assert!(!gone.contains(&4));
        // Once they all leave, nothing is remembered.
        still_gone(&mut gone, &[], false);
        assert!(gone.is_empty());
    }

    #[test]
    fn one_removed_notification_does_not_come_back() {
        // The user dismissed 7 while 7 and 8 were listed.
        let mut gone = HashSet::from([7]);
        still_gone(&mut gone, &[7, 8], false);
        assert!(gone.contains(&7), "held back while GNOME still lists it");
        still_gone(&mut gone, &[8], false);
        assert!(gone.is_empty(), "forgotten once GNOME drops it");
    }

    #[test]
    fn reads_the_words() {
        assert_eq!(plain("<b>Ola</b> &amp; <i>Jan</i> &lt;3 &#380;&#x142;"), "Ola & Jan <3 żł");
        assert_eq!(plain(r#"see <a href="https://example.org/?a=1&amp;b">this</a><img src="x" alt="y"/>"#), "see this");
        // Whatever it is instead stays as it is.
        for x in ["a < b", "1 & 2", "<c>", "&nbsp;", "<", "&", "x &#; <b", "ą<ą>&ą;"] {
            assert_eq!(plain(x), x);
        }
        // However much of it there is, one look is enough.
        let start = std::time::Instant::now();
        for x in ["<", "<b ", "&", "&a"] {
            let x = x.repeat(1 << 18);
            assert_eq!(plain(&x), x);
        }
        assert!(start.elapsed().as_secs() < 5);
    }
    #[test]
    fn a_book_is_cut_where_nobody_reads_on() {
        let n = note(&json!({ "id": 1, "at": 1, "name": "x", "title": "ż".repeat(9000), "body": "<b>ł</b>".repeat(9000), "markup": true })).unwrap();
        assert_eq!((n.title.chars().count(), n.body.chars().count()), (5000, 5000));
        assert!(n.body.chars().all(|c| c == 'ł'));
    }

    #[test]
    fn tells_what_is_new_and_nothing_twice() {
        let heard: Arc<Mutex<Vec<Event>>> = Default::default();
        let to = heard.clone();
        let mut l = Listener { turn: 1, post: Arc::new(move |e| to.lock().unwrap().push(e)), last: vec![], present: vec![], gone: HashSet::new(), forced: false };
        let one = |id: u32, at: i64, title: &str| json!({ "id": id, "name": "Mail", "app": "mail.desktop", "title": title, "body": "a &amp; b", "markup": true, "at": at, "face": null });
        let ids = |e: &Event| match e {
            Event::All(v, new) => (v.iter().map(|n| n.id).collect::<Vec<_>>(), new.clone()),
            Event::Denied => (vec![], vec![]),
        };
        let mut hear = |v: Value| {
            l.hear(&v);
            heard.lock().unwrap().drain(..).map(|e| ids(&e)).collect::<Vec<_>>()
        };
        assert!(hear(json!({ "all": [], "fresh": [] })).is_empty());
        // The newest comes first, and what says nothing is left out.
        let two = json!({ "all": [one(1, 10, "x"), one(2, 20, "y"), { "id": 3, "at": 30, "title": " " }], "fresh": [2, 3] });
        assert_eq!(hear(two.clone()), [(vec![2, 1], vec![2])]);
        let same = json!({ "all": two["all"], "fresh": [] });
        assert!(hear(same).is_empty());
    }
}
