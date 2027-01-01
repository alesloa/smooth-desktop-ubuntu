//! Windows of our own and everything the desktop reports. Whoever hears something, on whatever thread, only
//! writes down what happened; the program reads it later, so nothing is ever called back in the middle of
//! something else.
use gio::prelude::*;
use serde_json::{json, Value};
use smooth_platform::util::{self, number};
use smooth_platform::vk::*;
use smooth_platform::{bridge, wins, Result};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, IntoRawFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ime {
    /// Text being composed inline, with the caret offset in characters.
    Preedit(String, usize),
    /// Final composed text to insert into the active field.
    Commit(String),
    /// The input method finished or cancelled composition.
    End,
}

/// What happened, in the order it happened. The first number is the window, points are desktop pixels.
#[derive(Clone, Debug, PartialEq)]
pub enum Ev {
    Move(isize, i32, i32),
    Leave(isize),
    Press(isize, Button, i32, i32),
    Release(isize, Button, i32, i32),
    /// The mouse was taken away in the middle of a drag.
    Lost,
    Wheel(isize, i32, i32, i32),
    Key(u16),
    Char(char),
    Ime(Ime),
    /// The text for a field, from a program that took its time to hand it over.
    Pasted(crate::state::Field, String),
    Active(isize, bool),
    Clipboard,
    /// `true` when it is the wallpaper.
    Settings(bool),
    Display,
    /// Woke up from sleep.
    Resumed,
    /// The screen went on or off, or the session was locked or unlocked.
    Visible(bool),
    Power,
    /// GNOME Shell or its extension has ended, and took our windows along.
    Gone,
    /// The session ends; keep what must be kept.
    Ending,
    /// Another instance was started with this request.
    Call(Call),
    /// Files or text dragged over a window; `None` when it leaves. The last one says that it is an app.
    Drag(isize, Option<(i32, i32)>, bool),
    Drop(isize, Vec<String>, Option<String>),
    /// A screen reader or another tool wants something from the place with this number.
    Ask(isize, usize, crate::uia::Ask),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Call {
    Show = 1,
    Quit = 2,
}

/// Keys that are held down, as `extension/input.js` counts them.
const SHIFT: u8 = 1;
const CONTROL: u8 = 2;
const ALT: u8 = 4;
const WIN: u8 = 8;

/// What happened, and which keys were held down then, where that is known.
static QUEUE: Mutex<VecDeque<(Ev, Option<u8>)>> = Mutex::new(VecDeque::new());
static LAST: AtomicIsize = AtomicIsize::new(0);
static ASKED: AtomicBool = AtomicBool::new(false);

thread_local! {
    static TEXT_CURSOR: Cell<bool> = const { Cell::new(false) };
    static HELD: Cell<u8> = const { Cell::new(0) };
    /// What reports changes for as long as it exists.
    static WATCHED: RefCell<Vec<gio::Settings>> = const { RefCell::new(Vec::new()) };
    static SIGNALS: RefCell<Vec<gio::SignalSubscription>> = const { RefCell::new(Vec::new()) };
}

pub fn push(e: Ev) {
    note(e, None);
}
fn note(e: Ev, held: Option<u8>) {
    {
        let mut q = QUEUE.lock().unwrap();
        if let (Ev::Move(a, ..), Some((Ev::Move(b, ..), _))) = (&e, q.back()) {
            if a == b {
                q.pop_back();
            }
        }
        q.push_back((e, held));
    }
    wake();
}
pub fn next() -> Option<Ev> {
    let (e, held) = QUEUE.lock().unwrap().pop_front()?;
    if let Some(h) = held {
        HELD.set(h);
    }
    Some(e)
}
/// Make the main loop look at what has arrived, from any thread.
pub fn wake() {
    glib::MainContext::default().wakeup();
}
/// Wait until something happens, or until then.
pub fn wait(until: Instant) {
    let c = glib::MainContext::default();
    let left = until.saturating_duration_since(Instant::now());
    if !left.is_zero() {
        // It only has to end the waiting.
        let timer = glib::timeout_source_new(left + Duration::from_millis(1), None, glib::Priority::DEFAULT, || glib::ControlFlow::Break);
        timer.attach(Some(&c));
        c.iteration(true);
        timer.destroy();
    }
    while c.iteration(false) {}
}

/// The pointer over text: a text cursor.
pub fn text_cursor(on: bool) {
    if TEXT_CURSOR.replace(on) != on {
        bridge::tell("win.cursor", json!(on));
    }
}

/// An event of `extension/input.js`, and the keys held down with it.
fn heard(name: &str, p: &Value) -> Vec<(Ev, Option<u8>)> {
    let id = |v: &Value| v.as_i64().unwrap_or(0) as isize;
    let (w, x, y) = (id(&p["id"]), number(&p["x"]), number(&p["y"]));
    let held = p["mods"].as_u64().map(|m| m as u8);
    let button = match p["button"].as_u64() {
        Some(2) => Button::Middle,
        Some(3) => Button::Right,
        _ => Button::Left,
    };
    let text = |k: &str| p[k].as_str().map(str::to_string);
    let e = match name {
        "win.move" => Ev::Move(w, x, y),
        "win.leave" => Ev::Leave(id(p)),
        "win.press" => Ev::Press(w, button, x, y),
        "win.release" => Ev::Release(w, button, x, y),
        "win.lost" => Ev::Lost,
        "win.wheel" => Ev::Wheel(w, number(&p["by"]), x, y),
        "win.active" => Ev::Active(id(&p[0]), p[1] == true),
        "win.key" => {
            let sym = |k: &str| p[k].as_u64().and_then(|s| from_keysym(s as u32));
            // A letter of another script, or a sign where Windows has a digit: the place on the keyboard counts.
            match sym("sym").or_else(|| sym("latin")) {
                Some(k) => Ev::Key(k.0),
                None => return vec![],
            }
        }
        // With these held down it is a shortcut and types nothing.
        "win.char" if held.is_some_and(|h| h & (CONTROL | ALT | WIN) != 0) => return vec![],
        "win.char" => return p["text"].as_str().unwrap_or_default().chars().map(|c| (Ev::Char(c), held)).collect(),
        "win.ime" => Ev::Ime(match (text("commit"), text("preedit")) {
            (Some(t), _) => Ime::Commit(t),
            (_, Some(t)) => Ime::Preedit(t, p["cursor"].as_u64().unwrap_or(0) as usize),
            _ => Ime::End,
        }),
        _ => return vec![],
    };
    vec![(e, held)]
}

/// Hear what the extension reports.
pub fn register() {
    bridge::on("win", |name, p| {
        if name == "win.mods" {
            // Nothing happened, but from now on another key is up.
            let mods = p.as_u64().unwrap_or(0) as u8;
            glib::MainContext::default().invoke(move || HELD.set(mods));
            return;
        }
        for (e, held) in heard(name, p) {
            if let Ev::Active(h, on) = e {
                ASKED.fetch_and(on, Relaxed);
                // What the program asks for between two events is to be true as well.
                wins::hold(if on { h } else { 0 });
            }
            note(e, held);
        }
    });
    bridge::on("desk.monitors", |_, _| push(Ev::Display));
    bridge::on("bridge.closed", |_, _| push(Ev::Gone));
}

/// A number for a window of our own.
fn number_for_window() -> isize {
    LAST.fetch_add(1, Relaxed) + 1
}
/// Hear about the system, and be there for other copies. The number stands for the program where a window is asked for.
pub fn host() -> Result<isize> {
    let h = number_for_window();
    answer_calls()?;
    watch_settings();
    let (session, system) = (gio::BusType::Session, gio::BusType::System);
    let first = |v: &glib::Variant| v.try_child_value(0).and_then(|v| v.get::<bool>());
    signal(system, "org.freedesktop.login1", "/org/freedesktop/login1", "org.freedesktop.login1.Manager", "PrepareForSleep", move |v| {
        if first(v) == Some(false) {
            push(Ev::Resumed);
        }
    });
    signal(session, "org.gnome.ScreenSaver", "/org/gnome/ScreenSaver", "org.gnome.ScreenSaver", "ActiveChanged", move |v| {
        if let Some(on) = first(v) {
            push(Ev::Visible(!on));
        }
    });
    let properties = "org.freedesktop.DBus.Properties";
    signal(session, "org.gnome.Mutter.DisplayConfig", "/org/gnome/Mutter/DisplayConfig", properties, "PropertiesChanged", |v| {
        let changed = v.try_child_value(1).map(|v| glib::VariantDict::new(Some(&v)));
        if let Some(mode) = changed.and_then(|d| d.lookup::<i32>("PowerSaveMode").ok().flatten()) {
            push(Ev::Visible(mode == 0));
        }
    });
    signal(system, "org.freedesktop.UPower", "/org/freedesktop/UPower/devices/DisplayDevice", properties, "PropertiesChanged", |_| push(Ev::Power));
    signal(system, "org.freedesktop.UPower", "/org/freedesktop/UPower", properties, "PropertiesChanged", |_| push(Ev::Power));
    signal(system, "org.freedesktop.UPower.PowerProfiles", "/org/freedesktop/UPower/PowerProfiles", properties, "PropertiesChanged", |_| push(Ev::Power));
    join_session();
    end_well()?;
    Ok(h)
}

/// Being told to end is a reason to put everything back, not to drop it.
fn end_well() -> Result<()> {
    static DOOR: AtomicI32 = AtomicI32::new(-1);
    // A handler may do next to nothing; writing a byte is allowed.
    extern "C" fn told(_: libc::c_int) {
        unsafe { libc::write(DOOR.load(Relaxed), [0u8].as_ptr() as _, 1) };
    }
    let (mut hear, tell) = UnixStream::pair()?;
    DOOR.store(tell.into_raw_fd(), Relaxed);
    util::thread("signals", move || {
        while hear.read_exact(&mut [0]).is_ok() {
            push(Ev::Call(Call::Quit));
        }
    });
    for s in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
        unsafe { libc::signal(s, told as *const () as libc::sighandler_t) };
    }
    Ok(())
}

