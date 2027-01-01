//! What the pointer, the wheel and the keys do.
use super::columns::{self, Spot};
use super::geom::{Go, Hit, Rect};
use super::{model, Band, Inner, State, TitleDrag};
use crate::{menu, Cmd, How};
use smooth_fs::listing::SortBy;
use smooth_fs::prefs::View;
use smooth_kit::gtk::gdk::{Key, ModifierType};
use smooth_kit::gtk::{self, gdk, glib, prelude::*};
use smooth_kit::menu::{Item as Row, Row as MenuRow};
use smooth_kit::{anim, t};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// The wheel, and every other way to scroll: this much of the rest is left after as many milliseconds.
const TAU: f64 = 45.0;
/// How far the pointer moves before a press becomes a drag.
const FAR: f64 = 4.0;
/// A pause after which the next letter begins another name.
const PAUSE: Duration = Duration::from_millis(1000);

/// What happens when the button is let go and nothing was dragged.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Then {
    #[default]
    Nothing,
    /// It was one of many: now it is the only one.
    Only,
    Toggle,
}
#[derive(Clone, Copy, Debug)]
pub struct Press {
    pub x: f64,
    pub y: f64,
    pub button: u32,
    pub keep: bool,
    /// The file under it. Without one a drag draws the band, and so it does on the empty part behind a name.
    pub on: Option<u64>,
    pub band: bool,
    then: Then,
}
#[derive(Default)]
pub struct Hands {
    pub press: Cell<Option<Press>>,
    /// Where the pointer is, `None` outside.
    pub pointer: Cell<Option<(f64, f64)>>,
    /// The wheel is changing the size of the pictures.
    pub zooms: Cell<bool>,
    typed: RefCell<Option<(String, Instant)>>,
    roll: Roll,
    /// How fast it scrolls by itself while something is dragged at the edge, in pixels a second.
    drift: Cell<(f64, f64)>,
    drifting: Cell<bool>,
}
#[derive(Default)]
struct Roll {
    to: Cell<Option<f64>>,
    set: Cell<f64>,
    last: Cell<i64>,
}

impl Inner {
    pub(super) fn connect_hands(self: &Rc<Self>) {
        macro_rules! me {
            (|$me:ident $(, $a:pat_param)*| $body:expr) => {{
                let weak = self.me.clone();
                move |$($a),*| {
                    let Some($me) = weak.upgrade() else { return };
                    $body
                }
            }};
            (|$me:ident $(, $a:pat_param)*| $body:expr, $no:expr) => {{
                let weak = self.me.clone();
                move |$($a),*| {
                    let Some($me) = weak.upgrade() else { return $no };
                    $body
                }
            }};
        }
        let click = gtk::GestureClick::builder().button(0).build();
        click.connect_pressed(me!(|me, g, n, x, y| me.press(g.current_button(), n, x, y, g.current_event_state())));
        click.connect_released(me!(|me, g, _, x, y| me.release(g.current_button(), x, y)));
        self.canvas.add_controller(click);

        let drag = gtk::GestureDrag::builder().button(gdk::BUTTON_PRIMARY).build();
        drag.connect_drag_update(me!(|me, _, dx, dy| me.pull(dx, dy)));
        drag.connect_drag_end(me!(|me, _, _, _| me.band_end()));
        drag.connect_cancel(me!(|me, _, _| me.band_end()));
        self.canvas.add_controller(drag);

        let rest = gtk::GestureLongPress::builder().touch_only(true).build();
        rest.connect_pressed(me!(|me, _, x, y| {
            me.hands.press.set(None);
            me.menu_at(x, y)
        }));
        self.canvas.add_controller(rest);

        let motion = gtk::EventControllerMotion::new();
        motion.connect_motion(me!(|me, _, x, y| {
            me.hands.pointer.set(Some((x, y)));
            me.point_again()
        }));
        motion.connect_leave(me!(|me, _| {
            me.hands.pointer.set(None);
            me.point_again()
        }));
        self.canvas.add_controller(motion);

        let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
        wheel.connect_scroll(me!(|me, c, dx, dy| me.wheel(c, dx, dy), glib::Propagation::Proceed));
        self.canvas.add_controller(wheel);

        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(me!(|me, _, k, _, m| if me.key(k, m) { glib::Propagation::Stop } else { glib::Propagation::Proceed }, glib::Propagation::Proceed));
        self.canvas.add_controller(keys);

        // The titles of the columns.
        let motion = gtk::EventControllerMotion::new();
        motion.connect_motion(me!(|me, _, x, _| me.point_title(Some(x))));
        motion.connect_leave(me!(|me, _| me.point_title(None)));
        self.head.add_controller(motion);
        let click = gtk::GestureClick::builder().button(0).build();
        click.connect_pressed(me!(|me, g, n, x, y| me.press_title(g.current_button(), n, x, y)));
        click.connect_released(me!(|me, _, _, _, _| me.release_title()));
        self.head.add_controller(click);
        let drag = gtk::GestureDrag::new();
        drag.connect_drag_update(me!(|me, _, dx, _| me.pull_title(dx)));
        drag.connect_drag_end(me!(|me, _, _, _| me.release_title()));
        self.head.add_controller(drag);

        let (a, b) = (self.me.clone(), self.me.clone());
        crate::look::hover(&self.canvas, move |x, y| {
            let me = a.upgrade().filter(|me| me.hands.press.get().is_none() && me.band.borrow().is_none())?;
            me.item_at(x, y).and_then(|i| me.shown.borrow().items.get(i).map(|i| (*i.e).clone()))
        });
        // The whole name where it is cut short.
        self.canvas.set_has_tooltip(true);
        self.canvas.connect_query_tooltip(move |_, x, y, _, tip| {
            let Some(me) = b.upgrade().filter(|me| me.hands.press.get().is_none() && me.band.borrow().is_none()) else { return false };
            let Some(i) = me.item_at(x.into(), y.into()) else { return false };
            let Some(item) = me.shown.borrow().items.get(i).cloned() else { return false };
            if !me.is_cut_short(&item) {
                return false;
            }
            let (ox, oy) = me.canvas.offset();
            let c = me.plan.borrow().card(i);
            tip.set_text(Some(me.name_of(&item)));
            tip.set_tip_area(&gdk::Rectangle::new((c.x - ox) as i32, (c.y - oy) as i32, c.w as i32, c.h as i32));
            true
        });
    }

