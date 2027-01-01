//! The card itself: what is on it and where.
use super::canvas::Slot;
use super::load::Loaded;
use super::Body;
use gtk::prelude::*;
use smooth_fs::preview::Preview;
use smooth_fs::{info, Entry};
use smooth_kit::{fmt, gtk, icon, lang, pango, t, Lang};

pub const HEAD: i32 = 40;
const PAD: i32 = 18;
/// Around what fills the card.
pub const EDGE: i32 = 12;
const INFO: i32 = 190;
/// Beside an icon there is room for a longer name.
const WIDE: i32 = 300;

/// "3 items" with the right plural.
fn items(k: usize) -> String {
    let one = |n: usize, one: &str, more: &str| format!("{n} {}", if n == 1 { one } else { more });
    match lang!() {
        Lang::Ru => match (k % 10, k % 100) {
            (1, x) if x != 11 => format!("{k} объект"),
            (2..=4, x) if !(12..=14).contains(&x) => format!("{k} объекта"),
            _ => format!("{k} объектов"),
        },
        Lang::Uk => match (k % 10, k % 100) {
            (1, x) if x != 11 => format!("{k} об'єкт"),
            (2..=4, x) if !(12..=14).contains(&x) => format!("{k} об'єкти"),
            _ => format!("{k} об'єктів"),
        },
        Lang::Ja => format!("{k} 個の項目"),
        Lang::Pt => one(k, "item", "itens"),
        Lang::Zh => format!("{k} 个项目"),
        Lang::ZhTw => format!("{k} 個項目"),
        Lang::Tr => format!("{k} öğe"),
        Lang::Ko => format!("{k}개 항목"),
        Lang::Fr => one(k, "élément", "éléments"),
        Lang::De => one(k, "Element", "Elemente"),
        Lang::Es => one(k, "elemento", "elementos"),
        Lang::Pl => match (k, k % 10, k % 100) {
            (1, _, _) => format!("{k} element"),
            (_, 2..=4, x) if !(12..=14).contains(&x) => format!("{k} elementy"),
            _ => format!("{k} elementów"),
        },
        _ => one(k, "item", "items"),
    }
}
/// What is known of a file, one line each.
pub fn lines(e: &Entry, l: Option<&Loaded>) -> Vec<String> {
    let mut all = vec![info::kind(e)];
    if !e.folder {
        all.push(fmt::size(e.size));
    }
    if let Some(l) = l {
        if let Preview::Folder(f) = &l.what {
            all.push(items(f.len()));
        }
        if let Preview::Media { title, artist, .. } = &l.what {
            all.extend([artist, title].into_iter().filter(|s| !s.is_empty() && !e.name.starts_with(s.as_str())).cloned());
        }
        all.extend(l.dims());
    }
    if e.modified != 0 {
        all.push(fmt::friendly(e.modified));
    }
    all.retain(|s| !s.is_empty());
    all
}
pub fn open_text(app: Option<&str>) -> String {
    match app {
        Some(a) => format!(
            "{} {a}",
            t!("Открыть в", "Open with", pl: "Otwórz w", de: "Öffnen mit", es: "Abrir con", fr: "Ouvrir avec", pt: "Abrir com", tr: "Şununla aç:", uk: "Відкрити в", ar: "فتح باستخدام", ja: "アプリで開く:", zh: "打开方式:", tw: "開啟方式:")
        ),
        None => t!("Открыть", "Open", pl: "Otwórz", de: "Öffnen", es: "Abrir", fr: "Ouvrir", pt: "Abrir", tr: "Aç", uk: "Відкрити", ar: "فتح", ja: "開く", zh: "打开", tw: "開啟").into(),
    }
}

