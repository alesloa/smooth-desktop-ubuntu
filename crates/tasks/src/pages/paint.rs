//! Two small widgets: one that paints itself with a function, and one that places its children with a function.
use smooth_kit::gtk::{self, glib, graphene, prelude::*, subclass::prelude::*};
use smooth_kit::theme::{rgba, Color};
use std::cell::RefCell;

pub fn rect(x: f32, y: f32, w: f32, h: f32) -> graphene::Rect {
    graphene::Rect::new(x, y, w, h)
}
pub fn fill(s: &gtk::Snapshot, c: Color, x: f32, y: f32, w: f32, h: f32) {
    if w > 0.0 && h > 0.0 {
        s.append_color(&rgba(c), &rect(x, y, w, h));
    }
}
/// A line of one pixel along the inner edge.
pub fn frame(s: &gtk::Snapshot, c: Color, w: f32, h: f32) {
    let c = rgba(c);
    s.append_border(&gtk::gsk::RoundedRect::from_rect(rect(0.0, 0.0, w, h), 0.0), &[1.0; 4], &[c; 4]);
}

type Draw = Box<dyn Fn(&gtk::Snapshot, f32, f32)>;
mod imp {
    use super::*;
    #[derive(Default)]
    pub struct Paint(pub RefCell<Option<Draw>>);
    #[glib::object_subclass]
    impl ObjectSubclass for Paint {
        const NAME: &'static str = "SmoothTasksPaint";
        type Type = super::Paint;
        type ParentType = gtk::Widget;
    }
    impl ObjectImpl for Paint {}
    impl WidgetImpl for Paint {
        fn snapshot(&self, s: &gtk::Snapshot) {
            let o = self.obj();
            if let Some(f) = &*self.0.borrow() {
                f(s, o.width() as f32, o.height() as f32);
            }
        }
    }
}
glib::wrapper! {
    pub struct Paint(ObjectSubclass<imp::Paint>) @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}
impl Paint {
    pub fn new(w: i32, h: i32, f: impl Fn(&gtk::Snapshot, f32, f32) + 'static) -> Paint {
        let o: Paint = glib::Object::new();
        o.set_size_request(w, h);
        o.imp().0.replace(Some(Box::new(f)));
        o
    }
}

/// Where a child goes: x, y, width, height.
pub type Area = (i32, i32, i32, i32);
/// The places for a width and a height, and the height that is needed for a width.
type Place = (Box<dyn Fn(i32, i32) -> Vec<Area>>, Box<dyn Fn(i32) -> i32>);
mod placer {
    use super::*;
    #[derive(Default)]
    pub struct Placer {
        pub kids: RefCell<Vec<gtk::Widget>>,
        pub place: RefCell<Option<Place>>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for Placer {
        const NAME: &'static str = "SmoothTasksPlacer";
        type Type = super::Placer;
        type ParentType = gtk::Widget;
    }
    impl ObjectImpl for Placer {
        fn dispose(&self) {
            self.kids.take().iter().for_each(|k| k.unparent());
        }
    }
    impl WidgetImpl for Placer {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }
        fn measure(&self, o: gtk::Orientation, size: i32) -> (i32, i32, i32, i32) {
            let n = match (&*self.place.borrow(), o) {
                (Some(p), gtk::Orientation::Vertical) => p.1(if size < 0 { 600 } else { size }),
                _ => 0,
            };
            (n, n, -1, -1)
        }
        fn size_allocate(&self, w: i32, h: i32, _: i32) {
            let places = self.place.borrow().as_ref().map(|p| p.0(w, h)).unwrap_or_default();
            for (k, (x, y, w, h)) in self.kids.borrow().iter().zip(places) {
                // A label without room would still paint its dots.
                k.set_child_visible(w > 0 && h > 0);
                let at = gtk::gsk::Transform::new().translate(&graphene::Point::new(x as f32, y as f32));
                k.measure(gtk::Orientation::Horizontal, -1);
                k.allocate(w.max(0), h.max(0), -1, Some(at));
            }
        }
    }
}
glib::wrapper! {
    pub struct Placer(ObjectSubclass<placer::Placer>) @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}
impl Placer {
    pub fn new(kids: Vec<gtk::Widget>, place: impl Fn(i32, i32) -> Vec<Area> + 'static, height: impl Fn(i32) -> i32 + 'static) -> Placer {
        let o: Placer = glib::Object::new();
        o.set_overflow(gtk::Overflow::Hidden);
        kids.iter().for_each(|k| k.set_parent(&o));
        o.imp().kids.replace(kids);
        o.imp().place.replace(Some((Box::new(place), Box::new(height))));
        o
    }
}
