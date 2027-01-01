//! Installed apps, their icons, and what is pinned to the dock.
use crate::image::{self, Pixels};
use crate::{bridge, theme, util, Error, Post, Result};
use gio::prelude::*;
use gio_unix::DesktopAppInfo;
use serde_json::json;
use smooth_core::removal::{self, By, Entry, Remove};
use smooth_core::tasks::Shortcut;
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct App {
    /// The name of its desktop file, as GNOME Shell has it; a `steam:` link for games.
    pub id: String,
    pub name: String,
    /// The program behind the entry, if there is one of its own.
    pub target: String,
    /// The folder of a snap, a flatpak or a game.
    pub place: String,
    /// What it is besides its name: "Web Browser", and the words it wants to be found by.
    pub words: Vec<String>,
    pub remove: Remove,
}

/// Programs that run others say nothing about what they run.
fn runs_others(program: &str) -> bool {
    let name = program.rsplit('/').next().unwrap_or_default();
    const EXACT: [&str; 14] = ["sh", "bash", "dash", "zsh", "env", "java", "node", "snap", "flatpak", "xdg-open", "gio", "gtk-launch", "false", "gjs-console"];
    EXACT.contains(&name) || ["python", "perl", "ruby", "electron", "wine"].iter().any(|p| name.starts_with(p))
}
/// Entries that hand something to a common program, such as a web page to a browser, must not claim every window of
/// that program. The flag says whether the entry has arguments.
fn own_targets(v: Vec<(App, bool)>) -> Vec<App> {
    let plain: HashSet<String> = v.iter().filter(|a| !a.1).map(|a| a.0.target.clone()).collect();
    v.into_iter()
        .map(|(mut a, args)| {
            if runs_others(&a.target) || args && plain.contains(&a.target) {
                a.target.clear();
            }
            a
        })
        .collect()
}
/// A word of an `Exec` line as it is without files: `%U` leaves nothing, also within a word, and `%%` is a `%`.
fn filled(w: &str) -> String {
    let mut c = w.chars();
    let mut out = String::new();
    while let Some(x) = c.next() {
        out.extend(if x == '%' { c.next().filter(|x| *x == '%') } else { Some(x) });
    }
    out
}
/// The words of an `Exec` line, without what `env` sets and the places for files.
fn words(line: &str) -> Vec<String> {
    let v = glib::shell_parse_argv(line).unwrap_or_default();
    let mut v: Vec<String> = v.iter().map(|w| w.to_string_lossy()).map(|w| (w.is_empty(), filled(&w))).filter(|(was, w)| *was || !w.is_empty()).map(|w| w.1).collect();
    if v.first().is_some_and(|w| w == "env" || w.ends_with("/env")) {
        let n = v.iter().skip(1).take_while(|w| w.contains('=') || w.starts_with('-')).count();
        v.drain(..=n);
    }
    v
}
fn command(a: &DesktopAppInfo) -> Vec<String> {
    a.commandline().map(|c| words(&c.to_string_lossy())).unwrap_or_default()
}
/// The file behind the name of a program, with links followed, as the list of processes has it.
fn program(name: &str) -> String {
    let p = glib::find_program_in_path(name).and_then(|p| p.canonicalize().ok());
    p.map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
}
/// The number of a game that an entry only hands to Steam.
fn game(command: &[String]) -> Option<&str> {
    command.iter().find_map(|w| w.strip_prefix(STEAM))
}

fn entries() -> Vec<DesktopAppInfo> {
    gio::AppInfo::all().into_iter().filter_map(|a| a.downcast().ok()).collect()
}
/// An entry by its id, by the path of its file, or by its id without the ending.
fn entry(id: &str) -> Option<DesktopAppInfo> {
    if id.starts_with('/') {
        return id.ends_with(".desktop").then(|| DesktopAppInfo::from_filename(id)).flatten();
    }
    if id.is_empty() || id.contains([':', '/']) {
        return None;
    }
    DesktopAppInfo::new(id).or_else(|| (!id.ends_with(".desktop")).then(|| DesktopAppInfo::new(&format!("{id}.desktop"))).flatten())
}
/// The entry that starts a program, for programs that go by their path.
fn entry_of(exe: &str) -> Option<DesktopAppInfo> {
    let starts = |a: &DesktopAppInfo| command(a).first().is_some_and(|c| program(c) == exe);
    if runs_others(exe) {
        None
    } else {
        entries().into_iter().find(|a| a.should_show() && starts(a))
    }
}

/// Everything GNOME shows in its app grid.
pub fn installed() -> Vec<App> {
    let all: Vec<DesktopAppInfo> = entries().into_iter().filter(|a| a.should_show()).collect();
    let removes = removals(&all);
    let mut seen = HashSet::new();
    let mut v = vec![];
    for (a, remove) in all.iter().zip(removes) {
        let command = command(a);
        let mut app = App { id: a.id().unwrap_or_default().into(), name: a.display_name().into(), remove, ..Default::default() };
        app.words = a.generic_name().into_iter().chain(a.keywords()).map(String::from).filter(|w| !w.trim().is_empty()).collect();
        // The same thing under two names, as some leave behind when they change theirs.
        if app.id.is_empty() || !command.is_empty() && !seen.insert((app.name.clone(), command.clone())) {
            continue;
        }
        if let Some(n) = game(&command) {
            (app.id, app.remove) = (format!("{STEAM}{n}"), Remove::Steam(n.into()));
        } else if let Some(p) = place(a) {
            app.place = p;
        } else {
            app.target = command.first().map(|c| program(c)).unwrap_or_default();
        }
        v.push((app, command.len() > 1));
    }
    own_targets(v)
}
/// Where a snap or a flatpak is.
fn place(a: &DesktopAppInfo) -> Option<String> {
    if let Some(name) = a.string("X-SnapInstanceName") {
        return Some(format!("/snap/{name}/current"));
    }
    let (id, file) = (a.string("X-Flatpak")?, a.filename()?);
    let root = file.ancestors().find(|p| p.ends_with("flatpak"))?;
    Some(root.join("app").join(id).join("current/active/files").to_string_lossy().into_owned())
}

