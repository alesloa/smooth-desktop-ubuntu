//! Updating. The new version is fetched, checked and tried before anything is replaced. The old files
//! stay next to it, and that old program watches over the first seconds of the new one: if it does not
//! start, everything goes back to how it was.
//!
//! The bar, the file manager and the task manager are always of one version. Files can be replaced only one after the
//! other, so their order tells how far it got if the computer goes off in between, and `repair` sets that right at the
//! next start. The bar is the first to get its `.new` file and to take its place, and the last whose files are tidied away.
use crate::install::{exe, FILES, TASKS};
use crate::jobs::{Link, Msg};
use crate::{guard, win};
use smooth_core::i18n::tr;
use smooth_core::release::{self, Memory, Release, LARGEST, REPO};
use smooth_core::store;
use smooth_platform::util::{sha256, thread};
use smooth_platform::web;
use std::io::ErrorKind;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// What came of looking for a new version.
pub enum Answer {
    Newest(Release),
    /// There is no release, or none this program could use.
    Nothing,
    Silence,
}

/// What is remembered between two runs.
pub fn memory_file() -> PathBuf {
    crate::app::file("update.json")
}
const NEW: &str = ".new";
const OLD: &str = ".old";
/// The programs of Smooth, as they lie beside each other. The bar comes first.
pub fn all(exe: &Path) -> [PathBuf; 3] {
    [exe.to_path_buf(), exe.with_file_name(FILES), exe.with_file_name(TASKS)]
}
/// The files next to the program that updating needs: the one to come and the one before. What the program is called
/// stays whole in front of it, dots included.
fn new(exe: &Path) -> PathBuf {
    beside(exe, NEW)
}
fn old(exe: &Path) -> PathBuf {
    beside(exe, OLD)
}
fn beside(exe: &Path, end: &str) -> PathBuf {
    let mut p = exe.as_os_str().to_owned();
    p.push(end);
    p.into()
}
/// The program that the one before belongs to: smooth.old → smooth
fn next(old: &Path) -> Option<PathBuf> {
    old.to_str()?.strip_suffix(OLD).map(PathBuf::from)
}
/// Once nobody needs them any more.
pub fn clean() {
    clean_beside(&exe());
}
pub fn clean_beside(exe: &Path) {
    for p in all(exe).iter().rev() {
        for f in [new(p), old(p)] {
            let _ = std::fs::remove_file(f);
        }
    }
}

/// Take the place of the ones before, which stay as `.old`. Every new one lies there already as `.new`.
fn swap(exe: &Path) -> std::io::Result<()> {
    let all = all(exe);
    for p in all.iter().filter(|p| p.exists()) {
        let _ = std::fs::remove_file(old(p));
        // A second name for the same file, so that there is a whole program under the first one at any moment.
        std::fs::hard_link(p, old(p)).or_else(|_| std::fs::copy(p, old(p)).map(drop))?;
    }
    for (i, p) in all.iter().enumerate() {
        if let Err(e) = std::fs::rename(new(p), p) {
            all[..i].iter().for_each(|p| drop(std::fs::rename(old(p), p)));
            return Err(e);
        }
    }
    Ok(())
}
/// The programs before take their places again. The bar first, for it can finish this at its next start.
fn swap_back(exe: &Path) -> std::io::Result<()> {
    std::fs::rename(old(exe), exe)?;
    all(exe)[1..].iter().for_each(|p| drop(std::fs::rename(old(p), p)));
    Ok(())
}
/// After an update that was cut off: all of the new ones, or none.
pub fn repair() {
    repair_beside(&exe());
}
fn repair_beside(exe: &Path) {
    let rest = &all(exe)[1..];
    if new(exe).exists() {
        // Nothing has been replaced yet.
        return clean_beside(exe);
    }
    for p in rest {
        // The bar is a new one, so these were next.
        let _ = std::fs::rename(new(p), p);
        if !old(exe).exists() {
            // The bar has gone back to the one before.
            let _ = std::fs::rename(old(p), p);
        }
    }
}
/// Put the programs that lie beside `from` in the place of those beside `to`.
pub fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    for (f, t) in all(from).iter().zip(all(to)) {
        // Next to it and then in its place: the file of a program that runs cannot be written to.
        std::fs::copy(f, new(&t))?;
        std::fs::File::open(new(&t))?.sync_all()?;
    }
    swap(to)
}

