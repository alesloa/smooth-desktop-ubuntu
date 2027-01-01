//! What is in a place, in which order, and what changes there.
mod group;
mod natural;
mod watch;

pub use group::group;
pub use natural::names;
pub use watch::{watch, Change, Watch};

use crate::{archive, entry, Cancel, Entry, Location};
use serde::{Deserialize, Serialize};
use smooth_kit::gio::{self, prelude::*};
use smooth_kit::{glib, t};
use std::cmp::Ordering;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Reads a place, and hands over what it finds in parts, the first one soon. On a thread.
pub fn read(at: &Location, hidden: bool, stop: &Cancel, part: &mut dyn FnMut(Vec<Entry>)) -> Result<()> {
    let mut parts = Parts { some: vec![], full: 100, since: Instant::now(), wait: Duration::from_millis(25), to: part };
    match at {
        Location::Home | Location::Computer => {}
        Location::Folder(dir) => folder(dir, hidden, stop, &mut parts)?,
        Location::Trash => crate::trash::each(stop, &mut |e| parts.add(e)),
        Location::Recent => recent(stop, &mut parts),
        Location::Archive { file, inside } => {
            let all = archive::list(file, inside, None, stop).map_err(|e| match e {
                archive::Error::Password { .. } => Error::new(ErrorKind::PermissionDenied, t!("Архив защищён паролем.", "This archive has a password.", de: "Dieses Archiv hat ein Kennwort.", es: "Este archivo tiene contraseña.", fr: "Cette archive a un mot de passe.", pl: "To archiwum ma hasło.")),
                archive::Error::Stopped => ErrorKind::Interrupted.into(),
                archive::Error::Other(why) => Error::other(why),
            })?;
            all.into_iter().filter(|e| hidden || !e.hidden).for_each(|e| parts.add(e));
        }
        Location::Search(q) => crate::search::run(q, hidden, stop, parts.to),
        Location::Uri(uri) => address(uri, hidden, stop, &mut parts)?,
    }
    if !stop.is() {
        parts.hand_over();
    }
    Ok(())
}

/// Gathers entries: few at first, so that there is something to see at once, then more and more at a time.
struct Parts<'a> {
    some: Vec<Entry>,
    full: usize,
    since: Instant,
    wait: Duration,
    to: &'a mut dyn FnMut(Vec<Entry>),
}
impl Parts<'_> {
    fn add(&mut self, e: Entry) {
        self.some.push(e);
        if self.some.len() >= self.full || self.since.elapsed() >= self.wait {
            self.hand_over();
            self.full = (self.full * 2).min(8000);
            self.wait = Duration::from_millis(150);
        }
    }
    fn hand_over(&mut self) {
        if !self.some.is_empty() {
            (self.to)(std::mem::take(&mut self.some));
        }
        self.since = Instant::now();
    }
}

/// How long a whole folder may take to look into files whose names say nothing.
const SNIFF: Duration = Duration::from_millis(150);

fn folder(dir: &Path, hidden: bool, stop: &Cancel, parts: &mut Parts) -> Result<()> {
    let all = std::fs::read_dir(dir)?;
    let secret = entry::hidden_in(dir);
    let mut sniff = if crate::drives::is_far(dir) { Duration::ZERO } else { SNIFF };
    for f in all {
        if stop.is() {
            return Ok(());
        }
        // One that is gone again, or that the disk cannot read, leaves the others alone.
        let Ok(f) = f else { continue };
        let secret = !secret.is_empty() && secret.contains(&f.file_name());
        if secret && !hidden {
            continue;
        }
        let Ok(m) = f.metadata() else { continue };
        let mut e = Entry::of(f.path(), m);
        e.hidden |= secret;
        if e.hidden && !hidden {
            continue;
        }
        if &*e.mime == entry::UNKNOWN && !sniff.is_zero() {
            let t = Instant::now();
            e.sniff();
            sniff = sniff.saturating_sub(t.elapsed());
        }
        parts.add(e);
    }
    Ok(())
}

