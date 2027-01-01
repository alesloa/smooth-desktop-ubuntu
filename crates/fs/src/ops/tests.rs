//! With real files, on the disk the tests are built on and on the one in memory.
use super::*;
use std::fs;
use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};
use std::time::{Duration, SystemTime};

/// A folder of its own for each test, gone at the end.
pub(crate) struct Dir(PathBuf);
impl Dir {
    pub fn new(name: &str) -> Dir {
        let base = std::env::current_exe().unwrap().parent().unwrap().join("files-of-tests");
        Dir::at(&base, name)
    }
    fn at(base: &Path, name: &str) -> Dir {
        let d = base.join(format!("{name}-{}", crate::entry::mine()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
    /// On another file system, if there is one.
    pub fn far(name: &str) -> Option<Dir> {
        let shm = Path::new("/dev/shm");
        let d = shm.is_dir().then(|| Dir::at(shm, &format!("smooth-{name}")))?;
        (d.metadata().unwrap().dev() != std::env::current_exe().unwrap().metadata().unwrap().dev()).then_some(d)
    }
}
impl std::ops::Deref for Dir {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::process::Command::new("chmod").arg("-R").arg("u+rwX").arg(&self.0).status();
        let _ = fs::remove_dir_all(&self.0);
    }
}
pub(crate) fn put(p: &Path, text: &str) -> PathBuf {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
    p.into()
}
pub(crate) fn text(p: impl AsRef<Path>) -> String {
    fs::read_to_string(p.as_ref()).unwrap_or_else(|e| panic!("{}: {e}", p.as_ref().display()))
}
/// Everything in a folder, in order.
pub(crate) fn all(d: &Path) -> Vec<String> {
    let (mut out, mut next) = (vec![], vec![d.to_path_buf()]);
    while let Some(p) = next.pop() {
        for e in fs::read_dir(&p).unwrap().flatten() {
            out.push(e.path().strip_prefix(d).unwrap().to_string_lossy().into_owned());
            if e.file_type().unwrap().is_dir() {
                next.push(e.path());
            }
        }
    }
    out.sort();
    out
}
/// Runs a job on this thread, and answers its questions in turn. Gives back what it asked.
pub(crate) fn job(work: Work, answers: Vec<(Answer, bool)>) -> (Outcome, Vec<Question>) {
    job_with(work, answers, |_, _| {})
}
pub(crate) fn job_with(work: Work, answers: Vec<(Answer, bool)>, mut on: impl FnMut(&Ctl, &Event) + Send) -> (Outcome, Vec<Question>) {
    let (tx, rx) = async_channel::unbounded();
    let ctl = Ctl::new(next(), tx, String::new());
    std::thread::scope(|s| {
        let c = &ctl;
        let asks = s.spawn(move || {
            let (mut asked, mut answers) = (vec![], answers.into_iter());
            // `on` sees more than the window does, or a fast drive would be done before the first look.
            while let Ok(e) = rx.try_recv().or_else(|e| {
                std::thread::sleep(Duration::from_micros(200));
                if e.is_closed() {
                    Err(e)
                } else {
                    Ok(Event::Progress(Progress { title: "a look".into(), ..c.now() }))
                }
            }) {
                on(c, &e);
                match e {
                    Event::Ask(q) => {
                        asked.push(q);
                        let (a, all) = answers.next().unwrap_or((Answer::Stop, false));
                        c.answer(a, all);
                    }
                    Event::Done(_) => break,
                    Event::Progress(_) => {}
                }
            }
            asked
        });
        let out = perform(&ctl, &work);
        ctl::leave(ctl.id());
        ctl.end(out.clone());
        (out, asks.join().unwrap())
    })
}
fn next() -> u64 {
    static N: AtomicU64 = AtomicU64::new(1 << 40);
    N.fetch_add(1, SeqCst)
}
/// One that has to work without a question.
pub(crate) fn fine(work: Work) -> Vec<PathBuf> {
    let (o, asked) = job(work, vec![]);
    assert!(asked.is_empty() && o.failed.is_empty() && !o.stopped, "{asked:?} {o:?}");
    o.made
}
pub(crate) fn copy(from: &[PathBuf], to: &Path) -> Work {
    Work::Copy { from: from.into(), to: to.into() }
}
pub(crate) fn mv(from: &[PathBuf], to: &Path) -> Work {
    Work::Move { from: from.into(), to: to.into() }
}
fn attr(p: &Path, set: Option<&str>) -> Option<Vec<u8>> {
    let (p, n) = (sys::c(p).unwrap(), c"user.smooth.test");
    if let Some(v) = set {
        assert_eq!(unsafe { libc::setxattr(p.as_ptr(), n.as_ptr(), v.as_ptr().cast(), v.len(), 0) }, 0, "{}", std::io::Error::last_os_error());
    }
    let mut b = vec![0u8; 100];
    let n = unsafe { libc::getxattr(p.as_ptr(), n.as_ptr(), b.as_mut_ptr().cast(), 100) };
    (n >= 0).then(|| b[..n as usize].to_vec())
}
const OLD: Duration = Duration::from_nanos(1_000_000_000_123_456_789);

/// A folder with one of everything.
fn zoo(d: &Path) -> PathBuf {
    let z = d.join("zoo");
    put(&z.join("a/b/deep.txt"), "deep");
    put(&z.join("run.sh"), "#!/bin/sh");
    fs::set_permissions(z.join("run.sh"), fs::Permissions::from_mode(0o751)).unwrap();
    attr(&z.join("run.sh"), Some("kept"));
    put(&z.join("first"), "one file, two names");
    fs::hard_link(z.join("first"), z.join("second")).unwrap();
    symlink("a/b/deep.txt", z.join("link")).unwrap();
    symlink("/nowhere/at all", z.join("broken")).unwrap();
    symlink(".", z.join("round")).unwrap();
    let p = sys::c(&z.join("pipe")).unwrap();
    assert_eq!(unsafe { libc::mkfifo(p.as_ptr(), 0o640) }, 0);
    fs::create_dir(z.join("empty")).unwrap();
    put(&z.join("shut/in.txt"), "in");
    let holes = fs::File::create(z.join("holes")).unwrap();
    std::os::unix::fs::FileExt::write_all_at(&holes, b"start", 0).unwrap();
    std::os::unix::fs::FileExt::write_all_at(&holes, b"end", 40 << 20).unwrap();
    fs::File::open(z.join("run.sh")).unwrap().set_modified(SystemTime::UNIX_EPOCH + OLD).unwrap();
    fs::set_permissions(z.join("shut"), fs::Permissions::from_mode(0o555)).unwrap();
    fs::File::open(z.join("shut")).unwrap().set_modified(SystemTime::UNIX_EPOCH + OLD).unwrap();
    z
}
fn is_zoo(z: &Path) {
    assert_eq!(all(z), ["a", "a/b", "a/b/deep.txt", "broken", "empty", "first", "holes", "link", "pipe", "round", "run.sh", "second", "shut", "shut/in.txt"]);
    let m = z.join("run.sh").metadata().unwrap();
    assert_eq!((m.mode() & 0o7777, m.modified().unwrap()), (0o751, SystemTime::UNIX_EPOCH + OLD));
    assert_eq!(attr(&z.join("run.sh"), None).unwrap(), b"kept");
    assert_eq!(z.join("first").metadata().unwrap().ino(), z.join("second").metadata().unwrap().ino());
    assert_eq!(fs::read_link(z.join("broken")).unwrap(), Path::new("/nowhere/at all"));
    assert_eq!(fs::read_link(z.join("link")).unwrap(), Path::new("a/b/deep.txt"));
    let h = z.join("holes").metadata().unwrap();
    assert_eq!(h.len(), (40 << 20) + 3);
    assert!(h.blocks() * 512 < 1 << 20, "the holes are still holes: {}", h.blocks());
    let data = fs::read(z.join("holes")).unwrap();
    assert!(data.starts_with(b"start") && data.ends_with(b"end"));
    let s = z.join("shut").metadata().unwrap();
    assert_eq!((s.mode() & 0o777, s.modified().unwrap()), (0o555, SystemTime::UNIX_EPOCH + OLD));
    let p = z.join("pipe").symlink_metadata().unwrap();
    assert_eq!((p.mode() & libc::S_IFMT, p.mode() & 0o777), (libc::S_IFIFO, 0o640));
}

#[test]
fn a_copy_has_everything_the_old_one_has() {
    let d = Dir::new("copy");
    let z = zoo(&d);
    fs::create_dir(d.join("to")).unwrap();
    assert_eq!(fine(copy(std::slice::from_ref(&z), &d.join("to"))), [d.join("to/zoo")]);
    is_zoo(&z);
    is_zoo(&d.join("to/zoo"));
    if let Some(far) = Dir::far("copy") {
        fine(copy(&[z], &far));
        is_zoo(&far.join("zoo"));
    }
}
#[test]
fn moving_is_a_new_name_or_a_copy_on_another_drive() {
    let d = Dir::new("move");
    let z = zoo(&d);
    fs::create_dir(d.join("to")).unwrap();
    assert_eq!(fine(mv(std::slice::from_ref(&z), &d.join("to"))), [d.join("to/zoo")]);
    assert!(!z.exists());
    is_zoo(&d.join("to/zoo"));
    let Some(far) = Dir::far("move") else { return };
    assert_eq!(fine(mv(&[d.join("to/zoo")], &far)), [far.join("zoo")]);
    is_zoo(&far.join("zoo"));
    assert!(all(&d.join("to")).is_empty());
    fine(mv(&[far.join("zoo")], &d));
    is_zoo(&d.join("zoo"));
}
#[test]
fn a_copy_beside_itself_gets_a_free_name() {
    let d = Dir::new("beside");
    let from: Vec<_> = ["a.txt", "a (2).txt", "b", ".hidden", "c.tar.gz"].iter().map(|n| put(&d.join(n), n)).collect();
    fs::create_dir(d.join("sub.d")).unwrap();
    let made = fine(copy(&[&from[..], &[d.join("sub.d")]].concat(), &d));
    let names: Vec<_> = made.iter().map(|m| m.file_name().unwrap().to_str().unwrap()).collect();
    assert_eq!(names, ["a (3).txt", "a (2) (2).txt", "b (2)", ".hidden (2)", "c (2).tar.gz", "sub.d (2)"]);
    assert_eq!(text(d.join("a (3).txt")), "a.txt");
    // Moving something to where it is does nothing.
    fine(mv(&[d.join("a.txt")], &d));
    assert_eq!(text(d.join("a.txt")), "a.txt");
    // Names that have the full length already.
    let long = put(&d.join(format!("{}.txt", "ы".repeat(125))), "long");
    let made = fine(copy(&[long], &d));
    assert!(made[0].to_str().unwrap().ends_with("ы (2).txt"));
}
#[test]
fn a_missing_folder_is_named_and_not_the_files() {
    let d = Dir::new("nowhere");
    let (from, to) = ([put(&d.join("a"), "a"), put(&d.join("b"), "b")], d.join("gone"));
    let new = |name: &str| Work::NewFile { at: to.clone(), name: name.into(), template: None };
    let works = [
        copy(&from, &to),
        mv(&from, &to),
        Work::Link { from: from.to_vec(), to: to.clone() },
        Work::NewFolder { at: to.clone(), name: "x".into() },
        new("x"),
        Work::Pack { from: from.to_vec(), to: to.join("x.zip"), password: None },
    ];
    for w in works {
        let (o, asked) = job(w, vec![]);
        assert!(asked.is_empty() && o.made.is_empty() && o.failed.len() == 1, "{o:?}");
        assert!(o.failed[0].0 == to && o.failed[0].1.contains("folder"), "{o:?}");
    }
    assert_eq!(all(&d), ["a", "b"]);
}
#[test]
fn a_folder_does_not_go_into_itself() {
    let d = Dir::new("itself");
    put(&d.join("a/b/f"), "x");
    symlink(d.join("a/b"), d.join("way")).unwrap();
    for to in ["a", "a/b", "way"] {
        for w in [copy(&[d.join("a")], &d.join(to)), mv(&[d.join("a")], &d.join(to))] {
            let (o, asked) = job(w, vec![]);
            assert!(o.failed.len() == 1 && asked.is_empty() && o.failed[0].1.contains("itself"), "{o:?}");
        }
    }
    assert_eq!(all(&d), ["a", "a/b", "a/b/f", "way"]);
}
