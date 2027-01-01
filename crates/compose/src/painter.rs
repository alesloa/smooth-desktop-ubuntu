//! A small vocabulary for drawing interface: rounded boxes, text, icons, rings, charts.
//! All coordinates are device-independent pixels.
use crate::glyphs;
use cairo::{Antialias, Filter, FontOptions, Format, HintMetrics, HintStyle, ImageSurface, LineCap, LineJoin};
use pango::prelude::*;
use pango::SCALE;
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};
use std::cell::RefCell;
use std::collections::HashMap;
use std::f64::consts::{PI, TAU};
use std::rc::Rc;
use std::sync::{Mutex, MutexGuard, PoisonError};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    pub size: f32,
    pub weight: u16,
    pub align: Align,
    pub color: Color,
    /// Break into lines instead of ending with an ellipsis.
    pub wrap: bool,
}

/// From the line up and down, in Segoe UI. Ours is lower, and everything was laid out for that one.
const ASCENT: f32 = 2210.0 / 2048.0;
const DESCENT: f32 = 514.0 / 2048.0;
/// From this size on, Segoe UI has a cut whose letters stand closer.
const LARGE: f32 = 18.0;
const TIGHTER: f32 = -0.013;
/// Our typeface goes from 400 to 600. What lies between is the first with an outline this wide.
const BOLDER: f32 = 0.016;
/// How much wider than its place a text may be before it is cut.
const SLACK: f32 = 0.1;

/// Fonts, and what is known about texts.
pub struct Shared {
    map: pango::FontMap,
    /// One for each scale that was painted at: letters are made for the size they have on the screen.
    contexts: RefCell<Vec<(f32, pango::Context)>>,
    family: RefCell<String>,
    /// The language of the texts. It decides which typeface stands in for signs that the chosen one does not have.
    locale: RefCell<String>,
    widths: RefCell<Widths>,
    /// Texts that did not fit where they were drawn, once somebody asked for them.
    cut: RefCell<Option<std::collections::BTreeSet<String>>>,
    /// Last, so that everything above is gone before the next thread starts.
    _turn: Turn,
}

