//! What screen readers and other tools are told, over the bus they share (AT-SPI): a window for every screen,
//! groups in it, and buttons, switches, sliders and fields in those.
//!
//! The answers come from a copy of what is shown, behind a lock, and are given on a thread of their own, so a
//! question never waits for the interface. Nothing runs before somebody has switched accessibility on.
use crate::Post;
use gio::prelude::*;
use glib::variant::ObjectPath;
use glib::Variant;
use smooth_core::{rect, Rect, APP};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Mutex, OnceLock};

/// What somebody wants from a place.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Press,
    Focus,
    Value(f32),
    Text(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Group,
    Button,
    Toggle(bool),
    Radio(bool),
    Slider,
    Field,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: usize,
    /// The group it is in; 0 for groups.
    pub parent: usize,
    pub name: String,
    pub kind: Kind,
    /// On the desktop, in the units of GNOME.
    pub r: Rect,
    pub value: f32,
    /// What is in a field, and where the caret and the other end of the selection are, in characters.
    pub text: String,
    pub caret: usize,
    pub anchor: usize,
    pub secret: bool,
    pub hidden: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Window {
    pub id: isize,
    /// It has the keyboard.
    pub active: bool,
    pub focus: usize,
    /// Every group comes before what is in it.
    pub nodes: Vec<Node>,
}
impl Window {
    fn node(&self, id: usize) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }
    fn kids(&self, id: usize) -> impl DoubleEndedIterator<Item = &Node> {
        self.nodes.iter().filter(move |n| n.parent == id)
    }
    /// As large as what is in it: the rest of the screen belongs to others.
    fn area(&self) -> Rect {
        let around = |a: Rect, b: Rect| {
            let (x, y) = (a.x.min(b.x), a.y.min(b.y));
            rect(x, y, a.right().max(b.right()) - x, a.bottom().max(b.bottom()) - y)
        };
        self.kids(0).map(|n| n.r).reduce(around).unwrap_or_default()
    }
}

static SHOWN: Mutex<Vec<Window>> = Mutex::new(Vec::new());
static CONTEXT: OnceLock<glib::MainContext> = OnceLock::new();
/// Somebody may be listening.
static OPEN: AtomicBool = AtomicBool::new(false);
/// The thread knows that there is something new and has not looked yet.
static NEWS: AtomicBool = AtomicBool::new(false);

fn shown() -> Vec<Window> {
    SHOWN.lock().unwrap().clone()
}

/// Be there for whoever asks, from now on. `post` gets the window, the place and what is wanted from it.
pub fn start(post: Post<(isize, usize, Ask)>) {
    let context = glib::MainContext::new();
    if CONTEXT.set(context.clone()).is_ok() {
        crate::util::thread("access", move || {
            let _ = context.with_thread_default(|| {
                POST.set(Some(post));
                let _status = watch();
                glib::MainLoop::new(Some(&context), false).run();
            });
        });
    }
}
/// This is on show now.
pub fn show(all: Vec<Window>) {
    let mut now = SHOWN.lock().unwrap();
    if *now != all {
        *now = all;
        drop(now);
        news();
    }
}
/// The window is about to go.
pub fn forget(win: isize) {
    SHOWN.lock().unwrap().retain(|w| w.id != win);
    news();
}
/// Say something that has no place of its own.
pub fn announce(win: isize, text: &str) {
    let text = text.to_string();
    later(move |line| line.send(vec![line.me().event(&path(win, 0), "Object", "Announcement", ("", ASSERTIVE, 0), text.to_variant())]));
}
pub fn listening() -> bool {
    OPEN.load(SeqCst)
}

fn news() {
    if listening() && !NEWS.swap(true, SeqCst) {
        later(Line::tell);
    }
}
/// Do something on the thread, if there is still a line then.
fn later(f: impl FnOnce(&mut Line) + Send + 'static) {
    if let Some(c) = CONTEXT.get().filter(|_| listening()) {
        c.invoke(move || LINE.with_borrow_mut(|l| l.as_mut().map(f).unwrap_or_default()));
    }
}

// The bus.
const ROOT: &str = "/org/a11y/atspi/accessible/root";
const NOBODY: &str = "/org/a11y/atspi/null";
const CACHE: &str = "/org/a11y/atspi/cache";
const REGISTRY: &str = "org.a11y.atspi.Registry";
const ASSERTIVE: i32 = 2;

/// The name of a program on the bus and the path of something in it.
type Ref = (String, ObjectPath);

thread_local! {
    static LINE: RefCell<Option<Line>> = const { RefCell::new(None) };
    static POST: RefCell<Option<Post<(isize, usize, Ask)>>> = const { RefCell::new(None) };
}

/// Accessibility is switched on and off while the program runs, such as with Super+Alt+S.
fn watch() -> Option<gio::DBusProxy> {
    let (name, path) = ("org.a11y.Bus", "/org/a11y/bus");
    let status = gio::DBusProxy::for_bus_sync(gio::BusType::Session, gio::DBusProxyFlags::DO_NOT_AUTO_START, None, name, path, "org.a11y.Status", gio::Cancellable::NONE).ok()?;
    status.connect_g_properties_changed(|s, _, _| look(s));
    status.connect_g_name_owner_notify(look);
    look(&status);
    Some(status)
}
fn look(status: &gio::DBusProxy) {
    let on = |p| status.cached_property(p).and_then(|v| v.get()) == Some(true);
    let on = status.name_owner().is_some() && (on("IsEnabled") || on("ScreenReaderEnabled"));
    let open = LINE.with_borrow(|l| l.as_ref().is_some_and(|l| !l.bus.is_closed()));
    if on == open {
        return;
    }
    let line = if on { Line::open(&status.connection()).inspect_err(|e| eprintln!("accessibility: {e}")).ok() } else { None };
    OPEN.store(line.is_some(), SeqCst);
    NEWS.store(false, SeqCst);
    if let Some(old) = LINE.replace(line) {
        old.close();
    }
}

