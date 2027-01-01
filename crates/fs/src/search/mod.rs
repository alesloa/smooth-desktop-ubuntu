//! Finding files by their names and by what is in them.
pub(crate) mod content;
mod index;
pub(crate) mod language;
pub(crate) mod walk;

use crate::{Cancel, Entry};
use language::{plain, Kind, Want};
use smooth_kit::gio::prelude::*;
use smooth_kit::{gio, glib};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Query {
    /// As it was typed.
    pub text: String,
    /// In this folder and below. `None` is everywhere.
    pub folder: Option<PathBuf>,
}
impl Query {
    /// Words have to be in the name, in any order: `invoice 2026`. With `*` or `?` it is the whole name: `*.pdf`. What belongs
    /// together is quoted: `"my report"`. Before a colon stands what else is looked at, also in the language of the user:
    /// `app:chrome`, `file:bill`, `folder:music`, `.pdf:bill`, `text:hello`, `size:>10mb`, `date:today`.
    pub fn new(text: &str, folder: Option<&Path>) -> Query {
        Query { text: text.trim().into(), folder: folder.map(Into::into) }
    }
}
/// Where the drive begins that this folder is on. Nothing for the one with the system, and for what lies there itself.
pub fn drive_of(folder: &Path) -> Option<PathBuf> {
    above(folder, &walk::all_mounts())
}
fn above(folder: &Path, mounts: &HashSet<PathBuf>) -> Option<PathBuf> {
    folder.ancestors().find(|d| mounts.contains(*d)).filter(|d| d.parent().is_some() && *d != folder).map(Into::into)
}
/// How a search ended.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct End {
    /// There is more than anybody would read: the search has to say more.
    pub cut: bool,
    /// Nothing has this name. What was found is what the same keys mean on the other keyboard, such as `cargo` for `сфкпщ`.
    pub instead: Option<String>,
}
const MOST: usize = 10_000;
/// The first hits are shown at once, and then some times in a second.
const SOON: Duration = Duration::from_millis(40);
const PART: Duration = Duration::from_millis(150);

