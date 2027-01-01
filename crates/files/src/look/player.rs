//! Music and films. They begin to play once the card stands still, so the arrows go past a file without a sound of it.
use super::canvas::Canvas;
use super::{picture::fit, Body};
use gtk::prelude::*;
use smooth_kit::anim::Glide;
use smooth_kit::{fmt, gdk, glib, graphene, gsk, gtk, theme};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

/// The side of a cover or a film on the card.
const SIDE: f64 = 360.0;

pub struct Player {
    me: Weak<Player>,
    path: PathBuf,
    video: bool,
    stream: RefCell<Option<gtk::MediaFile>>,
    /// The surface the film was told of.
    on: RefCell<Option<gdk::Surface>>,
    left: gtk::Widget,
    icon: Option<gdk::Paintable>,
    bad: Cell<bool>,
    screen: Option<gtk::Picture>,
    /// Width and height in units of the interface.
    size: Cell<(f64, f64)>,
    resized: RefCell<Option<Box<dyn Fn()>>>,
    keys: gtk::Box,
    sign: Canvas,
    bar: Canvas,
    now: gtk::Label,
    whole: gtk::Label,
    /// 0 is two bars, 1 a triangle.
    shape: RefCell<Option<Glide>>,
    /// How far the knob still is from where it should be.
    lag: RefCell<Option<Glide>>,
    /// Where it was the last time the player said so.
    said: Cell<(f64, Instant)>,
    /// Held: the part of the whole the knob is at.
    held: Cell<Option<f64>>,
    sought: Cell<Instant>,
    hot: Cell<(bool, bool)>,
    clock: RefCell<Option<glib::SourceId>>,
    begin: RefCell<Option<glib::SourceId>>,
}

/// Until something else is seen of music that plays: the knob a quarter of a pixel on, or the next second.
fn pause(at: f64, long: f64, wide: f64) -> u64 {
    if long <= 0.0 {
        return 100;
    }
    let (step, second) = (long / (wide.max(1.0) * 4.0), 1.0 - at.fract());
    ((step.min(second) * 1000.0) as u64 + 1).clamp(15, 250)
}

/// Keeps a stream that has stopped for a moment. One that is freed while the player of GStreamer still starts it crashes on the
/// thread of that player.
fn quiet(s: gtk::MediaFile, tries: u32) {
    glib::timeout_add_local_once(Duration::from_millis(600), move || {
        if tries > 0 && !s.is_prepared() && s.error().is_none() {
            quiet(s, tries - 1);
        }
    });
}

