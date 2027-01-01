//! Icons that programs keep in the notification area. Here they are objects on the session bus (StatusNotifierItem),
//! and one program, the watcher, keeps the list of them. Mostly that is the extension `ubuntu-appindicators`, whose
//! list we read. When nobody is the watcher, we are, until somebody else wants to be.
mod menu;
mod picture;

pub use menu::{Mark, MenuItem};

use crate::image::Pixels;
use crate::util::{self, RECT};
use crate::{bridge, Post};
use gio::prelude::*;
use gio::{DBusCallFlags, DBusConnection, DBusError, DBusSignalFlags, DBusSignalRef, SignalSubscription};
use glib::Variant;
use std::cell::RefCell;
use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const ITEM: &str = "org.kde.StatusNotifierItem";
const ITEM_PATH: &str = "/StatusNotifierItem";
/// Where the library of Ubuntu puts all icons of a program.
const AYATANA: &str = "/org/ayatana/NotificationItem";
const BUS: &str = "org.freedesktop.DBus";
const BUS_PATH: &str = "/org/freedesktop/DBus";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const PATIENCE: i32 = 5000;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Icon {
    /// A number of our own, never used again. The icon keeps it as long as it is there.
    pub hwnd: isize,
    /// Addresses, list positions and tooltips can all change during a session.
    pub pin_key: String,
    pub tip: String,
    pub image: Option<Arc<Pixels>>,
    pub hidden: bool,
    /// The program on the bus, and the object there.
    owner: String,
    path: String,
    pid: u32,
    menu: Option<String>,
    /// Where the program keeps pictures of its own.
    folder: String,
    can: Can,
}
/// What an icon understands.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Can {
    activate: bool,
    /// It takes the permission to come to the front.
    token: bool,
    /// It was made with the library of Ubuntu, which has its own middle click and turns the wheel the other way.
    ayatana: bool,
    /// The program says that a menu is all there is.
    only_menu: bool,
}

impl Icon {
    pub fn available(&self) -> bool {
        !self.hidden && !self.of_windows() && self.image.is_some()
    }

    /// What the desktop itself puts there. GNOME puts nothing: volume, network and battery are part of its top bar.
    pub fn of_windows(&self) -> bool {
        false
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Icons(Vec<Icon>),
    /// An old-style balloon: icon owner, title, text. Icons on the bus have none, their programs send notifications.
    Balloon {
        hwnd: isize,
        title: String,
        body: String,
    },
}

/// What a watcher calls an icon: the name of a program, a path at whoever is asking, or both, written together in
/// one of two ways.
fn address(service: &str, sender: &str) -> Option<(String, String)> {
    let (name, path) = match service.find(['@', '/']) {
        Some(0) => (sender, service),
        Some(at) => (&service[..at], service[at..].trim_start_matches('@')),
        None => (service, ITEM_PATH),
    };
    (gio::dbus_is_name(name) && Variant::is_object_path(path)).then(|| (name.into(), path.into()))
}

/// Which program a process is, in a way that is the same after a restart.
fn program(exe: &str, line: &str) -> String {
    const READERS: [&str; 10] = ["python", "gjs", "node", "perl", "ruby", "java", "electron", "mono", "bash", "sh"];
    let stem = util::file_stem(exe).to_lowercase();
    let version = |c: char| c.is_ascii_digit() || c == '.' || c == '-';
    if READERS.contains(&stem.trim_end_matches(version)) {
        // It only runs a program, the one named first.
        if let Some(script) = line.split('\0').skip(1).find(|a| !a.is_empty() && !a.starts_with('-')) {
            return util::file_stem(script).to_lowercase();
        }
    }
    stem
}
/// A program in a Flatpak sandbox speaks through a helper, which knows for whom: the id of the app and of the sandbox.
fn sandbox(info: &str) -> Option<(String, String)> {
    let f = glib::KeyFile::new();
    f.load_from_data(info, glib::KeyFileFlags::NONE).ok()?;
    Some((f.string("Application", "name").ok()?.to_lowercase(), f.string("Instance", "instance-id").ok()?.into()))
}
/// The program behind a connection and its process. The process is 0 if it cannot be known.
fn who(pid: u32) -> (String, u32) {
    if let Some((app, id)) = std::fs::read_to_string(format!("/proc/{pid}/root/.flatpak-info")).ok().and_then(|t| sandbox(&t)) {
        let inside = || -> Option<u32> {
            let t = std::fs::read_to_string(glib::user_runtime_dir().join(".flatpak").join(id).join("bwrapinfo.json")).ok()?;
            serde_json::from_str::<serde_json::Value>(&t).ok()?["child-pid"].as_u64().map(|p| p as u32)
        };
        return (app, inside().unwrap_or(0));
    }
    let line = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
    (program(&util::process_path(pid).unwrap_or_default(), &String::from_utf8_lossy(&line)), pid)
}
fn pin_key(program: &str, id: &str, pid: u32) -> String {
    // Some put the number of their process into the id.
    let id = if pid > 9 { id.replace(&pid.to_string(), "") } else { id.to_string() };
    format!("app:{program}:{id}")
}

/// Tooltips may have a little HTML in them.
fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        let tag = &rest[at + 1..];
        let end = tag.find(['<', '>']).filter(|end| tag[*end..].starts_with('>'));
        match end.filter(|_| tag.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/')) {
            Some(end) => {
                if tag[..end].starts_with("br") || tag[..end].starts_with("/p") {
                    out.push('\n');
                }
                rest = &tag[end + 1..];
            }
            None => {
                out.push('<');
                rest = tag;
            }
        }
    }
    out.push_str(rest);
    [("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&#39;", "'"), ("&apos;", "'"), ("&nbsp;", " "), ("&amp;", "&")].iter().fold(out, |s, (from, to)| s.replace(from, to)).trim().to_string()
}

