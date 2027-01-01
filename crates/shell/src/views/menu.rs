//! Right-click menus.
use crate::layout;
use crate::search;
use crate::state::*;
use crate::ui::*;
use smooth_compose::painter::{Bitmap, Shared};
use smooth_core::color::Pal;
use smooth_core::i18n::tr;
use smooth_core::removal::{self, Remove};
use smooth_core::start::{Pin, Tile};
use smooth_core::stash::StashKind;
use smooth_core::{rect, Rect};
use smooth_platform::image::Pixels;
use smooth_platform::tray::{Mark, MenuItem};
use std::sync::Arc;

struct Item {
    glyph: char,
    label: String,
    act: Act,
    bad: bool,
    /// There, but not to be chosen now.
    off: bool,
    /// Instead of the glyph.
    picture: Option<Arc<Pixels>>,
}
/// The height of a row, how far the rows are from the edge, and how round the light on one is.
const GLASS: (f32, f32, f32) = (34.0, 7.0, 11.0);
/// The same in the menus of the apps.
const APP: (f32, f32, f32) = (30.0, 5.0, 7.0);
const GAP: f32 = 9.0;
/// Marks a line that only says something.
const QUESTION: char = ' ';
/// Leaves the place of the icon empty.
const NONE: char = '\0';

/// Names what the uninstaller belongs to, which may be more than the app that was clicked.
pub fn question(st: &State, id: &str) -> String {
    let name = match st.app(id).map(|a| &a.remove) {
        Some(Remove::Entry(e)) => removal::title(&st.app_name(id), e),
        _ => st.app_name(id),
    };
    tr("Uninstall {}?").replace("{}", &name)
}
/// What opens folders (0) or as task manager (1): ours (""), another app, or what Ubuntu has for it.
pub fn part_chosen(st: &State, part: usize) -> Option<&str> {
    let g = &st.cfg.general;
    let (own, exe) = if part == 0 { (g.own_files, &g.files_exe) } else { (g.own_tasks, &g.tasks_exe) };
    own.then_some(exe.as_str())
}
fn choose_part(c: &mut smooth_core::config::Config, part: usize, to: Option<String>) {
    let g = &mut c.general;
    let (own, exe) = if part == 0 { (&mut g.own_files, &mut g.files_exe) } else { (&mut g.own_tasks, &mut g.tasks_exe) };
    (*own, *exe) = (to.is_some(), to.unwrap_or_default());
}
/// The name of the one that is chosen now.
pub fn part_name(st: &State, part: usize) -> String {
    match part_chosen(st, part) {
        None => tr("As in Ubuntu").into(),
        Some("") => crate::parts::name(part),
        Some(id) => st.app_name(id),
    }
}
/// Those that open in the settings look like the menus of the explorer and the task manager.
pub fn app(st: &State, w: &What) -> Option<Pal> {
    matches!(w, What::Menu(m) if in_settings(m)).then(|| st.app_colours())
}
pub fn in_settings(m: &Menu) -> bool {
    matches!(m, Menu::Language | Menu::Part(_))
}
fn form(m: &Menu) -> (f32, f32, f32) {
    if in_settings(m) {
        APP
    } else {
        GLASS
    }
}
fn items(st: &State, monitor: isize, m: &Menu) -> Vec<Option<Item>> {
    let i = |glyph, label: &str, act| Some(Item { glyph, label: label.into(), act, bad: false, off: false, picture: None });
    let bad = |glyph, label: &str, act| Some(Item { glyph, label: label.into(), act, bad: true, off: false, picture: None });
    match m {
        Menu::App(id) => {
            let t = st.tasks.iter().find(|t| t.id == *id);
            let windows = st.windows_on(id, monitor).len();
            let open = windows > 0;
            let game = id.starts_with("steam:");
            let mut v = vec![];
            if open && !game {
                v.push(i(g::ADD, tr("New window"), Act::NewWindow(id.clone())));
            } else if !open {
                v.push(i(g::WINDOW, tr("Open"), Act::Launch(id.clone())));
            }
            if search::can_be_admin(st, id) {
                v.push(i(g::SHIELD, tr("Run as administrator"), Act::Admin(id.clone())));
            }
            v.extend(search::place(st, id).map(|(glyph, label, act)| i(glyph, label, act)));
            if windows > 1 {
                // The way to them without a mouse to hover with.
                v.push(i(g::APPS, tr("All windows"), Act::Windows(id.clone())));
            }
            v.push(None);
            v.push(if t.is_some_and(|t| t.pinned) { i(g::UNPIN, tr("Unpin from the bar"), Act::Unpin(id.clone())) } else { i(g::PIN, tr("Pin to the bar"), Act::Pin(id.clone())) });
            v.push(if st.cfg.bar.icons.contains_key(id) { i(g::RESTART, tr("Original icon"), Act::ResetIcon(id.clone())) } else { i(g::PICTURE, tr("Change icon…"), Act::ChooseIcon(id.clone())) });
            v.push(i(g::HIDE, tr("Hide from the bar"), Act::HideApp(id.clone())));
            if open {
                v.push(None);
                v.push(i(g::CLOSE, if windows > 1 { tr("Close all windows") } else { tr("Close") }, Act::CloseApp(id.clone())));
                v.push(bad(g::STOP, tr("End task"), Act::EndTask(id.clone())));
            }
            v
        }
        Menu::StartFolder(id) => {
            vec![i(g::FOLDER, tr("Open folder"), Act::StartTile(Tile::Folder(*id))), i(g::EDIT, tr("Rename"), Act::EditFolder(*id)), i(g::APPS, tr("Ungroup"), Act::Ungroup(*id))]
        }
        Menu::StartApp(id) => {
            let [run, pins, gone] = search::with_app(st, id);
            let mut v = vec![i(g::WINDOW, tr("Open"), Act::Launch(id.clone()))];
            v.extend(run.into_iter().map(|(glyph, label, act)| i(glyph, label, act)));
            v.push(None);
            let start = st.start_pins();
            if let Some(f) = st.start_folder().filter(|f| f.apps.contains(id)) {
                v.push(i(g::BACK, tr("Move out of folder"), Act::MoveOut(f.id, id.clone())));
            } else if start.0.iter().any(|p| matches!(p, Pin::App(a) if a == id)) {
                // What dragging does, for the keyboard.
                v.extend(start.folders().take(4).map(|f| i(g::FOLDER, &tr("Move to {}").replacen("{}", &f.name, 1), Act::Group(id.clone(), Tile::Folder(f.id)))));
                if let Some(next) = start.neighbour(id) {
                    v.push(i(g::ADD, &tr("New folder with {}").replacen("{}", &st.app_name(next), 1), Act::Group(id.clone(), Tile::App(next.into()))));
                }
            }
            v.extend(pins.into_iter().map(|(glyph, label, act)| i(glyph, label, act)));
            if !gone.is_empty() {
                v.push(None);
                v.extend(gone.into_iter().map(|(glyph, label, act)| bad(glyph, label, act)));
            }
            v
        }
        Menu::Uninstall(id) => {
            // The question comes first, right under the pointer, so a second click hits nothing.
            let first = Item { glyph: QUESTION, label: question(st, id), act: Act::None, bad: false, off: false, picture: None };
            vec![Some(first), None, bad(g::DELETE, tr("Uninstall"), Act::Uninstall(id.clone())), i(g::CLOSE, tr("Cancel"), Act::None)]
        }
        Menu::File(path) => {
            vec![i(g::WINDOW, tr("Open"), Act::Url(path.clone())), i(g::FOLDER, tr("Show in folder"), Act::Reveal(path.clone())), i(g::COPY, tr("Copy the path"), Act::Copy(path.clone()))]
        }
        Menu::Bar => {
            let mut v = vec![];
            if st.update.newer().is_some() {
                v = vec![i(g::DOWNLOAD, tr("Update Smooth"), Act::Open(What::Update)), None];
            }
            v.extend([i(g::SETTINGS, tr("Settings"), Act::Open(What::Settings(Page::General))), i(g::APPS, tr("What is on the bar"), Act::Open(What::Settings(Page::Bar))), None]);
            v.extend(crate::tools::TOOLS[..crate::tools::IN_MENU].iter().map(|t| i(t.glyph, tr(t.name), Act::Run(t.line.into(), false))));
            v.extend([None, i(g::FOLDER, tr("Files"), Act::Files), i(g::SPEED, tr("Task Manager"), Act::Tasks)]);
            v.extend([i(g::RESTART, tr("Restart Files"), Act::RestartFiles), None, i(g::CLOSE, tr("Quit"), Act::Quit)]);
            v
        }
        Menu::Language => {
            let now = st.cfg.general.language.as_str();
            let line = |code: &str, label: &str| {
                let chosen = code.to_string();
                let act = Act::Set(std::rc::Rc::new(move |c: &mut smooth_core::config::Config| c.general.language = chosen.clone()));
                i(if now == code { g::CHECK } else { NONE }, label, act)
            };
            let mut v = vec![line(smooth_core::i18n::AUTO, tr("Auto"))];
            v.extend(smooth_core::i18n::locales().iter().map(|l| line(l.code, l.name())));
            v
        }
        Menu::Part(part) => {
            let part = *part;
            let now = part_chosen(st, part);
            let line = |to: Option<String>, label: &str| {
                let on = to.as_deref() == now;
                i(if on { g::CHECK } else { NONE }, label, Act::Set(std::rc::Rc::new(move |c: &mut smooth_core::config::Config| choose_part(c, part, to.clone()))))
            };
            // Ours comes first.
            let mut v: Vec<_> = crate::parts::others(part).into_iter().map(|(id, name)| line(Some(id), &name)).collect();
            v.insert(1, line(None, tr("As in Ubuntu")));
            v
        }
        Menu::Power => vec![
            i(g::LOCK, tr("Lock"), Act::Session(Session::Lock)),
            i(g::MOON, tr("Sleep"), Act::Session(Session::Sleep)),
            i(g::SIGN_OUT, tr("Sign out"), Act::Session(Session::SignOut)),
            None,
            i(g::RESTART, tr("Restart"), Act::Session(Session::Restart)),
            i(g::POWER, tr("Shut down"), Act::Session(Session::ShutDown)),
        ],
        Menu::Tray(pid, key) => {
            let (glyph, label) = if st.cfg.bar.tray_pins.contains(key) { (g::UNPIN, tr("Unpin from the bar")) } else { (g::PIN, tr("Pin to the bar")) };
            let mut rows = vec![i(glyph, label, super::quick::toggle_pin(key.clone()))];
            if let Some(pid) = pid {
                rows.push(bad(g::STOP, tr("End task"), Act::EndProcess(*pid)));
            }
            rows
        }
        Menu::TrayItems(icon, all) => {
            let row = |m: &MenuItem| {
                let act = match &m.submenu {
                    Some(v) => Act::Open(What::Menu(Menu::TrayItems(icon.clone(), v.clone()))),
                    None => Act::TrayItem(icon.clone(), m.id),
                };
                let glyph = match m.mark {
                    Mark::Check(true) | Mark::Radio(true) => g::CHECK,
                    _ if m.submenu.is_some() => g::RIGHT,
                    _ => NONE,
                };
                Item { glyph, label: m.label.clone(), act, bad: false, off: !m.enabled, picture: m.image.clone().filter(|_| glyph == NONE) }
            };
            all.iter().map(|m| (!m.separator).then(|| row(m))).collect()
        }
        Menu::Bluetooth(name) => {
            let mut v = vec![];
            if let Some(d) = st.net.devices.iter().find(|d| d.name == *name && d.audio) {
                if d.connected {
                    v.push(i(g::CLOSE, tr("Disconnect"), Act::Link(name.clone(), false)));
                    v.push(i(g::SPEAKER, tr("Play through this device"), Act::Prefer(name.clone())));
                } else {
                    v.push(i(g::BLUETOOTH, tr("Connect"), Act::Link(name.clone(), true)));
                }
                v.push(None);
            }
            v.push(i(g::SETTINGS, tr("Open settings"), Act::Url("settings:bluetooth".into())));
            v
        }
        Menu::Stash(id) => {
            let Some(x) = st.stash.items.iter().find(|i| i.id == *id) else { return vec![] };
            let mut v = vec![
                i(g::PASTE, tr("Paste"), Act::Paste(*id)),
                i(g::COPY, tr("Copy"), Act::StashCopy(*id)),
                i(if x.pinned { g::UNPIN } else { g::PIN }, if x.pinned { tr("Unpin") } else { tr("Keep") }, Act::StashPin(*id)),
                None,
            ];
            match &x.kind {
                StashKind::Files(f) => {
                    if let Some(f) = f.first() {
                        v.push(i(g::WINDOW, tr("Open"), Act::Url(f.clone())));
                        v.push(i(g::FOLDER, tr("Show in folder"), Act::Reveal(f.clone())));
                    }
                }
                StashKind::Text(_) if x.link().is_some() => v.extend(x.link().map(|l| i(g::GLOBE, tr("Open link"), Act::Url(l.into())))),
                StashKind::Image(p) => {
                    v.extend([i(g::WINDOW, tr("Open"), Act::Url(p.clone())), i(g::EDIT, tr("Draw on it"), Act::Edit(p.clone())), i(g::FOLDER, tr("Show in folder"), Act::Reveal(p.clone()))])
                }
                _ => {}
            }
            if v.last().is_some_and(|l| l.is_some()) {
                v.push(None);
            }
            v.push(bad(g::DELETE, tr("Delete"), Act::StashDelete(*id)));
            v
        }
    }
}

