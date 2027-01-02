//! Everything written outside the data folder: starting with the desktop, the installed programs, the extension of
//! GNOME Shell, and the connection to Claude Code. All of it belongs to the current user and can be undone. What
//! Ubuntu is told about folders is in `instead.rs`, and the look of its settings in `dress.rs`.
use crate::win::{call, Call};
use crate::{dress, guard, instead, parts, update};
use gio::prelude::*;
use serde_json::{Map, Value};
use smooth_core::i18n::tr;
use smooth_core::store::write_atomic;
use smooth_core::APP;
use smooth_platform::{util, Error};
use std::collections::HashMap;
use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

type Done = smooth_platform::Result<()>;

/// What `build.rs` has put into the program: the files of the extension and the sizes of the icon.
pub mod files {
    include!(concat!(env!("OUT_DIR"), "/files.rs"));
}

/// What GNOME Shell calls the extension.
const UUID: &str = "smooth@alesloa.github.io";

pub fn exe() -> PathBuf {
    util::process_path(std::process::id()).map(PathBuf::from).unwrap_or_default()
}
fn wrong(m: impl std::fmt::Display) -> Error {
    Error::new(m.to_string())
}

/// The file manager and the task manager are programs of their own, which lie beside this one.
pub const FILES: &str = "smooth-files";
pub const TASKS: &str = "smooth-tasks";

/// The folder the programs are copied to.
pub fn home() -> PathBuf {
    glib::home_dir().join(".local/bin")
}
fn program() -> PathBuf {
    home().join("smooth")
}
/// Whether this is the copy that was installed.
pub fn installed() -> bool {
    is_program(&exe()) && menu().exists()
}
fn is_program(exe: &Path) -> bool {
    lies_in(exe, &home()) && exe.file_name() == program().file_name()
}
/// The system names a running program without any links on the way to it, and the home folder may be behind one.
fn lies_in(exe: &Path, dir: &Path) -> bool {
    exe.parent().is_some_and(|d| d == dir || dir.canonicalize().is_ok_and(|real| d == real))
}
/// The entry in the list of apps, and the one that starts with the desktop.
fn menu() -> PathBuf {
    entries().join("smooth.desktop")
}
fn entries() -> PathBuf {
    glib::user_data_dir().join("applications")
}
fn startup() -> PathBuf {
    glib::user_config_dir().join("autostart/smooth.desktop")
}
fn icons() -> PathBuf {
    glib::user_data_dir().join("icons/hicolor")
}
fn icon(size: u32) -> PathBuf {
    icons().join(format!("{size}x{size}/apps/smooth.png"))
}
/// The one of the file manager or the task manager.
fn drawing(id: &str) -> PathBuf {
    icons().join("scalable/apps").join(id.replace(".desktop", ".svg"))
}
fn extension() -> PathBuf {
    glib::user_data_dir().join("gnome-shell/extensions").join(UUID)
}

/// What a `.desktop` file says about a copy of the program.
fn entry(exe: &Path) -> String {
    include_str!("../res/smooth.desktop").replace("{comment}", tr("A shell for Ubuntu")).replace("{exec}", &in_entry(exe))
}
/// And about those beside it.
fn entry_of(part: usize, exe: &Path) -> String {
    let (text, about) = match part {
        0 => (include_str!("../res/smooth-files.desktop"), tr("Look at your files and folders, and put them in order")),
        _ => (include_str!("../res/smooth-tasks.desktop"), tr("See what runs on this computer, and end what hangs")),
    };
    text.replace("{name}", &parts::name(part)).replace("{comment}", about).replace("{new}", tr("New window")).replace("{exec}", &in_entry(exe))
}
/// A path as such a file has it, in quotes only where it needs them: `xdg-mime` looks for a program with the quotes in
/// its name, finds none and takes the next app.
fn in_entry(exe: &Path) -> String {
    if plain(exe) {
        return exe.to_string_lossy().into();
    }
    // Within quotes four signs need a `\`, which itself has to be written twice in such a file. `%` begins a field.
    let mut path = String::new();
    for c in exe.to_string_lossy().chars() {
        match c {
            '"' | '`' | '$' => path += "\\\\",
            '\\' => path += "\\\\\\",
            '%' => path.push('%'),
            _ => {}
        }
        path.push(c);
    }
    format!("\"{path}\"")
}