    // --- the pointer ---

    fn inside(&self, x: f64, y: f64) -> (f64, f64) {
        let (ox, oy) = self.canvas.offset();
        (x + ox, y + oy)
    }
    pub(super) fn hit(&self, x: f64, y: f64) -> Hit {
        let (x, y) = self.inside(x, y);
        self.plan.borrow().hit(x, y)
    }
    pub(super) fn item_at(&self, x: f64, y: f64) -> Option<usize> {
        match self.hit(x, y) {
            Hit::Item(i) => Some(i),
            _ => None,
        }
    }
    /// What is under the pointer now: it or the files have moved.
    pub(super) fn point_again(&self) {
        let hit = match self.hands.pointer.get() {
            Some((x, y)) if self.band.borrow().is_none() => self.hit(x, y),
            _ => Hit::Nothing,
        };
        let hot = if let Hit::Item(i) = hit { self.shown.borrow().items.get(i).map(|i| i.id) } else { None };
        let head = if let Hit::Heading(g) = hit { Some(g) } else { None };
        if self.hot.replace(hot) != hot || self.hot_heading.replace(head) != head {
            self.canvas.queue_draw();
        }
    }
    /// The free part of the name column behind the name. A click there is one on the file, but a drag draws the band.
    fn behind_name(&self, x: f64, item: &model::Item) -> bool {
        let look = self.look.borrow();
        if look.view != View::Details {
            return false;
        }
        let widths = self.widths.borrow();
        let Some(k) = look.columns.iter().position(|c| c.0 == SortBy::Name) else { return false };
        let left: f64 = widths.iter().take(k).sum();
        let text = super::paint::line(&self.canvas, self.name_of(item), 0.0, -1.0, gtk::pango::EllipsizeMode::None).pixel_size().0;
        let end = left + self.icon_x(left) + 26.0 + f64::from(text) + 8.0;
        x > end && x < left + widths.get(k).copied().unwrap_or(0.0)
    }
    fn is_cut_short(&self, item: &model::Item) -> bool {
        let (view, zoom) = (self.look.borrow().view, f64::from(self.look.borrow().zoom));
        if view == View::Icons {
            let wide = self.plan.borrow().cw - 12.0 - 4.0;
            let l = super::paint::line(&self.canvas, self.name_of(item), 0.0, wide, gtk::pango::EllipsizeMode::Middle);
            l.set_wrap(gtk::pango::WrapMode::WordChar);
            l.set_height(-2);
            return zoom > 0.0 && l.is_ellipsized();
        }
        let room = match view {
            View::List => self.plan.borrow().cw - 6.0 - 37.0 - self.aside(),
            _ => self.look.borrow().columns.iter().zip(self.widths.borrow().iter()).find(|c| c.0 .0 == SortBy::Name).map_or(0.0, |c| c.1 - 50.0 - self.aside()),
        };
        f64::from(super::paint::line(&self.canvas, self.name_of(item), 0.0, -1.0, gtk::pango::EllipsizeMode::None).pixel_size().0) > room
    }