/// What a program prints, in English.
fn output<S: AsRef<OsStr>>(program: &str, args: impl IntoIterator<Item = S>) -> Option<String> {
    let o = std::process::Command::new(program).args(args).env("LC_ALL", "C.UTF-8").stdin(std::process::Stdio::null()).output().ok()?;
    Some(String::from_utf8_lossy(&o.stdout).into_owned())
}
const PACKAGES: &str = "/var/lib/dpkg/status";
/// What takes each of these apps away.
fn removals(all: &[DesktopAppInfo]) -> Vec<Remove> {
    let own = glib::user_data_dir().join("applications");
    // A copy the user has changed belongs to the same package as the one it hides.
    let file = |a: &DesktopAppInfo| {
        let f = a.filename()?;
        let hidden = f.strip_prefix(&own).ok().and_then(|rest| glib::system_data_dirs().iter().map(|d| d.join("applications").join(rest)).find(|p| p.is_file()));
        Some(hidden.unwrap_or(f))
    };
    let files: Vec<PathBuf> = all.iter().map(|a| file(a).unwrap_or_default()).collect();
    let apart = |a: &DesktopAppInfo| a.has_key("X-SnapInstanceName") || a.has_key("X-Flatpak");
    let ask: Vec<&PathBuf> = all.iter().zip(&files).filter(|(a, f)| !apart(a) && f.is_absolute() && !f.starts_with(&own)).map(|x| x.1).collect();
    let answer = if ask.is_empty() { None } else { output("dpkg", [OsStr::new("-S")].into_iter().chain(ask.iter().map(|f| f.as_os_str()))) }.unwrap_or_default();
    let owners: HashMap<&str, &str> = removal::owners(&answer).into_iter().collect();
    let mut many: HashMap<&str, usize> = HashMap::new();
    owners.values().for_each(|p| *many.entry(p).or_default() += 1);
    let status = std::fs::read(PACKAGES).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let stay = removal::needed(&status);
    let one = |(a, f): (&DesktopAppInfo, &PathBuf)| {
        let entry = |by, key: &str, name: &str| Remove::Entry(Entry { by, key: key.into(), name: name.into() });
        let name = a.display_name();
        if let Some(snap) = a.string("X-SnapInstanceName") {
            // The base of all others and the like.
            let kind = std::fs::read_to_string(format!("/snap/{snap}/current/meta/snap.yaml")).unwrap_or_default();
            let part = kind.lines().find_map(|l| l.strip_prefix("type:")).is_some_and(|t| t.trim() != "app");
            return if part { Remove::No } else { entry(By::Snap, &snap, &name) };
        }
        if let Some(id) = a.string("X-Flatpak") {
            let by = if f.starts_with(glib::user_data_dir()) { By::OwnFlatpak } else { By::Flatpak };
            return entry(by, &id, &name);
        }
        match owners.get(&*f.to_string_lossy()) {
            Some(p) if stay.contains(p) => Remove::No,
            // With several apps in it the package is what goes.
            Some(p) => entry(By::Package, p, if many[p] > 1 { p } else { &name }),
            None if f.starts_with(&own) => entry(By::File, &f.to_string_lossy(), &name),
            None => Remove::No,
        }
    };
    all.iter().zip(&files).map(one).collect()
}
/// Whether something is still there.
pub fn listed(e: &Entry) -> bool {
    match e.by {
        By::Package => output("dpkg-query", ["-W", "-f", "${db:Status-Status}", "--", &e.key]).is_some_and(|s| s == "installed"),
        By::Snap => Path::new("/snap").join(&e.key).join("current").exists(),
        By::Flatpak => Path::new("/var/lib/flatpak/app").join(&e.key).exists(),
        By::OwnFlatpak => glib::user_data_dir().join("flatpak/app").join(&e.key).exists(),
        By::File => Path::new(&e.key).exists(),
    }
}
/// The packages that would go along with this one. An error if the desktop is among them; nothing is changed.
pub fn along(e: &Entry) -> std::result::Result<Vec<String>, String> {
    if e.by != By::Package {
        return Ok(vec![]);
    }
    let answer = output("apt-get", ["-s", "remove", "--", &e.key]).ok_or("apt-get does not answer")?;
    let status = std::fs::read(PACKAGES).map_err(|e| e.to_string())?;
    let status = String::from_utf8_lossy(&status);
    let stay = removal::needed(&status);
    let going = removal::going(&answer);
    match going.iter().find(|p| stay.contains(*p)) {
        Some(p) => Err(format!("The desktop needs {p}")),
        None if going.is_empty() => Err(format!("{} cannot be removed", e.key)),
        None => Ok(going.into_iter().map(String::from).collect()),
    }
}

