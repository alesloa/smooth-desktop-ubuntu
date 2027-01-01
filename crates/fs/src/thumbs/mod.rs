//! Small pictures of files: those other programs have made already (<https://specifications.freedesktop.org/thumbnail-spec/latest/>),
//! and new ones made in the background, what is on the screen first. Main thread.
pub(crate) mod make;
pub(crate) mod outside;
pub(crate) mod pic;
pub(crate) mod psd;
mod store;

use crate::{Cancel, Entry};
use pic::Pic;
use smooth_kit::{gdk, glib};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use store::{File, Found, Store};

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    file: File,
    px: u32,
}
impl Key {
    fn of(e: &Entry, px: u32) -> Key {
        Key { file: File { path: e.path.clone(), modified: e.modified, size: e.size }, px: px.max(1) }
    }
}

// ---- What is in memory ----

/// Bytes of pictures that are kept: some screens full of them.
const MOST: usize = 128 << 20;
#[derive(Default)]
struct Memory {
    /// The picture, or that there is none, with what it takes and when it was last wanted.
    all: HashMap<Key, (Option<gdk::Texture>, usize, u64)>,
    bytes: usize,
    clock: u64,
}
impl Memory {
    fn get(&mut self, key: &Key) -> Option<Option<gdk::Texture>> {
        self.clock += 1;
        let one = self.all.get_mut(key)?;
        one.2 = self.clock;
        Some(one.0.clone())
    }
    fn keep(&mut self, key: Key, picture: Option<gdk::Texture>, bytes: usize, most: usize) {
        self.clock += 1;
        let bytes = bytes + 200;
        self.bytes += bytes;
        if let Some(old) = self.all.insert(key, (picture, bytes, self.clock)) {
            self.bytes -= old.1;
        }
        if self.bytes <= most {
            return;
        }
        // Some more than needed, so that this is not done for each new one.
        let mut old: Vec<(u64, Key)> = self.all.iter().map(|(k, v)| (v.2, k.clone())).collect();
        old.sort_by_key(|o| o.0);
        for (_, key) in old {
            if self.bytes <= most / 4 * 3 {
                break;
            }
            self.bytes -= self.all.remove(&key).map_or(0, |v| v.1);
        }
    }
}

// ---- What is still to do ----

