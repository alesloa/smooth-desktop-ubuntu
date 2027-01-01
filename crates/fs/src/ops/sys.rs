//! What the standard library has no call for: copying inside the kernel, renaming without replacing, attributes, holes.
use super::run::Fail;
use std::ffi::{CString, OsStr, OsString};
use std::fs::{File, Metadata};
use std::io::{self, Error};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};

pub(crate) fn c(p: &Path) -> io::Result<CString> {
    Ok(CString::new(p.as_os_str().as_bytes())?)
}
fn ok(r: impl Into<i64>) -> io::Result<i64> {
    let r = r.into();
    if r < 0 {
        Err(Error::last_os_error())
    } else {
        Ok(r)
    }
}
pub(crate) fn code(e: &Error) -> i32 {
    e.raw_os_error().unwrap_or(0)
}

/// A name for something half done, beside where it will be. It is short, because the real name can have the full length.
pub(crate) fn temp(dir: &Path) -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    dir.join(format!(".smooth-{}-{}-{now:x}.part", std::process::id(), NEXT.fetch_add(1, Relaxed)))
}
/// Takes half a file away again, unless it was finished.
pub(crate) struct Temp(pub PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        if !self.0.as_os_str().is_empty() {
            let _ = std::fs::remove_file(&self.0);
        }
    }
}
impl Temp {
    pub fn done(mut self) {
        self.0 = PathBuf::new();
    }
}

/// A folder gets another parent only if it can be written, because `..` in it changes. One of ours is opened for that, and
/// `f` tells where it is then.
pub(crate) fn opened<E>(p: &Path, no_rights: impl Fn(&E) -> bool, f: impl Fn() -> Result<PathBuf, E>) -> Result<PathBuf, E> {
    use std::os::unix::fs::PermissionsExt;
    let set = |p: &Path, mode| std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode));
    let e = match f() {
        Err(e) if no_rights(&e) => e,
        r => return r,
    };
    let closed = p.symlink_metadata().ok().filter(|m| m.is_dir() && m.uid() == unsafe { libc::geteuid() } && m.mode() & 0o200 == 0);
    let Some(mode) = closed.map(|m| m.mode() & 0o7777).filter(|m| set(p, m | 0o200).is_ok()) else { return Err(e) };
    let r = f();
    let _ = set(r.as_deref().unwrap_or(p), mode);
    r
}
/// Renames, and fails with `AlreadyExists` rather than replace something.
pub(crate) fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    opened(from, |e| code(e) == libc::EACCES, || rename_to_free(from, to).map(|_| to.into())).map(drop)
}
fn rename_to_free(from: &Path, to: &Path) -> io::Result<()> {
    let (a, b) = (c(from)?, c(to)?);
    let r = ok(unsafe { libc::renameat2(libc::AT_FDCWD, a.as_ptr(), libc::AT_FDCWD, b.as_ptr(), libc::RENAME_NOREPLACE) });
    match r {
        Err(e) if matches!(code(&e), libc::EINVAL | libc::ENOSYS | libc::ENOTSUP) => {}
        r => return r.map(drop),
    }
    // A file system that does not know this. A second name for a file is the same as far as others can see.
    let exists = || Error::from_raw_os_error(libc::EEXIST);
    if !from.symlink_metadata()?.is_dir() {
        match ok(unsafe { libc::linkat(libc::AT_FDCWD, a.as_ptr(), libc::AT_FDCWD, b.as_ptr(), 0) }) {
            Ok(_) => return std::fs::remove_file(from),
            Err(e) if code(&e) == libc::EEXIST => return Err(e),
            Err(_) => {}
        }
    }
    if to.symlink_metadata().is_ok() {
        return Err(exists());
    }
    std::fs::rename(from, to)
}

