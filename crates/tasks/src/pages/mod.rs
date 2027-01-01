//! Pages that are no tables.
use crate::app::Host;
use crate::data::Snapshot;
use smooth_kit::gtk;
use std::rc::Rc;

pub mod boost;
mod cards;
mod graph;
mod hints;
mod items;
mod paint;
pub mod performance;
pub mod profiles;
pub mod settings;
mod sheet;

pub trait Body {
    fn widget(&self) -> gtk::Widget;
    /// What has the keyboard when the page opens: the part that scrolls.
    fn first(&self) -> gtk::Widget {
        self.widget()
    }
    /// A new reading, while the page is on the screen.
    fn update(&self, s: &Snapshot);
    /// Buttons for the head of the page, on the right.
    fn tools(&self) -> Option<gtk::Widget> {
        None
    }
}
pub type Make = fn(Rc<dyn Host>) -> Rc<dyn Body>;
