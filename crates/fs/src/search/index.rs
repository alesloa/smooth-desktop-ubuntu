//! What others know already: the index of GNOME (LocalSearch), and the list of all files that plocate keeps. Both can be behind
//! the times, so whoever asks has to look whether a file is still there.
use super::language::{Kind, Want};
use crate::thumbs::outside;
use crate::Cancel;
use smooth_kit::gio::prelude::*;
use smooth_kit::{gio, glib};
use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;

const MOST: usize = 5000;

pub fn ask(w: &Want, stop: &Cancel) -> Vec<PathBuf> {
    let mut all = gnome(w).unwrap_or_default();
    if !stop.is() {
        all.extend(plocate(w, stop));
    }
    all
}

fn plocate(w: &Want, stop: &Cancel) -> Vec<PathBuf> {
    let ending = w.endings.first().filter(|_| w.endings.len() == 1).map(|e| format!(".{e}"));
    let pieces: Vec<&str> = w.pieces().into_iter().chain(ending.as_deref()).collect();
    // It knows names alone, and compares letters with accents as they are.
    if pieces.is_empty() || !w.content.is_empty() || !pieces.iter().all(|p| p.is_ascii()) || !outside::there("plocate") {
        return vec![];
    }
    let most = MOST.to_string();
    let args: Vec<&OsStr> = ["--ignore-case", "--basename", "--null", "--limit", &most, "--"].into_iter().chain(pieces).map(OsStr::new).collect();
    let out = outside::output("plocate", &args, 32 << 20, stop).unwrap_or_default();
    out.split(|c| *c == 0).filter(|p| !p.is_empty()).map(|p| OsString::from_vec(p.to_vec()).into()).collect()
}

fn gnome(w: &Want) -> Option<Vec<PathBuf>> {
    let rows = query(&question(w)?)?;
    Some(rows.into_iter().filter_map(|u| gio::File::for_uri(&u).path()).collect())
}
/// A text as SPARQL writes it.
fn quoted(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"").replace(['\n', '\r'], " "))
}
fn question(w: &Want) -> Option<String> {
    let mut tests: Vec<String> = w.pieces().iter().filter(|p| p.is_ascii()).map(|p| format!("CONTAINS(LCASE(?n), {})", quoted(p))).collect();
    if !w.endings.is_empty() {
        let any: Vec<String> = w.endings.iter().map(|e| format!("STRENDS(LCASE(?n), {})", quoted(&format!(".{e}")))).collect();
        tests.push(format!("({})", any.join(" || ")));
    }
    let content: String = w.content.iter().map(|c| format!(" ?ie fts:match {} .", quoted(&format!("\"{}\"", c.replace('"', " "))))).collect();
    if tests.is_empty() && content.is_empty() {
        return None;
    }
    let inside = if content.is_empty() { String::new() } else { format!("GRAPH tracker:Documents {{{content} ?ie nie:isStoredAs ?f }} ") };
    let folders = if w.kind == Kind::Folders { " ?f nie:interpretedAs/a nfo:Folder ." } else { "" };
    let tests = if tests.is_empty() { String::new() } else { format!(" FILTER({})", tests.join(" && ")) };
    Some(format!("SELECT ?u WHERE {{ {inside}GRAPH tracker:FileSystem {{ ?f a nfo:FileDataObject ; nfo:fileName ?n ; nie:url ?u ; nfo:fileLastModified ?m .{folders} }}{tests} }} ORDER BY DESC(?m) LIMIT {MOST}"))
}
/// The answer comes through a pipe: the first column of each line.
fn query(question: &str) -> Option<Vec<String>> {
    let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).ok()?;
    let (mut from, to) = std::io::pipe().ok()?;
    // It is written while we wait for the reply, and a pipe does not hold much.
    let reader = std::thread::spawn(move || {
        let mut b = vec![];
        from.read_to_end(&mut b).map(|_| b)
    });
    let fds = gio::UnixFDList::new();
    let handle = fds.append(&to).ok()?;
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
        3000,
        Some(&fds),
        gio::Cancellable::NONE,
    );
    // Our end of the pipe has to go, or the reader waits for more.
    drop(fds);
    r.ok()?;
    Some(rows(&reader.join().ok()?.ok()?))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn questions_cannot_be_broken_out_of() {
        assert_eq!(quoted(r#"a"b\"#), r#""a\"b\\""#);
        let q = question(&Want::parse(r#"tax 2026\)"#)).unwrap();
        assert!(q.contains(r#"FILTER(CONTAINS(LCASE(?n), "tax") && CONTAINS(LCASE(?n), "2026\\)"))"#), "{q}");
        assert!(question(&Want::parse(".pdf:")).unwrap().contains(r#"STRENDS(LCASE(?n), ".pdf")"#));
        assert!(question(&Want::parse("size:>1mb")).is_none());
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
}
