//! Two widgets of our own: one that is painted by a closure, and one that lets what is in it grow out of a point.
use smooth_kit::gtk::{self, glib, graphene, prelude::*, subclass::prelude::*};
use std::cell::{Cell, RefCell};

type Paint = Box<dyn Fn(&gtk::Snapshot, f64, f64)>;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Canvas {
        pub paint: RefCell<Option<Paint>>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for Canvas {
        const NAME: &'static str = "SmoothCanvas";
        type Type = super::Canvas;
        type ParentType = gtk::Widget;
    }
    impl ObjectImpl for Canvas {}
    impl WidgetImpl for Canvas {
        fn snapshot(&self, s: &gtk::Snapshot) {
            let (w, h) = (self.obj().width(), self.obj().height());
            if w > 0 && h > 0 {
                if let Some(p) = &*self.paint.borrow() {
                    p(s, w.into(), h.into());
                }
            }
        }
    }

    pub struct Grow {
        /// How much of it is there, and the point it comes out of.
        pub there: Cell<f64>,
        pub from: Cell<(f64, f64)>,
        /// Its size while it is not there at all.
        pub least: Cell<f64>,
    }
    impl Default for Grow {
        fn default() -> Grow {
            Grow { there: Cell::new(1.0), from: Cell::default(), least: Cell::new(1.0) }
        }
    }
    #[glib::object_subclass]
    impl ObjectSubclass for Grow {
        const NAME: &'static str = "SmoothGrow";
        type Type = super::Grow;
        type ParentType = gtk::Widget;
        fn class_init(c: &mut Self::Class) {
            c.set_layout_manager_type::<gtk::BinLayout>();
        }
    }
    impl ObjectImpl for Grow {
        fn dispose(&self) {
            while let Some(c) = self.obj().first_child() {
                c.unparent();
            }
        }
    }
    impl WidgetImpl for Grow {
        fn snapshot(&self, s: &gtk::Snapshot) {
            let there = self.there.get();
            if there <= 0.0 {
                return;
            }
            if there >= 1.0 {
                return self.parent_snapshot(s);
            }
            let (x, y) = self.from.get();
            let by = (self.least.get() + (1.0 - self.least.get()) * there) as f32;
            s.push_opacity(there);
            s.translate(&graphene::Point::new(x as f32, y as f32));
            s.scale(by, by);
            s.translate(&graphene::Point::new(-x as f32, -y as f32));
            self.parent_snapshot(s);
            s.pop();
        }
    }
}
glib::wrapper! {
    pub struct Canvas(ObjectSubclass<imp::Canvas>) @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}
impl Canvas {
    /// `paint` gets the size. It must not hold the widget itself.
    pub fn new(paint: impl Fn(&gtk::Snapshot, f64, f64) + 'static) -> Canvas {
        let c: Canvas = glib::Object::new();
        c.set_overflow(gtk::Overflow::Hidden);
        c.imp().paint.replace(Some(Box::new(paint)));
        c
    }
}
glib::wrapper! {
    pub struct Grow(ObjectSubclass<imp::Grow>) @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}
impl Grow {
    pub fn new(child: &impl IsA<gtk::Widget>) -> Grow {
        let g: Grow = glib::Object::new();
        child.set_parent(&g);
        g
    }
    pub fn from(&self, x: f64, y: f64) {
        self.imp().from.set((x, y));
    }
    pub fn set(&self, there: f64, least: f64) {
        self.imp().there.set(there);
        self.imp().least.set(least);
        self.queue_draw();
    }
}
mod slot {
    use super::*;

    #[derive(Default)]
    pub struct Slot {
        pub want: Cell<(i32, i32)>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for Slot {
        const NAME: &'static str = "SmoothSlot";
        type Type = super::Slot;
        type ParentType = gtk::Widget;
    }
    impl ObjectImpl for Slot {
        fn dispose(&self) {
            while let Some(c) = self.obj().first_child() {
                c.unparent();
            }
        }
    }
    impl WidgetImpl for Slot {
        fn measure(&self, o: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            let (w, h) = self.want.get();
            let n = if o == gtk::Orientation::Horizontal { w } else { h };
            (n.min(40), n, -1, -1)
        }
        fn size_allocate(&self, w: i32, h: i32, _: i32) {
            if let Some(c) = self.obj().first_child() {
                let (_, _) = (c.measure(gtk::Orientation::Horizontal, -1), c.measure(gtk::Orientation::Vertical, w));
                c.allocate(w, h, -1, None);
            }
        }
    }
}
glib::wrapper! {
    /// Room of a size for one widget. Where there is less room, it gets less.
    pub struct Slot(ObjectSubclass<slot::Slot>) @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}
impl Slot {
    pub fn new() -> Slot {
        let s: Slot = glib::Object::new();
        s.set_overflow(gtk::Overflow::Hidden);
        s
    }
    pub fn put(&self, child: Option<&gtk::Widget>) {
        while let Some(c) = self.first_child() {
            c.unparent();
        }
        if let Some(c) = child {
            c.set_parent(self);
        }
    }
    pub fn want(&self, w: f64, h: f64) {
        self.imp().want.set((w.round().max(1.0) as i32, h.round().max(1.0) as i32));
        self.queue_resize();
    }
}