    fn press(self: &Rc<Self>, button: u32, n: i32, x: f64, y: f64, mods: ModifierType) {
        self.back_to.set(0.0);
        self.canvas.grab_focus();
        self.by_keys.set(false);
        self.roll_stop();
        let (ctrl, shift) = (mods.contains(ModifierType::CONTROL_MASK), mods.contains(ModifierType::SHIFT_MASK));
        let hit = self.hit(x, y);
        let mut press = Press { x, y, button, keep: ctrl || shift, on: None, band: false, then: Then::Nothing };
        self.hands.press.set(None);
        match hit {
            Hit::Heading(g) => {
                if button == gdk::BUTTON_PRIMARY {
                    self.fold(g);
                }
                return;
            }
            Hit::Nothing => {
                // Twice on nothing goes up, as in the original.
                if button == gdk::BUTTON_PRIMARY && n == 2 && !press.keep {
                    return self.host.run(Cmd::Up);
                }
                if !press.keep {
                    self.choose(|c, _| {
                        c.ids.clear();
                        c.anchor = None;
                    });
                }
                press.band = button == gdk::BUTTON_PRIMARY;
            }
            Hit::Item(i) => {
                let Some(item) = self.shown.borrow().items.get(i).cloned() else { return };
                let id = item.id;
                let (inx, iny) = self.inside(x, y);
                if button == gdk::BUTTON_PRIMARY && self.press_box(i, inx, iny) {
                    return;
                }
                let chosen = self.chosen.borrow().has(id);
                press.on = Some(id);
                press.band = button == gdk::BUTTON_PRIMARY && self.behind_name(self.inside(x, y).0, &item);
                if button == gdk::BUTTON_PRIMARY && n == 2 && !press.keep {
                    self.choose(|c, _| c.only(id));
                    if !self.settings.borrow().single_click {
                        self.host.run(Cmd::Open);
                    }
                    return;
                }
                match (button, shift, ctrl) {
                    (gdk::BUTTON_PRIMARY, true, _) => self.choose(|c, items| c.range(items, i, ctrl)),
                    (gdk::BUTTON_PRIMARY, _, true) if chosen => press.then = Then::Toggle,
                    (gdk::BUTTON_PRIMARY, _, true) => self.choose(|c, _| c.toggle(id)),
                    (gdk::BUTTON_PRIMARY, ..) if chosen => press.then = Then::Only,
                    // The menu and the drag are about all that are chosen, if this one is.
                    _ if chosen && button == gdk::BUTTON_SECONDARY => self.choose(|c, _| c.focus = Some(id)),
                    _ => self.choose(|c, _| c.only(id)),
                }
            }
        }
        self.hands.press.set(Some(press));
        self.canvas.queue_draw();
    }
    fn release(self: &Rc<Self>, button: u32, x: f64, y: f64) {
        if self.band.borrow().is_some() {
            return;
        }
        let Some(p) = self.hands.press.take().filter(|p| p.button == button) else { return };
        match (p.then, p.on) {
            (Then::Only, Some(id)) => self.choose(|c, _| c.only(id)),
            (Then::Toggle, Some(id)) => self.choose(|c, _| c.toggle(id)),
            _ => {}
        }
        match button {
            gdk::BUTTON_PRIMARY if p.on.is_some() && !p.keep && self.settings.borrow().single_click => self.host.run(Cmd::Open),
            gdk::BUTTON_MIDDLE if p.on.is_some() => self.host.run(Cmd::OpenIn(How::Tab { front: false })),
            gdk::BUTTON_SECONDARY => self.menu_at(x, y),
            _ => {}
        }
    }
    pub(super) fn menu_at(&self, x: f64, y: f64) {
        let on: &gtk::Widget = self.root.upcast_ref();
        let at = self.canvas.compute_point(on, &gtk::graphene::Point::new(x as f32, y as f32)).unwrap_or(gtk::graphene::Point::new(x as f32, y as f32));
        let look = self.look.borrow().clone();
        menu::files(&self.host, on, f64::from(at.x()), f64::from(at.y()), &look);
    }

    // --- the band ---