impl Player {
    /// `icon` stands for music without a cover.
    pub fn new(path: PathBuf, video: bool, cover: Option<gdk::Texture>, icon: gtk::Widget, scale: i32) -> Rc<Player> {
        let k = f64::from(scale.max(1));
        let sign = icon.downcast_ref::<gtk::Image>().and_then(|i| i.paintable()).filter(|_| cover.is_none());
        let (left, screen, size): (gtk::Widget, _, _) = match &cover {
            Some(t) => {
                let p = gtk::Picture::builder().paintable(t).content_fit(gtk::ContentFit::Contain).can_shrink(true).overflow(gtk::Overflow::Hidden).build();
                p.add_css_class("own");
                let (w, h) = (f64::from(t.width()), f64::from(t.height()));
                // The cover of a film is as small as somebody made it; the film is not.
                let size = if video {
                    let by = SIDE / w.max(h).max(1.0);
                    (w * by, h * by)
                } else {
                    fit((w / k, h / k), (SIDE, SIDE))
                };
                (p.clone().upcast(), Some(p), size)
            }
            None if video => {
                let p = gtk::Picture::builder().content_fit(gtk::ContentFit::Contain).can_shrink(true).overflow(gtk::Overflow::Hidden).build();
                p.add_css_class("own");
                p.add_css_class("film");
                (p.clone().upcast(), Some(p), (SIDE, SIDE * 9.0 / 16.0))
            }
            None => (icon, None, (96.0, 96.0)),
        };
        let small = |x: f32| {
            let l = gtk::Label::builder().xalign(x).hexpand(true).build();
            l.add_css_class("dim");
            l.add_css_class("times");
            l
        };
        let me = Rc::new_cyclic(|me: &Weak<Player>| {
            let (a, b) = (me.clone(), me.clone());
            Player {
                me: me.clone(),
                path,
                video,
                stream: RefCell::default(),
                on: RefCell::default(),
                left,
                icon: sign,
                bad: Cell::new(false),
                screen: screen.filter(|_| video),
                size: Cell::new(size),
                resized: RefCell::default(),
                keys: gtk::Box::new(gtk::Orientation::Horizontal, 5),
                sign: Canvas::new(move |s, _, h| a.upgrade().iter().for_each(|p| p.paint_sign(s, h))),
                bar: Canvas::new(move |s, w, h| b.upgrade().iter().for_each(|p| p.paint_bar(s, w, h))),
                now: small(0.0),
                whole: small(1.0),
                shape: RefCell::default(),
                lag: RefCell::default(),
                said: Cell::new((0.0, Instant::now())),
                held: Cell::new(None),
                sought: Cell::new(Instant::now()),
                hot: Cell::default(),
                clock: RefCell::default(),
                begin: RefCell::default(),
            }
        });
        me.build();
        me
    }
    fn build(&self) {
        self.keys.add_css_class("keys");
        self.sign.set_size_request(20, 28);
        self.sign.set_valign(gtk::Align::Start);
        self.sign.set_margin_end(4);
        self.bar.set_size_request(-1, 22);
        self.bar.set_hexpand(true);
        self.bar.set_margin_top(3);
        let times = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        times.append(&self.now);
        times.append(&self.whole);
        let col = gtk::Box::builder().orientation(gtk::Orientation::Vertical).hexpand(true).build();
        col.append(&self.bar);
        col.append(&times);
        self.keys.append(&self.sign);
        self.keys.append(&col);
        let (a, b) = (self.sign.downgrade(), self.me.clone());
        self.shape.replace(Some(Glide::new(&self.sign, 0.0, move |_| a.upgrade().iter().for_each(|s| s.queue_draw()))));
        self.lag.replace(Some(Glide::new(&self.bar, 0.0, move |_| b.upgrade().iter().for_each(|p| p.show()))));
        for (i, w) in [&self.sign, &self.bar].into_iter().enumerate() {
            let over = gtk::EventControllerMotion::new();
            let hot = |on: bool| {
                let me = self.me.clone();
                move || {
                    if let Some(p) = me.upgrade() {
                        let mut h = p.hot.get();
                        *(if i == 0 { &mut h.0 } else { &mut h.1 }) = on;
                        p.hot.set(h);
                        p.sign.queue_draw();
                        p.bar.queue_draw();
                    }
                }
            };
            let (on, off) = (hot(true), hot(false));
            over.connect_enter(move |_, _, _| on());
            over.connect_leave(move |_| off());
            w.add_controller(over);
        }
        let mut press = vec![self.sign.clone().upcast::<gtk::Widget>()];
        press.extend(self.screen.clone().map(Cast::upcast));
        for w in press {
            let (click, me) = (gtk::GestureClick::new(), self.me.clone());
            click.connect_released(move |_, n, _, _| {
                if let Some(p) = me.upgrade().filter(|_| n == 1) {
                    p.toggle();
                }
            });
            w.add_controller(click);
        }
        let drag = gtk::GestureDrag::new();
        let me = self.me.clone();
        drag.connect_drag_begin(move |_, x, _| {
            if let Some(p) = me.upgrade() {
                p.hold(x);
            }
        });
        let me = self.me.clone();
        drag.connect_drag_update(move |g, x, _| {
            if let (Some(p), Some((from, _))) = (me.upgrade(), g.start_point()) {
                p.hold(from + x);
                // A film shows where it is; music would only crackle.
                if p.video && p.sought.get().elapsed().as_millis() > 90 {
                    p.seek(p.held.get().unwrap_or(0.0));
                }
            }
        });
        let me = self.me.clone();
        drag.connect_drag_end(move |_, _, _| {
            if let Some(p) = me.upgrade() {
                if let Some(to) = p.held.get() {
                    p.seek(to);
                    p.held.set(None);
                    p.beat();
                }
            }
        });
        self.bar.add_controller(drag);
        self.show();
    }
    fn hold(&self, x: f64) {
        self.held.set(Some((x / f64::from(self.bar.width().max(1))).clamp(0.0, 1.0)));
        self.show();
    }
    fn seek(&self, part: f64) {
        let Some(s) = self.stream.borrow().clone() else { return };
        let long = self.long();
        if long <= 0.0 || !s.is_seekable() {
            return;
        }
        let was = self.part();
        s.seek((part * long * 1e6) as i64);
        self.said.set((part * long, Instant::now()));
        self.sought.set(Instant::now());
        if let Some(l) = self.lag.borrow().as_ref().filter(|_| self.held.get().is_none()) {
            l.jump(was - part);
            l.to(0.0, 130);
        }
    }
    fn toggle(&self) {
        let Some(s) = self.stream.borrow().clone() else { return };
        if s.is_playing() {
            s.pause();
        } else {
            if s.is_ended() {
                s.seek(0);
                self.said.set((0.0, Instant::now()));
            }
            s.play();
        }
    }
    fn playing(&self) -> bool {
        self.stream.borrow().as_ref().is_some_and(|s| s.is_playing())
    }
    fn long(&self) -> f64 {
        self.stream.borrow().as_ref().map_or(0.0, |s| s.duration() as f64 / 1e6)
    }
    /// In seconds. Between two words of the player it goes on by the clock.
    fn at(&self) -> f64 {
        let (at, when) = self.said.get();
        if self.playing() && at > 0.0 {
            (at + when.elapsed().as_secs_f64()).min(self.long().max(at))
        } else {
            at
        }
    }
    /// Where the knob is, from 0 to 1.
    fn part(&self) -> f64 {
        let long = self.long();
        let goal = self.held.get().unwrap_or(if long > 0.0 { self.at() / long } else { 0.0 });
        (goal + self.lag.borrow().as_ref().map_or(0.0, Glide::value)).clamp(0.0, 1.0)
    }
    fn show(&self) {
        let long = self.long();
        let text = |l: &gtk::Label, s: String| {
            if l.text() != s {
                l.set_text(&s);
            }
        };
        text(&self.now, fmt::clock((self.part() * long) as u64));
        text(&self.whole, if long > 0.0 { fmt::clock(long as u64) } else { String::new() });
        self.bar.queue_draw();
    }
    /// Shows how far it is, and comes again when that is another place. At rest nothing runs.
    fn beat(&self) {
        if let Some(id) = self.clock.take() {
            id.remove();
        }
        self.show();
        if !self.playing() || !self.bar.is_mapped() {
            return;
        }
        let me = self.me.clone();
        let ms = pause(self.at(), self.long(), f64::from(self.bar.width() * self.bar.scale_factor()));
        self.clock.replace(Some(glib::timeout_add_local_once(Duration::from_millis(ms), move || {
            if let Some(p) = me.upgrade() {
                p.clock.take();
                p.beat();
            }
        })));
    }
    fn open(&self) {
        let s = gtk::MediaFile::for_filename(&self.path);
        let me = self.me.clone();
        s.connect_timestamp_notify(move |s| {
            if let Some(p) = me.upgrade() {
                let at = s.timestamp() as f64 / 1e6;
                // After a jump it still says the old place for a moment.
                if p.sought.get().elapsed().as_millis() > 250 || (p.said.get().0 - at).abs() < 1.0 {
                    p.said.set((at, Instant::now()));
                }
                p.picture(s);
            }
        });
        let me = self.me.clone();
        s.connect_playing_notify(move |s| {
            if let Some(p) = me.upgrade() {
                p.said.set((p.said.get().0, Instant::now()));
                if let Some(g) = &*p.shape.borrow() {
                    g.to(if s.is_playing() { 0.0 } else { 1.0 }, 140);
                }
                p.beat();
            }
        });
        let me = self.me.clone();
        s.connect_prepared_notify(move |s| {
            if let Some(p) = me.upgrade().filter(|_| s.is_prepared()) {
                let (w, h) = (f64::from(s.intrinsic_width()), f64::from(s.intrinsic_height()));
                if p.video && w > 0.0 && h > 0.0 {
                    let by = SIDE / w.max(h);
                    let size = ((w * by).round(), (h * by).round());
                    let was = p.size.replace(size);
                    if (was.0 - size.0).abs() > 2.0 || (was.1 - size.1).abs() > 2.0 {
                        p.resized.borrow().iter().for_each(|f| f());
                    }
                }
                p.beat();
            }
        });
        let me = self.me.clone();
        s.connect_error_notify(move |_| {
            if let Some(p) = me.upgrade() {
                // There is nothing to play: what is known of the file stays.
                p.bad.set(true);
                p.keys.set_visible(false);
                if let Some((s, icon)) = p.screen.as_ref().zip(p.icon.as_ref()) {
                    s.remove_css_class("film");
                    s.set_paintable(Some(icon));
                    p.size.set((96.0, 96.0));
                }
                p.resized.borrow().iter().for_each(|f| f());
            }
        });
        // The film needs to know where it is shown before it makes a picture.
        if let Some(surface) = self.screen.as_ref().and_then(|p| p.native()).and_then(|n| n.surface()) {
            s.realize(&surface);
            self.on.replace(Some(surface));
        }
        self.stream.replace(Some(s.clone()));
        s.play();
    }
    /// The first picture of a film takes the place of its cover: before that it would be black.
    fn picture(&self, s: &gtk::MediaFile) {
        if let Some(p) = self.screen.as_ref().filter(|p| s.has_video() && p.paintable().as_ref() != Some(s.upcast_ref())) {
            p.set_paintable(Some(s));
        }
    }
    fn paint_sign(&self, s: &gtk::Snapshot, h: f64) {
        // Two bars that become the halves of a triangle. The rim of 1 makes their corners round.
        const BARS: [[(f64, f64); 4]; 2] = [[(-3.5, -5.0), (-2.0, -5.0), (-2.0, 5.0), (-3.5, 5.0)], [(2.0, -5.0), (3.5, -5.0), (3.5, 5.0), (2.0, 5.0)]];
        const PLAY: [[(f64, f64); 4]; 2] = [[(-3.0, -4.8), (0.8, -2.4), (0.8, 2.4), (-3.0, 4.8)], [(0.8, -2.4), (4.6, 0.0), (4.6, 0.0), (0.8, 2.4)]];
        let (t, big) = (self.shape.borrow().as_ref().map_or(0.0, Glide::value), if self.hot.get().0 { 1.1 } else { 1.0 });
        let ink = theme::rgba(theme::pal().text);
        for (a, b) in BARS.iter().zip(&PLAY) {
            let p = gsk::PathBuilder::new();
            for (i, (a, b)) in a.iter().zip(b).enumerate() {
                let (x, y) = ((6.0 + (a.0 + (b.0 - a.0) * t) * big) as f32, (h / 2.0 + (a.1 + (b.1 - a.1) * t) * big) as f32);
                if i == 0 {
                    p.move_to(x, y)
                } else {
                    p.line_to(x, y)
                }
            }
            p.close();
            let p = p.to_path();
            s.append_fill(&p, gsk::FillRule::Winding, &ink);
            let rim = gsk::Stroke::new(1.0);
            rim.set_line_join(gsk::LineJoin::Round);
            s.append_stroke(&p, &rim, &ink);
        }
    }
    fn paint_bar(&self, s: &gtk::Snapshot, w: f64, h: f64) {
        let p = theme::pal();
        let fill = |x: f64, y: f64, w: f64, h: f64, c| {
            let r = graphene::Rect::new(x as f32, y as f32, w as f32, h as f32);
            s.push_rounded_clip(&gsk::RoundedRect::from_rect(r, (h / 2.0) as f32));
            s.append_color(&theme::rgba(c), &r);
            s.pop();
        };
        let part = self.part();
        fill(0.0, h / 2.0 - 1.5, w, 3.0, p.text.alpha(0.18));
        fill(0.0, h / 2.0 - 1.5, w * part, 3.0, p.text);
        let r = if self.hot.get().1 || self.held.get().is_some() { 5.0 } else { 4.0 };
        fill((w * part).clamp(r, (w - r).max(r)) - r, h / 2.0 - r, r * 2.0, r * 2.0, p.text);
    }
}
impl Body for Player {
    fn widget(&self) -> gtk::Widget {
        self.left.clone()
    }
    fn size(&self, most: (f64, f64)) -> (f64, f64) {
        fit(self.size.get(), (most.0, most.1 * 0.6))
    }
    fn whole(&self, most: (f64, f64)) -> (f64, f64) {
        if self.video {
            most
        } else {
            self.size(most)
        }
    }
    fn full(&self) -> bool {
        self.video && !self.bad.get()
    }
    fn under(&self) -> Option<gtk::Widget> {
        Some(self.keys.clone().upcast())
    }
    fn on_size(&self, f: Box<dyn Fn()>) {
        self.resized.replace(Some(f));
    }
    fn start(&self) {
        if self.stream.borrow().is_some() || self.begin.borrow().is_some() {
            return;
        }
        let me = self.me.clone();
        self.begin.replace(Some(glib::timeout_add_local_once(Duration::from_millis(220), move || {
            if let Some(p) = me.upgrade() {
                p.begin.take();
                p.open();
            }
        })));
    }
    fn stop(&self) {
        for id in [self.clock.take(), self.begin.take()].into_iter().flatten() {
            id.remove();
        }
        let Some(s) = self.stream.take() else { return };
        s.pause();
        if let Some(p) = &self.screen {
            p.set_paintable(gdk::Paintable::NONE);
        }
        if let Some(on) = self.on.take() {
            s.unrealize(&on);
        }
        quiet(s, 8);
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_painted_only_when_something_changes() {
        assert_eq!((pause(0.0, 0.0, 400.0), pause(0.0, 160.0, 400.0), pause(0.0, 1.0, 400.0), pause(5.0, 36000.0, 400.0)), (100, 101, 15, 250));
        assert!(pause(5.98, 1600.0, 400.0) < 25);
    }
}
