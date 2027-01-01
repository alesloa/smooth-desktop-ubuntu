//! Menus. A menu is a list of rows, and a row that is chosen gives back the command it was made with.
use crate::icon;
use gtk::prelude::*;
use gtk::{gdk, glib};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

/// How long the pointer rests on a row before its rows open, and how long it may cross others on its way there.
const REST: Duration = Duration::from_millis(180);

pub enum Row<C> {
    Item(Item<C>),
    Line,
    /// A word above a group.
    Head(String),
    /// Signs side by side, such as cut, copy and delete at the top.
    Bar(Vec<Item<C>>),
}
pub struct Item<C> {
    pub text: String,
    /// An icon of `icons.txt`.
    pub sign: Option<&'static str>,
    /// In place of it: the icon of an app, or a picture.
    pub picture: Option<gdk::Paintable>,
    /// The keys that do the same, as they are written there: `Ctrl+C`.
    pub keys: String,
    pub enabled: bool,
    pub checked: Option<bool>,
    pub danger: bool,
    pub sub: Vec<Row<C>>,
    pub cmd: Option<C>,
}
impl<C> Item<C> {
    pub fn new(text: impl Into<String>, cmd: C) -> Item<C> {
        Item { text: text.into(), sign: None, picture: None, keys: String::new(), enabled: true, checked: None, danger: false, sub: vec![], cmd: Some(cmd) }
    }
    /// A row that opens more rows beside it.
    pub fn more(text: impl Into<String>, sub: Vec<Row<C>>) -> Item<C> {
        Item { text: text.into(), sign: None, picture: None, keys: String::new(), enabled: !sub.is_empty(), checked: None, danger: false, sub, cmd: None }
    }
    pub fn sign(mut self, name: &'static str) -> Self {
        self.sign = Some(name);
        self
    }
    pub fn picture(mut self, p: Option<gdk::Paintable>) -> Self {
        self.picture = p;
        self
    }
    pub fn keys(mut self, k: impl Into<String>) -> Self {
        self.keys = k.into();
        self
    }
    pub fn enabled(mut self, on: bool) -> Self {
        self.enabled = on;
        self
    }
    pub fn checked(mut self, on: bool) -> Self {
        self.checked = Some(on);
        self
    }
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
}
impl<C> From<Item<C>> for Row<C> {
    fn from(i: Item<C>) -> Row<C> {
        Row::Item(i)
    }
}

/// Opens the menu with its corner at a point of `on`. It goes away by itself when a row is chosen, on Escape and on a click elsewhere.
pub fn show<C: Clone + 'static>(on: &impl IsA<gtk::Widget>, x: f64, y: f64, rows: Vec<Row<C>>, pick: impl Fn(C) + 'static) -> gtk::Popover {
    // To the right of the point and down from it. A menu that is opened this way may slide up where the screen ends; one that
    // opens below its point may only turn over, and is not shown at all when there is too little room above as well.
    let pop = gtk::Popover::builder().has_arrow(false).valign(gtk::Align::Start).position(gtk::PositionType::Right).build();
    let focus = on.root().and_then(|r| r.focus());
    pop.add_css_class("smooth");
    pop.set_parent(on);
    pop.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
    let all = pop.downgrade();
    let pick: Rc<dyn Fn(C)> = Rc::new(move |c| {
        if let Some(p) = all.upgrade() {
            p.popdown();
        }
        pick(c)
    });
    pop.set_child(Some(&fill(rows, &pick)));
    // The hint of a button would lie on top of the menu. It is off already if the menu before has not quite gone.
    let (hint, at) = (on.has_tooltip() || on.tooltip_text().is_some(), on.downgrade());
    on.set_has_tooltip(false);
    pop.connect_closed(move |_| {
        at.upgrade().iter().for_each(|w| w.set_has_tooltip(hint));
        // Back to where it was. The system would take the first button of the window.
        if let Some(f) = focus.as_ref().filter(|f| f.is_mapped()) {
            f.grab_focus();
        }
    });
    until_closed(&pop, on);
    pop.popup();
    pop
}
/// Takes a menu off `on` when it has closed, or when `on` ends first. With a menu still on it, what is left of `on` would be used
/// after its end.
pub fn until_closed(pop: &gtk::Popover, on: &impl IsA<gtk::Widget>) {
    let leave = |p: &gtk::Popover| {
        if p.parent().is_some() {
            p.unparent()
        }
    };
    let menu = pop.downgrade();
    let end = Cell::new(Some(on.connect_destroy(move |_| menu.upgrade().iter().for_each(leave))));
    let on = on.upcast_ref::<gtk::Widget>().downgrade();
    pop.connect_closed(move |p| {
        // What was chosen may take `on` out of the window at once. It stays until the menu has left it.
        let (p, on, end) = (p.clone(), on.upgrade(), end.take());
        // Not in the signal itself: the row that was chosen is still at work.
        glib::idle_add_local_once(move || {
            leave(&p);
            if let (Some(on), Some(end)) = (on, end) {
                on.disconnect(end);
            }
        });
    });
}

/// The one menu that is open beside a list of rows, and the one that will be in a moment.
#[derive(Default)]
struct Beside {
    open: RefCell<Option<gtk::Popover>>,
    wait: RefCell<Option<glib::SourceId>>,
}
impl Beside {
    fn stay(&self) {
        if let Some(w) = self.wait.take() {
            w.remove();
        }
    }
    fn set(&self, next: Option<gtk::Popover>) {
        self.stay();
        if *self.open.borrow() == next {
            return;
        }
        if let Some(old) = self.open.replace(next.clone()) {
            old.popdown();
        }
        if let Some(n) = next {
            n.popup();
        }
    }
    fn soon(self: &Rc<Self>, next: Option<gtk::Popover>) {
        self.stay();
        if *self.open.borrow() == next {
            return;
        }
        let me = self.clone();
        let w = glib::timeout_add_local_once(REST, move || {
            me.wait.take();
            me.set(next);
        });
        self.wait.replace(Some(w));
    }
}

