//! The load of the processor as an icon among those of other programs: an object on the session bus (StatusNotifierItem) with
//! a menu (`com.canonical.dbusmenu`), and a watcher that is told of it and tells the bars.
use crate::data::Snapshot;
use crate::{store, sys::startup};
use smooth_kit::gio;
use smooth_kit::glib::{self, Variant};
use smooth_kit::{gtk, gtk::prelude::*, t, tf};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

const BUS: &str = "org.freedesktop.DBus";
const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const ITEM: &str = "org.kde.StatusNotifierItem";
const ITEM_PATH: &str = "/StatusNotifierItem";
const MENU: &str = "com.canonical.dbusmenu";
const MENU_PATH: &str = "/StatusNotifierItem/Menu";
const XML: &str = r#"<node>
<interface name="org.kde.StatusNotifierItem">
<property name="Category" type="s" access="read"/><property name="Id" type="s" access="read"/><property name="Title" type="s" access="read"/>
<property name="Status" type="s" access="read"/><property name="WindowId" type="i" access="read"/><property name="IconThemePath" type="s" access="read"/>
<property name="IconName" type="s" access="read"/><property name="IconPixmap" type="a(iiay)" access="read"/>
<property name="OverlayIconName" type="s" access="read"/><property name="OverlayIconPixmap" type="a(iiay)" access="read"/>
<property name="AttentionIconName" type="s" access="read"/><property name="AttentionIconPixmap" type="a(iiay)" access="read"/>
<property name="AttentionMovieName" type="s" access="read"/><property name="ToolTip" type="(sa(iiay)ss)" access="read"/>
<property name="ItemIsMenu" type="b" access="read"/><property name="Menu" type="o" access="read"/>
<method name="ProvideXdgActivationToken"><arg name="token" type="s" direction="in"/></method>
<method name="ContextMenu"><arg name="x" type="i" direction="in"/><arg name="y" type="i" direction="in"/></method>
<method name="Activate"><arg name="x" type="i" direction="in"/><arg name="y" type="i" direction="in"/></method>
<method name="SecondaryActivate"><arg name="x" type="i" direction="in"/><arg name="y" type="i" direction="in"/></method>
<method name="Scroll"><arg name="delta" type="i" direction="in"/><arg name="orientation" type="s" direction="in"/></method>
<signal name="NewTitle"/><signal name="NewIcon"/><signal name="NewAttentionIcon"/><signal name="NewOverlayIcon"/><signal name="NewToolTip"/>
<signal name="NewStatus"><arg name="status" type="s"/></signal>
</interface>
<interface name="com.canonical.dbusmenu">
<property name="Version" type="u" access="read"/><property name="TextDirection" type="s" access="read"/>
<property name="Status" type="s" access="read"/><property name="IconThemePath" type="as" access="read"/>
<method name="GetLayout"><arg name="parentId" type="i" direction="in"/><arg name="recursionDepth" type="i" direction="in"/><arg name="propertyNames" type="as" direction="in"/><arg name="revision" type="u" direction="out"/><arg name="layout" type="(ia{sv}av)" direction="out"/></method>
<method name="GetGroupProperties"><arg name="ids" type="ai" direction="in"/><arg name="propertyNames" type="as" direction="in"/><arg name="properties" type="a(ia{sv})" direction="out"/></method>
<method name="GetProperty"><arg name="id" type="i" direction="in"/><arg name="name" type="s" direction="in"/><arg name="value" type="v" direction="out"/></method>
<method name="Event"><arg name="id" type="i" direction="in"/><arg name="eventId" type="s" direction="in"/><arg name="data" type="v" direction="in"/><arg name="timestamp" type="u" direction="in"/></method>
<method name="EventGroup"><arg name="events" type="a(isvu)" direction="in"/><arg name="idErrors" type="ai" direction="out"/></method>
<method name="AboutToShow"><arg name="id" type="i" direction="in"/><arg name="needUpdate" type="b" direction="out"/></method>
<method name="AboutToShowGroup"><arg name="ids" type="ai" direction="in"/><arg name="updatesNeeded" type="ai" direction="out"/><arg name="idErrors" type="ai" direction="out"/></method>
<signal name="ItemsPropertiesUpdated"><arg name="updatedProps" type="a(ia{sv})"/><arg name="removedProps" type="a(ias)"/></signal>
<signal name="LayoutUpdated"><arg name="revision" type="u"/><arg name="parent" type="i"/></signal>
<signal name="ItemActivationRequested"><arg name="id" type="i"/><arg name="timestamp" type="u"/></signal>
</interface>
</node>"#;

