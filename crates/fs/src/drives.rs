//! Drives, sticks, phones and places in the network. Nothing in here waits for a drive: what is known is given at once, and
//! `on_change` tells when there is more.
use std::path::PathBuf;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drive {
    pub id: String,
    pub name: String,
    pub sign: &'static str,
    /// `None` until it is mounted.
    pub root: Option<PathBuf>,
    /// 0 when it is not known.
    pub total: u64,
    pub free: u64,
    /// `ext4`
    pub kind: String,
    pub removable: bool,
    pub network: bool,
    pub can_eject: bool,
    pub can_unmount: bool,
}
/// Main thread, as is everything here.
pub fn all() -> Vec<Drive> {
    vec![]
}
pub fn on_change(_f: impl Fn() + 'static) {}
/// Asks for a password by itself where one is needed, in a window above `parent`. Gives back where it is now.
pub async fn mount(_id: &str, _parent: Option<&smooth_kit::gtk::Window>) -> Result<PathBuf, String> {
    Err(String::new())
}
/// The same for an address such as `smb://nas/photos`.
pub async fn mount_uri(_uri: &str, _parent: Option<&smooth_kit::gtk::Window>) -> Result<PathBuf, String> {
    Err(String::new())
}
/// Takes it away safely: unmounts, and ejects what can be ejected.
pub async fn eject(_id: &str, _parent: Option<&smooth_kit::gtk::Window>) -> Result<(), String> {
    Err(String::new())
}
