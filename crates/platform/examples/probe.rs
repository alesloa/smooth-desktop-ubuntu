//! Prints what the platform layer sees: `cargo run -p smooth-platform --example probe -- <part>`.
use smooth_platform::{apps, bridge, files, image, theme, util, wallpaper, web};
use std::time::Instant;

fn main() {
    let part = std::env::args().nth(1).unwrap_or_default();
    // These two are about what a trial leaves alone.
    let trial = !matches!(part.as_str(), "keys" | "taskbar") && std::env::var_os("SMOOTH_FOR_REAL").is_none();
    if let Err(e) = bridge::connect(serde_json::json!({ "home": util::data_dir(), "trial": trial })) {
        eprintln!("{e}");
    }
    match part.as_str() {
        "" | "util" => {
            println!("{:#?}", util::monitors());
            println!("cursor {:?}, away {}, user {}", util::cursor(), util::idle_for(std::time::Duration::from_secs(45)), util::user_name());
            println!("{:?}, keyboards {:?}, comma {}", util::system_look(), util::typed_languages(), util::decimal_comma());
        }
        "stats" => stats(),
        "agents" => agents(),
        "keys" => keys(),
        "taskbar" => taskbar(),
        "layout" => layout(),
        // What to do comes after it: `tray wait:2 left list menu choose:Sound menu choose:Quit`. Without that it lists.
        "tray" => tray(std::env::args().skip(2).collect()),
        "wins" => windows(&std::env::args().skip(2).collect::<Vec<_>>()),
        "audio" => audio(),
        "media" => media(),
        "net" => net(),
        "power" => power(),
        "apps" => {
            for turn in ["cold", "warm"] {
                let t = Instant::now();
                let v = apps::installed();
                println!("{turn}: {} apps in {:?}", v.len(), t.elapsed());
            }
            for a in apps::installed() {
                println!("{} | {} | {}{} | {} words | {:?}", a.id, a.name, a.target, a.place, a.words.len(), a.remove);
            }
            println!("games: {:?}", apps::steam().iter().map(|a| &a.name).collect::<Vec<_>>());
            println!("pins: {:#?}", apps::taskbar_pins());
            println!("recent: {}", apps::recent(8).len());
        }
        // `apps-icons <folder> <id or path>…`: their icons as pictures.
        "apps-icons" => {
            let dir = std::path::PathBuf::from(std::env::args().nth(2).expect("a folder"));
            for (i, id) in std::env::args().skip(3).enumerate() {
                let t = Instant::now();
                let p = apps::icon(&id, 64);
                println!("{id}: {p:?} in {:?}, a program of an app: {}", t.elapsed(), apps::has_icon(&id));
                if let Some(p) = p {
                    image::save_png(&dir.join(format!("{i}.png")), &p).unwrap();
                }
            }
        }
        // `apps-menu <id>`: what its menu offers. `apps-launch <id> [admin | an action | a file]`.
        "apps-menu" => {
            let id = std::env::args().nth(2).expect("an id");
            println!("{:#?}\nas administrator: {:?}", apps::actions(&id), apps::as_admin(&id));
        }
        "apps-launch" => {
            let (id, how) = (std::env::args().nth(2).expect("an id"), std::env::args().nth(3).unwrap_or_default());
            if how.is_empty() {
                println!("{:?}", apps::launch(&id, false));
            } else {
                println!("{}", if how.starts_with('/') { apps::launch_with(&id, &[&how]) } else { apps::launch_action(&id, &how) });
            }
        }
        // `apps-pin <path>…`: what would be pinned for it, and the shortcut that could be dragged out again.
        "apps-pin" => {
            for path in std::env::args().skip(2) {
                let s = apps::to_pin(&path);
                println!("{path}: may start {}, {s:?}, {:?}", apps::may_start(&path), s.as_ref().and_then(|s| apps::write_shortcut(&s.id, "Smooth probe")));
            }
        }
        // `apps-preview <picture to write> <file>`, and `apps-open <file>`: what a double click on it does.
        "apps-preview" => {
            let (out, file) = (std::env::args().nth(2).expect("a picture"), std::env::args().nth(3).expect("a file"));
            let t = Instant::now();
            let p = apps::preview(&file, 256);
            println!("{p:?} in {:?}", t.elapsed());
            if let Some(p) = p {
                image::save_png(std::path::Path::new(&out), &p).unwrap();
            }
        }
        "apps-open" => println!("{}", util::open(&std::env::args().nth(2).expect("a file"))),
        // What would remove each app. Nothing is removed.
        "apps-remove" => {
            for a in apps::installed() {
                match &a.remove {
                    smooth_core::removal::Remove::Entry(e) => println!("{}: {:?}; along: {:?}; listed: {}", a.name, e.command().map(|c| c.join(" ")), apps::along(e), apps::listed(e)),
                    r => println!("{}: {r:?}", a.name),
                }
            }
            for name in ["nautilus", "gnome-shell", "libc6"] {
                let e = smooth_core::removal::Entry { key: name.into(), ..Default::default() };
                println!("{name}: {:?}", apps::along(&e));
            }
        }
        "apps-watch" => {
            let t = Instant::now();
            apps::watch(std::sync::Arc::new(move |()| println!("changed after {:?}", t.elapsed())));
            std::thread::sleep(std::time::Duration::from_secs(8));
        }
        "theme" => {
            for name in std::env::args().skip(2) {
                let t = Instant::now();
                println!("{name}: {:?} in {:?}", theme::find(&name, 48, None), t.elapsed());
            }
        }
        // `files <all|folders|files|ending> <words>…`: how many there are and how long it takes.
        "files" => {
            use smooth_core::search::Only;
            let only = match std::env::args().nth(2).as_deref() {
                None | Some("all") => Only::All,
                Some("folders") => Only::Folders,
                Some("files") => Only::Files,
                Some(e) => Only::Ending(e.into()),
            };
            files::warm();
            std::thread::sleep(std::time::Duration::from_secs(2));
            for q in std::env::args().skip(3) {
                let time = |what: &str, f: &dyn Fn() -> Vec<files::Hit>| {
                    let t = Instant::now();
                    let n = f();
                    println!("{q}: {what} {} in {:?}, endings {:?}", n.len(), t.elapsed(), n.iter().filter_map(|h| h.name.rsplit_once('.')).map(|n| n.1).collect::<Vec<_>>());
                };
                time("by name", &|| files::quick(&only, &q, 8));
                time("indexed", &|| files::search(&only, &q, 8).unwrap_or_default());
                time("elsewhere", &|| files::elsewhere(&only, &q, 8));
                if let Some(p) = files::typed_path(&q) {
                    time("at the path", &|| files::at(&p, 8));
                }
            }
        }
        // `wallpaper <file.png> [a picture to set]`; hears changes for a while.
        "wallpaper" => {
            let out = std::env::args().nth(2).expect("a file");
            let t = Instant::now();
            wallpaper::watch(std::sync::Arc::new(move |()| println!("changed after {:?}: {:?}", t.elapsed(), wallpaper::current(0, 0))));
            std::thread::sleep(std::time::Duration::from_millis(500));
            println!("{:?}", wallpaper::current(0, 0));
            if let Some(p) = std::env::args().nth(3) {
                println!("set: {}", wallpaper::set(&p));
            }
            let t = Instant::now();
            let p = wallpaper::pixels(&wallpaper::current(0, 0), 320, 180);
            println!("{p:?} in {:?}, {} choices", t.elapsed(), wallpaper::choices(60).len());
            image::save_png(std::path::Path::new(&out), &p).unwrap();
            std::thread::sleep(std::time::Duration::from_secs(5));
        }
        "web" => {
            let t = Instant::now();
            println!("{:?} in {:?}", web::get("https://api.open-meteo.com/v1/forecast?latitude=52&longitude=21&current=temperature_2m").map(|t| t.len()), t.elapsed());
            println!("missing: {}", web::get("https://api.github.com/repos/fursonek/no-such-repository").is_err_and(|e| web::missing(&e)));
            println!("no encryption: {:?}", web::get("http://example.com/"));
            let mut most = 0;
            println!("limit: {:?}, heard of {most}", web::fetch("https://www.rust-lang.org/", 1000, |n| most = most.max(n)).map(|b| b.len()));
        }
        "clipboard" => clipboard(&std::env::args().skip(2).collect::<Vec<_>>()),
        "notify" => notify(&std::env::args().skip(2).collect::<Vec<_>>()),
        "privacy" => {
            // Eight seconds of who uses the microphone and the camera.
            let start = std::time::Instant::now();
            smooth_platform::privacy::watch(std::sync::Arc::new(move |v| println!("{:.2} s: {v:?}", start.elapsed().as_secs_f32())));
            std::thread::sleep(std::time::Duration::from_secs(8));
        }
        other => eprintln!("no such part: {other}"),
    }
}

