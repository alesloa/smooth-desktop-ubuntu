//! Where a tab has been, and the address that was typed.
use smooth_fs::Location;
use smooth_kit::glib;
use std::path::{Path, PathBuf};

/// A place, what was chosen there when it was left, and how far it was scrolled.
#[derive(Clone, Debug, PartialEq)]
pub struct Stop {
    pub at: Location,
    pub chosen: Vec<PathBuf>,
    pub scroll: f64,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Trail {
    all: Vec<Stop>,
    pos: usize,
}
impl Trail {
    /// A new place drops those that were ahead.
    pub fn visit(&mut self, at: Location) {
        if self.all.get(self.pos).is_some_and(|s| s.at == at) {
            return;
        }
        self.all.truncate(self.pos + usize::from(!self.all.is_empty()));
        self.all.push(Stop { at, chosen: vec![], scroll: 0.0 });
        self.pos = self.all.len() - 1;
    }
    pub fn leave(&mut self, chosen: Vec<PathBuf>, scroll: f64) {
        if let Some(s) = self.all.get_mut(self.pos) {
            (s.chosen, s.scroll) = (chosen, scroll);
        }
    }
    /// `by` steps, back if it is less than nothing.
    pub fn step(&mut self, by: i32) -> Option<Stop> {
        let to = usize::try_from(self.pos as i32 + by).ok().filter(|i| *i < self.all.len() && by != 0)?;
        self.pos = to;
        self.all.get(to).cloned()
    }
    pub fn can(&self, by: i32) -> bool {
        usize::try_from(self.pos as i32 + by).is_ok_and(|i| i < self.all.len())
    }
    /// Those behind, the nearest first, or those ahead.
    pub fn list(&self, back: bool) -> Vec<(i32, Location)> {
        let at = |i: usize| (i as i32 - self.pos as i32, self.all[i].at.clone());
        if back {
            (0..self.pos.min(self.all.len())).rev().map(at).collect()
        } else {
            (self.pos + 1..self.all.len()).map(at).collect()
        }
    }
    /// The place the tab stands at is gone: the next step goes past it.
    pub fn forget(&mut self) {
        if self.pos < self.all.len() && self.all.len() > 1 {
            self.all.remove(self.pos);
            self.pos = self.pos.saturating_sub(1);
        }
    }
}

/// What to do with something that was typed or given to the program.
#[derive(Clone, Debug, PartialEq)]
pub enum Goal {
    Go(Location),
    /// A file: its folder with the file selected, or the file itself when it was typed.
    File(PathBuf),
    Missing(PathBuf),
    Nothing,
}
/// Asks the disk, so it belongs on a thread. `$HOME` and the like are known, and quotes around a path are taken away.
pub fn goal(text: &str, base: &Path) -> Goal {
    let text = text.trim();
    let text = ['"', '\''].iter().find_map(|q| text.strip_prefix(*q)?.strip_suffix(*q)).unwrap_or(text);
    let Some(at) = Location::parse(&variable(text, |n| std::env::var(n).ok()), base) else { return Goal::Nothing };
    settle(at)
}
fn variable(text: &str, get: impl Fn(&str) -> Option<String>) -> String {
    let Some(rest) = text.strip_prefix('$') else { return text.into() };
    let (name, rest) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    get(name.trim_matches(['{', '}'])).map_or_else(|| text.into(), |v| v + rest)
}
/// A path is a folder, an archive, another file, a place inside an archive, or nothing.
pub fn settle(at: Location) -> Goal {
    let Location::Folder(p) = at else { return Goal::Go(at) };
    let p = tidy(&p);
    match std::fs::metadata(&p) {
        Ok(m) if m.is_dir() => Goal::Go(Location::Folder(p)),
        Ok(_) if smooth_fs::archive::is(&p.to_string_lossy()) => Goal::Go(Location::Archive { file: p, inside: String::new() }),
        Ok(_) => Goal::File(p),
        Err(_) => {
            let archive = p.ancestors().skip(1).find(|a| smooth_fs::archive::is(&a.to_string_lossy()) && a.is_file());
            match archive.and_then(|a| Some((a, p.strip_prefix(a).ok()?))) {
                Some((a, inside)) => Goal::Go(Location::Archive { file: a.into(), inside: inside.to_string_lossy().into_owned() }),
                None if p.symlink_metadata().is_ok() => Goal::File(p),
                None => Goal::Missing(p),
            }
        }
    }
}
/// Without `.`, `..` and a slash at the end. Links stay as they are.
pub fn tidy(p: &Path) -> PathBuf {
    use std::path::Component::*;
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            CurDir => {}
            ParentDir => {
                out.pop();
            }
            _ => out.push(c),
        }
    }
    out
}
/// The nearest folder above that is still there.
pub fn nearest(p: &Path) -> PathBuf {
    p.ancestors().find(|a| a.is_dir()).map_or_else(glib::home_dir, Into::into)
}

