//! Volume, outputs, per-app volume, and the live levels behind the music animation.
//!
//! PipeWire speaks the language of PulseAudio, so this works with either.
use crate::util::process_path;
use crate::Post;
use gio::prelude::*;
use libpulse_binding as pulse;
use pulse::callbacks::ListResult;
use pulse::channelmap::Map;
use pulse::context::introspect::{CardInfo, SinkInfo, SinkInputInfo};
use pulse::context::{ext_stream_restore, subscribe::InterestMaskSet as About, Context, FlagSet, State};
use pulse::def::{BufferAttr, PortAvailable, SinkState};
use pulse::mainloop::threaded::Mainloop;
use pulse::proplist::{Proplist, UpdateMode};
use pulse::sample::{Format, Spec};
use pulse::stream::{self, PeekResult, Stream};
use pulse::volume::{ChannelVolumes, Volume};
use std::collections::HashMap;
use std::ffi::{c_char, CStr};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub headphones: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    /// App id, or the path of a program that belongs to no app, or empty for system sounds.
    pub exe: String,
    pub volume: f32,
    pub muted: bool,
    pub playing: bool,
}
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Sound {
    pub volume: f32,
    pub muted: bool,
    /// Id of the output in use; empty when there is none.
    pub device: String,
    pub devices: Vec<Device>,
    pub sessions: Vec<Session>,
}
#[derive(Clone, Debug)]
pub enum Cmd {
    Refresh,
    Volume(f32),
    /// Change by hundredths.
    Step(i32),
    ToggleMute,
    Device(String),
    Session(String, f32),
    SessionMute(String, bool),
    /// Keep the per-app list fresh; only while someone is looking at it.
    Watch(bool),
}

/// What a program says about itself.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct Who {
    /// What the sandbox says it is, which counts more than its own word.
    pub sandbox: String,
    pub id: String,
    /// The name of its file.
    pub program: String,
    pub icon: String,
    pub pid: u32,
}
impl Who {
    fn new(p: &Proplist) -> Who {
        let s = |k| p.get_str(k).unwrap_or_default();
        let number = |k| p.get_str(k).and_then(|n| n.parse().ok());
        Who {
            sandbox: s("pipewire.access.portal.app_id"),
            id: s("application.id"),
            program: s("application.process.binary"),
            icon: s("application.icon_name"),
            pid: number("application.process.id").or_else(|| number("pipewire.sec.pid")).unwrap_or(0),
        }
    }
    /// Where a stream says nothing, its program may.
    fn or(self, o: &Who) -> Who {
        let either = |a: String, b: &String| if a.is_empty() { b.clone() } else { a };
        Who {
            sandbox: either(self.sandbox, &o.sandbox),
            id: either(self.id, &o.id),
            program: either(self.program, &o.program),
            icon: either(self.icon, &o.icon),
            pid: if self.pid == 0 { o.pid } else { self.pid },
        }
    }
    /// The app id, or else the path of the program, or else its name.
    pub(crate) fn app(&self) -> String {
        static KNOWN: LazyLock<Mutex<HashMap<Who, String>>> = LazyLock::new(Default::default);
        if let Some(a) = KNOWN.lock().ok().and_then(|k| k.get(self).cloned()) {
            return a;
        }
        let path = process_path(self.pid).unwrap_or_default();
        // Files of programs are often called what a hidden helper is called, such as Python.
        let shown = |n: &str| desktop_id(n).filter(|id| gio_unix::DesktopAppInfo::new(id).is_some_and(|a| a.should_show()));
        let app = desktop_id(&self.sandbox)
            .or_else(|| desktop_id(&self.id))
            .or_else(|| shown(&self.program))
            .or_else(|| started_by(&path))
            .or_else(|| unit_of(self.pid, &path))
            // Many programs built on a browser give the icon of the browser.
            .or_else(|| shown(&self.icon))
            .unwrap_or(if path.is_empty() { self.program.clone() } else { path });
        if let Ok(mut k) = KNOWN.lock() {
            k.insert(self.clone(), app.clone());
        }
        app
    }
}
/// The installed app of that name.
fn desktop_id(name: &str) -> Option<String> {
    let name = name.strip_suffix(".desktop").unwrap_or(name);
    if name.is_empty() {
        return None;
    }
    [name.to_string(), name.to_lowercase()].iter().find_map(|n| gio_unix::DesktopAppInfo::new(&format!("{n}.desktop"))?.id()).map(Into::into)
}
/// The app that starts this program, or that starts something in the folder of its own that the program is in.
fn started_by(path: &str) -> Option<String> {
    let own = own_folder(path);
    let fits = |a: &gio::AppInfo| {
        let program = glib::find_program_in_path(a.executable()?)?.canonicalize().ok()?;
        let same = program == Path::new(path);
        // With many words it is something special the program can do, such as a web page in a window of its own.
        let words = a.commandline()?.to_string_lossy().split_whitespace().count();
        (same || own.is_some() && program.parent() == own).then_some((!same, words))
    };
    let all = gio::AppInfo::all();
    all.iter().filter(|a| a.should_show()).filter_map(|a| Some((fits(a)?, a))).min_by_key(|x| x.0)?.1.id().map(Into::into)
}
/// The folder of a program, unless it shares that with programs of all kinds.
fn own_folder(path: &str) -> Option<&Path> {
    Path::new(path).parent().filter(|d| !matches!(d.to_str(), None | Some("" | "/" | "/usr/bin" | "/bin" | "/usr/local/bin" | "/usr/libexec")))
}
/// The app that systemd knows a program as.
fn unit_of(pid: u32, path: &str) -> Option<String> {
    let (name, first) = unit_app(&std::fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()?)?;
    // Whatever an app starts is in its unit too, such as everything from a terminal.
    if let Some(first) = first.and_then(process_path) {
        if first != path && (own_folder(path).is_none() || own_folder(&first) != own_folder(path)) {
            return None;
        }
    }
    desktop_id(&name)
}
/// The app in the name of the unit that systemd runs a program in, such as `app-gnome-org.gnome.Music-4711.scope`,
/// `dbus-:1.2-org.gnome.Music@0.service` or `snap.firefox.firefox-<uuid>.scope`, and the number of its first process
/// if that is to be compared.
fn unit_app(cgroup: &str) -> Option<(String, Option<u32>)> {
    let unit = cgroup.trim().rsplit('/').next()?;
    if let Some(s) = unit.strip_prefix("snap.") {
        let (snap, rest) = s.strip_suffix(".scope")?.split_once('.')?;
        let app = rest.get(..rest.len().checked_sub(37)?)?;
        return Some((format!("{snap}_{app}"), None));
    }
    let name = unit.strip_prefix("app-").or_else(|| unit.strip_prefix("dbus-"))?;
    let (name, first) = match name.strip_suffix(".service") {
        Some(s) => (s.split('@').next()?, None),
        None => name.strip_suffix(".scope")?.rsplit_once('-').map(|(n, pid)| (n, pid.parse().ok()))?,
    };
    // Nothing but the app itself runs in a sandbox, and what starts that is no part of it.
    let first = first.filter(|_| !name.starts_with("flatpak-"));
    Some((name.rsplit('-').next()?.replace("\\x2d", "-"), first))
}