/// What the islands get, at the pace of an open one, and what looking costs.
fn stats() {
    let spent = || {
        let mut u: libc::rusage = unsafe { std::mem::zeroed() };
        unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut u) };
        [u.ru_utime, u.ru_stime].iter().map(|t| t.tv_sec as f64 * 1e3 + t.tv_usec as f64 / 1e3).sum::<f64>()
    };
    let turns = std::env::args().nth(2).and_then(|n| n.parse().ok()).unwrap_or(5);
    let mut s = smooth_platform::stats::Sampler::default();
    s.sample(true, true);
    s.top(6);
    for _ in 0..turns {
        std::thread::sleep(std::time::Duration::from_secs(1));
        let a = spent();
        let now = s.sample(true, true);
        let b = spent();
        let top = s.top(6);
        let c = spent();
        print!("cpu {:.1} %, memory {} of {}, down {:.0} B/s, up {:.0} B/s; ", now.cpu * 100.0, now.mem_used, now.mem_total, now.down, now.up);
        println!("cost {:.2} ms, with programs {:.2} ms more", b - a, c - b);
        for d in &now.disks {
            println!("  {} {:?}: {} free of {}, busy {:.1} %", d.path, d.label, d.free, d.total, d.busy * 100.0);
        }
        for p in top {
            println!("  {:5.2} % {:>12} {}", p.cpu * 100.0, p.memory, util::file_stem(&p.exe));
        }
    }
}

