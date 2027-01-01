//! The window: one or two sides with tabs, and what they have in common.
mod acts;
mod address;
mod args;
mod half;
pub(crate) mod keymap;
pub(crate) mod keys;
mod lay;
mod menus;
pub(crate) mod names;
mod panes;
mod seat;
mod service;
mod session;
mod strip;
mod tools;
mod trail;

use lay::{put, Lay};
pub(crate) use menus::{long_menu, place_menu};

use crate::look::QuickLook;
use crate::{Cmd, How};
use args::{Args, Target};
use half::{Half, Tab};
use smooth_fs::search::Query;
use smooth_fs::{prefs, Location};
use smooth_kit::dialog::Toasts;
use smooth_kit::gtk::{self, gdk, prelude::*};
use smooth_kit::{gio, glib, task};
use std::cell::{Cell, OnceCell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use trail::{Goal, Trail};

pub struct Win {
    pub kit: smooth_kit::Window,
    pub halves: RefCell<Vec<Rc<Half>>>,
    front: Cell<usize>,
    /// How much of the width the left side has.
    share: Cell<f32>,
    sides: Lay,
    grip: gtk::Box,
    toasts: Toasts,
    look: OnceCell<QuickLook>,
    /// Closed tabs, with the place each had.
    closed: RefCell<Vec<(usize, Rc<Tab>)>>,
    me: Weak<Win>,
}
thread_local!(static ALL: RefCell<Vec<Rc<Win>>> = const { RefCell::new(vec![]) });

const GAP: i32 = 7;
/// Neither side gets narrower than that while there is room for both.
const LEAST: i32 = 260;
/// How many closed tabs a window remembers.
const KEEP: usize = 10;

/// Called each time the program is started, with the arguments of that start.
pub fn open(app: &gtk::Application, args: Vec<String>, cwd: PathBuf) {
    thread_local!(static ONCE: Cell<bool> = const { Cell::new(false) });
    if !ONCE.replace(true) {
        smooth_letters();
        crate::jobs::start(app);
        drop(task::background(crate::packed::tidy));
        service::follow(app);
        prefs::on_change(|s| all().iter().for_each(|w| w.follow(s)));
        smooth_fs::clip::on_change(|| all().iter().for_each(|w| w.each(|h| h.update())));
    }
    let args = Args::parse(&args);
    if args.service {
        return service::start(app);
    }
    open_args(app, args, cwd);
}
fn all() -> Vec<Rc<Win>> {
    ALL.with_borrow(Clone::clone)
}
/// The window used last, or a new one.
pub(crate) fn some_window(app: &gtk::Application) -> Rc<Win> {
    let all = all();
    all.iter().find(|w| w.kit.win.is_active()).or(all.last()).cloned().unwrap_or_else(|| {
        let w = Win::new(app);
        w.add(vec![Target::new(start())]);
        w.kit.win.present();
        w
    })
}
/// Where a window opens that nobody gave a folder.
/// Hinting moves the edges of letters to whole pixels, past the room that GTK has measured for them: the tops of small ones and
/// the last dot of a sign were cut off.
fn smooth_letters() {
    if let Some(s) = gtk::Settings::default() {
        s.set_gtk_font_rendering(gtk::FontRendering::Manual);
        s.set_gtk_xft_antialias(1);
        s.set_gtk_xft_hinting(0);
        s.set_gtk_xft_hintstyle(Some("hintnone"));
        s.set_gtk_hint_font_metrics(false);
    }
}
/// Whether Escape among the files closes the field above them: also an empty search, before it stops a job.
fn closes(mode: address::Mode, searched: bool) -> bool {
    mode == address::Mode::Filter || mode == address::Mode::Search && !searched
}
fn start() -> Location {
    let s: Start = smooth_kit::store::load(START);
    Location::parse(&s.folder, &glib::home_dir()).unwrap_or_else(|| Location::Folder(glib::home_dir()))
}
pub(crate) const START: &str = "files-start.toml";
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(crate) struct Start {
    /// An address. Empty is the home folder.
    pub folder: String,
}

fn open_args(app: &gtk::Application, args: Args, cwd: PathBuf) {
    let wanted = !args.open.is_empty() || !args.select.is_empty();
    // The window comes first, and what has to be asked of the disk after it.
    let s = prefs::settings();
    let old = if args.new_window || !wanted || !s.one_window { None } else { all().last().cloned() };
    let (w, fresh) = match old {
        Some(w) => (w, false),
        None => (Win::new(app), true),
    };
    if fresh && !wanted {
        if !s.restore_tabs || all().len() > 1 {
            w.add(vec![Target::new(start())]);
            return w.kit.win.present();
        }
        let weak = Rc::downgrade(&w);
        w.kit.win.present();
        task::spawn(async move {
            let found = task::background(|| session::targets(session::load())).await;
            if let Some((w, (share, sides))) = weak.upgrade().zip(found.ok()) {
                w.restore(share, sides);
            }
        });
        return;
    }
    w.kit.win.present();
    task::spawn(async move {
        let (found, missing) = task::background(move || args::targets(&args, &cwd)).await.unwrap_or_default();
        if fresh && found.is_empty() {
            w.add(vec![Target::new(missing.first().map_or_else(start, |p| Location::Folder(trail::nearest(p))))]);
        } else {
            w.add(found);
        }
        if let Some(p) = missing.first() {
            w.toast(&names::no_folder(&p.to_string_lossy()));
        }
    });
}

impl Win {
    fn new(app: &gtk::Application) -> Rc<Win> {
        let kit = smooth_kit::Window::new(app, "files", names::files(), "folder", 1080, 680);
        let win = Rc::new_cyclic(|me: &Weak<Win>| {
            let sides = Lay::new(|_, _| (0, 0));
            let grip = gtk::Box::builder().cursor(&gdk::Cursor::from_name("ew-resize", None).expect("a cursor")).visible(false).halign(gtk::Align::Fill).build();
            let line = half::line();
            line.set_margin_start(GAP / 2);
            line.set_margin_end(GAP / 2);
            line.set_hexpand(true);
            grip.append(&line);
            sides.add(&grip);
            let toasts = Toasts::new(&sides);
            kit.set_body(&toasts.over);
            kit.win.set_size_request(360, 260);
            Win { kit, halves: RefCell::default(), front: Cell::new(0), share: Cell::new(0.5), sides, grip, toasts, look: OnceCell::new(), closed: RefCell::default(), me: me.clone() }
        });
        win.sides.on_place({
            let me = win.me.clone();
            move |w, h| {
                if let Some(m) = me.upgrade() {
                    m.place(w, h)
                }
            }
        });
        let drag = gtk::GestureDrag::new();
        drag.connect_drag_update({
            let me = win.me.clone();
            move |g, dx, _| {
                let (Some(m), Some((x, _)), Some(w)) = (me.upgrade(), g.start_point(), g.widget()) else { return };
                g.set_state(gtk::EventSequenceState::Claimed);
                let Some(p) = w.compute_point(&m.sides, &smooth_kit::graphene::Point::new((x + dx) as f32, 0.0)) else { return };
                m.share.set((p.x() - GAP as f32 / 2.0) / (m.sides.width() - GAP).max(1) as f32);
                m.sides.queue_allocate();
            }
        });
        win.grip.add_controller(drag);
        win.add_half();
        keys::listen(&win);
        let mouse = gtk::GestureClick::builder().button(0).propagation_phase(gtk::PropagationPhase::Capture).build();
        mouse.connect_pressed({
            let me = win.me.clone();
            // The two buttons at the side of a mouse.
            move |g, _, _, _| {
                let cmd = match g.current_button() {
                    8 => Cmd::Back,
                    9 => Cmd::Forward,
                    _ => return,
                };
                let Some((m, (h, t))) = me.upgrade().and_then(|m| {
                    let at = m.here()?;
                    Some((m, at))
                }) else {
                    return;
                };
                g.set_state(gtk::EventSequenceState::Claimed);
                acts::run(&m, &h, &t, cmd);
            }
        });
        win.kit.win.add_controller(mouse);
        win.kit.win.connect_close_request({
            let me = win.me.clone();
            move |_| {
                if let Some(m) = me.upgrade() {
                    session::save(&m);
                    ALL.with_borrow_mut(|a| a.retain(|w| !Rc::ptr_eq(w, &m)));
                }
                glib::Propagation::Proceed
            }
        });
        win.kit.win.connect_is_active_notify({
            let me = win.me.clone();
            // The last one in the list is the one used last.
            move |w| {
                if let Some(m) = me.upgrade().filter(|_| w.is_active()) {
                    ALL.with_borrow_mut(|a| {
                        if let Some(i) = a.iter().position(|w| Rc::ptr_eq(w, &m)) {
                            a[i..].rotate_left(1)
                        }
                    });
                    m.each(|h| h.update());
                }
            }
        });
        ALL.with_borrow_mut(|a| a.push(win.clone()));
        win
    }
    fn add_half(self: &Rc<Self>) -> Rc<Half> {
        let h = Half::new(&self.me);
        self.sides.add(&h.root);
        let drop = gtk::DropTarget::new(strip::Tag::static_type(), gdk::DragAction::MOVE);
        let side = {
            let (me, h) = (self.me.clone(), Rc::downgrade(&h));
            // With one side, a tab opens the other one where it is dropped.
            move |x: f64| {
                let (m, h) = me.upgrade().zip(h.upgrade())?;
                let one = m.halves.borrow().len() == 1;
                Some((m, one.then(|| x >= f64::from(h.middle.root.width()) / 2.0), h))
            }
        };
        let side = Rc::new(side);
        drop.connect_motion({
            let side = side.clone();
            move |_, x, _| {
                if let Some((_, right, h)) = side(x) {
                    h.middle.shade(Some(right))
                }
                gdk::DragAction::MOVE
            }
        });
        drop.connect_leave({
            let h = Rc::downgrade(&h);
            move |_| {
                if let Some(h) = h.upgrade() {
                    h.middle.shade(None)
                }
            }
        });
        drop.connect_drop(move |_, v, x, _| {
            let (Some((m, right, h)), Ok(strip::Tag(id))) = (side(x), v.get::<strip::Tag>()) else { return false };
            h.middle.shade(None);
            glib::idle_add_local_once(move || m.dropped(&h, id, right));
            true
        });
        h.middle.root.add_controller(drop);
        self.halves.borrow_mut().push(h.clone());
        self.arrange();
        h
    }
    fn arrange(&self) {
        let halves = self.halves.borrow().clone();
        self.grip.set_visible(halves.len() > 1);
        for (i, h) in halves.iter().enumerate() {
            h.middle.narrow.set(if halves.len() > 1 && i == 0 { panes::NARROW_LEFT } else { panes::NARROW });
            h.names();
        }
        self.sides.queue_allocate();
    }
    fn place(&self, w: i32, h: i32) {
        let halves = self.halves.borrow();
        match &halves[..] {
            [one] => put(&one.root, 0, 0, w, h),
            [left, right, ..] => {
                let x = part(w, GAP, LEAST, self.share.get());
                put(&left.root, 0, 0, x, h);
                put(&self.grip, x, 0, GAP, h);
                put(&right.root, x + GAP, 0, w - x - GAP, h);
            }
            [] => {}
        }
    }
    pub fn each(&self, f: impl Fn(&Rc<Half>)) {
        let all = self.halves.borrow().clone();
        all.iter().for_each(f);
    }
    /// The side and the tab that have the keyboard.
    pub fn here(&self) -> Option<(Rc<Half>, Rc<Tab>)> {
        let h = self.half()?;
        let t = h.tab()?;
        Some((h, t))
    }
    pub fn half(&self) -> Option<Rc<Half>> {
        let all = self.halves.borrow();
        all.get(self.front.get()).or(all.first()).cloned()
    }
    pub fn to_front(&self, h: &Rc<Half>) {
        let Some(i) = self.halves.borrow().iter().position(|x| Rc::ptr_eq(x, h)) else { return };
        if self.front.replace(i) != i {
            self.changed(h);
        }
    }
    pub fn toast(&self, text: &str) {
        self.toasts.toast(text);
    }
    fn follow(&self, s: &prefs::Settings) {
        self.each(|h| {
            h.middle.follow(s);
            h.update();
            self.details(h);
        });
    }

    /// Opens all of these, in the tab that is there if it has nothing to show yet.
    fn add(self: &Rc<Self>, all: Vec<Target>) {
        let Some(h) = self.half() else { return };
        for (i, t) in all.into_iter().enumerate() {
            let n = h.tabs.borrow().len();
            h.insert(n, Tab::new(t.at, Trail::default(), t.select), i == 0);
        }
        h.focus();
    }
    fn restore(self: &Rc<Self>, share: f32, sides: Vec<(usize, Vec<Target>)>) {
        if share > 0.0 {
            self.share.set(share);
        }
        for (i, (active, tabs)) in sides.into_iter().take(2).enumerate() {
            let h = if i == 0 { self.half().expect("there is always one") } else { self.add_half() };
            for (k, t) in tabs.into_iter().enumerate() {
                h.insert(usize::MAX, Tab::new(t.at, Trail::default(), t.select), k == active);
            }
            h.pick(active);
        }
        if self.here().is_none() {
            self.add(vec![Target::new(start())]);
        }
        self.arrange();
        self.here().iter().for_each(|(h, _)| h.focus());
    }

    /// Another place, there or elsewhere. `select` is chosen once it is read.
    pub fn go(self: &Rc<Self>, h: &Rc<Half>, tab: &Rc<Tab>, to: Location, how: How, select: Vec<PathBuf>) {
        match how {
            How::Here => {
                // What is not read yet has nothing that could be chosen.
                let chosen = tab.files().map(|v| v.selection().into_iter().map(|e| e.path).collect()).unwrap_or_default();
                if tab.place() == to && !select.is_empty() {
                    if let Some(v) = tab.files() {
                        v.select(select);
                        return;
                    }
                }
                if let Location::Uri(uri) = to {
                    return self.address_of(h, tab, uri);
                }
                tab.trail.borrow_mut().leave(chosen, tab.files().map_or(0.0, |v| v.scroll()));
                // One up: the folder one came from is chosen.
                let from = tab.place();
                let select = match (&from, &to) {
                    (Location::Folder(a), Location::Folder(b)) if select.is_empty() && a.starts_with(b) && a != b => {
                        a.ancestors().find(|p| p.parent() == Some(b)).map(|p| vec![p.to_path_buf()]).unwrap_or_default()
                    }
                    (Location::Archive { file, .. }, Location::Folder(b)) if select.is_empty() && file.parent() == Some(b) => vec![file.clone()],
                    _ => select,
                };
                // First the trail: the buttons are drawn with what it says.
                tab.trail.borrow_mut().visit(to.clone());
                h.show(tab, &to, select);
                h.focus();
            }
            How::Tab { front } => h.insert(h.active.get() + 1, Tab::new(to, Trail::default(), select), front),
            How::Window => {
                let Some(app) = self.kit.win.application() else { return };
                let w = Win::new(&app);
                w.add(vec![Target { at: to, select }]);
                w.kit.win.present();
            }
            How::Side => {
                let other = self.other(h);
                match other.as_ref().and_then(|o| o.tab()) {
                    Some(t) => self.go(other.as_ref().expect("it has the tab"), &t, to, How::Here, select),
                    None => {
                        let o = self.add_half();
                        o.insert(0, Tab::new(to, Trail::default(), select), true);
                        self.arrange();
                    }
                }
            }
        }
    }
    /// A place in the network: mounted first, and then a folder like any other if the disk can show it.
    fn address_of(self: &Rc<Self>, h: &Rc<Half>, tab: &Rc<Tab>, uri: String) {
        let (w, h, tab) = (self.clone(), h.clone(), tab.clone());
        w.kit.win.set_cursor_from_name(Some("progress"));
        task::spawn(async move {
            let got = if uri.starts_with("network:") { Err(None) } else { smooth_fs::drives::mount_uri(&uri, Some(w.kit.win.upcast_ref())).await.map_err(Some) };
            let why = match got {
                Ok(p) => {
                    w.kit.win.set_cursor_from_name(None);
                    return w.go(&h, &tab, Location::Folder(p), How::Here, vec![]);
                }
                Err(why) => why,
            };
            // Some places have no path, and can be shown all the same.
            let there = match &why {
                Some(e) if e.is_empty() => false,
                _ => gio::File::for_uri(&uri).query_info_future("standard::type", gio::FileQueryInfoFlags::NONE, glib::Priority::DEFAULT).await.is_ok(),
            };
            w.kit.win.set_cursor_from_name(None);
            if there {
                let at = Location::Uri(uri);
                tab.trail.borrow_mut().visit(at.clone());
                h.show(&tab, &at, vec![]);
                h.focus();
            } else if let Some(e) = why.filter(|e| !e.is_empty()) {
                w.toast(&names::not_opened(&uri, &e));
            }
        });
    }
    pub fn step(self: &Rc<Self>, h: &Rc<Half>, tab: &Rc<Tab>, by: i32) {
        // Searches are not on the trail: from them it goes back to where they began.
        if let Some(under) = tab.under.take().filter(|_| by < 0) {
            h.show(tab, &under, vec![]);
            return h.focus();
        }
        let chosen = tab.files().map(|v| v.selection().into_iter().map(|e| e.path).collect()).unwrap_or_default();
        tab.trail.borrow_mut().leave(chosen, tab.files().map_or(0.0, |v| v.scroll()));
        let Some(to) = tab.trail.borrow_mut().step(by) else { return };
        h.show(tab, &to.at, to.chosen);
        if let Some(v) = tab.files() {
            v.scroll_back(to.scroll);
        }
        h.focus();
    }
    pub fn trail_menu(self: &Rc<Self>, h: &Rc<Half>, on: &gtk::Widget, back: bool) {
        let Some(tab) = h.tab() else { return };
        let all: Vec<_> = tab.trail.borrow().list(back).into_iter().map(|(by, at)| (at.sign(), at.title(), by)).collect();
        if all.is_empty() {
            return;
        }
        let (me, h) = (self.clone(), h.clone());
        long_menu(on, all, move |by| me.step(&h, &tab, by));
    }

    /// Something of the tab in front is another: the title, the address, the panes.
    pub fn changed(&self, h: &Rc<Half>) {
        let Some(t) = h.tab() else { return };
        let at = t.place();
        h.middle.side.mark(&at);
        self.details(h);
        if self.half().is_some_and(|f| Rc::ptr_eq(&f, h)) {
            self.kit.set_title(&if at.folder().is_some() { at.address() } else { at.title() });
        }
    }
    fn details(&self, h: &Rc<Half>) {
        let (Some(d), Some(t)) = (h.middle.details_now(), h.tab()) else { return };
        d.show(&t.files().map(|v| v.selection()).unwrap_or_default(), &t.place());
    }
    pub fn counted(&self, h: &Rc<Half>, tab: &Rc<Tab>) {
        if h.tab().is_some_and(|t| t.id == tab.id) {
            h.update();
            self.details(h);
            self.look_on(tab);
        }
    }
    /// The open look goes on to what is chosen now.
    fn look_on(&self, tab: &Tab) {
        let (Some(l), Some(v)) = (self.look.get().filter(|l| l.is_open()), tab.files()) else { return };
        if let [e] = &v.selection()[..] {
            let all = v.entries();
            if let Some(i) = all.iter().position(|o| o.path == e.path) {
                l.show(all, i);
            }
        }
    }
    pub fn look(self: &Rc<Self>) -> &QuickLook {
        self.look.get_or_init(|| {
            let seat = Rc::new(seat::Seat::default());
            seat.at(&self.me, &Weak::new());
            let l = QuickLook::new(seat);
            let me = self.me.clone();
            l.place(move |e| me.upgrade()?.here()?.1.files()?.spot(&e.path));
            let me = self.me.clone();
            l.on_move(move |e| {
                let Some((_, t)) = me.upgrade().and_then(|m| m.here()) else { return };
                if let Some(v) = t.files() {
                    v.select(vec![e.path.clone()])
                }
            });
            l
        })
    }
    /// Escape takes back one thing at a time.
    pub fn escape(self: &Rc<Self>, h: &Rc<Half>, tab: &Rc<Tab>) -> glib::Propagation {
        if let Some(l) = self.look.get().filter(|l| l.is_open()) {
            l.close();
            return glib::Propagation::Stop;
        }
        if self.kit.win.is_fullscreen() {
            self.kit.win.unfullscreen();
            return glib::Propagation::Stop;
        }
        let mode = h.address.mode();
        if closes(mode, tab.under.borrow().is_some()) {
            h.leave(mode);
            return glib::Propagation::Stop;
        }
        if tab.under.borrow().is_some() {
            self.step(h, tab, -1);
            return glib::Propagation::Stop;
        }
        // As in the original, but only when Escape has nothing else to do here.
        if crate::jobs::stop_shown(self.kit.win.upcast_ref()) {
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    }

    pub fn strip(self: &Rc<Self>, h: &Rc<Half>, a: strip::Act) {
        match a {
            strip::Act::Pick(id) => {
                if let Some(i) = h.index(id).filter(|i| *i != h.active.get()) {
                    h.pick(i);
                }
                h.focus();
            }
            strip::Act::Close(id) => self.close_tab(h, id),
            strip::Act::Add => self.new_tab(h),
            strip::Act::Menu(id, x, y) => menus::tab(self, h, id, x, y),
            strip::Act::Take(id, at) => self.take(h, id, at),
            strip::Act::Out(id) => self.tear_off(h, id),
        }
    }
    /// Another tab at the same place, as the original has it.
    pub fn new_tab(self: &Rc<Self>, h: &Rc<Half>) {
        let at = h.tab().map_or_else(start, |t| match t.place() {
            Location::Search(_) | Location::Uri(_) => t.under.borrow().clone().unwrap_or_else(start),
            at => at,
        });
        h.insert(usize::MAX, Tab::new(at, Trail::default(), vec![]), true);
        h.focus();
    }
    pub fn close_tab(self: &Rc<Self>, h: &Rc<Half>, id: u64) {
        if h.tabs.borrow().len() == 1 && self.halves.borrow().len() == 1 {
            return self.kit.win.close();
        }
        let Some((at, tab)) = h.remove(id) else { return };
        // The files of a closed tab are read again when it comes back.
        let keep = Tab::new(tab.under.take().unwrap_or_else(|| tab.place()), tab.trail.take(), vec![]);
        let mut closed = self.closed.borrow_mut();
        if closed.len() == KEEP {
            closed.remove(0);
        }
        closed.push((at, keep));
        drop(closed);
        self.tidy(h);
    }
    pub fn reopen(self: &Rc<Self>, h: &Rc<Half>) {
        let Some((at, tab)) = self.closed.borrow_mut().pop() else { return };
        h.insert(at, tab, true);
        h.focus();
    }
    /// A side without tabs goes, and a window without sides as well.
    fn tidy(self: &Rc<Self>, h: &Rc<Half>) {
        if !h.tabs.borrow().is_empty() {
            return;
        }
        if self.halves.borrow().len() == 1 {
            return self.kit.win.close();
        }
        self.halves.borrow_mut().retain(|x| !Rc::ptr_eq(x, h));
        h.root.unparent();
        self.front.set(0);
        self.arrange();
        if let Some((h, _)) = self.here() {
            self.changed(&h);
            h.focus();
        }
    }
    /// A tab of this or another window, put before the one at `at`.
    fn take(self: &Rc<Self>, h: &Rc<Half>, id: u64, at: usize) {
        let Some((w, from)) = find(id) else { return };
        let Some((was, tab)) = from.remove(id) else { return };
        let same = Rc::ptr_eq(&from, h);
        h.insert(if same && was < at { at - 1 } else { at }, tab, true);
        self.to_front(h);
        h.focus();
        if !same {
            w.tidy(&from);
            self.kit.win.present();
        }
    }
    /// A tab was let go on the files of this side. `right`: on which half of the only side.
    fn dropped(self: &Rc<Self>, h: &Rc<Half>, id: u64, right: Option<bool>) {
        let Some((w, from)) = find(id) else { return };
        let Some(right) = right.filter(|_| Rc::ptr_eq(&from, h)) else {
            let Some(right) = right else { return self.take(h, id, usize::MAX) };
            // From another window: this one gets its second side.
            let o = self.side(right);
            self.take(&o, id, 0);
            return w.tidy(&from);
        };
        let n = h.tabs.borrow().len();
        if n == 1 {
            // An only tab is shown twice.
            let Some(t) = h.tab() else { return };
            let o = self.side(right);
            o.insert(0, Tab::new(t.place(), Trail::default(), vec![]), true);
        } else {
            let o = self.side(right);
            self.take(&o, id, 0);
        }
        self.arrange();
    }
    /// The second side, to the right or the left of the one there is.
    fn side(self: &Rc<Self>, right: bool) -> Rc<Half> {
        let h = self.add_half();
        if !right {
            self.halves.borrow_mut().reverse();
            self.front.set(1 - self.front.get().min(1));
            self.arrange();
        }
        h
    }
    pub fn other(&self, h: &Rc<Half>) -> Option<Rc<Half>> {
        self.halves.borrow().iter().find(|x| !Rc::ptr_eq(x, h)).cloned()
    }
    /// A second side at the same place, or one again with the tabs of both.
    pub fn split(self: &Rc<Self>, h: &Rc<Half>) {
        match self.other(h) {
            None => {
                let at = h.tab().map_or_else(start, |t| t.place());
                self.go(h, &h.tab().expect("a side has tabs"), at, How::Side, vec![]);
            }
            Some(o) => {
                let ids: Vec<_> = o.tabs.borrow().iter().map(|t| t.id).collect();
                for id in ids {
                    if let Some((_, t)) = o.remove(id) {
                        h.insert(usize::MAX, t, false);
                    }
                }
                self.tidy(&o);
            }
        }
    }
    /// A window of its own for a tab.
    pub fn tear_off(self: &Rc<Self>, h: &Rc<Half>, id: u64) {
        if h.tabs.borrow().len() == 1 && self.halves.borrow().len() == 1 {
            return;
        }
        let (Some(app), Some((_, tab))) = (self.kit.win.application(), h.remove(id)) else { return };
        self.tidy(h);
        let w = Win::new(&app);
        if let Some(h) = w.half() {
            h.insert(0, tab, true);
            h.focus();
        }
        w.kit.win.present();
    }

    pub fn address(self: &Rc<Self>, h: &Rc<Half>, a: address::Act) {
        let Some(tab) = h.tab() else { return };
        match a {
            address::Act::Typed(text) => {
                let base = tab.place().folder().map_or_else(glib::home_dir, Into::into);
                let (me, h) = (self.clone(), h.clone());
                task::spawn(async move {
                    match half::goal(text, base).await {
                        Goal::Go(at) => me.go(&h, &tab, at, How::Here, vec![]),
                        Goal::File(p) => acts::open_paths(&me, &h, &tab, vec![p]),
                        Goal::Missing(p) => return me.toast(&names::no_folder(&p.to_string_lossy())),
                        Goal::Nothing => {}
                    }
                    h.address.parts();
                    h.focus();
                });
            }
            address::Act::Search { text, scope } => self.search(h, &tab, &text, scope),
            address::Act::Filter(text) => {
                if let Some(v) = tab.files() {
                    v.filter(&text)
                }
            }
            address::Act::Leave(address::Mode::Search) if tab.under.borrow().is_some() => self.step(h, &tab, -1),
            address::Act::Leave(m) => h.leave(m),
            address::Act::Down => h.focus(),
        }
    }
    fn search(self: &Rc<Self>, h: &Rc<Half>, tab: &Rc<Tab>, text: &str, scope: address::Scope) {
        let under = tab.under.borrow().clone().unwrap_or_else(|| tab.place());
        if text.trim().is_empty() {
            if tab.under.take().is_some() {
                let typing = h.address.has_keys();
                h.show(tab, &under, vec![]);
                if typing {
                    h.address.search();
                }
            }
            return;
        }
        let folder = match &under {
            Location::Folder(p) => scope.of(p),
            Location::Archive { file, .. } => file.parent().and_then(|p| scope.of(p)),
            _ => None,
        };
        let to = Location::Search(Box::new(Query::new(text, folder.as_deref())));
        if tab.place() != to {
            tab.under.replace(Some(under));
            h.show(tab, &to, vec![]);
        }
    }
    pub fn view_as(&self, tab: &Rc<Tab>, view: prefs::View, zoom: Option<u16>) {
        let Some(v) = tab.files() else { return };
        let mut look = v.look();
        look.view = view;
        look.zoom = zoom.unwrap_or(look.zoom);
        self.set_look(tab, look);
    }
    pub fn set_look(&self, tab: &Rc<Tab>, look: prefs::Look) {
        if let Some(v) = tab.files() {
            v.set_look(look);
            self.each(|h| h.update());
        }
    }
}
/// The window and the side a tab is in.
fn find(id: u64) -> Option<(Rc<Win>, Rc<Half>)> {
    all().into_iter().find_map(|w| {
        let h = w.halves.borrow().iter().find(|h| h.index(id).is_some()).cloned()?;
        Some((w, h))
    })
}
/// How wide the left one of two sides is.
fn part(w: i32, gap: i32, least: i32, share: f32) -> i32 {
    let room = (w - gap).max(0);
    let least = least.min(room / 2);
    ((room as f32 * share).round() as i32).clamp(least, room - least)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_closes_an_empty_search_before_it_stops_a_job() {
        use address::Mode::*;
        assert_eq!([closes(Search, false), closes(Filter, false), closes(Parts, false)], [true, true, false]);
        assert!(!closes(Search, true), "what was found goes back to its folder");
    }
    #[test]
    fn both_sides_keep_room() {
        assert_eq!(part(1007, 7, 260, 0.5), 500);
        assert_eq!(part(1007, 7, 260, 0.0), 260);
        assert_eq!(part(1007, 7, 260, 2.0), 740);
        assert_eq!(part(207, 7, 260, 0.9), 100, "no room for both: half each");
        assert_eq!(part(3, 7, 260, 0.5), 0);
    }
}
