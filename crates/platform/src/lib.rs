//! Everything the shell asks of GNOME and Linux, one module per feature.
//!
//! Slow or blocking calls run on worker threads and report back through a `Post` closure.
//! Nothing here knows about the interface.
pub mod access;
pub mod agents;
pub mod apps;
pub mod audio;
pub mod bus;
pub mod clipboard;
pub mod files;
pub mod image;
pub mod keys;
pub mod layout;
pub mod media;
pub mod net;
pub mod notify;
pub mod power;
pub mod privacy;
pub mod sqlite;
pub mod stats;
pub mod taskbar;
pub mod theme;
pub mod tray;
pub mod util;
pub mod vk;
pub mod wallpaper;
pub mod web;
pub mod wins;

use std::sync::Arc;

/// How a worker thread reports back.
pub type Post<T> = Arc<dyn Fn(T) + Send + Sync>;

pub use smooth_bridge as bridge;
pub use smooth_bridge::{Error, Result};