struct Line {
    bus: gio::DBusConnection,
    watcher: Option<gio::WatcherId>,
    me: Me,
    /// What the others know.
    told: Vec<Window>,
}
impl Line {
    fn open(session: &gio::DBusConnection) -> Result<Line, glib::Error> {
        let r = session.call_sync(Some("org.a11y.Bus"), "/org/a11y/bus", "org.a11y.Bus", "GetAddress", None, None, gio::DBusCallFlags::NONE, 5000, gio::Cancellable::NONE)?;
        let (address,): (String,) = r.get().unwrap_or_default();
        let how = gio::DBusConnectionFlags::AUTHENTICATION_CLIENT | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION;
        let bus = gio::DBusConnection::for_address_sync(&address, how, None, gio::Cancellable::NONE)?;
        // This runs on the thread of the bus, which others need too: only pass the question on.
        bus.add_filter(|_, m, incoming| match Question::of(m).filter(|_| incoming) {
            Some(q) => {
                later(move |line| line.reply(q));
                None
            }
            None => Some(m.clone()),
        });
        let watcher = gio::bus_watch_name_on_connection(&bus, REGISTRY, gio::BusNameWatcherFlags::AUTO_START, |bus, _, _| join(&bus), |_, _| {});
        let me = Me { bus: bus.unique_name().unwrap_or_default().into(), desktop: nobody(), number: 0 };
        Ok(Line { bus, watcher: Some(watcher), me, told: shown() })
    }
    fn close(mut self) {
        if let Some(w) = self.watcher.take() {
            gio::bus_unwatch_name(w);
        }
        self.bus.close(gio::Cancellable::NONE, |_| {});
    }
    fn me(&self) -> &Me {
        &self.me
    }
    fn send(&self, all: Vec<Event>) {
        for e in all {
            let _ = self.bus.emit_signal(None, &e.path, &e.interface, e.member, Some(&e.body));
        }
    }
    fn tell(&mut self) {
        NEWS.store(false, SeqCst);
        let now = shown();
        self.send(self.me.changes(&self.told, &now));
        self.told = now;
    }
    fn reply(&mut self, q: Question) {
        let mut asked = None;
        let r = self.me.answer(&shown(), &q, &mut asked);
        if let Some(a) = asked {
            POST.with_borrow(|p| p.iter().for_each(|p| p(a.clone())));
        }
        if q.silent {
            return;
        }
        let m = gio::DBusMessage::new();
        m.set_destination(Some(&q.sender));
        m.set_reply_serial(q.serial);
        match r {
            Ok(body) => {
                m.set_message_type(gio::DBusMessageType::MethodReturn);
                m.set_body(&body);
            }
            Err(e) => {
                m.set_message_type(gio::DBusMessageType::Error);
                m.set_error_name(Some(&format!("org.freedesktop.DBus.Error.{e:?}")));
                m.set_body(&(format!("{e:?}: {} {}", q.path, q.member),).to_variant());
            }
        }
        let _ = self.bus.send_message(&m, gio::DBusSendMessageFlags::NONE);
    }
}
/// Hang our tree into the one of the desktop.
fn join(bus: &gio::DBusConnection) {
    let me = bus.unique_name().unwrap_or_default();
    let what = (reference(&me, ROOT),).to_variant();
    bus.call(Some(REGISTRY), ROOT, "org.a11y.atspi.Socket", "Embed", Some(&what), None, gio::DBusCallFlags::NONE, 5000, gio::Cancellable::NONE, |r| match r {
        Ok(v) => LINE.with_borrow_mut(|l| {
            if let (Some(l), Some((desktop,))) = (l, v.get::<(Ref,)>()) {
                l.me.desktop = desktop;
            }
        }),
        Err(e) => eprintln!("accessibility: {e}"),
    });
}

struct Question {
    sender: String,
    serial: u32,
    /// Nobody waits for the answer.
    silent: bool,
    path: String,
    interface: String,
    member: String,
    body: Option<Variant>,
}
impl Question {
    fn of(m: &gio::DBusMessage) -> Option<Question> {
        let path = m.path().filter(|p| m.message_type() == gio::DBusMessageType::MethodCall && p.starts_with("/org/a11y/atspi/"))?;
        Some(Question {
            sender: m.sender()?.into(),
            serial: m.serial(),
            silent: m.flags().contains(gio::DBusMessageFlags::NO_REPLY_EXPECTED),
            path: path.into(),
            interface: m.interface()?.into(),
            member: m.member()?.into(),
            body: m.body(),
        })
    }
    /// What came along with it.
    fn with<T: glib::variant::FromVariant>(&self) -> Result<T, Fault> {
        self.body.as_ref().and_then(|b| b.get()).ok_or(Fault::InvalidArgs)
    }
}

/// Why there is no answer, by the names the bus has for that.
#[derive(Debug, PartialEq)]
enum Fault {
    UnknownObject,
    UnknownInterface,
    UnknownMethod,
    UnknownProperty,
    InvalidArgs,
    NotSupported,
}

#[derive(Debug)]
struct Event {
    path: String,
    interface: String,
    member: &'static str,
    body: Variant,
}

/// Where a path leads.
#[derive(Clone, Copy)]
enum Spot<'a> {
    Root,
    Window(&'a Window),
    Node(&'a Window, &'a Node),
}

fn path(win: isize, id: usize) -> String {
    if id == 0 {
        format!("/org/a11y/atspi/accessible/w{win}")
    } else {
        format!("/org/a11y/atspi/accessible/w{win}_{id:x}")
    }
}
fn find<'a>(all: &'a [Window], path: &str) -> Option<Spot<'a>> {
    if path == ROOT {
        return Some(Spot::Root);
    }
    let name = path.strip_prefix("/org/a11y/atspi/accessible/w")?;
    let (win, id) = name.split_once('_').map_or((name, None), |(w, n)| (w, Some(n)));
    let win: isize = win.parse().ok()?;
    let w = all.iter().find(|w| w.id == win)?;
    match id {
        None => Some(Spot::Window(w)),
        Some(id) => Some(Spot::Node(w, w.node(usize::from_str_radix(id, 16).ok()?)?)),
    }
}
fn reference(bus: &str, path: &str) -> Ref {
    // Every path here is made of fixed parts and numbers.
    (bus.into(), ObjectPath::try_from(path).expect("a path"))
}
fn nobody() -> Ref {
    reference("", NOBODY)
}

// The numbers AT-SPI has for states.
const ACTIVE: u32 = 1;
const CHECKED: u32 = 4;
const EDITABLE: u32 = 7;
const ENABLED: u32 = 8;
const FOCUSABLE: u32 = 11;
const FOCUSED: u32 = 12;
const SENSITIVE: u32 = 24;
const SHOWING: u32 = 25;
const SINGLE_LINE: u32 = 26;
const VISIBLE: u32 = 30;
const SELECTABLE_TEXT: u32 = 38;
const CHECKABLE: u32 = 41;

impl Node {
    fn checked(&self) -> Option<bool> {
        match self.kind {
            Kind::Toggle(on) | Kind::Radio(on) => Some(on),
            _ => None,
        }
    }
    /// What it can do. A place whose abilities change is another place to those who listen.
    fn like(&self, o: &Node) -> bool {
        std::mem::discriminant(&self.kind) == std::mem::discriminant(&o.kind) && self.secret == o.secret
    }
    fn letters(&self) -> Vec<char> {
        self.text.chars().collect()
    }
    fn selection(&self) -> (i32, i32) {
        (self.caret.min(self.anchor) as i32, self.caret.max(self.anchor) as i32)
    }
    fn percent(&self) -> f64 {
        (self.value as f64 * 100.0).round()
    }
}

