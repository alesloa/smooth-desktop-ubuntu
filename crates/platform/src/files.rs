//! Finding files: by a list of names of our own, which is quick, and through the index GNOME keeps (LocalSearch), which
//! knows of a new file at once but not of all folders. Where there is neither, a quick look through the user's folders has to do.
use crate::{util, Error, Result};
use gio::prelude::*;
use smooth_core::search::Only;
use std::cmp::Reverse;
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub name: String,
    pub path: String,
    pub folder: bool,
}

/// Files and folders under the user's home whose name contains every word of `query`.
pub fn search(only: &Only, query: &str, max: usize) -> Result<Vec<Hit>> {
    let words = words(query);
    if !asks(only, &words) {
        return Ok(vec![]);
    }
    let home = glib::home_dir();
    match find(&home, true, only, &words, max) {
        Ok(v) if !v.is_empty() || indexed() => Ok(best(v, only, query, max)),
        _ => Ok(best(look(&home, only, &words, max, Duration::from_secs(1)), only, query, max)),
    }
}
/// The same everywhere else, for those who have more indexed than their own folders. What is not in an index has
/// nothing to say, and says so at once.
pub fn elsewhere(only: &Only, query: &str, max: usize) -> Vec<Hit> {
    let words = words(query);
    if !asks(only, &words) {
        return vec![];
    }
    let home = glib::home_dir();
    let mut found = find(&home, false, only, &words, max).unwrap_or_default();
    for h in located(&home, only, &words, max) {
        if !found.iter().any(|f| f.path == h.path) {
            found.push(h);
        }
    }
    best(found, only, query, max)
}
/// Without a word only an ending says enough: then it is the latest files of that kind.
fn asks(only: &Only, words: &[String]) -> bool {
    *only != Only::Apps && (!words.is_empty() || *only != Only::All)
}

/// The path that was typed or pasted, also with quotation marks around it and with `~` or `$HOME` in front. Whether it
/// is there is not asked.
pub fn typed_path(query: &str) -> Option<String> {
    let q = query.trim();
    let q = ['"', '\''].iter().find_map(|m| q.strip_prefix(*m)?.strip_suffix(*m)).unwrap_or(q).trim();
    if q.starts_with("file://") {
        return gio::File::for_uri(q).path().map(|p| p.to_string_lossy().into_owned());
    }
    let q = if q.starts_with(['~', '$', '%']) { util::expand(q) } else { q.to_string() };
    // `//` begins a comment or an address, and no path anybody would type.
    (q.starts_with('/') && !q.starts_with("//")).then_some(q)
}
/// What is at such a path, then what is in that folder. Of a path that is not complete: what it can become.
pub fn at(path: &str, max: usize) -> Vec<Hit> {
    let p = Path::new(path);
    let hit = |p: &Path, folder| Hit { name: p.file_name().unwrap_or(p.as_os_str()).to_string_lossy().into_owned(), path: p.to_string_lossy().into_owned(), folder };
    let here = std::fs::metadata(p).ok();
    let mut out: Vec<Hit> = here.iter().map(|m| hit(p, m.is_dir())).collect();
    let (dir, start) = match (&here, p.parent()) {
        (Some(m), _) if m.is_dir() => (p, String::new()),
        (None, Some(dir)) => (dir, p.file_name().unwrap_or_default().to_string_lossy().to_lowercase()),
        _ => return out,
    };
    // What is hidden is only shown to whoever types its dot.
    let wanted = |name: &str| name.starts_with(&start) && (start.starts_with('.') || !name.starts_with('.') && !name.ends_with('~'));
    let all = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let mut inside: Vec<Hit> = all.filter(|e| wanted(&e.file_name().to_string_lossy().to_lowercase())).map(|e| hit(&e.path(), e.path().is_dir())).collect();
    inside.sort_by_key(|h| (!h.folder, h.name.to_lowercase()));
    out.extend(inside);
    out.truncate(max);
    out
}

/// The names under the home folder are kept in a file, not in memory: a search reads it line by line.
fn list_file() -> PathBuf {
    util::data_dir().join("files.idx")
}
static READING: AtomicBool = AtomicBool::new(false);

