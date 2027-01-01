//! One side of the window: tabs, buttons, address, the files and the line below them.
use super::address::{self, Address};
use super::panes::Panes;
use super::seat::Seat;
use super::strip::Strip;
use super::tools::{Can, Tools};
use super::trail::Trail;
use super::{names, Win};
use crate::view::{Count, FolderView};
use crate::{pages, Host};
use smooth_fs::{clip, prefs, Location};
use smooth_kit::gtk::{self, prelude::*};
use smooth_kit::{fmt, task, theme};
use std::cell::{Cell, OnceCell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};

pub struct Tab {
    pub id: u64,
    pub at: RefCell<Location>,
    pub trail: RefCell<Trail>,
    pub root: gtk::Box,
    pub view: OnceCell<FolderView>,
    page: RefCell<Option<gtk::Widget>>,
    pub count: Cell<Count>,
    /// The place a search began in.
    pub under: RefCell<Option<Location>>,
    /// Opened behind the others: read when it is looked at.
    pub later: RefCell<Option<Vec<PathBuf>>>,
    pub seat: Rc<Seat>,
}
thread_local!(static IDS: Cell<u64> = const { Cell::new(1) });
impl Tab {
    pub fn new(at: Location, trail: Trail, select: Vec<PathBuf>) -> Rc<Tab> {
        let id = IDS.replace(IDS.get() + 1);
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let seat = Rc::new(Seat::default());
        let tab = Rc::new(Tab {
            id,
            at: RefCell::new(at),
            trail: RefCell::new(trail),
            root,
            view: OnceCell::new(),
            page: RefCell::default(),
            count: Cell::default(),
            under: RefCell::default(),
            later: RefCell::new(Some(select)),
            seat,
        });
        tab.seat.of(&tab);
        tab
    }
    pub fn place(&self) -> Location {
        self.at.borrow().clone()
    }
    /// The files, if it shows some.
    pub fn files(&self) -> Option<&FolderView> {
        self.view.get().filter(|_| self.page.borrow().is_none())
    }
}

pub struct Half {
    pub root: gtk::Box,
    /// The side pane, the files, the details.
    pub middle: Rc<Panes>,
    stack: gtk::Stack,
    pub strip: Rc<Strip>,
    pub tools: Rc<Tools>,
    pub address: Rc<Address>,
    status: gtk::Label,
    pub tabs: RefCell<Vec<Rc<Tab>>>,
    pub active: Cell<usize>,
    win: Weak<Win>,
}

