//! What is read of a file for the card, on a thread.
use super::font;
use smooth_fs::preview::{self, Preview};
use smooth_fs::{Cancel, Entry};
use smooth_kit::gtk::prelude::*;
use smooth_kit::Color;

pub struct Loaded {
    pub what: Preview,
    /// The program that opens it.
    pub app: Option<String>,
    /// Of a typeface.
    pub sample: Option<font::Sample>,
}
impl Loaded {
    /// Width and height as the card says it.
    pub fn dims(&self) -> Option<String> {
        match &self.what {
            Preview::Picture { w, h, .. } => Some(format!("{w} × {h}")),
            Preview::Moving(all) => all.first().map(|(t, _)| format!("{} × {}", t.width(), t.height())),
            _ => None,
        }
    }
}

/// `ink` is the colour of the text that a typeface is shown with.
pub fn load(e: &Entry, max: u32, ink: Color, stop: &Cancel) -> Loaded {
    let app = if e.folder { None } else { smooth_kit::gio::AppInfo::default_for_type(&e.mime, false).map(|a| a.name().into()) };
    let what = preview::load(e, max, stop);
    let sample = if let Preview::Font(p) = &what { font::sample(p, ink) } else { None };
    Loaded { what, app, sample }
}
