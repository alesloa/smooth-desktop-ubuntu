//! Picking a file, and picking a colour from the screen.
use crate::jobs::{Link, Msg};
use gio::prelude::*;
use serde_json::Value;
use smooth_core::color::rgb;
use smooth_core::i18n::tr;
use smooth_platform::bridge;
use smooth_platform::util::number;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Mutex, Once};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const REQUEST: &str = "org.freedesktop.portal.Request";
/// The pictures that can be an icon.
const PICTURES: [&str; 5] = ["image/png", "image/vnd.microsoft.icon", "image/jpeg", "image/webp", "image/bmp"];

/// Blocks, so call it on its own thread.
pub fn picture() -> Option<String> {
    let own = glib::MainContext::new();
    own.with_thread_default(|| ask(&own).inspect_err(|e| eprintln!("no file can be chosen: {e}")).ok().flatten()).ok()?
}
/// The dialog of the desktop. The answer comes as a signal, to an address that is known beforehand.
fn ask(own: &glib::MainContext) -> Result<Option<String>, glib::Error> {
    let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)?;
    let me = bus.unique_name().unwrap_or_default().trim_start_matches(':').replace('.', "_");
    let token = format!("smooth_{}", glib::random_int());
    let path = format!("/org/freedesktop/portal/desktop/request/{me}/{token}");
    let end = glib::MainLoop::new(Some(own), false);
    let chosen = Rc::new(RefCell::new(None));
    let (to, done) = (chosen.clone(), end.clone());
    let heard = bus.subscribe_to_signal(Some(PORTAL), Some(REQUEST), Some("Response"), Some(&path), None, gio::DBusSignalFlags::NONE, move |s| {
        let (how, what) = s.parameters.get::<(u32, HashMap<String, glib::Variant>)>().unwrap_or_default();
        let first = what.get("uris").and_then(|u| u.get::<Vec<String>>()).and_then(|u| u.into_iter().next());
        *to.borrow_mut() = first.filter(|_| how == 0).and_then(|u| gio::File::for_uri(&u).path());
        done.quit();
    });
    // 1: by the kind of the file, not by its name.
    let kinds: Vec<(u32, String)> = PICTURES.map(|k| (1, k.to_string())).to_vec();
    let how = HashMap::from([("handle_token", token.to_variant()), ("filters", vec![(tr("Picture").to_string(), kinds)].to_variant())]);
    let args = ("", tr("Picture"), how).to_variant();
    bus.call_sync(Some(PORTAL), "/org/freedesktop/portal/desktop", "org.freedesktop.portal.FileChooser", "OpenFile", Some(&args), None, gio::DBusCallFlags::NONE, -1, gio::Cancellable::NONE)?;
    end.run();
    drop(heard);
    let path = chosen.borrow_mut().take();
    Ok(path.map(|p| p.to_string_lossy().into_owned()))
}

/// Follow the pointer until a click, Esc or the right button. GNOME Shell does the looking (`extension/drag.js`).
pub fn colour(link: &Link) {
    static TO: Mutex<Option<Link>> = Mutex::new(None);
    static ONCE: Once = Once::new();
    *TO.lock().unwrap() = Some(link.clone());
    ONCE.call_once(|| {
        bridge::on("pick.colour", |_, p| {
            if let Some(link) = &*TO.lock().unwrap() {
                link.send(Msg::Picked(seen(p)));
            }
        });
    });
    if let Err(e) = bridge::call("pick.colour", Value::Null) {
        eprintln!("no colour can be picked: {e}");
    }
}
/// The colour, where it is, and whether it was clicked.
fn seen(p: &Value) -> Option<(smooth_core::color::Color, i32, i32, bool)> {
    let c = p["rgb"].as_u64()?;
    Some((rgb(c as u32), number(&p["at"][0]), number(&p["at"][1]), p["taken"] == true))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn a_colour_or_nothing() {
        let (c, x, y, taken) = seen(&json!({"at": [10, -4], "rgb": 0x3584e4, "taken": true})).unwrap();
        assert_eq!((c.hex().to_lowercase(), x, y, taken), ("#3584e4".into(), 10, -4, true));
        assert!(seen(&Value::Null).is_none());
    }
}