/// `keys [seconds] [top|bottom] [record]`: takes every key there is and the place of the bars, and says what was pressed;
/// with `record` the first ones are a new shortcut. Super+V pastes
/// what is on the clipboard once the keys are up. Try it in `dev/headless.sh` only.
fn keys() {
    use smooth_platform::{keys::*, taskbar, wins};
    use std::sync::{atomic::Ordering::Relaxed, Arc};
    use std::time::Duration;
    let seconds = std::env::args().nth(2).and_then(|n| n.parse().ok()).unwrap_or(60);
    let edge = if std::env::args().nth(3).is_some_and(|a| a == "top") { smooth_core::config::Edge::Top } else { smooth_core::config::Edge::Bottom };
    [&WIN, &ALT_TAB, &VOLUME, &CLIPS, &NOTES, &FILES, &TASKS, &FIND, &LAYOUT_SHOWN].iter().for_each(|k| k.store(true, Relaxed));
    SETTINGS_KEY.store(1, Relaxed);
    // Ctrl+Alt+K, for the search.
    CHORDS[0].store((CTRL | ALT | b'K' as u16) as u32, Relaxed);
    RECORD.store(std::env::args().nth(4).is_some(), Relaxed);
    let at = Instant::now();
    bridge::on("bar.bubble", move |_, _| {
        println!("{:6} ms the bubble of GNOME", at.elapsed().as_millis());
        wins::hide_bubble(0);
    });
    start(Arc::new(move |k| {
        println!("{:6} ms {k:?}, switching {}", at.elapsed().as_millis(), SWITCHING.load(Relaxed));
        if let Key::Chord(c) = k {
            println!("          that is {}", chord_name(c));
            RECORD.store(false, Relaxed);
        }
        // Escape closes the switcher of the shell.
        if k == Key::SwitchKey(0x1b) {
            SWITCHING.store(false, Relaxed);
        }
        if k == Key::Clips {
            util::thread("paste", move || {
                let was = busy();
                while busy() {
                    std::thread::sleep(Duration::from_millis(12));
                }
                paste();
                println!("{:6} ms pasted, busy before: {was}", at.elapsed().as_millis());
            });
        }
    }));
    taskbar::hide();
    let strips: Vec<_> = util::monitors().into_iter().map(|m| (taskbar::Strip::new(m.id), m)).collect();
    for (s, m) in &strips {
        let height = (60.0 * m.scale) as i32;
        s.set(m, edge, height, 0);
        println!("{} {}x{} at {} {}, {}: {:?}", m.name, m.w, m.h, m.x, m.y, m.scale, taskbar::strip_rect(m, edge, height));
    }
    println!("done {}, hidden {}", taskbar::finish(Duration::from_secs(1)), taskbar::hidden());
    std::thread::sleep(Duration::from_secs(seconds));
    stop();
    taskbar::give_back(Duration::from_secs(1));
    println!("hidden {}, a screenshot {:?} s ago", taskbar::hidden(), since_snip());
}