pub fn autostart() -> bool {
    let f = glib::KeyFile::new();
    let on = |k: &str| f.boolean("Desktop Entry", k).ok();
    // The second one is the switch that Tweaks and Startup Applications have for it.
    f.load_from_file(startup(), glib::KeyFileFlags::NONE).is_ok() && on("Hidden") != Some(true) && on("X-GNOME-Autostart-enabled") != Some(false)
}
pub fn set_autostart(on: bool) -> Done {
    if on {
        write(&startup(), entry(&exe()).as_bytes())
    } else {
        erase(&startup());
        Ok(())
    }
}

/// Write a file, unless it is there already.
pub fn write(to: &Path, bytes: &[u8]) -> Done {
    if std::fs::read(to).is_ok_and(|b| b == bytes) {
        return Ok(());
    }
    write_atomic(to, bytes).map_err(|e| wrong(format!("{}: {e}", to.display())))
}
/// Delete a file, and the folders above it if nothing else is in them. Those that every user has stay.
pub fn erase(f: &Path) {
    let _ = std::fs::remove_file(f);
    erase_above(f);
}
fn erase_above(f: &Path) {
    let stay = [glib::home_dir(), glib::user_data_dir(), glib::user_config_dir()];
    let above = f.ancestors().skip(1).take_while(|d| !stay.iter().any(|s| s.starts_with(d)));
    // Only goes if it is empty.
    above.take_while(|d| std::fs::remove_dir(d).is_ok()).for_each(drop);
}

/// Which version of the extension this is: a sum of all its files.
fn fingerprint() -> String {
    let all: Vec<u8> = files::EXTENSION.iter().flat_map(|(name, b)| [name.as_bytes(), &b.len().to_le_bytes(), b].concat()).collect();
    util::sha256(&all)[..16].into()
}
/// The files of the extension as they are written. GNOME Shell reads `metadata.json` when it loads the extension, so
/// the sum in there is the one of what is running, whatever has happened to the files since.
fn written() -> Vec<(&'static str, Vec<u8>)> {
    let stamped = |b: &[u8]| {
        let mut m: Map<String, Value> = serde_json::from_slice(b).unwrap_or_default();
        m.insert("fingerprint".into(), fingerprint().into());
        serde_json::to_vec_pretty(&m).unwrap_or_default()
    };
    files::EXTENSION.iter().map(|(name, b)| (*name, if *name == "metadata.json" { stamped(b) } else { b.to_vec() })).collect()
}
/// Whether the files on the disk are the ones of this version.
fn extension_is_ours() -> bool {
    written().iter().all(|(name, b)| std::fs::read(extension().join(name)).is_ok_and(|f| f == *b))
}
fn write_extension() -> Done {
    if extension_is_ours() && !extension().is_symlink() {
        return Ok(());
    }
    put_folder(&extension(), &written())
}
/// A folder with these files and nothing else in it. Until all of them are written, what was there stays: the disk may be full.
fn put_folder(dir: &Path, files: &[(&str, Vec<u8>)]) -> Done {
    // Beside it, for only there it is sure to be on the same disk. GNOME looks for extensions only at the login.
    let new = dir.with_file_name(".smooth.new");
    let _ = std::fs::remove_dir_all(&new);
    let done = files.iter().try_for_each(|(name, b)| write(&new.join(name), b)).and_then(|_| {
        // Somebody who works on the extension may have a link to its source there. That is not ours to write to.
        let _ = if dir.is_symlink() { std::fs::remove_file(dir) } else { std::fs::remove_dir_all(dir) };
        std::fs::rename(&new, dir).map_err(|e| wrong(format!("{}: {e}", dir.display())))
    });
    if done.is_err() {
        let _ = std::fs::remove_dir_all(&new);
    }
    done
}
fn erase_extension() {
    let dir = extension();
    if !dir.is_symlink() {
        let _ = std::fs::remove_dir_all(&dir);
    }
    erase(&dir);
}

