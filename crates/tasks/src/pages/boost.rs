//! The page Boost: power profiles, memory, what slows the computer down.
use super::Body;
use crate::app::Host;
use crate::data::Snapshot;
use smooth_kit::gtk::{self, prelude::*};
use std::rc::Rc;

struct Page(gtk::Box);
impl Body for Page {
    fn widget(&self) -> gtk::Widget {
        self.0.clone().upcast()
    }
    fn update(&self, _s: &Snapshot) {}
}
pub fn new(_host: Rc<dyn Host>) -> Rc<dyn Body> {
    Rc::new(Page(gtk::Box::new(gtk::Orientation::Vertical, 0)))
}
