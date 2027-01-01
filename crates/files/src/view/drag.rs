//! Files that leave with the pointer, and files that come with it, from here or from another program.
use super::geom::Rect;
use super::{model, paint, Inner};
use crate::packed::Packed;
use crate::{drops, How};
use smooth_fs::{clip, icons, Entry, Location};
use smooth_kit::gdk::{self, DragAction};
use smooth_kit::gtk::{self, glib, graphene, prelude::*};
use smooth_kit::theme::pal;
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

/// So long over a folder, and it opens.
const SPRING: Duration = Duration::from_millis(900);
/// So near to the edge it begins to scroll.
const EDGE: f64 = 44.0;

#[derive(Default)]
pub struct Carry {
    /// Files of this view are on their way.
    pub out: Cell<bool>,
    /// Where something is held over the files.
    over: Cell<Option<(f64, f64)>>,
    /// Counts the folders it was over, for the one that opens.
    spring: Cell<u64>,
}

impl Inner {
    pub(super) fn connect_drags(self: &Rc<Self>) {
        for button in [gdk::BUTTON_PRIMARY, gdk::BUTTON_SECONDARY] {
            let out = gtk::DragSource::builder().button(button).actions(drops::EVERY).build();
            let me = self.me.clone();
            out.connect_prepare(move |_, _, _| {
                let me = me.upgrade()?;
                me.hands.press.get().filter(|p| p.on.is_some() && !p.band && p.button == button)?;
                if let Location::Archive { file, .. } = &*me.at.borrow() {
                    let inside: Vec<String> = me.taken().iter().filter_map(|i| i.e.inside.clone()).collect();
                    drops::begin_packed(file.clone(), inside.clone());
                    return Some(Packed::new(me.host.clone(), file.clone(), inside).upcast());
                }
                let files: Vec<PathBuf> = me.taken().iter().filter(|i| i.e.inside.is_none()).map(|i| i.e.path.clone()).collect();
                if files.is_empty() {
                    return None;
                }
                let data = clip::provider(&files);
                drops::begin(files, button == gdk::BUTTON_SECONDARY);
                Some(data)
            });
            let me = self.me.clone();
            out.connect_drag_begin(move |s, _| {
                let Some(me) = me.upgrade() else { return };
                me.carry.out.set(true);
                me.hands.press.set(None);
                me.hands.pointer.set(None);
                me.point_again();
                if let Some(p) = me.pile() {
                    s.set_icon(Some(&p), 20, 20);
                }
            });
            let me = self.me.clone();
            out.connect_drag_end(move |_, _, _| {
                drops::end();
                if let Some(me) = me.upgrade() {
                    me.carry.out.set(false);
                    me.over_end();
                    me.canvas.queue_draw();
                }
            });
            self.canvas.add_controller(out);
        }

        let to = drops::target(drops::kinds());
        macro_rules! over {
            () => {{
                let me = self.me.clone();
                move |_: &gtk::DropTargetAsync, d: &gdk::Drop, x, y| me.upgrade().map_or(DragAction::empty(), |me| me.over(d, x, y))
            }};
        }
        to.connect_drag_enter(over!());
        to.connect_drag_motion(over!());
        let me = self.me.clone();
        to.connect_drag_leave(move |_, _| me.upgrade().iter().for_each(|me| me.over_end()));
        let me = self.me.clone();
        to.connect_drop(move |_, d, x, y| me.upgrade().is_some_and(|me| me.dropped(d, x, y)));
        self.canvas.add_controller(to);
    }
    /// The pictures of what is dragged, one upon the other, and how many there are.
    fn pile(&self) -> Option<gdk::Paintable> {
        let all = self.taken();
        let scale = self.canvas.scale_factor();
        let s = gtk::Snapshot::new();
        let p = pal();
        let few: Vec<&Entry> = all.iter().take(3).map(|i| &*i.e).collect();
        for (k, e) in few.iter().enumerate().rev() {
            let d = 5.0 * k as f32;
            s.save();
            s.translate(&graphene::Point::new(6.0 + d, 6.0 + d));
            s.push_opacity([0.95, 0.7, 0.45][k]);
            icons::of(e, 48, scale).snapshot(&s, 48.0, 48.0);
            s.pop();
            s.restore();
        }
        if all.len() > 1 {
            let n = paint::line(&self.canvas, &all.len().to_string(), 12.0, -1.0, gtk::pango::EllipsizeMode::None);
            let (w, h) = n.pixel_size();
            let r = Rect::new(44.0, 2.0, f64::from(w).max(8.0) + 12.0, 20.0);
            paint::fill(&s, &r, p.accent, 10.0);
            paint::text(&s, &n, r.x + (r.w - f64::from(w)) / 2.0, r.y + (r.h - f64::from(h)) / 2.0, p.on_accent);
        }
        s.to_paintable(Some(&graphene::Size::new(92.0, 72.0)))
    }