/// Switch the extension on or off, as GNOME's own app for that does it. Only our own name is touched.
fn enable(on: bool) -> Done {
    for (key, add) in [("enabled-extensions", on), ("disabled-extensions", false)] {
        let s = util::settings("org.gnome.shell", key).ok_or_else(|| wrong("org.gnome.shell"))?;
        let mut all: Vec<String> = s.strv(key).iter().map(|u| u.to_string()).collect();
        if all.iter().any(|u| u == UUID) == add {
            continue;
        }
        all.retain(|u| u != UUID);
        all.extend(add.then(|| UUID.to_string()));
        if s.default_value(key) == Some(all.to_variant()) {
            s.reset(key);
        } else {
            s.set_strv(key, all).map_err(wrong)?;
        }
    }
    // Or it would be lost when we end.
    gio::Settings::sync();
    Ok(())
}
/// Ask GNOME Shell something. `None` where it does not run.
fn shell(interface: &str, method: &str, about: glib::Variant) -> Option<glib::Variant> {
    let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).ok()?;
    let (name, path, flags) = ("org.gnome.Shell", "/org/gnome/Shell", gio::DBusCallFlags::NO_AUTO_START);
    bus.call_sync(Some(name), path, interface, method, Some(&about), None, flags, 2000, gio::Cancellable::NONE).ok()?.try_child_value(0)
}
/// An error where the extension cannot work: in another desktop, or in another version of GNOME than it is for.
fn fits() -> Done {
    let metadata = files::EXTENSION.iter().find(|f| f.0 == "metadata.json").map_or(&[][..], |f| f.1);
    let made: Value = serde_json::from_slice(metadata).unwrap_or_default();
    let made: Vec<&str> = made["shell-version"].as_array().into_iter().flatten().filter_map(|v| v.as_str()).collect();
    let here = shell("org.freedesktop.DBus.Properties", "Get", ("org.gnome.Shell", "ShellVersion").to_variant());
    let fits = match here.and_then(|v| v.as_variant()?.get::<String>()) {
        Some(v) => made.contains(&v.split('.').next().unwrap_or_default()),
        // It may be too busy to answer.
        None => crate::app::gnome(),
    };
    if fits {
        return Ok(());
    }
    Err(wrong(tr("Smooth needs a desktop with GNOME {}").replace("{}", &made.join(", "))))
}
/// What GNOME Shell knows about the extension: its state, whether it is switched on, and what is wrong with it.
fn known() -> Option<(f64, bool, String)> {
    let all = glib::VariantDict::new(Some(&shell("org.gnome.Shell.Extensions", "GetExtensionInfo", (UUID,).to_variant())?));
    Some((all.lookup("state").ok()??, all.lookup("enabled").ok()??, all.lookup("error").ok().flatten().unwrap_or_default()))
}
/// Which version of the extension GNOME Shell runs, as far as that one says it.
fn running() -> Option<String> {
    glib::VariantDict::new(Some(&shell("org.gnome.Shell.Extensions", "GetExtensionInfo", (UUID,).to_variant())?)).lookup("fingerprint").ok()?
}
/// Whether GNOME Shell runs the extension. It looks for new ones only when somebody logs in.
fn loaded() -> bool {
    const ACTIVE: f64 = 1.0;
    for _ in 0..30 {
        match known() {
            None => return false,
            Some((ACTIVE, ..)) => return true,
            // It is just being switched on.
            Some(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    }
    false
}

/// Ask the running copy to leave, and wait until it has. Says whether there was one.
pub fn stop() -> Result<bool, Error> {
    match call(Call::Quit) {
        Some(pid) if !guard::ended(pid, Duration::from_secs(10)) => Err(wrong(tr("Smooth is still running"))),
        pid => Ok(pid.is_some()),
    }
}

/// What belongs to the installed copy: the entries in the list of apps, their icons and the extension.
fn write_beside() -> Done {
    write(&menu(), entry(&program()).as_bytes())?;
    for (part, id) in parts::IDS.iter().enumerate() {
        let exe = program().with_file_name([FILES, TASKS][part]);
        // Without the program it would be an app that does not open.
        if exe.is_file() {
            write(&drawing(id), parts::drawing(part))?;
            write(&entries().join(id), entry_of(part, &exe).as_bytes())?;
        }
    }
    files::ICONS.iter().try_for_each(|(size, b)| write(&icon(*size), b))?;
    look_again();
    write_extension()
}
/// Whoever shows icons looks at the time of this folder to see whether there are new ones. And "Open with" knows an app
/// only from a list that somebody has to write anew.
pub fn look_again() {
    let _ = std::fs::File::open(icons()).and_then(|d| d.set_modified(SystemTime::now()));
    let _ = Command::new("update-desktop-database").arg("-q").arg(entries()).stderr(Stdio::null()).status();
    let list = entries().join("mimeinfo.cache");
    if std::fs::read_to_string(&list).is_ok_and(|t| t.trim() == "[MIME Cache]") {
        erase(&list);
    }
}

/// Copy the programs to those of the user, with entries in the list of apps and the extension for GNOME Shell.
pub fn install() -> Done {
    // Before anything is written that would be of no use. Where nobody is logged in there is only GNOME's schema to go by.
    if crate::app::gnome() || util::settings("org.gnome.shell", "enabled-extensions").is_none() {
        fits()?;
    }
    let (from, to) = (exe(), program());
    let first = !menu().exists();
    let other = !is_program(&from);
    let mut ran = false;
    if other {
        for f in update::all(&from) {
            if !f.is_file() {
                return Err(wrong(tr("This file belongs to Smooth and is missing: {}").replace("{}", &f.to_string_lossy())));
            }
        }
        if let Some(f) = update::all(&to).iter().find(|f| somebody_elses(f)) {
            return Err(wrong(tr("Another program has this name already: {}").replace("{}", &f.to_string_lossy())));
        }
        ran = stop()?;
    }
    let done = put(&from, &to, other);
    if done.is_err() && ran {
        // The disk is full, for example. Whoever had a bar still has one: the programs there are all new or all old.
        let _ = guard::apart(&to).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    }
    done?;
    let there = loaded();
    // From now on the desktop starts the installed copy, not the downloaded one.
    if first || !there || autostart() {
        write(&startup(), entry(&to).as_bytes())?;
    }
    if !there {
        say(tr(AGAIN));
    } else if other {
        // Whoever reads what we say here waits until nobody can say anything more.
        guard::apart(&to).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(wrong)?;
    }
    if there && running().is_some_and(|v| v != fingerprint()) {
        println!("{}", tr(FINISH));
    }
    Ok(())
}

/// A program of this name that did not come from here. Ours all know what the app is called.
/// An empty file is nobody's: a full disk leaves one.
fn somebody_elses(f: &Path) -> bool {
    let of_ours = |b: Vec<u8>| [&b"io.github.alesloa.Smooth"[..], b"smooth@alesloa.github.io"].iter().any(|n| holds(&b, n));
    std::fs::read(f).is_ok_and(|b| !b.is_empty() && !of_ours(b))
}
fn holds(b: &[u8], what: &[u8]) -> bool {
    b.windows(what.len()).any(|w| w == what)
}

/// Everything that an install writes before the bar can start.
fn put(from: &Path, to: &Path, other: bool) -> Done {
    if other {
        std::fs::create_dir_all(home()).map_err(wrong)?;
        let copied = update::copy(from, to).map_err(|e| wrong(format!("{}: {e}", home().display())));
        update::clean_beside(to);
        copied?;
    }
    write_beside()?;
    enable(true)
}

/// After an update: what lies outside the data folder should be of the version that is there now.
pub fn refresh() {
    if !installed() {
        return;
    }
    if let Err(e) = write_beside() {
        eprintln!("{e}");
    }
}

/// What to tell the user if GNOME Shell still runs the extension of another version. `hello` is what it answered to
/// the greeting. One that comes straight from its source does not say which it is.
pub fn outdated(hello: &Value) -> Option<&'static str> {
    if hello["fingerprint"].as_str()? == fingerprint() {
        return None;
    }
    refresh();
    Some(tr(if extension_is_ours() { FINISH } else { INSTALL }))
}
/// What to tell the user if the extension does not answer, and waiting for it would not help.
pub fn obstacle() -> Option<Error> {
    if let Err(e) = fits() {
        return Some(e);
    }
    match known() {
        // GNOME has words for what is wrong with it.
        Some((.., e)) if !e.is_empty() => Some(wrong(e)),
        _ if util::setting_on("org.gnome.shell", "disable-user-extensions") == Some(true) => Some(wrong(tr("Extensions are switched off in GNOME, and Smooth needs one"))),
        // Only this one is switched off, or it was never there. Installing helps in both cases, logging in alone does not.
        Some((_, false, _)) => Some(wrong(tr(INSTALL))),
        _ => (!extension().exists()).then(|| wrong(tr(INSTALL))),
    }
}
/// And if it has not come after all.
pub fn absent() -> Error {
    obstacle().unwrap_or_else(|| wrong(tr(if extension_is_ours() { AGAIN } else { INSTALL })))
}
const AGAIN: &str = "Smooth is installed. Log out and in again to start it.";
const FINISH: &str = "Log out and in again to finish the update";
const INSTALL: &str = "Run smooth --install first, then log out and in again";

/// Undo all of it. Settings and lists are deleted only when the user says so.
pub fn uninstall() -> Done {
    if !ask(tr("Remove Smooth from this computer?"))? {
        return Ok(());
    }
    let to = program();
    stop()?;
    // While the programs are still there, should anything go wrong.
    instead::give_back();
    dress::off();
    undo_profile(&to).iter().for_each(|t| say(t));
    // The file there may be somebody else's.
    erase_above(&instead::service_file());
    if claude_undo().is_ok() {
        // Both were only there to give the status line back.
        for f in [earlier_line(), before_us(&claude_settings())] {
            let _ = std::fs::remove_file(f);
        }
    }
    set_autostart(false)?;
    // Without GNOME there is nothing to switch off, and the rest has to go all the same.
    let _ = enable(false);
    erase_extension();
    erase(&menu());
    files::ICONS.iter().for_each(|(size, _)| erase(&icon(*size)));
    for id in parts::IDS {
        erase(&entries().join(id));
        erase(&drawing(id));
    }
    look_again();
    update::clean_beside(&to);
    update::all(&to).iter().filter(|f| !somebody_elses(f)).for_each(|f| erase(f));
    // What copies find each other by. It would go with the session.
    for f in [crate::win::door(), crate::win::windows_door(), guard::latch(), instead::lock_file()] {
        let _ = std::fs::remove_file(&f);
        // Only goes if nothing is left in it.
        let _ = f.parent().map(std::fs::remove_dir);
    }
    // A folder chosen by a variable may hold more than our files.
    let ours = std::env::var_os("SMOOTH_HOME").is_none() && util::data_dir().exists();
    if ours && ask(tr("Delete your settings, notes and lists too?"))? {
        let _ = std::fs::remove_dir_all(util::data_dir());
    } else if ours {
        smooth_core::store::forget(&util::data_dir());
    }
    say(tr("Smooth has been removed."));
    Ok(())
}

/// What the profile for games or for work has closed would never come back without the task manager.
/// Gives back what there is to say if something is missing from now on.
fn undo_profile(exe: &Path) -> Option<String> {
    let tasks = exe.with_file_name(TASKS);
    if !tasks.exists() || somebody_elses(&tasks) {
        return None;
    }
    match Command::new(tasks).arg("--undo-profile").stdin(Stdio::null()).output() {
        Ok(o) if o.status.success() => None,
        Ok(o) => Some([&o.stdout, &o.stderr].map(|t| String::from_utf8_lossy(t).trim().to_string()).join("\n").trim().into()),
        Err(e) => Some(e.to_string()),
    }
}

/// A question to the user, in the terminal or in a window. No answer means no.
fn ask(text: &str) -> smooth_platform::Result<bool> {
    if !std::io::stdin().is_terminal() {
        let window = Command::new("zenity").args(["--question", "--no-markup", "--default-cancel", "--title", APP, "--text", text]).stderr(Stdio::null()).status();
        return window.map(|s| s.success()).map_err(|e| wrong(format!("zenity: {e}")));
    }
    print!("{text} [y/N] ");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    Ok(line.trim().eq_ignore_ascii_case("y"))
}
/// A word to the user, in the terminal or as a notification.
fn say(text: &str) {
    println!("{text}");
    if !std::io::stdout().is_terminal() {
        notify(text);
    }
}
pub fn failed(e: &Error) {
    eprintln!("{e}");
    if std::env::var_os("SMOOTH_TEST").is_none() && !std::io::stderr().is_terminal() {
        notify(&e.to_string());
    }
}
fn notify(text: &str) {
    // Not that it is from the app Smooth: GNOME takes away what an app has said when its program ends, and we are about to.
    let hints = HashMap::<&str, glib::Variant>::new();
    let what = (APP, 0u32, "smooth", APP, glib::markup_escape_text(text).as_str(), Vec::<String>::new(), hints, -1i32).to_variant();
    let name = "org.freedesktop.Notifications";
    let told = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)
        .and_then(|b| b.call_sync(Some(name), "/org/freedesktop/Notifications", name, "Notify", Some(&what), None, gio::DBusCallFlags::NONE, 2000, gio::Cancellable::NONE));
    if let Err(e) = told {
        eprintln!("Notify: {e}");
    }
}

