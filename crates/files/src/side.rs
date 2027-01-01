//! The pane on the left: places, pinned folders, drives with how full they are.
pub(crate) mod favorites;

use crate::window::names;
use crate::{drops, labels, menu, Cmd, Host, How};
use smooth_fs::drives::{self, Drive};
use smooth_fs::places::{self, Place};
use smooth_fs::{prefs, Location};
use smooth_kit::gtk::{self, gdk, prelude::*};
use smooth_kit::{dialog, fmt, glib, icon, store, task, theme};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

/// A pinned folder on its way to another place in the list.
#[derive(Clone, Debug, glib::Boxed)]
#[boxed_type(name = "SmoothFilesPin")]
struct Pin(PathBuf);

/// The sections that are closed, by their names here.
#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Folded {
    folded: Vec<String>,
}
const FILE: &str = "files-side.toml";
/// So near to the edge of a row, something is put between two of them.
const EDGE: f64 = 10.0;

#[derive(Clone)]
pub struct SidePane(Rc<Inner>);
struct Inner {
    root: gtk::ScrolledWindow,
    list: gtk::Box,
    host: Rc<dyn Host>,
    rows: RefCell<Vec<(Location, gtk::Widget)>>,
    at: RefCell<Location>,
    shown: RefCell<(Vec<Place>, Vec<Drive>, favorites::More)>,
    compact: Cell<bool>,
}
impl SidePane {
    pub fn new(host: Rc<dyn Host>) -> SidePane {
        theme::add_css(css);
        theme::add_css(labels::css);
        let list = gtk::Box::builder().orientation(gtk::Orientation::Vertical).margin_top(6).margin_bottom(8).build();
        let root = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).child(&list).build();
        root.add_css_class("pane");
        root.add_css_class("side");
        let me = Rc::new(Inner { root, list, host, rows: RefCell::default(), at: RefCell::new(Location::Home), shown: RefCell::default(), compact: Cell::new(prefs::settings().compact) });
        me.fill();
        let weak = Rc::downgrade(&me);
        follow(&me.root, move || {
            if let Some(m) = weak.upgrade() {
                m.fill()
            }
        });
        SidePane(me)
    }
    pub fn widget(&self) -> gtk::Widget {
        self.0.root.clone().upcast()
    }
    /// The window is here now.
    pub fn mark(&self, at: &Location) {
        self.0.at.replace(at.clone());
        self.0.mark();
    }
}