fn fill<C: Clone + 'static>(rows: Vec<Row<C>>, pick: &Rc<dyn Fn(C)>) -> gtk::Box {
    let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let beside = Rc::new(Beside::default());
    let b = beside.clone();
    list.connect_unrealize(move |_| b.stay());
    for r in rows {
        match r {
            Row::Line => {
                let l = gtk::Box::builder().margin_top(4).margin_bottom(4).margin_start(8).margin_end(8).build();
                l.add_css_class("line");
                list.append(&l);
            }
            Row::Head(t) => {
                let l = gtk::Label::builder().label(&t).xalign(0.0).margin_start(10).margin_top(6).margin_bottom(2).build();
                l.add_css_class("dim");
                list.append(&l);
            }
            Row::Bar(items) => {
                let b = gtk::Box::builder().homogeneous(true).build();
                for i in items {
                    let one = icon::button(i.sign.unwrap_or("circle"), &i.text);
                    one.set_sensitive(i.enabled);
                    let pick = pick.clone();
                    one.connect_clicked(move |_| i.cmd.clone().into_iter().for_each(|c| pick(c)));
                    b.append(&one);
                }
                list.append(&b);
            }
            Row::Item(i) => list.append(&row(i, pick, &beside)),
        }
    }
    let (keys, rows) = (gtk::EventControllerKey::new(), list.downgrade());
    keys.connect_key_pressed(move |_, k, _, _| {
        let last = match k {
            gdk::Key::Home | gdk::Key::KP_Home => false,
            gdk::Key::End | gdk::Key::KP_End => true,
            _ => return glib::Propagation::Proceed,
        };
        rows.upgrade().inspect(|r| _ = outermost(r, last));
        glib::Propagation::Stop
    });
    list.add_controller(keys);
    list
}
/// Give the keyboard to the first row that can be chosen, or to the last one.
fn outermost(rows: &gtk::Box, last: bool) -> bool {
    let mut next = if last { rows.last_child() } else { rows.first_child() };
    while let Some(w) = next {
        if w.downcast_ref::<gtk::Box>().map_or_else(|| w.grab_focus(), |b| outermost(b, last)) {
            return true;
        }
        next = if last { w.prev_sibling() } else { w.next_sibling() };
    }
    false
}
fn row<C: Clone + 'static>(i: Item<C>, pick: &Rc<dyn Fn(C)>, beside: &Rc<Beside>) -> gtk::Button {
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    let first: gtk::Widget = match (&i.picture, i.sign, i.checked) {
        (Some(p), ..) => gtk::Image::builder().paintable(p).pixel_size(16).build().upcast(),
        (_, _, Some(true)) => icon::label("checkmark", 16).upcast(),
        (_, Some(s), _) => icon::label(s, 16).upcast(),
        _ => gtk::Box::new(gtk::Orientation::Horizontal, 0).upcast(),
    };
    first.set_size_request(16, -1);
    line.append(&first);
    line.append(&gtk::Label::builder().label(&i.text).xalign(0.0).hexpand(true).build());
    if !i.keys.is_empty() {
        let k = gtk::Label::builder().label(&i.keys).margin_start(24).build();
        k.add_css_class("dim");
        line.append(&k);
    }
    let b = gtk::Button::builder().child(&line).sensitive(i.enabled).build();
    b.add_css_class("row");
    if i.danger {
        b.add_css_class("danger");
    }
    let over = gtk::EventControllerMotion::new();
    if i.sub.is_empty() {
        let pick = pick.clone();
        b.connect_clicked(move |_| i.cmd.clone().into_iter().for_each(|c| pick(c)));
        let beside = beside.clone();
        over.connect_enter(move |_, _, _| beside.soon(None));
    } else {
        line.append(&icon::label("chevron_right", 12));
        let rows = fill(i.sub, pick);
        let side = gtk::Popover::builder().has_arrow(false).position(gtk::PositionType::Right).autohide(false).child(&rows).build();
        side.add_css_class("smooth");
        side.set_parent(&b);
        let (s, o) = (side.clone(), beside.clone());
        over.connect_enter(move |_, _, _| o.soon(Some(s.clone())));
        // Once the pointer is in there, the rows it crossed do not matter.
        let (inside, o) = (gtk::EventControllerMotion::new(), beside.clone());
        inside.connect_enter(move |_, _, _| o.stay());
        rows.add_controller(inside);
        let (s, o) = (side.clone(), beside.clone());
        b.connect_clicked(move |_| o.set(Some(s.clone())));
        let (keys, s, o) = (gtk::EventControllerKey::new(), side.clone(), beside.clone());
        keys.connect_key_pressed(move |_, k, _, _| {
            if k != gdk::Key::Right {
                return glib::Propagation::Proceed;
            }
            o.set(Some(s.clone()));
            s.child_focus(gtk::DirectionType::TabForward);
            glib::Propagation::Stop
        });
        b.add_controller(keys);
        let (keys, o, back) = (gtk::EventControllerKey::new(), beside.clone(), b.downgrade());
        keys.connect_key_pressed(move |_, k, _, _| {
            if k != gdk::Key::Left {
                return glib::Propagation::Proceed;
            }
            o.set(None);
            back.upgrade().inspect(|b| _ = b.grab_focus());
            glib::Propagation::Stop
        });
        rows.add_controller(keys);
        b.connect_destroy(move |_| side.unparent());
    }
    b.add_controller(over);
    b
}
