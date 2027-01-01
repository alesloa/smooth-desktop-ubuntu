//! For tests of what is kept: a data folder of their own, one test after the other.
use std::sync::Mutex;

static ONE: Mutex<u32> = Mutex::new(0);

pub fn with<R>(f: impl FnOnce() -> R) -> R {
    let mut n = ONE.lock().unwrap_or_else(|e| e.into_inner());
    *n += 1;
    let dir = std::env::temp_dir().join(format!("smooth-files-home-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let was = std::env::var_os("SMOOTH_HOME");
    std::env::set_var("SMOOTH_HOME", &dir);
    let r = f();
    match was {
        Some(w) => std::env::set_var("SMOOTH_HOME", w),
        None => std::env::remove_var("SMOOTH_HOME"),
    }
    let _ = std::fs::remove_dir_all(&dir);
    r
}
