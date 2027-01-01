//! Which file came with which package. `dpkg -S` takes a second for each question, and its lists are read in a tenth of that.
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

const DPKG: &str = "/var/lib/dpkg";
/// Nothing in here is ever run, and it is most of what there is.
const DULL: [&str; 7] = ["/usr/share/doc", "/usr/share/man", "/usr/share/locale", "/usr/share/icons", "/usr/share/help", "/usr/include/", "/usr/src/"];

pub struct Packages {
    /// Of the paths, sorted. The paths themselves would take thirty times the space.
    files: Vec<(u64, u16)>,
    names: Vec<Box<str>>,
}
/// `/bin` is `/usr/bin`, and packages write either.
fn key(path: &str) -> u64 {
    let short = path.strip_prefix("/usr").filter(|p| ["/bin/", "/sbin/", "/lib"].iter().any(|d| p.starts_with(d))).unwrap_or(path);
    let mut h = DefaultHasher::new();
    short.hash(&mut h);
    h.finish()
}
impl Packages {
    fn read(dpkg: &Path) -> Packages {
        let (mut files, mut names): (Vec<(u64, u16)>, Vec<Box<str>>) = (vec![], vec![]);
        for e in std::fs::read_dir(dpkg.join("info")).into_iter().flatten().flatten() {
            let file = e.file_name();
            let Some(name) = file.to_str().and_then(|f| f.strip_suffix(".list")) else { continue };
            let (Ok(text), Ok(n)) = (std::fs::read_to_string(e.path()), u16::try_from(names.len())) else { continue };
            names.push(name.split(':').next().unwrap_or(name).into());
            files.extend(text.lines().filter(|l| !DULL.iter().any(|d| l.starts_with(d))).map(|l| (key(l), n)));
        }
        // What one package has moved out of the way of another: from, to, by whom.
        let text = std::fs::read_to_string(dpkg.join("diversions")).unwrap_or_default();
        let moved: Vec<&str> = text.lines().collect();
        for d in moved.as_chunks::<3>().0 {
            let n = names.iter().position(|n| **n == *d[2]).unwrap_or(0) as u16;
            files.push((key(d[1]), n));
        }
        files.sort_unstable();
        files.dedup_by_key(|f| f.0);
        files.shrink_to_fit();
        Packages { files, names }
    }
    /// The name of the package a file came with.
    pub fn owner(&self, path: &Path) -> Option<&str> {
        let k = key(path.to_str()?);
        let at = self.files.binary_search_by_key(&k, |f| f.0).ok()?;
        Some(&self.names[self.files[at].1 as usize])
    }
    /// A computer without dpkg knows nothing about any file.
    pub fn any(&self) -> bool {
        !self.files.is_empty()
    }
}

struct Kept {
    packages: Arc<Packages>,
    /// When dpkg has last changed something.
    of: Option<SystemTime>,
    looked: Instant,
}
static KEPT: Mutex<Option<Kept>> = Mutex::new(None);
fn changed() -> Option<SystemTime> {
    std::fs::metadata(Path::new(DPKG).join("status")).and_then(|m| m.modified()).ok()
}
/// The packages as they are now. Read again after one of them has changed.
pub fn get() -> Arc<Packages> {
    // Held while it reads, so that nobody reads the same beside it.
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    let of = changed();
    let packages = match kept.take() {
        Some(k) if k.of == of => k.packages,
        _ => Arc::new(Packages::read(Path::new(DPKG))),
    };
    *kept = Some(Kept { packages: packages.clone(), of, looked: Instant::now() });
    packages
}
/// The same for whoever cannot wait: what was read last, or `None` until that is done for the first time.
pub fn soon() -> Option<Arc<Packages>> {
    static READING: AtomicBool = AtomicBool::new(false);
    let (known, old) = match KEPT.try_lock() {
        Ok(k) => (k.as_ref().map(|k| k.packages.clone()), k.as_ref().is_none_or(|k| k.looked.elapsed() > Duration::from_secs(30))),
        // Somebody reads it right now.
        Err(_) => (None, false),
    };
    if old && !READING.swap(true, SeqCst) {
        let read = || {
            get();
            READING.store(false, SeqCst);
        };
        if std::thread::Builder::new().name("packages".into()).spawn(read).is_err() {
            READING.store(false, SeqCst);
        }
    }
    known
}
/// Who looks after each package: `Ubuntu Developers`.
pub fn makers() -> HashMap<String, String> {
    makers_in(&std::fs::read_to_string(Path::new(DPKG).join("status")).unwrap_or_default())
}
fn makers_in(status: &str) -> HashMap<String, String> {
    let (mut out, mut package) = (HashMap::new(), "");
    for l in status.lines() {
        if let Some(p) = l.strip_prefix("Package: ") {
            package = p;
        } else if let Some(m) = l.strip_prefix("Maintainer: ") {
            out.insert(package.to_string(), m.split('<').next().unwrap_or(m).trim().trim_matches('"').to_string());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_found_by_either_name_and_after_a_diversion() {
        let dir = std::env::temp_dir().join(format!("sdu-dpkg-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("info")).unwrap();
        std::fs::write(dir.join("info/nano.list"), "/.\n/bin/nano\n/usr/share/doc/nano/README\n").unwrap();
        std::fs::write(dir.join("info/libc6:amd64.list"), "/usr/lib/x86_64-linux-gnu/libc.so.6\n").unwrap();
        std::fs::write(dir.join("info/nano.md5sums"), "x  bin/other\n").unwrap();
        std::fs::write(dir.join("diversions"), "/usr/bin/nano\n/usr/bin/nano.real\nnano\n").unwrap();
        let p = Packages::read(&dir);
        let of = |f: &str| p.owner(Path::new(f));
        assert_eq!((of("/usr/bin/nano"), of("/bin/nano"), of("/bin/nano.real")), (Some("nano"), Some("nano"), Some("nano")));
        assert_eq!(of("/lib/x86_64-linux-gnu/libc.so.6"), Some("libc6"));
        assert_eq!((of("/usr/bin/other"), of("/usr/share/doc/nano/README"), of("/home/user/bin/nano")), (None, None, None));
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(!Packages::read(&dir).any());
    }
    #[test]
    fn makers_come_without_their_address() {
        let m = makers_in("Package: nano\nStatus: install ok installed\nMaintainer: Ubuntu Developers <a@example.org>\n\nPackage: code\nMaintainer: \"Somebody, Inc.\" <b@example.org>\n");
        assert_eq!((m["nano"].as_str(), m["code"].as_str()), ("Ubuntu Developers", "Somebody, Inc."));
    }
}
