//! Settings. Each page is a list of rows; every change applies at once.
use super::bar::{limit, utc};
use crate::state::*;
use crate::ui::*;
use smooth_core::config::*;
use smooth_core::date::minutes;
use smooth_core::i18n::{english, plural, tr};
use smooth_core::release::Version;
use smooth_core::search::mentions;
use smooth_core::usage::seats;
use smooth_core::{rect, Rect};
use std::rc::Rc;

pub const W: f32 = 880.0;
pub const H: f32 = 620.0;
// The measures of the window of the task manager.
/// The title bar, and the button in it that closes the window.
const TITLE: f32 = 32.0;
const CLOSE: f32 = 46.0;
/// The name of the page, with a line below it. Above that and on the title bar the window can be taken hold of.
const BAND: f32 = 52.0;
const HANDLE: f32 = TITLE + BAND;
/// The pages on the left: how wide they are, one of them, and the column of their signs.
const NAV: f32 = 220.0;
const STEP: f32 = 39.0;
const SIGNS: f32 = 48.0;
/// Around the cards, inside of one, and between two of them.
const EDGE: f32 = 20.0;
const ROW_PAD: f32 = 16.0;
const APART: f32 = 20.0;
const ROW_RADIUS: f32 = 14.0;
/// A row with only its name, and one that explains itself.
const LOW: f32 = 48.0;
const HIGH: f32 = 56.0;

fn page(p: Page) -> (char, &'static str) {
    match p {
        Page::General => (g::SETTINGS, tr("General")),
        Page::Look => (g::BRUSH, tr("Appearance")),
        Page::Bar => (g::APPS, tr("Bar")),
        Page::Home => (g::HOME, tr("Home panel")),
        Page::Search => (g::SEARCH, tr("Start and search")),
        Page::Alerts => (g::BELL, tr("Notifications")),
        Page::Keys => (g::KEYBOARD, tr("Shortcuts")),
        Page::Ai => (g::BOLT, tr("AI limits")),
        Page::Feeds => (g::GLOBE, tr("Weather and accounts")),
        Page::Privacy => (g::SHIELD, tr("Privacy")),
        Page::About => (g::INFO, tr("About")),
    }
}

/// Whether the window is taken hold of this far below its top, where nothing else is.
pub fn holds(y: f32) -> bool {
    y < HANDLE
}

pub fn draw(ui: &mut Ui, p: Page) {
    let c = ui.c;
    let mut a = ui.p.area();
    let mut title = a.cut_top(TITLE);
    let close = title.cut_right(CLOSE);
    ui.p.cross(close.cx(), close.cy(), 5.0, 1.2, c.text);
    let s = ui.spot(close, tr("Close"), 0.0, Act::Close);
    (s.glow, s.hot) = (None, true);
    title.cut_left(10.0);
    ui.p.icon(g::SETTINGS, title.cut_left(16.0), 13.0, c.text);
    title.cut_left(8.0);
    ui.text(tr("Settings"), title, 13.0, 400, c.dim);

    let mut nav = a.cut_left(NAV);
    if let Some(p) = ui.app {
        ui.p.fill(nav, 0.0, p.nav());
    }
    let finding = finding(ui.st);
    find(ui, nav.cut_top(BAND).inset(12.0, 0.0));
    let step = (nav.h / Page::ALL.len() as f32).min(STEP);
    for x in Page::ALL {
        let r = nav.cut_top(step).inset(4.0, 2.0);
        let on = x == p && !finding;
        let (gl, name) = page(x);
        if on {
            ui.out.ring = Some((r, 10.0));
        }
        ui.spot(r, name, 10.0, Act::Open(What::Settings(x))).role = Role::Radio(on);
        ui.p.icon(gl, rect(r.x - 4.0, r.y, SIGNS, r.h), 16.0, if on { c.accent } else { c.text });
        ui.text(name, rect(r.x - 4.0 + SIGNS, r.y, r.w - SIGNS, r.h), 13.0, 400, c.text);
        if x == Page::About && ui.st.update.newer().is_some() {
            ui.p.circle(r.right() - 14.0, r.cy(), 3.5, c.accent);
        }
    }
    let head = a.cut_top(BAND);
    ui.p.fill(rect(head.x, head.bottom() - 1.0, head.w, 1.0), 0.0, c.line);
    ui.text(if finding { tr("Find a setting") } else { page(p).1 }, head.inset(EDGE, 0.0), 21.0, 400, c.text);
    let h = plan(ui, p, a.w).h;
    if finding && h == 0.0 {
        return ui.empty(a, g::SEARCH, tr("Nothing found"), ui.st.draft(Field::Find));
    }
    ui.out.body = Some((a, h));
}
/// The search, with its sign at the end as in the task manager.
fn find(ui: &mut Ui, a: Rect) {
    let r = rect(a.x, a.y + 8.0, a.w, 32.0);
    let Some(p) = ui.app else { return };
    ui.p.fill(r, 10.0, p.search());
    if ui.st.field == Some(Field::Find) {
        ui.p.clip(rect(r.x, r.bottom() - 2.0, r.w, 2.0));
        ui.p.fill(r, 10.0, p.accent);
        ui.p.unclip();
    }
    let s = ui.spot(r, tr("Find a setting"), 10.0, Act::Field(Field::Find));
    (s.role, s.glow) = (Role::Field, None);
    if ui.st.draft(Field::Find).is_empty() {
        ui.p.icon(g::SEARCH, rect(r.right() - 26.0, r.y, 14.0, r.h), 14.0, p.dim);
    } else {
        // What was typed can also be cleared with the mouse.
        let x = rect(r.right() - 31.0, r.cy() - 12.0, 24.0, 24.0);
        ui.p.cross(x.cx(), x.cy(), 4.0, 1.2, p.dim);
        ui.spot(x, tr("Clear the search"), 6.0, Act::Clear(Field::Find));
    }
    ui.edit(rect(r.x + 12.0, r.y, r.w - 46.0, r.h), Field::Find, tr("Find a setting"), 13.0);
}

/// Where the cards of a page are and how high it is, `w` wide.
fn plan(ui: &mut Ui, p: Page, w: f32) -> Plan {
    let mut l = List::new(ui, w, true);
    l.fill(p);
    l.end();
    let h = l.a.y;
    Plan { cards: l.cards, h: if h > 0.0 { h + APART } else { 0.0 } }
}
struct Plan {
    /// Each with the tops of its rows but the first.
    cards: Vec<(Rect, Vec<f32>)>,
    h: f32,
}

pub fn body(ui: &mut Ui, p: Page) {
    let w = ui.p.area().w;
    for (r, rows) in plan(ui, p, w).cards {
        ui.p.fill(r, ROW_RADIUS, ui.c.card);
        for y in rows {
            ui.p.fill(rect(r.x, y, r.w, 1.0), 0.0, ui.app.map_or(ui.c.line, |p| p.split()));
        }
    }
    List::new(ui, w, false).fill(p);
}

/// Whether something is looked for, instead of a page being shown.
pub fn finding(st: &State) -> bool {
    !st.draft(Field::Find).trim().is_empty()
}

struct List<'u, 'a, 'p> {
    ui: &'u mut Ui<'a, 'p>,
    /// What is left of the page, from where the next thing goes.
    a: Rect,
    /// Only to find out where everything goes.
    dry: bool,
    last: Last,
    cards: Vec<(Rect, Vec<f32>)>,
    /// Set while only the rows are wanted that have to do with what is looked for.
    find: Option<Find>,
}
/// What the next thing goes below.
#[derive(Clone, Copy, PartialEq)]
enum Last {
    Nothing,
    Name,
    Row,
    Note,
}
struct Find {
    page: Page,
    /// Its name stands above its first row already.
    named: bool,
    section: String,
}

type Pick<'x> = (&'x str, bool, Change);

