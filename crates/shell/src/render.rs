//! Draws any view into a file, without touching the screen: `smooth --render home out.png`.
//! Used to look at the interface while working on it, and for the pictures in the docs.
use crate::state::*;
use crate::ui::*;
use crate::{layout, views};
use smooth_compose::{Bitmap, Gfx, Painter};
use smooth_core::agents::{Agent, Phase};
use smooth_core::color::{rgb, Color, Palette};
use smooth_core::config::{Agents, Config, Edge, Island};
use smooth_core::date::Date;
use smooth_core::edit::TextBox;
use smooth_core::feeds::{Sky, Town, Weather};
use smooth_core::i18n::tr;
use smooth_core::ics::Event;
use smooth_core::release::{Note, Release, Version};
use smooth_core::removal::{Entry, Remove};
use smooth_core::stash::{Picture, Sort, StashKind};
use smooth_core::store::{OwnEvent, Todo};
use smooth_core::tasks::Task;
use smooth_core::usage::{Plan, Window};
use smooth_core::{rect, Rect};
use smooth_platform as os;
use smooth_platform::image::Pixels;
use smooth_platform::Result;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// `what out.png [light] [en|pl|ru|…] [scale=1.5] [wall=picture.jpg] [accent=#rrggbb] [whole]`, `whole` with all of a long list.
/// With an accent the picture is used as it is, so that several views can be put back into one scene.
pub fn run(args: &[String]) -> Result<()> {
    let has = |f: &str| args.iter().any(|a| a == f);
    let val = |f: &str| args.iter().find_map(|a| a.strip_prefix(f)?.strip_prefix('='));
    smooth_core::i18n::set_language(args.iter().find(|a| smooth_core::i18n::find(a).is_some()).map_or("en", |a| a.as_str()));
    let gfx = Gfx::new()?;
    gfx.shared.set_locale(smooth_core::i18n::tag());
    let scale: f32 = val("scale").and_then(|s| s.parse().ok()).unwrap_or(1.0);
    let mut st = demo(!has("light"), val("wall"), val("accent").and_then(Color::parse));
    st.cfg.general.show_seconds = has("seconds");
    st.cfg.general.uniform_clock_style = has("uniform-clock");
    if let Some(format) = val("clock") {
        st.cfg.general.clock_format = smooth_core::bar_clock::pattern(format).into();
        st.drafts.insert(Field::ClockFormat, TextBox::new(&st.cfg.general.clock_format));
    }
    if let (Some(b), Some(n)) = (&mut st.battery, val("battery").and_then(|v| v.parse().ok())) {
        (b.percent, b.plugged) = (n, has("plugged"));
    }
    if let Some(t) = val("find") {
        st.drafts.insert(Field::Find, TextBox::new(t));
    }
    if has("network") {
        st.cfg.bar.order.retain(|i| !matches!(i, Island::Wallpaper | Island::Github));
        st.cfg.bar.order.insert(0, Island::Network);
    }
    st.cfg.bar.locked = has("locked");
    st.cfg.bar.same_height = has("even");
    if let Some(playback) = val("playback") {
        st.cfg.bar.pill_only_playing = true;
        st.code = None;
        if let Some(track) = &mut st.track {
            track.playing = playback == "playing";
        }
    }
    if let Some(e) = [("left", Edge::Left), ("right", Edge::Right), ("top", Edge::Top)].iter().find(|e| has(e.0)) {
        st.cfg.bar.edge = e.1;
    }
    if has("apart") {
        use smooth_core::config::Stand;
        for (i, to) in [(Island::Status, Stand::End), (Island::ShowDesktop, Stand::Row), (Island::Memory, Stand::Start), (Island::Disk, Stand::Start)] {
            st.cfg.bar.set_stand(i, to);
        }
    }
    if let Some(v) = args.iter().find_map(|a| a.strip_prefix("corners=")?.parse::<f32>().ok()) {
        st.cfg.look.corners = v;
    }
    smooth_compose::painter::set_corners(st.cfg.look.corners / 100.0);
    st.cfg.bar.battery = if has("ring") {
        smooth_core::config::BatteryLook::Ring
    } else if has("rounded") {
        smooth_core::config::BatteryLook::Rounded
    } else {
        Default::default()
    };
    let name = args.first().map_or("bar", |s| s.as_str());
    if name == "layers" {
        let dir = std::path::PathBuf::from(args.get(1).map_or(".", |s| s.as_str()));
        let names: Vec<_> = args[2.min(args.len())..].iter().filter(|a| *a != "light" && smooth_core::i18n::find(a).is_none() && !a.contains('=')).collect();
        // Sharp enough to be seen from up close.
        crate::icons::SIZE.store(256, std::sync::atomic::Ordering::Relaxed);
        let picture = |f: &str| val(f).and_then(|p| os::image::load(p, 512).ok()).map(|p| Bitmap::new(p.w, p.h, p.bgra));
        let mut icons = std::collections::HashMap::from([("Notes".to_string(), picture("icon"))]);
        icons.insert(format!("{}{}", crate::icons::FACE, val("face").unwrap_or("")), picture("face"));
        let staged = || {
            let mut st = demo(!has("light"), None, val("accent").and_then(Color::parse));
            st.notes[0].face = val("face").map(|f| smooth_core::toast::Face { path: f.into(), round: true });
            if let Some(p) = val("cover").and_then(|p| os::image::load(p, 640).ok()) {
                let tint = smooth_core::color::accent(&p.rgba());
                st.cover = Some((Arc::new(p.clone()), Bitmap::new(p.w, p.h, p.bgra), tint));
            }
            st
        };
        return layers(&gfx, staged, icons, &dir, &names, scale);
    }
    let Some(list) = pick(&mut st, name) else {
        eprintln!("unknown view: {name}");
        std::process::exit(2);
    };
    let out = args.get(1).cloned().unwrap_or("out.png".into());
    // The first pass finds out which pictures are needed, and how much of a list is out of sight.
    let mut more = 0.0;
    for _ in 0..2 {
        gfx.shared.cut();
        let (w, h, px, hidden) = paint(&gfx, &st, &list, scale, more)?;
        more = if has("whole") { more + hidden } else { 0.0 };
        let wanted: Vec<String> = st.wanted.borrow_mut().drain().collect();
        for k in wanted {
            let i = crate::icons::load(&k, None).map(|p| Bitmap::new(p.w, p.h, p.bgra));
            st.icons.borrow_mut().insert(k, i);
        }
        os::image::save_png(std::path::Path::new(&out), &Pixels { w, h, bgra: px })?;
    }
    for s in gfx.shared.cut() {
        eprintln!("does not fit: {s}");
    }
    Ok(())
}