/// Opens a plain file for reading: no link, and nothing that would wait for somebody, such as a pipe.
pub(crate) fn open(path: &Path) -> io::Result<File> {
    std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC).open(path)
}
/// To read what has to be a file. Whoever opens a pipe the usual way waits until somebody writes into it.
pub(crate) fn open_file(path: &Path) -> io::Result<File> {
    let f = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(path)?;
    match f.metadata()? {
        m if m.is_file() => Ok(f),
        m => Err(Error::from_raw_os_error(if m.is_dir() { libc::EISDIR } else { libc::EINVAL })),
    }
}
/// A new file that nobody else can read until it has its rights.
pub(crate) fn create(path: &Path) -> io::Result<File> {
    std::fs::OpenOptions::new().write(true).read(true).create_new(true).mode(0o600).open(path)
}
pub(crate) fn mkdir(path: &Path, mode: u32) -> io::Result<()> {
    ok(unsafe { libc::mkdir(c(path)?.as_ptr(), mode) }).map(drop)
}
/// A pipe, a socket or a device like the old one.
pub(crate) fn special(path: &Path, m: &Metadata) -> io::Result<()> {
    ok(unsafe { libc::mknod(c(path)?.as_ptr(), m.mode() & libc::S_IFMT | 0o600, m.rdev()) }).map(drop)
}
/// Whether something in this folder may be made, renamed or removed.
pub(crate) fn may_change(dir: &Path) -> io::Result<()> {
    ok(unsafe { libc::faccessat(libc::AT_FDCWD, c(dir)?.as_ptr(), libc::W_OK | libc::X_OK, libc::AT_EACCESS) }).map(drop)
}
/// Closes a file and tells what went wrong: some drives in the network say only now that they are full.
pub(crate) fn close(f: File) -> io::Result<()> {
    use std::os::fd::IntoRawFd;
    match ok(unsafe { libc::close(f.into_raw_fd()) }) {
        Err(e) if code(&e) != libc::EINTR => Err(e),
        _ => Ok(()),
    }
}
fn kind(at: &Path) -> i64 {
    let mut s: libc::statfs = unsafe { std::mem::zeroed() };
    c(at).ok().and_then(|p| ok(unsafe { libc::statfs(p.as_ptr(), &mut s) }).ok()).map_or(0, |_| s.f_type as i64)
}
/// The old kind of stick takes no file of 4 GB or more.
pub(crate) fn fits(dir: &Path, size: u64) -> io::Result<()> {
    if size > u32::MAX as u64 && kind(dir) == 0x4d44 {
        Err(Error::from_raw_os_error(libc::EFBIG))
    } else {
        Ok(())
    }
}
/// A drive made for Windows, which knows fewer names: FAT, exFAT, NTFS.
pub(crate) fn plain_names(dir: &Path) -> bool {
    [0x4d44, 0x2011_BAB0, 0x7366_746e].contains(&kind(dir))
}
/// Copies on this drive can share their data, and then need no space: Btrfs, XFS, bcachefs, ZFS.
pub(crate) fn shares(dir: &Path) -> bool {
    [0x9123_683E, 0x5846_5342, 0xca45_1a4e, 0x2fc1_2fc1].contains(&kind(dir))
}
/// What was written is on the drive when this comes back.
pub(crate) fn sync(at: &Path) -> io::Result<()> {
    let f = File::open(at)?;
    ok(unsafe { libc::syncfs(f.as_raw_fd()) }).map(drop)
}
/// Bytes that are free for us. `None` where the file system does not say.
pub(crate) fn space(at: &Path) -> Option<u64> {
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    ok(unsafe { libc::statvfs(c(at).ok()?.as_ptr(), &mut s) }).ok()?;
    (s.f_blocks > 0).then(|| s.f_bavail * s.f_frsize)
}

// The data of a file.

const MB: u64 = 1 << 20;

