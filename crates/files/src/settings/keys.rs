//! Other keys for what the keys do.
use crate::window::keymap::{self, No};
use crate::window::keys;
use smooth_kit::gtk::gdk::{Key, ModifierType as M};
use smooth_kit::gtk::{self, glib, prelude::*};
use smooth_kit::{dialog, icon, t, tf};
use std::cell::Cell;
use std::rc::Rc;

pub fn title() -> &'static str {
    t!("Горячие клавиши", "Shortcuts", ar: "الاختصارات", ja: "ショートカット", pt: "Atalhos", zh: "快捷键", es: "Atajos", de: "Tastenkürzel", fr: "Raccourcis", tr: "Kısayollar", tw: "快速鍵", ko: "단축키", uk: "Гарячі клавіші", pl: "Skróty klawiszowe")
}

struct Row {
    id: &'static str,
    keys: gtk::Button,
    back: gtk::Button,
}
struct Sheet {
    rows: Vec<Row>,
    hint: gtk::Label,
    /// The row that waits for its keys.
    waits: Cell<Option<usize>>,
}
impl Sheet {
    fn show(&self) {
        let own = keymap::now();
        for (i, r) in self.rows.iter().enumerate() {
            let keys = keymap::of(r.id);
            r.keys.set_label(match (self.waits.get() == Some(i), keys.is_empty()) {
                (true, _) => t!("Нажмите клавиши…", "Press the keys…", de: "Tasten drücken…", es: "Pulsa las teclas…", fr: "Appuyez sur les touches…", pl: "Naciśnij klawisze…"),
                (_, true) => t!("Нет", "None", de: "Keine", es: "Ninguna", fr: "Aucun", pl: "Brak"),
                _ => &keys,
            });
            // Kept in its place, so that nothing jumps.
            let changed = own.contains_key(r.id);
            r.back.set_opacity(if changed { 1.0 } else { 0.0 });
            r.back.set_sensitive(changed);
        }
    }
    fn say(&self, text: &str) {
        self.hint.set_text(text);
    }
    fn wait(&self, i: Option<usize>) {
        self.waits.set(i);
        self.say(match i {
            Some(_) => t!("Esc оставляет всё как было, Backspace возвращает обычные клавиши.", "Esc leaves it as it was, Backspace gives the usual keys back.", de: "Esc lässt alles, wie es war, Rücktaste stellt die üblichen Tasten wieder her.", es: "Esc lo deja como estaba, Retroceso devuelve las teclas habituales.", fr: "Échap ne change rien, Retour arrière rend les touches habituelles.", pl: "Esc zostawia bez zmian, Backspace przywraca zwykłe klawisze."),
            None => t!("Щёлкните по клавишам, чтобы изменить их.", "Click the keys to change them.", de: "Tasten anklicken, um sie zu ändern.", es: "Haz clic en las teclas para cambiarlas.", fr: "Cliquez sur les touches pour les modifier.", pl: "Kliknij klawisze, aby je zmienić."),
        });
        self.show();
    }
    fn press(&self, i: usize, key: Key, code: u32, mods: M) {
        let Some(id) = self.rows.get(i).map(|r| r.id) else { return };
        let got = keymap::clean(key, mods);
        if got == (Key::Escape, M::empty()) {
            return self.wait(None);
        }
        if got == (Key::BackSpace, M::empty()) {
            keymap::set(id, None);
            return self.wait(None);
        }
        // Ctrl, Shift and the like alone: the rest is still to come.
        if (Key::Shift_L..=Key::Hyper_R).contains(&key) || (Key::ISO_Lock..=Key::ISO_Last_Group_Lock).contains(&key) {
            return;
        }
        // The views have the number row with Ctrl and Shift, see `keys`.
        let view = got.1 == M::CONTROL_MASK | M::SHIFT_MASK && code.checked_sub(9).and_then(keys::view).is_some();
        match if view { Err(No::Taken(None)) } else { keymap::may(&keymap::now(), id, got) } {
            Ok(()) => {
                keymap::set(id, Some(got));
                self.wait(None);
            }
            Err(No::Taken(Some(name))) => self.say(&tf!("{} уже занято: {}.", "{} is taken already: {}.", de: "{} ist schon belegt: {}.", es: "{} ya está en uso: {}.", fr: "{} est déjà pris : {}.", pl: "{} jest już zajęte: {}.", keymap::said(got), name)),
            Err(No::Taken(None)) => self.say(&tf!("{} уже занято.", "{} is taken already.", de: "{} ist schon belegt.", es: "{} ya está en uso.", fr: "{} est déjà pris.", pl: "{} jest już zajęte.", keymap::said(got))),
            Err(No::Unfit) => self.say(t!("Нужны Ctrl или Alt с ещё одной клавишей, или F1–F12.", "It takes Ctrl or Alt with another key, or F1 to F12.", de: "Nötig sind Strg oder Alt mit einer weiteren Taste oder F1 bis F12.", es: "Hacen falta Ctrl o Alt con otra tecla, o F1 a F12.", fr: "Il faut Ctrl ou Alt avec une autre touche, ou F1 à F12.", pl: "Potrzebny jest Ctrl lub Alt z innym klawiszem albo F1 do F12.")),
        }
    }
}