type Said = HashMap<String, Variant>;
fn text(said: &Said, key: &str) -> String {
    util::beginning(said.get(key).and_then(|v| v.str()).unwrap_or_default().trim()).to_string()
}
/// The best a program has to say about its icon.
fn tip(said: &Said) -> String {
    let urgent = text(said, "Status") == "NeedsAttention";
    let of_tip = |n: usize| said.get("ToolTip").and_then(|t| t.try_child_value(n)).and_then(|v| v.str().map(|s| util::beginning(&plain(s)).to_string())).unwrap_or_default();
    let mut lines = [of_tip(2), of_tip(3)].into_iter().filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n");
    for key in [if urgent { "AttentionAccessibleDesc" } else { "IconAccessibleDesc" }, "Title", "Id"] {
        if lines.is_empty() {
            lines = text(said, key);
        }
    }
    // Text that Ubuntu shows next to the icon, such as a temperature.
    let label = text(said, "XAyatanaLabel");
    if label.is_empty() || lines.contains(&label) {
        lines
    } else {
        format!("{label}\n{lines}")
    }
}
/// Everything that can change the picture.
const PICTURES: [&str; 8] = ["Status", "IconThemePath", "IconName", "IconPixmap", "AttentionIconName", "AttentionIconPixmap", "OverlayIconName", "OverlayIconPixmap"];
fn picture_of(said: &Said) -> Option<Pixels> {
    let pair = |what: &str| (text(said, &format!("{what}Name")), said.get(&format!("{what}Pixmap")).cloned());
    let s = picture::Source { normal: pair("Icon"), attention: pair("AttentionIcon"), overlay: pair("OverlayIcon"), folder: text(said, "IconThemePath") };
    picture::picture(&s, text(said, "Status") == "NeedsAttention")
}
fn menu_path(said: &Said) -> Option<String> {
    // Qt has a path for "none".
    Some(text(said, "Menu")).filter(|p| p.len() > 1 && p != "/NO_DBUSMENU" && Variant::is_object_path(p))
}

struct Item {
    icon: Icon,
    /// The name it was registered with. When that is gone, so is the icon.
    name: String,
    program: String,
    said: Said,
    /// The picture has to be made again even if its name is the same.
    redraw: bool,
    reading: bool,
    again: bool,
    _ears: Vec<SignalSubscription>,
}
impl Item {
    fn learn(&mut self, said: Said) {
        let same = PICTURES.iter().all(|k| said.get(*k) == self.said.get(*k));
        let i = &mut self.icon;
        if !same || std::mem::take(&mut self.redraw) {
            let p = picture_of(&said);
            if i.image.as_deref() != p.as_ref() {
                i.image = p.map(Arc::new);
            }
        }
        i.pin_key = pin_key(&self.program, &text(&said, "Id"), i.pid);
        i.tip = tip(&said);
        i.hidden = text(&said, "Status") == "Passive";
        i.menu = menu_path(&said);
        i.folder = text(&said, "IconThemePath");
        i.can.only_menu = said.get("ItemIsMenu").and_then(|v| v.get()).unwrap_or(false);
        self.said = said;
    }
}

struct Host {
    bus: DBusConnection,
    post: Post<Event>,
    items: Vec<Item>,
    shown: Vec<Icon>,
    /// We are the watcher.
    ours: bool,
}
thread_local!(static HOST: RefCell<Option<Host>> = const { RefCell::new(None) });
fn with<R>(f: impl FnOnce(&mut Host) -> R) -> Option<R> {
    HOST.with_borrow_mut(|h| h.as_mut().map(f))
}
fn with_item<R>(number: isize, f: impl FnOnce(&mut Item) -> R) -> Option<R> {
    with(|h| h.items.iter_mut().find(|i| i.icon.hwnd == number).map(f)).flatten()
}

