//! A widget that somebody else paints. In a `ScrolledWindow` it scrolls like a list, and it can have a child on top, which
//! the field for a new name is.
use smooth_kit::gtk::{self, glib, prelude::*, subclass::prelude::*};
use std::cell::{Cell, RefCell};
use std::sync::OnceLock;

type Paint = Box<dyn Fn(&gtk::Snapshot)>;
type Size = Box<dyn Fn(i32, i32)>;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Canvas {
        pub paint: RefCell<Option<Paint>>,
        pub size: RefCell<Option<Size>>,
        pub scrolled: RefCell<Option<Box<dyn Fn()>>>,
        pub least: Cell<i32>,
        pub across: RefCell<Option<gtk::Adjustment>>,
        pub down: RefCell<Option<gtk::Adjustment>>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for Canvas {
        const NAME: &'static str = "SmoothFilesCanvas";
        type Type = super::Canvas;
        type ParentType = gtk::Widget;
        type Interfaces = (gtk::Scrollable,);
        fn class_init(klass: &mut Self::Class) {
            klass.set_css_name("files");
        }
    }
    impl ObjectImpl for Canvas {
        fn properties() -> &'static [glib::ParamSpec] {
            static ALL: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            ALL.get_or_init(|| ["hadjustment", "vadjustment", "hscroll-policy", "vscroll-policy"].map(glib::ParamSpecOverride::for_interface::<gtk::Scrollable>).into())
        }
        fn set_property(&self, _: usize, value: &glib::Value, spec: &glib::ParamSpec) {
            let side = match spec.name() {
                "hadjustment" => &self.across,
                "vadjustment" => &self.down,
                _ => return,
            };
            let new: Option<gtk::Adjustment> = value.get().ok().flatten();
            if let Some(a) = &new {
                let me = self.obj().downgrade();
                a.connect_value_changed(move |_| {
                    if let Some(me) = me.upgrade() {
                        if let Some(f) = &*me.imp().scrolled.borrow() {
                            f()
                        }
                        me.queue_draw();
                    }
                });
            }
            *side.borrow_mut() = new;
        }
        fn property(&self, _: usize, spec: &glib::ParamSpec) -> glib::Value {
            match spec.name() {
                "hadjustment" => self.across.borrow().to_value(),
                "vadjustment" => self.down.borrow().to_value(),
                _ => gtk::ScrollablePolicy::Minimum.to_value(),
            }
        }
        fn dispose(&self) {
            while let Some(c) = self.obj().first_child() {
                c.unparent();
            }
        }
    }
    impl WidgetImpl for Canvas {
        fn measure(&self, o: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            let n = if o == gtk::Orientation::Vertical { self.least.get() } else { 0 };
            (n, n, -1, -1)
        }
        fn size_allocate(&self, w: i32, h: i32, _: i32) {
            if let Some(f) = &*self.size.borrow() {
                f(w, h)
            }
        }
        fn snapshot(&self, s: &gtk::Snapshot) {
            if let Some(f) = &*self.paint.borrow() {
                f(s)
            }
            let mut child = self.obj().first_child();
            while let Some(c) = child {
                // The others are menus, which paint themselves, and the empty ones for screen readers.
                if c.is::<gtk::Text>() {
                    self.obj().snapshot_child(&c, s);
                }
                child = c.next_sibling();
            }
        }
    }
    impl ScrollableImpl for Canvas {}
}

glib::wrapper! {
    pub struct Canvas(ObjectSubclass<imp::Canvas>) @extends gtk::Widget, @implements gtk::Scrollable, gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}
impl Canvas {
    pub fn new(role: gtk::AccessibleRole) -> Canvas {
        glib::Object::builder().property("accessible-role", role).build()
    }
    pub fn on_paint(&self, f: impl Fn(&gtk::Snapshot) + 'static) {
        *self.imp().paint.borrow_mut() = Some(Box::new(f));
    }
    /// It has another size, or something in it asked for a place.
    pub fn on_size(&self, f: impl Fn(i32, i32) + 'static) {
        *self.imp().size.borrow_mut() = Some(Box::new(f));
    }
    pub fn on_scrolled(&self, f: impl Fn() + 'static) {
        *self.imp().scrolled.borrow_mut() = Some(Box::new(f));
    }
    pub fn set_least(&self, h: i32) {
        self.imp().least.set(h);
        self.queue_resize();
    }
    pub fn across(&self) -> Option<gtk::Adjustment> {
        self.imp().across.borrow().clone()
    }
    pub fn down(&self) -> Option<gtk::Adjustment> {
        self.imp().down.borrow().clone()
    }
    /// How far it is scrolled, in whole pixels of the screen: letters between two of them are not sharp.
    pub fn offset(&self) -> (f64, f64) {
        let scale = self.native().and_then(|n| n.surface()).map_or(1.0, |s| s.scale());
        let of = |a: Option<gtk::Adjustment>| a.map_or(0.0, |a| (a.value() * scale).round() / scale);
        (of(self.across()), of(self.down()))
    }
}