    fn pull(self: &Rc<Self>, dx: f64, dy: f64) {
        let Some(p) = self.hands.press.get().filter(|p| p.band) else { return };
        if self.band.borrow().is_none() {
            if dx.abs().max(dy.abs()) < FAR {
                return;
            }
            if !p.keep {
                self.choose(|c, _| c.ids.clear());
            }
            let base = self.chosen.borrow().ids.clone();
            let from = self.inside(p.x, p.y);
            self.band.replace(Some(Band { from, to: from, base }));
            self.point_again();
        }
        let (x, y) = (p.x + dx, p.y + dy);
        self.hands.pointer.set(Some((x, y)));
        self.band_to(x, y);
        self.drift_from(x, y, 0.0);
    }
    /// The other corner of the band, if there is one.
    fn band_to(self: &Rc<Self>, x: f64, y: f64) {
        let (x, y) = self.inside(x, y);
        let plan = self.plan.borrow();
        let (w, h) = (if plan.sideways() { plan.w.max(plan.form.w) } else { f64::from(self.canvas.width()) }, if plan.sideways() { plan.form.h } else { plan.h.max(plan.form.h) });
        let (rect, mut ids) = {
            let mut b = self.band.borrow_mut();
            let Some(b) = b.as_mut() else { return };
            b.to = (x.clamp(0.0, w - 1.0), y.clamp(0.0, h - 1.0));
            (b.rect(), b.base.clone())
        };
        {
            let shown = self.shown.borrow();
            plan.each_in(&rect, true, |i| {
                ids.extend(shown.items.get(i).map(|i| i.id));
            });
        }
        drop(plan);
        let changed = self.chosen.borrow().ids != ids;
        if changed {
            self.chosen.borrow_mut().ids = ids;
            self.tell();
        }
        self.canvas.queue_draw();
    }
    fn band_end(self: &Rc<Self>) {
        self.hands.drift.set((0.0, 0.0));
        let Some(band) = self.band.take() else { return };
        self.faded.set(self.canvas.frame_clock().map(|c| (band.rect(), c.frame_time())));
        self.hands.press.set(None);
        let first = self.taken().first().map(|i| i.id);
        {
            let mut c = self.chosen.borrow_mut();
            (c.focus, c.anchor) = (first.or(c.focus), first.or(c.anchor));
        }
        self.point_again();
        self.chosen_changed();
    }

    // --- scrolling ---

