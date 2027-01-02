//! The program: one thread that waits, hears what happened, changes the state and repaints
//! what the change touched. Between events it sleeps.
use crate::icons::FACE;
use crate::jobs::{self, Link, Loader, Msg, StatsAsk};
use crate::overlay::{in_the_middle, Overlay, Panel, Scene, Shown, Side, Slot};
use crate::state::*;
use crate::surface::{Place, Poke, LEAP};
use crate::update::Answer;
use crate::views::topic;
use crate::win::{self, Call, Ev};
use smooth_compose::{Bitmap, Gfx};
use smooth_core::agents::{Agent, Phase};
use smooth_core::color::{Color, Palette};
use smooth_core::config::{Agents, Config, DiskShows, Glass, Hide, Island, MotionSpeed, MotionStyle, Seat, Theme};
use smooth_core::edit::TextBox;
use smooth_core::i18n::tr;
use smooth_core::release::{Memory, News, Version};
use smooth_core::stash::StashKind;
use smooth_core::store::{self, KeptTimer};
use smooth_core::tray_menu::{self, Foreground, MenuFocus};
use smooth_core::usage::{self, Turn};
use smooth_core::{rect, Rect};
use smooth_motion::{Motion, Speed, Style};
use smooth_platform as os;
use smooth_platform::{audio, bridge, keys, media, net, notify, power, taskbar, tray, util, wins, Error, Result};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DragTarget {
    Window(isize),
    Desktop(isize),
    /// Start opens on that screen, for what is dragged to be dropped in it.
    Start(isize),
}

/// How long a panel takes to open: as long as its spring moves it by more than a pixel or so.
const OPENS: Duration = Duration::from_millis(450);
/// How long a window has to be in front before the bar says so.
const SETTLES: Duration = Duration::from_millis(130);

/// Things that happen at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tick {
    /// The window in front has been there for a moment.
    Front,
    /// A screenshot is being taken while something is open.
    Snipped,
    /// A pin of Start rests on another one.
    StartGroup,
    Minute,
    BarClock,
    /// The brightness in the pill is on its way.
    Glide,
    Second,
    Stats,
    /// Something the pill shows has run out.
    Pill,
    Windows,
    /// Is anything covering a screen?
    Look,
    /// Another keyboard layout, or another window that has one of its own.
    Layout,
    Tip,
    /// The pointer left a preview.
    Unhover,
    /// Something is being dragged, and rests on an app, on Start or on the button of the desktop.
    DragActivate,
    /// Nothing has come of what was started.
    Passing,
    /// Put what was chosen where the user was writing.
    Paste,
    /// The picture of a screenshot reaches the pill.
    Land,
    /// What is being dragged hangs straight again.
    Level,
    Reveal,
    /// Is the window on the pointer still wanted there?
    Haul,
    /// The pointer has rested on the preview of a window.
    Peek,
    /// Nobody was sure about the default settings.
    Restoring,
    /// Nobody pressed the new keys of a shortcut.
    Record,
    /// Icons of what is being started hop again.
    Hop,
    Switcher,
    /// A plus or a minus is being held down.
    Repeat,
    Apps,
    Files,
    Towns,
    Rescan,
    Weather,
    Calendars,
    Github,
    Limits,
    Agents,
    /// Is there a new version?
    Update,
    /// What an update has left behind can go.
    Clean,
    Save,
    Restyle,
    Display,
    Trim,
    /// The second click of a double click on a tray icon did not come.
    TrayClick,
    /// Give a tray app time to take focus or finish exiting.
    TrayMenu,
}

struct TrayMenu {
    window: isize,
    pid: u32,
    input: isize,
    focus: MenuFocus,
}

/// After this many failures GNOME's bars come back while we keep trying.
const GIVE_BACK: u32 = 3;
/// How long a login code is offered.
const CODE: Duration = Duration::from_secs(45);
/// How often to look for a new version, in milliseconds.
const LOOK: u64 = 6 * 60 * 60_000;

/// What must be written to disk.
#[derive(Default)]
pub struct Unsaved {
    pub config: bool,
    pub todos: bool,
    pub own: bool,
    pub stash: bool,
    pub screen: bool,
}

/// Something is being started. Until its window comes, the keyboard stays where it was, and that may be
/// with us. GNOME lets the new window have it only sometimes: not after the next key, and that is
/// already the release of Enter; and not if a program hands the work to a copy that is running, as browsers do.
struct Passing {
    /// Who had the keyboard at the start, and who gets it back if nothing comes.
    holder: isize,
    before: isize,
    /// The windows that were open then.
    known: Vec<isize>,
}

pub struct Services {
    pub audio: Sender<audio::Cmd>,
    pub media: Sender<media::Cmd>,
    pub net: Sender<net::Cmd>,
    /// While something needs them.
    pub notes: Option<Sender<notify::Cmd>>,
    pub light: Sender<power::Cmd>,
    pub power: Sender<power::Pick>,
    pub stats: Sender<StatsAsk>,
    pub clips: Sender<()>,
    pub loader: Loader,
}
impl Services {
    pub fn notes(&self, c: notify::Cmd) {
        if let Some(to) = &self.notes {
            let _ = to.send(c);
        }
    }
}

/// How it was started.
#[derive(Clone, Copy, Default)]
pub struct Run {
    /// Beside Ubuntu's own bar and dock: no keys taken, nothing hidden.
    pub trial: bool,
    /// Never take the keyboard; for automatic checks.
    pub hands_off: bool,
    /// Only on these screens: the first is bit 0. None of them means whatever the settings say.
    pub screens: u32,
    /// So many copies before this one have lost GNOME right away.
    pub short: u32,
}

pub struct App {
    pub gfx: Rc<Gfx>,
    pub st: State,
    pub motion: Motion,
    pub run: Run,
    pub link: Link,
    rx: Receiver<Msg>,
    /// When the hungriest programs were last asked for.
    top_at: Option<Instant>,
    host: isize,
    pub to: Services,
    pub screens: Vec<Overlay>,
    /// The computer has slept since the screens were set up.
    woke: bool,
    /// The window that has just come to the front, and when.
    fronting: Option<(isize, Instant)>,
    pub shown: Shown,
    pub dirty: u32,
    /// The panel that was painted last, and until when it is still opening.
    seen: Option<std::mem::Discriminant<What>>,
    opening: Option<Instant>,
    /// When Win+E was answered, and when Win alone has opened Start.
    pub filed: Option<Instant>,
    pub tapped: Option<Instant>,
    /// The last click into a text field: where, when, and which of a row it was.
    pub text_click: Option<(Field, Instant, f32, u8)>,
    timers: Vec<(Tick, Instant)>,
    pub unsaved: Unsaved,
    lister: wins::Lister,
    /// Where GNOME was last told that windows go when they are put away.
    homes: Vec<smooth_core::tasks::Home>,
    /// GNOME was told to let windows run into their icons.
    genie: bool,
    walls: HashMap<isize, Rc<Bitmap>>,
    /// How full each limit was at the last look: account, limit, length.
    used_up: HashMap<(String, String, i64), f32>,
    /// When T3 Code last wrote something.
    agents_at: Option<(u64, std::time::SystemTime)>,
    // The pointer and the keyboard.
    pub hover: Option<(isize, Slot, Option<Place>)>,
    /// Where it is, on which input window.
    pub pointer: Option<(isize, f32, f32)>,
    /// Where the last event had it, on the desktop.
    pub last: (i32, i32),
    pub(crate) drag_target: Option<DragTarget>,
    /// Cursor position when the switcher opened; hover selection waits until it moves.
    pub switch_cursor: Option<(i32, i32)>,
    /// Parts of a wheel step not used yet.
    pub turned: i32,
    /// The app whose volume the wheel changes, the window and the place the pointer was in, and when. The pill that shows it
    /// moves the others along, and the next step is not meant for whichever is there now.
    pub(crate) wheeled: Option<(String, isize, (i32, i32), Instant)>,
    pub repeat: Option<(i64, u32)>,
    pub grab: crate::input::Grab,
    pub focus_tray: bool,
    pub focus: Option<(isize, Slot, Place)>,
    /// What the place with the focus is called.
    pub focus_name: String,
    /// The last key pressed what has the focus, so the letter it makes is not for the field.
    pub key_used: bool,
    /// The panel was opened by pointing, so it leaves with the pointer and never takes the keyboard.
    pub soft: bool,
    /// Whose keyboard it was before a panel took it.
    pub before: isize,
    active: bool,
    tray_menu: Option<TrayMenu>,
    passing: Option<Passing>,
    // The world outside.
    /// Screens covered by something that is full screen, and those where a window reaches the bar.
    pub covered: Vec<isize>,
    reached: Vec<isize>,
    /// The screen where the pointer called the bar back.
    pub revealed: Option<isize>,
    pub game: bool,
    visible: bool,
    /// The player whose sound moves the bars.
    listening: Option<String>,
    heard: Heard,
    used: (String, i64),
    /// The last notification shown, and when.
    said: (String, Instant),
    /// How many times in a row the screens could not be set up.
    failed: u32,
    pub tray_click: Option<(usize, Instant)>,
    /// Apps being started, how many windows each had before, and how many hops are left.
    starting: Vec<(String, usize, u32)>,
    /// The window that is shown above all others while its preview is pointed at.
    pub peeking: Option<isize>,
    pub switch_all: Vec<isize>,
    // What was copied; see `clips`.
    pub pasting: Option<crate::clips::Pasting>,
    pub flight: Option<crate::clips::Flight>,
    pub shots: smooth_core::stash::ShotOffers,
    /// What GNOME shows the volume in, and whether the pill does it instead.
    bubble: (isize, smooth_core::bubble::Bubble),
    /// The last version of a screenshot that is being drawn on.
    pub sketch: Option<u64>,
    /// What is being dragged into another program.
    pub taking: Option<crate::clips::Taking>,
    /// Bring what is selected into view after the next painting.
    pub reveal: bool,
    /// It is the first of another list: no gliding there.
    pub from_top: bool,
    apps_at: Option<Instant>,
    /// How long to wait before each further look at them, the next one last.
    apps_again: Vec<u64>,
    /// The pins the order of the apps was made for.
    pins_were: Vec<String>,
    /// About updates, from one run to the next.
    memory: Memory,
    quit: bool,
    /// Start anew after the end.
    again: bool,
}

pub fn file(name: &str) -> PathBuf {
    util::data_dir().join(name)
}

fn power_source_changed(before: Option<power::Battery>, after: Option<power::Battery>) -> bool {
    before.map(|b| (b.plugged, b.saver)) != after.map(|b| (b.plugged, b.saver))
}

impl App {
    fn new(run: Run, host: isize) -> Result<App> {
        let _ = std::fs::create_dir_all(util::data_dir());
        let cfg = Config::load(&file("config.toml"));
        let look = util::system_look();
        os::clipboard::watch(Arc::new(|()| win::push(Ev::Clipboard)));
        let (link, rx) = Link::new(host);
        let gfx = Gfx::new()?;
        gfx.shared.set_family(&cfg.look.font);
        let mut st = State::new(cfg, look);
        st.user = util::user_name();
        st.todos = store::load(&file("todos.json"));
        st.own = store::load(&file("events.json"));
        st.stash = store::load(&file("stash.json"));
        st.screen = store::load(&file("screen.json"));
        st.battery = power::battery();
        st.claude_ready = crate::install::claude_ready();
        st.autostart = crate::install::autostart();
        *media::FIRST.lock().unwrap() = if st.cfg.home.players { st.cfg.home.player.clone() } else { Default::default() };
        let to = Services {
            audio: audio::start(link.post(Msg::Sound)),
            media: media::start(link.post(Msg::Track), link.post(Msg::Players)),
            net: net::start(link.post(Msg::Net)),
            notes: st.cfg.reads_notifications().then(|| notify::start(link.post(Msg::Notes))),
            light: power::brightness(link.post(Msg::Screens)),
            power: power::schemes(link.post(Msg::Schemes)),
            stats: jobs::stats(&link),
            clips: jobs::clips(&link),
            loader: Loader::new(&link),
        };
        let mut a = App {
            gfx,
            st,
            motion: Motion::default(),
            run,
            link,
            rx,
            host,
            to,
            screens: vec![],
            woke: false,
            fronting: None,
            shown: Shown::default(),
            dirty: topic::ALL,
            seen: None,
            opening: None,
            filed: None,
            tapped: None,
            text_click: None,
            timers: vec![],
            unsaved: Unsaved::default(),
            lister: wins::Lister,
            homes: vec![],
            genie: false,
            walls: HashMap::new(),
            used_up: HashMap::new(),
            agents_at: None,
            hover: None,
            top_at: None,
            pointer: None,
            last: (0, 0),
            drag_target: None,
            switch_cursor: None,
            key_used: false,
            turned: 0,
            wheeled: None,
            repeat: None,
            grab: crate::input::Grab::None,
            focus_tray: false,
            focus: None,
            focus_name: String::new(),
            soft: false,
            before: 0,
            passing: None,
            active: false,
            tray_menu: None,
            covered: vec![],
            reached: vec![],
            revealed: None,
            game: false,
            visible: true,
            listening: None,
            heard: Heard::default(),
            used: (String::new(), util::now()),
            said: (String::new(), Instant::now()),
            failed: 0,
            tray_click: None,
            starting: vec![],
            peeking: None,
            switch_all: vec![],
            pasting: None,
            flight: None,
            shots: Default::default(),
            bubble: Default::default(),
            sketch: None,
            taking: None,
            reveal: false,
            from_top: false,
            apps_at: None,
            apps_again: vec![],
            pins_were: vec![],
            memory: store::load(&crate::update::memory_file()),
            quit: false,
            again: false,
        };
        a.tidy();
        if a.st.stash.forget_codes() {
            a.unsaved.stash = true;
            a.after(Tick::Save, 1000);
        }
        a.look();
        a.layout();
        a.windows();
        a.build()?;
        a.take_over();
        // Everything else arrives while the bar is already there.
        wins::watch(a.link.post(Msg::Windows));
        wins::hook(a.link.post(Msg::Shell));
        os::privacy::watch(a.link.post(Msg::InUse));
        os::apps::watch(a.link.post(|()| Msg::AppsChanged));
        os::wallpaper::watch(a.link.post(|()| Msg::OtherWallpaper));
        a.refresh_apps();
        a.wallpaper();
        a.power();
        let now = Instant::now();
        // Starting takes more memory than running.
        a.after(Tick::Trim, 30_000);
        for t in [Tick::Minute, Tick::Weather, Tick::Calendars, Tick::Github, Tick::Limits, Tick::Agents, Tick::Look] {
            a.at(t, now);
        }
        // Whoever does not want new notifications in the pill gets them from GNOME.
        notify::banners(!a.st.cfg.alerts.in_pill);
        a.arrived();
        if !a.st.cfg.general.welcomed && !run.hands_off {
            a.open(What::Welcome(0), None, None);
        }
        Ok(a)
    }

    // Time.