/// Hear a signal of the bus for as long as the program runs. A service that is not there never sends one.
fn signal(bus: gio::BusType, name: &str, path: &str, interface: &str, member: &str, f: impl Fn(&glib::Variant) + 'static) {
    let Ok(bus) = gio::bus_get_sync(bus, gio::Cancellable::NONE) else { return };
    let s = bus.subscribe_to_signal(Some(name), Some(interface), Some(member), Some(path), None, gio::DBusSignalFlags::NONE, move |s| f(s.parameters));
    SIGNALS.with_borrow_mut(|v| v.push(s));
}

fn watch_settings() {
    const LOOKS: [(&str, &str); 4] = [
        ("org.gnome.desktop.interface", "color-scheme"),
        ("org.gnome.desktop.a11y.interface", "high-contrast"),
        ("org.gnome.desktop.input-sources", "sources"),
        ("org.gnome.desktop.background", "picture-uri"),
    ];
    let all = LOOKS.into_iter().filter_map(|(schema, key)| {
        let s = util::settings(schema, key)?;
        let wallpaper = schema.ends_with("background");
        s.connect_changed(None, move |_, _| push(Ev::Settings(wallpaper)));
        // Only what was read once is reported when it changes.
        s.value(key);
        Some(s)
    });
    WATCHED.set(all.collect());
}