/// GitHub shows a private repository only to those who have signed in, and `gh` has, if it is there.
/// Smooth itself never sees a password or a token.
fn gh(args: &[&str]) -> Option<Vec<u8>> {
    let out = Command::new("gh").arg("api").args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    out.status.success().then_some(out.stdout)
}

pub fn look(link: &Link) {
    let link = link.clone();
    thread("update", move || {
        let path = format!("repos/{REPO}/releases/latest");
        let text = match web::get(&format!("https://api.github.com/{path}")) {
            Err(e) if web::missing(&e) => Ok(gh(&[&path]).map(|b| String::from_utf8_lossy(&b).into_owned())),
            r => r.map(Some),
        };
        link.send(Msg::Release(match text {
            Ok(t) => t.and_then(|t| release::read(&t)).map_or(Answer::Nothing, Answer::Newest),
            Err(_) => Answer::Silence,
        }));
    });
}

/// Fetch it and put it in place. When that has worked, this program only has to end.
pub fn fetch(link: &Link, r: Release, trial: bool) {
    let link = link.clone();
    thread("update", move || {
        let done = bytes(&link, &r).and_then(|b| replace(&exe(), &b, &r, trial));
        link.send(Msg::Updated(done));
    });
}
/// Every program, in the order of `all`.
fn bytes(link: &Link, r: &Release) -> Result<Vec<Vec<u8>>, String> {
    let whole = r.files.iter().map(|f| f.size).sum::<u64>().max(1);
    let (mut told, mut before) = (0, 0);
    let mut out = vec![];
    for f in &r.files {
        let part = |n: usize| {
            let p = ((before + n as u64) * 100 / whole).min(100);
            if p >= told + 2 {
                told = p;
                link.send(Msg::Fetched(p as f32 / 100.0));
            }
        };
        let b = match web::fetch(&f.url, LARGEST as usize, part) {
            Err(e) if web::missing(&e) => {
                let path = f.api.strip_prefix("https://api.github.com/").unwrap_or(&f.api);
                gh(&["-H", "Accept: application/octet-stream", path]).ok_or(e.to_string())?
            }
            b => b.map_err(|e| e.to_string())?,
        };
        if b.len() as u64 != f.size || sha256(&b) != f.sum {
            return Err(tr("What arrived is not what was published").into());
        }
        before += f.size;
        out.push(b);
    }
    Ok(out)
}

