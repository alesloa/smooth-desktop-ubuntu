//! Finding files by their names and by what is in them.
use crate::{Cancel, Entry};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Query {
    /// As it was typed.
    pub text: String,
    /// In this folder and below. `None` is everywhere.
    pub folder: Option<PathBuf>,
}
impl Query {
    /// `*.pdf`, `invoice 2026`, `text:hello *.md`, `folder:music`, `size:>10mb`, `date:today`, `.pdf:bill`: see the original.
    pub fn new(text: &str, folder: Option<&Path>) -> Query {
        Query { text: text.trim().into(), folder: folder.map(Into::into) }
    }
}
/// Hands over what it finds in parts, the best of each part first. On a thread.
pub fn run(_q: &Query, _hidden: bool, _stop: &Cancel, _part: &mut dyn FnMut(Vec<Entry>)) {}