/// Cairo and freetype mix up their typefaces when two threads write at once. Whoever has a `Shared` keeps the threads
/// that want one too waiting; its own thread may have as many as it likes.
struct Turn;
static TURN: Mutex<()> = Mutex::new(());
thread_local! {
    static MINE: RefCell<(usize, Option<MutexGuard<'static, ()>>)> = const { RefCell::new((0, None)) };
}

impl Turn {
    fn take() -> Self {
        MINE.with_borrow_mut(|(n, turn)| {
            if *n == 0 {
                *turn = Some(TURN.lock().unwrap_or_else(PoisonError::into_inner));
            }
            *n += 1;
        });
        Turn
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        // At the end of a thread it may be gone already, and the turn with it.
        let _ = MINE.try_with(|m| {
            let (n, turn) = &mut *m.borrow_mut();
            *n -= 1;
            if *n == 0 {
                *turn = None;
            }
        });
    }
}

/// The size of a line of text, by its text, size and weight.
type Widths = HashMap<(String, u32, u16), (f32, f32)>;

/// Lengths in pango are whole numbers.
fn units(v: f32) -> i32 {
    (v * SCALE as f32).ceil().clamp(0.0, i32::MAX as f32 / 2.0) as i32
}
fn length(v: i32) -> f32 {
    v as f32 / SCALE as f32
}

impl Shared {
    pub(crate) fn new() -> Self {
        let turn = Turn::take();
        crate::fonts::load();
        Self {
            // Not the one that pango keeps for each thread: that one would outlive the turn.
            map: pangocairo::FontMap::new(),
            contexts: Default::default(),
            family: RefCell::new(crate::fonts::TEXT.into()),
            locale: Default::default(),
            widths: Default::default(),
            cut: Default::default(),
            _turn: turn,
        }
    }
    /// Empty name: the typeface the shell was drawn with.
    pub fn set_family(&self, name: &str) {
        let own = name.is_empty() || !self.has_family(name);
        *self.family.borrow_mut() = if own { crate::fonts::TEXT } else { name }.into();
        self.widths.borrow_mut().clear();
    }
    /// Texts that were drawn since the last call and had to be cut. Nothing is collected before the first one.
    pub fn cut(&self) -> Vec<String> {
        self.cut.replace(Some(Default::default())).into_iter().flatten().collect()
    }
    /// A tag such as `ja-JP`.
    pub fn set_locale(&self, tag: &str) {
        if *self.locale.borrow() != tag {
            *self.locale.borrow_mut() = tag.into();
            self.contexts.borrow_mut().clear();
            self.widths.borrow_mut().clear();
        }
    }
    pub fn has_family(&self, name: &str) -> bool {
        self.map.list_families().iter().any(|f| f.name().eq_ignore_ascii_case(name))
    }
    /// Forget what is only kept for speed.
    pub(crate) fn trim(&self) {
        self.contexts.borrow_mut().clear();
        self.widths.borrow_mut().clear();
    }
    fn context(&self, scale: f32) -> pango::Context {
        if let Some((_, c)) = self.contexts.borrow().iter().find(|c| c.0 == scale) {
            return c.clone();
        }
        let c = self.map.create_context();
        // Neither letters nor the gaps between them are pulled to whole pixels, so a text has the same length at every scale.
        c.set_round_glyph_positions(false);
        c.set_matrix(Some(&pango::Matrix::new(scale as f64, 0.0, 0.0, scale as f64, 0.0, 0.0)));
        if let Ok(mut o) = FontOptions::new() {
            // Coloured edges would show on glass.
            o.set_antialias(Antialias::Gray);
            o.set_hint_style(HintStyle::None);
            o.set_hint_metrics(HintMetrics::Off);
            pangocairo::functions::context_set_font_options(&c, Some(&o));
        }
        let locale = self.locale.borrow();
        if !locale.is_empty() {
            c.set_language(Some(&pango::Language::from_string(&locale)));
        }
        self.contexts.borrow_mut().push((scale, c.clone()));
        c
    }
    fn lay(&self, scale: f32, text: &str, family: &str, size: f32, weight: u16) -> pango::Layout {
        let mut font = pango::FontDescription::new();
        font.set_family(family);
        font.set_absolute_size((size * SCALE as f32) as f64);
        font.set_weight(unsafe { glib::translate::from_glib(weight as i32) });
        let l = pango::Layout::new(&self.context(scale));
        l.set_font_description(Some(&font));
        // A line begins on the left whatever it is written in, as the rest of the interface does.
        l.set_auto_dir(false);
        l.set_text(text);
        l
    }
    /// Whether the user has not chosen a typeface.
    fn own(&self) -> bool {
        *self.family.borrow() == crate::fonts::TEXT
    }
    fn layout(&self, scale: f32, text: &str, size: f32, weight: u16, wrap: Option<f32>) -> pango::Layout {
        let l = self.lay(scale, text, &self.family.borrow(), size, weight);
        let how = pango::AttrList::new();
        // Figures of equal width, so clocks and percentages do not wobble.
        how.insert(pango::AttrFontFeatures::new("tnum"));
        if self.own() {
            how.insert(pango::AttrInt::new_line_height_absolute(units((ASCENT + DESCENT) * size)));
            if size >= LARGE {
                how.insert(pango::AttrInt::new_letter_spacing((TIGHTER * size * SCALE as f32) as i32));
            }
        }
        l.set_attributes(Some(&how));
        if let Some(w) = wrap {
            l.set_wrap(pango::WrapMode::WordChar);
            l.set_width(units(w));
        }
        l
    }
    /// Lines of the shell's own typeface are all of one height, also with an emoji in them.
    fn size(&self, l: &pango::Layout, size: f32) -> (f32, f32) {
        let (w, h) = l.size();
        (length(w), if self.own() { l.line_count() as f32 * (ASCENT + DESCENT) * size } else { length(h) })
    }
    /// Width and height of one line, or of a wrapped paragraph.
    pub fn measure(&self, text: &str, size: f32, weight: u16, wrap: Option<f32>) -> (f32, f32) {
        let key = (text.to_string(), (size * 100.0) as u32, weight);
        if let Some(m) = self.widths.borrow().get(&key).filter(|_| wrap.is_none()) {
            return *m;
        }
        let out = self.size(&self.layout(1.0, text, size, weight, wrap), size);
        if wrap.is_none() {
            let mut w = self.widths.borrow_mut();
            if w.len() > 2000 {
                w.clear();
            }
            w.insert(key, out);
        }
        out
    }
    /// Which character is at `x`.
    pub fn char_at(&self, text: &str, size: f32, weight: u16, x: f32) -> usize {
        let (_, at, trail) = self.layout(1.0, text, size, weight, None).xy_to_index((x * SCALE as f32) as i32, SCALE);
        text.get(..at.max(0) as usize).map_or(0, |t| t.chars().count()) + trail.max(0) as usize
    }
}

/// An image in main memory.
pub struct Bitmap {
    pub w: u32,
    pub h: u32,
    /// Premultiplied BGRA.
    pub bgra: Vec<u8>,
    small: RefCell<Vec<Rc<Bitmap>>>,
}

/// In how many sizes a picture is kept: more than it is ever shown in at one time.
const SIZES: usize = 3;

impl Bitmap {
    pub fn new(w: u32, h: u32, bgra: Vec<u8>) -> Rc<Bitmap> {
        assert_eq!(bgra.len(), (w * h * 4) as usize);
        Rc::new(Bitmap { w, h, bgra, small: Default::default() })
    }
    /// The same with fewer pixels. Making one takes long, and icons are painted again whenever the pointer moves over
    /// them, so the last ones are kept.
    fn small(&self, w: u32, h: u32) -> Option<Rc<Bitmap>> {
        let mut all = self.small.borrow_mut();
        if let Some(b) = all.iter().find(|b| (b.w, b.h) == (w, h)) {
            return Some(b.clone());
        }
        let px = crate::gfx::onto(w, h, |cr| {
            if picture(cr, &self.bgra, self.w, self.h, rect(0.0, 0.0, w as f32, h as f32), Filter::Good) {
                let _ = cr.paint();
            }
        });
        let b = Bitmap::new(w, h, px.ok()?);
        if all.len() == SIZES {
            all.remove(0);
        }
        all.push(b.clone());
        Some(b)
    }
}

/// Makes `px` the source of `cr`, stretched over `to`.
fn picture(cr: &cairo::Context, px: &[u8], w: u32, h: u32, to: Rect, filter: Filter) -> bool {
    // Cairo only reads from it. Every caller goes back to the source from before while the pixels are still there.
    let Ok(s) = (unsafe { ImageSurface::create_for_data_unsafe(px.as_ptr() as *mut u8, Format::ARgb32, w as i32, h as i32, w as i32 * 4) }) else { return false };
    let p = cairo::SurfacePattern::create(&s);
    p.set_extend(cairo::Extend::Pad);
    p.set_filter(filter);
    let (kx, ky) = (w as f64 / to.w as f64, h as f64 / to.h as f64);
    p.set_matrix(cairo::Matrix::new(kx, 0.0, 0.0, ky, -to.x as f64 * kx, -to.y as f64 * ky));
    cr.set_source(&p).is_ok()
}

/// How much of a pixel a letter covers, and how much of its colour DirectWrite puts there: thin strokes are kept from
/// looking thinner in white and thicker in black than they are. By its formulas for grey letters, as published with
/// Windows Terminal under the MIT License, at the contrast (1.0) and the gamma (1.8) every Windows begins with.
fn edges(c: Color) -> [u8; 256] {
    let contrast = (3.0 - 4.0 * (0.30 * c.r + 0.59 * c.g + 0.11 * c.b)).clamp(0.0, 1.0);
    let light = 0.25 * c.r + 0.5 * c.g + 0.25 * c.b;
    let (steep, high) = (0.148_054 * light - 0.894_595, 1.475_908 * light - 0.324_668);
    std::array::from_fn(|i| {
        let a = i as f32 / 255.0;
        let a = a * (contrast + 1.0) / (a * contrast + 1.0);
        ((a + a * (1.0 - a) * (steep * a + high)) * 255.0).round() as u8
    })
}

pub struct Painter<'a> {
    cr: &'a cairo::Context,
    shared: &'a Shared,
    pub scale: f32,
    pub size: (f32, f32),
    /// What can be seen of the area; anything outside is not worth drawing.
    seen: Rect,
    clips: Vec<Rect>,
}

