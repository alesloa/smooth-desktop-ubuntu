//! The table of all pages. It paints only what is on the screen and keeps its texts laid out, so that hundreds of rows
//! can change each second at little cost. It knows its rows and what is chosen; what happens to them is told to the app.
use crate::model::{find_marks, order, skip_header, Align, Col, Page, Row};
use smooth_kit::gtk::{self, gdk, graphene, gsk, pango, prelude::*, subclass::prelude::*};
use smooth_kit::{glib, icon, pal, theme, Color};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

pub const ROW_H: f32 = 28.0;
const MIN_W: f32 = 48.0;
const MAX_W: f32 = 900.0;
/// What the column that takes the rest has at least.
const REST_W: f32 = 200.0;

/// A column on the screen.
#[derive(Clone, Debug)]
pub struct Shown {
    /// Its number in `columns()`.
    pub idx: usize,
    pub col: Col,
    pub w: f32,
    /// The sum in the head, and its heat in percent.
    pub head: Option<(String, f32)>,
}
#[derive(Clone, Default)]
pub struct View {
    pub page: Page,
    pub cols: Vec<Shown>,
    pub rows: Vec<Row>,
    pub sort: (usize, bool),
    /// What is marked in the cells.
    pub search: String,
    /// What stands there when there are no rows.
    pub empty: &'static str,
}
pub enum Event {
    /// The chosen rows are others now.
    Chosen,
    Toggle(String),
    /// A click on the head of this column.
    Sort(usize),
    Width(usize, f32),
    /// The button went up after that.
    WidthDone,
    /// The shown column, and the gap it goes to.
    Move(usize, usize),
    /// At a point of the table.
    Menu(f64, f64),
    HeadMenu(f64, f64),
    /// The pointer left the rows: their order may change again.
    Left,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hit {
    None,
    /// The number among the shown columns.
    Head(usize),
    /// The border right of this one.
    Border(usize),
    Row(usize),
    Arrow(usize),
}
#[derive(Clone, Copy)]
enum Drag {
    Width { at: usize, w: f32 },
    Head { at: usize, x: f32, moving: bool },
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Font {
    Ui,
    Bold,
    Small,
    Big,
    Mid,
    Sign,
}
struct Text {
    layout: pango::Layout,
    w: f32,
    h: f32,
    /// Cut to this width, if at all.
    cut: f32,
    used: u32,
}

mod imp {
    use super::*;

