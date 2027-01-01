//! The address: parts one can click with menus between them, a text to edit, the search field and the filter.
use super::lay::{nice_width, put, Lay};
use super::{names, trail};
use crate::{drops, Host, How};
use smooth_fs::{prefs, search, Location};
use smooth_kit::gtk::{self, gdk, prelude::*};
use smooth_kit::{glib, icon, t, task, theme};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Parts,
    Text,
    Search,
    Filter,
}
/// Where a search looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    /// The folder and what is in it.
    #[default]
    Here,
    /// The drive it is on.
    Drive,
    All,
}
impl Scope {
    /// What the next click means. `drive`: there is more on it than the folder.
    fn next(self, drive: bool) -> Scope {
        match self {
            Scope::Here if drive => Scope::Drive,
            Scope::Here | Scope::Drive => Scope::All,
            Scope::All => Scope::Here,
        }
    }
    /// What a search is about that was begun in `folder`.
    pub fn of(self, folder: &Path) -> Option<PathBuf> {
        match self {
            Scope::Here => Some(folder.into()),
            Scope::Drive => Some(search::drive_of(folder).unwrap_or_else(|| folder.into())),
            Scope::All => None,
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Typed(String),
    /// While it is typed.
    Search {
        text: String,
        scope: Scope,
    },
    Filter(String),
    /// Escape.
    Leave(Mode),
    /// Enter or the arrow down in the search field: on to what was found.
    Down,
}
struct Part {
    at: Location,
    name: gtk::Button,
    gap: gtk::Button,
}
pub struct Address {
    pub root: Lay,
    host: Rc<dyn Host>,
    sign: gtk::Label,
    parts: RefCell<Vec<Part>>,
    more: gtk::Button,
    hidden: Cell<usize>,
    entry: gtk::Entry,
    scope: gtk::Button,
    looks: Cell<Scope>,
    /// The folder a search was begun in.
    under: RefCell<Option<PathBuf>>,
    at: RefCell<Location>,
    mode: Cell<Mode>,
    /// What is set by the program is not typed.
    quiet: Cell<bool>,
    wait: RefCell<Option<glib::SourceId>>,
    names: gtk::Popover,
    list: gtk::Box,
    found: RefCell<Vec<String>>,
    chosen: Cell<Option<usize>>,
    round: Cell<u64>,
    act: Box<dyn Fn(Act)>,
}

const HIGH: i32 = 36;

/// How many parts at the front have no room.
fn cut_off(widths: &[i32], room: i32, more: i32) -> usize {
    let all: i32 = widths.iter().sum();
    if all <= room {
        return 0;
    }
    let mut left = all + more;
    for (i, w) in widths.iter().enumerate().take(widths.len().saturating_sub(1)) {
        left -= w;
        if left <= room {
            return i + 1;
        }
    }
    widths.len().saturating_sub(1)
}

impl Address {
    pub fn new(host: &Rc<dyn Host>, act: impl Fn(Act) + 'static) -> Rc<Address> {
        theme::add_css(css);
        let root = Lay::high(HIGH);
        root.add_css_class("pill");
        let flat = |sign: &str, tip: &str| {
            let b = gtk::Button::builder().child(&icon::label(sign, 14)).tooltip_text(tip).focusable(false).build();
            b.add_css_class("gap");
            b
        };
        let entry = gtk::Entry::builder().has_frame(false).build();
        let scope = gtk::Button::builder().label("").tooltip_text(names::scope()).focusable(false).valign(gtk::Align::Center).build();
        scope.add_css_class("scope");
        let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let names = gtk::Popover::builder().has_arrow(false).autohide(false).can_focus(false).halign(gtk::Align::Start).position(gtk::PositionType::Bottom).child(&list).build();
        names.add_css_class("smooth");
        let me = Rc::new(Address {
            sign: icon::label("folder_open", 18),
            more: flat("more_horizontal", ""),
            root,
            host: host.clone(),
            parts: RefCell::default(),
            hidden: Cell::new(0),
            entry,
            scope,
            looks: Cell::default(),
            under: RefCell::default(),
            at: RefCell::new(Location::Home),
            mode: Cell::default(),
            quiet: Cell::new(false),
            wait: RefCell::default(),
            names,
            list,
            found: RefCell::default(),
            chosen: Cell::default(),
            round: Cell::new(0),
            act: Box::new(act),
        });
        me.sign.add_css_class("dim");
        me.root.add(&me.sign);
        me.root.add(&me.more);
        me.root.add(&me.entry);
        me.root.add(&me.scope);
        me.names.set_parent(&me.root);
        me.entry.set_visible(false);
        me.scope.set_visible(false);
        let weak = Rc::downgrade(&me);
        me.root.on_place({
            let weak = weak.clone();
            move |w, h| weak.upgrade().iter().for_each(|m| m.place(w, h))
        });
        me.root.connect_destroy({
            let names = me.names.clone();
            move |_| {
                if names.parent().is_some() {
                    names.unparent()
                }
            }
        });
        let click = gtk::GestureClick::new();
        click.connect_released({
            let weak = weak.clone();
            move |_, _, _, _| {
                let Some(m) = weak.upgrade().filter(|m| m.mode.get() == Mode::Parts) else { return };
                m.edit(None);
            }
        });
        me.root.add_controller(click);
        me.more.connect_clicked({
            let weak = weak.clone();
            move |b| {
                let Some(m) = weak.upgrade() else { return };
                let all = m.parts.borrow().iter().take(m.hidden.get()).rev().map(|p| (p.name.label().unwrap_or_default().into(), p.at.clone())).collect();
                m.menu(b, all);
            }
        });
        me.scope.connect_clicked({
            let weak = weak.clone();
            move |_| {
                let Some(m) = weak.upgrade() else { return };
                m.looks.set(m.looks.get().next(m.drive().is_some()));
                m.label_scope();
                m.entry.grab_focus_without_selecting();
                m.typed();
            }
        });
        me.entry.connect_changed({
            let weak = weak.clone();
            move |_| weak.upgrade().iter().filter(|m| !m.quiet.get()).for_each(|m| m.typed())
        });
        me.entry.connect_activate({
            let weak = weak.clone();
            move |_| weak.upgrade().iter().for_each(|m| m.enter())
        });
        let keys = gtk::EventControllerKey::builder().propagation_phase(gtk::PropagationPhase::Capture).build();
        keys.connect_key_pressed({
            let weak = weak.clone();
            move |_, k, _, mods| weak.upgrade().map_or(glib::Propagation::Proceed, |m| m.key(k, mods))
        });
        me.entry.add_controller(keys);
        let focus = gtk::EventControllerFocus::new();
        focus.connect_leave({
            let weak = weak.clone();
            move |_| {
                let weak = weak.clone();
                // Not when the whole window loses the keyboard, and not on the way to the list of names.
                glib::idle_add_local_once(move || {
                    let Some(m) = weak.upgrade() else { return };
                    let active = m.root.root().and_downcast::<gtk::Window>().is_some_and(|w| w.is_active());
                    if active && !m.has_keys() && m.mode.get() == Mode::Text {
                        m.parts();
                    }
                    m.names.popdown();
                });
            }
        });
        me.entry.add_controller(focus);
        me
    }
    pub fn mode(&self) -> Mode {
        self.mode.get()
    }
    pub fn has_keys(&self) -> bool {
        self.entry.state_flags().contains(gtk::StateFlags::FOCUS_WITHIN)
    }
    /// The drive of the folder, if that is not the one of the system: with it, it is the same as everywhere.
    fn drive(&self) -> Option<PathBuf> {
        self.under.borrow().as_deref().and_then(search::drive_of)
    }

    /// The window is here now.
    pub fn show(self: &Rc<Self>, at: &Location) {
        let same = *self.at.borrow() == *at;
        self.at.replace(at.clone());
        if let Location::Search(q) = at {
            let drive = self.drive();
            self.looks.set(match &q.folder {
                None => Scope::All,
                f if *f == drive => Scope::Drive,
                _ => Scope::Here,
            });
            if self.under.borrow().is_none() {
                self.under.replace(q.folder.clone());
            }
            if self.mode.get() != Mode::Search {
                self.switch(Mode::Search, &q.text);
            } else if !self.has_keys() && self.entry.text() != q.text {
                self.set_text(&q.text);
            }
            // The folder of this search is known only now.
            self.label_scope();
            return;
        }
        self.under.replace(at.folder().map(Into::into));
        if !same || self.parts.borrow().is_empty() {
            self.fill(at);
        }
        self.parts();
    }
    /// Shows the parts again.
    pub fn parts(&self) {
        self.names.popdown();
        self.switch(Mode::Parts, "");
    }
    /// The address as text. `with` is a letter that began it.
    pub fn edit(self: &Rc<Self>, with: Option<char>) {
        let text = with.map_or_else(|| self.at.borrow().address(), String::from);
        self.switch(Mode::Text, &text);
        self.entry.grab_focus();
        match with {
            Some(_) => {
                self.entry.set_position(-1);
                self.typed();
            }
            None => self.entry.select_region(0, -1),
        }
    }
    pub fn search(&self) {
        if self.mode.get() != Mode::Search {
            self.switch(Mode::Search, "");
        }
        self.entry.grab_focus();
    }
    pub fn filter(&self) {
        if self.mode.get() != Mode::Filter {
            self.switch(Mode::Filter, "");
        }
        self.entry.grab_focus();
    }
    fn set_text(&self, text: &str) {
        self.quiet.set(true);
        self.entry.set_text(text);
        self.quiet.set(false);
    }
    fn switch(&self, mode: Mode, text: &str) {
        self.stop_waiting();
        self.mode.set(mode);
        self.set_text(text);
        let on = mode != Mode::Parts;
        self.entry.set_visible(on);
        self.scope.set_visible(mode == Mode::Search);
        self.more.set_visible(!on);
        for p in self.parts.borrow().iter() {
            p.name.set_visible(!on);
            p.gap.set_visible(!on);
        }
        let sign = match mode {
            Mode::Search => "search",
            Mode::Filter => "filter",
            _ => match &*self.at.borrow() {
                Location::Folder(_) => "folder_open",
                at => at.sign(),
            },
        };
        icon::set(&self.sign, sign, 18);
        self.label_scope();
        self.root.queue_allocate();
    }
    fn label_scope(&self) {
        let here = self.under.borrow().clone();
        let looks = if here.is_none() { Scope::All } else { self.looks.get() };
        self.scope.set_label(match looks {
            Scope::Here => names::here(),
            Scope::Drive => names::this_drive(),
            Scope::All => names::all_drives(),
        });
        let hint = match (self.mode.get(), here.as_ref().and_then(|p| p.file_name())) {
            (Mode::Filter, _) => t!("Фильтр по имени", "Filter by name", de: "Nach Namen filtern", es: "Filtrar por nombre", fr: "Filtrer par nom", pl: "Filtruj według nazwy").into(),
            (Mode::Search, Some(n)) if looks == Scope::Here => names::search_in(&n.to_string_lossy()),
            (Mode::Search, _) => names::search().to_string(),
            _ => String::new(),
        };
        self.entry.set_placeholder_text(Some(&hint));
    }
    fn stop_waiting(&self) {
        if let Some(id) = self.wait.take() {
            id.remove();
        }
    }
    fn typed(self: &Rc<Self>) {
        let text = self.entry.text().to_string();
        match self.mode.get() {
            Mode::Filter => (self.act)(Act::Filter(text)),
            Mode::Text => self.complete(text),
            Mode::Search => {
                self.stop_waiting();
                let weak = Rc::downgrade(self);
                // A word is mostly typed in one go.
                let id = glib::timeout_add_local_once(Duration::from_millis(220), move || {
                    let Some(m) = weak.upgrade() else { return };
                    m.wait.take();
                    (m.act)(Act::Search { text: m.entry.text().into(), scope: m.looks.get() });
                });
                self.wait.replace(Some(id));
            }
            Mode::Parts => {}
        }
    }
    fn enter(self: &Rc<Self>) {
        match self.mode.get() {
            Mode::Text => {
                self.names.popdown();
                (self.act)(Act::Typed(self.entry.text().into()));
            }
            Mode::Search => {
                self.stop_waiting();
                (self.act)(Act::Search { text: self.entry.text().into(), scope: self.looks.get() });
                (self.act)(Act::Down);
            }
            Mode::Filter => (self.act)(Act::Down),
            Mode::Parts => {}
        }
    }
    fn key(self: &Rc<Self>, k: gdk::Key, mods: gdk::ModifierType) -> glib::Propagation {
        let plain = !mods.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK);
        let open = self.names.is_visible();
        match k {
            gdk::Key::Escape if open => self.names.popdown(),
            gdk::Key::Escape => (self.act)(Act::Leave(self.mode.get())),
            gdk::Key::Down | gdk::Key::Up if plain && open => self.choose(if k == gdk::Key::Down { 1 } else { -1 }),
            gdk::Key::Down if plain && matches!(self.mode.get(), Mode::Search | Mode::Filter) => (self.act)(Act::Down),
            gdk::Key::Tab if plain && self.mode.get() == Mode::Text => {
                let n = self.found.borrow().len();
                match self.chosen.get() {
                    Some(_) => {}
                    None if n > 0 => self.choose(1),
                    None => return glib::Propagation::Stop,
                }
                // On with what is in that folder.
                self.typed();
            }
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    }

    /// Folders that begin with what is typed.
    fn complete(self: &Rc<Self>, text: String) {
        let round = self.round.get() + 1;
        self.round.set(round);
        let base = self.at.borrow().folder().map_or_else(glib::home_dir, Into::into);
        let hidden = prefs::settings().hidden;
        let weak = Rc::downgrade(self);
        task::spawn(async move {
            let found = task::background(move || begin_with(&text, base, hidden)).await.unwrap_or_default();
            let Some(m) = weak.upgrade().filter(|m| m.round.get() == round && m.mode.get() == Mode::Text && m.has_keys()) else { return };
            m.offer(found);
        });
    }
    fn offer(self: &Rc<Self>, found: Vec<String>) {
        while let Some(c) = self.list.first_child() {
            self.list.remove(&c);
        }
        self.chosen.set(None);
        for (i, f) in found.iter().enumerate() {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            row.append(&icon::label("folder", 16));
            row.append(&gtk::Label::builder().label(f.as_str()).ellipsize(gtk::pango::EllipsizeMode::Start).xalign(0.0).build());
            let b = gtk::Button::builder().child(&row).focusable(false).build();
            b.add_css_class("row");
            let weak = Rc::downgrade(self);
            b.connect_clicked(move |_| {
                let Some(m) = weak.upgrade() else { return };
                let to = m.found.borrow().get(i).cloned();
                m.names.popdown();
                to.into_iter().for_each(|t| (m.act)(Act::Typed(t)));
            });
            self.list.append(&b);
        }
        let any = !found.is_empty();
        self.found.replace(found);
        if any {
            self.names.set_pointing_to(Some(&gdk::Rectangle::new(0, 0, 1, self.root.height())));
            self.list.set_size_request(360.min(self.root.width() - 12).max(120), -1);
            self.names.popup();
        } else {
            self.names.popdown();
        }
    }
    fn choose(&self, by: i32) {
        let n = self.found.borrow().len() as i32;
        if n == 0 {
            return;
        }
        let to = (self.chosen.get().map_or(if by > 0 { -1 } else { n }, |i| i as i32) + by).rem_euclid(n);
        self.chosen.set(Some(to as usize));
        let mut row = self.list.first_child();
        let mut i = 0;
        while let Some(r) = row {
            if i == to {
                r.add_css_class("on")
            } else {
                r.remove_css_class("on")
            }
            row = r.next_sibling();
            i += 1;
        }
        let text = self.found.borrow()[to as usize].clone();
        self.set_text(&format!("{}/", text.trim_end_matches('/')));
        self.entry.set_position(-1);
    }

    fn fill(self: &Rc<Self>, at: &Location) {
        for p in self.parts.take() {
            p.name.unparent();
            p.gap.unparent();
        }
        let crumbs = at.crumbs();
        let last = crumbs.len().saturating_sub(1);
        let parts = crumbs
            .into_iter()
            .enumerate()
            .map(|(i, (name, at))| {
                let b = gtk::Button::builder().label(name).focusable(false).build();
                b.add_css_class("part");
                if let Some(l) = b.child().and_downcast::<gtk::Label>() {
                    l.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
                    l.set_max_width_chars(36);
                }
                if i == last {
                    b.add_css_class("last");
                }
                let click = gtk::GestureClick::builder().button(0).build();
                let (host, to) = (self.host.clone(), at.clone());
                let weak = Rc::downgrade(self);
                click.connect_released(move |g, _, x, y| match g.current_button() {
                    // The last part is this place: that edits the address, as the empty space does.
                    1 if i == last => weak.upgrade().iter().for_each(|m| m.edit(None)),
                    1 if g.current_event_state().contains(gdk::ModifierType::CONTROL_MASK) => host.go(to.clone(), How::Tab { front: false }),
                    1 => host.go(to.clone(), How::Here),
                    2 => host.go(to.clone(), How::Tab { front: false }),
                    3 => g.widget().iter().for_each(|w| super::place_menu(&host, w, x, y, &to, vec![])),
                    _ => {}
                });
                click.set_propagation_phase(gtk::PropagationPhase::Capture);
                b.add_controller(click);
                drops::accept(&b, {
                    let (host, at) = (self.host.clone(), at.clone());
                    move || Some((host.clone(), at.clone()))
                });
                drops::held_over(&b, {
                    let (host, at) = (self.host.clone(), at.clone());
                    move |_, _| {
                        host.go(at.clone(), How::Here);
                        None
                    }
                });
                let gap = gtk::Button::builder().child(&icon::label("chevron_right", 12)).focusable(false).build();
                gap.add_css_class("gap");
                let weak = Rc::downgrade(self);
                gap.connect_clicked({
                    let at = at.clone();
                    move |b| weak.upgrade().iter().for_each(|m| m.below(b, &at))
                });
                self.root.add(&b);
                self.root.add(&gap);
                Part { at, name: b, gap }
            })
            .collect();
        self.parts.replace(parts);
    }
    /// The menu of a gap: the folders in the part before it.
    fn below(self: &Rc<Self>, on: &gtk::Button, at: &Location) {
        let (at, on, weak) = (at.clone(), on.clone(), Rc::downgrade(self));
        let hidden = prefs::settings().hidden;
        task::spawn(async move {
            let here = at.clone();
            let all = task::background(move || {
                let mut all = vec![];
                let _ = smooth_fs::listing::read(&here, hidden, &smooth_fs::Cancel::default(), &mut |p| all.extend(p.into_iter().filter(|e| e.folder)));
                all.sort_by(|a, b| smooth_fs::listing::compare(a, b, Default::default()));
                all
            });
            let all: Vec<_> = all
                .await
                .unwrap_or_default()
                .into_iter()
                .map(|e| {
                    let to = match &at {
                        Location::Archive { file, .. } => Location::Archive { file: file.clone(), inside: e.inside.clone().unwrap_or_default() },
                        _ => Location::Folder(e.path),
                    };
                    (e.name, to)
                })
                .collect();
            if let Some(m) = weak.upgrade().filter(|_| !all.is_empty()) {
                m.menu(&on, all);
            }
        });
    }
    fn menu(&self, on: &gtk::Button, all: Vec<(String, Location)>) {
        let host = self.host.clone();
        super::long_menu(on, all.into_iter().map(|(n, at)| ("folder", n, at)).collect(), move |at| host.go(at, How::Here));
    }

    fn place(&self, w: i32, h: i32) {
        put(&self.sign, 15, 0, 18, h);
        let left = 40;
        if self.mode.get() != Mode::Parts {
            let chip = if self.scope.is_visible() { nice_width(&self.scope) } else { 0 };
            put(&self.entry, left - 10, 0, (w - left - chip - 4).max(20), h);
            put(&self.scope, w - chip - 6, 0, chip, h);
            return;
        }
        let parts = self.parts.borrow();
        let widths: Vec<_> = parts.iter().map(|p| nice_width(&p.name) + GAPW).collect();
        let room = w - left - 8;
        let cut = cut_off(&widths, room, GAPW);
        self.hidden.set(cut);
        let mut x = left;
        put(&self.more, x, 6, if cut > 0 { GAPW } else { 0 }, h - 12);
        if cut > 0 {
            x += GAPW;
        }
        for (i, (p, wide)) in parts.iter().zip(&widths).enumerate() {
            let wide = if i < cut { 0 } else { (wide - GAPW).min((w - 8 - x).max(0)) };
            put(&p.name, x, 4, wide, h - 8);
            x += wide;
            let last = i + 1 == parts.len();
            put(&p.gap, x, 6, if i < cut || last { 0 } else { GAPW }, h - 12);
            if i >= cut {
                x += GAPW;
            }
        }
    }
}
const GAPW: i32 = 20;

/// Full paths of up to twelve folders. What begins with it comes before what only has it somewhere.
fn begin_with(text: &str, base: PathBuf, hidden: bool) -> Vec<String> {
    let Some((dir, name)) = trail::split(text, &base) else { return vec![] };
    let low = name.to_lowercase();
    let Ok(all) = std::fs::read_dir(&dir) else { return vec![] };
    let mut found: Vec<(bool, String)> = all
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            let l = n.to_lowercase();
            let first = l.starts_with(&low);
            let seen = hidden || name.starts_with('.') || !n.starts_with('.');
            (seen && (first || (low.len() > 1 && l.contains(&low))) && e.path().is_dir()).then_some((!first, n))
        })
        .collect();
    found.sort_by_key(|(later, n)| (*later, n.to_lowercase()));
    found.truncate(12);
    found.into_iter().map(|(_, n)| dir.join(n).to_string_lossy().into_owned()).collect()
}
fn css(p: &theme::Pal) -> String {
    format!(
        ".smooth .pill {{ background: {field}; border-radius: 6px; }}
.smooth .pill button.part {{ background: transparent; padding: 0 5px; min-height: 28px; min-width: 0; border-radius: 5px; color: {soft}; }}
.smooth .pill button.part.last {{ color: {text}; }}
.smooth .pill button.part:hover, .smooth .pill button.gap:hover, .smooth .pill button.part:drop(active) {{ background: {hover}; color: {text}; }}
.smooth .pill button.gap {{ background: transparent; padding: 0; min-width: 20px; min-height: 24px; border-radius: 5px; color: {dim}; }}
.smooth .pill entry, .smooth .pill entry:focus-within {{ background: transparent; box-shadow: none; border-radius: 0; }}
.smooth .pill button.scope {{ background: {hover}; color: {dim}; padding: 0 10px; min-height: 24px; border-radius: 6px; font-size: 12px; }}
popover.smooth button.row.on {{ background: {active}; }}
",
        field = theme::css(p.field),
        soft = theme::css(p.text.mix(p.dim, 0.35)),
        text = theme::css(p.text),
        dim = theme::css(p.dim),
        hover = theme::css(p.hover),
        active = theme::css(p.active),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scope_goes_round() {
        let round = |drive| [Scope::Here, Scope::Drive, Scope::All].map(|s| s.next(drive));
        assert_eq!(round(true), [Scope::Drive, Scope::All, Scope::Here]);
        assert_eq!(round(false), [Scope::All, Scope::All, Scope::Here]);
        let f = Path::new("/no such folder");
        assert_eq!([Scope::Here, Scope::Drive, Scope::All].map(|s| s.of(f)), [Some(f.into()), Some(f.into()), None]);
    }
    #[test]
    fn the_last_parts_stay_when_room_is_short() {
        assert_eq!(cut_off(&[50, 60, 70], 200, 20), 0);
        assert_eq!(cut_off(&[50, 60, 70], 160, 20), 1);
        assert_eq!(cut_off(&[50, 60, 70], 100, 20), 2);
        assert_eq!(cut_off(&[50, 60, 70], 10, 20), 2, "the last one is always there");
        assert_eq!(cut_off(&[], 10, 20), 0);
    }
    #[test]
    fn names_that_begin_so_come_first() {
        let dir = std::env::temp_dir().join(format!("smooth-names-{}", std::process::id()));
        for n in ["Photos", "my photos", ".photos", "Music"] {
            std::fs::create_dir_all(dir.join(n)).unwrap();
        }
        std::fs::write(dir.join("photo.txt"), "").unwrap();
        let names = |t: &str| begin_with(t, dir.clone(), false).iter().map(|p| p.rsplit('/').next().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(names("pho"), ["Photos", "my photos"]);
        assert_eq!(names(".ph"), [".photos"]);
        assert_eq!(names("zz"), [""; 0]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
