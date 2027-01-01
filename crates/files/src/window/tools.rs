//! The row of buttons, with the address in it if the window is wide, and below it otherwise.
use super::address::Address;
use super::lay::{nice_width, put, Lay};
use super::{keymap, names};
use crate::{Cmd, Host};
use smooth_fs::prefs::Look;
use smooth_kit::gtk::{self, prelude::*};
use smooth_kit::icon;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// What the buttons can do now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Can {
    pub back: bool,
    pub forward: bool,
    pub up: bool,
    /// New things can be made here.
    pub make: bool,
    /// Something is chosen, and it can be changed.
    pub change: bool,
    pub copy: bool,
    pub paste: bool,
    /// There are files here at all, and not the start page.
    pub files: bool,
    pub details: bool,
}
pub struct Tools {
    pub root: Lay,
    pub back: gtk::Button,
    pub forward: gtk::Button,
    up: gtk::Button,
    reload: gtk::Button,
    new: gtk::Button,
    new_text: gtk::Label,
    search: gtk::Button,
    sort: gtk::Button,
    view: gtk::Button,
    details: gtk::Button,
    more: gtk::Button,
    cmds: Vec<(gtk::Button, Cmd)>,
    address: Rc<Address>,
    /// None until it was told for the first time.
    can: Cell<Option<Can>>,
    look: RefCell<Look>,
}

const ROW: i32 = 48;
const SIZE: i32 = 36;
const STEP: i32 = 40;
const PAD: i32 = 12;
const TOP: i32 = 4;

/// The path and all buttons need that much before they share a row.
fn two_rows(w: i32) -> bool {
    w < 1100
}
#[derive(Debug, Default, PartialEq)]
struct Places {
    /// Back, forward, up, reload; -1 is hidden.
    left: [i32; 4],
    /// More, details, view, sort, search.
    right: [i32; 5],
    new: (i32, i32),
    cmds: Vec<i32>,
    pill: (i32, i32),
}
/// Which buttons there are, and where. What is needed most stays the longest.
fn places(w: i32, new_w: i32, can_new: bool, cmds: usize) -> Places {
    let pad = PAD.min(((w - SIZE) / 2).max(0));
    let slots = (w - 2 * pad + STEP - SIZE) / STEP;
    let mut p = Places { new: (-1, 0), ..Places::default() };
    let mut x = pad;
    for (at, least) in p.left.iter_mut().zip([2, 5, 4, 6]) {
        *at = if slots < least { -1 } else { x };
        x += if slots < least { 0 } else { STEP };
    }
    let mut r = w - pad - SIZE;
    for (at, least) in p.right.iter_mut().zip([1, 8, 7, 10, 3]) {
        *at = if slots < least { -1 } else { r };
        r -= if slots < least { 0 } else { STEP };
    }
    let search = if p.right[4] < 0 { w - pad } else { p.right[4] };
    let mut start = x - STEP + SIZE + 8;
    if can_new && slots >= 9 {
        let room = search - x - 8;
        let wide = if new_w <= room { new_w } else { SIZE };
        if wide <= room {
            p.new = (x + 2, wide);
            start = x + 2 + wide + 8;
        }
    }
    let limit = search - 8 - if two_rows(w) { 0 } else { 128 };
    if slots >= 8 {
        p.cmds = (0..cmds as i32).map(|i| start + i * STEP).take_while(|x| x + SIZE <= limit).collect();
    }
    p.pill = if two_rows(w) {
        (PAD.min(w / 2), (w - 2 * PAD).max(0))
    } else {
        let x = p.cmds.last().map_or(start, |x| x + SIZE + 8);
        (x, search - 8 - x)
    };
    p
}

