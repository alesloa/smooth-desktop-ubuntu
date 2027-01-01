//! The pane on the left: places, pinned folders, drives with how full they are.
use crate::Host;
use smooth_fs::Location;
use smooth_kit::gtk::{self, prelude::*};
use std::rc::Rc;

#[derive(Clone)]
pub struct SidePane {
    root: gtk::Box,
}
impl SidePane {
    pub fn new(_host: Rc<dyn Host>) -> SidePane {
        SidePane { root: gtk::Box::new(gtk::Orientation::Vertical, 0) }
    }
    pub fn widget(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }
    /// The window is here now.
    pub fn mark(&self, _at: &Location) {}
}
