//! The icons of files, from the icon theme of the desktop. Main thread.
use crate::Entry;
use smooth_kit::gio::prelude::*;
use smooth_kit::{gdk, gio, gtk};

/// Folders can have one of their own, as Nautilus keeps it.
pub fn of(e: &Entry, size: i32, scale: i32) -> gdk::Paintable {
    let icon = gio::content_type_get_icon(&e.mime);
    lookup(&icon, size, scale)
}
pub fn lookup(icon: &impl IsA<gio::Icon>, size: i32, scale: i32) -> gdk::Paintable {
    let theme = gtk::IconTheme::for_display(&gdk::Display::default().expect("a display"));
    theme.lookup_by_gicon(icon, size, scale, gtk::TextDirection::None, gtk::IconLookupFlags::empty()).upcast()
}