    /// At the edge, or up to `near` before it, it scrolls by itself: the further out the faster.
    pub(super) fn drift_from(self: &Rc<Self>, x: f64, y: f64, near: f64) {
        let speed = |v: f64, size: f64| {
            let out = if v < near { v - near } else { (v - (size - near)).max(0.0) };
            (out * 14.0).clamp(-3000.0, 3000.0)
        };
        let side = self.plan.borrow().sideways();
        let (w, h) = (f64::from(self.canvas.width()), f64::from(self.canvas.height()));
        let v = if side { (speed(x, w), 0.0) } else { (0.0, speed(y, h)) };
        self.hands.drift.set(v);
        if v == (0.0, 0.0) || self.hands.drifting.replace(true) {
            return;
        }
        let (me, last) = (self.me.clone(), Cell::new(0));
        self.canvas.add_tick_callback(move |_, clock| {
            let Some(me) = me.upgrade() else { return glib::ControlFlow::Break };
            let v = me.hands.drift.get();
            if v == (0.0, 0.0) {
                me.hands.drifting.set(false);
                return glib::ControlFlow::Break;
            }
            let now = clock.frame_time();
            let was = last.replace(now);
            let s = if was == 0 { 0.016 } else { ((now - was) as f64 / 1e6).min(0.05) };
            for (a, v) in [(me.canvas.across(), v.0), (me.canvas.down(), v.1)] {
                if let Some(a) = a.filter(|_| v != 0.0) {
                    a.set_value(a.value() + v * s);
                }
            }
            if let Some((x, y)) = me.hands.pointer.get() {
                me.band_to(x, y);
            }
            glib::ControlFlow::Continue
        });
    }
    pub(super) fn drift_stop(&self) {
        self.hands.drift.set((0.0, 0.0));
    }
    fn wheel(self: &Rc<Self>, c: &gtk::EventControllerScroll, dx: f64, dy: f64) -> glib::Propagation {
        self.back_to.set(0.0);
        let mods = c.current_event_state();
        if mods.contains(ModifierType::CONTROL_MASK) {
            // A touchpad gives small parts of a step.
            thread_local!(static PART: Cell<f64> = const { Cell::new(0.0) });
            let all = PART.get() - dy * if c.unit() == gdk::ScrollUnit::Wheel { 1.0 } else { 0.02 };
            let whole = all.trunc();
            PART.set(all - whole);
            if whole != 0.0 {
                self.hands.zooms.set(true);
                self.zoom(whole as i32);
                self.hands.zooms.set(false);
            }
            return glib::Propagation::Stop;
        }
        if c.unit() != gdk::ScrollUnit::Wheel {
            return glib::Propagation::Proceed;
        }
        let side = self.plan.borrow().sideways();
        let by = if dy != 0.0 { dy } else { dx };
        let step = if side { self.plan.borrow().cw } else { 3.0 * super::geom::space(self.settings.borrow().compact).row };
        let Some(a) = (if side { self.canvas.across() } else { self.canvas.down() }) else { return glib::Propagation::Proceed };
        let to = self.hands.roll.to.get().unwrap_or(a.value());
        // Turned back, it does not finish the way it was on.
        let to = if (to - a.value()) * by < 0.0 { a.value() } else { to };
        if self.glides() {
            self.roll_to(&a, to + by * step);
        } else {
            self.roll_stop();
            a.set_value(a.value() + by * step);
        }
        if let Some((x, y)) = self.hands.pointer.get() {
            self.band_to(x, y);
        }
        glib::Propagation::Stop
    }
    pub(super) fn roll_stop(&self) {
        self.hands.roll.to.set(None);
    }
    /// Glides to a place.
    fn roll_to(self: &Rc<Self>, a: &gtk::Adjustment, to: f64) {
        let to = to.clamp(0.0, (a.upper() - a.page_size()).max(0.0));
        if !anim::enabled() || !self.canvas.is_mapped() {
            return a.set_value(to);
        }
        // A long way would only be a flicker: the last part of it is enough.
        let most = 2.5 * a.page_size();
        if (to - a.value()).abs() > most {
            a.set_value(to - most * (to - a.value()).signum());
        }
        self.hands.roll.set.set(a.value());
        if self.hands.roll.to.replace(Some(to)).is_some() {
            return;
        }
        self.hands.roll.last.set(0);
        let (me, a) = (self.me.clone(), a.clone());
        self.canvas.add_tick_callback(move |_, clock| {
            let Some(me) = me.upgrade() else { return glib::ControlFlow::Break };
            let roll = &me.hands.roll;
            // Somebody took the scroll bar meanwhile.
            let Some(to) = roll.to.get().filter(|_| (a.value() - roll.set.get()).abs() < 0.5) else {
                roll.to.set(None);
                return glib::ControlFlow::Break;
            };
            let now = clock.frame_time();
            let was = roll.last.replace(now);
            let ms = if was == 0 { 8.0 } else { ((now - was) as f64 / 1000.0).min(50.0) };
            let rest = to - a.value();
            if rest.abs() < 0.6 {
                a.set_value(to);
                roll.to.set(None);
                return glib::ControlFlow::Break;
            }
            a.set_value(a.value() + rest * (1.0 - (-ms / TAU).exp()));
            roll.set.set(a.value());
            glib::ControlFlow::Continue
        });
    }
    /// Scrolls no further than it takes to see all of a file.
    pub(super) fn reveal(self: &Rc<Self>, i: usize, glide: bool) {
        let (r, side) = {
            let plan = self.plan.borrow();
            let mut r = plan.rect(i);
            // With the first file of a group its heading.
            if let Hit::Heading(g) = plan.hit(r.x + 10.0, r.y - 1.0) {
                let h = plan.heading(g);
                r = Rect::new(r.x, h.y, r.w, r.bottom() - h.y);
            }
            (r, plan.sideways())
        };
        self.reveal_at(r, side, glide);
    }
    pub(super) fn reveal_place(self: &Rc<Self>, r: Rect, glide: bool) {
        let side = self.plan.borrow().sideways();
        self.reveal_at(r, side, glide);
    }
    fn reveal_at(self: &Rc<Self>, r: Rect, side: bool, glide: bool) {
        let Some(a) = (if side { self.canvas.across() } else { self.canvas.down() }) else { return };
        let (from, to) = if side { (r.x, r.right()) } else { (r.y, r.bottom()) };
        let now = self.hands.roll.to.get().unwrap_or(a.value());
        let want = now.min(from - 2.0).max((to + 2.0 - a.page_size()).min(from - 2.0));
        if want == now {
            return;
        }
        if glide {
            self.roll_to(&a, want);
        } else {
            self.roll_stop();
            a.set_value(want);
        }
    }

    // --- keys ---

