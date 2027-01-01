//! What starts with the session: autostart entries of the system and of the user, and user services that are switched on.
use super::services::{self, manager, MANAGER, SYSTEMD};
use super::{bus, bus::At, packages, Error, Result};
use smooth_kit::glib::{self, variant::ToVariant, KeyFile, KeyFileFlags};
use smooth_kit::t;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub publisher: String,
    pub icon: Option<String>,
    pub command: String,
    /// The `.desktop` file or unit.
    pub file: PathBuf,
    pub enabled: bool,
    /// The desktop needs it: better left on.
    pub vital: bool,
    /// Milliseconds of processor time it took the last time, if that is known.
    pub impact: Option<u32>,
}
impl Item {
    fn unit(&self) -> bool {
        self.id.ends_with(".service")
    }
}

const ENTRY: &str = "Desktop Entry";
/// Ours, in a copy of an entry of the system: the original comes back when the copy goes.
const COPY: &str = "X-Smooth-Copy";
/// The desktops before systemd had this for `Hidden`. Programs still look at it, but the session of today does not.
const ENABLED: &str = "X-GNOME-Autostart-enabled";

/// Where the entries are. Those of the user stand before those of the system with the same name.
struct Places {
    user: PathBuf,
    system: Vec<PathBuf>,
    /// The names of the desktop that runs.
    desktops: Vec<String>,
}
impl Places {
    fn here() -> Places {
        let desktops = std::env::var("XDG_CURRENT_DESKTOP").ok().filter(|d| !d.is_empty()).unwrap_or_else(|| "GNOME".into());
        Places {
            user: glib::user_config_dir().join("autostart"),
            system: glib::system_config_dirs().iter().map(|d| d.join("autostart")).collect(),
            desktops: desktops.split(':').map(String::from).collect(),
        }
    }
    fn of_system(&self, id: &str) -> Option<PathBuf> {
        self.system.iter().map(|d| d.join(id)).find(|f| f.is_file())
    }
    fn all(&self) -> Vec<Item> {
        let mut out: Vec<Item> = vec![];
        for dir in std::iter::once(&self.user).chain(&self.system) {
            let mut files: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
            files.sort();
            for f in files.iter().filter(|f| f.extension().is_some_and(|e| e == "desktop")) {
                let id = f.file_name().unwrap_or_default().to_string_lossy();
                if !out.iter().any(|i| i.id == id) {
                    out.push(self.read(f, &id));
                }
            }
        }
        // Those that say nothing are not for this desktop, or not for this computer.
        out.retain(|i| !i.command.is_empty());
        out
    }
    /// Without a command if the session passes over it.
    fn read(&self, file: &Path, id: &str) -> Item {
        let mut item = Item { id: id.into(), file: file.into(), ..Default::default() };
        let Some(k) = load(file) else { return item };
        item.enabled = !on(&k, "Hidden");
        // To hide an entry of the system, its name and this one key are enough.
        let whole = self.of_system(id).filter(|_| text(&k, "Exec").is_none()).and_then(|f| load(&f));
        let k = whole.as_ref().unwrap_or(&k);
        if self.meant(k) {
            item.command = text(k, "Exec").unwrap_or_default();
            item.name = k.locale_string(ENTRY, "Name", None).map(|s| s.to_string()).unwrap_or_else(|_| id.trim_end_matches(".desktop").into());
            item.icon = text(k, "Icon");
            item.vital = self.of_system(id).is_some() && needed(id);
        }
        item
    }
    /// Whether the session starts such an entry at all.
    fn meant(&self, k: &KeyFile) -> bool {
        let names = |key: &str| text(k, key).map(|v| v.split(';').any(|d| self.desktops.iter().any(|own| own == d)));
        names("OnlyShowIn") != Some(false)
            && names("NotShowIn") != Some(true)
            // systemd starts these from units of their own, and GNOME those of its early phases.
            && !on(k, "X-systemd-skip")
            && (text(k, "X-GNOME-Autostart-Phase").is_none() || !self.desktops.iter().any(|d| d == "GNOME"))
            && text(k, "TryExec").is_none_or(|p| glib::find_program_in_path(p).is_some())
            && text(k, "Type").is_none_or(|t| t == "Application")
    }
    fn set(&self, i: &Item, to: bool) -> Result<()> {
        let own = self.user.join(&i.id);
        let of_system = self.of_system(&i.id);
        let k = load(if own.exists() { &own } else { &i.file }).ok_or_else(|| Error::new(t!("Файл не читается", "The file cannot be read", de: "Die Datei ist nicht lesbar", es: "No se puede leer el archivo", fr: "Le fichier est illisible", pl: "Nie można odczytać pliku", ja: "ファイルを読み取れません", zh: "无法读取文件")))?;
        if to && on(&k, COPY) && of_system.as_ref().and_then(|f| load(f)).is_some_and(|s| !on(&s, "Hidden")) {
            return Ok(std::fs::remove_file(&own)?);
        }
        if !own.exists() {
            k.set_boolean(ENTRY, COPY, true);
        }
        k.set_boolean(ENTRY, "Hidden", !to);
        k.set_boolean(ENTRY, ENABLED, to);
        self.write(&k, &own)
    }
    fn write(&self, k: &KeyFile, file: &Path) -> Result<()> {
        std::fs::create_dir_all(&self.user)?;
        Ok(k.save_to_file(file)?)
    }
    fn add(&self, name: &str, command: &str) -> Result<()> {
        let (name, command) = (name.trim(), command.trim());
        if command.is_empty() {
            return Err(Error::new(
                t!("Введите команду", "Type a command", de: "Gib einen Befehl ein", es: "Escribe un comando", fr: "Saisissez une commande", pl: "Wpisz polecenie", ja: "コマンドを入力してください", zh: "请输入命令"),
            ));
        }
        let name = if name.is_empty() { program(command).and_then(|p| Some(p.file_name()?.to_string_lossy().into_owned())).unwrap_or_else(|| command.into()) } else { name.into() };
        let plain: String = name.to_lowercase().chars().map(|c| if c.is_alphanumeric() || c == '.' { c } else { '-' }).collect();
        let plain = match plain.trim_matches(['-', '.']) {
            "" => "program",
            p => p,
        };
        let free = |n: u32| if n == 1 { format!("{plain}.desktop") } else { format!("{plain}-{n}.desktop") };
        let id = (1..).map(free).find(|f| !self.user.join(f).exists() && self.of_system(f).is_none()).unwrap_or_default();
        let k = KeyFile::new();
        k.set_string(ENTRY, "Type", "Application");
        k.set_string(ENTRY, "Name", &name);
        k.set_string(ENTRY, "Exec", &exec(command));
        k.set_boolean(ENTRY, ENABLED, true);
        self.write(&k, &self.user.join(id))
    }
}

