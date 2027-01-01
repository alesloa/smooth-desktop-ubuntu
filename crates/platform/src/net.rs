//! Connection, Wi-Fi networks, Bluetooth: what NetworkManager and BlueZ know.
use crate::bus::{self, prop, At, Objects, Props};
use crate::Post;
use gio::{BusType, DBusConnection};
use glib::variant::{ObjectPath, ToVariant};
use glib::Variant;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Wifi {
    pub ssid: String,
    /// 0–100.
    pub signal: u32,
    pub secure: bool,
    pub known: bool,
    pub connected: bool,
    /// Where NetworkManager keeps what it knows about this network; empty when it is not known.
    pub profile: String,
}
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Bluetooth {
    pub name: String,
    pub connected: bool,
    pub battery: Option<u8>,
    /// Plays sound for us: it can be connected and let go from here.
    pub audio: bool,
}
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Net {
    pub online: bool,
    /// Name of the connection; the network's name on Wi-Fi.
    pub name: String,
    pub wireless: bool,
    /// 0–4.
    pub bars: u8,
    /// `None`: this computer has no such radio.
    pub wifi: Option<bool>,
    pub bluetooth: Option<bool>,
    pub networks: Vec<Wifi>,
    pub scanning: bool,
    /// The network that could not be joined last time.
    pub failed: Option<String>,
    pub devices: Vec<Bluetooth>,
    /// The device being connected or let go right now.
    pub linking: Option<String>,
    /// The device that did not do as asked last time.
    pub unlinked: Option<String>,
}
#[derive(Clone, Debug)]
pub enum Cmd {
    Refresh,
    /// Look around for Wi-Fi networks.
    Scan,
    /// List paired Bluetooth devices.
    Devices,
    WifiPower(bool),
    BluetoothPower(bool),
    /// Connect the audio device of this name, or let it go.
    Link(String, bool),
    /// BlueZ has answered the request of this number: whether it did as asked.
    Linked(u32, bool),
    /// Play through the stereo side of this device.
    Prefer(String),
    Connect(String, Option<String>),
    Disconnect,
}

const NM: &str = "org.freedesktop.NetworkManager";
const NM_PATH: &str = "/org/freedesktop/NetworkManager";
const DEVICE: &str = "org.freedesktop.NetworkManager.Device";
const WIRELESS: &str = "org.freedesktop.NetworkManager.Device.Wireless";
const POINT: &str = "org.freedesktop.NetworkManager.AccessPoint";
const ACTIVE: &str = "org.freedesktop.NetworkManager.Connection.Active";
const PROFILE: &str = "org.freedesktop.NetworkManager.Settings.Connection";
const BLUEZ: &str = "org.bluez";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE1: &str = "org.bluez.Device1";
const BATTERY: &str = "org.bluez.Battery1";
const RFKILL: &str = "org.gnome.SettingsDaemon.Rfkill";
const UPOWER: &str = "org.freedesktop.UPower";

/// Numbers of NetworkManager: a kind of device, states a device goes through, a question for passwords, and what a network asks for.
const WIFI: u32 = 2;
const UNAVAILABLE: u32 = 20;
const IP_CONFIG: u32 = 70;
const ACTIVATED: u32 = 100;
const REQUEST_NEW: u32 = 0x2;
const INFRASTRUCTURE: u32 = 2;
const PRIVACY: u32 = 0x1;
const PSK: u32 = 0x100;
const SAE: u32 = 0x400;
const OWE: u32 = 0x800 | 0x1000;

fn nm<'a>(bus: &'a DBusConnection, path: &'a str) -> At<'a> {
    At { bus, name: NM, path }
}
fn path(p: &str) -> Option<ObjectPath> {
    ObjectPath::try_from(p.to_string()).ok()
}

/// How somebody gets into a network.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Key {
    Open,
    /// Without a password, but nobody can listen in.
    Owe,
    /// A password, for WPA2 or for either of WPA2 and WPA3.
    Psk,
    /// A password, for WPA3 alone.
    Sae,
    /// Names, certificates, or a lock from the nineties: nothing one password would open.
    Other,
}
fn key(flags: u32, wpa: u32, rsn: u32) -> Key {
    match wpa | rsn {
        0 if flags & PRIVACY == 0 => Key::Open,
        k if k & PSK != 0 => Key::Psk,
        k if k & SAE != 0 => Key::Sae,
        k if k & OWE != 0 => Key::Owe,
        _ => Key::Other,
    }
}
/// The same steps the top bar of GNOME has.
fn bars(strength: u8) -> u8 {
    [20, 40, 50, 80].iter().filter(|s| strength >= **s).count() as u8
}

/// The Wi-Fi adapter in use, or the one that could be.
fn adapter(all: &Objects) -> Option<(&str, &Props, &Props)> {
    let state = |d: &Props| prop::<u32>(d, "State").unwrap_or(0);
    all.iter()
        .filter_map(|(p, o)| Some((p.as_str(), o.get(DEVICE)?, o.get(WIRELESS)?)))
        .filter(|(_, d, _)| prop::<u32>(d, "DeviceType") == Some(WIFI))
        .min_by_key(|(p, d, _)| (state(d) != ACTIVATED, state(d) <= UNAVAILABLE, *p))
}
/// The access point an adapter talks to, once it does more than try.
fn joined<'a>(all: &'a Objects, device: &Props, wireless: &Props) -> Option<&'a Props> {
    let on = (IP_CONFIG..=ACTIVATED).contains(&prop(device, "State")?);
    on.then(|| all.get(&prop::<String>(wireless, "ActiveAccessPoint")?)?.get(POINT)).flatten()
}
fn ssid(point: &Props) -> Vec<u8> {
    prop(point, "Ssid").unwrap_or_default()
}

