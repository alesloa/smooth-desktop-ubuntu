//! Clashes, stopping in the middle, taking back, the trash, and the helper of the administrator.
use super::run::Run;
use super::tests::{all, copy, fine, job, job_with, mv, put, text, Dir};
use super::*;
use crate::undo::{redo_text, undo_text};
use std::fs;
use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime};

fn age(p: &Path, seconds: u64) {
    fs::File::open(p).unwrap().set_modified(SystemTime::now() - Duration::from_secs(seconds)).unwrap();
}
fn why(o: &Outcome) -> Vec<&str> {
    o.failed.iter().map(|f| f.1.as_str()).collect()
}
fn no_parts(d: &Path) {
    assert!(all(d).iter().all(|n| !n.contains(".part")), "{:?}", all(d));
}
const NO: bool = false;

#[test]
fn a_name_that_is_taken() {
    let d = Dir::new("taken");
    let set = |n: &str| {
        let d = d.join(n);
        for f in ["a", "b", "c"] {
            put(&d.join("from").join(f), &format!("new {f}"));
            put(&d.join("to").join(f), &format!("old {f}"));
        }
        age(&d.join("from/a"), 100);
        age(&d.join("to/b"), 100);
        d
    };
    let from = |d: &Path| ["a", "b", "c"].map(|f| d.join("from").join(f));
    for moving in [false, true] {
        let work = |d: &Path| if moving { mv(&from(d), &d.join("to")) } else { copy(&from(d), &d.join("to")) };
        let now = |d: &Path| ["a", "b", "c"].map(|f| text(d.join("to").join(f)));
        let d = set(&format!("one-{moving}"));
        let (o, asked) = job(work(&d), vec![(Answer::Replace, NO), (Answer::KeepBoth, NO), (Answer::Skip, NO)]);
        assert!(o.failed.is_empty() && asked.len() == 3 && asked[0].more, "{asked:?}");
        assert!(matches!(&asked[0].trouble, Trouble::Exists { old } if old.path == d.join("to/a")));
        assert_eq!(now(&d), ["new a", "old b", "old c"]);
        assert_eq!(text(d.join("to/b (2)")), "new b");
        assert_eq!(o.made, [d.join("to/a"), d.join("to/b (2)")]);
        assert_eq!(all(&d.join("from")), if moving { vec!["c"] } else { vec!["a", "b", "c"] });
        // Replaced files are gone, so the way back ends here.
        let (o, _) = job(Work::Undo, vec![]);
        assert!(o.failed.is_empty(), "{o:?}");
        assert!(why(&job(Work::Undo, vec![]).0)[0].contains("can't be undone"));
        assert!(job(Work::Undo, vec![]).0.failed.is_empty());
        // The same for all, and only what is older.
        let d = set(&format!("older-{moving}"));
        let (_, asked) = job(work(&d), vec![(Answer::ReplaceOlder, true)]);
        assert_eq!((asked.len(), &now(&d)[..2]), (1, &["old a".to_string(), "new b".into()][..]));
        let d = set(&format!("stop-{moving}"));
        let (o, _) = job(work(&d), vec![(Answer::Replace, NO), (Answer::Stop, NO)]);
        assert!(o.stopped);
        assert_eq!(now(&d), ["new a", "old b", "old c"]);
        no_parts(&d);
    }
}

/// The old file is gone for good. Taking the new one away as well would leave neither of them.
#[test]
fn what_replaced_a_file_stays_when_it_is_taken_back() {
    for (moving, far) in [(false, false), (true, false), (true, true)] {
        let d = Dir::new(&format!("replaced-{moving}-{far}"));
        let other = if far { Dir::far("replaced") } else { None };
        if far && other.is_none() {
            continue;
        }
        let to = other.as_deref().unwrap_or(&d).join("to");
        put(&d.join("from/a"), "new a");
        put(&d.join("from/b"), "new b");
        put(&to.join("a"), "old a");
        let work = |f: &str| if moving { mv(&[d.join("from").join(f)], &to) } else { copy(&[d.join("from").join(f)], &to) };
        job(work("a"), vec![(Answer::Replace, NO)]);
        let (o, _) = job(Work::Undo, vec![]);
        assert!(why(&o)[0].contains("can't be undone"), "{o:?}");
        assert_eq!((text(to.join("a")), d.join("from/a").exists()), ("new a".into(), !moving));
        // What replaced nothing can go back.
        put(&d.join("from/a"), "newer a");
        let both = [d.join("from/a"), d.join("from/b")];
        job(if moving { mv(&both, &to) } else { copy(&both, &to) }, vec![(Answer::Replace, NO)]);
        let (o, _) = job(Work::Undo, vec![]);
        assert!(o.failed.is_empty(), "{o:?}");
        assert_eq!((all(&to), text(to.join("a")), text(d.join("from/b"))), (vec!["a".to_string()], "newer a".into(), "new b".into()));
    }
}

#[test]
fn folders_become_one() {
    for (moving, far) in [(false, false), (true, false), (true, true)] {
        let d = Dir::new(&format!("merge-{moving}-{far}"));
        let other = if far { Dir::far("merge") } else { None };
        if far && other.is_none() {
            continue;
        }
        let to = other.as_deref().unwrap_or(&d).join("to");
        put(&d.join("from/x/both"), "new");
        put(&d.join("from/x/only new"), "n");
        put(&d.join("from/x/deep/in"), "n");
        put(&d.join("from/x/odd"), "a file here");
        put(&to.join("x/both"), "old");
        put(&to.join("x/only old"), "o");
        put(&to.join("x/odd/folder"), "a folder there");
        let from = [d.join("from/x")];
        let w = || if moving { mv(&from, &to) } else { copy(&from, &to) };
        // Of the names that are taken both stay.
        let (o, asked) = job(w(), vec![(Answer::Merge, true), (Answer::KeepBoth, NO), (Answer::Skip, NO)]);
        assert!(o.failed.is_empty() && asked.len() == 3, "{asked:?} {o:?}");
        assert_eq!(all(&to.join("x")), ["both", "both (2)", "deep", "deep/in", "odd", "odd/folder", "only new", "only old"]);
        assert_eq!((text(to.join("x/both")), text(to.join("x/both (2)"))), ("old".into(), "new".into()));
        // What was left out is still there, the rest has gone.
        assert_eq!(all(&from[0]), if moving { vec!["odd"] } else { vec!["both", "deep", "deep/in", "odd", "only new"] });
        if moving {
            let (o, _) = job(Work::Undo, vec![]);
            assert!(o.failed.is_empty(), "{o:?}");
            assert_eq!(all(&from[0]), ["both", "deep", "deep/in", "odd", "only new"]);
            assert_eq!(all(&to.join("x")), ["both", "odd", "odd/folder", "only old"]);
            // All of it, and the folder goes too.
            fs::remove_file(d.join("from/x/odd")).unwrap();
            let (o, _) = job(w(), vec![(Answer::Merge, true), (Answer::Replace, NO)]);
            assert!(o.failed.is_empty() && !from[0].exists(), "{o:?} {:?}", all(&d));
            assert_eq!(text(to.join("x/both")), "new");
        }
    }
}