/// How what is typed goes on: the folder to look in, and how the name begins.
pub fn split(text: &str, base: &Path) -> Option<(PathBuf, String)> {
    if text.contains("://") || text.is_empty() {
        return None;
    }
    let (dir, name) = text.rfind('/').map_or(("", text), |i| text.split_at(i + 1));
    let dir = if dir.is_empty() { base.to_path_buf() } else { Location::parse(dir, base)?.folder()?.to_path_buf() };
    Some((tidy(&dir), name.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(p: &str) -> Location {
        Location::Folder(p.into())
    }
    #[test]
    fn a_new_place_drops_those_ahead() {
        let mut t = Trail::default();
        for p in ["/a", "/b", "/b", "/c"] {
            t.visit(at(p));
        }
        t.leave(vec!["/c/x".into()], 340.0);
        assert_eq!(t.step(-1).map(|s| s.at), Some(at("/b")));
        assert_eq!(t.step(-1).map(|s| s.at), Some(at("/a")));
        assert_eq!(t.step(-1), None);
        assert_eq!(t.list(false), [(1, at("/b")), (2, at("/c"))]);
        assert_eq!(t.step(2), Some(Stop { at: at("/c"), chosen: vec!["/c/x".into()], scroll: 340.0 }));
        assert_eq!(t.list(true), [(-1, at("/b")), (-2, at("/a"))]);
        t.step(-2);
        t.visit(at("/d"));
        assert!(!t.can(1) && t.can(-1) && !t.can(-2));
    }
    #[test]
    fn a_place_that_is_gone_is_passed_by() {
        let mut t = Trail::default();
        for p in ["/a", "/gone", "/c"] {
            t.visit(at(p));
        }
        t.step(-1);
        t.forget();
        assert_eq!(t.step(1).map(|s| s.at), Some(at("/c")));
        assert_eq!(t.step(-1).map(|s| s.at), Some(at("/a")));
    }
    #[test]
    fn what_is_typed_becomes_a_place() {
        let dir = std::env::temp_dir().join(format!("smooth-goal-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("in side")).unwrap();
        std::fs::write(dir.join("a.txt"), "a").unwrap();
        std::fs::write(dir.join("b.zip"), "b").unwrap();
        for (text, want) in [
            ("in side", Goal::Go(Location::Folder(dir.join("in side")))),
            ("./in side/../in side/", Goal::Go(Location::Folder(dir.join("in side")))),
            ("\"in side\"", Goal::Go(Location::Folder(dir.join("in side")))),
            ("a.txt", Goal::File(dir.join("a.txt"))),
            ("none", Goal::Missing(dir.join("none"))),
            ("b.zip", Goal::Go(Location::Archive { file: dir.join("b.zip"), inside: String::new() })),
            ("b.zip/x/y", Goal::Go(Location::Archive { file: dir.join("b.zip"), inside: "x/y".into() })),
            ("trash:///", Goal::Go(Location::Trash)),
            ("smb://nas/a", Goal::Go(Location::Uri("smb://nas/a".into()))),
            (" ", Goal::Nothing),
        ] {
            assert_eq!(goal(text, &dir), want, "{text}");
        }
        assert_eq!(nearest(&dir.join("none/at/all")), dir);
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(variable("${X}/b", |n| (n == "X").then(|| "/a".into())), "/a/b");
        assert_eq!(variable("$NO/b", |_| None), "$NO/b");
    }
    #[test]
    fn completion_looks_in_the_right_folder() {
        let base = Path::new("/home/user");
        assert_eq!(split("Pic", base), Some((base.into(), "Pic".into())));
        assert_eq!(split("/usr/sh", base), Some(("/usr".into(), "sh".into())));
        assert_eq!(split("../o", base), Some(("/home".into(), "o".into())));
        assert_eq!(split("smb://x", base), None);
    }
}