impl<'a> Spot<'a> {
    fn name(self) -> &'a str {
        match self {
            Spot::Node(_, n) => &n.name,
            _ => APP,
        }
    }
    /// The number and the name AT-SPI has for what it is.
    fn role(self) -> (u32, &'static str) {
        let Spot::Node(_, n) = self else { return if matches!(self, Spot::Root) { (75, "application") } else { (23, "frame") } };
        match n.kind {
            Kind::Group => (99, "grouping"),
            Kind::Button => (43, "button"),
            Kind::Toggle(_) => (7, "check box"),
            Kind::Radio(_) => (44, "radio button"),
            Kind::Slider => (51, "slider"),
            Kind::Field if n.secret => (40, "password text"),
            Kind::Field => (79, "entry"),
        }
    }
    fn states(self) -> Vec<u32> {
        let mut on = vec![ENABLED, SENSITIVE, VISIBLE];
        let mut also = |yes: bool, s: &[u32]| on.extend(s.iter().filter(|_| yes));
        match self {
            Spot::Root => also(true, &[SHOWING]),
            Spot::Window(w) => {
                also(true, &[SHOWING, FOCUSABLE]);
                also(w.active, &[ACTIVE]);
            }
            Spot::Node(w, n) => {
                also(!n.hidden, &[SHOWING]);
                also(n.kind != Kind::Group, &[FOCUSABLE]);
                also(w.focus == n.id, &[FOCUSED]);
                also(n.checked().is_some(), &[CHECKABLE]);
                also(n.checked() == Some(true), &[CHECKED]);
                also(n.kind == Kind::Field, &[EDITABLE, SINGLE_LINE, SELECTABLE_TEXT]);
            }
        }
        // One bit for each, in two numbers.
        let bits = on.iter().fold(0u64, |all, s| all | 1 << s);
        vec![bits as u32, (bits >> 32) as u32]
    }
    fn interfaces(self) -> &'static [&'static str] {
        const PLACE: [&str; 2] = ["org.a11y.atspi.Accessible", "org.a11y.atspi.Component"];
        let Spot::Node(_, n) = self else { return if matches!(self, Spot::Root) { &["org.a11y.atspi.Accessible", "org.a11y.atspi.Application"] } else { &PLACE } };
        match n.kind {
            Kind::Group => &PLACE,
            Kind::Button | Kind::Toggle(_) | Kind::Radio(_) => &["org.a11y.atspi.Accessible", "org.a11y.atspi.Component", "org.a11y.atspi.Action"],
            Kind::Slider => &["org.a11y.atspi.Accessible", "org.a11y.atspi.Component", "org.a11y.atspi.Value"],
            Kind::Field => &["org.a11y.atspi.Accessible", "org.a11y.atspi.Component", "org.a11y.atspi.Text", "org.a11y.atspi.EditableText"],
        }
    }
    fn path(self) -> String {
        match self {
            Spot::Root => ROOT.into(),
            Spot::Window(w) => path(w.id, 0),
            Spot::Node(w, n) => path(w.id, n.id),
        }
    }
    fn parent(self) -> Option<Spot<'a>> {
        match self {
            Spot::Root => None,
            Spot::Window(_) => Some(Spot::Root),
            Spot::Node(w, n) => Some(w.node(n.parent).map_or(Spot::Window(w), |p| Spot::Node(w, p))),
        }
    }
    fn kids(self, all: &'a [Window]) -> Vec<Spot<'a>> {
        match self {
            Spot::Root => all.iter().map(Spot::Window).collect(),
            Spot::Window(w) => w.kids(0).map(|n| Spot::Node(w, n)).collect(),
            Spot::Node(w, n) => w.kids(n.id).map(|k| Spot::Node(w, k)).collect(),
        }
    }
    /// Which one of its parent's it is; the desktop does not tell for the root.
    fn index(self, all: &'a [Window]) -> i32 {
        let me = self.path();
        self.parent().and_then(|p| p.kids(all).iter().position(|k| k.path() == me)).map_or(-1, |i| i as i32)
    }
    fn area(self) -> Rect {
        match self {
            Spot::Root => Rect::default(),
            Spot::Window(w) => w.area(),
            Spot::Node(_, n) => n.r,
        }
    }
    /// Where counting begins: the desktop (0), the window (1) or the parent (2).
    fn corner(self, from: u32) -> (f32, f32) {
        let r = match (self, from) {
            (Spot::Window(w) | Spot::Node(w, _), 1) => w.area(),
            (_, 2) => self.parent().map_or(Rect::default(), Spot::area),
            _ => Rect::default(),
        };
        (r.x, r.y)
    }
    fn extents(self, from: u32) -> (i32, i32, i32, i32) {
        let ((x, y), r) = (self.corner(from), self.area());
        let (left, top) = ((r.x - x).round() as i32, (r.y - y).round() as i32);
        (left, top, (r.right() - x).round() as i32 - left, (r.bottom() - y).round() as i32 - top)
    }
    fn at(self, x: f32, y: f32) -> Option<Spot<'a>> {
        // The groups come from the top layer down, and later places lie above earlier ones.
        let inside = |w: &'a Window, g: &'a Node| w.kids(g.id).rfind(|n| !n.hidden && n.r.contains(x, y)).unwrap_or(g);
        match self {
            Spot::Window(w) => w.kids(0).find(|g| g.r.contains(x, y)).map(|g| Spot::Node(w, inside(w, g))),
            Spot::Node(w, n) if n.r.contains(x, y) => Some(Spot::Node(w, inside(w, n))),
            _ => None,
        }
    }
}

/// Who we are to the others.
struct Me {
    bus: String,
    /// What the root hangs in.
    desktop: Ref,
    /// The number the registry has given us.
    number: i32,
}
type Asked = Option<(isize, usize, Ask)>;

impl Me {
    fn refer(&self, s: Option<Spot>) -> Ref {
        s.map_or_else(nobody, |s| reference(&self.bus, &s.path()))
    }
    fn parent(&self, s: Spot) -> Ref {
        s.parent().map_or_else(|| self.desktop.clone(), |p| self.refer(Some(p)))
    }

    fn answer(&mut self, all: &[Window], q: &Question, asked: &mut Asked) -> Result<Variant, Fault> {
        if q.path == CACHE {
            return match (q.interface.as_str(), q.member.as_str()) {
                ("org.a11y.atspi.Cache", "GetItems") => Ok((self.items(all),).to_variant()),
                ("org.freedesktop.DBus.Properties", "Get") => Ok((1u32.to_variant(),).to_variant()),
                _ => Err(Fault::UnknownMethod),
            };
        }
        let s = find(all, &q.path).ok_or(Fault::UnknownObject)?;
        if q.interface == "org.freedesktop.DBus.Properties" {
            return self.property(all, s, q, asked);
        }
        if !s.interfaces().contains(&q.interface.as_str()) {
            return Err(Fault::UnknownInterface);
        }
        match (q.interface.rsplit('.').next().unwrap_or_default(), s) {
            ("Accessible", _) => self.accessible(all, s, q),
            ("Application", _) => match q.member.as_str() {
                "GetLocale" => Ok((locale(),).to_variant()),
                // There is no line of our own beside the bus.
                "GetApplicationBusAddress" => Err(Fault::NotSupported),
                _ => Err(Fault::UnknownMethod),
            },
            ("Component", _) => self.component(s, q, asked),
            ("Action", Spot::Node(w, n)) => action(w, n, q, asked),
            ("Text", Spot::Node(_, n)) => text(n, q),
            ("EditableText", Spot::Node(w, n)) => edit(w, n, q, asked),
            _ => Err(Fault::UnknownMethod),
        }
    }

