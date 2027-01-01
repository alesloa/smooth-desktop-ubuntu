//! A card that is open: which file it shows, what is read for it, its keys, and where it stands.
use super::card::{Card, EDGE, HEAD};
use super::full::Full;
use super::inside::Inside;
use super::load::{self, Loaded};
use super::pages::Pages;
use super::picture::Picture;
use super::player::Player;
use super::pop::{Pop, SHADOW};
use super::text::Text;
use super::{font, Body, Inner, SHOWN};
use gtk::prelude::*;
use smooth_fs::prefs::{self, LookBy};
use smooth_fs::preview::Preview;
use smooth_fs::{info, Cancel, Entry};
use smooth_kit::{fmt, gdk, glib, gtk, task, theme};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

/// For so long a picture may still come before the card is shown without it: changed at once, it would twitch.
const GRACE: u64 = 60;
/// The same while a large one is still there from the file before.
const PATIENCE: u64 = 300;
/// Held for longer than this, the space bar only shows the card for as long as it is down.
const LONG: Duration = Duration::from_millis(350);
/// A key that is held is heard more often than this. When the card was opened from a menu, nobody lets go of a space bar.
const HELD: Duration = Duration::from_millis(1500);
const GAP: i32 = 6;

enum Read {
    Going(Cancel),
    Done(Rc<Loaded>),
}
pub struct Open {
    me: Weak<Open>,
    look: Weak<Inner>,
    win: gtk::Window,
    pop: Rc<Pop>,
    card: Card,
    full: RefCell<Option<Full>>,
    all: RefCell<Vec<Entry>>,
    at: Cell<usize>,
    /// Which way the arrows went last: what comes next there is read first.
    way: Cell<isize>,
    read: RefCell<HashMap<PathBuf, Read>>,
    body: RefCell<Option<Rc<dyn Body>>>,
    icon: RefCell<Option<gtk::Widget>>,
    /// The file on the card, and whether all of it is there.
    shown: RefCell<Option<(PathBuf, bool)>>,
    grace: RefCell<Option<glib::SourceId>>,
    /// Since when the space bar is down.
    down: Cell<Option<Instant>>,
    /// When it was heard last.
    heard: Cell<Instant>,
    /// Its middle in the window, once somebody has moved it.
    moved: Cell<Option<(f64, f64)>>,
    /// Where the middle of a large one is, and what size it was pushed back with.
    middle: Cell<Option<(f64, f64)>>,
    pushed: Cell<(i32, i32)>,
    measuring: RefCell<Option<Cancel>>,
    keys: RefCell<Option<gtk::EventControllerKey>>,
    signals: RefCell<Vec<glib::SignalHandlerId>>,
}
/// Both neighbours and the file itself are kept, nothing else.
fn kept(at: usize, way: isize, len: usize) -> Vec<usize> {
    [0, way, -way].into_iter().filter_map(|d| at.checked_add_signed(d)).filter(|i| *i < len).collect()
}

