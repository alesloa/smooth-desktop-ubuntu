//! Dragging something from the stash into another program. GNOME moves it from here to there and says how it went; the
//! picture on the pointer is ours. How such a drag begins is in `drop.rs` and `extension/drag.js`.
use crate::jobs::Link;
use smooth_platform::apps;
use smooth_platform::clipboard::listed;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// What is being dragged.
pub enum Load {
    Files(Vec<String>),
    Text(String),
    /// An app, by its id and its name: what arrives there is a shortcut to it.
    App(String, String),
}

/// One of ours is under way, so our own windows do not want it.
pub static OURS: AtomicBool = AtomicBool::new(false);

const URIS: &str = "text/uri-list";
/// What the file managers of GNOME and their relatives copy files as.
const COPIED: &str = "x-special/gnome-copied-files";
/// The names text goes by, the last one for programs for X11.
const TEXTS: [&str; 3] = ["text/plain;charset=utf-8", "text/plain", "UTF8_STRING"];

/// Begin, while the button is down. The answer is `Msg::Taken`; `false` if there will be none.
pub fn start(link: &Link, load: Load) -> bool {
    let load = match load {
        Load::App(id, name) => match apps::write_shortcut(&id, &name) {
            Some(f) => Load::Files(vec![f]),
            None => return false,
        },
        other => other,
    };
    OURS.store(true, Relaxed);
    let ok = crate::drop::give(link.clone(), load);
    if !ok {
        OURS.store(false, Relaxed);
    }
    ok
}

impl Load {
    /// The forms it can be had in, the best first.
    pub fn kinds(&self) -> Vec<String> {
        match self {
            Load::Files(f) if f.is_empty() => vec![],
            // Not the bare picture as well: Files prefers that, and then the name is lost.
            Load::Files(_) => [URIS, COPIED].map(String::from).to_vec(),
            Load::Text(_) => TEXTS.map(String::from).to_vec(),
            // It has become a file by then.
            Load::App(..) => vec![],
        }
    }
    pub fn bytes(&self, kind: &str) -> Vec<u8> {
        match self {
            Load::Text(t) => t.clone().into_bytes(),
            Load::Files(f) if kind == COPIED => format!("copy\n{}", listed(f).trim_end().replace('\r', "")).into_bytes(),
            Load::Files(f) => listed(f).into_bytes(),
            Load::App(..) => vec![],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn files_go_as_addresses() {
        let two = Load::Files(vec!["/tmp/a b.txt".into(), "/tmp/ż.png".into()]);
        assert_eq!(two.kinds(), [URIS, COPIED]);
        assert_eq!(two.bytes(URIS), b"file:///tmp/a%20b.txt\r\nfile:///tmp/%C5%BC.png\r\n");
        assert_eq!(two.bytes(COPIED), b"copy\nfile:///tmp/a%20b.txt\nfile:///tmp/%C5%BC.png");
        assert!(Load::Files(vec![]).kinds().is_empty());
    }
    #[test]
    fn a_picture_goes_as_its_file() {
        assert_eq!(Load::Files(vec!["/tmp/shot.png".into()]).kinds(), [URIS, COPIED]);
    }
    #[test]
    fn text_is_utf8() {
        assert_eq!(Load::Text("zażółć".into()).bytes(TEXTS[0]), "zażółć".as_bytes());
    }
}
