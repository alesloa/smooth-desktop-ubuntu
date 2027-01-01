//! The keyboard layout: which one somebody types with, and the next one.
//!
//! GNOME Shell changes it, so the extension asks and tells. Without the extension the settings still say which there are.
use crate::{bridge, util, Post};
use gio::prelude::*;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex, Once, RwLock};

#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    /// As GNOME shows it in its top bar, in large letters: EN, PL, and EN₂ for a second one of the same language.
    pub code: String,
    pub name: String,
}

/// What the extension said last. It tells of every change, so nobody has to ask twice.
static NOW: RwLock<Option<Layout>> = RwLock::new(None);

fn listen() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        bridge::on("layout.changed", |_, v| {
            *NOW.write().unwrap() = told(v);
            let to = WATCHER.lock().unwrap().clone();
            to.iter().for_each(|p| p(()));
        });
        bridge::on("bridge.closed", |_, _| *NOW.write().unwrap() = None);
    });
}
static WATCHER: Mutex<Option<Post<()>>> = Mutex::new(None);
/// Be told when it changes, on the thread of the line.
pub(crate) fn watch(changed: impl Fn() + Send + Sync + 'static) {
    *WATCHER.lock().unwrap() = Some(Arc::new(move |_| changed()));
    listen();
}

fn told(v: &Value) -> Option<Layout> {
    let l = &v["all"][v["at"].as_u64()? as usize];
    let text = |k: &str| l[k].as_str().filter(|t| !t.is_empty()).map(String::from);
    let code = text("code").or_else(|| text("id").map(|id| short(id.split_once(':').map_or(&*id, |i| i.1))))?;
    Some(Layout { name: text("name").unwrap_or_else(|| code.clone()), code: code.to_uppercase() })
}
fn short(id: &str) -> String {
    util::language_of(id).split('-').next().unwrap_or_default().to_string()
}
/// What is typed with. GNOME has one for all windows, or keeps one for each by itself, so the window makes no difference.
pub fn of(_h: isize) -> Option<Layout> {
    listen();
    if let Some(l) = &*NOW.read().unwrap() {
        return Some(l.clone());
    }
    match bridge::call("layout.now", Value::Null).ok().as_ref().and_then(told) {
        Some(l) => Some(NOW.write().unwrap().get_or_insert(l).clone()),
        None => from_settings(),
    }
}
/// Type with the next one there, or with the one before.
pub fn next(_h: isize, back: bool) -> Option<Layout> {
    listen();
    let l = told(&bridge::call("layout.next", json!(back)).ok()?)?;
    *NOW.write().unwrap() = Some(l.clone());
    Some(l)
}

/// The one that was used last, as the settings of GNOME have it.
fn from_settings() -> Option<Layout> {
    let s = util::settings("org.gnome.desktop.input-sources", "mru-sources")?;
    let list = |k: &str| s.value(k).get::<Vec<(String, String)>>().unwrap_or_default();
    let all = list("sources");
    let (_, id) = list("mru-sources").into_iter().find(|m| all.contains(m)).or_else(|| all.first().cloned())?;
    let names = std::fs::read_to_string("/usr/share/X11/xkb/rules/evdev.lst").unwrap_or_default();
    let ids: Vec<&str> = all.iter().map(|s| s.1.as_str()).collect();
    Some(Layout { code: code(&id, &ids), name: name(&id, &names).unwrap_or(id) })
}
/// Two layouts for one language have to have two codes.
fn code(id: &str, all: &[&str]) -> String {
    let own = short(id);
    let alike: Vec<&&str> = all.iter().filter(|o| short(o) == own).collect();
    let number = alike.iter().position(|o| **o == id).filter(|_| alike.len() > 1).and_then(|i| char::from_u32(0x2081 + i as u32));
    own.to_uppercase().chars().chain(number).collect()
}
/// What the keyboard rules of X call it. `us` has a line of its own, `us+dvorak` is `dvorak  us: English (Dvorak)`.
fn name(id: &str, rules: &str) -> Option<String> {
    let (layout, variant) = id.split_once('+').unwrap_or((id, ""));
    let part = if variant.is_empty() { "! layout" } else { "! variant" };
    let lines = rules.lines().skip_while(|l| *l != part).skip(1).take_while(|l| !l.starts_with('!'));
    let mut rows = lines.filter_map(|l| l.trim().split_once(' ')).map(|(k, n)| (k, n.trim()));
    if variant.is_empty() {
        return rows.find(|r| r.0 == layout).map(|r| r.1.into());
    }
    rows.filter(|r| r.0 == variant).find_map(|r| r.1.strip_prefix(layout)?.strip_prefix(": ")).map(Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn two_layouts_of_one_language_have_two_codes() {
        let all = ["us", "pl", "us+dvorak"];
        assert_eq!(all.map(|i| code(i, &all)), ["EN₁", "PL", "EN₂"]);
        assert_eq!((code("us", &["us", "pl"]), code("libpinyin", &["libpinyin"])), ("EN".into(), "ZH".into()));
    }
    #[test]
    fn says_what_the_extension_says() {
        let v = json!({ "at": 1, "all": [{ "id": "xkb:us", "code": "en", "name": "English (US)" }, { "id": "xkb:pl", "code": "pl", "name": "Polish" }] });
        assert_eq!(told(&v), Some(Layout { code: "PL".into(), name: "Polish".into() }));
        assert_eq!(told(&json!({ "at": 0, "all": [{ "id": "ibus:mozc-jp", "code": "", "name": "" }] })), Some(Layout { code: "JA".into(), name: "ja".into() }));
        assert_eq!((told(&json!({ "at": 5, "all": [] })), told(&Value::Null)), (None, None));
    }
    #[test]
    fn names_come_from_the_rules_of_the_keyboard() {
        let rules = "! model\n  pc86            Generic\n\n! layout\n  us              English (US)\n  pl              Polish\n\n! variant\n  dvorak          pl: Polish (Dvorak)\n  dvorak          us: English (Dvorak)\n\n! option\n  us              no\n";
        assert_eq!(["us", "pl", "us+dvorak", "pl+dvorak"].map(|i| name(i, rules).unwrap()), ["English (US)", "Polish", "English (Dvorak)", "Polish (Dvorak)"]);
        assert_eq!((name("xx", rules), name("us+xx", rules), name("us", "")), (None, None, None));
    }
}