impl Tools {
    pub fn new(host: &Rc<dyn Host>, address: Rc<Address>) -> Rc<Tools> {
        let root = Lay::new(|o, w| match o {
            gtk::Orientation::Vertical => {
                let h = if w >= 0 && !two_rows(w) { ROW } else { ROW + 44 };
                (h, h)
            }
            _ => (0, 0),
        });
        let button = |sign: &str, tip: &str, keys: &str| {
            // The keys by the name of their action, or as they are for those that cannot be changed.
            let (name, keys) = (tip.to_string(), keys.to_string());
            let tip = move || match keymap::of(&keys) {
                k if !k.is_empty() => format!("{name} ({k})"),
                _ if keys.contains('+') => format!("{name} ({keys})"),
                _ => name.clone(),
            };
            let b = icon::button(sign, &tip());
            b.connect_query_tooltip(move |_, _, _, _, t| {
                t.set_text(Some(&tip()));
                true
            });
            b.set_focusable(false);
            root.add(&b);
            b
        };
        let run = |b: &gtk::Button, c: Cmd| {
            let host = host.clone();
            b.connect_clicked(move |_| host.run(c.clone()));
        };
        let back = button("arrow_left", names::back(), "back");
        let forward = button("arrow_right", names::forward(), "forward");
        let up = button("arrow_up", names::up(), "parent");
        let reload = button("arrow_clockwise", names::reload(), "refresh");
        let new = button("add", names::new(), "");
        let line = gtk::Box::builder().spacing(6).halign(gtk::Align::Center).build();
        let new_text = gtk::Label::new(Some(names::new()));
        line.append(&icon::label("add", 20));
        line.append(&new_text);
        line.append(&icon::label("chevron_down", 12));
        new.set_child(Some(&line));
        let cmds: Vec<_> = [
            ("cut", names::cut(), "Ctrl+X", Cmd::Cut),
            ("copy", names::copy(), "Ctrl+C", Cmd::Copy),
            ("clipboard_paste", names::paste(), "Ctrl+V", Cmd::Paste),
            ("rename", names::rename(), "rename", Cmd::Rename),
            ("delete", names::delete(), "delete", Cmd::Trash),
            ("window_console", names::terminal(), "terminal", Cmd::Terminal),
        ]
        .into_iter()
        .map(|(sign, tip, keys, c)| {
            let b = button(sign, tip, keys);
            run(&b, c.clone());
            (b, c)
        })
        .collect();
        let search = button("search", names::search(), "search");
        let sort = button("arrow_sort", names::sort(), "");
        let view = button("grid", names::view(), "");
        let details = button("info", names::details(), "Alt+P");
        let more = button("more_horizontal", names::more(), "");
        for (b, c) in [(&back, Cmd::Back), (&forward, Cmd::Forward), (&up, Cmd::Up), (&reload, Cmd::Reload), (&search, Cmd::Search), (&details, Cmd::DetailsPane)] {
            run(b, c);
        }
        root.add(&address.root);
        let me = Rc::new(Tools { root, back, forward, up, reload, new, new_text, search, sort, view, details, more, cmds, address, can: Cell::default(), look: RefCell::default() });
        let weak = Rc::downgrade(&me);
        me.root.on_place({
            let weak = weak.clone();
            move |w, h| weak.upgrade().iter().for_each(|m| m.place(w, h))
        });
        type Open = fn(&Rc<dyn Host>, &gtk::Widget, &Look);
        let menus: [(&gtk::Button, Open); 4] = [
            (&me.new, |h, on, _| crate::menu::new(h, on)),
            (&me.sort, |h, on, l| crate::menu::sort(h, on, 0.0, f64::from(on.height()) + 3.0, l)),
            (&me.view, crate::menu::view),
            (&me.more, crate::menu::more),
        ];
        for (b, open) in menus {
            let (weak, host) = (weak.clone(), host.clone());
            b.connect_clicked(move |b| {
                let Some(m) = weak.upgrade() else { return };
                let look = m.look.borrow().clone();
                open(&host, b.upcast_ref(), &look);
            });
        }
        me
    }
    pub fn set(&self, can: Can, look: Look) {
        self.look.replace(look);
        if self.can.replace(Some(can)) == Some(can) && self.root.is_mapped() {
            return;
        }
        self.back.set_sensitive(can.back);
        self.forward.set_sensitive(can.forward);
        self.up.set_sensitive(can.up);
        self.sort.set_sensitive(can.files);
        self.view.set_sensitive(can.files);
        for (b, c) in &self.cmds {
            b.set_sensitive(match c {
                Cmd::Cut | Cmd::Rename | Cmd::Trash => can.change,
                Cmd::Copy => can.copy,
                Cmd::Paste => can.make && can.paste,
                _ => can.make,
            });
        }
        if can.details {
            self.details.add_css_class("on")
        } else {
            self.details.remove_css_class("on")
        }
        self.root.queue_allocate();
    }
    fn place(&self, w: i32, _h: i32) {
        let can = self.can.get().unwrap_or_default();
        let wide = nice_width(&self.new_text) + 54;
        let p = places(w, wide.max(74), can.make, if can.files { self.cmds.len() } else { 0 });
        let at = |b: &gtk::Button, x: i32, w: i32| put(b, x, TOP, if x < 0 { 0 } else { w }, SIZE);
        for (b, x) in [&self.back, &self.forward, &self.up, &self.reload].into_iter().zip(p.left) {
            at(b, x, SIZE);
        }
        for (b, x) in [&self.more, &self.details, &self.view, &self.sort, &self.search].into_iter().zip(p.right) {
            at(b, x, SIZE);
        }
        at(&self.new, p.new.0, p.new.1);
        for (i, (b, _)) in self.cmds.iter().enumerate() {
            at(b, p.cmds.get(i).copied().unwrap_or(-1), SIZE);
        }
        put(&self.address.root, p.pill.0, if two_rows(w) { ROW } else { TOP }, p.pill.1, SIZE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_never_lie_on_each_other() {
        for w in 40..1600 {
            let p = places(w, 86, true, 6);
            let mut all: Vec<(i32, i32)> = p.left.iter().chain(&p.right).chain(&p.cmds).filter(|x| **x >= 0).map(|x| (*x, SIZE)).collect();
            if p.new.0 >= 0 {
                all.push(p.new);
            }
            if !two_rows(w) {
                all.push(p.pill);
                assert!(p.pill.1 >= 120, "{w}: {p:?}");
            }
            all.sort();
            assert!(all.windows(2).all(|a| a[0].0 + a[0].1 <= a[1].0), "{w}: {p:?}");
            assert!(all.iter().all(|(x, s)| x + s <= w), "{w}: {p:?}");
            assert!(p.right[0] >= 0, "{w}: the menu is always there");
        }
    }
    #[test]
    fn a_wide_window_shows_everything() {
        let p = places(1084, 86, true, 6);
        assert_eq!((p.left, p.cmds.len(), p.pill), ([12, 52, 92, 132], 6, (12, 1060)));
        assert!(p.right.iter().all(|x| *x > 0));
    }
}