pub fn size(st: &State, sh: &Shared, ctx: Ctx, m: &Menu) -> (f32, f32) {
    let v = items(st, ctx.monitor, m);
    let w = v.iter().flatten().map(|i| sh.measure(&i.label, 13.0, if i.glyph == QUESTION { 600 } else { 400 }, None).0 - if i.glyph == QUESTION { 28.0 } else { 0.0 });
    let w = w.fold(120.0, f32::max).min(320.0);
    // Next to the bar there is this much room, and nowhere more.
    let bar = if st.cfg.bar.edge.upright() { layout::MARGIN } else { layout::reserved_depth(st) + 4.0 };
    let room = ctx.h - bar - layout::MARGIN;
    let (row, edge, _) = form(m);
    (w.ceil() + 54.0 + 2.0 * edge, (height(&v, row) + 2.0 * edge).min(room))
}
fn height(v: &[Option<Item>], row: f32) -> f32 {
    v.iter().map(|i| if i.is_some() { row } else { GAP }).sum()
}

pub fn draw(ui: &mut Ui, m: &Menu) {
    let v = items(ui.st, ui.ctx.monitor, m);
    let (row, edge, _) = form(m);
    let (a, all) = (ui.p.area().inset(edge, edge), height(&v, row));
    if all > a.h + 0.5 {
        // What a program puts into the menu of its icon may be longer than the screen is tall.
        ui.out.body = Some((a, all));
    } else {
        rows(ui, v, a, form(m));
    }
}
pub fn body(ui: &mut Ui, m: &Menu) {
    let v = items(ui.st, ui.ctx.monitor, m);
    let a = rect(0.0, 0.0, ui.p.area().w, height(&v, form(m).0));
    rows(ui, v, a, form(m));
}
fn rows(ui: &mut Ui, v: Vec<Option<Item>>, mut a: Rect, (row, _, round): (f32, f32, f32)) {
    let c = ui.c;
    for i in v {
        let Some(i) = i else {
            let r = a.cut_top(GAP);
            ui.p.fill(rect(r.x + 8.0, r.cy() - 0.5, r.w - 16.0, 1.0), 0.0, c.line);
            continue;
        };
        let r = a.cut_top(row);
        if i.glyph == QUESTION {
            ui.text(&i.label, r.inset(11.0, 0.0), 13.0, 600, c.text);
            continue;
        }
        if !i.off {
            ui.spot(r, &i.label, round, i.act);
        }
        let mut q = r.inset(11.0, 0.0);
        let col = if i.bad {
            c.bad
        } else if i.off {
            c.dim
        } else {
            c.text
        };
        let place = q.cut_left(16.0);
        if i.glyph != NONE {
            ui.p.icon(i.glyph, place, 14.0, if i.bad { c.bad } else { c.dim });
        }
        if let Some(p) = &i.picture {
            ui.p.image_fit(&Bitmap::new(p.w, p.h, p.bgra.clone()), place.center(16.0, 16.0), 1.0);
        }
        q.cut_left(12.0);
        ui.text(&i.label, q, 13.0, 400, col);
    }
}

