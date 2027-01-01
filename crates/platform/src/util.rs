//! Small helpers shared by the other modules.
use crate::bridge;
use crate::vk::VIRTUAL_KEY;
use gio::prelude::*;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// A box by its edges, in pixels of the desktop.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RECT {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// `~/.local/share/smooth`, or `SMOOTH_HOME` for tests and portable use.
pub fn data_dir() -> PathBuf {
    std::env::var_os("SMOOTH_HOME").map(PathBuf::from).unwrap_or_else(|| glib::user_data_dir().join("smooth"))
}

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}
/// Seconds of local time for a moment in UTC, daylight saving included.
pub fn to_local(utc: i64) -> i64 {
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&utc, &mut tm).is_null() {
            return utc;
        }
        utc + tm.tm_gmtoff
    }
}
pub fn local_now() -> i64 {
    to_local(now())
}

/// Settings of the desktop; `None` where a schema or a key does not exist, which would otherwise end the program.
pub fn settings(schema: &str, key: &str) -> Option<gio::Settings> {
    let s = gio::SettingsSchemaSource::default()?.lookup(schema, true)?;
    s.has_key(key).then(|| gio::Settings::new(schema))
}
pub fn setting_text(schema: &str, key: &str) -> Option<String> {
    settings(schema, key).map(|s| s.string(key).to_string())
}
pub fn setting_on(schema: &str, key: &str) -> Option<bool> {
    settings(schema, key).map(|s| s.boolean(key))
}

/// Whether decimals are written with a comma, as the region settings have it.
pub fn decimal_comma() -> bool {
    unsafe {
        let l = libc::newlocale(libc::LC_NUMERIC_MASK, c"".as_ptr(), std::ptr::null_mut());
        if l.is_null() {
            return false;
        }
        let p = libc::nl_langinfo_l(libc::RADIXCHAR, l);
        let comma = !p.is_null() && *p as u8 == b',';
        libc::freelocale(l);
        comma
    }
}

/// Choices the user made in the settings of the desktop that the shell follows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SystemLook {
    pub dark: bool,
    pub transparency: bool,
    pub animations: bool,
    pub h24: bool,
    /// The language the desktop is in, one of `i18n::locales`.
    pub language: &'static str,
    /// The accent colour of the desktop as `0xrrggbb`.
    pub accent: Option<u32>,
}
const LOOKS: &str = "org.gnome.desktop.interface";

