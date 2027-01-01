//! The window: the pages on the left, search on top, the tables, menus and keys.
use crate::data::{Meter, Snapshot};
use crate::model::{self, build_rows, keep_order, order, typeahead, BuildCtx, Data, Page, Row, Show, PAGES};
use crate::pages::{self, Body};
use crate::store::{self, Settings};
use crate::sys;
use crate::tray::Tray;
use serde::{Deserialize, Serialize};
use smooth_kit::dialog::Toasts;
use smooth_kit::gtk::{self, gdk, prelude::*};
use smooth_kit::{gio, glib, t, task, tf};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::{Duration, Instant};

mod actions;
mod ask;
mod columns;
mod head;
mod looks;
mod menus;
mod nav;
mod reads;
mod row_actions;
mod signals;
mod table;

use actions::Act;
use table::{Event, Table};

/// The window as its pages see it.
pub trait Host {
    fn window(&self) -> gtk::Window;
    /// The last reading.
    fn snapshot(&self) -> Arc<Snapshot>;
    fn go(&self, page: Page);
    /// A new reading, whatever the time.
    fn refresh(&self);
    /// Shows this process on the page `Details`.
    fn show_process(&self, pid: u32);
    fn toast(&self, text: &str);
}

/// What is remembered of the table of a page.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Kept {
    /// As `order::render` writes it.
    columns: String,
    /// By the number of the column; what is not there has its usual width.
    widths: BTreeMap<String, f32>,
    sort: Option<(usize, bool)>,
}
const TABLES: &str = "tasks-tables.toml";
/// A row that somebody went to can be in the next list. After that a jump would only surprise.
const LIST_COMES: Duration = Duration::from_secs(3);
/// At the start of the session the bar can come later than we do.
const BAR_COMES: Duration = Duration::from_secs(120);

pub(crate) struct App {
    me: Weak<App>,
    w: smooth_kit::Window,
    nav: nav::Nav,
    head: head::Head,
    table: Table,
    scroll: gtk::ScrolledWindow,
    /// Holds the table or one of the other pages.
    stage: gtk::Box,
    toasts: Toasts,
    page: Cell<Page>,
    /// The page before, for the way back.
    before: Cell<Page>,
    bodies: RefCell<HashMap<Page, Rc<dyn Body>>>,
    data: RefCell<Data>,
    expanded: RefCell<HashSet<String>>,
    kept: RefCell<BTreeMap<String, Kept>>,
    settings: RefCell<Settings>,
    meter: RefCell<Option<Meter>>,
    tray: RefCell<Option<Tray>>,
    /// A menu is open: the rows stay where they are.
    menu: Cell<bool>,
    /// What to choose once it is there.
    wanted: RefCell<Option<(String, Instant)>>,
    later: RefCell<Option<glib::SourceId>>,
    /// Counts the readings of lists, so that an old one does not replace a newer one.
    asked: RefCell<HashMap<&'static str, u64>>,
    /// How far back the history goes.
    days: Cell<u32>,
    /// What the desktop was told last, and when.
    noticed: RefCell<Option<(String, Instant)>>,
}

thread_local! {
    static APP: OnceCell<Rc<App>> = const { OnceCell::new() };
}

/// Called each time the program is started, with the arguments of that start: a page to open, or `--tray` from the start of
/// the session, when nobody asked for a window.
pub fn open(app: &gtk::Application, args: Vec<String>, _cwd: std::path::PathBuf) {
    let page = args.iter().find_map(|a| Page::parse(a));
    let quiet = args.iter().any(|a| a == "--tray");
    APP.with(|one| {
        if let Some(a) = one.get() {
            page.into_iter().for_each(|p| a.show_page(p));
            if !quiet {
                a.show();
            }
            return;
        }
        let a = App::new(app, page);
        if quiet {
            a.start_hidden()
        } else {
            a.show()
        }
        let _ = one.set(a);
    });
}

