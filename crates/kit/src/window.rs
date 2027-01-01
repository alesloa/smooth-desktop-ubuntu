//! A window with our own title bar: an icon, the title, and buttons of 46×32. GNOME leaves title bars to the programs.
use crate::icon;
use gtk::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone)]
pub struct Window {
    pub win: gtk::ApplicationWindow,
    /// The title bar. Something of the app's own can go between the title and the buttons.
    pub bar: gtk::Box,
    title: gtk::Label,
    body: gtk::Box,
}

/// How a window was when it closed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Size {
    w: i32,
    h: i32,
    max: bool,
}

impl Window {
    /// `name` is what its size is remembered under, `sign` an icon of `icons.txt`.
    pub fn new(app: &gtk::Application, name: &'static str, title: &str, sign: &str, w: i32, h: i32) -> Window {
        let file = format!("window-{name}.toml");
        let was: Size = crate::store::load(&file);
        let (w, h) = if was.w > 200 && was.h > 150 { (was.w, was.h) } else { (w, h) };
        let win = gtk::ApplicationWindow::builder().application(app).title(title).default_width(w).default_height(h).maximized(was.max).build();
        win.add_css_class("smooth");
        let caption = |sign: &str, tip: &str, act: fn(&gtk::ApplicationWindow)| {
            let b = gtk::Button::builder().child(&icon::label(sign, 14)).focusable(false).tooltip_text(tip).build();
            b.add_css_class("caption");
            let win = win.downgrade();
            b.connect_clicked(move |_| {
                if let Some(w) = win.upgrade() {
                    act(&w)
                }
            });
            b
        };
        let label = gtk::Label::builder().label(title).ellipsize(gtk::pango::EllipsizeMode::Middle).xalign(0.0).build();
        label.add_css_class("dim");
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        bar.set_hexpand(true);
        let sign = icon::label(sign, 16);
        sign.set_margin_start(10);
        bar.append(&sign);
        bar.append(&label);
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        buttons.set_halign(gtk::Align::End);
        buttons.set_valign(gtk::Align::Start);
        buttons.append(&caption("subtract", crate::t!("Свернуть", "Minimize", de: "Minimieren", es: "Minimizar", fr: "Réduire", pl: "Minimalizuj"), |w| w.minimize()));
        let max = caption("maximize", crate::t!("Развернуть", "Maximize", de: "Maximieren", es: "Maximizar", fr: "Agrandir", pl: "Maksymalizuj"), |w| w.set_maximized(!w.is_maximized()));
        buttons.append(&max);
        let close = caption("dismiss", crate::t!("Закрыть", "Close", de: "Schließen", es: "Cerrar", fr: "Fermer", pl: "Zamknij"), |w| w.close());
        close.add_css_class("close");
        buttons.append(&close);
        let head = gtk::CenterBox::new();
        head.set_start_widget(Some(&bar));
        head.set_end_widget(Some(&buttons));
        // What makes the empty part of the bar move the window.
        let handle = gtk::WindowHandle::builder().child(&head).build();
        handle.add_css_class("titlebar");
        win.set_titlebar(Some(&handle));
        win.connect_maximized_notify(move |w| {
            if let Some(l) = max.child().and_downcast::<gtk::Label>() {
                icon::set(&l, if w.is_maximized() { "square_multiple" } else { "maximize" }, 14);
            }
        });
        win.connect_close_request(move |w| {
            let size = Size { w: w.default_width(), h: w.default_height(), max: w.is_maximized() };
            crate::store::save(&file, &size);
            gtk::glib::Propagation::Proceed
        });
        let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
        // The corners below are round as well, whatever lies there.
        body.set_overflow(gtk::Overflow::Hidden);
        win.set_child(Some(&body));
        Window { win, bar, title: label, body }
    }
    pub fn set_title(&self, t: &str) {
        self.title.set_text(t);
        self.win.set_title(Some(t));
    }
    /// What the window shows below its title bar.
    pub fn set_body(&self, w: &impl IsA<gtk::Widget>) {
        while let Some(c) = self.body.first_child() {
            self.body.remove(&c);
        }
        w.set_vexpand(true);
        w.set_hexpand(true);
        self.body.append(w);
    }
}
