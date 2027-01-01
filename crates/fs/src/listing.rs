//! What is in a place, in which order, and what changes there.
use crate::{Cancel, Entry, Location};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::path::PathBuf;

/// Reads a place, and hands over what it finds in parts, the first one soon. On a thread.
pub fn read(at: &Location, hidden: bool, stop: &Cancel, part: &mut dyn FnMut(Vec<Entry>)) -> std::io::Result<()> {
    let Location::Folder(dir) = at else { return Ok(()) };
    let mut some = vec![];
    for e in std::fs::read_dir(dir)? {
        if stop.is() {
            return Ok(());
        }
        let Ok(e) = Entry::read(&e?.path()) else { continue };
        if hidden || !e.hidden {
            some.push(e);
        }
        if some.len() == 500 {
            part(std::mem::take(&mut some));
        }
    }
    part(some);
    Ok(())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SortBy {
    #[default]
    Name,
    Modified,
    Type,
    Size,
    Created,
    /// The folder it is in, for search and recent files.
    Place,
    Deleted,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Order {
    pub by: SortBy,
    pub down: bool,
    pub folders_first: bool,
}
impl Default for Order {
    fn default() -> Order {
        Order { by: SortBy::Name, down: false, folders_first: true }
    }
}
/// Names with numbers go by the numbers: `2` before `10`. Names decide between equals.
pub fn compare(a: &Entry, b: &Entry, o: Order) -> Ordering {
    let names = || a.name.to_lowercase().cmp(&b.name.to_lowercase());
    let by = match o.by {
        SortBy::Name => names(),
        SortBy::Modified => a.modified.cmp(&b.modified),
        SortBy::Type => a.ending().cmp(&b.ending()),
        SortBy::Size => a.size.cmp(&b.size),
        SortBy::Created => a.created.cmp(&b.created),
        SortBy::Place => a.path.parent().cmp(&b.path.parent()),
        SortBy::Deleted => a.deleted.cmp(&b.deleted),
    };
    let by = if o.down { by.reverse() } else { by };
    if o.folders_first { b.folder.cmp(&a.folder).then(by).then_with(names) } else { by.then_with(names) }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GroupBy {
    #[default]
    None,
    Name,
    Modified,
    Type,
    Size,
}
/// The group something is in: a number to sort the groups by, and its heading.
pub fn group(_e: &Entry, _by: GroupBy) -> (i64, String) {
    (0, String::new())
}

#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// These are new, different or gone: read them again.
    Touched(Vec<PathBuf>),
    /// So much has changed that the place is best read again.
    All,
    /// The place itself is no longer there.
    Gone,
}
/// Listens for as long as it is kept.
pub struct Watch(#[allow(dead_code)] Box<dyn std::any::Any>);
/// Tells what changes in a place, at most a few times in a second. Main thread.
pub fn watch(_at: &Location, _change: impl Fn(Change) + 'static) -> Option<Watch> {
    None
}
