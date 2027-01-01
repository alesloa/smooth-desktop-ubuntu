//! Sums to compare files by.
use crate::Cancel;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Md5,
    Sha1,
    Sha256,
    Sha512,
}
/// On a thread. `step` hears how many bytes are done.
pub fn sum(_path: &Path, _kind: Kind, _stop: &Cancel, _step: &mut dyn FnMut(u64)) -> std::io::Result<String> {
    Ok(String::new())
}
/// Which kind a text looks like, if it is such a sum at all.
pub fn kind_of(_text: &str) -> Option<Kind> {
    None
}
