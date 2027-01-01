//! The pages of a document, one below the other. Only those near to what is seen are in memory.
use super::canvas::Canvas;
use super::Body;
use gtk::prelude::*;
use smooth_fs::{preview, Cancel, Entry};
use smooth_kit::{gdk, glib, graphene, gsk, gtk, task};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

const GAP: f64 = 12.0;

/// Where the pages are from top to bottom. Each is as high as its picture says, or as the first one until that is there.
#[derive(Default)]
struct Column {
    /// Height by width.
    ratio: Vec<f64>,
}
impl Column {
    fn height(&self, wide: f64) -> f64 {
        self.ratio.iter().map(|r| r * wide + GAP).sum::<f64>() - GAP
    }
    /// Those between `top` and `bottom`, each with where it begins.
    fn between(&self, wide: f64, top: f64, bottom: f64) -> Vec<(usize, f64)> {
        let mut y = 0.0;
        let mut all = vec![];
        for (i, r) in self.ratio.iter().enumerate() {
            let h = r * wide;
            if y > bottom {
                break;
            }
            if y + h >= top {
                all.push((i, y));
            }
            y += h + GAP;
        }
        all
    }
}

pub struct Pages {
    me: Weak<Pages>,
    root: gtk::ScrolledWindow,
    area: Canvas,
    file: Entry,
    column: RefCell<Column>,
    /// A page with how wide its picture is in pixels.
    there: RefCell<HashMap<usize, (gdk::Texture, u32)>>,
    reading: RefCell<Option<(usize, Cancel)>>,
    bad: RefCell<Vec<usize>>,
    wide: Cell<f64>,
    gone: Cell<bool>,
}
impl Pages {
    pub fn new(file: Entry, first: &[gdk::Texture], all: usize) -> Option<Rc<Pages>> {
        let ratio = |t: &gdk::Texture| f64::from(t.height()) / f64::from(t.width().max(1));
        let usual = ratio(first.first()?);
        let ratios = (0..all.max(first.len())).map(|i| first.get(i).map_or(usual, ratio)).collect();
        let me = Rc::new_cyclic(|me: &Weak<Pages>| {
            let paint = me.clone();
            let area = Canvas::new(move |s, w, _| {
                if let Some(p) = paint.upgrade() {
                    p.paint(s, w)
                }
            });
            area.set_hexpand(true);
            Pages {
                me: me.clone(),
                root: gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).child(&area).build(),
                area,
                file,
                column: RefCell::new(Column { ratio: ratios }),
                there: RefCell::new(first.iter().enumerate().map(|(i, t)| (i, (t.clone(), t.width() as u32))).collect()),
                reading: RefCell::default(),
                bad: RefCell::default(),
                wide: Cell::new(0.0),
                gone: Cell::new(false),
            }
        });
        let seen = |p: &Weak<Pages>| {
            if let Some(p) = p.upgrade() {
                p.area.queue_draw();
                p.need();
            }
        };
        let weak = me.me.clone();
        me.root.vadjustment().connect_value_changed(move |_| seen(&weak));
        let weak = me.me.clone();
        me.root.vadjustment().connect_page_size_notify(move |_| seen(&weak));
        Some(me)
    }
    fn paint(&self, s: &gtk::Snapshot, w: f64) {
        if (w - self.wide.get()).abs() > 0.5 {
            // Not while it is being painted.
            let me = self.me.clone();
            glib::idle_add_local_once(move || {
                if let Some(p) = me.upgrade() {
                    p.measure(w)
                }
            });
        }
        let a = self.root.vadjustment();
        let paper = gdk::RGBA::WHITE;
        for (i, y) in self.column.borrow().between(w, a.value(), a.value() + a.page_size()) {
            let r = graphene::Rect::new(0.0, y as f32, w as f32, (self.column.borrow().ratio[i] * w) as f32);
            s.push_rounded_clip(&gsk::RoundedRect::from_rect(r, 4.0));
            s.append_color(&paper, &r);
            if let Some((t, _)) = self.there.borrow().get(&i) {
                s.append_scaled_texture(t, gsk::ScalingFilter::Trilinear, &r);
            }
            s.pop();
        }
    }
    /// As high as all its pages. What is seen stays where it is.
    fn measure(&self, w: f64) {
        let a = self.root.vadjustment();
        let was = self.column.borrow().height(self.wide.get());
        self.wide.set(w);
        let now = self.column.borrow().height(w);
        let part = if was > 0.0 { a.value() / was } else { 0.0 };
        self.area.set_size_request(-1, now.ceil() as i32);
        if part > 0.0 {
            a.set_upper(now);
            a.set_value(part * now);
        }
        self.need();
    }
    /// Reads the page that is missing the most, one at a time, and forgets those far away.
    fn need(&self) {
        let (a, w) = (self.root.vadjustment(), self.wide.get());
        if w < 1.0 || self.gone.get() {
            return;
        }
        let (top, page) = (a.value(), a.page_size().max(1.0));
        let pixels = (w * f64::from(self.area.scale_factor())).round().clamp(64.0, 4000.0) as u32;
        let column = self.column.borrow();
        let seen = column.between(w, top, top + page);
        let near = column.between(w, top - page, top + page * 2.0);
        drop(column);
        self.there.borrow_mut().retain(|i, _| near.iter().any(|n| n.0 == *i));
        let missing = |i: &usize| !self.bad.borrow().contains(i) && self.there.borrow().get(i).is_none_or(|t| t.1 < pixels * 9 / 10);
        let Some(next) = seen.iter().chain(&near).map(|n| n.0).find(missing) else { return };
        if let Some((at, stop)) = &*self.reading.borrow() {
            if *at == next || seen.iter().any(|s| s.0 == *at) {
                return;
            }
            stop.cancel();
        }
        let stop = Cancel::default();
        self.reading.replace(Some((next, stop.clone())));
        let (me, file) = (self.me.clone(), self.file.clone());
        let side = (f64::from(pixels) * self.column.borrow().ratio[next].max(1.0)).ceil() as u32;
        task::spawn(async move {
            let its = stop.clone();
            let got = task::background(move || preview::page(&file, next + 1, side, &its)).await.ok().flatten();
            let Some(me) = me.upgrade().filter(|_| !stop.is()) else { return };
            me.reading.take();
            match got {
                Some(t) => {
                    let ratio = f64::from(t.height()) / f64::from(t.width().max(1));
                    me.there.borrow_mut().insert(next, (t, pixels));
                    let other = (me.column.borrow().ratio[next] - ratio).abs() > 0.002;
                    if other {
                        me.column.borrow_mut().ratio[next] = ratio;
                        me.area.set_size_request(-1, me.column.borrow().height(me.wide.get()).ceil() as i32);
                    }
                    me.area.queue_draw();
                }
                None => me.bad.borrow_mut().push(next),
            }
            me.need();
        });
    }
}
impl Body for Pages {
    fn widget(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }
    /// As high as there is room, and as wide as a page is then. A slide is as wide as there is room.
    fn size(&self, (w, h): (f64, f64)) -> (f64, f64) {
        let ratio = self.column.borrow().ratio[0].max(0.05);
        let wide = (h / ratio).max(h * 0.8).min(w).min(1100.0);
        // One page alone is there as a whole.
        let wide = if self.column.borrow().ratio.len() == 1 { wide.min(h / ratio) } else { wide };
        (wide, h.min(self.column.borrow().height(wide)))
    }
    fn whole(&self, (w, h): (f64, f64)) -> (f64, f64) {
        (self.size((w, h)).0, h)
    }
    fn large(&self) -> bool {
        true
    }
    fn full(&self) -> bool {
        true
    }
    fn key(&self, k: gdk::Key) -> bool {
        super::scroll_key(&self.root.vadjustment(), k)
    }
    fn stop(&self) {
        self.gone.set(true);
        if let Some((_, s)) = self.reading.take() {
            s.cancel();
        }
    }
}
impl Drop for Pages {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_seen_is_painted() {
        let c = Column { ratio: vec![1.0, 2.0, 1.0] };
        assert_eq!(c.height(100.0), 424.0);
        assert_eq!(c.between(100.0, 0.0, 90.0), [(0, 0.0)]);
        assert_eq!(c.between(100.0, 105.0, 320.0), [(1, 112.0), (2, 324.0)][..1]);
        assert_eq!(c.between(100.0, 300.0, 900.0), [(1, 112.0), (2, 324.0)]);
        assert_eq!(c.between(100.0, -500.0, -1.0), []);
    }
}