/// Take an app off the computer. `Ok(false)`: somebody has thought better of it. It is gone when this returns, but for
/// games: Steam asks its own questions and takes its time.
pub fn uninstall(r: &Remove) -> std::result::Result<bool, String> {
    let e = match r {
        Remove::No => return Ok(false),
        Remove::Steam(n) => return if util::open(&format!("steam://uninstall/{n}")) { Ok(true) } else { Err("Steam does not answer".into()) },
        Remove::Entry(e) => e,
    };
    let Some(line) = e.command() else {
        return gio::File::for_path(&e.key).trash(gio::Cancellable::NONE).map(|_| true).map_err(|e| e.message().to_string());
    };
    along(e)?;
    let o = std::process::Command::new(&line[0]).args(&line[1..]).stdin(std::process::Stdio::null()).output().map_err(|e| e.to_string())?;
    match o.status.code() {
        Some(0) => Ok(true),
        // This is how `pkexec` says that its question was closed.
        Some(126) if line[0] == "pkexec" => Ok(false),
        _ => Err(String::from_utf8_lossy(&o.stderr).lines().rfind(|l| !l.trim().is_empty()).unwrap_or("It did not work").to_string()),
    }
}

const STEAM: &str = "steam://rungameid/";
/// Where Steam lives: its own package, the snap, the flatpak.
fn steam_root() -> Option<PathBuf> {
    let home = glib::home_dir();
    let at = [".local/share/Steam", ".steam/steam", "snap/steam/common/.local/share/Steam", ".var/app/com.valvesoftware.Steam/.local/share/Steam"];
    at.iter().map(|p| home.join(p)).find(|p| p.join("steamapps").is_dir())
}
fn steam_libs() -> Vec<PathBuf> {
    use smooth_core::feeds::vdf;
    let Some(root) = steam_root() else { return vec![] };
    let mut libs = vec![root.clone()];
    if let Ok(t) = std::fs::read_to_string(root.join("steamapps/libraryfolders.vdf")) {
        libs.extend(vdf(&t, "path").into_iter().map(PathBuf::from));
    }
    let mut seen = HashSet::new();
    libs.retain(|p| p.canonicalize().is_ok_and(|p| seen.insert(p)));
    libs
}
/// Installed Steam games.
pub fn steam() -> Vec<App> {
    let mut out: Vec<App> = vec![];
    for l in steam_libs() {
        for a in games(&l) {
            if !out.iter().any(|o| o.id == a.id) {
                out.push(a);
            }
        }
    }
    out
}
/// The games in one library.
fn games(lib: &Path) -> Vec<App> {
    use smooth_core::feeds::vdf;
    let one = |f: std::fs::DirEntry| {
        let n = f.file_name().to_string_lossy().into_owned();
        let t = std::fs::read_to_string(f.path()).ok().filter(|_| n.starts_with("appmanifest_") && n.ends_with(".acf"))?;
        let (id, name) = (vdf(&t, "appid").first()?.to_string(), vdf(&t, "name").first()?.to_string());
        // What games are run with is in the same list.
        let tool = ["Steamworks", "Steam Linux Runtime", "Proton "].iter().any(|p| name.starts_with(p));
        let place = vdf(&t, "installdir").first().map(|d| lib.join("steamapps/common").join(d).to_string_lossy().into_owned()).unwrap_or_default();
        (!tool).then(|| App { id: format!("{STEAM}{id}"), name, place, remove: Remove::Steam(id), ..Default::default() })
    };
    std::fs::read_dir(lib.join("steamapps")).into_iter().flatten().flatten().filter_map(one).collect()
}
fn steam_icon(app: &str, px: i32) -> Option<Pixels> {
    let root = steam_root()?;
    let dir = root.join("appcache/librarycache").join(app);
    // Newer Steam keeps the square icon under a hashed name.
    let hashed = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|f| f.path()).find(|p| p.extension().is_some_and(|e| e == "jpg") && p.file_stem().is_some_and(|s| s.len() == 40));
    let old = root.join(format!("appcache/librarycache/{app}_icon.jpg"));
    // With a shortcut to a game comes an icon in the theme.
    let file = hashed.or(old.exists().then_some(old)).or_else(|| theme::first(&[&format!("steam_icon_{app}"), "steam"], px as u32, None))?;
    image::load(&file.to_string_lossy(), px as u32).ok()
}

/// The file of an icon as GNOME describes it.
fn drawn(i: &gio::Icon, px: i32) -> Option<PathBuf> {
    if let Some(f) = i.downcast_ref::<gio::FileIcon>() {
        return f.file().path();
    }
    let names = i.downcast_ref::<gio::ThemedIcon>()?.names();
    theme::first(&names.iter().map(|n| n.as_str()).collect::<Vec<_>>(), px as u32, None)
}
/// What GNOME shows for an app that has no icon.
const PLAIN: &str = "application-x-executable";
/// The icon of an app id or of any file. `px` is the wanted size in pixels.
pub fn icon(id: &str, px: i32) -> Option<Pixels> {
    if let Some(app) = id.strip_prefix(STEAM) {
        return steam_icon(app, px);
    }
    let file = match entry(id).or_else(|| if id.starts_with('/') { entry_of(id) } else { None }) {
        Some(a) => a.icon().and_then(|i| drawn(&i, px)).or_else(|| theme::find(PLAIN, px as u32, None)),
        None if id.starts_with('/') => {
            let about = gio::File::for_path(id).query_info("standard::icon", gio::FileQueryInfoFlags::NONE, gio::Cancellable::NONE).ok()?;
            drawn(&about.icon()?, px)
        }
        None => None,
    }?;
    image::load(&file.to_string_lossy(), px as u32).ok().map(image::trim)
}
/// Is there an icon for this program? Programs have none in them; only what an app starts has one.
pub fn has_icon(exe: &str) -> bool {
    entry_of(exe).is_some()
}