/// The language of the desktop, such as `pl-PL`.
fn ui_language() -> String {
    let l = glib::language_names().into_iter().next().unwrap_or_default();
    let l = l.split(['.', '@']).next().unwrap_or_default();
    if l.is_empty() || l == "C" || l == "POSIX" {
        "en".into()
    } else {
        l.replace('_', "-")
    }
}
/// The languages of the keyboards the user can switch between.
pub fn typed_languages() -> Vec<String> {
    let Some(s) = settings("org.gnome.desktop.input-sources", "sources") else { return vec![] };
    let list: Vec<(String, String)> = s.value("sources").get().unwrap_or_default();
    list.iter().map(|(_, id)| language_of(id).to_string()).collect()
}
/// What is written with `pl`, `us+dvorak`, or an input method such as `mozc-jp` and `libpinyin`.
fn language_of(keyboard: &str) -> &str {
    let (layout, variant) = keyboard.split_once('+').unwrap_or((keyboard, ""));
    match layout {
        "ca" if variant == "eng" => "en",
        "ch" if variant.starts_with("fr") => "fr",
        "us" | "gb" | "au" | "za" | "nz" | "ie" => "en",
        "at" | "ch" => "de",
        "be" | "ca" => "fr",
        "cz" => "cs",
        "br" => "pt",
        "latam" => "es",
        "vn" => "vi",
        "jp" | "mozc-jp" | "anthy" => "ja",
        "kr" | "hangul" => "ko",
        "cn" | "libpinyin" | "pinyin" => "zh-CN",
        "tw" | "chewing" => "zh-TW",
        other => other,
    }
}
/// What the names of the accent colours stand for in GNOME.
fn accent(name: &str) -> Option<u32> {
    Some(match name {
        "blue" => 0x3584e4,
        "teal" => 0x2190a4,
        "green" => 0x3a944a,
        "yellow" => 0xc88800,
        "orange" => 0xed5b00,
        "red" => 0xe62d42,
        "pink" => 0xd56199,
        "purple" => 0x9141ac,
        "slate" => 0x6f8396,
        "brown" => 0xb39169,
        _ => return None,
    })
}
pub fn system_look() -> SystemLook {
    SystemLook {
        dark: setting_text(LOOKS, "color-scheme").is_none_or(|c| c == "prefer-dark"),
        transparency: setting_on("org.gnome.desktop.a11y.interface", "high-contrast") != Some(true),
        animations: setting_on(LOOKS, "enable-animations") != Some(false),
        h24: setting_text(LOOKS, "clock-format").is_none_or(|f| f == "24h"),
        language: smooth_core::i18n::detect(&ui_language()),
        accent: setting_text(LOOKS, "accent-color").and_then(|a| accent(&a)),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Monitor {
    pub id: isize,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub scale: f32,
    pub primary: bool,
}
pub fn number(v: &Value) -> i32 {
    v.as_f64().unwrap_or(0.0).round() as i32
}
pub fn monitors() -> Vec<Monitor> {
    let all = bridge::call("desk.monitors", Value::Null).unwrap_or_default();
    let mut v: Vec<Monitor> = all
        .as_array()
        .into_iter()
        .flatten()
        .map(|m| Monitor {
            id: m["id"].as_i64().unwrap_or(0) as isize,
            name: m["name"].as_str().unwrap_or_default().into(),
            x: number(&m["x"]),
            y: number(&m["y"]),
            w: number(&m["w"]),
            h: number(&m["h"]),
            scale: m["scale"].as_f64().unwrap_or(1.0) as f32,
            primary: m["primary"].as_bool().unwrap_or(false),
        })
        .collect();
    v.sort_by_key(|m| (!m.primary, m.x, m.y));
    v
}
pub fn cursor() -> (i32, i32) {
    bridge::call("desk.cursor", Value::Null).map_or((0, 0), |p| (number(&p[0]), number(&p[1])))
}
/// Whether a key or a button is down, whoever has the keyboard.
pub fn pressed(k: VIRTUAL_KEY) -> bool {
    bridge::call("desk.pressed", json!(k.0)).is_ok_and(|v| v.as_bool().unwrap_or(false))
}
/// The screen at a point, or the one closest to it.
pub fn monitor_at(x: i32, y: i32) -> isize {
    let away = |m: &Monitor| {
        let (dx, dy) = ((m.x - x).max(x - (m.x + m.w - 1)).max(0) as i64, (m.y - y).max(y - (m.y + m.h - 1)).max(0) as i64);
        dx * dx + dy * dy
    };
    monitors().iter().min_by_key(|m| away(m)).map_or(0, |m| m.id)
}

/// As much of a text as anybody reads. Windows takes no more for a notification either. Programs send what web pages tell
/// them to, and laying out a million letters holds up the whole shell for a quarter of a second each time.
pub(crate) fn beginning(s: &str) -> &str {
    s.char_indices().nth(5000).map_or(s, |(i, _)| &s[..i])
}
/// Whether GNOME has done what it was asked for. If it is only late it will, and doing it here too would open two.
pub(crate) fn done(answer: bridge::Result<Value>) -> bool {
    answer.map_or_else(|e| e.late(), |v| v.as_bool() != Some(false))
}
/// An address for a path; addresses stay as they are.
pub fn uri(target: &str) -> String {
    if target.starts_with('/') {
        gio::File::for_path(target).uri().into()
    } else {
        target.into()
    }
}
/// Open anything the desktop can open: a path, a link, or a page of the settings such as `settings:display`.
pub fn open(target: &str) -> bool {
    if let Some(page) = target.strip_prefix("settings:") {
        return run("gnome-control-center", page, false);
    }
    if target == "screenshot:" {
        return bridge::call("desk.screenshot", Value::Null).is_ok();
    }
    let uri = uri(target);
    // GNOME Shell lets a program it starts itself come to the front.
    done(bridge::call("desk.open", json!(uri))) || gio::AppInfo::launch_default_for_uri(&uri, gio::AppLaunchContext::NONE).is_ok()
}
/// Start a program, as administrator if asked to. `args` is a line as a shell would take it.
pub fn run(target: &str, args: &str, admin: bool) -> bool {
    let Ok(args) = (if args.trim().is_empty() { Ok(vec![]) } else { glib::shell_parse_argv(args) }) else { return false };
    let mut argv: Vec<std::ffi::OsString> = if admin { vec!["pkexec".into()] } else { vec![] };
    argv.push(target.into());
    argv.extend(args);
    let words: Vec<String> = argv.iter().map(|a| a.to_string_lossy().into_owned()).collect();
    if done(bridge::call("desk.spawn", json!(words))) {
        return true;
    }
    let argv: Vec<&std::ffi::OsStr> = argv.iter().map(|a| a.as_os_str()).collect();
    gio::Subprocess::newv(&argv, gio::SubprocessFlags::STDOUT_SILENCE | gio::SubprocessFlags::STDERR_SILENCE).is_ok()
}
/// Open a file with the program that changes such files.
pub fn edit(path: &str) -> bool {
    open(path)
}
/// Show a file selected in its folder.
pub fn reveal(path: &str) {
    let ask = || -> std::result::Result<(), glib::Error> {
        let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)?;
        let what = (vec![uri(path)], "").to_variant();
        bus.call_sync(
            Some("org.freedesktop.FileManager1"),
            "/org/freedesktop/FileManager1",
            "org.freedesktop.FileManager1",
            "ShowItems",
            Some(&what),
            None,
            gio::DBusCallFlags::NONE,
            5000,
            gio::Cancellable::NONE,
        )
        .map(|_| ())
    };
    if ask().is_err() {
        if let Some(dir) = Path::new(path).parent() {
            open(&dir.to_string_lossy());
        }
    }
}

/// Bring a window to the front and give it the keyboard.
pub fn foreground(w: isize) {
    bridge::tell("wins.activate", json!(w));
}

pub fn thread(name: &str, f: impl FnOnce() + Send + 'static) {
    if let Err(e) = std::thread::Builder::new().name(name.into()).stack_size(1024 * 1024).spawn(f) {
        eprintln!("cannot start a thread: {e}");
    }
}

pub fn process_path(pid: u32) -> Option<String> {
    let p = std::fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    // The mark of a program that was replaced while it ran, as after an update.
    let p = p.to_string_lossy();
    Some(p.strip_suffix(" (deleted)").unwrap_or(&p).to_string())
}
/// SHA-256 in small hexadecimal letters.
pub fn sha256(b: &[u8]) -> String {
    glib::compute_checksum_for_data(glib::ChecksumType::Sha256, b).map(Into::into).unwrap_or_default()
}
/// The name of a file without its ending. In `python3.14` there is none, that is a version.
pub fn file_stem(path: &str) -> String {
    let p = Path::new(path);
    let version = p.extension().is_some_and(|e| e.to_string_lossy().starts_with(|c: char| c.is_ascii_digit()));
    let name = if version { p.file_name() } else { p.file_stem() };
    name.map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Seconds since the last key press or mouse move.
pub fn idle_seconds() -> u32 {
    bridge::call("desk.idle", Value::Null).ok().and_then(|v| v.as_u64()).map_or(0, |ms| (ms / 1000) as u32)
}

pub fn user_name() -> String {
    let real = glib::real_name().to_string_lossy().into_owned();
    if real.is_empty() || real == "Unknown" {
        glib::user_name().to_string_lossy().into_owned()
    } else {
        real
    }
}

pub mod session {
    //! Lock, sleep, sign out, restart, shut down. GNOME asks before the last three, and waits for programs with unsaved work.
    use gio::prelude::*;

    fn ask(bus: gio::BusType, name: &str, path: &str, interface: &str, method: &str, args: Option<glib::Variant>) {
        let (name, path, interface, method) = (name.to_string(), path.to_string(), interface.to_string(), method.to_string());
        super::thread("session", move || {
            let r = gio::bus_get_sync(bus, gio::Cancellable::NONE)
                .and_then(|b| b.call_sync(Some(&name), &path, &interface, &method, args.as_ref(), None, gio::DBusCallFlags::ALLOW_INTERACTIVE_AUTHORIZATION, 60_000, gio::Cancellable::NONE));
            if let Err(e) = r {
                eprintln!("{method}: {e}");
            }
        });
    }
    fn manager(method: &str, args: Option<glib::Variant>) {
        ask(gio::BusType::Session, "org.gnome.SessionManager", "/org/gnome/SessionManager", "org.gnome.SessionManager", method, args);
    }
    pub fn lock() {
        ask(gio::BusType::Session, "org.gnome.ScreenSaver", "/org/gnome/ScreenSaver", "org.gnome.ScreenSaver", "Lock", None);
    }
    pub fn sign_out() {
        manager("Logout", Some((0u32,).to_variant()));
    }
    pub fn sleep() {
        ask(gio::BusType::System, "org.freedesktop.login1", "/org/freedesktop/login1", "org.freedesktop.login1.Manager", "Suspend", Some((true,).to_variant()));
    }
    pub fn restart() {
        manager("Reboot", None);
    }
    pub fn shut_down() {
        manager("Shutdown", None);
    }
}

/// Hand memory that was freed, but kept at hand by the allocator, back to the system.
pub fn give_back() {
    unsafe {
        libc::malloc_trim(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn knows_the_language_of_the_desktop() {
        let name = ui_language();
        assert!(name.len() >= 2 && name.is_ascii(), "{name}");
    }
    #[test]
    fn a_keyboard_tells_the_language() {
        let of = ["de+neo", "at", "ch", "ch+fr_nodeadkeys", "be", "ca", "ca+eng", "us+altgr-intl", "latam", "mozc-jp"].map(language_of);
        assert_eq!(of, ["de", "de", "de", "fr", "fr", "fr", "en", "en", "es", "ja"]);
    }
    #[test]
    fn versions_are_no_endings() {
        assert_eq!(["/usr/bin/python3.14", "/x/2.1.55", "/x/tool.bin", "org.gnome.Nautilus.desktop"].map(file_stem), ["python3.14", "2.1.55", "tool", "org.gnome.Nautilus"]);
    }
    #[test]
    fn sums() {
        assert_eq!(sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
    #[test]
    fn paths_become_addresses() {
        assert_eq!(uri("/tmp/a b.png"), "file:///tmp/a%20b.png");
        assert_eq!(uri("https://example.org/?a=1"), "https://example.org/?a=1");
    }
    #[test]
    fn a_missing_setting_is_no_crash() {
        assert!(settings("org.example.nothing", "x").is_none());
        assert!(settings(LOOKS, "no-such-key").is_none());
    }
}
