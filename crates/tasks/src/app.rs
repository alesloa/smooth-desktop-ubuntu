//! The window.
use smooth_kit::gtk;
use smooth_kit::gtk::prelude::*;

pub fn open(app: &gtk::Application, _args: Vec<String>, _cwd: std::path::PathBuf) {
    let w = smooth_kit::Window::new(app, "tasks", "Task Manager", "pulse_square", 1080, 760);
    w.win.present();
}
