//! The titles of the windows. GNOME tells them to nobody but the bar, and the bar hands them on: whoever connects to its
//! socket gets `[[pid, "title"], …]`, the window used last first.
use super::Proc;
use smooth_kit::glib;
use std::collections::HashMap;
use std::io::{ErrorKind, Read};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::{ffi::OsStrExt, net::UnixStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const PATIENCE: Duration = Duration::from_millis(100);
/// A bar that did not answer in time is left alone for a while, for each question holds up a reading.
const PAUSE: Duration = Duration::from_secs(15);
const MOST: usize = 1 << 20;

pub struct Reader {
    at: PathBuf,
    not_before: Option<Instant>,
}
impl Reader {
    pub fn new() -> Reader {
        Reader { at: door(), not_before: None }
    }
    /// Gives each process the title of its window. `false`: nobody knows which windows there are.
    pub fn read(&mut self, procs: &mut [Proc]) -> bool {
        if self.not_before.is_some_and(|t| Instant::now() < t) {
            return false;
        }
        let said = ask(&self.at);
        self.not_before = matches!(&said, Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut)).then(|| Instant::now() + PAUSE);
        let Some(mut titles) = said.ok().and_then(|b| parse(&b)) else { return false };
        for p in procs {
            p.title = titles.remove(&p.pid);
        }
        true
    }
}

/// Beside the other socket of the bar. Copies with different data are different programs.
fn door() -> PathBuf {
    let id = glib::compute_checksum_for_data(glib::ChecksumType::Sha256, smooth_kit::store::root().as_os_str().as_bytes()).unwrap_or_default();
    glib::user_runtime_dir().join("smooth").join(format!("{}.windows.sock", id.get(..16).unwrap_or_default()))
}
fn parse(b: &[u8]) -> Option<HashMap<u32, String>> {
    let all: Vec<(i64, String)> = serde_json::from_slice(b).ok()?;
    let mut titles = HashMap::new();
    for (pid, title) in all {
        // The one used last came first.
        titles.entry(u32::try_from(pid).unwrap_or(0)).or_insert(title);
    }
    Some(titles)
}
fn ask(at: &Path) -> std::io::Result<Vec<u8>> {
    let end = Instant::now() + PATIENCE;
    let mut s = connect(at)?;
    let (mut all, mut buf) = (vec![], [0; 16 << 10]);
    loop {
        // One that sends a letter now and then does not get more time either.
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(ErrorKind::TimedOut.into());
        }
        s.set_read_timeout(Some(left))?;
        match s.read(&mut buf) {
            Ok(0) => return Ok(all),
            Ok(n) if all.len() + n > MOST => return Err(ErrorKind::InvalidData.into()),
            Ok(n) => all.extend_from_slice(&buf[..n]),
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}
/// `UnixStream::connect` would wait for as long as it takes when too many stand before the door of a bar that hangs.
fn connect(at: &Path) -> std::io::Result<UnixStream> {
    let name = at.as_os_str().as_bytes();
    unsafe {
        let mut a: libc::sockaddr_un = std::mem::zeroed();
        // One zero stands at the end.
        if name.len() >= a.sun_path.len() {
            return Err(ErrorKind::InvalidInput.into());
        }
        a.sun_family = libc::AF_UNIX as libc::sa_family_t;
        for (to, from) in a.sun_path.iter_mut().zip(name) {
            *to = *from as libc::c_char;
        }
        let fd = libc::socket(libc::AF_UNIX, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0);
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let s = UnixStream::from_raw_fd(fd);
        s.set_write_timeout(Some(PATIENCE))?;
        if libc::connect(s.as_raw_fd(), (&raw const a).cast(), size_of::<libc::sockaddr_un>() as libc::socklen_t) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::os::unix::net::UnixListener;

    /// A door of its own, gone at the end.
    struct Door(PathBuf);
    impl Door {
        fn new(name: &str) -> (Door, UnixListener) {
            let at = std::env::temp_dir().join(format!("smooth-titles-{}-{name}", std::process::id()));
            let _ = std::fs::remove_file(&at);
            let l = UnixListener::bind(&at).unwrap();
            (Door(at), l)
        }
        fn says(name: &str, what: &'static [u8]) -> Door {
            let (d, l) = Door::new(name);
            std::thread::spawn(move || l.accept().unwrap().0.write_all(what));
            d
        }
        fn reader(&self) -> Reader {
            Reader { at: self.0.clone(), not_before: None }
        }
    }
    impl Drop for Door {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    fn procs() -> Vec<Proc> {
        [7, 8, 9].map(|pid| Proc { pid, ..Default::default() }).into()
    }

    #[test]
    fn a_process_gets_the_title_of_the_window_used_last() {
        let d = Door::says("good", "[[8, \"Новый – Editor\"], [7, \"\"], [8, \"older\"], [-1, \"nobody\"], [4711, \"gone\"]]".as_bytes());
        let mut p = procs();
        assert!(d.reader().read(&mut p));
        assert_eq!(p.iter().map(|p| p.title.as_deref()).collect::<Vec<_>>(), [Some(""), Some("Новый – Editor"), None]);
    }
    #[test]
    fn no_windows_is_an_answer_and_nonsense_is_none() {
        assert!(Door::says("none", b"[]").reader().read(&mut procs()));
        for (name, what) in [("empty", &b""[..]), ("half", b"[[7, \"a"), ("other", b"{\"a\": 1}"), ("bytes", b"\xff\xfe\x00")] {
            let mut p = procs();
            assert!(!Door::says(name, what).reader().read(&mut p), "{name}");
            assert!(p.iter().all(|p| p.title.is_none()));
        }
        assert!(!Reader { at: "/nowhere/at.sock".into(), not_before: None }.read(&mut procs()));
    }
    #[test]
    fn too_much_is_not_read() {
        let (d, l) = Door::new("much");
        std::thread::spawn(move || {
            let mut s = l.accept().unwrap().0;
            while s.write_all(&[b' '; 64 << 10]).is_ok() {}
        });
        assert!(!d.reader().read(&mut procs()));
    }
    #[test]
    fn one_that_never_answers_is_not_waited_for() {
        let (d, l) = Door::new("never");
        let mut r = d.reader();
        let at = Instant::now();
        assert!(!r.read(&mut procs()));
        let first = at.elapsed();
        assert!(first >= PATIENCE && first < PATIENCE * 8, "{first:?}");
        let at = Instant::now();
        assert!(!r.read(&mut procs()) && at.elapsed() < PATIENCE, "it has a pause now");
        // So many wait there that the next one does not even get to the door.
        unsafe { libc::listen(l.as_raw_fd(), 0) };
        let _waiting: Vec<_> = std::iter::from_fn(|| connect(&d.0).ok()).take(500).collect();
        let at = Instant::now();
        assert!(!d.reader().read(&mut procs()));
        assert!(at.elapsed() < PATIENCE * 8);
    }
}
