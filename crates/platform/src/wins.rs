//! Open windows: which there are, whose they are, and what can be done with them.
//!
//! The extension sends the whole list whenever something in it has changed. It is kept here, so whoever asks about
//! a window gets the answer from memory; only what is done to a window goes over the line.
use crate::bridge;
use crate::image::{self, Pixels};
use crate::util::{file_stem, number, process_path, thread, RECT};
use crate::Post;
use gio::prelude::*;
use serde_json::{json, Value};
use smooth_core::layout::land;
use smooth_core::tasks::Home;
use smooth_core::{rect, Rect};
use std::io::Write;
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex, Once, RwLock};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub struct Win {
    pub hwnd: isize,
    pub title: String,
    /// The app's own id if it has one.
    pub aumid: String,
    pub exe: String,
    pub pid: u32,
    pub minimized: bool,
    pub monitor: isize,
}

impl Win {
    /// How much wider than tall it is; `None` while it has no place on a screen.
    pub fn aspect(&self) -> Option<f32> {
        desk().get(self.hwnd).and_then(Seen::aspect)
    }
}

/// GNOME itself has the keyboard: its overview, one of its menus, a question of its own.
const SHELL: isize = -1;

/// A window as the extension describes it.
#[derive(Clone, Debug, Default, PartialEq)]
struct Seen {
    id: isize,
    title: String,
    app: String,
    pid: u32,
    /// The window itself, or the main one if it is a dialog of it.
    main: isize,
    screen: isize,
    /// Where it is, in the pixels of its own screen and of those it reaches into.
    at: Vec<(isize, RECT)>,
    /// Would a taskbar show it?
    task: bool,
    /// On the workspace that is open.
    here: bool,
    desktop: bool,
    minimized: bool,
    maximized: bool,
    full: bool,
    resizable: bool,
    moves: bool,
    can_maximize: bool,
    can_minimize: bool,
    attention: bool,
    game: bool,
    alive: bool,
    /// What X calls it; 0 for a window that does not come from there.
    x: u32,
}
#[derive(Clone, Debug, Default, PartialEq)]
struct Screen {
    id: isize,
    scale: f32,
    all: RECT,
    work: RECT,
}
/// Everything the extension says about windows.
#[derive(Clone, Debug, Default, PartialEq)]
struct Desk {
    active: isize,
    /// Who draws the desktop. The first is GNOME Shell.
    shell: Vec<u32>,
    /// The window somebody drags or sizes right now.
    drag: isize,
    /// Programs that show a menu.
    menus: Vec<u32>,
    screens: Vec<Screen>,
    /// In the order of use.
    wins: Vec<Seen>,
}

fn bounds(v: &[Value]) -> RECT {
    let n = |i: usize| v.get(i).map_or(0, number);
    RECT { left: n(0), top: n(1), right: n(0) + n(2), bottom: n(1) + n(3) }
}
fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], |a| a)
}
fn id(v: &Value) -> isize {
    v.as_i64().unwrap_or(0) as isize
}
fn yes(v: &Value) -> bool {
    v.as_bool().unwrap_or(false)
}
fn numbers(v: &Value) -> Vec<u32> {
    list(v).iter().map(|p| id(p) as u32).collect()
}
fn seen(v: &Value) -> Seen {
    let text = |k: &str| v[k].as_str().unwrap_or_default().to_string();
    Seen {
        id: id(&v["id"]),
        title: text("title"),
        app: text("app"),
        pid: id(&v["pid"]) as u32,
        main: id(&v["main"]),
        screen: id(&v["screen"]),
        at: list(&v["at"]).iter().map(|b| (id(&b[0]), bounds(list(b).get(1..).unwrap_or_default()))).collect(),
        task: yes(&v["task"]),
        here: yes(&v["here"]),
        desktop: yes(&v["desktop"]),
        minimized: yes(&v["min"]),
        maximized: yes(&v["max"]),
        full: yes(&v["full"]),
        resizable: yes(&v["sized"]),
        moves: yes(&v["moves"]),
        can_maximize: yes(&v["up"]),
        can_minimize: yes(&v["down"]),
        attention: yes(&v["attention"]),
        game: yes(&v["game"]),
        alive: yes(&v["alive"]),
        x: id(&v["x"]) as u32,
    }
}
fn read(v: &Value) -> Desk {
    let screen = |s: &Value| Screen { id: id(&s["id"]), scale: s["scale"].as_f64().unwrap_or(1.0) as f32, all: bounds(list(&s["box"])), work: bounds(list(&s["work"])) };
    Desk {
        active: id(&v["active"]),
        shell: numbers(&v["shell"]),
        drag: id(&v["drag"]),
        menus: numbers(&v["menus"]),
        screens: list(&v["screens"]).iter().map(screen).collect(),
        wins: list(&v["all"]).iter().map(seen).collect(),
    }
}
impl Desk {
    fn get(&self, h: isize) -> Option<&Seen> {
        self.wins.iter().find(|w| w.id == h && h != 0)
    }
    /// The windows on the taskbar: those of the open workspace that have a name and are not ours.
    fn tasks(&self) -> impl Iterator<Item = &Seen> {
        self.wins.iter().filter(|w| w.task && w.here && !w.title.is_empty() && w.pid != std::process::id())
    }
    /// The screen at a point, or the one closest to it.
    fn screen_at(&self, x: i32, y: i32) -> Option<&Screen> {
        let away = |r: &RECT| {
            let (dx, dy) = ((r.left - x).max(x - (r.right - 1)).max(0) as i64, (r.top - y).max(y - (r.bottom - 1)).max(0) as i64);
            dx * dx + dy * dy
        };
        self.screens.iter().min_by_key(|s| away(&s.all))
    }
}

/// `None` until the extension has said something, or has been asked.
static DESK: RwLock<Option<Arc<Desk>>> = RwLock::new(None);