fn status(n: &mut Net, all: &Objects) {
    (n.online, n.name, n.wireless, n.bars) = (false, String::new(), false, 0);
    let root = all.get(NM_PATH).and_then(|o| o.get(NM));
    let Some(root) = root else { return };
    let active = prop::<String>(root, "PrimaryConnection").and_then(|p| all.get(&p)?.get(ACTIVE));
    let Some(active) = active else { return };
    // 4: the internet is there; 0: nobody looks, so there is no reason to doubt it.
    n.online = prop::<u32>(root, "Connectivity").is_some_and(|c| c == 4 || c == 0);
    n.wireless = prop::<String>(active, "Type").is_some_and(|t| t == "802-11-wireless");
    let point = prop::<String>(active, "SpecificObject").and_then(|p| all.get(&p)?.get(POINT)).filter(|_| n.wireless);
    n.name = point.map(|p| String::from_utf8_lossy(&ssid(p)).into_owned()).filter(|s| !s.is_empty()).or(prop(active, "Id")).unwrap_or_default();
    n.bars = point.map_or(4, |p| bars(prop(p, "Strength").unwrap_or(0)));
}

/// A network NetworkManager keeps the key of.
struct Known {
    path: String,
    ssid: Vec<u8>,
    used: u64,
}
struct Entry {
    wifi: Wifi,
    /// The name as it is sent, which need not be text.
    ssid: Vec<u8>,
    key: Key,
    point: String,
}
fn entries(all: &Objects, known: &[Known]) -> Vec<Entry> {
    let Some((_, device, wireless)) = adapter(all) else { return vec![] };
    let here = joined(all, device, wireless).map(ssid);
    let mut out: Vec<Entry> = vec![];
    for path in prop::<Vec<String>>(wireless, "AccessPoints").unwrap_or_default() {
        let Some(p) = all.get(&path).and_then(|o| o.get(POINT)) else { continue };
        let bytes = ssid(p);
        // Those who hide their name send none, or only zeros.
        if bytes.iter().all(|b| *b == 0) || prop::<u32>(p, "Mode") != Some(INFRASTRUCTURE) {
            continue;
        }
        let flags = |k| prop::<u32>(p, k).unwrap_or(0);
        let key = key(flags("Flags"), flags("WpaFlags"), flags("RsnFlags"));
        let profile = known.iter().filter(|k| k.ssid == bytes).max_by_key(|k| k.used).map(|k| k.path.clone());
        let w = Wifi {
            ssid: String::from_utf8_lossy(&bytes).into_owned(),
            signal: prop::<u8>(p, "Strength").unwrap_or(0).min(100) as u32,
            secure: !matches!(key, Key::Open | Key::Owe),
            known: profile.is_some(),
            connected: here.as_ref() == Some(&bytes),
            profile: profile.unwrap_or_default(),
        };
        match out.iter_mut().find(|o| o.wifi.ssid == w.ssid) {
            Some(o) => {
                if (!o.wifi.secure && w.secure) || (w.secure == o.wifi.secure && w.signal > o.wifi.signal) {
                    (o.key, o.point, o.ssid) = (key, path, bytes);
                }
                o.wifi.signal = o.wifi.signal.max(w.signal);
                o.wifi.known |= w.known;
                // Two different ones can have the same name. Better to ask for a password in vain.
                o.wifi.secure |= w.secure;
                if o.wifi.profile.is_empty() {
                    o.wifi.profile = w.profile;
                }
                o.wifi.connected |= w.connected;
            }
            None => out.push(Entry { wifi: w, ssid: bytes, key, point: path }),
        }
    }
    out.sort_by_key(|e| (!e.wifi.connected, !e.wifi.known, std::cmp::Reverse(e.wifi.signal)));
    out
}

type Settings = HashMap<String, Props>;
/// What NetworkManager has to know to join a network it has not seen before. The rest it fills in itself.
/// `owner`: who may use it, when it must not be for everybody.
fn profile_for(ssid: &[u8], password: &str, key: Key, owner: Option<&str>) -> Option<Settings> {
    let mut connection = Props::from([("id".into(), String::from_utf8_lossy(ssid).to_variant()), ("type".into(), "802-11-wireless".to_variant())]);
    // Anybody can put up an open network with the same name, so those are never joined unasked.
    if matches!(key, Key::Open | Key::Owe) {
        connection.insert("autoconnect".into(), false.to_variant());
    }
    if let Some(o) = owner {
        connection.insert("permissions".into(), vec![format!("user:{o}:")].to_variant());
    }
    let wireless = Props::from([("ssid".into(), ssid.to_variant()), ("mode".into(), "infrastructure".to_variant())]);
    let mut all = Settings::from([("connection".into(), connection), ("802-11-wireless".into(), wireless)]);
    if key != Key::Open {
        all.insert(SECURITY.into(), security(password, key)?);
    }
    Some(all)
}
const SECURITY: &str = "802-11-wireless-security";
fn security(password: &str, key: Key) -> Option<Props> {
    let how = match key {
        Key::Owe => return Some(Props::from([("key-mgmt".into(), "owe".to_variant())])),
        Key::Psk => "wpa-psk",
        Key::Sae => "sae",
        Key::Open | Key::Other => return None,
    };
    (!password.is_empty()).then(|| Props::from([("key-mgmt".into(), how.to_variant()), ("psk".into(), password.to_variant())]))
}

