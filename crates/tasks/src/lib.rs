//! The task manager. `data` and `sys` know nothing of the window; `model` makes rows of what they say, `app` is the window
//! with its tables, and `pages` are the pages that are no tables.

// What the computer does right now.
pub mod data;
// What it is told to do: services, autostart, rules, history, rights.
pub mod store;
pub mod suspect;
pub mod sys;
// The window.
pub mod app;
pub mod model;
pub mod pages;
pub mod tray;