impl Inner {
    fn mark(&self) {
        let (at, rows) = (self.at.borrow(), self.rows.borrow());
        let on = nearest(&at, rows.iter().map(|r| &r.0));
        for (i, (_, w)) in rows.iter().enumerate() {
            if Some(i) == on {
                w.add_css_class("here")
            } else {
                w.remove_css_class("here")
            }
        }
    }
    fn fill(self: &Rc<Self>) {
        let now = (places::all(), drives::all(), favorites::now());
        let compact = prefs::settings().compact;
        // The free room changes all the time; a row under the pointer stays the same one for as long as it can.
        if *self.shown.borrow() == now && self.compact.replace(compact) == compact && self.list.first_child().is_some() {
            return;
        }
        if compact {
            self.list.add_css_class("compact")
        } else {
            self.list.remove_css_class("compact")
        }
        while let Some(c) = self.list.first_child() {
            self.list.remove(&c);
        }
        self.rows.borrow_mut().clear();
        let b = self.section("quick", names::quick_access());
        for (i, p) in now.0.iter().enumerate() {
            if p.at == Location::Trash {
                self.favorites(&b);
            }
            b.append(&self.place(i, p));
        }
        let b = self.section("drives", names::drives());
        for d in now.1.iter().filter(|d| !d.network) {
            b.append(&self.drive(d));
        }
        let b = self.section("network", names::network());
        for d in now.1.iter().filter(|d| d.network) {
            b.append(&self.drive(d));
        }
        let all = Location::Uri("network:///".into());
        let computers = self.go_row("globe", names::network_computers(), &all);
        self.dress(&computers, &all, None, false);
        b.append(&computers);
        let connect = row("plug_connected", names::connect());
        let host = self.host.clone();
        connect.connect_clicked(move |_| {
            let host = host.clone();
            task::spawn(async move {
                if let Some(a) = dialog::ask_text(&host.window(), names::connect_to(), "smb://", names::ok(), false).await {
                    let a = a.trim().to_string();
                    if a.contains("://") && !a.ends_with("://") {
                        host.go(Location::Uri(a), How::Here);
                    }
                }
            });
        });
        b.append(&connect);
        self.shown.replace(now);
        self.mark();
    }
    /// A heading that opens and closes what is below it.
    fn section(&self, id: &'static str, name: &str) -> gtk::Box {
        let open = !store::load::<Folded>(FILE).folded.iter().any(|f| f == id);
        let head = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        head.append(&gtk::Label::builder().label(name).xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).build());
        let sign = |open: bool| if open { "chevron_down" } else { "chevron_right" };
        let arrow = icon::label(sign(open), 14);
        head.append(&arrow);
        let b = gtk::Button::builder().child(&head).focus_on_click(false).build();
        b.add_css_class("section");
        let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let fold = gtk::Revealer::builder().child(&body).reveal_child(open).transition_type(gtk::RevealerTransitionType::SlideDown).transition_duration(160).build();
        b.connect_clicked({
            let fold = fold.clone();
            move |_| {
                let open = !fold.reveals_child();
                fold.set_reveal_child(open);
                icon::set(&arrow, sign(open), 14);
                let mut f: Folded = store::load(FILE);
                f.folded.retain(|x| x != id);
                if !open {
                    f.folded.push(id.into());
                }
                store::save(FILE, &f);
            }
        });
        self.list.append(&b);
        self.list.append(&fold);
        body
    }
    fn go_row(&self, sign: &'static str, name: &str, at: &Location) -> gtk::Button {
        let b = row(sign, name);
        opens(&b, &self.host, at);
        let (host, to) = (self.host.clone(), at.clone());
        let weak = b.downgrade();
        drops::held_over(&b, move |_, y| {
            // Between two rows something is pinned.
            let h = f64::from(weak.upgrade()?.height());
            (EDGE..h - EDGE).contains(&y).then(|| host.go(to.clone(), How::Here))
        });
        self.rows.borrow_mut().push((at.clone(), b.clone().upcast()));
        b
    }
    fn place(&self, i: usize, p: &Place) -> gtk::Button {
        let b = self.go_row(p.sign, &p.name, &p.at);
        self.dress(&b, &p.at, None, p.own);
        b.set_tooltip_text(p.at.folder().map(|f| f.to_string_lossy().into_owned()).as_deref());
        let (host, it) = (self.host.clone(), p.clone());
        on_menu(&b, move |w, x, y| menu::place(&host, w, x, y, &it));
        if !p.own {
            let to = (self.host.clone(), p.at.clone());
            drops::accept(&b, move || Some(to.clone()));
            return b;
        }
        if let Some(path) = p.at.folder().map(PathBuf::from) {
            let drag = gtk::DragSource::builder().actions(gdk::DragAction::MOVE).content(&gdk::ContentProvider::for_value(&Pin(path).to_value())).build();
            drag.connect_drag_begin({
                let b = b.downgrade();
                move |d, _| d.set_icon(b.upgrade().map(|b| gtk::WidgetPaintable::new(Some(&b))).as_ref(), 20, 16)
            });
            b.add_controller(drag);
        }
        self.pins(&b, i, &p.at);
        b
    }
    /// Files go into the folder; between two rows, folders become pinned ones.
    fn pins(&self, b: &gtk::Button, i: usize, to: &Location) {
        let drop = drops::target(drops::kinds().add_type(Pin::static_type()));
        let pin = |d: &gdk::Drop| d.formats().contains_type(Pin::static_type());
        // Above, below, or into it.
        let part = move |t: &gtk::DropTargetAsync, d: &gdk::Drop, y: f64| {
            let h = t.widget().map_or(30.0, |w| f64::from(w.height()));
            let edge = if pin(d) { h / 2.0 } else { EDGE };
            // What is in an archive is no folder yet that could be pinned.
            if drops::packed().is_some() {
                return None;
            }
            if y < edge {
                Some(false)
            } else if y > h - edge {
                Some(true)
            } else {
                None
            }
        };
        let show = |t: &gtk::DropTargetAsync, p: Option<Option<bool>>| {
            let Some(w) = t.widget() else { return };
            for (class, on) in [("above", p == Some(Some(false))), ("below", p == Some(Some(true))), ("into", p == Some(None))] {
                if on {
                    w.add_css_class(class)
                } else {
                    w.remove_css_class(class)
                }
            }
        };
        let held = |to: Location| {
            move |t: &gtk::DropTargetAsync, d: &gdk::Drop, _: f64, y: f64| {
                let p = part(t, d, y);
                show(t, Some(p));
                match p {
                    None => drops::over(d, &to),
                    Some(_) => drops::tell(if pin(d) { gdk::DragAction::MOVE } else { gdk::DragAction::COPY }),
                }
            }
        };
        drop.connect_drag_enter(held(to.clone()));
        drop.connect_drag_motion(held(to.clone()));
        drop.connect_drag_leave(move |t, _| show(t, None));
        let (host, to) = (self.host.clone(), to.clone());
        drop.connect_drop(move |t, d, x, y| {
            let p = part(t, d, y);
            show(t, None);
            let Some(above) = p else {
                return t.widget().is_some_and(|w| drops::take(d, &w, (x, y), &host, to.clone(), |_, _| ()));
            };
            let (at, d) = (i + usize::from(above), d.clone());
            task::spawn(async move {
                if pin(&d) {
                    let p = d.read_value_future(Pin::static_type(), glib::Priority::DEFAULT).await;
                    d.finish(gdk::DragAction::MOVE);
                    return p.ok().and_then(|v| v.get::<Pin>().ok()).iter().for_each(|p| places::pin(&p.0, Some(at)));
                }
                let from = drops::files(&d).await;
                // They stay where they are.
                d.finish(gdk::DragAction::COPY);
                let dirs = task::background(move || from.into_iter().filter(|p| p.is_dir()).collect::<Vec<_>>()).await;
                dirs.unwrap_or_default().iter().rev().for_each(|p| places::pin(p, Some(at)));
            });
            true
        });
        b.add_controller(drop);
    }
    fn drive(&self, d: &Drive) -> gtk::Widget {
        let b = match &d.root {
            Some(r) => {
                let at = Location::Folder(r.clone());
                let b = self.go_row(d.sign, &d.name, &at);
                self.dress(&b, &at, Some(d), false);
                b
            }
            None => {
                let b = row(d.sign, &d.name);
                b.add_css_class("asleep");
                let (host, id) = (self.host.clone(), d.id.clone());
                b.connect_clicked(move |_| host.run(Cmd::Mount(id.clone())));
                b
            }
        };
        let (host, it) = (self.host.clone(), d.clone());
        on_menu(&b, move |w, x, y| menu::drive(&host, w, x, y, &it));
        if let Some(to) = d.root.clone().map(Location::Folder) {
            let to = (self.host.clone(), to);
            drops::accept(&b, move || Some(to.clone()));
        }
        if let (Some(line), true) = (b.child(), d.total > 0) {
            b.set_child(None::<&gtk::Widget>);
            let all = gtk::Box::new(gtk::Orientation::Vertical, 0);
            line.add_css_class("name");
            all.append(&line);
            let bar = usage(d);
            bar.set_margin_start(48);
            bar.set_margin_end(14);
            all.append(&bar);
            let free = gtk::Label::builder().label(names::free_of(&fmt::size(d.free), &fmt::size(d.total))).xalign(0.0).margin_start(48).ellipsize(gtk::pango::EllipsizeMode::End).build();
            free.add_css_class("note");
            all.append(&free);
            b.set_child(Some(&all));
            b.add_css_class("drive");
        }
        if d.root.is_none() || !(d.can_eject || (d.can_unmount && (d.removable || d.network))) {
            return b.upcast();
        }
        let out = icon::button("arrow_exit", names::eject());
        out.add_css_class("out");
        out.set_halign(gtk::Align::End);
        out.set_valign(gtk::Align::Start);
        let (host, id) = (self.host.clone(), d.id.clone());
        out.connect_clicked(move |_| host.run(Cmd::Eject(id.clone())));
        let over = gtk::Overlay::builder().child(&b).build();
        over.add_overlay(&out);
        over.upcast()
    }
}