impl Open {
    pub fn new(look: &Rc<Inner>, win: gtk::Window, all: Vec<Entry>, at: usize) -> Rc<Open> {
        let card = Card::new();
        let pop = Pop::new(&win, &card.root, "looking", SHADOW);
        SHOWN.set(SHOWN.get() + 1);
        Rc::new_cyclic(|me| Open {
            me: me.clone(),
            look: Rc::downgrade(look),
            win,
            pop,
            card,
            full: RefCell::default(),
            all: RefCell::new(all),
            at: Cell::new(at),
            way: Cell::new(1),
            read: RefCell::default(),
            body: RefCell::default(),
            icon: RefCell::default(),
            shown: RefCell::default(),
            grace: RefCell::default(),
            down: Cell::new(Some(Instant::now())),
            heard: Cell::new(Instant::now()),
            moved: Cell::new(None),
            middle: Cell::new(None),
            pushed: Cell::default(),
            measuring: RefCell::default(),
            keys: RefCell::default(),
            signals: RefCell::default(),
        })
    }
    pub fn begin(&self) {
        let keys = self.listen();
        self.win.add_controller(keys.clone());
        self.keys.replace(Some(keys));
        let me = self.me.clone();
        let inactive = self.win.connect_is_active_notify(move |w| {
            // Another window is in front. The one for the whole screen is ours.
            if let Some(o) = me.upgrade().filter(|o| !w.is_active() && o.full.borrow().is_none()) {
                o.close();
            }
        });
        let me = self.me.clone();
        let gone = self.win.connect_unmap(move |_| {
            if let Some(o) = me.upgrade() {
                o.close();
                o.pop.gone();
            }
        });
        self.signals.replace(vec![inactive, gone]);
        let me = self.me.clone();
        // The system has taken it away.
        self.pop.pop.connect_closed(move |_| {
            if let Some(o) = me.upgrade().filter(|o| !o.pop.leaving() && o.full.borrow().is_none()) {
                o.close();
            }
        });
        let on = |b: &gtk::Button, f: fn(&Open)| {
            let me = self.me.clone();
            b.connect_clicked(move |_| me.upgrade().iter().for_each(|o| f(o)));
        };
        on(&self.card.close, Open::close);
        on(&self.card.open, Open::open_file);
        on(&self.card.turn, |o| o.turn(1));
        on(&self.card.full, Open::whole);
        self.movable(&self.card.head);
        self.movable(&self.card.info);
        self.ask();
    }
    fn entry(&self) -> Entry {
        self.all.borrow()[self.at.get()].clone()
    }
    fn close(&self) {
        if let Some(l) = self.look.upgrade() {
            l.close();
        }
    }
    fn open_file(&self) {
        if let Some(l) = self.look.upgrade() {
            l.open_file();
        }
    }
    /// Goes, and takes all it has read along.
    pub fn leave(&self) {
        let Some(me) = self.me.upgrade() else { return };
        if self.pop.leaving() {
            return;
        }
        SHOWN.set(SHOWN.get().saturating_sub(1));
        if let Some(k) = self.keys.take() {
            self.win.remove_controller(&k);
        }
        for s in self.signals.take() {
            self.win.disconnect(s);
        }
        if let Some(id) = self.grace.take() {
            id.remove();
        }
        if let Some(c) = self.measuring.take() {
            c.cancel();
        }
        for (_, r) in self.read.take() {
            if let Read::Going(c) = r {
                c.cancel();
            }
        }
        self.full.take();
        if let Some(b) = self.body.borrow().as_ref() {
            b.stop();
        }
        let pop = self.pop.clone();
        pop.close(move || {
            me.card.slot.put(None);
            me.body.take();
            me.icon.take();
            drop(me);
            tidy();
        });
    }
    /// Another file was chosen, or the folder has changed.
    pub fn change(&self, all: Vec<Entry>, at: usize) {
        let same = self.entry().path == all[at].path;
        let was = self.at.get();
        self.all.replace(all);
        self.at.set(at);
        if !same {
            self.way.set(if at < was { -1 } else { 1 });
            self.ask();
        }
    }
    fn step(&self, by: isize) {
        let len = self.all.borrow().len();
        let Some(to) = self.at.get().checked_add_signed(by).filter(|i| *i < len) else { return };
        self.at.set(to);
        self.way.set(by.signum());
        self.ask();
        let e = self.entry();
        if let Some(l) = self.look.upgrade() {
            l.moved(&e);
        }
        // The folder scrolls to it, and that takes a moment.
        for ms in [60, 260] {
            let (me, path) = (self.me.clone(), e.path.clone());
            glib::timeout_add_local_once(Duration::from_millis(ms), move || {
                if let Some(o) = me.upgrade().filter(|o| !o.pop.leaving() && o.full.borrow().is_none() && o.shown.borrow().as_ref().is_some_and(|s| s.0 == path)) {
                    o.stand();
                }
            });
        }
    }

    // What is read.