    fn accessible(&self, all: &[Window], s: Spot, q: &Question) -> Result<Variant, Fault> {
        let none: HashMap<String, String> = HashMap::new();
        Ok(match q.member.as_str() {
            "GetChildAtIndex" => {
                let (i,): (i32,) = q.with()?;
                (self.refer(usize::try_from(i).ok().and_then(|i| s.kids(all).get(i).copied())),).to_variant()
            }
            "GetChildren" => (s.kids(all).into_iter().map(|k| self.refer(Some(k))).collect::<Vec<_>>(),).to_variant(),
            "GetIndexInParent" => (s.index(all),).to_variant(),
            "GetRelationSet" => (Vec::<(u32, Vec<Ref>)>::new(),).to_variant(),
            "GetRole" => (s.role().0,).to_variant(),
            "GetRoleName" | "GetLocalizedRoleName" => (s.role().1,).to_variant(),
            "GetState" => (s.states(),).to_variant(),
            "GetAttributes" => (none,).to_variant(),
            "GetApplication" => (self.refer(Some(Spot::Root)),).to_variant(),
            "GetInterfaces" => (s.interfaces(),).to_variant(),
            _ => return Err(Fault::UnknownMethod),
        })
    }
    fn component(&self, s: Spot, q: &Question, asked: &mut Asked) -> Result<Variant, Fault> {
        let point = || -> Result<(f32, f32), Fault> {
            let (x, y, from): (i32, i32, u32) = q.with()?;
            let (ox, oy) = s.corner(from);
            Ok((x as f32 + ox, y as f32 + oy))
        };
        Ok(match q.member.as_str() {
            "Contains" => point().map(|(x, y)| (s.area().contains(x, y),).to_variant())?,
            "GetAccessibleAtPoint" => point().map(|(x, y)| (self.refer(s.at(x, y)),).to_variant())?,
            "GetExtents" => (s.extents(q.with::<(u32,)>()?.0),).to_variant(),
            "GetPosition" => {
                let (x, y, ..) = s.extents(q.with::<(u32,)>()?.0);
                (x, y).to_variant()
            }
            "GetSize" => {
                let (.., w, h) = s.extents(0);
                (w, h).to_variant()
            }
            // A window (7) or something in one (3).
            "GetLayer" => (if matches!(s, Spot::Window(_)) { 7u32 } else { 3 },).to_variant(),
            "GetMDIZOrder" => (0i16,).to_variant(),
            "GetAlpha" => (1f64,).to_variant(),
            "GrabFocus" => {
                let to = if let Spot::Node(w, n) = s { Some((w.id, n.id, Ask::Focus)).filter(|_| n.kind != Kind::Group) } else { None };
                *asked = to;
                (asked.is_some(),).to_variant()
            }
            "SetExtents" | "SetPosition" | "SetSize" | "ScrollTo" | "ScrollToPoint" => (false,).to_variant(),
            _ => return Err(Fault::UnknownMethod),
        })
    }

    fn property(&mut self, all: &[Window], s: Spot, q: &Question, asked: &mut Asked) -> Result<Variant, Fault> {
        match q.member.as_str() {
            "Get" => {
                let (interface, name): (String, String) = q.with()?;
                self.get(all, s, &interface, &name).map(|v| (v,).to_variant()).ok_or(Fault::UnknownProperty)
            }
            "GetAll" => {
                let (interface,): (String,) = q.with()?;
                let names = PROPERTIES.iter().find(|p| p.0 == interface).ok_or(Fault::UnknownInterface)?.1;
                let all: HashMap<String, Variant> = names.iter().filter_map(|n| Some((n.to_string(), self.get(all, s, &interface, n)?))).collect();
                Ok((all,).to_variant())
            }
            "Set" => {
                let (_, name, v): (String, String, Variant) = q.with()?;
                match (name.as_str(), s) {
                    ("Id", Spot::Root) => self.number = v.get().ok_or(Fault::InvalidArgs)?,
                    ("CurrentValue", Spot::Node(w, n)) if n.kind == Kind::Slider => {
                        let v: f64 = v.get().filter(|v: &f64| v.is_finite()).ok_or(Fault::InvalidArgs)?;
                        *asked = Some((w.id, n.id, Ask::Value((v / 100.0).clamp(0.0, 1.0) as f32)));
                    }
                    _ => return Err(Fault::UnknownProperty),
                }
                Ok(().to_variant())
            }
            _ => Err(Fault::UnknownMethod),
        }
    }
    fn get(&self, all: &[Window], s: Spot, interface: &str, name: &str) -> Option<Variant> {
        if !s.interfaces().contains(&interface) {
            return None;
        }
        let node = if let Spot::Node(_, n) = s { Some(n) } else { None };
        Some(match (interface.rsplit('.').next()?, name) {
            (_, "version") => 1u32.to_variant(),
            ("Accessible", "Name") => s.name().to_variant(),
            ("Accessible", "Description" | "HelpText") => "".to_variant(),
            ("Accessible", "Parent") => self.parent(s).to_variant(),
            ("Accessible", "ChildCount") => (s.kids(all).len() as i32).to_variant(),
            ("Accessible", "Locale") => locale().to_variant(),
            ("Accessible", "AccessibleId") => node.map_or(String::new(), |n| format!("{:x}", n.id)).to_variant(),
            ("Application", "ToolkitName") => APP.to_variant(),
            ("Application", "Version" | "ToolkitVersion") => env!("CARGO_PKG_VERSION").to_variant(),
            ("Application", "AtspiVersion") => "2.1".to_variant(),
            ("Application", "InterfaceVersion") => 1u32.to_variant(),
            ("Application", "Id") => self.number.to_variant(),
            ("Action", "NActions") => 1i32.to_variant(),
            ("Value", "MinimumValue") => 0f64.to_variant(),
            ("Value", "MaximumValue") => 100f64.to_variant(),
            ("Value", "MinimumIncrement") => 5f64.to_variant(),
            ("Value", "CurrentValue") => node?.percent().to_variant(),
            ("Value", "Text") => "".to_variant(),
            ("Text", "CharacterCount") => (node?.letters().len() as i32).to_variant(),
            ("Text", "CaretOffset") => (node?.caret as i32).to_variant(),
            _ => return None,
        })
    }

