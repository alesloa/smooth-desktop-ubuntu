//! How far the work is, on the icon in the dock: <https://web.archive.org/web/2024/https://wiki.ubuntu.com/Unity/LauncherAPI>.
use smooth_kit::gio::prelude::*;
use smooth_kit::glib::{Variant, VariantDict};
use smooth_kit::gtk;
use std::cell::Cell;

/// `None` takes it away.
pub fn show(app: &gtk::Application, part: Option<f64>) {
    thread_local!(static LAST: Cell<Option<i32>> = const { Cell::new(None) });
    let now = part.map(|p| (p * 100.0) as i32);
    if LAST.replace(now) == now {
        return;
    }
    let (Some(bus), Some(id)) = (app.dbus_connection(), app.application_id()) else { return };
    let d = VariantDict::new(None);
    d.insert("progress", part.unwrap_or_default());
    d.insert("progress-visible", part.is_some());
    let what = Variant::tuple_from_iter([format!("application://{id}.desktop").to_variant(), d.end()]);
    let _ = bus.emit_signal(None, &path(&id), "com.canonical.Unity.LauncherEntry", "Update", Some(&what));
}
/// The API wants a number for each program; any will do that is always the same.
fn path(id: &str) -> String {
    let n = id.bytes().fold(5381u32, |h, b| h.wrapping_mul(33).wrapping_add(b.into()));
    format!("/com/canonical/unity/launcherentry/{n}")
}
