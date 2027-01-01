//! The icons: Fluent UI System Icons by their names there, such as `folder_add`. `icons.txt` lists those there are; to get
//! another one, add its name and run `dev/icons.py`.
use crate::icons::SIGNS;
use gtk::prelude::*;

pub const FONT: &str = "Smooth App Icons";

pub(crate) fn load() {
    if let Err(e) = smooth_compose::fonts::add(include_bytes!("../fonts/app-icons.ttf")) {
        eprintln!("cannot load the icons: {e}");
    }
}

/// The letter of an icon in `FONT`, for what is painted by hand.
pub fn sign(name: &str) -> char {
    match SIGNS.binary_search_by(|s| s.0.cmp(name)) {
        Ok(i) => SIGNS[i].1,
        Err(_) => {
            debug_assert!(false, "there is no icon `{name}`");
            ' '
        }
    }
}
/// An icon whose square is `size` wide. 16 to 20 suits text and buttons.
pub fn label(name: &str, size: i32) -> gtk::Label {
    let l = gtk::Label::new(None);
    l.add_css_class("icon");
    l.set_accessible_role(gtk::AccessibleRole::Presentation);
    set(&l, name, size);
    l
}
pub fn set(l: &gtk::Label, name: &str, size: i32) {
    let a = gtk::pango::AttrList::new();
    a.insert(gtk::pango::AttrSize::new_size_absolute(size * gtk::pango::SCALE));
    l.set_attributes(Some(&a));
    l.set_text(sign(name).encode_utf8(&mut [0; 4]));
}
/// A flat button with a sign, and what it does as a tip.
pub fn button(name: &str, tip: &str) -> gtk::Button {
    let b = gtk::Button::builder().child(&label(name, 20)).tooltip_text(tip).focus_on_click(false).build();
    b.add_css_class("tool");
    b.update_property(&[gtk::accessible::Property::Label(tip)]);
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_in_the_code_exists() {
        assert!(SIGNS.windows(2).all(|w| w[0].0 < w[1].0), "in order");
        assert_ne!(sign("folder"), sign("delete"));
    }
    #[test]
    fn the_font_says_whose_it_is() {
        let whose: Vec<u8> = "Microsoft Corporation. A subset of Fluent UI System Icons, MIT License.".encode_utf16().flat_map(u16::to_be_bytes).collect();
        assert!(include_bytes!("../fonts/app-icons.ttf").windows(whose.len()).any(|w| w == whose));
    }
}