pub struct Card {
    pub root: gtk::Box,
    pub head: gtk::Box,
    pub close: gtk::Button,
    pub turn: gtk::Button,
    pub full: gtk::Button,
    pub open: gtk::Button,
    open_label: gtk::Label,
    /// The name in the head, where there is no room for it beside the picture.
    above: gtk::Label,
    middle: gtk::Box,
    frame: gtk::Box,
    pub slot: Slot,
    pub info: gtk::Box,
    name: gtk::Label,
    lines: gtk::Box,
    under: gtk::Box,
}
impl Card {
    pub fn new() -> Card {
        let button = |sign: &str, tip: &str| gtk::Button::builder().child(&icon::label(sign, 14)).tooltip_text(tip).focus_on_click(false).focusable(false).valign(gtk::Align::Center).build();
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("look");
        let head = gtk::Box::builder().spacing(4).height_request(HEAD).margin_start(10).margin_end(10).build();
        let close = button("dismiss", t!("Закрыть", "Close", de: "Schließen", es: "Cerrar", fr: "Fermer", pl: "Zamknij"));
        let above = gtk::Label::builder().hexpand(true).ellipsize(pango::EllipsizeMode::Middle).margin_start(6).margin_end(6).build();
        above.add_css_class("dim");
        let turn = button("rotate_right", t!("Повернуть", "Turn", de: "Drehen", es: "Girar", fr: "Pivoter", pl: "Obróć"));
        let full = button("full_screen_maximize", t!("Во весь экран", "Full screen", de: "Vollbild", es: "Pantalla completa", fr: "Plein écran", pl: "Pełny ekran"));
        let open_label = gtk::Label::builder().ellipsize(pango::EllipsizeMode::End).max_width_chars(34).build();
        let open = gtk::Button::builder().child(&open_label).focus_on_click(false).focusable(false).valign(gtk::Align::Center).build();
        open.add_css_class("pill");
        for w in [close.upcast_ref::<gtk::Widget>(), above.upcast_ref(), turn.upcast_ref(), full.upcast_ref(), open.upcast_ref()] {
            head.append(w);
        }
        let slot = Slot::new();
        slot.set_halign(gtk::Align::Center);
        slot.set_valign(gtk::Align::Center);
        slot.set_hexpand(true);
        let frame = gtk::Box::new(gtk::Orientation::Vertical, 0);
        frame.append(&slot);
        slot.set_vexpand(true);
        let info = gtk::Box::builder().orientation(gtk::Orientation::Vertical).valign(gtk::Align::Center).build();
        let name = gtk::Label::builder().xalign(0.0).wrap(true).wrap_mode(pango::WrapMode::WordChar).lines(3).ellipsize(pango::EllipsizeMode::End).max_width_chars(1).hexpand(true).build();
        name.add_css_class("name");
        let lines = gtk::Box::builder().orientation(gtk::Orientation::Vertical).margin_top(6).build();
        let under = gtk::Box::builder().orientation(gtk::Orientation::Vertical).margin_top(8).build();
        info.append(&name);
        info.append(&lines);
        info.append(&under);
        let middle = gtk::Box::new(gtk::Orientation::Horizontal, PAD);
        middle.append(&frame);
        middle.append(&info);
        root.append(&head);
        root.append(&middle);
        Card { root, head, close, turn, full, open, open_label, above, middle, frame, slot, info, name, lines, under }
    }
    /// What stands on it. The body is put in by `hold`.
    pub fn say(&self, e: &Entry, l: Option<&Loaded>) {
        self.above.set_text(&e.name);
        self.name.set_text(&e.name);
        let app = l.and_then(|l| l.app.as_deref());
        self.open_label.set_text(&open_text(app));
        self.set_lines(&lines(e, l));
    }
    pub fn set_lines(&self, all: &[String]) {
        while let Some(c) = self.lines.first_child() {
            self.lines.remove(&c);
        }
        for s in all {
            let l = gtk::Label::builder().label(s).xalign(0.0).ellipsize(pango::EllipsizeMode::End).max_width_chars(1).hexpand(true).height_request(19).build();
            l.add_css_class("dim");
            self.lines.append(&l);
        }
    }
    /// The body, or the icon of the file where there is none, and the room for it.
    pub fn hold(&self, body: Option<&dyn Body>, icon: Option<&gtk::Widget>, most: (f64, f64)) {
        let large = body.is_some_and(Body::large);
        let widget = body.map(Body::widget).or_else(|| icon.cloned());
        if self.slot.first_child() != widget {
            self.slot.put(widget.as_ref());
        }
        self.lay(body, most);
        while let Some(c) = self.under.first_child() {
            self.under.remove(&c);
        }
        if let Some(w) = body.and_then(Body::under) {
            self.under.append(&w);
        }
        self.under.set_visible(self.under.first_child().is_some());
        self.info.set_visible(!large);
        self.above.set_visible(true);
        // Two names would be one too many.
        self.above.set_opacity(if large { 1.0 } else { 0.0 });
        self.turn.set_visible(body.is_some_and(Body::turns));
        self.full.set_visible(body.is_some_and(Body::full));
    }
    /// Gives back what it holds.
    pub fn empty(&self) {
        self.slot.put(None);
        while let Some(c) = self.under.first_child() {
            self.under.remove(&c);
        }
    }
    /// Only the sizes.
    pub fn lay(&self, body: Option<&dyn Body>, most: (f64, f64)) {
        let large = body.is_some_and(Body::large);
        let (w, h) = body.map_or((96.0, 96.0), |b| b.size(if large { most } else { (360f64.min(most.0), 360f64.min(most.1)) }));
        self.slot.want(w, h);
        if large {
            self.frame.set_size_request(220 - 2 * EDGE, -1);
        } else {
            self.frame.set_size_request(104, 96);
            let wide = if body.is_some() { INFO } else { self.name_width().clamp(INFO, WIDE) };
            self.info.set_size_request(wide, -1);
        }
        let side = if large { EDGE } else { PAD };
        self.middle.set_margin_start(side);
        self.middle.set_margin_end(side);
        self.middle.set_margin_bottom(side);
        self.frame.set_hexpand(large);
    }
    /// In one line, with a little to spare, so that it is not broken after all.
    fn name_width(&self) -> i32 {
        let l = self.name.create_pango_layout(Some(&self.name.text()));
        let mut d = l.context().font_description().unwrap_or_default();
        d.set_absolute_size(16.0 * f64::from(pango::SCALE));
        l.set_font_description(Some(&d));
        l.pixel_size().0 + 4
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_known_of_a_file() {
        let e = Entry { name: "a.zip".into(), mime: "application/zip".into(), size: 2048, ..Entry::default() };
        let l = Loaded { what: Preview::Folder(vec![Entry::default()]), app: None, sample: None };
        assert_eq!(lines(&e, Some(&l))[1..], ["2.00 KB".to_string(), "1 item".into()]);
        let f = Entry { folder: true, mime: "inode/directory".into(), ..Entry::default() };
        assert_eq!(lines(&f, None).len(), 1, "a folder has no size of its own");
        assert_eq!((open_text(None), open_text(Some("Viewer"))), ("Open".into(), "Open with Viewer".into()));
    }
    #[test]
    fn a_song_named_after_its_file_says_so_once() {
        let e = Entry { name: "Song.mp3".into(), mime: "audio/mpeg".into(), ..Entry::default() };
        let m = |title: &str, artist: &str| Loaded { what: Preview::Media { path: "a".into(), video: false, cover: None, title: title.into(), artist: artist.into() }, app: None, sample: None };
        assert!(!lines(&e, Some(&m("Song", ""))).contains(&"Song".to_string()));
        let l = lines(&e, Some(&m("Other", "Who")));
        assert!(l.contains(&"Other".into()) && l.contains(&"Who".into()));
    }
}
