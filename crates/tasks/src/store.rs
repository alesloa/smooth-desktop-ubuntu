//! Settings, rules and the history, kept with `kit::store`.
mod history;
mod minutes;
mod rules;

pub use history::{forget, history, remember, Past};
pub use minutes::{minutes, Minute};
pub use rules::{enforce, rules, set_rules, Rule};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::{Mutex, MutexGuard, PoisonError};

const FILE: &str = "tasks.toml";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The page it opens with: `processes`, `performance`, …; empty is the last one.
    pub start_page: String,
    pub last_page: String,
    /// Milliseconds between readings; 0 stands still.
    pub every: u64,
    /// Goes to the tray instead of the dock when it is minimized or closed.
    pub tray: bool,
    pub ask_before_end: bool,
    /// Apps and background processes apart.
    pub sections: bool,
    pub kernel_processes: bool,
    pub suspicious: bool,
    pub history: bool,
    pub nav_wide: bool,
    /// Network in bytes, not bits.
    pub net_bytes: bool,
    /// The processor as one graph, or one for each thread.
    pub each_core: bool,
    pub kernel_times: bool,
    /// Cards that the page Performance leaves out, by their place in the computer.
    pub hidden_gpus: Vec<String>,
    /// What somebody chose in the question of the profiles Game and Work: whether this program or service is to close.
    pub closes: BTreeMap<String, bool>,
}
impl Default for Settings {
    fn default() -> Settings {
        Settings {
            start_page: String::new(),
            last_page: "processes".into(),
            every: 1000,
            tray: false,
            ask_before_end: true,
            sections: true,
            kernel_processes: false,
            suspicious: true,
            history: true,
            nav_wide: true,
            net_bytes: false,
            each_core: false,
            kernel_times: false,
            hidden_gpus: vec![],
            closes: BTreeMap::new(),
        }
    }
}
impl Settings {
    /// Somebody can have written anything into the file.
    fn sound(mut self) -> Settings {
        if self.every > 0 {
            self.every = self.every.clamp(200, 60_000);
        }
        self
    }
}

static NOW: Mutex<Option<Settings>> = Mutex::new(None);
type Listener = Rc<dyn Fn(&Settings)>;
thread_local! {
    static LISTENERS: RefCell<Vec<Listener>> = const { RefCell::new(vec![]) };
}
/// What a thread has left behind when it failed is still good: nothing here is changed by halves.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// On any thread.
pub fn settings() -> Settings {
    lock(&NOW).get_or_insert_with(|| smooth_kit::store::load::<Settings>(FILE).sound()).clone()
}
/// Main thread, as is the one below.
pub fn change(f: impl FnOnce(&mut Settings)) {
    let old = settings();
    let mut new = old.clone();
    f(&mut new);
    let new = new.sound();
    if new == old {
        return;
    }
    smooth_kit::store::save(FILE, &new);
    *lock(&NOW) = Some(new);
    let all = LISTENERS.with_borrow(|l| l.clone());
    // One of them can change something itself, and the others are to hear the last word.
    all.iter().for_each(|f| f(&settings()));
}
/// Called after each change, for as long as the program runs: what belongs to a window is to be held weakly.
pub fn on_change(f: impl Fn(&Settings) + 'static) {
    LISTENERS.with_borrow_mut(|l| l.push(Rc::new(f)));
}
/// Writes down what waits for the next time. It also happens by itself when the program ends in the ordinary way.
pub fn flush() {
    rules::flush();
    history::flush();
    minutes::flush();
}
fn flush_at_end() {
    extern "C" fn end() {
        // Nobody would hear of a panic here, and it must not get into C.
        let _ = std::panic::catch_unwind(flush);
    }
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        unsafe { libc::atexit(end) };
    });
}

/// For tests: a data folder of their own, whoever starts them.
#[cfg(test)]
pub(crate) fn own_home() -> std::path::PathBuf {
    static ONCE: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    ONCE.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("sdu-store-{}", std::process::id()));
        std::env::set_var("SMOOTH_HOME", &dir);
        extern "C" fn end() {
            let _ = std::fs::remove_dir_all(own_home());
        }
        unsafe { libc::atexit(end) };
        dir
    })
    .clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn a_change_is_kept_and_told() {
        let file = own_home().join("apps").join(FILE);
        let heard: Rc<Cell<(u32, u64)>> = Rc::default();
        // The first one changes something itself.
        on_change(|s| {
            if s.every == 500 {
                change(|s| s.every = 4000)
            }
        });
        let h = heard.clone();
        on_change(move |s| h.set((h.get().0 + 1, s.every)));
        change(|s| (s.every, s.tray) = (500, true));
        assert_eq!(heard.get().1, 4000, "the last word");
        assert_eq!((settings().every, settings().tray), (4000, true));
        let n = heard.get().0;
        change(|s| s.every = 4000);
        assert_eq!(heard.get().0, n, "nothing has changed");
        assert_eq!(smooth_kit::store::load::<Settings>(FILE), settings());
        change(|s| s.every = 1);
        assert_eq!(settings().every, 200);
        change(|s| s.every = 0);
        assert_eq!(settings().every, 0, "stands still");
        // One from another version: what is missing is as it is at first.
        std::fs::write(file, "tray = true\nnew_one = 3\n").unwrap();
        assert_eq!(smooth_kit::store::load::<Settings>(FILE), Settings { tray: true, ..Default::default() });
    }
}