/// The list as it is now. The first time it has to be asked for, so not from a `bridge::on`.
fn desk() -> Arc<Desk> {
    listen();
    let on = FOLLOW.load(SeqCst) || DRAGS.load(SeqCst);
    if bridge::connected() && FOLLOWED.swap(on, SeqCst) != on {
        bridge::tell("wins.follow", json!(on));
    }
    if let Some(d) = &*DESK.read().unwrap() {
        return d.clone();
    }
    let Ok(v) = bridge::call("wins.list", Value::Null) else { return Default::default() };
    // What has been reported in the meantime is newer.
    DESK.write().unwrap().get_or_insert_with(|| Arc::new(read(&v))).clone()
}
fn listen() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        bridge::on("wins.changed", |_, p| {
            let new = Arc::new(read(p));
            let old = DESK.write().unwrap().replace(new.clone()).unwrap_or_default();
            news(&old, &new, FOLLOW.load(SeqCst), DRAGS.load(SeqCst)).into_iter().for_each(tell);
        });
        bridge::on("bar.bubble", |_, _| tell(News::Changed(Change::Bubble(0))));
        // Without the extension there are no windows to speak of, but the desktop must still not be ended.
        bridge::on("bridge.closed", |_, _| {
            let mut d = DESK.write().unwrap();
            let shell = d.take().map_or(vec![], |d| d.shell.clone());
            *d = Some(Arc::new(Desk { shell, ..Default::default() }));
        });
    });
}

/// Lists the windows a taskbar shows.
#[derive(Default)]
pub struct Lister;

impl Lister {
    /// Front to back.
    pub fn list(&self) -> Vec<Win> {
        let win = |w: &Seen| Win { hwnd: w.id, title: w.title.clone(), aumid: w.app.clone(), exe: process_path(w.pid).unwrap_or_default(), pid: w.pid, minimized: w.minimized, monitor: w.screen };
        desk().tasks().map(win).collect()
    }
}

/// Tell whoever connects here which windows a taskbar shows, the one used last first, as `[[pid, "title"], ...]`. GNOME
/// says that only to its extensions, and our task manager wants to know.
pub fn serve(at: &Path) -> std::io::Result<()> {
    tell_windows(at, || DESK.read().unwrap().clone().unwrap_or_default())
}
fn tell_windows(at: &Path, known: impl Fn() -> Arc<Desk> + Send + 'static) -> std::io::Result<()> {
    let l = UnixListener::bind(at)?;
    thread("windows", move || {
        for mut s in l.incoming().flatten() {
            let list: Vec<Value> = known().tasks().map(|w| json!([w.pid, w.title])).collect();
            // Who does not read must not keep the next one waiting.
            let _ = s.set_write_timeout(Some(Duration::from_millis(500)));
            let _ = s.write_all(Value::from(list).to_string().as_bytes());
        }
    });
    Ok(())
}

pub fn title(h: isize) -> String {
    desk().get(h).map_or(String::new(), |w| w.title.clone())
}

/// The icon a window shows for itself. Only programs that came from X have one; Wayland has nothing for it that GNOME
/// would take. The server of X has to answer first, so not for the thread of the interface.
pub fn icon(h: isize) -> Option<Pixels> {
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt};
    let window = desk().get(h).map(|w| w.x).filter(|x| *x != 0)?;
    let (x, _) = x11rb::connect(None).ok()?;
    let name = x.intern_atom(true, b"_NET_WM_ICON").ok()?.reply().ok()?.atom;
    let all = x.get_property(false, window, name, AtomEnum::CARDINAL, 0, u32::MAX / 4).ok()?.reply().ok()?;
    let words: Vec<u32> = all.value32()?.collect();
    picture(&words).map(image::trim)
}
/// The best of the pictures in there, which is the largest that is no larger than an icon. Each is its width, its
/// height, and its pixels as `0xaarrggbb`.
fn picture(mut v: &[u32]) -> Option<Pixels> {
    const LARGE: u32 = 256;
    let mut all: Vec<(u32, u32, &[u32])> = vec![];
    while let [w, h, rest @ ..] = v {
        let Some((p, more)) = (*w as usize).checked_mul(*h as usize).and_then(|n| rest.split_at_checked(n)) else { break };
        if !p.is_empty() {
            all.push((*w, *h, p));
        }
        v = more;
    }
    let (w, h, p) = all.into_iter().max_by_key(|(w, h, _)| {
        let s = *w.max(h) as i64;
        if s <= LARGE as i64 {
            s
        } else {
            -s
        }
    })?;
    let part = |p: &u32, by: u32| ((p >> by & 0xff) * (p >> 24) + 127) / 255;
    let bgra = p.iter().flat_map(|p| [part(p, 0) as u8, part(p, 8) as u8, part(p, 16) as u8, (p >> 24) as u8]).collect();
    Some(Pixels { w, h, bgra })
}

/// The window that has the keyboard, one of Smooth's own included. 0 if there is none, less if it is with GNOME.
pub fn foreground() -> isize {
    desk().active
}
/// A window of Smooth's own has just been given the keyboard, or (0) has lost it. The list says who has it, but only in
/// a moment.
pub fn hold(own: isize) {
    if let Some(d) = &mut *DESK.write().unwrap() {
        Arc::make_mut(d).active = own;
    }
}
/// Does the program in front show a menu? `known` are the windows on the taskbar, which are none.
pub fn menu_of(process: u32, known: impl Fn(isize) -> bool) -> bool {
    let (h, d) = (foreground(), desk());
    if process == 0 || pid(h) != process {
        return false;
    }
    // An ordinary menu belongs to a window that may stay hidden, others are a window themselves.
    d.menus.contains(&process) || !known(h) && d.get(h).is_some_and(|w| !w.minimized)
}
/// The window itself, or the main one if it is a dialog of it.
pub fn root_owner(h: isize) -> isize {
    desk().get(h).map_or(h, |w| w.main)
}
pub fn pid(h: isize) -> u32 {
    let d = desk();
    match h {
        0 => 0,
        SHELL => d.shell.first().copied().unwrap_or(0),
        // One that has the keyboard and is not in the list is ours.
        _ => d.get(h).map_or(if h == d.active { std::process::id() } else { 0 }, |w| w.pid),
    }
}
pub fn exists(h: isize) -> bool {
    desk().get(h).is_some()
}
pub fn minimized(h: isize) -> bool {
    desk().get(h).is_some_and(|w| w.minimized)
}
/// Open, but on another workspace.
pub fn elsewhere(h: isize) -> bool {
    desk().get(h).is_some_and(|w| w.task && !w.here)
}
/// Does this window belong to a tool for screenshots? Start and the settings stay open under one.
pub fn is_screenshot_tool(h: isize) -> bool {
    desk().get(h).is_some_and(|w| takes_screenshots(&w.app) || takes_screenshots(&process_path(w.pid).unwrap_or_default()))
}
/// By the id of an app or the path of a program.
fn takes_screenshots(name: &str) -> bool {
    const TOOLS: [&str; 9] = ["flameshot", "ksnip", "spectacle", "shutter", "gradia", "satty", "swappy", "gnome-screenshot", "xfce4-screenshooter"];
    let name = name.strip_suffix(".desktop").unwrap_or(name).to_lowercase();
    name.rsplit(['/', '.', '_']).next().is_some_and(|n| TOOLS.contains(&n))
}
/// Keys for a screenshot were pressed a moment ago, or a tool for that is in front.
pub fn screenshot_in_progress() -> bool {
    crate::keys::snip_coming() || is_screenshot_tool(foreground())
}
/// Bring it to the front, or its open dialog, if there is one. One that was put away comes back.
pub fn activate(h: isize) {
    bridge::tell("wins.activate", json!(h));
}
/// Give it the keyboard, whatever state it is in.
pub fn front(h: isize) {
    crate::util::foreground(h);
}

