//! The file manager and the task manager. They are programs of their own beside this one: closed they cost nothing, and
//! what happens to them does not happen to the bar. What Ubuntu is told about them is in `instead.rs`.
use crate::install::{self, FILES, TASKS};
use gio::prelude::*;
use gio_unix::DesktopAppInfo;
use smooth_core::config::{Config, General};
use smooth_core::removal::Remove;
use smooth_core::APP;
use smooth_platform::apps::{self, App};
use smooth_platform::image::{self, Pixels};
use smooth_platform::util;
use std::path::{Path, PathBuf};

/// The names GNOME and the bar know them by. They are kept in the settings when one is pinned.
pub const IDS: [&str; 2] = ["io.github.alesloa.Smooth.Files.desktop", "io.github.alesloa.Smooth.Tasks.desktop"];
const PROGRAMS: [&str; 2] = [FILES, TASKS];
const ICONS: [&[u8]; 2] = [include_bytes!("../res/files.svg"), include_bytes!("../res/tasks.svg")];
/// The ones of GNOME, the first that is there.
const THEIRS: [&[&str]; 2] = [&["org.gnome.Nautilus.desktop"], &crate::search::MONITORS];

pub fn known(id: &str) -> bool {
    IDS.contains(&id)
}
/// Which of them the window belongs to: 0 or 1.
pub fn window(_: isize, exe: &str) -> Option<usize> {
    let name = exe.rsplit('/').next()?;
    PROGRAMS.iter().position(|p| *p == name)
}
/// The app of Ubuntu that a part stands in for. Its name, its picture and its place on the bar are the ones people know.
pub fn stands_for(part: usize, apps: &[App]) -> Option<&str> {
    THEIRS[part].iter().find_map(|id| apps.iter().find(|a| a.id == *id)).map(|a| a.id.as_str())
}
/// The part that opens in place of this app of Ubuntu.
pub fn instead_of(id: &str, apps: &[App]) -> Option<usize> {
    (0..2).find(|&p| stands_for(p, apps) == Some(id))
}
/// What they are called, so that nobody takes them for those of GNOME.
pub fn name(part: usize) -> String {
    format!("{APP} {}", [smooth_core::i18n::tr("Files"), smooth_core::i18n::tr("Task Manager")][part])
}
/// Both, for a list of apps that does not have them: they get their entries only when Smooth is installed.
pub fn apps() -> [App; 2] {
    [0, 1].map(|p| App { id: IDS[p].into(), name: name(p), target: program(p).to_string_lossy().into_owned(), place: String::new(), words: vec![], remove: Remove::No })
}
/// `None` if it is another app's.
pub fn icon(id: &str, px: i32) -> Option<Pixels> {
    let part = IDS.iter().position(|i| *i == id)?;
    image::decode(&enlarged(ICONS[part], px), px as u32).ok()
}
/// A drawing has the size it says it has, and would only be stretched to another one.
fn enlarged(svg: &[u8], px: i32) -> Vec<u8> {
    String::from_utf8_lossy(svg).replacen("<svg ", &format!("<svg width=\"{px}\" height=\"{px}\" "), 1).into_bytes()
}
pub fn drawing(part: usize) -> &'static [u8] {
    ICONS[part]
}

/// Where the program is: always beside this one.
pub fn program(part: usize) -> PathBuf {
    install::exe().with_file_name(PROGRAMS[part])
}
/// The app that was chosen to open in place of ours: the name of a desktop file, or the path of a program.
pub fn chosen(part: usize, g: &General) -> Option<&str> {
    let id = [&g.files_exe, &g.tasks_exe][part].trim();
    let there = if id.starts_with('/') { Path::new(id).is_file() } else { !id.is_empty() && DesktopAppInfo::new(id).is_some() };
    (there && !known(id)).then_some(id)
}
/// Other apps that could open in place of ours, by id and name. The first one is ours.
pub fn others(part: usize) -> Vec<(String, String)> {
    let kind = ["FileManager", "Monitor"][part];
    // It calls itself a monitor too, and shows no processes.
    let is = |a: &DesktopAppInfo| a.should_show() && a.id().is_none_or(|i| i != "org.gnome.Logs.desktop") && !a.boolean("Terminal") && a.categories().is_some_and(|c| c.split(';').any(|c| c == kind));
    let all = gio::AppInfo::all().into_iter().filter_map(|a| a.downcast::<DesktopAppInfo>().ok()).filter(is);
    let mut v: Vec<(String, String)> = all.filter_map(|a| Some((a.id()?.to_string(), a.display_name().to_string()))).filter(|a| !known(&a.0)).collect();
    v.sort_by_key(|a| a.1.to_lowercase());
    v.insert(0, (String::new(), name(part)));
    v
}