// Claude Code tells its status line command how much of the limits is used. Being that command
// is the documented way to know, and needs no access to the user's account.

const FLAG: &str = "--claude-statusline";

fn claude_settings() -> PathBuf {
    std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).unwrap_or_else(|| glib::home_dir().join(".claude")).join("settings.json")
}
/// How the settings of Claude Code were before Smooth first changed them.
fn before_us(settings: &Path) -> PathBuf {
    settings.with_extension("json.before-smooth")
}
/// The status line the user had before, which keeps working.
fn earlier_line() -> PathBuf {
    util::data_dir().join("claude-line.txt")
}
fn read_settings() -> Result<Map<String, Value>, String> {
    let p = claude_settings();
    match std::fs::read_to_string(&p) {
        Ok(t) if t.trim().is_empty() => Ok(Default::default()),
        Ok(t) => match serde_json::from_str(t.trim_start_matches('\u{feff}')) {
            Ok(Value::Object(m)) => Ok(m),
            // Better not to touch a file we do not understand.
            _ => Err(format!("{}: {}", tr("This file cannot be read"), p.display())),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Default::default()),
        Err(e) => Err(e.to_string()),
    }
}
fn write_settings(m: Map<String, Value>) -> Result<(), String> {
    let text = serde_json::to_string_pretty(&Value::Object(m)).map_err(|e| e.to_string())?;
    // It may be a link to where somebody keeps all their settings, and it may be for their eyes only.
    let p = std::fs::canonicalize(claude_settings()).unwrap_or_else(|_| claude_settings());
    let allowed = p.metadata().map(|m| m.permissions());
    write_atomic(&p, (text + "\n").as_bytes()).and_then(|_| allowed.map_or(Ok(()), |a| std::fs::set_permissions(&p, a))).map_err(|e| e.to_string())
}
fn line_of(m: &Map<String, Value>) -> Option<&str> {
    m.get("statusLine")?.get("command")?.as_str()
}
/// Connected, and to a copy of Smooth that is still there: whoever moves or deletes it can connect again.
pub fn claude_ready() -> bool {
    read_settings().is_ok_and(|m| line_of(&m).is_some_and(|l| l.contains(FLAG) && copy(l).is_none_or(|p| p.is_file())))
}
/// Which copy of Smooth a status line runs. `None` if that is not plain to see: whoever has put a command of their own around it knows better.
fn copy(line: &str) -> Option<PathBuf> {
    let words = glib::shell_parse_argv(line.split_once(FLAG)?.0).ok()?;
    let [p] = &words[..] else { return None };
    Some(PathBuf::from(p)).filter(|p| p.is_absolute())
}
/// A path as a word for a shell, in quotes only where it needs them.
pub fn word(path: &Path) -> String {
    let p = path.to_string_lossy();
    if plain(path) {
        p.into()
    } else {
        glib::shell_quote(&*p).to_string_lossy().into_owned()
    }
}
/// Whether nothing in a path means something else to whoever reads it.
pub fn plain(path: &Path) -> bool {
    path.to_string_lossy().chars().all(|c| c.is_ascii_alphanumeric() || "/._-+".contains(c))
}
/// Called only when the user asks for it.
pub fn claude_setup() -> Result<(), String> {
    let mut m = read_settings()?;
    let p = claude_settings();
    if !p.parent().is_some_and(|d| d.is_dir()) {
        return Err(tr("Claude Code was not found on this computer").into());
    }
    match line_of(&m) {
        Some(c) if c.contains(FLAG) => {}
        Some(c) => write_atomic(&earlier_line(), c.as_bytes()).map_err(|e| e.to_string())?,
        None => {
            let _ = std::fs::remove_file(earlier_line());
        }
    }
    let copy = before_us(&p);
    if p.exists() && !copy.exists() {
        std::fs::copy(&p, &copy).map_err(|e| e.to_string())?;
    }
    let mut line = m.get("statusLine").and_then(|l| l.as_object()).cloned().unwrap_or_default();
    line.insert("type".into(), "command".into());
    line.insert("command".into(), format!("{} {FLAG}", word(&exe())).into());
    m.insert("statusLine".into(), line.into());
    write_settings(m)
}
/// Give the user their own status line back, and forget what Claude Code told.
pub fn claude_undo() -> Result<(), String> {
    let _ = std::fs::remove_file(crate::jobs::claude_file());
    let mut m = read_settings()?;
    if !line_of(&m).is_some_and(|c| c.contains(FLAG)) {
        return Ok(());
    }
    match std::fs::read_to_string(earlier_line()) {
        Ok(c) => m["statusLine"]["command"] = c.into(),
        Err(_) => {
            m.shift_remove("statusLine");
        }
    }
    write_settings(m)
}