fn load(file: &Path) -> Option<KeyFile> {
    let k = KeyFile::new();
    k.load_from_file(file, KeyFileFlags::KEEP_COMMENTS | KeyFileFlags::KEEP_TRANSLATIONS).ok()?;
    k.has_group(ENTRY).then_some(k)
}
fn text(k: &KeyFile, key: &str) -> Option<String> {
    k.string(ENTRY, key).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}
fn on(k: &KeyFile, key: &str) -> bool {
    k.boolean(ENTRY, key).unwrap_or(false)
}
/// A command as typed into a terminal, in the way a desktop file wants it.
fn exec(command: &str) -> String {
    let quoted = |s: &str| format!("\"{}\"", s.chars().flat_map(|c| ['\\'].into_iter().filter(move |_| matches!(c, '"' | '`' | '$' | '\\')).chain([c])).collect::<String>());
    let file = Path::new(command);
    let line = if file.is_absolute() && file.exists() {
        // All of it is the name of a file, spaces too.
        if runs(file) {
            quoted(command)
        } else {
            format!("xdg-open {}", quoted(command))
        }
    } else if command.contains(['|', '&', ';', '<', '>', '(', ')', '$', '`', '*', '?', '~', '\'', '\\']) || command.split(' ').next().is_some_and(|w| w.contains('=')) {
        format!("sh -c {}", quoted(command))
    } else {
        command.into()
    };
    line.replace('%', "%%")
}
pub(super) fn runs(file: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    file.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}
/// The program a command starts.
pub(super) fn program(command: &str) -> Option<PathBuf> {
    let words = glib::shell_parse_argv(command).ok()?;
    let word = words.iter().map(|w| w.to_string_lossy()).find(|w| w != "env" && !w.contains('=') && !w.starts_with('-'))?.into_owned();
    glib::find_program_in_path(&word).or_else(|| Some(PathBuf::from(word)))
}

