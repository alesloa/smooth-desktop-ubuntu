//! A piece of glass: backdrop, tint, rim, shadow and content that all follow one shape.
//!
//! The shape is five numbers in one property set. Springs run on those numbers inside the
//! compositor, and everything else is an expression of them, so no part can lag behind another.
use crate::comp::*;
use crate::effect::Effect;
use crate::gfx::Gfx;
use smooth_motion::{Animated, Spring};
use smooth_shapes::color::{Color, Palette};
use smooth_shapes::{rect, Rect};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

pub fn ui_color(c: Color) -> crate::comp::Color {
    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    crate::comp::Color { A: q(c.a), R: q(c.r), G: q(c.g), B: q(c.b) }
}
pub fn span(d: Duration) -> TimeSpan {
    TimeSpan { Duration: (d.as_nanos() / 100) as i64 }
}

/// How the glass is made; shared by all pieces on one screen.
#[derive(Clone)]
pub enum Backdrop {
    /// What is behind the window, blurred live by the compositor.
    Live,
    /// The wallpaper, blurred once. Placed at the origin of the overlay.
    Wallpaper(CompositionBrush),
    Solid,
}

pub struct GlassStyle {
    pub backdrop: Backdrop,
    /// How far the blur under glass that lies on other glass goes.
    blur: f32,
    shadows: [Shadow; 5],
}

/// The shadow of a piece of glass. Each is made for the corners of what casts it: where the two differ, it gets heavy.
#[derive(Clone, Copy, PartialEq)]
pub enum Cast {
    /// Panels, and islands while they grow into one. It follows the corners of the glass, at every moment on the way.
    Panel,
    Menu,
    Tip,
    /// Hardly there: for the search, which stands alone in the middle of the screen.
    Find,
    /// Like `Panel`, but as it was chosen, see `Under`.
    Island,
}
/// The picture of a shadow, one for each `Cast`.
#[derive(Clone)]
struct Shadow {
    picture: CompositionBrush,
    /// How far it reaches, how much is around its middle, and how far below the glass it hangs.
    reach: f32,
    inset: f32,
    drop: f32,
}

/// The shadow under the islands: how strong it is and how far it reaches, and how far below them it hangs. All are parts of the usual.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Under {
    pub strength: f32,
    pub size: f32,
    pub drop: f32,
}
impl Default for Under {
    fn default() -> Self {
        Under { strength: 1.0, size: 1.0, drop: 1.0 }
    }
}
/// How far below the glass its shadow hangs, as a share of its reach.
const DROP: f32 = 0.08;

impl GlassStyle {
    pub fn new(gfx: &Rc<Gfx>, backdrop: Backdrop, scale: f32, strength: f32, under: Under) -> Result<GlassStyle> {
        // Everything is measured in units times the scale of the screen, so it looks the same on every one.
        let nine = |reach: f32, corner: f32, strength: f32, under: Under| -> Result<Shadow> {
            let usual = (reach * DROP * scale).round();
            let (reach, corner) = ((reach * under.size * scale).round(), (corner * crate::painter::corners() * scale).round());
            let inset = reach + corner;
            let n = (inset * 2.0) as u32 + 2;
            let px = shadow_pixels(n, reach, corner, strength, usual, under);
            let layer = gfx.layer()?;
            layer.paint(n as f32, n as f32, 1.0, |p| p.raw(n, n, &px))?;
            layer.stretch()?;
            Ok(Shadow { picture: layer.brush().cast()?, reach, inset, drop: (usual * under.drop).round() })
        };
        // In the order of `Cast`.
        let shadows = [
            nine(26.0, 27.0, strength, Under::default())?,
            nine(16.0, 18.0, strength * 0.9, Under::default())?,
            nine(8.0, 11.0, strength * 0.7, Under::default())?,
            nine(26.0, 26.0, strength * 0.5, Under::default())?,
            nine(26.0, 27.0, strength, under)?,
        ];
        Ok(GlassStyle { backdrop, blur: (20.0 * scale).round(), shadows })
    }
}

/// The corners of a panel, for whose shadow corners of `corner` were painted: 28 for 27.
fn full_corner(corner: f32) -> f32 {
    corner * 28.0 / 27.0
}

/// `usual` is how far below the glass it hangs unless something else was chosen.
fn shadow_pixels(n: u32, reach: f32, corner: f32, strength: f32, usual: f32, under: Under) -> Vec<u8> {
    let drop = (usual * under.drop).round();
    // One that hangs lower is seen further in, and gets darker up to there: an even plate with an edge would show otherwise.
    let deep = (drop - usual).max(0.0);
    // The stronger or lower it is, the more a lighter spot at the corners would be seen.
    let dip = 0.3 / under.strength.max(under.drop).max(1.0);
    let half = n as f32 / 2.0;
    let edge = half - reach;
    let mut out = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        for x in 0..n {
            let (px, py) = ((x as f32 + 0.5 - half).abs(), (y as f32 + 0.5 - half).abs());
            let (qx, qy) = (px - edge + corner, py - edge + corner);
            let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - corner;
            // It only ever gets lighter, slower and slower, so there is no place where it is seen to end.
            let soft = (1.0 - ((d + deep) / (reach + deep)).clamp(0.0, 1.0)).powi(3) * 0.44;
            // Less light is missing around a corner than along an edge.
            let (cx, cy) = (qx.max(0.0), qy.max(0.0));
            let round = 1.0 - dip * (2.0 * cx * cy / (cx * cx + cy * cy).max(1.0)).powi(2);
            // Nothing in the middle: it would show through the glass as a dark plate. The shadow hangs a little lower than
            // the glass, and so far in it is still needed.
            let hollow = (d + drop + 2.0).clamp(0.0, 1.0);
            // Stronger is like several on top of each other, which never ends in plain black.
            let a = (1.0 - (1.0 - (soft * round * strength).clamp(0.0, 1.0)).powf(under.strength)) * hollow;
            out.extend_from_slice(&[0, 0, 0, (a * 255.0).round() as u8]);
        }
    }
    out
}