/// The status line itself: remember the limits, then print what the user's own line prints.
pub fn claude_line() {
    let mut json = String::new();
    let _ = std::io::stdin().read_to_string(&mut json);
    let plan = smooth_core::usage::claude(&json, util::now());
    if plan.is_some() {
        let _ = write_atomic(&crate::jobs::claude_file(), json.as_bytes());
    }
    if let Ok(line) = std::fs::read_to_string(earlier_line()) {
        if let Ok(mut p) = Command::new("bash").arg("-c").arg(line).stdin(Stdio::piped()).spawn() {
            if let Some(mut i) = p.stdin.take() {
                let _ = i.write_all(json.as_bytes());
            }
            let _ = p.wait();
            return;
        }
    }
    let v: Value = serde_json::from_str(&json).unwrap_or_default();
    let ai = smooth_core::config::Config::load(&crate::app::file("config.toml")).ai;
    let left = if ai.count == smooth_core::config::Count::Left { " left" } else { "" };
    let mut out = v.pointer("/model/display_name").and_then(|m| m.as_str()).unwrap_or("Claude").to_string();
    for w in plan.iter().flat_map(|p| &p.windows) {
        out += &format!(" · {} {:.0}%{left}", if w.length < 86400 { "5h" } else { "7d" }, ai.shown(w.used / 100.0) * 100.0);
    }
    println!("{out}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_which_copy_a_status_line_runs() {
        assert_eq!(copy("/opt/smooth --claude-statusline"), Some("/opt/smooth".into()));
        assert_eq!(copy("'/opt/My Apps/smooth' --claude-statusline"), Some("/opt/My Apps/smooth".into()));
        for own in [
            "bash -c '/opt/smooth --claude-statusline | head -1'",
            "env \"/opt/smooth\" --claude-statusline",
            "/opt/wrap /opt/smooth --claude-statusline",
            "~/smooth --claude-statusline",
            "ccusage statusline",
        ] {
            assert_eq!(copy(own), None, "{own}");
        }
    }
    #[test]
    fn a_home_behind_a_link_is_the_same_home() {
        let dir = std::env::temp_dir().join(format!("smooth-link-{}", std::process::id())).join("x");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
        std::fs::create_dir_all(dir.join("real/bin")).unwrap();
        let dir = dir.canonicalize().unwrap();
        std::os::unix::fs::symlink(dir.join("real"), dir.join("link")).unwrap();
        let exe = dir.join("real/bin/smooth");
        assert!(lies_in(&exe, &dir.join("link/bin")) && lies_in(&exe, &dir.join("real/bin")));
        assert!(!lies_in(&exe, &dir.join("link")) && !lies_in(&exe, &dir.join("none")));
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }
    #[test]
    fn the_extension_before_stays_until_the_new_one_is_whole() {
        let top = std::env::temp_dir().join(format!("smooth-folder-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&top);
        let dir = top.join("extensions/it");
        let names = |d: &Path| {
            let mut v: Vec<_> = std::fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
            v.sort();
            v
        };
        let file = |name: &'static str| (name, b"new".to_vec());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("old.js"), "old").unwrap();
        // The second one cannot be written: there is a file where its folder would have to be.
        assert!(put_folder(&dir, &[file("a"), file("a/b")]).is_err());
        assert_eq!((names(&dir), names(&top.join("extensions"))), (vec!["old.js".to_string()], vec!["it".to_string()]));
        put_folder(&dir, &[file("a"), file("c/b")]).unwrap();
        assert_eq!((names(&dir), names(&top.join("extensions"))), (vec!["a".to_string(), "c".to_string()], vec!["it".to_string()]));
        // A link to the source goes, and the source stays.
        std::fs::rename(&dir, top.join("source")).unwrap();
        std::os::unix::fs::symlink(top.join("source"), &dir).unwrap();
        put_folder(&dir, &[file("d")]).unwrap();
        assert!(!dir.is_symlink() && names(&dir) == ["d"] && names(&top.join("source")) == ["a", "c"]);
        std::fs::remove_dir_all(top).unwrap();
    }
    #[test]
    fn a_program_of_somebody_else_is_known() {
        let f = std::env::temp_dir().join(format!("smooth-else-{}", std::process::id()));
        assert!(!somebody_elses(&f), "there is none");
        std::fs::write(&f, "").unwrap();
        assert!(!somebody_elses(&f), "what a full disk leaves");
        std::fs::write(&f, "#!/bin/sh\necho smooth\n").unwrap();
        assert!(somebody_elses(&f));
        std::fs::write(&f, b"\x7fELF..io.github.alesloa.Smooth.Files..").unwrap();
        assert!(!somebody_elses(&f));
        std::fs::remove_file(f).unwrap();
        assert!(!somebody_elses(&exe()));
    }
    #[test]
    fn a_profile_is_undone_by_our_task_manager_only() {
        let dir = std::env::temp_dir().join(format!("smooth-profile-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (exe, tasks, told) = (dir.join("smooth"), dir.join(TASKS), dir.join("told"));
        assert_eq!(undo_profile(&exe), None);
        // Not by us: a test beside this one that starts a program holds on to what we write, and then it does not run.
        let write = |text: &str| assert!(Command::new("sh").args(["-c", "printf %s \"$1\" > \"$0\" && chmod 755 \"$0\""]).arg(&tasks).arg(text).status().unwrap().success());
        for (mark, ours) in [("", false), ("# io.github.alesloa.Smooth.Tasks", true)] {
            write(&format!("#!/bin/sh\n{mark}\necho \"$@\" > '{}'\n", told.display()));
            assert_eq!(undo_profile(&exe), None);
            assert_eq!(std::fs::read_to_string(&told).unwrap_or_default(), if ours { "--undo-profile\n" } else { "" });
        }
        write("#!/bin/sh\n# io.github.alesloa.Smooth.Tasks\necho 'Did not start: Chat'\nexit 1\n");
        assert_eq!(undo_profile(&exe).as_deref(), Some("Did not start: Chat"), "nobody else would say it");
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn folders_go_only_when_they_are_empty() {
        let dir = std::env::temp_dir().join(format!("smooth-erase-{}", std::process::id()));
        let f = dir.join("dbus-1/services/x.service");
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        for p in [&f, &dir.join("other")] {
            std::fs::write(p, "x").unwrap();
        }
        erase_above(&f);
        assert!(f.is_file());
        erase(&f);
        assert!(!dir.join("dbus-1").exists() && dir.join("other").is_file());
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn a_shell_reads_the_path_as_it_is() {
        assert_eq!(word(Path::new("/opt/smooth-0.6")), "/opt/smooth-0.6");
        for p in ["/opt/My Apps/smooth", "/opt/it's/smooth", "/opt/$HOME/smooth"] {
            assert_eq!(copy(&format!("{} {FLAG}", word(Path::new(p)))), Some(p.into()));
        }
    }
    /// The way GNOME reads it: first the file, then the line in it.
    #[test]
    fn the_desktop_finds_the_program() {
        for p in ["/home/me/.local/bin/smooth", "/opt/My Apps/smooth", "/opt/a\"b$c`d\\e/smooth"] {
            let f = glib::KeyFile::new();
            f.load_from_data(&entry(Path::new(p)), glib::KeyFileFlags::NONE).unwrap();
            assert_eq!(glib::shell_parse_argv(f.string("Desktop Entry", "Exec").unwrap()).unwrap(), [p], "{p}");
        }
        assert!(entry(Path::new("/opt/100%/smooth")).contains("Exec=\"/opt/100%%/smooth\"\n"));
        // `xdg-mime` takes quotes for a part of the name.
        assert!(entry(Path::new("/home/me/.local/bin/smooth")).contains("Exec=/home/me/.local/bin/smooth\n"));
        assert!(entry_of(0, Path::new("/opt/smooth-files")).contains("Exec=/opt/smooth-files "));
    }
    #[test]
    fn both_apps_have_an_entry() {
        for (part, kind) in ["FileManager", "Monitor"].into_iter().enumerate() {
            let f = glib::KeyFile::new();
            f.load_from_data(&entry_of(part, Path::new("/opt/My Apps/x")), glib::KeyFileFlags::NONE).unwrap();
            let of = |k: &str| f.string("Desktop Entry", k).unwrap().to_string();
            assert!(of("Exec").starts_with("\"/opt/My Apps/x\"") && of("Categories").contains(kind) && !f.to_data().contains('{'));
            assert_eq!(of("Icon") + ".desktop", parts::IDS[part]);
            assert_ne!(of("Name"), tr(["Files", "Task Manager"][part]));
        }
    }
    #[test]
    fn the_whole_extension_is_in_the_program() {
        let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extension");
        let mut there = vec![];
        let mut dirs = vec![from.clone()];
        while let Some(d) = dirs.pop() {
            for p in std::fs::read_dir(d).unwrap().map(|e| e.unwrap().path()) {
                if p.is_dir() {
                    dirs.push(p);
                } else {
                    there.push(p.strip_prefix(&from).unwrap().to_string_lossy().into_owned());
                }
            }
        }
        there.retain(|n| !n.split('/').any(|p| p.starts_with('.')));
        there.sort();
        let mut ours: Vec<&str> = files::EXTENSION.iter().map(|f| f.0).collect();
        ours.sort();
        assert_eq!(ours, there);
        for (name, b) in files::EXTENSION {
            assert!(std::fs::read(from.join(name)).unwrap() == *b, "{name}");
        }
        assert!(ours.contains(&"extension.js"));
    }
    #[test]
    fn the_extension_says_which_it_is() {
        let m: Value = serde_json::from_slice(&written().iter().find(|f| f.0 == "metadata.json").unwrap().1).unwrap();
        assert_eq!((m["uuid"].as_str(), m["fingerprint"].as_str()), (Some(UUID), Some(&fingerprint()[..])));
        let hello = |v: Value| outdated(&serde_json::json!({ "version": 1, "fingerprint": v })).is_some();
        assert!(!hello(Value::Null) && !hello(fingerprint().into()) && hello("another".into()));
    }
}