/// The layout that is on, and what each step of the shortcut makes of it.
fn layout() {
    use smooth_platform::{keys, layout};
    keys::LAYOUT_SHOWN.store(true, std::sync::atomic::Ordering::Relaxed);
    keys::start(std::sync::Arc::new(|k| println!("    {k:?}")));
    println!("{:?}", layout::of(0));
    for back in [false, false, false, true] {
        println!("back {back}: {:?}", layout::next(0, back));
        std::thread::sleep(std::time::Duration::from_millis(300));
    }
    keys::stop();
}

/// Shows the desktop and brings the windows back, then opens the window that runs a command.
fn taskbar() {
    use smooth_platform::taskbar::*;
    for _ in 0..2 {
        println!("desktop {}", toggle_desktop());
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
    println!("run {}", run_dialog());
    std::thread::sleep(std::time::Duration::from_secs(1));
}

/// Only how many there are: titles and names are nobody else's business.
fn agents() {
    use smooth_platform::agents::*;
    let Some(root) = root() else { return println!("no home folder") };
    let at = std::time::Instant::now();
    let stamp = stamp(&root);
    println!("written to: {}, asked in {:?}", stamp.is_some(), at.elapsed());
    let at = std::time::Instant::now();
    let Some(rows) = read(&root) else { return println!("no database, or none this understands") };
    println!("{} threads in {:?}", rows.len(), at.elapsed());
    let mut phases = std::collections::BTreeMap::new();
    for a in smooth_core::agents::agents(&rows) {
        *phases.entry(format!("{:?}", a.phase)).or_insert(0) += 1;
    }
    println!("{phases:?}, a link can be made: {}", link(&root, "x").is_some());
}

/// Tray icons: `wait:<seconds>`, `icon:<part of the key>` for the one meant from there on, `left`, `right`, `middle`,
/// `double`, `up`, `list`, `menu`, `choose:<label>`.
fn tray(what: Vec<String>) {
    use smooth_platform::tray::{self, Click, Event, Icon, MenuItem};
    use std::time::{Duration, Instant};
    let (tx, rx) = std::sync::mpsc::channel();
    let tx = std::sync::Mutex::new(tx);
    tray::start(std::sync::Arc::new(move |e| drop(tx.lock().unwrap().send(e))));
    let began = Instant::now();
    let mut icons: Vec<Icon> = vec![];
    let list = |v: &[Icon]| {
        for i in v {
            let p = i.image.as_ref().map(|p| (p.w, p.h, p.shrink(1, 1).bgra));
            println!(
                "  {} {:?} tip {:?} pid {} hidden {} available {} picture {:?} left opens the menu {}",
                i.hwnd,
                i.pin_key,
                i.tip,
                tray::owner_pid(i),
                i.hidden,
                i.available(),
                p,
                tray::shows_menu(i, Click::Left)
            );
        }
    };
    fn lines(v: &[MenuItem], deep: usize) {
        for m in v {
            println!("  {:deep$}{}", "", if m.separator { "----".into() } else { format!("{} {:?} enabled {} {:?} picture {:?}", m.id, m.label, m.enabled, m.mark, m.image) });
            lines(m.submenu.as_deref().unwrap_or_default(), deep + 4);
        }
    }
    fn find(v: &[MenuItem], label: &str) -> Option<i32> {
        v.iter().find_map(|m| if m.label == label { Some(m.id) } else { find(m.submenu.as_deref()?, label) })
    }
    let wait = |icons: &mut Vec<Icon>, t: Duration| {
        let end = Instant::now() + t;
        while let Ok(e) = rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
            println!("{:.2} s", began.elapsed().as_secs_f32());
            match e {
                Event::Icons(v) => {
                    list(&v);
                    *icons = v;
                }
                e => println!("  {e:?}"),
            }
        }
    };
    let what = if what.is_empty() { vec!["wait:2".to_string()] } else { what };
    let mut key = String::new();
    for w in what {
        println!("> {w}");
        let (verb, arg) = w.split_once(':').unwrap_or((&w, ""));
        let icon = icons.iter().find(|i| i.pin_key.contains(&key)).cloned();
        match (verb, icon) {
            ("wait", _) => wait(&mut icons, Duration::from_secs_f32(arg.parse().unwrap_or(1.0))),
            ("icon", _) => key = arg.into(),
            ("list", _) => list(&icons),
            (_, None) => println!("  no such icon"),
            ("menu", Some(i)) => {
                let t = Instant::now();
                let m = tray::menu(&i);
                println!("  after {:.1} ms{}", t.elapsed().as_secs_f32() * 1000.0, if m.is_none() { ": none" } else { "" });
                lines(&m.unwrap_or_default(), 0);
            }
            ("choose", Some(i)) => match tray::menu(&i).and_then(|m| find(&m, arg)) {
                Some(id) => tray::choose(&i, id),
                None => println!("  not in the menu"),
            },
            ("up", Some(i)) => tray::scroll(&i, 1, false),
            (verb, Some(i)) => {
                let c = match verb {
                    "left" => Click::Left,
                    "right" => Click::Right,
                    "middle" => Click::Middle,
                    "double" => Click::Double,
                    _ => return eprintln!("no such thing: {verb}"),
                };
                tray::click(&i, c, 100, 10, util::RECT { left: 90, top: 0, right: 122, bottom: 32 });
            }
        }
        // What was set off is on its way.
        std::thread::sleep(Duration::from_millis(150));
    }
    tray::stop();
}