#[test]
fn stopped_in_the_middle() {
    let d = Dir::new("stopped");
    let Some(far) = Dir::far("stopped") else { return };
    put(&d.join("first/f"), "1");
    let big = d.join("second/big");
    put(&d.join("second/a"), "2");
    fs::write(&big, vec![7u8; 150 << 20]).unwrap();
    let before = all(&d);
    for moving in [false, true] {
        let from = [d.join("first"), d.join("second")];
        let w = if moving { mv(&from, &far) } else { copy(&from, &far) };
        let (o, _) = job_with(w, vec![], |c, e| {
            if matches!(e, Event::Progress(p) if p.bytes > 1 << 20) {
                c.stop();
            }
        });
        assert!(o.stopped && o.failed.is_empty(), "{o:?}");
        assert_eq!(all(&far), ["first", "first/f"], "the one that was finished stays");
        if moving {
            assert_eq!(all(&d), ["second", "second/a", "second/big"]);
        } else {
            assert_eq!(all(&d), before);
            fs::remove_dir_all(far.join("first")).unwrap();
        }
    }
}

/// A folder that is closed for writing is finished before the rest is.
#[test]
fn stopped_after_closed_folders() {
    let d = Dir::new("stopped-closed");
    let Some(far) = Dir::far("stopped-closed") else { return };
    for n in 0..12 {
        let at = d.join(format!("from/{n:02}"));
        put(&at.join("small"), "a");
        fs::write(at.join("big"), vec![1u8; 4 << 20]).unwrap();
        fs::set_permissions(at, fs::Permissions::from_mode(0o555)).unwrap();
    }
    for work in [copy(&[d.join("from")], &far), mv(&[d.join("from")], &far)] {
        let (o, _) = job_with(work, vec![], |c, e| {
            if matches!(e, Event::Progress(p) if p.bytes > 16 << 20) {
                c.stop()
            }
        });
        assert!(o.stopped && all(&far).is_empty(), "{o:?} {:?}", all(&far));
        assert_eq!(all(&d.join("from")).len(), 36);
    }
}
#[test]
fn a_pause_and_what_it_says_on_the_way() {
    let d = Dir::new("pause");
    let Some(far) = Dir::far("pause") else { return };
    fs::write(d.join("big"), vec![7u8; 120 << 20]).unwrap();
    let (mut seen, mut since, mut at): (Vec<Progress>, Option<Instant>, u64) = (vec![], None, 0);
    let out = {
        let (seen, since, at) = (&mut seen, &mut since, &mut at);
        job_with(copy(&[d.join("big")], &far), vec![], move |c, e| {
            let Event::Progress(p) = e else { return };
            if p.title.is_empty() {
                seen.push(p.clone());
            }
            if p.bytes > 0 && since.is_none() {
                c.pause(true);
                *since = Some(Instant::now());
                std::thread::sleep(Duration::from_millis(300));
                *at = c.now().bytes;
                std::thread::sleep(Duration::from_millis(300));
                assert_eq!(c.now().bytes, *at, "nothing goes on in a pause");
                c.pause(false);
            }
        })
    };
    assert!(out.0.failed.is_empty() && !out.0.stopped);
    let last = seen.last().unwrap();
    assert!(seen.iter().any(|p| p.bytes_all == 120 << 20 && p.items_all == 1), "{last:?}");
    assert!(seen.windows(2).all(|w| w[0].bytes <= w[1].bytes), "it never goes back");
    assert!(fs::read(far.join("big")).unwrap() == vec![7u8; 120 << 20]);
}

/// Somebody writes into a file after it was copied and before it would be removed.
#[test]
fn what_changes_during_a_move_stays() {
    let d = Dir::new("changes");
    let Some(far) = Dir::far("changes") else { return };
    put(&d.join("x/a"), "before");
    put(&d.join("x/c"), "c");
    fs::write(d.join("x/b"), vec![7u8; 100 << 20]).unwrap();
    let a = d.join("x/a");
    let new = d.join("x/new");
    let mut done = false;
    let (o, _) = job_with(mv(&[d.join("x")], &far), vec![], move |_, e| {
        if matches!(e, Event::Progress(p) if p.bytes > 1 << 20) && !std::mem::replace(&mut done, true) {
            put(&a, "after");
            put(&new, "new");
        }
    });
    assert!(why(&o)[0].contains("changed while it was being copied"), "{o:?}");
    assert_eq!((all(&d), text(d.join("x/a"))), (vec!["x".into(), "x/a".into(), "x/new".into()], "after".into()));
    assert_eq!((all(&far).len(), text(far.join("x/a"))), (4, "before".into()));
}

#[test]
fn one_after_the_other_on_the_same_drive() {
    let d = Dir::new("queue");
    let Some(far) = Dir::far("queue") else { return };
    let (tx, _rx) = async_channel::unbounded();
    let ctl = |id| Arc::new(Ctl::new(id, tx.clone(), String::new()));
    let (one, two, three) = (ctl(u64::MAX - 3), ctl(u64::MAX - 2), ctl(u64::MAX - 1));
    // Drives of their own, so that the other tests are not in the way.
    one.enter(vec![901, 902]).unwrap();
    three.enter(vec![903]).unwrap();
    let t = {
        let two = two.clone();
        std::thread::spawn(move || two.enter(vec![902, 904]).is_ok())
    };
    std::thread::sleep(Duration::from_millis(150));
    assert!(!t.is_finished(), "it waits");
    ctl::leave(one.id());
    assert!(t.join().unwrap());
    let t = {
        let three = three.clone();
        std::thread::spawn(move || three.enter(vec![904]).is_ok())
    };
    std::thread::sleep(Duration::from_millis(50));
    three.stop();
    assert!(!t.join().unwrap(), "one that waits can be stopped");
    ctl::leave(two.id());
    ctl::leave(three.id());
    assert_ne!(ctl::drive(&d), ctl::drive(&far));
    assert_eq!(ctl::drive(&d), ctl::drive(&d.join("not there yet")));
}