fn row(sign: &str, name: &str) -> gtk::Button {
    let line = gtk::Box::builder().spacing(15).build();
    let i = icon::label(sign, 16);
    i.set_margin_start(17);
    line.append(&i);
    line.append(&gtk::Label::builder().label(name).xalign(0.0).hexpand(true).margin_end(8).ellipsize(gtk::pango::EllipsizeMode::End).build());
    let b = gtk::Button::builder().child(&line).focus_on_click(false).build();
    b.add_css_class("place");
    b
}
/// A click goes there, the middle button or Ctrl opens a tab.
pub(crate) fn opens(b: &gtk::Button, host: &Rc<dyn Host>, at: &Location) {
    let (h, to) = (host.clone(), at.clone());
    b.connect_clicked(move |b| {
        let ctrl = b.display().default_seat().and_then(|s| s.keyboard()).is_some_and(|k| k.modifier_state().contains(gdk::ModifierType::CONTROL_MASK));
        h.go(to.clone(), if ctrl { How::Tab { front: false } } else { How::Here });
    });
    let click = gtk::GestureClick::builder().button(2).build();
    let (h, to) = (host.clone(), at.clone());
    click.connect_released(move |g, _, _, _| {
        g.set_state(gtk::EventSequenceState::Claimed);
        h.go(to.clone(), How::Tab { front: false });
    });
    b.add_controller(click);
}
pub(crate) fn on_menu(w: &impl IsA<gtk::Widget>, open: impl Fn(&gtk::Widget, f64, f64) + 'static) {
    let click = gtk::GestureClick::builder().button(3).build();
    click.connect_pressed(move |g, _, x, y| {
        g.set_state(gtk::EventSequenceState::Claimed);
        if let Some(w) = g.widget() {
            open(&w, x, y)
        }
    });
    w.add_controller(click);
}
/// How full a drive is. Red when there is hardly anything left.
pub(crate) fn usage(d: &Drive) -> gtk::ProgressBar {
    let used = 1.0 - d.free as f64 / d.total.max(1) as f64;
    let b = gtk::ProgressBar::builder().fraction(used.clamp(0.0, 1.0)).build();
    b.add_css_class("usage");
    if used > 0.9 {
        b.add_css_class("full");
    }
    b
}

