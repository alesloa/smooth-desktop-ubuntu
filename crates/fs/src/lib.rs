//! What a file manager does, without its window. Whatever waits for a disk runs on a thread and is told to stop by a
//! `Cancel`; what says so in its first line belongs to the main thread.

// Folders and what is in them.
pub mod drives;
pub mod entry;
pub mod listing;
pub mod location;
pub mod places;
pub mod prefs;
pub mod trash;
// Changing files.
pub mod ops;
pub mod undo;
// Archives that open like folders.
pub mod archive;
// Finding, and learning about files.
pub mod batch;
pub mod checksum;
pub mod info;
pub mod search;
// How files look, and what opens them.
pub mod clip;
pub mod icons;
pub mod open;
pub mod preview;
pub mod share;
pub mod thumbs;

pub use entry::Entry;
pub use location::Location;
pub use smooth_kit::task::Cancel;