/// The unit that systemd makes of an entry.
fn unit_of(id: &str) -> String {
    let name = id.trim_end_matches(".desktop");
    let odd = |(i, c): (usize, u8)| if c.is_ascii_alphanumeric() || b":_".contains(&c) || (c == b'.' && i > 0) { (c as char).to_string() } else { format!("\\x{c:02x}") };
    format!("app-{}@autostart.service", name.bytes().enumerate().map(odd).collect::<String>())
}
fn units(m: &At) -> Vec<Item> {
    let which = (services::list(&["enabled", "disabled", "masked"]), services::list(&["*.service"])).to_variant();
    let files: Vec<(String, String)> = m.ask(MANAGER, "ListUnitFilesByPatterns", Some(&which)).ok().and_then(|v| v.child_value(0).get()).unwrap_or_default();
    let own = [glib::user_config_dir(), glib::user_data_dir()].map(|d| d.join("systemd/user"));
    let mut out = vec![];
    for (path, state) in files {
        let file = PathBuf::from(path);
        let id = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let mine = own.iter().any(|d| file.starts_with(d));
        // What came with a package and is off was off from the start: nobody asked for it.
        if id.contains("@.") || (state != "enabled" && !mine) {
            continue;
        }
        let real = ["/etc/systemd/user", "/usr/local/lib/systemd/user", "/usr/lib/systemd/user"].iter().map(|d| Path::new(d).join(&id)).find(|f| state == "masked" && f.is_file());
        let text = std::fs::read_to_string(real.as_ref().unwrap_or(&file)).unwrap_or_default();
        let Some(command) = services::field(&text, "ExecStart") else { continue };
        out.push(Item {
            name: services::field(&text, "Description").unwrap_or_else(|| id.trim_end_matches(".service").into()),
            command: command.trim_start_matches(['-', '@', ':', '+', '!']).replace("%h", &glib::home_dir().to_string_lossy()),
            vital: real.as_ref().unwrap_or(&file).starts_with("/usr/lib") && needed(&id),
            enabled: state == "enabled",
            file,
            id,
            ..Default::default()
        });
    }
    out
}