fn settings() -> General {
    Config::load(&util::data_dir().join("config.toml")).general
}
/// A path as a word of a line.
fn quoted(path: &str) -> String {
    glib::shell_quote(path).to_string_lossy().into_owned()
}
fn start(part: usize, args: &str) -> bool {
    let exe = program(part);
    exe.is_file() && util::run(&exe.to_string_lossy(), args, false)
}
/// Ours or the one that was chosen, with a folder if there is one to open.
fn begin(part: usize, folder: Option<&str>) -> bool {
    match chosen(part, &settings()) {
        Some(p) if p.starts_with('/') => util::run(p, &folder.map(quoted).unwrap_or_default(), false),
        Some(id) => match folder {
            Some(f) => apps::launch_with(id, &[f]),
            None => apps::launch(id, false).is_ok(),
        },
        None => start(part, &folder.map(quoted).unwrap_or_default()),
    }
}
/// One that was chosen among the apps is meant, whatever the keys do.
pub fn launch(id: &str) {
    if let Some(part) = IDS.iter().position(|i| *i == id) {
        start(part, "");
    }
}
/// The file manager or the task manager: ours, or the one of Ubuntu.
pub fn open(files: bool, own: bool) {
    let part = if files { 0 } else { 1 };
    if own && begin(part, None) {
        return;
    }
    if files {
        util::open(&glib::home_dir().to_string_lossy());
    } else {
        // Whoever is there, the best known first.
        let other = THEIRS[1].iter().map(|id| id.to_string()).chain(others(1).into_iter().skip(1).map(|o| o.0));
        let _ = other.into_iter().find(|id| DesktopAppInfo::new(id).is_some()).map(|id| apps::launch(&id, false));
    }
}
/// False if it is not a folder.
pub fn folder(path: &str) -> bool {
    // An address is no path, and asking for one may take long.
    let p = Path::new(path);
    p.is_absolute() && p.is_dir() && begin(0, Some(path))
}
pub fn reveal(path: &str) {
    if chosen(0, &settings()).is_some() || !start(0, &format!("--select {}", quoted(path))) {
        util::reveal(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn app(id: &str) -> App {
        App { id: id.into(), ..Default::default() }
    }
    #[test]
    fn each_stands_for_one_of_ubuntu() {
        let apps = [app("org.gnome.SystemMonitor.desktop"), app("net.nokyan.Resources.desktop"), app("org.gnome.Nautilus.desktop"), app("x.desktop")];
        assert_eq!((stands_for(0, &apps), stands_for(1, &apps)), (Some("org.gnome.Nautilus.desktop"), Some("net.nokyan.Resources.desktop")));
        assert_eq!((instead_of("org.gnome.Nautilus.desktop", &apps), instead_of("x.desktop", &apps)), (Some(0), None));
        assert_eq!(stands_for(0, &apps[..2]), None);
    }
    #[test]
    fn a_window_tells_whose_it_is() {
        assert_eq!(["/a/smooth-files", "/a/smooth-tasks", "/a/smooth", "/a/smooth-files.old", ""].map(|e| window(1, e)), [Some(0), Some(1), None, None, None]);
    }
    #[test]
    fn another_one_has_to_be_there() {
        let pick = |exe: &str| chosen(1, &General { tasks_exe: exe.into(), ..Default::default() }).map(str::to_string);
        assert_eq!(pick("/bin/sh").as_deref(), Some("/bin/sh"));
        for no in ["", " ", "/nowhere/tasks", "org.example.Nothing.desktop", IDS[1]] {
            assert_eq!(pick(no), None, "{no}");
        }
        assert!(others(0)[0].0.is_empty() && !others(1).iter().any(|o| known(&o.0) || o.0.contains("Logs")));
    }
    #[test]
    fn the_icons_are_drawn_in_any_size() {
        for id in IDS {
            for px in [16, 64, 200] {
                let p = icon(id, px).unwrap();
                assert_eq!((p.w, p.h), (px as u32, px as u32));
                // A third of the picture at least: the smallest ones have soft edges all around.
                assert!(p.bgra.chunks_exact(4).filter(|c| c[3] == 255).count() > p.bgra.len() / 12, "{id} {px}");
            }
        }
        assert!(icon("org.gnome.Nautilus.desktop", 64).is_none());
    }
}