    fn monitor(&self) -> (f64, f64, f64) {
        let surface = self.win.surface();
        let m = surface.and_then(|s| s.display().monitor_at_surface(&s));
        let scale = f64::from(self.win.scale_factor().max(1));
        m.map_or((1600.0, 900.0, scale), |m| (m.geometry().width().into(), m.geometry().height().into(), scale))
    }
    fn ask(&self) {
        let keep: Vec<PathBuf> = kept(self.at.get(), self.way.get(), self.all.borrow().len()).into_iter().map(|i| self.all.borrow()[i].path.clone()).collect();
        self.read.borrow_mut().retain(|p, r| {
            let stays = keep.contains(p);
            if let (false, Read::Going(c)) = (stays, r) {
                c.cancel();
            }
            stays
        });
        if let Some(id) = self.grace.take() {
            id.remove();
        }
        let e = self.entry();
        if matches!(self.read.borrow().get(&e.path), Some(Read::Done(_))) {
            return self.take();
        }
        let large = self.body.borrow().as_ref().is_some_and(|b| b.large());
        let me = self.me.clone();
        self.grace.replace(Some(glib::timeout_add_local_once(Duration::from_millis(if large { PATIENCE } else { GRACE }), move || {
            if let Some(o) = me.upgrade() {
                o.grace.take();
                o.put(&o.entry(), None);
            }
        })));
        self.start(e);
    }
    fn start(&self, e: Entry) {
        if self.read.borrow().contains_key(&e.path) {
            return;
        }
        let stop = Cancel::default();
        self.read.borrow_mut().insert(e.path.clone(), Read::Going(stop.clone()));
        let (w, h, scale) = self.monitor();
        let max = (w.max(h) * scale).clamp(360.0, 4096.0) as u32;
        let (ink, me) = (theme::pal().text, self.me.clone());
        task::spawn(async move {
            let (its, path) = (stop.clone(), e.path.clone());
            let got = task::background(move || load::load(&e, max, ink, &its)).await;
            let Some(o) = me.upgrade().filter(|_| !stop.is()) else { return };
            // One that broke the reader shows its icon.
            let got = Rc::new(got.unwrap_or(Loaded { what: Preview::None, app: None, sample: None }));
            o.read.borrow_mut().insert(path.clone(), Read::Done(got));
            if o.entry().path == path {
                o.take();
            } else {
                o.ahead();
            }
        });
    }
    /// Reads what the arrows may want next, one after the other.
    fn ahead(&self) {
        let len = self.all.borrow().len();
        for i in kept(self.at.get(), self.way.get(), len) {
            let e = self.all.borrow()[i].clone();
            match self.read.borrow().get(&e.path) {
                Some(Read::Done(_)) => continue,
                Some(Read::Going(_)) => return,
                None => {}
            }
            return self.start(e);
        }
    }
    fn take(&self) {
        if let Some(id) = self.grace.take() {
            id.remove();
        }
        let e = self.entry();
        let Some(Read::Done(l)) = self.read.borrow().get(&e.path).map(|r| match r {
            Read::Done(l) => Read::Done(l.clone()),
            Read::Going(c) => Read::Going(c.clone()),
        }) else {
            return;
        };
        self.put(&e, Some(&l));
        self.ahead();
    }

    // What is seen.