/// The list all GTK programs share, the newest first.
fn recent(stop: &Cancel, parts: &mut Parts) {
    let mut list = glib::BookmarkFile::new();
    if list.load_from_file(recent_file()).is_err() {
        return;
    }
    let when = |t: std::result::Result<glib::DateTime, glib::Error>| t.map_or(0, |t| t.to_unix());
    let mut all: Vec<(i64, glib::GString)> =
        list.uris().into_iter().filter(|u| u.starts_with("file:") && !private(&list, u)).map(|u| (when(list.modified_date_time(&u)).max(when(list.visited_date_time(&u))), u)).collect();
    all.sort_by(|a, b| b.cmp(a));
    for (used, uri) in all {
        if stop.is() {
            return;
        }
        let Some(mut e) = glib::filename_from_uri(&uri).ok().and_then(|(p, _)| Entry::read(&p).ok()) else { continue };
        // Its own date matters less here, and the groups say `Today` for what was used today.
        (e.accessed, e.modified) = (used, used);
        parts.add(e);
    }
}
/// Programs can ask for a file to be shown nowhere else. The safe call panics for all other files while debugging.
fn private(list: &glib::BookmarkFile, uri: &str) -> bool {
    use glib::translate::ToGlibPtr;
    let list: *const glib::ffi::GBookmarkFile = list.to_glib_none().0;
    // SAFETY: both live as long as the call, which only reads the list, and allows that nobody asks for the error.
    unsafe { glib::ffi::g_bookmark_file_get_is_private(list.cast_mut(), uri.to_glib_none().0, std::ptr::null_mut()) != 0 }
}
pub(crate) fn recent_file() -> PathBuf {
    glib::user_data_dir().join("recently-used.xbel")
}