    /// Everything about one place at once, so that nobody has to ask twenty times.
    #[allow(clippy::type_complexity)]
    fn item(&self, all: &[Window], s: Spot) -> (Ref, Ref, Ref, i32, i32, Vec<String>, String, u32, String, Vec<u32>) {
        let interfaces = s.interfaces().iter().map(|i| i.to_string()).collect();
        (self.refer(Some(s)), self.refer(Some(Spot::Root)), self.parent(s), s.index(all), s.kids(all).len() as i32, interfaces, s.name().into(), s.role().0, String::new(), s.states())
    }
    #[allow(clippy::type_complexity)]
    fn items(&self, all: &[Window]) -> Vec<(Ref, Ref, Ref, i32, i32, Vec<String>, String, u32, String, Vec<u32>)> {
        let within = all.iter().flat_map(|w| std::iter::once(Spot::Window(w)).chain(w.nodes.iter().map(move |n| Spot::Node(w, n))));
        std::iter::once(Spot::Root).chain(within).map(|s| self.item(all, s)).collect()
    }

    fn event(&self, path: &str, class: &str, member: &'static str, (detail, a, b): (&str, i32, i32), v: Variant) -> Event {
        let more: HashMap<String, Variant> = HashMap::new();
        Event { path: path.into(), interface: format!("org.a11y.atspi.Event.{class}"), member, body: (detail, a, b, v, more).to_variant() }
    }
    fn state(&self, s: Spot, name: &str, on: bool) -> Event {
        self.event(&s.path(), "Object", "StateChanged", (name, on as i32, 0), 0i32.to_variant())
    }

    /// What to say so that those who know `old` know `new`.
    fn changes(&self, old: &[Window], new: &[Window]) -> Vec<Event> {
        let mut out = vec![];
        let before = |w: &Window| old.iter().find(|o| o.id == w.id);
        // The keyboard leaves before it arrives.
        for w in old {
            let now = new.iter().find(|n| n.id == w.id);
            if let (Some(n), Some(now)) = (w.node(w.focus), now) {
                if now.focus != w.focus && now.node(n.id).is_some_and(|m| m.like(n)) {
                    out.push(self.state(Spot::Node(now, n), "focused", false));
                }
            }
            if let Some(now) = now.filter(|n| w.active && !n.active) {
                out.push(self.event(&path(w.id, 0), "Window", "Deactivate", ("", 0, 0), APP.to_variant()));
                out.push(self.state(Spot::Window(now), "active", false));
            }
        }
        self.family((old, Spot::Root), (new, Spot::Root), &mut out);
        for w in new {
            let Some(o) = before(w) else { continue };
            self.family((old, Spot::Window(o)), (new, Spot::Window(w)), &mut out);
            for (n, m) in w.nodes.iter().filter_map(|n| Some((n, o.node(n.id).filter(|m| m.like(n))?))) {
                if n.kind == Kind::Group {
                    self.family((old, Spot::Node(o, m)), (new, Spot::Node(w, n)), &mut out);
                }
                self.changed(w, m, n, &mut out);
            }
        }
        for w in new {
            let o = before(w);
            if w.active && !o.is_some_and(|o| o.active) {
                out.push(self.state(Spot::Window(w), "active", true));
                out.push(self.event(&path(w.id, 0), "Window", "Activate", ("", 0, 0), APP.to_variant()));
            }
            if let Some(n) = w.node(w.focus) {
                let had = o.filter(|o| o.focus == w.focus).and_then(|o| o.node(o.focus));
                if !had.is_some_and(|m| m.like(n)) {
                    out.push(self.state(Spot::Node(w, n), "focused", true));
                }
            }
        }
        out
    }
    /// Who came and who went among the children of one place.
    fn family(&self, (old, was): (&[Window], Spot), (new, is): (&[Window], Spot), out: &mut Vec<Event>) {
        let same = |a: &Spot, b: &Spot| match (a, b) {
            (Spot::Node(_, a), Spot::Node(_, b)) => a.id == b.id && a.like(b),
            _ => a.path() == b.path(),
        };
        let (from, to) = (was.kids(old), is.kids(new));
        let stay = |list: &[Spot], other: &[Spot]| list.iter().filter(|a| other.iter().any(|b| same(a, b))).map(|s| s.path()).collect::<Vec<_>>();
        // Those who stay may have changed places; then they all go and come back.
        let moved = stay(&from, &to) != stay(&to, &from);
        let here = is.path();
        for (i, k) in from.iter().enumerate().rev().filter(|(_, k)| moved || !to.iter().any(|t| same(k, t))) {
            out.push(self.event(&here, "Object", "ChildrenChanged", ("remove", i as i32, 0), self.refer(Some(*k)).to_variant()));
            // The same number may be another control the next time.
            for gone in k.kids(old).iter().chain([k]) {
                out.push(Event { path: CACHE.into(), interface: "org.a11y.atspi.Cache".into(), member: "RemoveAccessible", body: (self.refer(Some(*gone)),).to_variant() });
            }
        }
        for (i, k) in to.iter().enumerate().filter(|(_, k)| moved || !from.iter().any(|f| same(k, f))) {
            out.push(Event { path: CACHE.into(), interface: "org.a11y.atspi.Cache".into(), member: "AddAccessible", body: (self.item(new, *k),).to_variant() });
            out.push(self.event(&here, "Object", "ChildrenChanged", ("add", i as i32, 0), self.refer(Some(*k)).to_variant()));
        }
    }
    /// The same place, before and now.
    fn changed(&self, w: &Window, was: &Node, is: &Node, out: &mut Vec<Event>) {
        let (s, at) = (Spot::Node(w, is), path(w.id, is.id));
        if was.name != is.name {
            out.push(self.event(&at, "Object", "PropertyChange", ("accessible-name", 0, 0), is.name.to_variant()));
        }
        if was.hidden != is.hidden {
            out.push(self.state(s, "showing", !is.hidden));
        }
        if let (true, Some(on)) = (was.kind != is.kind, is.checked()) {
            out.push(self.state(s, "checked", on));
        }
        if is.kind == Kind::Slider && was.percent() != is.percent() {
            out.push(self.event(&at, "Object", "PropertyChange", ("accessible-value", 0, 0), is.percent().to_variant()));
        }
        if was.text != is.text {
            let (a, b) = (was.letters(), is.letters());
            let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
            let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| x == y).count();
            for (what, t) in [("delete", &a), ("insert", &b)] {
                let part: String = t[head..t.len() - tail].iter().collect();
                if !part.is_empty() {
                    out.push(self.event(&at, "Object", "TextChanged", (what, head as i32, part.chars().count() as i32), part.to_variant()));
                }
            }
        }
        if was.caret != is.caret {
            out.push(self.event(&at, "Object", "TextCaretMoved", ("", is.caret as i32, 0), 0i32.to_variant()));
        }
        if was.selection() != is.selection() && (was.caret != was.anchor || is.caret != is.anchor) {
            out.push(self.event(&at, "Object", "TextSelectionChanged", ("", 0, 0), 0i32.to_variant()));
        }
    }
}

