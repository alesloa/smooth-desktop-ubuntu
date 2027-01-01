//! The row of tabs: as wide as there is room for, with arrows when there are too many, and a gap that shows where a dragged
//! one would go.
use super::lay::{put, Lay};
use super::names;
use crate::{drops, labels, Host};
use smooth_fs::Location;
use smooth_kit::anim::Glide;
use smooth_kit::gtk::{self, gdk, prelude::*};
use smooth_kit::{glib, icon, theme};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

/// What a dragged tab gives to the other windows of this program.
#[derive(Clone, Copy, Debug, PartialEq, Eq, glib::Boxed)]
#[boxed_type(name = "SmoothFilesTab")]
pub struct Tag(pub u64);

#[derive(Clone, Debug)]
pub enum Act {
    Pick(u64),
    Close(u64),
    Add,
    Menu(u64, f64, f64),
    /// A tab of this or another window is put before the one at this index.
    Take(u64, usize),
    /// Let go where nobody takes it.
    Out(u64),
}
struct Chip {
    id: u64,
    root: gtk::Box,
    /// The colour of the folder in it.
    spot: gtk::Box,
    color: Cell<Option<usize>>,
    label: gtk::Label,
    close: gtk::Button,
    /// Left edge and width: where it comes from and where it goes.
    from: Cell<(f64, f64)>,
    to: Cell<(f64, f64)>,
}
pub struct Strip {
    pub root: Lay,
    chips: RefCell<Vec<Rc<Chip>>>,
    active: Cell<usize>,
    first: Cell<usize>,
    prev: gtk::Button,
    next: gtk::Button,
    plus: gtk::Button,
    mark: gtk::Box,
    slot: Cell<Option<usize>>,
    glide: RefCell<Option<Glide>>,
    /// Closing the only tab closes the window, which its own button does better.
    lone: Cell<bool>,
    width: Cell<i32>,
    act: Box<dyn Fn(Act)>,
    shows: Box<dyn Fn(u64) -> Option<(Rc<dyn Host>, Location)>>,
}

const HIGH: i32 = 40;
const TOP: i32 = 8;
const TAB: i32 = 28;
const PAD: i32 = 12;
const GAP: i32 = 4;
const LEAST: i32 = 104;
const MOST: i32 = 220;
const PLUS: i32 = 26;
const ARROW: i32 = 24;
const RESERVE: i32 = 36;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    left: i32,
    wide: i32,
    visible: usize,
    plus: i32,
    /// Where the two arrows are, if not all tabs fit.
    arrows: Option<(i32, i32)>,
}
/// How wide the tabs are, and how many fit.
pub fn room(w: i32, n: usize) -> Room {
    let count = n.max(1) as i32;
    let wide = ((w - PAD * 2 - RESERVE) / count - GAP).clamp(LEAST, MOST);
    let plus = PAD + count * (wide + GAP);
    if plus + PLUS <= w - PAD {
        return Room { left: PAD, wide, visible: n, plus, arrows: None };
    }
    let pad = PAD.min(((w - 2 * ARROW - PLUS - 3 * GAP - LEAST) / 2).max(0));
    let plus = (w - pad - PLUS).max(0);
    if n == 1 {
        return Room { left: pad, wide: (plus - GAP - pad).max(0), visible: 1, plus, arrows: None };
    }
    let (left, next) = (pad + ARROW + GAP, plus - GAP - ARROW);
    let track = (next - GAP - left).max(0);
    let visible = if track >= LEAST { (((track + GAP) / (LEAST + GAP)) as usize).clamp(1, n - 1) } else { 1 };
    let wide = ((track + GAP) / visible as i32 - GAP).clamp(0, MOST);
    Room { left, wide, visible, plus, arrows: Some((pad, next)) }
}
/// The first tab that is shown, so that the active one is among them.
pub fn reveal(first: usize, active: usize, visible: usize, n: usize) -> usize {
    let first = if active < first {
        active
    } else if active >= first + visible {
        active + 1 - visible
    } else {
        first
    };
    first.min(n.saturating_sub(visible))
}
/// The gap nearest to `x`.
fn slot_at(tabs: &[(f64, f64)], first: usize, visible: usize, x: f64) -> usize {
    (first..(first + visible).min(tabs.len())).find(|i| x < tabs[*i].0 + tabs[*i].1 / 2.0).unwrap_or((first + visible).min(tabs.len()))
}