/// The loop of our thread, by which others reach it.
static LOOP: Mutex<Option<glib::MainLoop>> = Mutex::new(None);
static WANTED: AtomicBool = AtomicBool::new(false);
static ALIVE: AtomicBool = AtomicBool::new(false);
static NUMBER: AtomicIsize = AtomicIsize::new(1);

/// Do something on our thread, which waits for programs so that nobody else has to.
fn there<F: Future<Output = ()> + 'static>(f: impl FnOnce() -> F + Send + 'static) {
    if let Some(l) = LOOP.lock().unwrap().as_ref() {
        l.context().invoke(move || here(f()));
    }
}
fn here(f: impl Future<Output = ()> + 'static) {
    glib::MainContext::ref_thread_default().spawn_local(f);
}

async fn ask(to: &str, path: &str, interface: &str, method: &str, args: Option<Variant>) -> std::result::Result<Variant, glib::Error> {
    let Some(bus) = with(|h| h.bus.clone()) else { return Err(glib::Error::new(gio::IOErrorEnum::Closed, "the tray has stopped")) };
    bus.call_future(Some(to), path, interface, method, args.as_ref(), None, DBusCallFlags::NO_AUTO_START, PATIENCE).await
}
/// There is no such icon any more, as opposed to a program that is only slow.
fn gone(e: &glib::Error) -> bool {
    [DBusError::ServiceUnknown, DBusError::NameHasNoOwner, DBusError::UnknownObject, DBusError::UnknownInterface].iter().any(|k| e.matches(*k))
}

/// When a program came to the bus: it counts everybody who does. `:1.42` is the 42nd.
fn came(owner: &str) -> (u64, u64) {
    let mut n = owner.trim_start_matches(':').split('.').map(|n| n.parse().unwrap_or(u64::MAX));
    (n.next().unwrap_or(u64::MAX), n.next().unwrap_or(u64::MAX))
}
/// Tell the shell if anything is different.
fn tell() {
    let news = with(|h| {
        let mut v: Vec<Icon> = h.items.iter().filter(|i| !i.said.is_empty()).map(|i| i.icon.clone()).collect();
        // Who answers first is a matter of luck, and the order would be another one after each start.
        v.sort_by_key(|i| came(&i.owner));
        (v != h.shown).then(|| {
            h.shown = v.clone();
            (h.post.clone(), v)
        })
    });
    if let Some((post, v)) = news.flatten() {
        post(Event::Icons(v));
    }
}
/// As the watcher, tell other bars, of which there may be some.
fn announce(signal: &str, about: Option<String>) {
    with(|h| {
        if h.ours {
            let _ = h.bus.emit_signal(None, WATCHER_PATH, WATCHER, signal, about.map(|a| (a,).to_variant()).as_ref());
        }
    });
}
fn remove(number: isize) {
    let item = with(|h| h.items.iter().position(|i| i.icon.hwnd == number).map(|at| h.items.remove(at))).flatten();
    if let Some(i) = item {
        announce("StatusNotifierItemUnregistered", Some(format!("{}{}", i.name, i.icon.path)));
        tell();
    }
}