/// Lines of the menu. 0 is the menu itself.
const OPEN: i32 = 1;
const TO_TRAY: i32 = 3;
const AT_START: i32 = 4;
const QUIT: i32 = 6;
const LINES: [i32; 6] = [OPEN, 2, TO_TRAY, AT_START, 5, QUIT];

/// Width, height, and each point as alpha, red, green, blue.
type Picture = (i32, i32, Vec<u8>);
type Props = HashMap<String, Variant>;

/// Gone when it is dropped.
pub struct Tray(Rc<Inner>);
struct Inner {
    /// Its own, so that nothing of the icon stays when it is closed.
    bus: gio::DBusConnection,
    open: Box<dyn Fn()>,
    quit: Box<dyn Fn()>,
    load: Cell<f32>,
    /// The watcher has taken it, so somebody may show it.
    shown: Cell<bool>,
    /// Of the menu, and what it says now: goes to the tray, starts with the session.
    revision: Cell<u32>,
    ticks: Cell<(bool, bool)>,
    objects: RefCell<Vec<gio::RegistrationId>>,
    watch: RefCell<Option<gio::SignalSubscription>>,
}

impl Tray {
    /// `open`: somebody clicked on it. `quit`: somebody chose that in its menu. Main thread.
    pub fn new(open: impl Fn() + 'static, quit: impl Fn() + 'static) -> Option<Tray> {
        let address = gio::dbus_address_get_for_bus_sync(gio::BusType::Session, gio::Cancellable::NONE);
        let tray = address.and_then(|a| Tray::on(&a, Box::new(open), Box::new(quit)));
        tray.map_err(|e| eprintln!("no icon in the tray: {e}")).ok()
    }
    fn on(address: &str, open: Box<dyn Fn()>, quit: Box<dyn Fn()>) -> Result<Tray, glib::Error> {
        let flags = gio::DBusConnectionFlags::AUTHENTICATION_CLIENT | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION;
        let bus = gio::DBusConnection::for_address_sync(address, flags, None, gio::Cancellable::NONE)?;
        let inner =
            Rc::new(Inner { bus, open, quit, load: Cell::new(0.0), shown: Cell::default(), revision: Cell::new(1), ticks: Cell::new(ticks()), objects: RefCell::default(), watch: RefCell::default() });
        let tray = Tray(inner);
        let node = gio::DBusNodeInfo::for_xml(XML)?;
        for (path, name) in [(ITEM_PATH, ITEM), (MENU_PATH, MENU)] {
            let (call, get) = (Rc::downgrade(&tray.0), Rc::downgrade(&tray.0));
            let about = node.lookup_interface(name).expect("it is in the text above");
            let object = tray.0.bus.register_object(path, &about);
            let object = object.method_call(move |_, _, _, interface, method, args, back| match call.upgrade() {
                // First the answer: what it starts can be the end of this icon.
                Some(i) if interface == Some(ITEM) => {
                    back.return_value(None);
                    i.clicked(method, &args);
                }
                Some(i) => match i.menu(method, &args) {
                    Some(v) => back.return_value(Some(&v)),
                    None => back.return_dbus_error("org.freedesktop.DBus.Error.InvalidArgs", "no such line"),
                },
                None => back.return_dbus_error("org.freedesktop.DBus.Error.UnknownObject", "the icon is gone"),
            });
            let id = object.property(move |_, _, _, _, name| get.upgrade().map_or_else(|| "".to_variant(), |i| i.prop(name))).build()?;
            tray.0.objects.borrow_mut().push(id);
        }
        // The watcher can come later, and one that has started anew knows nothing of us. (`bus_watch_name` would be made for
        // this, but its binding takes the whole program down when the bus goes.)
        let me = Rc::downgrade(&tray.0);
        let ear = tray.0.bus.subscribe_to_signal(Some(BUS), Some(BUS), Some("NameOwnerChanged"), Some("/org/freedesktop/DBus"), Some(WATCHER), gio::DBusSignalFlags::NONE, move |s| {
            let Some(i) = me.upgrade() else { return };
            i.shown.set(false);
            if s.parameters.child_value(2).str().is_some_and(|new| !new.is_empty()) {
                register(&i);
            }
        });
        *tray.0.watch.borrow_mut() = Some(ear);
        register(&tray.0);
        Ok(tray)
    }
    /// Somebody shows such icons. If not, a window that hides in the tray could not be found again.
    pub fn shown(&self) -> bool {
        self.0.shown.get()
    }
    pub fn update(&self, s: &Snapshot) {
        self.set_load(s.cpu.load);
    }
    fn set_load(&self, load: f32) {
        let i = &self.0;
        let old = i.load.replace(load);
        // In most seconds there is nothing new to be seen.
        if SIZES.iter().any(|s| rows(old, inner(*s)) != rows(load, inner(*s))) {
            i.say(ITEM_PATH, ITEM, "NewIcon", None);
        }
        if percent(old) != percent(load) {
            i.say(ITEM_PATH, ITEM, "NewToolTip", None);
        }
    }
}
impl Drop for Tray {
    fn drop(&mut self) {
        self.0.watch.take();
        for o in self.0.objects.take() {
            let _ = self.0.bus.unregister_object(o);
        }
        let _ = self.0.bus.close_sync(gio::Cancellable::NONE);
    }
}
fn register(i: &Rc<Inner>) {
    let (me, ask) =
        (Rc::downgrade(i), i.bus.call_future(Some(WATCHER), "/StatusNotifierWatcher", WATCHER, "RegisterStatusNotifierItem", Some(&(ITEM_PATH,).to_variant()), None, gio::DBusCallFlags::NONE, 10_000));
    glib::MainContext::ref_thread_default().spawn_local(async move {
        let done = ask.await;
        let Some(i) = me.upgrade() else { return };
        match done {
            Ok(_) => i.shown.set(true),
            // Nobody is there yet.
            Err(e) if e.matches(gio::DBusError::ServiceUnknown) || e.matches(gio::DBusError::NameHasNoOwner) => {}
            Err(e) => eprintln!("no icon in the tray: {e}"),
        }
    });
}
/// What the two lines with a tick say.
fn ticks() -> (bool, bool) {
    (store::settings().tray, startup::own())
}