/// What programs make for themselves and nobody looks for by name.
fn junk(name: &str) -> bool {
    name.ends_with('~') || name.rsplit_once('.').is_some_and(|(_, e)| ["o", "obj", "rmeta", "rlib", "pdb", "ilk", "pyc", "tmp", "swp", "part"].iter().any(|j| e.eq_ignore_ascii_case(j)))
}
/// Read the names again, in the background, if the file is older than ten minutes.
pub fn warm() {
    let age = std::fs::metadata(list_file()).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
    if age.is_some_and(|a| a < Duration::from_secs(600)) || READING.swap(true, SeqCst) {
        return;
    }
    util::thread("file names", || {
        util::low_priority();
        if let Err(e) = write_names(&glib::home_dir(), &list_file()) {
            eprintln!("the names of the files: {e}");
        }
        READING.store(false, SeqCst);
    });
}
fn write_names(home: &Path, to: &Path) -> std::io::Result<()> {
    if let Some(d) = to.parent() {
        std::fs::create_dir_all(d)?;
    }
    let part = to.with_extension("part");
    // What somebody's files are called is nobody else's business.
    let mut w = BufWriter::new(std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&part)?);
    names(home, &mut w)?;
    w.flush()?;
    std::fs::rename(&part, to)
}
/// A line that begins with `>` names a folder; those after it are what is in it.
fn names(home: &Path, out: &mut impl Write) -> std::io::Result<()> {
    let mut dirs = vec![home.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        // Folders that say they only hold what can be made again, such as `target` of Rust.
        if dir.join("CACHEDIR.TAG").is_file() || far(&dir) {
            continue;
        }
        let (Some(whole), Ok(entries)) = (dir.to_str().filter(|d| !d.contains('\n')), std::fs::read_dir(&dir)) else { continue };
        writeln!(out, ">{whole}")?;
        for e in entries.flatten() {
            let name = e.file_name();
            // One that is no text, or has two lines, could not be opened by what is written here.
            let Some(name) = name.to_str().filter(|n| !n.contains('\n')) else { continue };
            let Ok(m) = e.metadata() else { continue };
            if junk(name) || ["node_modules", "__pycache__"].contains(&name) || of_no_use(&e.path(), home) {
                continue;
            }
            // Links are not followed, they can go round in circles. What they lead to counts for what they are.
            if m.is_dir() {
                dirs.push(e.path());
            }
            let folder = m.is_dir() || m.is_symlink() && e.path().is_dir();
            let time = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |t| t.as_secs());
            writeln!(out, "{}{time}\t{name}", if folder { 'd' } else { 'f' })?;
        }
    }
    Ok(())
}
/// On another computer, or behind a program that shows something as files. Looking through it would take for ever.
fn far(dir: &Path) -> bool {
    /// NFS, SMB in its three kinds, AFS, Ceph, FUSE and 9P.
    const FAR: [u32; 8] = [0x6969, 0x517b, 0xfe53_4d42, 0xff53_4d42, 0x5346_414f, 0x00c3_6400, 0x6573_5546, 0x0102_1997];
    let Ok(path) = std::ffi::CString::new(dir.as_os_str().as_encoded_bytes()) else { return true };
    let mut s: libc::statfs = unsafe { std::mem::zeroed() };
    unsafe { libc::statfs(path.as_ptr(), &mut s) != 0 || FAR.contains(&(s.f_type as u32)) }
}
/// How well a name answers: the whole of it, its beginning, the beginnings of its words, or somewhere inside.
fn rank(name: &str, query: &str, words: &[String]) -> u8 {
    let stem = name.rsplit_once('.').map_or(name, |n| n.0);
    if name == query || stem == query {
        0
    } else if name.starts_with(query) {
        1
    } else if words.iter().all(|w| name.match_indices(w.as_str()).any(|(i, _)| name[..i].chars().next_back().is_none_or(|c| !c.is_alphanumeric()))) {
        2
    } else {
        3
    }
}
fn pick(mut list: impl BufRead, only: &Only, query: &str, max: usize) -> Vec<Hit> {
    let words = words(query);
    if !asks(only, &words) {
        return vec![];
    }
    let query = words.join(" ");
    let (mut line, mut lower, mut dir) = (String::new(), String::new(), String::new());
    let mut found: Vec<((u8, Reverse<u64>), Hit)> = vec![];
    loop {
        line.clear();
        if !list.read_line(&mut line).is_ok_and(|n| n > 0) {
            break;
        }
        let l = line.trim_end_matches('\n');
        if let Some(d) = l.strip_prefix('>') {
            dir.clear();
            dir.push_str(d);
            continue;
        }
        let Some((head, name)) = l.split_once('\t') else { continue };
        lower.clear();
        lower.extend(name.chars().flat_map(char::to_lowercase));
        let folder = head.starts_with('d');
        if !words.iter().all(|w| lower.contains(w.as_str())) || !only.fits(&lower, folder) {
            continue;
        }
        let key = (rank(&lower, &query, &words), Reverse(head.get(1..).and_then(|t| t.parse().ok()).unwrap_or(0)));
        if found.len() < max || found.last().is_some_and(|f| key < f.0) {
            let at = found.partition_point(|f| f.0 <= key);
            found.insert(at, (key, Hit { name: name.into(), path: format!("{}/{name}", dir.trim_end_matches('/')), folder }));
            found.truncate(max);
        }
    }
    found.into_iter().map(|f| f.1).collect()
}
/// The best of what an index has found, and nothing that nobody looks for. Among equals the order stays.
fn best(found: Vec<Hit>, only: &Only, query: &str, max: usize) -> Vec<Hit> {
    let words = words(query);
    let whole = words.join(" ");
    let fits = |h: &Hit| !junk(&h.name) && only.fits(&h.name.to_lowercase(), h.folder);
    let mut v: Vec<(u8, Hit)> = found.into_iter().filter(fits).map(|h| (if words.is_empty() { 0 } else { rank(&h.name.to_lowercase(), &whole, &words) }, h)).collect();
    v.sort_by_key(|f| f.0);
    v.into_iter().take(max).map(|f| f.1).collect()
}
/// The same question as `search`, answered from the file of names. Empty until there is one.
pub fn quick(only: &Only, query: &str, max: usize) -> Vec<Hit> {
    warm();
    // Gone since the names were read: nobody is helped by those.
    let there = |h: &Hit| Path::new(&h.path).symlink_metadata().is_ok();
    std::fs::File::open(list_file()).map(|f| pick(BufReader::with_capacity(64 << 10, f), only, query, max)).unwrap_or_default().into_iter().filter(there).collect()
}