#[test]
fn new_names() {
    let d = Dir::new("names");
    for n in ["a", "b", "c", "d"] {
        put(&d.join(n), n);
    }
    let w = |p: &[(&str, &str)]| Work::Rename(p.iter().map(|(a, b)| (d.join(a), d.join(b))).collect());
    // A circle, a chain, and two that only change places.
    fine(w(&[("a", "b"), ("b", "c"), ("c", "a"), ("d", "e")]));
    let now = || ["a", "b", "c", "e"].map(|n| text(d.join(n)));
    assert_eq!(now(), ["c", "a", "b", "d"]);
    fine(w(&[("a", "b"), ("b", "a")]));
    assert_eq!(now(), ["a", "c", "b", "d"]);
    fine(Work::Undo);
    fine(Work::Undo);
    assert_eq!(all(&d), ["a", "b", "c", "d"]);
    assert!(["a", "b", "c", "d"].iter().all(|n| text(d.join(n)) == *n));
    assert_eq!(redo_text().unwrap(), "Redo rename");
    fine(Work::Redo);
    assert_eq!(now(), ["c", "a", "b", "d"]);
    fine(Work::Undo);
    // Only the capitals.
    fine(w(&[("a", "A")]));
    assert_eq!(all(&d), ["A", "b", "c", "d"]);
    // A name that somebody else has.
    let (o, asked) = job(w(&[("A", "b")]), vec![(Answer::KeepBoth, NO)]);
    assert_eq!((asked.len(), o.made), (1, vec![d.join("b (2)")]));
    for bad in ["x/y", "..", "."] {
        let (o, _) = job(Work::Rename(vec![(d.join("c"), d.join("z").join("..").join(bad))]), vec![(Answer::Skip, NO)]);
        assert!(bad == "x/y" || o.failed.len() == 1, "{bad}: {o:?}");
    }
    let long = "ü".repeat(200);
    let (o, _) = job(w(&[("c", &long)]), vec![(Answer::Skip, NO)]);
    assert!(why(&o)[0].contains("too long"), "{o:?}");
    assert_eq!(text(d.join("c")), "c");
    no_parts(&d);
}

#[test]
fn something_new_and_back() {
    let d = Dir::new("new");
    let folder = || Work::NewFolder { at: d.to_path_buf(), name: "New folder".into() };
    assert_eq!(fine(folder()), [d.join("New folder")]);
    assert_eq!(fine(folder()), [d.join("New folder (2)")]);
    let file = |name: &str, template| Work::NewFile { at: d.to_path_buf(), name: name.into(), template };
    fine(file("a.txt", None));
    let like = put(&d.join("like.odt"), "a template");
    fine(file("b.odt", Some(like.clone())));
    assert_eq!(text(d.join("b.odt")), "a template");
    assert_eq!(d.join("b.odt").metadata().unwrap().mode(), like.metadata().unwrap().mode());
    fine(Work::Link { from: vec![like.clone(), d.join("New folder")], to: d.join("New folder (2)") });
    assert_eq!(fs::read_link(d.join("New folder (2)/like.odt")).unwrap(), like);
    let (o, _) = job(file("a/b", None), vec![(Answer::Skip, NO)]);
    assert_eq!(why(&o), ["That name is not possible"]);
    // Back: links, the file of the template, the empty one, the folders.
    assert_eq!(undo_text().unwrap(), "Undo new item");
    for left in [5, 4, 3, 2] {
        fine(Work::Undo);
        assert_eq!(all(&d).len(), left, "{:?}", all(&d));
    }
    // The next one is the first folder, and that is not empty any more.
    put(&d.join("New folder/mine"), "");
    let (o, _) = job(Work::Undo, vec![]);
    assert!(why(&o)[0].contains("not empty"), "{o:?}");
    fs::remove_file(d.join("New folder/mine")).unwrap();
    fine(Work::Undo);
    assert_eq!((all(&d), undo_text()), (vec!["like.odt".into()], None));
    fine(Work::Redo);
    assert_eq!(all(&d), ["New folder", "like.odt"]);
    // A file that was written into is somebody's work.
    fine(file("c", None));
    put(&d.join("c"), "work");
    assert!(why(&job(Work::Undo, vec![]).0)[0].contains("has been changed"));
    assert_eq!(text(d.join("c")), "work");
}

#[test]
fn deleting_for_good() {
    let d = Dir::new("delete");
    let keep = put(&d.join("keep/f"), "keep");
    put(&d.join("x/shut/f"), "1");
    put(&d.join("x/.h"), "1");
    symlink(d.join("keep"), d.join("x/way")).unwrap();
    symlink(d.join("keep"), d.join("way")).unwrap();
    fs::set_permissions(d.join("x/shut"), fs::Permissions::from_mode(0o500)).unwrap();
    fine(Work::Delete(vec![d.join("x"), d.join("x/shut/f"), d.join("way")]));
    assert_eq!((all(&d), text(keep)), (vec!["keep".into(), "keep/f".into()], "keep".into()));
    let (o, asked) = job(Work::Undo, vec![]);
    assert!(asked.is_empty() && why(&o)[0].contains("can't be undone"));
    // Something in a folder that is closed: only that folder's owner can open it, and it is not what was chosen.
    put(&d.join("shut/f"), "1");
    fs::set_permissions(d.join("shut"), fs::Permissions::from_mode(0o500)).unwrap();
    let (o, asked) = job(Work::Delete(vec![d.join("shut/f")]), vec![(Answer::Retry, NO), (Answer::Skip, NO)]);
    assert!(asked.len() == 2 && matches!(asked[0].trouble, Trouble::Failed { admin: true, .. }) && o.failed.len() == 1, "{asked:?}");
    assert!(d.join("shut/f").exists());
}