fn pick(st: &mut State, name: &str) -> Option<Vec<What>> {
    let page = |s: &str| Page::ALL.into_iter().find(|p| format!("{p:?}").to_lowercase() == s);
    let island = |s: &str| Island::ALL.iter().copied().find(|i| format!("{i:?}").to_lowercase() == s);
    Some(vec![match name {
        "bar" => return Some(vec![]),
        "clock" => {
            st.now += 35;
            What::Island(Island::Status)
        }
        "home" => What::Home,
        "home-exact" => {
            (st.timer, st.timer_exact) = (None, true);
            What::Home
        }
        "month" => {
            st.month = true;
            st.tab = Tab::Todo;
            What::Home
        }
        "notes" => {
            st.tab = Tab::Notes;
            What::Home
        }
        "start" => What::Start,
        "start-folders" | "start-folder" | "start-rename" | "start-group" | "start-insert" => {
            use smooth_core::start::{Drag, Tile, Zone};
            let mut pins = st.start_pins();
            let app = |i: usize| Tile::App(st.taskbar_pins[i].clone());
            pins.group(&app(1), &app(0), "Work");
            if name != "start-insert" && name != "start-group" {
                pins.group(&app(2), &Tile::Folder(1), "Work");
            }
            st.cfg.bar.start_pins = Some(pins);
            match name {
                "start-folder" | "start-rename" => {
                    st.start_folder = Some(1);
                    if name == "start-rename" {
                        st.field = Some(Field::FolderName);
                        st.drafts.insert(Field::FolderName, TextBox::new("Work"));
                    }
                    return Some(vec![What::StartFolder(1)]);
                }
                "start-group" | "start-insert" => {
                    let mut d = Drag::new(&st.start_pins(), None, &Tile::App(st.taskbar_pins[4].clone()))?;
                    d.aim(Some(if name == "start-group" { Zone::Over(1) } else { Zone::Between(1) }), false);
                    d.arm();
                    st.pin_drag = Some(d);
                }
                _ => {}
            }
            What::Start
        }
        "find" => {
            st.field = Some(Field::Search);
            What::Find
        }
        "find-results" => {
            st.drafts.insert(Field::Search, TextBox::new("no"));
            st.field = Some(Field::Search);
            st.results = crate::search::results(st, "no");
            What::Find
        }
        "search" => {
            st.drafts.insert(Field::Search, TextBox::new("no"));
            st.field = Some(Field::Search);
            st.results = crate::search::results(st, "no");
            What::Start
        }
        "code" => What::Code,
        "clips" | "clips-pictures" | "clips-search" | "clips-empty" | "shot" | "pill-shot" => {
            copy(st);
            if name.ends_with("pictures") {
                st.sort = Sort::Pictures;
            }
            if name.ends_with("search") {
                st.drafts.insert(Field::Clips, TextBox::new("the"));
            }
            if name.ends_with("empty") {
                st.stash = Default::default();
            }
            st.field = Some(Field::Clips);
            st.clips = st.stash.find(st.draft(Field::Clips), st.sort);
            st.selected = st.newest();
            match name {
                "shot" => What::Shot,
                "pill-shot" => {
                    (st.track, st.code) = (None, None);
                    What::Island(Island::Pill)
                }
                _ => What::Clips,
            }
        }
        "update" | "updating" | "updated" | "stuck" => {
            st.update = new_version(name != "updated");
            match name {
                "updating" => st.update.stage = Stage::Fetching(0.46),
                "stuck" => st.update.stage = Stage::Failed(tr("What arrived is not what was published").into()),
                _ => {}
            }
            What::Update
        }
        "about" => {
            st.update = new_version(true);
            What::Settings(Page::About)
        }
        "newer" => {
            st.update = new_version(true);
            What::Home
        }
        "switcher" => What::Switcher,
        "windows" => What::Windows("Notes".into()),
        "media-preview" | "media-paused" => {
            let id = "firefox_firefox.desktop";
            st.players.push(os::media::Player { key: 1, app: id.into(), playing: name == "media-preview", can_play_pause: true, can_prev: true, can_next: true });
            st.owner.insert(401, id.into());
            st.wins.push(os::wins::Win { hwnd: 401, title: "Northern Lights – The Quiet Hours".into(), aumid: id.into(), exe: String::new(), pid: 1, minimized: true, monitor: 1 });
            What::Windows(id.into())
        }
        "carried" => What::Carried(61),
        "quick" => What::Quick(Quick::Main),
        "quick-display" => {
            st.screens.clear();
            What::Quick(Quick::Main)
        }
        "tray-quick" | "tray-pins" | "tray-bar" => {
            for (id, label) in [
                ("org.gnome.Nautilus.desktop", "Files"),
                ("org.gnome.TextEditor.desktop", "Text Editor"),
                ("net.nokyan.Resources.desktop", "Resources"),
                ("firefox_firefox.desktop", "Firefox"),
                ("org.gnome.Snapshot.desktop", "Camera"),
                ("org.gnome.Ptyxis.desktop", "Terminal"),
            ] {
                let Some(p) = crate::icons::load(id, None) else { continue };
                let i = st.tray.len();
                st.icons.borrow_mut().insert(format!("tray:{i}"), Some(Bitmap::new(p.w, p.h, p.bgra.clone())));
                let mut icon = os::tray::Icon::default();
                icon.tip = label.into();
                icon.pin_key = id.into();
                icon.image = Some(Arc::new(p));
                st.tray.push(icon);
                if matches!(i, 0 | 2 | 3) {
                    st.cfg.bar.toggle_tray_pin(id);
                }
            }
            match name {
                "tray-bar" => {
                    st.cfg.bar.order.retain(|i| !matches!(i, Island::Wallpaper | Island::Github | Island::Ai));
                    st.tasks.retain(|t| matches!(t.id.as_str(), "org.gnome.Nautilus.desktop" | "firefox_firefox.desktop" | "Notes"));
                    st.code = None;
                    return Some(vec![]);
                }
                "tray-quick" => What::Quick(Quick::Main),
                _ => What::Quick(Quick::Tray),
            }
        }
        "wifi" | "wifi-refreshing" => {
            st.net.scanning = name == "wifi-refreshing";
            What::Quick(Quick::Wifi)
        }
        "bluetooth" => What::Quick(Quick::Bluetooth),
        "mixer" | "mixer-empty" => {
            st.mixer = true;
            if name == "mixer-empty" {
                st.sound.sessions.clear();
            }
            What::Quick(Quick::Main)
        }
        "sound" => What::Quick(Quick::Sound),
        "power" => What::Quick(Quick::Power),
        "weather" => What::Weather,
        "menu" => What::Menu(Menu::App("Notes".into())),
        "menu-bar" => What::Menu(Menu::Bar),
        "menu-files" => What::Menu(Menu::Part(0)),
        "menu-tasks" => What::Menu(Menu::Part(1)),
        "menu-bluetooth" => What::Menu(Menu::Bluetooth("Headphones".into())),
        "find-tool" => {
            st.drafts.insert(Field::Search, TextBox::new("disks"));
            st.field = Some(Field::Search);
            st.results = crate::search::results(st, "disks");
            What::Find
        }
        "menu-language" => What::Menu(Menu::Language),
        "menu-start" => What::Menu(Menu::StartApp("Notes".into())),
        "menu-uninstall" => What::Menu(Menu::Uninstall("Notes".into())),
        "tip" => What::Tip("Visual Studio Code".into()),
        "welcome0" => What::Welcome(0),
        "welcome1" => What::Welcome(1),
        "welcome2" => What::Welcome(2),
        _ => match name.split_once('-') {
            Some(("settings", p)) => What::Settings(page(p)?),
            Some(("widget", i)) => What::Widget(island(i)?),
            Some(("pill", mode)) => {
                if mode != "music" {
                    st.track = None;
                }
                let soon = Instant::now() + Duration::from_secs(60);
                match mode {
                    "toast" => st.toast = st.notes.first().map(|n| Toast { note: n.clone(), until: soon, to: To::Sender }),
                    "agent" => st.agents = Some(vec![agent("Dark theme for the settings", Phase::Question)]),
                    "agents" => st.agents = Some(vec![agent("Dark theme for the settings", Phase::Working), agent("Release notes", Phase::Working)]),
                    "code" => {}
                    "volume" => st.volume_until = Some(soon),
                    "timer" => st.timer = Some(Timer { total: 1500, ends: Instant::now() + Duration::from_secs(1112), paused: None, focus: true }),
                    _ => {}
                }
                st.cfg.alerts.agents = Agents::All;
                if mode != "code" {
                    st.code = None;
                }
                if mode == "next" {
                    st.events[0].start = st.now + 720;
                }
                What::Island(Island::Pill)
            }
            _ => return None,
        },
    }])
}