impl Inner {
    fn say(&self, path: &str, interface: &str, signal: &str, args: Option<&Variant>) {
        let _ = self.bus.emit_signal(None, path, interface, signal, args);
    }
    fn prop(&self, name: &str) -> Variant {
        let none = || Vec::<Picture>::new();
        match name {
            "Category" => "SystemServices".to_variant(),
            "Id" => "smooth-tasks".to_variant(),
            "Title" => title().to_variant(),
            "Status" if self.objects.borrow().is_empty() => "Passive".to_variant(),
            // Both the icon and the menu have one. That of the menu is `normal`, and any other word means the same there.
            "Status" => "Active".to_variant(),
            "WindowId" => 0i32.to_variant(),
            "IconPixmap" => SIZES.iter().map(|s| (*s as i32, *s as i32, meter(*s, self.load.get()))).collect::<Vec<Picture>>().to_variant(),
            "OverlayIconPixmap" | "AttentionIconPixmap" => none().to_variant(),
            "ToolTip" => ("", none(), tip(self.load.get()), "").to_variant(),
            "ItemIsMenu" => false.to_variant(),
            "Menu" => glib::variant::ObjectPath::try_from(MENU_PATH.to_string()).expect("it is a path").to_variant(),
            "Version" => 3u32.to_variant(),
            "TextDirection" => if smooth_kit::lang!() == smooth_kit::Lang::Ar { "rtl" } else { "ltr" }.to_variant(),
            _ => "".to_variant(),
        }
    }
    fn clicked(self: &Rc<Self>, method: &str, args: &Variant) {
        match method {
            "Activate" | "SecondaryActivate" => self.later(OPEN),
            // The permission to come to the front, which comes before the click.
            "ProvideXdgActivationToken" if gtk::is_initialized_main_thread() => {
                let token = args.child_value(0);
                let main = gtk::Window::list_toplevels().into_iter().find_map(|w| w.downcast::<gtk::ApplicationWindow>().ok());
                main.iter().for_each(|w| w.set_startup_id(token.str().unwrap_or_default()));
            }
            _ => {}
        }
    }
    /// Not while somebody waits for an answer, and with a hold on ourselves: the icon can go meanwhile.
    fn later(self: &Rc<Self>, line: i32) {
        let me = self.clone();
        glib::MainContext::ref_thread_default().spawn_local(async move { me.chosen(line) });
    }
    fn chosen(&self, line: i32) {
        match line {
            OPEN => (self.open)(),
            QUIT => (self.quit)(),
            TO_TRAY => {
                let on = !store::settings().tray;
                if !on {
                    // This icon goes, and with it the way to a window that is hidden.
                    (self.open)();
                }
                store::change(|s| s.tray = on);
            }
            AT_START => {
                if let Err(e) = startup::set_own(!startup::own()) {
                    eprintln!("cannot change what starts with the session: {e}");
                }
            }
            _ => {}
        }
        self.look();
    }
    /// Whether the menu says something else than before.
    fn look(&self) -> bool {
        let now = ticks();
        let new = self.ticks.replace(now) != now;
        if new {
            self.revision.set(self.revision.get() + 1);
            self.say(MENU_PATH, MENU, "LayoutUpdated", Some(&(self.revision.get(), 0i32).to_variant()));
        }
        new
    }
    fn menu(self: &Rc<Self>, method: &str, args: &Variant) -> Option<Variant> {
        let known = |id: i32| id == 0 || LINES.contains(&id);
        Some(match method {
            "GetLayout" => {
                let (id, depth, _) = args.get::<(i32, i32, Vec<String>)>()?;
                known(id).then(|| (self.revision.get(), (id, self.line(id), self.below(id, depth))).to_variant())?
            }
            "GetGroupProperties" => {
                let (ids, _) = args.get::<(Vec<i32>, Vec<String>)>()?;
                let ids = if ids.is_empty() { LINES.to_vec() } else { ids };
                (ids.into_iter().filter(|i| known(*i)).map(|i| (i, self.line(i))).collect::<Vec<_>>(),).to_variant()
            }
            "GetProperty" => {
                let (id, name) = args.get::<(i32, String)>()?;
                Variant::tuple_from_iter([self.line(id).remove(&name)?.to_variant()])
            }
            "Event" => {
                let (id, what, _, _) = args.get::<(i32, String, Variant, u32)>()?;
                if what == "clicked" {
                    self.later(id);
                }
                Variant::tuple_from_iter(Vec::<Variant>::new())
            }
            "EventGroup" => {
                let (all,) = args.get::<(Vec<(i32, String, Variant, u32)>,)>()?;
                all.iter().filter(|e| e.1 == "clicked").for_each(|e| self.later(e.0));
                (all.iter().map(|e| e.0).filter(|i| !known(*i)).collect::<Vec<i32>>(),).to_variant()
            }
            "AboutToShow" => (self.look(),).to_variant(),
            "AboutToShowGroup" => (if self.look() { vec![0i32] } else { vec![] }, Vec::<i32>::new()).to_variant(),
            _ => return None,
        })
    }
    fn below(&self, id: i32, depth: i32) -> Vec<Variant> {
        let all = if id == 0 && depth != 0 { &LINES[..] } else { &[] };
        all.iter().map(|i| (*i, self.line(*i), Vec::<Variant>::new()).to_variant()).collect()
    }
    fn line(&self, id: i32) -> Props {
        let (to_tray, at_start) = self.ticks.get();
        let text = |s: &str| vec![("label", s.replace('_', "__").to_variant())];
        let tick = |s: &str, on: bool| [text(s), vec![("toggle-type", "checkmark".to_variant()), ("toggle-state", i32::from(on).to_variant())]].concat();
        let all = match id {
            0 => vec![("children-display", "submenu".to_variant())],
            OPEN => text(
                t!("Показать окно", "Show window", ar: "إظهار النافذة", ja: "ウィンドウを表示", pt: "Mostrar janela", zh: "显示窗口", es: "Mostrar ventana", de: "Fenster anzeigen", fr: "Afficher la fenêtre", tr: "Pencereyi göster", tw: "顯示視窗", uk: "Показати вікно", pl: "Pokaż okno"),
            ),
            TO_TRAY => tick(
                t!("Закрытие окна сворачивает в трей", "Closing the window minimizes to tray", ar: "إغلاق النافذة يصغّرها إلى علبة النظام", ja: "ウィンドウを閉じるとトレイに最小化", pt: "Fechar a janela minimiza para a bandeja", zh: "关闭窗口时最小化到托盘", es: "Cerrar la ventana la minimiza a la bandeja", de: "Beim Schließen des Fensters in den Infobereich minimieren", fr: "La fermeture de la fenêtre réduit l’application dans la zone de notification", tr: "Pencereyi kapatınca tepsiye küçült", tw: "關閉視窗時最小化至系統匣", uk: "Закриття вікна згортає його в трей", pl: "Zamknięcie okna minimalizuje do zasobnika"),
                to_tray,
            ),
            AT_START => tick(
                t!("Запускать при входе в систему", "Start when you sign in", de: "Beim Anmelden starten", es: "Iniciar al abrir la sesión", fr: "Démarrer à l’ouverture de session", pl: "Uruchamiaj po zalogowaniu", ja: "サインイン時に起動", zh: "登录时启动"),
                at_start,
            ),
            QUIT => text(t!("Выход", "Exit", ar: "خروج", ja: "終了", pt: "Sair", zh: "退出", es: "Salir", de: "Beenden", fr: "Quitter", tr: "Çıkış", tw: "結束", uk: "Вихід", pl: "Zakończ")),
            _ => vec![("type", "separator".to_variant())],
        };
        all.into_iter().map(|(k, v)| (k.into(), v)).collect()
    }
}

