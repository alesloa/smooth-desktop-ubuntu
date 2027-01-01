//! Which app a process belongs to. GNOME and systemd put each app into a group of its own and name it after the desktop file;
//! for the rest the program is looked for in the desktop files.
use super::{file, procs};
use smooth_kit::glib;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// A desktop file, as far as it matters here.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct App {
    /// Without `.desktop`.
    pub id: String,
    pub name: String,
    pub icon: Option<String>,
    /// Menus show it: a program of its own, not a helper.
    pub shown: bool,
    /// Another app has opened it: it runs in the group of that one.
    pub guest: bool,
    exec: String,
}
#[derive(Default)]
pub struct Apps {
    all: Vec<App>,
    /// By the names of the files, in small letters.
    ids: HashMap<String, usize>,
    programs: HashMap<PathBuf, usize>,
    /// Folders that hold one app only, such as `/opt/google/chrome`.
    folders: HashMap<PathBuf, usize>,
    names: HashMap<String, usize>,
    stamps: Vec<Option<SystemTime>>,
}

/// Where a process runs, from its cgroup.
#[derive(Debug, Default, PartialEq)]
pub struct Place {
    pub unit: Option<String>,
    pub boxed: Option<&'static str>,
    /// Names of desktop files it can have, the best first.
    ids: Vec<String>,
    /// The first of them is an app even if there is no such file.
    sure: bool,
}

