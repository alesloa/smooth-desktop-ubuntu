//! The files of one place: details, a list or icons. It reads the place by itself and follows what changes there.
//!
//! One widget paints everything that can be seen, so a folder with 50,000 files is as fast as one with 50. `geom` knows
//! where things are, `model` what there is and what is chosen, `paint` how it looks, `input` and `drag` what the hands do.
mod a11y;
mod canvas;
mod columns;
mod drag;
pub(crate) mod extra;
mod fold;
mod geom;
mod input;
mod model;
mod paint;
mod rename;

use crate::extras::{self, Extras};
use crate::{Cmd, Host};
use canvas::Canvas;
use geom::{Form, Plan, Rect};
use model::{Chosen, Item, News, Rule, Shown};
use smooth_fs::listing::{self, Change, SortBy, Watch};
use smooth_fs::prefs::{self, Look, Settings, View};
use smooth_fs::{clip, icons, info, Cancel, Entry, Location};
use smooth_kit::gtk::{self, glib, graphene, prelude::*};
use smooth_kit::{async_channel, t, task, theme};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// More files than this are put in order on a thread.
const MANY: usize = 3000;
/// The sizes of pictures that the wheel goes through. Below the smallest one is the list, and below that the details.
const ZOOMS: [u16; 8] = [48, 64, 80, 96, 128, 160, 192, 256];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Count {
    pub all: usize,
    pub chosen: usize,
    /// Bytes of the files that are chosen.
    pub bytes: u64,
    /// Still reading.
    pub busy: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum State {
    /// Reading, but not for so long that it is worth a word.
    #[default]
    Quiet,
    Reading,
    Ready,
    Denied,
    Missing,
    Failed,
}
/// The rubber band, in the coordinates of the content.
struct Band {
    from: (f64, f64),
    to: (f64, f64),
    /// What was chosen before and stays.
    base: HashSet<u64>,
}
impl Band {
    fn rect(&self) -> Rect {
        Rect::between(self.from, self.to)
    }
}
struct TitleDrag {
    spot: columns::Spot,
    /// Where it was taken, and the widths then.
    x: f64,
    widths: Vec<f64>,
    moving: bool,
    gap: usize,
}

struct Inner {
    me: Weak<Inner>,
    host: Rc<dyn Host>,
    root: gtk::Overlay,
    head: Canvas,
    canvas: Canvas,
    /// What was typed to filter, and the way into a folder that is closed.
    pill: gtk::Label,
    admin: gtk::Button,

    at: RefCell<Location>,
    look: RefCell<Look>,
    settings: RefCell<Settings>,
    extras: Cell<Extras>,
    state: Cell<State>,
    trouble: RefCell<String>,
    filter: RefCell<String>,
    folded: RefCell<HashSet<i64>>,
    shown: RefCell<Shown>,
    plan: RefCell<Plan>,
    widths: RefCell<Vec<f64>>,
    list_w: Cell<f64>,
    /// How wide the names are while the columns fit them, and whether somebody has dragged that.
    name_w: Cell<(f64, bool)>,
    line: Cell<f64>,
    /// What the folders hold, and nothing for those that cannot be read.
    sizes: RefCell<HashMap<u64, Option<u64>>>,
    /// Folders somebody wants to know the size of, also when the settings do not ask for it.
    asked: RefCell<HashSet<u64>>,
    measuring: Cell<bool>,
    made: paint::Made,

    chosen: RefCell<Chosen>,
    hot: Cell<Option<u64>>,
    hot_heading: Cell<Option<usize>>,
    /// The group whose heading has the focus, as long as no file has it.
    heading: Cell<Option<i64>>,
    hot_title: Cell<Option<columns::Spot>>,
    /// The folder something would be dropped on.
    lit: Cell<Option<u64>>,
    /// The last thing used was the keyboard: the focus shows a frame.
    by_keys: Cell<bool>,
    band: RefCell<Option<Band>>,
    /// The band that was let go of, and since when it fades.
    faded: Cell<Option<(Rect, i64)>>,
    title_drag: RefCell<Option<TitleDrag>>,
    field: RefCell<Option<rename::Field>>,
    hands: input::Hands,
    carry: drag::Carry,
    rows: a11y::Rows,

    /// Ends the work for this place, and the number of the last change of the order.
    stop: RefCell<Cancel>,
    turn: Cell<u64>,
    /// How many places it has shown.
    shows: Cell<u64>,
    watch: RefCell<Option<Watch>>,
    /// Files that will be chosen as soon as they are there.
    awaited: RefCell<(Vec<u64>, Option<Instant>, bool)>,
    told: Cell<bool>,
    /// Where it was scrolled to when somebody was here before, until it is there or somebody does something else.
    back_to: Cell<f64>,
    count: RefCell<Vec<Rc<dyn Fn(Count)>>>,
}

#[derive(Clone)]
pub struct FolderView(Rc<Inner>);

impl FolderView {
    pub fn new(host: Rc<dyn Host>) -> FolderView {
        theme::add_css(rename::css);
        let canvas = Canvas::new(gtk::AccessibleRole::List);
        canvas.set_focusable(true);
        canvas.set_overflow(gtk::Overflow::Hidden);
        let head = Canvas::new(gtk::AccessibleRole::Presentation);
        head.set_least(columns::TITLES as i32);
        head.set_visible(false);
        let scroll = gtk::ScrolledWindow::builder().child(&canvas).vexpand(true).hexpand(true).build();
        let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        column.add_css_class("list");
        column.append(&head);
        column.append(&scroll);
        let root = gtk::Overlay::builder().child(&column).build();
        let pill = gtk::Label::builder().halign(gtk::Align::Start).valign(gtk::Align::End).margin_start(12).margin_bottom(12).visible(false).can_target(false).build();
        pill.add_css_class("filter");
        root.add_overlay(&pill);
        let admin = gtk::Button::builder()
            .label(t!("Открыть от имени администратора", "Open as administrator", ar: "فتح كمسؤول", ja: "管理者として開く", pt: "Abrir como administrador", zh: "以管理员身份打开", es: "Abrir como administrador", de: "Als Administrator öffnen", fr: "Ouvrir en tant qu'administrateur", tr: "Yönetici olarak aç", tw: "以系統管理員身分開啟", uk: "Відкрити від імені адміністратора", pl: "Otwórz jako administrator"))
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .visible(false)
            .build();
        root.add_overlay(&admin);
        let form = Form { view: View::Icons, zoom: 96.0, w: 1.0, h: 1.0, list_w: 220.0, line: 17.0, compact: false };
        let inner = Rc::new_cyclic(|me| Inner {
            me: me.clone(),
            host,
            root,
            head,
            canvas,
            pill,
            admin,
            at: RefCell::new(Location::Home),
            look: RefCell::default(),
            settings: RefCell::new(prefs::settings()),
            extras: Cell::new(extras::extras()),
            state: Cell::default(),
            trouble: RefCell::default(),
            filter: RefCell::default(),
            folded: RefCell::default(),
            shown: RefCell::default(),
            plan: RefCell::new(Plan::new(form, &[], false)),
            widths: RefCell::default(),
            list_w: Cell::new(220.0),
            name_w: Cell::default(),
            line: Cell::new(0.0),
            sizes: RefCell::default(),
            asked: RefCell::default(),
            measuring: Cell::default(),
            made: Default::default(),
            chosen: RefCell::default(),
            hot: Cell::default(),
            hot_heading: Cell::default(),
            heading: Cell::default(),
            hot_title: Cell::default(),
            lit: Cell::default(),
            by_keys: Cell::default(),
            band: RefCell::default(),
            faded: Cell::default(),
            title_drag: RefCell::default(),
            field: RefCell::default(),
            hands: Default::default(),
            carry: Default::default(),
            rows: Default::default(),
            stop: RefCell::default(),
            turn: Cell::default(),
            shows: Cell::default(),
            watch: RefCell::default(),
            awaited: RefCell::default(),
            told: Cell::default(),
            back_to: Cell::default(),
            count: RefCell::default(),
        });
        inner.connect();
        FolderView(inner)
    }
    pub fn widget(&self) -> gtk::Widget {
        self.0.root.clone().upcast()
    }
    /// Another place. `select` is chosen and scrolled to once it is there.
    pub fn show(&self, at: &Location, select: Vec<PathBuf>) {
        self.0.show(at, select)
    }
    pub fn reload(&self) {
        self.0.read(false)
    }
    /// How far it is scrolled, for the way back.
    pub fn scroll(&self) -> f64 {
        let (x, y) = self.0.canvas.offset();
        x + y
    }
    /// After `show`: there again as soon as the files are.
    pub fn scroll_back(&self, to: f64) {
        self.0.back_to.set(to);
    }
    pub fn focus(&self) {
        self.0.canvas.grab_focus();
    }
    /// In the order they are shown in.
    pub fn entries(&self) -> Vec<Entry> {
        self.0.shown.borrow().items.iter().map(|i| (*i.e).clone()).collect()
    }
    pub fn selection(&self) -> Vec<Entry> {
        self.0.taken().iter().map(|i| (*i.e).clone()).collect()
    }
    /// Also those that will be there in a moment, such as what was just pasted.
    pub fn select(&self, paths: Vec<PathBuf>) {
        self.0.expect(paths)
    }
    /// Where a file is in the window, if it is on the screen at all: the look into it grows out of there.
    pub fn spot(&self, path: &Path) -> Option<graphene::Rect> {
        let me = &self.0;
        let i = me.shown.borrow().items.iter().position(|i| i.e.path == path)?;
        let (r, (ox, oy)) = (me.plan.borrow().card(i), me.canvas.offset());
        let to = me.canvas.compute_point(&me.canvas.root()?, &graphene::Point::new((r.x - ox) as f32, (r.y - oy) as f32))?;
        // In the details the icon with the name, not all of the line.
        let w = if me.look.borrow().view == View::Details { r.w.min(220.0) } else { r.w };
        Some(graphene::Rect::new(to.x(), to.y(), w as f32, r.h as f32))
    }
    pub fn select_all(&self) {
        self.0.choose(|c, items| {
            c.ids = items.iter().map(|i| i.id).collect();
            c.focus = c.focus.or(items.first().map(|i| i.id));
        })
    }
    pub fn select_none(&self) {
        self.0.choose(|c, _| c.ids.clear())
    }
    pub fn select_other(&self) {
        self.0.choose(|c, items| c.ids = items.iter().map(|i| i.id).filter(|i| !c.ids.contains(i)).collect())
    }
    pub fn look(&self) -> Look {
        self.0.look.borrow().clone()
    }
    /// Keeps it for this place as well.
    pub fn set_look(&self, look: Look) {
        self.0.set_look(look)
    }
    /// Counts what the chosen folders hold, or all of them if nothing is chosen.
    pub fn measure(&self) {
        let taken = self.0.taken();
        let from = if taken.is_empty() { self.0.shown.borrow().items.to_vec() } else { taken };
        let all: Vec<u64> = from.iter().filter(|i| i.e.folder).map(|i| i.id).collect();
        // Once more for those that were counted before.
        self.0.sizes.borrow_mut().retain(|id, _| !all.contains(id));
        self.0.asked.borrow_mut().extend(all);
        self.0.measure_folders();
    }
    /// Bigger or smaller by steps: from the details over the list to the biggest pictures.
    pub fn zoom(&self, by: i32) {
        self.0.zoom(by)
    }
    /// Opens the field over the name of the one that is chosen.
    pub fn rename(&self) {
        self.0.rename()
    }
    /// Only names with this in them. Empty shows all.
    pub fn filter(&self, text: &str) {
        self.0.set_filter(text)
    }
    pub fn filter_text(&self) -> String {
        self.0.filter.borrow().clone()
    }
    /// The selection, the number of files or the filter is another one.
    pub fn on_count(&self, f: impl Fn(Count) + 'static) {
        self.0.count.borrow_mut().push(Rc::new(f))
    }
}

impl Inner {
    fn connect(self: &Rc<Self>) {
        let me = Rc::downgrade(self);
        let with = move |f: fn(&Rc<Inner>)| {
            let me = me.clone();
            move || {
                if let Some(me) = me.upgrade() {
                    f(&me)
                }
            }
        };
        let me = Rc::downgrade(self);
        self.canvas.on_paint(move |s| {
            if let Some(me) = me.upgrade() {
                me.paint(s)
            }
        });
        let me = Rc::downgrade(self);
        self.head.on_paint(move |s| {
            if let Some(me) = me.upgrade() {
                me.paint_titles(s)
            }
        });
        let sized = with(|me| {
            me.relayout();
            me.place_field();
            me.rows.place(me);
            me.measure_folders();
        });
        self.canvas.on_size(move |_, _| sized());
        self.canvas.on_scrolled(with(|me| me.scrolled()));
        let paint = with(|me| {
            me.canvas.queue_draw();
            me.head.queue_draw();
        });
        let again = paint.clone();
        theme::on_change(move |_| again());
        clip::on_change(paint.clone());
        self.canvas.connect_has_focus_notify(move |_| paint());
        let me = Rc::downgrade(self);
        prefs::on_change(move |s| {
            if let Some(me) = me.upgrade() {
                me.settings_changed(s)
            }
        });
        let me = Rc::downgrade(self);
        extras::on_change(move |e| me.upgrade().iter().for_each(|me| me.extras_changed(e)));
        let look = with(|me| {
            // Not in the middle of dragging the edge of a column here.
            if me.title_drag.borrow().is_none() && me.state.get() == State::Ready {
                let all: Vec<Item> = me.shown.borrow().all.iter().filter(|i| !i.e.folder).take(200).cloned().collect();
                me.look_again(&all);
            }
        });
        prefs::on_look(look);
        icons::on_change(with(|me| {
            me.made.forget();
            me.canvas.queue_draw();
        }));
        let ask = with(|me| me.host.run(Cmd::AsAdmin));
        self.admin.connect_clicked(move |_| ask());
        self.canvas.connect_scale_factor_notify({
            let f = with(|me| me.made.forget());
            move |_| f()
        });
        self.connect_hands();
        self.connect_drags();
    }

    // --- reading ---

    fn rule(&self) -> Rule {
        let look = self.look.borrow();
        Rule { order: look.order, group: look.group, filter: self.filter.borrow().clone(), folded: self.folded.borrow().clone() }
    }
    fn show(self: &Rc<Self>, at: &Location, select: Vec<PathBuf>) {
        self.close_field(false);
        self.at.replace(at.clone());
        self.look.replace(prefs::look(at));
        self.filter.take();
        self.folded.borrow_mut().clear();
        self.heading.set(None);
        self.chosen.take();
        self.sizes.borrow_mut().clear();
        self.asked.borrow_mut().clear();
        self.made.forget();
        self.name_w.set((0.0, false));
        self.shown.take();
        self.hot.set(None);
        self.hot_heading.set(None);
        self.band.take();
        self.watch.take();
        self.settings.replace(prefs::settings());
        self.awaited.replace((select.iter().map(|p| model::id(p)).collect(), None, true));
        self.back_to.set(0.0);
        self.update_pill();
        self.roll_stop();
        self.relayout();
        for a in [self.canvas.across(), self.canvas.down()].into_iter().flatten() {
            a.set_value(0.0);
        }
        let stop = self.quiet();
        // What changes while it is read must not be missed.
        let (me, me2) = (self.me.clone(), self.me.clone());
        let ready = move || {
            if let Some(me) = me2.upgrade().filter(|_| !stop.is()) {
                me.read(true)
            }
        };
        let watch = listing::watch(at, ready, move |c| {
            if let Some(me) = me.upgrade() {
                me.changed(c)
            }
        });
        self.watch.replace(watch);
    }
    /// Nothing of it is shown yet, and after a while the view says that it reads.
    fn quiet(self: &Rc<Self>) -> Cancel {
        let stop = Cancel::default();
        self.stop.replace(stop.clone()).cancel();
        self.set_state(State::Quiet);
        let (me, turn) = (self.me.clone(), self.shows.get() + 1);
        self.shows.set(turn);
        glib::timeout_add_local_once(Duration::from_millis(300), move || {
            if let Some(me) = me.upgrade().filter(|me| me.shows.get() == turn && me.state.get() == State::Quiet) {
                me.set_state(State::Reading);
            }
        });
        stop
    }
    /// `fresh`: nothing of it is shown yet.
    fn read(self: &Rc<Self>, fresh: bool) {
        self.stop.borrow().cancel();
        let stop = Cancel::default();
        self.stop.replace(stop.clone());
        self.measuring.set(false);
        self.turn.set(self.turn.get() + 1);
        let (tx, rx) = async_channel::unbounded();
        let (at, hidden, rule, quit) = (self.at.borrow().clone(), self.settings.borrow().hidden, self.rule(), stop.clone());
        let asked = rule.clone();
        task::background(move || model::read(&at, hidden, &asked, &quit, fresh, &tx));
        let me = self.me.clone();
        task::spawn(async move {
            while let Ok(news) = rx.recv().await {
                let Some(me) = me.upgrade().filter(|_| !stop.is()) else { return };
                match news {
                    News::SoFar(shown) => {
                        me.look_again(&shown.all);
                        me.apply(shown)
                    }
                    News::All(Ok(shown)) => {
                        me.set_state(State::Ready);
                        me.look_again(&shown.all);
                        let same = me.rule() == rule;
                        me.apply(shown);
                        // Somebody asked for another order meanwhile.
                        if !same {
                            me.arrange();
                        }
                    }
                    News::All(Err(e)) => {
                        me.trouble.replace(smooth_trouble(&e));
                        me.set_state(match e.kind() {
                            std::io::ErrorKind::PermissionDenied => State::Denied,
                            std::io::ErrorKind::NotFound => State::Missing,
                            _ => State::Failed,
                        });
                        me.apply(Shown::default());
                    }
                }
            }
        });
    }
    /// A folder full of pictures opens as icons, and another window can have changed how this place is shown.
    fn look_again(self: &Rc<Self>, all: &[Item]) {
        let first: Vec<Entry> = all.iter().filter(|i| !i.e.folder).take(200).map(|i| (*i.e).clone()).collect();
        let look = prefs::look_with(&self.at.borrow(), &first);
        self.take_look(look);
    }
    fn set_state(&self, s: State) {
        self.state.set(s);
        self.say_where();
        self.admin.set_visible(s == State::Denied && self.at.borrow().folder().is_some());
        self.canvas.queue_draw();
        self.tell();
    }
    /// For screen readers: the name of the place, or why nothing is there.
    fn say_where(&self) {
        let empty = self.shown.borrow().items.is_empty() && self.shown.borrow().sections.is_empty();
        let words = Some(self.at.borrow().title()).into_iter().chain(self.message().filter(|_| empty).map(|m| m.1)).collect::<Vec<_>>().join(", ");
        self.canvas.update_property(&[gtk::accessible::Property::Label(&words)]);
    }
    /// The order, the groups or the filter is another one.
    fn arrange(self: &Rc<Self>) {
        let turn = self.turn.get() + 1;
        self.turn.set(turn);
        let (all, rule) = (self.shown.borrow().all.clone(), self.rule());
        if all.len() <= MANY {
            return self.apply(model::arrange(all, &rule));
        }
        let me = self.me.clone();
        task::spawn(async move {
            let Ok(shown) = task::background(move || model::arrange(all, &rule)).await else { return };
            if let Some(me) = me.upgrade().filter(|me| me.turn.get() == turn) {
                me.apply(shown);
            }
        });
    }
    /// These files are shown from now on. What was at the top stays there, and what was chosen stays chosen.
    fn apply(self: &Rc<Self>, shown: Shown) {
        if self.shown.borrow().items.is_empty() && !shown.items.is_empty() {
            self.made.came.set(self.canvas.frame_clock().map_or(0, |c| c.frame_time()));
        }
        self.keep_place(|| {
            let was = self.chosen.borrow().focus.and_then(|f| self.shown.borrow().find(f));
            self.chosen.borrow_mut().keep(&shown.items, was);
            self.shown.replace(shown);
            self.made.forget_texts();
            self.measure_names();
        });
        self.go_back();
        self.say_where();
        self.find_awaited();
        self.point_again();
        self.measure_folders();
        self.rows.soon(self);
        self.canvas.queue_draw();
        self.head.queue_draw();
        self.tell();
    }
    /// To where it was scrolled before. The files come in parts, and only with the last one is it the same place again.
    fn go_back(&self) {
        let to = self.back_to.get();
        if to == 0.0 || self.shown.borrow().items.is_empty() {
            return;
        }
        let side = self.plan.borrow().sideways();
        if let Some(a) = if side { self.canvas.across() } else { self.canvas.down() } {
            a.set_value(to);
        }
        if self.state.get() == State::Ready {
            self.back_to.set(0.0);
        }
    }
    fn changed(self: &Rc<Self>, c: Change) {
        let paths = match c {
            Change::Gone => {
                self.stop.borrow().cancel();
                self.shown.take();
                self.set_state(State::Missing);
                return self.apply(Shown::default());
            }
            Change::Touched(paths) if matches!(*self.at.borrow(), Location::Folder(_)) && paths.len() < 500 => paths,
            _ => return self.read(false),
        };
        let (me, stop, hidden) = (self.me.clone(), self.stop.borrow().clone(), self.settings.borrow().hidden);
        task::spawn(async move {
            let read = task::background(move || paths.into_iter().map(|p| (model::id(&p), Entry::read(&p).ok().filter(|e| hidden || !e.hidden))).collect::<Vec<_>>());
            let Ok(new) = read.await else { return };
            let Some(me) = me.upgrade().filter(|_| !stop.is()) else { return };
            // The one that reads all of it has these as well.
            if me.state.get() != State::Ready {
                return;
            }
            let ids: HashSet<u64> = new.iter().map(|n| n.0).collect();
            me.sizes.borrow_mut().retain(|id, _| !ids.contains(id));
            {
                let all = &mut me.shown.borrow_mut().all;
                all.retain(|i| !ids.contains(&i.id));
                all.extend(new.into_iter().filter_map(|n| n.1).map(Item::new));
            }
            me.arrange();
        });
    }
    fn settings_changed(self: &Rc<Self>, s: &Settings) {
        let old = self.settings.replace(s.clone());
        if old.hidden != s.hidden {
            return self.read(false);
        }
        if old == *s {
            return;
        }
        if old.thumbnails != s.thumbnails {
            self.made.forget();
        }
        self.keep_place(|| self.made.forget_texts());
        self.measure_folders();
        self.canvas.queue_draw();
    }
    /// What the folders hold, if the settings ask for it: those on the screen first, the others only when they decide the order.
    fn measure_folders(self: &Rc<Self>) {
        let wanted = self.counts_all() || !self.asked.borrow().is_empty();
        if !wanted || self.state.get() != State::Ready || self.measuring.replace(true) {
            return;
        }
        let (me, stop) = (self.me.clone(), self.stop.borrow().clone());
        task::spawn(async move {
            let mut some = false;
            loop {
                let Some(next) = me.upgrade().filter(|_| !stop.is()).map(|me| me.next_folder()) else { return };
                let Some(item) = next else { break };
                let (path, quit) = (item.e.path.clone(), stop.clone());
                let sum = task::background(move || std::fs::read_dir(&path).is_ok().then(|| info::measure(&[path], &quit, &mut |_| {}).bytes));
                let Ok(sum) = sum.await else { return };
                let Some(me) = me.upgrade().filter(|_| !stop.is()) else { return };
                me.sizes.borrow_mut().insert(item.id, sum);
                me.asked.borrow_mut().remove(&item.id);
                if me.chosen.borrow().has(item.id) {
                    me.tell();
                }
                me.made.forget_texts();
                me.canvas.queue_draw();
                some = true;
            }
            let Some(me) = me.upgrade() else { return };
            me.measuring.set(false);
            if some && me.look.borrow().order.by == SortBy::Size {
                {
                    let sizes = me.sizes.borrow();
                    for i in &mut me.shown.borrow_mut().all {
                        if let Some(size) = sizes.get(&i.id).copied().flatten().filter(|s| *s != i.e.size) {
                            i.e = Arc::new(Entry { size, ..(*i.e).clone() });
                        }
                    }
                }
                me.arrange();
            }
        });
    }
    /// The settings want the sizes of all folders, and there is a column for them.
    fn counts_all(&self) -> bool {
        self.settings.borrow().folder_sizes && self.look.borrow().view == View::Details
    }
    fn next_folder(&self) -> Option<Item> {
        let (shown, sizes, seen) = (self.shown.borrow(), self.sizes.borrow(), self.seen());
        let (asked, all) = (self.asked.borrow(), self.counts_all());
        if let Some(i) = shown.items.iter().find(|i| asked.contains(&i.id) && !sizes.contains_key(&i.id)) {
            return Some(i.clone());
        }
        let open = |i: &&Item| all && i.e.folder && i.e.link.is_none() && !sizes.contains_key(&i.id);
        let mut first = None;
        self.plan.borrow().each_in(&seen, false, |i| {
            if first.is_none() {
                first = shown.items.get(i).filter(open).cloned();
            }
        });
        first.or_else(|| (self.look.borrow().order.by == SortBy::Size).then(|| shown.items.iter().find(open).cloned())?)
    }

    // --- places ---

    /// The part of the content that can be seen.
    fn seen(&self) -> Rect {
        let (x, y) = self.canvas.offset();
        Rect::new(x, y, f64::from(self.canvas.width()), f64::from(self.canvas.height()))
    }
    fn relayout(&self) {
        let (w, h) = (f64::from(self.canvas.width()), f64::from(self.canvas.height()));
        let look = self.look.borrow().clone();
        self.head.set_visible(look.view == View::Details && !matches!(self.state.get(), State::Denied | State::Missing | State::Failed));
        if w < 1.0 || h < 1.0 {
            return;
        }
        if self.line.get() == 0.0 {
            self.line.set(f64::from(self.canvas.create_pango_layout(Some("Ag")).pixel_size().1).max(10.0));
        }
        let mut widths = columns::fit(w, &look.columns);
        if self.fitted() {
            extra::snug(&mut widths, look.columns.iter().position(|c| c.0 == SortBy::Name), self.name_w.get().0);
        }
        let wide = if look.view == View::Details { widths.iter().sum::<f64>().clamp(1.0, w) } else { w };
        let form = Form { view: look.view, zoom: f64::from(look.zoom), w: wide, h, list_w: self.list_w.get(), line: self.line.get(), compact: self.settings.borrow().compact };
        let plan = {
            let shown = self.shown.borrow();
            let lens: Vec<usize> = if shown.sections.is_empty() { vec![shown.items.len()] } else { shown.sections.iter().map(|s| s.len).collect() };
            Plan::new(form, &lens, !shown.sections.is_empty())
        };
        if *self.widths.borrow() != widths {
            self.widths.replace(widths);
            self.made.forget_texts();
            self.head.queue_draw();
        }
        let (all_w, all_h, step) = (if plan.sideways() { plan.w } else { w }, if plan.sideways() { h } else { plan.h }, plan.ch);
        if self.plan.borrow().cw != plan.cw {
            self.made.forget_texts();
        }
        self.plan.replace(plan);
        // Last: whoever hears of it asks for all of the above.
        if let Some(a) = self.canvas.across() {
            a.configure(a.value().min(all_w - w).max(0.0), 0.0, all_w.max(w), step, w * 0.9, w);
        }
        if let Some(a) = self.canvas.down() {
            a.configure(a.value().min(all_h - h).max(0.0), 0.0, all_h.max(h), step, h * 0.9, h);
        }
    }
    /// Does something that moves the files, and scrolls so that the one that matters stays where it is: the one in focus if
    /// it can be seen, otherwise the first one.
    fn keep_place(&self, act: impl FnOnce()) {
        let seen = self.seen();
        let held = {
            let (plan, shown) = (self.plan.borrow(), self.shown.borrow());
            let there = |i: usize| shown.items.get(i).map(|item| (item.id, plan.rect(i).x - seen.x, plan.rect(i).y - seen.y));
            // While the wheel makes the pictures bigger, the one under the pointer counts.
            let hand = self.hot.get().filter(|_| self.hands.zooms.get());
            let focus = hand.or(self.chosen.borrow().focus).and_then(|f| shown.find(f)).filter(|i| plan.rect(*i).meets(&seen));
            // At the very top new files have to be seen.
            if seen.x + seen.y < 1.0 {
                None
            } else {
                focus.or_else(|| plan.near(seen.x, seen.y)).and_then(there)
            }
        };
        act();
        self.relayout();
        let Some((id, x, y)) = held else { return };
        let Some(r) = self.shown.borrow().find(id).map(|i| self.plan.borrow().rect(i)) else { return };
        if let Some(a) = self.canvas.across() {
            a.set_value(r.x - x);
        }
        if let Some(a) = self.canvas.down() {
            a.set_value(r.y - y);
        }
    }
    /// How wide a column of the list has to be. Only the longest names are measured.
    fn measure_names(&self) {
        self.measure_fitted();
        if self.look.borrow().view != View::List {
            return;
        }
        let shown = self.shown.borrow();
        let most = self.widest(shown.items.iter().map(|i| self.name_of(i)), 0.0);
        self.list_w.set((most + 50.0 + self.aside()).clamp(140.0, 340.0));
    }
    /// The width of the widest of these texts, which is one of those with the most letters.
    fn widest<'a>(&self, all: impl Iterator<Item = &'a str>, px: f64) -> f64 {
        let mut longest: Vec<&str> = all.collect();
        if longest.len() > 30 {
            longest.select_nth_unstable_by_key(30, |s| std::cmp::Reverse(s.len()));
            longest.truncate(30);
        }
        longest.iter().map(|s| f64::from(paint::line(&self.canvas, s, px, -1.0, gtk::pango::EllipsizeMode::None).pixel_size().0)).fold(0.0, f64::max)
    }
    fn scrolled(self: &Rc<Self>) {
        if self.field.borrow().is_some() {
            self.canvas.queue_allocate();
        }
        self.point_again();
        self.over_again();
        self.measure_folders();
        self.rows.soon(self);
    }

    // --- how it is shown ---

    fn set_look(self: &Rc<Self>, look: Look) {
        self.take_look(look.clone());
        let at = self.at.borrow().clone();
        prefs::set_look(&at, &look);
    }
    fn take_look(self: &Rc<Self>, look: Look) {
        let old = self.look.replace(look.clone());
        if old == look {
            return;
        }
        self.close_field(false);
        if old.group != look.group {
            self.folded.borrow_mut().clear();
            self.heading.set(None);
        }
        let order = old.order != look.order || old.group != look.group;
        if order && self.state.get() == State::Ready {
            self.arrange();
        }
        if old.view != look.view || old.zoom != look.zoom || old.columns != look.columns {
            self.roll_stop();
            self.keep_place(|| {
                self.made.forget_texts();
                self.measure_names();
            });
        }
        self.measure_folders();
        self.point_again();
        self.rows.soon(self);
        self.canvas.queue_draw();
        self.head.queue_draw();
    }
    fn zoom(self: &Rc<Self>, by: i32) {
        let mut look = self.look.borrow().clone();
        let at = match look.view {
            View::Details => 0,
            View::List => 1,
            View::Icons => 2 + ZOOMS.iter().rposition(|z| *z <= look.zoom).unwrap_or(0) as i32,
        };
        match (at + by).clamp(0, ZOOMS.len() as i32 + 1) {
            0 => look.view = View::Details,
            1 => look.view = View::List,
            n => {
                look.view = View::Icons;
                look.zoom = ZOOMS[n as usize - 2];
            }
        }
        self.set_look(look);
    }
    fn sort(self: &Rc<Self>, by: SortBy) {
        let mut look = self.look.borrow().clone();
        // Dates and sizes are looked at from the newest and the biggest, but the original begins every column upwards.
        look.order.down = look.order.by == by && !look.order.down;
        look.order.by = by;
        self.set_look(look);
    }
    fn set_filter(self: &Rc<Self>, text: &str) {
        if *self.filter.borrow() == text {
            return;
        }
        self.filter.replace(text.into());
        self.update_pill();
        self.arrange();
    }
    fn update_pill(&self) {
        let f = self.filter.borrow();
        self.pill.set_visible(!f.is_empty());
        self.pill.set_text(&f);
    }
    fn fold(self: &Rc<Self>, g: usize) {
        let Some(key) = self.shown.borrow().sections.get(g).map(|s| s.key) else { return };
        {
            let mut all = self.folded.borrow_mut();
            if !all.remove(&key) {
                all.insert(key);
            }
        }
        self.arrange();
    }

    // --- what is chosen ---

    /// What is chosen, from top to bottom.
    fn taken(&self) -> Vec<Item> {
        let (shown, chosen) = (self.shown.borrow(), self.chosen.borrow());
        if chosen.ids.is_empty() {
            vec![]
        } else {
            shown.items.iter().filter(|i| chosen.has(i.id)).cloned().collect()
        }
    }
    fn choose(self: &Rc<Self>, f: impl FnOnce(&mut Chosen, &[Item])) {
        // Somebody does something else: what is still to come is not taken any more.
        self.awaited.take();
        f(&mut self.chosen.borrow_mut(), &self.shown.borrow().items);
        self.chosen_changed();
    }
    fn chosen_changed(self: &Rc<Self>) {
        self.canvas.queue_draw();
        if self.extras.get().boxes {
            self.head.queue_draw();
        }
        self.rows.soon(self);
        self.tell();
    }
    fn expect(self: &Rc<Self>, paths: Vec<PathBuf>) {
        let until = Instant::now() + Duration::from_secs(20);
        self.awaited.replace((paths.iter().map(|p| model::id(p)).collect(), Some(until), true));
        self.find_awaited();
    }
    fn find_awaited(self: &Rc<Self>) {
        let (ids, until, first) = self.awaited.take();
        if ids.is_empty() || until.is_some_and(|u| u < Instant::now()) {
            return;
        }
        let there: HashSet<u64> = self.shown.borrow().items.iter().map(|i| i.id).collect();
        let (found, rest): (Vec<u64>, Vec<u64>) = ids.into_iter().partition(|i| there.contains(i));
        let any = !found.is_empty();
        if any {
            {
                let mut c = self.chosen.borrow_mut();
                if first {
                    c.ids.clear();
                    (c.focus, c.anchor) = (Some(found[0]), Some(found[0]));
                }
                c.ids.extend(&found);
            }
            if first {
                let at = self.shown.borrow().find(found[0]);
                if let Some(i) = at {
                    self.reveal(i, false);
                }
            }
            self.chosen_changed();
        }
        self.awaited.replace((rest, until, first && !any));
    }
    /// The window hears of it once, when everything that happens now has happened, and before it is painted: a slow screen
    /// that fades in the files has no time left after that.
    fn tell(&self) {
        if self.told.replace(true) {
            return;
        }
        let me = self.me.clone();
        glib::source::idle_add_local_full(glib::Priority::HIGH_IDLE, move || {
            let Some(me) = me.upgrade() else { return glib::ControlFlow::Break };
            me.told.set(false);
            let taken = me.taken();
            let bytes = taken.iter().map(|i| if i.e.folder { me.sizes.borrow().get(&i.id).copied().flatten().unwrap_or(0) } else { i.e.size }).sum();
            let n = Count { all: me.shown.borrow().count, chosen: taken.len(), bytes, busy: matches!(me.state.get(), State::Quiet | State::Reading) };
            let all = me.count.borrow().clone();
            all.iter().for_each(|f| f(n));
            glib::ControlFlow::Break
        });
    }
}
/// A trouble in the words of the system.
fn smooth_trouble(e: &std::io::Error) -> String {
    let s = e.to_string();
    s.split(" (os error").next().unwrap_or(&s).into()
}