pub fn all() -> Vec<Item> {
    let mut out = Places::here().all();
    let bus = bus::get(true);
    let took: HashMap<String, u32> = bus
        .as_ref()
        .map(|b| {
            let m = manager(b);
            out.extend(units(&m));
            let ids: Vec<String> = out.iter().map(|i| if i.unit() { i.id.clone() } else { unit_of(&i.id) }).collect();
            let units: Vec<services::Unit> = m.ask(MANAGER, "ListUnitsByNames", Some(&(ids,).to_variant())).ok().and_then(|v| v.child_value(0).get()).unwrap_or_default();
            let now = glib::monotonic_time().max(0) as u64;
            units
                .into_iter()
                .filter_map(|u| {
                    let at = At { bus: b, name: SYSTEMD, path: u.6.as_str() };
                    let get = |name: &str| at.prop::<u64>("org.freedesktop.systemd1.Service", name).filter(|n| *n != u64::MAX);
                    let (began, ended) = (get("ExecMainStartTimestampMonotonic")?, get("ExecMainExitTimestampMonotonic")?);
                    let until = if ended > began { ended } else { now };
                    Some((u.0, at_start(get("CPUUsageNSec")? / 1_000_000, until.saturating_sub(began) / 1_000_000)?))
                })
                .collect()
        })
        .unwrap_or_default();
    let (packages, makers) = (packages::get(), packages::makers());
    for i in &mut out {
        i.impact = took.get(&if i.unit() { i.id.clone() } else { unit_of(&i.id) }).copied();
        let of = |f: &Path| packages.owner(f).and_then(|p| makers.get(p)).cloned();
        i.publisher = program(&i.command).and_then(|p| of(&p)).or_else(|| of(&i.file)).unwrap_or_default();
    }
    out.sort_by_key(|i| i.name.to_lowercase());
    out
}
/// Sound, keys, input and what sandboxed programs ask through. Notifiers, calendars and the like can go.
fn needed(id: &str) -> bool {
    const ALL: [&str; 14] = [
        "pipewire",
        "wireplumber",
        "pulseaudio",
        "gnome-keyring",
        "gcr-ssh-agent",
        "gnome-session",
        "gnome-shell",
        "dbus",
        "xdg-desktop-portal",
        "xdg-document-portal",
        "im-launch",
        "ibus",
        "fcitx",
        "spice-vdagent",
    ];
    ALL.iter().any(|n| id.strip_prefix(n).is_some_and(|rest| rest.starts_with(['.', '-', '@'])))
}
/// What a start took, of all the milliseconds of work in so many seconds. Nobody writes that down, so there is no answer for
/// one that has worked for long, unless all of it is so little that the start was no more.
fn at_start(took: u64, secs: u64) -> Option<u32> {
    (secs <= 300 || took <= 2000).then_some(took.min(u32::MAX.into()) as u32)
}
/// What runs now goes on: this is about the next time.
pub fn set(i: &Item, on: bool) -> Result<()> {
    if i.unit() {
        return services::switch(&manager(&bus::get(true)?), &i.id, true, on);
    }
    Places::here().set(i, on)
}
/// A program that is to start from now on.
pub fn add(name: &str, command: &str) -> Result<()> {
    Places::here().add(name, command)
}
/// Whether `remove` can do it.
pub fn removable(i: &Item) -> bool {
    let p = Places::here();
    !i.unit() && i.file.parent() == Some(&p.user) && p.of_system(&i.id).is_none()
}
/// Only those the user has made.
pub fn remove(i: &Item) -> Result<()> {
    if !removable(i) {
        return Err(Error::new(
            t!("Это часть системы: её можно только отключить", "This is part of the system: it can only be switched off", de: "Das gehört zum System: es lässt sich nur ausschalten", es: "Es parte del sistema: solo se puede desactivar", fr: "Cela fait partie du système : on peut seulement le désactiver", pl: "To część systemu: można to tylko wyłączyć", ja: "システムの一部のため、無効にすることしかできません", zh: "这是系统的一部分：只能将其停用"),
        ));
    }
    Ok(std::fs::remove_file(&i.file)?)
}

