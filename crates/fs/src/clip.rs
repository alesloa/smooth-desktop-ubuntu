//! Files on the clipboard, in the ways Nautilus and others read and write them. Main thread.
use crate::entry::{file, is_address, path_of};
use smooth_kit::gio;
use smooth_kit::gtk::prelude::*;
use smooth_kit::{gdk, glib, t, task};
use std::cell::RefCell;
use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clip {
    pub paths: Vec<PathBuf>,
    /// To be moved, not copied.
    pub cut: bool,
}

/// `cut` or `copy`, then an address in each line. GNOME, Xfce, MATE and the icons on the desktop.
const GNOME: &str = "x-special/gnome-copied-files";
const URIS: &str = "text/uri-list";
/// `1` beside the addresses if they are cut.
const KDE: &str = "application/x-kde-cutselection";
/// Nobody waits longer for another program than this.
const WAIT: Duration = Duration::from_secs(10);

type Listener = Rc<dyn Fn()>;
thread_local! {
    /// What we have put there, for as long as it is there.
    static OURS: RefCell<Option<(Clip, HashSet<PathBuf>)>> = const { RefCell::new(None) };
    static LISTENERS: RefCell<Vec<Listener>> = const { RefCell::new(vec![]) };
    static BOARD: gdk::Clipboard = {
        let b = gdk::Display::default().expect("a display").clipboard();
        b.connect_changed(|b| {
            if !b.is_local() {
                OURS.set(None);
            }
            LISTENERS.with_borrow(Clone::clone).iter().for_each(|f| f());
        });
        b
    };
}

/// Without paths it is emptied: what was cut can be pasted once.
pub fn set(clip: &Clip) {
    let board = BOARD.with(Clone::clone);
    let ours = (!clip.paths.is_empty()).then(|| (clip.clone(), clip.paths.iter().cloned().collect()));
    // Before the board tells everybody.
    OURS.set(ours);
    let content = (!clip.paths.is_empty()).then(|| {
        let bytes = |mime: &str, text: String| gdk::ContentProvider::for_bytes(mime, &glib::Bytes::from_owned(text.into_bytes()));
        gdk::ContentProvider::new_union(&[bytes(GNOME, gnome(clip)), bytes(KDE, if clip.cut { "1" } else { "0" }.into()), provider(&clip.paths)])
    });
    if let Err(e) = board.set_content(content.as_ref()) {
        eprintln!("cannot use the clipboard: {e}");
    }
}
/// After `cut` was moved: it can be pasted once.
pub async fn pasted(cut: Clip) {
    let c = cut.clone();
    let left = task::background(move || left(c)).await.unwrap_or_default();
    // Somebody can have copied something else while that took its time.
    if get().await == Some(cut) {
        set(&left);
    }
}
/// What was stopped or left out is still where it was, and can be pasted again.
fn left(cut: Clip) -> Clip {
    Clip { paths: cut.paths.into_iter().filter(|p| p.symlink_metadata().is_ok()).collect(), ..cut }
}
fn gnome(clip: &Clip) -> String {
    let mut text = String::from(if clip.cut { "cut" } else { "copy" });
    clip.paths.iter().for_each(|p| text += &format!("\n{}", file(p).uri()));
    text
}
fn uris(paths: &[PathBuf]) -> String {
    paths.iter().map(|p| format!("{}\r\n", file(p).uri())).collect()
}
fn parse(lines: &str) -> Vec<PathBuf> {
    lines.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#') && (l.starts_with("file:") || is_address(l))).map(|l| path_of(&gio::File::for_uri(l))).collect()
}
fn parse_gnome(text: &str) -> Option<Clip> {
    let (how, files) = text.split_once('\n')?;
    let cut = match how.trim() {
        "cut" => true,
        "copy" => false,
        _ => return None,
    };
    Some(Clip { paths: parse(files.trim_end_matches('\0')), cut })
}

/// Waits for the program that has them.
pub async fn get() -> Option<Clip> {
    if let Some(c) = OURS.with_borrow(|o| o.as_ref().map(|(c, _)| c.clone())) {
        return Some(c);
    }
    let board = BOARD.with(Clone::clone);
    let formats = board.formats();
    let text = |b: Vec<u8>| String::from_utf8_lossy(&b).into_owned();
    let clip = if formats.contain_mime_type(GNOME) {
        parse_gnome(&text(read(&board, GNOME).await?))?
    } else if formats.contain_mime_type(URIS) {
        let cut = formats.contain_mime_type(KDE) && read(&board, KDE).await.is_some_and(|b| b.first() == Some(&b'1'));
        Clip { paths: parse(&text(read(&board, URIS).await?)), cut }
    } else if formats.contains_type(gdk::FileList::static_type()) {
        // From a program in a sandbox: GTK asks the portal for the files.
        let v = glib::future_with_timeout(WAIT, board.read_value_future(gdk::FileList::static_type(), glib::Priority::DEFAULT)).await.ok()?.ok()?;
        Clip { paths: v.get::<gdk::FileList>().ok()?.files().iter().map(path_of).collect(), cut: false }
    } else {
        return None;
    };
    (!clip.paths.is_empty()).then_some(clip)
}
async fn read(board: &gdk::Clipboard, mime: &str) -> Option<Vec<u8>> {
    let all = async {
        let (from, _) = board.read_future(&[mime], glib::Priority::DEFAULT).await.ok()?;
        let mut all = vec![];
        loop {
            let b = from.read_bytes_future(1 << 16, glib::Priority::DEFAULT).await.ok()?;
            if b.is_empty() {
                return Some(all);
            }
            all.extend_from_slice(&b);
        }
    };
    glib::future_with_timeout(WAIT, all).await.ok().flatten()
}

