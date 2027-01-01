//! Visuals, brushes and animations, with the names Windows.UI.Composition has for them.
//!
//! The things themselves live in the GNOME extension (`extension/scene.js`), which shows them and moves them
//! at the rate of the screen. Here is what the program holds on to: a number for each of them and who belongs
//! to whom. Everything that is said about them is written down and goes over in one piece with [`flush`],
//! so what belongs together appears together. When the last handle of something goes, it is gone there too.
//!
//! All of this belongs to the main thread. Without a line to the extension nothing is written down.
#![allow(non_snake_case)]
use serde_json::{json, Value};
use smooth_bridge as bridge;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::marker::PhantomData;
use std::ops::Deref;
use std::rc::{Rc, Weak};

pub use crate::h;
pub use smooth_bridge::{Error, Result};

/// Text as the compositor wants it: names of properties, formulas.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct HSTRING(std::borrow::Cow<'static, str>);
impl HSTRING {
    pub const fn fixed(s: &'static str) -> HSTRING {
        HSTRING(std::borrow::Cow::Borrowed(s))
    }
}
impl Deref for HSTRING {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}
impl From<&str> for HSTRING {
    fn from(s: &str) -> HSTRING {
        HSTRING(s.to_string().into())
    }
}
impl From<String> for HSTRING {
    fn from(s: String) -> HSTRING {
        HSTRING(s.into())
    }
}
impl std::fmt::Display for HSTRING {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
/// A fixed `&'static HSTRING`.
#[macro_export]
macro_rules! h {
    ($s:literal) => {{
        static S: $crate::comp::HSTRING = $crate::comp::HSTRING::fixed($s);
        &S
    }};
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vector2 {
    pub X: f32,
    pub Y: f32,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vector3 {
    pub X: f32,
    pub Y: f32,
    pub Z: f32,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Matrix3x2 {
    pub M11: f32,
    pub M12: f32,
    pub M21: f32,
    pub M22: f32,
    pub M31: f32,
    pub M32: f32,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Color {
    pub A: u8,
    pub R: u8,
    pub G: u8,
    pub B: u8,
}
/// In steps of 100 nanoseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TimeSpan {
    pub Duration: i64,
}
impl TimeSpan {
    fn seconds(self) -> f64 {
        self.Duration as f64 / 1e7
    }
}

// What gathers until the next `flush`.

#[derive(Default)]
struct Book {
    last: u32,
    ops: Vec<Value>,
    pixels: Vec<(u32, u32, u32, Vec<u8>)>,
    /// Tests read what was written without anybody at the other end.
    #[cfg(test)]
    kept: bool,
}
impl Book {
    fn open(&self) -> bool {
        #[cfg(test)]
        if self.kept {
            return true;
        }
        bridge::connected()
    }
}
thread_local! {
    static BOOK: RefCell<Book> = RefCell::default();
}

fn note(op: impl FnOnce() -> Value) {
    // At the end of the thread the book may be gone before the last handle is.
    let _ = BOOK.try_with(|b| {
        let mut b = b.borrow_mut();
        if b.open() {
            b.ops.push(op());
        }
    });
}

/// Hand over everything that was said since the last time. Call it once per turn of the main loop.
pub fn flush() {
    let (pixels, ops) = BOOK.with(|b| {
        let mut b = b.borrow_mut();
        (std::mem::take(&mut b.pixels), std::mem::take(&mut b.ops))
    });
    if pixels.is_empty() && ops.is_empty() {
        return;
    }
    // The extension keeps them until the operations are there, and shows both at once.
    for (id, w, h, px) in &pixels {
        bridge::pixels(*id, *w, *h, px);
    }
    bridge::tell("scene.batch", Value::Array(ops));
}

/// Live pictures of windows, in the order of everything else. `how`: how new ones come and old ones go.
pub(crate) fn pictures(win: isize, radius: f32, list: Vec<Value>, how: Value) {
    note(|| json!(["pictures", win, radius, list, how]));
}

// The objects.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Props,
    Container,
    Sprite,
    Shapes,
    Round,
    Figure,
    Clip,
    Inset,
    Color,
    Linear,
    Radial,
    Stop,
    Surface,
    Pixels,
    Nine,
    Mask,
    Effect,
    Host,
    Below,
    Shadow,
    Target,
}
impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Props => "props",
            Kind::Container => "container",
            Kind::Sprite => "sprite",
            Kind::Shapes => "shapes",
            Kind::Round => "round",
            Kind::Figure => "figure",
            Kind::Clip => "clip",
            Kind::Inset => "inset",
            Kind::Color => "color",
            Kind::Linear => "linear",
            Kind::Radial => "radial",
            Kind::Stop => "stop",
            Kind::Surface => "surface",
            Kind::Pixels => "pixels",
            Kind::Nine => "nine",
            Kind::Mask => "mask",
            Kind::Effect => "effect",
            Kind::Host => "host",
            Kind::Below => "below",
            Kind::Shadow => "shadow",
            Kind::Target => "target",
        }
    }
}