/// Somebody has been copying for a while; the pictures are the ones Ubuntu comes with.
fn copy(st: &mut State) {
    let utc = os::util::now();
    let mut put = |k, ago, p| {
        st.stash.push(k, utc - ago, p);
    };
    // To know how large they are takes seconds, and the tests ask for each view.
    static FOUND: std::sync::OnceLock<Vec<(String, Picture)>> = std::sync::OnceLock::new();
    let found = FOUND.get_or_init(|| {
        let names = [
            "mizuno-as-Winter_Grand_Triangle.jpg",
            "mizuno-as-Big_Dipper.jpg",
            "manuej-Vor.jpg",
            "mendhak-Red_Acer.jpg",
            "endycal-Flying_Boxes_Dark.png",
            "iryge-Anomaly.png",
            "cnusr25-Simple_Raccoon_Light.png",
            "mendhak-Bluebells_Suspended_In_Time.jpg",
        ];
        let look = |(i, name): (usize, &str)| {
            let path = format!("/usr/share/backgrounds/{name}");
            let Pixels { w, h, .. } = os::image::load(&path, 4096).ok()?;
            let bytes = std::fs::metadata(&path).map_or(0, |m| m.len());
            Some((path, Picture { w, h, bytes, shot: i % 2 == 1 }))
        };
        names.into_iter().enumerate().filter_map(look).collect()
    });
    let mut at = 86400 * 3;
    for (path, picture) in found {
        put(StashKind::Image(path.clone()), at, Some(*picture));
        at /= 3;
    }
    put(StashKind::Text("#2f7cf6".into()), 400, None);
    put(
        StashKind::Text("The harbour office opens at eight. Bring the blue folder and both sets of keys, and ask for the tide table at the desk.\n\nThe boat leaves from the second pier.".into()),
        200,
        None,
    );
    put(StashKind::Files(vec!["/usr/bin/gnome-text-editor".into(), "/etc/os-release".into()]), 120, None);
    put(StashKind::Text("https://www.rust-lang.org/learn".into()), 50, None);
    if let Some(i) = st.stash.items.iter().find(|i| i.shot()) {
        st.shot = Some(Shot { id: i.id, until: Instant::now() + Duration::from_secs(60), away: false });
    }
}