#[test]
fn the_menu_of_a_tray_icon() {
    let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
    let st = State::new(Default::default(), look);
    let line = |id, label: &str| MenuItem { id, label: label.into(), enabled: true, ..Default::default() };
    let all = vec![
        line(1, "Open"),
        MenuItem { separator: true, ..Default::default() },
        MenuItem { mark: Mark::Check(true), enabled: false, ..line(2, "Sound") },
        MenuItem { submenu: Some(vec![line(4, "Away")]), ..line(3, "Status") },
    ];
    let rows = items(&st, 1, &Menu::TrayItems(Default::default(), all));
    let seen: Vec<_> = rows.iter().map(|r| r.as_ref().map(|r| (r.glyph, r.label.as_str(), r.off))).collect();
    assert_eq!(seen, [Some((NONE, "Open", false)), None, Some((g::CHECK, "Sound", true)), Some((g::RIGHT, "Status", false))]);
    assert!(matches!(rows[0], Some(Item { act: Act::TrayItem(_, 1), .. })));
    assert!(matches!(&rows[3], Some(Item { act: Act::Open(What::Menu(Menu::TrayItems(_, v))), .. }) if v[0].id == 4));

    // More than fits above the bar of a small screen.
    let ctx = Ctx { apps: 0, monitor: 1, w: 1280.0, h: 720.0 };
    let long = Menu::TrayItems(Default::default(), (0..60).map(|n| line(n, "Server")).collect());
    assert_eq!(size(&st, &smooth_compose::Gfx::fonts().unwrap(), ctx, &long).1, 720.0 - layout::reserved_depth(&st) - 4.0 - layout::MARGIN);
}
