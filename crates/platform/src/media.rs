//! What is playing, from whichever app plays it.
//!
//! Every player has a name of its own on the session bus, `org.mpris.MediaPlayer2.…`, where it says what it plays and
//! takes commands.
use crate::audio::Who;
use crate::image::{self, Pixels};
use crate::{util, Post};
use gio::prelude::*;
use glib::Variant;
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct Track {
    pub app: String,
    pub title: String,
    pub artist: String,
    pub cover: Option<Arc<Pixels>>,
    pub playing: bool,
    /// Seconds at the moment `at`.
    pub position: f64,
    pub duration: f64,
    pub at: Instant,
    /// How many seconds of it go by in one second.
    pub rate: f64,
    pub can_next: bool,
    pub can_prev: bool,
    pub can_seek: bool,
    /// How many apps offer something to play.
    pub sources: usize,
}
impl Track {
    pub fn now(&self) -> f64 {
        let p = self.position + if self.playing { self.at.elapsed().as_secs_f64() * self.rate } else { 0.0 };
        if self.duration > 0.0 {
            p.min(self.duration)
        } else {
            p
        }
    }
}
impl PartialEq for Track {
    fn eq(&self, o: &Self) -> bool {
        let same_cover = match (&self.cover, &o.cover) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        same_cover
            && (&self.app, &self.title, &self.artist, self.playing, self.duration, self.rate, self.can_next, self.can_prev, self.can_seek, self.sources)
                == (&o.app, &o.title, &o.artist, o.playing, o.duration, o.rate, o.can_next, o.can_prev, o.can_seek, o.sources)
            && (self.now() - o.now()).abs() < 1.5
    }
}

