//! Cards with rows, as the settings of the bar have them: words on the left, and on the right what to do about them.
use smooth_kit::gtk::{self, gdk, glib, pango, prelude::*};
use smooth_kit::icon;
use smooth_kit::theme::{self, css, Color};

pub fn add_css() {
    theme::add_css(|p| {
        let ink = if p.dark { Color::WHITE } else { Color::BLACK };
        let card = p.bg.mix(ink, 0.05);
        format!(
            "
.smooth .group {{ background: {}; border-radius: 14px; }}
.smooth .group > .entry {{ padding: 11px 16px; }}
.smooth .group > .entry + .entry {{ border-top: 1px solid {}; }}
.smooth .group > button.entry {{ background: transparent; border-radius: 0; min-height: 0; }}
.smooth .group > button.entry:first-child {{ border-top-left-radius: 14px; border-top-right-radius: 14px; }}
.smooth .group > button.entry:last-child {{ border-bottom-left-radius: 14px; border-bottom-right-radius: 14px; }}
.smooth .group > button.entry:hover {{ background: {}; }}
.smooth .small {{ font-size: 12px; }}
.smooth .good {{ color: {}; }}
.smooth .warn {{ color: {}; }}
.smooth .bad {{ color: {}; }}
.smooth .accent {{ color: {}; }}
.smooth .segments {{ background: {}; border-radius: 12px; padding: 3px; }}
.smooth .segments button {{ background: transparent; color: {}; border-radius: 9px; min-height: 26px; font-size: 12px; }}
.smooth .segments button.chosen {{ background: {}; color: {}; }}
",
            css(card),
            css(card.mix(ink, 0.07)),
            css(card.mix(ink, 0.045)),
            css(p.good),
            css(p.warn),
            css(p.bad),
            css(p.accent),
            css(if p.dark { p.bg.mix(Color::BLACK, 0.35) } else { card.mix(ink, 0.05) }),
            css(p.dim),
            css(if p.dark { card.mix(ink, 0.13) } else { Color::WHITE }),
            css(p.text)
        )
    });
}

/// The whole page: groups below one another.
pub fn page(groups: &[&Group]) -> gtk::ScrolledWindow {
    let col = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(20).margin_top(16).margin_bottom(24).margin_start(20).margin_end(20).build();
    groups.iter().for_each(|g| col.append(&g.all));
    arrows(gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).child(&col).hexpand(true).vexpand(true).build())
}
/// GTK scrolls with Page Up, Page Down, Home and End, but with the arrows only together with Ctrl.
pub fn arrows(w: gtk::ScrolledWindow) -> gtk::ScrolledWindow {
    let keys = gtk::EventControllerKey::new();
    let me = w.downgrade();
    keys.connect_key_pressed(move |_, k, _, m| {
        let to = match k {
            gdk::Key::Up | gdk::Key::KP_Up => gtk::ScrollType::StepBackward,
            gdk::Key::Down | gdk::Key::KP_Down => gtk::ScrollType::StepForward,
            _ => return glib::Propagation::Proceed,
        };
        let Some(w) = me.upgrade().filter(|_| m.is_empty()) else { return glib::Propagation::Proceed };
        w.emit_by_name::<bool>("scroll-child", &[&to, &false]);
        glib::Propagation::Stop
    });
    w.add_controller(keys);
    w
}

/// A card under its name.
#[derive(Clone)]
pub struct Group {
    pub all: gtk::Box,
    pub list: gtk::Box,
}
impl Group {
    pub fn new(name: &str) -> Group {
        let all = gtk::Box::new(gtk::Orientation::Vertical, 8);
        let head = gtk::Label::builder().label(name).xalign(0.0).margin_start(4).build();
        head.add_css_class("heading");
        let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
        list.add_css_class("group");
        list.set_overflow(gtk::Overflow::Hidden);
        all.append(&head);
        all.append(&list);
        Group { all, list }
    }
    pub fn add(&self, w: &impl IsA<gtk::Widget>) {
        w.add_css_class("entry");
        self.list.append(w);
    }
}

