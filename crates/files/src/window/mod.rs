//! The window.
use smooth_kit::gtk;
use smooth_kit::gtk::prelude::*;

/// Called each time the program is started, with the arguments of that start.
pub fn open(app: &gtk::Application, _args: Vec<String>, _cwd: std::path::PathBuf) {
    let w = smooth_kit::Window::new(app, "files", "Files", "folder", 1100, 680);
    w.win.present();
}
