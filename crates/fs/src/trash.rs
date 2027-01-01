//! The trash of the desktop, on all drives, as <https://specifications.freedesktop.org/trash-spec/latest/> has it.
use crate::{drives, Cancel, Entry};
use smooth_kit::glib;
use std::ffi::OsStr;
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// One trash folder, and the folder its paths begin in: `None` in the home folder, where they are whole.
struct Can {
    dir: PathBuf,
    top: Option<PathBuf>,
}
fn home() -> Can {
    Can { dir: glib::user_data_dir().join("Trash"), top: None }
}
/// Those of the drives. Asks them, so never on the main thread.
fn far() -> Vec<Can> {
    drives::tops().into_iter().flat_map(|top| of_drive(&top).into_iter().map(move |dir| Can { dir, top: Some(top.clone()) })).collect()
}
/// The trash folders of a drive that are ours, and are what they seem. Somebody else can have prepared the drive: with a
/// link in the place of `files`, emptying the trash would delete what the link leads to.
pub(crate) fn of_drive(top: &Path) -> Vec<PathBuf> {
    // SAFETY: always works.
    let me = unsafe { libc::getuid() };
    let shared = top.join(".Trash");
    // As the standard wants it: nobody else can have put a link there.
    let good = shared.symlink_metadata().is_ok_and(|m| m.is_dir() && m.mode() & 0o1000 != 0);
    let ours = |d: &PathBuf| d.symlink_metadata().is_ok_and(|m| m.is_dir() && m.uid() == me);
    let leads_away = |d: &PathBuf| ["files", "info", "expunged"].iter().any(|n| d.join(n).is_symlink());
    [good.then(|| shared.join(me.to_string())), Some(top.join(format!(".Trash-{me}")))].into_iter().flatten().filter(|d| ours(d) && !leads_away(d)).collect()
}
/// Whether this is a place on the drive, also when the links on the way are followed.
fn stays(p: &Path, top: &Path) -> bool {
    let real = p.ancestors().skip(1).find_map(|d| d.canonicalize().ok());
    real.zip(top.canonicalize().ok()).is_some_and(|(p, top)| p.starts_with(top))
}

/// Everything in it, with `origin` and `deleted`. On a thread.
pub fn list(stop: &Cancel) -> Vec<Entry> {
    let mut all = vec![];
    each(stop, &mut |e| all.push(e));
    all
}
pub(crate) fn each(stop: &Cancel, one: &mut dyn FnMut(Entry)) {
    look_into(&home(), stop, one);
    let mut empty = true;
    for can in far() {
        look_into(&can, stop, &mut |e| {
            empty = false;
            one(e)
        });
    }
    if !stop.is() {
        FAR_EMPTY.store(empty, Relaxed);
    }
}
fn look_into(can: &Can, stop: &Cancel, one: &mut dyn FnMut(Entry)) {
    let Ok(files) = std::fs::read_dir(can.dir.join("files")) else { return };
    for f in files.flatten() {
        if stop.is() {
            return;
        }
        let Ok(m) = f.metadata() else { continue };
        let mut e = Entry::of(f.path(), m);
        e.hidden = false;
        let mut info = f.file_name();
        info.push(".trashinfo");
        let note = note(&can.dir.join("info").join(info)).and_then(|t| parse(&t, can.top.as_deref()));
        if let Some((origin, deleted)) = note.filter(|(p, _)| can.top.as_ref().is_none_or(|t| stays(p, t))) {
            if let Some(n) = origin.file_name() {
                e.name = n.to_string_lossy().into_owned();
            }
            // The file in the trash can have another name, and so another ending.
            if !e.folder && e.link.is_none() {
                e.mime = crate::entry::mime(&e.name, false);
            }
            (e.origin, e.deleted) = (Some(origin), deleted);
        }
        e.sniff();
        one(e);
    }
}
fn note(at: &Path) -> Option<Vec<u8>> {
    let mut text = vec![];
    crate::ops::sys::open_file(at).ok()?.take(1 << 20).read_to_end(&mut text).ok()?;
    Some(text)
}
/// The path and the day out of a `.trashinfo`.
fn parse(text: &[u8], top: Option<&Path>) -> Option<(PathBuf, i64)> {
    let value = |key: &[u8]| text.split(|b| *b == b'\n').find_map(|l| l.strip_prefix(key)).map(<[u8]>::trim_ascii_end);
    let path = percent(value(b"Path=")?);
    let path = Path::new(OsStr::from_bytes(&path));
    let origin = match top {
        // Nobody may bring a file to a place outside of its drive that way.
        Some(top) if path.is_relative() && !path.components().any(|c| c == std::path::Component::ParentDir) => top.join(path),
        _ => path.is_absolute().then(|| path.to_path_buf())?,
    };
    let day = value(b"DeletionDate=").and_then(|d| std::str::from_utf8(d).ok());
    let day = day.and_then(|d| glib::DateTime::from_iso8601(d, Some(&glib::TimeZone::local())).ok()).map_or(0, |d| d.to_unix());
    Some((origin, day))
}
fn percent(s: &[u8]) -> Vec<u8> {
    let hex = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    let (mut v, mut i) = (Vec::with_capacity(s.len()), 0);
    while i < s.len() {
        match (s[i], s.get(i + 1).copied().and_then(hex), s.get(i + 2).copied().and_then(hex)) {
            (b'%', Some(a), Some(b)) => {
                v.push(a << 4 | b);
                i += 3;
            }
            (b, ..) => {
                v.push(b);
                i += 1;
            }
        }
    }
    v
}