/// A small preview of a file: the picture itself, a page, a video frame, or else its icon.
pub fn preview(path: &str, px: i32) -> Option<Pixels> {
    image::load(path, px as u32).ok().or_else(|| thumbnail(path, px)).or_else(|| icon(path, px))
}
/// The preview the file manager has made, or one made now by whatever the system has for this kind of file.
fn thumbnail(path: &str, px: i32) -> Option<Pixels> {
    let about = gio::File::for_path(path).query_info("standard::content-type,thumbnail::*", gio::FileQueryInfoFlags::NONE, gio::Cancellable::NONE).ok()?;
    if let Some(p) = about.attribute_byte_string("thumbnail::path").filter(|_| about.boolean("thumbnail::is-valid")) {
        return image::load(p.as_str(), px as u32).ok();
    }
    let kind = about.content_type()?;
    let makers = glib::system_data_dirs().into_iter().flat_map(|d| std::fs::read_dir(d.join("thumbnailers")).into_iter().flatten().flatten().map(|f| f.path()));
    let line = makers.into_iter().find_map(|f| {
        let k = glib::KeyFile::new();
        k.load_from_file(f, glib::KeyFileFlags::NONE).ok()?;
        let get = |n| k.string("Thumbnailer Entry", n).ok();
        let here = get("TryExec").is_none_or(|t| glib::find_program_in_path(t).is_some());
        (here && get("MimeType")?.split(';').any(|m| m == kind)).then(|| get("Exec")).flatten()
    })?;
    drawn_by(&line, Path::new(path), px)
}
/// What the maker of previews with this command line draws of a file. A broken file can make it do anything, so it runs
/// where GNOME runs it too: in a cage without network, in which there is nothing but the system and this one file.
fn drawn_by(line: &str, path: &Path, px: i32) -> Option<Pixels> {
    // Ubuntu lets some of them write nowhere but to a file with the name GNOME gives it.
    const OUT: &str = ".gnome_desktop_thumbnail.png";
    let kind = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let (file, out) = (Path::new("/tmp").join(format!("file{kind}")), Path::new("/tmp").join(OUT));
    let fill = |w: std::ffi::OsString| match w.to_str() {
        Some("%u") => gio::File::for_path(&file).uri().to_string().into(),
        Some("%i") => file.clone().into(),
        Some("%o") => out.clone().into(),
        Some("%s") => px.to_string().into(),
        _ => w,
    };
    let maker = glib::shell_parse_argv(line).ok()?.into_iter().map(fill);
    let room = glib::mkdtemp(std::env::temp_dir().join("smooth-preview-XXXXXX"))?;
    let given = [OsStr::new("--bind"), room.as_os_str(), OsStr::new("/tmp"), OsStr::new("--ro-bind"), path.as_os_str(), file.as_os_str()];
    let argv: Vec<_> = CAGE.split(' ').map(OsStr::new).chain(given).map(OsStr::to_owned).chain(maker).collect();
    let made = finished(&argv).then(|| image::load(&room.join(OUT).to_string_lossy(), px as u32).ok()).flatten();
    let _ = std::fs::remove_dir_all(&room);
    made
}
/// `bwrap` comes with GNOME.
const CAGE: &str = "bwrap --unshare-all --die-with-parent --chdir / --setenv GIO_USE_VFS local --proc /proc --dev /dev \
    --ro-bind /usr /usr --symlink usr/bin /bin --symlink usr/sbin /sbin --symlink usr/lib /lib --symlink usr/lib64 /lib64 \
    --ro-bind-try /etc/ld.so.cache /etc/ld.so.cache --ro-bind-try /etc/alternatives /etc/alternatives \
    --ro-bind-try /etc/fonts /etc/fonts --ro-bind-try /var/cache/fontconfig /var/cache/fontconfig";
/// Runs a program and tells whether it did what it was for.
fn finished(argv: &[std::ffi::OsString]) -> bool {
    let quiet = std::process::Stdio::null;
    let Some((program, args)) = argv.split_first() else { return false };
    let Ok(mut run) = std::process::Command::new(program).args(args).stdin(quiet()).stdout(quiet()).stderr(quiet()).spawn() else { return false };
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        match run.try_wait() {
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(20)),
            Ok(Some(s)) => return s.success(),
            // A broken file can keep them busy for ever.
            _ => {
                let _ = run.kill();
                let _ = run.wait();
                return false;
            }
        }
    }
}

/// Made for a few lines on a screenshot, but they do not say of themselves that they draw.
const DRAWING: [&str; 2] = ["com.github.maoschanz.drawing.desktop", "swappy.desktop"];

/// Whether a program with these categories changes pictures and does not only show them.
fn draws(categories: &str) -> bool {
    let has = |k: &str| categories.split(';').any(|x| x == k);
    (has("RasterGraphics") || has("2DGraphics")) && !has("Viewer")
}

