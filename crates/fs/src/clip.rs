//! Files on the clipboard, in the ways Nautilus and others read and write them. Main thread.
use smooth_kit::glib::prelude::*;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clip {
    pub paths: Vec<PathBuf>,
    /// To be moved, not copied.
    pub cut: bool,
}
pub fn set(_clip: &Clip) {}
/// Waits for the program that has them.
pub async fn get() -> Option<Clip> {
    None
}
/// Whether pasting would do something: files, or a picture or a text that becomes a file.
pub fn has_any() -> bool {
    false
}
/// Pictures and texts that are no files, written into `dir`.
pub async fn paste_data(_dir: &Path) -> Option<PathBuf> {
    None
}
/// Whether it waits to be moved, and is shown paler.
pub fn is_cut(_path: &Path) -> bool {
    false
}
pub fn on_change(_f: impl Fn() + 'static) {}
/// What a drag gives to other programs, and the other way round.
pub fn provider(_paths: &[PathBuf]) -> smooth_kit::gdk::ContentProvider {
    smooth_kit::gdk::ContentProvider::for_value(&"".to_value())
}