/// Shares the data with the old file where the file system can do that.
pub(crate) fn clone(from: &File, to: &File) -> bool {
    unsafe { libc::ioctl(to.as_raw_fd(), libc::FICLONE, from.as_raw_fd()) == 0 }
}
/// Everything in `from`, with its holes. `far`: on another drive, whose speed has to show.
pub(crate) fn copy(from: &File, to: &File, m: &Metadata, far: bool, step: &mut dyn FnMut(u64) -> Result<(), Fail>) -> Result<(), Fail> {
    let size = m.len();
    if size == 0 {
        // Nothing, or one of those of the system that do not say how long they are.
        return plain(from, to, 0, u64::MAX, step).map(drop);
    }
    if clone(from, to) {
        return step(size);
    }
    let holes = m.blocks() * 512 < size;
    if !holes && size >= MB {
        // A drive that is too small says so now, not after an hour.
        if let Err(e) = ok(unsafe { libc::fallocate(to.as_raw_fd(), 0, 0, size as i64) }) {
            if matches!(code(&e), libc::ENOSPC | libc::EFBIG | libc::EDQUOT) {
                return Err(e.into());
            }
        }
    }
    let (mut at, mut kernel) = (0, true);
    while at < size {
        let (start, end) = if holes { data(from, at, size) } else { (at, size) };
        if start > at {
            step(start - at)?;
        }
        at = range(from, to, start, end, far, &mut kernel, step)?;
        if at < end {
            break; // It has become shorter.
        }
    }
    Ok(to.set_len(at)?)
}
/// The next part that is no hole.
fn data(f: &File, at: u64, size: u64) -> (u64, u64) {
    let seek = |from: u64, what| ok(unsafe { libc::lseek(f.as_raw_fd(), from as i64, what) });
    match seek(at, libc::SEEK_DATA) {
        Ok(start) => (start as u64, seek(start as u64, libc::SEEK_HOLE).map_or(size, |e| (e as u64).min(size))),
        Err(e) if code(&e) == libc::ENXIO => (size, size),
        Err(_) => (at, size),
    }
}
/// Gives back how far it came, which is less than `end` when the file ends before.
fn range(from: &File, to: &File, start: u64, end: u64, far: bool, kernel: &mut bool, step: &mut dyn FnMut(u64) -> Result<(), Fail>) -> Result<u64, Fail> {
    let (mut at, mut part, mut before) = (start, MB, None);
    while at < end {
        let (len, t) = (part.min(end - at), Instant::now());
        let mut n = 0;
        if *kernel {
            let (mut a, mut b) = (at as i64, at as i64);
            match ok(unsafe { libc::copy_file_range(from.as_raw_fd(), &mut a, to.as_raw_fd(), &mut b, len as usize, 0) } as i64) {
                Ok(r) => n = r as u64,
                Err(e) if matches!(code(&e), libc::EXDEV | libc::EINVAL | libc::ENOSYS | libc::EOPNOTSUPP | libc::EPERM | libc::ETXTBSY) => *kernel = false,
                Err(e) if code(&e) == libc::EINTR => continue,
                Err(e) => return Err(e.into()),
            }
        }
        if n == 0 {
            n = plain(from, to, at, len, &mut |_| Ok(()))?;
            if n == 0 {
                return Ok(at);
            }
        }
        if far && end - start > 8 * MB {
            // Without this the memory takes all of it at once, and a stick is at work long after the end.
            let fd = to.as_raw_fd();
            unsafe { libc::sync_file_range(fd, at as i64, n as i64, libc::SYNC_FILE_RANGE_WRITE) };
            if let Some((a, n)) = before.replace((at, n)) {
                let all = libc::SYNC_FILE_RANGE_WAIT_BEFORE | libc::SYNC_FILE_RANGE_WRITE | libc::SYNC_FILE_RANGE_WAIT_AFTER;
                ok(unsafe { libc::sync_file_range(fd, a as i64, n as i64, all) }).or_else(|e| if code(&e) == libc::EIO || code(&e) == libc::ENOSPC { Err(e) } else { Ok(0) })?;
            }
        }
        at += n;
        // So big that it goes fast, so small that pause and stop work at once.
        if t.elapsed() < Duration::from_millis(40) {
            part = (part * 2).min(64 * MB)
        } else if t.elapsed() > Duration::from_millis(200) {
            part = (part / 2).max(MB / 4)
        }
        step(n)?;
    }
    Ok(at)
}
fn plain(from: &File, to: &File, start: u64, len: u64, step: &mut dyn FnMut(u64) -> Result<(), Fail>) -> Result<u64, Fail> {
    let mut buf = vec![0; len.clamp(1, if len == u64::MAX { 1 << 16 } else { MB }) as usize];
    let mut done = 0;
    while done < len {
        let want = (len - done).min(buf.len() as u64) as usize;
        let n = match from.read_at(&mut buf[..want], start + done) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        };
        to.write_all_at(&buf[..n], start + done)?;
        done += n as u64;
        step(n as u64)?;
    }
    Ok(done)
}