/// The parts of views, each in a file of its own and without the glass, for putting them together elsewhere.
/// `layers.json` says where everything goes. A view can have a value: `pill-volume:0.4`, `search:timer 10`.
fn layers(gfx: &Rc<Gfx>, demo: impl Fn() -> State, mut icons: std::collections::HashMap<String, Option<Rc<Bitmap>>>, dir: &std::path::Path, names: &[&String], scale: f32) -> Result<()> {
    let _ = std::fs::create_dir_all(dir);
    let sh = &gfx.shared;
    let four = |r: Rect| serde_json::json!([r.x, r.y, r.w, r.h]);
    let hex = |c: Color| serde_json::json!([c.r, c.g, c.b, c.a]);
    let mut all = serde_json::Map::new();
    for (n, full) in names.iter().enumerate() {
        let (name, value) = full.split_once(':').unwrap_or((full, ""));
        let mut st = demo();
        let Some(list) = pick(&mut st, name) else {
            eprintln!("unknown view: {name}");
            continue;
        };
        let number = value.parse::<f32>().ok();
        match (name, number) {
            ("pill-volume", Some(v)) => st.sound.volume = v,
            ("pill-timer", Some(v)) => st.timer = Some(Timer { total: 600, ends: Instant::now(), paused: None, focus: false }).map(|t| Timer { ends: t.ends + Duration::from_secs_f32(v), ..t }),
            ("switcher", Some(v)) => {
                st.selected = v as usize;
                st.switch.truncate(6);
            }
            ("search" | "find", _) if !value.is_empty() => {
                st.drafts.insert(Field::Search, TextBox::new(value));
                st.results = crate::search::results(&st, value);
                st.selected = 0;
            }
            _ => {}
        }
        let mut ctx = Ctx { apps: 10, monitor: 1, w: 1920.0, h: 1080.0 };
        let whole = list.is_empty();
        let parts: Vec<(What, Rect)> = if whole {
            layout::islands(&st, sh, &mut ctx, None).into_iter().map(|(i, r)| (What::Island(i), r)).collect()
        } else {
            let s = views::size(&st, sh, ctx, &list[0]);
            vec![(list[0].clone(), rect(0.0, 0.0, s.0, s.1))]
        };
        for (what, r) in parts {
            let key = match &what {
                What::Island(i) if whole => format!("{full}/{}", format!("{i:?}").to_lowercase()),
                _ => full.to_string(),
            };
            let file = |k: &str| format!("{n}{}{k}.png", if whole { key.rsplit('/').next().unwrap_or("") } else { "" });
            let mut out = Out::default();
            // Twice: the first time finds out which pictures are needed.
            for _ in 0..2 {
                st.icons.borrow_mut().extend(icons.clone());
                let (w, h) = ((r.w * scale).ceil() as u32, (r.h * scale).ceil() as u32);
                let bgra = gfx.offscreen(w, h, scale, |p| {
                    p.inner(rect(0.0, 0.0, r.w, r.h), |p| {
                        let mut ui = Ui::of(p, &st, ctx, &what);
                        views::draw(&mut ui, &what);
                        out = ui.out;
                    });
                    if let Some((a, h)) = out.body {
                        p.clip(a);
                        p.inner(rect(a.x, a.y, a.w, h), |p| views::body(&mut Ui::of(p, &st, ctx, &what), &what));
                        p.unclip();
                    }
                })?;
                os::image::save_png(&dir.join(file("")), &Pixels { w, h, bgra })?;
                for k in st.wanted.borrow_mut().drain() {
                    icons.entry(k.clone()).or_insert_with(|| crate::icons::load(&k, None).map(|p| Bitmap::new(p.w, p.h, p.bgra)));
                }
            }
            let mut sprites = vec![];
            for (i, s) in out.sprites.iter().enumerate() {
                let (w, h) = ((s.r.w * scale * 1.5).ceil() as u32, (s.r.h * scale * 1.5).ceil() as u32);
                let bgra = gfx.offscreen(w, h, scale * 1.5, |p| draw_sprite(p, &st.pal, &s.draw, p.area()))?;
                let name = file(&format!("-{i}"));
                os::image::save_png(&dir.join(&name), &Pixels { w, h, bgra })?;
                sprites.push(serde_json::json!({ "key": s.key, "at": four(s.r), "file": name }));
            }
            let view = serde_json::json!({
                "file": file(""), "at": four(r), "radius": views::radius(&what, r), "sprites": sprites,
                "ring": out.ring.map(|(r, q)| serde_json::json!([r.x, r.y, r.w, r.h, q])),
                "wave": out.wave.map(|(r, c)| serde_json::json!({ "at": four(r), "colour": hex(c) })),
                "caret": out.caret.map(four),
                "windows": out.thumbs.iter().map(|(h, r)| serde_json::json!({ "id": h, "at": four(*r) })).collect::<Vec<_>>(),
                "spots": out.spots.iter().map(|s| serde_json::json!({ "name": s.label, "at": four(s.r) })).collect::<Vec<_>>(),
            });
            all.insert(key, view);
        }
        let p = &st.pal;
        all.insert("palette".into(), serde_json::json!({ "accent": hex(p.accent), "text": hex(p.text), "dim": hex(p.dim), "rim": hex(p.rim), "top": hex(p.tint.0), "bottom": hex(p.tint.1) }));
    }
    let _ = std::fs::write(dir.join("layers.json"), serde_json::Value::Object(all).to_string());
    Ok(())
}

