//! Something that floats over a window without taking the keyboard, and grows out of a point there.
use super::canvas::Grow;
use gtk::prelude::*;
use smooth_kit::anim::Glide;
use smooth_kit::{gdk, glib, gtk};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Room for the shadow of a card.
pub const SHADOW: i32 = 26;

pub struct Pop {
    pub pop: gtk::Popover,
    grow: Grow,
    glide: RefCell<Option<Glide>>,
    done: RefCell<Option<Box<dyn FnOnce()>>>,
    leaving: Cell<bool>,
    /// The point of the window it comes out of.
    from: Cell<(f64, f64)>,
    room: i32,
}
impl Pop {
    pub fn new(on: &gtk::Window, child: &impl IsA<gtk::Widget>, class: &str, room: i32) -> Rc<Pop> {
        let c = child.upcast_ref::<gtk::Widget>();
        c.set_margin_top(room);
        c.set_margin_bottom(room);
        c.set_margin_start(room);
        c.set_margin_end(room);
        let grow = Grow::new(child);
        // Without the keyboard: that stays with the files.
        let pop = gtk::Popover::builder().has_arrow(false).autohide(false).can_focus(false).position(gtk::PositionType::Bottom).child(&grow).build();
        pop.add_css_class("smooth");
        pop.add_css_class("bare");
        pop.add_css_class(class);
        pop.set_parent(on);
        let me = Rc::new(Pop { pop, grow: grow.clone(), glide: RefCell::default(), done: RefCell::default(), leaving: Cell::new(false), from: Cell::default(), room });
        let weak = Rc::downgrade(&me);
        me.glide.replace(Some(Glide::new(&grow, 0.0, move |v| {
            if let Some(p) = weak.upgrade() {
                p.grow.set(v, if p.leaving.get() { 0.96 } else { 0.93 });
                if p.leaving.get() && v <= 0.0 {
                    // Not in the middle of a frame.
                    glib::idle_add_local_once(move || p.gone());
                }
            }
        })));
        grow.set(0.0, 0.93);
        me
    }
    /// The point of the window it grows out of and goes back into.
    pub fn from(&self, x: f64, y: f64) {
        self.from.set((x, y));
    }
    fn aim(&self) {
        let (x, y) = self.from.get();
        let (w, h) = (f64::from(self.grow.width()), f64::from(self.grow.height()));
        let at = self.pop.surface().and_downcast::<gdk::Popup>().map_or((0.0, 0.0), |s| (f64::from(s.position_x()), f64::from(s.position_y())));
        let edge = f64::from(self.room);
        let fit = |v: f64, size: f64| v.clamp(edge, (size - edge).max(edge));
        self.grow.from(fit(x - at.0, w), fit(y - at.1, h));
    }
    pub fn open(self: &Rc<Pop>) {
        self.leaving.set(false);
        self.pop.popup();
        let me = Rc::downgrade(self);
        // Where the system has put it is only known once it is there.
        self.grow.add_tick_callback(move |g, _| {
            if g.height() < 2 {
                return glib::ControlFlow::Continue;
            }
            if let Some(p) = me.upgrade().filter(|p| !p.leaving.get()) {
                p.aim();
                if let Some(g) = &*p.glide.borrow() {
                    g.to(1.0, 140);
                }
            }
            glib::ControlFlow::Break
        });
    }
    pub fn close(self: &Rc<Pop>, done: impl FnOnce() + 'static) {
        if self.leaving.replace(true) {
            return;
        }
        self.done.replace(Some(Box::new(done)));
        self.aim();
        let glide = self.glide.borrow().clone();
        match glide {
            Some(g) if self.pop.is_mapped() && g.value() > 0.0 => g.to(0.0, 105),
            _ => {
                // GTK may be at work on it: when the system closes it, this is called from there.
                let me = self.clone();
                glib::idle_add_local_once(move || me.gone());
            }
        }
    }
    /// Puts its middle there, in the coordinates of the window, and pushes it back where the screen ends. GTK would rather make
    /// it smaller.
    pub fn centre(&self, on: &gtk::Window, (x, y): (f64, f64)) {
        let Some(s) = self.pop.surface().and_downcast::<gdk::Popup>() else { return };
        let (_, w, _, _) = self.pop.measure(gtk::Orientation::Horizontal, -1);
        let (_, h, _, _) = self.pop.measure(gtk::Orientation::Vertical, -1);
        let (dx, dy) = on.surface_transform();
        let at = gdk::Rectangle::new((x + dx).round() as i32, (y + dy).round() as i32, 1, 1);
        let layout = gdk::PopupLayout::new(&at, gdk::Gravity::Center, gdk::Gravity::Center);
        layout.set_anchor_hints(gdk::AnchorHints::SLIDE | gdk::AnchorHints::RESIZE);
        s.present(w.max(1), h.max(1), &layout);
    }
    pub fn leaving(&self) -> bool {
        self.leaving.get()
    }
    /// At once, without a movement.
    pub fn gone(&self) {
        if !self.leaving.get() {
            return;
        }
        if self.pop.parent().is_some() {
            self.pop.popdown();
            self.pop.unparent();
        }
        if let Some(f) = self.done.take() {
            f();
        }
    }
}
impl Drop for Pop {
    fn drop(&mut self) {
        if self.pop.parent().is_some() {
            self.pop.unparent();
        }
    }
}