pub fn open(parent: &gtk::Window) {
    let (win, body) = dialog::window(parent, title(), 460);
    let list = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(2).margin_end(14).build();
    body.append(&gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).max_content_height(520).child(&list).build());
    let rows = keymap::actions().into_iter().map(|a| {
        let keys = gtk::Button::builder().width_request(170).valign(gtk::Align::Center).build();
        let undo = t!("Вернуть обычные", "Usual keys", de: "Übliche Tasten", es: "Teclas habituales", fr: "Touches habituelles", pl: "Zwykłe klawisze");
        let back = gtk::Button::builder().child(&icon::label("arrow_undo", 16)).tooltip_text(undo).valign(gtk::Align::Center).build();
        back.add_css_class("flat");
        let both = gtk::Box::builder().spacing(4).build();
        both.append(&back);
        both.append(&keys);
        list.append(&super::row(a.name, &both));
        Row { id: a.id, keys, back }
    });
    let hint = gtk::Label::builder().xalign(0.0).wrap(true).max_width_chars(50).build();
    hint.add_css_class("dim");
    let me = Rc::new(Sheet { rows: rows.collect(), hint: hint.clone(), waits: Cell::new(None) });
    for (i, r) in me.rows.iter().enumerate() {
        let weak = Rc::downgrade(&me);
        r.keys.connect_clicked(move |_| weak.upgrade().iter().for_each(|m| m.wait(Some(i))));
        let (weak, id) = (Rc::downgrade(&me), r.id);
        r.back.connect_clicked(move |_| {
            keymap::set(id, None);
            weak.upgrade().iter().for_each(|m| m.wait(None));
        });
    }
    body.append(&hint);
    let all = gtk::Button::builder()
        .label(t!("Вернуть все обычные", "All the usual keys", de: "Alle üblichen Tasten", es: "Todas las teclas habituales", fr: "Toutes les touches habituelles", pl: "Wszystkie zwykłe klawisze"))
        .halign(gtk::Align::End)
        .build();
    let weak = Rc::downgrade(&me);
    all.connect_clicked(move |_| {
        keymap::forget();
        weak.upgrade().iter().for_each(|m| m.wait(None));
    });
    body.append(&all);
    me.wait(None);
    // Before the button that was clicked and before Escape closes the window. The window keeps the sheet.
    let hear = gtk::EventControllerKey::builder().propagation_phase(gtk::PropagationPhase::Capture).build();
    hear.connect_key_pressed(move |_, key, code, mods| match me.waits.get() {
        Some(i) => {
            me.press(i, key, code, mods);
            glib::Propagation::Stop
        }
        None => glib::Propagation::Proceed,
    });
    win.add_controller(hear);
    win.present();
}