/// Hands over what it finds in parts, the best of each part first. On a thread.
pub fn run(q: &Query, hidden: bool, stop: &Cancel, part: &mut dyn FnMut(Vec<Entry>)) {
    find(q, hidden, stop, part);
}
/// To keep all parts in one order: less comes first. The best names are those that begin with what is looked for, and then
/// those that are near. Without a name it is what is newest.
pub fn rank(q: &Query) -> impl Fn(&Entry) -> (u8, usize, i64) {
    let w = Want::parse(&q.text);
    let floors = q.folder.as_ref().map_or(0, |f| f.components().count());
    move |e| {
        let near = if w.words.is_empty() { 0 } else { e.path.components().count().saturating_sub(floors) };
        (w.rank(&plain(&e.name)), near, -e.modified)
    }
}
/// `run`, which also says how it ended.
pub fn find(q: &Query, hidden: bool, stop: &Cancel, part: &mut dyn FnMut(Vec<Entry>)) -> End {
    let want = Want::parse(&q.text);
    if want.empty() {
        return End::default();
    }
    let order = rank(q);
    let mut part = |mut v: Vec<Entry>| {
        v.sort_by_cached_key(&order);
        if !v.is_empty() && !stop.is() {
            part(v);
        }
    };
    if want.kind == Kind::Apps {
        part(apps(&want));
        return End::default();
    }
    let words = if want.content.is_empty() { None } else { content::Words::new(&want.content) };
    if words.is_none() && !want.content.is_empty() {
        return End::default();
    }
    let test = Test { want: &want, words, hidden, stop };
    let mut given = HashSet::new();
    if q.folder.is_none() {
        let known: Vec<Entry> = index::ask(&want, stop).into_iter().filter(|p| given.insert(p.clone())).filter_map(|p| test.known(&p)).take(MOST).collect();
        given = known.iter().map(|e| e.path.clone()).collect();
        for some in known.chunks(500) {
            part(some.to_vec());
        }
    }
    let found = AtomicUsize::new(given.len());
    let other = want.other_keys();
    let others: Mutex<Vec<PathBuf>> = Mutex::default();
    let full = AtomicBool::new(false);
    // The walk ends when somebody stops it, or when there is enough.
    let enough = Cancel::default();
    let (to, from) = mpsc::channel::<Entry>();
    let walk = |roots: Vec<PathBuf>, skip: HashSet<PathBuf>, to: mpsc::Sender<Entry>| {
        let to = Mutex::new(to);
        let see = |dir: &Path, e: &std::fs::DirEntry, name: &std::ffi::OsStr, folder: bool| {
            if stop.is() {
                return enough.cancel();
            }
            let low = plain(&name.to_string_lossy());
            if !want.fits(&low, folder) {
                if found.load(Relaxed) == 0 && other.as_ref().is_some_and(|o| o.fits(&low, folder)) {
                    let mut others = others.lock().unwrap_or_else(|e| e.into_inner());
                    if others.len() < MOST {
                        others.push(dir.join(name));
                    }
                }
                return;
            }
            let Some(hit) = test.found(e, folder) else { return };
            if given.contains(&hit.path) {
                return;
            }
            if found.fetch_add(1, Relaxed) >= MOST {
                full.store(true, Relaxed);
                return enough.cancel();
            }
            let _ = to.lock().unwrap_or_else(|e| e.into_inner()).send(hit);
        };
        walk::Walk { roots, hidden, skip, everywhere: q.folder.is_none() }.run(&enough, &see);
    };
    std::thread::scope(|s| {
        s.spawn(|| {
            // What belongs to the user comes before what belongs to the system.
            match &q.folder {
                Some(f) => walk(vec![f.clone()], HashSet::new(), to),
                None => {
                    let home = glib::home_dir();
                    walk(vec![home.clone()], HashSet::new(), to.clone());
                    walk(vec!["/".into()], HashSet::from([home]), to);
                }
            }
        });
        let (mut some, mut next) = (vec![], Instant::now() + SOON);
        loop {
            let left = next.saturating_duration_since(Instant::now());
            match from.recv_timeout(if some.is_empty() { PART } else { left }) {
                Ok(e) => some.push(e),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
            if stop.is() {
                // Also while nothing is found.
                enough.cancel();
            }
            if Instant::now() >= next {
                part(std::mem::take(&mut some));
                next = Instant::now() + PART;
            }
        }
        part(some);
    });
    let mut end = End { cut: full.load(Relaxed), instead: None };
    if found.load(Relaxed) == 0 && !stop.is() {
        let other = other.as_ref().map(|o| Test { want: o, words: None, hidden, stop });
        let hits: Vec<Entry> = others.into_inner().unwrap_or_default().iter().filter_map(|p| other.as_ref()?.known(p)).collect();
        if !hits.is_empty() && want.content.is_empty() {
            end.instead = other.map(|o| o.want.words.join(" "));
            part(hits);
        }
    }
    end
}

struct Test<'a> {
    want: &'a Want,
    words: Option<content::Words>,
    hidden: bool,
    stop: &'a Cancel,
}
impl Test<'_> {
    /// Somebody says that there is such a file.
    fn known(&self, path: &Path) -> Option<Entry> {
        if self.stop.is() {
            return None;
        }
        let dots = |p: &Path| p.iter().any(|n| n.as_encoded_bytes().starts_with(b".") || n.as_encoded_bytes().ends_with(b"~"));
        let name = plain(&path.file_name()?.to_string_lossy());
        if (!self.hidden && dots(path)) || path.starts_with(glib::user_data_dir().join("Trash")) {
            return None;
        }
        let own = path.symlink_metadata().ok()?;
        (self.want.fits(&name, own.is_dir()) && self.more(path, &own)).then(|| Entry::read(path).ok()).flatten()
    }
    /// Its name fits.
    fn found(&self, e: &std::fs::DirEntry, folder: bool) -> Option<Entry> {
        let all = self.want.size.is_none() && self.want.date.is_none() && self.words.is_none();
        let path = e.path();
        // A link to a folder is not known as one before.
        (all || self.more(&path, &e.metadata().ok()?)).then(|| Entry::read(&path).ok()).flatten().filter(|e| e.folder == folder || self.want.fits(&plain(&e.name), e.folder))
    }
    fn more(&self, path: &Path, m: &std::fs::Metadata) -> bool {
        use std::os::unix::fs::MetadataExt;
        let size = self.want.size.is_none_or(|s| m.is_file() && s.has(m.len() as i64));
        let date = self.want.date.is_none_or(|d| d.has(m.mtime()));
        // Reading from a pipe or a device could take forever.
        size && date && self.words.as_ref().is_none_or(|w| m.is_file() && content::has(path, m.len(), w, self.stop))
    }
}
/// Programs by the names people know them by.
fn apps(w: &Want) -> Vec<Entry> {
    let as_files = Want { kind: Kind::All, ..w.clone() };
    let one = |a: gio::AppInfo| {
        let file = a.downcast_ref::<gio_unix::DesktopAppInfo>()?.filename()?;
        let names = [a.display_name(), a.name()].map(|n| plain(&n));
        (a.should_show() && names.iter().any(|n| as_files.fits(n, false))).then(|| Entry::read(&file).ok()).flatten().map(|e| Entry { name: a.display_name().into(), ..e })
    };
    gio::AppInfo::all().into_iter().filter_map(one).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);
    impl Folder {
        fn new(name: &str, files: &[&str]) -> Folder {
            let dir = std::env::temp_dir().join(format!("smooth-search-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            for f in files {
                let at = dir.join(f);
                std::fs::create_dir_all(at.parent().unwrap()).unwrap();
                if f.ends_with('/') {
                    std::fs::create_dir_all(at).unwrap()
                } else {
                    std::fs::write(at, *f).unwrap()
                }
            }
            Folder(dir)
        }
        fn all(&self, q: &str, hidden: bool) -> (Vec<String>, End) {
            let mut all = vec![];
            let q = Query::new(q, Some(&self.0));
            let end = find(&q, hidden, &Cancel::default(), &mut |v| all.extend(v));
            // On a busy computer they come in more than one part.
            all.sort_by_cached_key(rank(&q));
            (all.iter().map(|e| e.path.strip_prefix(&self.0).unwrap().to_string_lossy().into_owned()).collect(), end)
        }
        fn find(&self, q: &str) -> Vec<String> {
            self.all(q, false).0
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn sorted(mut v: Vec<String>) -> Vec<String> {
        v.sort();
        v
    }
    #[test]
    fn a_folder_knows_its_drive() {
        let mounts = ["/", "/home", "/media/user/Stick"].map(PathBuf::from).into();
        let of = |p: &str| above(Path::new(p), &mounts).map(|p| p.display().to_string());
        assert_eq!(of("/media/user/Stick/Music/Live").as_deref(), Some("/media/user/Stick"));
        assert_eq!(of("/home/user").as_deref(), Some("/home"));
        assert_eq!((of("/media/user/Stick"), of("/etc/apt"), of("/")), (None, None, None));
    }
    #[test]
    fn finds_near_things_and_good_names_first() {
        let d = Folder::new("order", &["a/b/report.pdf", "my report.txt", "a/report 2.pdf", "misreport.md", "other.txt", "Reports/x.txt"]);
        assert_eq!(d.find("report"), ["a/b/report.pdf", "Reports", "a/report 2.pdf", "my report.txt", "misreport.md"]);
        assert_eq!(d.find("folder:report"), ["Reports"]);
        assert_eq!(sorted(d.find(".pdf:")), ["a/b/report.pdf", "a/report 2.pdf"]);
        assert_eq!(d.find("*.md"), ["misreport.md"]);
        assert!(d.find("nothing like this").is_empty() && d.find("").is_empty());
    }
    #[test]
    fn hidden_things_links_and_what_is_thrown_away() {
        let trash = format!(".Trash-{}/files/old.png", walk::own_id());
        let d = Folder::new("hidden", &["a.png", ".secret/b.png", ".c.png", "d.png~", &trash, "sub/e.png"]);
        std::os::unix::fs::symlink(&d.0, d.0.join("sub/circle")).unwrap();
        std::os::unix::fs::symlink(d.0.join("sub"), d.0.join("link")).unwrap();
        assert_eq!(sorted(d.find("png")), ["a.png", "sub/e.png"]);
        assert_eq!(sorted(d.all("png", true).0), [".c.png", ".secret/b.png", "a.png", "d.png~", "sub/e.png"]);
        assert_eq!(sorted(d.find("folder:*")), ["sub"]);
        assert_eq!(d.find("link"), ["link"]);
    }
    #[test]
    fn size_date_and_content() {
        let d = Folder::new("more", &["a.txt", "b.txt", "c.bin"]);
        std::fs::write(d.0.join("a.txt"), vec![b'x'; 5000]).unwrap();
        std::fs::write(d.0.join("b.txt"), "a letter to Ann").unwrap();
        let long_ago = std::time::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        std::fs::File::options().write(true).open(d.0.join("c.bin")).unwrap().set_modified(long_ago).unwrap();
        assert_eq!(d.find("size:>4kb"), ["a.txt"]);
        assert_eq!(sorted(d.find("date:today")), ["a.txt", "b.txt"]);
        assert_eq!(d.find("date:2001"), ["c.bin"]);
        assert_eq!(d.find("text:LETTER text:ann"), ["b.txt"]);
        assert!(d.find("text:letter *.bin").is_empty());
    }
    #[test]
    fn keys_of_the_other_keyboard() {
        let d = Folder::new("keys", &["cargo.toml", "документы/"]);
        assert_eq!(d.all("сфкпщ", false), (vec!["cargo.toml".to_string()], End { cut: false, instead: Some("cargo".into()) }));
        assert_eq!(d.find("ljrevtyns"), ["документы"]);
        assert_eq!(d.all("cargo", false).1, End::default());
    }
    #[test]
    fn stops_at_once() {
        let stop = Cancel::default();
        let other = stop.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            other.cancel();
        });
        let begin = Instant::now();
        let mut after = 0;
        run(&Query::new("size:>0", Some(Path::new("/usr"))), true, &stop, &mut |_| after += stop.is() as i32);
        // One part can be on its way at that moment.
        assert!(begin.elapsed() < Duration::from_secs(10) && after <= 1, "{:?} {after}", begin.elapsed());
    }
}
