//! One screen: its two windows, the islands and whatever is open above them.
use crate::clips::Flight;
use crate::layout;
use crate::state::*;
use crate::surface::{px, Cx, Place, Surface};
use crate::ui::{Ctx, Drawn, Spot};
use crate::views;
use crate::win;
use smooth_compose::comp::*;
use smooth_compose::parts::{Frame, Lens};
use smooth_compose::play::{Away, Carrier, Held, Touch};
use smooth_compose::{Backdrop, Bitmap, Coming, Gfx, GlassStyle, Layer, Path, Shape, Thumbs};
use smooth_core::config::{Edge, Hide, Island, Stand};
use smooth_core::layout::Seat;
use smooth_core::tasks::Places;
use smooth_core::{rect, Rect};
use smooth_motion::Motion;
use smooth_platform::taskbar::{strip_rect, Strip};
use smooth_platform::util::Monitor;
use smooth_platform::wins::Landing;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Something open on a screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    pub what: What,
    pub monitor: isize,
    /// What it belongs to: an island, a button, the point of a click.
    pub from: Rect,
}

/// A window taken from the bar by its picture, on its way to another place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cargo {
    pub win: isize,
    /// The pointer, on the desktop, and where on the picture it holds it, in units of the interface.
    pub at: (i32, i32),
    pub grip: (f32, f32),
    /// The part of the desktop where letting go puts it back.
    pub home: Rect,
    /// Where it goes when it is let go now, if anywhere.
    pub to: Option<Landing>,
}

/// The same glass, only `part` as wide.
fn narrow(s: Shape, part: f32) -> Shape {
    let w = (s.rect.w * part).max(s.radius * 2.0);
    Shape { rect: rect(s.rect.cx() - w / 2.0, s.rect.y, w, s.rect.h), ..s }
}
/// Move the islands of the group of the apps along the bar until the apps begin at `at` again, as far as there is room.
fn keep_still(places: &mut [(Island, Rect)], edge: Edge, screen: (f32, f32), at: f32, with: impl Fn(Island) -> bool) {
    let ends = |r: Rect| {
        let s = edge.seat(screen, r);
        (s.at, s.end())
    };
    let Some(now) = places.iter().find(|p| p.0 == Island::Apps).map(|p| ends(p.1).0) else { return };
    let (lo, hi) = places.iter().filter(|p| with(p.0)).map(|p| ends(p.1)).fold((f32::MAX, f32::MIN), |a, e| (a.0.min(e.0), a.1.max(e.1)));
    let (mut low, mut high) = (layout::MARGIN, edge.turn(screen).0 - layout::MARGIN);
    for (a, b) in places.iter().filter(|p| !with(p.0)).map(|p| ends(p.1)) {
        if b <= lo {
            low = low.max(b + layout::GAP)
        } else {
            high = high.min(a - layout::GAP)
        }
    }
    let by = (at - now).min((high - hi).max(0.0)).max((low - lo).min(0.0));
    places.iter_mut().filter(|p| with(p.0)).for_each(|p| p.1 = edge.slide(p.1, ends(p.1).0 + by));
}
/// Which island a panel grows out of, if it does.
pub fn grows_from(st: &State, w: &What) -> Option<Island> {
    if apart(st, w) || matches!(w, What::Start) && !st.cfg.bar.show {
        None
    } else {
        panel_owner(w)
    }
}

/// Does this panel open beside the bar, next to its own button, and leave the islands where they are?
pub fn apart(st: &State, w: &What) -> bool {
    st.cfg.bar.floats() || matches!(w, What::Start) && st.cfg.bar.start_at_button
}

/// The island that normally expands, even when the panel is set to float.
pub fn panel_owner(w: &What) -> Option<Island> {
    match w {
        What::Home | What::Start | What::Code | What::Clips | What::Shot => Some(Island::Pill),
        What::Quick(_) => Some(Island::Status),
        _ => None,
    }
}
/// The panel of one thing in the bar, such as the memory or the weather.
pub fn tile(w: &What) -> bool {
    matches!(w, What::Weather | What::Widget(_))
}
/// The panel of one thing in the bar comes out of that, as others do out of their island. Beside an upright bar all of them do.
fn springs(st: &State, w: &What) -> bool {
    tile(w) || st.cfg.bar.edge.upright() && panel_owner(w).is_some()
}
pub fn in_the_middle(w: &What) -> bool {
    matches!(w, What::Settings(_) | What::Welcome(_) | What::Switcher | What::Find)
}

/// How deep a panel is when it begins to come out of what was clicked.
const SPROUT: f32 = 26.0;

/// How much of the bar a screen shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Here,
    /// Only the pill, because it has something to say.
    Pill,
    /// Nothing of it, but there is a panel in the middle of the screen.
    Panel,
    /// Nothing at all, and the window is gone too.
    Gone,
}

/// What decides about that.
#[derive(Clone, Copy, Debug, Default)]
pub struct Scene {
    /// The bar is not wanted right now.
    pub away: bool,
    /// The pointer called it back.
    pub revealed: bool,
    /// Something belonging to the bar is open.
    pub used: bool,
    pub middle: bool,
    pub news: bool,
}
impl Side {
    pub fn of(s: Scene) -> Side {
        match s {
            _ if !s.away || s.revealed || s.used => Side::Here,
            _ if s.news => Side::Pill,
            _ if s.middle => Side::Panel,
            _ => Side::Gone,
        }
    }
    pub fn shows(self, i: Island) -> bool {
        match self {
            Side::Here => true,
            Side::Pill => i == Island::Pill,
            Side::Panel | Side::Gone => false,
        }
    }
}

#[derive(Default, Clone)]
pub struct Shown {
    pub settings_pos: Option<(f32, f32)>,
    pub panel: Option<Panel>,
    pub menu: Option<Panel>,
    pub tip: Option<Panel>,
    /// The colour preview outlives hover and the bar itself.
    pub picker: Option<Panel>,
    /// An island under the pointer while it is being dragged, and the pointer's place.
    pub held: Option<(Island, f32)>,
    /// On this screen the wheel turns an app: it stays under the pointer, however wide the pill gets.
    pub still: Option<isize>,
    pub cargo: Option<Cargo>,
}

/// The layers of a screen, from the top.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Menu,
    Sheet,
    Pop,
    Bar(Island),
}