/// How long an answer may take. The server answers from memory, so a longer wait means that it hangs.
const PATIENCE: Duration = Duration::from_secs(2);
/// How long until we look for a server again when there is none.
const AGAIN: Duration = Duration::from_secs(2);
/// The output that is there when there is none.
const NOWHERE: &str = "auto_null";

type Changed = Arc<dyn Fn() + Send + Sync>;
type Tell<T> = Sender<Option<T>>;

/// A connection to the sound server. It has a thread of its own, which calls `changed`.
struct Server {
    context: Context,
    mainloop: Mainloop,
    /// It did not answer in time.
    hangs: bool,
}
impl Server {
    fn open(changed: Changed, about: About) -> Option<Server> {
        let mainloop = Mainloop::new()?;
        let context = Context::new(&mainloop, "Smooth")?;
        let mut s = Server { context, mainloop, hangs: false };
        let (tx, rx) = channel();
        s.with(|c| {
            c.set_state_callback(Some(Box::new(move || {
                let _ = tx.send(());
            })));
            c.connect(None, FlagSet::NOAUTOSPAWN, None)
        })
        .ok()?;
        s.mainloop.start().ok()?;
        loop {
            match s.with(|c| c.get_state()) {
                State::Ready => break,
                state if !state.is_good() => return None,
                _ => rx.recv_timeout(PATIENCE).ok()?,
            }
        }
        // Only from here on, or a server that turns us away would have us ask again without a pause.
        let gone = changed.clone();
        s.with(|c| {
            c.set_state_callback(Some(Box::new(move || gone())));
            c.set_subscribe_callback(Some(Box::new(move |_, _, _| changed())));
        });
        s.about(about);
        Some(s)
    }
    /// What to report changes of.
    fn about(&mut self, about: About) {
        self.with(|c| drop(c.subscribe(about, |_| {})));
    }
    fn good(&mut self) -> bool {
        !self.hangs && self.with(|c| c.get_state()) == State::Ready
    }
    /// Its thread must be held still while we use what it uses.
    fn with<R>(&mut self, f: impl FnOnce(&mut Context) -> R) -> R {
        self.mainloop.lock();
        let r = f(&mut self.context);
        self.mainloop.unlock();
        r
    }
    /// Asks and waits for everything up to the closing `None`.
    fn ask<T: 'static>(&mut self, question: impl FnOnce(&mut Context, Tell<T>)) -> Vec<T> {
        let (tx, rx) = channel();
        // Without a connection the library has no question to give back, which the binding takes for a mistake of ours.
        self.with(|c| {
            if c.get_state() == State::Ready {
                question(c, tx)
            }
        });
        let mut all = vec![];
        loop {
            match rx.recv_timeout(PATIENCE) {
                Ok(Some(x)) => all.push(x),
                Ok(None) | Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {
                    self.hangs = true;
                    break;
                }
            }
        }
        all
    }
    /// Orders something and waits until it is done.
    fn order(&mut self, what: impl FnOnce(&mut Context, Box<dyn FnMut(bool)>)) {
        self.ask::<()>(|c, tx| {
            let done = move |_| {
                let _ = tx.send(None);
            };
            what(c, Box::new(done));
        });
    }

    /// The outputs with the one in use first.
    fn sinks(&mut self) -> Vec<Sink> {
        let usual = self.ask(|c, tx| {
            c.introspect().get_server_info(move |i| {
                let _ = tx.send(i.default_sink_name.as_ref().map(|n| n.to_string()));
                let _ = tx.send(None);
            });
        });
        let mut all = self.ask(|c, tx| drop(c.introspect().get_sink_info_list(move |r| drop(tx.send(item(r).map(Sink::new))))));
        all.retain(|s| s.name != NOWHERE);
        all.sort_by_key(|s| usual.first() != Some(&s.name));
        all
    }
    fn cards(&mut self) -> Vec<Card> {
        self.ask(|c, tx| drop(c.introspect().get_card_info_list(move |r| drop(tx.send(item(r).map(Card::new))))))
    }
    fn clients(&mut self) -> HashMap<u32, Who> {
        self.ask(|c, tx| drop(c.introspect().get_client_info_list(move |r| drop(tx.send(item(r).map(|i| (i.index, Who::new(&i.proplist)))))))).into_iter().collect()
    }
    fn plays(&mut self) -> Vec<Play> {
        let mut all = self.ask(|c, tx| drop(c.introspect().get_sink_input_info_list(move |r| drop(tx.send(item(r).map(Play::new))))));
        if all.iter().any(|p| !p.system) {
            let clients = self.clients();
            for p in all.iter_mut().filter(|p| !p.system) {
                let who = std::mem::take(&mut p.who);
                p.exe = p.client.and_then(|c| clients.get(&c)).map_or(who.clone(), |c| who.or(c)).app();
            }
        }
        all
    }
    /// How loud the sounds of the system are, whether one is to be heard or not.
    fn system_sounds(&mut self) -> Play {
        let saved = self.ask(|c, tx| {
            c.stream_restore().read(move |r| {
                let ours = |i: &ext_stream_restore::Info| (i.name.as_deref() == SYSTEM.to_str().ok()).then_some((i.volume, i.mute));
                let _ = tx.send(item(r).map(ours));
            });
        });
        // As long as nobody has changed it, nothing is remembered, and they are as loud as they are.
        let mut full = ChannelVolumes::default();
        full.set(1, Volume::NORMAL);
        let (volume, muted) = saved.into_iter().flatten().next().unwrap_or((full, false));
        Play { volume, muted, system: true, ..Default::default() }
    }
    fn set_system_sounds(&mut self, volume: Volume, muted: bool) {
        /// What the library expects a list of.
        #[repr(C)]
        struct Raw {
            name: *const c_char,
            map: Map,
            volume: ChannelVolumes,
            device: *const c_char,
            muted: i32,
        }
        let (mut map, mut v) = (Map::default(), ChannelVolumes::default());
        map.init_mono();
        v.set(1, volume);
        let raw = Raw { name: SYSTEM.as_ptr(), map, volume: v, device: std::ptr::null(), muted: muted as i32 };
        // SAFETY: the binding asks for a list of references to its own `Info`, but hands the address of that list to
        // the library as if the values were in there. So we put them there. It looks at nothing but the address and
        // the length, and the library has copied everything when `write` returns.
        let list = unsafe { std::slice::from_raw_parts((&raw const raw).cast::<&ext_stream_restore::Info>(), 1) };
        self.order(|c, done| {
            c.stream_restore().write(UpdateMode::Replace, list, true, done);
        });
    }
    /// Volume and mute of one output.
    fn set_sink(&mut self, s: &Sink, volume: Option<Volume>, muted: bool) {
        let (index, mut v) = (s.index, s.volume);
        if let Some(x) = volume {
            // Keeps the balance between left and right.
            v.scale(x);
            self.order(|c, done| drop(c.introspect().set_sink_volume_by_index(index, &v, Some(done))));
        }
        self.order(|c, done| drop(c.introspect().set_sink_mute_by_index(index, muted, Some(done))));
    }
    fn set_play(&mut self, p: &Play, volume: Option<Volume>, muted: bool) {
        let (index, mut v) = (p.index, p.volume);
        if let Some(x) = volume.filter(|_| p.adjustable) {
            v.scale(x);
            self.order(|c, done| drop(c.introspect().set_sink_input_volume(index, &v, Some(done))));
        }
        self.order(|c, done| drop(c.introspect().set_sink_input_mute(index, muted, Some(done))));
    }
    /// What plays on the output, by program.
    fn sessions(&mut self, on: &Sink) -> Vec<Session> {
        let mut all: Vec<Play> = self.plays().into_iter().filter(|p| p.sink == on.index).collect();
        all.push(self.system_sounds());
        sessions(&all)
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.with(|c| {
            c.set_state_callback(None);
            c.set_subscribe_callback(None);
            c.disconnect();
        });
        self.mainloop.stop();
    }
}
/// `None` at the end of a list, however it ends.
fn item<T>(r: ListResult<&T>) -> Option<&T> {
    if let ListResult::Item(i) = r {
        Some(i)
    } else {
        None
    }
}
/// Under this name the server remembers the volume of all sounds of the system.
const SYSTEM: &CStr = c"sink-input-by-media-role:event";