async fn add(name: String, path: String) {
    let owner = if name.starts_with(':') {
        name.clone()
    } else {
        match ask(BUS, BUS_PATH, BUS, "GetNameOwner", Some((&name,).to_variant())).await {
            Ok(r) => r.child_get(0),
            Err(_) => return,
        }
    };
    let pid = ask(BUS, BUS_PATH, BUS, "GetConnectionUnixProcessID", Some((&owner,).to_variant())).await.ok().and_then(|r| r.try_child_get::<u32>(0).ok().flatten());
    let (program, pid) = pid.map(who).unwrap_or_default();
    let can = abilities(&owner, &path).await;
    let new = with(|h| {
        if let Some(i) = h.items.iter().find(|i| i.icon.owner == owner && i.icon.path == path) {
            return (i.icon.hwnd, false);
        }
        let number = NUMBER.fetch_add(1, SeqCst);
        let ears = listen(&h.bus, number, &name, &owner, &path);
        let icon = Icon { hwnd: number, owner, path: path.clone(), pid, can, ..Default::default() };
        h.items.push(Item { icon, name: name.clone(), program, said: Said::new(), redraw: true, reading: false, again: false, _ears: ears });
        (number, true)
    });
    let Some((number, new)) = new else { return };
    if new {
        announce("StatusNotifierItemRegistered", Some(format!("{name}{path}")));
    }
    // One that registers again has started anew.
    refresh(number, true);
}
/// Not every icon can do everything, and the menu has to open for those that cannot be activated.
async fn abilities(owner: &str, path: &str) -> Can {
    let xml = ask(owner, path, "org.freedesktop.DBus.Introspectable", "Introspect", None).await.ok().and_then(|r| r.try_child_get::<String>(0).ok().flatten());
    let known = xml.and_then(|x| gio::DBusNodeInfo::for_xml(&x).ok()).and_then(|n| n.lookup_interface(ITEM));
    let has = |method: &str| known.as_ref().map(|i| i.lookup_method(method).is_some());
    // One that does not describe itself is tried.
    Can { activate: has("Activate") != Some(false), token: has("ProvideXdgActivationToken") == Some(true), ayatana: has("XAyatanaSecondaryActivate") == Some(true), only_menu: false }
}
fn listen(bus: &DBusConnection, number: isize, name: &str, owner: &str, path: &str) -> Vec<SignalSubscription> {
    let vanished = move |s: DBusSignalRef| {
        if s.parameters.try_child_get::<String>(2).is_ok_and(|new| new.is_some_and(|n| n.is_empty())) {
            remove(number);
        }
    };
    // They all say only that something is new, and even where they say what, the rest may have changed too.
    let changed = move |s: DBusSignalRef| refresh(number, s.signal_name.contains("Icon"));
    vec![
        bus.subscribe_to_signal(Some(BUS), Some(BUS), Some("NameOwnerChanged"), Some(BUS_PATH), Some(name), DBusSignalFlags::NONE, vanished),
        bus.subscribe_to_signal(Some(owner), Some(ITEM), None, Some(path), None, DBusSignalFlags::NONE, changed),
        bus.subscribe_to_signal(Some(owner), Some(PROPERTIES), Some("PropertiesChanged"), Some(path), Some(ITEM), DBusSignalFlags::NONE, changed),
    ]
}

/// Read an icon again. What happens until the answer is there leads to only one more question.
fn refresh(number: isize, redraw: bool) {
    let free = with_item(number, |i| {
        i.redraw |= redraw;
        i.again = true;
        !std::mem::replace(&mut i.reading, true)
    });
    if free == Some(true) {
        here(async move {
            let mut failed = 0;
            while with_item(number, |i| std::mem::take(&mut i.again)) == Some(true) {
                // Programs change the picture, the tooltip and the state one after the other.
                glib::timeout_future(Duration::from_millis(if failed == 0 { 40 } else { 1000 })).await;
                if !read(number).await && failed < 3 {
                    failed += 1;
                    with_item(number, |i| i.again = true);
                }
            }
            with_item(number, |i| i.reading = false);
        });
    }
}
/// Make all pictures again.
fn redraw() {
    let all = with(|h| h.items.iter().map(|i| i.icon.hwnd).collect::<Vec<_>>());
    all.into_iter().flatten().for_each(|n| refresh(n, true));
}
/// Whether there was an answer that makes sense. Some programs register before they know what they are.
async fn read(number: isize) -> bool {
    let Some((owner, path, known)) = with_item(number, |i| (i.icon.owner.clone(), i.icon.path.clone(), !i.said.is_empty())) else { return true };
    let said = match ask(&owner, &path, PROPERTIES, "GetAll", Some((ITEM,).to_variant())).await {
        Ok(r) => r.try_child_get::<Said>(0).ok().flatten().unwrap_or_default(),
        // Many say this about an object they have taken away. Before the first answer it may be yet to come.
        Err(e) if gone(&e) || (known && e.matches(DBusError::UnknownMethod)) => {
            remove(number);
            return true;
        }
        Err(_) => return false,
    };
    if text(&said, "Id").is_empty() {
        return false;
    }
    with_item(number, |i| i.learn(said));
    tell();
    true
}