pub struct Overlay {
    /// Where its bar is. A bar at another edge is a new overlay.
    pub edge: Edge,
    pub m: Monitor,
    pub scale: f32,
    pub ctx: Ctx,
    pub show: isize,
    pub input: isize,
    pub input_bounds: (i32, i32, i32, i32),
    gfx: Rc<Gfx>,
    _target: DesktopWindowTarget,
    /// The islands, and what opens above them.
    bars: ContainerVisual,
    panels: ContainerVisual,
    touch: Touch,
    style: GlassStyle,
    wall: Option<Layer>,
    lens: Lens,
    thumbs: Thumbs,
    strip: Option<Strip>,
    pub bar: Vec<(Island, Surface)>,
    /// What takes each of them over the edge and back.
    carriers: Vec<(Island, Carrier)>,
    pop: Option<Surface>,
    sheet: Option<Surface>,
    /// What the panel beside an upright bar came out of, and goes back into.
    origin: Option<Shape>,
    menu: Option<Surface>,
    tip: Option<Surface>,
    /// The picture under the pointer, and the outline and the shade of the place the window goes to.
    cargo: Option<Surface>,
    target: Option<[Frame; 2]>,
    leaving: Vec<(Surface, Option<Carrier>)>,
    /// Drag previews fading out after a drop, and when to remove them.
    fading_drags: Vec<(ContainerVisual, Instant)>,
    /// Only one screenshot can own the pill. Fading clipboard drags are independent.
    shot_flight: Option<ContainerVisual>,
    /// What is being dragged out of the stash.
    held: Option<Held>,
    region: Vec<(i32, i32, i32, i32, i32)>,
    /// The islands cast a shadow.
    shaded: bool,
    pub side: Side,
    /// The pill is out without the others, so it takes the middle of the screen.
    alone: bool,
    /// What was out of sight goes to its new place unseen.
    unseen: bool,
    /// Something is full screen here, and the edge belongs to it.
    kept_off: bool,
    hide_at: Option<Instant>,
}

impl Overlay {
    pub fn new(gfx: &Rc<Gfx>, st: &State, m: &Monitor) -> Result<Overlay> {
        let (show, input) = win::pair(m.x, m.y, m.w, m.h)?;
        Self::inside(gfx, st, m, show, input).inspect_err(|_| {
            win::destroy(input);
            win::destroy(show);
        })
    }
    fn inside(gfx: &Rc<Gfx>, st: &State, m: &Monitor, show: isize, input: isize) -> Result<Overlay> {
        let scale = m.scale * st.cfg.general.size.factor();
        let c = &gfx.compositor;
        // Not the topmost layer: live pictures of windows go above it.
        let target = c.CreateDesktopWindowTarget(show)?;
        let root = c.CreateContainerVisual()?;
        target.SetRoot(&root)?;
        let (bars, panels) = (c.CreateContainerVisual()?, c.CreateContainerVisual()?);
        let glow = st.pal.accent;
        let touch = Touch::new(gfx, st.cfg.bar.edge.turn((620.0 * scale, 150.0 * scale)), glow.alpha(0.55))?;
        root.Children()?.InsertAtTop(&touch.visual)?;
        root.Children()?.InsertAtTop(&bars)?;
        root.Children()?.InsertAtTop(&panels)?;
        let o = Overlay {
            edge: st.cfg.bar.edge,
            ctx: Ctx { apps: 0, monitor: m.id, w: m.w as f32 / scale, h: m.h as f32 / scale },
            m: m.clone(),
            scale,
            show,
            input,
            input_bounds: (0, 0, 1, 1),
            gfx: gfx.clone(),
            _target: target,
            bars,
            panels,
            touch,
            style: GlassStyle::new(gfx, Backdrop::Solid, scale, Self::shadow(st), Self::under(st))?,
            wall: None,
            lens: Lens::new(gfx)?,
            thumbs: Thumbs::new(show),
            strip: None,
            bar: vec![],
            carriers: vec![],
            pop: None,
            sheet: None,
            origin: None,
            menu: None,
            tip: None,
            cargo: None,
            target: None,
            leaving: vec![],
            fading_drags: vec![],
            shot_flight: None,
            held: None,
            region: vec![],
            side: Side::Here,
            shaded: st.cfg.look.shadow.shown,
            alone: false,
            unseen: false,
            kept_off: false,
            hide_at: None,
        };
        win::visible(show, true);
        win::visible(input, true);
        Ok(o)
    }
    fn shadow(st: &State) -> f32 {
        if st.pal.dark {
            0.45
        } else {
            0.25
        }
    }
    fn under(st: &State) -> smooth_compose::Under {
        let s = st.cfg.look.shadow;
        smooth_compose::Under { strength: s.strength / 100.0, size: s.size / 100.0, drop: s.drop / 100.0 }
    }
    /// Pixels of the window as units of the interface.
    pub fn point(&self, x: i32, y: i32) -> (f32, f32) {
        (x as f32 / self.scale, y as f32 / self.scale)
    }
    /// Where that is as the bar sees it.
    fn seat(&self, r: Rect) -> Seat {
        self.edge.seat((self.ctx.w, self.ctx.h), r)
    }
    /// How far along the bar a point of the desktop is, in units of the interface.
    pub fn along(&self, sx: i32, sy: i32) -> f32 {
        self.edge.turn(self.desktop_point(sx, sy)).0
    }
    /// How many pixels a point of the desktop is away from the edge the bar is at.
    pub fn depth(&self, sx: i32, sy: i32) -> i32 {
        self.edge.seat((self.m.w as f32, self.m.h as f32), rect((sx - self.m.x) as f32, (sy - self.m.y) as f32, 0.0, 0.0)).off as i32
    }
    /// Pixels of the desktop as units of the interface on this screen.
    pub fn desktop_point(&self, sx: i32, sy: i32) -> (f32, f32) {
        self.point(sx - self.m.x, sy - self.m.y)
    }

    /// Glass made of a blurred picture of the wallpaper; `None` for live blur or a plain colour.
    pub fn restyle(&mut self, st: &State, motion: Motion, solid: bool, wall: Option<&Rc<Bitmap>>) -> Result<()> {
        let backdrop = match wall {
            _ if solid => Backdrop::Solid,
            Some(b) => {
                let l = self.gfx.layer()?;
                l.paint(b.w as f32, b.h as f32, 1.0, |p| p.image(b, p.area(), 0.0, 1.0))?;
                l.stretch()?;
                let brush = l.brush().cast()?;
                self.wall = Some(l);
                Backdrop::Wallpaper(brush)
            }
            None => Backdrop::Live,
        };
        self.style = GlassStyle::new(&self.gfx, backdrop, self.scale, Self::shadow(st), Self::under(st))?;
        self.shaded = st.cfg.look.shadow.shown;
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        for s in self.bar.iter_mut().map(|b| &mut b.1).chain([&mut self.pop, &mut self.sheet, &mut self.menu, &mut self.tip, &mut self.cargo].into_iter().flatten()) {
            s.redo(&cx, &self.style)?;
        }
        for (_, s) in &self.bar {
            s.glass.panel_shadow(self.shaded && matches!(s.what, What::Island(_)));
        }
        self.target = None;
        Ok(())
    }

    pub fn retint(&mut self, st: &State, motion: Motion) -> Result<()> {
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        for surface in self.bar.iter_mut().map(|(_, surface)| surface).chain([&mut self.pop, &mut self.sheet, &mut self.menu, &mut self.tip, &mut self.cargo].into_iter().flatten()) {
            surface.retint(&cx)?;
        }
        Ok(())
    }

    /// Keep maximised windows off the bar.
    pub fn reserve(&mut self, st: &State, on: bool) {
        let (deep, gap) = self.kept_free(st);
        if !on || deep + gap == 0 {
            self.strip = None;
            return;
        }
        self.strip.get_or_insert_with(|| Strip::new(self.show)).set(&self.m, self.edge, deep, gap);
    }
    /// How much maximised windows leave free at the edge of the bar, and at the others.
    fn kept_free(&self, st: &State) -> (i32, i32) {
        let bar = &st.cfg.bar;
        let px = |v: f32| (v * self.scale).round() as i32;
        let gap = if bar.gap_around { px(f32::from(bar.work_area_gap)) } else { 0 };
        (if bar.reserve_space && bar.hide == Hide::Never { px(layout::reserved_depth(st)) } else { gap }, gap)
    }
    /// The part of the monitor the bar needs, down to the edge: `left, top, right, bottom`.
    pub fn area(&self, st: &State) -> (i32, i32, i32, i32) {
        let r = strip_rect(&self.m, self.edge, (layout::bar_depth(st) * self.scale).round() as i32);
        (r.left, r.top, r.right, r.bottom)
    }

