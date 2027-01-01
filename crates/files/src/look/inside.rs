//! What is in a folder or an archive.
use super::Body;
use gtk::prelude::*;
use smooth_fs::Entry;
use smooth_kit::{fmt, gdk, gtk, pango, tf};
use std::rc::Rc;

/// More rows than this are only counted.
const MOST: usize = 400;
const ROW: i32 = 26;

pub struct Inside {
    root: gtk::ScrolledWindow,
    rows: usize,
}
impl Inside {
    pub fn new(all: &[Entry]) -> Rc<Inside> {
        let list = gtk::Box::builder().orientation(gtk::Orientation::Vertical).margin_top(6).margin_bottom(6).build();
        for e in all.iter().take(MOST) {
            let row = gtk::Box::builder().spacing(8).margin_start(10).margin_end(14).height_request(ROW).build();
            row.append(&gtk::Image::builder().paintable(&smooth_fs::icons::of(e, 16, 2)).pixel_size(16).build());
            row.append(&gtk::Label::builder().label(&e.name).xalign(0.0).hexpand(true).ellipsize(pango::EllipsizeMode::Middle).build());
            if !e.folder {
                let s = gtk::Label::new(Some(&fmt::size(e.size)));
                s.add_css_class("dim");
                row.append(&s);
            }
            list.append(&row);
        }
        if all.len() > MOST {
            let l = gtk::Label::builder()
                .label(tf!("и ещё {}", "and {} more", de: "und {} weitere", es: "y {} más", fr: "et {} de plus", pl: "i {} więcej", all.len() - MOST))
                .xalign(0.0)
                .height_request(ROW)
                .margin_start(10)
                .build();
            l.add_css_class("dim");
            list.append(&l);
        }
        let root = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).child(&list).overflow(gtk::Overflow::Hidden).build();
        root.add_css_class("inside");
        Rc::new(Inside { root, rows: all.len().min(MOST + 1) })
    }
}
impl Body for Inside {
    fn widget(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }
    fn size(&self, (w, h): (f64, f64)) -> (f64, f64) {
        (360f64.min(w), (self.rows as f64 * f64::from(ROW) + 12.0).clamp(96.0, 360.0).min(h))
    }
    fn key(&self, k: gdk::Key) -> bool {
        super::scroll_key(&self.root.vadjustment(), k)
    }
}
