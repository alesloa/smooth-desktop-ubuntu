//! The side pane, the files and the details beside each other, with borders that can be dragged. In a narrow window the
//! panes make room for the files.
use super::lay::{put, Lay};
use super::names;
use crate::details::DetailsPane;
use crate::side::SidePane;
use crate::Host;
use smooth_fs::prefs;
use smooth_kit::anim::Glide;
use smooth_kit::gtk::{self, prelude::*};
use smooth_kit::theme;
use std::cell::{Cell, OnceCell, RefCell};
use std::rc::{Rc, Weak};

pub struct Panes {
    pub root: Lay,
    pub side: SidePane,
    pub details: OnceCell<DetailsPane>,
    files: gtk::Widget,
    lines: [gtk::Box; 2],
    grips: [gtk::Box; 2],
    shade: gtk::Label,
    shaded: Cell<Option<Option<bool>>>,
    host: Rc<dyn Host>,
    /// How wide they are to be, and how much of that is open.
    wide: [Cell<i32>; 2],
    open: RefCell<Vec<Glide>>,
    now: [Cell<i32>; 2],
    pub narrow: Cell<i32>,
}
/// Narrower than that, there is no side pane.
pub const NARROW: i32 = 760;
/// The same for the left one of two sides, which keeps it longer.
pub const NARROW_LEFT: i32 = 500;
const GRIP: i32 = 7;

fn widths(w: i32, narrow: i32, side: i32, details: i32) -> (i32, i32) {
    let side = if w > narrow { side.clamp(140, (w / 2).max(140)) } else { 0 };
    let room = w - side;
    (side, if room >= 500 { details.clamp(180, (room / 2).max(180)) } else { 0 })
}