/// 1 is 100 %, on the scale the sliders of the desktop have.
fn level(v: &ChannelVolumes) -> f32 {
    (v.max().0 as f32 / Volume::NORMAL.0 as f32).min(1.0)
}
fn volume(level: f32) -> Volume {
    Volume((level.clamp(0.0, 1.0) * Volume::NORMAL.0 as f32).round() as u32)
}

/// An output of the server.
#[derive(Clone)]
struct Sink {
    index: u32,
    name: String,
    text: String,
    volume: ChannelVolumes,
    muted: bool,
    running: bool,
    /// Where one hears what it plays.
    monitor: String,
    spec: Spec,
    map: Map,
    card: Option<u32>,
    /// The sockets it can use, and the one it does use.
    ports: Vec<String>,
    port: String,
    headphones: bool,
}
impl Sink {
    fn new(i: &SinkInfo) -> Sink {
        let s = |t: &Option<std::borrow::Cow<str>>| t.as_deref().unwrap_or_default().to_string();
        Sink {
            index: i.index,
            name: s(&i.name),
            text: s(&i.description),
            volume: i.volume,
            muted: i.mute,
            running: i.state == SinkState::Running,
            monitor: s(&i.monitor_source_name),
            spec: i.sample_spec,
            map: i.channel_map,
            card: i.card,
            ports: i.ports.iter().map(|p| s(&p.name)).collect(),
            port: i.active_port.as_ref().map(|p| s(&p.name)).unwrap_or_default(),
            headphones: i.proplist.get_str("device.form_factor").is_some_and(|f| worn(&f)),
        }
    }
}
/// Whether that kind of output is worn on the head.
fn worn(kind: &str) -> bool {
    matches!(kind, "headphone" | "headphones" | "headset")
}

/// A sound card, or a pair of wireless headphones.
struct Card {
    index: u32,
    name: String,
    text: String,
    /// How it is set up; some sockets are only there in some of the ways.
    profile: String,
    ports: Vec<Port>,
}
struct Port {
    name: String,
    text: String,
    headphones: bool,
    /// The ways to set up the card that have this socket: name and priority.
    profiles: Vec<(String, u32)>,
}
impl Card {
    fn new(i: &CardInfo) -> Card {
        let s = |t: &Option<std::borrow::Cow<str>>| t.as_deref().unwrap_or_default().to_string();
        let port = |p: &pulse::context::introspect::CardPortInfo| Port {
            name: s(&p.name),
            text: s(&p.description),
            headphones: p.proplist.get_str("port.type").is_some_and(|t| worn(&t)),
            profiles: p.profiles.iter().filter(|x| x.available).map(|x| (s(&x.name), x.priority)).collect(),
        };
        let plays = |p: &&pulse::context::introspect::CardPortInfo| p.direction.contains(pulse::direction::FlagSet::OUTPUT) && p.available != PortAvailable::No;
        Card {
            index: i.index,
            name: s(&i.name),
            text: i.proplist.get_str("device.description").unwrap_or_else(|| s(&i.name)),
            profile: i.active_profile.as_ref().map(|p| s(&p.name)).unwrap_or_default(),
            ports: i.ports.iter().filter(plays).map(port).collect(),
        }
    }
}
/// The best way to set up a card for a socket: one that leaves the microphone as it is, if there is any.
fn best_profile(profiles: &[(String, u32)], now: &str) -> Option<String> {
    let input = |p: &str| p.split('+').find(|h| h.starts_with("input:")).map(String::from);
    profiles.iter().max_by_key(|(name, priority)| (input(name) == input(now), *priority)).map(|p| p.0.clone())
}

