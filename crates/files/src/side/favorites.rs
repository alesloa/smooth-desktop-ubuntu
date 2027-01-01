//! What the labels and the View menu add to the side pane: "Favorites", a spot in the colour of a label, and icons in colour.
use super::{on_menu, row, Folded, Inner, FILE};
use crate::labels::{self, Label};
use crate::{drops, extras, menu, Host};
use smooth_fs::drives::Drive;
use smooth_fs::places::Place;
use smooth_fs::{icons, Entry, Location};
use smooth_kit::gtk::{self, gdk, gio, prelude::*};
use smooth_kit::{glib, icon, store};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// A favourite on its way to another place in the list.
#[derive(Clone, Debug, glib::Boxed)]
#[boxed_type(name = "SmoothFilesFavorite")]
struct Favorite(PathBuf);

const ID: &str = "favorites";
/// Favourites stand a little further in than their heading.
const INSET: i32 = 12;

/// What the rows are made from beside places and drives.
#[derive(Clone, Default, PartialEq)]
pub(super) struct More {
    labels: Vec<Label>,
    coloured: bool,
    /// Another number for each icon theme.
    theme: u32,
}
thread_local!(static THEME: Cell<u32> = const { Cell::new(0) });
pub(super) fn now() -> More {
    More { labels: labels::all(), coloured: extras::extras().coloured, theme: THEME.get() }
}
/// Tells of everything in `More`.
pub(super) fn follow(tell: impl Fn() + Clone + 'static) {
    labels::on_change(tell.clone());
    let t = tell.clone();
    extras::on_change(move |_| t());
    icons::on_change(move || {
        THEME.set(THEME.get() + 1);
        tell()
    });
}

/// The picture for a place. A far folder is never opened for it.
fn picture(at: &Location, drive: Option<&Drive>) -> Option<gio::Icon> {
    let names: &[&str] = match (at, drive.map(|d| d.sign)) {
        (_, Some("hard_drive")) => &["drive-harddisk"],
        (_, Some("usb_stick")) => &["drive-removable-media-usb", "drive-removable-media", "drive-harddisk"],
        (_, Some("phone")) => &["phone"],
        (_, Some("camera")) => &["camera-photo"],
        (_, Some("circle")) => &["media-optical", "drive-optical"],
        (_, Some("music_note_2")) => &["multimedia-player"],
        (_, Some(_)) => &["folder-remote", "network-server"],
        (Location::Home, _) => &["user-home"],
        (Location::Trash, _) => &["user-trash"],
        (Location::Computer, _) => &["computer"],
        (Location::Uri(_), _) => &["network-workgroup", "folder-remote"],
        (Location::Folder(p), _) => return Some(icons::icon(&Entry { path: p.clone(), folder: true, ..Entry::default() })),
        _ => return None,
    };
    Some(gio::ThemedIcon::from_names(names).upcast())
}
/// The line with the sign and the name in a row.
fn line(b: &gtk::Button) -> Option<gtk::Box> {
    b.child().and_downcast()
}