/// Open a picture where it can be drawn on: in a program made for it, in whatever else paints, or in whatever opens
/// pictures here.
pub fn draw_on(path: &str) -> bool {
    let kind = gio::content_type_guess(Some(path), None::<&[u8]>).0;
    let all: Vec<DesktopAppInfo> = gio::AppInfo::all_for_type(&kind).into_iter().filter_map(|a| a.downcast().ok()).collect();
    let made = DRAWING.iter().find_map(|id| all.iter().find(|a| a.id().is_some_and(|i| i == *id)));
    let app = made.or_else(|| all.iter().find(|a| draws(&a.categories().unwrap_or_default())));
    app.and_then(|a| a.id()).is_some_and(|id| launch_with(&id, &[path])) || util::edit(path)
}
/// What a program that sends notifications calls itself; empty if nobody knows.
pub fn sender_name(id: &str) -> String {
    entry(id).map(|a| a.display_name().into()).unwrap_or_default()
}
/// The picture a program named for its notifications, when it is no app GNOME knows.
pub fn sender_icon(id: &str) -> Option<Pixels> {
    image::load(&theme::find(id, 128, None)?.to_string_lossy(), 128).ok()
}

/// Start an app; if it is running, it opens another window. What is wrong with it if it will not.
pub fn launch(id: &str, admin: bool) -> Result<()> {
    if id.starts_with("steam:") {
        return if util::open(id) { Ok(()) } else { Err(Error::new("Steam does not answer")) };
    }
    if admin {
        let line = as_admin(id).ok_or_else(|| Error::new("It cannot run as administrator"))?;
        return run(&line);
    }
    if id.starts_with('/') && !id.ends_with(".desktop") {
        return util::start(id, "", false);
    }
    if start(id, None, &[]) {
        return Ok(());
    }
    Err(why_not(id))
}
/// Why an app did not start.
fn why_not(id: &str) -> Error {
    let Some(a) = entry(id) else { return Error::new("It is not installed any more") };
    // GNOME hides an entry whose program is gone, but one that was pinned before is still there.
    let first = command(&a).into_iter().next();
    first.and_then(|p| util::found(&p).err().map(|e| Error(format!("{p}: {e}")))).unwrap_or_else(|| Error::new("It did not start"))
}
/// Open files with an app.
pub fn launch_with(id: &str, files: &[&str]) -> bool {
    start(id, None, files)
}
/// What an app offers in its menu besides starting it: the name for `launch_action`, and what to call it.
pub fn actions(id: &str) -> Vec<(String, String)> {
    let Some(a) = entry(id) else { return vec![] };
    a.list_actions().iter().map(|n| (n.to_string(), a.action_name(n).to_string())).filter(|n| !n.1.is_empty()).collect()
}
pub fn launch_action(id: &str, action: &str) -> bool {
    start(id, Some(action), &[])
}
fn start(id: &str, action: Option<&str>, files: &[&str]) -> bool {
    let uris: Vec<String> = files.iter().map(|f| util::uri(f)).collect();
    if bridge::call("apps.launch", json!({ "id": id, "action": action, "files": uris })).map_or_else(|e| e.late(), |_| true) {
        return true;
    }
    // Without the extension, or when GNOME has not heard of the app yet.
    let Some(a) = entry(id) else { return false };
    match action {
        Some(n) => {
            a.launch_action(n, gio::AppLaunchContext::NONE);
            true
        }
        None => a.launch_uris(&uris.iter().map(String::as_str).collect::<Vec<_>>(), gio::AppLaunchContext::NONE).is_ok(),
    }
}
fn run(line: &[String]) -> Result<()> {
    let quote = |w: &String| glib::shell_quote(w).to_string_lossy().into_owned();
    util::start(&line[0], &line[1..].iter().map(quote).collect::<Vec<_>>().join(" "), false)
}
/// How to start an app as administrator; `None` where that cannot be. Snaps and flatpaks are locked into their own
/// surroundings, which do not let an administrator onto the screen of somebody else.
pub fn as_admin(id: &str) -> Option<Vec<String>> {
    let a = if id.starts_with('/') && !id.ends_with(".desktop") { None } else { Some(entry(id)?) };
    if a.as_ref().is_some_and(|a| place(a).is_some()) {
        return None;
    }
    let command = a.as_ref().map_or_else(|| vec![id.to_string()], command);
    let (first, args) = command.split_first()?;
    let exe = glib::find_program_in_path(first)?.to_string_lossy().into_owned();
    let line = |v: &[&str]| v.iter().map(|w| w.to_string()).collect::<Vec<_>>();
    let shell = a.as_ref().and_then(|a| a.categories()).is_some_and(|c| c.split(';').any(|c| c == "TerminalEmulator"));
    if shell || a.as_ref().is_some_and(|a| a.boolean("Terminal")) {
        // The terminal itself stays with the user, what runs in it does not.
        let mut v = line(&["xdg-terminal-exec", "pkexec"]);
        if shell {
            v.push("/bin/bash".into());
        } else {
            v.push(exe);
            v.extend_from_slice(args);
        }
        return Some(v);
    }
    // `pkexec` forgets everything about the desktop, so the way to the screen has to come along.
    let mut v = line(&["pkexec", "env"]);
    if let Some(w) = std::env::var_os("WAYLAND_DISPLAY") {
        let whole = Path::new(&std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_default()).join(w);
        v.push(format!("WAYLAND_DISPLAY={}", whole.to_string_lossy()));
    }
    v.extend(["DISPLAY", "XAUTHORITY"].iter().filter_map(|k| Some(format!("{k}={}", std::env::var(k).ok()?))));
    v.push(exe);
    v.extend_from_slice(args);
    Some(v)
}

