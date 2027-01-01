//! New names, for many at once too. Names can change places: then one of them waits under another name.
use super::ctl::Stopped;
use super::run::{good_name, End, Fail, Run};
use super::sys;
use super::tree::go;
use crate::undo::Act;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// `exact`: nothing is asked when a name is taken, it fails.
pub(crate) fn rename(run: &mut Run, all: &[(PathBuf, PathBuf)], exact: bool) -> Result<(), Stopped> {
    run.many = all.len() > 1;
    run.ctl.more(0, all.len() as u64);
    let mut todo: Vec<(PathBuf, PathBuf)> = vec![];
    for (a, b) in all.iter().filter(|(a, b)| a != b) {
        let name = b.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if run.attempt(a, None, |_| good_name(&name))? == End::Done(()) {
            todo.push((a.clone(), b.clone()));
        }
    }
    let mut done = vec![];
    let r = steps(run, todo, exact, &mut done);
    run.out.made.extend(done.iter().map(|d| d.1.clone()));
    run.act(Act::Moved(done));
    r
}

/// Undo takes them back in the same way, so the order does not matter: only from where to where.
fn steps(run: &mut Run, mut todo: Vec<(PathBuf, PathBuf)>, exact: bool, done: &mut Vec<(PathBuf, PathBuf)>) -> Result<(), Stopped> {
    // Where something is that waits under another name: its own name, by the other one.
    let mut waits: HashMap<PathBuf, PathBuf> = HashMap::new();
    let mut r = Ok(());
    while !todo.is_empty() && r.is_ok() {
        let here: HashSet<PathBuf> = todo.iter().map(|t| t.0.clone()).collect();
        // First those whose new name nobody of us still has.
        let (ready, rest): (Vec<_>, Vec<_>) = todo.into_iter().partition(|(a, b)| !here.contains(b) || same(a, b));
        todo = rest;
        if ready.is_empty() {
            // Only circles are left. One step aside opens the first of them.
            let (a, b) = todo.remove(0);
            let aside = sys::temp(a.parent().unwrap_or(&a));
            match run.attempt(&a, None, |_| Ok(sys::rename_new(&a, &aside)?)) {
                Ok(End::Done(())) => {
                    waits.insert(aside.clone(), a);
                    todo.push((aside, b));
                }
                Ok(_) => {}
                Err(e) => r = Err(e),
            }
            continue;
        }
        for (a, b) in ready {
            let own = waits.get(&a).cloned().unwrap_or_else(|| a.clone());
            run.ctl.path(&own);
            match one(run, &a, &b, exact) {
                Ok(Some(at)) => {
                    waits.remove(&a);
                    done.push((own, at));
                }
                Ok(None) => {}
                Err(e) => {
                    r = Err(e);
                    break;
                }
            }
            run.ctl.did(0, 1);
        }
    }
    // What did not get its new name does not stay under a name nobody knows.
    for (aside, own) in waits {
        let (dir, name) = (own.parent().unwrap_or(&own), own.file_name().unwrap_or_default());
        for _ in 0..9 {
            let to = dir.join(sys::free(dir, name, false));
            if sys::rename_new(&aside, &to).is_ok() {
                if to != own {
                    done.push((own.clone(), to));
                }
                break;
            }
        }
    }
    r
}
/// The same file, in capitals, on a drive where that makes no difference.
fn same(a: &Path, b: &Path) -> bool {
    a.parent() == b.parent() && a.symlink_metadata().ok().zip(b.symlink_metadata().ok()).is_some_and(|(x, y)| sys::same(&x, &y) && std::os::unix::fs::MetadataExt::nlink(&x) == 1)
}
/// Gives back where it is now.
fn one(run: &mut Run, a: &Path, b: &Path, exact: bool) -> Result<Option<PathBuf>, Stopped> {
    let step = || super::admin::Step::Rename { from: a.into(), to: b.into() };
    let r = run.attempt(a, Some(&step), |_| {
        let r = if same(a, b) { std::fs::rename(a, b) } else { sys::rename_new(a, b) };
        match r {
            Ok(()) => Ok(true),
            Err(e) if sys::code(&e) == libc::EXDEV || !exact && sys::code(&e) == libc::EEXIST => Ok(false),
            Err(e) if sys::code(&e) == libc::EEXIST => Err(super::run::already(b)),
            Err(e) => Err(Fail::from(e)),
        }
    })?;
    match r {
        End::Done(true) => Ok(Some(b.into())),
        End::Done(false) => {
            // The name is taken, or it is on another drive: that is moving.
            let (acts, made) = (run.acts.len(), run.out.made.len());
            go(run, &[(a.into(), b.into())], true)?;
            run.out.made.truncate(made);
            let found = run.acts[acts..].iter().find_map(|x| if let Act::Moved(p) = x { p.iter().find(|p| p.0 == a).map(|p| p.1.clone()) } else { None });
            if found.is_some() {
                run.acts.retain(|x| !matches!(x, Act::Moved(p) if p.iter().any(|p| p.0 == a)));
            }
            Ok(found)
        }
        _ => Ok(None),
    }
}
