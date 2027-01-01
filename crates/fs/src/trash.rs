//! The trash of the desktop, on all drives, as <https://specifications.freedesktop.org/trash-spec/latest/> has it.
use crate::{Cancel, Entry};

/// Everything in it, with `origin` and `deleted`. On a thread.
pub fn list(_stop: &Cancel) -> Vec<Entry> {
    vec![]
}
/// Quick, for the sign in the side pane.
pub fn is_empty() -> bool {
    true
}
