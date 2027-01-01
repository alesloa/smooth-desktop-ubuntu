//! The end of the session, or `kill`: the program still writes down what it counted.
use smooth_kit::{async_channel, task};
use std::io::Read;
use std::os::fd::IntoRawFd;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicI32, Ordering::Relaxed};

static DOOR: AtomicI32 = AtomicI32::new(-1);

/// Calls `f` on the thread of the window when somebody asks the program to end.
pub fn on_end(f: impl Fn() + 'static) {
    // A handler may do next to nothing; writing a byte is allowed.
    extern "C" fn told(_: libc::c_int) {
        unsafe { libc::write(DOOR.load(Relaxed), [0u8].as_ptr() as _, 1) };
    }
    let Ok((mut hear, tell)) = UnixStream::pair() else { return };
    let (to, asked) = async_channel::bounded(1);
    let waiting = std::thread::Builder::new().name("signals".into()).spawn(move || while hear.read_exact(&mut [0]).is_ok() && to.send_blocking(()).is_ok() {});
    if waiting.is_err() {
        return;
    }
    DOOR.store(tell.into_raw_fd(), Relaxed);
    for s in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
        unsafe { libc::signal(s, told as *const () as libc::sighandler_t) };
    }
    task::spawn(async move {
        while asked.recv().await.is_ok() {
            f();
        }
    });
}