struct Obj {
    id: u32,
    kind: Kind,
    parent: RefCell<Weak<Obj>>,
    /// Children of a visual, shapes, colour stops. It keeps them alive, as Windows does.
    kids: RefCell<Vec<CompositionObject>>,
    /// The brush, the clip, the numbers a formula is about: by the name of where they are used.
    holds: RefCell<HashMap<String, Vec<CompositionObject>>>,
    size: Cell<Vector2>,
}
impl Drop for Obj {
    fn drop(&mut self) {
        let id = self.id;
        if self.kind == Kind::Pixels {
            // Nobody will see them any more.
            let _ = BOOK.try_with(|b| b.borrow_mut().pixels.retain(|p| p.0 != id));
        }
        note(|| json!(["free", id]));
    }
}

/// Anything the compositor knows.
#[derive(Clone)]
pub struct CompositionObject(Rc<Obj>);

impl PartialEq for CompositionObject {
    fn eq(&self, o: &CompositionObject) -> bool {
        Rc::ptr_eq(&self.0, &o.0)
    }
}

impl CompositionObject {
    fn new(kind: Kind) -> CompositionObject {
        let id = BOOK.with(|b| {
            let mut b = b.borrow_mut();
            b.last += 1;
            b.last
        });
        note(|| json!(["new", id, kind.name()]));
        CompositionObject(Rc::new(Obj { id, kind, parent: Default::default(), kids: Default::default(), holds: Default::default(), size: Default::default() }))
    }
    fn id(&self) -> u32 {
        self.0.id
    }
    fn set(&self, name: &str, v: impl Into<Value>) -> Result<()> {
        note(|| json!(["set", self.id(), name, v.into()]));
        Ok(())
    }
    /// Give it something else to use.
    fn give(&self, name: &str, o: &impl Interface) -> Result<()> {
        let o = o.object();
        note(|| json!(["give", self.id(), name, o.id()]));
        let was = self.0.holds.borrow_mut().insert(name.to_string(), vec![o.clone()]);
        drop(was);
        Ok(())
    }
    pub fn Compositor(&self) -> Result<Compositor> {
        Compositor::new()
    }
    /// From now on the property goes the way of the animation, starting from where it is.
    pub fn StartAnimation(&self, name: &HSTRING, a: &impl Animation) -> Result<()> {
        note(|| json!(["start", self.id(), &**name, a.recipe()]));
        let was = self.0.holds.borrow_mut().insert(format!("~{name}"), a.numbers());
        drop(was);
        Ok(())
    }
    pub fn StopAnimation(&self, name: &HSTRING) -> Result<()> {
        note(|| json!(["stop", self.id(), &**name]));
        let was = self.0.holds.borrow_mut().remove(&format!("~{name}"));
        drop(was);
        Ok(())
    }

    fn parent(&self) -> Option<CompositionObject> {
        self.0.parent.borrow().upgrade().map(CompositionObject)
    }
    fn take(&self, kid: &CompositionObject) -> Option<CompositionObject> {
        let mut kids = self.0.kids.borrow_mut();
        let i = kids.iter().position(|k| k == kid)?;
        *kid.0.parent.borrow_mut() = Weak::new();
        Some(kids.remove(i))
    }
    /// Put `kid` before the one at `i`; the first one lies at the bottom.
    fn insert(&self, i: usize, kid: &impl Interface) -> Result<()> {
        let kid = kid.object();
        if kid.parent().is_some() {
            return Err(Error::new("it has a place already"));
        }
        let mut kids = self.0.kids.borrow_mut();
        let next = kids.get(i).map(|k| k.id());
        note(|| json!(["put", self.id(), kid.id(), next]));
        *kid.0.parent.borrow_mut() = Rc::downgrade(&self.0);
        kids.insert(i, kid.clone());
        Ok(())
    }
}

/// What all handles have in common: they are the same object seen as this or that.
pub trait Interface: Clone {
    fn object(&self) -> &CompositionObject;
    fn of(o: &CompositionObject) -> Option<Self>;
    fn cast<T: Interface>(&self) -> Result<T> {
        T::of(self.object()).ok_or_else(|| Error(format!("a {} is something else", self.object().0.kind.name())))
    }
}
impl Interface for CompositionObject {
    fn object(&self) -> &CompositionObject {
        self
    }
    fn of(o: &CompositionObject) -> Option<Self> {
        Some(o.clone())
    }
}