#[test]
fn a_trash_of_its_own() {
    let d = Dir::new("trash");
    let share = d.join("share");
    put(&share.join("only-a-test"), "");
    let mut c = Command::new(std::env::current_exe().unwrap());
    c.args(["--exact", "ops::tests_wide::in_the_trash", "--ignored", "--nocapture"]).env("XDG_DATA_HOME", &share).env("HOME", &*d).env("SMOOTH_TEST_DIR", d.join("files"));
    let o = c.output().unwrap();
    assert!(o.status.success() && String::from_utf8_lossy(&o.stdout).contains("1 passed"), "{}\n{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
}
/// Only for `a_trash_of_its_own`.
#[test]
#[ignore]
fn in_the_trash() {
    let (Some(d), Some(share)) = (std::env::var_os("SMOOTH_TEST_DIR").map(PathBuf::from), std::env::var_os("XDG_DATA_HOME").map(PathBuf::from)) else { return };
    let t = share.join("Trash");
    let files = || all(&t.join("files"));
    let origin = |at: &Path, from: &Path| Entry { origin: Some(from.into()), ..run::entry(at) };
    for n in ["a.tar.gz", "b/c", "ü 1%", "x/a.tar.gz"] {
        put(&d.join(n), n);
    }
    fine(Work::Trash(["a.tar.gz", "b", "b/c", "ü 1%", "x/a.tar.gz"].iter().map(|n| d.join(n)).collect()));
    assert_eq!(all(&d), ["x"]);
    assert_eq!(files().len(), 5, "{:?}", files());
    // Back to where they were, each to its own place.
    assert_eq!(undo_text().unwrap(), "Undo delete");
    fine(Work::Undo);
    assert_eq!(all(&d), ["a.tar.gz", "b", "b/c", "x", "x/a.tar.gz", "ü 1%"]);
    assert_eq!((text(d.join("a.tar.gz")), text(d.join("x/a.tar.gz"))), ("a.tar.gz".into(), "x/a.tar.gz".into()));
    assert!(files().is_empty() && all(&t.join("info")).is_empty());
    fine(Work::Redo);
    assert_eq!(all(&d), ["x"]);
    // Something else has the name now: nothing is replaced, and it can be tried again.
    put(&d.join("b"), "other");
    let (o, _) = job(Work::Undo, vec![]);
    assert!(why(&o)[0].contains("Already exists"), "{o:?}");
    assert_eq!((all(&d).len(), text(d.join("b"))), (5, "other".into()));
    fs::remove_file(d.join("b")).unwrap();
    fine(Work::Undo);
    assert_eq!(all(&d).len(), 6);
    // Restored from the list of the trash, where its folder is gone.
    fine(Work::Trash(vec![d.join("x/a.tar.gz")]));
    fs::remove_dir(d.join("x")).unwrap();
    let at = t.join("files").join(&files()[0]);
    assert_eq!(fine(Work::Restore(vec![origin(&at, &d.join("x/a.tar.gz"))])), [d.join("x/a.tar.gz")]);
    assert!(files().is_empty() && all(&t.join("info")).is_empty());
    fine(Work::Undo);
    assert_eq!(files().len(), 1);
    fine(Work::Redo);
    assert!(files().is_empty() && d.join("x/a.tar.gz").exists());
    // A copy that is taken back goes to the trash, unless somebody has worked on it.
    fs::create_dir(d.join("to")).unwrap();
    fine(copy(&[d.join("b"), d.join("ü 1%")], &d.join("to")));
    put(&d.join("to/b/mine"), "mine");
    let (o, _) = job(Work::Undo, vec![]);
    assert!(why(&o).len() == 1 && why(&o)[0].contains("Kept"), "{o:?}");
    assert_eq!((all(&d.join("to")), files()), (vec!["b".into(), "b/c".into(), "b/mine".into()], vec!["ü 1%".into()]));
    fine(Work::Redo);
    assert!(d.join("to/ü 1%").exists());
    // A folder that is replaced is in the trash too, and comes back.
    let (o, _) = job(copy(&[d.join("b")], &d.join("to")), vec![(Answer::Replace, NO)]);
    assert!(o.failed.is_empty());
    assert_eq!(all(&d.join("to/b")), ["c"]);
    fine(Work::Undo);
    assert_eq!(all(&d.join("to/b")), ["c", "mine"]);
    // Stopped in the middle: the old folder is there as if nothing had been.
    fs::write(d.join("b/big"), vec![7u8; 60 << 20]).unwrap();
    let other = Dir::far("trash-from");
    if let Some(o) = &other {
        fine(copy(&[d.join("b")], o));
        let w = copy(&[o.join("b")], &d.join("to"));
        let (o, asked) = job_with(w, vec![(Answer::Replace, NO)], |c, e| {
            if matches!(e, Event::Progress(p) if p.bytes > 1 << 20) {
                c.stop();
            }
        });
        assert!(o.stopped && asked.len() == 1);
        assert_eq!(all(&d.join("to/b")), ["c", "mine"]);
    }
    fs::remove_file(d.join("b/big")).unwrap();
    // Where there is no trash nothing happens.
    if let Some(far) = Dir::far("trash") {
        put(&far.join("f"), "f");
        let (o, asked) = job(Work::Trash(vec![far.join("f")]), vec![(Answer::Skip, NO)]);
        assert!(asked.len() == 1 && o.failed.len() == 1 && far.join("f").exists(), "{o:?}");
        // A copy there can still be taken back, as what it was made from is the same.
        fine(copy(&[d.join("b")], &far));
        fine(Work::Undo);
        assert_eq!(all(&far), ["f"]);
    }
    put(&d.join("shut/f"), "");
    fs::set_permissions(d.join("shut"), fs::Permissions::from_mode(0o500)).unwrap();
    fine(Work::Trash(vec![d.join("shut")]));
    // One that is deleted for good from there takes the note on it along.
    let notes = all(&t.join("info")).len();
    let shut = t.join("files/shut");
    assert!(shut.exists() && t.join("info/shut.trashinfo").exists());
    fine(Work::Delete(vec![shut.clone()]));
    assert!(!shut.exists());
    assert_eq!((all(&t.join("info")).len(), t.join("info/shut.trashinfo").exists()), (notes - 1, false));
    put(&t.join("info/old.trashinfo"), "");
    assert!(files().len() > 2);
    fine(Work::EmptyTrash);
    assert!(files().is_empty() && all(&t.join("info")).is_empty());
    assert!(why(&job(Work::Undo, vec![]).0)[0].contains("can't be undone"));
}

/// The helper with all of its parts, only that `sudo` stands in for the window that asks for the password.
#[test]
fn the_helper_and_what_it_refuses() {
    use admin::{check, through, Over, Step};
    let d = Dir::new("helper");
    let copy = |from: &Path, to: &Path, over| Step::Copy { from: from.into(), to: to.into(), over };
    let a = put(&d.join("a"), "a");
    assert!(check(&copy(&a, &d.join("b"), Over::Ask)).is_ok());
    let way = d.join("way");
    symlink("/", &way).unwrap();
    for p in ["/", "/usr", "/usr/bin", "/etc", "/home", "/proc/1/mem", "/dev/sda", "a", "../a", "/a/../etc/passwd", ""] {
        assert!(check(&Step::Delete { at: p.into() }).is_err(), "{p}");
    }
    for p in ["way/etc", "way/usr/bin", "way/proc/1/mem", "x/../a", "none/a"] {
        assert!(check(&Step::Delete { at: d.join(p) }).is_err(), "{p}");
    }
    assert!(check(&copy(&a, Path::new("/etc"), Over::Replace)).is_err());
    assert!(check(&copy(&a, Path::new("/etc/smooth-test"), Over::Ask)).is_ok());
    let (tx, _rx) = async_channel::unbounded();
    let ctl = Ctl::new(1 << 50, tx, String::new());
    let helper = |before: &str| {
        let mut c = Command::new("sh");
        c.arg("-c")
            .arg(format!("{before} env SMOOTH_TEST_JOB=\"$2\" SMOOTH_TEST_SUM=\"$3\" PKEXEC_UID=$(id -u) \"$1\" --exact ops::tests_wide::as_the_helper --ignored --nocapture"))
            .arg("sh")
            .arg(std::env::current_exe().unwrap());
        c
    };
    // Without the rights it does nothing.
    let steps = [copy(&a, &d.join("b"), Over::Ask)];
    let Err(run::Fail::Say(s)) = through(&ctl, &steps, helper("exec")) else { panic!() };
    assert!(s.contains("not given") && !d.join("b").exists());
    if unsafe { libc::geteuid() } == 0 || std::env::var_os("SMOOTH_TEST_SUDO").is_none() {
        return;
    }
    // By hand: `SMOOTH_TEST_SUDO=1`, with a `sudo` that needs no password.
    let root = d.join("root");
    let sudo = |cmd: &str| assert!(Command::new("sudo").args(["-n", "sh", "-c", cmd, "sh"]).arg(&root).status().unwrap().success());
    sudo("mkdir -m 700 \"$1\" && echo old > \"$1/a\" && echo gone > \"$1/gone\" && mkdir \"$1/deep\"");
    let gone = root.join("gone");
    let steps = [
        copy(&a, &root.join("a"), Over::Ask),
        copy(&a, &root.join("new"), Over::Ask),
        Step::Move { from: root.join("new"), to: root.join("moved"), over: Over::Ask },
        Step::Delete { at: gone.clone() },
        Step::Folder { at: root.join("folder") },
        Step::Link { to: a.clone(), at: root.join("link") },
        Step::Rename { from: root.join("deep"), to: root.join("deeper") },
        Step::File { at: root.join("empty"), like: None },
    ];
    let bad = through(&ctl, &steps, helper("exec sudo -n")).unwrap();
    assert!(bad.len() == 1 && bad[0].0 == a && bad[0].1.contains("Already exists"), "{bad:?}");
    let one = [Step::Delete { at: "/usr".into() }, Step::Delete { at: root.join("moved") }];
    assert!(through(&ctl, &one, helper("exec sudo -n")).is_err(), "one bad step, and nothing is done");
    sudo("chmod 755 \"$1\"");
    assert_eq!(all(&root), ["a", "deeper", "empty", "folder", "link", "moved"]);
    assert_eq!((text(root.join("a")), text(root.join("moved")), root.join("moved").metadata().unwrap().uid()), ("old\n".into(), "a".into(), 0));
    // Another program of the user writes a job of its own while the password is being typed.
    let other = serde_json::to_string(&[Step::Delete { at: root.join("deeper") }]).unwrap();
    assert!(through(&ctl, &[Step::Folder { at: root.join("more") }], helper(&format!("printf %s '{other}' > \"$2\"; exec sudo -n"))).is_err());
    assert_eq!(all(&root), ["a", "deeper", "empty", "folder", "link", "moved"]);
    // Or it puts a link in the way, while the helper is busy with something else. One that was there before is no harm.
    fs::write(d.join("big"), vec![1u8; 300 << 20]).unwrap();
    put(&d.join("in/a"), "a");
    symlink(d.join("in"), d.join("link")).unwrap();
    let steps = [copy(&d.join("big"), &root.join("big"), Over::Ask), Step::Delete { at: d.join("link/a") }];
    let bad = std::thread::scope(|t| {
        t.spawn(|| {
            while fs::read_dir(&root).unwrap().count() < 7 {
                std::thread::sleep(Duration::from_millis(1));
            }
            fs::rename(d.join("in"), d.join("in2")).unwrap();
            symlink(&root, d.join("in")).unwrap();
        });
        through(&ctl, &steps, helper("exec sudo -n")).unwrap()
    });
    assert!(bad.len() == 1 && bad[0].1.contains("link in the way") && root.join("a").exists(), "{bad:?}");
    fs::remove_file(d.join("in")).unwrap();
    fs::rename(d.join("in2"), d.join("in")).unwrap();
    let steps = [Step::Delete { at: d.join("link/a") }, Step::Delete { at: root.join("big") }];
    assert!(through(&ctl, &steps, helper("exec sudo -n")).unwrap().is_empty() && !d.join("in/a").exists());
    // The same through a question: a folder that only the administrator may change.
    let steps = [copy(&a, &root.join("a"), Over::Replace)];
    assert!(through(&ctl, &steps, helper("exec sudo -n")).unwrap().is_empty());
    assert_eq!(text(root.join("a")), "a");
    sudo("rm -r \"$1\"");
}
/// Only for `the_helper_and_what_it_refuses`.
#[test]
#[ignore]
fn as_the_helper() {
    let Some(job) = std::env::var_os("SMOOTH_TEST_JOB") else { return };
    println!();
    std::process::exit(as_admin(Path::new(&job), &std::env::var("SMOOTH_TEST_SUM").unwrap_or_default()));
}
#[test]
fn a_drive_that_goes_away() {
    let (tx, rx) = async_channel::unbounded();
    let ctl = Ctl::new(1 << 51, tx, String::new());
    ctl.answer(Answer::Retry, NO);
    let mut run = Run::new(&ctl);
    run.answers(Answer::Skip);
    let gone = |e: i32| move |_: &mut Run| Err::<(), _>(std::io::Error::from_raw_os_error(e).into());
    assert!(run.attempt(Path::new("/a"), None, gone(libc::EACCES)).is_ok() && !run.dead);
    drop(rx);
    // Nothing else is tried there, and it is told once.
    assert!(run.attempt(Path::new("/b"), None, gone(libc::ENODEV)).is_err() && run.dead);
    assert_eq!(run.out.failed[1], ("/b".into(), "The drive is gone or does not answer".into()));
}

/// A drive that somebody has prepared: what looks like a trash leads to other files.
#[test]
fn a_trash_that_leads_elsewhere_keeps_them() {
    let d = Dir::new("led-away");
    let (can, own) = (d.join(format!(".Trash-{}", unsafe { libc::getuid() })), d.join("own"));
    put(&own.join("letter"), "mine");
    put(&own.join("note.trashinfo"), "mine");
    fs::create_dir_all(&can).unwrap();
    for n in ["files", "info", "expunged"] {
        symlink(&own, can.join(n)).unwrap();
    }
    let (tx, _rx) = async_channel::unbounded();
    let ctl = Ctl::new(1 << 51, tx, String::new());
    remove::empty(&mut Run::new(&ctl), &crate::trash::of_drive(&d)).unwrap();
    assert_eq!(all(&own), ["letter", "note.trashinfo"]);
    // A real one is emptied, and a link in it is only a link.
    ["files", "info", "expunged"].iter().for_each(|n| fs::remove_file(can.join(n)).unwrap());
    fs::create_dir(can.join("files")).unwrap();
    symlink(&own, can.join("files/link")).unwrap();
    remove::empty(&mut Run::new(&ctl), &crate::trash::of_drive(&d)).unwrap();
    assert_eq!((all(&can), all(&own).len()), (vec!["files".to_string()], 2));
}
/// By hand: `SMOOTH_TEST_DRIVE` is a folder on a drive where `a` and `A` are one name, such as a stick.
#[test]
#[ignore]
fn names_that_become_one() {
    let Some(at) = std::env::var_os("SMOOTH_TEST_DRIVE").map(PathBuf::from) else { return };
    let d = Dir::new("one-name");
    for moves in [false, true] {
        for (n, t) in [("x/A", "first"), ("x/a", "second"), ("x/Dir/1", "1"), ("x/dir/1", "2")] {
            put(&d.join(n), t);
        }
        let from = [d.join("x")];
        let (o, asked) = job(if moves { mv(&from, &at) } else { copy(&from, &at) }, vec![(Answer::Replace, true)]);
        println!("moves {moves}: asked {}, {o:?}\nthere: {:?}", asked.len(), all(&at));
        let mut texts: Vec<String> = all(&at).iter().map(|n| at.join(n)).filter(|p| p.is_file()).map(text).collect();
        texts.sort();
        let _ = fs::remove_dir_all(at.join("x"));
        assert_eq!(texts, ["1", "2", "first", "second"]);
        assert!(asked.is_empty() && o.failed.is_empty(), "{asked:?} {o:?}");
    }
}
/// By hand: `SMOOTH_TEST_DRIVE` is a folder on a small drive that may get full.
#[test]
#[ignore]
fn on_a_small_drive() {
    let Some(at) = std::env::var_os("SMOOTH_TEST_DRIVE").map(PathBuf::from) else { return };
    let d = Dir::new("small");
    let free = sys::space(&at).unwrap();
    fs::write(d.join("big"), vec![7u8; free as usize + (1 << 20)]).unwrap();
    put(&d.join("x/ok"), "ok");
    let before = all(&at);
    for w in [copy(&[d.join("big")], &at), mv(&[d.join("big")], &at)] {
        let (o, _) = job(w, vec![(Answer::Skip, NO)]);
        assert!(why(&o)[0].contains("Not enough space"), "{o:?}");
        assert_eq!(all(&at), before);
    }
    // It fits when the job begins, and then somebody else takes the room.
    fs::remove_file(d.join("big")).unwrap();
    let many = free * 3 / 4 / 500_000;
    (0..many).for_each(|n| {
        put(&d.join(format!("big/{n}")), "");
        fs::write(d.join(format!("big/{n}")), vec![7u8; 500_000]).unwrap();
    });
    let hog = at.join("hog");
    let (h, mut once) = (hog.clone(), false);
    let (o, asked) = job_with(mv(&[d.join("x"), d.join("big")], &at), vec![(Answer::Skip, true)], move |_, e| {
        if matches!(e, Event::Progress(p) if p.bytes > 1 << 20) && !std::mem::replace(&mut once, true) {
            let mut f = fs::File::create(&h).unwrap();
            while std::io::Write::write_all(&mut f, &[1; 4096]).is_ok() {}
        }
    });
    println!("asked {}, failed {}", asked.len(), o.failed.len());
    assert!(asked.len() == 1 && o.failed.iter().all(|f| f.1 == "The drive is full"));
    // Each of them is whole in one place at least.
    for n in 0..many {
        let whole = |p: PathBuf| p.join("big").join(n.to_string()).metadata().is_ok_and(|m| m.len() == 500_000);
        assert!(whole(d.to_path_buf()) || whole(at.clone()), "{n}");
    }
    assert_eq!(text(at.join("x/ok")), "ok");
    no_parts(&at);
    let _ = fs::remove_file(hog);
    fs::remove_dir_all(at.join("big")).unwrap();
    // Nobody knows how much is in such an archive until it is there. It stops before the drive is full, and leaves nothing.
    fs::write(d.join("zeros"), vec![0u8; 3 * free as usize]).unwrap();
    crate::archive::pack(&[d.join("zeros")], &d.join("z.tar.gz"), None, &mut |_, _, _| true).unwrap();
    crate::archive::pack(&[d.join("zeros")], &d.join("z.zip"), None, &mut |_, _, _| true).unwrap();
    let before = all(&at);
    for a in ["z.tar.gz", "z.zip"] {
        let (o, asked) = job(Work::Extract { file: d.join(a), inside: vec![], to: at.join("out") }, vec![(Answer::Retry, NO), (Answer::Skip, NO)]);
        println!("{a}: asked {}, {:?}", asked.len(), why(&o));
        assert!(asked.len() == 2 && o.failed.len() == 1 && all(&at) == before, "{:?}", all(&at));
    }
    // Names that it does not take.
    put(&d.join("n/a?b: c"), "1");
    put(&d.join("n").join("ü".repeat(127)), "2");
    symlink("x", d.join("n/link")).unwrap();
    let (o, asked) = job(copy(&[d.join("n")], &at), vec![(Answer::Skip, true)]);
    println!("names: asked {}, {:?}\nthere: {:?}", asked.len(), why(&o), all(&at));
    no_parts(&at);
    for n in ["n", "x", "big"] {
        let _ = fs::remove_dir_all(at.join(n)).or_else(|_| fs::remove_file(at.join(n)));
    }
}

/// By hand: `cargo test -p smooth-fs --profile fast speed -- --ignored --nocapture`, beside the programs for the same.
#[test]
#[ignore]
fn speed() {
    let d = Dir::new("speed");
    let run = |what: &str, f: &mut dyn FnMut()| {
        let t = std::time::Instant::now();
        f();
        println!("{what:<34}{:>8.0} ms", t.elapsed().as_secs_f64() * 1000.0);
    };
    let program = |what: &str, args: &[&str]| {
        run(what, &mut || {
            std::process::Command::new(args[0]).args(&args[1..]).current_dir(&*d).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().unwrap();
        })
    };
    let words: String = (0..400).map(|i| format!("{} some words of a text {}\n", i * 7919 % 1000, i * 31 % 97)).collect();
    for i in 0..20_000 {
        let p = d.join(format!("many/{:03}/{i}.txt", i % 200));
        if i < 200 {
            fs::create_dir_all(p.parent().unwrap()).unwrap();
        }
        fs::write(p, &words[..(i * 37) % words.len()]).unwrap();
    }
    let mut seed = 1u64;
    let noise: Vec<u8> = (0..4 << 20)
        .flat_map(|_| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 32).to_le_bytes()
        })
        .collect();
    fs::create_dir(d.join("big")).unwrap();
    for i in 0..8 {
        fs::write(d.join(format!("big/{i}")), if i % 2 == 0 { noise.clone() } else { words.repeat(2000).into_bytes() }).unwrap();
    }
    for what in ["many", "big"] {
        let from = [d.join(what)];
        fs::create_dir(d.join("to")).unwrap();
        run(&format!("copy {what}"), &mut || drop(fine(copy(&from, &d.join("to")))));
        program("  cp -a", &["cp", "-a", what, "to/cp"]);
        if let Some(far) = Dir::far("speed") {
            run(&format!("copy {what} to another drive"), &mut || drop(fine(copy(&from, &far))));
            program("  cp -a", &["cp", "-a", what, far.join("cp").to_str().unwrap()]);
        }
        run(&format!("delete {what}"), &mut || drop(fine(Work::Delete(vec![d.join("to").join(what)]))));
        program("  rm -r", &["rm", "-r", "to/cp"]);
        // 7z takes a minute for the big ones, by itself as well.
        for (end, by) in [
            ("zip", vec!["zip", "-qr", "by.zip", what]),
            ("tar.gz", vec!["tar", "czf", "by.tar.gz", what]),
            ("tar.zst", vec!["tar", "--zstd", "-cf", "by.tar.zst", what]),
            ("7z", vec!["7z", "a", "-mx5", "by.7z", what]),
        ] {
            if (what, end) == ("big", "7z") {
                continue;
            }
            let a = d.join(format!("{what}.{end}"));
            run(&format!("pack {what}.{end}"), &mut || drop(fine(Work::Pack { from: from.to_vec(), to: a.clone(), password: None })));
            program(&format!("  {}", by[0]), &by);
            println!("    {} / {} KB", a.metadata().unwrap().len() >> 10, d.join(format!("by.{end}")).metadata().map_or(0, |m| m.len() >> 10));
            run(&format!("  list {what}.{end}"), &mut || drop(crate::archive::list(&a, "", None, &crate::Cancel::default()).unwrap()));
            run(&format!("  unpack {what}.{end}"), &mut || drop(fine(Work::Extract { file: a.clone(), inside: vec![], to: d.join("to").join(end) })));
            fs::remove_file(d.join(format!("by.{end}"))).unwrap();
        }
        fs::remove_dir_all(d.join("to")).unwrap();
    }
}