impl<'u, 'a, 'p> List<'u, 'a, 'p> {
    fn new(ui: &'u mut Ui<'a, 'p>, w: f32, dry: bool) -> Self {
        List { ui, a: rect(EDGE, 0.0, w - 2.0 * EDGE, 1e5), dry, last: Last::Nothing, cards: vec![], find: None }
    }
    /// The name above a card. Returns its place.
    fn name(&mut self) -> Rect {
        self.a.cut_top(if self.last == Last::Nothing { 16.0 } else { APART });
        let r = self.a.cut_top(20.0);
        self.a.cut_top(8.0);
        self.last = Last::Name;
        r
    }
    /// The last card is as high as its rows.
    fn end(&mut self) {
        let y = self.a.y;
        if let Some((r, _)) = self.cards.last_mut().filter(|_| self.last == Last::Row) {
            r.h = y - r.y;
        }
    }
    /// The rows of a page, or those of all pages that have to do with what is looked for.
    fn fill(&mut self, p: Page) {
        if !finding(self.ui.st) {
            return rows(self, p);
        }
        for p in Page::ALL {
            self.find = Some(Find { page: p, named: false, section: String::new() });
            rows(self, p);
        }
    }
    /// Whether this row has to do with what is looked for. Above the first one of a page goes the name of the page.
    fn wanted(&mut self, title: &str, sub: &str) -> bool {
        let Some(f) = &mut self.find else { return true };
        let (q, texts) = (self.ui.st.draft(Field::Find), [title, sub, &f.section, page(f.page).1]);
        // Those who read about a setting in English find it in every language.
        if !mentions(q, &texts) && !mentions(q, &texts.map(|t| english(t).unwrap_or(t))) {
            return false;
        }
        let p = f.page;
        if !std::mem::replace(&mut f.named, true) {
            self.end();
            let r = self.name();
            if !self.dry {
                let (name, c) = (page(p).1, self.ui.c);
                let w = self.ui.p.measure(name, 15.0, 600) + 34.0;
                let r = rect(r.x - 4.0, r.y - 4.0, w, r.h + 8.0);
                self.ui.spot(r, name, 8.0, Act::Open(What::Settings(p)));
                self.ui.text(name, r.inset(8.0, 0.0), 15.0, 600, c.text);
                self.ui.p.icon(g::RIGHT, rect(r.right() - 22.0, r.y, 12.0, r.h), 10.0, c.dim);
            }
        }
        true
    }
    fn section(&mut self, s: &str) {
        if let Some(f) = &mut self.find {
            f.section = s.into();
            return;
        }
        self.end();
        let r = self.name();
        if !self.dry {
            self.ui.text(s, r.inset(4.0, 0.0), 15.0, 600, self.ui.c.text);
        }
    }
    /// A row with something at its end, `ctl` wide. Returns what is inside of it.
    fn row(&mut self, title: &str, sub: &str, ctl: f32) -> Option<Rect> {
        self.card(title, sub, ctl).map(|r| r.inset(ROW_PAD, 0.0))
    }
    fn card(&mut self, title: &str, sub: &str, ctl: f32) -> Option<Rect> {
        if !self.wanted(title, sub) {
            return None;
        }
        // Away from its page a row says where it belongs: there is music in the pill, and in the home panel.
        let section = self.find.as_ref().filter(|_| sub.is_empty()).map(|f| f.section.clone());
        let sub = section.as_deref().unwrap_or(sub);
        // Rows that follow one another share a card.
        let first = self.last != Last::Row;
        if self.last == Last::Note {
            self.a.cut_top(8.0);
        }
        self.last = Last::Row;
        let r = self.a.cut_top(if sub.is_empty() { LOW } else { HIGH });
        if self.dry {
            match self.cards.last_mut().filter(|_| !first) {
                Some((_, rows)) => rows.push(r.y),
                None => self.cards.push((r, vec![])),
            }
            return None;
        }
        let c = self.ui.c;
        let q = r.inset(ROW_PAD, 0.0);
        let w = q.w - ctl - 14.0;
        if sub.is_empty() {
            self.ui.text(title, rect(q.x, q.y, w, q.h), 13.0, 400, c.text);
        } else {
            self.ui.text(title, rect(q.x, q.y + 9.0, w, 20.0), 13.0, 400, c.text);
            self.ui.text(sub, rect(q.x, q.y + 28.0, w, 18.0), 12.0, 400, c.dim);
        }
        Some(r)
    }
    fn toggle(&mut self, title: &str, sub: &str, on: bool, f: fn(&mut Config)) {
        self.switch(title, sub, on, Act::Set(Rc::new(f)));
    }
    fn switch(&mut self, title: &str, sub: &str, on: bool, act: Act) {
        if let Some(r) = self.card(title, sub, 44.0) {
            self.ui.toggle(r, ROW_PAD, ROW_RADIUS, on, title, act);
        }
    }
    fn pick(&mut self, title: &str, sub: &str, items: &[Pick]) {
        self.choose(title, sub, &items.iter().map(|(l, on, f)| (l.to_string(), *on, Act::Set(f.clone()))).collect::<Vec<_>>());
    }
    fn choose(&mut self, title: &str, sub: &str, items: &[(String, bool, Act)]) {
        let (size, bold) = self.ui.segment_text();
        let w = items.iter().map(|i| self.ui.p.measure(&i.0, size, bold)).fold(0.0, f32::max) + 26.0;
        let w = (w * items.len() as f32).min((self.a.w - 2.0 * ROW_PAD) * 0.62);
        let Some(q) = self.row(title, sub, w) else { return };
        let r = rect(q.right() - w, q.cy() - 16.0, w, 32.0);
        let from = self.ui.out.spots.len();
        self.ui.segments(r, items);
        // Whoever cannot see the row hears which one it is.
        self.ui.out.spots[from..].iter_mut().for_each(|s| s.detail = title.into());
    }
    /// A choice among many, which opens as a menu under the pointer. As wide as what is chosen.
    fn select(&mut self, title: &str, sub: &str, label: &str, menu: Menu) {
        let text = self.ui.p.measure(label, 13.0, 400).ceil() + 1.0;
        let w = (text + 46.0).min((self.a.w - 2.0 * ROW_PAD) * 0.5);
        let Some(q) = self.row(title, sub, w) else { return };
        let r = rect(q.right() - w, q.cy() - 16.0, w, 32.0);
        self.ui.p.fill(r, 8.0, self.ui.c.track);
        self.ui.text(label, rect(r.x + 14.0, r.y, w - 46.0, r.h), 13.0, 400, self.ui.c.text);
        self.ui.p.icon(g::DOWN, rect(r.right() - 26.0, r.y, 12.0, r.h), 11.0, self.ui.c.text);
        self.ui.spot(r, label, 8.0, Act::Open(What::Menu(menu))).detail = title.into();
    }
    fn button(&mut self, title: &str, sub: &str, label: &str, act: Act) {
        let w = self.ui.p.measure(label, 13.0, 400) + 28.0;
        if let Some(q) = self.row(title, sub, w) {
            self.ui.button(rect(q.right() - w, q.cy() - 16.0, w, 32.0), None, label, Kind::Normal, act).detail =
                [title, sub].iter().filter(|s| !s.is_empty()).map(|s| s.to_string()).collect::<Vec<_>>().join(", ");
        }
    }
    fn field(&mut self, title: &str, sub: &str, f: Field, hint: &str) {
        let w = (self.a.w - 2.0 * ROW_PAD) * if f == Field::ClockFormat { 0.47 } else { 0.36 };
        if let Some(q) = self.row(title, sub, w) {
            self.ui.field(rect(q.right() - w, q.cy() - 16.0, w, 32.0), f, hint, None, 13.0);
            if let Some(s) = self.ui.out.spots.last_mut() {
                s.detail = title.into();
            }
        }
    }
    /// The clock as it will be, in a pill like the one on the bar.
    fn clock(&mut self, format: &str) {
        if self.find.is_some() {
            return;
        }
        let st = self.ui.st;
        let format = match format {
            "" => match (st.h24(), st.cfg.general.show_seconds) {
                (true, false) => "ddd d HH:nn",
                (true, true) => "ddd d HH:nn:ss",
                (false, false) => "ddd d h:nn tt",
                (false, true) => "ddd d h:nn:ss tt",
            },
            f => f,
        };
        let w = super::bar::custom_clock(st, self.ui.p.shared(), None, format, rect(0.0, 0.0, 4000.0, 36.0));
        let pill = (w + 36.0).min((self.a.w - 2.0 * ROW_PAD) * 0.72);
        let Some(q) = self.row(tr("Preview"), "", pill) else { return };
        let r = rect(q.right() - pill, q.cy() - 15.0, pill, 30.0);
        let c = self.ui.c;
        self.ui.p.fill(r, 15.0, c.track);
        self.ui.p.stroke(r, 15.0, 1.0, c.line);
        super::bar::custom_clock(st, self.ui.p.shared(), Some(self.ui), format, r.inset(18.0, 0.0));
    }
    fn gap_slider(&mut self, title: &str, gap: u8, action: Slide) {
        let Some(mut q) = self.row(title, "", 224.0) else {
            return;
        };
        let value = q.cut_right(52.0);
        q.cut_right(12.0);
        let slider = rect(q.right() - 152.0, q.cy() - 14.0, 152.0, 28.0);
        self.ui.slider(slider, f32::from(gap) / f32::from(Bar::GAP_MAX), None, title, action);
        let pixels = (f32::from(gap) * self.ui.p.scale).round() as u32;
        self.ui.right(&format!("{pixels} px"), value, 12.5, 400, self.ui.c.text);
    }

