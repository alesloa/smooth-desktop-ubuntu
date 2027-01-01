//! The pages on the left, wide with their names or narrow. One highlight glides after the pointer, and the marker to the
//! page that was chosen.
use crate::model::{Page, PAGES};
use smooth_kit::anim::Glide;
use smooth_kit::gtk::{self, graphene, gsk, pango, prelude::*, subclass::prelude::*};
use smooth_kit::{glib, icon, pal, theme, Color};
use std::cell::{Cell, OnceCell, RefCell};

const NARROW: f32 = 48.0;
const WIDE: f32 = 220.0;
const TOP: f32 = 56.0;
const STEP: f32 = 39.0;

#[derive(Clone, Copy, PartialEq)]
enum Hit {
    Menu,
    Page(usize),
}
struct Moves {
    width: Glide,
    /// The edges of the marker: the one ahead is faster.
    top: Glide,
    bottom: Glide,
    over: Glide,
    lit: Glide,
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Nav {
        pub(super) moves: OnceCell<Moves>,
        pub(super) page: Cell<usize>,
        pub(super) hit: Cell<Option<Hit>>,
        pub(super) go: RefCell<Option<Box<dyn Fn(Page)>>>,
        pub(super) turned: RefCell<Option<Box<dyn Fn(bool)>>>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for Nav {
        const NAME: &'static str = "SmoothTaskNav";
        type Type = super::Nav;
        type ParentType = gtk::Widget;
        fn class_init(c: &mut Self::Class) {
            c.set_accessible_role(gtk::AccessibleRole::Navigation);
        }
    }
    impl ObjectImpl for Nav {}
    impl WidgetImpl for Nav {
        fn measure(&self, side: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            let n = if side == gtk::Orientation::Horizontal { self.moves.get().map_or(NARROW, |m| m.width.value() as f32) } else { TOP + STEP * PAGES.len() as f32 };
            (n.round() as i32, n.round() as i32, -1, -1)
        }
        fn snapshot(&self, s: &gtk::Snapshot) {
            let (p, w, h) = (pal(), self.obj().width() as f32, self.obj().height() as f32);
            let Some(m) = self.moves.get() else { return };
            let bg = p.bg.mix(p.text, 0.028);
            let whole = graphene::Rect::new(0.0, 0.0, w, h);
            s.push_clip(&whole);
            s.append_color(&theme::rgba(bg), &whole);
            let pill = |top: f32, bottom: f32, c: Color| {
                let r = graphene::Rect::new(4.0, top, w - 8.0, bottom - top);
                s.push_rounded_clip(&gsk::RoundedRect::from_rect(r, 10.0));
                s.append_color(&theme::rgba(c), &r);
                s.pop();
            };
            let lit = m.lit.value() as f32;
            if self.hit.get() == Some(Hit::Menu) {
                pill(10.0, 46.0, p.hover);
            } else if lit > 0.01 {
                let y = m.over.value() as f32;
                pill(y, y + STEP - 3.0, bg.mix(p.active, lit * 0.6));
            }
            pill(m.top.value() as f32, m.bottom.value() as f32, p.active);
            let sign = |name: &str, y: f32, c: Color| {
                let l = self.obj().create_pango_layout(Some(icon::sign(name).encode_utf8(&mut [0; 4])));
                let mut d = pango::FontDescription::from_string(icon::FONT);
                d.set_absolute_size(f64::from(20 * pango::SCALE));
                l.set_font_description(Some(&d));
                let (lw, lh) = l.pixel_size();
                s.save();
                s.translate(&graphene::Point::new(((NARROW - lw as f32) / 2.0).round(), (y - lh as f32 / 2.0).round()));
                s.append_layout(&l, &theme::rgba(c));
                s.restore();
            };
            sign("navigation", 28.0, p.text);
            let open = ((w - NARROW) / (WIDE - NARROW)).clamp(0.0, 1.0);
            for (i, (page, _, name)) in PAGES.iter().enumerate() {
                let y = TOP + i as f32 * STEP + STEP / 2.0 + 0.5;
                sign(name, y, if i == self.page.get() { p.accent } else { p.text });
                // The names come while there is room for them.
                if open > 0.02 {
                    let l = self.obj().create_pango_layout(Some(page.title()));
                    l.set_width((WIDE - NARROW - 12.0) as i32 * pango::SCALE);
                    l.set_ellipsize(pango::EllipsizeMode::End);
                    s.save();
                    s.translate(&graphene::Point::new(NARROW - 8.0 * (1.0 - open), (y - l.pixel_size().1 as f32 / 2.0).round()));
                    s.append_layout(&l, &theme::rgba(p.text.alpha(open)));
                    s.restore();
                }
            }
            s.pop();
        }
    }
}
glib::wrapper! {
    pub struct Nav(ObjectSubclass<imp::Nav>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

fn pill(i: usize) -> f64 {
    f64::from(TOP + i as f32 * STEP + 2.0)
}
fn find(y: f64) -> Option<Hit> {
    let y = y as f32;
    if (6.0..50.0).contains(&y) {
        return Some(Hit::Menu);
    }
    let i = ((y - TOP) / STEP).floor();
    (i >= 0.0 && (i as usize) < PAGES.len()).then_some(Hit::Page(i as usize))
}

impl Nav {
    pub fn new(wide: bool, go: impl Fn(Page) + 'static, turned: impl Fn(bool) + 'static) -> Nav {
        let n: Nav = glib::Object::builder().property("has-tooltip", true).property("vexpand", true).build();
        let draw = |at: f64| {
            let me = n.downgrade();
            Glide::new(&n, at, move |_| me.upgrade().iter().for_each(|n| n.queue_draw()))
        };
        let me = n.downgrade();
        let width = Glide::new(&n, f64::from(if wide { WIDE } else { NARROW }), move |_| me.upgrade().iter().for_each(|n| n.queue_resize()));
        let end = f64::from(STEP - 3.0);
        let moves = Moves { width, top: draw(pill(0)), bottom: draw(pill(0) + end), over: draw(pill(0)), lit: draw(0.0) };
        let _ = n.imp().moves.set(moves);
        *n.imp().go.borrow_mut() = Some(Box::new(go));
        *n.imp().turned.borrow_mut() = Some(Box::new(turned));

        let motion = gtk::EventControllerMotion::new();
        let me = n.downgrade();
        motion.connect_motion(move |_, _, y| me.upgrade().iter().for_each(|n| n.over(find(y))));
        let me = n.downgrade();
        motion.connect_leave(move |_| me.upgrade().iter().for_each(|n| n.over(None)));
        n.add_controller(motion);
        let click = gtk::GestureClick::new();
        let me = n.downgrade();
        click.connect_pressed(move |_, _, _, y| {
            let Some(n) = me.upgrade() else { return };
            match find(y) {
                Some(Hit::Menu) => n.turn(),
                Some(Hit::Page(i)) => n.imp().go.borrow().iter().for_each(|go| go(PAGES[i].0)),
                None => {}
            }
        });
        n.add_controller(click);
        n.connect_query_tooltip(|n, _, y, _, tip| {
            // The names are there already.
            let Some(Hit::Page(i)) = find(y.into()).filter(|_| n.width() < WIDE as i32) else { return false };
            tip.set_text(Some(PAGES[i].0.title()));
            true
        });
        let me = n.downgrade();
        theme::on_change(move |_| me.upgrade().iter().for_each(|n| n.queue_draw()));
        n
    }
    fn moves(&self) -> &Moves {
        self.imp().moves.get().expect("made in new")
    }
    pub fn turn(&self) {
        let wide = self.moves().width.target() < f64::from(WIDE);
        self.moves().width.to(f64::from(if wide { WIDE } else { NARROW }), 220);
        self.imp().turned.borrow().iter().for_each(|f| f(wide));
    }
    pub fn set_page(&self, p: Page) {
        let i = PAGES.iter().position(|x| x.0 == p.listed()).unwrap_or(0);
        let (down, m) = (i > self.imp().page.replace(i), self.moves());
        let (top, bottom) = (pill(i), pill(i) + f64::from(STEP - 3.0));
        m.top.to(top, if down { 260 } else { 170 });
        m.bottom.to(bottom, if down { 170 } else { 260 });
        self.queue_draw();
    }
    fn over(&self, h: Option<Hit>) {
        if self.imp().hit.replace(h) == h {
            return;
        }
        let m = self.moves();
        if let Some(Hit::Page(i)) = h {
            if m.lit.value() < 0.05 {
                m.over.jump(pill(i))
            } else {
                m.over.to(pill(i), 140)
            }
            m.lit.to(1.0, 120);
        } else {
            m.lit.to(0.0, 160);
        }
        self.queue_draw();
    }
}