/// Anything, from a seed.
struct Dice(u64);
impl Dice {
    fn of(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as usize % n
    }
    fn pick<'a, T>(&mut self, all: &'a [T]) -> &'a T {
        &all[self.of(all.len())]
    }
}
/// Every path below these folders, with what is in it.
type Seen = std::collections::BTreeMap<PathBuf, What>;
#[derive(PartialEq)]
struct What {
    data: Option<Vec<u8>>,
    mode: u32,
    /// Not of folders: it changes with each thing that comes or goes.
    time: Option<(i64, i64)>,
}
fn seen(tops: &[&Path]) -> Seen {
    let one = |p: PathBuf| {
        let m = p.symlink_metadata().unwrap();
        let data = if m.is_symlink() { Some(fs::read_link(&p).unwrap().into_os_string().into_encoded_bytes()) } else { m.is_file().then(|| fs::read(&p).unwrap()) };
        let time = (!m.is_dir()).then(|| (m.mtime(), m.mtime_nsec()));
        (p, What { data, mode: m.mode(), time })
    };
    tops.iter().flat_map(|t| all(t).into_iter().map(|n| t.join(n)).collect::<Vec<_>>()).map(one).collect()
}
fn grow(dice: &mut Dice, at: &Path, deep: usize, next: &mut u32) {
    for n in ["a", "b", "c.txt", "d.tar.gz"] {
        let p = at.join(n);
        match dice.of(5) {
            0 | 1 if deep > 0 => {
                fs::create_dir(&p).unwrap();
                grow(dice, &p, deep - 1, next);
                fs::set_permissions(&p, fs::Permissions::from_mode(*dice.pick(&[0o755, 0o700, 0o775, 0o750, 0o555]))).unwrap();
            }
            0..=2 => {
                // No two are the same, so one that is missing is missed.
                *next += 1;
                let size = *dice.pick(&[0, 10, 5000, 300_000]);
                fs::write(&p, [&next.to_le_bytes()[..], &vec![*next as u8; size]].concat()).unwrap();
                age(&p, *next as u64 * 1000);
                fs::set_permissions(p, fs::Permissions::from_mode(*dice.pick(&[0o644, 0o600, 0o755, 0o444]))).unwrap();
            }
            3 => {
                *next += 1;
                symlink(format!("nowhere/{next}"), p).unwrap();
            }
            _ => {}
        }
    }
}
/// Copies, moves and renames at random, with clashes, stops, and the way back. Whatever happens, nothing that was there is lost.
#[test]
fn nothing_is_ever_lost() {
    let Some(far) = Dir::far("random") else { return };
    let near = Dir::new("random");
    let seeds = std::env::var("SMOOTH_TEST_SEEDS").ok().and_then(|n| n.parse().ok()).unwrap_or(24);
    let turn = AtomicU64::new(0);
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| loop {
                let seed = turn.fetch_add(1, SeqCst);
                if seed >= seeds {
                    break;
                }
                let tops = [near.join(seed.to_string()), far.join(seed.to_string())];
                // The list of what can be undone belongs to the thread.
                std::thread::scope(|s| s.spawn(|| at_random(seed, &tops)).join()).unwrap_or_else(|_| panic!("seed {seed}"));
                let _ = Command::new("chmod").arg("-R").arg("u+rwX").args(&tops).status();
                tops.iter().for_each(|t| fs::remove_dir_all(t).unwrap());
            });
        }
    });
}
fn at_random(seed: u64, tops: &[PathBuf; 2]) {
    let (mut dice, mut next) = (Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15)), 0);
    for t in tops {
        fs::create_dir(t).unwrap();
        grow(&mut dice, t, 3, &mut next);
    }
    let tops: [&Path; 2] = [&tops[0], &tops[1]];
    for turn in 0..25 {
        let before = seen(&tops);
        let paths: Vec<&PathBuf> = before.keys().collect();
        let mut dirs: Vec<&Path> = before.iter().filter(|(_, w)| w.data.is_none()).map(|(p, _)| p.as_path()).collect();
        dirs.extend(tops);
        if paths.is_empty() {
            break;
        }
        let from: Vec<PathBuf> = (0..1 + dice.of(3)).map(|_| dice.pick(&paths).to_path_buf()).collect();
        let to = dice.pick(&dirs).to_path_buf();
        let work = match dice.of(5) {
            0 | 1 => copy(&from, &to),
            2 | 3 => mv(&from, &to),
            _ => Work::Rename(vec![(from[0].clone(), from[0].with_file_name(*dice.pick(&["a", "b", "c.txt", "new"])))]),
        };
        let replace = dice.of(4) == 0;
        let can = [Answer::Merge, Answer::KeepBoth, Answer::Skip, Answer::Merge, if replace { Answer::Replace } else { Answer::KeepBoth }];
        let answers: Vec<_> = (0..40).map(|_| (dice.pick(&can).clone(), dice.of(6) == 0)).map(|(a, all)| (a.clone(), all && a != Answer::Replace)).collect();
        let stop = if dice.of(3) == 0 { dice.of(12) } else { usize::MAX };
        let mut events = 0;
        let what = format!("seed {seed}, turn {turn}: {work:?}");
        let (o, asked) = job_with(work.clone(), answers.clone(), |c, _| {
            events += 1;
            if events > stop {
                c.stop();
            }
        });
        let after = seen(&tops);
        let what = format!("{what}\n{o:?}\n{:?}", asked.iter().zip(&answers).map(|(q, a)| (&q.item.path, &q.trouble, a)).collect::<Vec<_>>());
        assert!(after.keys().all(|p| !p.to_string_lossy().contains(".part")), "half a file is left. {what}");
        // What somebody replaced is gone, and nothing else.
        let over: Vec<&Path> =
            asked.iter().zip(&answers).filter(|(_, a)| a.0 == Answer::Replace).filter_map(|(q, _)| if let Trouble::Exists { old } = &q.trouble { Some(old.path.as_path()) } else { None }).collect();
        for (p, was) in &before {
            let (data, now) = (&was.data, after.get(p));
            let replaced = over.contains(&p.as_path());
            assert!(data.is_none() || replaced || after.values().any(|w| w.data == *data), "{} is lost. {what}", p.display());
            assert!(matches!(work, Work::Move { .. } | Work::Rename(_)) || replaced || now == Some(was), "{} is not as it was. {what}", p.display());
        }
        if dice.of(2) == 0 || undo_text().is_none() || o.made.is_empty() {
            continue;
        }
        let (u, _) = job(Work::Undo, vec![]);
        let back = seen(&tops);
        if u.failed.is_empty() && over.is_empty() {
            assert_eq!(back.keys().collect::<Vec<_>>(), before.keys().collect::<Vec<_>>(), "taken back: {u:?} {what}");
            let other: Vec<_> = back.iter().filter(|(p, w)| before.get(*p) != Some(w)).map(|(p, w)| (p, w.mode, w.time, before[p].mode, before[p].time)).collect();
            assert!(other.is_empty(), "taken back, but not the same: {other:?} {what}");
            let (r, _) = job(Work::Redo, vec![]);
            if r.failed.is_empty() {
                assert!(seen(&tops) == after, "done again, but not the same: {r:?} {what}");
            }
        }
        let now = seen(&tops);
        for (p, was) in &after {
            assert!(was.data.is_none() || now.values().any(|w| w.data == was.data), "{} is lost on the way back: {u:?} {what}", p.display());
        }
    }
}
/// Any folder comes out of an archive as it went in.
#[test]
fn archives_give_back_what_went_in() {
    let d = Dir::new("random-archives");
    std::thread::scope(|s| {
        for (n, &end) in crate::archive::endings().iter().enumerate() {
            let d = d.join(end);
            s.spawn(move || {
                for seed in 0..6 {
                    let d = d.join(seed.to_string());
                    let from = d.join("from");
                    fs::create_dir_all(&from).unwrap();
                    let mut dice = Dice(seed * 1000 + n as u64);
                    grow(&mut dice, &from, 3, &mut 0);
                    // Folders stay open for their owner, nobody gets more than a new folder gives them, and times are
                    // kept to the second.
                    let may = libc::S_IFMT | fs::metadata(&from).unwrap().mode();
                    let what = |w: What| {
                        let (file, folder) = (w.mode & libc::S_IFMT == libc::S_IFREG, w.data.is_none());
                        (w.data, if folder { w.mode | 0o700 } else { w.mode } & may, w.time.filter(|_| file).map(|t| t.0))
                    };
                    let whole = |at: &Path| seen(&[at]).into_iter().map(|(p, w)| (p.strip_prefix(at).unwrap().to_path_buf(), what(w))).collect::<Vec<_>>();
                    let file = d.join(format!("x.{end}"));
                    let password = (seed % 2 == 1 && matches!(end, "zip" | "7z")).then(|| "secret ü".to_string());
                    fine(Work::Pack { from: vec![from.clone()], to: file.clone(), password: password.clone() });
                    fs::create_dir(d.join("to")).unwrap();
                    let (o, _) = job(Work::Extract { file, inside: vec![], to: d.join("to") }, password.into_iter().map(|p| (Answer::Password(p), NO)).collect());
                    assert!(o.failed.is_empty() && !o.stopped, "{end} {seed}: {o:?}");
                    let (a, b) = (whole(&from), whole(&d.join("to/from")));
                    let other: Vec<_> = a.iter().zip(&b).filter(|(a, b)| a != b).map(|(a, b)| ((&a.0, a.1 .1, a.1 .2), (&b.0, b.1 .1, b.1 .2))).collect();
                    assert!(a.len() == b.len() && other.is_empty(), "{end} {seed}: {} {} {other:?}", a.len(), b.len());
                }
            });
        }
    });
}