    /// Do this at `when`; an earlier appointment is kept.
    pub fn at(&mut self, t: Tick, when: Instant) {
        match self.timers.iter_mut().find(|x| x.0 == t) {
            Some(x) => x.1 = x.1.min(when),
            None => self.timers.push((t, when)),
        }
    }
    pub fn after(&mut self, t: Tick, ms: u64) {
        self.at(t, Instant::now() + Duration::from_millis(ms));
    }
    /// Do this `ms` from now, however often it was asked for before.
    pub fn later(&mut self, t: Tick, ms: u64) {
        self.cancel(t);
        self.after(t, ms);
    }
    pub fn cancel(&mut self, t: Tick) {
        self.timers.retain(|x| x.0 != t);
    }
    pub fn waiting(&self, t: Tick) -> bool {
        self.timers.iter().any(|x| x.0 == t)
    }

    pub fn main_loop(&mut self) {
        while !self.quit {
            let next = self.settle();
            // What was changed gathers until now, so that what belongs together appears together.
            smooth_compose::comp::flush();
            let latest = Instant::now() + Duration::from_secs(60);
            win::wait(next.map_or(latest, |t| t.min(latest)));
            while let Some(e) = win::next() {
                self.event(e);
            }
            self.link.awake();
            while let Ok(m) = self.rx.try_recv() {
                self.message(m);
            }
            let now = Instant::now();
            let due: Vec<Tick> = self.timers.iter().filter(|t| t.1 <= now).map(|t| t.0).collect();
            for t in due {
                self.cancel(t);
                self.tick(t);
            }
        }
        self.leave();
    }

    /// Repaint what changed and find out when something happens next.
    fn settle(&mut self) -> Option<Instant> {
        // News waits until a panel is open. In the middle of that the panel would be painted anew, and with another height
        // everything in it would jump.
        self.opening = self.opening.filter(|t| Instant::now() < *t);
        let waits = self.opening.filter(|_| self.dirty != 0 && self.dirty & !topic::NEWS == 0);
        if self.dirty != 0 && waits.is_none() {
            self.aside();
            self.sync_bar_clock();
            let dirty = std::mem::take(&mut self.dirty);
            self.refresh(dirty);
            self.rehover();
            let seen = self.panel().map(std::mem::discriminant);
            if self.seen != seen {
                self.seen = seen;
                self.opening = seen.filter(|_| !self.motion.reduced).map(|_| Instant::now() + OPENS);
            }
        }
        let now = Instant::now();
        let mut next = None::<Instant>;
        for s in &mut self.screens {
            if let Some(t) = s.tick(now) {
                next = Some(next.map_or(t, |n| n.min(t)));
            }
        }
        self.timers.iter().map(|t| t.1).chain(next).chain(waits).min()
    }

    /// Sync before painting a newly revealed bar. The countdown has its own, unrelated phase.
    fn sync_bar_clock(&mut self) {
        use smooth_core::bar_clock::{pattern, shows_seconds};
        let g = &self.st.cfg.general;
        let bar = self.visible && !self.game && self.screens.iter().any(|s| s.side == Side::Here);
        let preview = self.visible && self.panel() == Some(&What::Settings(Page::General));
        let needed = bar && shows_seconds(&g.clock_format, g.show_seconds) || preview && shows_seconds(pattern(self.st.draft(Field::ClockFormat)), g.show_seconds);
        if !needed {
            if self.waiting(Tick::BarClock) {
                self.cancel(Tick::BarClock);
            }
        } else if !self.waiting(Tick::BarClock) {
            // Read both the second and its fraction from the same sample. Late wakes never accumulate.
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
            self.st.now = util::to_local(now.as_secs() as i64);
            self.after(Tick::BarClock, 1000 - u64::from(now.subsec_millis()));
            self.dirty |= topic::BAR_CLOCK;
        }
    }

    /// GNOME lets a window shrink into its icon, but only if it knows where that is.
    fn tell_homes(&mut self) {
        let bars: Vec<_> = self.screens.iter().map(|s| s.places()).collect();
        let app = |h: isize| self.st.owner.get(&h).map_or("", String::as_str);
        let homes = smooth_core::tasks::homes(self.st.wins.iter().map(|w| (w.hwnd, app(w.hwnd), w.monitor)), &bars);
        if homes != self.homes {
            wins::homes(&homes);
            self.homes = homes;
        }
        let genie = !self.game && self.st.cfg.look.genie && self.st.look.animations;
        if std::mem::replace(&mut self.genie, genie) != genie {
            wins::genie(genie);
        }
    }

    fn refresh(&mut self, dirty: u32) {
        let mut failed = false;
        let turning = |t: Instant| t.elapsed() < crate::input::WHEELED || self.st.volume_until.is_some_and(|u| u > Instant::now());
        self.shown.still = self.wheeled.as_ref().filter(|w| turning(w.3)).and_then(|w| self.screens.iter().find(|s| s.input == w.1)).map(|s| s.m.id);
        for s in &mut self.screens {
            failed |= s.refresh(&self.st, self.motion, &self.shown, dirty).is_err();
        }
        // The graphics device can be taken away at any time: a driver update, a crash, sleep.
        if failed && self.gfx.recover() {
            for s in &mut self.screens {
                s.recover_thumbs();
            }
            self.restyle();
            for s in &mut self.screens {
                let _ = s.refresh(&self.st, self.motion, &self.shown, topic::ALL);
            }
        }
        let wanted: Vec<String> = self.st.wanted.borrow_mut().drain().collect();
        self.take_off();
        let from_top = std::mem::take(&mut self.from_top);
        if std::mem::take(&mut self.reveal) {
            if let Some((n, slot)) = self.front() {
                let _ = self.screens[n].with(&self.st, self.motion, slot, |cx, s| {
                    let what = s.what.clone();
                    s.page.reveal(cx, &what, !from_top)
                });
            }
        }
        if !wanted.is_empty() {
            self.thin_out();
        }
        for k in wanted {
            // Remember that it is on its way, or it would be asked for with every repaint.
            if self.st.icons.borrow_mut().insert(k.clone(), None).is_none() {
                let window = self.st.tasks.iter().find(|t| t.id == k).and_then(|t| t.windows.first().copied());
                self.to.loader.load(k, window);
            }
        }
        self.check_focus();
        self.demand();
        self.tell_homes();
        crate::uia::publish(self);
    }

    /// Start and stop whatever costs something, depending on what is on show.
    fn demand(&mut self) {
        let bar = self.visible && !self.game && self.screens.iter().any(|s| s.side == Side::Here);
        power::WATCHED.store(bar && self.st.cfg.general.brightness, Relaxed);
        let widget = match self.shown.panel.as_ref().map(|p| &p.what) {
            Some(What::Widget(i)) => Some(*i),
            _ => None,
        };
        let measured = |i: &Island| matches!(i, Island::Memory | Island::Cpu | Island::Disk | Island::Network);
        let stats = widget.is_some_and(|i| measured(&i)) || bar && self.st.cfg.bar.order.iter().any(measured);
        if stats && !self.waiting(Tick::Stats) {
            // Real numbers as soon as possible: the processor's load needs two looks.
            self.after(
                Tick::Stats,
                if self.st.cpu.len() < 2 || widget.is_some() && self.st.top.iter().all(|p| p.cpu == 0.0) {
                    250
                } else if widget.is_some() {
                    1000
                } else if util::idle_for(Duration::from_secs(45)) {
                    4000
                } else {
                    2000
                },
            );
        } else if !stats {
            self.cancel(Tick::Stats);
        }
        // The second hand: a running timer, or a song that is being looked at.
        let home = self.shown.panel.as_ref().is_some_and(|p| p.what == What::Home);
        let playing = self.st.track.as_ref().is_some_and(|t| t.playing);
        let running = self.st.timer.as_ref().filter(|t| t.paused.is_none()).map(|t| t.left());
        if let Some(left) = running {
            let ms = left.subsec_millis() as u64 + 2;
            self.after(Tick::Second, if ms > 990 || left.is_zero() { 1 } else { ms });
        } else if home && playing {
            self.after(Tick::Second, 1000);
        }
        // When does what the pill shows run out?
        let now = Instant::now();
        let ends = [self.st.volume_until, self.st.toast.as_ref().map(|t| t.until), self.st.code.as_ref().map(|c| c.until), self.st.shot.map(|s| s.until)];
        if let Some(t) = ends.into_iter().flatten().filter(|t| *t > now).min() {
            self.cancel(Tick::Pill);
            self.at(Tick::Pill, t);
        }
        let dance = self.visible && !self.game && playing && !self.motion.reduced && self.screens.iter().any(|s| s.has_wave());
        let player = self.st.track.as_ref().filter(|_| dance).map(|t| t.app.clone());
        if player != self.listening {
            self.listening = player.clone();
            if let Some(app) = player {
                audio::listen(app, self.link.post(Msg::Levels));
            } else {
                audio::stop_listening();
                let half = std::mem::take(&mut self.st.levels).map(|v| v / 2.0);
                let time = if self.motion.reduced { Duration::from_millis(1) } else { Duration::from_millis(250) };
                for s in &self.screens {
                    s.levels(&[half, [0.0; 5]], time);
                }
            }
        }
    }

    fn tick(&mut self, t: Tick) {
        match t {
            Tick::Minute => {
                self.st.now = util::local_now();
                self.dirty |= topic::CLOCK | topic::AGENDA;
                self.power();
                self.screen_time();
                self.after(Tick::Minute, (60 - self.st.now.rem_euclid(60)) as u64 * 1000 + 20);
            }
            Tick::BarClock => self.dirty |= topic::BAR_CLOCK,
            Tick::Glide => {
                let Some(to) = self.st.brightness_hint else { return };
                let left = to - self.st.brightness_shown;
                if left.abs() < 0.004 || self.motion.reduced {
                    self.st.brightness_shown = to;
                } else {
                    self.st.brightness_shown += left * 0.22;
                    self.after(Tick::Glide, 8);
                }
                self.dirty |= topic::PILL;
            }
            Tick::Second => {
                if self.st.timer.as_ref().is_some_and(|t| t.paused.is_none() && t.left().is_zero()) {
                    self.timer_done();
                }
                self.dirty |= topic::TIMER | if self.shown.panel.as_ref().is_some_and(|p| p.what == What::Home) { topic::MEDIA } else { 0 };
            }
            Tick::Stats => {
                let open = self.top_shown().is_some();
                // Now and then also when nobody looks, so that a panel never opens empty. The load of a
                // program needs two looks.
                let old = self.top_at.is_none_or(|t| t.elapsed() > Duration::from_secs(30)) || self.st.cpu.len() < 2;
                if open || old {
                    self.top_at = Some(Instant::now());
                }
                let widget = match self.shown.panel.as_ref().map(|p| &p.what) {
                    Some(What::Widget(i)) => Some(*i),
                    _ => None,
                };
                let bar = self.visible && !self.game && self.screens.iter().any(|s| s.side == Side::Here);
                let disk_bar = bar && self.st.cfg.bar.order.contains(&Island::Disk);
                let ask = StatsAsk {
                    network: widget == Some(Island::Network) || bar && self.st.cfg.bar.order.contains(&Island::Network),
                    disks: widget == Some(Island::Disk) || disk_bar,
                    disk_activity: widget == Some(Island::Disk) || disk_bar && self.st.cfg.bar.disk == DiskShows::Activity,
                    top: open || old,
                };
                let _ = self.to.stats.send(ask);
            }
            Tick::Pill => {
                let now = Instant::now();
                if self.st.toast.as_ref().is_some_and(|t| t.until <= now) {
                    self.st.toast = None;
                }
                if self.st.code.as_ref().is_some_and(|c| c.until <= now) {
                    self.st.code = None;
                    if self.soft && self.panel() == Some(&What::Code) {
                        self.close(false);
                    }
                }
                self.shot_expires();
                self.dirty |= topic::PILL | topic::NOTES;
            }
            Tick::Paste => self.go_on_pasting(),
            Tick::Land => self.land(),
            Tick::Level => self.level(),
            Tick::Front => self.activated(),
            Tick::Windows => {
                self.windows();
                self.look_around();
            }
            Tick::Passing => {
                if let Some(p) = self.passing.take() {
                    let ours = self.screens.iter().any(|s| s.input == p.holder);
                    if ours && wins::foreground() == p.holder && self.shown.panel.is_none() && wins::exists(p.before) {
                        wins::activate(p.before);
                    }
                }
            }
            Tick::Haul => self.haul(),
            Tick::Look => {
                self.look_around();
                self.after(Tick::Look, 2000);
            }
            Tick::Layout => self.layout(),
            Tick::Tip => self.show_tip(),
            Tick::Peek => self.peek(self.pointed()),
            Tick::Restoring => {
                self.st.restoring = false;
                self.dirty |= topic::VIEW;
            }
            Tick::Record => self.recorded(None),
            Tick::StartGroup => self.arm_start_group(),
            Tick::DragActivate => {
                match self.drag_target {
                    Some(DragTarget::Window(window)) => wins::activate(window),
                    Some(DragTarget::Desktop(monitor)) => {
                        self.close(false);
                        self.windows();
                        for w in self.st.wins.iter().filter(|w| w.monitor == monitor && !w.minimized) {
                            wins::minimize(w.hwnd);
                        }
                    }
                    Some(DragTarget::Start(monitor)) if !matches!(self.panel(), Some(What::Start)) => {
                        let from = self.place_for(&What::Start, monitor).unwrap_or(rect(0.0, 0.0, 0.0, 0.0));
                        self.close(false);
                        self.prepare(&What::Start);
                        // The keyboard stays with the program it is dragged from.
                        self.set_field(None);
                        self.open_soft(What::Start, monitor, from);
                    }
                    Some(DragTarget::Start(_)) | None => {}
                }
            }
            Tick::Unhover => {
                if self.soft {
                    self.close(false);
                }
            }
            Tick::Reveal => {
                if self.game {
                    return;
                }
                if let Some(s) = self.screens.iter().filter(|_| !self.off()).find(|s| s.side != Side::Here && !self.covered.contains(&s.m.id) && self.at_edge(s)) {
                    self.revealed = Some(s.m.id);
                    self.look_around();
                }
            }
            Tick::Hop => self.hop(),
            Tick::Switcher => self.open_switcher(),
            Tick::Repeat => self.repeat(),
            Tick::Apps => {
                self.apps_at = None;
                self.refresh_apps();
                if let Some(ms) = self.apps_again.pop() {
                    self.after(Tick::Apps, ms);
                }
            }
            Tick::Files => {
                let q = self.st.draft(Field::Search).trim().to_string();
                if self.st.cfg.search.files && q.chars().count() >= 2 {
                    jobs::files(&self.link, q);
                }
            }
            Tick::Towns => {
                let q = self.st.draft(Field::Town).trim().to_string();
                if q.chars().count() >= 2 {
                    jobs::towns(&self.link, &q);
                }
            }
            Tick::Rescan => {
                let cmd = match self.panel() {
                    Some(What::Quick(Quick::Wifi)) => net::Cmd::Scan,
                    Some(What::Quick(Quick::Bluetooth)) => net::Cmd::Devices,
                    _ => return,
                };
                // Networks have to be looked for again; the system says by itself when a Bluetooth device changes.
                let again = matches!(cmd, net::Cmd::Scan);
                let _ = self.to.net.send(cmd);
                if again {
                    self.after(Tick::Rescan, 10_000);
                }
            }
            Tick::Weather => {
                if let Some(t) = &self.st.cfg.weather.town {
                    jobs::weather(&self.link, t);
                    self.after(Tick::Weather, 30 * 60_000);
                }
            }
            Tick::Calendars => {
                let urls = self.st.cfg.feeds.calendars.clone();
                if !urls.is_empty() {
                    jobs::calendars(&self.link, urls);
                    self.after(Tick::Calendars, 30 * 60_000);
                }
            }
            Tick::Github => {
                if !self.st.cfg.feeds.github.is_empty() {
                    jobs::github(&self.link, &self.st.cfg.feeds.github);
                    self.after(Tick::Github, 60 * 60_000);
                }
            }
            Tick::Limits => {
                jobs::limits(&self.link, &self.st.cfg.ai);
                self.after(Tick::Limits, if self.st.cfg.bar.order.contains(&Island::Ai) { 60_000 } else { 600_000 });
            }
            Tick::Agents if self.st.cfg.alerts.agents != Agents::Off => {
                let now = smooth_platform::agents::root().and_then(|r| smooth_platform::agents::stamp(&r));
                if now != self.agents_at {
                    self.agents_at = now;
                    jobs::agents(&self.link);
                }
                self.after(Tick::Agents, 2000);
            }
            Tick::Agents => {
                (self.agents_at, self.st.agents) = (None, None);
                self.dirty |= topic::APPS | topic::PILL;
            }
            Tick::Update => {
                if self.st.cfg.general.updates && !self.st.update.busy() {
                    crate::update::look(&self.link);
                    self.after(Tick::Update, LOOK);
                }
            }
            Tick::Clean if self.st.update.busy() => {}
            Tick::Clean => crate::update::clean(),
            Tick::Save => self.save(),
            Tick::Restyle => self.restyle(),
            Tick::Display => self.rebuild(),
            Tick::Trim => {
                if self.shown.panel.is_none() {
                    self.thin_out();
                    // Preview thumbnails are backed by the stash on disk. Keep the current shot only.
                    let active = self.st.shot.and_then(|s| self.st.stash.get(s.id)?.face());
                    self.st.icons.borrow_mut().retain(|key, _| key.strip_prefix("preview:").is_none_or(|path| Some(path) == active));
                    for b in self.st.icons.borrow().values().flatten().chain(self.walls.values()).chain(&self.st.wallpaper) {
                        b.pack();
                    }
                    for wall in self.walls.values().chain(&self.st.wallpaper) {
                        wall.release_upload();
                    }
                    self.gfx.trim();
                    util::give_back();
                }
            }
            Tick::TrayClick => {
                self.tray_click = None;
                let ours = self.screens.iter().any(|s| s.input == wins::foreground());
                if !ours && !self.soft && self.tray_menu.is_none() && self.panel().is_some_and(|p| matches!(p, What::Quick(_))) {
                    self.close(false);
                }
            }
            Tick::TrayMenu => self.tray_foreground(true),
            Tick::Snipped => self.snipped(),
        }
    }

