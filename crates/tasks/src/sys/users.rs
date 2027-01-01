//! Who is here.
use super::Result;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Session {
    pub id: String,
    pub uid: u32,
    pub user: String,
    pub real_name: String,
    /// A picture of them.
    pub face: Option<std::path::PathBuf>,
    pub active: bool,
    pub remote: bool,
    pub since: i64,
    /// This one.
    pub own: bool,
}
pub fn all() -> Vec<Session> {
    vec![]
}
pub fn lock(_id: &str) -> Result<()> {
    Ok(())
}
/// Ends everything they have open. The window asks before.
pub fn sign_out(_id: &str) -> Result<()> {
    Ok(())
}