impl Inner {
    /// In colour if that is switched on, and with a spot for a label. `pinned`: the picture no longer says so, a small pin does.
    pub(super) fn dress(&self, b: &gtk::Button, at: &Location, drive: Option<&Drive>, pinned: bool) {
        let Some(line) = line(b) else { return };
        let coloured = extras::extras().coloured;
        if let Some(i) = picture(at, drive).filter(|_| coloured) {
            line.first_child().iter().for_each(|old| line.remove(old));
            let image = gtk::Image::builder().paintable(&icons::lookup(&i, 16, self.root.scale_factor())).pixel_size(16).margin_start(17).accessible_role(gtk::AccessibleRole::Presentation).build();
            line.prepend(&image);
        }
        let mut end = vec![];
        if let Some(c) = at.folder().and_then(labels::of) {
            end.push(labels::spot(Some(c)).upcast::<gtk::Widget>());
            b.update_property(&[gtk::accessible::Property::Description(labels::color_name(c))]);
        }
        if pinned && coloured {
            let pin = icon::label("pin", 11);
            pin.add_css_class("dim");
            end.push(pin.upcast());
        }
        if let Some(last) = end.last() {
            last.set_margin_end(12);
        }
        end.iter().for_each(|w| {
            line.set_spacing(8);
            line.append(w)
        });
        if !end.is_empty() {
            // The room between the sign and the name stays as it is.
            line.first_child().iter().for_each(|w| w.set_margin_end(7));
        }
    }
    /// The labelled folders, below a row that folds them away. Nothing without labels.
    pub(super) fn favorites(&self, to: &gtk::Box) {
        let all = labels::all();
        if all.is_empty() {
            return;
        }
        let open = !store::load::<Folded>(FILE).folded.iter().any(|f| f == ID);
        let sign = |open: bool| if open { "chevron_down" } else { "chevron_right" };
        let head = row(sign(open), labels::favorites_text());
        head.add_css_class("favorites");
        head.update_state(&[gtk::accessible::State::Expanded(Some(open))]);
        let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
        for (i, (color, path)) in all.iter().enumerate() {
            body.append(&self.favorite(i, *color, path));
        }
        let fold = gtk::Revealer::builder().child(&body).reveal_child(open).transition_type(gtk::RevealerTransitionType::SlideDown).transition_duration(160).build();
        head.connect_clicked({
            let fold = fold.clone();
            move |head| {
                let open = !fold.reveals_child();
                fold.set_reveal_child(open);
                head.update_state(&[gtk::accessible::State::Expanded(Some(open))]);
                if let Some(s) = line(head).and_then(|l| l.first_child()).and_downcast::<gtk::Label>() {
                    icon::set(&s, sign(open), 16);
                }
                let mut f: Folded = store::load(FILE);
                f.folded.retain(|x| x != ID);
                if !open {
                    f.folded.push(ID.into());
                }
                store::save(FILE, &f);
            }
        });
        to.append(&head);
        to.append(&fold);
    }
    fn favorite(&self, i: usize, color: usize, path: &Path) -> gtk::Button {
        let at = Location::Folder(path.into());
        let name = at.title();
        let b = self.go_row("star", &name, &at);
        // Where a folder is pinned as well, the pinned row is the one that shows where the window is.
        let mut rows = self.rows.borrow_mut();
        rows.pop().into_iter().for_each(|r| rows.insert(0, r));
        drop(rows);
        if let Some(s) = line(&b).and_then(|l| l.first_child()) {
            s.set_margin_start(17 + INSET);
            s.add_css_class(&labels::class(color));
        }
        b.set_tooltip_text(path.to_str());
        b.update_property(&[gtk::accessible::Property::Description(labels::color_name(color))]);
        let (host, it) = (self.host.clone(), Place { name, sign: "star", at: at.clone(), own: false });
        on_menu(&b, move |w, x, y| menu::place(&host, w, x, y, &it));
        let to = (self.host.clone(), at);
        drops::accept(&b, move || Some(to.clone()));
        let drag = gtk::DragSource::builder().actions(gdk::DragAction::MOVE).content(&gdk::ContentProvider::for_value(&Favorite(path.into()).to_value())).build();
        drag.connect_drag_begin({
            let b = b.downgrade();
            move |d, _| d.set_icon(b.upgrade().map(|b| gtk::WidgetPaintable::new(Some(&b))).as_ref(), 20, 16)
        });
        b.add_controller(drag);
        b.add_controller(moves(&self.host, i));
        b
    }
}
/// Another favourite, dropped above or below the one at `i`.
fn moves(host: &Rc<dyn Host>, i: usize) -> gtk::DropTarget {
    let drop = gtk::DropTarget::new(Favorite::static_type(), gdk::DragAction::MOVE);
    let below = |t: &gtk::DropTarget, y: f64| t.widget().is_some_and(|w| y > f64::from(w.height()) / 2.0);
    let show = |t: &gtk::DropTarget, on: Option<bool>| {
        let Some(w) = t.widget() else { return };
        for (class, is) in [("above", on == Some(false)), ("below", on == Some(true))] {
            if is {
                w.add_css_class(class)
            } else {
                w.remove_css_class(class)
            }
        }
    };
    drop.connect_motion(move |t, _, y| {
        show(t, Some(below(t, y)));
        gdk::DragAction::MOVE
    });
    drop.connect_leave(move |t| show(t, None));
    let host = host.clone();
    drop.connect_drop(move |t, v, _, y| {
        show(t, None);
        let (Ok(Favorite(path)), gap) = (v.get::<Favorite>(), i + usize::from(below(t, y))) else { return false };
        // The rows are made anew, and this one is still in use.
        let host = host.clone();
        glib::idle_add_local_once(move || labels::told(&host, labels::move_to(&path, gap)));
        true
    });
    drop
}
/// What labels do to a side pane. It needs GTK, which only one test can have: see `window::strip`.
#[cfg(test)]
pub fn check(host: &Rc<dyn Host>, a: &Path, b: &Path) {
    let pane = super::SidePane::new(host.clone());
    let me = pane.0.clone();
    let rows = || me.rows.borrow().iter().map(|r| r.0.clone()).collect::<Vec<_>>();
    let many = |is: fn(&gtk::Widget) -> bool| {
        fn count(w: &gtk::Widget, is: fn(&gtk::Widget) -> bool) -> usize {
            let mut n = usize::from(is(w));
            let mut c = w.first_child();
            while let Some(w) = c {
                n += count(&w, is);
                c = w.next_sibling();
            }
            n
        }
        count(me.list.upcast_ref(), is)
    };
    let images = || many(|w| w.is::<gtk::Image>());
    let plain = rows().len();
    labels::set(a, Some(0)).unwrap();
    labels::set(b, Some(4)).unwrap();
    assert_eq!(rows().len(), plain + 2, "they are there at once");
    let favourite = |p: &Path| me.rows.borrow().iter().find(|r| r.0.folder() == Some(p)).map(|r| r.1.clone()).unwrap();
    let star = |p: &Path| line(favourite(p).downcast_ref().unwrap()).and_then(|l| l.first_child()).unwrap();
    assert!(star(a).has_css_class("label-red") && star(b).has_css_class("label-blue"));
    let y = |p: &Path| {
        let (mut n, mut w) = (0, favourite(p).prev_sibling());
        while let Some(x) = w {
            (n, w) = (n + 1, x.prev_sibling());
        }
        n
    };
    assert_eq!((y(a), y(b)), (0, 1));
    labels::move_to(b, 0).unwrap();
    assert_eq!((y(a), y(b)), (1, 0), "dragged above the other one");
    let red = || many(|w| w.has_css_class("label-red"));
    assert_eq!(red(), 1);
    smooth_fs::places::pin(a, None);
    assert_eq!(red(), 2, "the star, and a spot at the pinned folder");
    smooth_fs::places::unpin(a);
    labels::set(a, None).unwrap();
    labels::set(b, None).unwrap();
    assert_eq!(rows().len(), plain);
    assert_eq!(images(), 0);
    extras::change(|e| e.coloured = true);
    assert!(images() >= 3, "home, the trash and this computer at least");
    extras::change(|e| e.coloured = false);
    assert_eq!(images(), 0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_place_has_a_picture_but_what_is_no_place() {
        let name = |at: &Location, d: Option<&Drive>| picture(at, d).and_then(|i| IconExt::to_string(&i)).map(|s| s.to_string()).unwrap_or_default();
        assert!(name(&Location::Trash, None).contains("user-trash") && name(&Location::Home, None).contains("user-home"));
        assert!(name(&Location::Folder("/media/stick".into()), Some(&Drive { sign: "usb_stick", ..Drive::default() })).contains("removable"));
        assert!(name(&Location::Folder("/srv/work".into()), None).contains("folder"));
        assert_eq!(name(&Location::Recent, None), "", "it keeps its sign");
    }
}
