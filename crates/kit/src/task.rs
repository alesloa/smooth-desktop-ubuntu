//! Work beside the window.
pub use gtk::gio::spawn_blocking as background;
pub use gtk::glib::spawn_future_local as spawn;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;

/// Tells work on another thread that nobody waits for it any more.
#[derive(Clone, Default, Debug)]
pub struct Cancel(Arc<AtomicBool>);
impl Cancel {
    pub fn cancel(&self) {
        self.0.store(true, Relaxed)
    }
    pub fn is(&self) -> bool {
        self.0.load(Relaxed)
    }
}