/// Somebody is the watcher now. If it is not us, take over the list, and say that there is somebody to show it to.
async fn meet(watcher: String) {
    if with(|h| h.bus.unique_name().is_some_and(|n| n == watcher)) != Some(false) {
        return;
    }
    let host = format!("org.kde.StatusNotifierHost-{}", std::process::id());
    // The extension of Ubuntu refuses this, for it is a bar itself, but its list is open to all.
    let _ = ask(WATCHER, WATCHER_PATH, WATCHER, "RegisterStatusNotifierHost", Some((host,).to_variant())).await;
    let Ok(r) = ask(WATCHER, WATCHER_PATH, PROPERTIES, "Get", Some((WATCHER, "RegisteredStatusNotifierItems").to_variant())).await else { return };
    let list: Vec<String> = r.child_value(0).as_variant().and_then(|v| v.get()).unwrap_or_default();
    // One after the other, so they keep their order.
    for (name, path) in list.iter().filter_map(|s| address(s, &watcher)) {
        add(name, path).await;
    }
}
/// As a new watcher, look for icons whose programs do not register a second time.
async fn seek() {
    let Ok(r) = ask(BUS, BUS_PATH, BUS, "ListNames", None).await else { return };
    let me = with(|h| h.bus.unique_name()).flatten().unwrap_or_default();
    let names: Vec<String> = r.try_child_get(0).ok().flatten().unwrap_or_default();
    for name in names.into_iter().filter(|n| n.starts_with(':') && *n != me) {
        here(async move {
            if ask(&name, ITEM_PATH, PROPERTIES, "Get", Some((ITEM, "Id").to_variant())).await.is_ok() {
                add(name.clone(), ITEM_PATH.into()).await;
            }
            let Ok(r) = ask(&name, AYATANA, "org.freedesktop.DBus.Introspectable", "Introspect", None).await else { return };
            let xml: String = r.try_child_get(0).ok().flatten().unwrap_or_default();
            let Ok(node) = gio::DBusNodeInfo::for_xml(&xml) else { return };
            for path in node.nodes().iter().filter_map(|n| n.path()) {
                add(name.clone(), format!("{AYATANA}/{path}")).await;
            }
        });
    }
}

const XML: &str = r#"<node><interface name="org.kde.StatusNotifierWatcher">
<method name="RegisterStatusNotifierItem"><arg name="service" type="s" direction="in"/></method>
<method name="RegisterStatusNotifierHost"><arg name="service" type="s" direction="in"/></method>
<property name="RegisteredStatusNotifierItems" type="as" access="read"/>
<property name="IsStatusNotifierHostRegistered" type="b" access="read"/>
<property name="ProtocolVersion" type="i" access="read"/>
<signal name="StatusNotifierItemRegistered"><arg type="s"/></signal>
<signal name="StatusNotifierItemUnregistered"><arg type="s"/></signal>
<signal name="StatusNotifierHostRegistered"/>
<signal name="StatusNotifierHostUnregistered"/>
</interface></node>"#;

/// The watcher itself. It is there all the time and is asked once the name is ours.
fn watcher(bus: &DBusConnection) -> std::result::Result<gio::RegistrationId, glib::Error> {
    let node = gio::DBusNodeInfo::for_xml(XML)?;
    let interface = node.lookup_interface(WATCHER).ok_or_else(|| glib::Error::new(gio::IOErrorEnum::NotFound, WATCHER))?;
    bus.register_object(WATCHER_PATH, &interface)
        .method_call(|_, sender, _, _, method, args, answer| {
            let service = args.child_value(0);
            match address(service.str().unwrap_or_default(), sender.unwrap_or_default()) {
                Some((name, path)) if method == "RegisterStatusNotifierItem" => here(add(name, path)),
                None if method == "RegisterStatusNotifierItem" => return answer.return_error(DBusError::InvalidArgs, "neither a name nor a path"),
                _ => {}
            }
            answer.return_value(None);
        })
        .property(|_, _, _, _, name| match name {
            "RegisteredStatusNotifierItems" => with(|h| h.items.iter().map(|i| format!("{}{}", i.name, i.icon.path)).collect::<Vec<_>>()).unwrap_or_default().to_variant(),
            "IsStatusNotifierHostRegistered" => true.to_variant(),
            _ => 0i32.to_variant(),
        })
        .build()
}

