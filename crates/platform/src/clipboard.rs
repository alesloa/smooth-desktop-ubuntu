//! Reading and writing the clipboard. Anything a password manager marks as secret is ignored.
//!
//! Wayland shows the clipboard only to the program that has the keyboard, so the extension does the handling. What
//! goes over the line is text; a picture goes through a file in the folder of the socket, which lies in memory.
use crate::image::Pixels;
use crate::{bridge, Post};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicIsize, AtomicU64, Ordering::SeqCst};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Mutex, Once};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub enum Clip {
    Text(String),
    Files(Vec<String>),
    Image(Pixels),
    /// A picture as a PNG file has it, with whatever is transparent in it.
    Png(Vec<u8>),
}

/// More than this is not something to keep a note of.
const LONGEST: usize = 200_000;
/// Nor are more files than this. A part of them would look like all.
const MOST_FILES: usize = 2_000;
/// Enough for so many of the longest paths there can be.
const MOST_NAMES: usize = MOST_FILES * libc::PATH_MAX as usize;
/// No picture we open is larger, not even one that is not packed. Some program may never stop writing, and the folder
/// it goes to is there for the whole session.
const LARGEST: usize = 4 * crate::image::MOST as usize;
/// A program may first have to turn its picture into a file.
const PATIENCE: Duration = Duration::from_secs(10);

const PNG: &str = "image/png";
/// In this order they are looked for.
const TEXTS: [&str; 3] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"];
const LISTS: [&str; 2] = ["text/uri-list", "x-special/gnome-copied-files"];
const PICTURES: [&str; 5] = [PNG, "image/bmp", "image/tiff", "image/webp", "image/jpeg"];

/// For whom something was last put on the clipboard by us.
static WRITER: AtomicIsize = AtomicIsize::new(0);

fn now() -> Value {
    bridge::call("clip.now", Value::Null).unwrap_or_default()
}
/// The window of ours that last put something in; 0 when it was another program.
pub fn owner() -> isize {
    if now()["own"] == true {
        WRITER.load(SeqCst)
    } else {
        0
    }
}
/// The program that put it there, if it can be told.
pub fn owner_program() -> Option<String> {
    let pid = now()["pid"].as_u64().filter(|p| *p != 0)?;
    crate::util::process_path(pid as u32)
}
/// Be told when the clipboard changes, on the thread of the line. Only what is on the ordinary one counts, not what
/// the middle mouse button pastes.
pub fn watch(changed: Post<()>) {
    bridge::on("clip.changed", move |_, _| changed(()));
}

/// Text that another program handed over, with or without a zero at its end.
pub fn text_in(b: &[u8]) -> Option<String> {
    let t = String::from_utf8_lossy(b.split(|c| *c == 0).next()?).into_owned();
    (!t.trim().is_empty() && t.len() < LONGEST).then_some(t)
}
/// Paths carried by a drag or a file copy (`text/uri-list`); none if there are too many. Whatever is not a file on
/// this computer is left out, and so is the word in front of the list that file managers use among themselves.
pub fn dropped(list: &[u8]) -> Vec<String> {
    let list = String::from_utf8_lossy(list);
    let files: Vec<&str> = list.split(['\r', '\n', '\0']).filter(|l| l.starts_with("file:")).collect();
    if files.len() > MOST_FILES {
        return vec![];
    }
    let here = |host: &str| host == "localhost" || host == glib::host_name();
    files.iter().filter_map(|u| glib::filename_from_uri(u).ok()).filter(|(_, host)| host.as_deref().is_none_or(here)).map(|(p, _)| p.to_string_lossy().into_owned()).collect()
}
/// The same the other way round.
pub fn listed(files: &[String]) -> String {
    files.iter().map(|f| crate::util::uri(f) + "\r\n").collect()
}

type Answer = std::result::Result<String, String>;
/// Who waits for something to be handed over, by the number of the question.
static WAITING: Mutex<Option<HashMap<u64, SyncSender<Answer>>>> = Mutex::new(None);
static NEXT: AtomicU64 = AtomicU64::new(1);