impl Half {
    pub fn new(win: &Weak<Win>) -> Rc<Half> {
        theme::add_css(|p| {
            format!(".smooth .status {{ font-size: 12px; color: {}; padding: 0 14px; min-height: 25px; }}\n.smooth button.tool.on {{ color: {}; }}\n", theme::css(p.dim), theme::css(p.accent))
        });
        Rc::new_cyclic(|me: &Weak<Half>| {
            let seat = Rc::new(Seat::default());
            seat.at(win, me);
            let host: &Rc<dyn Host> = &(seat as Rc<dyn Host>);
            let strip = Strip::new(
                {
                    let (win, me) = (win.clone(), me.clone());
                    move |a| {
                        let (win, me) = (win.clone(), me.clone());
                        // A tab that is closed is still in the middle of its own click.
                        smooth_kit::glib::idle_add_local_once(move || {
                            if let Some((w, m)) = win.upgrade().zip(me.upgrade()) {
                                w.strip(&m, a)
                            }
                        });
                    }
                },
                {
                    let me = me.clone();
                    move |id| me.upgrade()?.act(id).map(|t| (t.seat.clone() as Rc<dyn Host>, t.place()))
                },
            );
            let address = Address::new(host, {
                let (win, me) = (win.clone(), me.clone());
                move |a| {
                    if let Some((w, m)) = win.upgrade().zip(me.upgrade()) {
                        w.address(&m, a)
                    }
                }
            });
            let tools = Tools::new(host, address.clone());
            for (b, back) in [(&tools.back, true), (&tools.forward, false)] {
                let click = gtk::GestureClick::builder().button(3).build();
                let (win, me) = (win.clone(), me.clone());
                click.connect_pressed(move |g, _, _, _| {
                    if let (Some((w, m)), Some(on)) = (win.upgrade().zip(me.upgrade()), g.widget()) {
                        w.trail_menu(&m, &on, back)
                    }
                });
                b.add_controller(click);
            }
            let stack = gtk::Stack::builder().hexpand(true).vexpand(true).hhomogeneous(false).vhomogeneous(false).build();
            stack.add_css_class("list");
            let middle = Panes::new(&stack, host);
            let status = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).build();
            status.add_css_class("status");
            let root = gtk::Box::builder().orientation(gtk::Orientation::Vertical).hexpand(true).vexpand(true).build();
            root.append(&strip.root);
            root.append(&tools.root);
            root.append(&line());
            root.append(&middle.root);
            root.append(&line());
            root.append(&status);
            let click = gtk::GestureClick::builder().button(0).propagation_phase(gtk::PropagationPhase::Capture).build();
            click.connect_pressed({
                let (win, me) = (win.clone(), me.clone());
                move |_, _, _, _| {
                    if let Some((w, m)) = win.upgrade().zip(me.upgrade()) {
                        w.to_front(&m)
                    }
                }
            });
            root.add_controller(click);
            Half { root, middle, stack, strip, tools, address, status, tabs: RefCell::default(), active: Cell::new(0), win: win.clone() }
        })
    }
    pub fn tab(&self) -> Option<Rc<Tab>> {
        self.tabs.borrow().get(self.active.get()).cloned()
    }
    pub fn index(&self, id: u64) -> Option<usize> {
        self.tabs.borrow().iter().position(|t| t.id == id)
    }
    /// Puts a tab in. Its files are read when it is in front for the first time.
    pub fn insert(self: &Rc<Self>, at: usize, tab: Rc<Tab>, front: bool) {
        let n = self.tabs.borrow().len();
        let at = at.min(n);
        self.stack.add_child(&tab.root);
        tab.seat.at(&self.win, &Rc::downgrade(self));
        self.tabs.borrow_mut().insert(at, tab);
        if front || n == 0 {
            self.pick(at);
        } else {
            self.active.set(self.active.get() + usize::from(at <= self.active.get()));
            self.names();
        }
    }
    /// Takes one out, and shows the one that comes after it.
    pub fn remove(self: &Rc<Self>, id: u64) -> Option<(usize, Rc<Tab>)> {
        let i = self.index(id)?;
        let tab = self.tabs.borrow_mut().remove(i);
        self.stack.remove(&tab.root);
        let (a, n) = (self.active.get(), self.tabs.borrow().len());
        if n > 0 {
            if a == i {
                self.pick(i.min(n - 1));
            } else {
                self.active.set(a - usize::from(i < a));
                self.names();
            }
        }
        Some((i, tab))
    }
    pub fn pick(self: &Rc<Self>, i: usize) {
        let Some(tab) = self.tabs.borrow().get(i).cloned() else { return };
        self.active.set(i);
        if let Some(select) = tab.later.take() {
            let at = tab.place();
            tab.trail.borrow_mut().visit(at.clone());
            self.load(&tab, &at, select);
        }
        self.stack.set_visible_child(&tab.root);
        self.names();
        self.address.parts();
        self.address.show(&tab.at.borrow());
        self.update();
        if let Some(w) = self.win.upgrade() {
            w.changed(self);
        }
    }
    /// Shows a place in a tab; the trail is the window's job.
    pub fn show(self: &Rc<Self>, tab: &Rc<Tab>, at: &Location, select: Vec<PathBuf>) {
        tab.later.take();
        if !matches!(at, Location::Search(_)) {
            tab.under.take();
        }
        tab.at.replace(at.clone());
        self.load(tab, at, select);
        self.names();
        if self.tab().is_some_and(|t| t.id == tab.id) {
            self.address.show(at);
            self.update();
            if let Some(w) = self.win.upgrade() {
                w.changed(self);
            }
        }
    }
    fn load(self: &Rc<Self>, tab: &Rc<Tab>, at: &Location, select: Vec<PathBuf>) {
        if let Some(p) = tab.page.take() {
            tab.root.remove(&p);
        }
        tab.count.set(Count { busy: true, ..Count::default() });
        if let Some(p) = at.folder() {
            smooth_fs::places::used(p);
        }
        if pages::is(at) {
            if let Some(v) = tab.view.get() {
                v.widget().set_visible(false);
            }
            let p = pages::page(tab.seat.clone(), at);
            p.set_vexpand(true);
            tab.root.append(&p);
            tab.page.replace(Some(p));
            return;
        }
        let view = tab.view.get_or_init(|| {
            let v = FolderView::new(tab.seat.clone());
            v.widget().set_vexpand(true);
            tab.root.append(&v.widget());
            let tab = Rc::downgrade(tab);
            v.on_count(move |c| {
                let Some(tab) = tab.upgrade() else { return };
                tab.count.set(c);
                if let Some((w, half, _)) = tab.seat.find() {
                    w.counted(&half, &tab);
                }
            });
            v
        });
        view.widget().set_visible(true);
        view.show(at, select);
    }
    pub fn focus(&self) {
        let Some(tab) = self.tab() else { return };
        match tab.files() {
            Some(v) => v.focus(),
            None => _ = tab.root.child_focus(gtk::DirectionType::TabForward),
        }
    }
    pub fn names(self: &Rc<Self>) {
        let all: Vec<_> = self
            .tabs
            .borrow()
            .iter()
            .map(|t| {
                let at = t.at.borrow();
                (t.id, at.title(), at.address())
            })
            .collect();
        let lone = all.len() < 2 && self.win.upgrade().is_none_or(|w| w.halves.borrow().len() < 2);
        self.strip.set(&all, self.active.get(), lone);
    }
    /// The line at the foot, and which buttons can be used.
    pub fn update(&self) {
        let Some(tab) = self.tab() else { return };
        let at = tab.place();
        let c = tab.count.get();
        let text = tab.files().map(|_| foot(c)).unwrap_or_default();
        if self.status.text() != text {
            self.status.set_text(&text);
        }
        let archive = matches!(at, Location::Archive { .. });
        let trail = tab.trail.borrow();
        let can = Can {
            back: trail.can(-1) || tab.under.borrow().is_some(),
            forward: trail.can(1),
            up: at.parent().is_some() || matches!(at, Location::Search(_)),
            make: at.folder().is_some(),
            change: c.chosen > 0 && !archive && at != Location::Trash,
            copy: c.chosen > 0,
            paste: clip::has_any(),
            files: tab.files().is_some(),
            details: prefs::settings().details_pane,
        };
        self.tools.set(can, tab.files().map(FolderView::look).unwrap_or_default());
    }
    /// Goes back to the files after the search field or the address.
    pub fn leave(&self, mode: address::Mode) {
        if mode == address::Mode::Filter {
            if let Some(v) = self.tab().as_ref().and_then(|t| t.files()) {
                v.filter("");
            }
        }
        self.address.parts();
        self.focus();
    }
    pub fn act(self: &Rc<Self>, id: u64) -> Option<Rc<Tab>> {
        self.tabs.borrow().get(self.index(id)?).cloned()
    }
}
pub fn line() -> gtk::Box {
    let l = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    l.add_css_class("line");
    l
}
/// Reading what somebody typed can wait for a disk.
pub async fn goal(text: String, base: PathBuf) -> super::trail::Goal {
    task::background(move || super::trail::goal(&text, &base)).await.unwrap_or(super::trail::Goal::Nothing)
}

/// How many there are, and what is chosen. While nothing has come yet, nobody knows that there is nothing.
fn foot(c: Count) -> String {
    match (c.chosen, c.bytes) {
        _ if c.busy && c.all == 0 => String::new(),
        (0, _) => names::items(c.all),
        (n, 0) => format!("{}  ·  {}", names::items(c.all), names::selected(&n.to_string())),
        (n, b) => format!("{}  ·  {}  ·  {}", names::items(c.all), names::selected(&n.to_string()), fmt::size(b)),
    }
}

#[cfg(test)]
mod tests {
    use super::{foot, Count};

    #[test]
    fn a_folder_that_is_still_read_does_not_say_it_is_empty() {
        let of = |all, busy| foot(Count { all, busy, ..Count::default() });
        assert_eq!((of(0, true), of(0, false)), (String::new(), "0 items".into()));
        // The first ones are there, and more are on their way.
        assert_eq!(of(7, true), "7 items");
    }
}
