//! What the program was started with.
use super::trail::{settle, tidy, Goal};
use smooth_fs::Location;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Args {
    /// What to open, as it was given.
    pub open: Vec<String>,
    /// These are shown in their folder, selected.
    pub select: Vec<String>,
    pub new_window: bool,
    /// Stay in the background and answer on D-Bus for the other programs.
    pub service: bool,
}
impl Args {
    pub fn parse(all: &[String]) -> Args {
        let mut a = Args::default();
        let (mut select, mut only_names) = (false, false);
        for s in all {
            match s.as_str() {
                _ if only_names => a.open.push(s.clone()),
                "--" => only_names = true,
                "--select" | "-s" => select = true,
                "--new-window" | "-w" => a.new_window = true,
                "--service" => a.service = true,
                _ if s.starts_with("--select=") => a.select.push(s["--select=".len()..].into()),
                _ if s.starts_with('-') => eprintln!("unknown option {s}"),
                _ if select => a.select.push(s.clone()),
                _ => a.open.push(s.clone()),
            }
        }
        a
    }
}

/// A tab to open.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub at: Location,
    pub select: Vec<PathBuf>,
}
impl Target {
    pub fn new(at: Location) -> Target {
        Target { at, select: vec![] }
    }
}
/// Asks the disk, so it belongs on a thread. Files of one folder come in one tab. Gives back what is not there as well.
pub fn targets(a: &Args, cwd: &Path) -> (Vec<Target>, Vec<PathBuf>) {
    let (mut all, mut missing): (Vec<Target>, Vec<PathBuf>) = Default::default();
    let file = |p: PathBuf, all: &mut Vec<Target>| {
        let at = Location::Folder(p.parent().unwrap_or(Path::new("/")).into());
        match all.iter_mut().find(|t| t.at == at && !t.select.is_empty()) {
            Some(t) => t.select.push(p),
            None => all.push(Target { at, select: vec![p] }),
        }
    };
    for s in &a.open {
        match Location::parse(s, cwd).map(settle) {
            Some(Goal::Go(at)) => all.push(Target::new(at)),
            Some(Goal::File(p)) => file(p, &mut all),
            Some(Goal::Missing(p)) => missing.push(p),
            _ => {}
        }
    }
    for s in &a.select {
        let Some(Location::Folder(p)) = Location::parse(s, cwd) else { continue };
        let p = tidy(&p);
        if p.symlink_metadata().is_ok() {
            file(p, &mut all)
        } else {
            missing.push(p)
        }
    }
    (all, missing)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &str) -> Args {
        Args::parse(&s.split(' ').filter(|s| !s.is_empty()).map(Into::into).collect::<Vec<_>>())
    }
    #[test]
    fn options_are_told_from_names() {
        assert_eq!(args("/a --new-window /b"), Args { open: vec!["/a".into(), "/b".into()], new_window: true, ..Args::default() });
        assert_eq!(args("--select /a/x /a/y"), Args { select: vec!["/a/x".into(), "/a/y".into()], ..Args::default() });
        assert_eq!(args("--select=/a/x /b"), Args { select: vec!["/a/x".into()], open: vec!["/b".into()], ..Args::default() });
        assert_eq!(args("-- --service"), Args { open: vec!["--service".into()], ..Args::default() });
        assert!(args("--service").service);
    }
    #[test]
    fn files_are_selected_in_their_folder() {
        let dir = std::env::temp_dir().join(format!("smooth-args-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        for n in ["a b.txt", "b.txt"] {
            std::fs::write(dir.join(n), "").unwrap();
        }
        let uri = smooth_kit::glib::filename_to_uri(dir.join("a b.txt"), None).unwrap();
        let a = Args { open: vec![uri.into(), "b.txt".into(), "sub/".into(), "none".into(), "trash:///".into()], select: vec!["sub".into()], ..Args::default() };
        let (all, missing) = targets(&a, &dir);
        let here = Location::Folder(dir.clone());
        assert_eq!(all, [Target { at: here, select: vec![dir.join("a b.txt"), dir.join("b.txt"), dir.join("sub")] }, Target::new(Location::Folder(dir.join("sub"))), Target::new(Location::Trash)]);
        assert_eq!(missing, [dir.join("none")]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
