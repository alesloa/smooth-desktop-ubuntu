//! A second, tiny process that waits for the first one to end. The extension puts GNOME back as it was, however
//! that happens; this one gives back the settings that were ours (`instead.rs`), and brings Smooth back after a crash.
use crate::install::{self, exe};
use crate::instead;
use smooth_platform::util;
use std::fs::File;
use std::io::IsTerminal;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// What a program that has panicked ends with.
pub const PANIC: u32 = 101;
/// Ends a copy that hangs. Nobody else sends it, so the guard knows that it was no crash, and it leaves no dump behind.
const ENOUGH: i32 = libc::SIGUSR1;

/// A program that goes on without us: in a session of its own, so closing a terminal does not take it along,
/// and not writing to that terminal, which may be gone by then.
pub fn apart(exe: &Path) -> Command {
    let mut c = Command::new(exe);
    c.stdin(Stdio::null());
    if std::io::stdout().is_terminal() {
        c.stdout(Stdio::null());
    }
    if std::io::stderr().is_terminal() {
        c.stderr(Stdio::null());
    }
    // SAFETY: between fork and exec only this one system call happens, which is allowed there.
    unsafe {
        c.pre_exec(|| {
            libc::setsid();
            Ok(())
        })
    };
    c
}
pub fn start() {
    // It ends at once, see below, and must not stay behind as a dead child.
    let _ = apart(&exe()).args(["--guard", &std::process::id().to_string()]).status();
}
/// The guard is started by a process that ends at once. That way it belongs to nobody, and
/// ending Smooth together with everything it has started does not reach it.
pub fn detach(pid: u32) {
    let _ = apart(&exe()).args(["--watch", &pid.to_string()]).spawn();
}

/// The guard itself.
pub fn watch(pid: u32) {
    // An update gives the file another name while we wait.
    let (exe, installed) = (exe(), install::installed());
    let give_back = || {
        if installed {
            instead::give_back_if(|| !running());
        }
    };
    let Some(p) = open(pid) else { return give_back() };
    let started = util::now();
    wait(&p, None);
    let (status, lived) = (status(&p, pid), util::now() - started);
    give_back();
    // Come back after a crash, but not in circles, and not when somebody ended it on purpose.
    if !status.is_some_and(crashed) || lived <= 60 {
        return;
    }
    std::thread::sleep(Duration::from_secs(2));
    // The next copy may be there already.
    if !running() {
        let _ = apart(&exe).spawn();
    }
}

/// Whether a process that ended like this did not mean to, and neither did the user.
fn crashed(status: i32) -> bool {
    if libc::WIFSIGNALED(status) {
        !matches!(libc::WTERMSIG(status), libc::SIGHUP | libc::SIGINT | libc::SIGQUIT | libc::SIGTERM | ENOUGH)
    } else {
        libc::WEXITSTATUS(status) as u32 == PANIC
    }
}