impl Panes {
    pub fn new(files: &impl IsA<gtk::Widget>, host: &Rc<dyn Host>) -> Rc<Panes> {
        theme::add_css(|p| format!(".smooth .shade {{ background: {}; font-size: 15px; }}\n", theme::css(p.bg.mix(p.accent, 0.3).alpha(0.85))));
        let root = Lay::new(|_, _| (0, 0));
        root.set_hexpand(true);
        root.set_vexpand(true);
        let grip = || gtk::Box::builder().cursor(&gtk::gdk::Cursor::from_name("ew-resize", None).expect("a cursor")).build();
        let s = prefs::settings();
        Rc::new_cyclic(|me: &Weak<Panes>| {
            let p = Panes {
                root,
                side: SidePane::new(host.clone()),
                details: OnceCell::new(),
                files: files.clone().upcast(),
                lines: [super::half::line(), super::half::line()],
                grips: [grip(), grip()],
                shade: gtk::Label::builder().can_target(false).wrap(true).css_classes(["shade"]).build(),
                shaded: Cell::new(None),
                host: host.clone(),
                wide: [Cell::new(s.side_width), Cell::new(s.details_width)],
                open: RefCell::default(),
                now: Default::default(),
                narrow: Cell::new(NARROW),
            };
            p.root.add(&p.files);
            p.root.add(&p.side.widget());
            p.lines.iter().for_each(|l| p.root.add(l));
            p.grips.iter().for_each(|g| p.root.add(g));
            p.root.add(&p.shade);
            p.root.on_place({
                let me = me.clone();
                move |w, h| {
                    if let Some(m) = me.upgrade() {
                        m.place(w, h)
                    }
                }
            });
            for (i, on) in [s.side_pane, s.details_pane].into_iter().enumerate() {
                let (root, weak) = (p.root.downgrade(), me.clone());
                let g = Glide::new(&p.root, f64::from(u8::from(on)), move |_| {
                    if let Some(r) = root.upgrade() {
                        r.queue_allocate()
                    }
                    if let Some(m) = weak.upgrade().filter(|_| i == 1) {
                        m.details_now();
                    }
                });
                p.open.borrow_mut().push(g);
                let drag = gtk::GestureDrag::new();
                let from = Rc::new(Cell::new(0));
                drag.connect_drag_begin({
                    let (me, from) = (me.clone(), from.clone());
                    move |g, _, _| {
                        g.set_state(gtk::EventSequenceState::Claimed);
                        if let Some(m) = me.upgrade() {
                            from.set(m.now[i].get())
                        }
                    }
                });
                drag.connect_drag_update({
                    let me = me.clone();
                    move |g, _, _| {
                        let Some(m) = me.upgrade() else { return };
                        // The grip moves along, so its own offsets say nothing.
                        let (Some((x, _)), Some(w)) = (g.start_point(), g.widget()) else { return };
                        let at = g.offset().map_or(x, |o| x + o.0);
                        let Some(p) = w.compute_point(&m.root, &smooth_kit::graphene::Point::new(at as f32, 0.0)) else { return };
                        let x = p.x() as i32;
                        m.wide[i].set(if i == 0 { x } else { m.root.width() - x });
                        m.root.queue_allocate();
                    }
                });
                drag.connect_drag_end({
                    let me = me.clone();
                    move |_, _, _| {
                        let Some(m) = me.upgrade() else { return };
                        let v = m.now[i].get();
                        m.wide[i].set(v);
                        prefs::change(|s| if i == 0 { s.side_width = v } else { s.details_width = v });
                    }
                });
                p.grips[i].add_controller(drag);
            }
            p
        })
    }
    /// The settings are others.
    pub fn follow(self: &Rc<Self>, s: &prefs::Settings) {
        self.wide[0].set(s.side_width);
        self.wide[1].set(s.details_width);
        if s.details_pane {
            self.details_now();
        }
        let open = self.open.borrow().clone();
        for (g, on) in open.iter().zip([s.side_pane, s.details_pane]) {
            g.to(f64::from(u8::from(on)), 180);
        }
        self.root.queue_allocate();
    }
    pub fn details_open(&self) -> bool {
        self.open.borrow().get(1).is_some_and(|g| g.target() > 0.0)
    }
    /// It is made when it is wanted for the first time.
    pub fn details_now(&self) -> Option<&DetailsPane> {
        if !self.details_open() {
            return None;
        }
        Some(self.details.get_or_init(|| {
            let d = DetailsPane::new(self.host.clone());
            d.widget().insert_after(&self.root, Some(&self.side.widget()));
            d
        }))
    }
    /// Where a dragged tab would go: `Some(true)` is the right half, `None` inside is all of it.
    pub fn shade(&self, part: Option<Option<bool>>) {
        if self.shaded.replace(part) != part {
            self.shade.set_text(match part.flatten() {
                Some(true) => names::release_right(),
                Some(false) => names::release_left(),
                None => "",
            });
            self.root.queue_allocate();
        }
    }
    fn place(&self, w: i32, h: i32) {
        let open = self.open.borrow();
        let (side, details) = widths(w, self.narrow.get(), self.wide[0].get(), self.wide[1].get());
        self.now[0].set(side);
        self.now[1].set(details);
        let part = |i: usize, v: i32| open.get(i).map_or(0, |g| (f64::from(v) * g.value()).round() as i32);
        let (s, d) = (part(0, side), part(1, details));
        put(&self.side.widget(), s - side, 0, if s > 0 { side } else { 0 }, h);
        put(&self.lines[0], s, 0, i32::from(s > 0), h);
        put(&self.grips[0], s - GRIP / 2, 0, if s > 0 { GRIP } else { 0 }, h);
        let left = s + i32::from(s > 0);
        put(&self.files, left, 0, (w - left - d).max(1), h);
        if let Some(p) = self.details.get() {
            put(&p.widget(), w - d, 0, if d > 0 { details } else { 0 }, h);
        }
        put(&self.lines[1], w - d, 0, i32::from(d > 0), h);
        put(&self.grips[1], w - d - GRIP / 2, 0, if d > 0 { GRIP } else { 0 }, h);
        let (x, wide) = match self.shaded.get() {
            None => (0, 0),
            Some(None) => (left, w - left - d),
            Some(Some(right)) => (if right { w / 2 } else { 0 }, w / 2),
        };
        put(&self.shade, x, 0, wide, h);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_files_keep_their_room() {
        assert_eq!(widths(1084, NARROW, 230, 260), (230, 260));
        assert_eq!(widths(700, NARROW, 230, 260), (0, 260), "no side pane in a narrow window");
        assert_eq!(widths(460, NARROW, 230, 260), (0, 0));
        for w in 0..1500 {
            let (s, d) = widths(w, NARROW_LEFT, 2000, 2000);
            assert!(s + d <= w.max(1), "{w}");
        }
    }
}
