//! Archives as jobs: they ask for passwords, and can be paused and stopped.
use super::ctl::Stopped;
use super::run::{entry, End, Fail, Run};
use super::{sys, tree, Answer, Question, Trouble};
use crate::archive::{self, Error, Hall};
use crate::undo::{Act, Record};
use std::path::{Path, PathBuf};

pub(crate) fn extract(run: &mut Run, file: &Path, inside: &[String], to: &Path) -> Result<(), Stopped> {
    run.enter([file, to])?;
    run.ctl.path(file);
    // A folder that is not there yet appears when it is complete.
    let new = to.symlink_metadata().is_err();
    let beside = if new { to.parent().unwrap_or(to) } else { to };
    let hall = run.attempt(to, None, |_| {
        std::fs::create_dir_all(beside)?;
        Ok(Hall::new(beside)?)
    })?;
    let End::Done(mut hall) = hall else { return Ok(()) };
    let mut password: Option<String> = None;
    loop {
        let (ctl, key) = (run.ctl, password.clone());
        let r = run.attempt(file, None, |_| {
            if !hall.all()?.is_empty() {
                hall = Hall::new(beside)?; // Once more, from the start.
            }
            let r = archive::unpack(file, inside, &hall.0, key.as_deref(), &mut |done, all, name| {
                ctl.at(done, all, name);
                ctl.go().is_ok()
            });
            match r {
                Ok(()) => Ok(None),
                Err(Fail::Password { wrong }) => Ok(Some(wrong)),
                Err(e) => Err(e),
            }
        })?;
        // What was good in a damaged archive is there as well.
        let End::Done(Some(wrong)) = r else { break };
        match run.ctl.ask(Question { item: entry(file), trouble: Trouble::Password { wrong }, more: false })?.0 {
            Answer::Password(p) => password = Some(p),
            _ => {
                run.failed(file, Fail::Password { wrong }.why());
                return Ok(());
            }
        }
    }
    let End::Done(all) = run.attempt(to, None, |_| Ok(hall.all()?))? else { return Ok(()) };
    if all.is_empty() {
        return Ok(());
    }
    let first = run.acts.len();
    let r = if new {
        let r = run.attempt(to, None, |_| {
            archive::open_up(&hall.0, Some(0o777), 0)?;
            Ok(sys::rename_new(&hall.0, to)?)
        })?;
        if r == End::Done(()) {
            return keep(run, vec![to.into()]);
        }
        Ok(())
    } else {
        tree::go(run, &all.iter().map(|(n, _)| (hall.0.join(n), to.join(n))).collect::<Vec<_>>(), true)
    };
    // To undo is to remove them again, not to move them back into a folder that is gone.
    let mut made = vec![];
    for a in run.acts.split_off(first) {
        match a {
            Act::Moved(all) => made.extend(all.iter().filter_map(|(_, at)| Record::of(None, at))),
            Act::Emptied(_) => {}
            a => run.acts.push(a),
        }
    }
    run.act(Act::Made(made));
    r
}
pub(crate) fn pack(run: &mut Run, from: &[PathBuf], to: &Path, password: Option<&str>) -> Result<(), Stopped> {
    run.enter(from.iter().map(|p| p.as_path()).chain([to]))?;
    let ctl = run.ctl;
    let (dir, name) = (to.parent().unwrap_or(to), to.file_name().unwrap_or_default());
    let r = run.attempt(to, None, |_| {
        let to = dir.join(sys::free(dir, name, false));
        let r = archive::pack(from, &to, password, &mut |done, all, name| {
            ctl.at(done, all, name);
            ctl.go().is_ok()
        });
        match r {
            Ok(()) => Ok(to),
            Err(Error::Stopped) => Err(Fail::Stop),
            Err(Error::Password { wrong }) => Err(Fail::Password { wrong }),
            Err(Error::Other(s)) => Err(Fail::Say(s)),
        }
    })?;
    if let End::Done(to) = r {
        keep(run, vec![to])
    } else {
        Ok(())
    }
}
fn keep(run: &mut Run, made: Vec<PathBuf>) -> Result<(), Stopped> {
    run.act(Act::Made(made.iter().filter_map(|p| Record::of(None, p)).collect()));
    run.out.made.extend(made);
    Ok(())
}