/// What `plocate` knows of the rest of the computer, if somebody has installed it. Its list is a day old at most.
fn located(home: &Path, only: &Only, words: &[String], max: usize) -> Vec<Hit> {
    let Some(program) = glib::find_program_in_path("plocate") else { return vec![] };
    let ending = if let Only::Ending(e) = only { Some(format!(".{e}")) } else { None };
    let all: Vec<&str> = words.iter().map(String::as_str).chain(ending.as_deref()).collect();
    if all.is_empty() {
        return vec![];
    }
    let limit = (max * 20).to_string();
    let run = std::process::Command::new(program).args(["-i", "-b", "-N", "-l", &limit, "--"]).args(all.iter().map(|w| literal(w))).stdin(std::process::Stdio::null()).output();
    let text = run.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    text.lines().map(PathBuf::from).filter(|p| !p.starts_with(home) && !of_the_system(p) && !of_no_use(p, home)).filter_map(hit).take(max).collect()
}
/// A word in which no letter stands for others.
fn literal(w: &str) -> String {
    let safe = w.chars().flat_map(|c| ['*', '?', '[', ']', '\\'].contains(&c).then_some('\\').into_iter().chain([c]));
    format!("*{}*", safe.collect::<String>())
}
/// Folders with what packages bring and the system keeps. Nobody looks for that by name.
fn of_the_system(p: &Path) -> bool {
    ["/usr", "/var", "/bin", "/sbin", "/lib", "/lib64", "/proc", "/sys", "/dev", "/run", "/snap", "/boot", "/tmp"].iter().any(|d| p.starts_with(d))
}

fn words(query: &str) -> Vec<String> {
    query.split_whitespace().map(|w| w.to_lowercase()).collect()
}
/// What programs keep for themselves: everything hidden, and what snaps have in the home folder.
fn of_no_use(path: &Path, home: &Path) -> bool {
    let own = path.strip_prefix(home).ok();
    own.is_some_and(|p| p.starts_with("snap")) || own.unwrap_or(path).iter().any(|p| p.as_encoded_bytes().starts_with(b"."))
}
fn hit(path: PathBuf) -> Option<Hit> {
    let folder = path.metadata().ok()?.is_dir();
    Some(Hit { name: path.file_name()?.to_string_lossy().into_owned(), path: path.to_string_lossy().into_owned(), folder })
}

