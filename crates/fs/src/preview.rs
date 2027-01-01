//! A look into a file: what the space bar shows.
use crate::{Cancel, Entry};
use smooth_kit::gdk;
use std::path::PathBuf;

pub enum Preview {
    /// At most `max` wide and high, with the size it really has.
    Picture { pixels: gdk::Texture, w: u32, h: u32 },
    /// A GIF and the like: each picture and how many milliseconds it stays.
    Moving(Vec<(gdk::Texture, u32)>),
    /// The beginning of a text. `lang` is what it is written in, such as `rust`, if that is known.
    Text { text: String, lang: Option<String>, cut: bool },
    /// Pages of a document that are there so far, and how many it has.
    Pages { pages: Vec<gdk::Texture>, all: usize },
    /// Music or a film: GTK plays it.
    Media { path: PathBuf, video: bool, cover: Option<gdk::Texture>, title: String, artist: String },
    Font(PathBuf),
    /// A folder or an archive: what is in it.
    Folder(Vec<Entry>),
    /// Only its icon and what is known about it.
    None,
}
/// On a thread.
pub fn load(_e: &Entry, _max: u32, _stop: &Cancel) -> Preview {
    Preview::None
}