// What belongs to a file besides its data.

fn names(fd: RawFd) -> Vec<CString> {
    let n = unsafe { libc::flistxattr(fd, std::ptr::null_mut(), 0) };
    if n <= 0 {
        return vec![];
    }
    let mut buf = vec![0u8; n as usize];
    let n = unsafe { libc::flistxattr(fd, buf.as_mut_ptr().cast(), buf.len()) };
    buf.truncate(n.max(0) as usize);
    buf.split(|b| *b == 0).filter(|s| !s.is_empty()).filter_map(|s| CString::new(s).ok()).collect()
}
/// Gives the new one what the old one has. `all`: also its owner, as it is the same file in another place. A file system
/// that cannot keep something of this is no reason not to copy.
pub(crate) fn attributes(from: &File, to: &File, m: &Metadata, all: bool) -> io::Result<()> {
    let (a, b) = (from.as_raw_fd(), to.as_raw_fd());
    for name in names(a) {
        let s = name.to_bytes();
        if !(all || s.starts_with(b"user.") || s.starts_with(b"system.posix_acl_")) {
            continue;
        }
        let n = unsafe { libc::fgetxattr(a, name.as_ptr(), std::ptr::null_mut(), 0) };
        let mut buf = vec![0u8; n.max(0) as usize];
        let n = unsafe { libc::fgetxattr(a, name.as_ptr(), buf.as_mut_ptr().cast(), buf.len()) };
        if n >= 0 {
            unsafe { libc::fsetxattr(b, name.as_ptr(), buf.as_ptr().cast(), n as usize, 0) };
        }
    }
    if all {
        unsafe { libc::fchown(b, m.uid(), m.gid()) };
    }
    let new = to.metadata()?;
    // Running with the rights of its owner is for the owner to give, and a copy does not inherit it.
    let mut mode = m.mode() & 0o7777;
    if m.is_dir() && !all {
        mode |= new.mode() & libc::S_ISGID; // What is made in a shared folder stays shared.
    }
    if !m.is_dir() && (!all || new.uid() != m.uid() || new.gid() != m.gid()) {
        mode &= !(libc::S_ISUID | libc::S_ISGID);
    }
    unsafe { libc::fchmod(b, mode) };
    unsafe { libc::futimens(b, times(m).as_ptr()) };
    Ok(())
}
fn times(m: &Metadata) -> [libc::timespec; 2] {
    [libc::timespec { tv_sec: m.atime(), tv_nsec: m.atime_nsec() }, libc::timespec { tv_sec: m.mtime(), tv_nsec: m.mtime_nsec() }]
}
/// The same for a link, a pipe and others that cannot be opened.
pub(crate) fn attributes_of_link(to: &Path, m: &Metadata, all: bool) -> io::Result<()> {
    let p = c(to)?;
    if all {
        unsafe { libc::lchown(p.as_ptr(), m.uid(), m.gid()) };
    }
    if !m.is_symlink() {
        unsafe { libc::chmod(p.as_ptr(), m.mode() & 0o777) };
    }
    unsafe { libc::utimensat(libc::AT_FDCWD, p.as_ptr(), times(m).as_ptr(), libc::AT_SYMLINK_NOFOLLOW) };
    Ok(())
}
pub(crate) fn folder_attributes(from: &Path, to: &Path, m: &Metadata, all: bool) -> io::Result<()> {
    let dir = |p: &Path| std::fs::OpenOptions::new().read(true).custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW).open(p);
    attributes(&dir(from)?, &dir(to)?, m, all)
}

// Which file it is.

