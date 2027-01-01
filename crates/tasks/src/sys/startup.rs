//! What starts with the session: autostart entries of the system and of the user, and user services that are switched on.
use super::Result;
use std::path::PathBuf;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub publisher: String,
    pub icon: Option<String>,
    pub command: String,
    /// The `.desktop` file or unit.
    pub file: PathBuf,
    pub enabled: bool,
    /// The desktop needs it: better left on.
    pub vital: bool,
    /// Milliseconds of processor time it took the last time, if that is known.
    pub impact: Option<u32>,
}
pub fn all() -> Vec<Item> {
    vec![]
}
pub fn set(_i: &Item, _on: bool) -> Result<()> {
    Ok(())
}
/// A program that is to start from now on.
pub fn add(_name: &str, _command: &str) -> Result<()> {
    Ok(())
}
/// Only those the user has made.
pub fn remove(_i: &Item) -> Result<()> {
    Ok(())
}