fn run(post: Post<Event>, main: &glib::MainLoop) -> std::result::Result<(), glib::Error> {
    let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)?;
    HOST.set(Some(Host { bus: bus.clone(), post, items: vec![], shown: vec![], ours: false }));
    let object = watcher(&bus)?;

    let look = util::settings("org.gnome.desktop.interface", "icon-theme");
    if let Some(s) = &look {
        s.connect_changed(Some("icon-theme"), |_, _| redraw());
        // Changes are only reported of what has been read.
        s.string("icon-theme");
    }

    let heard = |s: DBusSignalRef| {
        // Our own list is known.
        if with(|h| h.ours) != Some(false) {
            return;
        }
        let Some((name, path)) = s.parameters.try_child_get::<String>(0).ok().flatten().and_then(|t| address(&t, s.sender_name)) else { return };
        match s.signal_name {
            "StatusNotifierItemRegistered" => here(add(name, path)),
            "StatusNotifierItemUnregistered" => {
                let number = with(|h| h.items.iter().find(|i| (i.name == name || i.icon.owner == name) && i.icon.path == path).map(|i| i.icon.hwnd));
                number.flatten().into_iter().for_each(remove);
            }
            _ => {}
        }
    };
    let ears = bus.subscribe_to_signal(Some(WATCHER), Some(WATCHER), None, Some(WATCHER_PATH), None, DBusSignalFlags::NONE, heard);
    let watch = gio::bus_watch_name_on_connection(&bus, WATCHER, gio::BusNameWatcherFlags::NONE, |_, _, owner| here(meet(owner.to_string())), |_, _| {});
    // A watcher asks for a name to know when a bar is gone.
    let host = gio::bus_own_name_on_connection(&bus, &format!("org.kde.StatusNotifierHost-{}", std::process::id()), gio::BusNameOwnerFlags::NONE, |_, _| {}, |_, _| {});
    // In line behind whoever is the watcher, and out of the way for whoever insists.
    let name = gio::bus_own_name_on_connection(
        &bus,
        WATCHER,
        gio::BusNameOwnerFlags::ALLOW_REPLACEMENT,
        |_, _| {
            with(|h| h.ours = true);
            announce("StatusNotifierHostRegistered", None);
            here(seek());
        },
        |_, _| {
            with(|h| h.ours = false);
        },
    );

    *LOOP.lock().unwrap() = Some(main.clone());
    if WANTED.load(SeqCst) {
        main.run();
    }
    *LOOP.lock().unwrap() = None;

    announce("StatusNotifierHostUnregistered", None);
    gio::bus_unown_name(name);
    gio::bus_unown_name(host);
    gio::bus_unwatch_name(watch);
    let _ = bus.unregister_object(object);
    drop((ears, look));
    let _ = bus.flush_sync(gio::Cancellable::NONE);
    Ok(())
}

/// Start collecting icons.
pub fn start(post: Post<Event>) {
    WANTED.store(true, SeqCst);
    if ALIVE.swap(true, SeqCst) {
        return;
    }
    util::thread("tray", move || {
        let context = glib::MainContext::new();
        let main = glib::MainLoop::new(Some(&context), false);
        match context.with_thread_default(|| run(post, &main)) {
            Ok(Err(e)) => eprintln!("no tray icons: {e}"),
            Err(e) => eprintln!("no tray icons: {e}"),
            Ok(Ok(())) => {}
        }
        // Dropped outside the borrow, for what it holds on to may want to look at it.
        drop(HOST.take());
        // What is still on its way has to be put away on this thread.
        while context.iteration(false) {}
        ALIVE.store(false, SeqCst);
    });
}
/// The colour of the text around the icons, as 0xRRGGBB, for those that are drawn in one colour.
pub fn ink(rgb: u32) {
    if picture::INK.swap(rgb, SeqCst) != rgb {
        there(|| async { redraw() });
    }
}