/// Prints what a module reports, and when.
fn show<T: std::fmt::Debug>(what: &'static str) -> smooth_platform::Post<T> {
    let start = std::time::Instant::now();
    std::sync::Arc::new(move |v| println!("{:7.3} {what}: {v:?}", start.elapsed().as_secs_f64()))
}
/// What is asked for on the command line, one after the other, with time to see what comes of it. `wait=3` waits.
fn orders(mut order: impl FnMut(&str, &str)) {
    let wait = |s: f32| std::thread::sleep(std::time::Duration::from_secs_f32(s));
    wait(0.5);
    for a in std::env::args().skip(2) {
        println!("> {a}");
        let (what, value) = a.split_once('=').unwrap_or((&a, ""));
        if what == "wait" {
            wait(value.parse().unwrap_or(1.0));
        } else {
            order(what, value);
            wait(0.4);
        }
    }
}

/// `volume=0.5 step=-3 mute device=<id> app=<id>:0.4 appmute=<id>:true appstep=<id>:-5 appflip=<id> appdevice=<id>:<device> look=true listen=<app> deaf ears`: this changes what
/// you hear, except for the last four.
fn audio() {
    use smooth_platform::audio::*;
    let tx = start(show("sound"));
    let mut ears = None;
    orders(|what, value| {
        let (app, x) = value.rsplit_once(':').unwrap_or((value, ""));
        let cmd = match what {
            "volume" => Cmd::Volume(value.parse().unwrap()),
            "step" => Cmd::Step(value.parse().unwrap()),
            "mute" => Cmd::ToggleMute,
            "device" => Cmd::Device(value.into()),
            "app" => Cmd::Session(app.into(), x.parse().unwrap()),
            "appmute" => Cmd::SessionMute(app.into(), x.parse().unwrap()),
            "appstep" => Cmd::SessionStep(app.into(), x.parse().unwrap()),
            "appflip" => Cmd::SessionToggleMute(value.into()),
            "appdevice" => Cmd::SessionDevice(app.into(), x.into()),
            "look" => Cmd::Watch(value.parse().unwrap()),
            "listen" => return listen(value.into(), show("levels")),
            "deaf" => return stop_listening(),
            "ears" => {
                let e: &mut Ears = ears.get_or_insert_with(|| Ears::new(|| println!("somebody else uses a microphone")).unwrap());
                return println!("use a microphone: {:?}", e.recording());
            }
            other => return eprintln!("no such order: {other}"),
        };
        let _ = tx.send(cmd);
    });
}