/// The task manager itself, in the tray.
const OWN: &str = "io.github.alesloa.Smooth.Tasks.desktop";
pub fn own() -> bool {
    load(&Places::here().user.join(OWN)).is_some_and(|k| !on(&k, "Hidden"))
}
pub fn set_own(on: bool) -> Result<()> {
    let p = Places::here();
    let file = p.user.join(OWN);
    if !on {
        return if file.exists() { Ok(std::fs::remove_file(file)?) } else { Ok(()) };
    }
    let k = KeyFile::new();
    k.set_string(ENTRY, "Type", "Application");
    k.set_string(
        ENTRY,
        "Name",
        t!("Диспетчер задач", "Task Manager", de: "Task-Manager", es: "Administrador de tareas", fr: "Gestionnaire des tâches", pl: "Menedżer zadań", ja: "タスク マネージャー", zh: "任务管理器"),
    );
    k.set_string(ENTRY, "Exec", &format!("{} --tray", exec(&std::env::current_exe()?.to_string_lossy())));
    k.set_string(ENTRY, "Icon", "utilities-system-monitor");
    p.write(&k, &file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notifier_can_go_and_sound_cannot() {
        assert!(["pipewire.service", "pipewire-pulse.service", "gnome-keyring-daemon.service", "im-launch.desktop"].iter().all(|i| needed(i)));
        assert!(!["update-notifier.desktop", "ibuster.desktop", "org.gnome.Evolution-alarm-notify.desktop"].iter().any(|i| needed(i)));
    }
    #[test]
    fn days_of_work_are_no_slow_start() {
        assert_eq!((at_start(4200, 60), at_start(900, 86_400), at_start(19_242, 86_400)), (Some(4200), Some(900), None));
    }

    struct Home(PathBuf, Places);
    impl Home {
        fn new(name: &str) -> Home {
            let dir = std::env::temp_dir().join(format!("sdu-startup-{name}-{}", std::process::id()));
            let (user, system) = (dir.join("user/autostart"), dir.join("system/autostart"));
            std::fs::create_dir_all(&system).unwrap();
            Home(dir, Places { user, system: vec![system], desktops: vec!["ubuntu".into(), "GNOME".into()] })
        }
        fn put(&self, user: bool, id: &str, more: &str) {
            let dir = if user { &self.1.user } else { &self.1.system[0] };
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join(id), format!("# Kept\n[Desktop Entry]\nType=Application\n{more}")).unwrap();
        }
        fn get(&self, id: &str) -> Option<Item> {
            self.1.all().into_iter().find(|i| i.id == id)
        }
        /// What systemd itself makes of it, where it is there to be asked.
        fn started(&self, id: &str) -> Option<bool> {
            let out = self.0.join("units");
            let _ = std::fs::remove_dir_all(&out);
            std::fs::create_dir_all(&out).unwrap();
            let made = std::process::Command::new("/usr/lib/systemd/user-generators/systemd-xdg-autostart-generator")
                .args([&out, &out, &out])
                .env("XDG_CONFIG_HOME", self.0.join("user"))
                .env("XDG_CONFIG_DIRS", self.0.join("system"))
                .stderr(std::process::Stdio::null())
                .status();
            made.ok().filter(|s| s.success()).map(|_| out.join(unit_of(id)).exists())
        }
    }
    impl Drop for Home {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_user_stands_before_the_system_and_each_desktop_has_its_own() {
        let h = Home::new("read");
        h.put(false, "a.desktop", "Name=Of the system\nName[de]=Vom System\nExec=sleep 1\nIcon=a\nNoDisplay=true\n");
        h.put(true, "a.desktop", "Hidden=true\n");
        h.put(false, "b.desktop", "Name=B\nExec=sleep 1\nOnlyShowIn=KDE;XFCE;\n");
        h.put(false, "c.desktop", "Name=C\nExec=sleep 1\nNotShowIn=GNOME;\n");
        h.put(false, "d.desktop", "Name=D\nExec=sleep 1\nTryExec=no-such-program-here\n");
        h.put(false, "e.desktop", "Name=E\nExec=sleep 1\nX-systemd-skip=true\n");
        h.put(false, "f.desktop", "Name=F\nExec=sleep 1\nX-GNOME-Autostart-Phase=Initialization\n");
        h.put(true, "g.desktop", "Name=G\nExec=sleep 1\nOnlyShowIn=GNOME;\nX-GNOME-Autostart-enabled=false\n");
        h.put(true, "h.txt", "Name=H\nExec=sleep 1\n");
        let all = h.1.all();
        assert_eq!(all.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["a.desktop", "g.desktop"]);
        let a = &all[0];
        assert_eq!((a.name.as_str(), a.command.as_str(), a.icon.as_deref(), a.enabled, a.vital), ("Of the system", "sleep 1", Some("a"), false, false));
        // The session does not look at that key any more, so it would start.
        assert!(all[1].enabled && !all[1].vital && h.started("g.desktop") != Some(false));
    }
    #[test]
    fn an_entry_of_the_system_is_switched_off_by_a_copy_that_goes_again() {
        let h = Home::new("switch");
        h.put(false, "up-date.desktop", "Name=Up\nName[de]=Auf\nExec=sleep 1\n");
        let of_system = std::fs::read(h.1.system[0].join("up-date.desktop")).unwrap();
        assert_ne!(h.started("up-date.desktop"), Some(false));
        h.1.set(&h.get("up-date.desktop").unwrap(), false).unwrap();
        let off = h.get("up-date.desktop").unwrap();
        assert!(!off.enabled && off.file.starts_with(&h.1.user) && off.name == "Up");
        assert_ne!(h.started("up-date.desktop"), Some(true));
        let copy = std::fs::read_to_string(&off.file).unwrap();
        assert!(copy.contains("# Kept") && copy.contains("Name[de]=Auf") && copy.contains("Hidden=true"), "{copy}");
        h.1.set(&off, true).unwrap();
        assert!(!off.file.exists() && h.get("up-date.desktop").unwrap().enabled);
        assert_eq!(std::fs::read(h.1.system[0].join("up-date.desktop")).unwrap(), of_system);
        // One the user made themselves stays theirs.
        h.put(true, "up-date.desktop", "Name=Mine\nExec=sleep 2\n");
        for on in [false, true] {
            h.1.set(&h.get("up-date.desktop").unwrap(), on).unwrap();
            let i = h.get("up-date.desktop").unwrap();
            assert_eq!((i.enabled, i.name.as_str()), (on, "Mine"));
        }
    }
    #[test]
    fn a_link_is_replaced_and_what_it_leads_to_is_left_alone() {
        let h = Home::new("link");
        let app = h.0.join("app.desktop");
        std::fs::write(&app, "[Desktop Entry]\nType=Application\nName=App\nExec=sleep 1\n").unwrap();
        std::fs::create_dir_all(&h.1.user).unwrap();
        std::os::unix::fs::symlink(&app, h.1.user.join("app.desktop")).unwrap();
        h.1.set(&h.get("app.desktop").unwrap(), false).unwrap();
        assert!(!h.get("app.desktop").unwrap().enabled && !std::fs::read_to_string(&app).unwrap().contains("Hidden"));
    }
    #[test]
    fn a_program_is_added_as_it_was_typed() {
        let h = Home::new("add");
        h.1.add("My Player", "sleep 5").unwrap();
        h.1.add("My Player", "echo 50% | cat > ~/x").unwrap();
        h.1.add("", "/usr/bin/env A=b sleep 9").unwrap();
        let all = h.1.all();
        assert_eq!(all.iter().map(|i| (i.id.as_str(), i.name.as_str())).collect::<Vec<_>>(), [("env.desktop", "env"), ("my-player-2.desktop", "My Player"), ("my-player.desktop", "My Player")]);
        assert_eq!(all[1].command, r#"sh -c "echo 50%% | cat > ~/x""#);
        assert_eq!(all[2].command, "sleep 5");
        assert!(all.iter().all(|i| i.enabled && h.started(&i.id) != Some(false)));
        assert!(!h.1.add("x", "  ").unwrap_err().denied);
        // A file with spaces, and one that is no program.
        let f = h.0.join("my notes.txt");
        std::fs::write(&f, "").unwrap();
        assert_eq!(exec(f.to_str().unwrap()), format!("xdg-open \"{}\"", f.display()));
        assert_eq!(exec("echo \"$HOME\""), r#"sh -c "echo \"\$HOME\"""#);
    }
    #[test]
    fn systemd_writes_names_in_its_own_way() {
        assert_eq!(unit_of("update-notifier.desktop"), r"app-update\x2dnotifier@autostart.service");
        assert_eq!(unit_of("org.gnome.Evolution-alarm-notify.desktop"), r"app-org.gnome.Evolution\x2dalarm\x2dnotify@autostart.service");
        assert_eq!(program("env A=1 /usr/bin/sleep 1"), Some("/usr/bin/sleep".into()));
    }
}
