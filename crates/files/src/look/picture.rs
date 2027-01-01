//! A picture that can be zoomed, moved and turned. It never leaves its frame.
use super::canvas::Canvas;
use super::Body;
use gtk::prelude::*;
use smooth_fs::preview::{self, Preview};
use smooth_fs::{Cancel, Entry};
use smooth_kit::anim::Glide;
use smooth_kit::{gdk, glib, graphene, gsk, gtk, task};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

/// More pixels than this on a side are never asked for, however large the picture is.
const MOST: u32 = 8192;

/// Where the picture is in its frame. All in units of the interface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    /// 1 fits into the frame.
    pub zoom: f64,
    /// Its middle, from the middle of the frame.
    pub x: f64,
    pub y: f64,
}
impl Spot {
    const FIT: Spot = Spot { zoom: 1.0, x: 0.0, y: 0.0 };
    /// `by` times as large, with the point of the picture that is at `at` staying there.
    fn zoomed(self, to: f64, at: (f64, f64)) -> Spot {
        let by = to / self.zoom;
        Spot { zoom: to, x: at.0 - (at.0 - self.x) * by, y: at.1 - (at.1 - self.y) * by }
    }
    /// No gap between the picture and the frame on one side while it goes beyond it on the other.
    fn held(self, fit: (f64, f64), frame: (f64, f64)) -> Spot {
        let room = |size: f64, frame: f64| ((size * self.zoom - frame) / 2.0).max(0.0);
        let (w, h) = (room(fit.0, frame.0), room(fit.1, frame.1));
        Spot { x: self.x.clamp(-w, w), y: self.y.clamp(-h, h), ..self }
    }
}
/// The size of something of `w` × `h` in a frame. It is never made larger than it is.
pub fn fit((w, h): (f64, f64), (fw, fh): (f64, f64)) -> (f64, f64) {
    let by = (fw / w.max(1.0)).min(fh / h.max(1.0)).min(1.0);
    (w * by, h * by)
}