/// Let whoever wants to come to the front, as far as this is ours to give: for some seconds GNOME does not hold back
/// a window that asks for it.
pub fn let_forward() {
    bridge::tell("wins.let_forward", Value::Null);
}

/// Where a window ends up when it is dropped somewhere.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Landing {
    pub monitor: isize,
    /// What will be seen of it, on the desktop.
    pub seen: Rect,
    /// It stays maximised or full-screen, and fills the other screen in the same way.
    whole: bool,
}
fn from(r: RECT) -> Rect {
    rect(r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32)
}
/// Where window `h` goes when it is dropped at that point of the desktop. A maximised one stays
/// maximised and a full-screen one full-screen, so on the screen they are on they go nowhere.
/// Others keep their size.
pub fn landing(h: isize, x: i32, y: i32) -> Option<Landing> {
    desk().landing(h, x, y)
}
impl Desk {
    fn landing(&self, h: isize, x: i32, y: i32) -> Option<Landing> {
        let (w, to) = (self.get(h)?, self.screen_at(x, y)?);
        if w.full || w.maximized {
            let elsewhere = w.screen != to.id || w.minimized;
            return elsewhere.then_some(Landing { monitor: to.id, seen: from(if w.full { to.all } else { to.work }), whole: true });
        }
        let was = self.screens.iter().find(|s| s.id == w.screen)?;
        let size = from(w.at.first()?.1);
        // On a screen with another scale it is as large as before to the eye, not in pixels.
        let k = to.scale / was.scale;
        Some(Landing { monitor: to.id, seen: land((size.w * k, size.h * k), (x as f32, y as f32), from(to.work)), whole: false })
    }
}
/// Move it there. `false` when the window is not to be moved, or is gone. A program that hangs moves when it is back.
pub fn move_to(h: isize, l: &Landing) -> bool {
    let movable = desk().get(h).is_some_and(|w| w.moves || w.full || w.maximized);
    if movable {
        let place = (!l.whole).then(|| [l.seen.x, l.seen.y, l.seen.w, l.seen.h].map(|v| v.round() as i32));
        bridge::tell("wins.move", json!({ "w": h, "screen": l.monitor, "box": place }));
    }
    movable
}
pub fn minimize(h: isize) {
    bridge::tell("wins.minimize", json!(h));
}
/// Say where windows go when they are put away, by whatever means, and where they come from again.
pub fn homes(list: &[Home]) {
    let list: Vec<Value> = list.iter().map(|h| json!([h.window, h.screen, h.at[0], h.at[1], h.at[2], h.at[3]])).collect();
    bridge::tell("wins.homes", json!(list));
}
/// Let windows that are put away run into their home like out of a bottle, and come back the same way.
pub fn genie(on: bool) {
    bridge::tell("wins.genie", json!(on));
}
/// The next window that opens within some seconds grows out of this box of the desktop: left, top, width and height.
pub fn comes_from(place: Option<[i32; 4]>) {
    bridge::tell("wins.comes", json!(place));
}
/// Show a window whole, where it is or would come back to, above all the others. It comes and goes in that time.
pub fn peek(h: Option<isize>, time: std::time::Duration) {
    bridge::tell("wins.peek", h.map_or(Value::Null, |h| json!({ "w": h, "ms": time.as_millis() as u64 })));
}