/// A place only GIO knows. What is in there has an address instead of a path, if the disk cannot show it.
fn address(uri: &str, hidden: bool, stop: &Cancel, parts: &mut Parts) -> Result<()> {
    let dir = gio::File::for_uri(uri);
    if let Some(p) = dir.path().filter(|p| p.is_dir()) {
        return folder(&p, hidden, stop, parts);
    }
    let io = |e: glib::Error| {
        let kind = match e.kind::<gio::IOErrorEnum>() {
            Some(gio::IOErrorEnum::NotMounted) => ErrorKind::NotConnected,
            Some(gio::IOErrorEnum::NotFound) => ErrorKind::NotFound,
            Some(gio::IOErrorEnum::PermissionDenied) => ErrorKind::PermissionDenied,
            _ => ErrorKind::Other,
        };
        Error::new(kind, e.message().to_string())
    };
    let all = dir.enumerate_children("standard::*,time::modified,time::created", gio::FileQueryInfoFlags::NONE, gio::Cancellable::NONE).map_err(io)?;
    while let Some(i) = all.next_file(gio::Cancellable::NONE).map_err(io)? {
        if stop.is() {
            return Ok(());
        }
        let mut e = info(&dir, &i);
        e.hidden = i.boolean("standard::is-hidden") || i.boolean("standard::is-backup");
        if hidden || !e.hidden {
            parts.add(e);
        }
    }
    Ok(())
}
fn info(dir: &gio::File, i: &gio::FileInfo) -> Entry {
    let at = match i.attribute_string("standard::target-uri") {
        Some(u) => gio::File::for_uri(&u),
        None => dir.child(i.name()),
    };
    let kind = i.file_type();
    let folder = matches!(kind, gio::FileType::Directory | gio::FileType::Mountable | gio::FileType::Shortcut);
    let time = |a: &str| if i.has_attribute(a) { i.attribute_uint64(a) as i64 } else { 0 };
    Entry {
        path: entry::path_of(&at),
        name: i.display_name().into(),
        folder,
        size: if folder || !i.has_attribute("standard::size") { 0 } else { i.size().max(0) as u64 },
        modified: time("time::modified"),
        created: time("time::created"),
        mime: if folder { entry::FOLDER.into() } else { i.content_type().map_or_else(|| entry::UNKNOWN.into(), |t| t.as_str().into()) },
        ..Entry::default()
    }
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
    let by = match o.by {
        SortBy::Name => names(&a.name, &b.name),
        SortBy::Modified => a.modified.cmp(&b.modified),
        SortBy::Type if a.mime == b.mime && a.ending() == b.ending() => Ordering::Equal,
        SortBy::Type => group::kind_key(a).cmp(&group::kind_key(b)),
        SortBy::Size => a.size.cmp(&b.size),
        SortBy::Created => a.created.cmp(&b.created),
        SortBy::Place => names(&folder_of(a), &folder_of(b)),
        SortBy::Deleted => a.deleted.cmp(&b.deleted),
    };
    let by = if o.down { by.reverse() } else { by };
    let first = if o.folders_first { b.folder.cmp(&a.folder) } else { Ordering::Equal };
    first.then(by).then_with(|| names(&a.name, &b.name)).then_with(|| a.path.cmp(&b.path))
}
fn folder_of(e: &Entry) -> std::borrow::Cow<'_, str> {
    e.origin.as_ref().unwrap_or(&e.path).parent().map(|p| p.to_string_lossy()).unwrap_or_default()
}
/// The same order for a whole folder at once, by groups if there are any. Much faster than `compare` for the types.
pub fn sort(all: &mut [Entry], o: Order, by: GroupBy) {
    if o.by == SortBy::Type {
        all.sort_by(|a, b| names(&a.name, &b.name).then_with(|| a.path.cmp(&b.path)));
        if o.down {
            all.sort_by_cached_key(|e| std::cmp::Reverse(group::kind_key(e)))
        } else {
            all.sort_by_cached_key(group::kind_key)
        }
        if o.folders_first {
            all.sort_by_key(|e| !e.folder);
        }
    } else {
        all.sort_by(|a, b| compare(a, b, o));
    }
    if by != GroupBy::None {
        all.sort_by_cached_key(|e| group::number(e, by));
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn all(at: &Location, hidden: bool) -> Vec<String> {
        let mut v = vec![];
        read(at, hidden, &Cancel::default(), &mut |p| v.extend(p)).unwrap();
        sort(&mut v, Order::default(), GroupBy::None);
        v.into_iter().map(|e| e.name).collect()
    }
    #[test]
    fn a_folder_is_read_without_what_is_hidden() {
        let d = crate::entry::scratch("read");
        for n in ["10.txt", "2.txt", ".dot", "old~", "secret"] {
            std::fs::write(d.join(n), n).unwrap();
        }
        std::fs::create_dir(d.join("zoo")).unwrap();
        std::fs::write(d.join(".hidden"), "secret\n").unwrap();
        let at = Location::Folder(d.clone());
        assert_eq!(all(&at, false), ["zoo", "2.txt", "10.txt"]);
        assert_eq!(all(&at, true), ["zoo", ".dot", ".hidden", "2.txt", "10.txt", "old~", "secret"]);
        std::fs::remove_dir_all(&d).unwrap();
        assert_eq!(read(&at, false, &Cancel::default(), &mut |_| ()).unwrap_err().kind(), ErrorKind::NotFound);
    }
    #[test]
    fn a_big_folder_shows_its_first_part_at_once() {
        let d = crate::entry::scratch("big");
        for i in 0..5000 {
            std::fs::write(d.join(format!("file {i}.txt")), "").unwrap();
        }
        let (t, mut first, mut parts, mut n) = (Instant::now(), None, 0, 0);
        read(&Location::Folder(d.clone()), false, &Cancel::default(), &mut |p| {
            first.get_or_insert_with(|| t.elapsed());
            parts += 1;
            n += p.len();
        })
        .unwrap();
        assert!(n == 5000 && parts < 20, "{n} in {parts} parts");
        assert!(first.unwrap() < Duration::from_millis(100), "{first:?}");
        let stop = Cancel::default();
        let mut n = 0;
        read(&Location::Folder(d.clone()), false, &stop, &mut |p| {
            n += p.len();
            stop.cancel();
        })
        .unwrap();
        assert!(n < 5000, "it stops when nobody waits any more");
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn orders() {
        let e = |name: &str, folder, size, modified| Entry { path: name.into(), name: name.into(), folder, size, modified, mime: entry::mime(name, folder), ..Entry::default() };
        let base = [e("b.txt", false, 3, 1), e("sub", true, 0, 2), e("a.txt", false, 3, 3), e("c.jpg", false, 1, 2)];
        let by = |by, down, folders_first| {
            let mut v = base.to_vec();
            let o = Order { by, down, folders_first };
            sort(&mut v, o, GroupBy::None);
            let mut w = base.to_vec();
            w.sort_by(|a, b| compare(a, b, o));
            assert_eq!(v, w, "both ways of sorting agree");
            v.into_iter().map(|e| e.name).collect::<Vec<_>>()
        };
        assert_eq!(by(SortBy::Name, false, true), ["sub", "a.txt", "b.txt", "c.jpg"]);
        assert_eq!(by(SortBy::Name, true, true), ["sub", "c.jpg", "b.txt", "a.txt"]);
        assert_eq!(by(SortBy::Name, false, false), ["a.txt", "b.txt", "c.jpg", "sub"]);
        assert_eq!(by(SortBy::Size, true, true), ["sub", "a.txt", "b.txt", "c.jpg"], "equal sizes go by name, also downwards");
        assert_eq!(by(SortBy::Modified, true, false), ["a.txt", "c.jpg", "sub", "b.txt"]);
        assert_eq!(by(SortBy::Type, false, true)[0], "sub");
        by(SortBy::Type, true, false);
    }
}
