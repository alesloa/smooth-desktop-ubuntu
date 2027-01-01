//! The pane on the right: a picture of what is chosen, and what is known about it.
use crate::window::names;
use crate::{Cmd, Host};
use smooth_fs::thumbs::{self, Wait};
use smooth_fs::{icons, info, Cancel, Entry, Location};
use smooth_kit::gtk::{self, prelude::*};
use smooth_kit::{async_channel, fmt, glib, task, theme};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

/// The selection runs along with the arrow keys: what takes work waits until it rests.
const REST: Duration = Duration::from_millis(120);
const PICTURE: i32 = 168;

#[derive(Clone)]
pub struct DetailsPane(Rc<Inner>);
struct Inner {
    root: gtk::Box,
    picture: gtk::Picture,
    name: gtk::Label,
    fields: gtk::Box,
    button: gtk::Button,
    shown: RefCell<Option<(Vec<Entry>, Location)>>,
    wait: RefCell<Option<Wait>>,
    stop: RefCell<Cancel>,
    turn: Cell<u64>,
}
impl DetailsPane {
    pub fn new(host: Rc<dyn Host>) -> DetailsPane {
        theme::add_css(|p| format!(".smooth .about .caption {{ font-size: 11px; color: {}; }}\n.smooth .about .heading {{ font-size: 15px; }}\n", theme::css(p.dim)));
        let picture = gtk::Picture::builder().halign(gtk::Align::Start).valign(gtk::Align::Start).can_shrink(true).content_fit(gtk::ContentFit::ScaleDown).build();
        let name = gtk::Label::builder().xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).selectable(true).focusable(false).build();
        name.add_css_class("heading");
        let fields = gtk::Box::new(gtk::Orientation::Vertical, 6);
        let all = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(10).margin_start(16).margin_end(16).margin_top(16).build();
        all.append(&picture);
        all.append(&name);
        all.append(&fields);
        let scroll = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&all).build();
        let button = gtk::Button::builder().label(names::properties()).halign(gtk::Align::Center).width_request(120).margin_top(8).margin_bottom(12).focus_on_click(false).build();
        button.connect_clicked(move |_| host.run(Cmd::Properties));
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("pane");
        root.add_css_class("about");
        root.append(&scroll);
        root.append(&button);
        DetailsPane(Rc::new(Inner { root, picture, name, fields, button, shown: RefCell::default(), wait: RefCell::default(), stop: RefCell::default(), turn: Cell::new(0) }))
    }
    pub fn widget(&self) -> gtk::Widget {
        self.0.root.clone().upcast()
    }
    /// The selection, or the place itself if nothing is chosen.
    pub fn show(&self, chosen: &[Entry], at: &Location) {
        let now = (chosen.to_vec(), at.clone());
        if self.0.shown.borrow().as_ref() == Some(&now) {
            return;
        }
        self.0.shown.replace(Some(now));
        self.0.stop.replace(Cancel::default()).cancel();
        self.0.wait.take();
        self.0.turn.set(self.0.turn.get() + 1);
        self.0.button.set_visible(!chosen.is_empty() || at.folder().is_some());
        match chosen {
            [e] => self.0.one(e),
            [] => self.0.place(at),
            many => self.0.many(many),
        }
    }
}
impl Inner {
    fn clear(&self) {
        while let Some(c) = self.fields.first_child() {
            self.fields.remove(&c);
        }
    }
    fn field(&self, name: &str, value: &str) -> gtk::Label {
        let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let caption = gtk::Label::builder().label(name).xalign(0.0).build();
        caption.add_css_class("caption");
        b.append(&caption);
        let v = gtk::Label::builder().label(value).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).selectable(true).focusable(false).build();
        b.append(&v);
        self.fields.append(&b);
        v
    }
    fn icon(&self, e: &Entry) {
        self.picture.set_size_request(48, 48);
        self.picture.set_paintable(Some(&icons::of(e, 48, self.root.scale_factor())));
    }
    fn one(self: &Rc<Self>, e: &Entry) {
        self.clear();
        self.name.set_text(&e.name);
        match thumbs::possible(e) {
            true => {
                let weak = Rc::downgrade(self);
                let (it, turn) = (e.clone(), self.turn.get());
                let px = (PICTURE * 2 * self.root.scale_factor()) as u32;
                let come = Rc::new(Cell::new(false));
                // The picture of the one before stays for a blink of an eye, but not longer.
                glib::timeout_add_local_once(REST, {
                    let (weak, it, come) = (weak.clone(), it.clone(), come.clone());
                    move || {
                        if let Some(m) = weak.upgrade().filter(|m| m.turn.get() == turn && !come.get()) {
                            m.icon(&it)
                        }
                    }
                });
                let wait = thumbs::get(e, px, move |t| {
                    come.set(true);
                    let Some(m) = weak.upgrade().filter(|m| m.turn.get() == turn) else { return };
                    match t {
                        Some(t) => {
                            // As wide as the pane, but never higher than that.
                            let h = PICTURE.min(t.height());
                            m.picture.set_size_request(-1, h);
                            m.picture.set_paintable(Some(&t));
                        }
                        None => m.icon(&it),
                    }
                });
                self.wait.replace(Some(wait));
            }
            false => self.icon(e),
        }
        self.field(names::kind(), &info::kind(e));
        let size = if e.folder { self.field(names::size(), "…") } else { self.field(names::size(), &fmt::size(e.size)) };
        if let Some(dir) = e.origin.as_deref().or(Some(&e.path)).and_then(|p| p.parent()) {
            self.field(names::location(), &dir.to_string_lossy());
        }
        if e.modified > 0 {
            self.field(names::modified(), &fmt::friendly(e.modified));
        }
        if e.inside.is_some() {
            if e.folder {
                size.set_text("–");
            }
            return;
        }
        if e.folder {
            return self.measure(vec![e.path.clone()], size);
        }
        let (me, e, turn) = (self.clone(), e.clone(), self.turn.get());
        task::spawn(async move {
            glib::timeout_future(REST).await;
            if me.turn.get() != turn {
                return;
            }
            let facts = task::background(move || info::about(&e)).await.unwrap_or_default();
            if me.turn.get() == turn {
                facts.iter().for_each(|(k, v)| _ = me.field(k, v));
            }
        });
    }
    fn many(self: &Rc<Self>, all: &[Entry]) {
        self.clear();
        self.icon(&all[0]);
        self.name.set_text(&names::selected(&all.len().to_string()));
        let size = self.field(names::size(), "…");
        let inside = all.iter().any(|e| e.inside.is_some());
        if inside || all.iter().all(|e| !e.folder) {
            size.set_text(&fmt::size(all.iter().map(|e| e.size).sum()));
        } else {
            self.measure(all.iter().map(|e| e.path.clone()).collect(), size);
        }
    }
    fn place(self: &Rc<Self>, at: &Location) {
        self.clear();
        self.name.set_text(&at.title());
        let Some(p) = at.folder().map(|p| p.to_path_buf()) else {
            self.picture.set_paintable(None::<&gtk::gdk::Paintable>);
            self.picture.set_size_request(0, 0);
            return;
        };
        let (me, turn) = (self.clone(), self.turn.get());
        task::spawn(async move {
            let Ok(Ok(e)) = task::background(move || Entry::read(&p)).await else { return };
            if me.turn.get() == turn {
                me.icon(&e);
                me.field(names::kind(), &info::kind(&e));
                me.field(names::location(), &e.path.to_string_lossy());
                me.field(names::modified(), &fmt::friendly(e.modified));
            }
        });
    }
    /// Adds up folders, and says how far it is.
    fn measure(self: &Rc<Self>, paths: Vec<std::path::PathBuf>, to: gtk::Label) {
        let (me, turn, stop) = (self.clone(), self.turn.get(), self.stop.borrow().clone());
        task::spawn(async move {
            glib::timeout_future(REST).await;
            if me.turn.get() != turn {
                return;
            }
            let (tx, rx) = async_channel::unbounded();
            drop(task::background(move || {
                let end = info::measure(&paths, &stop, &mut |t| _ = tx.send_blocking((t, false)));
                _ = tx.send_blocking((end, true));
            }));
            while let Ok((t, end)) = rx.recv().await {
                if me.turn.get() != turn {
                    return;
                }
                let n = names::items((t.files + t.folders) as usize);
                to.set_text(&format!("{}{}  ·  {n}", fmt::size(t.bytes), if end { "" } else { "…" }));
            }
        });
    }
}