/// Where a piece of glass is, in physical pixels of its overlay. `ax`/`ay` say which point of it
/// stays put while it grows: `(0.5, 1.0)` is the middle of the bottom edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub rect: Rect,
    pub radius: f32,
}

pub struct Glass {
    gfx: Rc<Gfx>,
    pub root: ContainerVisual,
    props: CompositionPropertySet,
    backdrop: SpriteVisual,
    tint: SpriteVisual,
    shadow: SpriteVisual,
    rim: ShapeVisual,
    /// Clipped to the shape; its origin is the overlay's origin.
    pub content: ContainerVisual,
    /// Not clipped; its origin is the overlay's origin too.
    pub above: ContainerVisual,
    anchor: Cell<(f32, f32)>,
    values: RefCell<[Animated; 5]>,
    visible: Cell<bool>,
    pressed: Cell<bool>,
    lifted: Cell<f32>,
    /// Which shadow, and how much larger than usual.
    cast: Cell<(Cast, f32)>,
    /// Those there are, from the style.
    shadows: RefCell<Option<[Shadow; 5]>>,
    shaded: Cell<bool>,
    /// What is on it is scaled the other way, see `steady`.
    steady: Cell<bool>,
    /// The point around which it is scaled.
    middle: Cell<Vector3>,
    fade_until: Cell<Option<Instant>>,
    /// Of the glass and its rim, as last told: top to bottom, twice. And where they are shown.
    colours: Cell<Option<[Color; 4]>>,
    stops: RefCell<Vec<CompositionColorGradientStop>>,
    /// Blurs what other glass of the same window shows underneath.
    frost: RefCell<Option<SpriteVisual>>,
}

const NAMES: [&HSTRING; 5] = [h!("px"), h!("py"), h!("w"), h!("h"), h!("r")];

impl Glass {
    pub fn new(gfx: &Rc<Gfx>, overlay: (f32, f32)) -> Result<Glass> {
        let c = &gfx.compositor;
        let props = c.CreatePropertySet()?;
        for n in NAMES.iter().chain(&[h!("ax"), h!("ay")]) {
            props.InsertScalar(n, 0.0)?;
        }
        let expr = |e: &HSTRING| -> Result<ExpressionAnimation> {
            let x = c.CreateExpressionAnimationWithExpression(e)?;
            x.SetReferenceParameter(h!("g"), &props)?;
            Ok(x)
        };
        const POS: &str = "Vector2(g.px - g.w * g.ax, g.py - g.h * g.ay)";
        let pos2 = expr(&HSTRING::from(POS))?;
        let pos3 = expr(&HSTRING::from("Vector3(g.px - g.w * g.ax, g.py - g.h * g.ay, 0)"))?;
        let size = expr(h!("Vector2(g.w, g.h)"))?;
        let radius = expr(h!("Vector2(Min(g.r, Min(g.w, g.h) / 2), Min(g.r, Min(g.w, g.h) / 2))"))?;

        let geo = c.CreateRoundedRectangleGeometry()?;
        geo.StartAnimation(h!("Offset"), &pos2)?;
        geo.StartAnimation(h!("Size"), &size)?;
        geo.StartAnimation(h!("CornerRadius"), &radius)?;

        let root = c.CreateContainerVisual()?;
        let shadow = c.CreateSpriteVisual()?;
        let body = c.CreateContainerVisual()?;
        body.SetSize(Vector2 { X: overlay.0, Y: overlay.1 })?;
        body.SetClip(&c.CreateGeometricClipWithGeometry(&geo)?)?;
        let (backdrop, tint) = (c.CreateSpriteVisual()?, c.CreateSpriteVisual()?);
        for v in [&backdrop, &tint] {
            v.StartAnimation(h!("Offset"), &pos3)?;
            v.StartAnimation(h!("Size"), &size)?;
            body.Children()?.InsertAtTop(v)?;
        }
        let content = c.CreateContainerVisual()?;
        body.Children()?.InsertAtTop(&content)?;
        let above = c.CreateContainerVisual()?;

        let rim = c.CreateShapeVisual()?;
        rim.SetSize(Vector2 { X: overlay.0, Y: overlay.1 })?;
        let line = c.CreateRoundedRectangleGeometry()?;
        line.StartAnimation(h!("Offset"), &expr(h!("Vector2(g.px - g.w * g.ax + 0.5, g.py - g.h * g.ay + 0.5)"))?)?;
        line.StartAnimation(h!("Size"), &expr(h!("Vector2(Max(g.w - 1, 0), Max(g.h - 1, 0))"))?)?;
        line.StartAnimation(h!("CornerRadius"), &expr(h!("Vector2(Max(Min(g.r, Min(g.w, g.h) / 2) - 0.5, 0), Max(Min(g.r, Min(g.w, g.h) / 2) - 0.5, 0))"))?)?;
        let shape = c.CreateSpriteShapeWithGeometry(&line)?;
        shape.SetStrokeThickness(1.0)?;
        rim.Shapes()?.Append(&shape)?;

        let kids = root.Children()?;
        kids.InsertAtTop(&shadow)?;
        kids.InsertAtTop(&body)?;
        kids.InsertAtTop(&rim)?;
        kids.InsertAtTop(&above)?;
        root.SetIsVisible(false)?;
        Ok(Glass {
            gfx: gfx.clone(),
            root,
            props,
            backdrop,
            tint,
            shadow,
            rim,
            content,
            above,
            anchor: Cell::new((0.0, 0.0)),
            values: RefCell::new([Animated::new(0.0); 5]),
            visible: Cell::new(false),
            pressed: Cell::new(false),
            lifted: Cell::new(0.0),
            cast: Cell::new((Cast::Panel, 1.0)),
            shadows: RefCell::new(None),
            shaded: Cell::new(true),
            steady: Cell::new(false),
            middle: Cell::default(),
            fade_until: Cell::new(None),
            colours: Cell::new(None),
            stops: Default::default(),
            frost: RefCell::new(None),
        })
    }