/// The app that is followed whenever it has something to play, before any other. Empty: the one that was started last.
pub static FIRST: Mutex<String> = Mutex::new(String::new());

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cmd {
    /// Players came or went; look again.
    Sessions,
    /// Something about one of them changed.
    Changed,
    /// Title or cover changed.
    Song,
    Toggle,
    Next,
    Prev,
    Seek(f64),
    /// Follow the app this many places further that has something to play.
    Step(i32),
    /// The same, but nobody asked for it: the one that comes first takes over again when it plays.
    Other,
    /// Another one is `FIRST`.
    First,
    Preview(u64, Button),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Button {
    Previous,
    Play,
    Pause,
    Next,
}

/// Window previews need only the transport state, even for players that are not current.
#[derive(Clone, Debug, PartialEq)]
pub struct Player {
    pub key: u64,
    pub app: String,
    pub playing: bool,
    pub can_play_pause: bool,
    pub can_prev: bool,
    pub can_next: bool,
}

const NAME: &str = "org.mpris.MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const PATH: &str = "/org/mpris/MediaPlayer2";
/// Repeats what the other players say, for the command line.
const ECHO: &str = "org.mpris.MediaPlayer2.playerctld";
/// The largest picture we read, in bytes.
const MOST: u64 = 20_000_000;
/// Players count in millionths of a second.
const TICKS: f64 = 1e6;

type Bus = gio::DBusConnection;
type Dict = HashMap<String, Variant>;

/// Asks one question. A player that hangs must not hold up the others for long.
fn ask(bus: &Bus, who: &str, path: &str, interface: &str, method: &str, args: Variant) -> Option<Variant> {
    bus.call_sync(Some(who), path, interface, method, Some(&args), None, gio::DBusCallFlags::NO_AUTO_START, 1000, gio::Cancellable::NONE).ok()
}
fn ask_bus<T: glib::variant::FromVariant>(bus: &Bus, method: &str, args: Variant) -> Option<T> {
    ask(bus, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", method, args)?.try_child_value(0)?.get()
}

/// What a player says about itself.
#[derive(Clone, Debug)]
struct Says {
    title: String,
    artist: String,
    /// Where the picture is.
    art: String,
    /// What the player calls the song.
    track: String,
    playing: bool,
    /// Seconds at the moment `at`.
    position: f64,
    at: Instant,
    duration: f64,
    rate: f64,
    can_play: bool,
    can_pause: bool,
    can_next: bool,
    can_prev: bool,
    can_seek: bool,
}
impl Says {
    fn new(all: &Dict) -> Says {
        let song: Dict = all.get("Metadata").and_then(|m| m.get()).unwrap_or_default();
        let text = |k: &str| util::beginning(song.get(k).and_then(|v| v.str()).unwrap_or_default().trim()).to_string();
        let is = |k: &str| all.get(k).and_then(|v| v.get()).unwrap_or(false);
        // Who may not be controlled at all does not always say so for each button.
        let control = all.get("CanControl").and_then(|v| v.get()).unwrap_or(true);
        let duration = song.get("mpris:length").map_or(0.0, number) / TICKS;
        Says {
            title: text("xesam:title"),
            // A list as it should be, or a single name as some send it.
            artist: song.get("xesam:artist").and_then(|v| v.get::<Vec<String>>()).map(|a| util::beginning(&a.join(", ")).to_string()).unwrap_or_else(|| text("xesam:artist")),
            art: text("mpris:artUrl"),
            track: text("mpris:trackid"),
            playing: all.get("PlaybackStatus").and_then(|v| v.str()) == Some("Playing"),
            position: (all.get("Position").map_or(0.0, number) / TICKS).max(0.0),
            at: Instant::now(),
            duration: duration.max(0.0),
            // Some say 0 while they are paused, and some always.
            rate: all.get("Rate").map(number).filter(|r| *r > 0.0).unwrap_or(1.0),
            can_play: control && is("CanPlay"),
            can_pause: control && is("CanPause"),
            can_next: control && is("CanGoNext"),
            can_prev: control && is("CanGoPrevious"),
            can_seek: control && is("CanSeek") && duration > 0.0,
        }
    }
    fn read(bus: &Bus, owner: &str) -> Option<Says> {
        let all: Dict = ask(bus, owner, PATH, "org.freedesktop.DBus.Properties", "GetAll", (PLAYER,).to_variant())?.try_child_value(0)?.get()?;
        Some(Says::new(&all))
    }
    fn now(&self) -> f64 {
        self.position + if self.playing { self.at.elapsed().as_secs_f64() * self.rate } else { 0.0 }
    }
}
/// Not every player takes the type that is asked for.
fn number(v: &Variant) -> f64 {
    v.get::<i64>()
        .map(|n| n as f64)
        .or_else(|| v.get::<u64>().map(|n| n as f64))
        .or_else(|| v.get::<f64>())
        .or_else(|| v.get::<i32>().map(f64::from))
        .or_else(|| v.get::<u32>().map(f64::from))
        .filter(|n| n.is_finite())
        .unwrap_or(0.0)
}

struct Session {
    key: u64,
    name: String,
    /// The connection behind the name. A new program under an old name has another one.
    owner: String,
    app: String,
    says: Says,
    /// Counts up whenever one starts to play, so the highest was used last.
    used: u64,
}
impl Session {
    fn new(bus: &Bus, key: u64, name: String, owner: String) -> Option<Session> {
        let says = Says::read(bus, &owner)?;
        let entry = ask(bus, &owner, PATH, "org.freedesktop.DBus.Properties", "Get", (NAME, "DesktopEntry").to_variant());
        let id = entry.and_then(|e| e.try_child_value(0)?.as_variant()?.get::<String>()).unwrap_or_default();
        let pid = ask_bus(bus, "GetConnectionUnixProcessID", (owner.as_str(),).to_variant()).unwrap_or(0);
        // `org.mpris.MediaPlayer2.vlc.instance4711`
        let program = name.strip_prefix(NAME).and_then(|n| n.split('.').nth(1)).unwrap_or_default().to_string();
        let app = Who { id, program, pid, ..Default::default() }.app();
        Some(Session { key, name, owner, app, says, used: 0 })
    }
    /// An app keeps its place on the bus long after it has stopped.
    fn offers(&self) -> bool {
        !self.says.title.is_empty()
    }
    fn state(&self) -> Player {
        let s = &self.says;
        Player { key: self.key, app: self.app.clone(), playing: s.playing, can_play_pause: if s.playing { s.can_pause } else { s.can_play }, can_prev: s.can_prev, can_next: s.can_next }
    }
    fn tell(&self, bus: &Bus, method: &str, args: Option<Variant>) {
        let m = gio::DBusMessage::new_method_call(Some(&self.owner), PATH, Some(PLAYER), method);
        m.set_flags(gio::DBusMessageFlags::NO_REPLY_EXPECTED | gio::DBusMessageFlags::NO_AUTO_START);
        if let Some(a) = args {
            m.set_body(&a);
        }
        let _ = bus.send_message(&m, gio::DBusSendMessageFlags::NONE);
    }
    fn press(&self, bus: &Bus, button: Button) {
        let s = &self.says;
        match button {
            Button::Previous if s.can_prev => self.tell(bus, "Previous", None),
            Button::Next if s.can_next => self.tell(bus, "Next", None),
            Button::Pause if s.playing && s.can_pause => self.tell(bus, "Pause", None),
            Button::Play if !s.playing && s.can_play => self.tell(bus, "Play", None),
            _ => {}
        }
    }
    fn seek(&self, bus: &Bus, to: f64) {
        match glib::variant::ObjectPath::try_from(self.says.track.as_str()) {
            Ok(track) if !track.ends_with("/NoTrack") => self.tell(bus, "SetPosition", Some((track, (to * TICKS) as i64).to_variant())),
            // Without a name for the song it can only be told how far to go from here.
            _ => self.tell(bus, "Seek", Some((((to - self.says.now()) * TICKS) as i64,).to_variant())),
        }
    }
    fn track(&self, cover: Option<Arc<Pixels>>, sources: usize) -> Track {
        let s = &self.says;
        Track {
            app: self.app.clone(),
            title: s.title.clone(),
            artist: s.artist.clone(),
            cover,
            playing: s.playing,
            position: s.position,
            duration: s.duration,
            at: s.at,
            rate: s.rate,
            can_next: s.can_next,
            can_prev: s.can_prev,
            can_seek: s.can_seek,
            sources,
        }
    }
}

/// Which one the user most likely means: one that plays, and of those the one that was started last.
/// Each is given as (plays, when it was started).
fn current(all: &[(bool, u64)]) -> Option<usize> {
    (0..all.len()).max_by_key(|i| all[*i])
}

/// The player that was gone to, by its name on the bus.
struct Picked {
    name: String,
    by_hand: bool,
}
/// Which one to follow: the one that was gone to, the one that comes first, or the one that is most likely meant.
fn follow(all: &[&Session], picked: &mut Option<Picked>, first: &str, cmd: Cmd) -> Option<usize> {
    let first = all.iter().position(|s| !first.is_empty() && s.app == first);
    if cmd == Cmd::First || picked.as_ref().is_some_and(|p| !p.by_hand) && first.is_some_and(|i| all[i].says.playing) {
        *picked = None;
    }
    let mine = picked.as_ref().and_then(|p| all.iter().position(|s| s.name == p.name));
    let at = mine.or(first).or_else(|| current(&all.iter().map(|s| (s.says.playing, s.used)).collect::<Vec<_>>()))?;
    let step = match cmd {
        Cmd::Other => 1,
        Cmd::Step(n) => n,
        _ => 0,
    };
    let to = (at as i64 + step as i64).rem_euclid(all.len() as i64) as usize;
    if to != at {
        *picked = Some(Picked { name: all[to].name.clone(), by_hand: cmd != Cmd::Other });
    }
    Some(to)
}

/// Brings the list up to date with who is on the bus. Those that stayed keep their keys, so a stale preview click
/// never controls a replacement.
fn sync(bus: &Bus, sessions: &mut Vec<Session>, sequence: &mut u64) {
    let mut names: Vec<String> = ask_bus(bus, "ListNames", ().to_variant()).unwrap_or_default();
    names.retain(|n| n.strip_prefix(NAME).is_some_and(|n| n.starts_with('.')) && n != ECHO);
    names.sort();
    let mut old = std::mem::take(sessions);
    for name in names {
        let Some(owner) = ask_bus::<String>(bus, "GetNameOwner", (name.as_str(),).to_variant()) else { continue };
        // Some take two names.
        if sessions.iter().any(|s| s.owner == owner) {
            continue;
        }
        if let Some(i) = old.iter().position(|s| s.name == name && s.owner == owner) {
            sessions.push(old.swap_remove(i));
            continue;
        }
        *sequence += 1;
        sessions.extend(Session::new(bus, *sequence, name, owner));
    }
}

/// Runs a thread that hears when players come, go, and change. It puts who has changed into `news`.
fn hear(tx: Sender<Cmd>, news: Arc<Mutex<HashSet<String>>>) {
    crate::util::thread("players", move || {
        let context = glib::MainContext::new();
        let _ = context.with_thread_default(|| {
            let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) else { return };
            let none = gio::DBusSignalFlags::NONE;
            let send = tx.clone();
            let came = bus.subscribe_to_signal(
                Some("org.freedesktop.DBus"),
                Some("org.freedesktop.DBus"),
                Some("NameOwnerChanged"),
                Some("/org/freedesktop/DBus"),
                Some(NAME),
                gio::DBusSignalFlags::MATCH_ARG0_NAMESPACE,
                move |_| {
                    let _ = send.send(Cmd::Sessions);
                },
            );
            let (send, who) = (tx.clone(), news.clone());
            let tell = move |sender: &str, c: Cmd| {
                if let Ok(mut n) = who.lock() {
                    n.insert(sender.to_string());
                }
                let _ = send.send(c);
            };
            let changed = tell.clone();
            let changed = bus.subscribe_to_signal(None, Some("org.freedesktop.DBus.Properties"), Some("PropertiesChanged"), Some(PATH), Some(PLAYER), none, move |s| {
                if let Some(c) = matters(s.parameters) {
                    changed(s.sender_name, c);
                }
            });
            let moved = bus.subscribe_to_signal(None, Some(PLAYER), Some("Seeked"), Some(PATH), None, none, move |s| tell(s.sender_name, Cmd::Changed));
            // Whoever came before we listened.
            let _ = tx.send(Cmd::Sessions);
            glib::MainLoop::new(Some(&context), false).run();
            drop((came, changed, moved));
        });
    });
}
/// What a change of properties means for us. Many players also report how loud they are and the like.
fn matters(changed: &Variant) -> Option<Cmd> {
    let (_, new, gone) = changed.get::<(String, Dict, Vec<String>)>()?;
    let has = |k: &str| new.contains_key(k) || gone.iter().any(|g| g == k);
    if has("Metadata") {
        return Some(Cmd::Song);
    }
    ["PlaybackStatus", "Rate", "CanPlay", "CanPause", "CanGoNext", "CanGoPrevious", "CanSeek", "CanControl"].into_iter().any(has).then_some(Cmd::Changed)
}

fn cover(url: &str) -> Option<Pixels> {
    let bytes = if let Some(d) = url.strip_prefix("data:") {
        let (kind, body) = d.split_once(',')?;
        let body = glib::uri_unescape_string(body, None::<&str>)?;
        if kind.ends_with(";base64") {
            glib::base64_decode(&body)
        } else {
            body.as_bytes().to_vec()
        }
    } else if far(url) {
        let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(10))).user_agent(concat!("Smooth/", env!("CARGO_PKG_VERSION"))).build().into();
        agent.get(url).call().ok()?.into_body().into_with_config().limit(MOST).read_to_vec().ok()?
    } else {
        let path = if url.starts_with('/') { url.into() } else { gio::File::for_uri(url).path()? };
        let mut bytes = vec![];
        image::open(&path).ok()?.take(MOST).read_to_end(&mut bytes).ok()?;
        bytes
    };
    image::decode(&bytes, 400).ok()
}
/// Whether a picture has to come over the network.
fn far(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

/// The picture of the current song. One from the network comes later; its thread then sends `Cmd::Song`.
struct Cover {
    url: String,
    picture: Option<Arc<Pixels>>,
    come: Arc<Mutex<Option<(String, Pixels)>>>,
}
impl Cover {
    /// `again`: read it even if it is where the last one was, for players that write every cover into the same file.
    fn look(&mut self, url: &str, again: bool, tx: &Sender<Cmd>) {
        if let Some((from, p)) = self.come.lock().ok().and_then(|mut c| c.take()) {
            if from == self.url {
                self.picture = Some(Arc::new(p));
            }
        }
        let new = self.url != url;
        if !new && (!again || far(url)) {
            return;
        }
        self.url = url.to_string();
        if !far(url) {
            let p = if url.is_empty() { None } else { cover(url) };
            // Keep the same picture object when nothing changed, so nothing is redrawn.
            if self.picture.as_deref() != p.as_ref() {
                self.picture = p.map(Arc::new);
            }
            return;
        }
        self.picture = None;
        let (url, come, tx) = (self.url.clone(), self.come.clone(), tx.clone());
        crate::util::thread("cover", move || {
            if let Some(p) = cover(&url) {
                if let Ok(mut c) = come.lock() {
                    *c = Some((url, p));
                }
                let _ = tx.send(Cmd::Song);
            }
        });
    }
}

pub fn start(post: Post<Option<Track>>, post_players: Post<Vec<Player>>) -> Sender<Cmd> {
    let (tx, rx) = channel();
    let own = tx.clone();
    crate::util::thread("media", move || {
        let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) else { return };
        let news: Arc<Mutex<HashSet<String>>> = Default::default();
        hear(own.clone(), news.clone());
        let mut sessions: Vec<Session> = vec![];
        let (mut sequence, mut started) = (0, 0);
        let mut picked: Option<Picked> = None;
        let mut art = Cover { url: String::new(), picture: None, come: Default::default() };
        let mut song = (0, String::new());
        let mut last: Option<Track> = None;
        let mut players = vec![];
        let mut cmd = Cmd::Sessions;
        loop {
            if cmd == Cmd::Sessions {
                sync(&bus, &mut sessions, &mut sequence);
            }
            let who = news.lock().map(|mut n| std::mem::take(&mut *n)).unwrap_or_default();
            for s in sessions.iter_mut().filter(|s| who.contains(&s.owner)) {
                let was = s.says.playing;
                if let Some(says) = Says::read(&bus, &s.owner) {
                    s.says = says;
                }
                if !was && s.says.playing {
                    s.used = 0;
                }
            }
            for s in sessions.iter_mut().filter(|s| s.used == 0 && s.says.playing) {
                started += 1;
                s.used = started;
            }
            if let Cmd::Preview(key, button) = cmd {
                if let Some(s) = sessions.iter().find(|s| s.key == key) {
                    s.press(&bus, button);
                }
            }
            let all: Vec<&Session> = sessions.iter().filter(|s| s.offers()).collect();
            let next: Vec<Player> = all.iter().map(|s| s.state()).collect();
            if players != next {
                players = next;
                post_players(players.clone());
            }
            let first = FIRST.lock().map(|f| f.clone()).unwrap_or_default();
            let at = follow(&all, &mut picked, &first, cmd);
            let now = at.map(|i| all[i]);
            match (cmd, now) {
                (Cmd::Toggle, Some(s)) => s.tell(&bus, "PlayPause", None),
                (Cmd::Next, Some(s)) => s.tell(&bus, "Next", None),
                (Cmd::Prev, Some(s)) => s.tell(&bus, "Previous", None),
                (Cmd::Seek(t), Some(s)) => s.seek(&bus, t),
                _ => {}
            }
            art.look(now.map_or("", |s| &s.says.art), cmd == Cmd::Song, &own);
            let track = now.map(|s| s.track(art.picture.clone(), all.len()));
            if track != last {
                last = track.clone();
                post(track);
            }
            // Many players announce a song first and only then start to count from zero.
            let new = now.map_or((0, String::new()), |s| (s.key, format!("{}\n{}", s.says.track, s.says.title)));
            let unsure = new != song && now.is_some();
            let owner = now.map(|s| s.owner.clone());
            song = new;
            let got = if unsure { rx.recv_timeout(Duration::from_millis(700)) } else { rx.recv().map_err(|_| RecvTimeoutError::Disconnected) };
            cmd = match got {
                Ok(c) => c,
                Err(RecvTimeoutError::Timeout) => {
                    if let Ok(mut n) = news.lock() {
                        n.extend(owner);
                    }
                    Cmd::Changed
                }
                Err(_) => break,
            };
            // Players announce every change several times over.
            while cmd == Cmd::Changed {
                match rx.try_recv() {
                    Ok(c) => cmd = c,
                    Err(_) => break,
                }
            }
        }
    });
    tx
}