/// A text as SPARQL writes it.
fn quoted(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"").replace(['\n', '\r'], " "))
}
/// The question to the index: every word somewhere in the name, below a folder or anywhere but there.
fn question(home: &str, below: bool, only: &Only, words: &[String], max: usize) -> String {
    let mut test: String = words.iter().map(|w| format!(" && CONTAINS(LCASE(?n), {})", quoted(w))).collect();
    if let Only::Ending(e) = only {
        test += &format!(" && STRENDS(LCASE(?n), {})", quoted(&format!(".{e}")));
    }
    let kind = if *only == Only::Folders { " ; nie:interpretedAs ?i . ?i a nfo:Folder" } else { "" };
    let not = if below { "" } else { "!" };
    format!(
        "SELECT ?u WHERE {{ GRAPH tracker:FileSystem {{ ?f a nfo:FileDataObject ; nfo:fileName ?n ; nie:url ?u ; nfo:fileLastModified ?m{kind} }} FILTER({not}STRSTARTS(?u, {}){test}) }} ORDER BY DESC(?m) LIMIT {max}",
        quoted(home)
    )
}
fn find(home: &Path, below: bool, only: &Only, words: &[String], max: usize) -> Result<Vec<Hit>> {
    let at = format!("{}/", gio::File::for_path(home).uri());
    // Some of them are of no use, or gone since.
    let rows = ask(&question(&at, below, only, words, max * 8))?;
    let path = |u: String| gio::File::for_uri(&u).path();
    let fits = |h: &Hit| only.fits(&h.name.to_lowercase(), h.folder);
    Ok(rows.into_iter().filter_map(path).filter(|p| !of_no_use(p, home)).filter_map(hit).filter(fits).take(max).collect())
}

/// Whether there is anything in the index. It is empty when it is switched off or has only begun.
fn indexed() -> bool {
    ask("SELECT ?f WHERE { GRAPH tracker:FileSystem { ?f a nfo:FileDataObject } } LIMIT 1").is_ok_and(|r| !r.is_empty())
}
/// Ask the index. The answer comes through a pipe: the first column of each line.
fn ask(question: &str) -> Result<Vec<String>> {
    let wrong = |e: glib::Error| Error(e.message().to_string());
    let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).map_err(wrong)?;
    let (mut from, to) = std::io::pipe()?;
    // It is written while we wait for the reply, and a pipe does not hold much.
    let reader = std::thread::spawn(move || {
        let mut b = vec![];
        from.read_to_end(&mut b).map(|_| b)
    });
    let fds = gio::UnixFDList::new();
    let handle = fds.append(&to).map_err(wrong)?;
    drop(to);
    let what = (question, glib::variant::Handle(handle), std::collections::HashMap::<String, glib::Variant>::new()).to_variant();
    let r = bus.call_with_unix_fd_list_sync(
        Some("org.freedesktop.LocalSearch3"),
        "/org/freedesktop/Tracker3/Endpoint",
        "org.freedesktop.Tracker3.Endpoint",
        "Query",
        Some(&what),
        None,
        gio::DBusCallFlags::NONE,
        5000,
        Some(&fds),
        gio::Cancellable::NONE,
    );
    // Our end of the pipe has to go, or the reader waits for more.
    drop(fds);
    r.map_err(wrong)?;
    let b = reader.join().map_err(|_| Error::new("the reader has stopped"))??;
    Ok(rows(&b))
}
/// Each line is the number of columns, their types, where they end, and then the texts, each with a zero behind it.
fn rows(b: &[u8]) -> Vec<String> {
    let number = |at: usize| Some(i32::from_ne_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize);
    let (mut out, mut at) = (vec![], 0);
    let mut line = || {
        let n = number(at).filter(|n| (1..64).contains(n))?;
        let (first, last) = (number(at + 4 + n * 4)?, number(at + n * 8)?);
        let texts = at + 4 + n * 8;
        let s = String::from_utf8_lossy(b.get(texts..texts.checked_add(first)?)?).into_owned();
        at = texts.checked_add(last)? + 1;
        Some(s)
    };
    while let Some(s) = line() {
        out.push(s);
    }
    out
}