/// The words of a row, with a sign or a picture in front if it has one.
#[derive(Clone)]
pub struct Words {
    pub all: gtk::Box,
    pub title: gtk::Label,
    pub text: gtk::Label,
}
impl Words {
    pub fn new(title: &str, text: &str) -> Words {
        let wrapped = |t: &str| gtk::Label::builder().label(whole(t)).xalign(0.0).wrap(true).wrap_mode(pango::WrapMode::WordChar).build();
        let (head, body) = (wrapped(title), wrapped(text));
        body.add_css_class("dim");
        body.add_css_class("small");
        body.set_visible(!text.is_empty());
        let words = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(2).hexpand(true).valign(gtk::Align::Center).build();
        words.append(&head);
        words.append(&body);
        let all = gtk::Box::new(gtk::Orientation::Horizontal, 14);
        all.append(&words);
        Words { all, title: head, text: body }
    }
    /// In front of the words.
    pub fn sign(self, w: &impl IsA<gtk::Widget>) -> Words {
        w.set_valign(gtk::Align::Center);
        self.all.prepend(w);
        self
    }
    /// At the right end.
    pub fn end(self, w: &impl IsA<gtk::Widget>) -> Words {
        w.set_valign(gtk::Align::Center);
        self.all.append(w);
        self
    }
    /// Only what has changed: a new text means a new layout.
    pub fn say(&self, title: &str, text: &str) {
        for (l, t) in [(&self.title, title), (&self.text, text)] {
            let t = whole(t);
            if l.text() != t {
                l.set_text(&t);
            }
        }
        self.text.set_visible(!text.is_empty());
    }
}
/// The last two words stay together, so that no line has only one.
fn whole(text: &str) -> String {
    match text.rsplit_once(' ') {
        Some((a, b)) if a.contains(' ') && b.chars().count() < 16 => format!("{a}\u{a0}{b}"),
        _ => text.into(),
    }
}

/// A row with a switch. A click anywhere on the row turns it.
pub fn switch(title: &str, text: &str, on: bool, turned: impl Fn(bool) + 'static) -> (Words, gtk::Switch) {
    let s = gtk::Switch::builder().active(on).build();
    let words = Words::new(title, text).end(&s);
    s.update_property(&[gtk::accessible::Property::Label(title)]);
    s.connect_active_notify(move |s| turned(s.is_active()));
    let click = gtk::GestureClick::new();
    let to = s.downgrade();
    click.connect_released(move |g, _, x, y| {
        let Some(s) = to.upgrade().filter(|s| s.is_sensitive()) else { return };
        // The switch itself takes the clicks on it.
        let on_it = g.widget().and_then(|w| s.compute_bounds(&w)).is_some_and(|b| b.contains_point(&gtk::graphene::Point::new(x as f32, y as f32)));
        if !on_it {
            s.set_active(!s.is_active());
        }
    });
    words.all.add_controller(click);
    (words, s)
}

/// A button that says what is chosen and opens the rest.
pub fn choice(title: &str) -> (gtk::Button, gtk::Label) {
    let now = gtk::Label::new(None);
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    line.append(&now);
    line.append(&icon::label("chevron_down", 12));
    let b = gtk::Button::builder().child(&line).build();
    b.update_property(&[gtk::accessible::Property::Label(title)]);
    (b, now)
}
pub fn button(text: &str, act: impl Fn(&gtk::Button) + 'static) -> gtk::Button {
    let b = gtk::Button::with_label(text);
    b.connect_clicked(act);
    b
}
/// The icon of a program: a name of the theme, or a file.
pub fn picture(icon: Option<&str>, size: i32) -> gtk::Image {
    let known = |n: &str| gdk::Display::default().is_some_and(|d| gtk::IconTheme::for_display(&d).has_icon(n));
    let i = match icon {
        Some(f) if f.starts_with('/') => gtk::Image::from_file(f),
        Some(n) if known(n) => gtk::Image::from_icon_name(n),
        _ => gtk::Image::from_icon_name("application-x-executable"),
    };
    i.set_pixel_size(size);
    i
}

#[cfg(test)]
mod tests {
    use super::whole;

    #[test]
    fn no_line_has_only_one_word() {
        assert_eq!(whole("a b c"), "a b\u{a0}c");
        assert_eq!(whole("two words"), "two words", "these may break, or a narrow title could not");
        assert_eq!(whole("one"), "one");
    }
}