impl<'a> Painter<'a> {
    /// `cr` has to measure in device-independent pixels already, `scale` of its own to each.
    pub(crate) fn new(cr: &'a cairo::Context, shared: &'a Shared, scale: f32, size: (f32, f32)) -> Self {
        Self { cr, shared, scale, size, seen: rect(0.0, 0.0, size.0, size.1), clips: vec![] }
    }
    pub fn shared(&self) -> &'a Shared {
        self.shared
    }
    pub fn area(&self) -> Rect {
        rect(0.0, 0.0, self.size.0, self.size.1)
    }
    /// Whether any of `a` shows.
    pub fn sees(&self, a: Rect) -> bool {
        a.x < self.seen.right() && a.right() > self.seen.x && a.y < self.seen.bottom() && a.bottom() > self.seen.y
    }
    fn color(&self, c: Color) {
        self.cr.set_source_rgba(c.r as f64, c.g as f64, c.b as f64, c.a as f64);
    }
    /// Whether it worked is asked once, when everything is painted.
    fn fill_path(&self) {
        let _ = self.cr.fill();
    }
    fn stroke_path(&self, width: f32) {
        self.cr.set_line_width(width as f64);
        self.cr.set_line_cap(LineCap::Round);
        self.cr.set_line_join(LineJoin::Round);
        let _ = self.cr.stroke();
    }
    fn gradient(&self, stops: &[(f32, Color)], a: (f32, f32), b: (f32, f32)) {
        let g = cairo::LinearGradient::new(a.0 as f64, a.1 as f64, b.0 as f64, b.1 as f64);
        for (at, c) in stops {
            g.add_color_stop_rgba(*at as f64, c.r as f64, c.g as f64, c.b as f64, c.a as f64);
        }
        let _ = self.cr.set_source(&g);
    }
    fn rounded(&self, a: Rect, radius: f32) {
        let q = radius.min(a.w / 2.0).min(a.h / 2.0) as f64;
        let (x, y, r, b) = (a.x as f64, a.y as f64, a.right() as f64, a.bottom() as f64);
        self.cr.new_path();
        if q <= 0.0 {
            return self.cr.rectangle(x, y, r - x, b - y);
        }
        self.cr.arc(r - q, y + q, q, -PI / 2.0, 0.0);
        self.cr.arc(r - q, b - q, q, 0.0, PI / 2.0);
        self.cr.arc(x + q, b - q, q, PI / 2.0, PI);
        self.cr.arc(x + q, y + q, q, PI, PI * 1.5);
        self.cr.close_path();
    }
    pub fn fill(&self, a: Rect, radius: f32, col: Color) {
        if col.a <= 0.0 || a.w <= 0.0 || a.h <= 0.0 || !self.sees(a) {
            return;
        }
        self.color(col);
        self.rounded(a, radius);
        self.fill_path();
    }
    pub fn fill_gradient(&self, a: Rect, radius: f32, stops: &[(f32, Color)], horizontal: bool) {
        let end = if horizontal { (a.right(), a.y) } else { (a.x, a.bottom()) };
        self.gradient(stops, (a.x, a.y), end);
        self.rounded(a, radius);
        self.fill_path();
    }
    pub fn stroke(&self, a: Rect, radius: f32, width: f32, col: Color) {
        let a = a.inset(width / 2.0, width / 2.0);
        self.color(col);
        self.rounded(a, (radius - width / 2.0).max(0.0));
        self.cr.set_line_width(width as f64);
        self.cr.set_line_join(LineJoin::Miter);
        let _ = self.cr.stroke();
    }
    pub fn circle(&self, x: f32, y: f32, radius: f32, col: Color) {
        self.color(col);
        self.cr.new_path();
        self.cr.arc(x as f64, y as f64, radius as f64, 0.0, TAU);
        self.fill_path();
    }
    /// An arc from twelve o'clock, clockwise; `from` and `to` in 0..=1.
    #[allow(clippy::too_many_arguments)]
    pub fn arc(&self, x: f32, y: f32, radius: f32, width: f32, from: f32, to: f32, col: Color) {
        let len = (to - from).clamp(0.0, 1.0);
        if len <= 0.002 {
            return;
        }
        self.color(col);
        self.cr.new_path();
        if len >= 0.999 {
            self.cr.arc(x as f64, y as f64, radius as f64, 0.0, TAU);
            self.cr.close_path();
        } else {
            let start = from as f64 * TAU - PI / 2.0;
            self.cr.arc(x as f64, y as f64, radius as f64, start, start + len as f64 * TAU);
        }
        self.stroke_path(width);
    }
    #[allow(clippy::too_many_arguments)]
    pub fn ring(&self, x: f32, y: f32, radius: f32, width: f32, value: f32, col: Color, track: Color) {
        self.arc(x, y, radius, width, 0.0, 1.0, track);
        self.arc(x, y, radius, width, 0.0, value.clamp(0.0, 1.0), col);
    }
    /// A smooth line through `values` (0..=1, left to right), optionally with a soft fill below.
    pub fn chart(&self, a: Rect, values: &[f32], width: f32, col: Color, fill: bool) {
        if values.len() < 2 || values.iter().any(|v| v.is_nan()) {
            return;
        }
        let step = a.w / (values.len() - 1) as f32;
        let p = |i: usize| ((a.x + i as f32 * step) as f64, (a.bottom() - values[i].clamp(0.0, 1.0) * a.h) as f64);
        let curve = || {
            for i in 1..values.len() {
                let (p0, p1) = (p(i - 1), p(i));
                let mx = (p0.0 + p1.0) / 2.0;
                self.cr.curve_to(mx, p0.1, mx, p1.1, p1.0, p1.1);
            }
        };
        self.cr.new_path();
        if fill {
            self.gradient(&[(0.0, col.alpha(col.a * 0.35)), (1.0, col.alpha(0.0))], (a.x, a.y), (a.x, a.bottom()));
            self.cr.move_to(a.x as f64, a.bottom() as f64);
            self.cr.line_to(p(0).0, p(0).1);
            curve();
            self.cr.line_to(a.right() as f64, a.bottom() as f64);
            self.cr.close_path();
            self.fill_path();
        }
        self.color(col);
        self.cr.move_to(p(0).0, p(0).1);
        curve();
        self.stroke_path(width);
    }
    /// The closest height at which letters stand on a whole pixel, which keeps their feet sharp.
    fn floor(&self, y: f32) -> f64 {
        let (x, v) = self.cr.user_to_device(0.0, y as f64);
        self.cr.device_to_user(x, v.round()).map_or(y as f64, |p| p.1)
    }
    /// One line, vertically centred in `a`, ending with an ellipsis when it does not fit.
    pub fn text(&self, s: &str, a: Rect, t: TextStyle) {
        if let Some(cut) = self.shared.cut.borrow_mut().as_mut() {
            let (w, h) = self.shared.measure(s, t.size, t.weight, t.wrap.then_some(a.w));
            if a.w > 0.0 && if t.wrap { h > a.h + 0.5 } else { w > a.w + 0.5 } {
                cut.insert(s.to_string());
            }
        }
        if s.is_empty() || a.w <= 0.0 || !self.sees(a) {
            return;
        }
        let l = self.shared.layout(self.scale, s, t.size, t.weight, t.wrap.then_some(a.w));
        let (w, h) = self.shared.size(&l, t.size);
        // Places are often made to measure, and measuring is done at another scale.
        if !t.wrap && w > a.w + SLACK {
            l.set_width(units(a.w));
            l.set_ellipsize(pango::EllipsizeMode::End);
        } else if t.wrap && h > a.h {
            l.set_height(units(a.h));
            l.set_ellipsize(pango::EllipsizeMode::End);
        }
        let (w, h) = self.shared.size(&l, t.size);
        let top = if t.wrap { a.y } else { a.cy() - h / 2.0 };
        let own = self.shared.own();
        let (mut all, mut lines) = (vec![], l.iter());
        for n in 0.. {
            let (_, r) = lines.line_extents();
            let x = match t.align {
                Align::Left => a.x,
                Align::Center => a.cx() - length(r.width()) / 2.0,
                Align::Right => a.right() - length(r.width()),
            };
            let y = if own { (n as f32 * (ASCENT + DESCENT) + ASCENT) * t.size } else { length(lines.baseline()) };
            all.extend(lines.line_readonly().map(|line| (x as f64, self.floor(top + y), line)));
            if !lines.next_line() {
                break;
            }
        }
        // Letters reach over their line here and there, but not out of a place that is too small for them.
        let left = all.iter().map(|l| l.0 as f32).fold(a.x, f32::min);
        let place = if w > a.w + SLACK || h > a.h { a } else { rect(left, top, w.max(a.right() - left), h).inset(-t.size / 2.0, -t.size / 2.0) };
        self.letters(place, t.color, |cr| {
            for (x, y, line) in &all {
                cr.move_to(*x, *y);
                pangocairo::functions::show_layout_line(cr, line);
                if own && t.weight == 500 {
                    cr.move_to(*x, *y);
                    pangocairo::functions::layout_line_path(cr, line);
                    cr.set_line_width((t.size * BOLDER) as f64);
                    let _ = cr.stroke();
                }
            }
        });
    }
    /// Whatever `draw` writes inside `place`, in this colour, with edges as strong as DirectWrite makes them.
    fn letters(&self, place: Rect, col: Color, draw: impl FnOnce(&cairo::Context)) {
        let Ok((x0, y0, x1, y1)) = self.cr.clip_extents() else { return };
        let (l, t) = self.cr.user_to_device(x0.max(place.x as f64), y0.max(place.y as f64));
        let (r, b) = self.cr.user_to_device(x1.min(place.right() as f64), y1.min(place.bottom() as f64));
        let (l, t, r, b) = (l.floor(), t.floor(), r.ceil(), b.ceil());
        if r <= l || b <= t {
            return;
        }
        let px = crate::gfx::onto((r - l) as u32, (b - t) as u32, |cr| {
            cr.translate(-l, -t);
            cr.transform(self.cr.matrix());
            cr.set_source_rgba(col.r as f64, col.g as f64, col.b as f64, 1.0);
            draw(cr);
        });
        let Ok(mut px) = px else { return };
        let edge = edges(col);
        for p in px.chunks_exact_mut(4).filter(|p| p[3] != 0 && p[3] != 255) {
            let (old, new) = (p[3] as u32, edge[p[3] as usize] as u32);
            p.iter_mut().for_each(|v| *v = ((*v as u32 * new + old / 2) / old) as u8);
        }
        if self.cr.save().is_ok() {
            self.cr.identity_matrix();
            if picture(self.cr, &px, (r - l) as u32, (b - t) as u32, rect(l as f32, t as f32, (r - l) as f32, (b - t) as f32), Filter::Nearest) {
                self.cr.rectangle(l, t, r - l, b - t);
                self.cr.clip();
                let _ = self.cr.paint_with_alpha(col.a as f64);
            }
            let _ = self.cr.restore();
        }
    }
    pub fn measure(&self, s: &str, size: f32, weight: u16) -> f32 {
        self.shared.measure(s, size, weight, None).0
    }
    /// How high the text gets when it is broken into lines of this width.
    pub fn height(&self, s: &str, size: f32, weight: u16, w: f32) -> f32 {
        self.shared.measure(s, size, weight, Some(w)).1
    }
    /// A sign, by the number it has in Segoe Fluent Icons, centred in `a`.
    pub fn icon(&self, glyph: char, a: Rect, size: f32, col: Color) {
        if !self.sees(a) {
            return;
        }
        let Some(s) = glyphs::sign(glyph) else { return };
        let em = size * s.grow;
        let l = self.shared.lay(self.scale, s.at.encode_utf8(&mut [0; 4]), if s.filled { crate::fonts::ICONS_FILLED } else { crate::fonts::ICONS }, em, 400);
        let Some(line) = l.line_readonly(0) else { return };
        // The square stands on the line, and has no width besides.
        let (x, y) = ((a.cx() - em / 2.0) as f64, self.floor(a.cy() + size / 2.0) + ((em - size) / 2.0) as f64);
        self.letters(a.center(em + 2.0, em + 2.0), col, |cr| {
            cr.move_to(x, y);
            pangocairo::functions::show_layout_line(cr, &line);
        });
    }
    fn paint_image(&self, b: &Bitmap, a: Rect, k: f32, radius: f32, opacity: f32) {
        // A scale of nothing cannot be undone, and cairo would not paint anything after it.
        if !(k > 0.0 && k.is_finite()) || self.cr.save().is_err() {
            return;
        }
        let to = a.center(b.w as f32 * k, b.h as f32 * k);
        let pixels = |v: f32| (v * self.scale).round().max(1.0) as u32;
        let small = if k * self.scale < 0.9 { b.small(pixels(to.w), pixels(to.h)) } else { None };
        let b = small.as_deref().unwrap_or(b);
        if picture(self.cr, &b.bgra, b.w, b.h, to, Filter::Good) {
            self.rounded(a, radius);
            if opacity >= 1.0 {
                self.fill_path();
            } else {
                self.cr.clip();
                let _ = self.cr.paint_with_alpha(opacity as f64);
            }
        }
        let _ = self.cr.restore();
    }
    /// The image covering `a` (cropped, never stretched), with rounded corners.
    pub fn image(&self, b: &Bitmap, a: Rect, radius: f32, opacity: f32) {
        if self.sees(a) {
            self.paint_image(b, a, (a.w / b.w as f32).max(a.h / b.h as f32), radius, opacity);
        }
    }
    /// The whole image inside `a`, keeping its shape.
    pub fn image_fit(&self, b: &Bitmap, a: Rect, opacity: f32) {
        if self.sees(a) {
            let k = (a.w / b.w as f32).min(a.h / b.h as f32);
            self.paint_image(b, a.center(b.w as f32 * k, b.h as f32 * k), k, 0.0, opacity);
        }
    }
    /// Draw inside `r` as if it were a painter of its own.
    pub fn inner(&mut self, r: Rect, draw: impl FnOnce(&mut Painter)) {
        if self.cr.save().is_err() {
            return;
        }
        self.cr.translate(r.x as f64, r.y as f64);
        let mut p = Painter::new(self.cr, self.shared, self.scale, (r.w, r.h));
        // Things may stick out of `r`, so only the outer limits count.
        p.seen = self.seen.offset(-r.x, -r.y);
        draw(&mut p);
        drop(p);
        let _ = self.cr.restore();
    }
    pub fn clip(&mut self, a: Rect) {
        let _ = self.cr.save();
        self.cr.new_path();
        self.cr.rectangle(a.x as f64, a.y as f64, a.w.max(0.0) as f64, a.h.max(0.0) as f64);
        self.cr.clip();
        self.clips.push(self.seen);
        let s = self.seen;
        let (x, y) = (s.x.max(a.x), s.y.max(a.y));
        self.seen = rect(x, y, (s.right().min(a.right()) - x).max(0.0), (s.bottom().min(a.bottom()) - y).max(0.0));
    }
    pub fn unclip(&mut self) {
        if let Some(s) = self.clips.pop() {
            self.seen = s;
            let _ = self.cr.restore();
        }
    }
    /// Black pixels of a rounded, blurred box: the shadow texture.
    pub(crate) fn raw(&self, w: u32, h: u32, bgra: &[u8]) {
        if bgra.len() == (w * h * 4) as usize && self.cr.save().is_ok() {
            let all = rect(0.0, 0.0, w as f32 / self.scale, h as f32 / self.scale);
            if picture(self.cr, bgra, w, h, all, Filter::Nearest) {
                self.rounded(all, 0.0);
                self.fill_path();
            }
            let _ = self.cr.restore();
        }
    }
}