    /// For glass that lies on other glass. The live backdrop only knows what is behind the window, so
    /// without this the text underneath would shine through. Call it before `style`.
    pub fn over(&self) -> Result<()> {
        let v = self.gfx.compositor.CreateSpriteVisual()?;
        v.StartAnimation(h!("Offset"), &self.expr(h!("Vector3(g.px - g.w * g.ax, g.py - g.h * g.ay, 0)"))?)?;
        v.StartAnimation(h!("Size"), &self.expr(h!("Vector2(g.w, g.h)"))?)?;
        self.backdrop.Parent()?.Children()?.InsertAbove(&v, &self.backdrop)?;
        self.frost.replace(Some(v));
        Ok(())
    }
    /// A formula in which `g` is the shape.
    fn expr(&self, e: &HSTRING) -> Result<ExpressionAnimation> {
        let x = self.gfx.compositor.CreateExpressionAnimationWithExpression(e)?;
        x.SetReferenceParameter(h!("g"), &self.props)?;
        Ok(x)
    }

    fn colours_of(p: &Palette) -> [Color; 4] {
        [p.tint.0, p.tint.1, p.rim, p.rim.alpha(p.rim.a * 0.3)]
    }
    /// Would it have other colours with these?
    pub fn recolours(&self, p: &Palette) -> bool {
        self.colours.get().is_some_and(|c| c != Self::colours_of(p))
    }
    /// Only other colours; everything else of the glass stays as it is.
    pub fn retint(&self, p: &Palette, time: Duration) -> Result<()> {
        let to = Self::colours_of(p);
        if self.colours.replace(Some(to)) == Some(to) {
            return Ok(());
        }
        self.stops.borrow().iter().zip(to).try_for_each(|(s, c)| dye(s, None, c, time))
    }

