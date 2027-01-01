//! The whole screen for one file. Its controls are only there while the pointer moves.
use super::canvas::Slot;
use super::{card, Body};
use gtk::prelude::*;
use smooth_kit::{glib, gtk, icon, pango, t};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

pub struct Full {
    pub win: gtk::Window,
    pub back: gtk::Button,
    pub turn: gtk::Button,
    pub open: gtk::Button,
    slot: Slot,
    name: gtk::Label,
    top: gtk::Box,
    foot: gtk::Box,
    icon_name: gtk::Label,
    hide: Rc<RefCell<Option<glib::SourceId>>>,
}
impl Full {
    pub fn new(over: &gtk::Window) -> Full {
        let win = gtk::Window::builder().transient_for(over).decorated(false).build();
        win.add_css_class("smooth");
        win.add_css_class("whole");
        let slot = Slot::new();
        let icon_name = gtk::Label::builder().ellipsize(pango::EllipsizeMode::Middle).visible(false).margin_top(18).build();
        let middle = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
        middle.append(&slot);
        middle.append(&icon_name);
        let bar = |at| {
            let b = gtk::Box::builder().spacing(6).halign(gtk::Align::Center).valign(at).margin_top(18).margin_bottom(24).build();
            b.add_css_class("look");
            b
        };
        let (top, foot) = (bar(gtk::Align::Start), bar(gtk::Align::End));
        let button = |sign: &str, tip: &str| gtk::Button::builder().child(&icon::label(sign, 16)).tooltip_text(tip).focus_on_click(false).focusable(false).build();
        let name = gtk::Label::builder().ellipsize(pango::EllipsizeMode::Middle).max_width_chars(60).margin_start(6).margin_end(6).build();
        let turn = button("rotate_right", t!("Повернуть", "Turn", de: "Drehen", es: "Girar", fr: "Pivoter", pl: "Obróć"));
        let open = button("open", &card::open_text(None));
        let back = button(
            "arrow_minimize",
            t!("Выйти из полноэкранного режима", "Leave full screen", de: "Vollbild beenden", es: "Salir de pantalla completa", fr: "Quitter le plein écran", pl: "Zamknij pełny ekran"),
        );
        for w in [name.upcast_ref::<gtk::Widget>(), turn.upcast_ref(), open.upcast_ref(), back.upcast_ref()] {
            top.append(w);
        }
        foot.set_width_request(420);
        let all = gtk::Overlay::builder().child(&middle).build();
        all.add_overlay(&top);
        all.add_overlay(&foot);
        win.set_child(Some(&all));
        let f = Full { win, back, turn, open, slot, name, top, foot, icon_name, hide: Rc::default() };
        f.listen();
        f
    }
    fn listen(&self) {
        let (win, top, foot, hide) = (self.win.downgrade(), self.top.clone(), self.foot.clone(), self.hide.clone());
        let last = std::cell::Cell::new((-1.0, -1.0));
        let wake = move |x: f64, y: f64| {
            // A window that comes under a pointer that rests is told where it is as well.
            if last.replace((x, y)) == (x, y) {
                return;
            }
            let Some(w) = win.upgrade() else { return };
            top.set_opacity(1.0);
            foot.set_opacity(1.0);
            w.set_cursor(None);
            let (win, top, foot, its) = (win.clone(), top.clone(), foot.clone(), hide.clone());
            let id = glib::timeout_add_local_once(Duration::from_millis(2200), move || {
                its.take();
                top.set_opacity(0.0);
                foot.set_opacity(0.0);
                win.upgrade().iter().for_each(|w| w.set_cursor_from_name(Some("none")));
            });
            if let Some(old) = hide.replace(Some(id)) {
                old.remove();
            }
        };
        let over = gtk::EventControllerMotion::new();
        over.set_propagation_phase(gtk::PropagationPhase::Capture);
        over.connect_motion(move |_, x, y| wake(x, y));
        self.win.add_controller(over);
    }
    pub fn hold(&self, name: &str, body: Option<&dyn Body>, icon: Option<&gtk::Widget>, most: (f64, f64)) {
        self.win.set_title(Some(name));
        self.name.set_text(name);
        self.icon_name.set_text(name);
        self.icon_name.set_visible(body.is_none());
        let widget = body.map(Body::widget).or_else(|| icon.cloned());
        if self.slot.first_child() != widget {
            self.slot.put(widget.as_ref());
        }
        let (w, h) = body.map_or((96.0, 96.0), |b| b.whole(most));
        self.slot.want(w, h);
        let all = w >= most.0 - 1.0 && h >= most.1 - 1.0;
        let how = if all { gtk::Align::Fill } else { gtk::Align::Center };
        self.slot.set_halign(how);
        self.slot.set_valign(if body.is_none() { gtk::Align::End } else { how });
        self.slot.set_hexpand(true);
        self.slot.set_vexpand(true);
        self.icon_name.set_vexpand(body.is_none());
        self.icon_name.set_valign(gtk::Align::Start);
        self.turn.set_visible(body.is_some_and(Body::turns));
        while let Some(c) = self.foot.first_child() {
            self.foot.remove(&c);
        }
        if let Some(u) = body.and_then(Body::under) {
            self.foot.append(&u);
        }
        self.foot.set_visible(self.foot.first_child().is_some());
    }
    /// Gives back what it holds, so that the card can have it.
    pub fn empty(&self) {
        self.slot.put(None);
        while let Some(c) = self.foot.first_child() {
            self.foot.remove(&c);
        }
    }
}
impl Drop for Full {
    fn drop(&mut self) {
        if let Some(id) = self.hide.take() {
            id.remove();
        }
        self.empty();
        self.win.destroy();
    }
}