/// Give the list back to whoever wants it next.
pub fn stop() {
    WANTED.store(false, SeqCst);
    if let Some(l) = LOOP.lock().unwrap().clone() {
        l.context().invoke(move || l.quit());
    }
    for _ in 0..100 {
        if !ALIVE.load(SeqCst) {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Click {
    Left,
    /// The second click; the first was already sent.
    Double,
    Right,
    Middle,
}

/// The time as programs know it from their own clicks.
fn moment() -> u32 {
    (glib::monotonic_time() / 1000) as u32
}
/// Let a program come to the front, which only GNOME Shell can allow.
async fn permit(i: &Icon) {
    if i.can.token {
        if let Some(token) = bridge::call("desk.token", serde_json::Value::Null).ok().and_then(|v| v.as_str().map(String::from)) {
            let _ = ask(&i.owner, &i.path, ITEM, "ProvideXdgActivationToken", Some((token,).to_variant())).await;
        }
    }
}
async fn send(i: &Icon, method: &str, args: Variant) {
    match ask(&i.owner, &i.path, ITEM, method, Some(args)).await {
        Err(e) if gone(&e) => remove(i.hwnd),
        // It did not say so before. From now on its menu opens instead.
        Err(e) if method == "Activate" && e.matches(DBusError::UnknownMethod) => {
            with_item(i.hwnd, |i| i.icon.can.activate = false);
            tell();
        }
        _ => {}
    }
}

/// Tell the icon's owner it was clicked at a point on screen. `_place`: where the icon itself is, which no program
/// can ask for here. If `shows_menu`, the click is for our own menu and not for this.
pub fn click(i: &Icon, c: Click, x: i32, y: i32, _place: RECT) {
    let i = i.clone();
    there(move || async move {
        let at = (x, y).to_variant();
        match c {
            Click::Right => send(&i, "ContextMenu", at).await,
            Click::Left if i.can.only_menu || !i.can.activate => send(&i, "ContextMenu", at).await,
            Click::Left => {
                permit(&i).await;
                send(&i, "Activate", at).await
            }
            // There is only one kind of click. A second one would hide the window that the first has shown.
            Click::Double => {}
            Click::Middle if i.can.ayatana => send(&i, "XAyatanaSecondaryActivate", (moment(),).to_variant()).await,
            Click::Middle => {
                permit(&i).await;
                send(&i, "SecondaryActivate", at).await
            }
        }
    });
}
/// Turn the wheel over an icon by whole notches, up or to the right.
pub fn scroll(i: &Icon, notches: i32, sideways: bool) {
    let i = i.clone();
    // Qt and Chromium count 120 for a notch, and up is more. The library of Ubuntu counts notches, and down is more.
    let delta = match (i.can.ayatana, sideways) {
        (true, false) => -notches,
        (true, true) => notches,
        _ => notches * 120,
    };
    there(move || async move { send(&i, "Scroll", (delta, if sideways { "horizontal" } else { "vertical" }).to_variant()).await });
}

/// Whether we have to show the menu of an icon after such a click. Programs hardly draw theirs themselves here.
pub fn shows_menu(i: &Icon, c: Click) -> bool {
    i.menu.is_some()
        && match c {
            Click::Right => true,
            Click::Left => i.can.only_menu || !i.can.activate,
            Click::Double | Click::Middle => false,
        }
}
/// Ask the program for the menu of its icon. That may take it a moment, so not on the thread of the interface.
pub fn menu(i: &Icon) -> Option<Vec<MenuItem>> {
    let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).ok()?;
    menu::read(&bus, &i.owner, i.menu.as_ref()?, &i.folder)
}
/// Something was chosen from that menu.
pub fn choose(i: &Icon, item: i32) {
    let i = i.clone();
    there(move || async move {
        let Some(path) = &i.menu else { return };
        permit(&i).await;
        let _ = ask(&i.owner, path, menu::INTERFACE, "Event", Some((item, "clicked", 0i32.to_variant(), moment()).to_variant())).await;
    });
}

pub fn owner_pid(i: &Icon) -> u32 {
    i.pid
}
/// As set for the mouse. Without that setting there are no double clicks.
pub fn double_click_time() -> Duration {
    const MOUSE: &str = "org.gnome.desktop.peripherals.mouse";
    util::settings(MOUSE, "double-click").map_or(Duration::ZERO, |s| Duration::from_millis(s.int("double-click").max(0) as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(all: &[(&str, Variant)]) -> Said {
        all.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
    }
    #[test]
    fn who_came_first_stands_first() {
        let mut v = [":1.102", "org.example.Name", ":1.9", ":2.1", ":1.47"];
        v.sort_by_key(|o| came(o));
        assert_eq!(v, [":1.9", ":1.47", ":1.102", ":2.1", "org.example.Name"]);
    }
    #[test]
    fn every_way_to_name_an_icon() {
        let a = |s: &str| address(s, ":1.7");
        let is = |n: &str, p: &str| Some((n.to_string(), p.to_string()));
        assert_eq!(a("/org/ayatana/NotificationItem/x"), is(":1.7", "/org/ayatana/NotificationItem/x"), "only a path");
        assert_eq!(a("org.kde.StatusNotifierItem-42-1"), is("org.kde.StatusNotifierItem-42-1", ITEM_PATH));
        assert_eq!(a(":1.54"), is(":1.54", ITEM_PATH));
        assert_eq!(a(":1.54@/org/ayatana/NotificationItem/x"), is(":1.54", "/org/ayatana/NotificationItem/x"), "as the extension of Ubuntu has it");
        assert_eq!(a(":1.54/StatusNotifierItem"), is(":1.54", ITEM_PATH), "as KDE has it");
        for wrong in ["", "@", "nothing", "a b/c", "/a//b", ":1.5@x"] {
            assert_eq!(a(wrong), None, "{wrong}");
        }
    }
    #[test]
    fn a_pin_survives_a_restart() {
        assert_eq!(program("/usr/share/discord/Discord", "/usr/share/discord/Discord\0--type=x\0"), "discord");
        assert_eq!(program("/usr/bin/python3.14", "/usr/bin/python3\0-O\0/usr/bin/Solaar\0--window=hide\0"), "solaar");
        assert_eq!(program("/usr/bin/gjs-console", "gjs\0-m\0/opt/a.js\0"), "gjs-console", "not one of the readers by name");
        assert_eq!(program("/usr/bin/python3", "python3\0"), "python3");
        // All programs made with Electron have the same id.
        let key = |exe, pid| pin_key(&program(exe, ""), "chrome_status_icon_1", pid);
        assert_ne!(key("/opt/a", 500), key("/opt/b", 500));
        assert_eq!(key("/opt/a", 500), key("/opt/a", 9500));
        assert_eq!(pin_key("dropbox", "dropbox-client-4242", 4242), pin_key("dropbox", "dropbox-client-977", 977));
        assert_eq!(pin_key("a", "icon 1", 1), "app:a:icon 1");
    }
    #[test]
    fn a_sandbox_names_its_app() {
        let info = "[Application]\nname=org.telegram.desktop\nruntime=runtime/x\n\n[Instance]\ninstance-id=2871233\n";
        assert_eq!(sandbox(info), Some(("org.telegram.desktop".into(), "2871233".into())));
        assert_eq!(sandbox("[Application]\n"), None);
    }
    #[test]
    fn the_tooltip_or_the_next_best() {
        let id = ("Id", "chat".to_variant());
        assert_eq!(tip(&said(std::slice::from_ref(&id))), "chat");
        let mut v = vec![id, ("Title", "Chat".to_variant()), ("IconAccessibleDesc", "2 messages".to_variant()), ("AttentionAccessibleDesc", "Now!".to_variant())];
        assert_eq!(tip(&said(&v)), "2 messages");
        v.push(("Status", "NeedsAttention".to_variant()));
        assert_eq!(tip(&said(&v)), "Now!");
        v.push(("ToolTip", ("", Vec::<(i32, i32, Vec<u8>)>::new(), "Chat", "<b>2</b> new<br/>from A &amp; B").to_variant()));
        assert_eq!(tip(&said(&v)), "Chat\n2 new\nfrom A & B");
        v.push(("XAyatanaLabel", "45°".to_variant()));
        assert_eq!(tip(&said(&v)), "45°\nChat\n2 new\nfrom A & B");
        assert_eq!(tip(&said(&[("Title", "ż".repeat(9000).to_variant())])).chars().count(), 5000);
    }
    #[test]
    fn only_tags_are_taken_out() {
        assert_eq!(plain("1 < 2 and 3 > 2"), "1 < 2 and 3 > 2");
        assert_eq!(plain("<p>a</p><img src='x'>b &lt;i&gt; &amp;lt;"), "a\nb <i> &lt;");
        assert_eq!(plain("open <b"), "open <b");
        let start = std::time::Instant::now();
        assert_eq!(plain(&"<b ".repeat(1 << 18)).len(), (3 << 18) - 1);
        assert!(start.elapsed().as_secs() < 5, "however much of it there is, one look is enough");
    }
    #[test]
    fn which_clicks_open_a_menu() {
        let mut i = Icon { can: Can { activate: true, ..Default::default() }, ..Default::default() };
        assert!(!shows_menu(&i, Click::Right), "it has none, so it may draw one itself");
        i.menu = Some("/Menu".into());
        assert!(shows_menu(&i, Click::Right) && !shows_menu(&i, Click::Left));
        i.can.only_menu = true;
        assert!(shows_menu(&i, Click::Left) && !shows_menu(&i, Click::Double));
        i.can = Can::default();
        assert!(shows_menu(&i, Click::Left), "it cannot be activated");
    }
    #[test]
    fn life_of_an_icon() {
        let pixels = |v: u8| vec![(1i32, 1i32, vec![255u8, v, v, v])].to_variant();
        let icon = Icon { hwnd: 1, pid: 77, ..Default::default() };
        let mut i = Item { icon, name: ":1.1".into(), program: "chat".into(), said: Said::new(), redraw: true, reading: false, again: false, _ears: vec![] };
        let none = glib::variant::ObjectPath::try_from("/NO_DBUSMENU".to_string()).unwrap();
        let mut all = vec![("Id", "main".to_variant()), ("Status", "Active".to_variant()), ("IconPixmap", pixels(9)), ("Menu", none.to_variant())];
        i.learn(said(&all));
        assert!(i.icon.available());
        assert_eq!((i.icon.pin_key.as_str(), i.icon.menu.as_deref()), ("app:chat:main", None));
        let first = i.icon.image.clone().unwrap();
        i.redraw = true;
        i.learn(said(&all));
        assert!(Arc::ptr_eq(&first, i.icon.image.as_ref().unwrap()), "the same picture, nothing to redraw");
        all[2].1 = pixels(200);
        all[1].1 = "Passive".to_variant();
        i.learn(said(&all));
        assert!(i.icon.hidden && !i.icon.available());
        assert_eq!(i.icon.image.as_ref().unwrap().bgra, [200, 200, 200, 255]);
        all[1].1 = "NeedsAttention".to_variant();
        all.push(("AttentionIconPixmap", pixels(50)));
        i.learn(said(&all));
        assert_eq!((i.icon.hidden, i.icon.image.as_ref().unwrap().bgra[0]), (false, 50));
    }
}