fn title() -> &'static str {
    t!("Диспетчер задач", "Task Manager", ja: "タスク マネージャー", pt: "Gerenciador de Tarefas", zh: "任务管理器", cs: "Správce úloh", es: "Administrador de tareas", de: "Task-Manager", fr: "Gestionnaire des tâches", tr: "Görev Yöneticisi", tw: "工作管理員", ko: "작업 관리자", uk: "Диспетчер завдань", pl: "Menedżer zadań")
}
fn tip(load: f32) -> String {
    tf!("Диспетчер задач — ЦП: {}%", "Task Manager — CPU: {}%", ja: "タスク マネージャー — CPU: {}%", pt: "Gerenciador de Tarefas — CPU: {}%", zh: "任务管理器 — CPU：{}%", cs: "Správce úloh — CPU: {}%", es: "Administrador de tareas — CPU: {}%", de: "Task-Manager — CPU: {}%", fr: "Gestionnaire des tâches — Processeur : {} %", tr: "Görev Yöneticisi — CPU: %{}", tw: "工作管理員 — CPU：{}%", ko: "작업 관리자 — CPU: {}%", uk: "Диспетчер завдань — ЦП: {}%", pl: "Menedżer zadań — procesor: {}%", percent(load))
}

// Alpha, red, green, blue.
type Colour = [u8; 4];
/// Is seen on light and dark bars.
const BORDER: Colour = [0xFF, 0x68, 0x70, 0x78];
const DARK: Colour = [0xFF, 0x0E, 0x11, 0x14];
/// Lines where nothing is filled, hardly to be seen.
const GRID: Colour = [0xFF, 0x16, 0x19, 0x1C];
const BRIGHT: Colour = [0xFF, 0x1E, 0xDC, 0x48];
/// Every other row, so that it looks like a meter with lamps.
const DIM: Colour = [0xFF, 0x12, 0xB8, 0x38];
const TOP: Colour = [0xFF, 0x3C, 0xF2, 0x6A];