    /// It takes `time` to get from the colours it has to the new ones.
    pub fn style(&self, s: &GlassStyle, p: &Palette, time: Duration) -> Result<()> {
        let c = &self.gfx.compositor;
        // Behind a colour that nothing shines through there is no need to blur anything.
        let full = p.tint.0.a >= 1.0 && p.tint.1.a >= 1.0;
        let backdrop = if full { &Backdrop::Solid } else { &s.backdrop };
        match backdrop {
            Backdrop::Live => {
                // Raw blur washes colours out; put some life back.
                let brush = c.CreateEffectFactory(&Effect::saturation(if p.dark { 1.55 } else { 1.35 }))?.CreateBrush()?;
                brush.SetSource(&c.CreateHostBackdropBrush()?)?;
                self.backdrop.SetBrush(&brush)?;
            }
            Backdrop::Wallpaper(b) => self.backdrop.SetBrush(b)?,
            Backdrop::Solid => self.backdrop.SetBrush(&c.CreateColorBrushWithColor(ui_color(p.solid))?)?,
        }
        if let Some(f) = &*self.frost.borrow() {
            let live = matches!(backdrop, Backdrop::Live);
            if live {
                let brush = c.CreateEffectFactory(&Effect::blur(s.blur))?.CreateBrush()?;
                brush.SetSource(&c.CreateBackdropBrushBelow(&self.root)?)?;
                f.SetBrush(&brush)?;
            }
            f.SetIsVisible(live)?;
        }
        // The wallpaper is drawn as if the sprite were the whole screen.
        let expr = |e: &HSTRING| self.expr(e);
        if let Backdrop::Wallpaper(_) = backdrop {
            self.backdrop.StopAnimation(h!("Offset"))?;
            self.backdrop.StopAnimation(h!("Size"))?;
            self.backdrop.SetOffset(Vector3::default())?;
            self.backdrop.SetSize(self.rim.Size()?)?;
        } else {
            self.backdrop.StartAnimation(h!("Offset"), &expr(h!("Vector3(g.px - g.w * g.ax, g.py - g.h * g.ay, 0)"))?)?;
            self.backdrop.StartAnimation(h!("Size"), &expr(h!("Vector2(g.w, g.h)"))?)?;
        }
        let to = Self::colours_of(p);
        let from = self.colours.replace(Some(to)).filter(|f| !time.is_zero() && *f != to);
        let mut stops = vec![];
        let mut fall = |first: usize| -> Result<CompositionLinearGradientBrush> {
            let b = c.CreateLinearGradientBrush()?;
            b.SetStartPoint(Vector2 { X: 0.0, Y: 0.0 })?;
            b.SetEndPoint(Vector2 { X: 0.0, Y: 1.0 })?;
            for i in [first, first + 1] {
                let stop = c.CreateColorGradientStopWithOffsetAndColor((i - first) as f32, ui_color(to[i]))?;
                if let Some(f) = from {
                    dye(&stop, Some(f[i]), to[i], time)?;
                }
                b.ColorStops()?.Append(&stop)?;
                stops.push(stop);
            }
            Ok(b)
        };
        self.tint.SetBrush(&fall(0)?)?;
        self.rim.Shapes()?.GetAt(0)?.cast::<CompositionSpriteShape>()?.SetStrokeBrush(&fall(2)?)?;
        self.stops.replace(stops);
        self.shadows.replace(Some(s.shadows.clone()));
        self.shade()
    }
    /// Which shadow it casts, `size` times as large as usual. Call it before `style`.
    pub fn cast(&self, cast: Cast, size: f32) {
        self.cast.set((cast, size));
    }
    /// The shadow of what the glass has turned into.
    pub fn recast(&self, cast: Cast, size: f32) -> Result<()> {
        if self.cast.replace((cast, size)) == (cast, size) {
            return Ok(());
        }
        self.shade()
    }
    fn shade(&self) -> Result<()> {
        let (cast, size) = self.cast.get();
        let shadows = self.shadows.borrow();
        let Some(Shadow { picture, reach, inset, drop }) = shadows.as_ref().map(|s| &s[cast as usize]) else { return Ok(()) };
        let shadow = self.gfx.compositor.CreateNineGridBrush()?;
        shadow.SetInsets(*inset)?;
        shadow.SetInsetScales(size)?;
        shadow.SetSource(picture)?;
        self.shadow.SetBrush(&shadow)?;
        let expr = |e: String| self.expr(&HSTRING::from(e));
        if matches!(cast, Cast::Panel | Cast::Island) {
            // Made for the corners of a panel, and as much smaller as those of the glass are right now. With a size of its
            // own for each, one of the two would stick out under the other while an island opens or closes.
            // Square ones have nothing to follow.
            let corner = *inset - reach;
            let s = format!("(1 + (Min(g.r, Min(g.w, g.h) / 2) - {}) * {})", full_corner(corner), if corner < 2.0 { 0.0 } else { 0.875 / corner });
            shadow.StartAnimation(h!("InsetScale"), &expr(s.clone())?)?;
            self.shadow.StartAnimation(h!("Offset"), &expr(format!("Vector3(g.px - g.w * g.ax - {reach} * {s}, g.py - g.h * g.ay - {} * {s}, 0)", reach - drop))?)?;
            return self.shadow.StartAnimation(h!("Size"), &expr(format!("Vector2(g.w + {0} * {s}, g.h + {0} * {s})", reach * 2.0))?);
        }
        let r = (reach * size).round();
        self.shadow.StartAnimation(h!("Offset"), &expr(format!("Vector3(g.px - g.w * g.ax - {r}, g.py - g.h * g.ay - {r} + {}, 0)", (r * DROP).round()))?)?;
        self.shadow.StartAnimation(h!("Size"), &expr(format!("Vector2(g.w + {0}, g.h + {0})", r * 2.0))?)
    }
    /// Cast a shadow or none.
    pub fn panel_shadow(&self, visible: bool) {
        if self.shaded.replace(visible) == visible {
            return;
        }
        let _ = self.shadow.SetIsVisible(visible);
        if visible {
            // Not all at once.
            let _ = fade(&self.shadow, Some(0.0), 1.0, Duration::from_millis(180), Duration::ZERO);
        }
    }
    /// Cast no shadow.
    pub fn flat(&self) -> Result<()> {
        self.shaded.set(false);
        self.shadow.SetIsVisible(false)
    }

    pub fn resize_overlay(&self, w: f32, h: f32) -> Result<()> {
        let s = Vector2 { X: w, Y: h };
        self.rim.SetSize(s)?;
        self.content.Parent()?.cast::<Visual>()?.SetSize(s)
    }