    #[derive(glib::Properties)]
    #[properties(wrapper_type = super::Table)]
    pub struct Table {
        #[property(get, set = Self::set_h, nullable, override_interface = gtk::Scrollable)]
        hadjustment: RefCell<Option<gtk::Adjustment>>,
        #[property(get, set = Self::set_v, nullable, override_interface = gtk::Scrollable)]
        vadjustment: RefCell<Option<gtk::Adjustment>>,
        #[property(get, set, override_interface = gtk::Scrollable, builder(gtk::ScrollablePolicy::Minimum))]
        hscroll_policy: Cell<gtk::ScrollablePolicy>,
        #[property(get, set, override_interface = gtk::Scrollable, builder(gtk::ScrollablePolicy::Minimum))]
        vscroll_policy: Cell<gtk::ScrollablePolicy>,
        watch: RefCell<Vec<(gtk::Adjustment, glib::SignalHandlerId)>>,
        pub(super) view: RefCell<View>,
        pub(super) chosen: RefCell<HashSet<String>>,
        /// Where the keys are, and where a range with Shift begins.
        pub(super) cursor: RefCell<Option<String>>,
        pub(super) anchor: RefCell<Option<String>>,
        pub(super) pointer: Cell<Option<(f32, f32)>>,
        /// How far the list has moved by itself to keep a row under the pointer, and whether it does so right now.
        pub(super) slid: Cell<f64>,
        pub(super) slides: Cell<bool>,
        pub(super) hit: Cell<Hit>,
        pub(super) drag: Cell<Option<Drag>>,
        pub(super) tell: RefCell<Option<Box<dyn Fn(Event)>>>,
        texts: RefCell<HashMap<(u8, String), Text>>,
        paints: Cell<u32>,
        icons: RefCell<HashMap<String, gtk::IconPaintable>>,
    }
    impl Default for Table {
        fn default() -> Self {
            Table {
                hadjustment: RefCell::default(),
                vadjustment: RefCell::default(),
                hscroll_policy: Cell::new(gtk::ScrollablePolicy::Minimum),
                vscroll_policy: Cell::new(gtk::ScrollablePolicy::Minimum),
                watch: RefCell::default(),
                view: RefCell::default(),
                chosen: RefCell::default(),
                cursor: RefCell::default(),
                anchor: RefCell::default(),
                pointer: Cell::default(),
                slid: Cell::default(),
                slides: Cell::default(),
                hit: Cell::new(Hit::None),
                drag: Cell::default(),
                tell: RefCell::default(),
                texts: RefCell::default(),
                paints: Cell::default(),
                icons: RefCell::default(),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Table {
        const NAME: &'static str = "SmoothTaskTable";
        type Type = super::Table;
        type ParentType = gtk::Widget;
        type Interfaces = (gtk::Scrollable,);

        fn class_init(c: &mut Self::Class) {
            c.set_accessible_role(gtk::AccessibleRole::TreeGrid);
        }
    }
    #[glib::derived_properties]
    impl ObjectImpl for Table {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().listen();
        }
    }
    impl ScrollableImpl for Table {}
    impl WidgetImpl for Table {
        fn measure(&self, side: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            if side == gtk::Orientation::Horizontal {
                (200, 800, -1, -1)
            } else {
                (120, 480, -1, -1)
            }
        }
        fn size_allocate(&self, w: i32, h: i32, base: i32) {
            self.parent_size_allocate(w, h, base);
            self.scroll_room();
        }
        fn system_setting_changed(&self, s: &gtk::SystemSetting) {
            self.parent_system_setting_changed(s);
            self.forget();
        }
        fn snapshot(&self, s: &gtk::Snapshot) {
            self.paint(s);
        }
    }

    impl Table {
        /// Texts and icons are made anew: another font, another size of the screen.
        fn forget(&self) {
            self.texts.borrow_mut().clear();
            self.icons.borrow_mut().clear();
            self.obj().queue_draw();
        }
        fn set_h(&self, a: Option<gtk::Adjustment>) {
            self.follow(&self.hadjustment, a);
        }
        fn set_v(&self, a: Option<gtk::Adjustment>) {
            self.follow(&self.vadjustment, a);
        }
        fn follow(&self, which: &RefCell<Option<gtk::Adjustment>>, a: Option<gtk::Adjustment>) {
            if let Some(old) = which.take() {
                let mut w = self.watch.borrow_mut();
                if let Some(i) = w.iter().position(|x| x.0 == old) {
                    let (a, id) = w.remove(i);
                    a.disconnect(id);
                }
            }
            if let Some(a) = &a {
                let me = self.obj().downgrade();
                let id = a.connect_value_changed(move |_| {
                    if let Some(t) = me.upgrade() {
                        // Somebody has scrolled: there is no way back to where it was.
                        if !t.imp().slides.get() {
                            t.imp().slid.set(0.0);
                        }
                        // The rows move under a pointer that stands still.
                        t.point();
                        t.queue_draw();
                    }
                });
                self.watch.borrow_mut().push((a.clone(), id));
            }
            *which.borrow_mut() = a;
            self.scroll_room();
        }
        /// Tells the scroll bars how much there is.
        pub(super) fn scroll_room(&self) {
            let (w, h) = (self.obj().width() as f64, self.obj().height() as f64);
            let (wide, rows) = {
                let v = self.view.borrow();
                (f64::from(*borders(&v.cols, w as f32).last().unwrap_or(&0.0)), v.rows.len() as f64 * f64::from(ROW_H) + f64::from(self.head_h()))
            };
            // Copied out: telling them calls back.
            let (ha, va) = (self.hadjustment.borrow().clone(), self.vadjustment.borrow().clone());
            for (a, all, page) in [(ha, wide, w), (va, rows, h)] {
                if let Some(a) = a {
                    let all = all.max(page);
                    a.configure(a.value().clamp(0.0, all - page), 0.0, all, f64::from(ROW_H), (page * 0.9).max(1.0), page);
                }
            }
        }
        pub(super) fn head_h(&self) -> f32 {
            if self.view.borrow().page == Page::Processes {
                56.0
            } else {
                36.0
            }
        }
        pub(super) fn at(&self) -> (f32, f32) {
            let v = |a: &RefCell<Option<gtk::Adjustment>>| a.borrow().as_ref().map_or(0.0, |a| a.value()) as f32;
            (v(&self.hadjustment), v(&self.vadjustment))
        }

        /// Lays a text out once and paints it at the left or the right of a place, in its middle.
        #[allow(clippy::too_many_arguments)]
        fn text(&self, s: &gtk::Snapshot, font: Font, t: &str, (l, top, r, b): (f32, f32, f32, f32), align: Align, c: Color, marks: &str) {
            let room = r - l;
            if t.is_empty() || room < 4.0 {
                return;
            }
            let mut texts = self.texts.borrow_mut();
            let key = (font as u8, t.to_string());
            let e = texts.entry(key).or_insert_with(|| {
                let layout = self.obj().create_pango_layout(Some(t));
                let (size, weight) = match font {
                    Font::Ui => (13, pango::Weight::Normal),
                    Font::Bold => (13, pango::Weight::Semibold),
                    Font::Small => (12, pango::Weight::Normal),
                    Font::Big => (19, pango::Weight::Normal),
                    Font::Mid => (16, pango::Weight::Normal),
                    Font::Sign => (14, pango::Weight::Normal),
                };
                let mut d = pango::FontDescription::new();
                d.set_family(if font == Font::Sign { icon::FONT } else { "Selawik, sans-serif" });
                d.set_absolute_size(f64::from(size * pango::SCALE));
                d.set_weight(weight);
                layout.set_font_description(Some(&d));
                // A command can have lines and can be longer than any screen.
                layout.set_single_paragraph_mode(true);
                if t.len() > 1000 {
                    layout.set_text(t.char_indices().nth(400).map_or(t, |(i, _)| &t[..i]));
                }
                let (w, h) = layout.pixel_size();
                Text { layout, w: w as f32, h: h as f32, cut: 0.0, used: 0 }
            });
            e.used = self.paints.get();
            let cut = if e.w > room { room.floor() } else { 0.0 };
            if cut != e.cut {
                e.cut = cut;
                e.layout.set_width(if cut > 0.0 { cut as i32 * pango::SCALE } else { -1 });
                e.layout.set_ellipsize(if cut > 0.0 { pango::EllipsizeMode::End } else { pango::EllipsizeMode::None });
            }
            let x = if align == Align::Right { r - e.w.min(room) } else { l };
            let at = graphene::Point::new(x.round(), ((top + b - e.h) / 2.0).round());
            for m in find_marks(t, marks) {
                let pos = |i: usize| e.layout.index_to_pos(i as i32).x() as f32 / pango::SCALE as f32;
                let (from, to) = (pos(m.start), pos(m.end).min(room));
                if from < room && to > from {
                    let r = graphene::Rect::new(at.x() + from - 1.0, at.y() - 1.0, to - from + 2.0, e.h + 2.0);
                    s.push_rounded_clip(&gsk::RoundedRect::from_rect(r, 3.0));
                    s.append_color(&theme::rgba(pal().accent.alpha(0.42)), &r);
                    s.pop();
                }
            }
            s.save();
            s.translate(&at);
            s.append_layout(&e.layout, &theme::rgba(c));
            s.restore();
        }
        fn icon(&self, s: &gtk::Snapshot, name: Option<&str>, x: f32, y: f32) {
            const USUAL: &str = "application-x-executable";
            let name = name.filter(|n| !n.is_empty()).unwrap_or(USUAL);
            let mut icons = self.icons.borrow_mut();
            let p = icons.entry(name.to_string()).or_insert_with(|| {
                let (w, scale) = (self.obj(), self.obj().scale_factor());
                if name.starts_with('/') {
                    return gtk::IconPaintable::for_file(&smooth_kit::gio::File::for_path(name), 16, scale);
                }
                let theme = gtk::IconTheme::for_display(&w.display());
                // Not as a second name for the theme: it would take that one before it looks where programs put their own.
                let name = if theme.has_icon(name) { name } else { USUAL };
                theme.lookup_icon(name, &[], 16, scale, gtk::TextDirection::Ltr, gtk::IconLookupFlags::PRELOAD)
            });
            s.save();
            s.translate(&graphene::Point::new(x, y));
            p.snapshot(s, 16.0, 16.0);
            s.restore();
        }

        fn paint(&self, s: &gtk::Snapshot) {
            let (p, v) = (pal(), self.view.borrow());
            let (w, h) = (self.obj().width() as f32, self.obj().height() as f32);
            let (sx, sy) = self.at();
            let head = self.head_h();
            let xs: Vec<f32> = borders(&v.cols, w).iter().map(|x| (x - sx).round()).collect();
            self.paints.set(self.paints.get().wrapping_add(1));
            let fill = |c: Color, l: f32, t: f32, r: f32, b: f32| {
                if r > l && b > t {
                    s.append_color(&theme::rgba(c), &graphene::Rect::new(l, t, r - l, b - t))
                }
            };
            let (heat0, heat1) = (p.bg.mix(p.accent, 0.14), p.bg.mix(p.accent, 0.55));
            let heat = |v: f32, scale: f32| heat0.mix(heat1, (v / scale).clamp(0.0, 1.0).sqrt());
            let seen = |i: usize| xs[i + 1] > 0.0 && xs[i] < w;
            let hit = self.hit.get();

            s.push_clip(&graphene::Rect::new(0.0, head, w, (h - head).max(0.0)));
            let first = (sy / ROW_H).floor().max(0.0) as usize;
            let last = ((sy + h - head) / ROW_H).ceil().max(0.0) as usize;
            let chosen = self.chosen.borrow();
            let cursor = self.cursor.borrow();
            let tree = matches!(v.page, Page::Processes | Page::Users);
            for (i, row) in v.rows.iter().enumerate().take(last).skip(first) {
                let top = (head + i as f32 * ROW_H - sy).round();
                let bottom = top + ROW_H;
                if row.header {
                    self.text(s, Font::Bold, &row.cells[0], (xs[0] + 12.0, top, w, bottom), Align::Left, p.dim.mix(p.text, 0.45), "");
                    continue;
                }
                let picked = chosen.contains(&row.key);
                let over = matches!(hit, Hit::Row(j) | Hit::Arrow(j) if j == i);
                let base = if picked {
                    p.active
                } else if over {
                    p.hover
                } else {
                    p.bg
                };
                fill(base, 0.0, top, w, bottom);
                for (n, c) in v.cols.iter().enumerate().filter(|(n, _)| seen(*n)) {
                    let (l, r) = (xs[n], xs[n + 1]);
                    let mut ink = p.text;
                    if let Some(Some((v, scale))) = row.heat.get(c.idx) {
                        let c = heat(*v, *scale).mix(
                            p.text,
                            if picked {
                                0.08
                            } else if over {
                                0.04
                            } else {
                                0.0
                            },
                        );
                        fill(c, l, top, r, bottom);
                        if *v < 0.05 {
                            ink = p.dim;
                        }
                    }
                    let Some(text) = row.cells.get(c.idx) else { continue };
                    if c.idx == 0 {
                        if tree && row.expandable {
                            let x = l + 8.0 + row.depth as f32 * 22.0;
                            let sign = icon::sign(if row.expanded { "chevron_down" } else { "chevron_right" });
                            self.text(s, Font::Sign, sign.encode_utf8(&mut [0; 4]), (x, top, x + 18.0, bottom), Align::Left, p.dim, "");
                        }
                        if has_icon(v.page) {
                            let x = l + name_x(v.page, row) - 24.0;
                            if x + 16.0 < r {
                                if v.page == Page::Users && row.depth == 0 && row.icon.is_none() {
                                    self.text(s, Font::Sign, icon::sign("person").encode_utf8(&mut [0; 4]), (x, top, x + 18.0, bottom), Align::Left, p.dim, "");
                                } else {
                                    self.icon(s, row.icon.as_deref(), x, top + (ROW_H - 16.0) / 2.0);
                                }
                            }
                        }
                        self.text(s, Font::Ui, text, (l + name_x(v.page, row), top, r - 8.0, bottom), Align::Left, p.text, &v.search);
                        continue;
                    }
                    if (v.page == Page::Processes && c.idx == 7 || v.page == Page::Services && c.idx == 3) && row.sev > 0 {
                        ink = match row.sev {
                            3.. => p.bad,
                            2 => p.warn,
                            _ => p.dim,
                        };
                    }
                    let marks = if c.col.align == Align::Left || c.col.title == "PID" { v.search.as_str() } else { "" };
                    self.text(s, Font::Ui, text, (l + 8.0, top, r - 8.0, bottom), c.col.align, ink, marks);
                }
                for (pair, x) in v.cols.windows(2).zip(&xs[1..]) {
                    if pair.iter().any(|c| c.col.metric.is_some()) {
                        fill(p.line, *x, top, x + 1.0, bottom);
                    }
                }
                // Where the keys are, when that is another row than the chosen ones.
                if !picked && cursor.as_deref() == Some(row.key.as_str()) && self.obj().has_focus() && !chosen.is_empty() {
                    fill(p.accent, 0.0, top + 6.0, 2.0, bottom - 6.0);
                }
            }
            if v.rows.is_empty() {
                let wide = self.obj().create_pango_layout(Some(v.empty)).pixel_size().0 as f32;
                self.text(s, Font::Ui, v.empty, (((w - wide) / 2.0).max(0.0), head + 30.0, w, head + 70.0), Align::Left, p.dim, "");
            }
            s.pop();

            let big = v.page == Page::Processes;
            s.push_clip(&graphene::Rect::new(0.0, 0.0, w, head));
            fill(p.bg, 0.0, 0.0, w, head);
            for (i, c) in v.cols.iter().enumerate().filter(|(i, _)| seen(*i)) {
                let (l, r) = (xs[i], xs[i + 1]);
                let (over, sorted) = (hit == Hit::Head(i), v.sort.0 == c.idx);
                let warm = c.head.as_ref().filter(|_| c.col.metric.is_some()).map(|h| heat(h.1, 100.0));
                let back = match warm {
                    Some(f) if sorted => f.mix(p.text, 0.10),
                    Some(f) if over => f.mix(p.text, 0.06),
                    Some(f) => f,
                    None if sorted || over => p.hover,
                    None => p.bg,
                };
                fill(back, l, 0.0, r, head);
                let dim = if p.dim.contrast(back) < 3.5 { p.dim.mix(p.text, 0.6) } else { p.dim };
                match &c.head {
                    Some((sum, _)) if big => {
                        // `1,234 Mbps` in the size of `72%` would be wider than its column.
                        let font = if sum.chars().count() > 9 { Font::Mid } else { Font::Big };
                        self.text(s, font, sum, (l + 8.0, 8.0, r - 8.0, 32.0), Align::Right, p.text, "");
                        self.text(s, Font::Small, c.col.title, (l + 8.0, 32.0, r - 8.0, head - 4.0), Align::Right, dim, "");
                    }
                    _ => {
                        let from = l + if i == 0 { 20.0 } else { 8.0 };
                        // The arrow has the corner above small titles, and the right end beside others.
                        let to = r - if sorted && !big && c.col.align == Align::Left { 24.0 } else { 8.0 };
                        let (font, ink, top) = if big { (Font::Small, dim, 28.0) } else { (Font::Bold, p.text, 0.0) };
                        self.text(s, font, c.col.title, (from, top, to, head - if big { 2.0 } else { 0.0 }), c.col.align, ink, "");
                    }
                }
                if sorted {
                    let sign = icon::sign(if v.sort.1 { "chevron_down" } else { "chevron_up" });
                    let (x, y) = if c.col.metric.is_some() && big { ((l + r) / 2.0 - 7.0, -1.0) } else { (r - 20.0, -1.0) };
                    self.text(s, Font::Sign, sign.encode_utf8(&mut [0; 4]), (x, y, x + 16.0, y + 14.0), Align::Left, dim, "");
                }
                if i > 0 {
                    fill(p.line, l, 0.0, l + 1.0, head);
                }
            }
            fill(p.line, 0.0, head - 1.0, w, head);
            if let Hit::Border(i) = hit {
                fill(p.accent, xs[i + 1] - 1.0, 0.0, xs[i + 1] + 1.0, head);
            }
            // Where the column somebody holds would go.
            if let (Some(Drag::Head { at, moving: true, .. }), Some((x, _))) = (self.drag.get(), self.pointer.get()) {
                if let Some(gap) = order::drop_gap(&xs, at, x) {
                    fill(p.accent, xs[gap] - 2.0, 0.0, xs[gap] + 1.0, head);
                }
            }
            s.pop();

            let now = self.paints.get();
            let mut texts = self.texts.borrow_mut();
            if texts.len() > 1500 {
                texts.retain(|_, t| now.wrapping_sub(t.used) < 4);
            }
        }

        pub(super) fn find(&self, x: f32, y: f32) -> Hit {
            let v = self.view.borrow();
            let (sx, sy) = self.at();
            let xs = borders(&v.cols, self.obj().width() as f32);
            let (x, head) = (x + sx, self.head_h());
            if y < 0.0 || x < 0.0 || xs.last().is_none_or(|e| x > *e + 5.0) {
                return Hit::None;
            }
            if y < head {
                if let Some(i) = (0..v.cols.len()).find(|&i| v.cols[i].col.w > 0.0 && (x - xs[i + 1]).abs() <= 5.0) {
                    return Hit::Border(i);
                }
                return (0..v.cols.len()).find(|&i| x >= xs[i] && x < xs[i + 1]).map_or(Hit::None, Hit::Head);
            }
            let i = ((y - head + sy) / ROW_H) as usize;
            match v.rows.get(i) {
                Some(r) if !r.header => {
                    let arrow = 4.0 + r.depth as f32 * 22.0;
                    if r.expandable && matches!(v.page, Page::Processes | Page::Users) && (arrow..arrow + 26.0).contains(&x) {
                        Hit::Arrow(i)
                    } else {
                        Hit::Row(i)
                    }
                }
                _ => Hit::None,
            }
        }
        /// The text of a cell that is cut, or why a process is odd.
        pub(super) fn tip(&self, x: f32, y: f32) -> Option<(String, gdk::Rectangle)> {
            let Hit::Row(i) = self.find(x, y) else { return None };
            let v = self.view.borrow();
            let (sx, sy) = self.at();
            let xs = borders(&v.cols, self.obj().width() as f32);
            let n = (0..v.cols.len()).find(|&n| x + sx >= xs[n] && x + sx < xs[n + 1])?;
            let (row, c) = (&v.rows[i], &v.cols[n]);
            let area = gdk::Rectangle::new((xs[n] - sx) as i32, (self.head_h() + i as f32 * ROW_H - sy) as i32, (xs[n + 1] - xs[n]) as i32, ROW_H as i32);
            if !row.tip.is_empty() && (v.page == Page::Processes && c.idx == 7 || v.page == Page::Startup && c.idx == 0) {
                return Some((row.tip.clone(), area));
            }
            let text = row.cells.get(c.idx).filter(|t| !t.is_empty())?;
            let wide = self.texts.borrow().get(&(Font::Ui as u8, text.clone())).map_or(0.0, |t| t.w);
            let from = if c.idx == 0 { name_x(v.page, row) } else { 8.0 };
            (from + wide + 8.0 > xs[n + 1] - xs[n]).then(|| (tip_text(text), area))
        }
    }
}

glib::wrapper! {
    pub struct Table(ObjectSubclass<imp::Table>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Scrollable;
}
impl Default for Table {
    fn default() -> Table {
        glib::Object::builder().property("focusable", true).property("has-tooltip", true).build()
    }
}

fn has_icon(p: Page) -> bool {
    matches!(p, Page::Processes | Page::Users | Page::Details | Page::Startup | Page::History)
}
/// Where the text of the first column begins: after the arrow of a group and the icon.
fn name_x(page: Page, row: &Row) -> f32 {
    let arrow = if matches!(page, Page::Processes | Page::Users) { 18.0 } else { 0.0 };
    12.0 + row.depth as f32 * 22.0 + arrow + if has_icon(page) { 24.0 } else { 0.0 }
}
/// The left end of each column and the right end of the last one.
fn borders(cols: &[Shown], room: f32) -> Vec<f32> {
    let fixed: f32 = cols.iter().filter(|c| c.col.w > 0.0).map(|c| c.w).sum();
    let mut x = 0.0;
    std::iter::once(0.0)
        .chain(cols.iter().map(|c| {
            x += if c.col.w > 0.0 { c.w } else { (room - fixed).max(REST_W) };
            x
        }))
        .collect()
}
/// A command can be longer than the window is high.
fn tip_text(s: &str) -> String {
    match s.char_indices().nth(600) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.into(),
    }
}

/// What Left or Right does on a row.
#[derive(PartialEq, Debug)]
enum Side {
    Toggle,
    Go(usize),
    Stay,
}
/// As in a tree: Right opens a group, then goes into it. Left closes it, and on a process inside goes up to its group.
fn side_key(rows: &[Row], at: usize, right: bool) -> Side {
    let r = &rows[at];
    match (right, r.expandable && r.expanded) {
        (true, true) if rows.get(at + 1).is_some_and(|n| n.depth > r.depth) => Side::Go(at + 1),
        (true, false) if r.expandable => Side::Toggle,
        (false, true) => Side::Toggle,
        (false, false) => rows[..at].iter().rposition(|p| !p.header && p.depth < r.depth).map_or(Side::Stay, Side::Go),
        _ => Side::Stay,
    }
}

impl Table {
    pub fn on(&self, f: impl Fn(Event) + 'static) {
        *self.imp().tell.borrow_mut() = Some(Box::new(f));
    }
    fn tell(&self, e: Event) {
        if let Some(f) = &*self.imp().tell.borrow() {
            f(e)
        }
    }
    /// Another page, other columns or other rows. What is chosen stays chosen where it is still there.
    /// `still`: the row somebody points at stays where it is.
    pub fn set_view(&self, v: View, still: bool) {
        let me = self.imp();
        let gone = {
            let keys: HashSet<&str> = v.rows.iter().map(|r| r.key.as_str()).collect();
            let mut chosen = me.chosen.borrow_mut();
            let n = chosen.len();
            chosen.retain(|k| keys.contains(k.as_str()));
            for one in [&me.cursor, &me.anchor] {
                one.borrow_mut().take_if(|k| !keys.contains(k.as_str()));
            }
            n != chosen.len()
        };
        let under = match still && me.view.borrow().page == v.page {
            true if self.held() => self.under(),
            // The pointer is in the menu of this row.
            true => self.place(&me.cursor).and_then(|i| Some((i, self.key(i)?))),
            false => None,
        };
        *me.view.borrow_mut() = v;
        me.scroll_room();
        if let (Some((i, key)), Some(a)) = (under, self.vadjustment()) {
            // Rows above it have come or gone: the list moves, so that the one somebody points at does not.
            let now = me.view.borrow().rows.iter().position(|r| r.key == key).unwrap_or(i);
            let (was, by) = (a.value(), (now as f64 - i as f64) * f64::from(ROW_H));
            if by != 0.0 {
                me.slides.set(true);
                a.set_value(was + by);
                me.slides.set(false);
                me.slid.set(me.slid.get() + a.value() - was);
            }
        }
        self.point();
        self.queue_draw();
        if gone {
            self.tell(Event::Chosen);
        }
    }
    pub fn keys(&self) -> Vec<String> {
        self.imp().view.borrow().rows.iter().map(|r| r.key.clone()).collect()
    }
    /// The rows as they are on the screen, with the numbers of the shown columns.
    pub fn shown<T>(&self, f: impl Fn(&[Shown], &[Row]) -> T) -> T {
        let v = self.imp().view.borrow();
        f(&v.cols, &v.rows)
    }
    /// From top to bottom.
    pub fn chosen(&self) -> Vec<Row> {
        let c = self.imp().chosen.borrow();
        self.imp().view.borrow().rows.iter().filter(|r| c.contains(&r.key)).cloned().collect()
    }
    /// Somebody points at the rows: they are to stay where they are.
    pub fn held(&self) -> bool {
        self.imp().pointer.get().is_some_and(|(_, y)| y >= self.imp().head_h())
    }
    /// The row the pointer is on, and its number.
    fn under(&self) -> Option<(usize, String)> {
        match self.imp().hit.get() {
            Hit::Row(i) | Hit::Arrow(i) => Some((i, self.key(i)?)),
            _ => None,
        }
    }
    /// Nobody points at a row any more: back to where the list was. Not while a menu is open, for the chosen row would go
    /// elsewhere under it, and another one would seem to be meant.
    pub(super) fn slide_back(&self) {
        let by = self.imp().slid.take();
        if let Some(a) = self.vadjustment().filter(|_| by != 0.0) {
            a.set_value(a.value() - by);
        }
    }
    pub fn choose(&self, keys: impl IntoIterator<Item = String>) {
        let all: HashSet<String> = keys.into_iter().collect();
        let first = self.imp().view.borrow().rows.iter().position(|r| all.contains(&r.key));
        let key = first.and_then(|i| self.key(i));
        *self.imp().cursor.borrow_mut() = key.clone();
        *self.imp().anchor.borrow_mut() = key;
        *self.imp().chosen.borrow_mut() = all;
        if let Some(i) = first {
            self.show_row(i, true);
        }
        self.queue_draw();
        self.tell(Event::Chosen);
    }
    pub fn choose_first(&self) {
        let i = {
            let v = self.imp().view.borrow();
            if v.rows.is_empty() {
                None
            } else {
                Some(skip_header(&v.rows, 0, true))
            }
        };
        if let Some(i) = i {
            self.go(i, false, false);
        }
    }
    pub fn show_cursor(&self) {
        if let Some(i) = self.place(&self.imp().cursor) {
            self.show_row(i, true);
        }
    }
    pub fn to_top(&self) {
        if let Some(a) = self.vadjustment() {
            a.set_value(0.0);
        }
    }
    fn key(&self, i: usize) -> Option<String> {
        self.imp().view.borrow().rows.get(i).filter(|r| !r.header).map(|r| r.key.clone())
    }
    fn place(&self, key: &RefCell<Option<String>>) -> Option<usize> {
        let k = key.borrow();
        self.imp().view.borrow().rows.iter().position(|r| Some(&r.key) == k.as_ref())
    }
    fn show_row(&self, i: usize, middle: bool) {
        let Some(a) = self.vadjustment() else { return };
        let room = a.page_size() - f64::from(self.imp().head_h());
        let (top, bottom) = (i as f64 * f64::from(ROW_H), (i + 1) as f64 * f64::from(ROW_H));
        let out = top < a.value() || bottom > a.value() + room;
        // The heading above the first row comes with it.
        let top = if i == 1 { 0.0 } else { top };
        if middle && out {
            a.set_value(top - room / 2.0);
        } else if top < a.value() {
            a.set_value(top);
        } else if bottom > a.value() + room {
            a.set_value(bottom - room);
        }
    }
    /// To this row: it alone is chosen, or all from where Shift began (`range`), or one more (`add`).
    fn go(&self, i: usize, range: bool, add: bool) {
        let me = self.imp();
        let Some(key) = self.key(i) else { return };
        if range {
            let from = self.place(&me.anchor).unwrap_or(i);
            let v = me.view.borrow();
            let all = v.rows[from.min(i)..=from.max(i)].iter().filter(|r| !r.header).map(|r| r.key.clone());
            *me.chosen.borrow_mut() = all.collect();
        } else {
            let mut c = me.chosen.borrow_mut();
            if !add {
                c.clear();
            }
            if !c.remove(&key) {
                c.insert(key.clone());
            }
            *me.anchor.borrow_mut() = Some(key.clone());
        }
        *me.cursor.borrow_mut() = Some(key);
        self.show_row(i, false);
        self.queue_draw();
        self.tell(Event::Chosen);
    }
    /// What the pointer is on now.
    fn point(&self) {
        let me = self.imp();
        if me.drag.get().is_some() {
            return;
        }
        let hit = me.pointer.get().map_or(Hit::None, |(x, y)| me.find(x, y));
        if me.hit.replace(hit) != hit {
            self.set_cursor_from_name(matches!(hit, Hit::Border(_)).then_some("col-resize"));
            self.queue_draw();
        }
    }

