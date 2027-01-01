//! What a right click opens.
use crate::Host;
use smooth_fs::prefs::Look;
use smooth_kit::gtk;
use std::rc::Rc;

/// For the selection, or for the place itself if nothing is chosen.
pub fn files(_host: &Rc<dyn Host>, _on: &gtk::Widget, _x: f64, _y: f64, _look: &Look) {}
/// The button `New`.
pub fn new(_host: &Rc<dyn Host>, _on: &gtk::Widget) {}
/// The button with the three dots, and the one for the view.
pub fn more(_host: &Rc<dyn Host>, _on: &gtk::Widget, _look: &Look) {}
pub fn view(_host: &Rc<dyn Host>, _on: &gtk::Widget, _look: &Look) {}
