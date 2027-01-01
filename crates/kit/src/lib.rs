//! What the windows of the apps are made of. Every app of Smooth looks the same because all of them take it from here:
//! the title bar, the colours, the icons, menus, questions and the way things move.
//!
//! An app is `kit::run("io.github.alesloa.Smooth.Files", |app, args| ...)`. Everything here belongs to the main thread,
//! except for `fmt`, `store`, `task::Cancel` and the texts.
pub mod anim;
pub mod dialog;
pub mod fmt;
pub mod icon;
mod icons;
pub mod lang;
pub mod menu;
pub mod store;
pub mod task;
pub mod theme;
pub mod window;

pub use async_channel;
pub use gtk;
pub use gtk::{cairo, gdk, gio, glib, graphene, gsk, pango};
pub use lang::{lang, Lang};
pub use theme::{pal, Color, Pal};
pub use window::Window;

use gtk::prelude::*;

/// Runs an app that is there once: starting it again hands the arguments to the one that is running. `open` gets the
/// arguments without the name of the program and the folder they were given in, every time somebody starts it.
pub fn run(id: &str, open: impl Fn(&gtk::Application, Vec<String>, std::path::PathBuf) + 'static) -> glib::ExitCode {
    // A test has its own data folder, and must not reach the app somebody is using.
    let mut flags = gio::ApplicationFlags::HANDLES_COMMAND_LINE;
    if std::env::var_os("SMOOTH_HOME").is_some() {
        flags |= gio::ApplicationFlags::NON_UNIQUE;
    }
    let app = gtk::Application::builder().application_id(id).flags(flags).build();
    app.connect_startup(|_| start());
    app.connect_command_line(move |app, line| {
        let args = line.arguments().into_iter().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
        open(app, args, line.cwd().unwrap_or_default());
        glib::ExitCode::SUCCESS
    });
    app.run()
}

/// The typefaces and the looks. `run` does it; examples and tests that open a window without `run` call it after `gtk::init`.
pub fn start() {
    smooth_compose::fonts::load();
    icon::load();
    theme::start();
}