/// Tell the session that we are here, so that it asks us before it ends.
fn join_session() {
    let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) else { return };
    const NAME: &str = "org.gnome.SessionManager";
    let id = std::env::var("DESKTOP_AUTOSTART_ID").unwrap_or_default();
    let args = (smooth_core::APP.to_lowercase(), id).to_variant();
    let b = bus.clone();
    bus.call(Some(NAME), "/org/gnome/SessionManager", NAME, "RegisterClient", Some(&args), None, gio::DBusCallFlags::NONE, 5000, gio::Cancellable::NONE, move |r| {
        let Some(me) = r.ok().and_then(|v| v.try_child_value(0)?.get::<glib::variant::ObjectPath>()) else { return };
        let me = me.as_str().to_string();
        const PRIVATE: &str = "org.gnome.SessionManager.ClientPrivate";
        for member in ["QueryEndSession", "EndSession", "Stop"] {
            let (bus, path) = (b.clone(), me.clone());
            signal(gio::BusType::Session, NAME, &me, PRIVATE, member, move |_| {
                push(if member == "QueryEndSession" { Ev::Ending } else { Ev::Call(Call::Quit) });
                if member != "Stop" {
                    let yes = (true, "").to_variant();
                    bus.call(Some(NAME), &path, PRIVATE, "EndSessionResponse", Some(&yes), None, gio::DBusCallFlags::NONE, 5000, gio::Cancellable::NONE, |_| {});
                }
            });
        }
    });
}