impl Drop for Painter<'_> {
    fn drop(&mut self) {
        while !self.clips.is_empty() {
            self.unclip();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Gfx;

    const WHITE: Color = Color { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
    fn style(size: f32, align: Align) -> TextStyle {
        TextStyle { size, weight: 400, align, color: WHITE, wrap: false }
    }
    fn paint(w: u32, h: u32, scale: f32, draw: impl FnOnce(&mut Painter)) -> Vec<u8> {
        Gfx::new().unwrap().offscreen(w, h, scale, draw).unwrap()
    }
    /// The columns and rows that something was painted in.
    fn ink(px: &[u8], w: usize) -> Option<(usize, usize, usize, usize)> {
        let on: Vec<(usize, usize)> = px.chunks_exact(4).enumerate().filter(|(_, p)| p[3] > 40).map(|(i, _)| (i % w, i / w)).collect();
        let (x, y) = (on.iter().map(|p| p.0), on.iter().map(|p| p.1));
        Some((x.clone().min()?, y.clone().min()?, x.max()?, y.max()?))
    }

    #[test]
    fn a_text_has_one_length() {
        let sh = Shared::new();
        let all = |sh: &Shared| ["", "Meet at the north entrance", "Zażółć gęślą jaźń", "日本語", "☀️ 17°"].map(|t| sh.measure(t, 13.0, 400, None));
        let before = all(&sh);
        for scale in [1.25, 1.5, 2.0] {
            assert_eq!(sh.layout(scale, "Meet at the north entrance", 13.0, 400, None).size(), sh.layout(1.0, "Meet at the north entrance", 13.0, 400, None).size());
        }
        sh.trim();
        assert_eq!(before, all(&sh));
        assert_eq!(before[0].0, 0.0);
        assert!(before.iter().all(|m| (m.1 - 13.0 * (ASCENT + DESCENT)).abs() < 0.01), "{before:?}");
        // The space at the end counts: the caret stands behind it.
        assert!(sh.measure("a ", 13.0, 400, None).0 > sh.measure("a", 13.0, 400, None).0 + 1.0);
    }
    #[test]
    fn figures_have_one_width() {
        let sh = Shared::new();
        for family in ["", "Ubuntu Sans"] {
            sh.set_family(family);
            for weight in [400, 600, 700] {
                let w: Vec<f32> = ('0'..='9').map(|c| sh.measure(&c.to_string(), 100.0, weight, None).0).collect();
                assert!(w.iter().all(|v| *v == w[0] && *v > 0.0), "{family} {weight}: {w:?}");
            }
        }
    }
    #[test]
    fn weights_differ() {
        let dark = |weight| {
            let px = paint(200, 40, 1.0, |p| p.text("Hamburg 123", p.area(), TextStyle { weight, ..style(24.0, Align::Left) }));
            px.chunks_exact(4).map(|p| p[3] as u64).sum::<u64>()
        };
        let all = [400, 500, 600, 700].map(dark);
        assert!(all.windows(2).all(|w| w[0] as f32 * 1.03 < w[1] as f32), "{all:?}");
        let faint = paint(200, 40, 1.0, |p| p.text("Hamburg", p.area(), TextStyle { weight: 500, color: WHITE.alpha(0.5), ..style(24.0, Align::Left) }));
        assert!(faint.iter().all(|v| *v <= 129), "the outline does not show");
    }
    #[test]
    fn finds_the_character_at_a_point() {
        let sh = Shared::new();
        let t = "aż日👩‍👩‍👧b";
        let x = |n: usize| sh.measure(&t.chars().take(n).collect::<String>(), 20.0, 400, None).0;
        for n in [0, 1, 2, 3, 8] {
            assert_eq!(sh.char_at(t, 20.0, 400, x(n) + 0.5), n);
        }
        // The family is five characters and one picture; the caret goes before or behind it.
        assert_eq!(sh.char_at(t, 20.0, 400, x(3) + 4.0), 3);
        assert_eq!(sh.char_at(t, 20.0, 400, x(8) - 4.0), 8);
        assert_eq!(sh.char_at(t, 20.0, 400, -5.0), 0);
        assert_eq!(sh.char_at(t, 20.0, 400, 1000.0), 9);
        assert_eq!(sh.char_at("", 20.0, 400, 3.0), 0);
    }
    #[test]
    fn long_texts_are_cut() {
        let gfx = Gfx::new().unwrap();
        let w = gfx.shared.measure("Meet at the north entrance", 13.0, 400, None).0;
        gfx.shared.cut();
        let one = |room: f32| {
            let px = gfx.offscreen(300, 24, 1.0, |p| p.text("Meet at the north entrance", rect(4.0, 0.0, room, 24.0), style(13.0, Align::Left))).unwrap();
            (ink(&px, 300).unwrap(), px)
        };
        let (whole, px) = one(w);
        assert!(gfx.shared.cut().is_empty());
        assert_eq!(px, one(280.0).1, "made to measure, and still whole");
        let (less, _) = one(80.0);
        assert_eq!(gfx.shared.cut(), ["Meet at the north entrance"]);
        assert!(less.2 < 85 && less.2 > 60 && whole.2 > 100, "{less:?} {whole:?}");
    }
    #[test]
    fn paragraphs_end_where_their_place_does() {
        let sh = Gfx::new().unwrap();
        let t = "One two three four five six seven eight nine ten eleven twelve";
        let (_, h) = sh.shared.measure(t, 12.0, 400, Some(80.0));
        assert!((h / (12.0 * (ASCENT + DESCENT))).round() >= 4.0);
        let rows = |room: f32| ink(&sh.offscreen(90, 120, 1.0, |p| p.text(t, rect(0.0, 0.0, 80.0, room), TextStyle { wrap: true, ..style(12.0, Align::Left) })).unwrap(), 90).unwrap().3;
        assert!(rows(32.0) < 32 && rows(32.0) > 24, "{}", rows(32.0));
        assert!(rows(h) > 50);
    }
    #[test]
    fn stands_in_the_middle() {
        for (align, want) in [(Align::Left, 0.0), (Align::Center, 50.0), (Align::Right, 100.0)] {
            let i = ink(&paint(200, 80, 2.0, |p| p.text("H", p.area(), style(20.0, align))), 200).unwrap();
            let mid = (i.0 + i.2) as f32 / 4.0;
            assert!((mid - want).abs() < 12.0, "{align:?}: {mid}");
            // Half of a capital is 0.35 em above the line, and the line is 0.414 em below the middle.
            assert!(((i.1 + i.3) as f32 / 4.0 - 21.0).abs() < 1.5, "{i:?}");
        }
    }
    #[test]
    fn edges_are_stronger_in_white() {
        let (white, black) = (edges(WHITE), edges(Color { r: 0.0, g: 0.0, b: 0.0, a: 0.3 }));
        assert_eq!((white[0], white[128], white[255]), (0, 178, 255));
        assert_eq!((black[0], black[128], black[255]), (0, 118, 255));
        assert!(white.windows(2).chain(black.windows(2)).all(|w| w[0] <= w[1]));
        // Nothing gets brighter than its colour allows.
        let px = paint(90, 24, 1.0, |p| p.text("Hamburg", p.area(), TextStyle { color: Color { r: 0.2, g: 0.6, b: 1.0, a: 0.5 }, ..style(14.0, Align::Left) }));
        assert!(px.chunks_exact(4).all(|p| p[0].abs_diff(p[3]) <= 1 && p[1] <= p[0] && p[2] <= p[1] && p[3] <= 128));
    }
    #[test]
    fn letters_stand_between_pixels() {
        let at = |x: f32| paint(40, 24, 1.0, |p| p.text("l", rect(x, 0.0, 30.0, 24.0), style(14.0, Align::Left)));
        assert_ne!(at(4.0), at(4.5));
        assert!(at(4.25).chunks_exact(4).all(|p| p[0] == p[1] && p[1] == p[2]), "no coloured edges");
    }
    #[test]
    fn signs_of_other_scripts_and_pictures() {
        let gfx = Gfx::new().unwrap();
        for t in ["日本語", "العربية", "Привет", "한국어", "Tiếng Việt", "⛈️"] {
            assert_eq!(gfx.shared.layout(1.0, t, 13.0, 400, None).unknown_glyphs_count(), 0, "{t}");
        }
        let px = gfx.offscreen(40, 40, 1.0, |p| p.text("🌙", p.area(), style(24.0, Align::Center))).unwrap();
        assert!(px.chunks_exact(4).any(|p| p[3] > 200 && p[0].abs_diff(p[2]) > 60), "in colour");
        // The weather is as wide as on Windows, and Noto is no larger than Segoe UI would be.
        let wide = |t: &str| gfx.shared.measure(t, 16.0, 400, None).0 / 16.0;
        assert!((wide("⛅") - 1.373).abs() < 0.02, "{}", wide("⛅"));
        let noto = Shared::new();
        noto.set_family("Noto Sans");
        let there = noto.measure("Привет", 16.0, 400, None).0 / 16.0;
        assert!(!noto.has_family("Noto Sans") || (wide("Привет") / there - 0.94).abs() < 0.01, "{} {there}", wide("Привет"));
        // The same number is written differently in Japan and in China.
        let bone = |tag: &str| {
            gfx.shared.set_locale(tag);
            gfx.offscreen(60, 60, 1.0, |p| p.text("骨", p.area(), style(48.0, Align::Left))).unwrap()
        };
        assert_ne!(bone("ja-JP"), bone("zh-CN"));
    }
    #[test]
    fn typefaces() {
        let sh = Shared::new();
        assert!(sh.has_family("selawik") && !sh.has_family("No Such Typeface"));
        let own = sh.measure("Hamburg", 20.0, 400, None);
        sh.set_family("Noto Sans Mono");
        let other = sh.measure("Hamburg", 20.0, 400, None);
        sh.set_family("No Such Typeface");
        assert_eq!(own, sh.measure("Hamburg", 20.0, 400, None));
        assert!(own != other || !sh.has_family("Noto Sans Mono"));
    }
    #[test]
    fn pictures_keep_their_pixels() {
        let half = [10, 20, 30, 128];
        let b = Bitmap::new(4, 4, half.repeat(16));
        assert_eq!(paint(4, 4, 1.0, |p| p.image(&b, p.area(), 0.0, 1.0)), half.repeat(16));
        assert_eq!(paint(8, 8, 2.0, |p| p.image_fit(&b, p.area(), 1.0)), half.repeat(64));
        assert_eq!(paint(4, 4, 1.0, |p| p.raw(4, 4, &b.bgra)), half.repeat(16));
        let faint = paint(4, 4, 1.0, |p| p.image(&b, p.area(), 0.0, 0.5));
        assert!(faint.chunks_exact(4).all(|p| p[3].abs_diff(64) <= 1 && p[2].abs_diff(15) <= 1), "{:?}", &faint[..4]);
        // Large ones get small without holes: a chequerboard becomes grey.
        let board: Vec<u8> = (0..256 * 256).flat_map(|i| [if (i % 256 + i / 256) % 2 == 0 { 255 } else { 0 }, 0, 0, 255]).collect();
        let small = paint(16, 16, 1.0, |p| p.image_fit(&Bitmap::new(256, 256, board.clone()), p.area(), 1.0));
        assert!(small.chunks_exact(4).all(|p| p[0].abs_diff(128) < 12), "{:?}", &small[..16]);
        // In a second size, and then again: every time the same.
        let b = Bitmap::new(256, 256, board);
        let of = |side: u32| paint(side, side, 1.0, |p| p.image_fit(&b, p.area(), 1.0));
        let first = [16, 20, 24, 28].map(of);
        assert_eq!(first, [16, 20, 24, 28].map(of));
        assert_eq!((&first[0], b.small.borrow().len()), (&small, SIZES));
        // Nothing is stretched: the wide one is cropped or leaves room.
        let wide = Bitmap::new(8, 2, half.repeat(16));
        assert_eq!(ink(&paint(8, 8, 1.0, |p| p.image_fit(&wide, p.area(), 1.0)), 8), Some((0, 3, 7, 4)));
        assert_eq!(ink(&paint(8, 8, 1.0, |p| p.image(&wide, p.area(), 0.0, 1.0)), 8), Some((0, 0, 7, 7)));
    }
    #[test]
    fn clips_and_inner_painters_end() {
        let px = paint(20, 20, 1.0, |p| {
            p.clip(rect(0.0, 0.0, 10.0, 20.0));
            assert!(!p.sees(rect(12.0, 0.0, 4.0, 4.0)));
            p.inner(rect(5.0, 5.0, 10.0, 10.0), |q| {
                assert_eq!(q.area(), rect(0.0, 0.0, 10.0, 10.0));
                q.clip(rect(0.0, 0.0, 10.0, 5.0));
                q.fill(q.area(), 0.0, WHITE);
            });
            p.unclip();
            p.fill(rect(19.0, 19.0, 1.0, 1.0), 0.0, WHITE);
        });
        let on: Vec<usize> = px.chunks_exact(4).enumerate().filter(|(_, p)| p[3] > 0).map(|(i, _)| i).collect();
        assert_eq!(on.len(), 26);
        assert!(on.iter().take(25).all(|i| (5..10).contains(&(i % 20)) && (5..10).contains(&(i / 20))));
    }
    #[test]
    fn a_picture_without_size_breaks_nothing() {
        let b = Bitmap::new(1, 1, vec![255; 4]);
        let px = paint(4, 4, 1.0, |p| {
            p.image(&b, rect(1.0, 1.0, 0.0, 0.0), 0.0, 1.0);
            p.chart(rect(0.0, 0.0, 4.0, 4.0), &[f32::NAN, 1.0], 1.0, WHITE, true);
            p.stroke(rect(0.0, 0.0, 0.0, 0.0), 4.0, 1.0, WHITE);
            p.fill(p.area(), 0.0, WHITE);
        });
        assert!(px.iter().all(|v| *v == 255));
    }
}
