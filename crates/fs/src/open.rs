//! What opens a file. Main thread.
use crate::entry::file;
use crate::listing::names;
use crate::Entry;
use smooth_kit::gio;
use smooth_kit::gtk::prelude::*;
use smooth_kit::{gdk, glib, gtk, t, tf};
use std::collections::HashSet;
use std::path::Path;
use std::process::{Command, Stdio};

/// The apps that can open files of this type, the usual one first, then by name.
pub fn apps(mime: &str) -> Vec<gio::AppInfo> {
    let usual = gio::AppInfo::default_for_type(mime, false);
    let mut more = gio::AppInfo::recommended_for_type(mime);
    more.extend(gio::AppInfo::fallback_for_type(mime));
    sorted(usual, more)
}
/// Every app that can open files at all.
pub fn all_apps() -> Vec<gio::AppInfo> {
    sorted(None, gio::AppInfo::all().into_iter().filter(|a| a.supports_files() || a.supports_uris()).collect())
}
fn sorted(first: Option<gio::AppInfo>, mut more: Vec<gio::AppInfo>) -> Vec<gio::AppInfo> {
    more.retain(|a| a.should_show());
    more.sort_by(|a, b| names(&a.display_name(), &b.display_name()));
    let mut seen = HashSet::new();
    let id = |a: &gio::AppInfo| a.id().map_or_else(|| a.display_name().to_string(), |i| i.to_string());
    first.into_iter().chain(more).filter(|a| seen.insert(id(a))).collect()
}

/// With the usual app, all files for one app in one go. A program that may be run is run. What is written in a script is
/// shown instead: see `run`.
pub fn open(files: &[Entry]) -> Result<(), String> {
    let mut by_app: Vec<(gio::AppInfo, Vec<&Entry>)> = vec![];
    let mut wrong = None;
    for e in files {
        let done = match () {
            _ if e.broken => Err(
                tf!("Ссылка «{}» никуда не ведёт.", "The link “{}” leads nowhere.", de: "Die Verknüpfung „{}“ führt ins Leere.", es: "El enlace «{}» no lleva a ninguna parte.", fr: "Le lien « {} » ne mène nulle part.", pl: "Odnośnik „{}” donikąd nie prowadzi.", e.name),
            ),
            _ if is_shortcut(e) && trusted(e) => shortcut(e),
            _ if is_program(e) => run(e),
            _ => match gio::AppInfo::default_for_type(&e.mime, false).or_else(|| apps(&e.mime).into_iter().next()) {
                Some(app) => {
                    match by_app.iter_mut().find(|(a, _)| a.equal(&app)) {
                        Some((_, all)) => all.push(e),
                        None => by_app.push((app, vec![e])),
                    }
                    Ok(())
                }
                None => Err(
                    tf!("Нет приложения, которое открывает «{}».", "There is no app that opens “{}”.", de: "Keine App kann „{}“ öffnen.", es: "Ninguna aplicación abre «{}».", fr: "Aucune application n’ouvre « {} ».", pl: "Żadna aplikacja nie otwiera „{}”.", e.name),
                ),
            },
        };
        wrong = wrong.or(done.err());
    }
    for (app, files) in by_app {
        wrong = wrong.or(launch(&app, &files).err());
    }
    wrong.map_or(Ok(()), Err)
}
/// Whether `open` knows what to do. Otherwise ask with a list of `all_apps`.
pub fn can_open(e: &Entry) -> bool {
    is_program(e) || gio::AppInfo::default_for_type(&e.mime, false).is_some() || !apps(&e.mime).is_empty()
}
pub fn open_with(app: &gio::AppInfo, files: &[Entry]) -> Result<(), String> {
    launch(app, &files.iter().collect::<Vec<_>>())
}
fn launch(app: &gio::AppInfo, files: &[&Entry]) -> Result<(), String> {
    let uris: Vec<glib::GString> = files.iter().map(|e| file(&e.path).uri()).collect();
    let all: Vec<&str> = uris.iter().map(|u| u.as_str()).collect();
    // The context says that the user wanted the new window, so that it comes to the front.
    let context = gdk::Display::default().map(|d| d.app_launch_context());
    app.launch_uris(&all, context.as_ref()).map_err(|e| e.message().to_string())?;
    // A test leaves the list of the user alone.
    if std::env::var_os("SMOOTH_HOME").is_none() {
        let list = gtk::RecentManager::default();
        files.iter().zip(all).filter(|(e, _)| !e.folder).for_each(|(_, u)| _ = list.add_item(u));
    }
    Ok(())
}
pub fn set_usual(app: &gio::AppInfo, mime: &str) -> Result<(), String> {
    app.set_as_default_for_type(mime).map_err(|e| e.message().into())
}