/// The half (or quarter) of the screen a window fills: left or right, and all of its height, the upper or the lower part.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    right: bool,
    /// True: the lower one.
    part: Option<bool>,
}
fn place_rect(w: RECT, p: Place) -> RECT {
    let (x, y) = ((w.left + w.right) / 2, (w.top + w.bottom) / 2);
    let (left, right) = if p.right { (x, w.right) } else { (w.left, x) };
    let (top, bottom) = match p.part {
        None => (w.top, w.bottom),
        Some(false) => (w.top, y),
        Some(true) => (y, w.bottom),
    };
    RECT { left, top, right, bottom }
}
fn place_of(w: RECT, r: RECT) -> Option<Place> {
    let near = |a: RECT| [(a.left, r.left), (a.top, r.top), (a.right, r.right), (a.bottom, r.bottom)].iter().all(|(a, b)| (a - b).abs() <= 8);
    [false, true].into_iter().flat_map(|right| [None, Some(false), Some(true)].map(|part| Place { right, part })).find(|p| near(place_rect(w, *p)))
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Move {
    To(Place),
    Back,
    /// As without halves: larger, smaller, away.
    Size(bool),
}
/// `dir`: -1 left, 1 right, 0 with `up` or down.
fn arrow(now: Option<Place>, dir: i32, up: bool) -> Move {
    match (now, dir) {
        (Some(p), 0) => match (p.part, up) {
            (None, _) => Move::To(Place { part: Some(!up), ..p }),
            (Some(true), true) | (Some(false), false) => Move::To(Place { part: None, ..p }),
            (Some(_), _) => Move::Size(up),
        },
        (Some(p), d) if p.right == (d < 0) && p.part.is_none() => Move::Back,
        (Some(p), d) => Move::To(Place { right: d > 0, ..p }),
        (None, 0) => Move::Size(up),
        (None, d) => Move::To(Place { right: d > 0, part: None }),
    }
}
/// Super and an arrow: halves and quarters of the screen, and back again.
pub fn snap(h: isize, dir: i32, up: bool) {
    /// Where windows were before they were put into a half; `None` for one that was maximised.
    static BEFORE: Mutex<Vec<(isize, Option<RECT>)>> = Mutex::new(vec![]);
    let d = desk();
    let mut before = BEFORE.lock().unwrap();
    before.retain(|b| d.get(b.0).is_some());
    if let Some((method, what)) = d.snap(h, dir, up, &mut before) {
        bridge::tell(method, what);
    }
}
impl Desk {
    /// What to tell the extension for that.
    fn snap(&self, h: isize, dir: i32, up: bool, before: &mut Vec<(isize, Option<RECT>)>) -> Option<(&'static str, Value)> {
        let w = self.get(h).filter(|w| w.resizable && w.moves && !w.full && !w.desktop)?;
        let (s, r) = (self.screens.iter().find(|s| s.id == w.screen)?, w.at.first()?.1);
        let now = if w.maximized { None } else { place_of(s.work, r) };
        let put = |r: RECT| ("wins.move", json!({ "w": h, "screen": s.id, "box": [r.left, r.top, r.right - r.left, r.bottom - r.top] }));
        match arrow(now, dir, up) {
            Move::Size(up) => step(w, up).map(|m| (m, json!(h))),
            Move::Back => match before.iter().position(|b| b.0 == h) {
                Some(i) => Some(before.remove(i).1.map_or(("wins.maximize", json!(h)), put)),
                // Somebody else has put it there, or it was before this start.
                None => Some(put(place_rect(s.work, Place { right: dir > 0, part: None }))),
            },
            Move::To(p) => {
                if now.is_none() {
                    before.retain(|b| b.0 != h);
                    before.push((h, (!w.maximized).then_some(r)));
                }
                Some(put(place_rect(s.work, p)))
            }
        }
    }
}
/// Win+Up and Win+Down, for a window that has the buttons for it.
pub fn resize(h: isize, up: bool) {
    if let Some(what) = desk().get(h).and_then(|w| step(w, up)) {
        bridge::tell(what, json!(h));
    }
}
fn step(w: &Seen, up: bool) -> Option<&'static str> {
    let (can, what) = match (up, w.maximized) {
        (true, _) => (w.can_maximize, "wins.maximize"),
        (false, true) => (w.can_maximize, "wins.restore"),
        (false, false) => (w.can_minimize, "wins.minimize"),
    };
    can.then_some(what)
}
pub fn close(h: isize) {
    bridge::tell("wins.close", json!(h));
}
pub fn hung(h: isize) -> bool {
    desk().get(h).is_some_and(|w| !w.alive)
}
/// The process that draws the desktop.
pub fn is_shell(pid: u32) -> bool {
    pid == 0 || desk().shell.contains(&pid)
}
/// End a program, but never the desktop.
pub fn end_task(pid: u32) -> bool {
    !is_shell(pid) && end(pid)
}
pub fn end(pid: u32) -> bool {
    // 0 and less stand for whole groups of processes.
    libc::pid_t::try_from(pid).is_ok_and(|p| p > 0 && unsafe { libc::kill(p, libc::SIGKILL) } == 0)
}
/// Does it run as administrator? Also yes when nobody can tell.
pub fn elevated(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/status")).ok().and_then(|s| effective_user(&s)).is_none_or(|u| u == 0)
}
/// Out of `Uid: real effective saved file`.
fn effective_user(status: &str) -> Option<u32> {
    status.lines().find_map(|l| l.strip_prefix("Uid:"))?.split_whitespace().nth(1)?.parse().ok()
}

fn covers(w: &Seen, screen: RECT) -> bool {
    // A window as large as the screen need not be a full-screen one: a maximised one is, too, while the bar takes
    // no room. A game without a frame says neither, but it cannot be resized.
    let fills = |r: &RECT| r.left <= screen.left && r.top <= screen.top && r.right >= screen.right && r.bottom >= screen.bottom;
    (w.full || !w.maximized && !w.resizable) && w.at.first().is_some_and(|(_, r)| fills(r))
}
/// The monitor a window covers completely, taskbar area included.
pub fn fullscreen(h: isize) -> Option<isize> {
    // A tool for screenshots covers everything, and is soon gone.
    desk().fullscreen(h).filter(|_| !is_screenshot_tool(h))
}
impl Desk {
    fn fullscreen(&self, h: isize) -> Option<isize> {
        let w = self.get(h).filter(|w| w.here && !w.minimized && !w.desktop && w.pid != std::process::id())?;
        let s = self.screens.iter().find(|s| s.id == w.screen)?;
        covers(w, s.all).then_some(s.id)
    }
}
/// Does what is visible of a window reach into this part of a monitor (`left, top, right, bottom`)?
pub fn reaches(h: isize, monitor: isize, part: (i32, i32, i32, i32)) -> bool {
    reach(h, monitor, part).is_some()
}
/// The place of what is visible of a window, if it reaches into this part of a monitor.
pub fn reach(h: isize, monitor: isize, part: (i32, i32, i32, i32)) -> Option<(i32, i32, i32, i32)> {
    desk().get(h)?.reach(monitor, part)
}
impl Seen {
    fn aspect(&self) -> Option<f32> {
        let r = self.at.iter().find(|p| p.0 == self.screen).or(self.at.first())?.1;
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        (w > 0 && h > 0).then_some(w as f32 / h as f32)
    }
    fn reach(&self, monitor: isize, (l, t, r, b): (i32, i32, i32, i32)) -> Option<(i32, i32, i32, i32)> {
        let q = self.at.iter().find(|p| p.0 == monitor)?.1;
        (q.left < r && q.right > l && q.top < b && q.bottom > t).then_some((q.left, q.top, q.right, q.bottom))
    }
}
/// How large a window is, in pixels.
pub fn size(h: isize) -> Option<(i32, i32)> {
    desk().get(h)?.at.first().map(|(_, r)| (r.right - r.left, r.bottom - r.top))
}
/// Whether `h` is GNOME's own: the overview, a menu, the search.
pub fn shell_overlay(h: isize) -> bool {
    h == SHELL
}

