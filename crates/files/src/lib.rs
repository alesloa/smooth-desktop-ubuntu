//! The file manager. Its parts do not know each other: each gets a `Host`, asks it where the window is, and tells it what
//! the user wants. The window puts them together and carries the commands out.
mod drops;
pub mod extras;
#[cfg(test)]
mod home;
pub mod host;
pub mod labels;
mod packed;
// The window: tabs, tools, address, status, two sides, keys, and what commands do.
pub mod window;
// The files of a folder.
pub mod view;
// Beside them.
pub mod details;
pub mod pages;
pub mod side;
// The look into a file, and the picture beside the pointer.
pub mod look;
// Menus, and the windows for choosing an app and for the settings.
pub mod chooser;
pub mod menu;
mod newlink;
pub mod settings;
// Windows about work: progress and questions, many names at once, properties, sums.
pub mod jobs;
pub mod props;
pub mod rename;
pub mod sums;

pub use host::{Cmd, Host, How};