impl App {
    fn new(app: &gtk::Application, page: Option<Page>) -> Rc<App> {
        smooth_kit::theme::add_css(looks::sheet);
        let w = smooth_kit::Window::new(
            app,
            "tasks",
            t!("Диспетчер задач", "Task Manager", ar: "إدارة المهام", ja: "タスク マネージャー", pt: "Gerenciador de Tarefas", zh: "任务管理器", es: "Administrador de tareas", de: "Task-Manager", fr: "Gestionnaire des tâches", tr: "Görev Yöneticisi", tw: "工作管理員", uk: "Диспетчер завдань", pl: "Menedżer zadań"),
            "pulse_square",
            1200,
            790,
        );
        w.win.set_size_request(720, 480);
        let settings = store::settings();
        let start = if settings.start_page.is_empty() { &settings.last_page } else { &settings.start_page };
        let page = page.or_else(|| Page::parse(start)).unwrap_or_default();
        let a = Rc::new_cyclic(|me: &Weak<App>| {
            let (go, turned) = (me.clone(), |wide| store::change(|s| s.nav_wide = wide));
            let nav = nav::Nav::new(settings.nav_wide, move |p| go.upgrade().iter().for_each(|a| a.show_page(p)), turned);
            let table = Table::default();
            let scroll = gtk::ScrolledWindow::builder().child(&table).build();
            let stage = gtk::Box::builder().hexpand(true).vexpand(true).overflow(gtk::Overflow::Hidden).build();
            let head = head::Head::new();
            let right = gtk::Box::new(gtk::Orientation::Vertical, 0);
            right.append(&head.frame);
            right.append(&stage);
            let whole = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            whole.append(&nav);
            whole.append(&right);
            let toasts = Toasts::new(&whole);
            w.set_body(&toasts.over);
            App {
                me: me.clone(),
                w,
                nav,
                head,
                table,
                scroll,
                stage,
                toasts,
                page: Cell::new(page),
                before: Cell::new(page),
                bodies: RefCell::default(),
                data: RefCell::default(),
                expanded: RefCell::default(),
                kept: RefCell::new(smooth_kit::store::load(TABLES)),
                settings: RefCell::new(settings),
                meter: RefCell::default(),
                tray: RefCell::default(),
                menu: Cell::default(),
                wanted: RefCell::default(),
                later: RefCell::default(),
                asked: RefCell::default(),
                days: Cell::new(30),
                noticed: RefCell::default(),
            }
        });
        a.listen();
        // A click on a notice.
        let me = Rc::downgrade(&a);
        app.connect_activate(move |_| me.upgrade().iter().for_each(|a| a.show()));
        let me = Rc::downgrade(&a);
        signals::on_end(move || {
            if let Some(a) = me.upgrade() {
                a.leave();
            }
        });
        a.apply_settings();
        a.enter(page);
        a
    }
    fn rc(&self) -> Rc<App> {
        self.me.upgrade().expect("it is in use")
    }