    fn note(&mut self, s: &str) {
        if self.find.is_some() {
            return;
        }
        self.end();
        if self.last != Last::Name {
            self.a.cut_top(8.0);
        }
        self.last = Last::Note;
        let w = self.a.w - 8.0;
        let h = self.ui.p.shared().measure(s, 12.0, 400, Some(w)).1;
        let r = self.a.cut_top(h);
        if !self.dry {
            self.ui.para(s, rect(r.x + 4.0, r.y, w, h), 12.0, self.ui.c.dim);
        }
    }
}

macro_rules! picks {
    ($cur:expr, $a:ident . $b:ident; $($label:expr => $val:expr),+ $(,)?) => {
        &[$(($label, $cur == $val, Rc::new(|c: &mut Config| c.$a.$b = $val) as Change)),+]
    };
}

pub fn island_name(i: Island) -> &'static str {
    match i {
        Island::Status => tr("Clock and status"),
        Island::Tray => tr("Tray icons"),
        Island::Pill => tr("Pill"),
        Island::Apps => tr("Apps"),
        Island::Memory => tr("Memory"),
        Island::Cpu => tr("Processor"),
        Island::Disk => tr("Disks"),
        Island::Network => tr("Network"),
        Island::Ai => tr("AI limits"),
        Island::Github => "GitHub",
        Island::ScreenTime => tr("Screen time"),
        Island::Wallpaper => tr("Wallpaper"),
        Island::ShowDesktop => tr("Show desktop"),
    }
}