/// The networks in reach that NetworkManager knows.
fn known(bus: &DBusConnection, all: &Objects) -> Vec<Known> {
    let paths = adapter(all).and_then(|(_, d, _)| prop::<Vec<String>>(d, "AvailableConnections")).unwrap_or_default();
    paths
        .into_iter()
        .filter_map(|path| {
            let s: Settings = nm(bus, &path).ask(PROFILE, "GetSettings", None).ok()?.child_value(0).get()?;
            let used = s.get("connection").and_then(|c| prop(c, "timestamp")).unwrap_or(0);
            Some(Known { ssid: prop(s.get("802-11-wireless")?, "ssid")?, used, path })
        })
        .collect()
}
/// Whether this user may add networks for everybody. If not, NetworkManager takes one that is only theirs.
fn for_everybody(bus: &DBusConnection) -> bool {
    let all = nm(bus, NM_PATH).ask(NM, "GetPermissions", None).ok().and_then(|v| v.child_value(0).get::<HashMap<String, String>>());
    all.is_some_and(|p| p.get("org.freedesktop.NetworkManager.settings.modify.system").is_some_and(|v| v == "yes"))
}

/// Joining a network, which takes a while.
#[derive(Debug)]
struct Join {
    ssid: String,
    active: String,
    until: Instant,
    /// The user has just typed the password, so we answer when it is wrong.
    typed: bool,
    /// What to forget if it does not work.
    forget: Option<String>,
}
/// Whether it has worked; `None` while nobody can tell.
fn outcome(all: &Objects, j: &Join, now: Instant) -> Option<bool> {
    let Some(a) = all.get(&j.active).and_then(|o| o.get(ACTIVE)) else { return Some(false) };
    let device = prop::<Vec<String>>(a, "Devices").and_then(|d| all.get(d.first()?)?.get(DEVICE));
    // Before it is our turn the adapter still takes leave of the last network.
    let ours = device.filter(|d| prop::<String>(d, "ActiveConnection").as_ref() == Some(&j.active));
    let state = ours.and_then(|d| prop::<u32>(d, "State")).unwrap_or(0);
    match prop::<u32>(a, "State") {
        _ if (IP_CONFIG..=ACTIVATED).contains(&state) => Some(true),
        Some(3 | 4) => Some(false),
        _ => (now >= j.until).then_some(false),
    }
}
/// When a password is wrong, NetworkManager asks for another one, and GNOME would do that in a window of its own. For as long as a
/// password that was typed here is tried, the question comes here first, and we say that there is no other.
const AGENT: &str = r#"<node><interface name="org.freedesktop.NetworkManager.SecretAgent">
    <method name="GetSecrets">
        <arg type="a{sa{sv}}" direction="in"/><arg type="o" direction="in"/><arg type="s" direction="in"/><arg type="as" direction="in"/><arg type="u" direction="in"/>
        <arg type="a{sa{sv}}" direction="out"/>
    </method>
    <method name="CancelGetSecrets"><arg type="o" direction="in"/><arg type="s" direction="in"/></method>
    <method name="SaveSecrets"><arg type="a{sa{sv}}" direction="in"/><arg type="o" direction="in"/></method>
    <method name="DeleteSecrets"><arg type="a{sa{sv}}" direction="in"/><arg type="o" direction="in"/></method>
</interface></node>"#;
fn answer(method: &str, args: &Variant, call: gio::DBusMethodInvocation) {
    if method != "GetSecrets" {
        return call.return_value(None);
    }
    let wrong = args.child_value(2).str() == Some(SECURITY) && args.child_value(4).get::<u32>().is_some_and(|flags| flags & REQUEST_NEW != 0);
    // The first ends the attempt; with the second NetworkManager asks the next one.
    let what = if wrong { "UserCanceled" } else { "NoSecrets" };
    call.return_dbus_error(&format!("org.freedesktop.NetworkManager.SecretAgent.{what}"), "Smooth has no other password");
}
fn agent(bus: &DBusConnection, method: &str, args: Option<&Variant>) {
    let _ = nm(bus, "/org/freedesktop/NetworkManager/AgentManager").act("org.freedesktop.NetworkManager.AgentManager", method, args);
}
/// The attempt is over, one way or the other.
fn end(bus: &DBusConnection, j: &Join, worked: bool) {
    if j.typed {
        agent(bus, "Unregister", None);
    }
    // A wrong password must not stay, or nobody would be asked for the right one.
    if let Some(p) = j.forget.as_ref().filter(|_| !worked) {
        let _ = nm(bus, p).act(PROFILE, "Delete", None);
    }
}
/// `None` when it cannot even begin.
fn join(bus: &DBusConnection, name: &str, password: Option<&str>) -> Option<Join> {
    let all = nm(bus, "/org/freedesktop").objects()?;
    let (device, ..) = adapter(&all)?;
    let entries = entries(&all, &known(bus, &all));
    // Gone since the list was shown.
    let e = entries.iter().find(|e| e.wifi.ssid == name)?;
    let (device, point) = (path(device)?, path(&e.point)?);
    let act = |method: &str, args: Variant| nm(bus, NM_PATH).act(NM, method, Some(&args)).inspect_err(|e| eprintln!("{method}: {e}")).ok();
    let mut forget = None;
    let active = if e.wifi.known {
        if let Some(p) = password {
            let own = nm(bus, &e.wifi.profile);
            let mut s: Settings = own.ask(PROFILE, "GetSettings", None).ok()?.child_value(0).get()?;
            s.insert(SECURITY.into(), security(p, e.key)?);
            own.act(PROFILE, "Update", Some(&(s,).to_variant())).ok()?;
        }
        act("ActivateConnection", (path(&e.wifi.profile)?, device, point).to_variant())?.child_value(0).get()?
    } else {
        if e.wifi.secure && password.is_none() {
            return None;
        }
        let me = glib::user_name();
        let owner = me.to_str().filter(|_| !for_everybody(bus));
        let s = profile_for(&e.ssid, password.unwrap_or_default(), e.key, owner)?;
        let (profile, active): (String, String) = act("AddAndActivateConnection", (s, device, point).to_variant())?.get()?;
        // An open network is not to blame when it does not answer.
        forget = password.map(|_| profile);
        active
    };
    Some(Join { ssid: name.into(), active, until: Instant::now() + Duration::from_millis(16_500), typed: password.is_some(), forget })
}