    fn listen(self: &Rc<Self>) {
        let me = Rc::downgrade(self);
        self.table.on(move |e| {
            if let Some(a) = me.upgrade() {
                a.told(e);
            }
        });
        let me = Rc::downgrade(self);
        self.head.search.connect_changed(move |_| me.upgrade().iter().for_each(|a| a.searched()));
        let me = Rc::downgrade(self);
        self.head.on_press(move |act, b| me.upgrade().iter().for_each(|a| if act == Act::More { a.open_more(b) } else { a.act(act.clone()) }));
        let me = Rc::downgrade(self);
        store::on_change(move |s| {
            if let Some(a) = me.upgrade() {
                let every = a.settings.replace(s.clone()).every;
                a.apply_settings();
                if every != s.every {
                    a.meter.borrow().iter().for_each(|m| m.set_every(s.every));
                }
                a.rebuild();
            }
        });

        // Before the widgets have them: these mean the same everywhere.
        let keys = gtk::EventControllerKey::builder().propagation_phase(gtk::PropagationPhase::Capture).build();
        let me = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, k, _, m| if me.upgrade().is_some_and(|a| a.window_key(k, m)) { glib::Propagation::Stop } else { glib::Propagation::Proceed });
        self.w.win.add_controller(keys);
        let keys = gtk::EventControllerKey::new();
        let me = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, k, _, m| if me.upgrade().is_some_and(|a| a.list_key(k, m)) { glib::Propagation::Stop } else { glib::Propagation::Proceed });
        self.table.add_controller(keys);
        let keys = gtk::EventControllerKey::builder().propagation_phase(gtk::PropagationPhase::Capture).build();
        let me = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, k, _, _| if me.upgrade().is_some_and(|a| a.search_key(k)) { glib::Propagation::Stop } else { glib::Propagation::Proceed });
        self.head.search.add_controller(keys);

        let me = Rc::downgrade(self);
        self.w.win.connect_close_request(move |w| {
            let Some(a) = me.upgrade() else { return glib::Propagation::Proceed };
            if a.in_tray() {
                w.set_visible(false);
                return glib::Propagation::Stop;
            }
            a.quit();
            glib::Propagation::Proceed
        });
        // Covered, on another workspace or minimized: nobody sees it.
        let me = Rc::downgrade(self);
        self.w.win.connect_suspended_notify(move |_| me.upgrade().iter().for_each(|a| a.rest()));
        let me = Rc::downgrade(self);
        self.w.win.connect_visible_notify(move |_| me.upgrade().iter().for_each(|a| a.rest()));
        let me = Rc::downgrade(self);
        self.w.win.connect_realize(move |w| {
            let me = me.clone();
            if let Some(s) = w.surface() {
                // Once it has its new size.
                s.connect_layout(move |_, _, _| {
                    let me = me.clone();
                    glib::idle_add_local_once(move || me.upgrade().iter().for_each(|a| a.fit_head()));
                });
            }
        });
        // On the button of the title bar, which is ours: GNOME tells nobody about a window that is minimized.
        let minimize = self.w.bar.parent().and_then(|b| b.last_child()).and_then(|b| b.first_child()).and_downcast::<gtk::Button>();
        let me = Rc::downgrade(self);
        minimize.iter().for_each(|b| {
            let me = me.clone();
            b.connect_clicked(move |_| me.upgrade().iter().filter(|a| a.in_tray()).for_each(|a| a.w.win.set_visible(false)));
        });
    }

    fn show(&self) {
        if self.meter.borrow().is_none() {
            self.measure();
        }
        let new = !self.w.win.is_visible();
        self.w.win.present();
        // Or GTK takes the first field it finds.
        if new && self.page.get().has_table() {
            self.table.grab_focus();
        }
    }
    /// Somebody who wants no icon gets the window, or it would be there and nobody could tell. With the icon, the bar has a
    /// while to show it.
    fn start_hidden(&self) {
        if self.tray.borrow().is_none() {
            return self.show();
        }
        self.measure();
        self.rest();
        let me = self.me.clone();
        glib::timeout_add_local_once(BAR_COMES, move || {
            if let Some(a) = me.upgrade().filter(|a| !a.w.win.is_visible() && !a.in_tray()) {
                a.leave();
            }
        });
    }
    /// The whole program, window or not.
    fn leave(&self) {
        self.quit();
        self.w.win.destroy();
    }
    fn quit(&self) {
        store::change(|s| s.last_page = self.page.get().listed().id().into());
        self.meter.take();
        self.tray.take();
    }
    /// Nobody sees the window: only what the tray and the history need goes on.
    fn rest(&self) {
        let hidden = self.hidden();
        if let Some(m) = &*self.meter.borrow() {
            m.set_resting(hidden);
            if !hidden {
                m.now();
            }
        }
        if !hidden {
            self.read_lists(true);
        }
    }
    /// A window that hides can be found again there.
    fn in_tray(&self) -> bool {
        self.tray.borrow().as_ref().is_some_and(Tray::shown)
    }
    fn hidden(&self) -> bool {
        !self.w.win.is_visible() || self.w.win.is_suspended()
    }
    fn apply_settings(&self) {
        let s = self.settings.borrow().clone();
        self.data.borrow_mut().show = Show { sections: s.sections, kernel: s.kernel_processes, suspicious: s.suspicious, net_bytes: s.net_bytes };
        if !s.tray {
            self.tray.take();
        } else if self.tray.borrow().is_none() {
            let (open, quit) = (self.me.clone(), self.me.clone());
            let tray = Tray::new(
                move || open.upgrade().iter().for_each(|a| a.show()),
                move || {
                    // Not while the icon is still telling of the click.
                    let quit = quit.clone();
                    glib::idle_add_local_once(move || quit.upgrade().iter().for_each(|a| a.leave()));
                },
            );
            *self.tray.borrow_mut() = tray;
        }
    }

    /// The page as it has to be, whatever there was.
    fn enter(&self, page: Page) {
        self.page.set(page);
        self.nav.set_page(page);
        self.head.set_page(page);
        while let Some(c) = self.stage.first_child() {
            self.stage.remove(&c);
        }
        let shown: gtk::Widget = if page.has_table() {
            self.head.set_tools(&self.buttons(page));
            self.scroll.clone().upcast()
        } else {
            let body = self.body(page);
            self.head.tools(body.tools());
            body.update(&self.data.borrow().snap.clone());
            body.widget()
        };
        shown.set_hexpand(true);
        shown.set_vexpand(true);
        shown.remove_css_class("come");
        self.stage.append(&shown);
        shown.add_css_class("come");
        self.read_lists(true);
        // First this, for the rows can come with one that is to be seen.
        self.table.to_top();
        self.rebuild_anew();
        self.fit_head();
        if page.has_table() {
            self.table.grab_focus();
        } else {
            self.body(page).first().grab_focus();
        }
    }
    fn body(&self, page: Page) -> Rc<dyn Body> {
        if let Some(b) = self.bodies.borrow().get(&page) {
            return b.clone();
        }
        let make: pages::Make = match page {
            Page::Performance => pages::performance::new,
            Page::Boost => pages::boost::new,
            _ => pages::settings::new,
        };
        let b = make(self.rc());
        self.bodies.borrow_mut().insert(page, b.clone());
        b
    }
    fn show_page(&self, page: Page) {
        if self.page.get() == page {
            return;
        }
        self.before.set(self.page.get());
        self.table.choose([]);
        // Silently: the page it was for is gone.
        self.page.set(page);
        self.head.search.set_text("");
        self.enter(page);
        store::change(|s| s.last_page = page.listed().id().into());
    }

    fn kept(&self, page: Page) -> Kept {
        self.kept.borrow().get(page.id()).cloned().unwrap_or_default()
    }
    fn keep(&self, page: Page, f: impl FnOnce(&mut Kept)) {
        f(self.kept.borrow_mut().entry(page.id().into()).or_default());
        smooth_kit::store::save(TABLES, &*self.kept.borrow());
    }
    fn sort(&self) -> (usize, bool) {
        let p = self.page.get();
        self.kept.borrow().get(p.id()).and_then(|k| k.sort).filter(|s| s.0 < model::columns(p).len()).unwrap_or_else(|| model::default_sort(p))
    }

    /// The rows from what is known now.
    fn rebuild(&self) {
        self.build(false);
    }
    /// The same, but in the order that is right now, wherever the pointer is. What is chosen stays chosen.
    fn rebuild_anew(&self) {
        self.build(true);
    }
    fn build(&self, anew: bool) {
        let page = self.page.get();
        if !page.has_table() {
            return;
        }
        let search = self.head.search.text().to_string();
        let sort = self.sort();
        let (mut rows, cols, read) = {
            let d = self.data.borrow();
            let rows = build_rows(&d, &BuildCtx { page, search: &search, expanded: &self.expanded.borrow(), sort });
            let read = match page {
                Page::Services => d.services.is_some(),
                Page::Startup => d.startup.is_some(),
                Page::History => d.history.is_some(),
                Page::Minutes => d.minutes.is_some(),
                Page::Rules => true,
                _ => d.snap.number > 0,
            };
            (rows, self.shown_columns(&d, page), read)
        };
        // Only while somebody points at the rows or has their menu open. The numbers go on in their places.
        let still = !anew && (self.table.held() || self.menu.get());
        if still {
            rows = keep_order(rows, &self.table.keys());
        }
        let empty = model::empty_text(read, &search);
        self.table.set_view(table::View { page, cols, rows, sort, search, empty }, still);
        let wanted = self.wanted.take();
        if let Some((k, since)) = wanted {
            if self.table.keys().contains(&k) {
                self.table.choose([k]);
            } else if since.elapsed() < LIST_COMES {
                *self.wanted.borrow_mut() = Some((k, since));
            }
        }
        self.update_buttons();
    }

    fn told(&self, e: Event) {
        match e {
            Event::Chosen => self.update_buttons(),
            Event::Toggle(k) => self.toggle(&k),
            Event::Sort(i) => self.sort_by(i),
            Event::Width(i, w) => {
                self.kept.borrow_mut().entry(self.page.get().id().into()).or_default().widths.insert(i.to_string(), w);
            }
            Event::WidthDone => self.keep(self.page.get(), |_| {}),
            Event::Move(from, gap) => self.move_column(from, gap),
            Event::Menu(x, y) => self.open_menu(&self.table, x, y, self.row_menu()),
            Event::HeadMenu(x, y) => self.open_menu(&self.table, x, y, self.head_menu()),
            Event::Left => self.left(),
        }
    }
    /// The list goes back to its place and its order, but not when the pointer only crosses over to a menu or back from it.
    fn left(&self) {
        let me = self.me.clone();
        glib::timeout_add_local_once(Duration::from_millis(60), move || {
            if let Some(a) = me.upgrade().filter(|a| !a.menu.get() && !a.table.held()) {
                a.table.slide_back();
                a.rebuild();
            }
        });
    }
    fn toggle(&self, key: &str) {
        {
            let mut e = self.expanded.borrow_mut();
            if !e.remove(key) {
                e.insert(key.into());
            }
        }
        self.rebuild();
    }

    /// A little after the last letter, not for each.
    fn searched(&self) {
        self.head.searching();
        let me = self.me.clone();
        let id = glib::timeout_add_local_once(Duration::from_millis(40), move || {
            if let Some(a) = me.upgrade() {
                a.later.take();
                a.table.to_top();
                a.rebuild_anew();
                // All rows are back: to the one that was found.
                if a.head.search.text().is_empty() {
                    a.table.show_cursor();
                }
            }
        });
        if let Some(old) = self.later.replace(Some(id)) {
            old.remove();
        }
    }
    fn window_key(&self, k: gdk::Key, m: gdk::ModifierType) -> bool {
        use gdk::Key;
        let (ctrl, shift) = (m.contains(gdk::ModifierType::CONTROL_MASK), m.contains(gdk::ModifierType::SHIFT_MASK));
        match k {
            Key::Tab | Key::ISO_Left_Tab | Key::KP_Tab if ctrl => self.show_page(self.page.get().next(shift)),
            Key::Page_Down if ctrl => self.show_page(self.page.get().next(false)),
            Key::Page_Up if ctrl => self.show_page(self.page.get().next(true)),
            Key::f | Key::F if ctrl && self.page.get().has_table() => {
                self.head.search.grab_focus();
            }
            Key::n | Key::N if ctrl => self.act(Act::Run),
            Key::w | Key::W if ctrl => self.w.win.close(),
            Key::F5 => self.act(Act::Refresh),
            _ if ctrl && !shift => match k.to_unicode().and_then(|c| c.to_digit(10)).filter(|d| *d > 0) {
                Some(d) => self.show_page(PAGES[d as usize - 1].0),
                None => return false,
            },
            _ => return false,
        }
        true
    }
    /// What the table does not take itself.
    fn list_key(&self, k: gdk::Key, m: gdk::ModifierType) -> bool {
        use gdk::{Key, ModifierType as M};
        let (ctrl, shift, alt) = (m.contains(M::CONTROL_MASK), m.contains(M::SHIFT_MASK), m.contains(M::ALT_MASK));
        match k {
            Key::c | Key::C if ctrl => self.act(Act::CopyRows),
            Key::Delete | Key::KP_Delete => match self.page.get() {
                Page::Processes | Page::Users | Page::Details => self.act(if shift { Act::EndNow } else { Act::End }),
                Page::Rules => self.act(Act::RuleDelete),
                _ => return false,
            },
            Key::Return | Key::KP_Enter if alt => self.act(Act::Properties),
            _ if ctrl || alt || m.contains(M::SUPER_MASK) => return false,
            _ => {
                let c = match k {
                    Key::BackSpace => '\u{8}',
                    Key::Escape => '\u{1b}',
                    _ => match k.to_unicode() {
                        Some(c) => c,
                        None => return false,
                    },
                };
                let Some(text) = typeahead::typed(&self.head.search.text(), c) else { return false };
                self.head.search.set_text(&text);
            }
        }
        true
    }
    fn search_key(&self, k: gdk::Key) -> bool {
        use gdk::Key;
        match k {
            Key::Escape if !self.head.search.text().is_empty() => self.head.search.set_text(""),
            Key::Escape => {
                self.table.grab_focus();
            }
            Key::Return | Key::KP_Enter | Key::Down => {
                if let Some(id) = self.later.take() {
                    id.remove();
                    self.rebuild_anew();
                }
                self.table.grab_focus();
                if self.table.chosen().is_empty() {
                    self.table.choose_first();
                }
            }
            _ => return false,
        }
        true
    }
    fn fit_head(&self) {
        self.head.fit();
    }
    /// The process on the page with all about it.
    fn go_details(&self, pid: u32) {
        *self.wanted.borrow_mut() = Some((pid.to_string(), Instant::now()));
        if self.page.get() == Page::Details {
            self.head.search.set_text("");
            self.rebuild();
        } else {
            self.show_page(Page::Details);
        }
    }
}
impl Host for App {
    fn window(&self) -> gtk::Window {
        self.w.win.clone().upcast()
    }
    fn snapshot(&self) -> Arc<Snapshot> {
        self.data.borrow().snap.clone()
    }
    fn go(&self, page: Page) {
        self.show_page(page)
    }
    fn refresh(&self) {
        self.act(Act::Refresh)
    }
    fn show_process(&self, pid: u32) {
        self.go_details(pid)
    }
    fn toast(&self, text: &str) {
        self.toasts.toast(text)
    }
}