fn rows(l: &mut List, p: Page) {
    let st = l.ui.st;
    let cfg = &st.cfg;
    match p {
        Page::General => {
            l.section(tr("Basics"));
            let label = smooth_core::i18n::find(&cfg.general.language).map_or(tr("Auto"), |l| l.name());
            l.select(tr("Language"), "", label, Menu::Language);
            l.field(tr("What to call you"), "", Field::Name, st.user.split(' ').next().unwrap_or(""));
            l.toggle(tr("Account picture"), tr("Shown in Start instead of the first letter"), cfg.general.account_picture, |c| c.general.account_picture ^= true);
            l.pick(tr("Size"), "", picks!(cfg.general.size, general.size; tr("Small") => Size::Small, tr("Normal") => Size::Normal, tr("Large") => Size::Large, tr("Larger") => Size::Larger));
            l.pick(tr("Clock"), "", picks!(cfg.general.clock, general.clock; tr("Automatic") => Clock::Auto, tr("24 h") => Clock::H24, tr("12 h") => Clock::H12));
            l.toggle(tr("Show seconds"), "", cfg.general.show_seconds, |c| c.general.show_seconds ^= true);
            l.toggle(tr("Use the same style for date and time"), "", cfg.general.uniform_clock_style, |c| c.general.uniform_clock_style ^= true);
            let format = smooth_core::bar_clock::pattern(st.draft(Field::ClockFormat));
            l.field(tr("Custom format"), tr("Leave blank to use the clock settings above."), Field::ClockFormat, "ddd d mmm yyyy | HH:nn");
            l.clock(format);
            l.note(tr("d day, m month, y year, H hour, n minute, s second. Example: dd.mm.yyyy HH:nn:ss"));
            l.toggle(tr("Week starts on Monday"), "", cfg.general.week_starts_monday, |c| c.general.week_starts_monday ^= true);
            l.section("Ubuntu");
            l.switch(tr("Start with Ubuntu"), "", st.autostart, Act::Autostart(!st.autostart));
            l.toggle(tr("Show the bar"), "", cfg.bar.show, |c| c.bar.show ^= true);
            if cfg.bar.show {
                l.toggle(tr("Replace the dock and top bar"), tr("The dock and top bar hide while this runs"), cfg.general.replace_taskbar, |c| c.general.replace_taskbar ^= true);
            } else {
                l.note(tr("The bar is off. To get back here, start Smooth once more."));
            }
            l.select(tr("File manager"), tr("Which one opens folders, also with Super+E"), &super::menu::part_name(st, 0), Menu::Part(0));
            l.select(tr("Task Manager"), tr("Which one opens with Ctrl+Shift+Esc and from everywhere else"), &super::menu::part_name(st, 1), Menu::Part(1));
            l.toggle(tr("Step aside for games"), tr("Hides the bar in full-screen games. Super and Alt+Tab follow your shortcut settings"), cfg.games.step_aside, |c| c.games.step_aside ^= true);
            l.section(tr("Default settings"));
            l.button(tr("Restore default settings"), tr("Your pins, folders, name, places and accounts stay"), if st.restoring { tr("Click again to restore") } else { tr("Restore") }, Act::Restore);
        }
        Page::Look => {
            l.section(tr("Glass"));
            l.pick(tr("Theme"), "", picks!(cfg.look.theme, look.theme; tr("Dark") => Theme::Dark, tr("Light") => Theme::Light, tr("Like Ubuntu") => Theme::Auto));
            l.pick(
                tr("Background"),
                tr("Live blurs what is behind; wallpaper costs less"),
                picks!(cfg.look.glass, look.glass; tr("Live") => Glass::Live, tr("Wallpaper") => Glass::Wallpaper, tr("Solid") => Glass::Solid),
            );
            if let Some(q) = l.row(tr("Tint"), tr("How strongly the glass is coloured"), 230.0) {
                let r = rect(q.right() - 220.0, q.cy() - 15.0, 220.0, 30.0);
                l.ui.slider(r, (cfg.look.tint - 0.3) / 0.65, None, tr("Tint"), Slide::Tint);
            }
            if let Some(mut q) = l.row(tr("Round corners"), tr("Islands, buttons, panels and windows"), 230.0) {
                let value = q.cut_right(48.0);
                let r = rect(q.right() - 172.0, q.cy() - 15.0, 172.0, 30.0);
                l.ui.slider(r, cfg.look.corners / 100.0, None, tr("Round corners"), Slide::Corners);
                l.ui.right(&super::bar::percent(cfg.look.corners / 100.0), value, 12.5, 400, l.ui.c.text);
            }
            accent(l);
            l.field(tr("Typeface"), tr("Name of an installed font; empty for the system one"), Field::Font, "Selawik");
            l.toggle(tr("Ubuntu settings in this look"), tr("Every page stays. You see it when you open them again"), cfg.look.dress, |c| c.look.dress ^= true);
            l.section(tr("Shadow"));
            let (s, on) = (cfg.look.shadow, cfg.look.shadow.shown);
            l.toggle(tr("Shadow under the islands"), "", on, |c| c.look.shadow.shown ^= true);
            if on {
                // From nothing to the most there is, with the usual one half way.
                for (name, at, slide) in [
                    (tr("Strength"), Shadow::share(s.strength, Shadow::STRENGTH), Slide::ShadowStrength),
                    (tr("Size"), Shadow::share(s.size, Shadow::SIZE), Slide::ShadowSize),
                    (tr("Distance"), Shadow::share(s.drop, Shadow::DROP), Slide::ShadowDrop),
                ] {
                    let Some(mut q) = l.row(name, "", 230.0) else { continue };
                    let value = q.cut_right(48.0);
                    l.ui.slider(rect(q.right() - 172.0, q.cy() - 15.0, 172.0, 30.0), at, None, name, slide);
                    l.ui.right(&super::bar::percent(at), value, 12.5, 400, l.ui.c.text);
                }
            }
            l.button(tr("Default shadow"), "", tr("Reset"), Act::Set(Rc::new(|c| c.look.shadow = Shadow::default())));
            l.section(tr("Motion"));
            l.pick(tr("Character"), "", picks!(cfg.look.style, look.style; tr("Springy") => MotionStyle::Springy, tr("Calm") => MotionStyle::Calm));
            l.pick(tr("Speed"), "", picks!(cfg.look.speed, look.speed; tr("Relaxed") => MotionSpeed::Relaxed, tr("Normal") => MotionSpeed::Normal, tr("Snappy") => MotionSpeed::Snappy));
            l.toggle(tr("Genie effect"), tr("Windows fly into the bar when they are minimised"), cfg.look.genie, |c| c.look.genie ^= true);
            l.toggle(tr("Scroll long titles"), "", cfg.look.marquee, |c| c.look.marquee ^= true);
            l.toggle(tr("Same width for every song"), "", cfg.look.steady_song, |c| c.look.steady_song ^= true);
            l.toggle(tr("Colour from the album cover"), "", cfg.look.album_colour, |c| c.look.album_colour ^= true);
            if !st.look.animations {
                l.note(tr("Animation effects are switched off in Ubuntu, so everything appears at once here too."));
            }
        }
        Page::Bar => {
            l.section(tr("Position"));
            l.pick(tr("Start"), "", picks!(cfg.bar.start_far, bar.start_far; tr("Beside the pill") => false, tr("Opposite side") => true));
            l.pick(tr("Start opens"), "", picks!(cfg.bar.start_at_button, bar.start_at_button; tr("From the pill") => false, tr("From its button") => true));
            l.pick(tr("Place on the screen"), "", picks!(cfg.bar.edge, bar.edge; tr("Bottom") => Edge::Bottom, tr("Top") => Edge::Top, tr("Left") => Edge::Left, tr("Right") => Edge::Right));
            l.toggle(tr("On every screen"), "", cfg.bar.all_screens, |c| c.bar.all_screens ^= true);
            if cfg.bar.all_screens {
                l.pick(
                    tr("Open apps"),
                    tr("On the bar of each screen"),
                    picks!(cfg.bar.apps_on, bar.apps_on; tr("All") => AppsOn::Everywhere, tr("All on main") => AppsOn::MainAndOwn, tr("Only its own") => AppsOn::Own),
                );
            }
            if cfg.bar.all_screens && st.places.len() > 1 {
                l.toggle(tr("Different islands on each screen"), tr("Choose them for each screen further down"), cfg.bar.per_screen, |c| c.bar.per_screen ^= true);
            }
            l.toggle(tr("Lock the islands"), tr("They keep their places and cannot be dragged"), cfg.bar.locked, |c| c.bar.locked ^= true);
            l.toggle(tr("Show the pill only during media playback"), "", cfg.bar.pill_only_playing, |c| c.bar.pill_only_playing ^= true);
            l.toggle(tr("Same height for all islands"), tr("Otherwise the pill is a little taller"), cfg.bar.same_height, |c| c.bar.same_height ^= true);
            if cfg.bar.edge.upright() {
                l.note(tr("Beside an upright bar panels always float."));
            } else {
                l.toggle(tr("Floating panels"), tr("Open panels without moving the icons on the bar"), cfg.bar.floating_panels, |c| c.bar.floating_panels ^= true);
            }
            l.pick(
                tr("Hide by itself"),
                tr("Touch the screen edge to bring it back"),
                picks!(cfg.bar.hide, bar.hide; tr("Never") => Hide::Never, tr("When in the way") => Hide::Covered, tr("Always") => Hide::Always),
            );
            match cfg.bar.hide {
                Hide::Never => l.toggle(
                    tr("Keep space for the bar"),
                    if cfg.bar.edge.upright() { tr("Maximised windows end beside it") } else { tr("Maximised windows end above it") },
                    cfg.bar.reserve_space,
                    |c| c.bar.reserve_space ^= true,
                ),
                Hide::Covered => l.note(tr("The bar leaves while a window reaches it. The pill still comes out for notifications, codes and the volume.")),
                Hide::Always => l.note(tr("The pill still comes out for notifications, codes and the volume.")),
            }
            let edge_label = match cfg.bar.edge {
                Edge::Bottom => tr("Gap below the bar"),
                Edge::Top => tr("Gap above the bar"),
                _ => tr("Gap beside the bar"),
            };
            l.gap_slider(edge_label, cfg.bar.edge_gap, Slide::EdgeGap);
            l.toggle(tr("Space around maximised windows"), tr("They keep the gap on every side of the screen"), cfg.bar.gap_around, |c| c.bar.gap_around ^= true);
            if cfg.bar.hide == Hide::Never && cfg.bar.reserve_space || cfg.bar.gap_around {
                l.gap_slider(tr("Gap between the bar and windows"), cfg.bar.work_area_gap, Slide::WorkAreaGap);
            }
            l.button(
                tr("Bar gaps"),
                "",
                tr("Reset"),
                Act::Set(Rc::new(|c| {
                    let defaults = Bar::default();
                    c.bar.edge_gap = defaults.edge_gap;
                    c.bar.work_area_gap = defaults.work_area_gap;
                })),
            );
            l.section(tr("Islands"));
            if !cfg.bar.locked {
                l.note(tr("Drag islands along the bar to arrange them."));
            }
            l.note(tr("Hold a file over empty bar space to show the desktop."));
            l.toggle(tr("Show all app tray icons"), tr("Extra icons stay in the tray overflow"), cfg.bar.all_tray_icons, |c| {
                c.bar.all_tray_icons ^= true;
                if c.bar.all_tray_icons && !c.bar.order.contains(&Island::Tray) {
                    let at = c.bar.order.iter().position(|i| *i == Island::Status).unwrap_or(c.bar.order.len());
                    c.bar.order.insert(at, Island::Tray);
                }
            });
            l.button(tr("Tray icons"), "", tr("Choose"), Act::Open(What::Quick(Quick::Tray)));
            for i in Island::ALL.iter().copied().filter(|i| !i.fixed() && *i != Island::Tray) {
                let on = cfg.bar.order.contains(&i);
                l.switch(island_name(i), "", on, Act::Set(Rc::new(move |c| if on { c.bar.order.retain(|x| *x != i) } else { c.bar.order.push(i) })));
            }
            if cfg.bar.all_screens && cfg.bar.per_screen && st.places.len() > 1 {
                let screens: Vec<String> = st.places.iter().map(|p| p.1.clone()).collect();
                for (n, (id, place)) in st.places.iter().enumerate() {
                    let name = tr("Screen {}").replace("{}", &(n + 1).to_string());
                    l.section(&if *id == st.main { format!("{name} · {}", tr("Main screen")) } else { name });
                    for i in cfg.bar.in_line() {
                        let on = st.shows_on(*id, i);
                        let (place, screens) = (place.clone(), screens.clone());
                        l.switch(island_name(i), "", on, Act::Set(Rc::new(move |c| c.bar.show_on(&place, i, !on, &screens))));
                    }
                }
                l.note(tr("The pill, the apps and the clock have to be on one of them."));
                l.section(tr("Islands"));
            }
            l.toggle(tr("Keyboard layout"), tr("Beside the clock. A click switches to the next one"), cfg.bar.layout, |c| c.bar.layout ^= true);
            l.pick(tr("Battery icon"), "", picks!(cfg.bar.battery, bar.battery; tr("Classic") => BatteryLook::Classic, tr("Ring") => BatteryLook::Ring, tr("Rounded") => BatteryLook::Rounded));
            l.section(tr("Island order"));
            l.note(tr("An island can stand with the others in the middle, or at either end of the screen."));
            let (first, last) = if cfg.bar.edge.upright() { (tr("Top"), tr("Bottom")) } else { (tr("Left"), tr("Right")) };
            let places = [(first, Stand::Start), (tr("Middle"), Stand::Row), (last, Stand::End)];
            let (size, bold) = l.ui.segment_text();
            let w = (places.iter().map(|p| l.ui.p.measure(p.0, size, bold)).fold(0.0, f32::max) + 24.0).min(96.0) * 3.0;
            let line = cfg.bar.in_line();
            for (index, &island) in line.iter().enumerate() {
                let Some(row) = l.row(island_name(island), "", w + 88.0) else {
                    continue;
                };
                let stand = cfg.bar.stand(island);
                let from = l.ui.out.spots.len();
                let choices = places.map(|(name, to)| (name.to_string(), to == stand, Act::Set(Rc::new(move |c: &mut Config| c.bar.set_stand(island, to)) as _)));
                l.ui.segments(rect(row.right() - 84.0 - w, row.cy() - 16.0, w, 32.0), &choices);
                l.ui.out.spots[from..].iter_mut().for_each(|s| s.detail = island_name(island).into());
                for (offset, glyph, label, step) in [(70.0, g::UP, tr("Move left"), -1isize), (32.0, g::DOWN, tr("Move right"), 1isize)] {
                    let Some(&neighbor) = index.checked_add_signed(step).and_then(|i| line.get(i)).filter(|n| cfg.bar.stand(**n) == stand) else {
                        continue;
                    };
                    let r = rect(row.right() - offset, row.cy() - 15.0, 32.0, 30.0);
                    let act = Act::Set(Rc::new(move |c| c.bar.swap(island, neighbor)));
                    l.ui.button(r, Some(glyph), "", Kind::Normal, act).detail = format!("{} · {}", island_name(island), label);
                }
            }
            if cfg.bar.order.contains(&Island::Disk) {
                l.pick(tr("On the disk island"), "", picks!(cfg.bar.disk, bar.disk; tr("Free space") => DiskShows::Free, tr("Activity") => DiskShows::Activity));
            }
            l.section(tr("Apps"));
            l.toggle(tr("Middle-click to close an app"), tr("Closes all its windows instead of opening a new one"), cfg.bar.middle_click_closes, |c| c.bar.middle_click_closes ^= true);
            if let Some(q) = l.row(tr("App icon size"), "", 250.0) {
                let size = cfg.bar.icon_size;
                let slider = rect(q.right() - 198.0, q.cy() - 14.0, 132.0, 28.0);
                let range = Bar::ICON_SIZE_MAX - Bar::ICON_SIZE_MIN;
                l.ui.slider(slider, (size - Bar::ICON_SIZE_MIN) / range, None, tr("App icon size"), Slide::IconSize);
                let color = l.ui.c.text;
                l.ui.right(&format!("{} px", size as u32), rect(q.right() - 58.0, q.y, 58.0, q.h), 12.5, 400, color);
            }
            l.toggle(tr("Window previews"), tr("Point at an app to see its windows"), cfg.bar.previews, |c| c.bar.previews ^= true);
            if cfg.bar.previews {
                l.toggle(tr("Show the whole window"), tr("While you point at its preview"), cfg.bar.peek, |c| c.bar.peek ^= true);
            }
            l.toggle(tr("Volume of each app"), tr("Scroll over an app on the bar for its own volume, Ctrl + click mutes it"), cfg.bar.app_volume, |c| c.bar.app_volume ^= true);
            l.toggle(tr("Reverse the wheel for volume"), tr("Scroll down on the bar for louder"), cfg.bar.wheel_reversed, |c| c.bar.wheel_reversed ^= true);
            l.toggle(tr("Magnify icons"), "", cfg.bar.magnify, |c| c.bar.magnify ^= true);
            l.toggle(tr("Highlight icons while pointing"), "", cfg.bar.app_glow, |c| c.bar.app_glow ^= true);
            l.toggle(tr("Show names while pointing"), "", cfg.bar.labels, |c| c.bar.labels ^= true);
            for id in &cfg.bar.hidden_apps {
                let k = id.clone();
                l.button(&st.app_name(id), tr("Hidden from the bar"), tr("Show again"), Act::Set(Rc::new(move |c| c.bar.hidden_apps.retain(|x| *x != k))));
            }
        }
        Page::Home => {
            l.section(tr("What the pill opens"));
            l.toggle(tr("Music"), "", cfg.home.media, |c| c.home.media ^= true);
            l.toggle(tr("Timer and focus"), "", cfg.home.timer, |c| c.home.timer ^= true);
            l.toggle(tr("Stash"), tr("Remembers what you copied"), cfg.home.stash, |c| c.home.stash ^= true);
            l.toggle(tr("To do"), "", cfg.home.todo, |c| c.home.todo ^= true);
            l.toggle(tr("Notifications"), "", cfg.home.notifications, |c| c.home.notifications ^= true);
            l.toggle(tr("Calendar"), "", cfg.home.calendar, |c| c.home.calendar ^= true);
            l.section(tr("Music"));
            l.toggle(tr("Show in the pill"), "", cfg.home.media_pill, |c| c.home.media_pill ^= true);
            l.toggle(tr("Switch between players"), tr("Scroll over the pill for the next one, and pin the one that comes first"), cfg.home.players, |c| c.home.players ^= true);
            l.section(tr("Focus"));
            l.pick(tr("Length"), "", picks!(cfg.home.focus_minutes, home.focus_minutes; "15" => 15, "25" => 25, "45" => 45, "60" => 60, "90" => 90));
        }
        Page::Search => {
            l.section(tr("Search"));
            l.toggle(&format!("{} ({})", tr("Quick search"), st.chord(0)), "", cfg.general.find_key, |c| c.general.find_key ^= true);
            l.pick(
                tr("Search the web with"),
                "",
                picks!(cfg.search.engine, search.engine; "Google" => Engine::Google, "DuckDuckGo" => Engine::DuckDuckGo, "Bing" => Engine::Bing, "Brave" => Engine::Brave),
            );
            l.toggle(tr("Find files"), tr("Uses the index Ubuntu already keeps"), cfg.search.files, |c| c.search.files ^= true);
            l.section(tr("Start"));
            l.toggle(tr("Show recent files"), "", cfg.search.recent, |c| c.search.recent ^= true);
            l.toggle(tr("Show all apps"), tr("Without them only the pinned ones; search still finds everything"), cfg.search.all_apps, |c| c.search.all_apps ^= true);
            l.section(tr("Shortcuts in Start"));
            l.toggle(tr("Files"), "", cfg.search.explorer, |c| c.search.explorer ^= true);
            l.toggle(tr("Downloads"), "", cfg.search.downloads, |c| c.search.downloads ^= true);
            l.toggle(tr("Documents"), "", cfg.search.documents, |c| c.search.documents ^= true);
            l.toggle(tr("Pictures"), "", cfg.search.pictures, |c| c.search.pictures ^= true);
            l.toggle(tr("Videos"), "", cfg.search.videos, |c| c.search.videos ^= true);
            l.section(tr("Good to know"));
            l.note(tr("Type a sum to calculate it, “timer 10” to start a timer, “yt”, “gh”, “wiki” or “maps” and a few words to search there."));
            l.note(tr("Put “app:”, “file:”, “folder:” or an ending such as “.pdf:” before the words to find only those."));
        }
        Page::Alerts => {
            l.section(tr("Notifications"));
            l.button(tr("Ubuntu notifications"), tr("Choose which apps may send them"), tr("Open settings"), Act::Url("settings:notifications".into()));
            l.toggle(tr("Do not disturb"), tr("New ones wait quietly in the home panel"), cfg.alerts.do_not_disturb, |c| c.alerts.do_not_disturb ^= true);
            l.toggle(tr("Show in the pill"), "", cfg.alerts.in_pill, |c| c.alerts.in_pill ^= true);
            l.pick(tr("For how long"), "", picks!(cfg.alerts.seconds, alerts.seconds; tr("4 s") => 4, tr("6 s") => 6, tr("10 s") => 10, tr("20 s") => 20));
            l.toggle(tr("Offer login codes"), tr("A code from a message is one click from the clipboard"), cfg.alerts.codes, |c| c.alerts.codes ^= true);
            l.toggle(tr("Screenshots"), tr("They wait in the pill for a moment, to be dragged where you need them"), cfg.alerts.shots, |c| c.alerts.shots ^= true);
            l.section("T3 Code");
            l.pick(
                tr("Agents"),
                if st.t3().is_some() { tr("The pill tells, a click opens the thread") } else { tr("T3 Code is not on this computer") },
                picks!(cfg.alerts.agents, alerts.agents; tr("Off") => Agents::Off, tr("When needed") => Agents::Needed, tr("Also when done") => Agents::All),
            );
            l.section(tr("From other programs"));
            for id in &cfg.alerts.muted {
                let k = id.clone();
                l.button(&st.app_name(id), tr("Muted"), tr("Unmute"), Act::Set(Rc::new(move |c| c.alerts.muted.retain(|x| *x != k))));
            }
            if st.notes_denied {
                l.button(tr("Ubuntu is not sharing notifications"), tr("Allow access in system settings"), tr("Open settings"), Act::Url("settings:notifications".into()));
            }
            l.button(tr("Ubuntu's own banners are hidden"), tr("Only while the pill shows the notifications"), tr("Open settings"), Act::Url("settings:notifications".into()));
        }
        Page::Keys => {
            l.section(tr("Your own shortcuts"));
            for (i, name) in [tr("Quick search"), tr("Settings"), tr("What you copied"), tr("Screenshot")].into_iter().enumerate() {
                let keys = if st.recording == Some(i) { tr("Press the new keys…").to_string() } else { st.chord(i) };
                l.button(name, "", &keys, Act::Record(i));
            }
            l.note(tr("Click one and press the new keys. Backspace brings back the usual ones, Esc keeps what is there."));
            l.section(tr("Taken over from Ubuntu"));
            l.toggle(tr("Super key"), tr("Start, Super+1–9, Super+A, Super+N, Super+B, Super+S"), cfg.general.win_key, |c| c.general.win_key ^= true);
            l.toggle("Alt+Tab", tr("Live window switcher; type to filter, Del closes"), cfg.general.alt_tab, |c| c.general.alt_tab ^= true);
            l.toggle(&st.chord(0), tr("Quick search in the middle of the screen, in any program"), cfg.general.find_key, |c| c.general.find_key ^= true);
            l.toggle(tr("Volume keys"), tr("The pill shows the volume instead of the Ubuntu bubble"), cfg.general.media_keys, |c| c.general.media_keys ^= true);
            l.toggle(tr("Brightness"), tr("The pill shows it when it changes"), cfg.general.brightness, |c| c.general.brightness ^= true);
            l.toggle(
                &st.chord(2),
                if cfg.feeds.clipboard { tr("What you copied, with pictures and a search") } else { tr("Needs “Remember what I copy”, under Privacy") },
                cfg.general.clips_key,
                |c| c.general.clips_key ^= true,
            );
            l.section(tr("All shortcuts"));
            for (k, t) in [
                ("Super", tr("Start and search")),
                (st.chord(0).replace('+', " + ").as_str(), tr("Quick search")),
                ("Super + 1…9", tr("Open or switch to an app on the bar")),
                ("Super + Shift + 1…9", tr("New window of that app")),
                ("Super + A", tr("Quick settings")),
                ("Super + N", tr("Notifications")),
                ("Super + B", tr("Apps in the background")),
                (st.chord(2).replace('+', " + ").as_str(), tr("What you copied")),
                (st.chord(3).replace('+', " + ").as_str(), tr("Screenshot")),
                ("Super + Ctrl + V", tr("Sound")),
                ("Alt + Tab", tr("Switch windows")),
                ("Ctrl + ↵", tr("Open a result as administrator")),
                ("Esc", tr("Close")),
            ] {
                if let Some(q) = l.row(t, "", 190.0) {
                    let w = l.ui.p.measure(k, 12.0, 400) + 20.0;
                    let r = rect(q.right() - w, q.cy() - 13.0, w, 26.0);
                    l.ui.p.fill(r, 6.0, l.ui.c.track);
                    l.ui.center(k, r, 12.0, 400, l.ui.c.text);
                }
            }
            l.note(tr("A program you allow to take the shortcuts, such as a virtual machine, gets these keys instead."));
        }
        Page::Ai => {
            l.section(tr("Where the numbers come from"));
            match st.found.t3 {
                Some(n) => {
                    let sub = format!("{} {}", tr("Found:"), plural(n as u64, "account with limits", "accounts with limits"));
                    l.toggle("T3 Code", &sub, cfg.ai.t3, |c| c.ai.t3 ^= true)
                }
                None => {
                    l.row("T3 Code", tr("Not on this PC. It knows the limits of all accounts you use in it"), 0.0);
                }
            }
            let (now, sub) = match (cfg.ai.claude, st.claude_ready, st.found.claude) {
                (true, true, _) => (Claude::Code, tr("Connected: limits update while you use it")),
                (true, _, true) => (Claude::App, tr("Claude Code also tells when limits start over")),
                (false, _, true) => (Claude::Off, tr("Nothing is read")),
                _ => (Claude::Off, tr("Reads your limits from Claude Code, never your account")),
            };
            let mut ways = vec![(tr("Off"), Claude::Off), (tr("App"), Claude::App), ("Claude Code", Claude::Code)];
            ways.retain(|w| w.1 != Claude::App || st.found.claude);
            l.choose("Claude", sub, &ways.into_iter().map(|(n, c)| (n.to_string(), now == c, Act::Claude(c))).collect::<Vec<_>>());
            l.toggle("Codex", tr("Reads what it writes down on this PC"), cfg.ai.codex, |c| c.ai.codex ^= true);
            for (i, s) in cfg.ai.sources.iter().enumerate() {
                let name = if s.starts_with("https://") { short_url(s) } else { smooth_platform::util::file_stem(s) };
                let sub = match st.found.own.get(i) {
                    Some(0) => tr("No limits in there").to_string(),
                    Some(n) => plural(*n as u64, "account with limits", "accounts with limits"),
                    None => String::new(),
                };
                let gone = s.clone();
                l.button(&name, &sub, tr("Remove"), Act::Set(Rc::new(move |c| c.ai.sources.retain(|x| *x != gone))));
            }
            l.field(tr("Something else"), tr("A JSON file or an https:// address"), Field::Limits, "/home/…/limits.json");
            l.button(tr("Example of such a file"), tr("Any program or script can write one"), tr("Copy"), Act::Copy(EXAMPLE.into()));
            if !st.accounts.is_empty() {
                l.section(tr("Accounts"));
                for (p, seat) in st.accounts.iter().zip(seats(&cfg.ai, &st.accounts)) {
                    let used = p.main(cfg.ai.number, utc(st)).map_or(String::new(), |w| limit(&cfg.ai, w.used));
                    let sub = if p.maker == p.name { used } else { format!("{}, {used}", p.maker) };
                    let to = |s: Seat| -> Change {
                        let id = p.id.clone();
                        Rc::new(move |c: &mut Config| {
                            c.ai.accounts.insert(id.clone(), s);
                        })
                    };
                    l.pick(&p.name, &sub, &[(tr("On the bar"), Seat::Bar), (tr("In the panel"), Seat::Panel), (tr("Hidden"), Seat::Hidden)].map(|(n, s)| (n, seat == s, to(s))));
                }
            }
            l.section(tr("On the bar"));
            l.pick(
                tr("How much to show"),
                tr("A click always shows everything"),
                picks!(cfg.ai.detail, ai.detail; tr("Only rings") => Detail::Rings, tr("Numbers") => Detail::Numbers, tr("Names too") => Detail::Names),
            );
            l.pick(tr("Numbers and rings show"), "", picks!(cfg.ai.count, ai.count; tr("What is left") => Count::Left, tr("What is used") => Count::Used));
            l.pick(tr("Which limit"), "", picks!(cfg.ai.number, ai.number; tr("The most used") => Number::Fullest, tr("Session") => Number::Session, tr("Week") => Number::Week));
            let on = cfg.bar.order.contains(&Island::Ai);
            l.switch(tr("Show this island"), "", on, Act::Set(Rc::new(move |c| if on { c.bar.order.retain(|x| *x != Island::Ai) } else { c.bar.order.push(Island::Ai) })));
            l.section(tr("Notifications"));
            l.toggle(tr("Tell me about my limits"), tr("When one is nearly used up, and when it is back"), cfg.ai.warn, |c| c.ai.warn ^= true);
        }
        Page::Feeds => {
            l.section(tr("Weather"));
            match &cfg.weather.town {
                Some(t) => l.button(&t.name, &t.region, tr("Remove"), Act::Set(Rc::new(|c| c.weather.town = None))),
                None => {
                    l.field(tr("Town"), tr("Weather comes from Open-Meteo once you choose one"), Field::Town, tr("Search for a town"));
                    for t in st.towns.iter().take(6) {
                        l.button(&t.name, &t.region, tr("Choose"), Act::Town(t.clone()));
                    }
                }
            }
            l.pick(tr("Units"), "", picks!(cfg.weather.units, weather.units; "°C" => Units::Celsius, "°F" => Units::Fahrenheit));
            l.section(tr("Calendars"));
            for (i, u) in cfg.feeds.calendars.iter().enumerate() {
                l.button(
                    &short_url(u),
                    tr("Refreshes every half hour"),
                    tr("Remove"),
                    Act::Set(Rc::new(move |c| {
                        if i < c.feeds.calendars.len() {
                            c.feeds.calendars.remove(i);
                        }
                    })),
                );
            }
            l.field(tr("Add a calendar"), tr("Private .ics address from Google, Outlook or Apple"), Field::Calendar, "https://…");
            l.section(tr("Accounts"));
            l.field("GitHub", tr("Shows public contributions of this user"), Field::Github, tr("User name"));
        }
        Page::Privacy => {
            l.section(tr("What stays here"));
            l.note(tr("There is no account and no tracking. Notes, clipboard and screen time live in one folder on this PC and are never sent anywhere."));
            l.note(tr("Login codes are forgotten when Smooth closes, unless you pin one. Notifications are only read while the home panel, the pill or login codes need them."));
            l.toggle(tr("Remember what I copy"), tr("Passwords from password managers are always skipped"), cfg.feeds.clipboard, |c| c.feeds.clipboard ^= true);
            l.section(tr("What goes online"));
            l.note(tr("GitHub is asked for new versions, unless you switch that off. The rest only if you switch it on: weather (Open-Meteo), calendars at the addresses you add, public contributions from GitHub. Web searches open in your browser."));
            l.note(tr("The cover of a song is loaded from the address its player names. AI limits are also read from the addresses you add."));
            l.button(tr("Your data"), "", tr("Open folder"), Act::Url(smooth_platform::util::data_dir().to_string_lossy().into_owned()));
        }
        Page::About => {
            l.section(smooth_core::APP);
            let u = &st.update;
            let title = format!("{} {}", tr("Version"), Version::own());
            let last = || u.looked.map_or(String::new(), |t| tr("looked at {}").replace("{}", &st.clock(minutes(t))));
            match (&u.stage, u.newer()) {
                (Stage::Fetching(_) | Stage::Ready, _) => drop(l.row(&title, tr("Fetching the new version"), 0.0)),
                (_, Some(r)) => l.button(&title, &tr("Smooth {} is here").replace("{}", &r.version.to_string()), tr("See what is new"), Act::Open(What::Update)),
                (Stage::Looking, _) => drop(l.row(&title, tr("Looking for a new version…"), 0.0)),
                (Stage::Failed(e), _) => l.button(&title, e, tr("Look again"), Act::LookForUpdate),
                (Stage::Rest, None) if u.looked.is_some() => l.button(&title, &format!("{} · {}", tr("This is the newest version"), last()), tr("Look again"), Act::LookForUpdate),
                (Stage::Rest, None) => l.button(&title, "", tr("Look for a new one"), Act::LookForUpdate),
            }
            l.toggle(tr("Look for new versions"), tr("Asks GitHub a few times a day; nothing is installed by itself"), cfg.general.updates, |c| c.general.updates ^= true);
            l.button("Smooth Desktop", tr("This is Smooth Desktop by laroping, made to work on Ubuntu."), tr("Open"), Act::Url("https://github.com/laroping/smooth-desktop".into()));
            l.note(tr("Free software under the GPL 3.0 licence. An independent project, not connected with Canonical or GNOME."));
            l.button(tr("Quit"), tr("The dock and top bar come back at once"), tr("Quit"), Act::Quit);
        }
    }
}