fn has_files(f: &gdk::ContentFormats) -> bool {
    f.contain_mime_type(GNOME) || f.contain_mime_type(URIS) || f.contains_type(gdk::FileList::static_type())
}
/// Pictures as they are, the best kind first, with the ending of the file.
const PICTURES: [(&str, &str); 7] =
    [("image/png", "png"), ("image/svg+xml", "svg"), ("image/jpeg", "jpg"), ("image/webp", "webp"), ("image/gif", "gif"), ("image/avif", "avif"), ("image/tiff", "tiff")];
fn has_data(f: &gdk::ContentFormats) -> bool {
    PICTURES.iter().any(|p| f.contain_mime_type(p.0))
        || f.contains_type(gdk::Texture::static_type())
        || f.contains_type(glib::Type::STRING)
        || f.contain_mime_type("text/plain;charset=utf-8")
        || f.contain_mime_type("text/plain")
}
/// Whether pasting would do something: files, or a picture or a text that becomes a file.
pub fn has_any() -> bool {
    let f = BOARD.with(|b| b.formats());
    has_files(&f) || has_data(&f)
}
/// Whether there are files, which can also be pasted as links.
pub fn has_paths() -> bool {
    has_files(&BOARD.with(|b| b.formats()))
}

/// Pictures and texts that are no files, written into `dir`.
pub async fn paste_data(dir: &Path) -> Option<PathBuf> {
    let board = BOARD.with(Clone::clone);
    let formats = board.formats();
    let (data, ending) = match PICTURES.iter().find(|p| formats.contain_mime_type(p.0)) {
        Some((mime, ending)) => (read(&board, mime).await?, *ending),
        None if formats.contains_type(gdk::Texture::static_type()) => {
            let t = glib::future_with_timeout(WAIT, board.read_texture_future()).await.ok()?.ok()??;
            (task::background(move || t.save_to_png_bytes().to_vec()).await.ok()?, "png")
        }
        None => {
            let t = glib::future_with_timeout(WAIT, board.read_text_future()).await.ok()?.ok()??;
            let ending = ending_of(&t);
            (t.as_str().as_bytes().to_vec(), ending)
        }
    };
    if data.is_empty() {
        return None;
    }
    let name = t!("Буфер обмена", "Clipboard", es: "Portapapeles", ar: "الحافظة", tw: "剪貼簿", fr: "Presse-papiers", de: "Zwischenablage", tr: "Pano", pl: "Schowek");
    let dir = dir.to_path_buf();
    match task::background(move || keep(&dir, name, ending, &data)).await.ok()? {
        Ok(p) => Some(p),
        Err(e) => {
            eprintln!("cannot paste: {e}");
            None
        }
    }
}
/// Under a name that is free, also if another program takes it in this moment.
fn keep(dir: &Path, base: &str, ending: &str, data: &[u8]) -> std::io::Result<PathBuf> {
    for n in 1..10000 {
        let p = dir.join(if n == 1 { format!("{base}.{ending}") } else { format!("{base} ({n}).{ending}") });
        match std::fs::File::create_new(&p) {
            Ok(mut f) => return f.write_all(data).map(|_| p.clone()).inspect_err(|_| _ = std::fs::remove_file(&p)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(std::io::ErrorKind::AlreadyExists.into())
}
/// Careful hints only, and never one that makes the text a program.
fn ending_of(text: &str) -> &'static str {
    let s = text.trim_start_matches('\u{feff}').trim();
    let head = s.chars().take(80).collect::<String>().to_ascii_lowercase();
    let begins = |all: &[&str]| all.iter().any(|b| head.starts_with(b));
    match () {
        _ if begins(&["<!doctype html", "<html>", "<html "]) => "html",
        _ if begins(&["<?xml "]) && s.ends_with('>') => "xml",
        _ if ((s.starts_with("{\"") || s.starts_with("{\n") || s.starts_with("{\r\n")) && s.ends_with('}')) || (s.starts_with("[{") && s.ends_with("}]")) => "json",
        _ if begins(&["# "]) && s.contains('\n') => "md",
        _ if begins(&["select "]) && s.ends_with(';') => "sql",
        _ if begins(&[".", "#"]) && s.contains('{') && s.contains(':') && s.ends_with('}') => "css",
        _ if begins(&["fn main()"]) && s.ends_with('}') => "rs",
        _ => "txt",
    }
}

/// Whether it waits to be moved, and is shown paler.
pub fn is_cut(path: &Path) -> bool {
    waits(path) == Some(true)
}
/// Whether it waits to be pasted again, and has a thin frame.
pub fn is_copied(path: &Path) -> bool {
    waits(path) == Some(false)
}
fn waits(path: &Path) -> Option<bool> {
    OURS.with_borrow(|o| o.as_ref().filter(|(_, all)| all.contains(path)).map(|(clip, _)| clip.cut))
}
pub fn on_change(f: impl Fn() + 'static) {
    BOARD.with(|_| ());
    LISTENERS.with_borrow_mut(|l| l.push(Rc::new(f)));
}
/// What a drag gives to other programs, and the other way round: files for those that know them, paths for a text.
pub fn provider(paths: &[PathBuf]) -> gdk::ContentProvider {
    let files: Vec<gio::File> = paths.iter().map(|p| file(p)).collect();
    let text = paths.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>().join("\n");
    gdk::ContentProvider::new_union(&[
        gdk::ContentProvider::for_value(&gdk::FileList::from_array(&files).to_value()),
        gdk::ContentProvider::for_bytes(URIS, &glib::Bytes::from_owned(uris(paths).into_bytes())),
        gdk::ContentProvider::for_value(&text.to_value()),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_written_the_way_nautilus_reads_them() {
        let c = Clip { paths: ["/home/user/My file.txt", "/a/b#1", "smb://nas/photos/x"].map(PathBuf::from).into(), cut: true };
        let text = gnome(&c);
        assert_eq!(text, "cut\nfile:///home/user/My%20file.txt\nfile:///a/b%231\nsmb://nas/photos/x");
        assert_eq!(parse_gnome(&text), Some(c.clone()));
        assert_eq!(parse_gnome("copy\nfile:///a\n\0"), Some(Clip { paths: vec!["/a".into()], cut: false }));
        assert_eq!((parse_gnome("x\nfile:///a"), parse_gnome("")), (None, None));
        assert_eq!(uris(&c.paths[..1]), "file:///home/user/My%20file.txt\r\n");
        assert_eq!(parse("# a comment\r\nfile:///a%20b\r\n\r\nno address\r\n"), [PathBuf::from("/a b")]);
    }
    #[test]
    fn what_a_stopped_move_left_can_be_pasted_again() {
        let d = crate::entry::scratch("clip");
        std::os::unix::fs::symlink("nowhere", d.join("link")).unwrap();
        let cut = |paths: &[&str]| Clip { paths: paths.iter().map(|p| d.join(p)).collect(), cut: true };
        assert_eq!(left(cut(&["gone", "link"])), cut(&["link"]));
        assert_eq!(left(cut(&["gone"])), cut(&[]), "once is enough");
        std::fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn texts_get_an_ending_but_never_one_of_a_program() {
        let all = [
            ("<!DOCTYPE html><p>", "html"),
            ("<?xml version='1.0'?><a/>", "xml"),
            ("{\"a\": 1}", "json"),
            ("[{\"a\":1}]", "json"),
            ("# Title\ntext", "md"),
            ("SELECT * FROM t;", "sql"),
            (".a { color: red }", "css"),
            ("fn main() { }", "rs"),
            ("#!/bin/sh\nrm", "txt"),
            ("hello", "txt"),
            ("# only a line", "txt"),
        ];
        for (text, is) in all {
            assert_eq!(ending_of(text), is, "{text}");
        }
    }
    #[test]
    fn what_was_copied_is_marked_otherwise_than_what_was_cut() {
        let (a, b) = (PathBuf::from("/home/user/a"), PathBuf::from("/home/user/b"));
        let mark = |p: &Path| (is_copied(p), is_cut(p));
        for cut in [false, true] {
            OURS.set(Some((Clip { paths: vec![a.clone()], cut }, [a.clone()].into())));
            assert_eq!((mark(&a), mark(&b)), ((!cut, cut), (false, false)));
        }
        OURS.set(None);
        assert_eq!(mark(&a), (false, false));
    }
    #[test]
    fn nothing_is_overwritten() {
        let d = crate::entry::scratch("clip");
        let keep = |t: &str| keep(&d, "Clipboard", "txt", t.as_bytes()).unwrap();
        assert_eq!([keep("a"), keep("b")], [d.join("Clipboard.txt"), d.join("Clipboard (2).txt")]);
        assert_eq!(std::fs::read_to_string(d.join("Clipboard.txt")).unwrap(), "a");
        std::fs::remove_dir_all(d).unwrap();
    }
}
