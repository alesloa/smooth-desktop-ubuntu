//! Movement. It follows the clock of the screen and takes up from where it is when it is interrupted.
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Whether the system shows animations at all.
pub fn enabled() -> bool {
    gtk::Settings::default().is_none_or(|s| s.is_gtk_enable_animations())
}

/// A number that glides to where it should be. `step` is called with every value on the way, and the last one is exact.
#[derive(Clone)]
pub struct Glide(Rc<Inner>);
struct Inner {
    on: gtk::glib::WeakRef<gtk::Widget>,
    now: Cell<f64>,
    from: Cell<f64>,
    to: Cell<f64>,
    began: Cell<i64>,
    micros: Cell<i64>,
    tick: RefCell<Option<gtk::TickCallbackId>>,
    step: Box<dyn Fn(f64)>,
}
impl Glide {
    /// `on` is the widget whose screen sets the pace.
    pub fn new(on: &impl IsA<gtk::Widget>, at: f64, step: impl Fn(f64) + 'static) -> Glide {
        let weak = gtk::glib::WeakRef::new();
        weak.set(Some(on.upcast_ref::<gtk::Widget>()));
        Glide(Rc::new(Inner { on: weak, now: Cell::new(at), from: Cell::new(at), to: Cell::new(at), began: Cell::new(0), micros: Cell::new(1), tick: RefCell::default(), step: Box::new(step) }))
    }
    pub fn value(&self) -> f64 {
        self.0.now.get()
    }
    pub fn target(&self) -> f64 {
        self.0.to.get()
    }
    /// There at once.
    pub fn jump(&self, to: f64) {
        if let Some(t) = self.0.tick.take() {
            t.remove();
        }
        self.0.to.set(to);
        self.0.now.set(to);
        (self.0.step)(to);
    }
    /// There in `ms` milliseconds, fast at first and softly in the end.
    pub fn to(&self, to: f64, ms: u32) {
        let me = &self.0;
        if me.to.get() == to && (me.tick.borrow().is_some() || me.now.get() == to) {
            return;
        }
        let Some(w) = me.on.upgrade().filter(|w| enabled() && ms > 0 && w.is_mapped()) else { return self.jump(to) };
        me.from.set(me.now.get());
        me.to.set(to);
        me.micros.set(i64::from(ms) * 1000);
        me.began.set(w.frame_clock().map_or(0, |c| c.frame_time()));
        if me.tick.borrow().is_none() {
            let inner = Rc::downgrade(me);
            let id = w.add_tick_callback(move |_, clock| {
                let Some(me) = inner.upgrade() else { return gtk::glib::ControlFlow::Break };
                let t = ((clock.frame_time() - me.began.get()) as f64 / me.micros.get() as f64).clamp(0.0, 1.0);
                let v = if t >= 1.0 { me.to.get() } else { me.from.get() + (me.to.get() - me.from.get()) * (1.0 - (1.0 - t).powi(3)) };
                me.now.set(v);
                if t >= 1.0 {
                    // Forgotten, not removed: it ends by what it gives back.
                    std::mem::forget(me.tick.take());
                }
                (me.step)(v);
                if t >= 1.0 {
                    gtk::glib::ControlFlow::Break
                } else {
                    gtk::glib::ControlFlow::Continue
                }
            });
            *me.tick.borrow_mut() = Some(id);
        }
    }
}
