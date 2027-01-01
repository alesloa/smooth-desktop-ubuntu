//! The pane on the right: a picture of what is chosen, and what is known about it.
use crate::Host;
use smooth_fs::{Entry, Location};
use smooth_kit::gtk::{self, prelude::*};
use std::rc::Rc;

#[derive(Clone)]
pub struct DetailsPane {
    root: gtk::Box,
}
impl DetailsPane {
    pub fn new(_host: Rc<dyn Host>) -> DetailsPane {
        DetailsPane { root: gtk::Box::new(gtk::Orientation::Vertical, 0) }
    }
    pub fn widget(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }
    /// The selection, or the place itself if nothing is chosen.
    pub fn show(&self, _chosen: &[Entry], _at: &Location) {}
}