/// For bars of all sizes, and for screens with two points for one.
const SIZES: [usize; 7] = [16, 20, 22, 24, 32, 48, 64];

fn percent(load: f32) -> u8 {
    if load.is_finite() {
        load.clamp(0.0, 100.0).round() as u8
    } else {
        0
    }
}
/// Large ones are small ones with bigger points, or the lines would be too fine to be seen.
fn halved(size: usize) -> bool {
    size >= 32 && size.is_multiple_of(2)
}
/// Rows that can be filled.
fn inner(size: usize) -> usize {
    if halved(size) {
        inner(size / 2)
    } else {
        size.saturating_sub(2)
    }
}
/// How many of them are. A little load is seen, too.
fn rows(load: f32, of: usize) -> usize {
    if of == 0 || !load.is_finite() || load <= 0.0 {
        return 0;
    }
    let n = (load.min(100.0) / 100.0 * of as f32).round() as usize;
    if load >= 1.0 {
        n.clamp(1, of)
    } else {
        n.min(of)
    }
}
fn meter(size: usize, load: f32) -> Vec<u8> {
    if halved(size) {
        let (half, n) = (meter(size / 2, load), size / 2);
        return (0..size * size)
            .flat_map(|i| {
                let at = (i / size / 2 * n + i % size / 2) * 4;
                [half[at], half[at + 1], half[at + 2], half[at + 3]]
            })
            .collect();
    }
    let filled = rows(load, inner(size));
    let side = if size >= 6 { 2 } else { 1 };
    let point = |i: usize| {
        let (x, y) = (i % size, i / size);
        if x == 0 || y == 0 || x + 1 == size || y + 1 == size {
            return BORDER;
        }
        // From the bottom.
        let row = size - 2 - y;
        match () {
            _ if x < side || x >= size - side => DARK,
            _ if row + 1 == filled => TOP,
            _ if row < filled => {
                if row.is_multiple_of(2) {
                    BRIGHT
                } else {
                    DIM
                }
            }
            _ => {
                if row.is_multiple_of(2) {
                    DARK
                } else {
                    GRID
                }
            }
        }
    };
    (0..size * size).flat_map(point).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::Future;
    use std::io::BufRead;
    use std::time::Duration;

    #[test]
    fn rows_for_a_load() {
        for (load, of, n) in [
            (0.0, 14, 0),
            (0.4, 14, 0),
            (1.0, 14, 1),
            (50.0, 14, 7),
            (100.0, 14, 14),
            (f32::NAN, 14, 0),
            (-5.0, 14, 0),
            (f32::NEG_INFINITY, 14, 0),
            (150.0, 14, 14),
            (f32::INFINITY, 14, 0),
            (50.0, 0, 0),
            (1.0, 12, 1),
            (50.0, 12, 6),
            (100.0, 12, 12),
        ] {
            assert_eq!(rows(load, of), n, "{load} of {of}");
        }
    }
    #[test]
    fn the_meter_is_filled_from_the_bottom() {
        assert!(meter(0, 50.0).is_empty());
        for size in SIZES {
            // How many points of the picture are one point of the drawing.
            let k = size / (inner(size) + 2);
            let at = |m: &[u8], x: usize, y: usize| -> Colour { m[(y * size + x) * 4..][..4].try_into().unwrap() };
            let green = |m: &[u8], y: usize| (k..size - k).any(|x| [BRIGHT, DIM, TOP].contains(&at(m, x, y)));
            let (empty, half, full) = (meter(size, 0.0), meter(size, 50.0), meter(size, 100.0));
            assert_eq!(empty.len(), size * size * 4);
            assert!(full.chunks_exact(4).all(|c| c[0] == 255), "nothing shines through");
            for i in 0..size {
                assert!([at(&full, i, 0), at(&full, i, size - 1), at(&full, 0, i), at(&full, size - 1, i)].iter().all(|c| *c == BORDER));
                assert!(!green(&empty, i));
            }
            for y in k..size - k {
                assert!(green(&full, y), "row {y} of {size}");
                assert_eq!(green(&half, y), y >= size / 2, "row {y} of {size}");
            }
        }
    }
    #[test]
    fn the_tip_says_how_much() {
        for (load, n) in [(0.0, 0), (42.6, 43), (100.0, 100), (f32::NAN, 0), (-5.0, 0), (150.0, 100)] {
            assert_eq!(tip(load), format!("Task Manager — CPU: {n}%"));
        }
    }

    /// A bus that nobody else is on.
    struct Bus(std::process::Child, String);
    impl Bus {
        fn start() -> Option<Bus> {
            use std::os::unix::process::CommandExt;
            let mut c = std::process::Command::new("dbus-daemon");
            c.args(["--session", "--nofork", "--print-address"]).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
            // It goes with the test, however that ends.
            unsafe { c.pre_exec(|| if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) }) };
            let mut c = c.spawn().ok()?;
            let mut line = String::new();
            std::io::BufReader::new(c.stdout.take()?).read_line(&mut line).ok()?;
            Some(Bus(c, line.trim().into()))
        }
        fn join(&self) -> gio::DBusConnection {
            let flags = gio::DBusConnectionFlags::AUTHENTICATION_CLIENT | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION;
            gio::DBusConnection::for_address_sync(&self.1, flags, None, gio::Cancellable::NONE).unwrap()
        }
    }
    impl Drop for Bus {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    const WATCHES: &str = r#"<node><interface name="org.kde.StatusNotifierWatcher"><method name="RegisterStatusNotifierItem"><arg type="s" direction="in"/></method></interface></node>"#;
    type Came = Rc<RefCell<Vec<(String, String)>>>;
    fn watcher(bus: &Bus) -> (gio::DBusConnection, Came) {
        let (c, came) = (bus.join(), Came::default());
        let to = came.clone();
        let about = gio::DBusNodeInfo::for_xml(WATCHES).unwrap().lookup_interface(WATCHER).unwrap();
        let done = c.register_object("/StatusNotifierWatcher", &about).method_call(move |_, from, _, _, _, args, back| {
            to.borrow_mut().push((from.unwrap().into(), args.child_get(0)));
            back.return_value(None);
        });
        done.build().unwrap();
        c.call_sync(Some(BUS), "/org/freedesktop/DBus", BUS, "RequestName", Some(&(WATCHER, 0u32).to_variant()), None, gio::DBusCallFlags::NONE, 2000, gio::Cancellable::NONE).unwrap();
        (c, came)
    }
    /// Lets everything happen that is on its way, for at most three seconds.
    async fn until(what: &str, f: impl Fn() -> bool) {
        for _ in 0..300 {
            if f() {
                return;
            }
            glib::timeout_future(Duration::from_millis(10)).await;
        }
        panic!("it did not happen: {what}");
    }
    fn alone<F: Future<Output = ()>>(f: F) {
        let ctx = glib::MainContext::new();
        ctx.with_thread_default(|| ctx.block_on(f)).unwrap();
    }

    #[test]
    fn a_bar_sees_it_and_it_goes() {
        store::own_home();
        let Some(bus) = Bus::start() else { return eprintln!("there is no dbus-daemon") };
        alone(async {
            let did: Rc<RefCell<Vec<&str>>> = Rc::default();
            let (open, quit) = (did.clone(), did.clone());
            let tray = Tray::on(&bus.1, Box::new(move || open.borrow_mut().push("open")), Box::new(move || quit.borrow_mut().push("quit"))).unwrap();
            glib::timeout_future(Duration::from_millis(50)).await;
            assert!(!tray.shown(), "nobody is there to show it");

            let (host, came) = watcher(&bus);
            until("the watcher knows it", || tray.shown()).await;
            let (name, path) = came.borrow()[0].clone();
            assert_eq!(path, ITEM_PATH);
            let ask = |path: &'static str, interface: &'static str, method: &'static str, args: Variant| {
                host.call_future(Some(&name), path, interface, method, Some(&args), None, gio::DBusCallFlags::NONE, 2000)
            };

            let all = || ask(ITEM_PATH, "org.freedesktop.DBus.Properties", "GetAll", (ITEM,).to_variant());
            let p: Props = all().await.unwrap().child_get(0);
            assert_eq!((p["Status"].str(), p["Menu"].str(), p["Id"].str(), p["ItemIsMenu"].get()), (Some("Active"), Some(MENU_PATH), Some("smooth-tasks"), Some(false)));
            let of: Vec<Picture> = p["IconPixmap"].get().unwrap();
            assert!(of.len() == SIZES.len() && of.iter().all(|(w, h, d)| w == h && d.len() as i32 == w * h * 4));

            let heard: Rc<RefCell<Vec<String>>> = Rc::default();
            let h = heard.clone();
            let _ears = host.subscribe_to_signal(Some(&name), None, None, None, None, gio::DBusSignalFlags::NONE, move |s| h.borrow_mut().push(s.signal_name.into()));
            tray.set_load(50.0);
            tray.set_load(50.2);
            tray.set_load(51.0);
            until("it says what is new", || heard.borrow().len() >= 3).await;
            assert_eq!(*heard.borrow(), ["NewIcon", "NewToolTip", "NewToolTip"]);
            let p: Props = all().await.unwrap().child_get(0);
            assert_eq!(p["ToolTip"].child_value(2).str(), Some("Task Manager — CPU: 51%"));
            assert_ne!(p["IconPixmap"].get::<Vec<Picture>>().unwrap(), of);

            let r = ask(MENU_PATH, MENU, "GetLayout", (0i32, -1i32, Vec::<String>::new()).to_variant()).await.unwrap();
            let lines: Vec<Variant> = r.child_value(1).child_value(2).iter().map(|v| v.as_variant().unwrap()).collect();
            let label = |v: &Variant| v.child_get::<Props>(1).get("label").and_then(|l| l.get::<String>()).unwrap_or("-".into());
            assert_eq!(lines.iter().map(label).collect::<Vec<_>>(), ["Show window", "-", "Closing the window minimizes to tray", "Start when you sign in", "-", "Exit"]);
            let click = |id: i32| ask(MENU_PATH, MENU, "Event", (id, "clicked", 0i32.to_variant().to_variant(), 0u32).to_variant());
            click(OPEN).await.unwrap();
            ask(ITEM_PATH, ITEM, "Activate", (0i32, 0i32).to_variant()).await.unwrap();
            click(QUIT).await.unwrap();
            until("the clicks arrive", || did.borrow().len() == 3).await;
            assert_eq!(*did.borrow(), ["open", "open", "quit"]);
            assert!(ask(MENU_PATH, MENU, "GetLayout", (99i32, -1i32, Vec::<String>::new()).to_variant()).await.is_err());
            let v = ask(MENU_PATH, MENU, "GetProperty", (QUIT, "label").to_variant()).await.unwrap();
            assert_eq!(v.child_value(0).as_variant().and_then(|v| v.get::<String>()).as_deref(), Some("Exit"));

            // A bar that has started anew is told of it again.
            host.close_sync(gio::Cancellable::NONE).unwrap();
            until("the watcher is gone", || !tray.shown()).await;
            let (host, came) = watcher(&bus);
            until("the new one knows it", || tray.shown()).await;
            assert_eq!(came.borrow().len(), 1);

            drop(tray);
            let r = host.call_future(Some(&name), ITEM_PATH, "org.freedesktop.DBus.Peer", "Ping", None, None, gio::DBusCallFlags::NONE, 2000).await;
            assert!(r.is_err(), "nothing of it is left on the bus");
        });
    }
}