#[cfg(test)]
mod tests {
    use super::*;
    fn says(all: &[(&str, Variant)]) -> Says {
        Says::new(&all.iter().map(|(k, v)| (k.to_string(), v.clone())).collect())
    }
    fn track(playing: bool, position: f64, duration: f64, rate: f64, ago: f64) -> Track {
        let at = Instant::now() - Duration::from_secs_f64(ago);
        Track { app: String::new(), title: "a".into(), artist: String::new(), cover: None, playing, position, duration, at, rate, can_next: false, can_prev: false, can_seek: false, sources: 1 }
    }
    #[test]
    fn the_one_that_plays_and_was_started_last() {
        assert_eq!(current(&[]), None);
        assert_eq!(current(&[(false, 0)]), Some(0));
        // Two play: the later one. It is paused: back to the other.
        assert_eq!(current(&[(true, 1), (true, 2), (false, 0)]), Some(1));
        assert_eq!(current(&[(true, 1), (false, 2), (false, 0)]), Some(0));
        // None plays: the one that played last stays, so that the button starts the same song again.
        assert_eq!(current(&[(false, 1), (false, 2), (false, 0)]), Some(1));
    }
    #[test]
    fn the_one_that_comes_first_and_the_ones_gone_to() {
        let session = |app: &str, playing: bool, used| {
            let status = if playing { "Playing" } else { "Paused" };
            Session { key: used, name: format!("bus.{app}"), owner: String::new(), app: app.into(), says: says(&[("PlaybackStatus", status.to_variant())]), used }
        };
        let (a, b, c, c_plays) = (session("a", false, 1), session("b", true, 3), session("c", false, 2), session("c", true, 4));
        let all = [&a, &b, &c];
        let mut picked = None;
        assert_eq!(follow(&all, &mut picked, "", Cmd::Changed), Some(1));
        assert_eq!(follow(&all, &mut picked, "c", Cmd::Changed), Some(2), "before the one that plays");
        assert_eq!(follow(&all, &mut picked, "gone", Cmd::Changed), Some(1));
        // By hand, round the end and back, and it stays whatever the first one does.
        assert_eq!(follow(&all, &mut picked, "c", Cmd::Step(1)), Some(0));
        assert_eq!(follow(&all, &mut picked, "c", Cmd::Step(-2)), Some(1));
        assert_eq!(follow(&[&a, &b, &c_plays], &mut picked, "c", Cmd::Changed), Some(1));
        assert_eq!(follow(&all, &mut picked, "c", Cmd::First), Some(2));
        // Not by hand: until the first one plays again.
        assert_eq!(follow(&all, &mut picked, "c", Cmd::Other), Some(0));
        assert_eq!(follow(&all, &mut picked, "c", Cmd::Changed), Some(0));
        assert_eq!(follow(&[&a, &b, &c_plays], &mut picked, "c", Cmd::Changed), Some(2));
        // Alone there is nowhere to go, and with nobody neither.
        assert_eq!((follow(&[&a], &mut picked, "", Cmd::Step(1)), follow(&[], &mut picked, "a", Cmd::Other)), (Some(0), None));
        assert!(picked.is_none());
    }
    #[test]
    fn position_goes_on_by_itself() {
        let near = |t: Track, s: f64| assert!((t.now() - s).abs() < 0.05, "{} {s}", t.now());
        near(track(true, 10.0, 200.0, 1.0, 5.0), 15.0);
        near(track(true, 10.0, 200.0, 1.5, 4.0), 16.0);
        near(track(false, 10.0, 200.0, 1.0, 5.0), 10.0);
        near(track(true, 198.0, 200.0, 1.0, 5.0), 200.0);
        // A radio station has no end.
        near(track(true, 198.0, 0.0, 1.0, 5.0), 203.0);
        // The same place, told at another time, is no news; a jump is.
        assert!(track(true, 10.0, 200.0, 1.0, 5.0) == track(true, 15.0, 200.0, 1.0, 0.0));
        assert!(track(true, 10.0, 200.0, 1.0, 5.0) != track(true, 60.0, 200.0, 1.0, 0.0));
    }
    #[test]
    fn reads_what_players_say() {
        let mut song = Dict::new();
        song.insert("xesam:title".into(), "Northern Lights".to_variant());
        song.insert("xesam:artist".into(), vec!["The Quiet Hours", "Somebody"].to_variant());
        song.insert("mpris:length".into(), 214_000_000i64.to_variant());
        song.insert("mpris:trackid".into(), glib::variant::ObjectPath::try_from("/song/1").unwrap().to_variant());
        let yes = true.to_variant();
        let s = says(&[
            ("Metadata", song.to_variant()),
            ("PlaybackStatus", "Playing".to_variant()),
            ("Position", 83_500_000i64.to_variant()),
            ("Rate", 0f64.to_variant()),
            ("CanSeek", yes.clone()),
            ("CanPause", yes.clone()),
        ]);
        assert_eq!((s.title.as_str(), s.artist.as_str(), s.track.as_str()), ("Northern Lights", "The Quiet Hours, Somebody", "/song/1"));
        assert_eq!((s.position, s.duration, s.rate, s.playing), (83.5, 214.0, 1.0, true));
        assert!(s.can_seek && s.can_pause && !s.can_next && !s.can_play);
        // The wrong types, no length, and nothing to be done about it.
        song.insert("xesam:artist".into(), "Somebody".to_variant());
        song.insert("mpris:length".into(), 1_500_000f64.to_variant());
        let s = says(&[("Metadata", song.to_variant()), ("CanControl", false.to_variant()), ("CanSeek", yes.clone()), ("CanGoNext", yes)]);
        assert_eq!((s.artist.as_str(), s.duration), ("Somebody", 1.5));
        assert!(!s.can_seek && !s.can_next && !s.playing);
        assert!(says(&[]).title.is_empty());
        // Numbers without an end would stand still on the screen or paint nothing, and a book is no title.
        let mut song = Dict::new();
        song.insert("mpris:length".into(), f64::INFINITY.to_variant());
        song.insert("xesam:title".into(), "ż".repeat(9000).to_variant());
        let s = says(&[("Metadata", song.to_variant()), ("Position", f64::NAN.to_variant()), ("Rate", f64::INFINITY.to_variant())]);
        assert_eq!((s.duration, s.position, s.rate, s.title.chars().count()), (0.0, 0.0, 1.0, 5000));
    }
    #[test]
    fn hears_only_what_matters() {
        let changed = |k: &str, gone: &[&str]| {
            let new: Dict = if k.is_empty() { Dict::new() } else { [(k.to_string(), 1i64.to_variant())].into() };
            matters(&(PLAYER, new, gone.to_vec()).to_variant())
        };
        assert_eq!(changed("Volume", &[]), None);
        assert_eq!(changed("PlaybackStatus", &[]), Some(Cmd::Changed));
        assert_eq!(changed("Metadata", &["PlaybackStatus"]), Some(Cmd::Song));
        assert_eq!(changed("", &["Metadata"]), Some(Cmd::Song));
    }
    #[test]
    fn covers_from_files_and_from_within() {
        let p = Pixels { w: 2, h: 1, bgra: vec![0, 0, 255, 255, 255, 0, 0, 255] };
        let png = image::png(&p).unwrap();
        assert_eq!(cover(&format!("data:image/png;base64,{}", glib::base64_encode(&png))).as_ref(), Some(&p));
        let path = std::env::temp_dir().join(format!("smooth cover {}.png", std::process::id()));
        std::fs::write(&path, &png).unwrap();
        assert_eq!(cover(&gio::File::for_path(&path).uri()).as_ref(), Some(&p));
        assert_eq!(cover(path.to_str().unwrap()).as_ref(), Some(&p));
        std::fs::remove_file(&path).unwrap();
        assert_eq!(cover(&gio::File::for_path(&path).uri()), None);
        assert_eq!(cover("data:nonsense"), None);
        // A player can name any file, also one without an end.
        assert_eq!(cover("file:///dev/zero"), None);
    }
}