    fn key(self: &Rc<Self>, k: Key, mods: ModifierType) -> bool {
        self.back_to.set(0.0);
        let (ctrl, shift, alt) =
            (mods.contains(ModifierType::CONTROL_MASK), mods.contains(ModifierType::SHIFT_MASK), mods.intersects(ModifierType::ALT_MASK | ModifierType::SUPER_MASK | ModifierType::META_MASK));
        if alt {
            return false;
        }
        let typing = self.hands.typed.borrow().as_ref().is_some_and(|t| t.1.elapsed() < PAUSE);
        let filtered = !self.filter.borrow().is_empty();
        if !ctrl && !shift && self.heading_key(k) {
            return true;
        }
        let go = match k {
            Key::Up | Key::KP_Up => Go::Up,
            Key::Down | Key::KP_Down => Go::Down,
            Key::Left | Key::KP_Left => Go::Left,
            Key::Right | Key::KP_Right => Go::Right,
            Key::Home | Key::KP_Home => Go::First,
            Key::End | Key::KP_End => Go::Last,
            Key::Page_Up | Key::KP_Page_Up => Go::PageUp,
            Key::Page_Down | Key::KP_Page_Down => Go::PageDown,
            Key::Return | Key::KP_Enter if !ctrl && !shift => {
                if !self.chosen.borrow().ids.is_empty() {
                    self.host.run(Cmd::Open);
                }
                return true;
            }
            Key::space if ctrl => {
                let focus = self.chosen.borrow().focus;
                if let Some(id) = focus {
                    self.choose(|c, _| c.toggle(id));
                }
                return true;
            }
            Key::a | Key::A if ctrl && !shift => {
                self.choose(|c, items| {
                    c.ids = items.iter().map(|i| i.id).collect();
                    c.focus = c.focus.or(items.first().map(|i| i.id));
                });
                return true;
            }
            Key::Menu => return self.key_menu(),
            Key::F10 if shift => return self.key_menu(),
            Key::Escape if self.band.borrow().is_some() => {
                let base = self.band.take().map(|b| b.base).unwrap_or_default();
                self.hands.press.set(None);
                self.drift_stop();
                self.choose(|c, _| c.ids = base);
                return true;
            }
            Key::Escape if filtered => {
                self.hands.typed.take();
                self.set_filter("");
                return true;
            }
            Key::Escape if !self.chosen.borrow().ids.is_empty() => {
                self.choose(|c, _| c.ids.clear());
                return true;
            }
            Key::BackSpace if filtered && self.settings.borrow().typing_filters => {
                let mut f = self.filter.borrow().clone();
                f.pop();
                self.set_filter(&f);
                return true;
            }
            _ => {
                let Some(c) = k.to_unicode().filter(|c| !ctrl && !c.is_control()) else { return false };
                // The space bar opens the look into a file, unless it is a part of a name.
                if c == ' ' && !typing && !(filtered && self.settings.borrow().typing_filters) {
                    return false;
                }
                self.type_letter(c);
                return true;
            }
        };
        self.go(go, ctrl, shift);
        true
    }
    fn go(self: &Rc<Self>, go: Go, ctrl: bool, shift: bool) {
        self.by_keys.set(true);
        let now = self.chosen.borrow().focus.and_then(|f| self.shown.borrow().find(f));
        let last = self.shown.borrow().items.len();
        let to = match now {
            // The first key in a folder takes the first file.
            None => (last > 0).then(|| if matches!(go, Go::Last) { last - 1 } else { 0 }),
            Some(i) => self.plan.borrow().go(i, go).or(Some(i).filter(|_| !ctrl && !shift)),
        };
        let Some(to) = to.filter(|i| *i < last) else { return };
        let id = self.shown.borrow().items[to].id;
        self.choose(|c, items| match (shift, ctrl) {
            (true, _) => c.range(items, to, ctrl),
            (_, true) => c.focus = Some(id),
            _ => c.only(id),
        });
        self.reveal(to, true);
    }
    fn key_menu(self: &Rc<Self>) -> bool {
        let at = self.chosen.borrow().focus.filter(|f| self.chosen.borrow().has(*f)).and_then(|f| self.shown.borrow().find(f));
        if let Some(i) = at {
            self.reveal(i, false);
            let (ox, oy) = self.canvas.offset();
            let c = self.plan.borrow().card(i);
            self.menu_at(c.x - ox + 40.0_f64.min(c.w / 2.0), c.bottom() - oy);
        } else {
            self.menu_at(8.0, 8.0);
        }
        true
    }
    fn type_letter(self: &Rc<Self>, c: char) {
        if self.settings.borrow().typing_filters {
            let f = format!("{}{c}", self.filter.borrow());
            return self.set_filter(&f);
        }
        let old = self.hands.typed.take().filter(|t| t.1.elapsed() < PAUSE).map(|t| t.0);
        let fresh = old.is_none();
        let text = format!("{}{c}", old.unwrap_or_default());
        // The same letter again and again goes through the names that begin with it.
        let same = text.chars().count() > 1 && text.chars().all(|x| x == c);
        let hit = {
            let shown = self.shown.borrow();
            let at = self.chosen.borrow().focus.and_then(|f| shown.find(f));
            let start = at.map_or(0, |i| if fresh || same { i + 1 } else { i });
            let name = |i: usize| self.name_of(&shown.items[i]);
            let n = shown.items.len();
            if n == 0 {
                None
            } else {
                model::typed(n, start % n, &text, name).or_else(|| same.then(|| model::typed(n, start % n, &c.to_string(), name)).flatten())
            }
        };
        self.hands.typed.replace(Some((text, Instant::now())));
        if let Some(i) = hit {
            self.by_keys.set(true);
            let id = self.shown.borrow().items[i].id;
            self.choose(|c, _| c.only(id));
            self.reveal(i, true);
        }
    }