/// What BlueZ knows.
fn things(bus: &DBusConnection) -> Objects {
    At { bus, name: BLUEZ, path: "/" }.objects().unwrap_or_default()
}
/// The adapter for Bluetooth, and whether it is on.
fn radio(all: &Objects) -> Option<(&str, bool)> {
    let on = |a: &Props| prop::<bool>(a, "Powered").unwrap_or(false);
    all.iter().filter_map(|(p, o)| Some((p.as_str(), on(o.get(ADAPTER)?)))).min_by_key(|(p, on)| (!on, *p))
}
/// The switch GNOME has for the radio itself, if there is one. Some adapters vanish while it is off.
fn switch(set: Option<bool>) -> bool {
    let Some(bus) = bus::get(BusType::Session) else { return false };
    let at = At { bus: &bus, name: RFKILL, path: "/org/gnome/SettingsDaemon/Rfkill" };
    let there = at.props(RFKILL).and_then(|p| prop(&p, "BluetoothHasAirplaneMode")).unwrap_or(false);
    there && set.is_none_or(|on| at.set(RFKILL, "BluetoothAirplaneMode", !on).is_ok())
}
fn bluetooth_power(bus: &DBusConnection, on: bool) {
    // As the switch of GNOME does it, so that both show the same.
    if switch(Some(on)) && !on {
        return;
    }
    let all = things(bus);
    if let Some((path, _)) = radio(&all).filter(|r| r.1 != on) {
        // Right after the radio woke up this can come too early; BlueZ then switches it on by itself.
        let _ = At { bus, name: BLUEZ, path }.set(ADAPTER, "Powered", on);
    }
}
/// `levels`: batteries of things by their Bluetooth address, for those that BlueZ knows nothing about.
fn paired(all: &Objects, levels: impl FnOnce() -> Vec<(String, u8)>) -> Vec<Bluetooth> {
    let mut out: Vec<(Bluetooth, String)> = all
        .values()
        .filter_map(|o| {
            let d = o.get(DEVICE1).filter(|d| prop(d, "Paired") == Some(true))?;
            let connected = prop(d, "Connected").unwrap_or(false);
            let battery = o.get(BATTERY).filter(|_| connected).and_then(|b| prop::<u8>(b, "Percentage"));
            Some((Bluetooth { name: prop(d, "Alias")?, connected, battery, audio: plays(d) }, prop(d, "Address").unwrap_or_default()))
        })
        .collect();
    let bare = |(d, _): &(Bluetooth, String)| d.connected && d.battery.is_none();
    if out.iter().any(bare) {
        let levels = levels();
        for d in out.iter_mut().filter(|d| bare(d)) {
            d.0.battery = levels.iter().find(|(a, _)| a.eq_ignore_ascii_case(&d.1)).map(|l| l.1);
        }
    }
    let mut out: Vec<Bluetooth> = out.into_iter().map(|d| d.0).filter(|d| !d.name.is_empty()).collect();
    out.iter_mut().for_each(|d| d.battery = d.battery.map(|b| b.min(100)));
    out.sort_by_key(|d| (!d.connected, d.name.to_lowercase()));
    out
}
/// Whether sound can come out of it. A phone also has to do with sound, but that is one that sends it.
fn plays(d: &Props) -> bool {
    /// What a device can be: headset, music, hands-free, and the sound of Bluetooth LE.
    const SOUND: [&str; 4] = ["00001108-", "0000110b-", "0000111e-", "0000184e-"];
    prop::<Vec<String>>(d, "UUIDs").unwrap_or_default().iter().any(|u| SOUND.iter().any(|s| u.to_ascii_lowercase().starts_with(s)))
}
/// Where BlueZ keeps the paired device of this name, and its address. Of two with one name, the one that is connected.
fn device<'a>(all: &'a Objects, name: &str) -> Option<(&'a str, String)> {
    let fits = |d: &Props| prop(d, "Paired") == Some(true) && prop::<String>(d, "Alias").as_deref() == Some(name);
    let mine = all.iter().filter_map(|(p, o)| Some((p.as_str(), o.get(DEVICE1).filter(|d| fits(d))?)));
    let (path, d) = mine.min_by_key(|(p, d)| (prop(d, "Connected") != Some(true), *p))?;
    Some((path, prop(d, "Address")?))
}
/// A device that is being connected or let go, which can take longer than anybody likes to wait.
struct Link {
    number: u32,
    name: String,
    address: String,
    on: bool,
    until: Instant,
}
/// Whether it did as asked; `None` while nobody can tell. An answer to a request before this one says nothing.
fn linked(l: &Link, said: Option<(u32, bool)>, now: Instant) -> Option<bool> {
    said.filter(|s| s.0 == l.number).map(|s| s.1).or((now >= l.until).then_some(false))
}
/// Asks BlueZ on a thread of its own, for the answer comes when it is done.
fn link(all: &Objects, name: &str, on: bool, number: u32, tx: &Sender<Cmd>) -> Option<Link> {
    let (path, address) = device(all, name)?;
    let (path, tx) = (path.to_string(), tx.clone());
    crate::util::thread("bluetooth", move || {
        let method = if on { "Connect" } else { "Disconnect" };
        let done = bus::get(BusType::System).is_some_and(|bus| At { bus: &bus, name: BLUEZ, path: &path }.act(DEVICE1, method, None).inspect_err(|e| eprintln!("{method}: {e}")).is_ok());
        let _ = tx.send(Cmd::Linked(number, done));
    });
    Some(Link { number, name: name.into(), address, on, until: Instant::now() + Duration::from_secs(12) })
}
/// Plays through it. Its output can still be missing when it has only just been connected.
fn prefer(address: String) {
    crate::util::thread("headphones", move || crate::audio::prefer(&address, Duration::from_secs(5)));
}
/// Mice and keyboards tell the kernel how full they are, and UPower has it from there.
fn levels(bus: &DBusConnection) -> Vec<(String, u8)> {
    let all = At { bus, name: UPOWER, path: "/org/freedesktop/UPower" }.ask(UPOWER, "EnumerateDevices", None).ok().and_then(|v| v.child_value(0).get::<Vec<String>>());
    let level = |path: String| {
        let p = At { bus, name: UPOWER, path: &path }.props("org.freedesktop.UPower.Device")?;
        Some((prop(&p, "Serial")?, prop::<f64>(&p, "Percentage")?.round() as u8))
    };
    all.unwrap_or_default().into_iter().filter_map(level).collect()
}

