//! A bigger picture beside the pointer while it rests on a picture or a film.
use super::pop::Pop;
use gtk::prelude::*;
use smooth_fs::{prefs, thumbs, Entry};
use smooth_kit::{gdk, glib, graphene, gtk};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::time::Duration;

const SIZE: u32 = 400;
const GAP: i32 = 20;
/// For its shadow. It ends before the pointer, which would leave the file otherwise.
const ROOM: i32 = 18;
/// So long the pointer has to rest.
const REST: Duration = Duration::from_millis(400);

struct Hover {
    on: glib::WeakRef<gtk::Widget>,
    at: Box<dyn Fn(f64, f64) -> Option<Entry>>,
    /// The file whose picture is there or on its way.
    of: RefCell<Option<PathBuf>>,
    pop: RefCell<Option<Rc<Pop>>>,
    wait: RefCell<Option<thumbs::Wait>>,
    rest: RefCell<Option<glib::SourceId>>,
    pointer: Cell<(f64, f64)>,
}
/// Whether a picture of it would show more than its name does.
fn worth(e: &Entry) -> bool {
    !e.folder && !e.broken && (e.mime.starts_with("image/") || e.mime.starts_with("video/")) && thumbs::possible(e)
}

impl Hover {
    fn window(&self) -> Option<gtk::Window> {
        self.on.upgrade()?.root().and_downcast()
    }
    fn hide(&self) {
        if let Some(id) = self.rest.take() {
            id.remove();
        }
        self.wait.take();
        self.of.take();
        if let Some(p) = self.pop.take() {
            // It holds itself until it is gone.
            let its = p.clone();
            p.close(move || drop(its));
        }
    }
    fn moved(self: &Rc<Hover>, x: f64, y: f64) {
        if self.pointer.replace((x, y)) == (x, y) {
            return;
        }
        let there = self.of.borrow().is_some();
        if there {
            if (self.at)(x, y).map(|e| e.path) == *self.of.borrow() {
                return self.follow();
            }
            self.hide();
        }
        if let Some(id) = self.rest.take() {
            id.remove();
        }
        let me = Rc::downgrade(self);
        self.rest.replace(Some(glib::timeout_add_local_once(REST, move || {
            if let Some(h) = me.upgrade() {
                h.rest.take();
                h.ask();
            }
        })));
    }
    fn ask(self: &Rc<Hover>) {
        let (x, y) = self.pointer.get();
        let Some(w) = self.window().filter(|w| w.is_active()) else { return };
        if super::SHOWN.get() > 0 || !prefs::settings().hover {
            return;
        }
        let Some(e) = (self.at)(x, y).filter(worth) else { return };
        self.of.replace(Some(e.path.clone()));
        let me: Weak<Hover> = Rc::downgrade(self);
        let path = e.path.clone();
        let wait = thumbs::get(&e, SIZE * w.scale_factor().max(1) as u32, move |t| {
            if let (Some(h), Some(t)) = (me.upgrade(), t) {
                h.show(&path, &t);
            }
        });
        // It may have been there at once.
        if self.pop.borrow().is_none() {
            self.wait.replace(Some(wait));
        }
    }
    fn show(self: &Rc<Hover>, of: &PathBuf, t: &gdk::Texture) {
        // A late picture of an earlier file.
        if self.of.borrow().as_ref() != Some(of) || self.pop.borrow().is_some() {
            return;
        }
        let Some(w) = self.window().filter(|w| w.is_active()) else { return };
        let k = f64::from(w.scale_factor().max(1));
        let size = super::picture::fit((f64::from(t.width()) / k, f64::from(t.height()) / k), (f64::from(SIZE), f64::from(SIZE)));
        let pic = gtk::Picture::builder().paintable(t).content_fit(gtk::ContentFit::Fill).overflow(gtk::Overflow::Hidden).build();
        pic.add_css_class("floating");
        pic.set_size_request(size.0.round().max(1.0) as i32, size.1.round().max(1.0) as i32);
        let p = Pop::new(&w, &pic, "beside", ROOM);
        p.pop.set_can_target(false);
        self.pop.replace(Some(p.clone()));
        self.follow();
        p.open();
        // On the other side of the pointer its room is nearer. Nothing of it is there for the pointer.
        p.pop.add_tick_callback(|p, _| {
            if let Some(s) = p.surface() {
                s.set_input_region(Some(&smooth_kit::gtk::cairo::Region::create()));
            }
            if p.height() < 2 {
                glib::ControlFlow::Continue
            } else {
                glib::ControlFlow::Break
            }
        });
    }
    /// Below right of the pointer. The system takes the other side where the screen ends.
    fn follow(&self) {
        let (Some(p), Some(w), Some(on)) = (self.pop.borrow().clone(), self.window(), self.on.upgrade()) else { return };
        let (x, y) = self.pointer.get();
        let Some(at) = on.compute_point(&w, &graphene::Point::new(x as f32, y as f32)) else { return };
        p.pop.set_halign(gtk::Align::Start);
        p.pop.set_offset(GAP - ROOM, GAP - ROOM);
        p.pop.set_pointing_to(Some(&gdk::Rectangle::new(at.x() as i32, at.y() as i32, 1, 1)));
        let (dx, dy) = w.surface_transform();
        p.from(f64::from(at.x()) + dx, f64::from(at.y()) + dy);
    }
}

pub fn hover(on: &impl IsA<gtk::Widget>, at: impl Fn(f64, f64) -> Option<Entry> + 'static) {
    super::style();
    let on = on.upcast_ref::<gtk::Widget>();
    let me =
        Rc::new(Hover { on: on.downgrade(), at: Box::new(at), of: RefCell::default(), pop: RefCell::default(), wait: RefCell::default(), rest: RefCell::default(), pointer: Cell::new((-1.0, -1.0)) });
    let over = gtk::EventControllerMotion::new();
    let h = me.clone();
    over.connect_motion(move |_, x, y| h.moved(x, y));
    let h = me.clone();
    over.connect_leave(move |_| h.hide());
    on.add_controller(over);
    // Whatever moves or replaces what is under the pointer.
    let any = gtk::EventControllerLegacy::new();
    any.set_propagation_phase(gtk::PropagationPhase::Capture);
    let h = me.clone();
    any.connect_event(move |_, e| {
        if matches!(e.event_type(), gdk::EventType::ButtonPress | gdk::EventType::Scroll | gdk::EventType::KeyPress | gdk::EventType::TouchBegin) {
            h.hide();
        }
        glib::Propagation::Proceed
    });
    on.add_controller(any);
    let h = me.clone();
    on.connect_unmap(move |_| h.hide());
    // The window is another one when the widget moves, so this is asked anew each time it is shown.
    let (h, last) = (me, RefCell::new(None::<(glib::WeakRef<gtk::Window>, glib::SignalHandlerId)>));
    on.connect_map(move |_| {
        if let Some((w, id)) = last.take() {
            if let Some(w) = w.upgrade() {
                w.disconnect(id);
            }
        }
        if let Some(w) = h.window() {
            let weak = Rc::downgrade(&h);
            let id = w.connect_is_active_notify(move |w| {
                if let Some(h) = weak.upgrade().filter(|_| !w.is_active()) {
                    h.hide();
                }
            });
            last.replace(Some((w.downgrade(), id)));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_and_broken_links_have_no_picture() {
        let e = |mime: &str, folder, broken| Entry { mime: mime.into(), folder, broken, ..Entry::default() };
        assert!(!worth(&e("image/png", true, false)) && !worth(&e("image/png", false, true)) && !worth(&e("text/plain", false, false)));
    }
}