/// A pair of windows for one screen: one covering it that shows things and lets every click through,
/// and one invisible window sized tightly to its active region, which hears the pointer and the keys.
pub fn pair(x: i32, y: i32, w: i32, h: i32) -> Result<(isize, isize)> {
    let (show, input) = (number_for_window(), number_for_window());
    bridge::call("win.open", json!({ "id": show, "kind": "show", "x": x, "y": y, "w": w, "h": h }))?;
    bridge::call("win.open", json!({ "id": input, "kind": "input", "x": x, "y": y, "w": 1, "h": 1 })).inspect_err(|_| destroy(show))?;
    Ok((show, input))
}
/// Move and resize a window.
pub fn place(h: isize, x: i32, y: i32, w: i32, h_px: i32) {
    bridge::tell("win.place", json!({ "id": h, "x": x, "y": y, "w": w, "h": h_px }));
}
/// Let the window take clicks in these rounded boxes (`left, top, right, bottom, radius`) only.
pub fn region(input: isize, origin: (i32, i32), boxes: &[(i32, i32, i32, i32, i32)]) {
    let (ox, oy) = origin;
    let boxes: Vec<_> = boxes.iter().map(|(l, t, r, b, q)| [l - ox, t - oy, r - ox, b - oy, *q]).collect();
    bridge::tell("win.region", json!({ "id": input, "boxes": boxes }));
}
pub fn visible(h: isize, on: bool) {
    bridge::tell("win.visible", json!({ "id": h, "on": on }));
}
pub fn raise(h: isize) {
    bridge::tell("win.raise", json!(h));
}
pub fn destroy(h: isize) {
    bridge::tell("win.destroy", json!(h));
}
/// The extension holds the mouse for us from the press of a button to its release. This lets go earlier, or takes it again.
pub fn capture(h: Option<isize>) {
    bridge::tell("win.capture", json!(h));
}
/// Take the keyboard.
pub fn focus(h: isize) {
    match bridge::call("win.focus", json!(h)) {
        // Who asks next who has the keyboard is to hear that it is us.
        Ok(got) if got == true => {
            wins::hold(h);
            ASKED.store(true, Relaxed);
        }
        // A window of GNOME that asks something keeps it.
        Ok(_) => {}
        Err(e) => eprintln!("the keyboard: {e}"),
    }
}
/// Whether the keyboard is ours because we took it. GNOME also gives it back to whoever had it before a dialog of the
/// system or the overview.
pub fn asked() -> bool {
    ASKED.load(Relaxed)
}
/// Leave the keyboard to the window that is in front, if there is one.
pub fn give_back() {
    bridge::tell("win.give_back", Value::Null);
}
/// Whether a key was down when what is being handled now happened.
pub fn held(k: VIRTUAL_KEY) -> bool {
    let bit = match k {
        VK_SHIFT => SHIFT,
        VK_CONTROL => CONTROL,
        VK_MENU => ALT,
        VK_LWIN | VK_RWIN => WIN,
        _ => 0,
    };
    HELD.get() & bit != 0
}
/// Tell the input method where the caret is, so its candidate window opens next to it.
pub fn caret(h: isize, x: i32, y: i32, height: i32) {
    bridge::tell("win.caret", json!({ "id": h, "x": x, "y": y, "h": height }));
}
/// Cancel any active input-method composition.
pub fn cancel_ime() {
    bridge::tell("win.cancel_ime", Value::Null);
}
/// The sound the desktop has for this (names of the freedesktop sound theme).
pub fn sound(name: &str) {
    bridge::tell("desk.sound", json!(name));
}

