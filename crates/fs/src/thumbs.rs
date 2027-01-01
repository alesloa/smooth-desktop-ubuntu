//! Small pictures of files: those other programs have made already (<https://specifications.freedesktop.org/thumbnail-spec/latest/>),
//! and new ones made in the background, what is on the screen first. Main thread.
use crate::Entry;
use smooth_kit::gdk;

/// Dropping it says that nobody waits for the picture any more.
pub struct Wait(#[allow(dead_code)] Box<dyn std::any::Any>);
/// One that is in memory is given at once.
pub fn ready(_e: &Entry, _px: u32) -> Option<gdk::Texture> {
    None
}
/// Whether there can be one at all.
pub fn possible(_e: &Entry) -> bool {
    false
}
/// Calls back with a picture that fits into `px` × `px`, or with nothing if there is none. The last one asked for comes first.
pub fn get(_e: &Entry, _px: u32, done: impl FnOnce(Option<gdk::Texture>) + 'static) -> Wait {
    done(None);
    Wait(Box::new(()))
}