    // What the system says.

    /// The keyboard has gone from this window of ours to another program.
    fn left(&mut self, h: isize) {
        let here = |p: &Option<Panel>| p.as_ref().is_some_and(|p| self.screen(p.monitor).is_none_or(|s| s.input == h));
        // What is in the middle of the screen is a window of its own, and stays next to the others.
        if !self.soft && here(&self.shown.panel) && !self.panel().is_some_and(|p| in_the_middle(p) && *p != What::Find) {
            return self.close(false);
        }
        if here(&self.shown.menu) {
            self.close_menu();
        }
        if matches!(self.panel(), Some(What::Settings(_) | What::Welcome(_))) {
            // What is typed now goes elsewhere.
            self.set_field(None);
        }
    }
    /// Is the picture taken? Then either the keyboard is back at what is open, or that closes.
    fn snipped(&mut self) {
        let front = wins::foreground();
        if wins::screenshot_in_progress() {
            self.after(Tick::Snipped, 80);
        } else if !self.screens.iter().any(|s| s.input == front) {
            for h in self.screens.iter().map(|s| s.input).collect::<Vec<_>>() {
                self.left(h);
            }
        }
    }
    fn event(&mut self, e: Ev) {
        match e {
            Ev::Active(h, on) => {
                if !self.screens.iter().any(|s| s.input == h) {
                    return;
                }
                self.active = on;
                crate::uia::active(self, h, on);
                if self.tray_menu.is_some() {
                    self.tray_foreground(false);
                    return;
                }
                if on && !win::asked() && self.shown.panel.is_none() && self.shown.menu.is_none() {
                    win::give_back();
                }
                // Start and the settings stay in the picture when one is taken.
                if !on && wins::screenshot_in_progress() {
                    // This is said once. Whoever goes on in another program afterwards has left what is open.
                    self.after(Tick::Snipped, 80);
                    return;
                }
                // The first click on an icon may bring its program forward; the second one still needs the icon.
                if !on && self.tray_click.is_some() {
                    return;
                }
                // Clicking anywhere else closes what is open.
                if !on {
                    self.left(h);
                }
            }
            Ev::Clipboard => {
                if self.st.cfg.feeds.clipboard {
                    let _ = self.to.clips.send(());
                }
            }
            Ev::Settings(wallpaper) => {
                if wallpaper {
                    self.wallpaper();
                }
                smooth_core::i18n::set_typed(&util::typed_languages());
                let look = util::system_look();
                if look != self.st.look {
                    self.st.look = look;
                    self.look();
                    self.restyle();
                    self.wallpaper();
                }
                self.after(Tick::Display, 400);
            }
            Ev::Display => self.after(Tick::Display, 400),
            Ev::Resumed => {
                self.woke = true;
                self.after(Tick::Display, 800);
                self.after(Tick::Minute, 0);
                for t in [Tick::Weather, Tick::Calendars, Tick::Github] {
                    self.later(t, 8000);
                }
                let _ = self.to.net.send(net::Cmd::Refresh);
                self.power();
                self.refresh_power();
            }
            Ev::Visible(on) => {
                self.screen_time();
                self.visible = on;
                self.dirty |= topic::CLOCK;
            }
            Ev::Power => {
                if self.power() {
                    self.refresh_power();
                }
            }
            Ev::Gone => {
                // Nothing of ours is left there, so a new copy starts from the beginning, as soon as it is let in.
                self.keep_timer();
                self.again = true;
                self.quit();
            }
            Ev::Ending => {
                self.screen_time();
                self.save();
            }
            Ev::Call(Call::Quit) => self.quit(),
            // Whoever starts it twice at the beginning still gets to read the welcome.
            Ev::Call(Call::Show) if matches!(self.panel(), Some(What::Welcome(_))) => {}
            Ev::Call(Call::Show) => self.open(What::Settings(Page::General), None, None),
            Ev::Drop(h, files, text) => self.dropped(h, files, text),
            Ev::Drag(h, at, app) => self.dragged(h, at, app),
            Ev::Ask(h, n, a) => self.asked(h, n, a),
            Ev::Pasted(f, text) => self.pasted(f, &text),
            e => self.input(e),
        }
    }

    fn shell(&mut self, wins::Hook { code, window: h }: wins::Hook) {
        if code == wins::FLASH && self.pass_to(h) {
            return;
        }
        if code == wins::FLASH {
            if h != self.st.active && self.st.attention.insert(h) {
                self.dirty |= topic::APPS;
                if let Some(id) = self.st.owner.get(&h).cloned() {
                    self.poke(&id, Poke::Hop(LEAP));
                }
            }
            return;
        }
        if code == wins::ACTIVATED {
            if self.st.cfg.bar.layout {
                self.after(Tick::Layout, 30);
            }
            self.activated();
            for s in &self.screens {
                // A tray app's own popup must be free to appear over Quick settings.
                if self.tray_menu.as_ref().is_none_or(|menu| menu.input != s.input) {
                    s.raise();
                }
            }
        }
        self.after(Tick::Windows, 40);
    }
    /// Something is about to be started: its window is to have the keyboard.
    pub fn expect(&mut self) {
        let known = self.st.wins.iter().filter(|w| !w.minimized).map(|w| w.hwnd).collect();
        let holder = wins::foreground();
        self.passing = Some(Passing { holder, before: self.before, known });
        // Started from the bar, the keyboard is with another program, where somebody may go on typing.
        let ours = self.screens.iter().any(|s| s.input == holder);
        self.later(Tick::Passing, if ours { 15_000 } else { 5000 });
        wins::let_forward();
    }
    /// This is the window that was started, or one that wants to come forward and may not.
    fn pass_to(&mut self, h: isize) -> bool {
        let Some(p) = self.passing.take() else { return false };
        self.cancel(Tick::Passing);
        // Somebody else has the keyboard by now, most likely the right one.
        let still = wins::foreground() == p.holder && h != p.holder;
        if still {
            wins::activate(h);
        }
        still
    }
    /// Let the icon of an app feel something, wherever it can be seen.
    pub fn poke(&mut self, id: &str, p: Poke) {
        for s in self.screens.iter_mut().filter(|s| s.side == Side::Here) {
            let _ = s.with(&self.st, self.motion, Slot::Bar(Island::Apps), |cx, s| s.page.poke(cx, id, p));
        }
    }
    /// The icon hops until the app has a new window, or it takes too long.
    pub fn starts(&mut self, id: &str) {
        let had = self.open_windows(id);
        self.starting.retain(|s| s.0 != id);
        // An app that is open already may only come to the front.
        self.starting.push((id.into(), had, if had > 0 { 2 } else { 8 }));
        self.later(Tick::Hop, 0);
    }
    fn open_windows(&self, id: &str) -> usize {
        self.st.tasks.iter().find(|t| t.id == id).map_or(0, |t| t.windows.len())
    }
    fn hop(&mut self) {
        let mut list = std::mem::take(&mut self.starting);
        list.retain_mut(|(id, had, left)| {
            let on = *left > 0 && self.open_windows(id) <= *had;
            if on {
                *left -= 1;
                self.poke(id, Poke::Hop(LEAP));
            }
            on
        });
        self.starting = list;
        let time = self.motion.hop();
        if !self.starting.is_empty() && !time.is_zero() {
            self.after(Tick::Hop, time.as_millis() as u64 + 40);
        }
    }
    /// Programs that work the computer for somebody bring a window to the front for the blink of an eye and put the one
    /// before back. The bar would flicker along, so it follows a little later, unless it was the bar that was used.
    fn settles(&mut self, h: isize) -> bool {
        if self.hover.is_some() || self.shown.panel.is_some() {
            return true;
        }
        let since = match self.fronting {
            Some((w, t)) if w == h => t.elapsed(),
            _ => {
                self.fronting = Some((h, Instant::now()));
                Duration::ZERO
            }
        };
        if since < SETTLES {
            self.after(Tick::Front, (SETTLES - since).as_millis() as u64 + 1);
        }
        since >= SETTLES
    }
    /// What is typed with now.
    pub(crate) fn layout(&mut self) {
        let now = if self.st.cfg.bar.layout { os::layout::of(self.typed_into()).or(self.st.layout.take()) } else { None };
        if self.st.layout != now {
            self.dirty |= topic::PRIVACY;
        }
        self.st.layout = now;
    }
    /// The window that has the keyboard, or had it before one of ours.
    fn typed_into(&self) -> isize {
        let h = wins::foreground();
        if self.screens.iter().any(|s| s.input == h) || h == 0 {
            self.st.active
        } else {
            h
        }
    }
    /// The next keyboard layout.
    pub(crate) fn next_layout(&mut self) {
        if os::layout::next(self.typed_into(), false).is_some() {
            self.after(Tick::Layout, 80);
        }
    }
    /// Another window came to the front.
    fn activated(&mut self) {
        let h = wins::root_owner(wins::foreground());
        // Once every window is put away nobody is in front, and that lasts. With one in sight it is only a moment.
        let bare = h == 0 && self.st.wins.iter().all(|w| w.minimized);
        if self.screens.iter().any(|s| s.input == h) || h == 0 && !bare {
            return;
        }
        if self.st.active != h && self.st.active != 0 && !self.settles(h) {
            return;
        }
        self.fronting = None;
        if self.st.active != h {
            self.screen_time();
            self.st.active = h;
            self.st.attention.remove(&h);
            self.dirty |= topic::APPS;
        }
        self.used.0 = self.st.owner.get(&h).cloned().unwrap_or_default();
    }