/// The system itself says a full-screen game is running: one has asked GameMode for more speed, and what is in front
/// covers the screen.
pub fn game_running() -> bool {
    let d = desk();
    let Some(w) = d.get(d.active).filter(|w| d.fullscreen(w.id).is_some()) else { return false };
    let ask = || {
        let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)?;
        let (name, path) = ("com.feralinteractive.GameMode", "/com/feralinteractive/GameMode");
        // It is not to be started only to say that there is nothing.
        bus.call_sync(Some(name), path, name, "QueryStatus", Some(&(w.pid as i32,).to_variant()), None, gio::DBusCallFlags::NO_AUTO_START, 200, gio::Cancellable::NONE)
    };
    // 1: it is on, for somebody; 2: for this one.
    ask().is_ok_and(|v| v.get::<(i32,)>().is_some_and(|(n,)| n > 0))
}
/// The desktop knows which programs are games: their menu entry says so, or Steam has started them. This includes those
/// that fill the screen with an ordinary window. `exe` is a full path in small letters.
pub fn listed_game(exe: &str) -> bool {
    if exe.is_empty() {
        return false;
    }
    let d = desk();
    let started = |w: &&Seen| process_path(w.pid).is_some_and(|p| p.to_lowercase() == exe);
    // One interpreter runs a game and an editor at the same time. The question is mostly about the window in front.
    d.get(d.active).filter(started).map_or_else(|| d.wins.iter().filter(started).any(|w| w.game), |w| w.game)
}

/// Hide the bubble GNOME shows the volume in. It has one for all screens, so there is no question which. GNOME shows it
/// again by itself the next time, whether we are there or not.
pub fn hide_bubble(_: isize) {
    bridge::tell("bar.hide_bubble", Value::Null);
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    /// Something appeared, disappeared, moved between desktops, was dropped somewhere or minimised.
    List,
    /// Another window took the foreground.
    Foreground,
    /// The window in front moved or changed size, or the one that is dragged; only with `FOLLOW` or `DRAGS`.
    Moved,
    /// GNOME shows the volume, or something like it.
    Bubble(isize),
}
/// What the shell hook of Windows reports, by its numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hook {
    pub code: u32,
    pub window: isize,
}
pub const CREATED: u32 = 1;
pub const DESTROYED: u32 = 2;
/// Another window came to the front; with window 0, one has covered a screen or stopped doing so.
pub const ACTIVATED: u32 = 4;
/// Its title or its app has changed.
pub const REDRAW: u32 = 6;
/// It asks for attention.
pub const FLASH: u32 = 0x8006;

/// Report `Change::Moved` as well.
pub static FOLLOW: AtomicBool = AtomicBool::new(false);
/// The same, but only while somebody drags a window.
pub static DRAGS: AtomicBool = AtomicBool::new(false);
/// Whether the extension was told to follow.
static FOLLOWED: AtomicBool = AtomicBool::new(false);
static WATCHER: Mutex<Option<Post<Change>>> = Mutex::new(None);
static HOOKED: Mutex<Option<Post<Hook>>> = Mutex::new(None);

