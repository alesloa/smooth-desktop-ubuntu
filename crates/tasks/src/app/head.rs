//! The head of a page: its name, the search and the buttons.
use super::Act;
use crate::model::Page;
use smooth_kit::gtk::{self, prelude::*};
use smooth_kit::{icon, t};
use std::cell::RefCell;

pub struct Button {
    pub act: Act,
    pub text: &'static str,
    pub sign: &'static str,
}
struct Made {
    act: Act,
    button: gtk::Button,
    label: gtk::Label,
    /// As wide as it is with its text.
    wide: i32,
}
pub struct Head {
    /// What goes into the window. It lets the window get narrower than the head is now; then `fit` makes it fit.
    pub frame: gtk::ScrolledWindow,
    pub search: gtk::Entry,
    name: gtk::Label,
    /// The search with the sign in it.
    field: gtk::Overlay,
    clear: gtk::Stack,
    tools: gtk::Box,
    made: RefCell<Vec<Made>>,
    press: RefCell<Option<std::rc::Rc<dyn Fn(Act, &gtk::Button)>>>,
}
const SEARCH_MIN: i32 = 170;
const SEARCH_MAX: i32 = 440;
/// A button without its text.
const NARROW: i32 = 36;

/// The buttons lose their texts from the left until together they fit.
fn fit(widths: &mut [i32], room: i32) {
    for i in 0..widths.len() {
        if widths.iter().sum::<i32>() <= room {
            return;
        }
        widths[i] = widths[i].min(NARROW);
    }
}

impl Head {
    pub fn new() -> Head {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        row.add_css_class("band");
        let name = gtk::Label::builder().xalign(0.0).build();
        name.add_css_class("name");
        let search = gtk::Entry::builder().hexpand(true).valign(gtk::Align::Center).build();
        let clear = gtk::Stack::builder().halign(gtk::Align::End).valign(gtk::Align::Center).margin_end(4).build();
        let sign = icon::label("search", 16);
        sign.add_css_class("dim");
        sign.set_margin_end(6);
        sign.set_can_target(false);
        let x = gtk::Button::builder()
            .child(&icon::label("dismiss", 12))
            .valign(gtk::Align::Center)
            .focusable(false)
            .tooltip_text(t!("Очистить", "Clear", de: "Löschen", es: "Borrar", fr: "Effacer", pl: "Wyczyść", pt: "Limpar", it: "Cancella", uk: "Очистити", ja: "クリア", zh: "清除"))
            .build();
        x.add_css_class("clear");
        let s = search.clone();
        x.connect_clicked(move |_| {
            s.set_text("");
            s.grab_focus();
        });
        clear.add_named(&sign, Some("sign"));
        clear.add_named(&x, Some("clear"));
        clear.set_can_target(false);
        let field = gtk::Overlay::builder().child(&search).valign(gtk::Align::Center).build();
        field.add_overlay(&clear);
        let space = || gtk::Box::builder().hexpand(true).build();
        let tools = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        tools.set_valign(gtk::Align::Center);
        row.append(&name);
        row.append(&space());
        row.append(&field);
        row.append(&space());
        row.append(&tools);
        let view = gtk::Viewport::builder().child(&row).scroll_to_focus(false).build();
        let frame = gtk::ScrolledWindow::builder().child(&view).hscrollbar_policy(gtk::PolicyType::External).vscrollbar_policy(gtk::PolicyType::Never).build();
        Head { frame, search, name, field, clear, tools, made: RefCell::default(), press: RefCell::default() }
    }
    pub fn on_press(&self, f: impl Fn(Act, &gtk::Button) + 'static) {
        *self.press.borrow_mut() = Some(std::rc::Rc::new(f));
    }
    pub fn set_page(&self, p: Page) {
        self.name.set_text(p.title());
        self.field.set_visible(p.has_table());
    }
    pub fn searching(&self) {
        let some = !self.search.text().is_empty();
        self.clear.set_visible_child_name(if some { "clear" } else { "sign" });
        self.clear.set_can_target(some);
    }
    /// What a page that is no table has there.
    pub fn tools(&self, w: Option<gtk::Widget>) {
        self.made.borrow_mut().clear();
        while let Some(c) = self.tools.first_child() {
            self.tools.remove(&c);
        }
        w.iter().for_each(|w| self.tools.append(w));
    }
    pub fn set_tools(&self, all: &[Button]) {
        self.tools(None);
        for b in all {
            let (line, label) = (gtk::Box::new(gtk::Orientation::Horizontal, 8), gtk::Label::new(Some(b.text)));
            line.append(&icon::label(b.sign, 16));
            line.append(&label);
            let button = gtk::Button::builder().child(&line).focus_on_click(false).tooltip_text(b.text).build();
            button.update_property(&[gtk::accessible::Property::Label(b.text)]);
            let (act, press) = (b.act.clone(), self.press.borrow().clone());
            button.connect_clicked(move |b| press.iter().for_each(|p| p(act.clone(), b)));
            self.tools.append(&button);
            let wide = button.measure(gtk::Orientation::Horizontal, -1).1;
            self.made.borrow_mut().push(Made { act: b.act.clone(), button, label, wide });
        }
    }
    pub fn enable(&self, on: impl Fn(&Act) -> bool) {
        self.made.borrow().iter().for_each(|m| m.button.set_sensitive(on(&m.act)));
    }
    /// What there is room for now.
    pub fn fit(&self) {
        let width = self.frame.width();
        let cue = t!("Введите имя, издателя или PID для поиска", "Type a name, publisher or PID to search", de: "Namen, Herausgeber oder PID zur Suche eingeben", es: "Escriba un nombre, editor o PID para buscar", fr: "Saisissez un nom, un éditeur ou un PID", pl: "Wpisz nazwę, wydawcę lub PID", pt: "Digite um nome, fornecedor ou PID", it: "Digita un nome, un editore o un PID", uk: "Введіть ім’я, видавця або PID", ja: "名前、発行元、PID で検索", zh: "键入名称、发布者或 PID 进行搜索");
        let name = self.name.measure(gtk::Orientation::Horizontal, -1).1;
        let room = width - 32 - name - 48;
        let made = self.made.borrow();
        let mut w: Vec<i32> = made.iter().map(|m| m.wide).collect();
        fit(&mut w, room - 260 - 4 * made.len() as i32);
        for (m, w) in made.iter().zip(&w) {
            // The one with no text at all keeps its sign only.
            m.label.set_visible(*w > NARROW && !m.label.text().is_empty());
        }
        let left = room - w.iter().sum::<i32>() - 4 * made.len() as i32;
        let field = left.clamp(SEARCH_MIN, SEARCH_MAX);
        self.field.set_size_request(field, -1);
        let text = self.search.create_pango_layout(Some(cue)).pixel_size().0;
        self.search.set_placeholder_text(Some(if text + 50 <= field {
            cue
        } else {
            t!("Поиск…", "Search…", de: "Suchen…", es: "Buscar…", fr: "Rechercher…", pl: "Szukaj…", pt: "Pesquisar…", it: "Cerca…", uk: "Пошук…", ja: "検索…", zh: "搜索…")
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_go_from_the_left_until_the_buttons_fit() {
        let fitted = |room| {
            let mut w = [200, 130, 190, 36];
            fit(&mut w, room);
            w
        };
        assert_eq!(fitted(556), [200, 130, 190, 36]);
        assert_eq!(fitted(555), [36, 130, 190, 36]);
        assert_eq!(fitted(300), [36, 36, 190, 36]);
        assert_eq!(fitted(0), [36; 4], "never narrower than the signs");
    }
}