/// Limits from anywhere, in the format of `usage::own`.
const EXAMPLE: &str = r#"{"name": "Budget", "windows": [{"label": "Tokens", "used": 40, "of": 200, "resets_at": "2027-02-01", "minutes": 43200}]}"#;

fn accent(l: &mut List) {
    let st = l.ui.st;
    let cur = st.cfg.look.accent.clone();
    let Some(q) = l.row(tr("Accent"), tr("Automatic follows the wallpaper"), 321.0) else { return };
    let c = l.ui.c;
    let choices = ["", "windows", "#7aa2f7", "#a78bfa", "#f472b6", "#fb7185", "#fb923c", "#facc15", "#4ade80", "#2dd4bf"];
    let mut x = q.right();
    for hex in choices.iter().rev() {
        let r = rect(x - 28.0, q.cy() - 13.0, 26.0, 26.0);
        x -= 31.0;
        let letter = match *hex {
            "" => "A",
            "windows" => "U",
            _ => "",
        };
        let own = st.look.accent.filter(|_| *hex == "windows").map(|c| smooth_core::color::readable(smooth_core::color::rgb(c)));
        let col = own.or(smooth_core::color::Color::parse(hex)).unwrap_or(st.accent);
        l.ui.p.circle(r.cx(), r.cy(), 10.0, col);
        if !letter.is_empty() {
            l.ui.center(letter, r, 11.0, 600, smooth_core::color::rgb(0x101014));
        }
        if *hex == cur {
            l.ui.p.ring(r.cx(), r.cy(), 12.6, 1.8, 1.0, c.text, c.text);
        }
        let v = hex.to_string();
        let name = match *hex {
            "" => tr("Automatic"),
            "windows" => tr("As in Ubuntu"),
            _ => hex,
        };
        l.ui.spot(r, name, 13.0, Act::Set(Rc::new(move |c| c.look.accent = v.clone()))).role = Role::Radio(*hex == cur);
    }
}

