//! The page `Boost`: what makes a slow computer faster for a while. All of it can be taken back.
use super::Result;

/// The power profiles of the desktop: `power-saver`, `balanced`, `performance`.
pub fn profiles() -> Vec<String> {
    vec![]
}
pub fn profile() -> Option<String> {
    None
}
pub fn set_profile(_id: &str) -> Result<()> {
    Ok(())
}
/// Lets go of files kept in memory. Needs a password.
pub fn drop_caches() -> Result<u64> {
    Ok(0)
}