/// An output as the user knows it: something that sound can come out of and that is plugged in.
struct Output {
    device: Device,
    /// The name it has in the server; `None` while its card is set up for another one.
    sink: Option<String>,
    card: u32,
    port: String,
    profile: Option<String>,
}
fn outputs(sinks: &[Sink], cards: &[Card]) -> Vec<Output> {
    let mut out = vec![];
    for s in sinks.iter().filter(|s| card_of(s, cards).is_none()) {
        out.push(Output { device: Device { id: s.name.clone(), name: s.text.clone(), headphones: s.headphones }, sink: Some(s.name.clone()), card: 0, port: String::new(), profile: None });
    }
    for c in cards {
        for p in &c.ports {
            let sink = sinks.iter().find(|s| s.card == Some(c.index) && s.ports.contains(&p.name));
            let profile = best_profile(&p.profiles, &c.profile);
            if sink.is_none() && profile.is_none() {
                continue;
            }
            let device = Device { id: port_id(c, &p.name), name: format!("{} ({})", p.text, c.text), headphones: p.headphones || sink.is_some_and(|s| s.headphones) };
            out.push(Output { device, sink: sink.map(|s| s.name.clone()), card: c.index, port: p.name.clone(), profile });
        }
    }
    out.sort_by_key(|o| o.device.name.to_lowercase());
    out
}
/// The card whose sockets stand for this output. Without sockets it stands for itself.
fn card_of<'a>(s: &Sink, cards: &'a [Card]) -> Option<&'a Card> {
    cards.iter().find(|c| s.card == Some(c.index)).filter(|_| !s.ports.is_empty())
}
fn port_id(c: &Card, port: &str) -> String {
    format!("{}/{port}", c.name)
}
/// The id of the output that this one is at the moment.
fn device_id(s: &Sink, cards: &[Card]) -> String {
    card_of(s, cards).map_or_else(|| s.name.clone(), |c| port_id(c, &s.port))
}
/// Makes it the output for everything that has not been sent elsewhere on purpose. What plays already moves by itself.
fn choose(server: &mut Server, id: &str) {
    let (sinks, cards) = (server.sinks(), server.cards());
    let Some(o) = outputs(&sinks, &cards).into_iter().find(|o| o.device.id == id) else { return };
    let mut sink = o.sink;
    if let (None, Some(p)) = (&sink, &o.profile) {
        server.order(|c, done| {
            c.introspect().set_card_profile_by_index(o.card, p, Some(done));
        });
        // The output appears a moment after its card has been set up.
        sink = settled(server, |all| all.iter().find(|s| s.card == Some(o.card) && s.ports.contains(&o.port)).map(|s| s.name.clone()));
    }
    let Some(sink) = sink else { return };
    if !o.port.is_empty() {
        server.order(|c, done| {
            c.introspect().set_sink_port_by_name(&sink, &o.port, Some(done));
        });
    }
    server.order(|c, done| {
        c.set_default_sink(&sink, done);
    });
    settled(server, |all| all.first().filter(|s| s.name == sink).map(|_| ()));
}
/// Some orders are carried out a little later than the server says.
fn settled<T>(server: &mut Server, there: impl Fn(&[Sink]) -> Option<T>) -> Option<T> {
    for _ in 0..50 {
        let found = there(&server.sinks());
        if found.is_some() || !server.good() {
            return found;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    None
}

/// Something that a program plays.
#[derive(Clone, Default)]
struct Play {
    index: u32,
    sink: u32,
    client: Option<u32>,
    who: Who,
    exe: String,
    system: bool,
    volume: ChannelVolumes,
    adjustable: bool,
    muted: bool,
    playing: bool,
}
impl Play {
    fn new(i: &SinkInputInfo) -> Play {
        Play {
            index: i.index,
            sink: i.sink,
            client: i.client,
            who: Who::new(&i.proplist),
            exe: String::new(),
            system: i.proplist.get_str("media.role").is_some_and(|r| r.eq_ignore_ascii_case("event") || r.eq_ignore_ascii_case("notification")),
            volume: i.volume,
            adjustable: i.has_volume && i.volume_writable,
            muted: i.mute,
            playing: !i.corked,
        }
    }
}
fn sessions(plays: &[Play]) -> Vec<Session> {
    let mut out: Vec<Session> = vec![];
    for p in plays.iter().filter(|p| p.system || !p.exe.is_empty()) {
        let s = Session { exe: p.exe.clone(), volume: level(&p.volume), muted: p.muted, playing: p.playing };
        match out.iter_mut().find(|o| o.exe == s.exe) {
            Some(o) => o.playing |= s.playing,
            None => out.push(s),
        }
    }
    out.sort_by_key(|s| (s.exe.is_empty(), !s.playing, s.exe.to_lowercase()));
    out
}

/// Tracks which programs use a microphone.
pub struct Ears(Arc<Mutex<Vec<String>>>);
impl Ears {
    /// `changed` is called on another thread and must return at once. After it, ask `recording` again.
    pub fn new(changed: impl Fn() + Send + 'static) -> crate::Result<Ears> {
        let ears = Ears(Default::default());
        let heard = Arc::downgrade(&ears.0);
        crate::util::thread("ears", move || {
            let (tx, rx) = channel();
            let wake: Changed = Arc::new(move || {
                let _ = tx.send(());
            });
            let mut server: Option<Server> = None;
            while let Some(heard) = heard.upgrade() {
                if !server.as_mut().is_some_and(Server::good) {
                    drop(server.take());
                    server = Server::open(wake.clone(), About::SOURCE_OUTPUT);
                }
                let now = server.as_mut().map(recording).unwrap_or_default();
                if let Ok(mut h) = heard.lock() {
                    if *h != now {
                        *h = now;
                        changed();
                    }
                }
                drop(heard);
                let _ = if server.is_some() { rx.recv().map_err(|_| RecvTimeoutError::Disconnected) } else { rx.recv_timeout(AGAIN) };
                while rx.try_recv().is_ok() {}
            }
        });
        Ok(ears)
    }
    pub fn recording(&mut self) -> Vec<String> {
        self.0.lock().map(|h| h.clone()).unwrap_or_default()
    }
}
fn recording(server: &mut Server) -> Vec<String> {
    let all: Vec<(u32, Option<u32>, Who)> = server
        .ask(|c, tx| drop(c.introspect().get_source_output_info_list(move |r| drop(tx.send(item(r).map(|i| (!i.corked).then(|| (i.source, i.client, Who::new(&i.proplist)))))))))
        .into_iter()
        .flatten()
        .collect();
    if all.is_empty() {
        return vec![];
    }
    // Listening to what the computer plays, as the levels below do, is not using a microphone.
    let monitors = server.ask(|c, tx| {
        c.introspect().get_source_info_list(move |r| {
            let _ = tx.send(item(r).map(|i| (i.index, i.monitor_of_sink.is_some())));
        });
    });
    let clients = server.clients();
    let microphone = |source: u32| monitors.contains(&(source, false));
    let mut out: Vec<String> =
        all.into_iter().filter(|r| microphone(r.0)).map(|(_, c, who)| c.and_then(|c| clients.get(&c)).map_or(who.clone(), |c| who.or(c)).app()).filter(|a| !a.is_empty()).collect();
    out.sort();
    out.dedup();
    out
}

/// Runs until the sender is dropped.
pub fn start(post: Post<Sound>) -> Sender<Cmd> {
    let (tx, rx) = channel();
    let own = tx.clone();
    crate::util::thread("sound", move || {
        let refresh: Changed = Arc::new(move || drop(own.send(Cmd::Refresh)));
        let about = |watch| About::SINK | About::SERVER | About::CARD | if watch { About::SINK_INPUT } else { About::NULL };
        let mut server: Option<Server> = None;
        let mut last = Sound::default();
        let mut watch = false;
        let mut next = Cmd::Refresh;
        // Taken from the queue, but not yet its turn.
        let mut kept = None;
        loop {
            // It may have been restarted, as after an update.
            if !server.as_mut().is_some_and(Server::good) {
                drop(server.take());
                server = Server::open(refresh.clone(), about(watch));
            }
            if let Cmd::Watch(w) = next {
                watch = w;
                if let Some(s) = &mut server {
                    s.about(about(watch));
                }
            }
            let mut now = Sound::default();
            if let Some(server) = &mut server {
                obey(server, &next);
                let (sinks, cards) = (server.sinks(), server.cards());
                now.devices = outputs(&sinks, &cards).into_iter().map(|o| o.device).collect();
                if let Some(s) = sinks.first() {
                    now.device = device_id(s, &cards);
                    now.volume = level(&s.volume);
                    now.muted = s.muted;
                    if watch {
                        now.sessions = server.sessions(s);
                    }
                }
            }
            if now != last {
                last = now.clone();
                post(now);
            }
            next = match kept.take() {
                Some(c) => c,
                None => match if server.is_none() { rx.recv_timeout(AGAIN) } else { rx.recv().map_err(|_| RecvTimeoutError::Disconnected) } {
                    Ok(c) => c,
                    Err(RecvTimeoutError::Timeout) => Cmd::Refresh,
                    Err(_) => break,
                },
            };
            // A dragged slider sends many values; only the latest matters.
            while let Ok(c) = rx.try_recv() {
                match (&next, &c) {
                    (_, Cmd::Refresh) => {}
                    (Cmd::Refresh, _) | (Cmd::Volume(_), Cmd::Volume(_)) => next = c,
                    (Cmd::Session(a, _), Cmd::Session(b, _)) if a == b => next = c,
                    (Cmd::Step(a), Cmd::Step(b)) => next = Cmd::Step(a + b),
                    _ => {
                        kept = Some(c);
                        break;
                    }
                }
            }
        }
    });
    tx
}
fn obey(server: &mut Server, cmd: &Cmd) {
    if let Cmd::Device(id) = cmd {
        return choose(server, id);
    }
    if matches!(cmd, Cmd::Refresh | Cmd::Watch(_)) {
        return;
    }
    let Some(s) = server.sinks().into_iter().next() else { return };
    match cmd {
        Cmd::Volume(x) => server.set_sink(&s, Some(volume(*x)), *x <= 0.001),
        Cmd::Step(n) => {
            let x = stepped(level(&s.volume), *n);
            server.set_sink(&s, Some(volume(x)), x <= 0.001);
        }
        Cmd::ToggleMute => server.set_sink(&s, None, !s.muted),
        Cmd::Session(exe, _) | Cmd::SessionMute(exe, _) => {
            let (x, muted) = match cmd {
                Cmd::Session(_, x) => (Some(volume(*x)), false),
                Cmd::SessionMute(_, m) => (None, *m),
                _ => return,
            };
            for p in server.plays().iter().filter(|p| p.sink == s.index && p.exe == *exe) {
                server.set_play(p, x, muted);
            }
            if exe.is_empty() {
                let old = server.system_sounds().volume.max();
                server.set_system_sounds(x.unwrap_or(old), muted);
            }
        }
        _ => {}
    }
}
/// Whole hundredths, so that turning the wheel back and forth ends where it began.
fn stepped(level: f32, by: i32) -> f32 {
    ((level * 100.0).round() + by as f32) / 100.0
}
pub const BANDS: usize = 5;
static LISTENING: AtomicU32 = AtomicU32::new(0);

/// Listen to what `app` plays and report how much each band moves, about 30 times a second. `app` is the name the
/// player has in the media controls.
/// Only the levels leave this function; the sound itself is thrown away.
pub fn listen(app: String, post: Post<[f32; BANDS]>) {
    let me = LISTENING.fetch_add(1, Relaxed) + 1;
    crate::util::thread("levels", move || {
        let mut flat = true;
        while LISTENING.load(Relaxed) == me {
            // The output may change or vanish; start over with whatever is there.
            let _ = capture(me, &app, &post, &mut flat);
            if LISTENING.load(Relaxed) != me {
                break;
            }
            if !flat {
                post([0.0; BANDS]);
                flat = true;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    });
}
pub fn stop_listening() {
    LISTENING.fetch_add(1, Relaxed);
}

/// The output that `app` plays on. Many players hide behind a name that says nothing, and then it is the usual output,
/// or the loudest one if the usual one is silent.
fn output_of(server: &mut Server, app: &str) -> Option<Sink> {
    let sinks = server.sinks();
    if sinks.len() < 2 {
        return sinks.into_iter().next();
    }
    let plays = server.plays();
    let mut best: Option<((bool, bool, f32), Sink)> = None;
    for (i, s) in sinks.into_iter().enumerate() {
        let on: Vec<Play> = plays.iter().filter(|p| p.sink == s.index).cloned().collect();
        let r = rank(app, &sessions(&on), peak(server, &s), i == 0);
        if best.as_ref().is_none_or(|b| r > b.0) {
            best = Some((r, s));
        }
    }
    best.map(|b| b.1)
}
/// How loud it is right now. An output that nobody uses is not woken for this.
fn peak(server: &mut Server, s: &Sink) -> f32 {
    let mut loudest = None;
    if let Some(mut tap) = s.running.then(|| Tap::new(server, s)).flatten() {
        for _ in 0..10 {
            std::thread::sleep(Duration::from_millis(20));
            if tap.read(|v| loudest = Some(loudest.unwrap_or(0f32).max(v.abs()))).is_none() || loudest.is_some() {
                break;
            }
        }
    }
    loudest.unwrap_or(0.0)
}
/// The player itself, then the usual output with any sound at all, then the loudest.
fn rank(app: &str, playing: &[Session], peak: f32, usual: bool) -> (bool, bool, f32) {
    let app = app.to_lowercase();
    let its = |s: &Session| {
        let stem = Path::new(&s.exe).file_stem().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        s.playing && stem.len() > 2 && app.contains(&stem)
    };
    (playing.iter().any(its), usual && peak > 0.0, peak)
}

/// Hears what an output plays.
struct Tap<'a> {
    server: &'a mut Server,
    stream: Option<Stream>,
    channels: usize,
}
impl<'a> Tap<'a> {
    fn new(server: &'a mut Server, s: &Sink) -> Option<Tap<'a>> {
        let spec = Spec { format: Format::FLOAT32NE, ..s.spec };
        // A piece for every look, so that the server need not hurry for our sake.
        let piece = spec.rate / 30 * spec.channels as u32 * 4;
        let attr = BufferAttr { maxlength: u32::MAX, tlength: u32::MAX, prebuf: u32::MAX, minreq: u32::MAX, fragsize: piece };
        use stream::FlagSet as F;
        let stream = server.with(|c| {
            let mut t = Stream::new(c, "Levels", &spec, Some(&s.map))?;
            t.connect_record(Some(&s.monitor), Some(&attr), F::ADJUST_LATENCY | F::DONT_MOVE | F::DONT_INHIBIT_AUTO_SUSPEND).ok()?;
            Some(t)
        })?;
        Some(Tap { server, stream: Some(stream), channels: spec.channels as usize })
    }
    /// What has come since the last time, mixed into one channel. `None` once the output is gone.
    fn read(&mut self, mut hear: impl FnMut(f32)) -> Option<()> {
        let (stream, n) = (self.stream.as_mut()?, self.channels);
        self.server.with(|_| loop {
            match stream.get_state() {
                stream::State::Creating => return Some(()),
                stream::State::Ready => {}
                _ => return None,
            }
            match stream.peek().ok()? {
                PeekResult::Empty => return Some(()),
                PeekResult::Hole(_) => {}
                PeekResult::Data(d) => {
                    for frame in d.chunks_exact(4 * n) {
                        hear(frame.as_chunks::<4>().0.iter().map(|s| f32::from_ne_bytes(*s)).sum::<f32>() / n as f32);
                    }
                }
            }
            stream.discard().ok()?;
        })
    }
}
impl Drop for Tap<'_> {
    fn drop(&mut self) {
        let stream = self.stream.take();
        self.server.with(|_| drop(stream));
    }
}

const N: usize = 1024;
fn capture(me: u32, app: &str, post: &Post<[f32; BANDS]>, flat: &mut bool) -> Option<()> {
    let changed = Arc::new(AtomicBool::new(false));
    let tell = changed.clone();
    let mut server = Server::open(Arc::new(move || tell.store(true, Relaxed)), About::SINK)?;
    let here = output_of(&mut server, app)?;
    let rate = here.spec.rate as f32;
    let mut tap = Tap::new(&mut server, &here)?;
    let mut ring = vec![0f32; N];
    let mut at = 0;
    let mut waited = 2;
    let mut dance = Dance::default();
    while LISTENING.load(Relaxed) == me {
        std::thread::sleep(Duration::from_millis(33));
        if LISTENING.load(Relaxed) != me {
            break;
        }
        waited += 1;
        tap.read(|s| {
            ring[at] = s;
            at = (at + 1) % N;
            waited = 0;
        })?;
        // The sound comes in pieces about as long as the time between two looks, so one now and then finds nothing new.
        if let Some(levels) = dance.step(if waited <= 2 { bands(&ring, at, rate) } else { [SILENCE; BANDS] }) {
            if LISTENING.load(Relaxed) == me {
                *flat = levels == [0.0; BANDS];
                post(levels);
            }
        }
        // A recording outlives its output and only falls silent.
        if changed.swap(false, Relaxed) && !tap.server.sinks().iter().any(|s| s.index == here.index) {
            break;
        }
        // Nothing to hear for two seconds: is it playing somewhere else by now?
        if dance.quiet > 0 && dance.quiet % 60 == 0 && output_of(tap.server, app)?.index != here.index {
            break;
        }
    }
    Some(())
}

const SILENCE: f32 = -120.0;
/// How far below its loudest moments a band can drop before its bar lies flat, in dB. Music as it is sold today stays
/// within a few dB, so measured against full scale the bars would hardly move.
const SPAN: f32 = 22.0;
/// Anything whose peaks are lower than this is shown as quiet, not blown up.
const FAINT: f32 = -38.0;

/// Turns loudness into the height of the bars.
struct Dance {
    /// The loudest each band has been lately.
    top: [f32; BANDS],
    out: [f32; BANDS],
    quiet: u32,
}
impl Default for Dance {
    fn default() -> Dance {
        Dance { top: [FAINT; BANDS], out: [0.0; BANDS], quiet: 0 }
    }
}
impl Dance {
    /// Called about 30 times a second. `None`: still flat, nothing new to show.
    fn step(&mut self, db: [f32; BANDS]) -> Option<[f32; BANDS]> {
        for (t, db) in self.top.iter_mut().zip(db) {
            // It takes some ten seconds to get used to a quieter song.
            *t = (*t - 0.1).max(db).max(FAINT);
        }
        let loudest = self.top.iter().copied().fold(FAINT, f32::max);
        for ((o, db), t) in self.out.iter_mut().zip(db).zip(self.top) {
            // Mostly against its own peaks, and a little against the loudest band, so that a deep voice still looks deep.
            let top = t * 0.8 + loudest * 0.2;
            let now = ((db - top) / SPAN + 1.0).clamp(0.0, 1.0);
            // Up at once, down gently.
            *o = if now > *o { *o + (now - *o) * 0.65 } else { *o * 0.7 + now * 0.3 };
        }
        if self.out.iter().all(|v| *v < 0.01) {
            self.out = [0.0; BANDS];
            self.quiet = self.quiet.saturating_add(1);
        } else {
            self.quiet = 0;
        }
        (self.quiet <= 1).then_some(self.out)
    }
}

/// Loudness of five bands in dB, from the last `N` samples.
fn bands(ring: &[f32], at: usize, rate: f32) -> [f32; BANDS] {
    let mut re: Vec<f32> = (0..N).map(|i| ring[(at + i) % N] * (0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / N as f32).cos())).collect();
    let mut im = vec![0f32; N];
    fft(&mut re, &mut im);
    const EDGES: [f32; BANDS + 1] = [50.0, 160.0, 400.0, 1000.0, 3000.0, 10000.0];
    std::array::from_fn(|b| {
        let i = |hz: f32| ((hz * N as f32 / rate) as usize).clamp(1, N / 2 - 1);
        let (lo, hi) = (i(EDGES[b]), i(EDGES[b + 1]).max(i(EDGES[b]) + 1));
        let peak = (lo..hi).map(|k| re[k].hypot(im[k])).fold(0.0, f32::max) / (N as f32 / 4.0);
        // Music gets quieter towards the treble; lift it so that all bars dance.
        20.0 * (peak * (1.0 + b as f32 * 0.9)).max(1e-6).log10()
    })
}
fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let (ws, wc) = (-std::f32::consts::TAU / len as f32).sin_cos();
        for s in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0f32, 0.0f32);
            for k in s..s + len / 2 {
                let m = k + len / 2;
                let (tr, ti) = (re[m] * cr - im[m] * ci, re[m] * ci + im[m] * cr);
                (re[m], im[m]) = (re[k] - tr, im[k] - ti);
                re[k] += tr;
                im[k] += ti;
                (cr, ci) = (cr * wc - ci * ws, cr * ws + ci * wc);
            }
        }
        len <<= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_tone_lights_up_its_band() {
        for (hz, band) in [(90.0, 0), (250.0, 1), (700.0, 2), (2000.0, 3), (6000.0, 4)] {
            let ring: Vec<f32> = (0..N).map(|i| (std::f32::consts::TAU * hz * i as f32 / 48000.0).sin() * 0.5).collect();
            let b = bands(&ring, 0, 48000.0);
            let top = (0..BANDS).max_by(|x, y| b[*x].total_cmp(&b[*y])).unwrap();
            assert_eq!(top, band, "{hz} Hz: {b:?}");
        }
        assert!(bands(&vec![0.0; N], 0, 48000.0).iter().all(|db| *db < SILENCE + 1.0));
    }
    #[test]
    fn silence_settles_to_exact_zero_and_goes_idle() {
        let mut d = Dance { out: [0.8, 0.6, 0.9, 0.4, 0.5], ..Default::default() };
        let sent: Vec<_> = (0..40).filter_map(|_| d.step([SILENCE; BANDS])).collect();
        assert_eq!(sent.last().copied(), Some([0.0; BANDS]));
        assert_eq!(d.step([SILENCE; BANDS]), None);
    }
    #[test]
    fn the_bars_move_as_much_in_a_quiet_song_as_in_a_loud_one() {
        // A beat twice a second that falls by 12 dB in between, after the bars got used to a loud one.
        let swing = |level: f32| {
            let mut d = Dance { top: [0.0; BANDS], ..Default::default() };
            let heights: Vec<f32> = (0..900).filter_map(|i| d.step([level - (i % 15) as f32 * 0.8; BANDS])).skip(600).map(|v| v[0]).collect();
            heights.iter().copied().fold(0.0, f32::max) - heights.iter().copied().fold(1.0, f32::min)
        };
        let (loud, quiet) = (swing(-6.0), swing(-26.0));
        assert!(loud > 0.25 && (loud - quiet).abs() < 0.05, "{loud} {quiet}");
        // But a whisper stays a whisper.
        let mut d = Dance::default();
        let v = (0..90).filter_map(|_| d.step([-55.0; BANDS])).last().unwrap();
        assert!(v[0] < 0.3, "{v:?}");
    }
    #[test]
    fn the_player_decides_which_output() {
        let s = |exe: &str, playing| Session { exe: exe.into(), volume: 1.0, muted: false, playing };
        let spotify = [s("spotify_spotify.desktop", true)];
        let game = [s("/home/me/games/game", true)];
        let app = "spotify_spotify.desktop";
        assert!(rank(app, &spotify, 0.1, false) > rank(app, &game, 0.9, true));
        // The path of a program that belongs to no app.
        assert!(rank("mpv.desktop", &[s("/usr/bin/mpv", true)], 0.1, false) > rank("mpv.desktop", &game, 0.9, true));
        // Paused there, or a name that says nothing.
        assert!(rank(app, &[s("spotify_spotify.desktop", false)], 0.0, false) < rank(app, &game, 0.9, true));
        assert!(rank("window:12", &spotify, 0.9, false) < rank("window:12", &game, 0.1, true));
        assert!(rank("window:12", &spotify, 0.9, false) > rank("window:12", &[], 0.0, true));
    }
    #[test]
    fn volume_is_what_the_sliders_of_the_desktop_show() {
        for (x, raw) in [(0.0, 0), (0.4, 26214), (0.5, 32768), (1.0, 65536), (1.7, 65536), (-1.0, 0)] {
            assert_eq!(volume(x).0, raw, "{x}");
        }
        for percent in 0..=100 {
            let mut v = ChannelVolumes::default();
            v.set(2, volume(percent as f32 / 100.0));
            assert_eq!((level(&v) * 100.0).round() as i32, percent);
        }
        // Half of the way is an eighth of the amplitude.
        assert!((pulse::volume::VolumeLinear::from(volume(0.5)).0 - 0.125).abs() < 1e-3);
        // Louder than it should be, as the settings of the desktop allow: still a full slider.
        let mut v = ChannelVolumes::default();
        v.set(2, Volume(98304));
        assert_eq!(level(&v), 1.0);
    }
    #[test]
    fn balance_survives_a_change_of_the_volume() {
        let mut v = ChannelVolumes::default();
        v.set(2, volume(0.8));
        v.get_mut()[1] = volume(0.4);
        v.scale(volume(0.4));
        assert!(v.get()[0] == volume(0.4) && v.get()[1].0.abs_diff(volume(0.2).0) <= 1, "{v:?}");
    }
    #[test]
    fn steps_are_whole_hundredths() {
        assert_eq!(stepped(0.404, 2), 0.42);
        assert_eq!(stepped(stepped(0.62, 4), -4), 0.62);
        assert!(stepped(0.01, -2) <= 0.001);
    }
    #[test]
    fn one_line_for_each_program() {
        let p = |exe: &str, system, playing, x| {
            let mut v = ChannelVolumes::default();
            v.set(2, volume(x));
            Play { exe: exe.into(), system, playing, volume: v, ..Default::default() }
        };
        let all = [p("", true, false, 0.3), p("b.desktop", false, false, 0.5), p("a.desktop", false, false, 0.9), p("b.desktop", false, true, 0.7), p("", false, true, 1.0)];
        let s = sessions(&all);
        assert_eq!(s.iter().map(|s| (s.exe.as_str(), s.playing)).collect::<Vec<_>>(), [("b.desktop", true), ("a.desktop", false), ("", false)]);
        assert!((s[0].volume - 0.5).abs() < 0.001);
    }
    #[test]
    fn the_unit_tells_the_app() {
        for (unit, app) in [
            ("0::/user.slice/user@1000.service/app.slice/app-gnome-google\\x2dchrome-4711.scope\n", Some(("google-chrome", Some(4711)))),
            ("0::/app.slice/app-gnome-org.gnome.Rhythmbox3-12.scope", Some(("org.gnome.Rhythmbox3", Some(12)))),
            ("0::/app.slice/app-flatpak-org.mozilla.firefox-2301.scope", Some(("org.mozilla.firefox", None))),
            ("0::/app.slice/app-com.example.Player-6314.scope", Some(("com.example.Player", Some(6314)))),
            ("0::/app.slice/dbus-:1.2-org.gnome.Music@0.service", Some(("org.gnome.Music", None))),
            ("0::/app.slice/app-org.gnome.Music@autostart.service", Some(("org.gnome.Music", None))),
            ("0::/app.slice/snap.firefox.firefox-0b1f3e0c-6f0e-4f0e-9a54-3d1c2b7a9e10.scope", Some(("firefox_firefox", None))),
            ("0::/user.slice/user@1000.service/session.slice/org.gnome.Shell@ubuntu.service", None),
            ("0::/init.scope", None),
            ("", None),
        ] {
            assert_eq!(unit_app(unit), app.map(|(n, first)| (n.to_string(), first)), "{unit}");
        }
    }
    #[test]
    fn only_some_folders_belong_to_one_program() {
        assert_eq!(own_folder("/opt/google/chrome/chrome"), Some(Path::new("/opt/google/chrome")));
        assert_eq!(own_folder("/usr/bin/mpv"), None);
        assert_eq!(own_folder(""), None);
    }
    #[test]
    fn every_plugged_in_socket_is_an_output() {
        let port = |name: &str, headphones, profiles: &[(&str, u32)]| Port { name: name.into(), text: name.to_uppercase(), headphones, profiles: profiles.iter().map(|p| (p.0.into(), p.1)).collect() };
        let sink = |name: &str, card, ports: &[&str]| Sink {
            index: 1,
            name: name.into(),
            text: format!("The {name}"),
            volume: Default::default(),
            muted: false,
            running: false,
            monitor: String::new(),
            spec: Spec { format: Format::FLOAT32NE, channels: 2, rate: 48000 },
            map: Default::default(),
            card,
            ports: ports.iter().map(|p| p.to_string()).collect(),
            port: ports.first().map(|p| p.to_string()).unwrap_or_default(),
            headphones: false,
        };
        let both = "output:analog+input:mic";
        let card = Card {
            index: 7,
            name: "card".into(),
            text: "Sound card".into(),
            profile: both.into(),
            ports: vec![
                port("speaker", false, &[(both, 60)]),
                port("phones", true, &[(both, 60)]),
                port("hdmi", false, &[("output:hdmi", 90), ("output:hdmi+input:mic", 50)]),
                port("lost", false, &[]),
            ],
        };
        let sinks = [sink("analog", Some(7), &["speaker", "phones", "unplugged"]), sink("network", None, &[])];
        let all = outputs(&sinks, std::slice::from_ref(&card));
        let seen: Vec<_> = all.iter().map(|o| (o.device.id.as_str(), o.device.name.as_str(), o.device.headphones, o.sink.as_deref())).collect();
        assert_eq!(
            seen,
            [
                ("card/hdmi", "HDMI (Sound card)", false, None),
                ("card/phones", "PHONES (Sound card)", true, Some("analog")),
                ("card/speaker", "SPEAKER (Sound card)", false, Some("analog")),
                ("network", "The network", false, Some("network")),
            ]
        );
        // The microphone stays, although another way has a higher priority.
        assert_eq!(all[0].profile.as_deref(), Some("output:hdmi+input:mic"));
        assert_eq!(device_id(&sinks[0], std::slice::from_ref(&card)), "card/speaker");
        assert_eq!(device_id(&sinks[1], &[card]), "network");
    }
}