/// `toggle next prev seek=<seconds> other step=<n> first=<app> press=<key>:<Play|Pause|Next|Previous>`
fn media() {
    use smooth_platform::media::*;
    let tx = start(show("track"), show("players"));
    orders(|what, value| {
        let cmd = match what {
            "toggle" => Cmd::Toggle,
            "next" => Cmd::Next,
            "prev" => Cmd::Prev,
            "seek" => Cmd::Seek(value.parse().unwrap()),
            "other" => Cmd::Other,
            "step" => Cmd::Step(value.parse().unwrap()),
            "first" => {
                *FIRST.lock().unwrap() = value.into();
                Cmd::First
            }
            "press" => {
                let (key, button) = value.split_once(':').unwrap();
                let button = match button {
                    "Play" => Button::Play,
                    "Pause" => Button::Pause,
                    "Next" => Button::Next,
                    _ => Button::Previous,
                };
                Cmd::Preview(key.parse().unwrap(), button)
            }
            other => return eprintln!("no such order: {other}"),
        };
        let _ = tx.send(cmd);
    });
}

/// Counts and strengths only: the names of networks and devices are nobody's business in a log.
fn net() {
    use smooth_platform::net::{self, Cmd};
    let (tx, rx) = std::sync::mpsc::channel();
    let at = Instant::now();
    let to = net::start(std::sync::Arc::new(move |n| drop(tx.send(n))));
    let _ = to.send(Cmd::Scan);
    while let Ok(n) = rx.recv_timeout(std::time::Duration::from_secs(6)) {
        println!(
            "after {:?}: online {}, named {}, wireless {}, {} bars, Wi-Fi {:?}, Bluetooth {:?}, scanning {}",
            at.elapsed(),
            n.online,
            !n.name.is_empty(),
            n.wireless,
            n.bars,
            n.wifi,
            n.bluetooth,
            n.scanning
        );
        let count = |f: fn(&net::Wifi) -> bool| n.networks.iter().filter(|w| f(w)).count();
        println!(
            "  {} networks, {} known, {} with a password, {} connected, strengths {:?}",
            n.networks.len(),
            count(|w| w.known),
            count(|w| w.secure),
            count(|w| w.connected),
            n.networks.iter().map(|w| w.signal).collect::<Vec<_>>()
        );
        println!("  {} paired devices, batteries {:?}", n.devices.len(), n.devices.iter().map(|d| (d.connected, d.battery)).collect::<Vec<_>>());
    }
}

