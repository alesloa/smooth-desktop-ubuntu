//! The load of the processor as an icon among those of other programs.
use crate::data::Snapshot;

pub struct Tray {}
impl Tray {
    /// `open`: somebody clicked on it. `quit`: somebody chose that in its menu.
    pub fn new(_open: impl Fn() + 'static, _quit: impl Fn() + 'static) -> Option<Tray> {
        None
    }
    pub fn update(&self, _s: &Snapshot) {}
}