    /// Tie content of size `w`×`h` to the resting point: while the glass grows from its bottom
    /// edge the content stays on that edge and is only uncovered.
    pub fn pin(&self, v: &ContainerVisual, w: f32, h: f32) -> Result<()> {
        v.SetSize(Vector2 { X: w, Y: h })?;
        let x = self.gfx.compositor.CreateExpressionAnimationWithExpression(&HSTRING::from(format!("Vector3(g.px - {w} * g.ax, g.py - {h} * g.ay, 0)")))?;
        x.SetReferenceParameter(h!("g"), &self.props)?;
        v.StartAnimation(h!("Offset"), &x)
    }

    /// Put content where it will be when the glass has arrived, and let the glass uncover it there. What moves along with a spring
    /// lies between the pixels most of the time: its text is blurred, and trembles until all is at rest.
    pub fn fix(&self, v: &ContainerVisual, to: Rect) -> Result<()> {
        v.StopAnimation(h!("Offset"))?;
        v.SetSize(Vector2 { X: to.w, Y: to.h })?;
        v.SetOffset(Vector3 { X: to.x.round(), Y: to.y.round(), Z: 0.0 })
    }

    fn numbers(&self, s: Shape) -> [f32; 5] {
        let (ax, ay) = self.anchor.get();
        [s.rect.x + s.rect.w * ax, s.rect.y + s.rect.h * ay, s.rect.w, s.rect.h, s.radius]
    }

    /// Change the resting point without moving anything.
    pub fn set_anchor(&self, ax: f32, ay: f32) -> Result<()> {
        if self.anchor.get() == (ax, ay) {
            return Ok(());
        }
        let now = Instant::now();
        let shape = self.shape(now);
        self.anchor.set((ax, ay));
        self.props.InsertScalar(h!("ax"), ax)?;
        self.props.InsertScalar(h!("ay"), ay)?;
        self.move_to(shape, None)
    }

