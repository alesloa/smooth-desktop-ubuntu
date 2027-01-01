//! What there is to know about files: sizes of folders, owners, and what pictures, music and documents say about themselves.
mod facts;

use crate::search::walk;
use crate::{Cancel, Entry};
pub use facts::{about, tags, Tags};
use smooth_kit::{gio, t, tf};
use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, CString};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Total {
    pub bytes: u64,
    /// What it takes on the disk.
    pub on_disk: u64,
    pub files: u64,
    pub folders: u64,
}
#[derive(Default)]
struct Counts {
    bytes: AtomicU64,
    on_disk: AtomicU64,
    files: AtomicU64,
    folders: AtomicU64,
    /// Files with more than one name that were seen.
    twins: Mutex<HashSet<(u64, u64)>>,
}
impl Counts {
    fn add(&self, m: &std::fs::Metadata) {
        if m.nlink() > 1 && !m.is_dir() && !self.twins.lock().unwrap_or_else(|e| e.into_inner()).insert((m.dev(), m.ino())) {
            // The same file under another name is a file, but takes nothing more.
            self.files.fetch_add(1, Relaxed);
            return;
        }
        self.on_disk.fetch_add(m.blocks() * 512, Relaxed);
        if m.is_dir() {
            self.folders.fetch_add(1, Relaxed);
        } else {
            self.files.fetch_add(1, Relaxed);
            self.bytes.fetch_add(if m.is_file() { m.len() } else { 0 }, Relaxed);
        }
    }
    fn now(&self) -> Total {
        let [bytes, on_disk, files, folders] = [&self.bytes, &self.on_disk, &self.files, &self.folders].map(|n| n.load(Relaxed));
        Total { bytes, on_disk, files, folders }
    }
}
/// Everything in these and below, hard links once, and nothing of other drives that are mounted there. One folder alone does
/// not count itself. `part` hears the sum so far a few times in a second. On a thread.
pub fn measure(paths: &[PathBuf], stop: &Cancel, part: &mut dyn FnMut(Total)) -> Total {
    let counts = Counts::default();
    let mut dirs = vec![];
    for p in paths {
        let Ok(m) = p.symlink_metadata() else { continue };
        if m.is_dir() {
            dirs.push(p.clone());
        }
        if !(m.is_dir() && paths.len() == 1) {
            counts.add(&m);
        }
    }
    if dirs.is_empty() {
        return counts.now();
    }
    let mounts = walk::all_mounts();
    // What is still to do, how many threads are at it, and whether that is all.
    let todo = Mutex::new((dirs, 0usize, false));
    let (more, end) = (Condvar::new(), Condvar::new());
    let lock = || todo.lock().unwrap_or_else(|e| e.into_inner());
    let one = || {
        let mut now = lock();
        loop {
            let Some(dir) = now.0.pop().filter(|_| !stop.is()) else {
                if now.1 == 0 || stop.is() {
                    now.2 = true;
                    more.notify_all();
                    end.notify_all();
                    return;
                }
                now = more.wait_timeout(now, Duration::from_millis(100)).unwrap_or_else(|e| e.into_inner()).0;
                continue;
            };
            now.1 += 1;
            drop(now);
            // What is below is done by this thread, unless others have nothing to do.
            let mut own = vec![dir];
            while let Some(dir) = own.pop().filter(|_| !stop.is()) {
                for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                    let Ok(m) = e.metadata() else { continue };
                    if m.is_dir() {
                        let path = e.path();
                        if mounts.contains(&path) {
                            continue;
                        }
                        own.push(path);
                    }
                    counts.add(&m);
                }
                if own.len() > 1 {
                    let mut now = lock();
                    if now.0.len() < 64 {
                        let give = own.len() / 2;
                        now.0.extend(own.drain(..give));
                        more.notify_all();
                    }
                }
            }
            now = lock();
            now.1 -= 1;
        }
    };
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(2, 8);
    std::thread::scope(|s| {
        for _ in 0..threads {
            let _ = std::thread::Builder::new().name("measure".into()).spawn_scoped(s, one);
        }
        let mut next = Instant::now() + Duration::from_millis(250);
        let mut now = lock();
        while !now.2 {
            let left = next.saturating_duration_since(Instant::now());
            now = end.wait_timeout(now, left).unwrap_or_else(|e| e.into_inner()).0;
            if Instant::now() >= next && !now.2 {
                drop(now);
                part(counts.now());
                next = Instant::now() + Duration::from_millis(250);
                now = lock();
            }
        }
    });
    counts.now()
}