/// `cgroup` is the text of `/proc/PID/cgroup`.
pub fn place(cgroup: &str) -> Place {
    let path = cgroup.lines().find_map(|l| l.strip_prefix("0::")).or_else(|| cgroup.lines().find_map(|l| l.split_once(":name=systemd:").map(|p| p.1))).unwrap_or_default();
    let parts: Vec<String> = path.split('/').filter(|p| !p.is_empty()).map(str::to_string).collect();
    let mut p = Place { unit: parts.iter().rev().find(|u| u.ends_with(".service") || u.ends_with(".scope")).cloned(), ..Default::default() };
    p.boxed = parts.iter().find_map(|u| {
        Some(match u.as_str() {
            u if u.starts_with("app-flatpak-") || u.starts_with("flatpak-") => "Flatpak",
            u if u.starts_with("snap.") => "Snap",
            u if u.starts_with("docker-") || u == "docker" => "Docker",
            u if u.starts_with("libpod") => "Podman",
            u if u.starts_with("lxc.payload") || u == "lxc" => "LXC",
            u if u.starts_with("kubepods") => "Kubernetes",
            u if u.starts_with("machine-") => "VM",
            _ => return None,
        })
    });
    let Some(unit) = &p.unit else { return p };
    let scope = unit.ends_with(".scope");
    let stem = unit.rsplit_once('.').map_or(unit.as_str(), |u| u.0);
    let stem = stem.split_once('@').map_or(stem, |s| s.0);
    if let Some(snap) = stem.strip_prefix("snap.") {
        // `snap.NAME.APP-RANDOM`; older ones have a dot before the random part.
        let mut it = snap.splitn(3, '.');
        let (name, app) = (it.next().unwrap_or_default(), it.next().unwrap_or_default());
        let app = if scope { uuid_off(app) } else { app };
        p.ids = vec![format!("{name}_{app}"), format!("{name}_{name}")];
    } else if let Some(rest) = stem.strip_prefix("app-") {
        // app[-LAUNCHER]-ID[-RANDOM].scope, app[-LAUNCHER]-ID[@RANDOM].service. A `-` in the names is written as `\x2d`.
        let mut words: Vec<&str> = rest.split('-').collect();
        if scope && words.len() > 1 {
            words.pop();
        }
        let launcher = words.len() > 1;
        p.ids = vec![plain(words[usize::from(launcher)..].join("-").as_str())];
        if launcher {
            p.ids.push(plain(&words.join("-")));
        }
        p.sure = scope;
    } else if let Some(rest) = stem.strip_prefix("dbus-") {
        // `dbus-:1.2-org.gnome.Nautilus@0.service`
        p.ids = vec![plain(rest.split_once('-').map_or(rest, |r| r.1))];
    } else if !path.starts_with("/system.slice") {
        p.ids = vec![plain(stem)];
    }
    p
}
/// `slack-0c5a…` and `slack` are the same.
fn uuid_off(s: &str) -> &str {
    match s.len().checked_sub(37).and_then(|at| s.split_at_checked(at)) {
        Some((name, id)) if id.starts_with('-') && id.matches('-').count() == 5 => name,
        _ => s,
    }
}
/// `google\x2dchrome` is how systemd writes `google-chrome`.
fn plain(s: &str) -> String {
    let b = s.as_bytes();
    let (mut out, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        match (b[i..].starts_with(b"\\x")).then(|| s.get(i + 2..i + 4).and_then(|h| u8::from_str_radix(h, 16).ok())).flatten() {
            Some(c) => {
                out.push(c);
                i += 4;
            }
            None => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl Apps {
    /// Reads the desktop files again if a folder of them has changed.
    pub fn refresh(&mut self) -> bool {
        let folders = folders();
        let stamps: Vec<_> = folders.iter().map(|f| std::fs::metadata(&f.0).and_then(|m| m.modified()).ok()).collect();
        if stamps == self.stamps {
            return false;
        }
        let langs: Vec<String> = glib::language_names().iter().map(|l| l.to_string()).collect();
        let mut found = vec![];
        for (dir, menus) in &folders {
            files(dir, "", &mut |id, path| {
                if let Some(mut a) = file::text(path).and_then(|t| parse(&id, &t, &langs)) {
                    a.shown &= menus;
                    found.push(a);
                }
            });
        }
        *self = Apps::of(found);
        self.stamps = stamps;
        true
    }
    /// The first one of a name counts.
    fn of(found: Vec<App>) -> Apps {
        let mut s = Apps::default();
        for a in found {
            let key = a.id.to_lowercase();
            if !s.ids.contains_key(&key) {
                s.ids.insert(key, s.all.len());
                s.all.push(a);
            }
        }
        // Those that menus show come first: others with the same program are parts of them. So are web pages that a browser
        // shows as apps: they start it with words of their own.
        let mut order: Vec<usize> = (0..s.all.len()).collect();
        order.sort_by_key(|&i| (!s.all[i].shown, special(&s.all[i].exec), s.all[i].id.len()));
        for i in order {
            let shown = s.all[i].shown;
            if !shown && special(&s.all[i].exec) > 0 {
                continue;
            }
            s.names.entry(s.all[i].name.clone()).or_insert(i);
            let Some(path) = program(&s.all[i].exec) else { continue };
            let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
            if shown && own_folder(&dir) {
                s.folders.entry(dir).or_insert(i);
            }
            s.programs.entry(path).or_insert(i);
        }
        s
    }
    fn by_id(&self, id: &str) -> Option<&App> {
        let a = &self.all[*self.ids.get(&id.to_lowercase())?];
        if a.shown {
            return Some(a);
        }
        // Chrome has a second file that is not shown, and runs under the name of that.
        let twin = program(&a.exec).and_then(|p| self.programs.get(&p)).into_iter().chain(self.names.get(&a.name)).map(|i| &self.all[*i]).find(|t| t.shown);
        Some(twin.unwrap_or(a))
    }
    /// `words` is the command line. For an AppImage `exe` is the file of the image.
    pub fn find(&self, place: &Place, exe: Option<&Path>, words: &[String]) -> Option<App> {
        let own = self.by_program(exe, words);
        if let Some(a) = place.ids.iter().find_map(|id| self.by_id(id)) {
            // A chat opens a link in a browser, and that stays in the group of the chat. Ending the chat must not end it.
            let guest = own.filter(|o| o.shown && program(&a.exec).is_some_and(|p| program(&o.exec) != Some(p)));
            return Some(guest.map_or_else(|| a.clone(), |o| App { guest: true, ..o.clone() }));
        }
        if place.boxed == Some("Snap") {
            let of = format!("{}_", place.ids.first()?.split('_').next()?);
            if let Some(a) = self.all.iter().filter(|a| a.id.starts_with(&of)).max_by_key(|a| a.shown) {
                return Some(a.clone());
            }
        }
        if let Some(a) = own {
            return Some(a.clone());
        }
        let id = exe.and(place.ids.first()).filter(|_| place.sure)?;
        Some(App { id: id.clone(), ..Default::default() })
    }
    /// The app whose program this is, wherever it runs.
    fn by_program(&self, exe: Option<&Path>, words: &[String]) -> Option<&App> {
        let mut exe = exe?.to_path_buf();
        if let Some(there) = exe.to_str().and_then(|e| e.strip_suffix(" (deleted)")) {
            exe = there.into();
        }
        if exe.file_name().is_some_and(|n| procs::runs_others(&n.to_string_lossy())) {
            // What it runs counts, if that is a program itself.
            let script = words.iter().skip(1).find(|w| !w.starts_with('-')).filter(|w| w.starts_with('/'));
            exe = script.and_then(|s| std::fs::canonicalize(s).ok()).unwrap_or_default();
        }
        let by_file = self.programs.get(&exe).or_else(|| exe.ancestors().skip(1).find_map(|d| self.folders.get(d)));
        by_file.map(|i| &self.all[*i])
    }
}

/// Where desktop files are, the more important ones first, and whether menus show what is in there.
fn folders() -> Vec<(PathBuf, bool)> {
    let mut all: Vec<(PathBuf, bool)> = vec![];
    let mut data = vec![glib::user_data_dir()];
    data.extend(glib::system_data_dirs());
    data.extend([glib::user_data_dir().join("flatpak/exports/share"), "/var/lib/flatpak/exports/share".into(), "/var/lib/snapd/desktop".into(), "/usr/share".into()]);
    let mut autostart = vec![glib::user_config_dir()];
    autostart.extend(glib::system_config_dirs());
    for d in data.iter().map(|d| (d.join("applications"), true)).chain(autostart.iter().map(|d| (d.join("autostart"), false))) {
        if !all.contains(&d) {
            all.push(d);
        }
    }
    all
}
/// A folder in there is a part of the name: `kde/foo.desktop` is `kde-foo`.
fn files(dir: &Path, before: &str, f: &mut impl FnMut(String, &Path)) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let (path, name) = (e.path(), e.file_name().to_string_lossy().into_owned());
        if let Some(id) = name.strip_suffix(".desktop") {
            f(format!("{before}{id}"), &path);
        } else if before.len() < 64 && e.file_type().is_ok_and(|t| t.is_dir()) {
            files(&path, &format!("{before}{name}-"), f);
        }
    }
}
/// `langs`: the best first, such as `de_DE`, `de`.
fn parse(id: &str, text: &str, langs: &[String]) -> Option<App> {
    let mut a = App { id: id.into(), shown: true, ..Default::default() };
    let mut best = usize::MAX;
    let body = text.lines().skip_while(|l| l.trim() != "[Desktop Entry]").skip(1).take_while(|l| !l.starts_with('['));
    for (k, v) in body.filter_map(|l| l.split_once('=')) {
        let v = v.trim();
        match k.trim() {
            "Name" if best == usize::MAX => a.name = v.into(),
            "Icon" if !v.is_empty() => a.icon = Some(v.into()),
            "Exec" => a.exec = v.into(),
            "NoDisplay" | "Hidden" if v == "true" => a.shown = false,
            "Type" if v != "Application" => return None,
            k => {
                let at = k.strip_prefix("Name[").and_then(|k| k.strip_suffix(']')).and_then(|l| langs.iter().position(|x| x == l));
                if let Some(at) = at.filter(|at| *at < best) {
                    (best, a.name) = (at, v.into());
                }
            }
        }
    }
    (!a.name.is_empty()).then_some(a)
}
/// 0 for `app %U`, 1 if it has words of its own, as in `app --handle-uri %u`, 2 if it opens a page in a browser.
fn special(exec: &str) -> u8 {
    let rest = exec.strip_prefix('"').and_then(|e| e.split_once('"')).or_else(|| exec.split_once(' ')).map_or("", |e| e.1);
    if rest.contains("--app") || rest.contains("://") {
        return 2;
    }
    u8::from(rest.split(' ').any(|w| !w.is_empty() && !w.starts_with('%') && !w.contains('=') && !w.starts_with('/')))
}
/// The file that a line of `Exec` starts, where that says which app it is.
fn program(exec: &str) -> Option<PathBuf> {
    let mut words = exec.split(['"', ' ']).filter(|w| !w.is_empty());
    // A path in quotes can have spaces.
    let first = exec.strip_prefix('"').and_then(|e| e.split('"').next()).or_else(|| words.find(|w| *w != "env" && !w.ends_with("/env") && !w.contains('=')))?;
    let path = if first.starts_with('/') {
        PathBuf::from(first)
    } else {
        let home = glib::home_dir().join(".local/bin");
        ["/usr/local/bin", "/usr/bin", "/bin", "/usr/games", "/usr/sbin"].iter().map(PathBuf::from).chain([home]).map(|d| d.join(first)).find(|p| p.exists())?
    };
    let others = |p: &Path| {
        let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let tools = [
            "flatpak",
            "snap",
            "gapplication",
            "gtk-launch",
            "xdg-open",
            "pkexec",
            "sudo",
            "systemctl",
            "systemd-run",
            "dbus-launch",
            "dbus-send",
            "gdbus",
            "wine",
            "wine64",
            "true",
            "false",
            "coreutils",
            "busybox",
        ];
        procs::runs_others(&name) || tools.contains(&name.as_str())
    };
    if others(&path) {
        return None;
    }
    // `/usr/bin/web` can be a link into the folder of the app.
    let path = std::fs::canonicalize(&path).unwrap_or(path);
    (!others(&path)).then_some(path)
}
/// Whether all programs in this folder belong to one app.
fn own_folder(dir: &Path) -> bool {
    let local = glib::user_data_dir();
    [Path::new("/opt"), Path::new("/usr/lib"), Path::new("/usr/libexec"), Path::new("/usr/share"), Path::new("/usr/local/lib"), &local]
        .iter()
        .any(|r| dir.strip_prefix(r).is_ok_and(|rest| rest.components().next().is_some_and(|c| !c.as_os_str().to_string_lossy().ends_with("-linux-gnu"))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(unit: &str) -> Place {
        place(&format!("0::/user.slice/user-1000.slice/user@1000.service/app.slice/{unit}\n"))
    }
    #[test]
    fn groups_say_which_app_it_is() {
        for (unit, id) in [
            ("app-gnome-org.mozilla.firefox-1234.scope", "org.mozilla.firefox"),
            ("app-org.chromium.Chromium-283421.scope", "org.chromium.Chromium"),
            (r"app-gnome-google\x2dchrome-224552.scope", "google-chrome"),
            ("app-flatpak-org.gimp.GIMP-99.scope", "org.gimp.GIMP"),
            (r"app-org.kde.konsole@8a3f.service", "org.kde.konsole"),
            ("dbus-:1.2-org.gnome.Nautilus@0.service", "org.gnome.Nautilus"),
            ("snap.slack.slack-0c5a1f0e-1111-2222-3333-444455556666.scope", "slack_slack"),
            ("snap.firefox.firefox.0c5a1f0e-1111-2222-3333-444455556666.scope", "firefox_firefox"),
        ] {
            let p = at(unit);
            assert_eq!((p.ids.first().map(String::as_str), p.unit.as_deref()), (Some(id), Some(unit)));
        }
        assert_eq!((at("app-flatpak-org.gimp.GIMP-99.scope").boxed, at("snap.slack.slack-1.scope").boxed), (Some("Flatpak"), Some("Snap")));
        assert!(at("app-gnome-a-1.scope").sure && !at("foo.service").sure);
    }
    #[test]
    fn services_are_no_apps() {
        let p = place("0::/system.slice/ssh.service\n");
        assert_eq!((p.unit.as_deref(), p.ids.len()), (Some("ssh.service"), 0));
        let p = place("0::/system.slice/docker-0a1b.scope\n");
        assert_eq!((p.boxed, p.ids.len()), (Some("Docker"), 0));
        assert_eq!(place("0::/system.slice/systemd-udevd.service/udev\n").unit.as_deref(), Some("systemd-udevd.service"));
        assert_eq!(place("12:cpu:/x\n1:name=systemd:/system.slice/cron.service\n").unit.as_deref(), Some("cron.service"), "the old kind of groups");
        assert_eq!(place("0::/\n"), Place::default());
        assert_eq!(at("app-tool.slice/job-7.scope").ids, ["job-7"], "what somebody starts with a tool is not that tool");
    }
    #[test]
    fn desktop_files() {
        let langs = ["de_DE".to_string(), "de".to_string()];
        let text = "#x\n[Desktop Entry]\nType=Application\nName[fr]=Fichiers\nName[de]=Dateien\nName=Files\nIcon=org.gnome.Nautilus\nExec=nautilus --new-window %U\n\n[Desktop Action a]\nName=Other\nExec=x\n";
        let a = parse("org.gnome.Nautilus", text, &langs).unwrap();
        assert_eq!((a.name.as_str(), a.icon.as_deref(), a.exec.as_str(), a.shown), ("Dateien", Some("org.gnome.Nautilus"), "nautilus --new-window %U", true));
        assert!(!parse("x", "[Desktop Entry]\nName=X\nNoDisplay=true\n", &[]).unwrap().shown);
        assert!(parse("x", "[Desktop Entry]\nType=Link\nName=X\n", &[]).is_none());
    }
    #[test]
    fn programs_of_lines() {
        assert_eq!(program("/opt/some/app --x %U"), Some("/opt/some/app".into()));
        assert_eq!(program("\"/opt/with space/app\" %U"), Some("/opt/with space/app".into()));
        assert_eq!(program("env A=b /opt/some/app"), Some("/opt/some/app".into()));
        assert_eq!((program("/bin/false"), program("snap run x")), (None, None));
        assert_eq!((special("a %U"), special("\"/b c/a\" --handle %u"), special("a --app=https://example.org")), (0, 1, 2));
        assert_eq!((program("/opt/x/python3 /x.py"), program("/opt/x/flatpak run org.x")), (None, None));
        assert!(own_folder(Path::new("/opt/google/chrome")) && own_folder(Path::new("/usr/lib/firefox")));
        assert!(!own_folder(Path::new("/usr/bin")) && !own_folder(Path::new("/opt")) && !own_folder(Path::new("/usr/lib/x86_64-linux-gnu/foo")));
    }
    #[test]
    fn a_process_finds_its_app() {
        let app = |id: &str, name: &str, exec: &str, shown| App { id: id.into(), name: name.into(), shown, exec: exec.into(), ..Default::default() };
        let all = Apps::of(vec![
            app("mail", "Mail", "/opt/maker/web/start --app=https://example.org", true),
            app("link", "Links of Web", "/opt/only/links --open %u", false),
            app("com.maker.Web", "Web", "/opt/maker/web/start", false),
            app("the-web", "Web", "/opt/maker/web/start --accessible %U", true),
            app("notes", "Notes", "/opt/notes", true),
            app("slack_slack", "Slack", "/snap/bin/slack", true),
        ]);
        let id = |p: &Place, exe: &str| all.find(p, Some(Path::new(exe)), &[]).map(|a| a.id);
        assert_eq!(id(&at("app-com.maker.Web-7.scope"), "/x").as_deref(), Some("the-web"), "the one in the menus");
        assert_eq!(id(&at("web-thing.service"), "/opt/maker/web/lib/helper").as_deref(), Some("the-web"));
        assert_eq!(id(&Place::default(), "/opt/notes (deleted)").as_deref(), Some("notes"));
        assert_eq!(id(&at("snap.slack.other-1.scope"), "/x").as_deref(), Some("slack_slack"));
        assert_eq!(id(&at("app-gnome-gone-7.scope"), "/x").as_deref(), Some("gone"), "without a file it is an app still");
        assert_eq!(id(&at("gone.service"), "/usr/bin/gone"), None);
        assert_eq!(id(&Place::default(), "/opt/only/links"), None, "a helper that only opens links");
        // A browser that a program has opened is not a part of it, and the page of a browser that is an app is no browser.
        assert_eq!(id(&at("app-gnome-notes-7.scope"), "/opt/maker/web/lib/helper").as_deref(), Some("the-web"));
        assert_eq!(id(&at("app-gnome-notes-7.scope"), "/usr/bin/helper").as_deref(), Some("notes"));
        assert_eq!(id(&at("app-gnome-mail-7.scope"), "/opt/maker/web/start").as_deref(), Some("mail"));
    }
}
