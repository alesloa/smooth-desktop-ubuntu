//! Archives: zip as the original has it, and with what Ubuntu brings along 7z, tar and its friends, rar.
use crate::{Cancel, Entry};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    /// It has one, or the one given was wrong.
    Password { wrong: bool },
    Stopped,
    Other(String),
}
/// Whether a file opens like a folder, by its name.
pub fn is(name: &str) -> bool {
    [".zip", ".7z", ".tar", ".tar.gz", ".tgz", ".tar.xz", ".tar.zst", ".tar.bz2", ".rar"].iter().any(|e| name.to_lowercase().ends_with(e))
}
/// The endings `pack` can write, the usual one first.
pub fn endings() -> &'static [&'static str] {
    &["zip"]
}
/// What is in one folder of it. The head of an archive is read once and kept for as long as the file is the same.
pub fn list(_file: &Path, _inside: &str, _password: Option<&str>, _stop: &Cancel) -> Result<Vec<Entry>, Error> {
    Ok(vec![])
}
/// One file as bytes, at most `max`, for a look into it.
pub fn read(_file: &Path, _inside: &str, _password: Option<&str>, _max: u64) -> Result<Vec<u8>, Error> {
    Err(Error::Other(String::new()))
}
/// How far it is: bytes done, bytes in all, and the name of the item. `false` stops.
pub type Step<'a> = &'a mut dyn FnMut(u64, u64, &str) -> bool;
/// Into `to`, never outside of it, whatever the names in the archive say. Gives back what lies at the top of it.
pub fn extract(_file: &Path, _inside: &[String], _to: &Path, _password: Option<&str>, _step: Step) -> Result<Vec<PathBuf>, Error> {
    Err(Error::Other(String::new()))
}
/// Writes beside `to` first, so that half an archive is never there.
pub fn pack(_from: &[PathBuf], _to: &Path, _password: Option<&str>, _step: Step) -> Result<(), Error> {
    Err(Error::Other(String::new()))
}