/// `name: base`, and which kinds of objects it can be.
macro_rules! class {
    ($($(#[$doc:meta])* $name:ident: $base:ident = $($kind:ident)|+;)+) => {$(
        $(#[$doc])*
        #[derive(Clone)]
        pub struct $name($base);
        impl Deref for $name {
            type Target = $base;
            fn deref(&self) -> &$base {
                &self.0
            }
        }
        impl Interface for $name {
            fn object(&self) -> &CompositionObject {
                self.0.object()
            }
            fn of(o: &CompositionObject) -> Option<Self> {
                if matches!(o.0.kind, $(Kind::$kind)|+) {
                    Some($name($base::of(o)?))
                } else {
                    None
                }
            }
        }
    )+};
}
class! {
    /// Numbers with names, for formulas.
    CompositionPropertySet: CompositionObject = Props;
    Visual: CompositionObject = Container | Sprite | Shapes;
    ContainerVisual: Visual = Container | Sprite | Shapes;
    SpriteVisual: ContainerVisual = Sprite;
    ShapeVisual: ContainerVisual = Shapes;
    CompositionRoundedRectangleGeometry: CompositionObject = Round;
    CompositionShape: CompositionObject = Figure;
    CompositionSpriteShape: CompositionShape = Figure;
    CompositionClip: CompositionObject = Clip | Inset;
    CompositionGeometricClip: CompositionClip = Clip;
    InsetClip: CompositionClip = Inset;
    CompositionBrush: CompositionObject = Color | Linear | Radial | Surface | Nine | Mask | Effect | Host | Below;
    CompositionColorBrush: CompositionBrush = Color;
    CompositionGradientBrush: CompositionBrush = Linear | Radial;
    CompositionLinearGradientBrush: CompositionGradientBrush = Linear;
    CompositionRadialGradientBrush: CompositionGradientBrush = Radial;
    CompositionColorGradientStop: CompositionObject = Stop;
    CompositionSurfaceBrush: CompositionBrush = Surface;
    /// What a surface brush shows: pixels that were painted here.
    CompositionDrawingSurface: CompositionObject = Pixels;
    CompositionNineGridBrush: CompositionBrush = Nine;
    CompositionMaskBrush: CompositionBrush = Mask;
    CompositionEffectBrush: CompositionBrush = Effect;
    CompositionBackdropBrush: CompositionBrush = Host | Below;
    DropShadow: CompositionObject = Shadow;
    /// Ties a tree to a window of ours.
    DesktopWindowTarget: CompositionObject = Target;
}

/// Makes everything.
#[derive(Clone)]
pub struct Compositor(PhantomData<Rc<()>>);

impl Compositor {
    pub fn new() -> Result<Compositor> {
        Ok(Compositor(PhantomData))
    }
    fn make<T: Interface>(&self, kind: Kind) -> Result<T> {
        CompositionObject::new(kind).cast()
    }
    /// `win` is a number from `win.open`. The tree hangs in its page.
    pub fn CreateDesktopWindowTarget(&self, win: isize) -> Result<DesktopWindowTarget> {
        let t: DesktopWindowTarget = self.make(Kind::Target)?;
        t.set("Window", win)?;
        Ok(t)
    }
    pub fn CreatePropertySet(&self) -> Result<CompositionPropertySet> {
        self.make(Kind::Props)
    }
    pub fn CreateContainerVisual(&self) -> Result<ContainerVisual> {
        self.make(Kind::Container)
    }
    pub fn CreateSpriteVisual(&self) -> Result<SpriteVisual> {
        self.make(Kind::Sprite)
    }
    pub fn CreateShapeVisual(&self) -> Result<ShapeVisual> {
        self.make(Kind::Shapes)
    }
    pub fn CreateRoundedRectangleGeometry(&self) -> Result<CompositionRoundedRectangleGeometry> {
        self.make(Kind::Round)
    }
    pub fn CreateSpriteShapeWithGeometry(&self, g: &CompositionRoundedRectangleGeometry) -> Result<CompositionSpriteShape> {
        let s: CompositionSpriteShape = self.make(Kind::Figure)?;
        s.give("Geometry", g)?;
        Ok(s)
    }
    pub fn CreateGeometricClipWithGeometry(&self, g: &CompositionRoundedRectangleGeometry) -> Result<CompositionGeometricClip> {
        let c: CompositionGeometricClip = self.make(Kind::Clip)?;
        c.give("Geometry", g)?;
        Ok(c)
    }
    /// Cuts off what is outside the visual.
    pub fn CreateInsetClip(&self) -> Result<InsetClip> {
        self.make(Kind::Inset)
    }
    pub fn CreateColorBrushWithColor(&self, c: Color) -> Result<CompositionColorBrush> {
        let b: CompositionColorBrush = self.make(Kind::Color)?;
        b.set("Color", color(c))?;
        Ok(b)
    }
    pub fn CreateLinearGradientBrush(&self) -> Result<CompositionLinearGradientBrush> {
        self.make(Kind::Linear)
    }
    pub fn CreateRadialGradientBrush(&self) -> Result<CompositionRadialGradientBrush> {
        self.make(Kind::Radial)
    }
    pub fn CreateColorGradientStopWithOffsetAndColor(&self, at: f32, c: Color) -> Result<CompositionColorGradientStop> {
        let s: CompositionColorGradientStop = self.make(Kind::Stop)?;
        s.set("Offset", at)?;
        s.set("Color", color(c))?;
        Ok(s)
    }
    pub fn CreateSurfaceBrush(&self) -> Result<CompositionSurfaceBrush> {
        self.make(Kind::Surface)
    }
    pub fn CreateDrawingSurface(&self) -> Result<CompositionDrawingSurface> {
        self.make(Kind::Pixels)
    }
    pub fn CreateNineGridBrush(&self) -> Result<CompositionNineGridBrush> {
        self.make(Kind::Nine)
    }
    pub fn CreateMaskBrush(&self) -> Result<CompositionMaskBrush> {
        self.make(Kind::Mask)
    }
    /// What is behind the window, without anything of ours.
    pub fn CreateHostBackdropBrush(&self) -> Result<CompositionBackdropBrush> {
        self.make(Kind::Host)
    }
    /// What is below `v`, with whatever of ours is there.
    pub fn CreateBackdropBrushBelow(&self, v: &Visual) -> Result<CompositionBackdropBrush> {
        let b: CompositionBackdropBrush = self.make(Kind::Below)?;
        // The brush is part of `v`, so it must not keep it alive.
        b.set("Visual", v.id())?;
        Ok(b)
    }
    pub fn CreateEffectFactory(&self, fx: &crate::effect::Effect) -> Result<CompositionEffectFactory> {
        Ok(CompositionEffectFactory(*fx))
    }
    pub fn CreateDropShadow(&self) -> Result<DropShadow> {
        self.make(Kind::Shadow)
    }
    pub fn CreateExpressionAnimationWithExpression(&self, e: &HSTRING) -> Result<ExpressionAnimation> {
        Ok(ExpressionAnimation { text: e.clone(), about: Default::default() })
    }
    pub fn CreateScalarKeyFrameAnimation(&self) -> Result<ScalarKeyFrameAnimation> {
        Ok(ScalarKeyFrameAnimation::default())
    }
    pub fn CreateSpringScalarAnimation(&self) -> Result<SpringScalarAnimation> {
        Ok(SpringScalarAnimation::default())
    }
    pub fn CreateCubicBezierEasingFunction(&self, a: Vector2, b: Vector2) -> Result<CubicBezierEasingFunction> {
        Ok(CubicBezierEasingFunction(a, b))
    }
    pub fn CreateLinearEasingFunction(&self) -> Result<LinearEasingFunction> {
        Ok(LinearEasingFunction)
    }
    pub fn CreateStepEasingFunctionWithStepCount(&self, n: i32) -> Result<StepEasingFunction> {
        Ok(StepEasingFunction(n))
    }
}

fn color(c: Color) -> Value {
    json!([c.R, c.G, c.B, c.A])
}
fn two(v: Vector2) -> Value {
    json!([v.X, v.Y])
}
fn three(v: Vector3) -> Value {
    json!([v.X, v.Y, v.Z])
}

impl DesktopWindowTarget {
    pub fn SetRoot(&self, v: &impl Interface) -> Result<()> {
        self.give("Root", &v.cast::<Visual>()?)
    }
}

impl CompositionPropertySet {
    pub fn InsertScalar(&self, name: &HSTRING, v: f32) -> Result<()> {
        self.set(name, v)
    }
}

impl Visual {
    pub fn SetOffset(&self, v: Vector3) -> Result<()> {
        self.set("Offset", three(v))
    }
    pub fn SetSize(&self, v: Vector2) -> Result<()> {
        self.0 .0.size.set(v);
        self.set("Size", two(v))
    }
    pub fn Size(&self) -> Result<Vector2> {
        Ok(self.0 .0.size.get())
    }
    pub fn SetOpacity(&self, v: f32) -> Result<()> {
        self.set("Opacity", v)
    }
    pub fn SetCenterPoint(&self, v: Vector3) -> Result<()> {
        self.set("CenterPoint", three(v))
    }
    pub fn SetIsVisible(&self, on: bool) -> Result<()> {
        self.set("IsVisible", on)
    }
    pub fn SetClip(&self, c: &impl Interface) -> Result<()> {
        self.give("Clip", &c.cast::<CompositionClip>()?)
    }
    pub fn Parent(&self) -> Result<ContainerVisual> {
        self.parent().ok_or_else(|| Error::new("it has no place"))?.cast()
    }
}
impl ContainerVisual {
    pub fn Children(&self) -> Result<VisualCollection> {
        Ok(VisualCollection(self.object().clone()))
    }
}
impl SpriteVisual {
    pub fn SetBrush(&self, b: &impl Interface) -> Result<()> {
        self.give("Brush", &b.cast::<CompositionBrush>()?)
    }
    pub fn SetShadow(&self, s: &DropShadow) -> Result<()> {
        self.give("Shadow", s)
    }
}
impl ShapeVisual {
    pub fn Shapes(&self) -> Result<Items<CompositionShape>> {
        Ok(Items(self.object().clone(), PhantomData))
    }
}

/// The children of a visual. The last one lies on top.
pub struct VisualCollection(CompositionObject);
impl VisualCollection {
    fn at(&self, v: &CompositionObject) -> Result<usize> {
        self.0 .0.kids.borrow().iter().position(|k| k == v).ok_or_else(|| Error::new("it is not in there"))
    }
    pub fn InsertAtTop(&self, v: &impl Interface) -> Result<()> {
        let n = self.0 .0.kids.borrow().len();
        self.0.insert(n, &v.cast::<Visual>()?)
    }
    pub fn InsertAtBottom(&self, v: &impl Interface) -> Result<()> {
        self.0.insert(0, &v.cast::<Visual>()?)
    }
    pub fn InsertAbove(&self, v: &impl Interface, sibling: &impl Interface) -> Result<()> {
        self.0.insert(self.at(sibling.object())? + 1, &v.cast::<Visual>()?)
    }
    pub fn Remove(&self, v: &impl Interface) -> Result<()> {
        let kid = self.0.take(v.object()).ok_or_else(|| Error::new("it is not in there"))?;
        note(|| json!(["take", kid.id()]));
        Ok(())
    }
}

/// Shapes, or colour stops.
pub struct Items<T>(CompositionObject, PhantomData<T>);
impl<T: Interface> Items<T> {
    pub fn Append(&self, v: &impl Interface) -> Result<()> {
        let n = self.0 .0.kids.borrow().len();
        self.0.insert(n, &v.cast::<T>()?)
    }
    pub fn GetAt(&self, i: u32) -> Result<T> {
        self.0 .0.kids.borrow().get(i as usize).ok_or_else(|| Error::new("there are not so many"))?.cast()
    }
    pub fn Size(&self) -> Result<u32> {
        Ok(self.0 .0.kids.borrow().len() as u32)
    }
}

impl CompositionRoundedRectangleGeometry {
    pub fn SetOffset(&self, v: Vector2) -> Result<()> {
        self.set("Offset", two(v))
    }
    pub fn SetSize(&self, v: Vector2) -> Result<()> {
        self.set("Size", two(v))
    }
    pub fn SetCornerRadius(&self, v: Vector2) -> Result<()> {
        self.set("CornerRadius", two(v))
    }
}
impl CompositionSpriteShape {
    pub fn SetFillBrush(&self, b: &impl Interface) -> Result<()> {
        self.give("FillBrush", &b.cast::<CompositionBrush>()?)
    }
    pub fn SetStrokeBrush(&self, b: &impl Interface) -> Result<()> {
        self.give("StrokeBrush", &b.cast::<CompositionBrush>()?)
    }
    pub fn SetStrokeThickness(&self, v: f32) -> Result<()> {
        self.set("StrokeThickness", v)
    }
}

/// Whether the points of a gradient are parts of what it fills or pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompositionMappingMode {
    Absolute,
    Relative,
}
impl CompositionGradientBrush {
    pub fn ColorStops(&self) -> Result<Items<CompositionColorGradientStop>> {
        Ok(Items(self.object().clone(), PhantomData))
    }
    pub fn SetMappingMode(&self, m: CompositionMappingMode) -> Result<()> {
        self.set("Absolute", m == CompositionMappingMode::Absolute)
    }
}
impl CompositionLinearGradientBrush {
    pub fn SetStartPoint(&self, v: Vector2) -> Result<()> {
        self.set("StartPoint", two(v))
    }
    pub fn SetEndPoint(&self, v: Vector2) -> Result<()> {
        self.set("EndPoint", two(v))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompositionStretch {
    /// Pixel for pixel, from the corner.
    None,
    Fill,
}
impl CompositionSurfaceBrush {
    pub fn SetSurface(&self, s: &CompositionDrawingSurface) -> Result<()> {
        self.give("Surface", s)
    }
    pub fn SetStretch(&self, s: CompositionStretch) -> Result<()> {
        self.set("Fill", s == CompositionStretch::Fill)
    }
}
impl CompositionDrawingSurface {
    /// Show these pixels from now on: premultiplied BGRA, `w`×`h`, without gaps between the lines.
    /// What was painted twice before the next `flush` goes over once.
    pub fn Draw(&self, w: u32, h: u32, bgra: Vec<u8>) -> Result<()> {
        if bgra.len() != w as usize * h as usize * 4 {
            return Err(Error(format!("{w}×{h} pixels do not fit {} bytes", bgra.len())));
        }
        BOOK.with(|b| {
            let mut b = b.borrow_mut();
            if b.open() {
                let id = self.id();
                b.pixels.retain(|p| p.0 != id);
                b.pixels.push((id, w, h, bgra));
            }
        });
        Ok(())
    }
}
impl CompositionColorGradientStop {
    pub fn SetColor(&self, c: Color) -> Result<()> {
        self.set("Color", color(c))
    }
}
impl CompositionNineGridBrush {
    pub fn SetInsets(&self, v: f32) -> Result<()> {
        self.set("Inset", v)
    }
    /// How many times as large its corners are shown.
    pub fn SetInsetScales(&self, v: f32) -> Result<()> {
        self.set("InsetScale", v)
    }
    pub fn SetSource(&self, b: &impl Interface) -> Result<()> {
        self.give("Source", &b.cast::<CompositionBrush>()?)
    }
}
impl CompositionMaskBrush {
    pub fn SetSource(&self, b: &impl Interface) -> Result<()> {
        self.give("Source", &b.cast::<CompositionBrush>()?)
    }
    pub fn SetMask(&self, b: &impl Interface) -> Result<()> {
        self.give("Mask", &b.cast::<CompositionBrush>()?)
    }
}
impl DropShadow {
    pub fn SetMask(&self, b: &impl Interface) -> Result<()> {
        self.give("Mask", &b.cast::<CompositionBrush>()?)
    }
    pub fn SetBlurRadius(&self, v: f32) -> Result<()> {
        self.set("BlurRadius", v)
    }
    pub fn SetOffset(&self, v: Vector3) -> Result<()> {
        self.set("Offset", three(v))
    }
    pub fn SetOpacity(&self, v: f32) -> Result<()> {
        self.set("Opacity", v)
    }
}

/// Makes brushes that change what another brush shows, see `effect.rs`.
pub struct CompositionEffectFactory(crate::effect::Effect);
impl CompositionEffectFactory {
    pub fn CreateBrush(&self) -> Result<CompositionEffectBrush> {
        let b: CompositionEffectBrush = Compositor::new()?.make(Kind::Effect)?;
        b.set("Saturation", self.0.saturation)?;
        b.set("Sigma", self.0.sigma)?;
        Ok(b)
    }
}
impl CompositionEffectBrush {
    pub fn SetSource(&self, b: &impl Interface) -> Result<()> {
        self.give("Source", &b.cast::<CompositionBrush>()?)
    }
}

// Animations are templates: starting one takes a copy.

pub trait Animation {
    /// What the extension has to know to run it.
    fn recipe(&self) -> Value;
    /// Sets of numbers it goes by. They stay alive for as long as it may run.
    fn numbers(&self) -> Vec<CompositionObject> {
        vec![]
    }
}

pub struct ExpressionAnimation {
    text: HSTRING,
    about: RefCell<Vec<(HSTRING, About)>>,
}
enum About {
    Object(u32, Option<CompositionObject>),
    Number(f32),
}
impl ExpressionAnimation {
    pub fn SetReferenceParameter(&self, name: &HSTRING, o: &impl Interface) -> Result<()> {
        // A visual can have the one it asks about above it; holding on to it would keep both forever.
        let keep = CompositionPropertySet::of(o.object()).map(|p| p.object().clone());
        self.about.borrow_mut().push((name.clone(), About::Object(o.object().id(), keep)));
        Ok(())
    }
    pub fn SetScalarParameter(&self, name: &HSTRING, v: f32) -> Result<()> {
        self.about.borrow_mut().push((name.clone(), About::Number(v)));
        Ok(())
    }
}
impl Animation for ExpressionAnimation {
    fn recipe(&self) -> Value {
        let (mut objects, mut numbers) = (serde_json::Map::new(), serde_json::Map::new());
        for (n, a) in self.about.borrow().iter() {
            match a {
                About::Object(id, _) => objects.insert(n.to_string(), json!(id)),
                About::Number(v) => numbers.insert(n.to_string(), json!(v)),
            };
        }
        json!({ "t": "formula", "f": &*self.text, "o": objects, "n": numbers })
    }
    fn numbers(&self) -> Vec<CompositionObject> {
        self.about.borrow().iter().filter_map(|(_, a)| if let About::Object(_, Some(o)) = a { Some(o.clone()) } else { None }).collect()
    }
}

/// What a property is while an animation still waits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AnimationDelayBehavior {
    #[default]
    SetInitialValueAfterDelay,
    SetInitialValueBeforeDelay,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AnimationIterationBehavior {
    #[default]
    Count,
    Forever,
}

/// How to get from one key frame to the next.
pub trait Easing {
    fn curve(&self) -> Value;
}
pub struct CubicBezierEasingFunction(Vector2, Vector2);
pub struct LinearEasingFunction;
pub struct StepEasingFunction(i32);
impl Easing for CubicBezierEasingFunction {
    fn curve(&self) -> Value {
        json!([self.0.X, self.0.Y, self.1.X, self.1.Y])
    }
}
impl Easing for LinearEasingFunction {
    fn curve(&self) -> Value {
        json!("linear")
    }
}
impl Easing for StepEasingFunction {
    fn curve(&self) -> Value {
        json!(self.0)
    }
}

/// When it starts and whether it already shows its first value until then.
#[derive(Clone, Copy, Default)]
struct Wait {
    time: TimeSpan,
    how: AnimationDelayBehavior,
}
impl Wait {
    fn tell(self, to: &mut Value) {
        if self.time.Duration > 0 {
            to["after"] = json!(self.time.seconds());
            to["early"] = json!(self.how == AnimationDelayBehavior::SetInitialValueBeforeDelay);
        }
    }
}

#[derive(Default)]
pub struct ScalarKeyFrameAnimation {
    keys: RefCell<Vec<Value>>,
    time: Cell<TimeSpan>,
    wait: Cell<Wait>,
    again: Cell<AnimationIterationBehavior>,
}
impl ScalarKeyFrameAnimation {
    pub fn InsertKeyFrame(&self, at: f32, v: f32) -> Result<()> {
        self.keys.borrow_mut().push(json!([at, v]));
        Ok(())
    }
    pub fn InsertKeyFrameWithEasingFunction(&self, at: f32, v: f32, e: &impl Easing) -> Result<()> {
        self.keys.borrow_mut().push(json!([at, v, e.curve()]));
        Ok(())
    }
    pub fn SetDuration(&self, t: TimeSpan) -> Result<()> {
        self.time.set(t);
        Ok(())
    }
    pub fn SetDelayTime(&self, t: TimeSpan) -> Result<()> {
        self.wait.set(Wait { time: t, ..self.wait.get() });
        Ok(())
    }
    pub fn SetDelayBehavior(&self, how: AnimationDelayBehavior) -> Result<()> {
        self.wait.set(Wait { how, ..self.wait.get() });
        Ok(())
    }
    pub fn SetIterationBehavior(&self, how: AnimationIterationBehavior) -> Result<()> {
        self.again.set(how);
        Ok(())
    }
}
impl Animation for ScalarKeyFrameAnimation {
    fn recipe(&self) -> Value {
        let mut v = json!({ "t": "keys", "k": *self.keys.borrow(), "d": self.time.get().seconds() });
        if self.again.get() == AnimationIterationBehavior::Forever {
            v["forever"] = json!(true);
        }
        self.wait.get().tell(&mut v);
        v
    }
}

#[derive(Default)]
pub struct SpringScalarAnimation {
    zeta: Cell<f32>,
    period: Cell<TimeSpan>,
    from: Cell<Option<f32>>,
    speed: Cell<Option<f32>>,
    to: Cell<f32>,
    wait: Cell<Wait>,
}
impl SpringScalarAnimation {
    pub fn SetDampingRatio(&self, z: f32) -> Result<()> {
        self.zeta.set(z);
        Ok(())
    }
    /// The inverse of the angular frequency, see `Spring::period`.
    pub fn SetPeriod(&self, t: TimeSpan) -> Result<()> {
        self.period.set(t);
        Ok(())
    }
    /// Without one it starts from where the property is.
    pub fn SetInitialValue(&self, v: f32) -> Result<()> {
        self.from.set(Some(v));
        Ok(())
    }
    /// Without one it goes on as fast as the property moves.
    pub fn SetInitialVelocity(&self, v: f32) -> Result<()> {
        self.speed.set(Some(v));
        Ok(())
    }
    pub fn SetFinalValue(&self, v: f32) -> Result<()> {
        self.to.set(v);
        Ok(())
    }
    pub fn SetDelayTime(&self, t: TimeSpan) -> Result<()> {
        self.wait.set(Wait { time: t, ..self.wait.get() });
        Ok(())
    }
    pub fn SetDelayBehavior(&self, how: AnimationDelayBehavior) -> Result<()> {
        self.wait.set(Wait { how, ..self.wait.get() });
        Ok(())
    }
}
impl Animation for SpringScalarAnimation {
    fn recipe(&self) -> Value {
        let mut v = json!({ "t": "spring", "z": self.zeta.get(), "p": self.period.get().seconds(), "to": self.to.get() });
        if let Some(x) = self.from.get() {
            v["from"] = json!(x);
        }
        if let Some(x) = self.speed.get() {
            v["v"] = json!(x);
        }
        self.wait.get().tell(&mut v);
        v
    }
}

/// Read what is said, as if somebody listened.
#[cfg(test)]
pub(crate) mod listen {
    use super::*;
    pub fn start() {
        BOOK.with(|b| b.borrow_mut().kept = true);
    }
    pub fn ops() -> Vec<Value> {
        BOOK.with(|b| std::mem::take(&mut b.borrow_mut().ops))
    }
    pub fn pixels() -> Vec<(u32, u32, u32, usize)> {
        BOOK.with(|b| std::mem::take(&mut b.borrow_mut().pixels)).into_iter().map(|p| (p.0, p.1, p.2, p.3.len())).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named<'a>(ops: &'a [Value], what: &str) -> Vec<&'a Value> {
        ops.iter().filter(|o| o[0] == what).collect()
    }

    #[test]
    fn nothing_is_written_without_a_line() {
        let c = Compositor::new().unwrap();
        let v = c.CreateSpriteVisual().unwrap();
        v.SetOpacity(0.5).unwrap();
        c.CreateDrawingSurface().unwrap().Draw(1, 1, vec![0; 4]).unwrap();
        drop(v);
        assert!(BOOK.with(|b| b.borrow().ops.is_empty() && b.borrow().pixels.is_empty()));
        flush();
    }

    #[test]
    fn says_things_in_their_order() {
        listen::start();
        let c = Compositor::new().unwrap();
        let (a, b) = (c.CreateContainerVisual().unwrap(), c.CreateSpriteVisual().unwrap());
        b.SetOffset(Vector3 { X: 1.5, Y: 2.0, Z: 0.0 }).unwrap();
        a.Children().unwrap().InsertAtTop(&b).unwrap();
        let (i, j) = (a.id(), b.id());
        assert_eq!(listen::ops(), [json!(["new", i, "container"]), json!(["new", j, "sprite"]), json!(["set", j, "Offset", [1.5, 2.0, 0.0]]), json!(["put", i, j, null])]);
    }

    #[test]
    fn children_keep_their_places() {
        listen::start();
        let c = Compositor::new().unwrap();
        let root = c.CreateContainerVisual().unwrap();
        let v: Vec<_> = (0..4).map(|_| c.CreateContainerVisual().unwrap()).collect();
        let kids = root.Children().unwrap();
        kids.InsertAtTop(&v[0]).unwrap();
        kids.InsertAtTop(&v[1]).unwrap();
        kids.InsertAtBottom(&v[2]).unwrap();
        kids.InsertAbove(&v[3], &v[0]).unwrap();
        let order: Vec<u32> = root.object().0.kids.borrow().iter().map(|k| k.id()).collect();
        assert_eq!(order, [2, 0, 3, 1].map(|i: usize| v[i].id()));
        assert!(kids.InsertAtTop(&v[0]).is_err(), "one place at a time");
        assert!(v[0].Parent().unwrap().object() == root.object());
        kids.Remove(&v[0]).unwrap();
        assert!(v[0].Parent().is_err() && kids.Remove(&v[0]).is_err());
        assert_eq!(named(&listen::ops(), "take"), [&json!(["take", v[0].id()])]);
    }

    #[test]
    fn the_last_handle_frees_it_and_what_only_it_used() {
        listen::start();
        let c = Compositor::new().unwrap();
        let root = c.CreateContainerVisual().unwrap();
        let ids = {
            let v = c.CreateSpriteVisual().unwrap();
            let b = c.CreateColorBrushWithColor(Color::default()).unwrap();
            v.SetBrush(&b).unwrap();
            root.Children().unwrap().InsertAtTop(&v).unwrap();
            [v.id(), b.id()]
        };
        assert!(named(&listen::ops(), "free").is_empty(), "the tree holds them");
        let kid: Visual = root.object().0.kids.borrow()[0].cast().unwrap();
        root.Children().unwrap().Remove(&kid).unwrap();
        drop(kid);
        let ops = listen::ops();
        assert_eq!(named(&ops, "free"), [&json!(["free", ids[0]]), &json!(["free", ids[1]])]);
        drop(root);
        assert_eq!(named(&listen::ops(), "free").len(), 1);
    }

    #[test]
    fn a_formula_about_what_is_above_does_not_keep_it_alive() {
        listen::start();
        let c = Compositor::new().unwrap();
        let (up, down) = (c.CreateContainerVisual().unwrap(), c.CreateSpriteVisual().unwrap());
        let props = c.CreatePropertySet().unwrap();
        up.Children().unwrap().InsertAtTop(&down).unwrap();
        let x = c.CreateExpressionAnimationWithExpression(h!("Vector3(0, -s.Offset.Y * p.k * n, 0)")).unwrap();
        x.SetReferenceParameter(h!("s"), &up).unwrap();
        x.SetReferenceParameter(h!("p"), &props).unwrap();
        x.SetScalarParameter(h!("n"), 2.0).unwrap();
        down.StartAnimation(h!("Offset"), &x).unwrap();
        let ops = listen::ops();
        let start = named(&ops, "start")[0];
        assert_eq!(start[3], json!({ "t": "formula", "f": "Vector3(0, -s.Offset.Y * p.k * n, 0)", "o": { "s": up.id(), "p": props.id() }, "n": { "n": 2.0 } }));
        drop(x);
        drop(props);
        assert!(named(&listen::ops(), "free").is_empty(), "the numbers are still needed");
        drop(down);
        drop(up);
        assert_eq!(named(&listen::ops(), "free").len(), 3);
    }

    #[test]
    fn pixels_painted_twice_go_over_once() {
        listen::start();
        let c = Compositor::new().unwrap();
        let (s, t) = (c.CreateDrawingSurface().unwrap(), c.CreateDrawingSurface().unwrap());
        s.Draw(1, 1, vec![1; 4]).unwrap();
        t.Draw(2, 2, vec![1; 16]).unwrap();
        s.Draw(2, 1, vec![2; 8]).unwrap();
        assert!(s.Draw(2, 2, vec![0; 8]).is_err());
        assert_eq!(listen::pixels(), [(t.id(), 2, 2, 16), (s.id(), 2, 1, 8)]);
    }

    #[test]
    fn a_thing_is_only_what_it_is() {
        let c = Compositor::new().unwrap();
        let v = c.CreateShapeVisual().unwrap();
        assert!(v.cast::<Visual>().is_ok() && v.cast::<ContainerVisual>().is_ok() && v.cast::<SpriteVisual>().is_err());
        let shape = c.CreateSpriteShapeWithGeometry(&c.CreateRoundedRectangleGeometry().unwrap()).unwrap();
        v.Shapes().unwrap().Append(&shape).unwrap();
        assert!(v.Shapes().unwrap().GetAt(0).unwrap().cast::<CompositionSpriteShape>().is_ok());
        assert!(v.Shapes().unwrap().GetAt(1).is_err());
    }

    #[test]
    fn animations_say_only_what_was_set() {
        let c = Compositor::new().unwrap();
        let s = c.CreateSpringScalarAnimation().unwrap();
        s.SetDampingRatio(0.5).unwrap();
        s.SetPeriod(TimeSpan { Duration: 500_000 }).unwrap();
        s.SetFinalValue(3.0).unwrap();
        assert_eq!(s.recipe(), json!({ "t": "spring", "z": 0.5, "p": 0.05, "to": 3.0 }));
        let k = c.CreateScalarKeyFrameAnimation().unwrap();
        k.InsertKeyFrame(0.0, 1.0).unwrap();
        k.InsertKeyFrameWithEasingFunction(1.0, 2.0, &c.CreateLinearEasingFunction().unwrap()).unwrap();
        k.SetDuration(TimeSpan { Duration: 10_000_000 }).unwrap();
        k.SetDelayTime(TimeSpan { Duration: 5_000_000 }).unwrap();
        k.SetDelayBehavior(AnimationDelayBehavior::SetInitialValueBeforeDelay).unwrap();
        assert_eq!(k.recipe(), json!({ "t": "keys", "k": [[0.0, 1.0], [1.0, 2.0, "linear"]], "d": 1.0, "after": 0.5, "early": true }));
    }
}