pub struct Picture {
    me: Weak<Picture>,
    area: Canvas,
    frames: RefCell<Vec<(gdk::Texture, u32)>>,
    at: Cell<usize>,
    clock: RefCell<Option<glib::SourceId>>,
    /// What it really has, and how many of its pixels one unit of the interface is.
    real: (f64, f64),
    file: Option<Entry>,
    sharper: RefCell<Option<Cancel>>,
    spot: Cell<Spot>,
    /// Where it was and where it goes: `glide` runs from 0 to 1 between them.
    from: Cell<Spot>,
    to: Cell<Spot>,
    glide: RefCell<Option<Glide>>,
    /// Quarter turns.
    turns: Cell<i32>,
    angle: RefCell<Option<Glide>>,
    pointer: Cell<(f64, f64)>,
}
impl Picture {
    pub fn new(what: &Preview, file: &Entry) -> Option<Rc<Picture>> {
        let (frames, real) = match what {
            Preview::Picture { pixels, w, h } => (vec![(pixels.clone(), 0)], (*w, *h)),
            Preview::Moving(all) => {
                let t = &all.first()?.0;
                (all.clone(), (t.width() as u32, t.height() as u32))
            }
            _ => return None,
        };
        let me = Rc::new_cyclic(|me: &Weak<Picture>| {
            let paint = me.clone();
            Picture {
                me: me.clone(),
                area: Canvas::new(move |s, w, h| {
                    if let Some(p) = paint.upgrade() {
                        p.paint(s, w, h)
                    }
                }),
                frames: RefCell::new(frames),
                at: Cell::new(0),
                clock: RefCell::default(),
                real: (f64::from(real.0.max(1)), f64::from(real.1.max(1))),
                file: matches!(what, Preview::Picture { .. }).then(|| file.clone()),
                sharper: RefCell::default(),
                spot: Cell::new(Spot::FIT),
                from: Cell::new(Spot::FIT),
                to: Cell::new(Spot::FIT),
                glide: RefCell::default(),
                turns: Cell::new(0),
                angle: RefCell::default(),
                pointer: Cell::default(),
            }
        });
        let weak = me.me.clone();
        me.glide.replace(Some(Glide::new(&me.area, 1.0, move |t| {
            if let Some(p) = weak.upgrade() {
                let (a, b) = (p.from.get(), p.to.get());
                let mix = |a: f64, b: f64| a + (b - a) * t;
                p.spot.set(Spot { zoom: mix(a.zoom, b.zoom), x: mix(a.x, b.x), y: mix(a.y, b.y) });
                p.area.queue_draw();
            }
        })));
        let weak = me.me.clone();
        me.angle.replace(Some(Glide::new(&me.area, 0.0, move |_| {
            if let Some(p) = weak.upgrade() {
                p.area.queue_draw();
            }
        })));
        me.listen();
        me.next();
        Some(me)
    }
    fn angle(&self) -> f64 {
        self.angle.borrow().as_ref().map_or(0.0, Glide::value)
    }
    fn paint(&self, s: &gtk::Snapshot, w: f64, h: f64) {
        let frames = self.frames.borrow();
        let Some((t, _)) = frames.get(self.at.get()) else { return };
        // While it turns, the size goes along.
        let side = (self.angle().to_radians().sin().abs()).clamp(0.0, 1.0);
        let (a, b) = (fit(self.units(), (w, h)), fit(self.units(), (h, w)));
        let size = (a.0 + (b.0 - a.0) * side, a.1 + (b.1 - a.1) * side);
        let p = self.spot.get();
        let (pw, ph) = (size.0 * p.zoom, size.1 * p.zoom);
        let scale = f64::from(self.area.scale_factor());
        let filter = if pw * scale >= self.real.0 * 3.0 {
            gsk::ScalingFilter::Nearest
        } else if pw * scale < f64::from(t.width()) * 0.9 {
            gsk::ScalingFilter::Trilinear
        } else {
            gsk::ScalingFilter::Linear
        };
        s.save();
        s.translate(&graphene::Point::new((w / 2.0 + p.x) as f32, (h / 2.0 + p.y) as f32));
        s.rotate(self.angle() as f32);
        s.append_scaled_texture(t, filter, &graphene::Rect::new((-pw / 2.0) as f32, (-ph / 2.0) as f32, pw as f32, ph as f32));
        s.restore();
    }
    /// How large it is where one of its pixels is one of the screen.
    fn units(&self) -> (f64, f64) {
        let k = f64::from(self.area.scale_factor().max(1));
        (self.real.0 / k, self.real.1 / k)
    }
    fn lies(&self) -> bool {
        self.turns.get() % 2 != 0
    }
    /// Without zoom and as it is turned now.
    fn fitted(&self) -> (f64, f64) {
        let frame = (f64::from(self.area.width()), f64::from(self.area.height()));
        let (w, h) = self.units();
        fit(if self.lies() { (h, w) } else { (w, h) }, frame)
    }
    fn most(&self) -> f64 {
        // Until one pixel of it is 16 units wide, and at least eight times as large as it fits.
        let (w, _) = self.fitted();
        let (real, tall) = self.units();
        ((if self.lies() { tall } else { real }) * 16.0 / w.max(1.0)).max(8.0)
    }
    fn go(&self, to: Spot, ms: u32) {
        let frame = (f64::from(self.area.width()), f64::from(self.area.height()));
        let to = to.held(self.fitted(), frame);
        let glide = self.glide.borrow();
        let Some(g) = &*glide else { return };
        self.from.set(self.spot.get());
        self.to.set(to);
        g.jump(0.0);
        g.to(1.0, ms);
        self.area.set_cursor_from_name((to.zoom > 1.001).then_some("grab"));
        self.sharpen(to.zoom);
    }
    /// `at`: the point that stays, from the middle. `None` is the middle of what is seen.
    fn zoom(&self, by: f64, at: Option<(f64, f64)>, ms: u32) {
        let now = self.to.get();
        let to = (now.zoom * by).clamp(1.0, self.most());
        let near = if (to - 1.0).abs() < 0.02 { Spot::FIT } else { now.zoomed(to, at.unwrap_or((0.0, 0.0))) };
        self.go(near, ms);
    }
    /// Between all of it and one pixel for one pixel.
    fn toggle(&self, at: (f64, f64)) {
        let whole = self.units().0.max(1.0) / {
            let f = self.fitted();
            if self.lies() {
                f.1
            } else {
                f.0
            }
        }
        .max(1.0);
        let to = if self.to.get().zoom > 1.001 { 1.0 } else { whole.clamp(2.0, self.most()) };
        self.zoom(to / self.to.get().zoom, Some(at), 180);
    }
    /// A large picture is read again with more of its pixels once they can be seen.
    fn sharpen(&self, zoom: f64) {
        let Some(e) = self.file.clone() else { return };
        let has = self.frames.borrow().first().map_or(0, |(t, _)| t.width().max(t.height()) as u32);
        let real = self.real.0.max(self.real.1) as u32;
        let (w, h) = self.fitted();
        let shown = w.max(h) * zoom * f64::from(self.area.scale_factor());
        if has >= real.min(MOST) || shown <= f64::from(has) * 1.05 || self.sharper.borrow().is_some() {
            return;
        }
        let stop = Cancel::default();
        self.sharper.replace(Some(stop.clone()));
        let me = self.me.clone();
        task::spawn(async move {
            let its = stop.clone();
            let got = task::background(move || preview::load(&e, real.min(MOST), &its)).await;
            if let (Some(me), Ok(Preview::Picture { pixels, .. }), false) = (me.upgrade(), got, stop.is()) {
                me.frames.replace(vec![(pixels, 0)]);
                me.area.queue_draw();
            }
        });
    }
    fn next(&self) {
        let frames = self.frames.borrow();
        if frames.len() < 2 {
            return;
        }
        // As browsers do: what asks for no time at all gets a tenth of a second.
        let ms = frames.get(self.at.get()).map_or(100, |f| if f.1 < 20 { 100 } else { f.1 });
        let me = self.me.clone();
        let id = glib::timeout_add_local_once(std::time::Duration::from_millis(ms.into()), move || {
            if let Some(p) = me.upgrade() {
                p.clock.take();
                // It stands still while nobody sees it.
                if p.area.is_mapped() {
                    p.at.set((p.at.get() + 1) % p.frames.borrow().len().max(1));
                    p.area.queue_draw();
                }
                p.next();
            }
        });
        self.clock.replace(Some(id));
    }
    fn middle(&self, x: f64, y: f64) -> (f64, f64) {
        (x - f64::from(self.area.width()) / 2.0, y - f64::from(self.area.height()) / 2.0)
    }
    fn listen(&self) {
        let me = self.me.clone();
        let over = gtk::EventControllerMotion::new();
        over.connect_motion(move |_, x, y| {
            if let Some(p) = me.upgrade() {
                p.pointer.set((x, y));
            }
        });
        self.area.add_controller(over);
        let me = self.me.clone();
        let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        wheel.connect_scroll(move |c, _, dy| {
            if let Some(p) = me.upgrade() {
                let (x, y) = p.pointer.get();
                // A touchpad says how many pixels it is, a wheel how many clicks.
                let (by, ms) = if c.unit() == gdk::ScrollUnit::Surface { (0.994f64.powf(dy), 0) } else { (0.8f64.powf(dy), 110) };
                p.zoom(by, Some(p.middle(x, y)), ms);
            }
            glib::Propagation::Stop
        });
        self.area.add_controller(wheel);
        let pinch = gtk::GestureZoom::new();
        let (me, last) = (self.me.clone(), Cell::new(1.0));
        pinch.connect_scale_changed(move |g, s| {
            if let Some(p) = me.upgrade() {
                let by = if g.is_active() && s > 0.0 { s / last.get() } else { 1.0 };
                last.set(if s > 0.0 { s } else { 1.0 });
                let at = g.bounding_box_center().map(|c| p.middle(c.0, c.1));
                if (0.5..2.0).contains(&by) {
                    p.zoom(by, at, 0);
                }
            }
        });
        self.area.add_controller(pinch);
        let drag = gtk::GestureDrag::new();
        let began = Rc::new(Cell::new(Spot::FIT));
        let (me, b) = (self.me.clone(), began.clone());
        drag.connect_drag_begin(move |_, _, _| {
            if let Some(p) = me.upgrade() {
                b.set(p.to.get());
                if p.to.get().zoom > 1.001 {
                    p.area.set_cursor_from_name(Some("grabbing"));
                }
            }
        });
        let (me, b) = (self.me.clone(), began);
        drag.connect_drag_update(move |_, x, y| {
            if let Some(p) = me.upgrade().filter(|p| p.to.get().zoom > 1.001) {
                let s = b.get();
                p.go(Spot { x: s.x + x, y: s.y + y, ..p.to.get() }, 0);
                p.area.set_cursor_from_name(Some("grabbing"));
            }
        });
        let me = self.me.clone();
        drag.connect_drag_end(move |_, _, _| {
            if let Some(p) = me.upgrade() {
                p.area.set_cursor_from_name((p.to.get().zoom > 1.001).then_some("grab"));
            }
        });
        self.area.add_controller(drag);
        let me = self.me.clone();
        let click = gtk::GestureClick::new();
        click.connect_pressed(move |_, n, x, y| {
            if let Some(p) = me.upgrade().filter(|_| n == 2) {
                p.toggle(p.middle(x, y));
            }
        });
        self.area.add_controller(click);
    }
}
impl Body for Picture {
    fn widget(&self) -> gtk::Widget {
        self.area.clone().upcast()
    }
    fn size(&self, most: (f64, f64)) -> (f64, f64) {
        let (w, h) = self.units();
        fit(if self.lies() { (h, w) } else { (w, h) }, most)
    }
    fn whole(&self, most: (f64, f64)) -> (f64, f64) {
        most
    }
    fn large(&self) -> bool {
        true
    }
    fn full(&self) -> bool {
        true
    }
    fn turns(&self) -> bool {
        true
    }
    fn turn(&self, by: i32) {
        self.turns.set(self.turns.get() + by);
        self.go(Spot::FIT, 0);
        if let Some(a) = &*self.angle.borrow() {
            a.to(f64::from(self.turns.get()) * 90.0, 200);
        }
    }
    fn key(&self, k: gdk::Key) -> bool {
        match k {
            gdk::Key::plus | gdk::Key::equal | gdk::Key::KP_Add => self.zoom(1.4, None, 140),
            gdk::Key::minus | gdk::Key::KP_Subtract => self.zoom(1.0 / 1.4, None, 140),
            gdk::Key::_0 | gdk::Key::KP_0 => self.go(Spot::FIT, 180),
            gdk::Key::_1 | gdk::Key::KP_1 => self.toggle((0.0, 0.0)),
            _ => return false,
        }
        true
    }
    /// Another frame around it: back to all of it.
    fn framed(&self) {
        if let Some(g) = &*self.glide.borrow() {
            self.from.set(Spot::FIT);
            self.to.set(Spot::FIT);
            g.jump(1.0);
        }
        self.area.set_cursor_from_name(None);
    }
    fn stop(&self) {
        if let Some(id) = self.clock.take() {
            id.remove();
        }
        if let Some(s) = self.sharper.take() {
            s.cancel();
        }
    }
}
impl Drop for Picture {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_fits_and_is_never_made_larger() {
        assert_eq!(fit((4000.0, 2000.0), (1000.0, 900.0)), (1000.0, 500.0));
        assert_eq!(fit((16.0, 16.0), (1000.0, 900.0)), (16.0, 16.0));
        assert_eq!(fit((0.0, 0.0), (100.0, 100.0)), (0.0, 0.0));
    }
    #[test]
    fn the_point_under_the_pointer_stays() {
        let (at, s) = ((120.0, -40.0), Spot { zoom: 2.0, x: 30.0, y: 10.0 });
        let on = |s: Spot| ((at.0 - s.x) / s.zoom, (at.1 - s.y) / s.zoom);
        let to = s.zoomed(5.0, at);
        assert!((on(s).0 - on(to).0).abs() < 1e-9 && (on(s).1 - on(to).1).abs() < 1e-9);
    }
    #[test]
    fn it_cannot_be_moved_out_of_its_frame() {
        let held = |zoom, x, y| Spot { zoom, x, y }.held((400.0, 200.0), (400.0, 300.0));
        assert_eq!(held(1.0, 50.0, -50.0), Spot::FIT);
        assert_eq!(held(2.0, 900.0, 900.0), Spot { zoom: 2.0, x: 200.0, y: 50.0 });
        assert_eq!(held(2.0, -10.0, 0.0).x, -10.0);
    }
}
