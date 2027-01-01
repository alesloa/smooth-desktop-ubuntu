//! One graph: the newest value is on the right. Its line is painted once for each reading, into a picture, and the
//! picture glides to its place. That costs a fraction of painting the line anew in every frame.
use super::paint::{fill, frame, rect};
use crate::data::{Series, CAP};
use smooth_kit::anim::Glide;
use smooth_kit::gtk::{self, cairo, gdk, glib, gsk, pango, prelude::*, subclass::prelude::*};
use smooth_kit::theme::{pal, rgba, Color, Pal};
use std::cell::{Cell, OnceCell, RefCell};

/// The top of a graph that has no natural maximum (rates of disks and networks): 1, 2 or 5 times a power of ten, `least` or more.
/// Such a label is easy to read, and the scale stays put while the peak wanders below it.
pub fn round_max(peak: f32, least: f32) -> f32 {
    let need = (peak * 1.05).max(least);
    let unit = 10f32.powf(need.log10().floor());
    [1.0, 2.0, 5.0].into_iter().map(|m| m * unit).find(|&top| top >= need).unwrap_or(10.0 * unit)
}

/// How a graph takes its next value: milliseconds, and the least way in pixels that is worth it.
const GLIDE: u32 = 450;
const WORTH: f64 = 3.0;
const THICK: f64 = 2.0;

/// What a graph shows, as `items` makes it.
#[derive(Clone, Debug, Default)]
pub struct Spec<'a> {
    pub label: String,
    /// What the top edge stands for.
    pub right: String,
    pub lines: Vec<(&'a Series, Color)>,
    /// A filled layer without a line: the time of the kernel.
    pub shade: Option<(&'a Series, Color)>,
    pub top: f32,
    /// The kind of a core, in the corner.
    pub tag: Option<&'static str>,
}

/// The values of one line. In front of them is the one that has just left, for as long as it glides out.
#[derive(Clone, PartialEq, Debug, Default)]
struct Line {
    color: Option<Color>,
    vals: Vec<f32>,
}
impl Line {
    fn next(old: Option<&Line>, data: &Series, color: Color, moved: bool) -> Line {
        let gone = old.filter(|o| moved && data.len() == CAP && o.vals.len() >= CAP).map(|o| o.vals[o.vals.len() - CAP]);
        Line { color: Some(color), vals: gone.into_iter().chain(data.iter().copied()).collect() }
    }
}
/// x and y of each value: the last one at `right`, `step` between two.
fn points(vals: &[f32], right: f64, step: f64, h: f64, top: f32) -> impl DoubleEndedIterator<Item = (f64, f64)> + '_ {
    let n = vals.len();
    vals.iter().enumerate().map(move |(i, v)| (right - (n - 1 - i) as f64 * step, h - 1.0 - f64::from((v / top.max(0.001)).clamp(0.0, 1.0)) * (h - 2.0)))
}

#[derive(Default)]
struct Now {
    number: u64,
    lines: Vec<Line>,
    shade: Option<Line>,
    top: f32,
    tag: Option<&'static str>,
    grid: bool,
}
/// What is kept between two frames: what is behind the line, the line, and what is in front of it.
struct Kept {
    size: (i32, i32),
    scale: f64,
    pal: Pal,
    behind: Option<gsk::RenderNode>,
    line: Option<gdk::MemoryTexture>,
    before: Option<gsk::RenderNode>,
}