/// `JPEG image`, in the language of the user. What nobody has a name for is called by its ending.
pub fn kind(e: &Entry) -> String {
    if e.folder {
        return t!("Папка с файлами", "File folder", ar: "مجلد ملفات", ja: "ファイル フォルダー", pt: "Pasta de arquivos", zh: "文件夹", es: "Carpeta de archivos", de: "Dateiordner", fr: "Dossier", tr: "Dosya klasörü", tw: "檔案資料夾", uk: "Тека з файлами", pl: "Folder plików").into();
    }
    let named = !matches!(&*e.mime, "" | "application/octet-stream" | "application/x-zerosize") && !crate::thumbs::make::is_script(&e.mime, e.size);
    let about: String = if named { gio::content_type_get_description(&e.mime).into() } else { String::new() };
    // Without a description the type itself comes back.
    if !about.is_empty() && !about.contains(&*e.mime) {
        let mut letters = about.chars();
        return letters.next().map(|c| c.to_uppercase().chain(letters).collect()).unwrap_or_default();
    }
    match e.ending() {
        end if end.is_empty() => {
            t!("Файл", "File", ar: "ملف", ja: "ファイル", pt: "Arquivo", zh: "文件", es: "Archivo", de: "Datei", fr: "Fichier", tr: "Dosya", tw: "檔案", uk: "Файл", pl: "Plik").into()
        }
        end => {
            tf!("Файл {}", "{} file", ar: "ملف {}", ja: "{} ファイル", pt: "Arquivo {}", zh: "{} 文件", es: "Archivo {}", de: "{}-Datei", fr: "{} fichier", tr: "{} dosyası", tw: "{} 檔案", uk: "Файл {}", pl: "Plik {}", end.to_uppercase())
        }
    }
}

/// The names of users and groups, each asked for once.
fn name_of(id: u32, known: &'static Mutex<Option<HashMap<u32, String>>>, ask: fn(u32) -> Option<String>) -> String {
    let mut known = known.lock().unwrap_or_else(|e| e.into_inner());
    known.get_or_insert_default().entry(id).or_insert_with(|| ask(id).unwrap_or_else(|| id.to_string())).clone()
}
pub fn user(uid: u32) -> String {
    static KNOWN: Mutex<Option<HashMap<u32, String>>> = Mutex::new(None);
    name_of(uid, &KNOWN, |id| {
        let mut buf = vec![0; 16 << 10];
        // SAFETY: a plain record that the call fills in.
        let mut one: libc::passwd = unsafe { std::mem::zeroed() };
        let mut found = std::ptr::null_mut();
        // SAFETY: the texts go into `buf`, which lives until they are copied, and its length is given.
        let r = unsafe { libc::getpwuid_r(id, &mut one, buf.as_mut_ptr(), buf.len(), &mut found) };
        // SAFETY: the name is a text in `buf` if the call found one.
        (r == 0 && !found.is_null()).then(|| unsafe { CStr::from_ptr(one.pw_name) }.to_string_lossy().into_owned())
    })
}
pub fn group(gid: u32) -> String {
    static KNOWN: Mutex<Option<HashMap<u32, String>>> = Mutex::new(None);
    name_of(gid, &KNOWN, |id| {
        let mut buf = vec![0; 64 << 10];
        // SAFETY: as above.
        let mut one: libc::group = unsafe { std::mem::zeroed() };
        let mut found = std::ptr::null_mut();
        // SAFETY: as above.
        let r = unsafe { libc::getgrgid_r(id, &mut one, buf.as_mut_ptr(), buf.len(), &mut found) };
        // SAFETY: as above.
        (r == 0 && !found.is_null()).then(|| unsafe { CStr::from_ptr(one.gr_name) }.to_string_lossy().into_owned())
    })
}
/// Whether the user can change the rights of it.
pub fn is_mine(e: &Entry) -> bool {
    // SAFETY: asks only who this is.
    let me = unsafe { libc::geteuid() };
    me == 0 || me == e.uid
}
/// Whether the user can write into it, as the system sees it.
pub fn can_write(path: &Path) -> bool {
    // SAFETY: a text that lives until the call is over.
    CString::new(path.as_os_str().as_bytes()).is_ok_and(|p| unsafe { libc::access(p.as_ptr(), libc::W_OK) } == 0)
}