fn may_run(e: &Entry) -> bool {
    !e.folder && !e.broken && e.inside.is_none() && e.origin.is_none() && e.mode & 0o111 != 0
}
/// A program for this computer. A library looks the same and can have the same rights.
fn is_program(e: &Entry) -> bool {
    let library = || e.name.ends_with(".so") || e.name.contains(".so.");
    may_run(e)
        && match &*e.mime {
            "application/x-executable" | "application/x-pie-executable" | "application/vnd.appimage" | "application/x-iso9660-appimage" => true,
            "application/x-sharedlib" => !library(),
            _ => false,
        }
}
fn is_script(e: &Entry) -> bool {
    may_run(e) && gio::content_type_can_be_executable(&e.mime) && !is_shortcut(e)
}
/// Whether "Run as a program" makes sense: programs, and scripts that may be run.
pub fn can_run(e: &Entry) -> bool {
    is_program(e) || is_script(e)
}
/// Starts a program in its folder, a script in the terminal where its text can be read.
pub fn run(e: &Entry) -> Result<(), String> {
    let dir = e.path.parent().unwrap_or(Path::new("/"));
    if is_program(e) {
        return spawn(Command::new(&e.path).current_dir(dir));
    }
    run_in_terminal(e)
}
/// The same in the terminal, where a program can be read and answered.
pub fn run_in_terminal(e: &Entry) -> Result<(), String> {
    let end = t!("Готово. Enter закрывает окно.", "Done. Enter closes the window.", de: "Fertig. Enter schließt das Fenster.", es: "Listo. Enter cierra la ventana.", fr: "Terminé. Entrée ferme la fenêtre.", pt: "Pronto. Enter fecha a janela.", it: "Fatto. Invio chiude la finestra.", uk: "Готово. Enter закриває вікно.", pl: "Gotowe. Enter zamyka okno.", ja: "完了。Enter でウィンドウを閉じます。", zh: "完成。按 Enter 关闭窗口。");
    terminal_with(e.path.parent().unwrap_or(Path::new("/")), &held(&e.path, end))
}
/// What it has written can be read after it has ended. The path is a word of its own, so that no name becomes a command.
fn held<'a>(program: &'a Path, end: &'a str) -> [&'a std::ffi::OsStr; 6] {
    ["sh", "-c", r#""$1"; printf '\n%s ' "$2"; read -r _"#, "sh"].map(std::ffi::OsStr::new).into_iter().chain([program.as_os_str(), end.as_ref()]).collect::<Vec<_>>().try_into().expect("six words")
}
/// On its own: it goes on when we end, and hears nothing of Ctrl+C in a terminal of ours.
pub(crate) fn spawn(c: &mut Command) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    let mut child = c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0).spawn().map_err(|e| e.to_string())?;
    // Or it would stay as a zombie when it ends.
    std::thread::spawn(move || _ = child.wait());
    Ok(())
}

