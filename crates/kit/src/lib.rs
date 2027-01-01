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
        let cwd = line.cwd().unwrap_or_default();
        let args = line.arguments().into_iter().skip(1).map(|a| word(a, &cwd)).collect();
        open(app, args, cwd);
        glib::ExitCode::SUCCESS
    });
    app.run()
}

/// An argument as text. The name of a file can be one that is no text, and then it comes as an address.
fn word(a: std::ffi::OsString, cwd: &std::path::Path) -> String {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    let a = match a.into_string() {
        Ok(s) => return s,
        Err(a) => a.into_vec(),
    };
    // `--select=FILE`
    let from = a.iter().position(|b| *b == b'=').filter(|_| a.starts_with(b"--")).map_or(0, |n| n + 1);
    let (option, file) = a.split_at(from);
    let file = std::ffi::OsStr::from_bytes(file);
    let address = glib::filename_to_uri(cwd.join(file), None).map_or_else(|_| file.to_string_lossy().into_owned(), Into::into);
    String::from_utf8_lossy(option).into_owned() + &address
}
#[cfg(test)]
#[test]
fn names_that_are_no_text_are_not_lost() {
    use std::os::unix::ffi::OsStringExt;
    let word = |a: &[u8]| word(std::ffi::OsString::from_vec(a.into()), std::path::Path::new("/home/user"));
    assert_eq!(word("--select=/a/я".as_bytes()), "--select=/a/я");
    assert_eq!(word(b"a b\xff.txt"), "file:///home/user/a%20b%FF.txt");
    assert_eq!(word(b"/x=\xff"), "file:///x=%FF");
    assert_eq!(word(b"--select=/x\xff"), "--select=file:///x%FF");
}

/// The typefaces and the looks. `run` does it; examples and tests that open a window without `run` call it after `gtk::init`.
pub fn start() {
    smooth_compose::fonts::load();
    icon::load();
    theme::start();
}
