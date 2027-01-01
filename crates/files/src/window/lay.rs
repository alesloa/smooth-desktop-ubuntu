//! A container whose children stand where a function puts them. The boxes of GTK keep a window from getting smaller than its
//! tabs and buttons; here they make room for each other.
use smooth_kit::glib;
use smooth_kit::gtk::{self, prelude::*, subclass::prelude::*};

mod imp {
    use super::*;
    use std::cell::RefCell;

    type Measure = Box<dyn Fn(gtk::Orientation, i32) -> (i32, i32)>;
    type Place = Box<dyn Fn(i32, i32)>;
    #[derive(Default)]
    pub struct Lay {
        pub measure: RefCell<Option<Measure>>,
        pub place: RefCell<Option<Place>>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for Lay {
        const NAME: &'static str = "SmoothFilesLay";
        type Type = super::Lay;
        type ParentType = gtk::Widget;
        fn class_init(c: &mut Self::Class) {
            c.set_css_name("lay");
        }
    }
    impl ObjectImpl for Lay {
        fn dispose(&self) {
            self.measure.take();
            self.place.take();
            while let Some(c) = self.obj().first_child() {
                c.unparent();
            }
        }
    }
    impl WidgetImpl for Lay {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }
        fn measure(&self, o: gtk::Orientation, other: i32) -> (i32, i32, i32, i32) {
            let (least, nice) = self.measure.borrow().as_ref().map_or((0, 0), |f| f(o, other));
            (least, nice.max(least), -1, -1)
        }
        fn size_allocate(&self, w: i32, h: i32, _baseline: i32) {
            if let Some(f) = self.place.borrow().as_ref() {
                f(w, h)
            }
        }
    }
}

glib::wrapper! {
    pub struct Lay(ObjectSubclass<imp::Lay>) @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}
impl Lay {
    /// `measure` gives the least and the usual size in a direction, for a size in the other one or -1. `place` gets the size
    /// there is, and puts every child somewhere with `put`.
    pub fn new(measure: impl Fn(gtk::Orientation, i32) -> (i32, i32) + 'static) -> Lay {
        let me: Lay = glib::Object::new();
        me.imp().measure.replace(Some(Box::new(measure)));
        me.set_overflow(gtk::Overflow::Hidden);
        me
    }
    /// As high as that, and as wide as it may be.
    pub fn high(h: i32) -> Lay {
        Lay::new(move |o, _| if o == gtk::Orientation::Vertical { (h, h) } else { (0, 0) })
    }
    pub fn on_place(&self, f: impl Fn(i32, i32) + 'static) {
        self.imp().place.replace(Some(Box::new(f)));
    }
    pub fn add(&self, w: &impl IsA<gtk::Widget>) {
        w.set_parent(self);
    }
}

/// Puts a child of a `Lay` somewhere. Nothing wide or high hides it.
pub fn put(w: &impl IsA<gtk::Widget>, x: i32, y: i32, width: i32, height: i32) {
    let on = width > 0 && height > 0;
    w.set_child_visible(on);
    if on && w.should_layout() {
        let (least, ..) = w.measure(gtk::Orientation::Horizontal, -1);
        let width = width.max(least);
        let (tall, ..) = w.measure(gtk::Orientation::Vertical, width);
        let to = smooth_kit::gsk::Transform::new().translate(&smooth_kit::graphene::Point::new(x as f32, y as f32));
        w.allocate(width, height.max(tall), -1, Some(to));
    }
}
pub fn nice_width(w: &impl IsA<gtk::Widget>) -> i32 {
    w.measure(gtk::Orientation::Horizontal, -1).1
}