    pub fn message(&mut self, m: Msg) {
        let st = &mut self.st;
        match m {
            Msg::Key(k) => self.key(k),
            Msg::Players(players) => {
                st.players = players;
                self.dirty |= topic::PLAYERS;
                // What can be done with them may be on the screen right now.
                if st.results.iter().any(|h| matches!(h.act, Act::Media(_))) {
                    self.refresh_search();
                    self.dirty |= topic::SEARCH;
                }
            }
            Msg::Track(t) => {
                self.heard.track = t;
                self.tune();
            }
            Msg::Levels(v) => {
                let playing = st.track.as_ref().is_some_and(|t| t.playing);
                let Some(v) = active_levels(self.listening.is_some(), playing, v) else { return };
                st.levels = v[1];
                let flat = v[1] == [0.0; os::audio::BANDS];
                for s in self.screens.iter().filter(|s| flat || s.has_wave()) {
                    s.levels(&v, Duration::from_millis(80));
                }
            }
            Msg::Sound(mut s) => {
                // The wheel or Ctrl+click on an app's button: which app of the bar it is, how loud, and whether it is muted.
                let louder = s.stepped.take().and_then(|(exe, v, muted)| {
                    let id = st.owner.get(&st.wins.iter().find(|w| w.exe == exe)?.hwnd)?.clone();
                    Some((id, v, muted))
                });
                // While a slider is being dragged it knows better.
                let mine = matches!(&self.grab, crate::input::Grab::Slide(Slide::Volume | Slide::App(_), ..));
                if !mine && st.sound != s {
                    let turned = st.sound.device == s.device && (st.sound.volume, st.sound.muted) != (s.volume, s.muted);
                    st.sound = s;
                    self.dirty |= topic::SOUND;
                    if turned && self.bubble.1.volume(Instant::now()) {
                        self.instead_of_bubble();
                    }
                }
                if let Some(louder) = louder {
                    self.volume_shown();
                    self.st.louder = Some(louder);
                }
            }
            Msg::Net(n) => {
                if st.net != n {
                    st.net = n;
                    self.dirty |= topic::NET;
                }
            }
            Msg::Screens(v) => {
                if !matches!(&self.grab, crate::input::Grab::Slide(Slide::Brightness(_), ..)) {
                    let changed = v.iter().find_map(|s| st.screens.iter().find(|old| old.monitor == s.monitor && (old.level - s.level).abs() >= 0.009).map(|old| (old.level, s.level)));
                    if let Some((from, to)) = changed.filter(|_| st.cfg.general.brightness) {
                        if st.brightness_hint.is_none() || st.pill() != Pill::Volume {
                            st.brightness_shown = from;
                        }
                        st.brightness_hint = Some(to);
                        self.timers.retain(|t| t.0 != Tick::Glide);
                        self.timers.push((Tick::Glide, Instant::now()));
                        st.volume_until = Some(Instant::now() + Duration::from_millis(1500));
                        self.dirty |= topic::PILL;
                    }
                    st.screens = v;
                    self.dirty |= topic::SOUND;
                }
            }
            Msg::Schemes(mode) => {
                if st.mode != mode {
                    st.mode = mode;
                    self.dirty |= topic::POWER;
                }
            }
            Msg::InUse(v) => {
                st.in_use = v;
                self.dirty |= topic::PRIVACY;
            }
            Msg::Notes(e) => self.notes(e),
            Msg::Tray(e) => self.tray(e),
            Msg::TrayMenu(at, icon, Some(items)) => self.act(Act::Open(What::Menu(Menu::TrayItems(Box::new(icon), items))), at),
            // The program may still know what to do with the click itself.
            Msg::TrayMenu(at, icon, None) => {
                if let Some(s) = self.screen(at.monitor) {
                    let (x, y) = (s.m.x + (at.x * s.scale).round() as i32, s.m.y + (at.y * s.scale).round() as i32);
                    tray::click(&icon, tray::Click::Right, x, y, Default::default());
                }
            }
            Msg::Windows(wins::Change::List) => self.after(Tick::Windows, 40),
            Msg::Windows(wins::Change::Foreground) => {
                self.tray_foreground(false);
                if self.game {
                    self.after(Tick::Windows, 40);
                }
            }
            Msg::Shell(h) => self.shell(h),
            Msg::Windows(wins::Change::Moved) => self.after(Tick::Look, 60),
            Msg::Windows(wins::Change::Bubble(h)) => {
                self.bubble.0 = h;
                if self.bubble.1.window(Instant::now()) {
                    self.instead_of_bubble();
                }
            }
            Msg::Limits(accounts, found) => {
                if st.found.codex_since != found.codex_since {
                    // A new account's lower usage is not a reset of the previous plan.
                    self.used_up.retain(|(id, _, _), _| id != "codex");
                }
                if st.accounts != accounts || st.found != found {
                    (st.accounts, st.found) = (accounts, found);
                    self.dirty |= topic::LIMITS;
                }
                self.limits();
            }
            Msg::Release(a) => self.newest(a),
            Msg::Fetched(v) => {
                if st.update.busy() {
                    st.update.stage = Stage::Fetching(v);
                    self.dirty |= topic::UPDATE;
                }
            }
            Msg::Updated(Ok(())) => {
                st.update.stage = Stage::Ready;
                self.dirty |= topic::UPDATE;
                self.keep_timer();
                self.quit();
            }
            Msg::Updated(Err(e)) => {
                if self.panel() != Some(&What::Update) {
                    self.say(tr("That did not work"), &e);
                }
                self.st.update.stage = Stage::Failed(e);
                self.dirty |= topic::UPDATE;
            }
            Msg::Top(t) => {
                st.top = t;
                // Their pictures too, for when the panel opens. An open one asks for those it shows.
                if self.shown.panel.is_none() {
                    for p in &st.top {
                        st.icon(&p.exe);
                    }
                }
                self.sort_top();
                self.dirty |= topic::STATS;
            }
            Msg::Stats(s, top) => {
                if let Some(t) = top {
                    self.message(Msg::Top(t));
                }
                let st = &mut self.st;
                st.cpu.push_back(s.cpu);
                st.traffic.push_back((s.down as f32, s.up as f32));
                while st.cpu.len() > 60 {
                    st.cpu.pop_front();
                }
                while st.traffic.len() > 60 {
                    st.traffic.pop_front();
                }
                st.stats = s;
                self.dirty |= topic::STATS;
            }
            Msg::Copied(c) => self.copied(c),
            Msg::Dragged => self.drag_on(),
            Msg::Taken(yes) => self.taken(yes),
            Msg::Icon(k, p) => {
                // Whatever is still in use will be asked for again.
                if st.icons.borrow().len() > 500 {
                    st.icons.borrow_mut().retain(|k, _| k.starts_with("tray:"));
                }
                st.icons.borrow_mut().insert(k, p.map(|p| Bitmap::new(p.w, p.h, p.bgra)));
                self.dirty |= topic::ICONS;
            }
            Msg::Apps(mut v) => {
                // Ours are found under the names of those they stand in for, unless there is none or one was pinned.
                let ours = crate::parts::apps().into_iter().enumerate();
                let ours: Vec<_> = ours.filter(|(i, a)| crate::parts::stands_for(*i, &v).is_none() || st.pins().contains(&a.id)).map(|(_, a)| a).collect();
                v.extend(ours);
                v.sort_by_cached_key(|a| a.name.to_lowercase());
                if st.apps == v {
                    return;
                }
                let gone: Vec<String> = st.apps.iter().map(|a| a.id.clone()).filter(|id| !v.iter().any(|a| a.id == *id)).collect();
                if !gone.is_empty() {
                    let mut icons = st.icons.borrow_mut();
                    for id in &gone {
                        icons.remove(id);
                    }
                    self.dirty |= topic::ICONS;
                }
                st.apps = v;
                jobs::keep_icons(st.apps.iter().map(|a| a.id.clone()).collect());
                self.mend_pins();
                self.windows();
                self.refresh_search();
                self.dirty |= topic::APPS | topic::SEARCH;
            }
            Msg::AppsChanged => {
                self.apps_changed(1200);
            }
            Msg::Uninstalled(_, name, Err(e)) => self.say(&format!("{}: {name}", tr("That did not work")), &e),
            Msg::Uninstalled(id, name, Ok(())) => {
                st.apps.retain(|a| a.id != id);
                st.icons.borrow_mut().remove(&id);
                let start = st.cfg.bar.start_pins.clone().filter(|v| v.contains(&id));
                let bar = Some(st.pins().to_vec()).filter(|v| v.contains(&id));
                if start.is_some() || bar.is_some() {
                    let bar = bar.map(|v| v.into_iter().filter(|p| *p != id).collect::<Vec<_>>());
                    let start = start.map(|mut v| {
                        v.set_pin(&id, false);
                        v
                    });
                    self.set(|c| {
                        c.bar.start_pins = start.or(c.bar.start_pins.take());
                        c.bar.pins = bar.or(c.bar.pins.take());
                    });
                }
                self.windows();
                self.refresh_search();
                self.dirty |= topic::APPS | topic::SEARCH | topic::ICONS;
                // Its shortcut may go a moment later, so rescan once it has settled.
                self.apps_changed(2000);
                self.say(&tr("{} is uninstalled").replace("{}", &name), "");
            }
            Msg::Pinned(v, to, others) => {
                let apps: Vec<(&str, &str)> = st.apps.iter().map(|a| (a.id.as_str(), a.target.as_str())).collect();
                let ids: Vec<String> = v.iter().map(|s| smooth_core::tasks::id_of(s, &apps)).collect();
                self.pin_dropped(ids, to);
                if !others.is_empty() {
                    self.keep(StashKind::Files(others));
                }
            }
            Msg::Pins(v) => {
                st.taskbar_pins = v.iter().map(|p| p.id.clone()).collect();
                st.shortcuts = v;
                self.mend_pins();
                self.windows();
            }
            Msg::Name(exe, name) => {
                st.names.insert(exe, name);
                self.dirty |= topic::APPS | topic::STATS;
            }
            Msg::Recent(v) => {
                st.recent = v;
                self.dirty |= topic::SEARCH;
            }
            Msg::Files(q, v) => {
                if st.draft(Field::Search).trim() == q {
                    let path = smooth_platform::files::typed_path(&q).is_some();
                    st.results.retain(|h| !path && !matches!(h.icon, IconRef::File(_)));
                    let more = crate::search::programs(st, &q).into_iter().chain(v.iter().map(crate::search::file_hit));
                    crate::search::join(&mut st.results, more);
                    crate::search::sort(&mut st.results);
                    self.dirty |= topic::SEARCH;
                }
            }
            Msg::Weather(w) => match w {
                Some(w) => {
                    st.weather = Some(w);
                    self.dirty |= topic::WEATHER;
                }
                // Perhaps there is no network yet.
                None => self.later(Tick::Weather, 60_000),
            },
            Msg::Towns(v) => {
                st.towns = v;
                self.dirty |= topic::VIEW;
            }
            Msg::Events(v) => {
                st.events = v;
                self.dirty |= topic::AGENDA;
            }
            Msg::Github(v) => {
                st.github = v;
                self.dirty |= topic::GITHUB;
            }
            Msg::Agents(now) => {
                if now != st.agents {
                    self.agents(now);
                }
            }
            Msg::Wallpaper(small, accent, blurred) => {
                st.wallpaper = Some(Bitmap::new(small.w, small.h, small.bgra));
                self.walls = blurred.into_iter().map(|(id, p)| (id, Bitmap::new(p.w, p.h, p.bgra))).collect();
                let accent = accent.unwrap_or(smooth_core::color::rgb(0x7aa2f7));
                let glass = !self.walls.is_empty();
                if accent != st.accent || glass {
                    st.accent = accent;
                    self.look();
                    self.restyle();
                }
                self.dirty |= topic::WALL;
            }
            Msg::OtherWallpaper => self.wallpaper(),
            Msg::Wallpapers(v) => {
                st.wallpapers = v;
                self.dirty |= topic::WALL;
            }
            Msg::ChosenIcon(id, path) => self.set(move |c| {
                c.bar.icons.insert(id.clone(), path.clone());
            }),
            Msg::Refused(id, why) => {
                let name = self.st.app_name(&id);
                self.say(&name, &why);
            }
            Msg::Picked(p) => self.picked(p),
        }
    }

    /// Show what is being played, unless its window was closed and it went silent: many players live on without one.
    fn tune(&mut self) {
        let now = Instant::now();
        let source = self.heard.track.as_ref().map(|t| t.app.clone()).unwrap_or_default();
        let st = &mut self.st;
        let its = |w: &&wins::Win| w.aumid.eq_ignore_ascii_case(&source) || w.exe.rsplit('/').next().is_some_and(|f| f.eq_ignore_ascii_case(&source));
        let window = st.wins.iter().find(its).filter(|_| !source.is_empty());
        if let Some(w) = window {
            if !w.exe.is_empty() {
                st.player_files.insert(source.clone(), w.exe.clone());
            }
            self.heard.windows.insert(source.clone(), w.hwnd);
        }
        let last = self.heard.windows.get(&source).copied();
        let open = window.is_some() || last.is_some_and(wins::elsewhere);
        // Of others it cannot be told which window is theirs.
        let known = last.is_some() || source.ends_with(".desktop") && st.apps.iter().any(|a| a.id == source);
        let playing = self.heard.track.as_ref().is_some_and(|t| t.playing);
        let t = self.heard.track.clone().filter(|_| self.heard.stay.shown(&source, playing, open || !known, now));
        if t.is_none() && self.heard.track.is_some() && self.heard.passed != source {
            // Rather one that does play.
            self.heard.passed = source;
            if st.players.iter().any(|p| p.playing) {
                let _ = self.to.media.send(os::media::Cmd::Other);
            }
        } else if t.is_some() {
            self.heard.passed.clear();
        }
        let st = &mut self.st;
        if st.track == t {
            return;
        }
        match t.as_ref().and_then(|t| t.cover.clone()) {
            Some(p) => {
                if !st.cover.as_ref().is_some_and(|c| std::sync::Arc::ptr_eq(&c.0, &p)) {
                    let tint = smooth_core::color::accent(&p.rgba());
                    st.cover = Some((p.clone(), Bitmap::new(p.w, p.h, p.bgra.clone()), tint));
                }
            }
            None => st.cover = None,
        }
        st.track = t;
        self.dirty |= topic::MEDIA;
    }

    // The desktop around.

    /// Everything about how it looks: language, colours, motion.
    pub fn look(&mut self) {
        let (cfg, sys) = (&self.st.cfg, self.st.look);
        smooth_core::i18n::set_language(smooth_core::i18n::resolve(&cfg.general.language, sys.language));
        smooth_core::i18n::set_typed(&util::typed_languages());
        self.gfx.shared.set_locale(smooth_core::i18n::tag());
        let dark = match cfg.look.theme {
            Theme::Dark => true,
            Theme::Light => false,
            Theme::Auto => sys.dark,
        };
        let accent = match cfg.look.accent.as_str() {
            "windows" => sys.accent.map(|c| smooth_core::color::readable(smooth_core::color::rgb(c))),
            c => Color::parse(c),
        };
        let accent = accent.unwrap_or(self.st.accent);
        self.motion = Motion {
            style: if cfg.look.style == MotionStyle::Calm { Style::Calm } else { Style::Springy },
            speed: match cfg.look.speed {
                MotionSpeed::Relaxed => Speed::Relaxed,
                MotionSpeed::Normal => Speed::Normal,
                MotionSpeed::Snappy => Speed::Snappy,
            },
            reduced: !sys.animations,
        };
        self.st.pal = Palette::new(dark, accent, cfg.look.tint);
        let t = self.st.pal.text;
        tray::ink([t.r, t.g, t.b].iter().fold(0, |n, v| n << 8 | (v * 255.0).round() as u32));
        smooth_compose::painter::set_corners(cfg.look.corners / 100.0);
    }
    /// Without transparency on the desktop there is nothing to blur.
    fn solid(&self) -> bool {
        !self.st.look.transparency || self.st.cfg.look.glass == Glass::Solid
    }
    fn wallpaper_glass(&self) -> bool {
        self.st.cfg.look.glass == Glass::Wallpaper
    }
    pub fn restyle(&mut self) {
        let solid = self.solid();
        let use_wall = self.wallpaper_glass();
        for s in &mut self.screens {
            let wall = self.walls.get(&s.m.id).filter(|_| use_wall);
            let _ = s.restyle(&self.st, self.motion, solid, wall);
        }
        self.dirty = topic::ALL;
    }
    pub fn wallpaper(&self) {
        let v = if self.wallpaper_glass() { self.screens.iter().map(|s| (s.m.id, s.m.x, s.m.y, s.m.w, s.m.h)).collect() } else { vec![] };
        let main = self.screens.first().map_or((0, 0), |s| (s.m.x + s.m.w / 2, s.m.y + s.m.h / 2));
        jobs::wallpaper(&self.link, main, v);
    }