/// A file that starts this app and is called like it, to be copied to where the user wants it. The one before is gone then.
pub fn write_shortcut(id: &str, name: &str) -> Option<String> {
    let dir = std::env::temp_dir().join(format!("smooth-shortcut-{}", unsafe { libc::getuid() }));
    let _ = std::fs::remove_dir_all(&dir);
    // Made by us just now and for us alone: in this folder others could have put something in its place.
    std::fs::DirBuilder::new().mode(0o700).create(&dir).ok()?;
    let to = dir.join(format!("{}.desktop", file_name(name)));
    if id.starts_with("steam:") {
        let k = glib::KeyFile::new();
        let icon = format!("steam_icon_{}", id.rsplit('/').next().unwrap_or_default());
        for (key, v) in [("Type", "Application"), ("Name", name), ("Exec", &format!("xdg-open {id}")), ("Icon", &icon)] {
            k.set_string("Desktop Entry", key, v);
        }
        std::fs::write(&to, k.to_data()).ok()?;
    } else if let Some(a) = entry(id) {
        std::fs::copy(a.filename()?, &to).ok()?;
    } else if id.starts_with('/') {
        write_link(&to, id, "", "").ok()?;
    } else {
        return None;
    }
    // GNOME starts nothing from a folder that may not run.
    std::fs::set_permissions(&to, std::fs::Permissions::from_mode(0o755)).ok()?;
    Some(to.to_string_lossy().into_owned())
}
/// A name every disk takes for a file.
fn file_name(name: &str) -> String {
    let n: String = name.chars().map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { ' ' } else { c }).collect();
    let n = n.split_whitespace().collect::<Vec<_>>().join(" ");
    let n = n.trim_matches('.').trim();
    if n.is_empty() {
        "App".into()
    } else {
        n.chars().take(60).collect::<String>().trim_end().into()
    }
}

/// The ending of a file, in small letters.
fn ending(path: &str) -> String {
    Path::new(path).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}
/// May this file be a program or an entry for one? Tells by its name alone; programs mostly have no ending here.
pub fn may_start(path: &str) -> bool {
    matches!(ending(path).as_str(), "desktop" | "appimage" | "sh" | "run" | "x86_64" | "bin" | "")
}
/// What to pin for a file that somebody drops, if it is a program, an entry for one or a game. Entries for web pages and
/// folders are not, and neither are folders and documents.
pub fn to_pin(path: &str) -> Option<Shortcut> {
    if !may_start(path) || !Path::new(path).is_file() {
        return None;
    }
    if ending(path) != "desktop" {
        // Something that starts and is no program has no business here.
        let runs = util::found(path).is_ok();
        return runs.then(|| Shortcut { id: path.into(), program: path.into(), file: path.into() });
    }
    let a = entry(path)?;
    let command = command(&a);
    if let Some(n) = game(&command) {
        return Some(Shortcut { id: format!("{STEAM}{n}"), ..Default::default() });
    }
    // An entry in the menu goes by its name there, wherever it was dragged from.
    let file = Path::new(path).file_name()?.to_string_lossy();
    let id = DesktopAppInfo::new(&file).filter(|m| m.commandline() == a.commandline()).and_then(|m| m.id()).map_or_else(|| path.to_string(), Into::into);
    let program = Some(program(command.first()?)).filter(|p| command.len() == 1 && !runs_others(p)).unwrap_or_default();
    Some(Shortcut { id, program, file: path.into() })
}

/// What is pinned to the dock of GNOME, in its order.
pub fn taskbar_pins() -> Vec<Shortcut> {
    let Some(s) = util::settings("org.gnome.shell", "favorite-apps") else { return vec![] };
    let mut out: Vec<Shortcut> = vec![];
    for id in s.strv("favorite-apps") {
        // GNOME leaves out what is no longer installed, too.
        let Some(a) = DesktopAppInfo::new(&id) else { continue };
        if out.iter().any(|o| o.id == id.as_str()) {
            continue;
        }
        let command = command(&a);
        let program = Some(program(command.first().map_or("", |c| c))).filter(|p| command.len() == 1 && !runs_others(p)).unwrap_or_default();
        out.push(Shortcut { id: id.into(), program, file: a.filename().unwrap_or_default().to_string_lossy().into_owned() });
    }
    out
}

/// Recently used documents, newest first: name and full path.
pub fn recent(max: usize) -> Vec<(String, String)> {
    let mut b = glib::BookmarkFile::new();
    if b.load_from_file(glib::user_data_dir().join("recently-used.xbel")).is_err() {
        return vec![];
    }
    let when = |u: &str| b.modified_date_time(u).into_iter().chain(b.visited_date_time(u)).map(|t| t.to_unix()).max().unwrap_or(0);
    let mut v: Vec<(i64, String)> = b.uris().iter().filter(|u| u.starts_with("file:///")).map(|u| (when(u), u.to_string())).collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.0));
    let path = |u: &str| gio::File::for_uri(u).path();
    v.into_iter()
        .filter_map(|x| path(&x.1))
        // Do not wake a sleeping network share just to list it.
        .filter(|p| !p.starts_with(glib::user_runtime_dir()) && p.is_file())
        .map(|p| (p.file_name().unwrap_or_default().to_string_lossy().into_owned(), p.to_string_lossy().into_owned()))
        .take(max)
        .collect()
}