    /// Head for a shape. `None` jumps there.
    pub fn move_to(&self, s: Shape, spring: Option<Spring>) -> Result<()> {
        let now = Instant::now();
        let target = self.numbers(s);
        let mut vals = self.values.borrow_mut();
        for (i, a) in vals.iter_mut().enumerate() {
            if a.target() == target[i] && (spring.is_some() || a.settled(now)) {
                continue;
            }
            drive(&self.gfx.compositor, &self.props, NAMES[i], a, target[i], spring, now)?;
        }
        Ok(())
    }
    /// The way still ahead of the point that `pin` ties content to.
    pub fn path(&self, now: Instant) -> crate::thumbs::Path {
        let v = self.values.borrow();
        let mut steps = vec![];
        for i in 0..60u32 {
            // Close enough that the curve between two of them is that of the spring.
            let t = Duration::from_millis(25) * i;
            let ((x, vx), (y, vy)) = (v[0].at(now + t), v[1].at(now + t));
            steps.push((t.as_secs_f32(), (x, y), (vx, vy)));
            if v[0].settled(now + t) && v[1].settled(now + t) {
                break;
            }
        }
        crate::thumbs::Path { to: (v[0].target(), v[1].target()), steps }
    }
    /// Where it is on screen right now.
    pub fn shape(&self, now: Instant) -> Shape {
        let v = self.values.borrow();
        let [px, py, w, h, r] = [0, 1, 2, 3, 4].map(|i| v[i].value(now));
        let (ax, ay) = self.anchor.get();
        Shape { rect: rect(px - w * ax, py - h * ay, w, h), radius: r }
    }
    pub fn target(&self) -> Shape {
        let v = self.values.borrow();
        let [px, py, w, h, r] = [0, 1, 2, 3, 4].map(|i| v[i].target());
        let (ax, ay) = self.anchor.get();
        Shape { rect: rect(px - w * ax, py - h * ay, w, h), radius: r }
    }
    /// How long until nothing of it is more than a pixel from where it belongs.
    pub fn left(&self, now: Instant) -> Duration {
        self.values.borrow().iter().map(|v| v.left(now, 1.0)).max().unwrap_or_default()
    }
    pub fn settled(&self, now: Instant) -> bool {
        self.values.borrow().iter().all(|v| v.settled(now))
    }
    pub fn visible(&self) -> bool {
        self.visible.get()
    }
    pub fn show(&self) -> Result<()> {
        self.visible.set(true);
        self.fade_until.set(None);
        self.root.SetIsVisible(true)?;
        fade(&self.root, None, 1.0, Duration::ZERO, Duration::ZERO)?;
        self.loose()?;
        scale(&self.root, None, 1.0, None, Duration::ZERO)
    }
    /// It is there at once, and what is on it appears where it belongs: for glass that grows out of something.
    pub fn live_in(&self, from: (f32, f32), time: Duration) -> Result<()> {
        self.show()?;
        self.middle.set(Vector3 { X: from.0, Y: from.1, Z: 0.0 });
        self.root.SetCenterPoint(self.middle.get())?;
        if time.is_zero() {
            return Ok(());
        }
        [&self.content, &self.above].iter().try_for_each(|v| fade(*v, Some(0.0), 1.0, time.mul_f32(0.8), Duration::ZERO))
    }
    /// The same, but all of it fades in quickly while it is still small.
    pub fn grow_in(&self, time: Duration) -> Result<()> {
        self.show()?;
        if time.is_zero() {
            return Ok(());
        }
        fade(&self.root, Some(0.0), 1.0, time / 2, Duration::ZERO)?;
        [&self.content, &self.above].iter().try_for_each(|v| fade(*v, Some(0.0), 1.0, time * 2, Duration::ZERO))
    }
    /// While the glass is scaled around `at`, what is on it keeps its size, or its text would be blurred until the end.
    fn steady(&self, at: Vector3) -> Result<()> {
        self.steady.set(true);
        for v in [&self.content, &self.above] {
            v.SetCenterPoint(at)?;
            for (n, how) in SIDES.iter().zip([h!("1 / g.Scale.X"), h!("1 / g.Scale.Y")]) {
                let x = self.gfx.compositor.CreateExpressionAnimationWithExpression(how)?;
                x.SetReferenceParameter(h!("g"), &self.root)?;
                v.StartAnimation(n, &x)?;
            }
        }
        Ok(())
    }
    /// What is on the glass gets larger and smaller with it again.
    fn loose(&self) -> Result<()> {
        if !self.steady.replace(false) {
            return Ok(());
        }
        [&self.content, &self.above].iter().try_for_each(|v| SIDES.iter().try_for_each(|n| put(*v, n, 1.0)))
    }
    pub fn hide(&self) -> Result<()> {
        self.visible.set(false);
        self.fade_until.set(None);
        self.root.SetIsVisible(false)
    }
    /// Give way a little under the finger.
    pub fn press(&self, down: bool, on: Option<Spring>) -> Result<()> {
        if self.pressed.replace(down) == down {
            return Ok(());
        }
        self.loose()?;
        let r = self.target().rect;
        self.middle.set(Vector3 { X: r.cx(), Y: r.cy(), Z: 0.0 });
        self.root.SetCenterPoint(self.middle.get())?;
        scale(&self.root, None, if down { 0.955 } else { 1.0 }, on, Duration::ZERO)
    }
    /// Rise towards the pointer by `dy` pixels; 0 to lie down again.
    pub fn lift(&self, dy: f32, on: Option<Spring>) -> Result<()> {
        if self.lifted.replace(dy) == dy {
            return Ok(());
        }
        go(&self.root, h!("Offset.Y"), None, dy, on, Duration::ZERO)
    }
    /// The point that stays while the glass grows, for expressions about it.
    pub(crate) fn rest(&self, v: &Visual) -> Result<()> {
        let x = self.gfx.compositor.CreateExpressionAnimationWithExpression(h!("Vector3(g.px, g.py, 0)"))?;
        x.SetReferenceParameter(h!("g"), &self.props)?;
        v.StartAnimation(h!("CenterPoint"), &x)
    }
    pub fn anchor(&self) -> (f32, f32) {
        self.anchor.get()
    }
    /// Fade and scale in from the point nearest its owner.
    pub fn pop_in(&self, from: (f32, f32), time: Duration) -> Result<()> {
        self.show()?;
        if time.is_zero() {
            return Ok(());
        }
        let at = Vector3 { X: from.0, Y: from.1, Z: 0.0 };
        self.root.SetCenterPoint(at)?;
        self.steady(at)?;
        self.middle.set(at);
        fade(&self.root, Some(0.0), 1.0, time, Duration::ZERO)?;
        zoom(&self.root, Some(0.93), 1.0, time)
    }
    pub fn pop_out(&self, time: Duration) -> Result<()> {
        if time.is_zero() || !self.visible() {
            return self.hide();
        }
        self.fade_out(time, Duration::ZERO)?;
        self.steady(self.middle.get())?;
        zoom(&self.root, None, 0.96, time)
    }
    /// Only that it fades, after `wait`: for one that goes back into what it came out of, which is to be seen.
    pub fn fade_out(&self, time: Duration, wait: Duration) -> Result<()> {
        if time.is_zero() || !self.visible() {
            return self.hide();
        }
        self.visible.set(false);
        self.fade_until.set(Some(Instant::now() + wait + time));
        fade(&self.root, None, 0.0, time, wait)
    }
    /// On its way out, but still to be seen.
    pub fn leaving(&self) -> bool {
        self.fade_until.get().is_some()
    }
    /// Finish a `pop_out`. Returns when to call again.
    pub fn tick(&self, now: Instant) -> Result<Option<Instant>> {
        match self.fade_until.get() {
            Some(t) if now >= t => self.hide().map(|_| None),
            other => Ok(other),
        }
    }
}

/// Run one number on a spring in the compositor, starting from where it is and how fast it moves.
pub fn drive(c: &Compositor, props: &CompositionPropertySet, name: &HSTRING, a: &mut Animated, target: f32, spring: Option<Spring>, now: Instant) -> Result<()> {
    let from = a.value(now);
    let v = a.go(now, target, spring);
    match spring {
        Some(s) if !a.settled(now) => {
            let x = c.CreateSpringScalarAnimation()?;
            x.SetDampingRatio(s.zeta)?;
            x.SetPeriod(span(s.period()))?;
            x.SetInitialValue(from)?;
            x.SetInitialVelocity(v)?;
            x.SetFinalValue(target)?;
            props.StartAnimation(name, &x)
        }
        _ => {
            props.InsertScalar(name, target)?;
            put(props, name, target)
        }
    }
}