    fn body(&self, e: &Entry, l: &Loaded) -> Option<Rc<dyn Body>> {
        Some(match &l.what {
            Preview::Picture { .. } | Preview::Moving(_) => Picture::new(&l.what, e)?,
            Preview::Text { text, lang, cut } => Text::new(text.clone(), lang.clone(), *cut),
            Preview::Pages { pages, all } => Pages::new(e.clone(), pages, *all)?,
            Preview::Media { path, video, cover, .. } => Player::new(path.clone(), *video, cover.clone(), self.big_icon(e), self.win.scale_factor()),
            Preview::Folder(all) if !all.is_empty() => Inside::new(all),
            Preview::Font(_) => font::Sheet::new(l.sample.as_ref()?),
            _ => return None,
        })
    }
    fn big_icon(&self, e: &Entry) -> gtk::Widget {
        gtk::Image::builder().paintable(&smooth_fs::icons::of(e, 96, self.win.scale_factor())).pixel_size(96).build().upcast()
    }
    /// The room there is for something large on a card.
    fn most(&self) -> (f64, f64) {
        let (w, h, _) = self.monitor();
        // A bar or two take their part of the screen, and nobody says how much.
        (w * 0.94 - f64::from(2 * (SHADOW + EDGE)), h * 0.94 - 60.0 - f64::from(2 * SHADOW + HEAD + EDGE))
    }
    fn put(&self, e: &Entry, l: Option<&Loaded>) {
        let first = self.shown.borrow().is_none();
        let now = (e.path.clone(), l.is_some());
        if self.shown.borrow().as_ref() == Some(&now) {
            return;
        }
        let again = self.shown.borrow().as_ref().is_some_and(|s| s.0 == now.0);
        self.shown.replace(Some(now));
        if let Some(b) = self.body.take() {
            b.stop();
        }
        if let Some(c) = self.measuring.take() {
            c.cancel();
        }
        let body = l.and_then(|l| self.body(e, l));
        if !again || self.icon.borrow().is_none() {
            self.icon.replace(Some(self.big_icon(e)));
        }
        self.body.replace(body.clone());
        self.card.say(e, l);
        self.hold();
        if let Some(b) = body {
            let me = self.me.clone();
            b.on_size(Box::new(move || {
                me.upgrade().iter().for_each(|o| o.hold());
            }));
            b.start();
        }
        if first {
            self.pop.open();
            if let Some(s) = self.pop.pop.surface() {
                let me = self.me.clone();
                s.connect_layout(move |_, w, h| me.upgrade().iter().for_each(|o| o.push(w, h)));
            }
        }
        if e.folder && l.is_some() {
            self.measure(e, l);
        }
    }
    /// Puts what there is into the frame that is open.
    fn hold(&self) {
        let (body, icon) = (self.body.borrow().clone(), self.icon.borrow().clone());
        if let Some(f) = &*self.full.borrow() {
            let (w, h, _) = self.monitor();
            f.hold(&self.entry().name, body.as_deref(), icon.as_ref(), (w, h));
        } else {
            self.card.hold(body.as_deref(), icon.as_ref(), self.most());
            self.stand();
        }
        if let Some(b) = body {
            b.framed();
        }
    }
    /// Where the card is: by its file, or in the middle if it is a large one. The system keeps all of it on the screen.
    fn stand(&self) {
        let large = self.body.borrow().as_ref().is_some_and(|b| b.large());
        let spot = self.look.upgrade().and_then(|l| l.spot(&self.entry()));
        let (ww, wh) = (f64::from(self.win.width()), f64::from(self.win.height()));
        let middle = spot.map_or((ww / 2.0, wh / 2.0), |s| (f64::from(s.center().x()), f64::from(s.center().y())));
        let (dx, dy) = self.win.surface_transform();
        self.pop.from(middle.0 + dx, middle.1 + dy);
        let pop = &self.pop.pop;
        self.middle.set(None);
        self.pushed.set((0, 0));
        match spot.filter(|_| !large && self.moved.get().is_none()) {
            Some(s) => {
                // An icon has it under its middle, a row under the beginning of its name.
                let icon = s.height() > 40.0;
                pop.set_halign(if icon { gtk::Align::Center } else { gtk::Align::Start });
                // The place comes last: it is what moves the card.
                pop.set_offset(if icon { 0 } else { -SHADOW }, GAP - SHADOW);
                pop.set_pointing_to(Some(&gdk::Rectangle::new(s.x() as i32, s.y() as i32, s.width().max(1.0) as i32, s.height().max(1.0) as i32)));
            }
            None => {
                let (x, y) = self.moved.get().unwrap_or((ww / 2.0, wh / 2.0));
                let (_, high, _, _) = self.card.root.measure(gtk::Orientation::Vertical, -1);
                pop.set_halign(gtk::Align::Center);
                // `high` has the room for the shadow in it.
                pop.set_offset(0, -high / 2);
                pop.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
                self.middle.set(Some((x, y)));
            }
        }
    }
    /// The system has given a large one this size. Where that is less than it wants, it is put elsewhere instead.
    fn push(&self, w: i32, h: i32) {
        let Some(at) = self.middle.get().filter(|_| !self.pop.leaving()) else { return };
        let (_, high, _, _) = self.pop.pop.measure(gtk::Orientation::Vertical, -1);
        // Once for each size: on a small screen there may be no better place.
        if h + 1 >= high || self.pushed.replace((w, high)) == (w, high) {
            return;
        }
        let me = self.me.clone();
        glib::idle_add_local_once(move || {
            if let Some(o) = me.upgrade().filter(|o| !o.pop.leaving() && o.middle.get() == Some(at)) {
                o.pop.centre(&o.win, at);
            }
        });
    }
    /// What is on the card can be taken to move it.
    fn movable(&self, w: &gtk::Box) {
        let drag = gtk::GestureDrag::new();
        // The pointer and the middle of the card in the window when it began.
        let from = Rc::new(Cell::new(None::<((f64, f64), (f64, f64))>));
        let place = |o: &Open| {
            let s = o.pop.pop.surface().and_downcast::<gdk::Popup>()?;
            let (dx, dy) = o.win.surface_transform();
            Some((f64::from(s.position_x()) - dx, f64::from(s.position_y()) - dy, f64::from(s.width()), f64::from(s.height())))
        };
        let pointer = |g: &gtk::GestureDrag| g.last_event(None).and_then(|e| e.position());
        let (me, f) = (self.me.clone(), from.clone());
        drag.connect_drag_begin(move |g, _, _| {
            let Some(o) = me.upgrade() else { return };
            f.set(place(&o).zip(pointer(g)).map(|((x, y, w, h), p)| ((x + p.0, y + p.1), (x + w / 2.0, y + h / 2.0))));
        });
        let me = self.me.clone();
        drag.connect_drag_update(move |g, dx, dy| {
            let (Some(o), Some((p0, c))) = (me.upgrade(), from.get()) else { return };
            if o.moved.get().is_none() && dx.hypot(dy) < 5.0 {
                return;
            }
            let Some(((x, y, _, _), p)) = place(&o).zip(pointer(g)) else { return };
            o.moved.set(Some((c.0 + x + p.0 - p0.0, c.1 + y + p.1 - p0.1)));
            o.middle.set(o.moved.get());
            o.pop.centre(&o.win, o.moved.get().unwrap_or_default());
        });
        w.add_controller(drag);
    }
    /// A folder says how much is in it, once that is known.
    fn measure(&self, e: &Entry, l: Option<&Loaded>) {
        if e.inside.is_some() {
            return;
        }
        let stop = Cancel::default();
        self.measuring.replace(Some(stop.clone()));
        let (me, path, mut lines) = (self.me.clone(), e.path.clone(), super::card::lines(e, l));
        task::spawn(async move {
            let its = stop.clone();
            let got = task::background(move || info::measure(&[path], &its, &mut |_| {})).await;
            if let (Some(o), Ok(t), false) = (me.upgrade(), got, stop.is()) {
                if t != info::Total::default() {
                    lines.insert(1, fmt::size(t.bytes));
                    o.card.set_lines(&lines);
                    // The system has to know of the larger size: GTK takes a card away that has less than it needs.
                    o.hold();
                }
            }
        });
    }