/// Look through a folder, the upper floors first, for as long as `time` allows. Newest first, as the index has it.
fn look(home: &Path, only: &Only, words: &[String], max: usize, time: Duration) -> Vec<Hit> {
    let end = Instant::now() + time;
    let mut found: Vec<(SystemTime, PathBuf)> = vec![];
    let mut dirs = std::collections::VecDeque::from([home.to_path_buf()]);
    while let Some(d) = dirs.pop_front() {
        if Instant::now() > end {
            break;
        }
        for f in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let path = f.path();
            // Links are not followed: they may lead in circles.
            let Ok(kind) = f.file_type() else { continue };
            if of_no_use(&path, home) {
                continue;
            }
            let name = f.file_name().to_string_lossy().to_lowercase();
            if words.iter().all(|w| name.contains(w)) && only.fits(&name, kind.is_dir()) {
                found.push((f.metadata().and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH), path.clone()));
            }
            if kind.is_dir() {
                dirs.push_back(path);
            }
        }
    }
    found.sort_by_key(|f| std::cmp::Reverse(f.0));
    found.into_iter().filter_map(|f| hit(f.1)).take(max).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn questions_cannot_be_broken_out_of() {
        assert_eq!(quoted(r#"a"b\"#), r#""a\"b\\""#);
        let q = question("file:///home/a/", true, &Only::All, &words("Tax  2026\")"), 8);
        assert!(q.contains(r#"CONTAINS(LCASE(?n), "tax") && CONTAINS(LCASE(?n), "2026\")"))"#), "{q}");
        assert!(question("x", false, &Only::All, &words("a"), 8).contains("!STRSTARTS(?u, \"x\")"));
        let q = question("x", true, &Only::Ending("p\"f".into()), &[], 8);
        assert!(q.contains(r#"STRSTARTS(?u, "x") && STRENDS(LCASE(?n), ".p\"f"))"#), "{q}");
        assert!(question("x", true, &Only::Folders, &words("a"), 8).contains("a nfo:Folder }"));
    }
    #[test]
    fn reads_the_first_column() {
        let line = |a: &str, b: &str| {
            let (one, two) = (a.len() as i32, (a.len() + 1 + b.len()) as i32);
            let mut v: Vec<u8> = [2, 1, 2, one, two].iter().flat_map(|n: &i32| n.to_ne_bytes()).collect();
            v.extend(format!("{a}\0{b}\0").bytes());
            v
        };
        let mut b = line("file:///a", "x");
        b.extend(line("file:///ü", ""));
        assert_eq!(rows(&b), ["file:///a", "file:///ü"]);
        assert_eq!(rows(&b[..b.len() / 2]), ["file:///a"]);
        assert!(rows(&[]).is_empty() && rows(&[255; 40]).is_empty());
    }
    #[test]
    fn looks_through_folders_without_an_index() {
        let home = std::env::temp_dir().join(format!("smooth-files-{}", std::process::id()));
        for d in ["Letters/Tax 2026", ".cache/tax", "snap/tax"] {
            std::fs::create_dir_all(home.join(d)).unwrap();
        }
        std::fs::write(home.join("Letters/Tax 2026/old TAX form 2026.pdf"), b"").unwrap();
        std::fs::write(home.join("Letters/other.txt"), b"").unwrap();
        let v = look(&home, &Only::All, &words("2026 tax"), 8, Duration::from_secs(5));
        let one = look(&home, &Only::All, &words("form"), 8, Duration::from_secs(5));
        let pdf = look(&home, &Only::Ending("pdf".into()), &[], 8, Duration::from_secs(5));
        std::fs::remove_dir_all(&home).unwrap();
        assert_eq!(v.len(), 2, "{v:?}");
        assert_eq!((one.len(), one[0].name.as_str(), one[0].folder), (1, "old TAX form 2026.pdf", false));
        assert_eq!(pdf, one);
    }
    #[test]
    fn a_path_is_a_path() {
        let home = glib::home_dir().to_string_lossy().into_owned();
        assert_eq!(typed_path(r#" "/srv/My files/a - b.mp4" "#).as_deref(), Some("/srv/My files/a - b.mp4"));
        assert_eq!(typed_path("'/srv/it'").as_deref(), Some("/srv/it"));
        assert_eq!(typed_path("~/x y"), Some(format!("{home}/x y")));
        assert_eq!((typed_path("~"), typed_path("$HOME/a")), (Some(home.clone()), Some(format!("{home}/a"))));
        assert_eq!(typed_path("file:///srv/a%20b").as_deref(), Some("/srv/a b"));
        assert_eq!(typed_path("/").as_deref(), Some("/"));
        for no in ["", "~me", "note: this", "https://a.b/c d", "// that", "50% off", "a/b c", "$5", "1/2", "\"/srv"] {
            assert_eq!(typed_path(no), None, "{no}");
        }
    }
    #[test]
    fn a_path_with_spaces_leads_to_its_file() {
        let dir = std::env::temp_dir().join(format!("smooth path {}", std::process::id()));
        std::fs::create_dir_all(dir.join("Sub folder")).unwrap();
        std::fs::write(dir.join("Green Meadow - promo.mp4"), "").unwrap();
        std::fs::write(dir.join(".hidden"), "").unwrap();
        let names = |p: PathBuf| at(&p.to_string_lossy(), 8).into_iter().map(|h| h.name).collect::<Vec<_>>();
        assert_eq!(names(dir.join("Green Meadow - promo.mp4")), ["Green Meadow - promo.mp4"]);
        assert_eq!(names(dir.join("green mead")), ["Green Meadow - promo.mp4"]);
        assert_eq!(names(dir.clone())[1..], ["Sub folder", "Green Meadow - promo.mp4"]);
        assert_eq!(names(dir.join(".hi")), [".hidden"]);
        assert!(names(dir.join("nothing here")).is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn the_name_itself_comes_first() {
        let list = ">/a\nf30\t7fri4oz.bin\nf20\tmy 4oz take.wav\nf10\t4oz.wav\n>/b\nf40\tnotes.txt\n";
        let found: Vec<_> = pick(list.as_bytes(), &Only::All, "4OZ", 8).into_iter().map(|h| h.path).collect();
        assert_eq!(found, ["/a/4oz.wav", "/a/my 4oz take.wav", "/a/7fri4oz.bin"]);
        let of = |only: Only, q: &str| pick(list.as_bytes(), &only, q, 8).into_iter().map(|h| h.name).collect::<Vec<_>>();
        assert_eq!(of(Only::Ending("wav".into()), ""), ["my 4oz take.wav", "4oz.wav"], "the latest first");
        assert_eq!(of(Only::Ending("bin".into()), "4oz"), ["7fri4oz.bin"]);
        assert!(of(Only::Folders, "4oz").is_empty() && of(Only::All, "").is_empty() && of(Only::Apps, "4oz").is_empty());
        assert!(junk("x4oz.o") && junk("4oz.wav~") && !junk("4oz.wav"));
        let hit = |n: &str| Hit { name: n.into(), path: format!("/x/{n}"), folder: false };
        let v = best(vec![hit("a tax.pdf"), hit("tax.o"), hit("syntax.pdf"), hit("tax.pdf")], &Only::All, "Tax", 8);
        assert_eq!(v.iter().map(|h| h.name.as_str()).collect::<Vec<_>>(), ["tax.pdf", "a tax.pdf", "syntax.pdf"]);
    }
    #[test]
    fn the_list_of_names_leaves_out_what_can_be_made_again() {
        let home = std::env::temp_dir().join(format!("smooth-names-{}", std::process::id()));
        for d in ["Work/target/debug", "Work/node_modules/left-pad", ".cache", "snap/parcel", "Music"] {
            std::fs::create_dir_all(home.join(d)).unwrap();
        }
        for f in ["Work/target/CACHEDIR.TAG", "Work/target/debug/app", "Work/main.o", "Work/plan.txt", "Work/two\nlines", ".cache/a", "Music/Żółw.flac"] {
            std::fs::write(home.join(f), "").unwrap();
        }
        std::os::unix::fs::symlink(&home, home.join("Music/round")).unwrap();
        let to = home.join("data/files.idx");
        write_names(&home, &to).unwrap();
        let text = std::fs::read_to_string(&to).unwrap();
        let mode = std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&to).unwrap().permissions()) & 0o777;
        let of = |q: &str| pick(text.as_bytes(), &Only::All, q, 8).into_iter().map(|h| (h.path.replace(home.to_str().unwrap(), "~"), h.folder)).collect::<Vec<_>>();
        let (turtle, plan, round) = (of("żÓŁ"), of("plan"), of("round"));
        let nothing = ["app", "left", "main", "lines", "parcel"].map(of);
        std::fs::remove_dir_all(&home).unwrap();
        assert_eq!(turtle, [("~/Music/Żółw.flac".to_string(), false)]);
        assert_eq!((plan, round), (vec![("~/Work/plan.txt".to_string(), false)], vec![("~/Music/round".to_string(), true)]));
        assert!(nothing.iter().all(Vec::is_empty), "{nothing:?}");
        assert_eq!(mode, 0o600);
        assert!(!far(Path::new("/")) && far(Path::new("/does/not/exist")));
    }
    #[test]
    fn a_star_is_a_star() {
        assert_eq!((literal("a*b"), literal("[x]?")), ("*a\\*b*".into(), "*\\[x\\]\\?*".into()));
        assert!(of_the_system(Path::new("/usr/share/x")) && !of_the_system(Path::new("/srv/usr")) && !of_the_system(Path::new("/media/me/disk")));
    }
}
