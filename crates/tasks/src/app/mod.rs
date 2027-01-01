//! The window: the pages on the left, search on top, the tables, menus and keys.
use crate::data::Snapshot;
use crate::model::Page;
use smooth_kit::gtk;
use smooth_kit::gtk::prelude::*;
use std::sync::Arc;

/// The window as its pages see it.
pub trait Host {
    fn window(&self) -> gtk::Window;
    /// The last reading.
    fn snapshot(&self) -> Arc<Snapshot>;
    fn go(&self, page: Page);
    /// Shows this process on the page `Details`.
    fn show_process(&self, pid: u32);
    fn toast(&self, text: &str);
}

/// Called each time the program is started, with the arguments of that start: a page to open.
pub fn open(app: &gtk::Application, _args: Vec<String>, _cwd: std::path::PathBuf) {
    let w = smooth_kit::Window::new(app, "tasks", "Task Manager", "pulse_square", 1080, 760);
    w.win.present();
}