/// A search for networks. NetworkManager answers at once and reports the end by the time of the last scan.
#[derive(Clone, Copy)]
struct Scan {
    until: Instant,
    last: i64,
}
fn next(rx: &Receiver<Cmd>, until: Option<Instant>) -> Option<Cmd> {
    let Some(until) = until else { return rx.recv().ok() };
    match rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
        Ok(c) => Some(c),
        Err(RecvTimeoutError::Timeout) => Some(Cmd::Refresh),
        Err(RecvTimeoutError::Disconnected) => None,
    }
}
/// The interfaces whose changes can be seen. Others count bytes or keep addresses.
fn matters(interface: &str) -> bool {
    [NM, DEVICE, WIRELESS, POINT, ACTIVE, ADAPTER, DEVICE1, BATTERY, RFKILL].contains(&interface)
}
const WISHES: &[bus::Wish] = &[
    (BusType::System, NM, bus::PROPERTIES, "PropertiesChanged"),
    (BusType::System, NM, bus::MANAGER, "InterfacesAdded"),
    (BusType::System, NM, bus::MANAGER, "InterfacesRemoved"),
    (BusType::System, BLUEZ, bus::PROPERTIES, "PropertiesChanged"),
    (BusType::System, BLUEZ, bus::MANAGER, "InterfacesAdded"),
    (BusType::System, BLUEZ, bus::MANAGER, "InterfacesRemoved"),
    (BusType::Session, RFKILL, bus::PROPERTIES, "PropertiesChanged"),
];