/// Take a stop of a gradient to another colour, from the one it has or from `from`.
fn dye(stop: &CompositionColorGradientStop, from: Option<Color>, to: Color, time: Duration) -> Result<()> {
    if time.is_zero() {
        return stop.SetColor(ui_color(to));
    }
    let parts = |c: Color| {
        let c = ui_color(c);
        [c.R, c.G, c.B, c.A].map(f32::from)
    };
    for (i, n) in [h!("Color.R"), h!("Color.G"), h!("Color.B"), h!("Color.A")].into_iter().enumerate() {
        let a = stop.Compositor()?.CreateScalarKeyFrameAnimation()?;
        if let Some(f) = from {
            a.InsertKeyFrame(0.0, parts(f)[i])?;
        }
        a.InsertKeyFrame(1.0, parts(to)[i])?;
        a.SetDuration(span(time))?;
        stop.StartAnimation(n, &a)?;
    }
    Ok(())
}

pub fn fade(v: &impl Interface, from: Option<f32>, to: f32, time: Duration, delay: Duration) -> Result<()> {
    let v: Visual = v.cast()?;
    if time.is_zero() {
        v.SetOpacity(to)?;
        return put(&v, h!("Opacity"), to);
    }
    let c = v.Compositor()?;
    let a = c.CreateScalarKeyFrameAnimation()?;
    if let Some(f) = from {
        a.InsertKeyFrame(0.0, f)?;
    }
    a.InsertKeyFrameWithEasingFunction(1.0, to, &ease(&c)?)?;
    a.SetDuration(span(time))?;
    if !delay.is_zero() {
        a.SetDelayTime(span(delay))?;
        a.SetDelayBehavior(AnimationDelayBehavior::SetInitialValueBeforeDelay)?;
    }
    v.StartAnimation(h!("Opacity"), &a)
}

/// Both sides of a visual's size, each animated on its own: other movements touch only one of them.
const SIDES: [&HSTRING; 2] = [h!("Scale.X"), h!("Scale.Y")];

pub fn zoom(v: &impl Interface, from: Option<f32>, to: f32, time: Duration) -> Result<()> {
    let v: Visual = v.cast()?;
    let c = v.Compositor()?;
    let a = c.CreateScalarKeyFrameAnimation()?;
    if let Some(f) = from {
        a.InsertKeyFrame(0.0, f)?;
    }
    a.InsertKeyFrameWithEasingFunction(1.0, to, &ease(&c)?)?;
    a.SetDuration(span(time.max(Duration::from_millis(1))))?;
    SIDES.iter().try_for_each(|n| v.StartAnimation(n, &a))
}

/// Set one number of something that may be moving, at once. An animation surely takes the place of
/// the one before. A value set after stopping that one can get lost, because the compositor skips
/// what it believes to be there already and does not know where the animation has got to.
pub fn put(o: &impl Interface, name: &HSTRING, v: f32) -> Result<()> {
    let o: CompositionObject = o.cast()?;
    let a = o.Compositor()?.CreateScalarKeyFrameAnimation()?;
    a.InsertKeyFrame(0.0, v)?;
    a.InsertKeyFrame(1.0, v)?;
    a.SetDuration(span(Duration::from_millis(1)))?;
    o.StartAnimation(name, &a)
}

/// Send one number of something to a value: on a spring that starts from where it is, as fast as it
/// moves, or from `from`; without a spring at once. It sets out `after` a while.
pub fn go(o: &impl Interface, name: &HSTRING, from: Option<f32>, to: f32, on: Option<Spring>, after: Duration) -> Result<()> {
    let o: CompositionObject = o.cast()?;
    let c = o.Compositor()?;
    // A spring without a way to go would not even start, and leave everything as it is.
    let Some(s) = on.filter(|_| from != Some(to)) else {
        return put(&o, name, to);
    };
    let a = c.CreateSpringScalarAnimation()?;
    a.SetDampingRatio(s.zeta)?;
    a.SetPeriod(span(s.period()))?;
    a.SetFinalValue(to)?;
    if let Some(f) = from {
        a.SetInitialValue(f)?;
    }
    if !after.is_zero() {
        a.SetDelayTime(span(after))?;
        a.SetDelayBehavior(AnimationDelayBehavior::SetInitialValueBeforeDelay)?;
    }
    o.StartAnimation(name, &a)
}
pub fn scale(v: &impl Interface, from: Option<f32>, to: f32, on: Option<Spring>, after: Duration) -> Result<()> {
    SIDES.iter().try_for_each(|n| go(v, n, from, to, on, after))
}

