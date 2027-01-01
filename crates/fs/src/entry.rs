//! One thing in a folder, with what the list shows of it.
use crate::ops::sys;
use smooth_kit::gio::{self, prelude::*};
use std::collections::HashSet;
use std::ffi::OsString;
use std::io::Read;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    /// Where it is. In an archive: the archive and the path inside, which is no file on the disk. In the trash: the file there.
    pub path: PathBuf,
    /// As it is shown, also if the name is no valid text.
    pub name: String,
    /// Opens as a folder. Links to folders do.
    pub folder: bool,
    /// Where a link leads.
    pub link: Option<PathBuf>,
    pub broken: bool,
    /// Of a folder: 0 here, see `info::measure`.
    pub size: u64,
    /// Seconds since 1970, 0 if nobody knows.
    pub modified: i64,
    pub created: i64,
    pub accessed: i64,
    pub mode: u32,
    pub uid: u32,
    pub gid: u32,
    pub hidden: bool,
    /// `inode/directory` for folders.
    pub mime: Arc<str>,
    /// In the trash: where it was, and when it went.
    pub origin: Option<PathBuf>,
    pub deleted: i64,
    /// In an archive: the path inside.
    pub inside: Option<String>,
}

pub const FOLDER: &str = "inode/directory";
/// What the name of a file says if it says nothing.
pub const UNKNOWN: &str = "application/octet-stream";
/// A file with nothing in it, whose name says nothing either.
pub const EMPTY: &str = "application/x-zerosize";

impl Entry {
    /// Asks the disk.
    pub fn read(path: &Path) -> std::io::Result<Entry> {
        let mut e = Entry::of(path.into(), std::fs::symlink_metadata(path)?);
        e.sniff();
        if let (false, Some(dir), Some(name)) = (e.hidden, path.parent(), path.file_name()) {
            e.hidden = hidden_in(dir).contains(name);
        }
        Ok(e)
    }
    /// From what the disk has said already; only links are followed.
    pub(crate) fn of(path: PathBuf, own: std::fs::Metadata) -> Entry {
        let link = own.is_symlink().then(|| std::fs::read_link(&path).unwrap_or_default());
        let target = if link.is_some() { std::fs::metadata(&path).ok() } else { None };
        let broken = link.is_some() && target.is_none();
        let m = target.unwrap_or(own);
        let name = path.file_name().map_or_else(|| "/".into(), |n| n.to_string_lossy().into_owned());
        let time = |t: std::io::Result<std::time::SystemTime>| t.ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64);
        let kind = m.file_type();
        let special = match () {
            _ if kind.is_symlink() => Some("inode/symlink"),
            _ if kind.is_fifo() => Some("inode/fifo"),
            _ if kind.is_socket() => Some("inode/socket"),
            _ if kind.is_char_device() => Some("inode/chardevice"),
            _ if kind.is_block_device() => Some("inode/blockdevice"),
            _ => None,
        };
        Entry {
            folder: m.is_dir(),
            size: if m.is_dir() { 0 } else { m.len() },
            modified: m.mtime(),
            created: time(m.created()),
            accessed: m.atime(),
            mode: m.mode(),
            uid: m.uid(),
            gid: m.gid(),
            hidden: name.starts_with('.') || name.ends_with('~'),
            mime: special.map_or_else(|| mime(&name, m.is_dir()), Into::into),
            path,
            name,
            link,
            broken,
            ..Entry::default()
        }
    }
    /// Looks into the file if its name says nothing about its type.
    pub(crate) fn sniff(&mut self) {
        if &*self.mime != UNKNOWN {
            return;
        }
        if self.size == 0 {
            self.mime = EMPTY.into();
            return;
        }
        let mut head = vec![];
        let file = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK | libc::O_NOATIME).open(&self.path);
        // Only the owner may leave the time of access alone.
        let file = file.or_else(|_| std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(&self.path));
        if file.and_then(|f| f.take(4096).read_to_end(&mut head)).is_ok_and(|n| n > 0) {
            self.mime = gio::content_type_guess(Some(self.name.as_str()), Some(&head[..])).0.as_str().into();
        }
    }
    /// `jpg`, in small letters. Empty for folders and names without one.
    pub fn ending(&self) -> String {
        if self.folder {
            String::new()
        } else {
            Path::new(&self.name).extension().map_or(String::new(), |e| e.to_string_lossy().to_lowercase())
        }
    }
    /// The place it opens as, if it is a folder: on the disk, in an archive, or an address in the network.
    pub fn place(&self) -> Option<crate::Location> {
        use crate::Location;
        if !self.folder {
            return None;
        }
        if let Some(inside) = &self.inside {
            // The path is that of the archive with the path inside behind it.
            let file = self.path.ancestors().nth(Path::new(inside).components().count())?;
            return Some(Location::Archive { file: file.into(), inside: inside.trim_matches('/').into() });
        }
        match self.path.to_str().filter(|p| is_address(p)) {
            Some(uri) => Some(Location::Uri(uri.into())),
            None => Some(Location::Folder(self.path.clone())),
        }
    }
}

/// `smb://nas` is an address, `/home` and `a://b` in a folder are not.
pub(crate) fn is_address(path: &str) -> bool {
    path.split_once("://").is_some_and(|(s, _)| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b)))
}

/// For GIO: an `Entry` in the network has its address in place of a path.
pub(crate) fn file(path: &Path) -> gio::File {
    match path.to_str().filter(|p| is_address(p)) {
        Some(uri) => gio::File::for_uri(uri),
        None => gio::File::for_path(path),
    }
}
pub(crate) fn path_of(f: &gio::File) -> PathBuf {
    f.path().unwrap_or_else(|| f.uri().as_str().into())
}