/// A handle for any process, not only for children. It never comes to mean another one.
fn open(pid: u32) -> Option<OwnedFd> {
    // SAFETY: takes two numbers and gives a new descriptor, which nobody else owns.
    unsafe {
        let fd = libc::syscall(libc::SYS_pidfd_open, pid as libc::pid_t, 0);
        (fd >= 0).then(|| OwnedFd::from_raw_fd(fd as i32))
    }
}
/// `true` when it has ended, `false` when the time was over first.
fn wait(p: &OwnedFd, time: Option<Duration>) -> bool {
    let since = Instant::now();
    loop {
        let left = time.map_or(-1, |t| t.saturating_sub(since.elapsed()).as_millis() as i32);
        let mut f = libc::pollfd { fd: p.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: one descriptor, which is open.
        match unsafe { libc::poll(&mut f, 1, left) } {
            0 => return false,
            // A signal has interrupted it.
            n if n < 0 => {}
            _ => return true,
        }
    }
}
/// How it ended, as `waitpid` would tell its parent.
fn status(p: &OwnedFd, pid: u32) -> Option<i32> {
    for _ in 0..40 {
        // SAFETY: the kernel writes at most the size of the structure, which is part of the number of the request.
        let i = unsafe {
            let mut i: libc::pidfd_info = std::mem::zeroed();
            i.mask = libc::PIDFD_INFO_EXIT as u64;
            (libc::ioctl(p.as_raw_fd(), libc::PIDFD_GET_INFO, &mut i) == 0).then_some(i)
        };
        if let Some(i) = i.filter(|i| i.mask & libc::PIDFD_INFO_EXIT as u64 != 0) {
            return Some(i.exit_code);
        }
        // The handle knows only after the parent has asked. Until then it is in the list of processes.
        if let Some(s) = unasked(pid) {
            return Some(s);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    None
}
fn unasked(pid: u32) -> Option<i32> {
    let s = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The name is in brackets and may contain anything. The state follows it, and the last number is what we want.
    let mut words = s.rsplit_once(')')?.1.split_whitespace();
    if words.next()? != "Z" {
        return None;
    }
    words.last()?.parse().ok()
}

/// The file that the only instance using this data folder keeps locked.
pub fn latch() -> PathBuf {
    let id = util::data_dir().to_string_lossy().bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
    glib::user_runtime_dir().join("smooth").join(format!("{id:016x}.lock"))
}
/// The lock goes when the process does, however that happens.
fn lock() -> Option<File> {
    let at = latch();
    std::fs::create_dir_all(at.parent()?).ok()?;
    let f = File::options().create(true).append(true).open(at).ok()?;
    f.try_lock().ok().map(|_| f)
}
fn running() -> bool {
    lock().is_none()
}
/// `true` when this is the only instance using this data folder.
pub fn alone() -> bool {
    // Kept open until the process ends.
    static OURS: OnceLock<File> = OnceLock::new();
    lock().is_some_and(|f| OURS.set(f).is_ok())
}
/// Wait for a process to end, but not for longer than that.
pub fn ended(pid: u32, time: Duration) -> bool {
    open(pid).is_none_or(|p| wait(&p, Some(time)))
}
/// The same for a copy that was asked to end, and may hang: after that time it has to.
pub fn dismiss(pid: u32, time: Duration) -> bool {
    let Some(p) = open(pid) else { return true };
    if wait(&p, Some(time)) {
        return true;
    }
    // One that was stopped hears the first of them only when it goes on.
    for s in [ENOUGH, libc::SIGCONT] {
        // SAFETY: a descriptor that is open, a number, and nothing else to say.
        unsafe { libc::syscall(libc::SYS_pidfd_send_signal, p.as_raw_fd(), s, std::ptr::null::<libc::siginfo_t>(), 0) };
    }
    wait(&p, Some(time))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs a line of shell and says how the guard sees its end, before and after its parent has asked for it.
    fn end(line: &str) -> [Option<i32>; 2] {
        let mut c = Command::new("sh").args(["-c", line]).spawn().unwrap();
        let p = open(c.id()).unwrap();
        assert!(wait(&p, Some(Duration::from_secs(10))));
        let before = status(&p, c.id());
        c.wait().unwrap();
        [before, status(&p, c.id())]
    }
    #[test]
    fn knows_how_a_process_ended() {
        assert_eq!(end("exit 0"), [Some(0); 2]);
        assert_eq!(end("exit 101"), [Some(101 << 8); 2]);
        assert_eq!(end("kill -9 $$"), [Some(9); 2]);
        assert_eq!(end("kill -TERM $$"), [Some(15); 2]);
    }
    #[test]
    fn only_a_crash_brings_it_back() {
        let signal = |s| crashed(s);
        assert!([libc::SIGSEGV, libc::SIGABRT, libc::SIGKILL, libc::SIGBUS].into_iter().all(signal));
        assert!(![libc::SIGTERM, libc::SIGINT, libc::SIGHUP, libc::SIGQUIT, ENOUGH].into_iter().any(signal));
        assert!(crashed((PANIC as i32) << 8) && !crashed(0) && !crashed(1 << 8));
    }
    /// Its guard takes that for the wish of the user.
    #[test]
    fn one_that_hangs_is_ended_for_good() {
        let mut c = Command::new("sleep").arg("30").spawn().unwrap();
        let p = open(c.id()).unwrap();
        // SAFETY: a process of our own.
        unsafe { libc::kill(c.id() as i32, libc::SIGSTOP) };
        assert!(dismiss(c.id(), Duration::from_millis(300)));
        assert!(status(&p, c.id()).is_some_and(|s| !crashed(s)));
        c.wait().unwrap();
        assert!(dismiss(c.id(), Duration::ZERO));
    }
    #[test]
    fn waits_no_longer_than_told() {
        let mut c = Command::new("sleep").arg("30").spawn().unwrap();
        assert!(!ended(c.id(), Duration::from_millis(100)));
        c.kill().unwrap();
        assert!(ended(c.id(), Duration::from_secs(10)));
        c.wait().unwrap();
        // Nobody has this number any more.
        assert!(ended(c.id(), Duration::from_secs(10)));
    }
}