fn new_version(newer: bool) -> Update {
    let own = Version::own();
    let item = |t: &str| Note::Item(t.into());
    let notes = vec![
        Note::Head("New".into()),
        item("Smooth updates itself: the pill tells when there is a new version, one click brings it."),
        item("Windows can be moved to another screen by dragging their preview."),
        Note::Head("Better".into()),
        item("Alt+Tab lays windows out wider than tall."),
        item("Notifications show the picture of whoever wrote."),
    ];
    let version = if newer { Version(own.0, own.1 + 1, 0) } else { own };
    let release = Release { version, notes, page: String::new(), files: vec![] };
    Update { release: Some(release), stage: Stage::Rest, looked: Some(Date::new(2026, 5, 14).at(16 * 60)) }
}

fn agent(title: &str, phase: Phase) -> Agent {
    Agent { id: title.into(), title: title.into(), project: "Notes".into(), run: String::new(), phase }
}

fn glass(p: &mut Painter, c: &Palette, r: Rect, radius: f32) {
    // The painter makes corners less round by itself.
    let radius = radius / smooth_compose::painter::corners().max(0.01);
    for i in (1..=14).rev() {
        let g = i as f32 * 1.6;
        p.fill(rect(r.x - g, r.y - g + 2.0, r.w + 2.0 * g, r.h + 2.0 * g), radius + g, Color::BLACK.alpha(if c.dark { 0.011 } else { 0.005 }));
    }
    p.fill_gradient(r, radius, &[(0.0, c.tint.0), (1.0, c.tint.1)], false);
    p.stroke(r, radius, 1.0, c.rim);
}

/// One view the way the compositor would show it.
pub fn view(p: &mut Painter, st: &State, ctx: Ctx, w: &What, r: Rect) -> Out {
    let (mut out, app) = (Out::default(), views::app(st, w).is_some());
    let c = views::palette(st, w);
    let ring = |p: &mut Painter, (r, q): (Rect, f32)| if app { p.fill(r, q, c.chosen()) } else { p.stroke(r, q, 2.0, c.accent) };
    let caret = if app { c.text } else { c.accent };
    p.inner(r, |p| {
        let mut ui = Ui::of(p, st, ctx, w);
        views::draw(&mut ui, w);
        out = ui.out;
        if let Some(r) = out.ring {
            ring(p, r);
        }
        for s in &out.sprites {
            draw_sprite(p, &c, &s.draw, s.r);
        }
        if let Some((r, c)) = out.wave {
            for i in 0..5 {
                let h = r.h * [0.45, 0.8, 1.0, 0.6, 0.3][i];
                p.fill(rect(r.x + i as f32 * 5.6, r.cy() - h / 2.0, 3.4, h), 1.7, c);
            }
        }
        if let Some((r, t, s)) = &out.marquee {
            p.text(t, *r, *s);
        }
        if let Some(r) = out.caret {
            p.fill(r, 0.8, caret);
        }
        for (_, r) in &out.thumbs {
            p.fill_gradient(*r, 9.0, &[(0.0, rgb(0x2b3350)), (1.0, rgb(0x10131f))], false);
        }
        if let Some((r, h)) = out.body {
            p.clip(r);
            p.inner(rect(r.x, r.y, r.w, h), |p| {
                let mut ui = Ui::of(p, st, ctx, w);
                views::body(&mut ui, w);
                let o = ui.out;
                if let Some(r) = o.ring {
                    ring(p, r);
                }
                if let Some(c) = o.caret {
                    p.fill(c, 0.8, caret);
                }
                if let Some(d) = &st.pin_drag {
                    for (i, t) in d.tiles.iter().enumerate().filter(|(i, _)| *i != d.from) {
                        p.inner(o.pin_cells[d.position(i)], |p| {
                            let ui = Ui::new(p, st, ctx);
                            views::start::paint_tile(&ui, ui.p.area(), t, d.preview(i));
                        });
                    }
                }
            });
            p.unclip();
        }
    });
    out
}
/// The view `more` taller than it is, and how much of its list is still out of sight.
fn paint(gfx: &Rc<Gfx>, st: &State, list: &[What], scale: f32, more: f32) -> Result<(u32, u32, Vec<u8>, f32)> {
    let mut hidden = 0.0;
    let sh = &gfx.shared;
    let mut ctx = Ctx { apps: 10, monitor: 1, w: 1920.0, h: 1080.0 };
    let (w, h) = match list.first() {
        // The whole length of the bar, and what is next to it.
        None if st.cfg.bar.edge.upright() => (430.0, 1080.0),
        None => (1920.0, 130.0),
        Some(x) => {
            let s = views::size(st, sh, ctx, x);
            (s.0 + 80.0, s.1 + 80.0 + more)
        }
    };
    let (pw, ph) = ((w * scale) as u32, (h * scale) as u32);
    let px = gfx.offscreen(pw, ph, scale, |p| {
        match &st.wallpaper {
            Some(b) => p.image(b, p.area(), 0.0, 1.0),
            None => p.fill_gradient(p.area(), 0.0, &[(0.0, rgb(0x3a4a7a)), (1.0, rgb(0xb0688c))], true),
        }
        match list.first() {
            None => {
                let all = layout::islands(st, sh, &mut ctx, None);
                for (i, r) in all {
                    let r = r.offset(if st.cfg.bar.edge == Edge::Right { w - ctx.w } else { 0.0 }, if st.cfg.bar.edge == Edge::Bottom { h - ctx.h } else { 0.0 });
                    let what = What::Island(i);
                    glass(p, &st.pal, r, views::radius(&what, r));
                    view(p, st, ctx, &what, r);
                }
            }
            Some(x) => {
                let r = rect(40.0, 40.0, w - 80.0, h - 80.0);
                glass(p, &views::palette(st, x), r, views::radius(x, r));
                hidden = view(p, st, ctx, x, r).body.map_or(0.0, |(r, h)| (h - r.h).max(0.0));
            }
        }
    })?;
    Ok((pw, ph, px, hidden))
}