const PROPERTIES: [(&str, &[&str]); 7] = [
    ("org.a11y.atspi.Accessible", &["version", "Name", "Description", "Parent", "ChildCount", "Locale", "AccessibleId", "HelpText"]),
    ("org.a11y.atspi.Application", &["ToolkitName", "Version", "ToolkitVersion", "AtspiVersion", "InterfaceVersion", "Id"]),
    ("org.a11y.atspi.Component", &["version"]),
    ("org.a11y.atspi.Action", &["version", "NActions"]),
    ("org.a11y.atspi.Value", &["version", "MinimumValue", "MaximumValue", "MinimumIncrement", "CurrentValue", "Text"]),
    ("org.a11y.atspi.Text", &["version", "CharacterCount", "CaretOffset"]),
    ("org.a11y.atspi.EditableText", &["version"]),
];

/// The language the names are in, as `pl_PL`.
fn locale() -> String {
    smooth_core::i18n::tag().replace('-', "_")
}

fn action(w: &Window, n: &Node, q: &Question, asked: &mut Asked) -> Result<Variant, Fault> {
    let name = if n.kind == Kind::Button { "click" } else { "toggle" };
    if q.member == "GetActions" {
        return Ok((vec![(name, "", "")],).to_variant());
    }
    let (i,): (i32,) = q.with()?;
    let there = i == 0;
    Ok(match q.member.as_str() {
        "DoAction" => {
            *asked = there.then_some((w.id, n.id, Ask::Press));
            (there,).to_variant()
        }
        "GetName" | "GetLocalizedName" => (if there { name } else { "" },).to_variant(),
        "GetDescription" | "GetKeyBinding" => ("",).to_variant(),
        _ => return Err(Fault::UnknownMethod),
    })
}