fn is_shortcut(e: &Entry) -> bool {
    &*e.mime == "application/x-desktop" && !e.folder
}
/// A `.desktop` file can look like a picture and start anything: only those that are installed or may be run are started.
/// On a drive made for Windows every file may be run, which says nothing. The name has to show what it is.
fn trusted(e: &Entry) -> bool {
    let apps = || glib::system_data_dirs().into_iter().chain([glib::user_data_dir()]).any(|d| e.path.starts_with(d.join("applications")));
    e.inside.is_none() && e.origin.is_none() && (apps() || e.mode & 0o111 != 0 && e.name.to_lowercase().ends_with(".desktop") && !crate::ops::sys::plain_names(&e.path))
}
fn shortcut(e: &Entry) -> Result<(), String> {
    let wrong = || tf!("«{}» не удалось запустить.", "“{}” could not be started.", de: "„{}“ konnte nicht gestartet werden.", es: "No se pudo iniciar «{}».", fr: "Impossible de lancer « {} ».", pl: "Nie można uruchomić „{}”.", e.name);
    let context = gdk::Display::default().map(|d| d.app_launch_context());
    let keys = glib::KeyFile::new();
    keys.load_from_file(&e.path, glib::KeyFileFlags::NONE).map_err(|e| e.message().to_string())?;
    if keys.string("Desktop Entry", "Type").is_ok_and(|t| t == "Link") {
        let url = keys.string("Desktop Entry", "URL").map_err(|_| wrong())?;
        return gio::AppInfo::launch_default_for_uri(&url, context.as_ref()).map_err(|e| e.message().into());
    }
    app_of(&e.path).ok_or_else(wrong)?.launch_uris(&[], context.as_ref()).map_err(|e| e.message().into())
}
/// The app of a `.desktop` file, wherever it is.
fn app_of(path: &Path) -> Option<gio::AppInfo> {
    use glib::translate::{FromGlibPtrFull, ToGlibPtr};
    extern "C" {
        // Of GIO; the crate for it is not needed for anything else here.
        fn g_desktop_app_info_new_from_filename(path: *const std::ffi::c_char) -> *mut gio::ffi::GAppInfo;
    }
    // SAFETY: gives back nothing, or an object that is ours and a GAppInfo.
    unsafe {
        let app = g_desktop_app_info_new_from_filename(path.to_glib_none().0);
        (!app.is_null()).then(|| gio::AppInfo::from_glib_full(app))
    }
}