/// A file that both halves can reach. It is gone when this is.
struct Handover(PathBuf);
impl Handover {
    fn new() -> Handover {
        let name = format!("clip-{}-{}", std::process::id(), NEXT.fetch_add(1, SeqCst));
        Handover(bridge::socket().with_file_name(name))
    }
}
impl Drop for Handover {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Have one form of copy `n` handed over: as the text that comes back, or into a file.
fn fetch(n: u64, kind: &str, most: usize, file: Option<&Handover>) -> Option<String> {
    static HEAR: Once = Once::new();
    HEAR.call_once(|| {
        bridge::on("clip.read", |_, v| {
            let who = v["ticket"].as_u64().and_then(|t| WAITING.lock().unwrap().as_mut()?.remove(&t));
            if let Some(tx) = who {
                let _ = tx.try_send(match v["err"].as_str() {
                    Some(e) => Err(e.into()),
                    None => Ok(v["text"].as_str().unwrap_or_default().into()),
                });
            }
        });
    });
    let ticket = NEXT.fetch_add(1, SeqCst);
    let (tx, rx) = sync_channel(1);
    WAITING.lock().unwrap().get_or_insert_default().insert(ticket, tx);
    bridge::tell("clip.read", json!({ "ticket": ticket, "n": n, "type": kind, "most": most, "file": file.map(|f| &f.0) }));
    let r = rx.recv_timeout(PATIENCE);
    if r.is_err() {
        WAITING.lock().unwrap().get_or_insert_default().remove(&ticket);
        bridge::tell("clip.forget", json!(ticket));
    }
    r.ok()?.ok()
}

/// `owner` is not needed to read here; the callers have it at hand for `write`.
pub fn read(owner: isize) -> Option<Clip> {
    read_changed(owner, &mut 0)
}

/// Several notifications may refer to the same clipboard contents. Check before
/// fetching or decoding a potentially large picture. Zero is unknown.
pub fn read_changed(_owner: isize, last: &mut u32) -> Option<Clip> {
    let now = now();
    let sequence = now["n"].as_u64()?;
    if sequence as u32 == *last || now["secret"] != false {
        return None;
    }
    let types: Vec<&str> = now["types"].as_array()?.iter().filter_map(|t| t.as_str()).collect();
    let clip = read_forms(sequence, &types)?;
    *last = sequence as u32;
    Some(clip)
}

fn read_forms(n: u64, types: &[&str]) -> Option<Clip> {
    let first = |of: &[&'static str]| of.iter().find(|t| types.contains(t)).copied();
    if let Some(kind) = first(&LISTS) {
        let files = dropped(fetch(n, kind, MOST_NAMES, None)?.as_bytes());
        if !files.is_empty() {
            return Some(Clip::Files(files));
        }
        // A list of addresses on the web, which is text as well, or too many files.
    }
    if let Some(kind) = first(&TEXTS) {
        return text_in(fetch(n, kind, LONGEST, None)?.as_bytes()).map(Clip::Text);
    }
    let kind = first(&PICTURES)?;
    let file = Handover::new();
    fetch(n, kind, LARGEST, Some(&file))?;
    let b = std::fs::read(&file.0).ok()?;
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        return whole(&b).then_some(Clip::Png(b));
    }
    crate::image::decode(&b, 0).ok().map(Clip::Image)
}

/// A program that ends while it hands over a picture leaves a part of it. The last piece of a PNG file has a name.
fn whole(png: &[u8]) -> bool {
    png.windows(4).rev().any(|w| w == b"IEND")
}

pub fn write(owner: isize, c: &Clip) -> bool {
    WRITER.store(owner, SeqCst);
    let put = |what: Value| bridge::call("clip.write", what).is_ok();
    let picture = |b: &[u8]| {
        let file = Handover::new();
        std::fs::write(&file.0, b).is_ok() && put(json!({ "type": PNG, "file": file.0 }))
    };
    match c {
        Clip::Text(t) => put(json!({ "types": { TEXTS[0]: t } })),
        Clip::Files(f) => put(json!({ "types": forms(f) })),
        Clip::Image(p) => crate::image::png(p).is_ok_and(|b| picture(&b)),
        Clip::Png(b) => picture(b),
    }
}
/// Files in every form that the file manager of GNOME gives them: a list for everybody, its own, which says that they
/// are to be copied and not moved, and their paths for whatever only takes text.
fn forms(files: &[String]) -> Value {
    let own = files.iter().fold(String::from("copy"), |all, f| all + "\n" + &crate::util::uri(f));
    json!({ LISTS[0]: listed(files), LISTS[1]: own, TEXTS[0]: files.join("\n") })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn many_files_are_kept_whole_or_not_at_all() {
        let kept = |n: usize| {
            let paths: Vec<String> = (0..n).map(|i| format!("/home/me/Trip/{i}.jpg")).collect();
            let v = dropped(listed(&paths).as_bytes());
            (v == paths, v.len())
        };
        assert_eq!(kept(800), (true, 800));
        assert_eq!(kept(MOST_FILES), (true, 2000));
        assert_eq!(kept(MOST_FILES + 1), (false, 0));
    }
    #[test]
    fn names_survive_the_way_there_and_back() {
        let files = ["/tmp/a b.png", "/tmp/żółw 100%.txt", "/tmp/#1?.md"].map(String::from);
        assert_eq!(dropped(listed(&files).as_bytes()), files);
        let forms = forms(&files);
        // The word in front is no file.
        assert_eq!(dropped(forms[LISTS[1]].as_str().unwrap().as_bytes()), files);
        assert!(forms[LISTS[1]].as_str().unwrap().starts_with("copy\nfile:///tmp/a%20b.png\n"));
    }
    #[test]
    fn a_list_of_web_pages_has_no_files() {
        assert!(dropped(b"# a comment\r\nhttps://example.org/a.png\r\n").is_empty());
        assert_eq!(dropped(b"https://example.org/\r\nfile:///tmp/a\0"), ["/tmp/a"]);
        // The same path on another computer is another file.
        let own = format!("file://{}/tmp/a", glib::host_name());
        assert_eq!(dropped(format!("file://elsewhere.example/tmp/a\r\nfile://localhost/tmp/a\r\n{own}\r\n").as_bytes()), ["/tmp/a", "/tmp/a"]);
    }
    #[test]
    fn half_a_picture_is_none() {
        let b = crate::image::png(&Pixels { w: 2, h: 1, bgra: vec![255; 8] }).unwrap();
        assert!(whole(&b) && !whole(&b[..b.len() - 9]));
    }
    #[test]
    fn text_ends_at_a_zero_and_has_to_say_something() {
        assert_eq!(text_in(b"a\0b").as_deref(), Some("a"));
        assert_eq!(text_in("żółw".as_bytes()).as_deref(), Some("żółw"));
        assert!(text_in(b" \n\t").is_none() && text_in(b"").is_none());
        assert!(text_in(&vec![b'a'; LONGEST]).is_none() && text_in(&vec![b'a'; LONGEST - 1]).is_some());
    }
}
