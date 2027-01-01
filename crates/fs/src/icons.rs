//! The icons of files, from the icon theme of the desktop. Main thread.
use crate::entry::{self, is_address};
use crate::{drives, places, Entry};
use smooth_kit::gio::{self, prelude::*};
use smooth_kit::{gdk, glib, gtk};
use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

type Key = (glib::GString, i32, i32);
type Listener = Rc<dyn Fn()>;
thread_local! {
    static THEME: OnceCell<gtk::IconTheme> = const { OnceCell::new() };
    static MADE: RefCell<HashMap<Key, gdk::Paintable>> = RefCell::default();
    static OWN: RefCell<HashMap<PathBuf, (Instant, Option<gio::Icon>)>> = RefCell::default();
    static LISTENERS: RefCell<Vec<Listener>> = const { RefCell::new(vec![]) };
}
const MANY: usize = 2000;
/// How long it is not asked again whether a folder has an icon of its own.
const FRESH: Duration = Duration::from_secs(20);

fn theme() -> gtk::IconTheme {
    THEME.with(|t| {
        t.get_or_init(|| {
            let t = gtk::IconTheme::for_display(&gdk::Display::default().expect("a display"));
            t.connect_changed(|_| {
                MADE.with_borrow_mut(HashMap::clear);
                LISTENERS.with_borrow(Clone::clone).iter().for_each(|f| f());
            });
            t
        })
        .clone()
    })
}
/// Another icon theme was chosen: ask again for all icons.
pub fn on_change(f: impl Fn() + 'static) {
    theme();
    LISTENERS.with_borrow_mut(|l| l.push(Rc::new(f)));
}

/// Folders can have one of their own, as Nautilus keeps it.
pub fn of(e: &Entry, size: i32, scale: i32) -> gdk::Paintable {
    lookup(&icon(e), size, scale)
}
/// The name of it, for other programs and menus.
pub fn icon(e: &Entry) -> gio::Icon {
    let on_disk = e.inside.is_none() && e.origin.is_none() && !e.path.to_str().is_some_and(is_address);
    if e.folder {
        let name = Some(&e.path).filter(|_| on_disk).and_then(|p| places::known_icon(p));
        let plain = || name.map_or_else(|| gio::content_type_get_icon(entry::FOLDER), |n| gio::ThemedIcon::from_names(&[n, "folder"]).upcast());
        return Some(&e.path).filter(|_| on_disk).and_then(|p| own(p, custom)).unwrap_or_else(plain);
    }
    if on_disk && &*e.mime == "application/x-desktop" {
        if let Some(i) = own(&e.path, shortcut) {
            return i;
        }
    }
    match &*e.mime {
        entry::UNKNOWN | entry::EMPTY | "inode/symlink" => gio::ThemedIcon::from_names(&["text-x-generic", "unknown"]).upcast(),
        mime => gio::content_type_get_icon(mime),
    }
}
/// What `find` says about a file, kept for a while. Nobody asks a far one.
fn own(path: &Path, find: fn(&Path) -> Option<gio::Icon>) -> Option<gio::Icon> {
    if let Some(i) = OWN.with_borrow(|o| o.get(path).filter(|(at, _)| at.elapsed() < FRESH).map(|(_, i)| i.clone())) {
        return i;
    }
    let i = if drives::is_far(path) { None } else { find(path) };
    OWN.with_borrow_mut(|o| {
        if o.len() > MANY {
            o.clear();
        }
        o.insert(path.into(), (Instant::now(), i.clone()));
    });
    i
}
/// The picture or the name somebody chose for a folder in the properties of Nautilus.
fn custom(path: &Path) -> Option<gio::Icon> {
    const PICTURE: &str = "metadata::custom-icon";
    const NAME: &str = "metadata::custom-icon-name";
    let i = gio::File::for_path(path).query_info(&format!("{PICTURE},{NAME}"), gio::FileQueryInfoFlags::NONE, gio::Cancellable::NONE).ok()?;
    if let Some(uri) = i.attribute_string(PICTURE) {
        // Also beside the folder, as `icon.png`.
        let f = if uri.contains(':') { gio::File::for_uri(&uri) } else { gio::File::for_path(path.join(&*uri)) };
        if f.path().is_some_and(|p| p.is_file()) {
            return Some(gio::FileIcon::new(&f).upcast());
        }
    }
    i.attribute_string(NAME).map(|n| gio::ThemedIcon::from_names(&[&*n, "folder"]).upcast())
}
/// The icon a `.desktop` file names.
fn shortcut(path: &Path) -> Option<gio::Icon> {
    let keys = glib::KeyFile::new();
    keys.load_from_file(path, glib::KeyFileFlags::NONE).ok()?;
    let name = keys.string("Desktop Entry", "Icon").ok().filter(|n| !n.is_empty())?;
    Some(if name.starts_with('/') { gio::FileIcon::new(&gio::File::for_path(&*name)).upcast() } else { gio::ThemedIcon::from_names(&[&*name, "application-x-executable"]).upcast() })
}

pub fn lookup(icon: &impl IsA<gio::Icon>, size: i32, scale: i32) -> gdk::Paintable {
    let find = || theme().lookup_by_gicon(icon, size, scale, gtk::TextDirection::None, gtk::IconLookupFlags::empty()).upcast::<gdk::Paintable>();
    let Some(name) = IconExt::to_string(icon.as_ref()) else { return find() };
    let key = (name, size, scale);
    if let Some(p) = MADE.with_borrow(|m| m.get(&key).cloned()) {
        return p;
    }
    let p = find();
    MADE.with_borrow_mut(|m| {
        if m.len() > MANY {
            m.clear();
        }
        m.insert(key, p.clone());
    });
    p
}
/// What lies over the lower left corner of a link, and of one that leads nowhere.
pub fn badge(e: &Entry, size: i32, scale: i32) -> Option<gdk::Paintable> {
    let names: &[&str] = match () {
        _ if e.broken => &["emblem-unreadable", "dialog-error"],
        _ if e.link.is_some() => &["emblem-symbolic-link", "emblem-link"],
        _ => return None,
    };
    Some(lookup(&gio::ThemedIcon::from_names(names), size, scale))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(i: &gio::Icon) -> String {
        IconExt::to_string(i).unwrap().into()
    }
    #[test]
    fn icons_by_type_and_by_what_a_shortcut_says() {
        let d = entry::scratch("icons");
        std::fs::write(d.join("a.desktop"), "[Desktop Entry]\nType=Application\nName=A\nIcon=org.example.A\nExec=true\n").unwrap();
        std::fs::write(d.join("b.png"), "").unwrap();
        let of = |n: &str| names(&icon(&Entry::read(&d.join(n)).unwrap()));
        assert!(of("a.desktop").contains("org.example.A"));
        assert!(of("b.png").contains("image-png"));
        assert!(names(&icon(&Entry::read(&d).unwrap())).contains("folder"));
        assert!(names(&icon(&Entry::read(&glib::home_dir()).unwrap())).contains("user-home"));
        std::fs::remove_dir_all(d).unwrap();
    }
}