fn power() {
    use smooth_platform::power::{self, Cmd};
    let at = Instant::now();
    println!("{:?}, {:?}, in {:?}", power::battery(), power::mode(), at.elapsed());
    let (tx, rx) = std::sync::mpsc::channel();
    let _ = power::brightness(std::sync::Arc::new(move |s| drop(tx.send(s)))).send(Cmd::Refresh);
    println!("screens {:?}", rx.recv_timeout(std::time::Duration::from_secs(5)));
}

/// `wins`: the list. `wins <step>…` does one thing after the other and prints what is reported in between. A step is
/// `<what> [<part of a title>] [x y]`, such as `"drop Calculator 400 300"`; `wait` waits a second, `follow` follows.
fn windows(steps: &[String]) {
    use smooth_platform::wins;
    use std::time::Duration;
    let show = || {
        let all = wins::Lister.list();
        for w in &all {
            println!("  {} {:?} {} on {}{}, full screen {:?}", w.hwnd, w.title, w.aumid, w.monitor, if w.minimized { ", minimized" } else { "" }, wins::fullscreen(w.hwnd));
        }
        let front = wins::foreground();
        let menu = wins::menu_of(wins::pid(front), |h| all.iter().any(|w| w.hwnd == h));
        println!(
            "  in front {front} {:?}, belongs to {}, a menu {menu}, a game runs {}, GNOME itself {}",
            wins::title(front),
            wins::root_owner(front),
            wins::game_running(),
            wins::shell_overlay(front)
        );
    };
    show();
    if steps.is_empty() {
        for w in wins::Lister.list() {
            println!("{w:?}, hangs {}, administrator {}, a game {}, {}", wins::hung(w.hwnd), wins::elevated(w.pid), wins::listed_game(&w.exe.to_lowercase()), wins::describe(&w.exe));
        }
        return;
    }
    wins::watch(std::sync::Arc::new(|c| println!("    {c:?}")));
    wins::hook(std::sync::Arc::new(|h| println!("    {h:?}")));
    let mut strips = vec![];
    for step in steps {
        println!("{step}");
        let mut words: Vec<&str> = step.split(' ').collect();
        let what = words.remove(0);
        let at: Vec<i32> = words.iter().filter_map(|w| w.parse().ok()).collect();
        let name = words.iter().filter(|w| w.parse::<i32>().is_err()).copied().collect::<Vec<_>>().join(" ");
        let win = wins::Lister.list().into_iter().find(|w| !name.is_empty() && w.title.contains(&name));
        let h = win.as_ref().map_or(0, |w| w.hwnd);
        match (what, &at[..]) {
            ("wait", _) => std::thread::sleep(Duration::from_secs(1)),
            ("drags", _) => wins::DRAGS.store(true, std::sync::atomic::Ordering::Relaxed),
            ("follow", _) => wins::FOLLOW.store(true, std::sync::atomic::Ordering::Relaxed),
            ("forward", _) => wins::let_forward(),
            ("activate", _) => wins::activate(h),
            ("minimize", _) => wins::minimize(h),
            ("up" | "down", _) => wins::resize(h, what == "up"),
            ("left" | "right", _) => wins::snap(h, if what == "left" { -1 } else { 1 }, false),
            ("north" | "south", _) => wins::snap(h, 0, what == "north"),
            ("strip", &[deep, gap]) => {
                let m = &util::monitors()[0];
                let s = smooth_platform::taskbar::Strip::new(7);
                s.set(m, smooth_core::config::Edge::Bottom, deep, gap);
                strips.push(s);
            }
            ("genie", _) => wins::genie(name == "on"),
            ("homes", &[x, y, w, hh]) => wins::homes(&[smooth_core::tasks::Home { window: h, screen: win.as_ref().map_or(0, |w| w.monitor), at: [x, y, w, hh].map(|n| n as _) }]),
            ("comes", &[x, y, w, hh]) => wins::comes_from(Some([x, y, w, hh])),
            ("peek", _) => wins::peek(win.as_ref().map(|w| w.hwnd), Duration::from_millis(150)),
            ("shape", _) => println!("  {:?} {:?}", win.as_ref().and_then(|w| w.aspect()), wins::size(h)),
            ("close", _) => wins::close(h),
            ("end", _) => println!("  {}", win.is_some_and(|w| wins::end_task(w.pid))),
            ("drop", &[x, y]) => match wins::landing(h, x, y) {
                Some(l) => println!("  {l:?} {}", wins::move_to(h, &l)),
                None => println!("  it stays where it is"),
            },
            ("reaches", _) => println!("  {:?}", util::monitors().iter().map(|m| (m.id, wins::reaches(h, m.id, (m.x, m.y, m.x + m.w, m.y + 60)))).collect::<Vec<_>>()),
            ("icon", _) => println!("  {:?}", wins::icon(h)),
            _ => eprintln!("no such thing"),
        }
        std::thread::sleep(Duration::from_millis(500));
        show();
    }
}