/// Put an entry for a program in a folder of the menu. Its icon goes by the name of the program.
pub fn write_link(at: &Path, exe: &str, args: &str, about: &str) -> Result<()> {
    let k = glib::KeyFile::new();
    // In this line a `%` stands for something else, and some letters need a backslash even between quotes.
    let safe = |c: char| {
        if "\\\"`$".contains(c) {
            format!("\\{c}")
        } else if c == '%' {
            "%%".into()
        } else {
            c.into()
        }
    };
    let exe_word = format!("\"{}\"", exe.chars().map(safe).collect::<String>());
    let set = |key: &str, v: &str| k.set_string("Desktop Entry", key, v);
    set("Type", "Application");
    set("Name", &util::file_stem(&at.to_string_lossy()));
    set("Comment", about);
    set("Exec", format!("{exe_word} {args}").trim_end());
    set("Icon", &util::file_stem(exe));
    if let Some(dir) = at.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(at, k.to_data())?;
    Ok(())
}

/// Reports whenever apps are installed or removed; sleeps in between.
pub fn watch(post: Post<()>) {
    util::thread("apps-watch", move || {
        let context = glib::MainContext::new();
        let _ = context.with_thread_default(|| {
            let apps = gio::AppInfoMonitor::get();
            let tell = post.clone();
            apps.connect_changed(move |_| {
                // It only goes on listening after somebody has asked for apps again.
                gio::AppInfo::all();
                tell(());
            });
            gio::AppInfo::all();
            let dirs = steam_libs().into_iter().map(|l| l.join("steamapps")).take(8);
            let games: Vec<_> = dirs.filter_map(|d| gio::File::for_path(d).monitor_directory(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE).ok()).collect();
            for g in &games {
                let post = post.clone();
                g.connect_changed(move |_, _, _, what| {
                    if matches!(what, gio::FileMonitorEvent::Created | gio::FileMonitorEvent::Deleted) {
                        post(());
                    }
                });
            }
            loop {
                context.iteration(true);
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    fn app(id: &str, target: &str) -> App {
        App { id: id.into(), name: id.into(), target: target.into(), ..Default::default() }
    }
    #[test]
    fn a_viewer_does_not_draw() {
        // As GIMP, GNOME's own viewer and ImageMagick describe themselves.
        assert!(draws("Graphics;2DGraphics;RasterGraphics;GTK;"));
        assert!(!draws("GNOME;GTK;Graphics;2DGraphics;RasterGraphics;Viewer;"));
        assert!(!draws("Graphics;"));
    }
    #[test]
    fn makers_of_previews_see_only_their_file() {
        // Where nobody may build a cage there are no such previews, for GNOME neither.
        if !finished(&["bwrap", "--ro-bind", "/", "/", "true"].map(Into::into)) {
            return;
        }
        let dir = std::env::temp_dir().join(format!("smooth-cage-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let picture = "<svg xmlns='http://www.w3.org/2000/svg' width='8' height='8'><rect width='8' height='8' fill='red'/></svg>";
        let [mine, other] = ["odd % 'name\".svg", "other.svg"].map(|n| dir.join(n));
        [&mine, &other].iter().for_each(|p| std::fs::write(p, picture).unwrap());
        let drawn = |line: &str| drawn_by(line, &mine, 8).map(|p| (p.w, p.h));
        assert_eq!(drawn("cp %i %o"), Some((8, 8)));
        assert_eq!(drawn("gio copy %u %o"), Some((8, 8)));
        assert_eq!(drawn(&format!("cp {} %o", other.display())), None, "another file");
        assert_eq!(drawn("sh -c 'cp \"$1\" \"$2\"; echo >> \"$1\"' sh %i %o"), None, "it may not change the file");
        assert_eq!(drawn("sh -c 'cp \"$1\" \"$2\"; test $(ls /sys/class/net /home | wc -l) = 0' sh %i %o"), Some((8, 8)));
        assert_eq!(std::fs::read_to_string(&mine).unwrap(), picture);
        std::fs::remove_dir_all(&dir).unwrap();
    }
    #[test]
    fn an_entry_with_arguments_does_not_own_the_program() {
        let v = own_targets(vec![
            (app("Prompt", "/usr/bin/bash"), true),
            (app("Mail", "/opt/b/brave"), true),
            (app("Brave", "/opt/b/brave"), false),
            (app("Files", "/usr/bin/nautilus"), true),
            (app("Script", "/usr/bin/python3.14"), false),
        ]);
        assert_eq!(v.iter().map(|a| a.target.is_empty()).collect::<Vec<_>>(), [true, true, false, false, true]);
    }
    #[test]
    fn takes_command_lines_apart() {
        assert_eq!(words("nautilus --new-window %U"), ["nautilus", "--new-window"]);
        assert_eq!(words(r#"env A=1 B="x y" "/opt/my app/run" %f"#), ["/opt/my app/run"]);
        assert_eq!(words("/usr/bin/env -u X prog a=b"), ["X", "prog", "a=b"], "options of env with a value of their own are beyond us");
        assert!(words("").is_empty() && words("'open").is_empty());
        assert_eq!(words("prog --url=%u %i 100%% %%"), ["prog", "--url=", "100%", "%"]);
        assert_eq!(game(&words("steam steam://rungameid/400")), Some("400"));
    }
    #[test]
    fn programs_with_and_without_an_icon() {
        assert!(!has_icon(&std::env::current_exe().unwrap().to_string_lossy()), "no app starts the tests");
        assert!(!has_icon("/usr/bin/bash"));
    }
    #[test]
    fn games_of_a_library() {
        let lib = std::env::temp_dir().join(format!("smooth-steam-{}", std::process::id()));
        std::fs::create_dir_all(lib.join("steamapps")).unwrap();
        let put = |n: u32, name: &str| {
            std::fs::write(lib.join(format!("steamapps/appmanifest_{n}.acf")), format!("\"AppState\"\n{{\n\t\"appid\"\t\t\"{n}\"\n\t\"name\"\t\t\"{name}\"\n\t\"installdir\"\t\t\"Dir{n}\"\n}}\n"))
                .unwrap()
        };
        put(400, "Portal");
        put(1493710, "Proton Experimental");
        put(1628350, "Steam Linux Runtime 3.0 (sniper)");
        std::fs::write(lib.join("steamapps/other.acf"), "").unwrap();
        let v = games(&lib);
        std::fs::remove_dir_all(&lib).unwrap();
        assert_eq!(v.len(), 1);
        assert_eq!((v[0].id.as_str(), v[0].name.as_str(), &v[0].remove), ("steam://rungameid/400", "Portal", &Remove::Steam("400".into())));
        assert!(v[0].place.ends_with("steamapps/common/Dir400"));
    }
    #[test]
    fn an_entry_keeps_its_arguments() {
        let dir = std::env::temp_dir().join(format!("smooth-entry-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (exe, at) = (dir.join("my $app \"1\""), dir.join("My app.desktop"));
        std::fs::write(&exe, "").unwrap();
        std::fs::set_permissions(&exe, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        write_link(&at, &exe.to_string_lossy(), "--at \"a b\"", "What it is").unwrap();
        let a = entry(&at.to_string_lossy()).map(|a| (a.display_name().to_string(), a.description().unwrap().to_string(), a.commandline().unwrap()));
        std::fs::remove_dir_all(&dir).unwrap();
        let (name, about, line) = a.expect("GNOME can read it");
        assert_eq!((name.as_str(), about.as_str()), ("My app", "What it is"));
        let v = glib::shell_parse_argv(&line).unwrap();
        assert_eq!(v[0].to_string_lossy(), exe.to_string_lossy());
        assert_eq!(v[1..], ["--at", "a b"]);
    }
    #[test]
    fn an_app_becomes_a_shortcut() {
        assert_eq!(file_name(r#" A/B: "the game"?. "#), "A B the game");
        assert_eq!((file_name("???"), file_name("Żółw 2.0"), file_name("../x")), ("App".into(), "Żółw 2.0".into(), "x".into()));
        let made = write_shortcut("/bin/sh", "My: shell").unwrap();
        assert!(made.ends_with("/My shell.desktop"));
        let line = entry(&made).unwrap().commandline().unwrap();
        assert_eq!(words(&line.to_string_lossy()), ["/bin/sh"]);
        let game = write_shortcut("steam://rungameid/70", "Game").unwrap();
        assert!(!Path::new(&made).exists(), "only the last one stays");
        // An entry whose program is missing counts as none, and a system without a desktop has no `xdg-open`.
        if glib::find_program_in_path("xdg-open").is_some() {
            assert_eq!(to_pin(&game), Some(Shortcut { id: "steam://rungameid/70".into(), ..Default::default() }));
        }
        assert_eq!(write_shortcut("window:12", "x"), None);
        std::fs::remove_dir_all(Path::new(&game).parent().unwrap()).unwrap();
    }
    #[test]
    fn only_programs_can_be_pinned() {
        assert!(["/a/b.desktop", "/a/Tool.AppImage", "/usr/bin/mpv", "/a/start.sh"].iter().all(|p| may_start(p)));
        assert!(["/a/b.txt", "/a/c.pdf", "/a/d.mp4"].iter().all(|p| !may_start(p)));
        let dir = std::env::temp_dir().join(format!("smooth-pin-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("folder")).unwrap();
        let at = |n: &str| dir.join(n).to_string_lossy().into_owned();
        std::fs::write(at("plain"), "").unwrap();
        std::fs::write(at("tool"), "").unwrap();
        std::fs::set_permissions(at("tool"), std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(at("page.desktop"), "[Desktop Entry]\nType=Link\nName=x\nURL=https://example.org\n").unwrap();
        write_link(Path::new(&at("own.desktop")), &at("tool"), "", "").unwrap();
        let ids = ["plain", "folder", "page.desktop", "none", "tool", "own.desktop"].map(|n| to_pin(&at(n)).map(|s| (s.id, s.program)));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(ids[..4], [None, None, None, None]);
        assert_eq!(ids[4], Some((at("tool"), at("tool"))));
        assert_eq!(ids[5], Some((at("own.desktop"), at("tool"))));
    }
    #[test]
    fn says_why_an_app_does_not_start() {
        assert!(launch("no-such-app.desktop", false).is_err() && launch("no-such-app.desktop", true).is_err());
        let e = launch("/does/not/exist", false).unwrap_err().to_string();
        assert!(!e.is_empty() && !e.starts_with("It did"), "{e}");
    }
    #[test]
    fn nobody_is_not_an_app() {
        assert!(entry("").is_none() && entry("window:12").is_none() && entry("steam://rungameid/1").is_none() && entry("/usr/bin/bash").is_none());
        assert!(icon("window:12", 32).is_none() && as_admin("no-such-app.desktop").is_none());
        assert_eq!(sender_name("no such app"), "");
    }
}