struct Job {
    key: Key,
    mime: Arc<str>,
    stop: Cancel,
}
/// By when they were asked for. Those in the shared cache take no time, so they never wait for one that has to be made.
#[derive(Default)]
struct Queue {
    look: BTreeMap<u64, Job>,
    make: BTreeMap<u64, Job>,
    threads: usize,
    idle: usize,
    making: usize,
}
static QUEUE: LazyLock<Mutex<Queue>> = LazyLock::new(Mutex::default);
static MORE: Condvar = Condvar::new();
static STORE: LazyLock<Store> = LazyLock::new(Store::usual);
struct Ready {
    key: Key,
    picture: Option<gdk::Texture>,
    bytes: usize,
}
static READY: Mutex<Vec<Ready>> = Mutex::new(vec![]);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
fn threads() -> usize {
    std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(2, 6)
}
fn push(at: u64, job: Job) {
    let mut q = lock(&QUEUE);
    q.look.insert(at, job);
    if q.idle == 0 && q.threads < threads() && std::thread::Builder::new().name("thumbs".into()).stack_size(8 << 20).spawn(work).is_ok() {
        q.threads += 1;
    }
    MORE.notify_one();
}
/// What one thread does, until there has been nothing for some seconds.
fn work() {
    // SAFETY: changes only how important this thread is: less than the window.
    unsafe { libc::setpriority(libc::PRIO_PROCESS, libc::gettid() as libc::id_t, 5) };
    let mut q = lock(&QUEUE);
    loop {
        if let Some((at, job)) = q.look.pop_last() {
            drop(q);
            let left = look(job);
            q = lock(&QUEUE);
            if let Some(job) = left {
                q.make.insert(at, job);
                MORE.notify_one();
            }
        } else if let Some((_, job)) = if q.making + 1 < threads() { q.make.pop_last() } else { None } {
            q.making += 1;
            drop(q);
            make_one(job);
            q = lock(&QUEUE);
            q.making -= 1;
            if !q.make.is_empty() {
                MORE.notify_one();
            }
        } else {
            q.idle += 1;
            let (back, late) = MORE.wait_timeout(q, Duration::from_secs(5)).unwrap_or_else(|e| e.into_inner());
            q = back;
            q.idle -= 1;
            if late.timed_out() && q.look.is_empty() && (q.make.is_empty() || q.making > 0) {
                q.threads -= 1;
                return;
            }
        }
    }
}
/// Gives the job back if the picture has to be made.
fn look(job: Job) -> Option<Job> {
    if job.stop.is() {
        return None;
    }
    match STORE.find(&job.key.file, job.key.px) {
        Found::Pic(p) => hand_over(job.key, Some(p), &job.mime),
        Found::Failed => hand_over(job.key, None, &job.mime),
        Found::Nothing => return Some(job),
    }
    None
}
fn make_one(job: Job) {
    if job.stop.is() {
        return;
    }
    let Key { file, px } = &job.key;
    // The file as it is now, which can be newer than the list.
    let now = std::fs::metadata(&file.path).ok().map(|m| File { path: file.path.clone(), modified: std::os::unix::fs::MetadataExt::mtime(&m), size: m.len() });
    let Some(now) = now else { return hand_over(job.key, None, &job.mime) };
    let side = store::bucket(*px);
    let made = make::make(&file.path, &job.mime, side, &job.stop);
    if made.is_none() && job.stop.is() {
        return;
    }
    // Files that are so small are read as fast as their picture would be. Those of the cache are pictures already.
    let keep = !STORE.has(&file.path) && made.as_ref().is_none_or(|p| now.size > 100_000 || p.w.max(p.h) >= side);
    let kept = match &made {
        Some(p) if keep => STORE.keep(&now, side, p),
        // It may still be on its way here.
        None if keep && glib::real_time() / 1_000_000 - now.modified > 10 => STORE.failed(&now),
        _ => Ok(()),
    };
    if let Err(e) = kept {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| eprintln!("cannot keep small pictures: {e}"));
    }
    hand_over(job.key, made, &job.mime);
}
/// To the main thread, many at once if many come.
fn hand_over(key: Key, made: Option<Pic>, mime: &str) {
    // Letters of a font are black on nothing, which a dark window hides.
    let made = made.map(|p| p.fit(key.px)).map(|p| if make::is_font(mime) { p.on_paper() } else { p });
    let ready = Ready { bytes: made.as_ref().map_or(0, |p| p.px.len()), picture: made.map(|p| p.texture()), key };
    let mut all = lock(&READY);
    all.push(ready);
    if all.len() == 1 {
        // After what is drawn and typed.
        glib::source::idle_add_full(glib::Priority::from(130), deliver);
    }
}
fn deliver() -> glib::ControlFlow {
    let begin = Instant::now();
    while begin.elapsed() < Duration::from_millis(6) {
        // The last one is taken away only when it is done: that there are some says that this is still called.
        let Some((key, picture, bytes)) = lock(&READY).first().map(|r| (r.key.clone(), r.picture.clone(), r.bytes)) else { return glib::ControlFlow::Break };
        MEMORY.with_borrow_mut(|m| m.keep(key.clone(), picture.clone(), bytes, MOST));
        let wanted = WANTED.with_borrow_mut(|w| w.remove(&key));
        for (_, done) in wanted.into_iter().flat_map(|w| w.calls) {
            done(picture.clone());
        }
        let mut all = lock(&READY);
        all.remove(0);
        if all.is_empty() {
            return glib::ControlFlow::Break;
        }
    }
    glib::ControlFlow::Continue
}