type Hear = Rc<dyn Fn()>;
thread_local!(static HEAR: RefCell<Vec<(glib::WeakRef<gtk::Widget>, Hear)>> = const { RefCell::new(vec![]) });
/// Calls `f` when places, drives or the settings change, for as long as `w` is there.
pub(crate) fn follow(w: &impl IsA<gtk::Widget>, f: impl Fn() + 'static) {
    thread_local!(static ONCE: Cell<bool> = const { Cell::new(false) });
    if !ONCE.replace(true) {
        let tell = || {
            HEAR.with_borrow_mut(|h| h.retain(|(w, _)| w.upgrade().is_some()));
            let all: Vec<Hear> = HEAR.with_borrow(|h| h.iter().map(|(_, f)| f.clone()).collect());
            all.iter().for_each(|f| f());
        };
        places::on_change(tell);
        drives::on_change(tell);
        favorites::follow(tell);
        prefs::on_change(move |_| tell());
    }
    let weak = glib::WeakRef::new();
    weak.set(Some(w.upcast_ref::<gtk::Widget>()));
    HEAR.with_borrow_mut(|h| h.push((weak, Rc::new(f))));
}

/// The row the window is in: the same place, or the deepest folder above it.
fn nearest<'a>(at: &Location, rows: impl Iterator<Item = &'a Location>) -> Option<usize> {
    let dir = match at {
        Location::Folder(p) => Some(p.as_path()),
        Location::Archive { file, .. } => file.parent(),
        _ => None,
    };
    rows.enumerate()
        .filter_map(|(i, r)| match (dir, r) {
            (Some(d), Location::Folder(r)) => d.starts_with(r).then(|| (r.components().count(), i)),
            (None, r) => (r == at).then_some((0, i)),
            _ => None,
        })
        .max()
        .map(|(_, i)| i)
}