    /// Where it would go from here: the folder under the pointer, otherwise the place itself.
    fn aim(&self, x: f64, y: f64) -> (Option<u64>, Option<PathBuf>) {
        let ours = drops::ours().unwrap_or_default();
        if let Some(i) = self.item_at(x, y) {
            let shown = self.shown.borrow();
            if let Some(i) = shown.items.get(i).filter(|i| matches!(i.e.place(), Some(Location::Folder(_))) && !i.e.broken && !ours.contains(&i.e.path)) {
                return (Some(i.id), Some(i.e.path.clone()));
            }
        }
        let at = self.at.borrow();
        (None, if matches!(*at, Location::Folder(_) | Location::Home) { at.folder().map(Path::to_path_buf) } else { None })
    }
    fn over(self: &Rc<Self>, d: &gdk::Drop, x: f64, y: f64) -> DragAction {
        self.carry.over.set(Some((x, y)));
        self.drift_from(x, y, EDGE);
        let (lit, dir) = self.aim(x, y);
        self.light(lit);
        let Some(dir) = dir else { return DragAction::empty() };
        drops::over(d, &Location::Folder(dir))
    }
    fn light(self: &Rc<Self>, id: Option<u64>) {
        if self.lit.replace(id) == id {
            return;
        }
        self.canvas.queue_draw();
        let n = self.carry.spring.get() + 1;
        self.carry.spring.set(n);
        let Some(id) = id else { return };
        let me = self.me.clone();
        glib::timeout_add_local_once(SPRING, move || {
            let Some(me) = me.upgrade().filter(|me| me.carry.spring.get() == n && me.lit.get() == Some(id)) else { return };
            let place = me.shown.borrow().find(id).and_then(|i| me.shown.borrow().items[i].e.place());
            if let Some(p) = place {
                me.host.go(p, How::Here);
            }
        });
    }
    /// The files moved under the pointer.
    pub(super) fn over_again(self: &Rc<Self>) {
        if let Some((x, y)) = self.carry.over.get() {
            self.light(self.aim(x, y).0);
        }
    }
    fn over_end(self: &Rc<Self>) {
        self.carry.over.set(None);
        self.drift_stop();
        self.light(None);
    }
    fn dropped(self: &Rc<Self>, d: &gdk::Drop, x: f64, y: f64) -> bool {
        let (_, dir) = self.aim(x, y);
        self.over_end();
        let Some(dir) = dir else { return false };
        let on: &gtk::Widget = self.root.upcast_ref();
        let at = graphene::Point::new(x as f32, y as f32);
        let at = self.canvas.compute_point(on, &at).unwrap_or(at);
        let me = self.me.clone();
        drops::take(d, on, (at.x().into(), at.y().into()), &self.host, Location::Folder(dir), move |from, to| {
            // Those that are new here are chosen when they come.
            let Some(me) = me.upgrade().filter(|me| me.at.borrow().folder() == Some(to)) else { return };
            let new = from.iter().filter_map(|p| p.file_name()).map(|n| to.join(n)).filter(|p| me.shown.borrow().find(model::id(p)).is_none()).collect::<Vec<_>>();
            if !new.is_empty() {
                me.expect(new);
            }
        })
    }
}