    fn monitors(&self) -> Vec<util::Monitor> {
        let all = util::monitors();
        match self.run.screens {
            0 if self.st.cfg.bar.all_screens => all,
            0 => all.into_iter().take(1).collect(),
            bits => all.into_iter().enumerate().filter(|(n, _)| bits >> n & 1 == 1).map(|m| m.1).collect(),
        }
    }
    fn build(&mut self) -> Result<()> {
        self.screens.clear();
        for m in self.monitors() {
            self.screens.push(Overlay::new(&self.gfx, &self.st, &m)?);
        }
        if self.screens.is_empty() {
            self.after(Tick::Display, 2000);
        }
        for s in &self.screens {
            crate::drop::accept(s.input);
        }
        self.st.monitor = self.screens.first().map_or(0, |s| s.m.id);
        self.st.main = self.st.monitor;
        self.hold();
        let px = if self.screens.iter().any(|s| s.scale > 1.55) { 96 } else { 64 };
        if crate::icons::SIZE.swap(px, Relaxed) != px {
            self.st.icons.borrow_mut().retain(|k, _| k.starts_with("tray:"));
        }
        self.restyle();
        // Both take a while to answer, and the panel that shows them should open complete.
        let _ = self.to.light.send(power::Cmd::Refresh);
        let _ = self.to.power.send(power::Pick::Refresh);
        Ok(())
    }
    /// Where the pill of each screen stands on a locked bar.
    fn hold(&mut self) {
        self.st.places = self.screens.iter().map(|s| (s.m.id, s.m.place())).collect();
        let at = &self.st.cfg.bar.locked_at;
        self.st.held = self.screens.iter().filter_map(|s| Some((s.m.id, *at.get(&s.m.place())?))).collect();
    }
    /// Screens came, went or changed size.
    fn rebuild(&mut self) {
        let now = self.monitors();
        if now.is_empty() {
            // GNOME is late with its answer, or every screen is off. The bar stays as it is until there is one.
            return self.after(Tick::Display, 2000);
        }
        // While the computer sleeps, screens may go and come back, and afterwards everything looks the same from here.
        if std::mem::take(&mut self.woke) {
            return self.start_over();
        }
        let same = now.len() == self.screens.len() && now.iter().zip(&self.screens).all(|(a, b)| *a == b.m);
        if same {
            if self.gfx.recover() {
                for s in &mut self.screens {
                    s.recover_thumbs();
                }
                self.restyle();
            } else {
                for s in &mut self.screens {
                    s.check_thumbs();
                }
            }
            return;
        }
        self.start_over();
    }
    pub fn start_over(&mut self) {
        (self.shown, self.hover, self.pointer, self.focus, self.switch_cursor) = (Shown::default(), None, None, None, None);
        self.grab = crate::input::Grab::None;
        // The same pixels can be another place for GNOME now: it counts from the corner of all screens, in its own units.
        self.homes.clear();
        self.gfx.recover();
        if self.build().is_ok() {
            if self.failed >= GIVE_BACK {
                self.take_over();
            } else {
                self.reserve();
            }
            self.failed = 0;
        } else {
            self.after(Tick::Display, 2000);
            self.failed += 1;
            if self.failed == GIVE_BACK && !self.run.trial {
                // Nothing to show, so nobody should have to do without the real one.
                keys::stop();
                tray::stop();
                taskbar::give_back(Duration::ZERO);
            }
        }
        self.wallpaper();
        self.look_around();
    }

    /// Something other than the keys has changed the volume, and GNOME is about to say so.
    fn instead_of_bubble(&mut self) {
        // Whoever leaves the volume keys to GNOME wants its bubble, and in a game nothing of ours is in the way.
        if keys::VOLUME.load(Relaxed) && !self.game {
            wins::hide_bubble(self.bubble.0);
            self.volume_shown();
        }
    }
    pub fn take_keys(&self) {
        let g = &self.st.general();
        let on = !self.run.trial && !self.game;
        // Start can stay enabled while the bars of Ubuntu are wanted.
        let win = g.win_key;
        let win_only = !self.run.trial && self.game && win;
        let own = [g.find_chord * g.find_key as u16, g.settings_chord, g.clips_chord * (g.clips_key && self.st.cfg.feeds.clipboard) as u16, g.snip_chord];
        for (now, new) in keys::CHORDS.iter().zip(own) {
            now.store(if on { new as u32 } else { 0 }, Relaxed);
        }
        keys::SETTINGS_KEY.store(if on && g.settings_chord == 0 { g.settings_key as u32 } else { 0 }, Relaxed);
        keys::LAYOUT_SHOWN.store(self.st.cfg.bar.layout, Relaxed);
        keys::WIN_ONLY.store(win_only, Relaxed);
        keys::WIN.store(on && win, Relaxed);
        let alt_tab = !self.run.trial && g.alt_tab;
        keys::ALT_TAB.store(alt_tab, Relaxed);
        keys::VOLUME.store(on && g.media_keys, Relaxed);
        // Without a list of ours the keys do what they do in GNOME.
        let clips = g.clips_key && self.st.cfg.feeds.clipboard;
        keys::CLIPS.store(on && clips && g.clips_chord == 0, Relaxed);
        keys::NOTES.store(on && self.st.cfg.home.notifications, Relaxed);
        keys::FILES.store(on && g.own_files, Relaxed);
        keys::TASKS.store(on && g.own_tasks, Relaxed);
        keys::FIND.store(on && g.find_key && g.find_chord == 0, Relaxed);
        if self.st.cfg.bar.layout
            || win_only
            || alt_tab
            || on && (win || g.media_keys || clips || self.st.cfg.home.notifications || g.own_files || g.own_tasks || g.find_key || g.settings_key != 0 || g.settings_chord != 0 || g.snip_chord != 0)
        {
            keys::start(self.link.post(Msg::Key));
        } else {
            keys::stop();
        }
    }
    /// Hide the bars of Ubuntu, take the keys: whatever the settings say.
    pub fn take_over(&mut self) {
        self.take_keys();
        let g = &self.st.general();
        let on = !self.run.trial;
        if on && !self.run.hands_off {
            crate::instead::wish(g);
            crate::dress::wish(self.st.cfg.look.dress);
        }
        if on && self.replaces() {
            taskbar::hide();
            // Better before there is a tray host of ours in between, but not at any price.
            taskbar::finish(Duration::from_millis(300));
            tray::start(self.link.post(Msg::Tray));
        } else if on {
            tray::stop();
            taskbar::give_back(Duration::ZERO);
            self.st.tray.clear();
        }
        self.reserve();
    }
    /// No bar of ours is wanted. Everything that does not need one works as before.
    pub fn off(&self) -> bool {
        !self.st.cfg.bar.show && !self.run.trial
    }
    /// Does our bar stand in for the dock and the top bar? Else it is there beside them.
    fn replaces(&self) -> bool {
        self.st.cfg.general.replace_taskbar && self.st.cfg.bar.show && !self.run.trial
    }
    /// Keep maximised windows off the bar, or keep an eye on whether they reach it.
    fn reserve(&mut self) {
        let c = &self.st.cfg;
        // Live glass shows the wallpaper while nothing else is behind the bar, so it has to know at once when something is.
        wins::DRAGS.store(c.bar.hide == Hide::Never && c.look.glass == Glass::Live, Relaxed);
        wins::FOLLOW.store(c.bar.hide == Hide::Covered, Relaxed);
        let on = self.replaces();
        for s in &mut self.screens {
            s.reserve(&self.st, on);
        }
    }

    pub fn refresh_apps(&mut self) {
        if self.apps_at.is_none_or(|t| t.elapsed().as_secs() > 600) {
            self.apps_at = Some(Instant::now());
            jobs::apps(&self.link);
        }
    }
    /// Look at the apps again in `ms`, and twice more: a package is put in place, or taken away, one file after the
    /// other, and nobody says when it is done.
    fn apps_changed(&mut self, ms: u64) {
        self.apps_at = None;
        self.apps_again = vec![10_000, 4000];
        self.later(Tick::Apps, ms);
    }
    pub(crate) fn refresh_search(&mut self) {
        if !matches!(self.panel(), Some(What::Start | What::Find)) {
            return;
        }
        let q = self.st.draft(Field::Search).to_string();
        if q.trim().is_empty() {
            return;
        }
        self.st.results = crate::search::refresh(&self.st, &q, &self.st.results);
        self.st.selected = self.st.selected.min(self.st.results.len().saturating_sub(1));
    }

    /// Exchange pins that cannot be started for the apps they stand for.
    fn mend_pins(&mut self) {
        let st = &mut self.st;
        let apps: Vec<(&str, &str)> = st.apps.iter().map(|a| (a.id.as_str(), a.target.as_str())).collect();
        let mend = |v: &[String]| smooth_core::tasks::mend(v, &st.shortcuts, &apps);
        let bar = st.cfg.bar.pins.as_deref().map(mend);
        let mut start = st.cfg.bar.start_pins.clone();
        if let Some(start) = &mut start {
            start.mend(|id| mend(&[id.to_string()]).pop().unwrap_or_else(|| id.to_string()));
        }
        st.taskbar_pins = mend(&st.taskbar_pins);
        self.set(|c| (c.bar.pins, c.bar.start_pins) = (bar, start));
    }

    /// Read the list of windows and match them with apps.
    pub fn windows(&mut self) {
        let list = self.lister.list();
        let st = &mut self.st;
        let apps: Vec<(&str, &str)> = st.apps.iter().map(|a| (a.id.as_str(), a.target.as_str())).collect();
        let mut owner = HashMap::new();
        let pinned = |id: &str| st.pins().iter().any(|p| p == id);
        for w in &list {
            let own = smooth_core::tasks::own_shortcut(&w.aumid, &st.shortcuts, &apps).map(str::to_string);
            let app = || smooth_core::tasks::match_app(&w.aumid, &w.exe, &apps).map(|i| st.apps[i].id.clone());
            // Our file manager and task manager show as those of Ubuntu, for they are opened by them.
            let own_part = || {
                let part = crate::parts::window(w.hwnd, &w.exe)?;
                let id = crate::parts::IDS[part];
                Some(crate::parts::stands_for(part, &st.apps).filter(|_| !pinned(id)).unwrap_or(id).to_string())
            };
            let id = own_part().or(own).or_else(app).unwrap_or_else(|| {
                // A program that is not in the app list goes by what GNOME knows it as, or else by its path.
                if w.exe.is_empty() || w.aumid.ends_with(".desktop") {
                    w.aumid.clone()
                } else {
                    w.exe.clone()
                }
            });
            owner.insert(w.hwnd, id);
        }
        let pairs: Vec<(isize, String)> = list.iter().map(|w| (w.hwnd, owner[&w.hwnd].clone())).collect();
        let pins = st.pins().to_vec();
        if st.cfg.bar.pins.is_none() && self.pins_were != pins {
            // The taskbar's pins arrive after the first look at the windows, and again with better ids. An arrangement
            // of one's own is in the settings.
            smooth_core::tasks::pins_first(&mut st.order, &pins);
            self.pins_were.clone_from(&pins);
        }
        let tasks = smooth_core::tasks::arrange(&mut st.order, &pins, &pairs, &st.cfg.bar.hidden_apps);
        for id in owner.values() {
            if id.starts_with('/') && !st.apps.iter().any(|a| a.id == *id) && !st.names.contains_key(id) {
                st.names.insert(id.clone(), util::file_stem(id));
                jobs::describe(&self.link, id.clone());
            } else if id.ends_with(".desktop") && !st.apps.iter().any(|a| a.id == *id) && !st.names.contains_key(id) {
                // One that is hidden from the menu has a name all the same.
                let name = os::apps::sender_name(id);
                st.names.insert(id.clone(), if name.is_empty() { util::file_stem(id) } else { name });
            }
        }
        for t in smooth_core::tasks::opened(&st.tasks, &tasks).filter(|t| t.id.starts_with('/') && st.icons.borrow().contains_key(&t.id)) {
            // Its picture was looked for while there was no window to ask.
            self.to.loader.load(t.id.clone(), t.windows.first().copied());
        }
        if tasks != st.tasks || list != st.wins {
            self.dirty |= topic::APPS;
        }
        st.attention.retain(|h| owner.contains_key(h));
        let folder = !st.wins.is_empty() && list.iter().any(|w| !st.wins.iter().any(|o| o.hwnd == w.hwnd) && crate::parts::window(w.hwnd, &w.exe) == Some(0));
        (st.wins, st.owner, st.tasks) = (list, owner, tasks);
        // Some programs keep the E of Win+E to themselves. Then all we hear is Win, alone; the folder that opens next tells what was meant.
        let tapped = self.tapped.is_some_and(|t| t.elapsed() < Duration::from_millis(1500));
        if folder && tapped && self.panel() == Some(&What::Start) && self.st.draft(Field::Search).is_empty() {
            self.close(false);
        }
        self.tune();
        self.activated();
        // The last window of the app that is being looked at is gone, so there is nothing to look at.
        if matches!(self.panel(), Some(What::Windows(id)) if !self.st.owner.values().any(|o| o == id)) {
            self.close(!self.soft);
        }
        if let Some(p) = &self.passing {
            if let Some(h) = self.st.wins.iter().find(|w| !w.minimized && !p.known.contains(&w.hwnd)).map(|w| w.hwnd) {
                self.pass_to(h);
            }
        }
    }