/// A made-up day, so that every view has something to show.
fn demo(dark: bool, wall: Option<&str>, accent: Option<Color>) -> State {
    let mut cfg = Config::default();
    cfg.general.name = "Ada".into();
    cfg.bar.order = vec![Island::Wallpaper, Island::Github, Island::Cpu, Island::Memory, Island::Status, Island::Pill, Island::Apps, Island::Ai, Island::Disk, Island::ShowDesktop];
    cfg.weather.town = Some(Town { name: "Kraków".into(), region: "Małopolskie, Polska".into(), lat: 50.0, lon: 20.0 });
    cfg.feeds.github = "ada".into();
    cfg.bar.hidden_apps = vec!["Hidden".into()];
    let mut st = State::new(cfg, os::util::SystemLook { dark, transparency: true, animations: true, h24: true, language: "en", accent: None });
    let day = Date::new(2026, 5, 14);
    (st.now, st.day) = (day.at(16 * 60 + 29), day);
    st.user = "Ada Nowak".into();
    let picture = match wall {
        Some(f) => os::image::load(f, if accent.is_some() { 4096 } else { 480 }).ok(),
        None => None,
    };
    if let (None, Some(a)) = (&picture, accent) {
        st.accent = a;
        st.cfg.bar.order.retain(|i| *i != Island::Wallpaper);
    }
    if let Some(mut p) = picture {
        match accent {
            Some(a) => {
                st.accent = a;
                st.cfg.bar.order.retain(|i| *i != Island::Wallpaper);
            }
            None => {
                st.accent = smooth_core::color::accent(&p.rgba()).unwrap_or(st.accent);
                p.blur(9);
            }
        }
        st.wallpaper = Some(Bitmap::new(p.w, p.h, p.bgra));
    }
    st.pal = Palette::new(dark, st.accent, st.cfg.look.tint);
    let app = |id: &str, name: &str, t: &str| os::apps::App { id: id.into(), name: name.into(), target: t.into(), ..Default::default() };
    st.apps = vec![
        app("org.gnome.Nautilus.desktop", "Files", ""),
        app("org.gnome.TextEditor.desktop", "Text Editor", ""),
        app("org.gnome.Calculator.desktop", "Calculator", ""),
        app("org.gnome.Loupe.desktop", "Image Viewer", ""),
        app("org.gnome.Ptyxis.desktop", "Terminal", ""),
        app("firefox_firefox.desktop", "Firefox", ""),
        app("Notes", "Notes", ""),
        app("org.gnome.Settings.desktop", "Settings", ""),
    ];
    let notes = &mut st.apps[6];
    (notes.target, notes.remove) = ("/opt/notes/notes".into(), Remove::Entry(Entry { name: "Notes".into(), ..Default::default() }));
    let ids: Vec<String> = st.apps.iter().map(|a| a.id.clone()).collect();
    st.taskbar_pins = ids[..5].to_vec();
    st.tasks = ids
        .iter()
        .enumerate()
        .map(|(i, id)| Task { id: id.clone(), windows: if i % 2 == 0 { (0..1 + i as isize / 3).map(|k| (i * 10) as isize + k + 1).collect() } else { vec![] }, pinned: i < 5 })
        .collect();
    for t in &st.tasks {
        for w in &t.windows {
            st.owner.insert(*w, t.id.clone());
            let title = match w {
                1 => "Pictures",
                21 => "Calculator",
                41 => "cargo build",
                42 => "~/projects",
                61 => "Packing list",
                62 => "Recipes",
                _ => "Ideas for the garden",
            };
            st.wins.push(os::wins::Win { hwnd: *w, title: title.into(), aumid: t.id.clone(), exe: String::new(), pid: 1, minimized: w % 4 == 3, monitor: 1 });
        }
    }
    st.active = 21;
    st.attention.insert(61);
    st.switch = st.wins.iter().map(|w| w.hwnd).collect();
    st.selected = 1;
    let mut cover = vec![];
    for y in 0..96u32 {
        for x in 0..96u32 {
            let d = ((x as f32 - 60.0).hypot(y as f32 - 38.0) / 26.0).min(1.0);
            cover.extend_from_slice(&[(150.0 - 70.0 * d) as u8, (120.0 + 60.0 * (1.0 - d)) as u8, (240.0 - 60.0 * d - y as f32 * 0.6) as u8, 255]);
        }
    }
    let cover = Arc::new(Pixels { w: 96, h: 96, bgra: cover });
    let tint = smooth_core::color::accent(&cover.rgba());
    st.cover = Some((cover.clone(), Bitmap::new(96, 96, cover.bgra.clone()), tint));
    st.track = Some(os::media::Track {
        app: "firefox_firefox.desktop".into(),
        title: "Northern Lights".into(),
        artist: "The Quiet Hours".into(),
        cover: Some(cover),
        playing: true,
        position: 83.0,
        duration: 214.0,
        at: Instant::now(),
        rate: 1.0,
        can_next: true,
        can_prev: true,
        can_seek: true,
        sources: 2,
    });
    let dev = |id: &str, name: &str, h| os::audio::Device { id: id.into(), name: name.into(), headphones: h };
    let ses = |exe: &str, volume, muted| os::audio::Session { exe: exe.into(), volume, muted, playing: true, device: "a".into() };
    st.sound = os::audio::Sound {
        volume: 0.62,
        muted: false,
        device: "a".into(),
        devices: vec![dev("a", "Headphones", true), dev("b", "Desk speakers", false)],
        sessions: vec![ses("org.gnome.Nautilus.desktop", 0.8, false), ses("org.gnome.TextEditor.desktop", 0.4, true), ses("", 0.5, false)],
        stepped: None,
    };
    let wifi = |s: &str, signal, secure, known, connected| os::net::Wifi { ssid: s.into(), signal, secure, known, connected, profile: String::new() };
    let bt = |n: &str, connected, battery| os::net::Bluetooth { name: n.into(), connected, battery, audio: true };
    st.net = os::net::Net {
        online: true,
        name: "Lighthouse".into(),
        wireless: true,
        bars: 3,
        wifi: Some(true),
        scanning: false,
        bluetooth: Some(true),
        networks: vec![wifi("Lighthouse", 90, true, true, true), wifi("Harbour Guest", 70, false, false, false), wifi("Library", 40, true, false, false)],
        failed: Some("Harbour Guest".into()),
        devices: vec![bt("Headphones", true, Some(80)), bt("Keyboard", false, None)],
        ..Default::default()
    };
    st.wifi_ask = Some("Library".into());
    st.battery = Some(os::power::Battery { percent: 78, charging: false, plugged: false, saver: false, minutes: Some(312) });
    st.screens = vec![os::power::Screen { monitor: 1, level: 0.7 }];
    st.mode = Some(os::power::Mode::Balanced);
    const GB: u64 = 1 << 30;
    let disk = |path: &str, label: &str, free, total, busy| os::stats::Disk { path: path.into(), label: label.into(), free: free * GB, total: total * GB, busy };
    st.stats =
        os::stats::Stats { cpu: 0.41, mem_used: 27 * GB, mem_total: 32 * GB, disks: vec![disk("/", "", 296, 953, 0.23), disk("/media/games", "Games", 120, 1862, 0.04)], down: 1.4e6, up: 9.2e4 };
    st.cpu = (0..60).map(|i| 0.25 + 0.2 * (i as f32 * 0.35).sin().abs() + if i % 13 == 0 { 0.25 } else { 0.0 }).collect();
    st.traffic = (0..60).map(|i| (6e5 + 5e5 * (i as f32 * 0.3).sin(), 1e5 + 8e4 * (i as f32 * 0.5).cos())).collect();
    st.top = [("nautilus", 0.12, 900), ("gnome-text-editor", 0.06, 420), ("gnome-calculator", 0.02, 300), ("loupe", 0.01, 210), ("ptyxis", 0.01, 120), ("bash", 0.0, 80)]
        .iter()
        .map(|p| os::stats::Process { exe: format!("/usr/bin/{}", p.0), cpu: p.1, memory: p.2 << 20 })
        .collect();
    let utc = os::util::now();
    let note = |id, app: &str, aumid: &str, title: &str, body: &str, ago| os::notify::Note {
        id,
        app: app.into(),
        aumid: aumid.into(),
        title: title.into(),
        body: body.into(),
        at: utc - ago,
        face: None,
        quiet: false,
    };
    st.notes = vec![
        note(1, "Mail", "firefox_firefox.desktop", "Olek Kowal", "Are we still on for tomorrow? I can bring the prints.", 240),
        note(2, "Calendar", "org.gnome.TextEditor.desktop", "Design review", "Starts in 15 minutes in the small room", 3000),
    ];
    st.code = Some(Code { digits: "482913".into(), from: "Messages".into(), copied: false, until: Instant::now() + Duration::from_secs(60) });
    for (t, k) in [
        (500, StashKind::Text("https://www.rust-lang.org/learn".into())),
        (90, StashKind::Files(vec!["/usr/bin/gnome-text-editor".into(), "b".into()])),
        (40, StashKind::Text("Meet at the north entrance, 13:00".into())),
        (5, StashKind::Code { code: "482913".into(), from: "Messages".into() }),
    ] {
        st.stash.push(k, utc - t, None);
    }
    st.stash.items[1].pinned = true;
    st.todos = [("Send the invoice", false), ("Water the plants", false), ("Book train tickets", true)].iter().map(|t| Todo { text: t.0.into(), done: t.1, day }).collect();
    let ev = |t: &str, place: &str, d: i64, m: i64, len: i64| Event { title: t.into(), place: place.into(), start: day.add(d).at(m), end: day.add(d).at(m + len), all_day: false };
    st.events = vec![ev("Design review", "Small room", 0, 990, 45), ev("Dinner with Ola", "", 0, 1140, 90), ev("Dentist", "", 2, 600, 30), ev("Release day", "", 4, 540, 60)];
    st.own = vec![OwnEvent { title: "Call the bank".into(), start: day.at(17 * 60 + 30) }];
    st.weather = Some(Weather {
        temp: 17.0,
        feels: 15.4,
        wind: 14.0,
        humidity: 62.0,
        sky: Sky::Partly,
        day: true,
        hours: (0..24).map(|i| (((16 + i) % 24) as u8, 17.0 - i as f32 * 0.4, if i % 5 == 3 { Sky::Rain } else { Sky::Partly }, i as f32 * 7.0 % 60.0)).collect(),
        days: (0..7).map(|i| (day.add(i), 6.0 + i as f32, 15.0 + (i % 3) as f32 * 2.0, [Sky::Partly, Sky::Rain, Sky::Clear][i as usize % 3])).collect(),
    });
    let win = |label: &str, used, left, length| Window { label: label.into(), used, resets_at: utc + left, length };
    let plan = |id: &str, name: &str, maker: &str, windows, ago| Plan { id: id.into(), name: name.into(), maker: maker.into(), windows, seen: utc - ago, spare: 0 };
    st.accounts = vec![
        plan("claude", "Claude", "Claude", vec![win("", 58.0, 7200, 18000), win("", 34.0, 4 * 86400, 7 * 86400)], 0),
        plan("codex", "Codex", "Codex", vec![win("", 81.0, 9000, 18000), win("", 61.0, 2 * 86400, 7 * 86400)], 4000),
    ];
    st.found = crate::jobs::Found { t3: Some(2), claude: true, ..Default::default() };
    st.github = (0..200).map(|i| (day.add(i - 199), [0, 2, 1, 3, 4, 0, 1][(i * i) as usize % 7], (i * i) as u32 % 7 * 2)).map(|(d, l, n)| (d, l, if l == 0 { 0 } else { n.max(1) })).collect();
    for d in 0..7 {
        for (i, a) in ids.iter().enumerate().take(5) {
            st.screen.add(day.add(-d), a, 900 * (5 - i as i64) + d * 700);
        }
    }
    st.recent = vec![("gnome-text-editor".into(), "/usr/bin/gnome-text-editor".into()), ("os-release".into(), "/etc/os-release".into())];
    st.wallpapers = os::wallpaper::choices(12);
    st.towns = vec![];
    st
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Light under the pointer that all but touches what is beside it looks like a mistake.
    #[test]
    fn highlights_keep_apart() {
        let mut names: Vec<String> = "home home-exact month notes start search search:file code clips clips-pictures clips-search shot switcher windows media-preview quick tray-quick tray-pins wifi bluetooth mixer sound power weather menu menu-language menu-start menu-uninstall welcome0 welcome1 welcome2 pill-toast pill-agent pill-shot pill-code pill-timer pill-music update updating stuck about newer find find-results menu-files menu-tasks menu-bluetooth start-folders start-folder"
            .split(' ')
            .map(String::from)
            .collect();
        names.extend(Page::ALL.iter().map(|p| format!("settings-{p:?}").to_lowercase()));
        names.extend(Island::ALL.iter().map(|i| format!("widget-{i:?}").to_lowercase()));
        // The slow ones are neighbours, so they are dealt out.
        let parts = (0..4).map(|n| names.iter().skip(n).step_by(4));
        let bad: Vec<String> = std::thread::scope(|s| {
            let all: Vec<_> = parts.map(|names| s.spawn(move || too_close(names))).collect();
            all.into_iter().flat_map(|t| t.join().unwrap()).collect()
        });
        assert!(bad.is_empty(), "{}\n{}", bad.len(), bad.join("\n"));
    }
    fn too_close<'a>(names: impl Iterator<Item = &'a String>) -> Vec<String> {
        let gfx = Gfx::new().unwrap();
        let sh = &gfx.shared;
        let mut bad = vec![];
        for full in names {
            let mut st = demo(true, None, None);
            let name = full.split(':').next().unwrap();
            let Some(list) = pick(&mut st, name) else { panic!("{name}") };
            let Some(what) = list.first() else { continue };
            if full.ends_with(":file") {
                let f = os::files::Hit { name: "os-release".into(), path: "/etc/os-release".into(), folder: false };
                st.results = vec![crate::search::file_hit(&f)];
                st.selected = 0;
            }
            let ctx = Ctx { apps: 10, monitor: 1, w: 1920.0, h: 1080.0 };
            let (w, h) = views::size(&st, sh, ctx, what);
            let mut all = vec![];
            gfx.offscreen(w as u32, h as u32, 1.0, |p| {
                let mut ui = Ui::of(p, &st, ctx, what);
                views::draw(&mut ui, what);
                let out = ui.out;
                let body = out.body;
                all.push(out.spots);
                if let Some((a, h)) = body {
                    p.inner(rect(0.0, 0.0, a.w, h), |p| {
                        let mut ui = Ui::of(p, &st, ctx, what);
                        views::body(&mut ui, what);
                        all.push(ui.out.spots);
                    });
                }
            })
            .unwrap();
            for spots in all {
                let lit: Vec<&Spot> = spots.iter().filter(|s| s.glow.is_some()).collect();
                for (i, a) in lit.iter().enumerate() {
                    for b in &lit[i + 1..] {
                        let dx = (b.r.x - a.r.right()).max(a.r.x - b.r.right());
                        let dy = (b.r.y - a.r.bottom()).max(a.r.y - b.r.bottom());
                        let gap = dx.max(dy);
                        // The parts of a switch share one trough, and in a menu there is never more than one light.
                        let switch = dx > dy && matches!((&a.role, &b.role), (Role::Radio(_), Role::Radio(_)));
                        let menu = full.starts_with("menu");
                        if gap > -0.5 && gap < 3.9 && dx.min(dy) < -4.0 && !switch && !menu {
                            bad.push(format!("{full}: {gap:.1} {} {:?} | {:?}", if dy > dx { "v" } else { "h" }, a.label, b.label));
                        }
                    }
                }
            }
        }
        bad
    }
}