/// Quick start, long soft landing.
pub fn ease(c: &Compositor) -> Result<CubicBezierEasingFunction> {
    c.CreateCubicBezierEasingFunction(Vector2 { X: 0.16, Y: 1.0 }, Vector2 { X: 0.3, Y: 1.0 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::comp::listen;
    use serde_json::json;
    use smooth_shapes::color::rgb;

    fn glass() -> (Rc<Gfx>, Glass) {
        let gfx = Gfx::new().unwrap();
        let g = Glass::new(&gfx, (800.0, 600.0)).unwrap();
        let style = GlassStyle::new(&gfx, Backdrop::Live, 1.5, 1.0, Under::default()).unwrap();
        g.style(&style, &Palette::new(true, rgb(0x8b7cf6), 0.62), Duration::ZERO).unwrap();
        (gfx, g)
    }

    #[test]
    fn leaves_nothing_behind() {
        listen::start();
        let (gfx, g) = glass();
        g.over().unwrap();
        g.move_to(Shape { rect: smooth_shapes::rect(10.0, 10.0, 100.0, 40.0), radius: 20.0 }, None).unwrap();
        g.show().unwrap();
        drop(g);
        drop(gfx);
        let ops = listen::ops();
        let about = |what: &str| {
            let mut ids: Vec<u64> = ops.iter().filter(|o| o[0] == what).map(|o| o[1].as_u64().unwrap()).collect();
            ids.sort();
            ids
        };
        assert!(about("new").len() > 20);
        assert_eq!(about("free"), about("new"));
    }

    #[test]
    fn a_spring_says_where_from_and_how_fast() {
        listen::start();
        let gfx = Gfx::new().unwrap();
        let props = gfx.compositor.CreatePropertySet().unwrap();
        let mut a = Animated::new(1.0);
        let id = listen::ops().last().unwrap()[1].clone();
        let spring = Spring { omega: 20.0, zeta: 0.8 };
        drive(&gfx.compositor, &props, h!("w"), &mut a, 5.0, Some(spring), Instant::now()).unwrap();
        let ops = listen::ops();
        let start = ops.iter().find(|o| o[0] == "start").unwrap();
        assert_eq!((&start[1], &start[2]), (&id, &json!("w")));
        assert_eq!((&start[3]["t"], &start[3]["from"], &start[3]["to"], &start[3]["v"]), (&json!("spring"), &json!(1.0), &json!(5.0), &json!(0.0)));
        assert!((start[3]["p"].as_f64().unwrap() - 0.05).abs() < 1e-6, "one over omega");
    }

    #[test]
    fn a_spring_with_no_way_to_go_sets_the_value() {
        listen::start();
        let v = Gfx::new().unwrap().compositor.CreateSpriteVisual().unwrap();
        let id = listen::ops().last().unwrap()[1].clone();
        let spring = Some(Spring { omega: 20.0, zeta: 0.8 });
        go(&v, h!("Offset.Y"), Some(3.0), 3.0, spring, Duration::ZERO).unwrap();
        go(&v, h!("Offset.Y"), None, 3.0, spring, Duration::from_millis(50)).unwrap();
        let ops = listen::ops();
        assert_eq!(ops[0], json!(["start", id, "Offset.Y", { "t": "keys", "k": [[0.0, 3.0], [1.0, 3.0]], "d": 0.001 }]));
        assert_eq!((&ops[1][3]["t"], &ops[1][3]["early"]), (&json!("spring"), &json!(true)));
        assert!(ops[1][3].get("from").is_none(), "it starts from where it is");
    }

    #[test]
    fn a_shadow_is_empty_under_the_glass_and_ends_in_nothing() {
        for (strength, drop) in [(1.0, 1.0), (2.0, 3.0)] {
            let (reach, corner) = (26.0, 27.0);
            let n = (reach + corner) as u32 * 2 + 2;
            let px = shadow_pixels(n, reach, corner, 1.0, 2.0, Under { strength, size: 1.0, drop });
            let at = |x: u32, y: u32| px[((y * n + x) * 4 + 3) as usize];
            assert_eq!((at(n / 2, n / 2), at(0, 0), at(n / 2, 0)), (0, 0, 0));
            let out: Vec<u8> = (0..reach as u32).map(|y| at(n / 2, y)).collect();
            assert!(out.windows(2).all(|w| w[0] <= w[1]) && *out.last().unwrap() > 60, "{out:?}");
        }
    }

    #[test]
    fn new_colours_fade_and_the_same_ones_say_nothing() {
        let (_gfx, g) = glass();
        listen::start();
        let (dark, light) = (Palette::new(true, rgb(0x8b7cf6), 0.62), Palette::new(false, rgb(0x8b7cf6), 0.62));
        assert!(!g.recolours(&dark) && g.recolours(&light));
        g.retint(&dark, Duration::from_millis(70)).unwrap();
        assert!(listen::ops().is_empty());
        g.retint(&light, Duration::from_millis(70)).unwrap();
        let ops = listen::ops();
        assert_eq!(ops.len(), 16, "four stops of four parts");
        assert!(ops.iter().all(|o| o[0] == "start" && o[3]["d"] == json!(0.07)));
        assert!(!g.recolours(&light));
    }

    #[test]
    fn what_is_on_the_glass_keeps_its_size_while_that_comes() {
        let (_gfx, g) = glass();
        listen::start();
        g.pop_in((10.0, 20.0), Duration::from_millis(100)).unwrap();
        let against = |ops: &[serde_json::Value]| ops.iter().filter(|o| o[3]["f"].as_str().is_some_and(|f| f.starts_with("1 / g.Scale"))).count();
        assert_eq!(against(&listen::ops()), 4);
        g.press(true, None).unwrap();
        let ops = listen::ops();
        assert!(against(&ops) == 0 && ops.iter().filter(|o| o[2] == "Scale.X").count() == 3, "content, above, and then all of it");
    }
}
