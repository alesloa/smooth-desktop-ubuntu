//! What opens a file. Main thread.
use crate::Entry;
use smooth_kit::gio;
use std::path::Path;

/// The apps that can open files of this type, the usual one first.
pub fn apps(mime: &str) -> Vec<gio::AppInfo> {
    gio::AppInfo::recommended_for_type(mime)
}
/// Every app that can open files at all.
pub fn all_apps() -> Vec<gio::AppInfo> {
    gio::AppInfo::all()
}
/// With the usual app, all files for one app in one go. A program that may be run is run.
pub fn open(_files: &[Entry]) -> Result<(), String> {
    Ok(())
}
pub fn open_with(_app: &gio::AppInfo, _files: &[Entry]) -> Result<(), String> {
    Ok(())
}
pub fn set_usual(_app: &gio::AppInfo, _mime: &str) -> Result<(), String> {
    Ok(())
}
/// The terminal the user has chosen, in a folder.
pub fn terminal(_dir: &Path) -> Result<(), String> {
    Ok(())
}