    /// Step aside on screens where something covers everything; respect the Start and switcher preferences in games.
    pub fn look_around(&mut self) {
        let foreground = wins::foreground();
        // Start takes focus from the game. Keep checking the window it will return to.
        let front = if self.game && self.panel().is_some() && self.before != 0 && self.screens.iter().any(|s| s.input == foreground) { self.before } else { foreground };
        // What is full screen stays so while a panel of ours has the keyboard, also with a small window of another app above it.
        let below = Some(self.before).filter(|w| *w != 0 && self.panel().is_some() && self.screens.iter().any(|s| s.input == foreground));
        let mut covered: Vec<isize> = vec![];
        self.reached.clear();
        for s in &self.screens {
            let reaches = |w: &wins::Win| !w.minimized && wins::reaches(w.hwnd, s.m.id, s.area(&self.st));
            if self.st.cfg.bar.hide == Hide::Covered && self.st.wins.iter().any(reaches) {
                self.reached.push(s.m.id);
            }
            // What is in front on that screen decides, not only what has the keyboard.
            let top = self.st.wins.iter().find(|w| w.monitor == s.m.id && !w.minimized).map(|w| w.hwnd);
            if [Some(front), top, below].into_iter().flatten().any(|h| wins::fullscreen(h) == Some(s.m.id)) {
                covered.push(s.m.id);
            }
        }
        let front_is_game = !covered.is_empty() && {
            let exe = self.st.wins.iter().find(|w| w.hwnd == front).map(|w| w.exe.to_lowercase()).unwrap_or_default();
            let known = exe.contains("/steamapps/common/") || self.st.cfg.games.exes.iter().any(|e| exe.ends_with(&e.to_lowercase())) || wins::listed_game(&exe);
            wins::fullscreen(front).is_some() && known || wins::game_running()
        };
        let front_is_shell_overlay = (self.game && !front_is_game && wins::shell_overlay(front)) || wins::screenshot_in_progress();
        let game = if wins::screenshot_in_progress() { self.game } else { step_aside_game(self.st.cfg.games.step_aside, self.game, !covered.is_empty(), front_is_game, front_is_shell_overlay) };
        if game != self.game {
            self.game = game;
            if game {
                self.cancel(Tick::Reveal);
                self.revealed = None;
                self.cancel(Tick::DragActivate);
                self.drag_target = None;
                self.close(false);
                self.take_keys();
            } else {
                self.take_over();
            }
            for s in &self.screens {
                s.vanish(game);
            }
            self.dirty |= topic::CLOCK;
        }
        if let Some(m) = self.revealed {
            // Shown by the pointer at the edge; hidden again once the pointer is elsewhere.
            let near = !covered.contains(&m) && self.screens.iter().any(|s| s.m.id == m && self.near(s));
            let busy = self.shown.panel.is_some() || self.shown.menu.is_some() || !matches!(self.grab, crate::input::Grab::None) || self.in_tray_menu();
            if !near && !busy {
                self.revealed = None;
            } else {
                self.after(Tick::Look, 400);
            }
        }
        self.covered = covered;
        // The settings stay open next to other windows, but not on top of a video.
        if !wins::screenshot_in_progress() && self.shown.panel.as_ref().is_some_and(|p| matches!(p.what, What::Settings(_)) && wins::fullscreen(front) == Some(p.monitor)) {
            self.close(false);
        }
        self.aside();
    }
    /// Show as much of the bar on each screen as is wanted there.
    pub fn aside(&mut self) {
        for n in 0..self.screens.len() {
            let id = self.screens[n].m.id;
            let full = self.off() || self.covered.contains(&id) || self.game && self.covered.is_empty();
            self.screens[n].keep_off(full);
            let s = &self.screens[n];
            let away = full || self.st.cfg.bar.hide == Hide::Always || self.reached.contains(&id);
            // It does not leave from under the pointer, except for something that is full screen.
            if away && !full && s.side == Side::Here && self.revealed.is_none() && self.near(s) {
                self.revealed = Some(id);
                self.after(Tick::Look, 400);
            }
            let s = &self.screens[n];
            let panel = self.shown.panel.as_ref().filter(|p| p.monitor == id).map(|p| in_the_middle(&p.what) || self.off() && p.what == What::Start);
            let cargo = self.shown.cargo.as_ref().is_some_and(|c| s.concerns(c)) || self.taking.as_ref().is_some_and(|t| s.touches(t.size, t.at));
            let menu = self.shown.menu.as_ref().is_some_and(|p| p.monitor == id);
            // A screenshot preview can float above the pill while the other islands stay hidden.
            let shot = panel.is_some() && self.panel() == Some(&What::Shot);
            // Nor does the pill, while it is pointed at.
            let pointed = s.side == Side::Pill && matches!(self.hover, Some((w, Slot::Bar(Island::Pill), _)) if w == s.input);
            let guarded = self.game && full;
            let side = Side::of(Scene {
                away,
                revealed: !full && self.revealed == Some(id),
                used: panel == Some(false) && !shot || panel.is_none() && menu,
                middle: panel == Some(true) || cargo || self.shown.picker.as_ref().is_some_and(|p| p.monitor == id),
                news: !guarded && (shot || self.st.pill_visible() && (pointed || self.news(full))),
            });
            if s.side != side {
                let from = self.along(&self.screens[n]);
                self.screens[n].step_aside(&self.st, self.motion, side, from);
                self.dirty |= topic::CLOCK;
            }
            if pointed {
                self.after(Tick::Look, 400);
            }
        }
    }
    /// Has the pill something to say that is worth coming out for? Over a video only the volume is.
    fn news(&self, full: bool) -> bool {
        let (st, now) = (&self.st, Instant::now());
        let secs = Duration::from_secs(st.cfg.alerts.seconds as u64);
        // A code is offered for longer than anyone wants the pill in the way.
        let code = st.code.as_ref().is_some_and(|c| c.until > now && (c.copied || c.until - now + secs > CODE));
        let shot = st.shot.is_some_and(|s| s.until > now);
        st.volume_until.is_some_and(|t| t > now) || !full && (shot || st.toast.as_ref().is_some_and(|t| t.until > now) || code)
    }
    /// Where the pointer is on the desktop. Automatic checks only pretend to have one.
    pub fn pointer(&self) -> (i32, i32) {
        if self.run.hands_off {
            self.last
        } else {
            util::cursor()
        }
    }
    /// How far the pointer is from the edge the bar is at, if it is on that screen.
    pub fn depth(&self, s: &Overlay) -> Option<i32> {
        let (x, y) = self.pointer();
        (util::monitor_at(x, y) == s.m.id).then(|| s.depth(x, y))
    }
    /// Where along the bar the pointer is, if it is on that screen.
    fn along(&self, s: &Overlay) -> Option<f32> {
        let (x, y) = self.pointer();
        (util::monitor_at(x, y) == s.m.id).then(|| s.along(x, y))
    }
    pub fn at_edge(&self, s: &Overlay) -> bool {
        self.depth(s).is_some_and(|d| (d as f32) <= (6.0 * s.scale).max(4.0))
    }
    fn near(&self, s: &Overlay) -> bool {
        self.depth(s).is_some_and(|d| (d as f32) < 80.0 * s.scale)
    }

    fn power(&mut self) -> bool {
        let before = self.st.battery;
        let b = power::battery();
        if b != before {
            self.st.battery = b;
            self.dirty |= topic::POWER;
        }
        power_source_changed(before, b)
    }
    fn refresh_power(&mut self) {
        let _ = self.to.power.send(power::Pick::Refresh);
        let _ = self.to.light.send(power::Cmd::Refresh);
    }
    /// Give the time since the last look to the app that was in front, unless nobody was there.
    fn screen_time(&mut self) {
        let now = util::now();
        let secs = now - self.used.1;
        self.used.1 = now;
        if self.visible && (1..=300).contains(&secs) && !util::idle_for(Duration::from_secs(180)) && !self.used.0.is_empty() {
            let id = self.used.0.clone();
            self.st.screen.add(self.st.today(), &id, secs);
            self.unsaved.screen = true;
            self.after(Tick::Save, 60_000);
            self.dirty |= topic::SCREEN;
        }
    }

    // Panels.

    pub fn panel(&self) -> Option<&What> {
        self.shown.panel.as_ref().map(|p| &p.what)
    }
    /// The screen to open something on when nobody said which.
    pub fn here(&self) -> isize {
        let (x, y) = util::cursor();
        let m = util::monitor_at(x, y);
        if self.screens.iter().any(|s| s.m.id == m) {
            m
        } else {
            self.st.monitor
        }
    }
    pub fn screen(&self, id: isize) -> Option<&Overlay> {
        self.screens.iter().find(|s| s.m.id == id)
    }