fn short_url(u: &str) -> String {
    let host = u.split("//").nth(1).unwrap_or(u).split('/').next().unwrap_or(u);
    format!("{host}/…")
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_compose::Gfx;
    use smooth_core::color::{app_accent, Pal, Palette};

    fn state(dark: bool) -> State {
        let look = smooth_platform::util::SystemLook { dark, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        st.pal = Palette::new(dark, st.accent, st.cfg.look.tint);
        st
    }
    /// What `p` shows, and where its cards are.
    fn page_of(gfx: &Gfx, st: &State, p: Page) -> (Out, Vec<(Rect, Vec<f32>)>, f32) {
        let (ctx, what) = (Ctx { apps: 10, monitor: 1, w: 1920.0, h: 1080.0 }, What::Settings(p));
        let w = W - NAV;
        let (mut out, mut cards, mut h) = (Out::default(), vec![], 0.0);
        gfx.offscreen(8, 8, 1.0, |q| {
            q.inner(rect(0.0, 0.0, w, 9000.0), |q| {
                let mut ui = Ui::of(q, st, ctx, &what);
                let plan = plan(&mut ui, p, w);
                (cards, h) = (plan.cards, plan.h);
                body(&mut ui, p);
                out = ui.out;
            })
        })
        .unwrap();
        (out, cards, h)
    }

    #[test]
    fn the_settings_have_the_colours_of_the_apps() {
        for dark in [true, false] {
            let mut st = state(dark);
            for (accent, desktop) in ["", "windows", "#4ade80"].into_iter().flat_map(|a| [(a, None), (a, Some(0xe95420))]) {
                (st.cfg.look.accent, st.look.accent) = (accent.into(), desktop);
                let p = Pal::new(dark, app_accent(accent, desktop));
                let w = What::Settings(Page::Look);
                assert_eq!(super::super::app(&st, &w), Some(p));
                let c = super::super::palette(&st, &w);
                assert_eq!((c.tint, c.card, c.text, c.accent), ((p.bg, p.bg), p.group(), p.text, p.accent));
                // So has the frame of the keyboard, which is white or black on glass.
                assert_eq!((super::super::focus(&st, &w), super::super::focus(&st, &What::Home)), (p.accent, st.pal.text));
                // What opens in them is a menu of the apps, and everything else stays glass.
                assert_eq!(super::super::palette(&st, &What::Menu(Menu::Language)).solid, p.card);
                for w in [What::Menu(Menu::Bar), What::Home, What::Start, What::Find, What::Switcher, What::Welcome(0)] {
                    assert_eq!(super::super::palette(&st, &w), st.pal, "{w:?}");
                }
            }
        }
    }
    #[test]
    fn every_control_is_inside_a_card() {
        let gfx = Gfx::new().unwrap();
        let mut st = state(true);
        (st.cfg.bar.all_screens, st.cfg.bar.per_screen) = (true, true);
        st.places = vec![(1, "a".into()), (2, "b".into())];
        st.cfg.bar.hidden_apps = vec!["x".into()];
        st.cfg.alerts.muted = vec!["x".into()];
        for find in ["", "volume", "a", "nothing at all"] {
            st.drafts.insert(Field::Find, smooth_core::edit::TextBox::new(find));
            for p in Page::ALL {
                let (out, cards, h) = page_of(&gfx, &st, p);
                assert_eq!(cards.is_empty(), find == "nothing at all", "{p:?} {find}");
                let mut from = 0.0;
                for (r, rows) in &cards {
                    assert!(r.y > from && r.bottom() < h, "{p:?} {find}: cards one below the other, {r:?} {h}");
                    assert!((r.x, r.w) == (EDGE, W - NAV - 2.0 * EDGE) && rows.iter().all(|y| *y > r.y && r.bottom() - y >= LOW), "{p:?}: {r:?} {rows:?}");
                    from = r.bottom();
                }
                // Only the names of the pages, above what was found, are no part of a card.
                for s in out.spots.iter().filter(|s| !matches!(s.act, Act::Open(What::Settings(_)))) {
                    let card = cards.iter().find(|(r, _)| r.contains(s.r.cx(), s.r.cy())).unwrap_or_else(|| panic!("{p:?} {find}: {} is on no card", s.label)).0;
                    assert!(s.r.x >= card.x && s.r.right() <= card.right() && s.r.y >= card.y && s.r.bottom() <= card.bottom(), "{p:?} {find}: {} sticks out", s.label);
                    // And none lies across two rows.
                    let rows = &cards.iter().find(|(r, _)| *r == card).unwrap().1;
                    assert!(!rows.iter().any(|y| s.r.y < y - 0.5 && s.r.bottom() > y + 0.5), "{p:?} {find}: {} lies across a line", s.label);
                }
            }
        }
    }
    /// All that stands still: title bar, side pane, and the name of the page.
    fn frame_of(st: &State, p: Page) -> Out {
        let (ctx, what, mut out) = (Ctx { apps: 10, monitor: 1, w: 1920.0, h: 1080.0 }, What::Settings(p), Out::default());
        let gfx = Gfx::new().unwrap();
        gfx.offscreen(W as u32, H as u32, 1.0, |q| {
            let mut ui = Ui::of(q, st, ctx, &what);
            draw(&mut ui, p);
            out = ui.out;
        })
        .unwrap();
        out
    }
    #[test]
    fn tab_comes_to_the_search_first_and_never_to_the_close_button() {
        let mut st = state(true);
        for find in ["", "volume"] {
            st.drafts.insert(Field::Find, smooth_core::edit::TextBox::new(find));
            let out = frame_of(&st, Page::General);
            let stops: Vec<_> = out.spots.iter().filter(|s| s.stop()).collect();
            assert!(matches!(stops[0].act, Act::Field(Field::Find)));
            assert!(stops[1..].iter().all(|s| matches!(s.act, Act::Open(What::Settings(_)))));
            assert_eq!(stops.len(), 1 + Page::ALL.len());
        }
    }
    #[test]
    fn what_was_looked_for_is_cleared_with_a_click_on_the_end_of_the_field() {
        let mut st = state(true);
        let clear = |st: &State| frame_of(st, Page::General).spots.iter().rposition(|s| matches!(s.act, Act::Clear(Field::Find)));
        assert_eq!(clear(&st), None);
        st.drafts.insert(Field::Find, smooth_core::edit::TextBox::new("volume"));
        let out = frame_of(&st, Page::General);
        let (at, field) = (clear(&st).unwrap(), out.spots.iter().position(|s| matches!(s.act, Act::Field(Field::Find))).unwrap());
        // The last one under the pointer gets the click.
        assert!(at > field && out.spots[field].r.contains(out.spots[at].r.cx(), out.spots[at].r.cy()));
        // The text ends before it.
        let text = out.edits.iter().find(|e| e.0 == Field::Find).unwrap().1;
        assert!(text.right() <= out.spots[at].r.x, "{text:?}");
    }
    #[test]
    fn the_window_is_held_by_its_title_bar_and_not_by_its_cards() {
        let top = frame_of(&state(true), Page::General).body.unwrap().0.y;
        assert!(holds(0.0) && holds(top - 1.0) && !holds(top) && !holds(top + 100.0));
    }
    #[test]
    fn the_close_button_is_the_only_hot_one_and_all_pages_are_there() {
        let out = frame_of(&state(true), Page::Bar);
        let hot: Vec<_> = out.spots.iter().filter(|s| s.hot).collect();
        assert!(hot.len() == 1 && matches!(hot[0].act, Act::Close) && hot[0].r == rect(W - CLOSE, 0.0, CLOSE, TITLE));
        let pages: Vec<_> = out.spots.iter().filter_map(|s| if let (Act::Open(What::Settings(p)), Role::Radio(on)) = (&s.act, s.role) { Some((*p, on)) } else { None }).collect();
        assert_eq!(pages, Page::ALL.map(|p| (p, p == Page::Bar)));
        // The list takes all of the room below the name of the page.
        assert_eq!(out.body.unwrap().0, rect(NAV, HANDLE, W - NAV, H - HANDLE));
    }
}