pub fn start(post: Post<Net>) -> Sender<Cmd> {
    let (tx, rx) = channel();
    let (send, own) = (tx.clone(), tx.clone());
    crate::util::thread("network", move || {
        let Some(bus) = bus::get(BusType::System) else { return };
        // One look is enough for any number of changes.
        let told = Arc::new(AtomicBool::new(false));
        let flag = told.clone();
        bus::listen(WISHES, move |s| {
            let seen = s.signal_name != "PropertiesChanged" || s.parameters.child_value(0).str().is_some_and(matters);
            if seen && !flag.swap(true, SeqCst) {
                let _ = send.send(Cmd::Refresh);
            }
        });
        bus::serve(&bus, "/org/freedesktop/NetworkManager/SecretAgent", AGENT, answer);
        let root = nm(&bus, NM_PATH);
        let mut net = Net::default();
        let mut pending: Option<Scan> = None;
        let mut joining: Option<Join> = None;
        let (mut linking, mut asked): (Option<Link>, u32) = (None, 0);
        // What the list of networks was made from, once somebody has asked for it.
        let mut listed = None;
        let mut last = None;
        let mut cmd = Cmd::Refresh;
        loop {
            let scan = matches!(cmd, Cmd::Scan);
            let said = if let Cmd::Linked(n, done) = cmd { Some((n, done)) } else { None };
            match cmd {
                // A switch has turned already when it was clicked. If this is refused it has to hear that nothing changed.
                Cmd::WifiPower(on) => {
                    let _ = root.set(NM, "WirelessEnabled", on);
                    last = None;
                }
                Cmd::BluetoothPower(on) => {
                    bluetooth_power(&bus, on);
                    last = None;
                }
                Cmd::Link(name, on) => {
                    asked += 1;
                    linking = link(&things(&bus), &name, on, asked, &own);
                    net.linking = linking.as_ref().map(|l| l.name.clone());
                    net.unlinked = linking.is_none().then_some(name);
                    // Whoever asked shows it already.
                    last = None;
                }
                Cmd::Prefer(name) => {
                    if let Some((_, address)) = device(&things(&bus), &name) {
                        prefer(address);
                    }
                }
                Cmd::Connect(ssid, pw) => {
                    // The last one never came to an end, so nobody knows whether its password was right.
                    if let Some(j) = joining.take() {
                        end(&bus, &j, false);
                    }
                    joining = join(&bus, &ssid, pw.as_deref());
                    if joining.as_ref().is_some_and(|j| j.typed) {
                        agent(&bus, "RegisterWithCapabilities", Some(&("smooth", 0u32).to_variant()));
                    }
                    net.failed = joining.is_none().then_some(ssid);
                }
                Cmd::Disconnect => {
                    let all = nm(&bus, "/org/freedesktop").objects().unwrap_or_default();
                    if let Some((path, ..)) = adapter(&all) {
                        let _ = nm(&bus, path).act(DEVICE, "Disconnect", None);
                    }
                }
                _ => {}
            }
            told.store(false, SeqCst);
            let mut all = nm(&bus, "/org/freedesktop").objects().unwrap_or_default();
            if let Some((j, worked)) = joining.as_ref().and_then(|j| Some((j, outcome(&all, j, Instant::now())?))) {
                end(&bus, j, worked);
                if !worked {
                    net.failed = Some(j.ssid.clone());
                    all = nm(&bus, "/org/freedesktop").objects().unwrap_or_default();
                }
                joining = None;
            }
            if let Some((l, worked)) = linking.as_ref().and_then(|l| Some((l, linked(l, said, Instant::now())?))) {
                if worked && l.on {
                    prefer(l.address.clone());
                }
                net.linking = None;
                net.unlinked = (!worked).then(|| l.name.clone());
                linking = None;
            }
            status(&mut net, &all);
            let air = things(&bus);
            net.bluetooth = radio(&air).map(|r| r.1).or_else(|| switch(None).then_some(false));
            net.devices = if net.bluetooth == Some(true) { paired(&air, || levels(&bus)) } else { vec![] };

            let wifi = adapter(&all);
            let on = |k| all.get(NM_PATH).and_then(|o| prop::<bool>(o.get(NM)?, k)).unwrap_or(false);
            net.wifi = wifi.map(|_| on("WirelessEnabled") && on("WirelessHardwareEnabled"));
            if let Some((path, device, wireless)) = wifi.filter(|_| net.wifi == Some(true)) {
                let time = prop(wireless, "LastScan").unwrap_or(-1);
                let paths = |p, k| prop::<Vec<String>>(p, k).unwrap_or_default();
                let now = (time, joined(&all, device, wireless).map(ssid), paths(wireless, "AccessPoints"), paths(device, "AvailableConnections"));
                let done = pending.take_if(|s| s.last != time || Instant::now() >= s.until).is_some();
                if scan || done || listed.as_ref().is_some_and(|l| *l != now) {
                    net.networks = entries(&all, &known(&bus, &all)).into_iter().map(|e| e.wifi).collect();
                    listed = Some(now);
                }
                // Refused while the last one is only seconds old. The list is fresh then anyway.
                if scan && pending.is_none() && nm(&bus, path).ask(WIRELESS, "RequestScan", Some(&(Props::new(),).to_variant())).is_ok() {
                    pending = Some(Scan { until: Instant::now() + Duration::from_secs(4), last: time });
                }
            } else {
                pending = None;
            }
            net.scanning = pending.is_some();
            if last.as_ref() != Some(&net) {
                last = Some(net.clone());
                post(net.clone());
            }
            let until = pending.map(|s| s.until).into_iter().chain(joining.as_ref().map(|j| j.until)).chain(linking.as_ref().map(|l| l.until)).min();
            let Some(c) = next(&rx, until) else { break };
            cmd = c;
        }
    });
    tx
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What NetworkManager would say about an adapter in this state and these networks: name, flags, WPA2 flags, strength.
    fn world(state: u32, points: &[(&[u8], u32, u32, u8)]) -> Objects {
        let paths: Vec<ObjectPath> = (0..points.len()).filter_map(|i| path(&format!("/ap/{i}"))).collect();
        let first = paths.first().cloned().or(path("/")).unwrap();
        let device = Props::from([("DeviceType".into(), WIFI.to_variant()), ("State".into(), state.to_variant()), ("ActiveConnection".into(), path("/a/1").unwrap().to_variant())]);
        let wireless = Props::from([("AccessPoints".into(), paths.to_variant()), ("ActiveAccessPoint".into(), first.to_variant())]);
        let mut all = Objects::from([("/d/1".into(), HashMap::from([(DEVICE.into(), device), (WIRELESS.into(), wireless)]))]);
        for (i, (name, flags, rsn, strength)) in points.iter().enumerate() {
            let p = Props::from([
                ("Ssid".into(), name.to_variant()),
                ("Flags".into(), flags.to_variant()),
                ("WpaFlags".into(), 0u32.to_variant()),
                ("RsnFlags".into(), rsn.to_variant()),
                ("Mode".into(), INFRASTRUCTURE.to_variant()),
                ("Strength".into(), strength.to_variant()),
            ]);
            all.insert(format!("/ap/{i}"), HashMap::from([(POINT.into(), p)]));
        }
        all
    }
    /// The same with a connection that is the way to the internet.
    fn connected(mut all: Objects, kind: &str, connectivity: u32) -> Objects {
        let root = Props::from([("PrimaryConnection".into(), path("/a/1").unwrap().to_variant()), ("Connectivity".into(), connectivity.to_variant())]);
        let active = Props::from([
            ("Type".into(), kind.to_variant()),
            ("Id".into(), "the profile".to_variant()),
            ("State".into(), 2u32.to_variant()),
            ("Devices".into(), vec![path("/d/1").unwrap()].to_variant()),
            ("SpecificObject".into(), path("/ap/0").unwrap().to_variant()),
        ]);
        all.insert(NM_PATH.into(), HashMap::from([(NM.into(), root)]));
        all.insert("/a/1".into(), HashMap::from([(ACTIVE.into(), active)]));
        all
    }

    #[test]
    fn flags_tell_how_to_get_in() {
        assert_eq!(key(0, 0, 0), Key::Open);
        assert_eq!(key(1, 0, 0x188), Key::Psk, "WPA2");
        assert_eq!(key(1, 0x144, 0), Key::Psk, "the first WPA");
        assert_eq!(key(1, 0, 0x588), Key::Psk, "WPA2 and WPA3");
        assert_eq!(key(1, 0, 0x488), Key::Sae, "WPA3");
        assert_eq!((key(1, 0, 0x888), key(0, 0, 0x1000)), (Key::Owe, Key::Owe));
        assert_eq!((key(1, 0, 0x288), key(1, 0, 0x2088), key(1, 0, 0)), (Key::Other, Key::Other, Key::Other), "for companies, and WEP");
    }
    #[test]
    fn strength_in_bars() {
        assert_eq!([0, 19, 20, 39, 40, 50, 79, 80, 100].map(bars), [0, 0, 1, 1, 2, 3, 3, 4, 4]);
    }
    #[test]
    fn the_list_has_every_name_once() {
        let all = world(ACTIVATED, &[(b"home", 1, 0x188, 40), (b"home", 1, 0x188, 90), (b"cafe", 0, 0, 70), (b"cafe", 1, 0x188, 10), (b"", 1, 0x188, 99), (b"\0\0", 0, 0, 99), (b"far", 0, 0, 5)]);
        let known = [
            Known { path: "/s/old".into(), ssid: b"home".to_vec(), used: 1 },
            Known { path: "/s/new".into(), ssid: b"home".to_vec(), used: 9 },
            Known { path: "/s/far".into(), ssid: b"far".to_vec(), used: 0 },
        ];
        let l = entries(&all, &known);
        assert_eq!(
            l.iter().map(|e| (e.wifi.ssid.as_str(), e.wifi.signal, e.wifi.secure, e.wifi.known, e.wifi.connected)).collect::<Vec<_>>(),
            [("home", 90, true, true, true), ("far", 5, false, true, false), ("cafe", 70, true, false, false)]
        );
        assert_eq!((l[0].wifi.profile.as_str(), l[0].point.as_str(), l[2].key), ("/s/new", "/ap/1", Key::Psk));
    }
    #[test]
    fn a_name_need_not_be_text() {
        let raw = b"caf\xe9\xff";
        let l = entries(&world(30, &[(raw, 1, 0x188, 50)]), &[]);
        assert_eq!((l[0].wifi.ssid.as_str(), l[0].ssid.as_slice(), l[0].wifi.connected), ("caf\u{fffd}\u{fffd}", raw.as_slice(), false));
        let s = profile_for(&l[0].ssid, "secret12", l[0].key, None).unwrap();
        assert_eq!(prop::<Vec<u8>>(&s["802-11-wireless"], "ssid").unwrap(), raw);
    }
    #[test]
    fn says_what_the_connection_is() {
        let of = |all: &Objects| {
            let mut n = Net { name: "before".into(), ..Default::default() };
            status(&mut n, all);
            (n.online, n.name, n.wireless, n.bars)
        };
        let air = || world(ACTIVATED, &[(b"home", 1, 0x188, 60)]);
        assert_eq!(of(&connected(air(), "802-11-wireless", 4)), (true, "home".into(), true, 3));
        assert_eq!(of(&connected(air(), "802-11-wireless", 2)), (false, "home".into(), true, 3), "a page to sign in on");
        assert_eq!(of(&connected(air(), "802-3-ethernet", 0)), (true, "the profile".into(), false, 4));
        assert_eq!(of(&air()), (false, String::new(), false, 0));
    }
    #[test]
    fn open_networks_are_never_joined_unasked() {
        for k in [Key::Open, Key::Owe] {
            let s = profile_for(b"open", "", k, None).unwrap();
            assert_eq!(prop::<bool>(&s["connection"], "autoconnect"), Some(false));
            assert_eq!(s.get(SECURITY).and_then(|s| prop::<String>(s, "key-mgmt")), (k == Key::Owe).then(|| "owe".to_string()));
        }
    }
    #[test]
    fn networks_with_a_password() {
        for (k, how) in [(Key::Psk, "wpa-psk"), (Key::Sae, "sae")] {
            let s = profile_for(b"home", "p&<w\">", k, Some("me")).unwrap();
            assert_eq!((prop::<String>(&s[SECURITY], "key-mgmt").unwrap(), prop::<String>(&s[SECURITY], "psk").unwrap()), (how.into(), "p&<w\">".into()));
            assert_eq!((s["connection"].get("autoconnect"), prop::<Vec<String>>(&s["connection"], "permissions").unwrap()), (None, vec!["user:me:".to_string()]));
            assert!(profile_for(b"home", "", k, None).is_none());
        }
        assert!(profile_for(b"corp", "secret", Key::Other, None).is_none());
    }
    #[test]
    fn joining_ends_with_an_address_a_refusal_or_silence() {
        let now = Instant::now();
        let j = Join { ssid: "home".into(), active: "/a/1".into(), until: now + Duration::from_secs(1), typed: true, forget: None };
        let at = |state| {
            let mut all = connected(world(state, &[(b"home", 1, 0x188, 60)]), "802-11-wireless", 4);
            all.get_mut("/a/1").unwrap().get_mut(ACTIVE).unwrap().insert("State".into(), 1u32.to_variant());
            all
        };
        assert_eq!((outcome(&at(50), &j, now), outcome(&at(50), &j, now + Duration::from_secs(2))), (None, Some(false)));
        assert_eq!(outcome(&at(60), &j, now), None, "it fetches the password it was given");
        assert_eq!((outcome(&at(IP_CONFIG), &j, now), outcome(&at(ACTIVATED), &j, now)), (Some(true), Some(true)));
        assert_eq!(outcome(&world(30, &[]), &j, now), Some(false), "given up");
        let mut last = at(ACTIVATED);
        last.get_mut("/d/1").unwrap().get_mut(DEVICE).unwrap().insert("ActiveConnection".into(), path("/a/0").unwrap().to_variant());
        assert_eq!(outcome(&last, &j, now), None, "still about the last network");
    }
    #[test]
    fn a_missing_end_of_the_search_leaves_other_requests_free_and_still_updates_the_list() {
        let (tx, rx) = channel();
        tx.send(Cmd::Disconnect).unwrap();
        assert!(matches!(next(&rx, Some(Instant::now() + Duration::from_secs(4))), Some(Cmd::Disconnect)));
        assert!(matches!(next(&rx, Some(Instant::now())), Some(Cmd::Refresh)));
    }
    #[test]
    fn paired_things_and_their_batteries() {
        let thing = |name: &str, address: &str, paired: bool, on: bool, level: Option<u8>| {
            let d = Props::from([("Alias".into(), name.to_variant()), ("Address".into(), address.to_variant()), ("Paired".into(), paired.to_variant()), ("Connected".into(), on.to_variant())]);
            let mut o = HashMap::from([(DEVICE1.to_string(), d)]);
            o.extend(level.map(|l| (BATTERY.to_string(), Props::from([("Percentage".into(), l.to_variant())]))));
            o
        };
        let all = Objects::from([
            ("/1".into(), thing("keys", "AA:01", true, true, None)),
            ("/2".into(), thing("Buds", "AA:02", true, true, Some(80))),
            ("/3".into(), thing("Away", "AA:03", true, false, Some(10))),
            ("/4".into(), thing("Stranger", "AA:04", false, false, None)),
        ]);
        let b = |name: &str, connected, battery| Bluetooth { name: name.into(), connected, battery, audio: false };
        assert_eq!(paired(&all, || vec![("aa:01".into(), 55)]), [b("Buds", true, Some(80)), b("keys", true, Some(55)), b("Away", false, None)]);
    }
    #[test]
    fn what_plays_can_be_connected() {
        let of = |uuids: &[&str]| plays(&Props::from([("UUIDs".into(), uuids.to_variant())]));
        assert!(of(&["00001800-0000-1000-8000-00805f9b34fb", "0000110B-0000-1000-8000-00805f9b34fb"]), "headphones");
        assert!(!of(&["0000110a-0000-1000-8000-00805f9b34fb", "0000111f-0000-1000-8000-00805f9b34fb"]), "a phone");
        assert!(!of(&["00001812-0000-1000-8000-00805f9b34fb"]) && !plays(&Props::new()), "a mouse, and one that says nothing");
    }
    #[test]
    fn a_device_is_found_by_its_name() {
        let thing = |name: &str, address: &str, paired: bool, on: bool| {
            HashMap::from([(
                DEVICE1.to_string(),
                Props::from([("Alias".into(), name.to_variant()), ("Address".into(), address.to_variant()), ("Paired".into(), paired.to_variant()), ("Connected".into(), on.to_variant())]),
            )])
        };
        let all = Objects::from([
            ("/1".into(), thing("Buds", "AA:01", true, false)),
            ("/2".into(), thing("Buds", "AA:02", true, true)),
            ("/3".into(), thing("Stranger", "AA:03", false, false)),
            ("/".into(), HashMap::new()),
        ]);
        assert_eq!(device(&all, "Buds"), Some(("/2", "AA:02".into())));
        assert_eq!((device(&all, "Stranger"), device(&all, "buds")), (None, None));
    }
    #[test]
    fn a_device_has_its_time_to_answer() {
        let now = Instant::now();
        let l = Link { number: 2, name: "Buds".into(), address: "AA:02".into(), on: true, until: now + Duration::from_secs(12) };
        assert_eq!((linked(&l, None, now), linked(&l, Some((1, true)), now)), (None, None), "the one before is no answer");
        assert_eq!((linked(&l, Some((2, true)), now), linked(&l, Some((2, false)), now)), (Some(true), Some(false)));
        assert_eq!(linked(&l, None, now + Duration::from_secs(12)), Some(false));
    }
}