// ---- Those who wait ----

type Done = Box<dyn FnOnce(Option<gdk::Texture>)>;
struct Wanted {
    at: u64,
    stop: Cancel,
    calls: Vec<(u64, Done)>,
}
thread_local! {
    static MEMORY: RefCell<Memory> = RefCell::default();
    static WANTED: RefCell<HashMap<Key, Wanted>> = RefCell::default();
    static COUNT: Cell<u64> = const { Cell::new(0) };
}

/// Dropping it says that nobody waits for the picture any more.
pub struct Wait(Option<(Key, u64)>);
impl Drop for Wait {
    fn drop(&mut self) {
        let Some((key, id)) = self.0.take() else { return };
        // What the calls hold is let go of after this, because it can have waits of its own.
        let _gone = WANTED.try_with(|w| {
            let mut w = w.borrow_mut();
            let one = w.get_mut(&key)?;
            let call = one.calls.iter().position(|c| c.0 == id).map(|i| one.calls.remove(i));
            if !one.calls.is_empty() {
                return Some((call, None));
            }
            let one = w.remove(&key)?;
            one.stop.cancel();
            let mut q = lock(&QUEUE);
            let job = q.look.remove(&one.at).or_else(|| q.make.remove(&one.at));
            Some((call, job))
        });
    }
}
/// One that is in memory is given at once.
pub fn ready(e: &Entry, px: u32) -> Option<gdk::Texture> {
    MEMORY.with_borrow_mut(|m| m.get(&Key::of(e, px))).flatten()
}
/// Whether there can be one at all.
pub fn possible(e: &Entry) -> bool {
    /// From a disk that is far away only what comes soon.
    const FAR: u64 = 30 << 20;
    !e.folder && !e.broken && e.inside.is_none() && e.size > 0 && make::can(&e.mime) && !make::is_script(&e.mime, e.size) && (e.size < FAR || !e.path.components().any(|c| c.as_os_str() == "gvfs"))
}
/// Calls back with a picture that fits into `px` × `px`, or with nothing if there is none. The last one asked for comes first.
/// What is known already is handed over before this returns.
pub fn get(e: &Entry, px: u32, done: impl FnOnce(Option<gdk::Texture>) + 'static) -> Wait {
    let key = Key::of(e, px);
    let known = if possible(e) { MEMORY.with_borrow_mut(|m| m.get(&key)) } else { Some(None) };
    if let Some(picture) = known {
        done(picture);
        return Wait(None);
    }
    let id = COUNT.get() + 1;
    COUNT.set(id);
    WANTED.with_borrow_mut(|w| {
        if let Some(one) = w.get_mut(&key) {
            one.calls.push((id, Box::new(done)));
            // To the front with it.
            let mut q = lock(&QUEUE);
            if let Some(job) = q.look.remove(&one.at) {
                q.look.insert(id, job);
                one.at = id;
            } else if let Some(job) = q.make.remove(&one.at) {
                q.make.insert(id, job);
                one.at = id;
            }
            return;
        }
        let stop = Cancel::default();
        w.insert(key.clone(), Wanted { at: id, stop: stop.clone(), calls: vec![(id, Box::new(done))] });
        push(id, Job { key: key.clone(), mime: e.mime.clone(), stop });
    });
    Wait(Some((key, id)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::rc::Rc;

    /// A folder for this run, with a cache of its own.
    fn folder() -> PathBuf {
        static ONCE: std::sync::Once = std::sync::Once::new();
        let dir = std::env::temp_dir().join(format!("smooth-fs-thumbs-{}", std::process::id()));
        ONCE.call_once(|| {
            std::fs::create_dir_all(&dir).unwrap();
            std::env::set_var("SMOOTH_HOME", dir.join("home"));
        });
        dir
    }
    /// The main thread of these tests: one at a time.
    fn main(f: impl FnOnce(&glib::MainContext)) {
        crate::entry::main_loop(|_| f(&glib::MainContext::default()));
    }
    fn until(c: &glib::MainContext, done: impl Fn() -> bool) {
        let begin = Instant::now();
        while !done() {
            assert!(begin.elapsed() < Duration::from_secs(20), "it takes too long");
            c.iteration(false);
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    fn picture(name: &str, w: u32, h: u32) -> Entry {
        let at = folder().join(name);
        image::RgbImage::from_fn(w, h, |x, y| image::Rgb([x as u8, y as u8, 90])).save(&at).unwrap();
        Entry::read(&at).unwrap()
    }
    #[test]
    fn a_picture_is_made_kept_and_found_again() {
        main(|c| {
            let e = picture("big.png", 900, 600);
            assert!(possible(&e) && ready(&e, 96).is_none());
            let got = Rc::new(RefCell::new(vec![]));
            let waits: Vec<Wait> = (0..2)
                .map(|_| {
                    get(&e, 96, {
                        let got = got.clone();
                        move |t| got.borrow_mut().push(t)
                    })
                })
                .collect();
            until(c, || got.borrow().len() == 2);
            drop(waits);
            use smooth_kit::gtk::prelude::*;
            let t = got.borrow()[0].clone().unwrap();
            assert_eq!((t.width(), t.height()), (96, 64));
            assert_eq!(ready(&e, 96), Some(t));
            let file = Key::of(&e, 96).file;
            assert!(matches!(STORE.find(&file, 96), Found::Pic(p) if (p.w, p.h) == (128, 85)), "for the others on this desktop");
        });
    }
    #[test]
    fn nobody_hears_of_a_picture_that_nobody_waits_for() {
        main(|c| {
            let heard = Rc::new(Cell::new(0));
            let hear = |heard: &Rc<Cell<i32>>| {
                let heard = heard.clone();
                move |_| heard.set(heard.get() + 1)
            };
            let all: Vec<Entry> = (0..30).map(|i| picture(&format!("many{i}.png"), 600 + i, 400)).collect();
            let waits: Vec<Wait> = all.iter().map(|e| get(e, 64, hear(&heard))).collect();
            drop(waits);
            let _last = get(&all[29], 65, hear(&heard));
            until(c, || heard.get() > 0);
            until(c, || {
                let q = lock(&QUEUE);
                q.making == 0 && q.look.is_empty() && q.make.is_empty()
            });
            while c.iteration(false) {}
            assert_eq!(heard.get(), 1);
        });
    }
    #[test]
    fn broken_files_have_none_and_are_known_for_it() {
        main(|c| {
            let at = folder().join("broken.jpg");
            std::fs::write(&at, [&b"\xff\xd8\xff\xe0\0\x10JFIF\0"[..], &[7; 5000]].concat()).unwrap();
            let e = Entry::read(&at).unwrap();
            let got = Rc::new(Cell::new(false));
            let _wait = get(&e, 96, {
                let got = got.clone();
                move |t| {
                    assert!(t.is_none());
                    got.set(true)
                }
            });
            until(c, || got.get());
            let at_once = Rc::new(Cell::new(false));
            let _wait = get(&e, 96, {
                let a = at_once.clone();
                move |t| {
                    assert!(t.is_none());
                    a.set(true)
                }
            });
            assert!(at_once.get(), "without trying again");
        });
    }
    #[test]
    fn memory_lets_go_of_what_was_not_wanted_for_longest() {
        let mut m = Memory::default();
        let key = |i: i64| Key { file: File { path: "/a".into(), modified: i, size: 1 }, px: 9 };
        for i in 0..10 {
            m.keep(key(i), None, 800, 10_000);
        }
        assert!(m.get(&key(0)).is_some());
        m.keep(key(10), None, 800, 10_000);
        assert!(m.get(&key(0)).is_some() && m.get(&key(1)).is_none() && m.get(&key(10)).is_some());
        assert!(m.bytes <= 7_500 && m.bytes == m.all.len() * 1000);
    }
}