#[test]
fn a_link_can_have_a_name_of_its_own() {
    let d = Dir::new("link-as");
    let to = put(&d.join("far/report.pdf"), "x");
    let as_ = |name: &str| Work::LinkAs { from: to.clone(), to: d.to_path_buf(), name: name.into() };
    assert_eq!(fine(as_("Mine")), [d.join("Mine")]);
    assert_eq!(fs::read_link(d.join("Mine")).unwrap(), to);
    assert_eq!(fine(as_("Mine")).len(), 1, "a taken name is never written over");
    assert_eq!(fs::read_link(d.join("Mine")).unwrap(), to);
    let (o, _) = job(as_("a/b"), vec![(Answer::Skip, NO)]);
    assert_eq!(why(&o), ["That name is not possible"]);
    fine(Work::Undo);
    fine(Work::Undo);
    assert_eq!(all(&d), ["far", "far/report.pdf"]);
}
#[test]
fn a_template_that_may_be_run_gives_such_a_file() {
    use std::os::unix::fs::PermissionsExt;
    let d = Dir::new("template-runs");
    let like = put(&d.join("like.sh"), "#!/bin/sh\n");
    fs::set_permissions(&like, fs::Permissions::from_mode(0o700)).unwrap();
    fine(Work::NewFile { at: d.to_path_buf(), name: "new.sh".into(), template: Some(like) });
    let mode = d.join("new.sh").metadata().unwrap().mode();
    assert_eq!((mode & 0o100, mode >> 2 & 0o111), (0o100, mode & 0o111), "{mode:o}: whoever reads it may run it");
}