mod imp {
    use super::*;
    #[derive(Default)]
    pub struct Graph {
        pub(super) now: RefCell<Now>,
        pub(super) kept: RefCell<Option<Kept>>,
        /// 1 is one value to the right of where it belongs, 0 is there.
        pub(super) glide: OnceCell<Glide>,
        pub(super) shift: Cell<i32>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for Graph {
        const NAME: &'static str = "SmoothTasksGraph";
        type Type = super::Graph;
        type ParentType = gtk::Widget;
        fn class_init(c: &mut Self::Class) {
            c.set_accessible_role(gtk::AccessibleRole::Img);
        }
    }
    impl ObjectImpl for Graph {}
    impl WidgetImpl for Graph {
        fn snapshot(&self, s: &gtk::Snapshot) {
            self.obj().paint(s)
        }
    }
}
glib::wrapper! {
    pub struct Graph(ObjectSubclass<imp::Graph>) @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Graph {
    /// `grid`: with lines behind it, for those that are large enough.
    pub fn new(grid: bool) -> Graph {
        let o: Graph = glib::Object::new();
        o.imp().now.borrow_mut().grid = grid;
        let me = o.downgrade();
        let _ = o.imp().glide.set(Glide::new(&o, 0.0, move |_| {
            // Only whole pixels: the line stays sharp, and there are no more frames than it has places.
            if let Some(g) = me.upgrade().filter(|g| g.shift() != g.imp().shift.get()) {
                g.queue_draw();
            }
        }));
        o
    }
    /// `number` is that of the reading: the graph moves on when it is the next one, and stands still when it is the same.
    pub fn set(&self, number: u64, spec: &Spec) {
        let me = self.imp();
        let mut now = me.now.borrow_mut();
        let moved = number == now.number + 1 && !now.lines.is_empty();
        if number == now.number && now.top == spec.top && now.lines.iter().map(|l| l.color).eq(spec.lines.iter().map(|l| Some(l.1))) && now.shade.is_some() == spec.shade.is_some() {
            return;
        }
        let lines = spec.lines.iter().enumerate().map(|(i, (d, c))| Line::next(now.lines.get(i), d, *c, moved)).collect();
        let shade = spec.shade.map(|(d, c)| Line::next(now.shade.as_ref(), d, c, moved));
        let same = now.lines == lines && now.shade == shade && now.top == spec.top;
        let tag = now.tag != spec.tag;
        *now = Now { number, lines, shade, top: spec.top, tag: spec.tag, grid: now.grid };
        drop(now);
        if same && !tag {
            return; // a flat line does not move either
        }
        if let Some(k) = &mut *me.kept.borrow_mut() {
            k.line = None;
            if tag {
                k.before = None;
            }
        }
        let glide = me.glide.get().expect("made in new");
        if moved && self.step() >= WORTH {
            glide.jump(1.0);
            glide.to(0.0, GLIDE);
        } else {
            glide.jump(0.0);
        }
        self.queue_draw();
    }
    fn step(&self) -> f64 {
        f64::from(self.width()) / (CAP - 1) as f64
    }
    fn scale(&self) -> f64 {
        self.native().and_then(|n| n.surface()).map_or(1.0, |s| s.scale())
    }
    /// How far to the right it is now, in pixels of the screen.
    fn shift(&self) -> i32 {
        (self.imp().glide.get().map_or(0.0, |g| g.value()) * self.step() * self.scale()).round() as i32
    }

    fn paint(&self, s: &gtk::Snapshot) {
        let (w, h) = (self.width(), self.height());
        if w < 4 || h < 4 {
            return;
        }
        let (me, scale, p) = (self.imp(), self.scale(), pal());
        let now = me.now.borrow();
        let mut kept = me.kept.borrow_mut();
        let k = match &mut *kept {
            Some(k) if k.size == (w, h) && k.scale == scale && k.pal == p => k,
            k => k.insert(Kept { size: (w, h), scale, pal: p, behind: None, line: None, before: None }),
        };
        if k.behind.is_none() {
            k.behind = behind(&p, w as f32, h as f32, now.grid);
        }
        if k.before.is_none() {
            let first = now.lines.first().and_then(|l| l.color).unwrap_or(p.line);
            k.before = before(self, &p, w as f32, h as f32, first, now.tag);
        }
        if k.line.is_none() {
            k.line = picture(&now, &p, w, h, self.step(), scale);
        }
        k.behind.iter().for_each(|n| s.append_node(n));
        let shift = self.shift();
        me.shift.set(shift);
        if let Some(t) = &k.line {
            let (tw, th) = (t.width() as f32 / scale as f32, t.height() as f32 / scale as f32);
            s.push_clip(&rect(1.0, 1.0, w as f32 - 2.0, h as f32 - 2.0));
            s.append_texture(t, &rect(w as f32 - tw + shift as f32 / scale as f32, 0.0, tw, th));
            s.pop();
        }
        k.before.iter().for_each(|n| s.append_node(n));
    }
}

fn behind(p: &Pal, w: f32, h: f32, grid: bool) -> Option<gsk::RenderNode> {
    let s = gtk::Snapshot::new();
    fill(&s, p.bg.mix(if p.dark { Color::BLACK } else { Color::WHITE }, 0.12), 0.0, 0.0, w, h);
    if grid {
        let c = p.line.mix(p.bg, 0.25);
        (1..20).for_each(|i| fill(&s, c, (w * i as f32 / 20.0).floor(), 0.0, 1.0, h));
        (1..10).for_each(|i| fill(&s, c, 0.0, (h * i as f32 / 10.0).floor(), w, 1.0));
    }
    s.to_node()
}
fn before(on: &Graph, p: &Pal, w: f32, h: f32, first: Color, tag: Option<&str>) -> Option<gsk::RenderNode> {
    let s = gtk::Snapshot::new();
    if let Some(tag) = tag.filter(|_| h > 6.0) {
        fill(&s, first, 1.0, 1.0, w - 2.0, 2.0);
        if w >= 32.0 && h >= 26.0 {
            let l = on.create_pango_layout(Some(tag));
            let mut font = pango::FontDescription::from_string("Selawik");
            font.set_absolute_size(f64::from(12 * pango::SCALE));
            l.set_font_description(Some(&font));
            let (tw, _) = l.pixel_size();
            let bg = p.bg.mix(first, if p.dark { 0.22 } else { 0.14 });
            fill(&s, bg, 4.0, 5.0, tw as f32 + 6.0, 14.0);
            s.save();
            // The foot of the letters is on a whole pixel, and at 11 pixels they would still lose their top line.
            s.translate(&gtk::graphene::Point::new(7.0, 16.0 - l.baseline() as f32 / pango::SCALE as f32));
            s.append_layout(&l, &rgba(readable(first, bg, p.text)));
            s.restore();
        }
    }
    frame(&s, p.bg.mix(first, 0.75), w, h);
    s.to_node()
}
/// This colour as text on `bg`: moved towards `strong` only as far as it takes to be read.
fn readable(c: Color, bg: Color, strong: Color) -> Color {
    (0..8).map(|i| c.mix(strong, i as f32 / 8.0)).find(|c| c.contrast(bg) >= 4.5).unwrap_or(strong)
}

/// The lines as a picture, one step wider than the graph. Its right edge is the newest value.
fn picture(now: &Now, p: &Pal, w: i32, h: i32, step: f64, scale: f64) -> Option<gdk::MemoryTexture> {
    if now.lines.iter().all(|l| l.vals.len() < 2) {
        return None;
    }
    let (pw, ph) = (((f64::from(w) + step) * scale).ceil() as i32, (f64::from(h) * scale).ceil() as i32);
    let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, pw, ph).ok()?;
    {
        let c = cairo::Context::new(&surface).ok()?;
        c.scale(scale, scale);
        let (right, h) = (f64::from(pw) / scale, f64::from(h));
        let ink = |k: Color| c.set_source_rgb(k.r.into(), k.g.into(), k.b.into());
        let path = |l: &Line| points(&l.vals, right, step, h, now.top).for_each(|(x, y)| c.line_to(x, y));
        let area = |l: &Line, share: f32| {
            let Some(first) = points(&l.vals, right, step, h, now.top).next() else { return };
            c.new_path();
            path(l);
            c.line_to(right, h);
            c.line_to(first.0, h);
            c.close_path();
            ink(p.bg.mix(l.color.unwrap_or(p.accent), share));
            let _ = c.fill();
        };
        now.lines.iter().for_each(|l| area(l, 0.28));
        now.shade.iter().for_each(|l| area(l, 0.50));
        c.set_line_width(THICK);
        c.set_line_join(cairo::LineJoin::Round);
        for l in &now.lines {
            c.new_path();
            path(l);
            ink(l.color.unwrap_or(p.accent));
            let _ = c.stroke();
        }
    }
    surface.flush();
    let stride = surface.stride() as usize;
    let bytes = glib::Bytes::from(&*surface.data().ok()?);
    Some(gdk::MemoryTexture::new(pw, ph, gdk::MemoryFormat::B8g8r8a8Premultiplied, &bytes, stride))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn graph_tops_are_round_and_hold_the_peak() {
        assert_eq!([0.0, 0.9, 1.0, 37.0, 413.0, 3100.0].map(|v| round_max(v, 1.0)), [1.0, 1.0, 2.0, 50.0, 500.0, 5000.0]);
        assert_eq!([0.0, 900.0, 301_000.0, 960_000.0].map(|v| round_max(v, 1000.0)), [1000.0, 1000.0, 500_000.0, 2_000_000.0]);
        for i in 1..5000 {
            let peak = i as f32 * 0.73;
            let top = round_max(peak, 1.0);
            assert!(top >= peak * 1.04 && top <= (peak * 2.7).max(1.0), "{peak} -> {top}");
        }
        // a peak that drifts by a tenth does not move the scale
        assert_eq!(round_max(300.0, 1.0), round_max(330.0, 1.0));
    }
    #[test]
    fn the_newest_value_is_on_the_right_and_values_stay_inside() {
        let p: Vec<_> = points(&[-1.0, 120.0, 50.0], 590.0, 10.0, 102.0, 100.0).collect();
        assert_eq!(p, [(570.0, 101.0), (580.0, 1.0), (590.0, 51.0)]);
    }
    #[test]
    fn a_value_that_leaves_stays_until_it_is_out() {
        let full: Series = (0..CAP).map(|i| i as f32).collect();
        let first = Line::next(None, &full, Color::WHITE, false);
        assert_eq!(first.vals.len(), CAP);
        let next: Series = (1..=CAP).map(|i| i as f32).collect();
        let l = Line::next(Some(&first), &next, Color::WHITE, true);
        assert_eq!((l.vals.len(), l.vals[0], l.vals[1]), (CAP + 1, 0.0, 1.0));
        // once more: still only one of them
        let after: Series = (2..=CAP + 1).map(|i| i as f32).collect();
        let l = Line::next(Some(&l), &after, Color::WHITE, true);
        assert_eq!((l.vals.len(), l.vals[0], l.vals[1]), (CAP + 1, 1.0, 2.0));
        // and none when readings were missed
        assert_eq!(Line::next(Some(&l), &full, Color::WHITE, false).vals.len(), CAP);
    }
    #[test]
    fn letters_on_a_colour_can_be_read() {
        for dark in [true, false] {
            let p = Pal::new(dark, smooth_kit::theme::rgb(0x0a84ff));
            for c in [0x0a84ff, 0x30d158, 0xff9f0a] {
                let (c, bg) = (smooth_kit::theme::rgb(c), p.bg.mix(smooth_kit::theme::rgb(c), 0.2));
                assert!(readable(c, bg, p.text).contrast(bg) >= 4.5);
            }
        }
    }
}