/// The type of a file by its name alone, which needs no disk.
pub fn mime(name: &str, folder: bool) -> Arc<str> {
    if folder {
        return FOLDER.into();
    }
    gio::content_type_guess(Some(name), None::<&[u8]>).0.as_str().into()
}

/// The names that the file `.hidden` of a folder hides, as GNOME has it.
pub(crate) fn hidden_in(dir: &Path) -> HashSet<OsString> {
    let Ok(f) = sys::open_file(&dir.join(".hidden")) else { return HashSet::new() };
    let mut text = vec![];
    let _ = f.take(1 << 20).read_to_end(&mut text);
    text.split(|b| *b == b'\n').filter(|l| !l.is_empty()).map(|l| OsString::from_vec(l.to_vec())).collect()
}

/// A number no other test has: two that run at once can have chosen the same name for their folder.
#[cfg(test)]
pub(crate) fn mine() -> String {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    format!("{}-{}", std::process::id(), NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
}
/// An empty folder for a test.
#[cfg(test)]
pub(crate) fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("smooth-fs-{name}-{}", mine()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}
/// Does it on a thread, and is not patient.
#[cfg(test)]
pub(crate) fn soon<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || tx.send(f()));
    rx.recv_timeout(std::time::Duration::from_secs(5)).expect("it waits for ever")
}
#[cfg(test)]
pub(crate) fn pipe(at: PathBuf) -> PathBuf {
    let p = std::ffi::CString::new(std::os::unix::ffi::OsStrExt::as_bytes(at.as_os_str())).unwrap();
    // SAFETY: a path that ends with a zero.
    assert_eq!(unsafe { libc::mkfifo(p.as_ptr(), 0o600) }, 0);
    at
}
/// For tests of what belongs to the main thread: they run one after the other, and `wait` runs the main loop until
/// something is so, or for three seconds.
#[cfg(test)]
pub(crate) fn main_loop(f: impl FnOnce(&dyn Fn(&dyn Fn() -> bool) -> bool)) {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let ctx = smooth_kit::glib::MainContext::default();
    let _mine = ctx.acquire().unwrap();
    f(&|done| {
        let t = std::time::Instant::now();
        while !done() && t.elapsed().as_secs() < 3 {
            ctx.iteration(false);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        done()
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Location;

    #[test]
    fn a_pipe_holds_nobody_up() {
        let d = scratch("pipes");
        pipe(d.join(".hidden"));
        std::fs::write(d.join("a.txt"), "a").unwrap();
        let p = d.join("a.txt");
        assert!(!soon(move || Entry::read(&p)).unwrap().hidden);
        let p = pipe(d.join("a.zip"));
        assert!(soon(move || crate::archive::list(&p, "", None, &crate::Cancel::default())).is_err());
        let p = pipe(d.join("a.iso"));
        assert!(soon(move || crate::checksum::sum(&p, crate::checksum::Kind::Md5, &crate::Cancel::default(), &mut |_| {})).is_err());
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn types_come_from_names_and_from_content_where_the_name_says_nothing() {
        let d = crate::entry::scratch("entry");
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0";
        for (name, data, is) in [
            ("a.jpg", &b""[..], "image/jpeg"),
            ("photo", png, "image/png"),
            ("notes", b"just a text\n", "text/plain"),
            ("void", b"", EMPTY),
            ("run", b"#!/bin/sh\necho\n", "application/x-shellscript"),
        ] {
            std::fs::write(d.join(name), data).unwrap();
            assert_eq!(&*Entry::read(&d.join(name)).unwrap().mime, is, "{name}");
        }
        assert_eq!(&*Entry::read(&d).unwrap().mime, FOLDER);
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn links_hidden_names_and_odd_names() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        let d = crate::entry::scratch("links");
        std::fs::create_dir(d.join("real")).unwrap();
        std::fs::write(d.join(".hidden"), "secret\n\nreal").unwrap();
        std::fs::write(d.join("secret"), "x").unwrap();
        std::os::unix::fs::symlink("real", d.join("to folder")).unwrap();
        std::os::unix::fs::symlink("nowhere", d.join("dead")).unwrap();
        let odd = d.join(OsStr::from_bytes(b"bad\xff.txt"));
        std::fs::write(&odd, "x").unwrap();
        let get = |n: &str| Entry::read(&d.join(n)).unwrap();
        let l = get("to folder");
        assert!(l.folder && !l.broken && l.link == Some("real".into()) && !l.hidden);
        let l = get("dead");
        assert!(l.broken && !l.folder && &*l.mime == "inode/symlink");
        assert!(get("secret").hidden && get("real").hidden && get(".hidden").hidden);
        let o = Entry::read(&odd).unwrap();
        assert_eq!((o.name.as_str(), &o.path, o.ending().as_str()), ("bad\u{fffd}.txt", &odd, "txt"));
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn a_folder_knows_the_place_it_opens() {
        let e = |path: &str, inside: Option<&str>| Entry { path: path.into(), folder: true, inside: inside.map(Into::into), ..Entry::default() };
        assert_eq!(e("/a/b", None).place(), Some(Location::Folder("/a/b".into())));
        assert_eq!(e("/a/b.zip/c/d", Some("c/d")).place(), Some(Location::Archive { file: "/a/b.zip".into(), inside: "c/d".into() }));
        assert_eq!(e("smb://nas/photos", None).place(), Some(Location::Uri("smb://nas/photos".into())));
        assert_eq!(Entry { folder: false, ..e("/a", None) }.place(), None);
    }
}