fn css(p: &theme::Pal) -> String {
    let c = theme::css;
    format!(
        "
.smooth .side button.section {{ background: transparent; color: {dim}; font-size: 12px; font-weight: 600; min-height: 38px; padding: 0 18px 0 17px; margin: 0 8px; border-radius: 10px; }}
.smooth .side button.section:hover {{ color: {text}; }}
/* The room between two rows belongs to them, so that something can be dropped there. */
.smooth button.place {{ background: transparent; background-clip: padding-box; color: {dim}; padding: 0; min-height: 30px; margin: 0 8px; border: 0 solid transparent; border-width: 2px 0; border-radius: 12px; }}
.smooth button.place:hover {{ background: {hover}; color: {text}; }}
.smooth button.place.here {{ background: {active}; color: {text}; }}
/* Not in the menu of the row, which hangs on it. */
.smooth button.place.here > box .icon {{ color: {accent}; }}
.smooth button.place.into, .smooth button.place:drop(active):not(.above):not(.below) {{ background: {chosen}; color: {text}; box-shadow: none; }}
.smooth button.place.above {{ box-shadow: 0 -2px 0 -1px {accent}; }}
.smooth button.place.below {{ box-shadow: 0 2px 0 -1px {accent}; }}
.smooth button.place.asleep {{ opacity: 0.6; }}
.smooth button.place.drive {{ min-height: 52px; }}
.smooth button.place .name {{ min-height: 27px; }}
.smooth .note {{ font-size: 11px; color: {dim}; }}
.smooth button.tool.out {{ min-width: 26px; min-height: 26px; margin: 4px 12px 0 0; }}
.smooth .compact button.section {{ min-height: 24px; }}
.smooth .compact button.place {{ min-height: 22px; }}
.smooth .compact button.place.drive {{ min-height: 42px; }}
.smooth .compact button.place .name {{ min-height: 20px; }}
.smooth progressbar.usage trough {{ min-width: 20px; min-height: 4px; background: {groove}; }}
.smooth progressbar.usage progress {{ min-width: 4px; min-height: 4px; background: {dim}; }}
.smooth progressbar.usage.full progress {{ background: {bad}; }}
",
        dim = c(p.dim), text = c(p.text), hover = c(p.hover), active = c(p.active), accent = c(p.accent), chosen = c(p.accent.alpha(0.3)), groove = c(p.bg.mix(p.text, 0.12)), bad = c(p.bad)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_deepest_row_is_the_one_we_are_in() {
        let f = |p: &str| Location::Folder(p.into());
        let rows = [Location::Home, f("/home/user/Music"), f("/home/user/Music/Live"), Location::Trash, f("/")];
        let at = |l: &Location| nearest(l, rows.iter());
        assert_eq!(at(&Location::Trash), Some(3));
        assert_eq!(at(&f("/home/user/Music/Live/2020")), Some(2));
        assert_eq!(at(&f("/home/user/Music/Livestock")), Some(1));
        assert_eq!(at(&f("/etc")), Some(4));
        assert_eq!(at(&Location::Recent), None);
        assert_eq!(at(&Location::Archive { file: "/home/user/Music/a.zip".into(), inside: "x".into() }), Some(1));
    }
}