/// `clipboard` prints what is copied for ten seconds; `text <words>`, `png <file>` and `files <paths>` copy something.
fn clipboard(args: &[String]) {
    use smooth_platform::clipboard::{self, Clip};
    const US: isize = 7;
    let (tx, rx) = std::sync::mpsc::channel();
    clipboard::watch(std::sync::Arc::new(move |()| {
        let _ = tx.send(());
    }));
    let done = match args {
        [how, text] if how == "text" => Some(clipboard::write(US, &Clip::Text(text.clone()))),
        [how, file] if how == "png" => Some(clipboard::write(US, &Clip::Png(std::fs::read(file).unwrap_or_default()))),
        [how, files @ ..] if how == "files" => Some(clipboard::write(US, &Clip::Files(files.to_vec()))),
        _ => None,
    };
    if let Some(done) = done {
        println!("written: {done}");
    }
    let (start, mut last) = (std::time::Instant::now(), 0);
    while let Some(left) = std::time::Duration::from_secs(if done.is_some() { 1 } else { 10 }).checked_sub(start.elapsed()) {
        if rx.recv_timeout(left).is_ok() {
            let (owner, from, asked) = (clipboard::owner(), clipboard::owner_program(), std::time::Instant::now());
            let what = match clipboard::read_changed(0, &mut last) {
                Some(Clip::Png(b)) => format!("Png, {} bytes, {}", b.len(), util::sha256(&b)),
                other => format!("{other:?}"),
            };
            println!("owner {owner}, {from:?}, {} ms: {what}", asked.elapsed().as_millis());
        }
    }
}

/// `notify` prints for eight seconds what GNOME has to say; `open`, `remove` or `clear` does that with the newest,
/// and with `banners` GNOME shows its own as well.
fn notify(args: &[String]) {
    use smooth_platform::notify::{self, Cmd, Event};
    let (tx, rx) = std::sync::mpsc::channel();
    let to = notify::start(std::sync::Arc::new(move |e| {
        let _ = tx.send(e);
    }));
    notify::banners(args.first().is_some_and(|a| a == "banners"));
    let start = std::time::Instant::now();
    while let Some(left) = std::time::Duration::from_secs(8).checked_sub(start.elapsed()) {
        let Ok(e) = rx.recv_timeout(left) else { break };
        println!("{:.2} s: {e:#?}", start.elapsed().as_secs_f32());
        let (Event::All(v, new), Some(what)) = (e, args.first().filter(|a| *a != "banners")) else { continue };
        for id in v.iter().map(|n| n.id).filter(|i| new.contains(i)) {
            let _ = to.send(match what.as_str() {
                "open" => Cmd::Open(id),
                "remove" => Cmd::Remove(id),
                _ => Cmd::Clear,
            });
        }
    }
}
