//! Finding files through the index GNOME already keeps (LocalSearch). Nothing is indexed here. Where there is no index,
//! a quick look through the user's folders has to do.
use crate::{Error, Result};
use gio::prelude::*;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub name: String,
    pub path: String,
    pub folder: bool,
}

/// Files and folders under the user's home whose name contains every word of `query`.
pub fn search(query: &str, max: usize) -> Result<Vec<Hit>> {
    let words = words(query);
    if words.is_empty() {
        return Ok(vec![]);
    }
    let home = glib::home_dir();
    match find(&home, true, &words, max) {
        Ok(v) if !v.is_empty() || indexed() => Ok(v),
        _ => Ok(walk(&home, &words, max, Duration::from_secs(1))),
    }
}
/// The same everywhere else, for those who have more indexed than their own folders. What is not in the index has
/// nothing to say, and says so at once.
pub fn elsewhere(query: &str, max: usize) -> Vec<Hit> {
    let words = words(query);
    if words.is_empty() {
        vec![]
    } else {
        find(&glib::home_dir(), false, &words, max).unwrap_or_default()
    }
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
fn question(home: &str, below: bool, words: &[String], max: usize) -> String {
    let words: String = words.iter().map(|w| format!(" && CONTAINS(LCASE(?n), {})", quoted(w))).collect();
    let not = if below { "" } else { "!" };
    format!(
        "SELECT ?u WHERE {{ GRAPH tracker:FileSystem {{ ?f a nfo:FileDataObject ; nfo:fileName ?n ; nie:url ?u ; nfo:fileLastModified ?m }} FILTER({not}STRSTARTS(?u, {}){words}) }} ORDER BY DESC(?m) LIMIT {max}",
        quoted(home)
    )
}
fn find(home: &Path, below: bool, words: &[String], max: usize) -> Result<Vec<Hit>> {
    let at = format!("{}/", gio::File::for_path(home).uri());
    // Some of them are of no use, or gone since.
    let rows = ask(&question(&at, below, words, max * 8))?;
    let path = |u: String| gio::File::for_uri(&u).path();
    Ok(rows.into_iter().filter_map(path).filter(|p| !of_no_use(p, home)).filter_map(hit).take(max).collect())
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
fn walk(home: &Path, words: &[String], max: usize, time: Duration) -> Vec<Hit> {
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
            if words.iter().all(|w| name.contains(w)) {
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
        let q = question("file:///home/a/", true, &words("Tax  2026\")"), 8);
        assert!(q.contains(r#"CONTAINS(LCASE(?n), "tax") && CONTAINS(LCASE(?n), "2026\")"))"#), "{q}");
        assert!(question("x", false, &words("a"), 8).contains("!STRSTARTS(?u, \"x\")"));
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
        let v = walk(&home, &words("2026 tax"), 8, Duration::from_secs(5));
        let one = walk(&home, &words("form"), 8, Duration::from_secs(5));
        std::fs::remove_dir_all(&home).unwrap();
        assert_eq!(v.len(), 2, "{v:?}");
        assert_eq!((one.len(), one[0].name.as_str(), one[0].folder), (1, "old TAX form 2026.pdf", false));
    }
}