    /// How far `island` still has to go once the panel that grew out of the bar is gone: Start pushes the others apart.
    pub fn way_back(&self, st: &State, island: Island) -> (f32, f32) {
        let mut ctx = self.ctx;
        let home = layout::islands(st, &self.gfx.shared, &mut ctx, None).into_iter().find(|p| p.0 == island).map(|p| p.1);
        match (self.bar.iter().find(|b| b.0 == island), home) {
            (Some((_, s)), Some(r)) if matches!(s.what, What::Island(_)) => (r.cx() - s.rect.cx(), r.cy() - s.rect.cy()),
            _ => (0.0, 0.0),
        }
    }

    /// Bring everything on this screen in line with the state.
    pub fn refresh(&mut self, st: &State, motion: Motion, shown: &Shown, dirty: u32) -> Result<()> {
        let sh = self.gfx.shared.clone();
        let mine = |p: &Option<Panel>| p.clone().filter(|p| p.monitor == self.m.id);
        let (panel, menu, tip) = (mine(&shown.panel), mine(&shown.menu), mine(&shown.picker).or_else(|| mine(&shown.tip)));
        let grown = panel.as_ref().and_then(|p| Some((grows_from(st, &p.what).filter(|i| st.shows_on(self.m.id, *i))?, views::size(st, &sh, self.ctx, &p.what))));
        let mut places = layout::islands(st, &sh, &mut self.ctx, grown);
        // Adding a pin changes the width of the whole bar. Keep the switches under the pointer.
        if matches!(panel.as_ref().map(|p| &p.what), Some(What::Quick(Quick::Tray))) {
            let old = self.surface(Slot::Bar(Island::Status)).filter(|s| s.what == What::Quick(Quick::Tray));
            if let (Some(old), Some((_, new))) = (old, places.iter().find(|p| p.0 == Island::Status)) {
                let dx = old.rect.x - new.x;
                places.retain_mut(|(i, r)| {
                    // Those at the ends of the bar do not move with the others.
                    if st.cfg.bar.stand(*i) == st.cfg.bar.stand(Island::Status) {
                        r.x += dx;
                    }
                    *i == Island::Status || (r.x >= layout::MARGIN && r.right() <= self.ctx.w - layout::MARGIN)
                });
            }
        }
        if shown.still == Some(self.m.id) && grown.is_none() {
            if let Some(old) = self.surface(Slot::Bar(Island::Apps)).map(|s| self.seat(s.rect)) {
                keep_still(&mut places, self.edge, (self.ctx.w, self.ctx.h), old.at, |i| st.cfg.bar.stand(i) == st.cfg.bar.stand(Island::Apps));
            }
        }
        if self.alone && st.cfg.bar.stand(Island::Pill) == Stand::Row {
            if let Some(p) = places.iter_mut().find(|p| p.0 == Island::Pill) {
                let (all, len) = (self.edge.turn((self.ctx.w, self.ctx.h)).0, self.edge.turn((p.1.w, p.1.h)).0);
                p.1 = self.edge.slide(p.1, ((all - len) / 2.0).round());
            }
        }
        if let Some((i, x)) = shown.held {
            if let Some(p) = places.iter_mut().find(|p| p.0 == i) {
                p.1 = self.edge.slide(p.1, x - self.edge.turn((p.1.w, p.1.h)).0 / 2.0);
            }
        }
        // What floats: at most one popover, one sheet, one menu, one tooltip.
        let floating = |p: &Option<Panel>, sheet: bool| p.clone().filter(|p| grown.is_none() && in_the_middle(&p.what) == sheet);
        let ctx = self.ctx;
        let side = self.edge;
        let apps = places.iter().find(|i| i.0 == Island::Apps && st.cfg.bar.magnify).map(|i| i.1);
        let rect_of = |p: &Panel| {
            let s = views::size(st, &sh, ctx, &p.what);
            match &p.what {
                What::Weather if !side.upright() => {
                    let anchor = places.iter().find(|i| i.0 == Island::Status).map_or(p.from, |(_, r)| {
                        let mut a = p.from;
                        a.x = r.x + 4.0;
                        a.y = r.y;
                        a
                    });
                    layout::above(st, ctx, anchor, s, 10.0)
                }
                What::Find => layout::upper(ctx, s),
                What::StartFolder(_) => p.from.center(s.0, s.1),
                What::Settings(_) => {
                    let mut r = layout::middle(ctx, s);
                    if let Some((x, y)) = shown.settings_pos {
                        r.x = x.round().clamp(0., (ctx.w - r.w).max(0.));
                        r.y = y.round().clamp(0., (ctx.h - r.h).max(0.));
                    }
                    r
                }
                w if in_the_middle(w) => layout::middle(ctx, s),
                What::Menu(_) => layout::at(st, ctx, p.from.x, p.from.y, s),
                // Magnified apps reach above the bar.
                What::Tip(_) => layout::above(st, ctx, p.from, s, if apps.is_some_and(|a| a.contains(p.from.cx(), p.from.cy())) { 19.0 } else { 9.0 }),
                w if panel_owner(w).is_some_and(|i| apart(st, w) || !st.shows_on(ctx.monitor, i)) => layout::popover(st, ctx, p.from, s),
                _ => layout::above(st, ctx, p.from, s, 10.0),
            }
        };
        let edge = self.edge.anchor();
        let screen = (self.ctx.w, self.ctx.h);
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        let size = (self.m.w as f32, self.m.h as f32);
        let first = self.bar.is_empty();
        let unseen = std::mem::take(&mut self.unseen);

        let mut old = std::mem::take(&mut self.bar);
        for (i, r) in &places {
            let what = panel.as_ref().map(|p| &p.what).filter(|_| grown.is_some_and(|(owner, _)| owner == *i)).cloned().unwrap_or(What::Island(*i));
            match old.iter().position(|b| b.0 == *i) {
                Some(k) => {
                    let (_, mut s) = old.remove(k);
                    let held = shown.held.is_some_and(|h| h.0 == *i);
                    let opens = matches!(s.what, What::Island(_)) && !matches!(what, What::Island(_));
                    let closes = !matches!(s.what, What::Island(_)) && matches!(what, What::Island(_));
                    // Growing swings a little, going back does not: also when what comes next does not grow out of the bar,
                    // like the settings. A pill that swings is too low for its text for a moment.
                    let spring = match panel {
                        _ if held || unseen => None,
                        _ if closes || grown.is_none() && r.w <= s.rect.w && r.h <= s.rect.h => motion.retreat(),
                        _ => motion.panel(),
                    };
                    s.update(&cx, &self.style, &what, *r, dirty, spring)?;
                    s.glass.panel_shadow(self.shaded && matches!(what, What::Island(_)));
                    if opens || held {
                        s.glass.lift(0.0, motion.feedback())?;
                        // Panels lie above the other islands.
                        if let Some((_, c)) = self.carriers.iter().find(|c| c.0 == *i) {
                            self.bars.Children()?.Remove(&c.visual)?;
                            self.bars.Children()?.InsertAtTop(&c.visual)?;
                        }
                    }
                    if *i == Island::Apps {
                        s.page.turn(&cx, panel.as_ref().is_some_and(|p| p.what == What::Start))?;
                    }
                    self.bar.push((*i, s));
                }
                None => {
                    let s = Surface::new(&cx, &self.style, size, &what, *r, edge, false)?;
                    s.glass.panel_shadow(self.shaded && matches!(what, What::Island(_)));
                    let c = Carrier::new(&self.gfx, &s.glass)?;
                    self.bars.Children()?.InsertAtTop(&c.visual)?;
                    if first || !self.side.shows(*i) {
                        c.stow()?;
                        s.glass.show()?;
                    } else {
                        s.glass.pop_in(px(*r, self.scale).center_point(), motion.popover())?;
                    }
                    self.carriers.push((*i, c));
                    self.bar.push((*i, s));
                }
            }
        }
        for (i, s) in old {
            s.glass.pop_out(motion.popover())?;
            let c = self.carriers.iter().position(|c| c.0 == i).map(|k| self.carriers.remove(k).1);
            self.leaving.push((s, c));
        }

        if first {
            self.carry(st, motion, None, |i| self.side.shows(i).then_some(true));
        }
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };

        // Start stays where it is, and an open folder lies on it.
        let mut sheet = floating(&panel, true);
        let mut folder_icon = None;
        if let Some(p) = panel.as_ref().filter(|p| p.what == What::Start) {
            if let Some(f) = st.start_folder() {
                let from = grown.and_then(|(i, _)| places.iter().find(|x| x.0 == i)).map_or_else(|| rect_of(p), |x| x.1);
                sheet = Some(Panel { what: What::StartFolder(f.id), monitor: p.monitor, from });
            }
            // One that closes is no longer in the state, but still here.
            let change = sheet.as_ref().map(|p| &p.what).xor(self.sheet.as_ref().map(|s| &s.what));
            if let Some(What::StartFolder(id)) = change {
                folder_icon = self.surface(grown.map_or(Slot::Pop, |(i, _)| Slot::Bar(i))).and_then(|s| s.folder_icon(*id, self.scale));
            }
        }
        let under = [&self.pop, &self.sheet].into_iter().flatten().map(|s| s.rect).collect::<Vec<_>>();
        // The line of the quick search stays, and the list grows down from it.
        let middle = (0.5, if panel.as_ref().is_some_and(|p| p.what == What::Find) { 0.0 } else { 0.5 });
        let slots = [(&mut self.pop, floating(&panel, false), edge), (&mut self.sheet, sheet, middle), (&mut self.menu, menu, (0.0, 0.0)), (&mut self.tip, tip, edge)];
        let mut opened = None;
        let lower: Vec<Rect> = self.bar.iter().map(|b| b.1.rect).chain(under).collect();
        // One that changes into another goes back to where that belongs.
        // That of a tile begins right above it and as wide, and never lies on the bar.
        let origin = panel.as_ref().filter(|p| grown.is_none() && springs(st, &p.what)).map(|p| {
            if !tile(&p.what) {
                return Shape { rect: px(p.from, self.scale), radius: p.from.w.min(p.from.h) / 2.0 * self.scale };
            }
            let (own, all) = (side.seat(screen, p.from), side.seat(screen, rect_of(p)));
            let len = own.len.min(all.len);
            let r = side.place(screen, Seat { at: (own.middle() - len / 2.0).clamp(all.at, all.end() - len), len, off: all.off, deep: SPROUT.min(all.deep) });
            Shape { rect: px(r, self.scale), radius: r.w.min(r.h) / 2.0 * self.scale }
        });
        let back = self.origin.take();
        self.origin = origin;
        for (slot, want, anchor) in slots {
            match (slot.as_mut(), want) {
                (Some(s), Some(p)) => {
                    let r = rect_of(&p);
                    let jump = matches!(p.what, What::Menu(_)) && s.what != p.what;
                    // From one app to the next the pointer is waiting for the pictures.
                    let quick = s.what == p.what || matches!((&s.what, &p.what), (What::Windows(_), What::Windows(_)));
                    let spring = if jump || matches!(p.what, What::Settings(_)) && shown.settings_pos.is_some() {
                        None
                    } else if s.what == What::Find && p.what == What::Find {
                        // Critically damped (no overshoot) so typing in Quick Search never bounces wildly.
                        motion.panel().map(|sp| smooth_motion::Spring::new(sp.omega.max(20.0), 1.0))
                    } else {
                        motion.follow().filter(|_| quick).or(motion.panel())
                    };
                    s.update(&cx, &self.style, &p.what, r, dirty, spring)?;
                }
                (None, Some(p)) => {
                    // A menu blurs what is under it, and that must not be the menu before it.
                    if matches!(p.what, What::Menu(_)) {
                        for (s, _) in self.leaving.iter().filter(|l| matches!(l.0.what, What::Menu(_))) {
                            s.glass.hide()?;
                        }
                    }
                    let r = rect_of(&p);
                    let over =
                        matches!(p.what, What::StartFolder(_)) || matches!(p.what, What::Menu(_)) && lower.iter().any(|b| b.x < r.right() && r.x < b.right() && b.y < r.bottom() && r.y < b.bottom());
                    let mut s = Surface::new(&cx, &self.style, size, &p.what, r, anchor, over)?;
                    self.panels.Children()?.InsertAtTop(&s.glass.root)?;
                    let at = match &p.what {
                        What::Menu(_) => (p.from.x, p.from.y),
                        w if in_the_middle(w) => (r.cx(), r.cy()),
                        What::StartFolder(_) => folder_icon.map_or((r.cx(), r.cy()), |i| (i.rect.cx() / self.scale, i.rect.cy() / self.scale)),
                        _ => {
                            // The side towards the bar, right next to what it belongs to.
                            let foot = side.place(screen, Seat { at: side.seat(screen, p.from).middle(), len: 0.0, off: side.seat(screen, r).off, deep: 0.0 });
                            (foot.x, foot.y)
                        }
                    };
                    let time = motion.popover().mul_f32(match p.what {
                        What::Widget(_) => 1.65,
                        What::Switcher | What::Find => 0.85,
                        What::Menu(_) | What::Tip(_) => 1.0,
                        What::Windows(_) => 1.85,
                        _ => 1.4,
                    });
                    let from = (at.0 * self.scale, at.1 * self.scale);
                    if matches!(p.what, What::StartFolder(_)) {
                        s.unfold(&cx, folder_icon, motion.popover())?;
                    } else if springs(st, &p.what) {
                        s.grow(&cx, origin, time)?;
                    } else {
                        s.glass.pop_in(from, time)?;
                    }
                    // The line of the quick search opens to both sides.
                    if let Some(spring) = motion.panel().filter(|_| p.what == What::Find) {
                        let full = s.glass.target();
                        s.glass.move_to(narrow(full, 0.5), None)?;
                        s.glass.move_to(full, Some(smooth_motion::Spring::new(spring.omega, 1.0)))?;
                    }
                    if !s.page.out.thumbs.is_empty() {
                        opened = Some(Coming { wait: Duration::ZERO, time, zoom: Some((from, 0.93, time)), out: Duration::ZERO });
                    }
                    *slot = Some(s);
                }
                (Some(_), None) => {
                    let mut s = slot.take().unwrap();
                    if s.what == What::Find && motion.retreat().is_some() {
                        s.glass.move_to(narrow(s.glass.target(), 0.7), motion.retreat())?;
                    }
                    if matches!(s.what, What::StartFolder(_)) {
                        s.fold(motion, folder_icon)?;
                    } else if springs(st, &s.what) {
                        s.fold(motion, back)?;
                    } else {
                        // With the pictures of windows that are on it.
                        s.glass.pop_out(motion.popover().mul_f32(if s.page.out.thumbs.is_empty() { 0.8 } else { 1.0 }))?;
                    }
                    self.leaving.push((s, None));
                }
                (None, None) => {}
            }
        }
        self.haul(st, motion, shown.cargo.as_ref(), dirty)?;
        if self.cargo.is_none() {
            self.pictures(motion, opened);
        }
        self.mask();
        Ok(())
    }

    /// The picture of a carried window, if any of it is on this screen.
    fn card(&self, c: &Cargo) -> Option<Rect> {
        let (x, y) = self.point(c.at.0 - self.m.x, c.at.1 - self.m.y);
        let (w, h) = views::widgets::PREVIEW;
        let r = rect(x - c.grip.0, y - c.grip.1, w, h);
        (r.right() > 0.0 && r.x < self.ctx.w && r.bottom() > 0.0 && r.y < self.ctx.h).then_some(r)
    }
    pub fn concerns(&self, c: &Cargo) -> bool {
        c.to.is_some_and(|l| l.monitor == self.m.id) || self.card(c).is_some()
    }
    /// The pointer moves with a window, or without one again. Screens next to each other each show
    /// their part of the picture.
    pub fn haul(&mut self, st: &State, motion: Motion, cargo: Option<&Cargo>, dirty: u32) -> Result<()> {
        if cargo.is_none() && self.cargo.is_none() && self.target.is_none() {
            return Ok(());
        }
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        let size = (self.m.w as f32, self.m.h as f32);
        let card = cargo.and_then(|c| Some((What::Carried(c.win), self.card(c)?)));
        match (self.cargo.as_mut(), &card) {
            (Some(s), Some((what, r))) => s.update(&cx, &self.style, what, *r, dirty, None)?,
            (None, Some((what, r))) => {
                // At once: it takes the place of what the pointer was on.
                let s = Surface::new(&cx, &self.style, size, what, *r, (0.0, 0.0), false)?;
                self.panels.Children()?.InsertAtTop(&s.glass.root)?;
                s.glass.show()?;
                self.cargo = Some(s);
            }
            (Some(_), None) => {
                let s = self.cargo.take().unwrap();
                s.glass.pop_out(motion.popover())?;
                self.leaving.push((s, None));
                self.thumbs.clear();
            }
            (None, None) => {}
        }
        if self.cargo.is_some() {
            let list = self.wanted_pictures();
            self.thumbs.show(&list, 9.0 * self.scale, Coming::default(), &Path::default());
        }

        let k = self.scale;
        let to = cargo.and_then(|c| c.to).filter(|l| l.monitor == self.m.id).map(|l| l.seen.offset(-self.m.x as f32, -self.m.y as f32).inset(3.0 * k, 3.0 * k));
        match (to, &self.target) {
            (Some(to), t) => {
                if t.is_none() {
                    let accent = st.pal.accent;
                    let f = [Frame::new(&self.gfx, size, (2.0 * k).round(), accent)?, Frame::new(&self.gfx, size, 0.0, accent.alpha(0.12))?];
                    for f in &f {
                        self.panels.Children()?.InsertAtBottom(&f.visual)?;
                    }
                    self.target = Some(f);
                }
                for f in self.target.iter().flatten() {
                    // It opens out of the picture.
                    if let (None, Some((_, r))) = (f.at(), &card) {
                        f.go(px(*r, k), 15.0 * k, None, motion.popover())?;
                    }
                    f.go(to, 11.0 * k, motion.follow(), motion.popover())?;
                }
            }
            (None, Some(t)) => {
                for f in t {
                    f.hide(motion.popover())?;
                }
            }
            (None, None) => {}
        }
        Ok(())
    }
    /// The open popover and what is between it and the edge, on the desktop.
    pub fn nest(&self) -> Option<Rect> {
        let s = self.seat(self.pop.as_ref()?.rect);
        let r = self.edge.place((self.ctx.w, self.ctx.h), Seat { off: 0.0, deep: s.far(), ..s });
        Some(px(r, self.scale).offset(self.m.x as f32, self.m.y as f32))
    }
    /// After a reset of the display or the graphics: pictures on a new device, at once.
    pub fn recover_thumbs(&mut self) {
        self.thumbs.recover();
        let list = self.wanted_pictures();
        if !list.is_empty() {
            self.thumbs.show(&list, 9.0 * self.scale, Coming::default(), &Path::default());
        }
    }
    pub fn check_thumbs(&mut self) {
        if !self.thumbs.healthy() {
            self.recover_thumbs();
        }
    }
    /// Live pictures of windows belong to the compositor, not to our glass, so they are placed by hand.
    /// They come with the glass that `opened`, or with the new page of one that was there.
    fn pictures(&mut self, motion: Motion, opened: Option<Coming>) {
        let list = self.wanted_pictures();
        if list.is_empty() {
            // With the glass, or with the page that was on it.
            let stays = self.pop.is_some() || self.sheet.is_some();
            let (time, size) = if stays { (motion.content_out(), None) } else { (motion.popover(), Some(0.96)) };
            self.thumbs.leave(time, size);
        } else {
            let on = [&self.sheet, &self.pop].into_iter().flatten().find(|s| !s.page.out.thumbs.is_empty());
            let path = on.map(|s| s.path(Instant::now())).unwrap_or_default();
            // Like a page: see `Surface::update`.
            let (out, into) = (motion.content_out(), motion.content_in());
            let page = Coming { wait: out / 2, time: into, zoom: Some((path.to, 0.95, into * 3)), out };
            self.thumbs.show(&list, 9.0 * self.scale, opened.unwrap_or(page), &path);
        }
    }
    fn wanted_pictures(&self) -> Vec<(isize, Rect)> {
        let k = self.scale;
        [&self.sheet, &self.pop, &self.cargo].into_iter().flatten().flat_map(|s| s.page.out.thumbs.iter().map(move |(h, r)| (*h, px(r.offset(s.rect.x, s.rect.y), k)))).collect()
    }

    /// Take clicks exactly where there is glass.
    fn mask(&mut self) {
        let k = self.scale;
        let mut v: Vec<_> = vec![];
        if self.side != Side::Here && !self.kept_off {
            // A thread at the edge brings the bar back.
            let strip = (2.0 * k).round().max(2.0) as i32;
            let r = strip_rect(&self.m, self.edge, strip);
            v.push((r.left - self.m.x, r.top - self.m.y, r.right - self.m.x, r.bottom - self.m.y, 0));
        }
        let resting: Vec<Rect> = self.bar.iter().filter(|b| self.side.shows(b.0) && matches!(b.1.what, What::Island(_))).map(|b| self.to_the_edge(b.1.rect)).collect();
        for r in resting {
            let r = px(r, k);
            v.push((r.x as i32, r.y as i32, r.right() as i32, r.bottom() as i32, 0));
        }
        for s in self.bar.iter().filter(|b| self.side.shows(b.0)).map(|b| &b.1).chain([&self.pop, &self.sheet, &self.menu].into_iter().flatten()) {
            let r = px(s.rect, k);
            let box_r = (r.x as i32, r.y as i32, r.right() as i32, r.bottom() as i32, (views::radius(&s.what, s.rect) * k) as i32);
            v.push(box_r);
        }
        if v != self.region {
            let bounds = smooth_core::layout::input_bounds(&v, self.m.w, self.m.h);
            if bounds != self.input_bounds {
                win::place(self.input, self.m.x + bounds.0, self.m.y + bounds.1, bounds.2, bounds.3);
                self.input_bounds = bounds;
            }
            win::region(self.input, (bounds.0, bounds.1), &v);
            self.region = v;
        }
    }

    /// The part between the middle of an island and the edge of the screen. It belongs to the island
    /// too: the edge is easy to hit, and the pointer is there when it has called the bar. An island at the end
    /// of the bar has all of its corner.
    fn to_the_edge(&self, r: Rect) -> Rect {
        let screen = (self.ctx.w, self.ctx.h);
        let (s, all) = (self.seat(r), self.edge.turn(screen).0);
        let (first, last) = (s.at < layout::MARGIN + 1.0, s.end() > all - layout::MARGIN - 1.0);
        let (at, end) = (if first { 0.0 } else { s.at }, if last { all } else { s.end() });
        // A pill that lies on an upright bar is much deeper than the others.
        let half = if self.edge.upright() { s.deep.min(views::bar::PILL_H) } else { s.deep } / 2.0;
        self.edge.place(screen, Seat { at, len: end - at, off: 0.0, deep: s.off + half })
    }

    /// The places whose list changed under its chrome since anyone asked.
    pub fn swapped(&mut self) -> Vec<Slot> {
        let mut out = vec![];
        for (i, s) in &mut self.bar {
            if std::mem::take(&mut s.swapped) {
                out.push(Slot::Bar(*i));
            }
        }
        for (slot, s) in [(Slot::Pop, &mut self.pop), (Slot::Sheet, &mut self.sheet), (Slot::Menu, &mut self.menu)] {
            if let Some(s) = s {
                if std::mem::take(&mut s.swapped) {
                    out.push(slot);
                }
            }
        }
        for s in [&mut self.tip, &mut self.cargo].into_iter().flatten() {
            s.swapped = false;
        }
        out
    }
    /// How far along the bar the pill is from the middle of the screen.
    pub fn pill(&self) -> Option<f32> {
        self.surface(Slot::Bar(Island::Pill)).filter(|s| s.what == What::Island(Island::Pill)).map(|s| self.seat(s.rect).middle() - self.edge.turn((self.ctx.w, self.ctx.h)).0 / 2.0)
    }
    pub fn surface(&self, s: Slot) -> Option<&Surface> {
        match s {
            Slot::Menu => self.menu.as_ref(),
            Slot::Sheet => self.sheet.as_ref(),
            Slot::Pop => self.pop.as_ref(),
            Slot::Bar(i) => self.bar.iter().find(|b| b.0 == i).map(|b| &b.1),
        }
    }
    /// Do something to a surface that may paint.
    pub fn with<R>(&mut self, st: &State, motion: Motion, s: Slot, f: impl FnOnce(&Cx, &mut Surface) -> R) -> Option<R> {
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        let surface = match s {
            Slot::Menu => self.menu.as_mut(),
            Slot::Sheet => self.sheet.as_mut(),
            Slot::Pop => self.pop.as_mut(),
            Slot::Bar(i) => self.bar.iter_mut().find(|b| b.0 == i).map(|b| &mut b.1),
        }?;
        Some(f(&cx, surface))
    }
    /// What is at a point, from the top layer down.
    pub fn hit(&self, x: f32, y: f32) -> Option<(Slot, Option<Place>)> {
        let mut slots = vec![Slot::Menu, Slot::Sheet, Slot::Pop];
        // An open panel covers its neighbours.
        let (open, rest): (Vec<_>, Vec<_>) = self.bar.iter().filter(|b| self.side.shows(b.0)).partition(|b| !matches!(b.1.what, What::Island(_)));
        slots.extend(open.into_iter().chain(rest).map(|b| Slot::Bar(b.0)));
        slots.into_iter().find_map(|s| {
            let f = self.surface(s)?;
            let below = || {
                let What::Island(_) = f.what else { return None };
                self.to_the_edge(f.rect).contains(x, y).then(|| {
                    let ((at, _), (len, deep)) = (self.edge.turn((x - f.rect.x, y - f.rect.y)), self.edge.turn((f.rect.w, f.rect.h)));
                    self.edge.turn((at.min(len - 1.0), deep / 2.0))
                })
            };
            let (lx, ly) = f.local(x, y).or_else(below)?;
            Some((s, f.page.hit(lx, ly)))
        })
    }
    pub fn spot(&self, s: Slot, p: Place) -> Option<(&Spot, Rect)> {
        let f = self.surface(s)?;
        Some((f.page.spot(p)?, f.page.place(p)?.offset(f.rect.x, f.rect.y)))
    }
    /// The apps in the bar and where their buttons are.
    pub fn buttons(&self) -> Vec<(String, Rect)> {
        let Some(s) = self.surface(Slot::Bar(Island::Apps)) else { return vec![] };
        s.page.out.spots.iter().filter_map(|p| if let Act::App(id) = &p.act { Some((id.clone(), p.r.offset(s.rect.x, s.rect.y))) } else { None }).collect()
    }
    pub fn island(&self, i: Island) -> Option<Rect> {
        self.bar.iter().find(|b| b.0 == i).map(|b| b.1.rect)
    }

    /// Where the icons of the apps are on the desktop, whether the bar is out at the moment or not.
    pub fn places(&self) -> Places {
        let on_desktop = |r: Rect| {
            let r = px(r, self.scale);
            [self.m.x + r.x as i32, self.m.y + r.y as i32, r.w as i32, r.h as i32]
        };
        let apps = self.surface(Slot::Bar(Island::Apps)).filter(|s| matches!(s.what, What::Island(_)));
        let (mut icons, mut rest) = (vec![], None);
        if let Some(s) = apps {
            let out = &s.page.out;
            let pictures = out.sprites.iter().filter(|p| !matches!(p.draw, Drawn::Dot(_) | Drawn::Mark));
            icons = pictures.map(|p| (p.key.clone(), on_desktop(p.r.offset(s.rect.x, s.rect.y)))).collect();
            // Those there is no room for are behind this button.
            let more = out.spots.iter().find(|p| matches!(p.act, Act::Toggle(What::Widget(Island::Apps))));
            rest = more.map(|p| p.r.offset(s.rect.x, s.rect.y));
        }
        // Without one, the middle of the bar, or of its edge.
        let bar = rest.or_else(|| self.island(Island::Apps)).or_else(|| self.island(Island::Pill));
        let (x, y) = bar.map_or_else(
            || {
                let r = self.edge.place((self.ctx.w, self.ctx.h), Seat { at: self.edge.turn((self.ctx.w, self.ctx.h)).0 / 2.0, ..Default::default() });
                (r.x, r.y)
            },
            |r| (r.cx(), r.cy()),
        );
        Places { screen: self.m.id, icons, rest: on_desktop(rect(x - 12.0, y - 12.0, 24.0, 24.0)) }
    }

    /// The pointer is over the apps, at a point in units of the interface, or no longer there.
    pub fn magnify(&self, at: Option<(f32, f32)>, motion: Motion) {
        if let Some(at) = at {
            self.lens_to(at);
        }
        let _ = self.lens.strength(at.is_some() as u8 as f32, motion.popover());
    }
    pub fn lens_to(&self, at: (f32, f32)) {
        let from = self.island(Island::Apps).map_or(0.0, |r| self.seat(r).at);
        let _ = self.lens.follow((self.edge.turn(at).0 - from) * self.scale);
    }

    pub fn levels(&self, v: &[[f32; 5]; 2], time: Duration) {
        for (_, s) in &self.bar {
            s.page.levels(v, time);
        }
    }
    pub fn has_wave(&self) -> bool {
        self.bar.iter().any(|b| self.side.shows(b.0) && b.1.page.has_wave())
    }

    /// Send islands over the edge (`false`) or bring them back (`true`), in a wave that starts at
    /// `from`, a place along the bar, or ends there. Returns how long the last one is on its way.
    fn carry(&self, st: &State, motion: Motion, from: Option<f32>, which: impl Fn(Island) -> Option<bool>) -> Duration {
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        let x = from.unwrap_or(self.edge.turn((self.ctx.w, self.ctx.h)).0 / 2.0);
        // Over the edge, `pull` pixels to the side. A pill that lies on an upright bar has further to go.
        let away = |r: Rect, pull: f32, scale: f32| {
            let far = if self.edge.upright() { r.w.max(views::bar::pill_h(st)) + 30.0 } else { 76.0 };
            let ((x, y), (dx, dy)) = (self.edge.inward(-far * self.scale), self.edge.turn((pull, 0.0)));
            Away { x: x + dx, y: y + dy, scale }
        };
        // The pill alone comes out from below itself.
        let far = |r: Rect| if self.alone { 0.0 } else { (self.seat(r).at - x).max(x - self.seat(r).end()).max(0.0) };
        let list: Vec<_> = self.bar.iter().filter_map(|(i, s)| Some((*i, s, &self.carriers.iter().find(|c| c.0 == *i)?.1, which(*i)?))).collect();
        let (first, last) = list.iter().map(|l| far(l.1.rect)).fold((f32::MAX, 0.0f32), |a, f| (a.0.min(f), a.1.max(f)));
        let mut longest = Duration::ZERO;
        for (i, s, c, on) in list {
            let f = far(s.rect);
            // Gathered under the pointer, from where they spread out.
            let pull = if self.alone { 0.0 } else { ((x - self.seat(s.rect).middle()) * 0.24).clamp(-150.0, 150.0) * self.scale };
            let _ = if on {
                let after = motion.wave(f - first);
                if i == Island::Apps {
                    let _ = s.page.emerge(&cx, x - self.seat(s.rect).at, after);
                }
                // What grows from less swings further, so the place of the pointer stands out.
                let near = (1.0 - f / 600.0).max(0.0);
                c.enter(away(s.rect, pull, 0.66 - 0.36 * near), motion.emerge(near), after, motion.content_out())
            } else {
                // The furthest go first, the last one is where the pointer was.
                let after = motion.wave((last - f) * 0.4);
                longest = longest.max(after);
                c.leave(away(s.rect, pull * 0.6, 0.72), motion.sink(), after, motion.popover())
            };
        }
        longest + motion.popover()
    }

    /// Step aside, or come back. `from`: where along the bar the pointer is, if it is on this screen.
    pub fn step_aside(&mut self, st: &State, motion: Motion, side: Side, from: Option<f32>) {
        let was = std::mem::replace(&mut self.side, side);
        if was == side {
            return;
        }
        if side.shows(Island::Pill) {
            let alone = side == Side::Pill;
            self.unseen |= !was.shows(Island::Pill) && self.alone != alone;
            self.alone = alone;
        }
        let time = self.carry(st, motion, from, |i| Some(side.shows(i)).filter(|on| *on != was.shows(i)));
        if side == Side::Gone {
            // Gone from the screen altogether, so the system can hand it to the video or the game.
            self.hide_at = Some(Instant::now() + time + Duration::from_millis(60));
            if !self.kept_off {
                win::raise(self.input);
            }
        } else if was == Side::Gone {
            self.wake();
        }
        self.mask();
    }
    fn wake(&mut self) {
        self.hide_at = None;
        win::visible(self.show, true);
        win::raise(self.show);
        win::raise(self.input);
    }
    /// Leave the edge to what is full screen: neither the pointer nor clicks end up with us there.
    pub fn keep_off(&mut self, on: bool) {
        if std::mem::replace(&mut self.kept_off, on) != on {
            self.mask();
        }
    }
    /// The pointer touches the edge where the bar is hidden: answer at once.
    pub fn touched(&mut self, motion: Motion, along: f32) {
        let time = motion.bloom();
        if time.is_zero() || self.side == Side::Here {
            return;
        }
        if self.side == Side::Gone {
            self.wake();
            self.hide_at = Some(Instant::now() + time);
        }
        let r = self.edge.place((self.m.w as f32, self.m.h as f32), Seat { at: along * self.scale, ..Default::default() });
        let _ = self.touch.at(r.x, r.y, time);
    }
    /// Would something of this size show here, with the pointer there on the desktop?
    pub fn touches(&self, (w, h): (f32, f32), at: (i32, i32)) -> bool {
        // As it leans, it takes a little more.
        let (x, y, r) = (at.0 - self.m.x, at.1 - self.m.y, (w.max(h) * self.scale) as i32 + 40);
        x > -r && x < self.m.w + r && y > -r && y < self.m.h + r
    }
    /// Something of the stash hangs on the pointer. Screens next to each other show their part of it.
    pub fn hold(&mut self, motion: Motion, b: &Bitmap, size: (f32, f32), at: (i32, i32), lean: f32) -> Result<()> {
        let k = self.scale;
        if self.held.is_none() {
            if !self.touches(size, at) {
                return Ok(());
            }
            let (w, h) = ((size.0 * k).round(), (size.1 * k).round());
            // By its lower part, so that the place it goes to can be seen.
            let v = Held::new(&self.gfx, b, (w, h), (w / 2.0, h * 0.86), k, motion.follow())?;
            self.panels.Children()?.InsertAtTop(&v.root)?;
            self.held = Some(v);
            // Over windows that stay on top as well.
            self.raise();
        }
        let v = self.held.as_ref().unwrap();
        v.at((at.0 - self.m.x) as f32, (at.1 - self.m.y) as f32)?;
        v.lean(lean, motion.swing())
    }
    /// The button is up. What was held goes into the program below, or is gone at once.
    pub fn let_go(&mut self, motion: Motion, gently: bool) {
        let Some(v) = self.held.take() else { return };
        let time = if gently { motion.popover() } else { Duration::ZERO };
        if !time.is_zero() {
            let _ = v.leave(motion.retreat(), time);
        }
        self.fading_drags.push((v.root, Instant::now() + time));
    }
    pub fn end_flight(&mut self) -> bool {
        let Some(v) = self.shot_flight.take() else { return false };
        let _ = self.panels.Children().and_then(|c| c.Remove(&v));
        true
    }
    /// The picture of a screenshot flies from the pointer into the pill. Says when it is there; `None`
    /// if it cannot go.
    pub fn fly(&mut self, st: &State, motion: Motion, f: &Flight) -> Option<Duration> {
        if st.pill() != Pill::Shot {
            return None;
        }
        let (b, at) = (&f.picture, f.at);
        let time = motion.flight();
        let k = self.scale;
        let pill = self.surface(Slot::Bar(Island::Pill)).filter(|s| !time.is_zero() && self.side.shows(Island::Pill) && matches!(s.what, What::Island(_)))?.rect;
        let to = px(views::bar::shot_place(st)?.offset(pill.x, pill.y), k);
        // As large as the pointer can hold, and all of it on the screen.
        let w = (f.width * k).min(self.m.w as f32 / 3.0);
        let h = w * to.h / to.w;
        let on = |at: i32, size: f32, all: i32| (at as f32 - size / 2.0).clamp(12.0 * k, (all as f32 - size - 12.0 * k).max(12.0 * k));
        let from = rect(on(at.0 - self.m.x, w, self.m.w), on(at.1 - self.m.y, h, self.m.h), w, h);
        let v = smooth_compose::play::fly(&self.gfx, b, k, from, to, views::bar::SHOT_ROUND * k, f.fresh, time).ok()?;
        self.panels.Children().and_then(|c| c.InsertAtTop(&v)).ok()?;
        self.shot_flight = Some(v);
        Some(time)
    }
    /// Something has landed in an island: it gives way for a moment.
    pub fn land(&self, i: Island, motion: Motion) {
        if let Some(s) = self.surface(Slot::Bar(i)).filter(|_| !motion.reduced && self.side.shows(i)) {
            let _ = s.glass.press(true, None).and_then(|_| s.glass.press(false, motion.bounce()));
        }
    }
    /// For games: not even the thread at the edge stays.
    pub fn vanish(&self, gone: bool) {
        win::visible(self.input, !gone);
    }

    pub fn tick(&mut self, now: Instant) -> Option<Instant> {
        let mut next: Option<Instant> = None;
        let mut soon = |t: Option<Instant>| {
            if let Some(t) = t {
                next = Some(next.map_or(t, |n| n.min(t)));
            }
        };
        for s in self.bar.iter_mut().map(|b| &mut b.1).chain([&mut self.pop, &mut self.sheet, &mut self.menu, &mut self.tip, &mut self.cargo].into_iter().flatten()) {
            soon(s.tick(now));
        }
        self.leaving.retain_mut(|(s, c)| {
            let t = s.tick(now);
            soon(t);
            // A surface on its way out lives until its glass is hidden.
            let keep = s.glass.leaving();
            if !keep {
                let _ = match c {
                    Some(c) => self.bars.Children().and_then(|k| k.Remove(&c.visual)),
                    None => self.panels.Children().and_then(|k| k.Remove(&s.glass.root)),
                };
            }
            keep
        });
        let panels = &self.panels;
        self.fading_drags.retain(|(v, t)| {
            if now >= *t {
                let _ = panels.Children().and_then(|c| c.Remove(v));
            }
            now < *t
        });
        soon(self.fading_drags.iter().map(|f| f.1).min());
        if self.hide_at.is_some_and(|t| now >= t) {
            self.hide_at = None;
            win::visible(self.show, false);
        }
        soon(self.hide_at);
        next
    }
    pub fn raise(&self) {
        if self.side != Side::Gone {
            win::raise(self.show);
            win::raise(self.input);
        } else if !self.kept_off {
            win::raise(self.input);
        }
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        self.thumbs.clear();
        self.strip = None;
        crate::uia::forget(self.input);
        crate::drop::refuse(self.input);
        win::destroy(self.input);
        win::destroy(self.show);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_apps_stay_under_the_pointer() {
        let bar = |pill: f32| {
            let x = 500.0 - pill / 2.0;
            vec![(Island::Apps, rect(x - 208.0, 700.0, 200.0, 40.0)), (Island::Pill, rect(x, 700.0, pill, 40.0)), (Island::Status, rect(x + pill + 8.0, 700.0, 100.0, 40.0))]
        };
        let still = |mut v: Vec<(Island, Rect)>, w: f32, row: &dyn Fn(Island) -> bool| {
            keep_still(&mut v, Edge::Bottom, (w, 748.0), bar(100.0)[0].1.x, row);
            v
        };
        let v = still(bar(160.0), 1000.0, &|_| true);
        assert_eq!(v[0].1, bar(100.0)[0].1);
        assert!(v.windows(2).all(|p| p[1].1.x - p[0].1.right() == 8.0));
        // Not over the end of the screen, nor over what stands there.
        assert_eq!(still(bar(160.0), 700.0, &|_| true)[2].1.right(), 692.0);
        let end = |mut v: Vec<(Island, Rect)>| {
            v.push((Island::Tray, rect(700.0, 700.0, 200.0, 40.0)));
            v
        };
        assert_eq!(still(end(bar(160.0)), 1000.0, &|i| i != Island::Tray)[2].1.right(), 692.0);
    }
    #[test]
    fn floating_panels_leave_their_islands_in_place() {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        for floating in [false, true, false] {
            st.cfg.bar.floating_panels = floating;
            for what in [What::Start, What::Home, What::Clips, What::Code, What::Shot] {
                assert_eq!(grows_from(&st, &what), (!floating).then_some(Island::Pill));
            }
            assert_eq!(grows_from(&st, &What::Quick(Quick::Main)), (!floating).then_some(Island::Status));
            assert_eq!(grows_from(&st, &What::Widget(Island::Github)), None);
        }
        // An upright bar is too narrow to grow into a panel.
        st.cfg.bar.edge = Edge::Left;
        assert_eq!(grows_from(&st, &What::Start), None);
    }
    #[test]
    fn the_bar_leaves_only_when_nobody_needs_it() {
        let away = Scene { away: true, ..Default::default() };
        assert_eq!(Side::of(Scene { news: true, middle: true, ..Default::default() }), Side::Here);
        assert_eq!(Side::of(away), Side::Gone);
        assert_eq!(Side::of(Scene { revealed: true, ..away }), Side::Here);
        assert_eq!(Side::of(Scene { used: true, news: true, ..away }), Side::Here);
        assert_eq!(Side::of(Scene { news: true, middle: true, ..away }), Side::Pill);
        assert_eq!(Side::of(Scene { middle: true, ..away }), Side::Panel);
        assert!(Side::Pill.shows(Island::Pill) && !Side::Pill.shows(Island::Apps));
    }
}