/// From where to where a character (0), a word (1) or the whole line goes at a position.
fn piece(t: &[char], at: usize, size: u32) -> (usize, usize) {
    let at = at.min(t.len());
    let begins = |i: &usize| t[*i].is_alphanumeric() && (*i == 0 || !t[*i - 1].is_alphanumeric());
    match size {
        0 => (at, (at + 1).min(t.len())),
        1 => ((0..t.len()).take(at + 1).rfind(begins).unwrap_or(0), (at + 1..t.len()).find(begins).unwrap_or(t.len())),
        _ => (0, t.len()),
    }
}
fn text(n: &Node, q: &Question) -> Result<Variant, Fault> {
    let t = n.letters();
    let none: HashMap<String, String> = HashMap::new();
    let count = t.len() as i32;
    let cut = |a: usize, b: usize| t[a.min(b)..b].iter().collect::<String>();
    let part = |at: i32, size: u32| {
        let (a, b) = piece(&t, at.max(0) as usize, size);
        (cut(a, b), a as i32, b as i32).to_variant()
    };
    Ok(match q.member.as_str() {
        "GetText" => {
            let (a, b): (i32, i32) = q.with()?;
            let b = if b < 0 { count } else { b.min(count) };
            (cut(a.max(0) as usize, b as usize),).to_variant()
        }
        "GetStringAtOffset" => {
            let (at, size): (i32, u32) = q.with()?;
            part(at, size)
        }
        "GetTextAtOffset" => {
            // The older question has two sizes for each of these: from start to start, or from end to end.
            let (at, size): (i32, u32) = q.with()?;
            part(at, size.div_ceil(2))
        }
        "GetCharacterAtOffset" => {
            let (at,): (i32,) = q.with()?;
            (usize::try_from(at).ok().and_then(|i| t.get(i)).map_or(0, |c| *c as i32),).to_variant()
        }
        "GetNSelections" => ((n.caret != n.anchor) as i32,).to_variant(),
        "GetSelection" => {
            let (i,): (i32,) = q.with()?;
            if i == 0 && n.caret != n.anchor { n.selection() } else { (0, 0) }.to_variant()
        }
        "GetAttributes" | "GetAttributeRun" => (none, 0, count).to_variant(),
        "GetDefaultAttributes" | "GetDefaultAttributeSet" => (none,).to_variant(),
        "GetAttributeValue" => ("",).to_variant(),
        "SetCaretOffset" | "AddSelection" | "RemoveSelection" | "SetSelection" | "ScrollSubstringTo" | "ScrollSubstringToPoint" => (false,).to_variant(),
        // Where single letters are is only known to what paints them.
        "GetCharacterExtents" | "GetRangeExtents" | "GetOffsetAtPoint" | "GetBoundedRanges" => return Err(Fault::NotSupported),
        _ => return Err(Fault::UnknownMethod),
    })
}
fn edit(w: &Window, n: &Node, q: &Question, asked: &mut Asked) -> Result<Variant, Fault> {
    let t = n.letters();
    let place = |i: i32| (i.max(0) as usize).min(t.len());
    // What replaces a part of the text. A password is not told, so there is nothing to put it together from.
    let with = |a: usize, b: usize, new: &str| (!n.secret).then(|| t[..a].iter().copied().chain(new.chars()).chain(t[b.max(a)..].iter().copied()).collect::<String>());
    let new = match q.member.as_str() {
        "SetTextContents" => Some(q.with::<(String,)>()?.0),
        "InsertText" => {
            let (at, new, count): (i32, String, i32) = q.with()?;
            let new: String = new.chars().take(usize::try_from(count).unwrap_or(usize::MAX)).collect();
            with(place(at), place(at), &new)
        }
        "DeleteText" => {
            let (a, b): (i32, i32) = q.with()?;
            with(place(a), if b < 0 { t.len() } else { place(b) }, "")
        }
        "CopyText" | "CutText" | "PasteText" => return Err(Fault::NotSupported),
        _ => return Err(Fault::UnknownMethod),
    };
    *asked = new.map(|t| (w.id, n.id, Ask::Text(t)));
    Ok((asked.is_some(),).to_variant())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: usize, parent: usize, kind: Kind, r: Rect) -> Node {
        Node { id, parent, name: format!("n{id:x}"), kind, r, value: 0.0, text: String::new(), caret: 0, anchor: 0, secret: false, hidden: false }
    }
    fn tree() -> Vec<Window> {
        let mut nodes = vec![
            node(0x10, 0, Kind::Group, rect(100.0, 50.0, 300.0, 200.0)),
            node(0x11, 0x10, Kind::Button, rect(110.0, 60.0, 40.0, 40.0)),
            node(0x12, 0x10, Kind::Toggle(true), rect(160.0, 60.0, 40.0, 40.0)),
            node(0x13, 0x10, Kind::Slider, rect(110.0, 120.0, 200.0, 30.0)),
            node(0x14, 0x10, Kind::Field, rect(110.0, 160.0, 200.0, 30.0)),
            node(0x20, 0, Kind::Group, rect(500.0, 10.0, 100.0, 40.0)),
            node(0x21, 0x20, Kind::Radio(false), rect(510.0, 15.0, 30.0, 30.0)),
        ];
        nodes[3].value = 0.42;
        nodes[4].text = "zażółć gęślą jaźń".into();
        nodes[4].caret = 3;
        nodes[4].anchor = 3;
        vec![Window { id: 7, active: true, focus: 0x11, nodes }, Window { id: 9, active: false, focus: 0, nodes: vec![node(0x10, 0, Kind::Group, rect(2000.0, 0.0, 10.0, 10.0))] }]
    }
    fn me() -> Me {
        Me { bus: ":1.5".into(), desktop: reference(":1.0", ROOT), number: 0 }
    }
    fn ask(all: &[Window], path: &str, interface: &str, member: &str, body: Option<Variant>) -> (Result<Variant, Fault>, Asked) {
        let interface = if interface == "Properties" { "org.freedesktop.DBus.Properties".into() } else { format!("org.a11y.atspi.{interface}") };
        let q = Question { sender: ":1.9".into(), serial: 1, silent: false, path: path.into(), interface, member: member.into(), body };
        let mut asked = None;
        (me().answer(all, &q, &mut asked), asked)
    }
    fn get<T: glib::variant::FromVariant>(path: &str, interface: &str, member: &str, body: Option<Variant>) -> T {
        ask(&tree(), path, interface, member, body).0.unwrap().get().unwrap()
    }
    fn property<T: glib::variant::FromVariant>(path: &str, interface: &str, name: &str) -> T {
        get::<(Variant,)>(path, "Properties", "Get", Some((format!("org.a11y.atspi.{interface}"), name).to_variant())).0.get().unwrap()
    }
    fn at(id: usize) -> String {
        path(7, id)
    }

    #[test]
    fn paths_lead_back() {
        let t = tree();
        for s in std::iter::once(Spot::Root).chain(t.iter().flat_map(|w| w.nodes.iter().map(move |n| Spot::Node(w, n)))) {
            assert_eq!(find(&t, &s.path()).unwrap().path(), s.path());
        }
        for wrong in ["/org/a11y/atspi/accessible/w8", "/org/a11y/atspi/accessible/w7_99", "/org/a11y/atspi/accessible/w7_", "/org/a11y/atspi/null", "/"] {
            assert!(find(&t, wrong).is_none(), "{wrong}");
        }
        assert_eq!(ask(&t, &at(0x99), "Accessible", "GetRole", None).0, Err(Fault::UnknownObject));
    }
    #[test]
    fn children_know_their_parents() {
        let names = |v: Vec<Ref>| v.iter().map(|r| r.1.to_string()).collect::<Vec<_>>();
        assert_eq!(names(get::<(Vec<Ref>,)>(ROOT, "Accessible", "GetChildren", None).0), [path(7, 0), path(9, 0)]);
        assert_eq!(names(get::<(Vec<Ref>,)>(&at(0), "Accessible", "GetChildren", None).0), [at(0x10), at(0x20)]);
        assert_eq!(names(get::<(Vec<Ref>,)>(&at(0x10), "Accessible", "GetChildren", None).0).len(), 4);
        assert_eq!(property::<Ref>(&at(0x12), "Accessible", "Parent").1.to_string(), at(0x10));
        assert_eq!(property::<Ref>(&at(0x20), "Accessible", "Parent").1.to_string(), at(0));
        assert_eq!(property::<Ref>(&at(0), "Accessible", "Parent").1.to_string(), ROOT);
        assert_eq!(property::<Ref>(ROOT, "Accessible", "Parent").0, ":1.0");
        assert_eq!(get::<(i32,)>(&at(0x13), "Accessible", "GetIndexInParent", None).0, 2);
        assert_eq!(get::<(i32,)>(&at(0x20), "Accessible", "GetIndexInParent", None).0, 1);
        assert_eq!(get::<(Ref,)>(&at(0x10), "Accessible", "GetChildAtIndex", Some((9i32,).to_variant())).0, nobody());
        assert_eq!(property::<i32>(&at(0x10), "Accessible", "ChildCount"), 4);
    }
    #[test]
    fn states_and_roles() {
        let has = |id: usize, s: u32| get::<(Vec<u32>,)>(&at(id), "Accessible", "GetState", None).0[(s / 32) as usize] >> (s % 32) & 1 == 1;
        assert!(has(0, ACTIVE) && has(0x11, FOCUSED) && has(0x11, FOCUSABLE) && !has(0x10, FOCUSABLE) && !has(0x12, FOCUSED));
        assert!(has(0x12, CHECKABLE) && has(0x12, CHECKED) && has(0x21, CHECKABLE) && !has(0x21, CHECKED) && !has(0x11, CHECKABLE));
        assert!(has(0x14, EDITABLE) && has(0x14, SELECTABLE_TEXT) && has(0x14, SHOWING));
        let role = |id: usize| get::<(u32,)>(&at(id), "Accessible", "GetRole", None).0;
        assert_eq!([0, 0x10, 0x11, 0x12, 0x13, 0x14, 0x21].map(role), [23, 99, 43, 7, 51, 79, 44]);
        let mut t = tree();
        t[0].nodes[4].secret = true;
        t[0].nodes[1].hidden = true;
        assert_eq!(ask(&t, &at(0x14), "Accessible", "GetRole", None).0.unwrap().get(), Some((40u32,)));
        let states: (Vec<u32>,) = ask(&t, &at(0x11), "Accessible", "GetState", None).0.unwrap().get().unwrap();
        assert!(states.0[0] >> SHOWING & 1 == 0 && states.0[0] >> VISIBLE & 1 == 1);
    }
    #[test]
    fn boxes() {
        let r = |id: usize, from: u32| get::<((i32, i32, i32, i32),)>(&at(id), "Component", "GetExtents", Some((from,).to_variant())).0;
        assert_eq!(r(0, 0), (100, 10, 500, 240));
        assert_eq!(r(0x12, 0), (160, 60, 40, 40));
        assert_eq!(r(0x12, 1), (60, 50, 40, 40));
        assert_eq!(r(0x12, 2), (60, 10, 40, 40));
        let hit = |x: i32, y: i32, from: u32| get::<(Ref,)>(&at(0), "Component", "GetAccessibleAtPoint", Some((x, y, from).to_variant())).0 .1.to_string();
        assert_eq!(hit(170, 70, 0), at(0x12));
        assert_eq!(hit(70, 60, 1), at(0x12));
        assert_eq!(hit(390, 240, 0), at(0x10));
        assert_eq!(hit(5, 5, 0), NOBODY);
    }
    #[test]
    fn wishes_are_passed_on() {
        let t = tree();
        let wish = |id: usize, i: &str, m: &str, b: Variant| ask(&t, &at(id), i, m, Some(b)).1.map(|a| (a.1, a.2));
        assert_eq!(wish(0x11, "Action", "DoAction", (0i32,).to_variant()), Some((0x11, Ask::Press)));
        assert_eq!(wish(0x11, "Action", "DoAction", (1i32,).to_variant()), None);
        let set = |v: f64| ("org.a11y.atspi.Value", "CurrentValue", v.to_variant()).to_variant();
        assert_eq!(wish(0x13, "Properties", "Set", set(70.0)), Some((0x13, Ask::Value(0.7))));
        assert_eq!(wish(0x13, "Properties", "Set", set(f64::NAN)), None);
        assert_eq!(wish(0x13, "Properties", "Set", set(700.0)), Some((0x13, Ask::Value(1.0))));
        assert_eq!(wish(0x11, "Properties", "Set", set(70.0)), None);
        assert_eq!(ask(&t, &at(0x12), "Component", "GrabFocus", None).1, Some((7, 0x12, Ask::Focus)));
        assert_eq!(ask(&t, &at(0x10), "Component", "GrabFocus", None).1, None);
        assert_eq!(wish(0x14, "EditableText", "SetTextContents", ("a",).to_variant()), Some((0x14, Ask::Text("a".into()))));
        assert_eq!(wish(0x14, "EditableText", "InsertText", (6i32, "XY", 1i32).to_variant()), Some((0x14, Ask::Text("zażółćX gęślą jaźń".into()))));
        assert_eq!(wish(0x14, "EditableText", "DeleteText", (0i32, 7i32).to_variant()), Some((0x14, Ask::Text("gęślą jaźń".into()))));
        let mut t = tree();
        t[0].nodes[4].secret = true;
        assert_eq!(ask(&t, &at(0x14), "EditableText", "InsertText", Some((0i32, "a", 1i32).to_variant())).1, None);
        assert_eq!(ask(&t, &at(0x13), "Text", "GetText", Some((0i32, -1i32).to_variant())).0, Err(Fault::UnknownInterface));
    }
    #[test]
    fn values_and_text() {
        assert_eq!(property::<f64>(&at(0x13), "Value", "CurrentValue"), 42.0);
        assert_eq!(property::<f64>(&at(0x13), "Value", "MaximumValue"), 100.0);
        assert_eq!(property::<i32>(&at(0x14), "Text", "CharacterCount"), 17);
        assert_eq!(property::<i32>(&at(0x14), "Text", "CaretOffset"), 3);
        let part = |at_: i32, size: u32| get::<(String, i32, i32)>(&at(0x14), "Text", "GetStringAtOffset", Some((at_, size).to_variant()));
        assert_eq!(part(8, 0), ("ę".into(), 8, 9));
        assert_eq!(part(8, 1), ("gęślą ".into(), 7, 13));
        assert_eq!(part(6, 1), ("zażółć ".into(), 0, 7));
        assert_eq!(part(17, 1), ("jaźń".into(), 13, 17));
        assert_eq!(part(17, 0), ("".into(), 17, 17));
        assert_eq!(part(2, 3).0, "zażółć gęślą jaźń");
        assert_eq!(piece(&[], 0, 1), (0, 0));
        assert_eq!(get::<(String,)>(&at(0x14), "Text", "GetText", Some((7i32, -1i32).to_variant())).0, "gęślą jaźń");
    }
    #[test]
    fn everything_at_once_has_the_right_form() {
        let v = ask(&tree(), CACHE, "Cache", "GetItems", None).0.unwrap();
        assert_eq!(v.type_().as_str(), "(a((so)(so)(so)iiassusau))");
        assert_eq!(v.child_value(0).n_children(), 11);
        for i in ["Accessible", "Component", "Value"] {
            let all: (HashMap<String, Variant>,) = get(&at(0x13), "Properties", "GetAll", Some((format!("org.a11y.atspi.{i}"),).to_variant()));
            assert_eq!(all.0.len(), PROPERTIES.iter().find(|p| p.0.ends_with(&format!(".{i}"))).unwrap().1.len());
        }
    }

    fn said(old: &[Window], new: &[Window]) -> Vec<String> {
        let all = me().changes(old, new);
        all.iter().filter(|e| e.path != CACHE).for_each(|e| assert_eq!(e.body.type_().as_str(), "(siiva{sv})"));
        all.iter()
            .filter(|e| e.path != CACHE)
            .map(|e| {
                let (detail, a, _, v, _): (String, i32, i32, Variant, HashMap<String, Variant>) = e.body.get().unwrap();
                let v = v.get::<Ref>().map(|r| r.1.to_string()).or_else(|| v.get::<String>()).unwrap_or_default();
                let short = |s: &str| s.replace("/org/a11y/atspi/accessible/", "");
                format!("{} {} {detail} {a} {}", short(&e.path), e.member, short(&v)).trim_end().to_string()
            })
            .collect()
    }
    #[test]
    fn nothing_new_says_nothing() {
        assert!(said(&tree(), &tree()).is_empty());
    }
    #[test]
    fn the_keyboard_leaves_before_it_arrives() {
        let mut t = tree();
        t[0].focus = 0x12;
        assert_eq!(said(&tree(), &t), ["w7_11 StateChanged focused 0", "w7_12 StateChanged focused 1"]);
        t[0].active = false;
        t[0].focus = 0;
        t[1].active = true;
        assert_eq!(said(&tree(), &t), ["w7_11 StateChanged focused 0", "w7 Deactivate  0 Smooth", "w7 StateChanged active 0", "w9 StateChanged active 1", "w9 Activate  0 Smooth"]);
    }
    #[test]
    fn changes_are_said() {
        let mut t = tree();
        t[0].nodes[1].name = "Play".into();
        t[0].nodes[2].kind = Kind::Toggle(false);
        t[0].nodes[3].value = 0.5;
        t[0].nodes[4].text = "zażółta gęślą jaźń".into();
        t[0].nodes[4].caret = 7;
        t[0].nodes[4].anchor = 7;
        let all = [
            "w7_11 PropertyChange accessible-name 0 Play",
            "w7_12 StateChanged checked 0",
            "w7_13 PropertyChange accessible-value 0",
            "w7_14 TextChanged delete 5 ć",
            "w7_14 TextChanged insert 5 ta",
            "w7_14 TextCaretMoved  7",
        ];
        assert_eq!(said(&tree(), &t), all);
    }
    #[test]
    fn who_comes_and_who_goes() {
        let mut t = tree();
        t[0].nodes.remove(2);
        assert_eq!(said(&tree(), &t), ["w7_10 ChildrenChanged remove 1 w7_12"]);
        assert_eq!(said(&t, &tree()), ["w7_10 ChildrenChanged add 1 w7_12"]);
        // A place that turns into another control, with the keyboard in it.
        let mut t = tree();
        t[0].nodes[1].kind = Kind::Slider;
        assert_eq!(said(&tree(), &t), ["w7_10 ChildrenChanged remove 0 w7_11", "w7_10 ChildrenChanged add 0 w7_11", "w7_11 StateChanged focused 1"]);
        // A group brings everything in it along, a window too.
        let mut t = tree();
        t[0].nodes.truncate(5);
        assert_eq!(said(&t, &tree()), ["w7 ChildrenChanged add 1 w7_20"]);
        assert_eq!(said(&tree()[..1], &tree()), ["root ChildrenChanged add 1 w9"]);
        assert_eq!(said(&tree(), &tree()[..1]), ["root ChildrenChanged remove 1 w9"]);
        // Others in front.
        let mut t = tree();
        t[0].nodes.swap(1, 2);
        assert_eq!(said(&tree(), &t).len(), 8);
    }
}
