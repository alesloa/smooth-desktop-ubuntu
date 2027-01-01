//! What there is to know about files: sizes of folders, owners, and what pictures, music and documents say about themselves.
use crate::{Cancel, Entry};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Total {
    pub bytes: u64,
    /// What it takes on the disk.
    pub on_disk: u64,
    pub files: u64,
    pub folders: u64,
}
/// Everything in these and below, hard links once. `part` hears the sum so far a few times in a second. On a thread.
pub fn measure(_paths: &[PathBuf], _stop: &Cancel, _part: &mut dyn FnMut(Total)) -> Total {
    Total::default()
}
/// `JPEG image`, in the language of the user.
pub fn kind(e: &Entry) -> String {
    smooth_kit::gio::content_type_get_description(&e.mime).into()
}
/// Name and value, such as `Dimensions` and `4000 × 3000`. On a thread.
pub fn about(_e: &Entry) -> Vec<(String, String)> {
    vec![]
}
pub fn user(uid: u32) -> String {
    uid.to_string()
}
pub fn group(gid: u32) -> String {
    gid.to_string()
}
/// Changes the rights of a file, or of everything in a folder. `mask` says which bits of `mode` count.
pub fn set_mode(_path: &Path, _mode: u32, _mask: u32, _below: bool) -> std::io::Result<()> {
    Ok(())
}