/// Changes the rights of a file, or of everything in a folder. `mask` says which bits of `mode` count. In a folder, files that
/// nobody can run do not become programs. Goes on after something that fails, and tells the first of them.
pub fn set_mode(path: &Path, mode: u32, mask: u32, below: bool) -> std::io::Result<()> {
    let m = path.symlink_metadata()?;
    // A link has no rights of its own. The one that was asked for stands for what it leads to.
    let m = if m.is_symlink() { path.metadata()? } else { m };
    let mut first = Ok(());
    change(path, &m, mode & 0o7777, mask & 0o7777, below, true, &mut first);
    first
}
fn change(path: &Path, m: &std::fs::Metadata, mode: u32, mut mask: u32, below: bool, asked: bool, first: &mut std::io::Result<()>) {
    if !asked && !m.is_dir() && m.mode() & 0o111 == 0 {
        mask &= !0o111;
    }
    let new = (m.mode() & 0o7777 & !mask) | (mode & mask);
    let set = |first: &mut std::io::Result<()>| {
        if new != m.mode() & 0o7777 {
            if let Err(e) = std::fs::set_permissions(path, std::fs::Permissions::from_mode(new)) {
                if first.is_ok() {
                    *first = Err(e);
                }
            }
        }
    };
    // A folder has to be open while what is in it changes.
    let open = new & 0o500 == 0o500;
    if open || !m.is_dir() || !below {
        set(first);
    }
    if m.is_dir() && below {
        match std::fs::read_dir(path) {
            Ok(all) => {
                for e in all.flatten() {
                    if let Ok(m) = e.metadata().map(|m| (!m.is_symlink()).then_some(m)) {
                        m.iter().for_each(|m| change(&e.path(), m, mode, mask, true, false, first));
                    }
                }
            }
            Err(e) if first.is_ok() => *first = Err(e),
            Err(_) => {}
        }
        if !open {
            set(first);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("smooth-info-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("sub/deep")).unwrap();
        dir
    }
    #[test]
    fn a_script_is_no_film() {
        let of = |size| kind(&Entry { name: "a.ts".into(), mime: "video/mp2t".into(), size, ..Entry::default() });
        assert_eq!(of(1001), "TS file");
        assert_ne!(of(188 * 50), "TS file");
    }
    #[test]
    fn folders_are_measured_with_hard_links_once() {
        let d = folder("size");
        fs::write(d.join("a"), vec![1; 10_000]).unwrap();
        fs::write(d.join("sub/b"), vec![1; 500]).unwrap();
        fs::hard_link(d.join("a"), d.join("sub/deep/again")).unwrap();
        std::os::unix::fs::symlink("/usr", d.join("sub/link")).unwrap();
        for i in 0..300 {
            fs::create_dir(d.join(format!("sub/deep/{i}"))).unwrap();
            fs::write(d.join(format!("sub/deep/{i}/x")), "12").unwrap();
        }
        let t = measure(std::slice::from_ref(&d), &Cancel::default(), &mut |_| ());
        assert_eq!((t.bytes, t.files, t.folders), (10_500 + 600, 304, 302));
        assert!(t.on_disk >= 10_500);
        let two = measure(&[d.join("a"), d.join("sub/b")], &Cancel::default(), &mut |_| ());
        assert_eq!((two.bytes, two.files, two.folders), (10_500, 2, 0));
        let stop = Cancel::default();
        stop.cancel();
        assert!(measure(std::slice::from_ref(&d), &stop, &mut |_| ()).files < 304);
        assert_eq!(measure(&[d.join("gone")], &Cancel::default(), &mut |_| ()), Total::default());
        fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn rights_of_a_folder_and_what_is_in_it() {
        let d = folder("mode");
        let mode = |p: &str| fs::metadata(d.join(p)).unwrap().mode() & 0o777;
        let put = |p: &str, m: u32| {
            fs::write(d.join(p), "x").unwrap();
            fs::set_permissions(d.join(p), fs::Permissions::from_mode(m)).unwrap();
        };
        put("text", 0o644);
        put("sub/program", 0o755);
        put("sub/deep/text", 0o600);
        set_mode(&d, 0o770, 0o077, true).unwrap();
        assert_eq!(["", "sub", "text", "sub/program", "sub/deep/text"].map(mode), [0o770, 0o770, 0o660, 0o770, 0o660]);
        set_mode(&d.join("text"), 0o100, 0o100, false).unwrap();
        assert_eq!(mode("text"), 0o760, "this one was asked for");
        set_mode(&d.join("sub"), 0, 0o777, true).unwrap();
        assert_eq!(mode("sub"), 0);
        set_mode(&d.join("sub"), 0o700, 0o700, true).unwrap();
        assert_eq!(["sub", "sub/deep", "sub/deep/text"].map(mode), [0o700, 0o700, 0o600]);
        assert!(set_mode(Path::new("/usr"), 0o700, 0o777, false).is_err() && set_mode(&d.join("no"), 0, 1, false).is_err());
        fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn names_of_kinds_and_people() {
        let e = |name: &str| Entry { name: name.into(), mime: crate::entry::mime(name, false), ..Entry::default() };
        assert_eq!(kind(&Entry { folder: true, ..e("a.b") }), "File folder");
        assert_eq!((kind(&e("a.qqqq")), kind(&e("qqqq"))), ("QQQQ file".into(), "File".into()));
        assert!(kind(&e("a.jpg")).contains("JPEG"));
        assert_eq!((user(0), group(0), user(4_000_123)), ("root".into(), "root".into(), "4000123".into()));
    }
}
