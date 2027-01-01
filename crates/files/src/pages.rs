//! Places that are no folders: the start page and all drives.
use crate::Host;
use smooth_fs::Location;
use smooth_kit::gtk::{self, prelude::*};
use std::rc::Rc;

/// Whether the window shows this place with `page` and not with a `FolderView`.
pub fn is(at: &Location) -> bool {
    matches!(at, Location::Home | Location::Computer)
}
pub fn page(_host: Rc<dyn Host>, _at: &Location) -> gtk::Widget {
    gtk::Box::new(gtk::Orientation::Vertical, 0).upcast()
}
