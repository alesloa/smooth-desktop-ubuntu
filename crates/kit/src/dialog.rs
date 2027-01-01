//! Questions and short messages, in our own look.
use gtk::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

/// A small window above `parent` with a title and room for content. Escape closes it.
pub fn window(parent: &impl IsA<gtk::Window>, title: &str, w: i32) -> (gtk::Window, gtk::Box) {
    let win = gtk::Window::builder().transient_for(parent).modal(true).resizable(false).default_width(w).title(title).build();
    win.add_css_class("smooth");
    // No title bar of GTK, and none of ours: the whole window can be dragged.
    win.set_titlebar(Some(&gtk::Box::builder().visible(false).build()));
    let body = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).margin_top(20).margin_bottom(18).margin_start(20).margin_end(20).build();
    let head = gtk::Label::builder().label(title).xalign(0.0).wrap(true).build();
    head.add_css_class("heading");
    body.append(&head);
    win.set_child(Some(&gtk::WindowHandle::builder().child(&body).build()));
    let keys = gtk::EventControllerKey::new();
    let me = win.downgrade();
    keys.connect_key_pressed(move |_, k, _, _| {
        if k == gtk::gdk::Key::Escape {
            me.upgrade().iter().for_each(|w| w.close());
            return gtk::glib::Propagation::Stop;
        }
        gtk::glib::Propagation::Proceed
    });
    win.add_controller(keys);
    (win, body)
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Plain,
    /// The one Enter stands for.
    Primary,
    /// The same, when it takes something away for good.
    Danger,
}

/// Asks something. Gives back which button it was, `None` if the question was closed.
pub async fn ask(parent: &impl IsA<gtk::Window>, title: &str, text: &str, buttons: &[(&str, Kind)]) -> Option<usize> {
    let (win, body) = window(parent, title, 420);
    if !text.is_empty() {
        let l = gtk::Label::builder().label(text).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).max_width_chars(56).build();
        l.add_css_class("dim");
        body.append(&l);
    }
    answer(&win, &body, buttons).await
}
/// The same with a line to type in. Gives back what was typed when the primary button was chosen.
pub async fn ask_text(parent: &impl IsA<gtk::Window>, title: &str, text: &str, ok: &str, secret: bool) -> Option<String> {
    let (win, body) = window(parent, title, 420);
    let e = gtk::Entry::builder().text(text).activates_default(true).visibility(!secret).build();
    body.append(&e);
    let cancel = crate::t!("Отмена", "Cancel", de: "Abbrechen", es: "Cancelar", fr: "Annuler", pl: "Anuluj", pt: "Cancelar", it: "Annulla");
    let n = answer(&win, &body, &[(cancel, Kind::Plain), (ok, Kind::Primary)]).await;
    (n == Some(1)).then(|| e.text().to_string())
}
/// Puts buttons below `body`, shows the window and waits for one of them.
pub async fn answer(win: &gtk::Window, body: &gtk::Box, buttons: &[(&str, Kind)]) -> Option<usize> {
    let row = gtk::Box::builder().spacing(8).halign(gtk::Align::End).margin_top(6).build();
    let (tx, rx) = async_channel::bounded(1);
    for (i, (t, kind)) in buttons.iter().enumerate() {
        let b = gtk::Button::builder().label(*t).build();
        match kind {
            Kind::Plain => {}
            Kind::Primary => b.add_css_class("primary"),
            Kind::Danger => b.add_css_class("danger"),
        }
        let (tx, w) = (tx.clone(), win.downgrade());
        b.connect_clicked(move |_| {
            let _ = tx.try_send(Some(i));
            w.upgrade().iter().for_each(|w| w.close());
        });
        row.append(&b);
        if *kind != Kind::Plain {
            win.set_default_widget(Some(&b));
        }
    }
    body.append(&row);
    win.connect_close_request(move |_| {
        let _ = tx.try_send(None);
        gtk::glib::Propagation::Proceed
    });
    win.present();
    rx.recv().await.ok().flatten()
}

/// A place for short messages over the content of a window: `toast` shows one at its foot for a few seconds.
#[derive(Clone)]
pub struct Toasts {
    pub over: gtk::Overlay,
    label: gtk::Label,
    hide: Rc<RefCell<Option<gtk::glib::SourceId>>>,
}
impl Toasts {
    pub fn new(child: &impl IsA<gtk::Widget>) -> Toasts {
        let label = gtk::Label::builder().halign(gtk::Align::Center).valign(gtk::Align::End).margin_bottom(24).visible(false).ellipsize(gtk::pango::EllipsizeMode::Middle).build();
        label.add_css_class("toast");
        let over = gtk::Overlay::builder().child(child).build();
        over.add_overlay(&label);
        crate::theme::add_css(|p| format!(".smooth label.toast {{ background: {}; color: {}; border-radius: 16px; padding: 8px 16px; }}", crate::theme::css(p.text), crate::theme::css(p.bg)));
        Toasts { over, label, hide: Rc::default() }
    }
    pub fn toast(&self, text: &str) {
        self.label.set_text(text);
        self.label.set_visible(true);
        let (label, hide) = (self.label.clone(), self.hide.clone());
        let id = gtk::glib::timeout_add_local_once(std::time::Duration::from_secs(4), move || {
            hide.take();
            label.set_visible(false);
        });
        if let Some(old) = self.hide.replace(Some(id)) {
            old.remove();
        }
    }
}