/// A file as it was at one time. When this is the same, nobody has changed it since.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Id {
    pub dev: u64,
    pub ino: u64,
    pub len: u64,
    pub written: (i64, i64),
    pub changed: (i64, i64),
    pub links: u64,
}
impl Id {
    pub fn new(m: &Metadata) -> Id {
        Id { dev: m.dev(), ino: m.ino(), len: m.len(), written: (m.mtime(), m.mtime_nsec()), changed: (m.ctime(), m.ctime_nsec()), links: m.nlink() }
    }
    /// Whether this is what it was. A file with several names looks changed when one of the others goes.
    pub fn still(&self, now: &Id) -> bool {
        if self.links > 1 {
            (self.dev, self.ino, self.len, self.written) == (now.dev, now.ino, now.len, now.written)
        } else {
            self == now
        }
    }
    pub fn of(p: &Path) -> Option<Id> {
        p.symlink_metadata().ok().map(|m| Id::new(&m))
    }
}
pub(crate) fn same(a: &Metadata, b: &Metadata) -> bool {
    (a.dev(), a.ino()) == (b.dev(), b.ino())
}
/// Whether `dir` is `folder` or somewhere in it, whatever names lead there.
pub(crate) fn inside(dir: &Path, folder: &Metadata) -> bool {
    let Ok(dir) = std::fs::canonicalize(dir) else { return false };
    dir.ancestors().any(|p| p.metadata().is_ok_and(|m| same(&m, folder)))
}
/// Where file systems are mounted, and of which kind they are.
pub(crate) fn mounts() -> Vec<(PathBuf, String)> {
    use std::os::unix::ffi::OsStringExt;
    let text = std::fs::read("/proc/self/mountinfo").unwrap_or_default();
    let line = |l: &[u8]| {
        let mut parts = l.split(|b| *b == b' ');
        let at = PathBuf::from(OsString::from_vec(unescape(parts.nth(4)?)));
        Some((at, String::from_utf8_lossy(parts.skip_while(|p| *p != b"-").nth(1)?).into_owned()))
    };
    text.split(|b| *b == b'\n').filter_map(line).collect()
}
/// `\040` is a space.
fn unescape(s: &[u8]) -> Vec<u8> {
    let (mut out, mut i) = (vec![], 0);
    while i < s.len() {
        let octal = s.get(i + 1..i + 4).filter(|_| s[i] == b'\\').and_then(|o| u8::from_str_radix(std::str::from_utf8(o).ok()?, 8).ok());
        out.push(octal.unwrap_or(s[i]));
        i += if octal.is_some() { 4 } else { 1 };
    }
    out
}

/// A name that is free in `dir`: `Photo.jpg`, `Photo (2).jpg`, … A name that gets too long loses the end of its stem.
pub(crate) fn free(dir: &Path, name: &OsStr, folder: bool) -> OsString {
    (1..).map(|n| numbered(name, folder, n)).find(|n| dir.join(n).symlink_metadata().is_err()).unwrap_or_default()
}
/// The name after this one: `a (2).txt`, then `a (3).txt`.
pub(crate) fn next(name: &OsStr, folder: bool) -> OsString {
    let s = name.to_string_lossy();
    let cut = if folder { s.len() } else { ending(s.as_bytes()) };
    let (stem, end) = s.split_at(cut);
    let old = stem.strip_suffix(')').and_then(|t| t.rsplit_once(" (")).and_then(|(t, n)| Some((t, n.parse::<u32>().ok()?)));
    match old {
        Some((t, n)) => format!("{t} ({}){end}", n + 1).into(),
        None => numbered(name, folder, 2),
    }
}
/// Where the ending of a name begins. `.tar.gz` is one ending.
fn ending(b: &[u8]) -> usize {
    let dot = b.iter().rposition(|c| *c == b'.').filter(|i| *i > 0).unwrap_or(b.len());
    if dot < b.len() && dot > 4 && b[..dot].ends_with(b".tar") {
        dot - 4
    } else {
        dot
    }
}
fn numbered(name: &OsStr, folder: bool, n: u32) -> OsString {
    use std::os::unix::ffi::OsStringExt;
    let b = name.as_bytes();
    if n == 1 {
        return name.into();
    }
    let cut = if folder { b.len() } else { ending(b) };
    let end = [format!(" ({n})").as_bytes(), &b[cut..]].concat();
    let mut stem = cut.min(255usize.saturating_sub(end.len()));
    while stem > 0 && stem < cut && b[stem] & 0xC0 == 0x80 {
        stem -= 1;
    }
    OsString::from_vec([&b[..stem], &end].concat())
}