fn replace(exe: &Path, bytes: &[Vec<u8>], r: &Release, trial: bool) -> Result<(), String> {
    let all = all(exe);
    let none = |e: String| {
        clean_beside(exe);
        Err(e)
    };
    let write = || {
        use std::io::Write;
        // Whoever may start this one may start the next.
        let allowed = exe.metadata()?.permissions();
        if bytes.len() != all.len() {
            return Err(ErrorKind::InvalidData.into());
        }
        for (p, b) in all.iter().zip(bytes) {
            let mut f = std::fs::File::create(new(p))?;
            f.write_all(b)?;
            f.set_permissions(allowed.clone())?;
            f.sync_all()?;
        }
        Ok(())
    };
    let wrong = |e: std::io::Error| format!("{} {e}", tr("Smooth cannot change its own file:"));
    // A folder that belongs to administrators, for example.
    if let Err(e) = write() {
        return none(wrong(e));
    }
    if says(&new(exe)).as_deref() != Some(&format!("{} {}", smooth_core::APP, r.version)) || !all[1..].iter().all(|p| starts(&new(p))) {
        return none(tr("The new version does not start on this computer").into());
    }
    if let Err(e) = swap(exe) {
        return none(wrong(e));
    }
    let mut c = guard::apart(&old(exe));
    c.args(["--handover", &std::process::id().to_string(), &r.version.to_string()]).args(trial.then_some("--try"));
    c.spawn().map(drop).map_err(|e| {
        let _ = swap_back(exe);
        e.to_string()
    })
}
/// Start a program that was written a moment ago.
fn spawn(c: &mut Command) -> Option<Child> {
    (0..20).find_map(|_| match c.spawn() {
        // Another thread that starts a program at this moment holds on to what we have just written.
        Err(e) if e.kind() == ErrorKind::ExecutableFileBusy => {
            std::thread::sleep(Duration::from_millis(50));
            None
        }
        r => Some(r.ok()),
    })?
}
/// Whether a program with windows gets as far as its own first line: it is for this kind of computer, and all
/// libraries it needs are there. Without a screen it opens nothing.
fn starts(exe: &Path) -> bool {
    /// What the loader ends with when a library is missing.
    const NOT_LOADED: i32 = 127;
    let mut c = Command::new(exe);
    c.arg("--version").env_remove("WAYLAND_DISPLAY").env_remove("DISPLAY").env_remove("DBUS_SESSION_BUS_ADDRESS").env("GDK_BACKEND", "wayland");
    let Some(mut p) = spawn(c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())) else { return false };
    if wait(&mut p, Duration::from_secs(20)).is_none() {
        let _ = p.kill();
    }
    // Ended by us or by itself, but not by a signal of its own such as that for a wrong instruction.
    p.wait().is_ok_and(|s| s.code().map_or(s.signal() == Some(libc::SIGKILL), |c| c != NOT_LOADED))
}
/// What a program answers to `--version`, if it does so within a moment.
fn says(exe: &Path) -> Option<String> {
    let mut start = Command::new(exe);
    start.arg("--version").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut p = spawn(&mut start)?;
    // The first start of a program reads all of it from the disk, and may take a while.
    let end = wait(&mut p, Duration::from_secs(20));
    if end.is_none() {
        let _ = p.kill();
    }
    let out = p.wait_with_output().ok()?;
    end.filter(|ok| *ok).map(|_| String::from_utf8_lossy(&out.stdout).trim().to_string())
}
/// `Some(true)`: it has ended well. `None`: it is still running after that time.
fn wait(p: &mut Child, time: Duration) -> Option<bool> {
    let since = Instant::now();
    loop {
        if let Ok(Some(s)) = p.try_wait() {
            return Some(s.success());
        }
        if since.elapsed() > time {
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The old program, started under its new name: wait for the running copy to end, start the new one,
/// and take its place again if it ends badly or never gets anywhere.
pub fn hand_over(pid: u32, version: &str, args: &[String]) {
    if !guard::ended(pid, Duration::from_secs(20)) {
        smooth_platform::wins::end(pid);
    }
    let me = exe();
    let Some(exe) = next(&me) else { return };
    let start = || guard::apart(&exe).args(args).spawn();
    let ok = start().is_ok_and(|mut p| match wait(&mut p, Duration::from_secs(20)) {
        // Somebody may have closed it already.
        Some(ok) => ok,
        None if win::there() => true,
        None => {
            let _ = p.kill();
            false
        }
    });
    if ok {
        return;
    }
    if swap_back(&exe).is_ok() {
        let mut m: Memory = store::load(&memory_file());
        m.failed = version.into();
        let _ = store::save(&memory_file(), &m);
    }
    let _ = start();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release() -> Release {
        Release { version: release::Version(9, 9, 9), notes: vec![], page: String::new(), files: vec![] }
    }
    /// A folder with the three programs in it.
    fn folder(name: &str, program: &str) -> (PathBuf, PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("smooth-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("smooth");
        for p in all(&exe) {
            std::fs::write(&p, program).unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        (dir, exe)
    }
    fn there(exe: &Path) -> Vec<String> {
        all(exe).iter().map(|p| std::fs::read_to_string(p).unwrap_or_default()).collect()
    }
    fn files(exe: &Path) -> usize {
        std::fs::read_dir(exe.parent().unwrap()).unwrap().count()
    }
    const NEXT: &str = "#!/bin/sh\necho Smooth 9.9.9\n";
    fn bytes(of: [&str; 3]) -> Vec<Vec<u8>> {
        of.map(|b| b.as_bytes().to_vec()).to_vec()
    }
    #[test]
    fn names_of_the_files() {
        let exe = Path::new("/some.folder/smooth-0.6.0");
        assert_eq!(new(exe), Path::new("/some.folder/smooth-0.6.0.new"));
        assert_eq!(next(&old(exe)).as_deref(), Some(exe));
        assert_eq!(next(exe), None);
        assert_eq!(all(exe)[1..], [Path::new("/some.folder/smooth-files"), Path::new("/some.folder/smooth-tasks")]);
    }
    /// The one before gets its new name and is told to watch, even while its file is in use and another old one is there.
    #[test]
    fn the_new_one_takes_the_place() {
        let (dir, exe) = folder("swap", "#!/bin/sh\ncase $1 in sleep) sleep 5;; *) echo \"$@\" > \"$0.told\";; esac\n");
        std::fs::write(old(&exe), "an older one").unwrap();
        let mut busy = Command::new(&exe).arg("sleep").spawn().unwrap();
        replace(&exe, &bytes([NEXT; 3]), &release(), true).unwrap();
        assert_eq!(there(&exe), [NEXT; 3]);
        let told = dir.join("smooth.old.told");
        let since = Instant::now();
        while std::fs::read_to_string(&told).unwrap_or_default().is_empty() && since.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(std::fs::read_to_string(&told).unwrap().trim(), format!("--handover {} 9.9.9 --try", std::process::id()));
        busy.kill().unwrap();
        busy.wait().unwrap();
        // If it does not start after all, the three before come back together.
        swap_back(&exe).unwrap();
        assert!(there(&exe).iter().all(|t| t.contains("sleep 5")));
        clean_beside(&exe);
        std::fs::remove_file(told).unwrap();
        assert_eq!(files(&exe), 3);
        std::fs::remove_dir_all(dir).unwrap();
    }
    /// Something that is not the program must leave the running one alone, and the two others with it.
    #[test]
    fn a_wrong_file_changes_nothing() {
        let (dir, exe) = folder("update", "the old one");
        let older = "#!/bin/sh\necho Smooth 9.9.8\n";
        let unloaded = "#!/bin/sh\nexit 127\n";
        for wrong in [["not a program", NEXT, NEXT], [older, NEXT, NEXT], [NEXT, "not a program", NEXT], [NEXT, NEXT, unloaded]] {
            assert!(replace(&exe, &bytes(wrong), &release(), false).is_err(), "{wrong:?}");
            assert_eq!((there(&exe), files(&exe)), (vec!["the old one".to_string(); 3], 3));
        }
        assert!(replace(&exe, &bytes([NEXT; 3])[..2], &release(), false).is_err() && files(&exe) == 3);
        std::fs::remove_dir_all(dir).unwrap();
    }
    /// The computer may go off at any moment. Every state between two steps is made here, and the next start repairs it.
    #[test]
    fn never_programs_of_two_versions() {
        type Step = Box<dyn Fn(&Path)>;
        let write = |i: usize| -> Step { Box::new(move |e| std::fs::write(new(&all(e)[i]), "new").unwrap()) };
        let link = |i: usize| -> Step { Box::new(move |e| std::fs::hard_link(&all(e)[i], old(&all(e)[i])).unwrap()) };
        let take = |i: usize| -> Step { Box::new(move |e| std::fs::rename(new(&all(e)[i]), &all(e)[i]).unwrap()) };
        let back = |i: usize| -> Step { Box::new(move |e| std::fs::rename(old(&all(e)[i]), &all(e)[i]).unwrap()) };
        let tidy = |i: usize| -> Step { Box::new(move |e| std::fs::remove_file(old(&all(e)[i])).unwrap()) };
        let first = || [0, 1, 2].map(write).into_iter().chain([0, 1, 2].map(link)).chain([0, 1, 2].map(take));
        let (fails, works): (Vec<Step>, Vec<Step>) = (first().chain([0, 1, 2].map(back)).collect(), first().chain([2, 1, 0].map(tidy)).collect());
        for (name, steps) in [("fails", fails), ("works", works)] {
            for n in 0..=steps.len() {
                let (dir, exe) = folder(&format!("cut-{name}-{n}"), "old");
                steps[..n].iter().for_each(|s| s(&exe));
                repair_beside(&exe);
                let now = there(&exe);
                assert!(now.iter().all(|t| *t == now[0]), "{name} after {n}: {now:?}");
                clean_beside(&exe);
                assert_eq!((there(&exe), files(&exe)), (now, 3), "{name} after {n}");
                std::fs::remove_dir_all(dir).unwrap();
            }
        }
    }
    #[test]
    fn installing_copies_all_three() {
        let (from, a) = folder("from", "next");
        let (to, b) = folder("to", "before");
        std::fs::remove_file(all(&b)[2].as_path()).unwrap();
        copy(&a, &b).unwrap();
        clean_beside(&b);
        assert_eq!((there(&b), files(&b)), (vec!["next".to_string(); 3], 3));
        [from, to].iter().for_each(|d| std::fs::remove_dir_all(d).unwrap());
    }
}