impl Strip {
    /// `shows`: what is in a tab, and who sees to the files that are dropped on it.
    pub fn new(act: impl Fn(Act) + 'static, shows: impl Fn(u64) -> Option<(Rc<dyn Host>, Location)> + 'static) -> Rc<Strip> {
        theme::add_css(css);
        theme::add_css(labels::css);
        let root = Lay::high(HIGH);
        root.add_css_class("strip");
        let small = |sign: &str, tip: &str| {
            let b = icon::button(sign, tip);
            b.set_child(Some(&icon::label(sign, 14)));
            b.add_css_class("small");
            b
        };
        let mark = gtk::Box::builder().css_classes(["mark"]).can_target(false).build();
        let me = Rc::new(Strip {
            prev: small("chevron_left", names::tabs_prev()),
            next: small("chevron_right", names::tabs_next()),
            plus: small("add", names::new_tab()),
            root,
            chips: RefCell::default(),
            active: Cell::new(0),
            first: Cell::new(0),
            mark,
            slot: Cell::new(None),
            glide: RefCell::default(),
            lone: Cell::new(true),
            width: Cell::new(0),
            act: Box::new(act),
            shows: Box::new(shows),
        });
        for b in [&me.prev, &me.next, &me.plus] {
            me.root.add(b);
        }
        me.root.add(&me.mark);
        let weak = Rc::downgrade(&me);
        *me.glide.borrow_mut() = Some(Glide::new(&me.root, 1.0, {
            let weak = weak.clone();
            move |_| weak.upgrade().iter().for_each(|m| m.root.queue_allocate())
        }));
        me.root.on_place({
            let weak = weak.clone();
            move |w, _| weak.upgrade().iter().for_each(|m| m.place(w))
        });
        for (b, by) in [(&me.prev, -1isize), (&me.next, 1)] {
            let weak = weak.clone();
            b.connect_clicked(move |_| weak.upgrade().iter().for_each(|m| m.scroll(by)));
        }
        me.plus.connect_clicked({
            let weak = weak.clone();
            move |_| weak.upgrade().iter().for_each(|m| (m.act)(Act::Add))
        });
        let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES | gtk::EventControllerScrollFlags::DISCRETE);
        wheel.connect_scroll({
            let weak = weak.clone();
            move |_, x, y| {
                weak.upgrade().iter().for_each(|m| m.scroll(if x + y > 0.0 { 1 } else { -1 }));
                glib::Propagation::Stop
            }
        });
        me.root.add_controller(wheel);
        // A double click beside the tabs opens one.
        let click = gtk::GestureClick::new();
        click.connect_pressed({
            let weak = weak.clone();
            move |_, n, x, _| {
                let Some(m) = weak.upgrade().filter(|m| n == 2 && x > f64::from(room(m.width.get(), m.chips.borrow().len()).plus + PLUS)) else { return };
                (m.act)(Act::Add);
            }
        });
        me.root.add_controller(click);
        me.root.add_controller(me.takes());
        labels::on_change(move || weak.upgrade().iter().for_each(|m| m.colours()));
        me
    }
    /// Tabs that are dropped between the others.
    fn takes(self: &Rc<Self>) -> gtk::DropTarget {
        let drop = gtk::DropTarget::new(Tag::static_type(), gdk::DragAction::MOVE);
        let weak = Rc::downgrade(self);
        let slot = move |x: Option<f64>| {
            let Some(m) = weak.upgrade() else { return 0 };
            let at = x.map(|x| {
                let r = room(m.width.get(), m.chips.borrow().len());
                let all: Vec<_> = m.chips.borrow().iter().map(|c| c.to.get()).collect();
                slot_at(&all, m.first.get(), r.visible, x)
            });
            if m.slot.replace(at) != at {
                m.root.queue_allocate();
            }
            at.unwrap_or(0)
        };
        let slot = Rc::new(slot);
        drop.connect_motion({
            let slot = slot.clone();
            move |_, x, _| {
                slot(Some(x));
                gdk::DragAction::MOVE
            }
        });
        drop.connect_leave({
            let slot = slot.clone();
            move |_| _ = slot(None)
        });
        let weak = Rc::downgrade(self);
        drop.connect_drop(move |_, v, x, _| {
            let at = slot(Some(x));
            slot(None);
            let (Some(m), Ok(Tag(id))) = (weak.upgrade(), v.get::<Tag>()) else { return false };
            (m.act)(Act::Take(id, at));
            true
        });
        drop
    }
    fn scroll(&self, by: isize) {
        let n = self.chips.borrow().len();
        let r = room(self.width.get(), n);
        let to = self.first.get().saturating_add_signed(by).min(n.saturating_sub(r.visible));
        if self.first.replace(to) != to {
            self.animate();
        }
    }
    /// The tabs as they are now: number, name, and the whole address as a tip.
    pub fn set(self: &Rc<Self>, tabs: &[(u64, String, String)], active: usize, lone: bool) {
        let mut old: HashMap<u64, Rc<Chip>> = self.chips.take().into_iter().map(|c| (c.id, c)).collect();
        let was = old.len();
        let chips: Vec<_> = tabs
            .iter()
            .map(|(id, name, tip)| {
                let c = old.remove(id).unwrap_or_else(|| self.chip(*id));
                if c.label.text() != *name {
                    c.label.set_text(name);
                }
                c.root.set_tooltip_text(Some(tip));
                c
            })
            .collect();
        let gone = !old.is_empty();
        for c in old.into_values() {
            c.root.unparent();
        }
        for (i, c) in chips.iter().enumerate() {
            if i == active {
                c.root.add_css_class("active")
            } else {
                c.root.remove_css_class("active")
            }
        }
        let same = was == chips.len() && !gone;
        *self.chips.borrow_mut() = chips;
        self.colours();
        self.lone.set(lone);
        self.active.set(active);
        let n = tabs.len();
        self.first.set(reveal(self.first.get(), active, room(self.width.get(), n).visible, n));
        if was > 0 || same && self.glide.borrow().as_ref().is_some_and(|g| g.value() >= 1.0) {
            self.animate();
        }
        self.root.queue_allocate();
    }
    fn colours(&self) {
        // What is in a tab is asked for first: the window may look at the tabs for it.
        let all: Vec<Rc<Chip>> = self.chips.borrow().clone();
        for c in all {
            let color = (self.shows)(c.id).and_then(|(_, at)| labels::of(at.folder()?));
            if c.color.replace(color) != color {
                labels::paint_spot(&c.spot, color);
                if color.is_some() {
                    c.root.add_css_class("labelled")
                } else {
                    c.root.remove_css_class("labelled")
                }
                self.root.queue_allocate();
            }
        }
    }
    fn animate(&self) {
        let g = self.glide.borrow().clone();
        let Some(g) = g else { return };
        for c in self.chips.borrow().iter() {
            c.from.set(between(c.from.get(), c.to.get(), g.value()));
        }
        if self.width.get() > 0 {
            g.jump(0.0);
            g.to(1.0, 160);
        }
    }
    fn place(&self, w: i32) {
        let chips = self.chips.borrow();
        let n = chips.len();
        let r = room(w, n);
        if self.width.replace(w) != w {
            self.first.set(reveal(self.first.get(), self.active.get(), r.visible, n));
        }
        let (first, t) = (self.first.get(), self.glide.borrow().as_ref().map_or(1.0, Glide::value));
        for (i, c) in chips.iter().enumerate() {
            let x = r.left + (i as i32 - first as i32) * (r.wide + GAP);
            let to = (f64::from(x), f64::from(r.wide));
            if c.to.replace(to).1 == 0.0 {
                // It grows out of its left edge.
                c.from.set((to.0, 0.0));
            }
            let (x, wide) = between(c.from.get(), to, t);
            let shown = i >= first && i < first + r.visible;
            put(&c.root, x.round() as i32, TOP, if shown { wide.round() as i32 } else { 0 }, TAB);
            c.close.set_visible(!self.lone.get() && (r.wide >= 72 || i == self.active.get()));
            c.spot.set_visible(c.color.get().is_some() && r.wide >= 72);
        }
        let y = TOP + (TAB - ARROW) / 2;
        let (prev, next) = r.arrows.unwrap_or((0, 0));
        let size = if r.arrows.is_some() { ARROW } else { 0 };
        put(&self.prev, prev, y, size, ARROW);
        put(&self.next, next, y, size, ARROW);
        self.prev.set_sensitive(first > 0);
        self.next.set_sensitive(first + r.visible < n);
        // The button moves with the last tab.
        let end = if r.arrows.is_some() {
            r.plus
        } else {
            chips.last().map_or(r.plus, |c| {
                let (x, w) = between(c.from.get(), c.to.get(), t);
                (x + w).round() as i32 + GAP
            })
        };
        put(&self.plus, end, TOP + 1, PLUS, PLUS);
        let gap = self.slot.get().map(|s| r.left + (s as i32 - first as i32) * (r.wide + GAP) - GAP / 2 - 1);
        put(&self.mark, gap.unwrap_or(0), TOP, if gap.is_some() { 2 } else { 0 }, TAB);
    }
    fn chip(self: &Rc<Self>, id: u64) -> Rc<Chip> {
        let label = gtk::Label::builder().xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).build();
        let close = icon::button("dismiss", names::close_tab());
        close.set_child(Some(&icon::label("dismiss", 12)));
        close.add_css_class("x");
        close.set_valign(gtk::Align::Center);
        close.set_focusable(false);
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        root.add_css_class("tab");
        root.set_overflow(gtk::Overflow::Hidden);
        let spot = labels::spot(None);
        root.append(&spot);
        root.append(&label);
        root.append(&close);
        self.root.add(&root);
        let act = |weak: std::rc::Weak<Strip>, a: Act| weak.upgrade().iter().for_each(|m| (m.act)(a.clone()));
        let weak = Rc::downgrade(self);
        close.connect_clicked({
            let weak = weak.clone();
            move |_| act(weak.clone(), Act::Close(id))
        });
        let click = gtk::GestureClick::builder().button(0).build();
        click.connect_pressed({
            let weak = weak.clone();
            move |g, _, x, y| match g.current_button() {
                1 => act(weak.clone(), Act::Pick(id)),
                2 => act(weak.clone(), Act::Close(id)),
                3 => {
                    let Some((m, on)) = weak.upgrade().zip(g.widget()) else { return };
                    let p = on.compute_point(&m.root, &smooth_kit::graphene::Point::new(x as f32, y as f32));
                    let (x, y) = p.map_or((0.0, 0.0), |p| (f64::from(p.x()), f64::from(p.y())));
                    (m.act)(Act::Menu(id, x, y));
                }
                _ => {}
            }
        });
        root.add_controller(click);
        let drag = gtk::DragSource::builder().actions(gdk::DragAction::MOVE).content(&gdk::ContentProvider::for_value(&Tag(id).to_value())).build();
        drag.connect_drag_begin(|d, _| {
            if let Some(w) = d.widget() {
                d.set_icon(Some(&gtk::WidgetPaintable::new(Some(&w)).current_image()), 20, 14);
            }
        });
        drag.connect_drag_cancel({
            let weak = weak.clone();
            move |_, _, why| {
                if why != gdk::DragCancelReason::UserCancelled {
                    act(weak.clone(), Act::Out(id));
                }
                // No flight back: the tab has a new window, or is where it was.
                true
            }
        });
        root.add_controller(drag);
        // Files over a tab: after a moment it comes to the front, and they can be dropped on it.
        drops::held_over(&root, {
            let weak = weak.clone();
            move |_, _| {
                act(weak.clone(), Act::Pick(id));
                None
            }
        });
        drops::accept(&root, move || (weak.upgrade()?.shows)(id));
        Rc::new(Chip { id, root, spot, color: Cell::new(None), label, close, from: Cell::default(), to: Cell::default() })
    }
}
fn between(a: (f64, f64), b: (f64, f64), t: f64) -> (f64, f64) {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}
fn css(p: &theme::Pal) -> String {
    format!(
        ".smooth .tab {{ border-radius: 6px; padding: 0 6px 0 14px; color: {dim}; transition: background 120ms; }}
.smooth .tab.labelled {{ padding-left: 12px; }}
.smooth .tab.labelled > label {{ margin-left: 2px; }}
.smooth .tab:hover {{ background: {hover}; }}
.smooth .tab.active {{ background: {active}; color: {text}; }}
.smooth .tab button.x {{ min-width: 20px; min-height: 20px; border-radius: 5px; }}
.smooth .tab button.x:hover {{ background: {press}; }}
.smooth button.tool.small {{ min-width: 24px; min-height: 24px; border-radius: 6px; color: {dim}; }}
.smooth .mark {{ background: {accent}; border-radius: 1px; }}
",
        dim = theme::css(p.dim),
        text = theme::css(p.text),
        hover = theme::css(p.hover),
        active = theme::css(p.active),
        press = theme::css(p.active.mix(p.text, 0.12)),
        accent = theme::css(p.accent),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cmd, How};
    use smooth_fs::Entry;

    struct Nobody;
    impl Host for Nobody {
        fn window(&self) -> gtk::Window {
            gtk::Window::new()
        }
        fn location(&self) -> Location {
            Location::Home
        }
        fn selection(&self) -> Vec<Entry> {
            vec![]
        }
        fn go(&self, _: Location, _: How) {}
        fn run(&self, _: Cmd) {}
        fn toast(&self, _: &str) {}
    }
    /// All that needs GTK, since only one thread can have it. Without a display there is nothing to test. No window opens.
    #[test]
    fn labels_and_switches_change_what_is_shown() {
        crate::home::with(|| {
            if gtk::init().is_err() {
                return;
            }
            smooth_kit::start();
            let dir = smooth_kit::store::root().join("files");
            let (a, b) = (dir.join("a"), dir.join("b"));
            [&dir, &a, &b].iter().for_each(|d| std::fs::create_dir_all(d).unwrap());
            let host: Rc<dyn Host> = Rc::new(Nobody);
            crate::side::favorites::check(&host, &a, &b);
            crate::menu::check(&host);

            let (h, f) = (host.clone(), a.clone());
            let s = Strip::new(|_| (), move |id| Some((h.clone(), if id == 1 { Location::Folder(f.clone()) } else { Location::Home })));
            s.set(&[(1, "a".into(), "a".into()), (2, "Home".into(), "".into())], 0, false);
            let spot = |i: usize| (s.chips.borrow()[i].spot.is_visible(), s.chips.borrow()[i].spot.has_css_class("label-green"));
            assert_eq!((spot(0), spot(1)), ((false, false), (false, false)));
            labels::set(&a, Some(3)).unwrap();
            assert_eq!((spot(0), spot(1)), ((true, true), (false, false)));
            assert!(s.chips.borrow()[0].root.has_css_class("active"), "it is still the one in front");
            labels::set(&a, None).unwrap();
            assert_eq!(spot(0), (false, false));

            std::fs::remove_dir_all(&a).unwrap();
            std::fs::remove_dir_all(&b).unwrap();
            crate::view::extra::check(&host, &dir);
        });
    }

    #[test]
    fn tabs_share_the_room() {
        assert_eq!(room(1084, 1), Room { left: 12, wide: 220, visible: 1, plus: 236, arrows: None });
        let r = room(1084, 6);
        assert_eq!((r.wide, r.visible, r.arrows), (166, 6, None));
        let many = room(600, 9);
        assert!(many.visible < 9 && many.wide >= LEAST && many.arrows.is_some(), "{many:?}");
        let (prev, next) = many.arrows.unwrap();
        assert!(prev + ARROW <= many.left && many.left + many.visible as i32 * (many.wide + GAP) - GAP <= next && next + ARROW <= many.plus);
        for w in 0..400 {
            for n in 1..5 {
                let r = room(w, n);
                assert!(r.wide >= 0 && r.visible >= 1, "{w} {n} {r:?}");
            }
        }
    }
    #[test]
    fn the_active_tab_is_always_seen() {
        assert_eq!(reveal(0, 5, 3, 9), 3);
        assert_eq!(reveal(4, 2, 3, 9), 2);
        assert_eq!(reveal(4, 5, 3, 9), 4);
        assert_eq!(reveal(7, 8, 3, 9), 6, "no empty space at the end");
    }
    #[test]
    fn a_dragged_tab_goes_into_the_nearest_gap() {
        let tabs = [(0.0, 100.0), (104.0, 100.0), (208.0, 100.0)];
        assert_eq!([10.0, 60.0, 170.0, 300.0].map(|x| slot_at(&tabs, 0, 3, x)), [0, 1, 2, 3]);
        assert_eq!(slot_at(&tabs, 1, 1, 300.0), 2);
    }
}