    /// What a panel belongs to that nobody clicked for.
    fn place_for(&self, what: &What, monitor: isize) -> Option<Rect> {
        let apart = crate::overlay::apart(&self.st, what);
        let island = match what {
            What::Widget(i) => *i,
            What::Weather | What::Quick(_) => Island::Status,
            What::Start if apart => Island::Apps,
            What::Windows(_) => Island::Apps,
            _ => Island::Pill,
        };
        let s = self.screen(monitor)?;
        if !apart || crate::overlay::panel_owner(what).is_none() {
            return s.island(island).or_else(|| s.island(Island::Pill)).or_else(|| s.bar.first().map(|b| b.1.rect));
        }
        // Keyboard shortcuts and deeper Quick settings pages use the same button as a click.
        let target = if matches!(what, What::Quick(_)) { &What::Quick(Quick::Main) } else { what };
        let bar = s.surface(Slot::Bar(island)).or_else(|| s.surface(Slot::Bar(Island::Pill))).or_else(|| s.bar.first().map(|b| &b.1))?;
        let button = bar.page.out.spots.iter().find(|b| matches!(&b.act, Act::Toggle(w) if w == target));
        Some(button.map_or(bar.rect, |b| b.r.offset(bar.rect.x, bar.rect.y)))
    }
    /// Open a panel. `from`: what it belongs to; found out when not given.
    pub fn open(&mut self, what: What, monitor: Option<isize>, from: Option<Rect>) {
        self.clear_tray_menu();
        self.close_menu();
        self.cancel(Tick::Unhover);
        // A screen that has just lost its bar cannot show anything.
        let monitor = monitor.filter(|m| self.screen(*m).is_some()).unwrap_or_else(|| match &self.shown.panel {
            Some(p) => p.monitor,
            None => self.here(),
        });
        let mut from = from.or_else(|| self.place_for(&what, monitor));
        // Start or another panel of the bar closes for it, and what it belongs to goes back to its place.
        if crate::overlay::grows_from(&self.st, &what).is_none() && self.shown.panel.as_ref().is_some_and(|p| p.monitor == monitor && crate::overlay::grows_from(&self.st, &p.what).is_some()) {
            let island = match &what {
                What::Widget(i) => Some(*i),
                What::Weather => Some(Island::Status),
                What::Windows(_) => Some(Island::Apps),
                _ => None,
            };
            if let (Some(r), Some(i), Some(s)) = (from.as_mut(), island, self.screen(monitor)) {
                let (dx, dy) = s.way_back(&self.st, i);
                (r.x, r.y) = (r.x + dx, r.y + dy);
            }
        }
        if self.game && matches!(what, What::Start | What::Switcher) {
            if let Some(screen) = self.screen(monitor) {
                screen.vanish(false);
            }
        }
        let fresh = self.panel() != Some(&what);
        if matches!(what, What::Settings(_)) {
            self.st.drafts.remove(&Field::Find);
        }
        let was = std::mem::take(&mut self.soft);
        self.clear_tray_menu();
        self.shown.panel = Some(Panel { what: what.clone(), monitor, from: from.unwrap_or(rect(0.0, 0.0, 0.0, 0.0)) });
        self.passing = None;
        self.shown.tip = None;
        self.st.monitor = monitor;
        self.focus = None;
        self.set_field(None);
        if fresh {
            self.switch_cursor = matches!(what, What::Switcher).then(|| self.pointer());
        }
        if fresh || was {
            self.prepare(&what);
        }
        self.dirty |= topic::VIEW;
        // A game can hold on to the pointer until it loses the keyboard.
        let switcher = what == What::Switcher;
        if !self.run.hands_off && (!switcher || self.game || wins::fullscreen(wins::foreground()).is_some()) {
            if let Some(h) = self.screen(monitor).map(|s| s.input) {
                let front = wins::foreground();
                if front != h {
                    if !self.screens.iter().any(|s| s.input == front) {
                        self.before = front;
                    }
                    win::focus(h);
                }
                if switcher && wins::foreground() == h {
                    self.switch_cursor = Some(self.pointer());
                }
            }
        }
    }
    /// Open by pointing: no keyboard, and it leaves with the pointer.
    pub fn open_soft(&mut self, what: What, monitor: isize, from: Rect) {
        self.shown.panel = Some(Panel { what, monitor, from });
        self.sort_top();
        self.shown.tip = None;
        self.soft = true;
        self.dirty |= topic::VIEW;
    }
    /// Have ready what a panel is going to show.
    fn prepare(&mut self, w: &What) {
        self.st.mixer = false;
        let watch = matches!(w, What::Quick(Quick::Sound));
        let _ = self.to.audio.send(audio::Cmd::Watch(watch));
        match w {
            What::Start => {
                self.st.start_folder = None;
                self.st.pin_drag = None;
                if self.st.cfg.search.files {
                    smooth_platform::files::warm();
                }
                self.st.drafts.insert(Field::Search, TextBox::default());
                (self.st.results, self.st.selected) = (vec![], 0);
                self.set_field(Some(Field::Search));
                self.refresh_apps();
                // Also those further down, so that they are there before anyone gets to them.
                for a in &self.st.apps {
                    self.st.icon(&a.id);
                }
                if self.st.cfg.search.recent {
                    jobs::recent(&self.link);
                }
            }
            What::Find => {
                if self.st.cfg.search.files {
                    smooth_platform::files::warm();
                }
                self.st.drafts.insert(Field::Search, TextBox::default());
                (self.st.results, self.st.selected) = (vec![], 0);
                self.set_field(Some(Field::Search));
                self.refresh_apps();
            }
            What::Clips => self.open_clips(),
            What::Home => {
                self.st.day = self.st.today();
                self.st.now = util::local_now();
            }
            What::Quick(q) => {
                let _ = self.to.power.send(power::Pick::Refresh);
                let _ = self.to.light.send(power::Cmd::Refresh);
                match q {
                    Quick::Wifi | Quick::Bluetooth => {
                        self.forget_password();
                        self.after(Tick::Rescan, 0);
                    }
                    Quick::Main => {
                        let _ = self.to.net.send(net::Cmd::Refresh);
                    }
                    _ => {}
                }
            }
            What::Update if self.st.update.release.is_none() => self.look_for_update(),
            What::Widget(Island::Ai) => self.after(Tick::Limits, 0),
            What::Widget(Island::Wallpaper) => jobs::wallpapers(&self.link),
            What::Widget(Island::ScreenTime) => {
                self.st.screen_day = 0;
                self.screen_time();
            }
            What::Widget(Island::Memory | Island::Cpu | Island::Disk | Island::Network) => {
                // The last list is better than an empty panel while the new one is measured.
                self.sort_top();
                self.later(Tick::Stats, 0);
            }
            What::Settings(_) => {
                let c = &self.st.cfg;
                for (f, t) in [(Field::Name, &c.general.name), (Field::ClockFormat, &c.general.clock_format), (Field::Font, &c.look.font), (Field::Github, &c.feeds.github)] {
                    self.st.drafts.insert(f, TextBox::new(t));
                }
                self.st.autostart = crate::install::autostart();
                self.st.claude_ready = crate::install::claude_ready();
            }
            _ => {}
        }
    }
    /// Which list of programs is open: by memory, or by load.
    fn top_shown(&self) -> Option<bool> {
        match self.shown.panel.as_ref().map(|p| &p.what) {
            Some(What::Widget(Island::Memory)) => Some(true),
            Some(What::Widget(Island::Cpu)) => Some(false),
            _ => None,
        }
    }
    fn sort_top(&mut self) {
        match self.top_shown() {
            Some(false) => self.st.top.sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then(b.memory.cmp(&a.memory))),
            _ => self.st.top.sort_by_key(|p| std::cmp::Reverse(p.memory)),
        }
    }
    /// Close what is open. `back`: return the keyboard to whoever had it.
    pub fn close(&mut self, back: bool) {
        self.clear_tray_menu();
        self.close_menu();
        self.peek(None);
        self.recorded(None);
        self.shown.tip = None;
        let Some(p) = self.shown.panel.take() else { return };
        if p.what == What::Switcher {
            self.clear_switch();
        }
        self.commit_field();
        self.set_field(None);
        self.st.start_folder = None;
        self.forget_password();
        if matches!(p.what, What::Welcome(_)) && !self.st.cfg.general.welcomed {
            self.set(|c| c.general.welcomed = true);
        }
        let _ = self.to.audio.send(audio::Cmd::Watch(false));
        self.focus = None;
        self.soft = false;
        self.switch_cursor = None;
        self.dirty |= topic::VIEW;
        self.later(Tick::Trim, 5000);
        let mine = wins::foreground();
        if back && self.screens.iter().any(|s| s.input == mine) {
            // The window that was in front may be the one that was just closed, or there was none.
            let next = Some(self.before).filter(|w| wins::exists(*w)).or_else(|| self.st.wins.iter().find(|w| !w.minimized && wins::exists(w.hwnd)).map(|w| w.hwnd));
            match next {
                Some(w) if self.before != 0 => wins::activate(w),
                _ => win::give_back(),
            }
        }
        self.before = 0;
        if self.game {
            if let Some(screen) = self.screen(p.monitor) {
                screen.vanish(true);
            }
        }
    }
    pub fn forget_password(&mut self) {
        self.st.wifi_ask = None;
        self.st.drafts.remove(&Field::WifiPassword);
    }
    pub fn close_menu(&mut self) {
        if self.shown.menu.take().is_some() {
            self.focus = None;
            self.dirty |= topic::VIEW;
        }
    }
    pub fn open_menu(&mut self, what: What, monitor: isize, x: f32, y: f32) {
        self.clear_tray_menu();
        self.shown.tip = None;
        self.cancel(Tick::Tip);
        self.focus = None;
        self.shown.menu = Some(Panel { what, monitor, from: rect(x, y, 0.0, 0.0) });
        self.dirty |= topic::VIEW;
        if !self.run.hands_off {
            if let Some(h) = self.screen(monitor).map(|s| s.input) {
                if wins::foreground() != h {
                    self.before = wins::foreground();
                    win::focus(h);
                }
            }
        }
    }
    /// Whether this is already open, in any of its variants.
    pub fn is_open(&self, w: &What, monitor: isize) -> bool {
        self.shown.panel.as_ref().is_some_and(|p| p.monitor == monitor && (p.what == *w || matches!((&p.what, w), (What::Quick(_), What::Quick(_)))))
    }

    // Things that happen to the user.

    fn notes(&mut self, e: notify::Event) {
        if self.to.notes.is_none() {
            // Read before they were switched off.
            return;
        }
        match e {
            notify::Event::Denied => self.st.notes_denied = true,
            notify::Event::All(v, new) => {
                self.st.notes_denied = false;
                self.st.notes = v;
                // Pictures of people go when their messages do.
                let notes = &self.st.notes;
                self.st.icons.borrow_mut().retain(|k, _| k.strip_prefix(FACE).is_none_or(|p| notes.iter().any(|n| n.face.as_ref().is_some_and(|f| f.path == p))));
                let fresh: Vec<_> = self.st.notes.iter().filter(|n| new.contains(&n.id) && !self.st.cfg.alerts.muted.contains(&n.aumid)).cloned().collect();
                for n in fresh.into_iter().rev() {
                    self.toast(n);
                }
            }
        }
        self.dirty |= topic::NOTES;
    }
    pub fn quiet(&self) -> bool {
        self.st.cfg.alerts.do_not_disturb || self.st.timer.as_ref().is_some_and(|t| t.focus && t.paused.is_none())
    }
    /// Let the pill say something.
    pub fn toast(&mut self, n: notify::Note) {
        // The same thing said twice: by a program and by the phone, or by its tray icon as well.
        let text = format!("{}\n{}", n.title, n.body);
        let again = self.said.0 == text && self.said.1.elapsed() < Duration::from_secs(4);
        self.said = (text, Instant::now());
        if again || self.told_by_shot(&n.aumid) {
            return;
        }
        // The agents of T3 Code are told about by `agents`, which knows the thread.
        if self.st.cfg.alerts.agents != Agents::Off && self.st.t3().is_some_and(|a| a.id == self.st.sender(&n)) {
            return;
        }
        let secs = Duration::from_secs(self.st.cfg.alerts.seconds as u64);
        if self.st.cfg.alerts.codes {
            if let Some(d) = smooth_core::codes::find(&format!("{}\n{}", n.title, n.body)) {
                let from = if n.title.is_empty() { n.app.clone() } else { n.title.clone() };
                self.keep(StashKind::Code { code: d.clone(), from: from.clone() });
                self.st.code = Some(Code { digits: d, from, copied: false, until: Instant::now() + CODE });
                self.dirty |= topic::PILL;
                return;
            }
        }
        if self.st.cfg.alerts.in_pill && !self.quiet() && !n.quiet {
            self.st.toast = Some(Toast { note: n, until: Instant::now() + secs, to: To::Sender });
            self.dirty |= topic::NOTES;
        }
    }
    /// A message of our own.
    pub fn say(&mut self, title: &str, body: &str) {
        let n = notify::Note { id: 0, app: smooth_core::APP.into(), aumid: String::new(), title: title.into(), body: body.into(), at: util::now(), face: None, quiet: false };
        self.st.toast = Some(Toast { note: n, until: Instant::now() + Duration::from_secs(self.st.cfg.alerts.seconds as u64), to: To::Sender });
        crate::uia::announce(self, &format!("{title} {body}"));
        self.dirty |= topic::NOTES;
    }
    /// Whether the tray icons are shown in a panel, which has the keyboard. On the bar they leave it where it is.
    fn tray_in_panel(&self) -> bool {
        self.panel() == Some(&What::Quick(Quick::Main))
    }
    /// A tray app can only take focus for its menu if the foreground app grants it. Until the menu is gone the bar stays
    /// below it.
    pub fn begin_tray_menu(&mut self, input: isize, window: isize, pid: u32) {
        if pid == 0 || self.run.hands_off {
            return;
        }
        let panel = self.tray_in_panel();
        if panel && wins::foreground() != input {
            win::focus(input);
        }
        self.tray_menu = Some(TrayMenu { window, pid, input, focus: MenuFocus::Waiting });
        // On the bar nothing waits to be closed, so a slow program may take its time.
        self.later(Tick::TrayMenu, if panel { 500 } else { 3000 });
    }

    pub fn resume_tray_input(&mut self, input: isize) {
        if !self.run.hands_off && self.tray_in_panel() && self.tray_menu.as_ref().is_some_and(|menu| menu.input == input) && wins::foreground() != input {
            win::focus(input);
        }
    }

    /// Is the menu of a tray icon open, or about to be? The bar does not leave from under it.
    fn in_tray_menu(&self) -> bool {
        self.tray_menu.as_ref().is_some_and(|m| matches!(m.focus, MenuFocus::Waiting) || wins::menu_of(m.pid, |h| self.st.wins.iter().any(|w| w.hwnd == h)))
    }
    fn clear_tray_menu(&mut self) {
        self.tray_menu = None;
        self.cancel(Tick::TrayMenu);
    }

    fn tray_foreground(&mut self, settled: bool) {
        let Some(menu) = &mut self.tray_menu else { return };
        let front = wins::foreground();
        let foreground = if front == menu.input {
            Foreground::Panel
        } else if wins::pid(front) == menu.pid {
            Foreground::Owner
        } else {
            Foreground::Elsewhere
        };
        match menu.focus.change(foreground, settled, self.st.tray.iter().any(|i| i.hwnd == menu.window)) {
            tray_menu::Action::KeepWaiting => {}
            tray_menu::Action::TrackOwner => {
                menu.focus = MenuFocus::App;
                self.cancel(Tick::TrayMenu);
            }
            tray_menu::Action::WaitForExit => self.later(Tick::TrayMenu, 120),
            tray_menu::Action::Clear => self.clear_tray_menu(),
            tray_menu::Action::Close => self.close(false),
            tray_menu::Action::Restore => {
                let input = menu.input;
                self.clear_tray_menu();
                if self.tray_in_panel() {
                    win::focus(input);
                }
            }
        }
    }

    fn tray(&mut self, e: tray::Event) {
        match e {
            tray::Event::Icons(v) => {
                let mut icons = self.st.icons.borrow_mut();
                for i in v.len()..self.st.tray.len() {
                    icons.remove(&format!("tray:{i}"));
                }
                // Some programs animate their icon: only that one is made again.
                let same = |a: &tray::Icon, b: &tray::Icon| match (&a.image, &b.image) {
                    (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                    (a, b) => a.is_none() && b.is_none(),
                };
                for (i, t) in v.iter().enumerate() {
                    let key = format!("tray:{i}");
                    if !icons.contains_key(&key) || !self.st.tray.get(i).is_some_and(|o| same(o, t)) {
                        icons.insert(key, t.image.as_ref().map(|p| Bitmap::new(p.w, p.h, p.bgra.clone())));
                    }
                }
                drop(icons);
                // Out of sight it can change without anything being painted.
                let seen = |t: &tray::Icon| self.shown.panel.is_some() || self.shown.tip.is_some() || self.st.cfg.bar.all_tray_icons || self.st.cfg.bar.tray_pins.contains(&t.pin_key);
                let news = v.len() != self.st.tray.len() || v.iter().zip(&self.st.tray).any(|(a, b)| a != b && (seen(a) || a.available() != b.available() || a.pin_key != b.pin_key));
                self.st.tray = v;
                if news {
                    self.dirty |= topic::TRAY;
                }
            }
            tray::Event::Balloon { hwnd, title, body } => {
                let exe = self.st.tray.iter().find(|i| i.hwnd == hwnd).and_then(|i| util::process_path(tray::owner_pid(i))).unwrap_or_default();
                let id = self.st.apps.iter().find(|a| a.target.eq_ignore_ascii_case(&exe)).map_or(exe, |a| a.id.clone());
                if !self.st.cfg.alerts.muted.contains(&id) {
                    let app = self.st.app_name(&id);
                    self.toast(notify::Note { id: 0, app, aumid: id, title, body, at: util::now(), face: None, quiet: false });
                }
            }
        }
    }
    /// Say when a limit is nearly used up, and when it is back.
    fn limits(&mut self) {
        let now = util::now();
        let seats = usage::seats(&self.st.cfg.ai, &self.st.accounts);
        let mut news = vec![];
        for (p, seat) in self.st.accounts.iter().zip(seats) {
            for w in &p.windows {
                let is = w.current(now);
                let was = self.used_up.insert((p.id.clone(), w.label.clone(), w.length), is.used);
                if let Some(t) = was.and_then(|was| usage::turn(was, is.used)).filter(|_| seat != Seat::Hidden) {
                    news.push((p.name.clone(), t, is));
                }
            }
        }
        if self.st.cfg.ai.warn && !self.quiet() {
            for (name, t, w) in news {
                let what = crate::views::widgets::window_name(&w);
                let limit = |used| crate::views::bar::limit(&self.st.cfg.ai, used);
                match t {
                    Turn::NearlyOut if w.resets_at > now => self.say(
                        &format!("{name}: {}", tr("limit nearly used up")),
                        &format!("{what}: {}, {}", limit(w.used), tr("resets in {}").replace("{}", &smooth_core::i18n::span(w.resets_at - now))),
                    ),
                    Turn::NearlyOut => self.say(&format!("{name}: {}", tr("limit nearly used up")), &format!("{what}: {}", limit(w.used))),
                    Turn::Fresh => self.say(&format!("{name}: {}", tr("limit is back")), &what),
                }
            }
        }
    }
    /// Agents have moved on. What matters most is told, unless the user is looking at T3 Code anyway.
    fn agents(&mut self, now: Option<Vec<Agent>>) {
        let was = std::mem::replace(&mut self.st.agents, now);
        self.dirty |= topic::APPS | topic::PILL;
        let (Some(was), Some(now)) = (was, &self.st.agents) else { return };
        let mut news = smooth_core::agents::news(&was, now);
        news.retain(|a| a.phase.wanted(self.st.cfg.alerts.agents));
        let Some(a) = news.into_iter().max_by_key(|a| (a.phase.waits(), a.phase == Phase::Failed)).cloned() else { return };
        let app = self.st.t3().map_or(String::new(), |a| a.id.clone());
        let looking = !app.is_empty() && self.st.owner.get(&self.st.active) == Some(&app);
        if looking || self.quiet() {
            return;
        }
        let body = [crate::views::bar::doing(a.phase), a.project.as_str()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" · ");
        self.say(&a.title, &body);
        if let Some(t) = &mut self.st.toast {
            (t.note.app, t.note.aumid, t.to) = ("T3 Code".into(), app, To::Thread(a.id));
        }
    }
    fn timer_done(&mut self) {
        let Some(t) = self.st.timer.take() else { return };
        win::sound("complete");
        let len = smooth_core::i18n::exact(t.total);
        self.say(if t.focus { tr("Focus is over") } else { tr("Time is up") }, &len);
        self.dirty |= topic::TIMER;
    }

    // New versions.

    /// The first moments of this copy. If it is an update, or one that had to be taken back, that is worth a word.
    fn arrived(&mut self) {
        let kept = file("timer.json");
        if kept.exists() {
            let t: KeptTimer = store::load(&kept);
            let _ = std::fs::remove_file(kept);
            if let Some(ms) = t.now(util::now()) {
                let left = Duration::from_millis(ms as u64);
                self.st.timer = Some(Timer { total: t.total, ends: Instant::now() + left, paused: t.paused.then_some(left), focus: t.focus });
            }
        }
        let was = self.memory.clone();
        let own = Version::own();
        let news = self.memory.begin(own);
        if self.memory != was {
            crate::install::refresh();
            let _ = store::save(&crate::update::memory_file(), &self.memory);
        }
        // Whoever has just updated may ask at once what is new. Otherwise there is no hurry, and maybe no network yet.
        self.after(Tick::Update, if news == Some(News::Updated) { 1000 } else { 40_000 });
        // By then the old copy has seen that this one is well.
        self.after(Tick::Clean, 40_000);
        let own = own.to_string();
        match news {
            Some(News::Updated) => self.say_update(&tr("Smooth is now {}").replace("{}", &own), tr("Click to see what is new")),
            Some(News::Failed(v)) => self.say_update(&tr("Smooth {} did not start").replace("{}", &v), &tr("So this is {} again").replace("{}", &own)),
            None => {}
        }
    }
    /// A word about a version; a click on it shows more.
    fn say_update(&mut self, title: &str, body: &str) {
        self.say(title, body);
        if let Some(t) = &mut self.st.toast {
            t.to = To::Update;
            t.until += Duration::from_secs(6);
        }
    }
    /// GNOME Shell still runs the extension of another version. That is among the notifications already, but GNOME's own
    /// are put away at this moment, so nobody has seen it come.
    fn unfinished(&mut self, text: &str) {
        match &mut self.st.toast {
            Some(t) if t.to == To::Update => t.note.body = text.into(),
            _ => self.say_update(smooth_core::APP, text),
        }
    }
    pub fn look_for_update(&mut self) {
        if !self.st.update.busy() {
            self.st.update.stage = Stage::Looking;
            self.dirty |= topic::UPDATE;
            crate::update::look(&self.link);
        }
    }
    fn newest(&mut self, a: Answer) {
        let u = &mut self.st.update;
        if u.busy() {
            return;
        }
        let asked = u.stage == Stage::Looking;
        u.stage = Stage::Rest;
        match a {
            Answer::Newest(r) => (u.release, u.looked) = (Some(r), Some(util::local_now())),
            Answer::Nothing => u.looked = Some(util::local_now()),
            Answer::Silence => {
                if asked {
                    u.stage = Stage::Failed(tr("GitHub does not answer").into());
                }
                self.later(Tick::Update, 30 * 60_000);
            }
        }
        self.dirty |= topic::UPDATE;
        // Told once for each version, and not while somebody wants quiet. A later look tells it then.
        let Some(v) = self.st.update.newer().map(|r| r.version) else { return };
        let looking = asked || matches!(self.panel(), Some(What::Update));
        if (looking || !self.quiet() && !self.game) && self.memory.tell(v) {
            let _ = store::save(&crate::update::memory_file(), &self.memory);
            if looking {
                return;
            }
            self.say_update(&tr("Smooth {} is here").replace("{}", &v.to_string()), tr("Click to see what is new"));
        }
    }
    /// A timer goes on in the next copy.
    fn keep_timer(&self) {
        if let Some(t) = &self.st.timer {
            let t = KeptTimer { total: t.total, left: t.left().as_millis() as i64, at: util::now(), paused: t.paused.is_some(), focus: t.focus };
            let _ = store::save(&file("timer.json"), &t);
        }
    }

    // Settings and files.

    pub(crate) fn set_tint(&mut self, tint: f32) {
        let tint = tint.clamp(0.3, 0.95);
        if (self.st.cfg.look.tint - tint).abs() < 0.0001 {
            return;
        }
        self.st.cfg.look.tint = tint;
        self.st.pal = Palette::new(self.st.pal.dark, self.st.pal.accent, tint);
        self.unsaved.config = true;
        self.after(Tick::Save, 400);
        let mut refresh = false;
        for screen in &mut self.screens {
            refresh |= screen.retint(&self.st, self.motion).is_err();
        }
        if refresh {
            self.after(Tick::Restyle, 25);
        }
    }

    /// Change the settings and do whatever follows from the change.
    pub fn set(&mut self, f: impl FnOnce(&mut Config)) {
        let was = self.st.cfg.clone();
        f(&mut self.st.cfg);
        self.st.cfg.repair();
        if self.st.cfg.bar.locked && !was.bar.locked {
            // Locked, they stay exactly where they are.
            for s in &self.screens {
                if let Some(x) = s.pill() {
                    self.st.cfg.bar.locked_at.insert(s.m.place(), x);
                }
            }
            self.hold();
        }
        if was.bar.edge.upright() != self.st.cfg.bar.edge.upright() {
            // Those are places on a bar of another length.
            self.st.cfg.bar.locked_at.clear();
            self.hold();
        }
        let now = self.st.cfg.clone();
        if was == now {
            return;
        }
        self.unsaved.config = true;
        self.after(Tick::Save, 400);
        if was.look != now.look || was.general.language != now.general.language {
            if was.look.font != now.look.font {
                self.gfx.shared.set_family(&now.look.font);
            }
            // The windows of the parts read the settings themselves.
            if was.look.theme != now.look.theme || was.look.corners != now.look.corners || was.general.language != now.general.language {
                self.save();
            }
            self.look();
            if was.look.glass != now.look.glass {
                self.wallpaper();
            }
            self.after(Tick::Restyle, 25);
        }
        if was.general.size != now.general.size || was.bar.edge != now.bar.edge || was.bar.all_screens != now.bar.all_screens {
            let open = self.shown.panel.clone();
            self.start_over();
            // Stay in the settings while trying things out.
            if let Some(p) = open {
                self.open(p.what, Some(p.monitor), None);
            }
        }
        let g = |c: &Config| {
            let g = &c.general;
            (
                (g.own_files, g.own_tasks, (g.settings_key, g.settings_chord, g.find_chord, g.clips_chord, g.snip_chord)),
                g.find_key,
                (c.bar.show, g.replace_taskbar, c.look.dress),
                g.win_key,
                g.alt_tab,
                g.media_keys,
                g.clips_key && c.feeds.clipboard,
                c.home.notifications,
                c.bar.reserve_space,
                c.bar.hide,
            )
        };
        if g(&was) != g(&now) {
            self.take_over();
            self.look_around();
        } else if was.bar.work_area_gap != now.bar.work_area_gap || was.bar.gap_around != now.bar.gap_around || was.bar.edge_gap != now.bar.edge_gap {
            self.reserve();
        }
        if was.bar.layout != now.bar.layout {
            self.take_keys();
            self.layout();
        }
        if !now.alerts.shots || !now.feeds.clipboard {
            self.drop_shot();
        }
        if was.weather.town != now.weather.town {
            self.st.weather = None;
            self.st.towns.clear();
            self.later(Tick::Weather, 0);
        }
        if was.feeds.calendars != now.feeds.calendars {
            self.st.events.clear();
            self.later(Tick::Calendars, 0);
        }
        if now.reads_notifications() != self.to.notes.is_some() {
            self.to.notes = now.reads_notifications().then(|| notify::start(self.link.post(Msg::Notes)));
            notify::banners(!now.alerts.in_pill);
            self.st.notes.clear();
            self.st.notes_denied = false;
        }
        if was.alerts.in_pill != now.alerts.in_pill {
            notify::banners(!now.alerts.in_pill);
        }
        if was.alerts.agents != now.alerts.agents {
            self.after(Tick::Agents, 0);
        }
        if was.ai != now.ai {
            self.after(Tick::Limits, 0);
        }
        if now.general.updates && !was.general.updates {
            self.look_for_update();
        }
        if was.feeds.github != now.feeds.github {
            self.st.github.clear();
            self.later(Tick::Github, 0);
        }
        if was.bar.pins != now.bar.pins || was.bar.hidden_apps != now.bar.hidden_apps {
            self.windows();
        }
        if was.bar.pins != now.bar.pins || was.bar.start_pins != now.bar.start_pins {
            crate::search::pins_changed(&mut self.st);
        }
        if (was.bar.order != now.bar.order || was.bar.disk != now.bar.disk) && now.bar.order.contains(&Island::Disk) {
            self.later(Tick::Stats, 0);
        }
        if (was.home.players, &was.home.player) != (now.home.players, &now.home.player) {
            *media::FIRST.lock().unwrap() = if now.home.players { now.home.player.clone() } else { Default::default() };
            let _ = self.to.media.send(media::Cmd::First);
        }
        if was.bar.icons != now.bar.icons || was.bar.magnify != now.bar.magnify || was.bar.icon_size != now.bar.icon_size {
            self.after(Tick::Restyle, 0);
        }
        self.dirty = topic::ALL;
    }

    pub fn save(&mut self) {
        let u = std::mem::take(&mut self.unsaved);
        let st = &self.st;
        let mut ok = true;
        if u.config {
            ok &= st.cfg.save(&file("config.toml")).is_ok();
        }
        if u.todos {
            ok &= store::save(&file("todos.json"), &st.todos).is_ok();
        }
        if u.own {
            ok &= store::save(&file("events.json"), &st.own).is_ok();
        }
        if u.stash {
            ok &= store::save(&file("stash.json"), &st.stash).is_ok();
        }
        if u.screen {
            ok &= store::save(&file("screen.json"), &st.screen).is_ok();
        }
        if !ok {
            // The disk may be full or busy; what is not written yet is not forgotten.
            self.unsaved = u;
            self.later(Tick::Save, 30_000);
        }
    }

    pub fn quit(&mut self) {
        self.quit = true;
    }
    fn leave(&mut self) {
        self.screen_time();
        self.save();
        audio::stop_listening();
        keys::stop();
        tray::stop();
        self.screens.clear();
        if !self.run.trial {
            taskbar::give_back(Duration::from_secs(2));
        }
    }

    // For the parts of the program that live in other files.

    pub fn link_host(&self) -> isize {
        self.host
    }
    /// Whose keyboard it was before a panel took it, or 0.
    pub fn before(&self) -> isize {
        self.before
    }
}