    // What the user does.

    fn turn(&self, by: i32) {
        let body = self.body.borrow().clone();
        if let Some(b) = body.filter(|b| b.turns()) {
            b.turn(by);
            if self.full.borrow().is_none() {
                self.card.lay(Some(&*b), self.most());
                self.stand();
            }
        }
    }
    /// The whole screen, or back from it.
    fn whole(&self) {
        let now = self.full.take();
        if let Some(f) = now {
            f.empty();
            drop(f);
            self.win.present();
            self.hold();
            return self.pop.pop.popup();
        }
        if !self.body.borrow().as_ref().is_some_and(|b| b.full()) {
            return;
        }
        self.card.empty();
        let f = Full::new(&self.win);
        let on = |b: &gtk::Button, f: fn(&Open)| {
            let me = self.me.clone();
            b.connect_clicked(move |_| me.upgrade().iter().for_each(|o| f(o)));
        };
        on(&f.back, Open::whole);
        on(&f.turn, |o| o.turn(1));
        on(&f.open, Open::open_file);
        f.win.add_controller(self.listen());
        let me = self.me.clone();
        f.win.connect_close_request(move |_| {
            me.upgrade().iter().for_each(|o| o.close());
            glib::Propagation::Stop
        });
        let win = f.win.clone();
        self.full.replace(Some(f));
        self.pop.pop.popdown();
        self.hold();
        win.fullscreen();
        win.present();
    }
    fn listen(&self) -> gtk::EventControllerKey {
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let me = self.me.clone();
        keys.connect_key_pressed(move |_, k, _, state| {
            let Some(o) = me.upgrade() else { return glib::Propagation::Proceed };
            if o.key(k, state) {
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        let me = self.me.clone();
        keys.connect_key_released(move |_, k, _, _| {
            if let Some(o) = me.upgrade().filter(|_| k == gdk::Key::space) {
                if o.down.take().is_some_and(|d| goes(d, prefs::settings().look_by)) {
                    o.close();
                }
            }
        });
        keys
    }
    fn key(&self, k: gdk::Key, state: gdk::ModifierType) -> bool {
        use gdk::ModifierType as M;
        if state.intersects(M::CONTROL_MASK | M::ALT_MASK | M::SUPER_MASK) {
            return false;
        }
        match k {
            // It repeats while it is held.
            gdk::Key::space if self.down.get().is_some() && self.heard.replace(Instant::now()).elapsed() < HELD => {}
            gdk::Key::space => self.close(),
            gdk::Key::Escape if self.full.borrow().is_some() => self.whole(),
            gdk::Key::Escape => self.close(),
            gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::ISO_Enter => self.open_file(),
            gdk::Key::Left | gdk::Key::Up | gdk::Key::KP_Left | gdk::Key::KP_Up => self.step(-1),
            gdk::Key::Right | gdk::Key::Down | gdk::Key::KP_Right | gdk::Key::KP_Down => self.step(1),
            gdk::Key::F11 => self.whole(),
            gdk::Key::BackSpace => {
                // The folder above, as without a card.
                self.close();
                return false;
            }
            _ => {
                let Some(b) = self.body.borrow().clone() else { return false };
                match k {
                    gdk::Key::f if b.full() => self.whole(),
                    gdk::Key::r if b.turns() => self.turn(1),
                    gdk::Key::R if b.turns() => self.turn(-1),
                    _ => return b.key(k),
                }
            }
        }
        true
    }
}
/// Does the card go when the space bar that is down since then is let go?
fn goes(since: Instant, by: LookBy) -> bool {
    match by {
        LookBy::Both => since.elapsed() >= LONG,
        LookBy::Hold => true,
        LookBy::Tap => false,
    }
}
extern "C" {
    fn malloc_trim(pad: usize) -> i32;
    fn mallopt(what: i32, to: i32) -> i32;
}
/// Blocks as large as pictures come from the system and go back to it at once. After the first of them the program would
/// keep such blocks for later, on each thread that has read one.
pub fn thrifty() {
    const MMAP_THRESHOLD: i32 = -3;
    unsafe { mallopt(MMAP_THRESHOLD, 256 << 10) };
}
/// What is left of the small ones.
fn tidy() {
    glib::timeout_add_local_once(Duration::from_millis(1500), || {
        if SHOWN.get() == 0 {
            unsafe { malloc_trim(0) };
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tap_leaves_the_card_and_a_long_press_takes_it_along() {
        let goes = |ago: Duration, by| goes(Instant::now() - ago, by);
        assert!(!goes(Duration::ZERO, LookBy::Both) && goes(LONG, LookBy::Both) && goes(LONG * 9, LookBy::Both));
        assert!(goes(Duration::ZERO, LookBy::Hold) && !goes(LONG * 9, LookBy::Tap));
    }
    #[test]
    fn the_files_beside_it_are_read_ahead() {
        assert_eq!(kept(3, 1, 9), [3, 4, 2]);
        assert_eq!(kept(3, -1, 9), [3, 2, 4]);
        assert_eq!(kept(0, 1, 1), [0]);
        assert_eq!(kept(0, -1, 2), [0, 1]);
    }
}