/// Watch for what the shell hook does not report.
pub fn watch(post: Post<Change>) {
    *WATCHER.lock().unwrap() = Some(post);
    listen();
}
/// Be told what the shell hook would report. `post` runs on the thread of the line and must not wait.
pub fn hook(post: Post<Hook>) {
    *HOOKED.lock().unwrap() = Some(post);
    listen();
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum News {
    Hook(Hook),
    Changed(Change),
}
fn tell(n: News) {
    // Not while the lock is held: whoever is told may want to be told something else from now on.
    match n {
        News::Hook(h) => {
            let to = HOOKED.lock().unwrap().clone();
            to.iter().for_each(|p| p(h));
        }
        News::Changed(c) => {
            let to = WATCHER.lock().unwrap().clone();
            to.iter().for_each(|p| p(c));
        }
    }
}
/// What has happened between two lists.
fn news(old: &Desk, new: &Desk, follow: bool, drags: bool) -> Vec<News> {
    let hook = |code, window| News::Hook(Hook { code, window });
    let (mut out, mut list, mut moved) = (vec![], false, false);
    let (was, is): (Vec<&Seen>, Vec<&Seen>) = (old.tasks().collect(), new.tasks().collect());
    for w in &is {
        match was.iter().find(|o| o.id == w.id) {
            Some(o) => {
                if (&o.title, &o.app) != (&w.title, &w.app) {
                    out.push(hook(REDRAW, w.id));
                }
                list |= (o.minimized, o.screen) != (w.minimized, w.screen);
                if o.at != w.at {
                    if follow && w.id == new.active || drags && w.id == new.drag {
                        moved = true
                    } else {
                        list = true
                    }
                }
            }
            None if old.get(w.id).is_none() => out.push(hook(CREATED, w.id)),
            // It has come from another workspace, or has a name now.
            None => list = true,
        }
    }
    for o in was.iter().filter(|o| !is.iter().any(|w| w.id == o.id)) {
        if new.get(o.id).is_none() {
            out.push(hook(DESTROYED, o.id))
        } else {
            list = true
        }
    }
    // Whoever followed it has to look once more where it is now.
    list |= drags && old.drag != 0 && new.drag != old.drag;
    if new.active != old.active {
        out.push(hook(ACTIVATED, new.active));
        out.push(News::Changed(Change::Foreground));
    }
    // Only now, because the window in front asks for nothing. For a dialog its main window asks.
    let asks = |d: &Desk, h: isize| d.get(h).is_some_and(|w| w.attention);
    out.extend(new.wins.iter().filter(|w| w.attention && !asks(old, w.id)).map(|w| hook(FLASH, w.main)));
    let full = |d: &Desk| d.wins.iter().filter_map(|w| Some((w.id, d.fullscreen(w.id)?))).collect::<Vec<_>>();
    if full(old) != full(new) {
        out.push(hook(ACTIVATED, 0));
    }
    out.extend(list.then_some(News::Changed(Change::List)));
    out.extend(moved.then_some(News::Changed(Change::Moved)));
    out
}

/// A readable name for a program without one: that of the only menu entry for it, else the file name.
pub fn describe(exe: &str) -> String {
    let program = |a: &gio::AppInfo| a.executable().and_then(glib::find_program_in_path)?.canonicalize().ok();
    let all = gio::AppInfo::all();
    let ours = |a: &&gio::AppInfo| a.commandline().is_some_and(|c| alone(&c.to_string_lossy())) && program(a).is_some_and(|p| p == Path::new(exe));
    let mut names = all.iter().filter(ours).map(|a| a.name().to_string());
    names.next().filter(|_| names.next().is_none()).unwrap_or_else(|| file_stem(exe))
}
/// Does the line of a menu entry start a program for its own sake? An interpreter is given something to run.
fn alone(line: &str) -> bool {
    line.split_whitespace().skip(1).all(|w| w.starts_with(['%', '-']))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: RECT = RECT { left: 0, top: 0, right: 2560, bottom: 1600 };
    fn window(id: isize) -> Seen {
        let at = vec![(1, RECT { left: 100, top: 100, right: 900, bottom: 700 })];
        Seen {
            id,
            title: "x".into(),
            app: "x.desktop".into(),
            pid: 7,
            main: id,
            screen: 1,
            at,
            task: true,
            here: true,
            resizable: true,
            moves: true,
            can_maximize: true,
            can_minimize: true,
            alive: true,
            ..Default::default()
        }
    }
    fn with(wins: Vec<Seen>) -> Desk {
        let second = RECT { left: 2560, top: 0, right: 6400, bottom: 2160 };
        let screens = vec![Screen { id: 1, scale: 1.0, all: SCREEN, work: RECT { top: 40, ..SCREEN } }, Screen { id: 2, scale: 2.0, all: second, work: RECT { top: 80, ..second } }];
        Desk { shell: vec![5], screens, wins, ..Default::default() }
    }
    fn hook(code: u32, window: isize) -> News {
        News::Hook(Hook { code, window })
    }

    #[test]
    fn tells_who_asks_which_windows_there_are() {
        use std::{io::Read, os::unix::net::UnixStream, time::Instant};
        let at = std::env::temp_dir().join(format!("smooth-windows-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&at);
        let known = Arc::new(Mutex::new(Arc::new(Desk::default())));
        let now = known.clone();
        tell_windows(&at, move || now.lock().unwrap().clone()).unwrap();
        let ask = || {
            let mut text = String::new();
            UnixStream::connect(&at).unwrap().read_to_string(&mut text).unwrap();
            text
        };
        assert_eq!(ask(), "[]");
        let named = |id, pid, title: &str| Seen { pid, title: title.into(), ..window(id) };
        let hidden = Seen { task: false, ..named(3, 9, "a menu") };
        *known.lock().unwrap() = Arc::new(with(vec![named(1, 7, "Żółw \"a\"\n"), hidden, named(2, 8, "b")]));
        assert_eq!(serde_json::from_str::<Value>(&ask()).unwrap(), json!([[7, "Żółw \"a\"\n"], [8, "b"]]));
        // More than fits on the line, and nobody who reads it.
        *known.lock().unwrap() = Arc::new(with(vec![named(1, 7, &"x".repeat(4_000_000))]));
        let (slow, since) = (UnixStream::connect(&at).unwrap(), Instant::now());
        std::thread::sleep(Duration::from_millis(50));
        *known.lock().unwrap() = Default::default();
        assert_eq!(ask(), "[]");
        assert!(since.elapsed() < Duration::from_secs(5));
        drop(slow);
        std::fs::remove_file(&at).unwrap();
    }
    #[test]
    fn a_window_has_the_shape_of_its_own_screen() {
        let at = |id, w, h| (id, RECT { left: 10, top: 10, right: 10 + w, bottom: 10 + h });
        let of = |at: Vec<(isize, RECT)>| Seen { screen: 2, at, ..Default::default() }.aspect();
        assert_eq!((of(vec![at(1, 100, 100), at(2, 300, 200)]), of(vec![at(1, 400, 100)])), (Some(1.5), Some(4.0)));
        assert_eq!((of(vec![]), of(vec![at(2, 0, 50)])), (None, None));
    }
    #[test]
    fn reads_what_the_extension_says() {
        let d = read(&json!({
            "active": 3000000001u32, "shell": [5, 6], "menus": [9],
            "screens": [{ "id": 4, "scale": 1.5, "box": [0, 0, 300, 200], "work": [0, 30, 300, 170] }],
            "all": [{ "id": 3000000001u32, "title": "A", "app": "a.desktop", "pid": 9, "main": 2, "screen": 4, "at": [[4, 10, 20, 30, 40]], "task": true, "here": true, "min": true, "up": true, "x": 4194307 }],
        }));
        assert_eq!((d.active, &d.shell[..], &d.menus[..]), (3000000001, &[5, 6][..], &[9][..]));
        assert_eq!(d.screens[0], Screen { id: 4, scale: 1.5, all: RECT { left: 0, top: 0, right: 300, bottom: 200 }, work: RECT { left: 0, top: 30, right: 300, bottom: 200 } });
        let w = &d.wins[0];
        assert_eq!((w.main, w.minimized, w.maximized, w.can_maximize, w.can_minimize, w.x), (2, true, false, true, false, 4194307));
        assert_eq!(w.at, [(4, RECT { left: 10, top: 20, right: 40, bottom: 60 })]);
        assert_eq!(read(&Value::Null), Desk::default());
    }
    #[test]
    fn only_what_belongs_on_a_taskbar_is_listed() {
        let d = with(vec![
            window(1),
            Seen { task: false, ..window(2) },
            Seen { here: false, ..window(3) },
            Seen { title: String::new(), ..window(4) },
            Seen { pid: std::process::id(), ..window(5) },
            Seen { minimized: true, ..window(6) },
        ]);
        assert_eq!(d.tasks().map(|w| w.id).collect::<Vec<_>>(), [1, 6]);
    }
    #[test]
    fn a_window_shows_the_icon_it_was_given() {
        let red = 0x80ff0000u32;
        let mut v = vec![1, 1, 0xff00ff00, 2, 1, red, 0];
        let p = picture(&v).unwrap();
        assert_eq!((p.w, p.h, &p.bgra[..]), (2, 1, &[0, 0, 128, 128, 0, 0, 0, 0][..]), "the larger one, premultiplied");
        v.extend([300, 300]);
        v.extend(vec![red; 90_000]);
        assert_eq!(picture(&v).unwrap().w, 2, "not one that is far too large");
        assert_eq!(picture(&[5, 5, 1, 2]).map(|p| p.w), None, "broken off");
        assert!(picture(&[]).is_none() && picture(&[0, 0]).is_none() && picture(&[u32::MAX, u32::MAX, 1]).is_none());
    }
    #[test]
    fn maximised_windows_are_not_full_screen() {
        let all = vec![(1, SCREEN)];
        let plain = Seen { at: all.clone(), ..window(1) };
        assert!(covers(&Seen { full: true, ..plain.clone() }, SCREEN));
        assert!(covers(&Seen { full: true, maximized: true, ..plain.clone() }, SCREEN), "a video in a browser that was maximised");
        assert!(covers(&Seen { resizable: false, ..plain.clone() }, SCREEN), "a game without a frame");
        assert!(!covers(&Seen { maximized: true, ..plain.clone() }, SCREEN), "while the bar takes no room");
        assert!(!covers(&Seen { maximized: true, resizable: false, ..plain.clone() }, SCREEN));
        assert!(!covers(&plain, SCREEN));
        assert!(!covers(&Seen { full: true, ..window(1) }, SCREEN), "not there yet");

        let full = Seen { full: true, at: all, ..window(1) };
        let on = |w: Seen| with(vec![w]).fullscreen(1);
        assert_eq!(on(full.clone()), Some(1));
        assert_eq!(on(Seen { minimized: true, ..full.clone() }), None);
        assert_eq!(on(Seen { here: false, ..full.clone() }), None);
        assert_eq!(on(Seen { desktop: true, ..full.clone() }), None);
        assert_eq!(on(Seen { pid: std::process::id(), ..full }), None);
    }
    #[test]
    fn a_dropped_window_keeps_its_size_to_the_eye() {
        let d = with(vec![window(1), Seen { maximized: true, ..window(2) }, Seen { maximized: true, minimized: true, ..window(3) }, Seen { full: true, ..window(4) }]);
        assert_eq!(d.landing(1, 1000, 800), Some(Landing { monitor: 1, seen: rect(600.0, 500.0, 800.0, 600.0), whole: false }));
        assert_eq!(d.landing(1, 0, 0).unwrap().seen, rect(0.0, 40.0, 800.0, 600.0), "never over the edges");
        assert_eq!(d.landing(1, 4480, 1200), Some(Landing { monitor: 2, seen: rect(3680.0, 600.0, 1600.0, 1200.0), whole: false }));
        assert_eq!(d.landing(2, 1000, 800), None, "it goes nowhere");
        assert_eq!(d.landing(2, 4480, 1200), Some(Landing { monitor: 2, seen: rect(2560.0, 80.0, 3840.0, 2080.0), whole: true }));
        assert_eq!(d.landing(3, 1000, 800), Some(Landing { monitor: 1, seen: rect(0.0, 40.0, 2560.0, 1560.0), whole: true }), "it comes back");
        assert_eq!(d.landing(4, 9999, 0).unwrap().seen, rect(2560.0, 0.0, 3840.0, 2160.0));
        assert_eq!(d.landing(9, 0, 0), None);
    }
    #[test]
    fn up_and_down_are_for_windows_with_the_buttons() {
        let w = window(1);
        assert_eq!((step(&w, true), step(&w, false)), (Some("wins.maximize"), Some("wins.minimize")));
        assert_eq!(step(&Seen { maximized: true, ..w.clone() }, false), Some("wins.restore"));
        assert_eq!(step(&Seen { can_maximize: false, ..w.clone() }, true), None);
        assert_eq!(step(&Seen { can_minimize: false, ..w }, false), None);
    }
    #[test]
    fn tells_what_has_changed() {
        let old = with(vec![window(1), window(2)]);
        assert_eq!(news(&old, &old, true, true), []);
        let to = |f: &dyn Fn(&mut Desk)| {
            let mut d = old.clone();
            f(&mut d);
            news(&old, &d, false, false)
        };
        let (list, front) = (News::Changed(Change::List), News::Changed(Change::Foreground));
        assert_eq!(to(&|d| d.wins.push(window(3))), [hook(CREATED, 3)]);
        assert_eq!(to(&|d| drop(d.wins.remove(0))), [hook(DESTROYED, 1)]);
        assert_eq!(to(&|d| d.wins[0].title = "y".into()), [hook(REDRAW, 1)]);
        assert_eq!(to(&|d| d.wins[0].minimized = true), [list]);
        assert_eq!(to(&|d| d.wins[0].here = false), [list], "on another workspace");
        assert_eq!(to(&|d| d.active = 2), [hook(ACTIVATED, 2), front]);
        assert_eq!(to(&|d| d.wins[1].attention = true), [hook(FLASH, 2)]);
        assert_eq!(to(&|d| d.menus.push(7)), []);
        // A dialog is not on the taskbar; the window it belongs to is.
        assert_eq!(to(&|d| d.wins.push(Seen { task: false, main: 1, attention: true, ..window(3) })), [hook(FLASH, 1)]);
        let full = to(&|d| (d.wins[0].full, d.wins[0].at) = (true, vec![(1, SCREEN)]));
        assert_eq!(full, [hook(ACTIVATED, 0), list]);
    }
    #[test]
    fn follows_the_window_in_front_only_if_asked_to() {
        let old = Desk { active: 1, ..with(vec![window(1), window(2)]) };
        let step = |n: usize, follow| {
            let mut d = old.clone();
            d.wins[n].at[0].1.left += 5;
            news(&old, &d, follow, false)
        };
        assert_eq!(step(0, true), [News::Changed(Change::Moved)]);
        assert_eq!(step(0, false), [News::Changed(Change::List)]);
        assert_eq!(step(1, true), [News::Changed(Change::List)]);
    }
    #[test]
    fn follows_the_window_that_is_dragged_and_looks_once_more_at_the_end() {
        let old = Desk { active: 1, drag: 2, ..with(vec![window(1), window(2)]) };
        let mut new = old.clone();
        new.wins[1].at[0].1.left += 5;
        let list = [News::Changed(Change::List)];
        assert_eq!(news(&old, &new, false, true), [News::Changed(Change::Moved)]);
        assert_eq!(news(&old, &new, false, false), list);
        assert_eq!(news(&old, &Desk { drag: 0, ..old.clone() }, false, true), list);
        assert_eq!(news(&old, &Desk { drag: 0, ..old.clone() }, false, false), []);
    }
    #[test]
    fn arrows_put_windows_into_halves_and_back() {
        let w = RECT { left: 0, top: 0, right: 1920, bottom: 1040 };
        let (left, right) = (Place { right: false, part: None }, Place { right: true, part: None });
        assert_eq!(arrow(None, -1, false), Move::To(left));
        assert_eq!(arrow(Some(left), 1, false), Move::Back);
        assert_eq!(arrow(Some(left), -1, false), Move::To(left));
        assert_eq!(arrow(Some(right), 0, true), Move::To(Place { right: true, part: Some(false) }));
        assert_eq!(arrow(Some(Place { right: true, part: Some(false) }), 0, false), Move::To(right));
        assert_eq!(arrow(Some(Place { right: true, part: Some(false) }), 0, true), Move::Size(true));
        assert_eq!(arrow(None, 0, false), Move::Size(false));
        for p in [left, right, Place { right: true, part: Some(true) }] {
            assert_eq!(place_of(w, place_rect(w, p)), Some(p));
        }
        assert_eq!((place_of(w, w), place_of(w, RECT { left: 100, ..w })), (None, None));
    }
    #[test]
    fn a_half_remembers_where_the_window_was() {
        let mut before = vec![];
        let mut d = with(vec![window(1), Seen { maximized: true, ..window(2) }, Seen { resizable: false, ..window(3) }]);
        let half = json!({ "w": 1, "screen": 1, "box": [0, 40, 1280, 1560] });
        assert_eq!(d.snap(1, -1, false, &mut before), Some(("wins.move", half)));
        d.wins[0].at[0].1 = RECT { left: 0, top: 40, right: 1280, bottom: 1600 };
        assert_eq!(d.snap(1, 1, false, &mut before), Some(("wins.move", json!({ "w": 1, "screen": 1, "box": [100, 100, 800, 600] }))));
        let other = json!({ "w": 1, "screen": 1, "box": [1280, 40, 1280, 1560] });
        assert_eq!((d.snap(1, 1, false, &mut before), before.len()), (Some(("wins.move", other)), 0), "nobody knows where it was");
        assert!(d.snap(2, 1, false, &mut before).is_some());
        (d.wins[1].maximized, d.wins[1].at[0].1) = (false, RECT { left: 1280, top: 40, right: 2560, bottom: 1600 });
        assert_eq!(d.snap(2, -1, false, &mut before), Some(("wins.maximize", json!(2))));
        assert_eq!((d.snap(3, 1, false, &mut before), d.snap(9, 1, false, &mut before)), (None, None));
        assert_eq!(d.snap(1, 0, true, &mut before).unwrap().1["box"], json!([0, 40, 1280, 780]));
    }
    #[test]
    fn says_how_far_a_window_reaches() {
        let w = window(1);
        assert_eq!(w.reach(1, (0, 650, 2560, 1600)), Some((100, 100, 900, 700)));
        assert_eq!((w.reach(1, (0, 700, 2560, 1600)), w.reach(2, (0, 0, 9999, 9999))), (None, None));
    }
    #[test]
    fn knows_the_tools_for_screenshots() {
        for name in ["org.flameshot.Flameshot.desktop", "/usr/bin/flameshot", "be.alexandervanhee.gradia.desktop", "ksnip_ksnip.desktop", "org.kde.spectacle.desktop"] {
            assert!(takes_screenshots(name), "{name}");
        }
        for name in ["", "org.gnome.Nautilus.desktop", "/home/me/flameshot/editor", ".desktop"] {
            assert!(!takes_screenshots(name), "{name}");
        }
    }
    #[test]
    fn a_program_the_desktop_does_not_know_as_a_game_is_not_listed() {
        assert!(!listed_game(""));
        assert!(!listed_game("/usr/bin/nautilus"));
        assert!(!game_running());
    }
    #[test]
    fn the_overview_is_no_window() {
        assert!(shell_overlay(SHELL));
        assert!(!shell_overlay(0) && !shell_overlay(3000000001));
    }
    #[test]
    fn knows_who_runs_as_administrator() {
        assert_eq!(effective_user("Name:\tx\nUid:\t1000\t0\t0\t0\nGid:\t1000\t1000\t1000\t1000"), Some(0));
        assert_eq!(effective_user("Name:\tx"), None);
        assert!(elevated(1));
        assert_eq!(elevated(std::process::id()), unsafe { libc::geteuid() } == 0);
        assert!(elevated(u32::MAX), "nobody can tell");
    }
    #[test]
    fn ends_one_program_and_never_a_group() {
        assert!(!end(0) && !end(u32::MAX) && !end_task(0));
        let mut c = std::process::Command::new("sleep").arg("60").spawn().unwrap();
        assert!(end(c.id()));
        assert!(!c.wait().unwrap().success());
    }
    #[test]
    fn a_program_is_called_as_its_menu_entry_or_its_file() {
        assert_eq!(describe("/opt/some tool/tool.bin"), "tool");
        assert!(alone("gnome-calculator") && alone("gnome-text-editor --new-window %U"));
        assert!(!alone("gjs /opt/quest.js") && !alone("env A=1 tool %f"));
    }
}
