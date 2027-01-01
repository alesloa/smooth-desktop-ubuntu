//! `org.freedesktop.FileManager1`: how browsers and other programs show a file in its folder. The name is taken only when
//! the program is started with `--service`, so that another file manager keeps it otherwise.
use super::args::Args;
use smooth_kit::gtk::{self, prelude::*};
use smooth_kit::{gio, glib, task};
use std::cell::RefCell;

const NAME: &str = "org.freedesktop.FileManager1";
const PATH: &str = "/org/freedesktop/FileManager1";
const XML: &str = r#"<node><interface name="org.freedesktop.FileManager1">
<method name="ShowFolders"><arg type="as" name="URIs" direction="in"/><arg type="s" name="StartupId" direction="in"/></method>
<method name="ShowItems"><arg type="as" name="URIs" direction="in"/><arg type="s" name="StartupId" direction="in"/></method>
<method name="ShowItemProperties"><arg type="as" name="URIs" direction="in"/><arg type="s" name="StartupId" direction="in"/></method>
</interface></node>"#;
/// With this file the bus starts us when somebody asks. The bar writes it, and takes it away again.
fn file() -> std::path::PathBuf {
    glib::user_data_dir().join("dbus-1/services").join(format!("{NAME}.service"))
}
fn is_ours() -> bool {
    std::fs::read_to_string(file()).is_ok_and(|t| t.lines().any(|l| l.starts_with("Exec=") && l.contains("smooth-files")))
}
#[derive(Default)]
struct On {
    name: Option<gio::OwnerId>,
    /// Keeps the program without a window.
    hold: Option<gio::ApplicationHoldGuard>,
    watch: Option<gio::FileMonitor>,
}
thread_local!(static ON: RefCell<On> = RefCell::default());

/// How long it waits for the next question without a window. Then it ends, and the bus starts it again when one comes.
const IDLE: u32 = 30_000;

/// Started by the bus, or by hand to try it: then nobody would start it again, and it stays.
pub fn start(app: &gtk::Application) {
    if is_ours() {
        app.set_inactivity_timeout(IDLE);
        // The time begins when somebody lets go of the program.
        drop(app.hold());
        watch();
    } else {
        ON.with_borrow_mut(|on| on.hold = on.hold.take().or_else(|| Some(app.hold())));
    }
    own(app);
}
/// A window that is open already answers as well: a second program would only pass the question on and end, and the bus
/// takes that for a failure.
pub fn follow(app: &gtk::Application) {
    if std::env::var_os("SMOOTH_HOME").is_some() {
        return;
    }
    let app = app.clone();
    task::spawn(async move {
        if task::background(is_ours).await.unwrap_or(false) {
            own(&app);
            watch();
        }
    });
}
fn own(app: &gtk::Application) {
    if ON.with_borrow(|on| on.name.is_some()) {
        return;
    }
    let app = app.clone();
    // It waits in the queue while another file manager has the name.
    let flags = gio::BusNameOwnerFlags::ALLOW_REPLACEMENT | gio::BusNameOwnerFlags::REPLACE;
    let id = gio::bus_own_name(
        gio::BusType::Session,
        NAME,
        flags,
        move |bus, _| {
            if let Err(e) = register(&bus, &app) {
                eprintln!("cannot answer as {NAME}: {e}");
            }
        },
        |_, _| {},
        |_, _| {},
    );
    ON.with_borrow_mut(|on| on.name = Some(id));
}
fn watch() {
    let Ok(m) = gio::File::for_path(file()).monitor_file(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE) else { return };
    m.connect_changed(|_, _, _, _| {
        if is_ours() {
            return;
        }
        // Somebody wants the other file manager back. We end with the last window.
        let on = ON.take();
        if let Some(id) = on.name {
            gio::bus_unown_name(id);
        }
        if let Some(app) = gio::Application::default() {
            app.set_inactivity_timeout(0);
        }
    });
    ON.with_borrow_mut(|on| on.watch = Some(m));
}
fn register(bus: &gio::DBusConnection, app: &gtk::Application) -> Result<(), glib::Error> {
    let node = gio::DBusNodeInfo::for_xml(XML)?;
    let face = node.lookup_interface(NAME).expect("it is in the text above");
    let app = app.clone();
    bus.register_object(PATH, &face)
        .method_call(move |_, _, _, _, method, given, call| {
            let (uris, _startup): (Vec<String>, String) = given.get().unwrap_or_default();
            answer(&app, method, uris);
            call.return_value(None);
        })
        .build()?;
    Ok(())
}
fn answer(app: &gtk::Application, method: &str, uris: Vec<String>) {
    let app = app.clone();
    if method == "ShowItemProperties" {
        task::spawn(async move {
            let _hold = app.hold();
            let files = task::background(move || uris.iter().filter_map(|u| smooth_fs::Entry::read(&glib::filename_from_uri(u).ok()?.0).ok()).collect::<Vec<_>>());
            let files = files.await.unwrap_or_default();
            if !files.is_empty() {
                let w = super::some_window(&app);
                crate::props::open(w.kit.win.upcast_ref(), files);
            }
        });
        return;
    }
    let args = if method == "ShowItems" { Args { select: uris, ..Args::default() } } else { Args { open: uris, ..Args::default() } };
    super::open_args(&app, args, std::path::PathBuf::from("/"));
}
