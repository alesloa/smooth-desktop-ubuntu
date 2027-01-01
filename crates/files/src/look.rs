//! The look into a file with the space bar, and the bigger picture beside the pointer.
use crate::Host;
use smooth_fs::Entry;
use smooth_kit::gtk::{self, prelude::*};
use std::rc::Rc;

#[derive(Clone)]
pub struct QuickLook {}
impl QuickLook {
    pub fn new(_host: Rc<dyn Host>) -> QuickLook {
        QuickLook {}
    }
    /// Shows `all[at]`, or the next one if it is open. The arrows go on to those beside it.
    pub fn show(&self, _all: Vec<Entry>, _at: usize) {}
    pub fn is_open(&self) -> bool {
        false
    }
    pub fn close(&self) {}
    /// It went on to another file: the folder selects that one.
    pub fn on_move(&self, _f: impl Fn(&Entry) + 'static) {}
}
/// A bigger picture beside the pointer while it rests on a file. `at` says which one is at a point of `on`.
pub fn hover(_on: &impl IsA<gtk::Widget>, _at: impl Fn(f64, f64) -> Option<Entry> + 'static) {}