    // --- the titles of the columns ---

    fn point_title(&self, x: Option<f64>) {
        if self.title_drag.borrow().is_some() {
            return;
        }
        let spot = x.and_then(|x| self.title_spot(x));
        if self.hot_title.replace(spot) != spot {
            self.head.set_cursor_from_name(matches!(spot, Some(Spot::Divider(_))).then_some("col-resize"));
            self.head.queue_draw();
        }
    }
    fn press_title(self: &Rc<Self>, button: u32, n: i32, x: f64, y: f64) {
        self.canvas.grab_focus();
        if button == gdk::BUTTON_SECONDARY {
            return self.title_menu(x, y);
        }
        let Some(spot) = self.title_spot(x).filter(|_| button == gdk::BUTTON_PRIMARY) else { return };
        if self.press_box_of_all(x, y) {
            return;
        }
        if let (Spot::Divider(k), 2) = (spot, n) {
            self.title_drag.take();
            if self.fitted() {
                return self.fit_one(k);
            }
            return self.fit_column(k);
        }
        self.title_drag.replace(Some(TitleDrag { spot, x, widths: self.widths.borrow().clone(), moving: false, gap: 0 }));
    }
    fn pull_title(self: &Rc<Self>, dx: f64) {
        let mut d = self.title_drag.borrow_mut();
        let Some(d) = d.as_mut() else { return };
        d.moving |= dx.abs() >= FAR;
        match d.spot {
            Spot::Divider(k) if self.fitted() => self.drag_fitted(k, &d.widths, d.widths[k] + dx),
            Spot::Divider(k) => {
                let least: Vec<f64> = self.look.borrow().columns.iter().zip(&d.widths).map(|(c, w)| if *w > 0.0 { columns::least(c.0) } else { 0.0 }).collect();
                // The next one that can be seen gives the room.
                let w = columns::resized(&d.widths, &least, k, d.widths[k] + dx);
                self.set_widths(&w);
            }
            Spot::Title(_) => d.gap = columns::gap(d.x + dx, &d.widths),
        }
        self.head.queue_draw();
    }
    pub(super) fn set_widths(&self, w: &[f64]) {
        for (c, w) in self.look.borrow_mut().columns.iter_mut().zip(w) {
            // A column without room keeps the width it will have again.
            if *w > 0.0 {
                c.1 = w.round() as i32;
            }
        }
        self.made.forget_texts();
        self.relayout();
        self.canvas.queue_draw();
        self.head.queue_draw();
    }
    fn release_title(self: &Rc<Self>) {
        let Some(d) = self.title_drag.take() else { return };
        self.head.queue_draw();
        let mut look = self.look.borrow().clone();
        match (d.spot, d.moving) {
            (Spot::Title(k), false) => {
                let by = look.columns[k].0;
                self.sort(by)
            }
            (Spot::Title(k), true) => {
                columns::moved(&mut look.columns, k, d.gap);
                self.set_look(look);
            }
            (Spot::Divider(_), true) => smooth_fs::prefs::set_look(&self.at.borrow(), &look),
            _ => {}
        }
    }
    /// As wide as what stands in it.
    fn fit_column(self: &Rc<Self>, k: usize) {
        let Some((by, _)) = self.look.borrow().columns.get(k).copied() else { return };
        let most = {
            let shown = self.shown.borrow();
            let title = columns::title(by);
            if by == SortBy::Name {
                self.widest(shown.items.iter().map(|i| self.name_of(i)).chain([title]), 0.0) + 26.0 + 16.0 + 14.0
            } else {
                // Dates and types come in few widths: some from all over the list will do.
                let step = (shown.items.len() / 1000).max(1);
                let sizes = self.sizes.borrow();
                let all: Vec<String> = shown.items.iter().step_by(step).map(|i| columns::text(&i.e, by, sizes.get(&i.id).copied().flatten())).collect();
                self.widest(all.iter().map(String::as_str).chain([title]), 12.0) + 10.0 + 14.0
            }
        };
        let now = self.widths.borrow().clone();
        let least: Vec<f64> = self.look.borrow().columns.iter().zip(&now).map(|(c, w)| if *w > 0.0 { columns::least(c.0) } else { 0.0 }).collect();
        self.set_widths(&columns::resized(&now, &least, k, most));
        smooth_fs::prefs::set_look(&self.at.borrow(), &self.look.borrow());
    }
    fn title_menu(self: &Rc<Self>, x: f64, y: f64) {
        #[derive(Clone)]
        enum Do {
            Fit,
            Show(SortBy),
        }
        let look = self.look.borrow().clone();
        let mut rows: Vec<MenuRow<Do>> = vec![
            Row::new(t!("Столбцы по ширине содержимого", "Size columns to fit", ja: "列のサイズを内容に合わせる", pt: "Dimensionar colunas para caber", zh: "将列调整为合适的大小", cs: "Přizpůsobit šířku sloupců obsahu", es: "Ajustar el tamaño de las columnas", de: "Spaltenbreite an Inhalt anpassen", fr: "Ajuster la taille des colonnes", tr: "Sütunları sığacak şekilde boyutlandır", tw: "將欄位調整為適當大小", ko: "열 크기를 내용에 맞추기", uk: "Стовпці за шириною вмісту", pl: "Dopasuj szerokość kolumn"), Do::Fit).into(),
            MenuRow::Line,
        ];
        let at = self.at.borrow().clone();
        for by in columns::ALL {
            let on = look.columns.iter().any(|c| c.0 == by);
            if on || columns::fits(by, &at) {
                rows.push(Row::new(columns::title(by), Do::Show(by)).checked(on).enabled(by != SortBy::Name).into());
            }
        }
        let me = self.me.clone();
        let on: &gtk::Widget = self.root.upcast_ref();
        smooth_kit::menu::show(on, x, y, rows, move |c| {
            let Some(me) = me.upgrade() else { return };
            match c {
                // From the right, so that the name gets what is left.
                Do::Fit => (0..me.look.borrow().columns.len()).rev().filter(|k| me.look.borrow().columns[*k].0 != SortBy::Name).for_each(|k| me.fit_alone(k)),
                Do::Show(by) => {
                    let mut look = me.look.borrow().clone();
                    match look.columns.iter().position(|c| c.0 == by) {
                        Some(k) => _ = look.columns.remove(k),
                        None => look.columns.push((by, if by == SortBy::Place { 220 } else { 150 })),
                    }
                    me.set_look(look);
                }
            }
        });
    }
    /// While the columns fit, each has its width for itself.
    fn fit_one(self: &Rc<Self>, k: usize) {
        if self.look.borrow().columns.get(k).is_some_and(|c| c.0 != SortBy::Name) {
            return self.fit_alone(k);
        }
        self.name_w.set((0.0, false));
        self.made.forget_texts();
        self.measure_names();
        self.relayout();
        self.canvas.queue_draw();
        self.head.queue_draw();
    }
    /// The same for one column of many: the name gives or takes the room, not the next one.
    fn fit_alone(self: &Rc<Self>, k: usize) {
        let Some((by, _)) = self.look.borrow().columns.get(k).copied() else { return };
        let most = {
            let (shown, sizes) = (self.shown.borrow(), self.sizes.borrow());
            let step = (shown.items.len() / 1000).max(1);
            let all: Vec<String> = shown.items.iter().step_by(step).map(|i| columns::text(&i.e, by, sizes.get(&i.id).copied().flatten())).collect();
            self.widest(all.iter().map(String::as_str).chain([columns::title(by)]), 12.0) + 24.0
        };
        let mut look = self.look.borrow().clone();
        look.columns[k].1 = most.max(columns::least(by)).round() as i32;
        self.set_look(look);
    }
    pub(super) fn usable(&self) -> bool {
        self.state.get() == State::Ready
    }
}