/// Whether the drives had nothing in their trash when somebody last looked.
static FAR_EMPTY: AtomicBool = AtomicBool::new(true);
static LOOKING: AtomicBool = AtomicBool::new(false);

/// Quick, for the sign in the side pane. Drives are not waited for: what they have is known the next time.
pub fn is_empty() -> bool {
    let empty = |can: &Can| std::fs::read_dir(can.dir.join("files")).map_or(true, |mut d| d.next().is_none());
    if !LOOKING.swap(true, Relaxed) {
        std::thread::spawn(move || {
            FAR_EMPTY.store(far().iter().all(empty), Relaxed);
            LOOKING.store(false, Relaxed);
        });
    }
    empty(&home()) && FAR_EMPTY.load(Relaxed)
}
/// The folders to listen to for changes: the one of the home folder, which is made if it is missing, and those of drives
/// that are there without asking a far one.
pub(crate) fn near() -> Vec<PathBuf> {
    let files = home().dir.join("files");
    let _ = std::fs::create_dir_all(&files);
    let mut all = vec![files];
    // SAFETY: always works.
    let me = unsafe { libc::getuid() };
    all.extend(drives::tops().into_iter().filter(|t| !drives::is_far(t)).flat_map(|t| [t.join(format!(".Trash/{me}/files")), t.join(format!(".Trash-{me}/files"))]).filter(|d| d.is_dir()));
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_things_were_and_when_they_went() {
        let text = b"[Trash Info]\nPath=/home/user/My%20files/%D0%AF.txt\nDeletionDate=2026-07-15T10:20:30\n";
        let (p, day) = parse(text, None).unwrap();
        assert_eq!(p, Path::new("/home/user/My files/Я.txt"));
        assert_eq!(glib::DateTime::from_unix_local(day).unwrap().format("%F %T").unwrap(), "2026-07-15 10:20:30");
        assert_eq!(parse(b"Path=a/b%zz%", Some(Path::new("/media/stick"))).unwrap(), ("/media/stick/a/b%zz%".into(), 0));
        assert_eq!(parse(b"Path=../../etc/x", Some(Path::new("/media/stick"))), None);
        assert_eq!(parse(b"Path=a", None), None);
        assert_eq!(parse(b"nothing", None), None);
    }
    #[test]
    fn a_trash_that_somebody_has_prepared() {
        let d = crate::entry::scratch("trash-prepared");
        let (can, own) = (Can { dir: d.join("stick/.Trash-1000"), top: Some(d.join("stick")) }, d.join("own"));
        for p in [&can.dir.join("files"), &can.dir.join("info"), &own] {
            std::fs::create_dir_all(p).unwrap();
        }
        // Back to where it was would be a place that is not on the drive.
        std::os::unix::fs::symlink(&own, d.join("stick/way")).unwrap();
        std::fs::write(can.dir.join("files/a"), "text").unwrap();
        std::fs::write(can.dir.join("info/a.trashinfo"), "[Trash Info]\nPath=way/a\n").unwrap();
        std::fs::write(can.dir.join("files/b"), "text").unwrap();
        std::fs::write(can.dir.join("files/c"), "text").unwrap();
        std::fs::write(can.dir.join("info/c.trashinfo"), format!("[Trash Info]\nPath={}/c\n", own.display())).unwrap();
        crate::entry::pipe(can.dir.join("info/b.trashinfo"));
        let all = crate::entry::soon(move || {
            let mut all = vec![];
            look_into(&can, &Cancel::default(), &mut |e| all.push(e));
            all
        });
        assert_eq!(all.iter().map(|e| e.origin.clone()).collect::<Vec<_>>(), [None, None, None]);
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn a_trash_folder_is_listed_with_the_old_names() {
        let d = crate::entry::scratch("trash");
        let can = Can { dir: d.join(".Trash-1000"), top: Some(d.clone()) };
        for p in ["files/sub", "info"] {
            std::fs::create_dir_all(can.dir.join(p)).unwrap();
        }
        std::fs::write(can.dir.join("files/a.2"), "text").unwrap();
        std::fs::write(can.dir.join("info/a.2.trashinfo"), "[Trash Info]\nPath=my/a.txt\nDeletionDate=2026-07-15T10:20:30\n").unwrap();
        let mut all = vec![];
        look_into(&can, &Cancel::default(), &mut |e| all.push(e));
        all.sort_by(|a, b| a.name.cmp(&b.name));
        assert_eq!(all.len(), 2);
        assert_eq!((all[0].name.as_str(), all[0].origin.clone(), &*all[0].mime), ("a.txt", Some(d.join("my/a.txt")), "text/plain"));
        assert!(all[0].deleted > 0 && all[1].folder && all[1].origin.is_none() && all[1].name == "sub");
        std::fs::remove_dir_all(d).unwrap();
    }
}