    fn listen(&self) {
        let weak = || self.downgrade();
        let motion = gtk::EventControllerMotion::new();
        let t = weak();
        let moved = move |x: f64, y: f64| {
            let Some(t) = t.upgrade() else { return };
            let held = t.held();
            t.imp().pointer.set(Some((x as f32, y as f32)));
            t.point();
            if held && !t.held() {
                t.tell(Event::Left);
            }
        };
        let enter = moved.clone();
        motion.connect_enter(move |_, x, y| enter(x, y));
        motion.connect_motion(move |_, x, y| moved(x, y));
        let t = weak();
        motion.connect_leave(move |_| {
            let Some(t) = t.upgrade() else { return };
            t.imp().pointer.set(None);
            t.point();
            t.tell(Event::Left);
        });
        self.add_controller(motion);

        let click = gtk::GestureClick::builder().button(0).build();
        let t = weak();
        click.connect_pressed(move |g, n, x, y| {
            if let Some(t) = t.upgrade() {
                t.pressed(g.current_button(), g.current_event_state(), n, x, y);
            }
        });
        self.add_controller(click);

        let drag = gtk::GestureDrag::new();
        let t = weak();
        drag.connect_drag_begin(move |_, x, y| {
            let Some(t) = t.upgrade() else { return };
            let me = t.imp();
            me.drag.set(match me.find(x as f32, y as f32) {
                Hit::Border(at) => Some(Drag::Width { at, w: me.view.borrow().cols[at].w }),
                Hit::Head(at) => Some(Drag::Head { at, x: x as f32, moving: false }),
                _ => None,
            });
        });
        let t = weak();
        drag.connect_drag_update(move |_, dx, _| {
            let Some(t) = t.upgrade() else { return };
            match t.imp().drag.get() {
                Some(Drag::Width { at, w }) => {
                    let (idx, w) = (t.imp().view.borrow().cols.get(at).map(|c| c.idx), (w + dx as f32).clamp(MIN_W, MAX_W).round());
                    if let Some(idx) = idx {
                        t.imp().view.borrow_mut().cols[at].w = w;
                        t.imp().scroll_room();
                        t.queue_draw();
                        t.tell(Event::Width(idx, w));
                    }
                }
                Some(Drag::Head { at, x, moving }) => {
                    t.imp().pointer.set(Some((x + dx as f32, 10.0)));
                    t.imp().drag.set(Some(Drag::Head { at, x, moving: moving || dx.abs() > 6.0 }));
                    t.queue_draw();
                }
                None => {}
            }
        });
        let t = weak();
        drag.connect_drag_end(move |_, dx, _| {
            let Some(t) = t.upgrade() else { return };
            match t.imp().drag.take() {
                Some(Drag::Width { .. }) => t.tell(Event::WidthDone),
                Some(Drag::Head { at, x, moving: true }) => {
                    let (xs, sx) = (borders(&t.imp().view.borrow().cols, t.width() as f32), t.imp().at().0);
                    if let Some(gap) = order::drop_gap(&xs, at, x + dx as f32 + sx) {
                        t.tell(Event::Move(at, gap));
                    }
                }
                Some(Drag::Head { at, .. }) => {
                    let idx = t.imp().view.borrow().cols.get(at).map(|c| c.idx);
                    idx.into_iter().for_each(|i| t.tell(Event::Sort(i)));
                }
                None => {}
            }
            t.point();
            t.queue_draw();
        });
        self.add_controller(drag);

        let keys = gtk::EventControllerKey::new();
        let t = weak();
        keys.connect_key_pressed(move |_, k, _, m| if t.upgrade().is_some_and(|t| t.pressed_key(k, m)) { glib::Propagation::Stop } else { glib::Propagation::Proceed });
        self.add_controller(keys);
        for n in ["has-focus", "scale-factor"] {
            self.connect_notify_local(Some(n), |t, _| t.queue_draw());
        }
        self.connect_query_tooltip(|t, x, y, _, tip| {
            let Some((text, area)) = t.imp().tip(x as f32, y as f32) else { return false };
            tip.set_text(Some(&text));
            tip.set_tip_area(&area);
            true
        });
        let t = weak();
        theme::on_change(move |_| t.upgrade().iter().for_each(|t| t.queue_draw()));
    }
    fn pressed(&self, button: u32, m: gdk::ModifierType, n: i32, x: f64, y: f64) {
        self.grab_focus();
        let hit = self.imp().find(x as f32, y as f32);
        let (ctrl, shift) = (m.contains(gdk::ModifierType::CONTROL_MASK), m.contains(gdk::ModifierType::SHIFT_MASK));
        match (button, hit) {
            (1, Hit::Arrow(i)) => self.toggle(Some(i)),
            (1, Hit::Row(i)) => {
                if n == 2 && !ctrl && !shift {
                    return self.toggle(Some(i));
                }
                self.go(i, shift, ctrl)
            }
            (1, Hit::None) => {
                self.imp().chosen.borrow_mut().clear();
                self.queue_draw();
                self.tell(Event::Chosen);
            }
            (3, Hit::Row(i) | Hit::Arrow(i)) => {
                if self.key(i).is_some_and(|k| !self.imp().chosen.borrow().contains(&k)) {
                    self.go(i, false, false);
                }
                self.tell(Event::Menu(x, y));
            }
            (3, Hit::Head(_) | Hit::Border(_)) => self.tell(Event::HeadMenu(x, y)),
            _ => {}
        }
    }
    /// Opens or closes the group on this row. New rows come at once, so nothing may still be borrowed.
    fn toggle(&self, i: Option<usize>) {
        let key = i.and_then(|i| self.imp().view.borrow().rows.get(i).filter(|r| r.expandable).map(|r| r.key.clone()));
        if let Some(k) = key {
            self.tell(Event::Toggle(k));
        }
    }
    fn pressed_key(&self, k: gdk::Key, m: gdk::ModifierType) -> bool {
        use gdk::Key;
        let me = self.imp();
        let (ctrl, shift) = (m.contains(gdk::ModifierType::CONTROL_MASK), m.contains(gdk::ModifierType::SHIFT_MASK));
        let n = me.view.borrow().rows.len();
        if n == 0 || m.contains(gdk::ModifierType::ALT_MASK) {
            return false;
        }
        let cur = self.place(&me.cursor);
        let page = ((self.height() as f32 - me.head_h()) / ROW_H).floor().max(1.0) as usize;
        let to = |down: bool, by: usize| cur.map_or(0, |c| if down { (c + by).min(n - 1) } else { c.saturating_sub(by) });
        let (t, down) = match k {
            Key::Down | Key::KP_Down => (to(true, 1), true),
            Key::Up | Key::KP_Up => (to(false, 1), false),
            Key::Page_Down | Key::KP_Page_Down => (to(true, page), true),
            Key::Page_Up | Key::KP_Page_Up => (to(false, page), false),
            Key::Home | Key::KP_Home => (0, true),
            Key::End | Key::KP_End => (n - 1, true),
            Key::Left | Key::Right | Key::KP_Left | Key::KP_Right => {
                let side = cur.map_or(Side::Stay, |c| side_key(&me.view.borrow().rows, c, matches!(k, Key::Right | Key::KP_Right)));
                match side {
                    Side::Toggle => self.toggle(cur),
                    Side::Go(i) => self.go(i, false, false),
                    Side::Stay => {}
                }
                return true;
            }
            Key::Return | Key::KP_Enter => {
                self.toggle(cur);
                return true;
            }
            Key::space if ctrl => {
                cur.into_iter().for_each(|c| self.go(c, false, true));
                return true;
            }
            Key::a | Key::A if ctrl => {
                let all = me.view.borrow().rows.iter().filter(|r| !r.header).map(|r| r.key.clone()).collect();
                *me.chosen.borrow_mut() = all;
                self.queue_draw();
                self.tell(Event::Chosen);
                return true;
            }
            Key::Menu => return self.menu_key(cur),
            Key::F10 if shift => return self.menu_key(cur),
            _ => return false,
        };
        let t = skip_header(&me.view.borrow().rows, t, down);
        if ctrl && !shift {
            // Only the mark moves, Ctrl+Space then chooses.
            *me.cursor.borrow_mut() = self.key(t);
            self.show_row(t, false);
            self.queue_draw();
        } else {
            self.go(t, shift, false);
        }
        true
    }
    fn menu_key(&self, cur: Option<usize>) -> bool {
        if let Some(i) = cur {
            self.show_row(i, false);
            let y = self.imp().head_h() + (i + 1) as f32 * ROW_H - self.imp().at().1;
            self.tell(Event::Menu(40.0, y.into()));
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(depth: u8, expandable: bool, expanded: bool) -> Row {
        Row { depth, expandable, expanded, ..Default::default() }
    }
    #[test]
    fn left_and_right_walk_the_groups() {
        // A heading, an open group with two processes, a closed group, a single process.
        let rows = [Row { header: true, ..Default::default() }, row(0, true, true), row(1, false, false), row(1, false, false), row(0, true, false), row(0, false, false)];
        let side = |right| (1..6).map(|i| side_key(&rows, i, right)).collect::<Vec<_>>();
        assert_eq!(side(true), [Side::Go(2), Side::Stay, Side::Stay, Side::Toggle, Side::Stay]);
        assert_eq!(side(false), [Side::Toggle, Side::Go(1), Side::Go(1), Side::Stay, Side::Stay]);
    }
    #[test]
    fn one_column_takes_the_rest() {
        let c = |w: f32| Shown { idx: 0, col: Col { title: "", w, align: Align::Left, metric: None, shown: true }, w, head: None };
        assert_eq!(borders(&[c(100.0), c(0.0), c(50.0)], 500.0), [0.0, 100.0, 450.0, 500.0]);
        assert_eq!(borders(&[c(400.0), c(0.0)], 500.0), [0.0, 400.0, 600.0], "never too narrow to read");
        assert_eq!(borders(&[], 500.0), [0.0]);
    }
    #[test]
    fn the_tip_of_a_cut_cell_has_an_end() {
        assert_eq!(tip_text("node --watch"), "node --watch");
        assert_eq!(tip_text(&"é".repeat(600)), "é".repeat(600));
        assert_eq!(tip_text(&"é".repeat(601)), "é".repeat(600) + "…");
    }
}
