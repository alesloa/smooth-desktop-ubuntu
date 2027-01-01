//! The files of one place: details, a list or icons. It reads the place by itself and follows what changes there.
use crate::Host;
use smooth_fs::prefs::Look;
use smooth_fs::{Entry, Location};
use smooth_kit::gtk::{self, prelude::*};
use std::path::PathBuf;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Count {
    pub all: usize,
    pub chosen: usize,
    /// Bytes of the files that are chosen.
    pub bytes: u64,
    /// Still reading.
    pub busy: bool,
}
#[derive(Clone)]
pub struct FolderView {
    root: gtk::Box,
}
impl FolderView {
    pub fn new(_host: Rc<dyn Host>) -> FolderView {
        FolderView { root: gtk::Box::new(gtk::Orientation::Vertical, 0) }
    }
    pub fn widget(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }
    /// Another place. `select` is chosen and scrolled to once it is there.
    pub fn show(&self, _at: &Location, _select: Vec<PathBuf>) {}
    pub fn reload(&self) {}
    pub fn focus(&self) {}
    /// In the order they are shown in.
    pub fn entries(&self) -> Vec<Entry> {
        vec![]
    }
    pub fn selection(&self) -> Vec<Entry> {
        vec![]
    }
    /// Also those that will be there in a moment, such as what was just pasted.
    pub fn select(&self, _paths: Vec<PathBuf>) {}
    pub fn select_all(&self) {}
    pub fn select_none(&self) {}
    pub fn select_other(&self) {}
    pub fn look(&self) -> Look {
        Look::default()
    }
    /// Keeps it for this place as well.
    pub fn set_look(&self, _look: Look) {}
    /// Opens the field over the name of the one that is chosen.
    pub fn rename(&self) {}
    /// Only names with this in them. Empty shows all.
    pub fn filter(&self, _text: &str) {}
    /// The selection, the number of files or the filter is another one.
    pub fn on_count(&self, _f: impl Fn(Count) + 'static) {}
}