/// Where the running copy listens. Copies with different data are different programs.
pub fn door() -> PathBuf {
    let id = util::sha256(util::data_dir().as_os_str().as_encoded_bytes());
    glib::user_runtime_dir().join("smooth").join(format!("{}.sock", &id[..16]))
}
/// Where our task manager hears which windows there are. A door of its own: the one above takes all it does not know for
/// a wish to see the settings.
pub fn windows_door() -> PathBuf {
    door().with_extension("windows.sock")
}
/// Nobody is here any more. Only for the copy that `guard::alone` has let in.
pub fn close_doors() {
    for at in [door(), windows_door()] {
        let _ = std::fs::remove_file(at);
    }
}
fn answer_calls() -> Result<()> {
    let at = door();
    if let Some(dir) = at.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // Left behind by a copy that did not end properly.
    close_doors();
    let l = UnixListener::bind(&at)?;
    if let Err(e) = wins::serve(&windows_door()) {
        eprintln!("the task manager will not know the windows: {e}");
    }
    util::thread("calls", move || answer(&l, |c| push(Ev::Call(c))));
    Ok(())
}
fn answer(l: &UnixListener, heard: impl Fn(Call)) {
    for mut s in l.incoming().flatten() {
        let mut what = [0u8; 1];
        // Who only looks whether somebody is there says nothing. Who says nothing and stays must not keep out the others.
        let _ = s.set_read_timeout(Some(Duration::from_millis(500)));
        if s.read_exact(&mut what).is_err() {
            continue;
        }
        let _ = s.write_all(&std::process::id().to_le_bytes());
        heard(if what[0] == Call::Quit as u8 { Call::Quit } else { Call::Show });
    }
}
/// Whether an instance is running and has come far enough to be spoken to.
pub fn there() -> bool {
    UnixStream::connect(door()).is_ok()
}
/// Send a request to the instance that is already running, and get the number of its process. One that hangs does not
/// answer, but the system knows whose door it is.
pub fn call(c: Call) -> Option<u32> {
    call_at(&door(), c)
}
fn call_at(door: &Path, c: Call) -> Option<u32> {
    let mut s = UnixStream::connect(door).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    s.write_all(&[c as u8]).ok()?;
    let mut pid = [0u8; 4];
    match s.read_exact(&mut pid) {
        Ok(()) => Some(u32::from_le_bytes(pid)),
        Err(_) => owner(&s),
    }
}
/// The process that listens at the other end.
fn owner(s: &UnixStream) -> Option<u32> {
    let mut who = libc::ucred { pid: 0, uid: 0, gid: 0 };
    let mut size = size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: the system writes at most `size` bytes into a structure of that size.
    let r = unsafe { libc::getsockopt(s.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&raw mut who).cast(), &mut size) };
    (r == 0 && who.pid > 0).then_some(who.pid as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn one(name: &str, p: Value) -> (Ev, Option<u8>) {
        let mut v = heard(name, &p);
        assert_eq!(v.len(), 1, "{name}");
        v.remove(0)
    }
    #[test]
    fn one_that_hangs_still_says_who_it_is() {
        let at = std::env::temp_dir().join(format!("smooth-door-hangs-{}", std::process::id()));
        let _ = std::fs::remove_file(&at);
        assert_eq!(call_at(&at, Call::Quit), None);
        let _door = UnixListener::bind(&at).unwrap();
        assert_eq!(call_at(&at, Call::Quit), Some(std::process::id()));
        std::fs::remove_file(at).unwrap();
    }
    #[test]
    fn who_says_nothing_keeps_nobody_out() {
        let at = std::env::temp_dir().join(format!("smooth-door-silent-{}", std::process::id()));
        let _ = std::fs::remove_file(&at);
        let l = UnixListener::bind(&at).unwrap();
        let _silent = UnixStream::connect(&at).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            answer(&l, |c| {
                let _ = tx.send(c);
            })
        });
        assert_eq!(call_at(&at, Call::Quit), Some(std::process::id()));
        assert_eq!(rx.recv_timeout(Duration::from_secs(1)), Ok(Call::Quit));
        std::fs::remove_file(at).unwrap();
    }
    #[test]
    fn events_of_the_pointer() {
        assert_eq!(one("win.move", json!({"id": 3, "x": 10, "y": -4, "mods": 1})), (Ev::Move(3, 10, -4), Some(SHIFT)));
        assert_eq!(one("win.press", json!({"id": 3, "x": 1, "y": 2, "button": 3, "mods": 0})).0, Ev::Press(3, Button::Right, 1, 2));
        assert_eq!(one("win.release", json!({"id": 3, "x": 1, "y": 2, "button": 2, "mods": 0})).0, Ev::Release(3, Button::Middle, 1, 2));
        assert_eq!(one("win.wheel", json!({"id": 3, "x": 1, "y": 2, "by": -120, "mods": 0})).0, Ev::Wheel(3, -120, 1, 2));
        assert_eq!(one("win.leave", json!(3)).0, Ev::Leave(3));
        assert_eq!(one("win.active", json!([3, true])).0, Ev::Active(3, true));
    }
    #[test]
    fn keys_go_by_their_place_where_they_have_no_number() {
        // Cyrillic В on the key that has D in Latin layouts, & on the 1 of a French keyboard.
        assert_eq!(one("win.key", json!({"id": 3, "sym": 0x06d7, "latin": 'v' as u32, "mods": 2})), (Ev::Key(VK_V.0), Some(CONTROL)));
        assert_eq!(one("win.key", json!({"id": 3, "sym": '&' as u32, "latin": '1' as u32, "mods": 0})).0, Ev::Key(VK_1.0));
        assert_eq!(one("win.key", json!({"id": 3, "sym": 'a' as u32, "latin": 'q' as u32, "mods": 0})).0, Ev::Key(VK_A.0));
    }
    #[test]
    fn shortcuts_type_nothing() {
        assert_eq!(one("win.char", json!({"id": 3, "text": "ż", "mods": 1})).0, Ev::Char('ż'));
        assert!(heard("win.char", &json!({"id": 3, "text": "a", "mods": 2})).is_empty());
        assert!(heard("win.char", &json!({"id": 3, "text": "a", "mods": 4})).is_empty());
    }
    #[test]
    fn input_methods() {
        assert_eq!(one("win.ime", json!({"id": 3, "preedit": "明天", "cursor": 2})).0, Ev::Ime(Ime::Preedit("明天".into(), 2)));
        assert_eq!(one("win.ime", json!({"id": 3, "commit": "明天"})).0, Ev::Ime(Ime::Commit("明天".into())));
        assert_eq!(one("win.ime", json!({"id": 3, "end": true})).0, Ev::Ime(Ime::End));
    }
}
