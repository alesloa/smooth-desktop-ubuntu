//! The side pane: the folders everybody has, and those somebody pinned.
use crate::Location;
use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub name: String,
    pub sign: &'static str,
    pub at: Location,
    /// Somebody put it there and can take it away.
    pub own: bool,
}
/// From top to bottom. Main thread, as is everything here.
pub fn all() -> Vec<Place> {
    [Location::Home, Location::Folder(smooth_kit::glib::home_dir()), Location::Trash, Location::Computer].map(|at| Place { name: at.title(), sign: at.sign(), at, own: false }).into()
}
/// Puts a folder there, before the one at `index` or at the end.
pub fn pin(_path: &Path, _index: Option<usize>) {}
pub fn unpin(_path: &Path) {}
pub fn is_pinned(_path: &Path) -> bool {
    false
}
pub fn on_change(_f: impl Fn() + 'static) {}
/// Somebody opened this folder. Often used ones are on the start page.
pub fn used(_path: &Path) {}
/// The folders opened most, the first one most often.
pub fn frequent(_n: usize) -> Vec<std::path::PathBuf> {
    vec![]
}