/// Whether Smooth should step aside for a game.
/// While already stepped aside, keep hands off as long as something of GNOME itself (the overview, a
/// search) holds foreground focus so a second `Super` press closes it instead of opening Smooth's
/// bar and Start menu underneath it.
fn step_aside_game(enabled: bool, was_game: bool, covered: bool, front_is_game: bool, front_is_shell_overlay: bool) -> bool {
    enabled && (covered && front_is_game || was_game && front_is_shell_overlay)
}

/// Start the interface and stay in it until the end. With a number: start another copy, GNOME has lost sight of this
/// one, and `Run::short` is that for it.
pub fn start(run: Run) -> Result<Option<u32>> {
    win::register();
    let host = win::host()?;
    let who = serde_json::json!({ "home": util::data_dir(), "trial": run.trial });
    let mut hello = bridge::connect(who.clone());
    if let Some(e) = hello.is_err().then(crate::install::obstacle).flatten() {
        return Err(e);
    }
    // After signing in GNOME may still be busy with its extensions.
    if hello.is_err()
        && !wait_for(Some(PATIENCE), || {
            hello = bridge::connect(who.clone());
            hello.is_ok()
        })
    {
        // Either somebody wants us to end, or there is nobody to talk to.
        return if !ASKED.load(Relaxed) { Err(crate::install::absent()) } else { Ok(None) };
    }
    let unfinished = crate::install::outdated(&hello?);
    if let Some(text) = unfinished {
        crate::install::failed(&Error::new(text));
    }
    let since = Instant::now();
    let mut a = App::new(run, host)?;
    if let Some(text) = unfinished {
        a.unfinished(text);
    }
    a.main_loop();
    let again = a.again;
    drop(a);
    let short = if since.elapsed() < SHORT { run.short + 1 } else { 0 };
    if again && short > CIRCLES {
        return Err(Error::new(tr("GNOME has ended the connection right away")));
    }
    if again && !run.trial {
        // That may take for ever: somebody has switched the extension off. Until then folders are none of our business.
        crate::instead::ended();
    }
    // Whoever comes next has to find somebody to talk to. An open door is not enough: it may be about to close.
    Ok((again && wait_for(None, || bridge::connect(who.clone()).is_ok())).then_some(short))
}
/// Somebody wanted us to end before we had begun.
static ASKED: AtomicBool = AtomicBool::new(false);
/// Whoever loses GNOME sooner than this may have something wrong with it. Or somebody goes through the list of
/// extensions: each time one is switched off, GNOME takes away those that came after it for a moment.
const SHORT: Duration = Duration::from_secs(10);
/// So often in a row it is worth starting again all the same. After that we would go round in circles.
const CIRCLES: u32 = 5;
/// How long GNOME may take to let us in.
const PATIENCE: Duration = Duration::from_secs(15);

/// Ask twice a second until it is so. `false` when the time is over, when GNOME has ended, or when somebody wants us
/// to end.
fn wait_for(time: Option<Duration>, mut so: impl FnMut() -> bool) -> bool {
    let since = Instant::now();
    while gnome() && time.is_none_or(|t| since.elapsed() < t) {
        if so() {
            return true;
        }
        let until = Instant::now() + Duration::from_millis(500);
        while Instant::now() < until {
            win::wait(until);
            while let Some(e) = win::next() {
                if e == Ev::Call(Call::Quit) {
                    ASKED.store(true, Relaxed);
                    return false;
                }
            }
        }
    }
    false
}
/// Whether GNOME Shell runs in this session.
pub fn gnome() -> bool {
    use gio::prelude::*;
    let ask = || {
        let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).ok()?;
        let name = Some(&("org.gnome.Shell",).to_variant()).cloned();
        let dbus = "org.freedesktop.DBus";
        let r = bus.call_sync(Some(dbus), "/org/freedesktop/DBus", dbus, "NameHasOwner", name.as_ref(), None, gio::DBusCallFlags::NONE, 2000, gio::Cancellable::NONE);
        r.ok()?.try_child_value(0)?.get::<bool>()
    };
    ask().unwrap_or(false)
}

/// The player the system tells of, shown or not.
#[derive(Default)]
struct Heard {
    track: Option<os::media::Track>,
    stay: Stay,
    /// The last window of each player.
    windows: HashMap<String, isize>,
    /// The hidden one another was already looked for.
    passed: String,
}
/// Whether a player stays in sight. Closing the window of a film ends it; music that goes on without a window
/// was sent to the background, and may be paused there.
#[derive(Default)]
struct Stay {
    app: String,
    alone: Option<Instant>,
    kept: bool,
}
impl Stay {
    fn shown(&mut self, app: &str, playing: bool, open: bool, now: Instant) -> bool {
        if self.app != app {
            *self = Stay { app: app.into(), ..Stay::default() };
        }
        if open {
            (self.alone, self.kept) = (None, false);
        } else if playing {
            self.alone.get_or_insert(now);
        } else if let Some(t) = self.alone.take() {
            // Players take a moment to fall silent after their window is gone.
            self.kept |= now.duration_since(t) > Duration::from_secs(5);
        }
        open || playing || self.kept
    }
}

fn active_levels(listening: bool, playing: bool, incoming: os::audio::Levels) -> Option<os::audio::Levels> {
    (listening && playing).then_some(incoming)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_player_goes_with_its_window() {
        let (t, s) = (Instant::now(), Duration::from_secs(1));
        let mut a = Stay::default();
        assert!(a.shown("film", true, true, t) && a.shown("film", false, true, t));
        // Closed while paused, and closed while playing.
        assert!(!a.shown("film", false, false, t));
        assert!(a.shown("film", true, true, t) && a.shown("film", true, false, t) && !a.shown("film", false, false, t + s));
        // Music in the background can be paused and played on.
        assert!(a.shown("music", true, false, t) && a.shown("music", false, false, t + s * 60) && a.shown("music", false, false, t + s * 90));
        assert!(a.shown("music", true, false, t + s * 91) && a.shown("music", false, false, t + s * 92));
        assert!(a.shown("music", false, true, t) && !a.shown("music", false, false, t));
    }
    #[test]
    fn step_aside_survives_native_start_menu_until_focus_leaves() {
        // Enter game mode when a fullscreen game covers a screen.
        assert!(step_aside_game(true, false, true, true, false));
        // Native Start opens over a borderless fullscreen game (still covered) -> stay stepped aside.
        assert!(step_aside_game(true, true, true, false, true));
        // Native Start opens after an exclusive fullscreen game minimizes (not covered) -> stay stepped aside.
        assert!(step_aside_game(true, true, false, false, true));
        // Focus leaves native Start for the desktop or a regular app -> exit game mode.
        assert!(!step_aside_game(true, true, false, false, false));
        assert!(!step_aside_game(true, true, true, false, false));
        // Native Start opened outside a game (or over a non-game fullscreen video) -> never enter game mode.
        assert!(!step_aside_game(true, false, false, false, true));
        assert!(!step_aside_game(true, false, true, false, true));
        // Disabling the setting exits game mode immediately even while native Start is open.
        assert!(!step_aside_game(false, true, true, true, false));
        assert!(!step_aside_game(false, true, true, false, true));
    }
    #[test]
    fn stale_levels_after_pause_are_ignored() {
        let live = [[0.1, 0.2, 0.3, 0.4, 0.5]; 2];
        assert_eq!(active_levels(true, true, live), Some(live));
        assert_eq!(active_levels(false, false, live), None);
        assert_eq!(active_levels(true, false, live), None);
        assert_eq!(active_levels(false, true, live), None);
    }
    fn bat(percent: u8, charging: bool, plugged: bool, saver: bool, minutes: Option<u32>) -> power::Battery {
        power::Battery { percent, charging, plugged, saver, minutes }
    }

    #[test]
    fn power_source_changed_tracks_ac_saver_and_presence() {
        let dc = Some(bat(80, false, false, false, Some(240)));
        let ac = Some(bat(80, false, true, false, Some(240)));
        assert!(power_source_changed(dc, ac));
        assert!(power_source_changed(ac, dc));

        let dc_saver = Some(bat(80, false, false, true, Some(240)));
        assert!(power_source_changed(dc, dc_saver));
        assert!(power_source_changed(dc_saver, dc));

        assert!(power_source_changed(None, dc));
        assert!(power_source_changed(dc, None));
    }

    #[test]
    fn power_source_changed_ignores_level_charging_or_none() {
        let base = Some(bat(80, false, false, false, Some(240)));
        assert!(!power_source_changed(base, Some(bat(79, false, false, false, Some(240)))));
        assert!(!power_source_changed(base, Some(bat(80, false, false, false, Some(230)))));
        assert!(!power_source_changed(base, Some(bat(80, true, false, false, Some(240)))));
        assert!(!power_source_changed(base, Some(bat(81, true, false, false, None))));
        assert!(!power_source_changed(None, None));
    }
}