/// The terminal the user has chosen, in a folder.
pub fn terminal(dir: &Path) -> Result<(), String> {
    terminal_with(dir, &[])
}
/// A terminal of the administrator, which asks for the password itself.
pub fn terminal_as_admin(dir: &Path) -> Result<(), String> {
    terminal_with(dir, &["sudo", "-s"].map(std::ffi::OsStr::new))
}
/// Terminals, how each is told the folder, and what comes before a command.
const TERMINALS: [(&str, &[&str], &str); 11] = [
    ("ptyxis", &["--new-window", "--working-directory="], "--"),
    ("gnome-terminal", &["--working-directory="], "--"),
    ("kgx", &["--working-directory="], "--"),
    ("konsole", &["--workdir", ""], "-e"),
    ("xfce4-terminal", &["--working-directory="], "-x"),
    ("mate-terminal", &["--working-directory="], "-x"),
    ("tilix", &["--working-directory="], "-e"),
    ("ghostty", &["--working-directory="], "-e"),
    ("kitty", &["--directory="], "--"),
    ("alacritty", &["--working-directory="], "-e"),
    ("foot", &["--working-directory="], "--"),
];
fn terminal_with(dir: &Path, program: &[&std::ffi::OsStr]) -> Result<(), String> {
    let with = |mut all: Vec<std::ffi::OsString>, sep: &str| {
        if !program.is_empty() {
            all.extend([sep.into()].into_iter().filter(|s: &std::ffi::OsString| !s.is_empty()));
            all.extend(program.iter().map(Into::into));
        }
        all
    };
    let start = |name: &str, args: Vec<std::ffi::OsString>| glib::find_program_in_path(name).map(|p| spawn(Command::new(p).args(args).current_dir(dir)));
    let joined = |a: &str| {
        let mut s = std::ffi::OsString::from(a);
        s.push(dir);
        s
    };
    // It knows what was chosen, and the folder option of each terminal.
    if let Some(done) = start("xdg-terminal-exec", with(vec![joined("--dir=")], "")) {
        return done;
    }
    for (name, args, sep) in TERMINALS {
        let (last, first) = args.split_last().expect("how to tell the folder");
        let args = first.iter().map(Into::into).chain([joined(last)]).collect();
        if let Some(done) = start(name, with(args, sep)) {
            return done;
        }
    }
    start("x-terminal-emulator", with(vec![], "-e")).unwrap_or_else(|| {
        Err(t!("Терминал не найден.", "There is no terminal.", de: "Es gibt kein Terminal.", es: "No hay ninguna terminal.", fr: "Aucun terminal n’a été trouvé.", pl: "Nie znaleziono terminala.")
            .into())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entry::FOLDER;

    fn e(name: &str, mime: &str, mode: u32) -> Entry {
        Entry { path: Path::new("/home/user").join(name), name: name.into(), mime: mime.into(), mode, ..Entry::default() }
    }
    #[test]
    fn programs_run_and_scripts_are_shown() {
        for (f, program, can) in [
            (e("tool", "application/x-pie-executable", 0o755), true, true),
            (e("tool", "application/x-pie-executable", 0o644), false, false),
            (e("lib.so.1", "application/x-sharedlib", 0o755), false, false),
            (e("App.AppImage", "application/vnd.appimage", 0o755), true, true),
            (e("do.sh", "application/x-shellscript", 0o755), false, true),
            (e("do.sh", "application/x-shellscript", 0o644), false, false),
            (e("photo.jpg", "image/jpeg", 0o777), false, false),
            (Entry { folder: true, ..e("dir", FOLDER, 0o755) }, false, false),
            (Entry { inside: Some("tool".into()), ..e("tool", "application/x-executable", 0o755) }, false, false),
        ] {
            assert_eq!((is_program(&f), can_run(&f)), (program, can), "{} {:o}", f.name, f.mode);
        }
    }
    #[test]
    fn the_terminal_stays_until_it_was_read() {
        let d = crate::entry::scratch("held");
        let p = d.join("a $(b) 'c'/pwd");
        std::fs::create_dir(p.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink("/usr/bin/pwd", &p).unwrap();
        let words = held(&p, "the end");
        let mut child = Command::new(words[0]).args(&words[1..]).current_dir(&d).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(150));
        assert!(child.try_wait().unwrap().is_none(), "it waits for Enter");
        drop(child.stdin.take());
        let said = child.wait_with_output().unwrap().stdout;
        assert_eq!(String::from_utf8_lossy(&said), format!("{}\n\nthe end ", d.canonicalize().unwrap().display()));
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn a_shortcut_from_somewhere_starts_nothing() {
        let d = crate::entry::scratch("open");
        let p = d.join("photo.desktop");
        std::fs::write(&p, "[Desktop Entry]\nType=Application\nName=Photo\nExec=true\n").unwrap();
        let mut f = Entry::read(&p).unwrap();
        assert!(is_shortcut(&f) && !trusted(&f));
        f.mode |= 0o100;
        assert!(trusted(&f));
        // What is in it can say so too, and then nobody sees what it is.
        assert!(!trusted(&Entry { name: "photo".into(), ..f.clone() }));
        assert_eq!(app_of(&p).unwrap().display_name(), "Photo");
        assert!(app_of(&d.join("none.desktop")).is_none());
        std::fs::remove_dir_all(d).unwrap();
    }
    /// By hand: `SMOOTH_TEST_DRIVE` is a folder on a stick, where every file may be run.
    #[test]
    #[ignore]
    fn a_shortcut_on_a_stick_starts_nothing() {
        let Some(p) = std::env::var_os("SMOOTH_TEST_DRIVE").map(|d| Path::new(&d).join("photo.desktop")) else { return };
        std::fs::write(&p, "[Desktop Entry]\nType=Application\nName=Photo\nExec=true\n").unwrap();
        let f = Entry::read(&p).unwrap();
        let starts = trusted(&f);
        std::fs::remove_file(&p).unwrap();
        assert!(f.mode & 0o111 != 0 && is_shortcut(&f) && !starts);
    }
    #[test]
    fn a_program_starts_in_its_folder() {
        let d = crate::entry::scratch("run");
        // Not a copy: what was just written cannot be started while another test is starting something.
        std::os::unix::fs::symlink("/usr/bin/touch", d.join("touch")).unwrap();
        spawn(Command::new(d.join("touch")).arg("made").current_dir(&d)).unwrap();
        let t = std::time::Instant::now();
        while !d.join("made").exists() && t.elapsed().as_secs() < 3 {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(d.join("made").exists());
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn an_app_is_there_once_and_the_usual_one_first() {
        let all = apps("text/plain");
        let ids: Vec<_> = all.iter().filter_map(|a| a.id()).collect();
        assert_eq!(ids.len(), ids.iter().collect::<HashSet<_>>().len());
        assert_eq!(all.first().and_then(|a| a.id()), gio::AppInfo::default_for_type("text/plain", false).or(all.first().cloned()).and_then(|a| a.id()));
    }
}
