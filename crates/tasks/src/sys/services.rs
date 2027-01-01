//! The services of systemd, those of the system and those of the user.
use super::{bus, bus::At, Error, Result};
use smooth_kit::gio::DBusConnection;
use smooth_kit::glib::{self, variant::ToVariant};
use smooth_kit::{t, tf};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Service {
    /// `ssh.service`
    pub id: String,
    pub about: String,
    pub user: bool,
    pub running: bool,
    pub failed: bool,
    /// `enabled`, `disabled`, `static`, `masked`, …
    pub start: String,
    pub pid: u32,
    /// Bytes, if systemd counts them.
    pub mem: Option<u64>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    Start,
    Stop,
    Restart,
    Enable,
    Disable,
}

pub(super) const SYSTEMD: &str = "org.freedesktop.systemd1";
pub(super) const MANAGER: &str = "org.freedesktop.systemd1.Manager";
const UNIT: &str = "org.freedesktop.systemd1.Unit";
const SERVICE: &str = "org.freedesktop.systemd1.Service";
pub(super) fn manager(bus: &DBusConnection) -> At<'_> {
    At { bus, name: SYSTEMD, path: "/org/freedesktop/systemd1" }
}
/// Name, what it is, loaded, active, sub, follows, path, and its job.
pub(super) type Unit = (String, String, String, String, String, String, glib::variant::ObjectPath, u32, String, glib::variant::ObjectPath);
/// A list of text for a call.
pub(super) fn list(l: &[&str]) -> Vec<String> {
    l.iter().map(|s| s.to_string()).collect()
}

pub fn all() -> Result<Vec<Service>> {
    let mut out = of(false)?;
    // A session without one of its own is no reason to show nothing.
    out.extend(of(true).unwrap_or_default());
    Ok(out)
}
fn of(user: bool) -> Result<Vec<Service>> {
    let bus = bus::get(user)?;
    let m = manager(&bus);
    let which = (list(&[]), list(&["*.service"])).to_variant();
    let files = files(&m, user)?;
    let units: Vec<Unit> = m.ask(MANAGER, "ListUnitsByPatterns", Some(&which))?.child_value(0).get().unwrap_or_default();
    let mut files: HashMap<String, (String, String)> = files.into_iter().map(|(path, state)| (name_of(&path), (path, state))).collect();
    let mut out = vec![];
    for (id, about, loaded, active, sub, _, path, ..) in units {
        let file = files.remove(&id);
        // Others name it, and it is not there.
        if loaded == "not-found" {
            continue;
        }
        let at = At { bus: &bus, name: SYSTEMD, path: path.as_str() };
        let running = alive(&active, &sub);
        out.push(Service {
            pid: if running { at.prop(SERVICE, "MainPID").unwrap_or(0) } else { 0 },
            // The largest number stands for none.
            mem: if running { at.prop::<u64>(SERVICE, "MemoryCurrent").filter(|m| *m != u64::MAX) } else { None },
            start: file.map(|f| f.1).or_else(|| at.prop(UNIT, "UnitFileState")).unwrap_or_default(),
            running,
            failed: active == "failed",
            id,
            about,
            user,
        });
    }
    // Those that systemd has not needed so far. `a@.service` is a pattern for others, and an alias is there under its own name.
    for (id, (path, start)) in files {
        if !id.contains("@.") && start != "alias" {
            out.push(Service { about: about(Path::new(&path)), id, user, start, ..Default::default() });
        }
    }
    out.sort_by_key(|s| s.id.to_lowercase());
    Ok(out)
}
type Files = Vec<(String, String)>;
/// For both busses, and when that was.
static FILES: Mutex<[Option<(Instant, Files)>; 2]> = Mutex::new([None, None]);
/// The path and the state of each unit file. systemd reads them all from the disk for that, which takes it half a second.
fn files(m: &At, user: bool) -> Result<Files> {
    let mut kept = FILES.lock().unwrap_or_else(PoisonError::into_inner);
    let kept = &mut kept[user as usize];
    if let Some((_, files)) = kept.as_ref().filter(|k| k.0.elapsed() < Duration::from_secs(20)) {
        return Ok(files.clone());
    }
    let files: Files = m.ask(MANAGER, "ListUnitFilesByPatterns", Some(&(list(&[]), list(&["*.service"])).to_variant()))?.child_value(0).get().unwrap_or_default();
    *kept = Some((Instant::now(), files.clone()));
    Ok(files)
}
fn name_of(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_string()
}
fn alive(active: &str, sub: &str) -> bool {
    // One that fails and starts over again and again is `activating`, and can be stopped. One that has done its work and
    // counts as active from then on has no process.
    matches!(active, "active" | "reloading" | "refreshing" | "activating") && sub != "exited"
}
/// What a unit file says it is. For a masked one, what the file behind the mask says.
pub(super) fn about(file: &Path) -> String {
    let of = |p: &Path| std::fs::read_to_string(p).ok().and_then(|t| field(&t, "Description"));
    let name = file.file_name().unwrap_or_default();
    of(file)
        .or_else(|| {
            let user = file.components().any(|c| c.as_os_str() == "user");
            let dirs =
                if user { ["/etc/systemd/user", "/usr/local/lib/systemd/user", "/usr/lib/systemd/user"] } else { ["/etc/systemd/system", "/usr/local/lib/systemd/system", "/usr/lib/systemd/system"] };
            dirs.iter().find_map(|d| of(&Path::new(d).join(name)))
        })
        .unwrap_or_default()
}
/// The last value of a key in a unit file.
pub(super) fn field(text: &str, key: &str) -> Option<String> {
    text.lines().rev().filter_map(|l| l.trim().split_once('=')).find(|(k, _)| k.trim() == key).map(|(_, v)| v.trim().to_string()).filter(|v| !v.is_empty())
}

/// Polkit asks for a password by itself where one is needed.
pub fn act(s: &Service, what: Do) -> Result<()> {
    let bus = bus::get(s.user)?;
    let m = manager(&bus);
    let method = match what {
        Do::Start => "StartUnit",
        Do::Stop => "StopUnit",
        Do::Restart => "RestartUnit",
        Do::Enable => return switch(&m, &s.id, s.user, true),
        Do::Disable => return switch(&m, &s.id, s.user, false),
    };
    let job: glib::variant::ObjectPath = m.act(MANAGER, method, Some(&(s.id.as_str(), "replace").to_variant()))?.child_value(0).get().ok_or_else(|| Error::new(SYSTEMD))?;
    wait(&At { path: job.as_str(), ..m });
    if what == Do::Stop {
        return Ok(());
    }
    let Ok(unit) = m.ask(MANAGER, "GetUnit", Some(&(s.id.as_str(),).to_variant())) else { return Ok(()) };
    let path = unit.child_value(0).get::<glib::variant::ObjectPath>().map(|p| p.as_str().to_string()).unwrap_or_default();
    let unit = At { path: &path, ..m };
    if unit.prop::<String>(UNIT, "ActiveState").as_deref() != Some("failed") {
        return Ok(());
    }
    let why = unit.prop::<String>(SERVICE, "Result").unwrap_or_default();
    Err(Error::new(
        tf!("Служба «{}» не запустилась: {}", "{} did not start: {}", de: "{} ist nicht gestartet: {}", es: "{} no se inició: {}", fr: "{} n’a pas démarré : {}", pl: "{} nie uruchomiła się: {}", ja: "{} を開始できませんでした: {}", zh: "{} 未能启动：{}", s.id, why),
    ))
}
/// Until a job is through. Most are in no time, and some services take a minute to end.
fn wait(job: &At) {
    let (since, mut pause) = (Instant::now(), 10);
    while job.prop::<u32>("org.freedesktop.systemd1.Job", "Id").is_some() && since.elapsed() < Duration::from_secs(180) {
        std::thread::sleep(Duration::from_millis(pause));
        pause = (pause * 2).min(250);
    }
}

/// Whether it starts by itself from now on. What runs now goes on.
pub(super) fn switch(m: &At, id: &str, user: bool, on: bool) -> Result<()> {
    let state = || m.ask(MANAGER, "GetUnitFileState", Some(&(id,).to_variant())).ok().and_then(|v| v.child_value(0).get::<String>()).unwrap_or_default();
    let ids = list(&[id]);
    if on {
        if user && state().starts_with("masked") {
            m.act(MANAGER, "UnmaskUnitFiles", Some(&(&ids, false).to_variant()))?;
        }
        if !state().starts_with("enabled") {
            let done = m.act(MANAGER, "EnableUnitFiles", Some(&(&ids, false, false).to_variant()))?;
            if done.child_value(0).get::<bool>() == Some(false) {
                return Err(Error::new(
                    t!("Эту службу запускают другие: включать её саму нельзя", "Others start this service: it cannot be switched on by itself", de: "Andere starten diesen Dienst: er lässt sich nicht selbst einschalten", es: "Otros inician este servicio: no se puede activar por sí solo", fr: "D’autres démarrent ce service : il ne peut pas être activé seul", pl: "Tę usługę uruchamiają inne: nie można jej włączyć osobno", ja: "このサービスは他から開始されるため、単独では有効にできません", zh: "此服务由其他服务启动，无法单独启用"),
                ));
            }
        }
    } else {
        m.act(MANAGER, "DisableUnitFiles", Some(&(&ids, false).to_variant()))?;
        // It is switched on for all users, which one of them cannot change. They can say that there is none for them.
        if user && state().starts_with("enabled") {
            m.act(MANAGER, "MaskUnitFiles", Some(&(&ids, false, false).to_variant()))?;
        }
    }
    *FILES.lock().unwrap_or_else(PoisonError::into_inner) = [None, None];
    m.act(MANAGER, "Reload", None).map(|_| ())
}

/// The last lines it wrote into the journal.
pub fn log(s: &Service, lines: u32) -> Result<String> {
    let out = std::process::Command::new("journalctl")
        .args(["--no-pager", "--quiet", "--output=short-iso", "--no-hostname", "--lines", &lines.to_string(), if s.user { "--user-unit" } else { "--unit" }, &s.id])
        .stdin(std::process::Stdio::null())
        .output()?;
    if !out.status.success() {
        let text = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(Error { denied: text.contains("permission"), text });
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_string())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::process::Command;

    /// A service of our own that only waits, and that goes when the test does.
    pub struct Waits(pub String);
    impl Waits {
        /// `None` where there is no systemd for the user, as in a container.
        pub fn start(name: &str) -> Option<Waits> {
            let id = format!("sdu-test-{name}-{}.service", std::process::id());
            let ok = Command::new("systemd-run").args(["--user", "--quiet", "--collect", "--description=Only a test", "--unit", &id, "sleep", "600"]).status().is_ok_and(|s| s.success());
            ok.then_some(Waits(id))
        }
        pub fn pid(&self) -> u32 {
            of(true).unwrap().into_iter().find(|s| s.id == self.0).map_or(0, |s| s.pid)
        }
    }
    impl Drop for Waits {
        fn drop(&mut self) {
            let _ = Command::new("systemctl").args(["--user", "--quiet", "stop", &self.0]).stderr(std::process::Stdio::null()).status();
        }
    }

    #[test]
    fn a_unit_file_says_what_it_is() {
        let text = "[Unit]\n# Description=no\nDescription = first\nDescription=Waits for letters\n[Service]\nExecStart=/bin/a --b=c\n";
        assert_eq!(field(text, "Description").as_deref(), Some("Waits for letters"));
        assert_eq!(field(text, "ExecStart").as_deref(), Some("/bin/a --b=c"));
        assert_eq!(field("Description=\n", "Description"), None);
        assert_eq!(name_of("/usr/lib/systemd/system/a@b.service"), "a@b.service");
    }
    #[test]
    fn a_service_is_listed_stopped_and_started() {
        let Some(w) = Waits::start("services") else { return eprintln!("no systemd here") };
        let now = || of(true).unwrap().into_iter().find(|s| s.id == w.0);
        let s = now().expect("it is listed");
        assert!(s.running && s.user && !s.failed && s.pid > 1, "{s:?}");
        assert_eq!((s.about.as_str(), s.start.as_str()), ("Only a test", "transient"));
        assert!(s.mem.is_some_and(|m| m > 0 && m < 100 << 20), "{s:?}");
        act(&s, Do::Restart).unwrap();
        assert!(now().is_some_and(|n| n.running && n.pid != s.pid));
        act(&s, Do::Stop).unwrap();
        // Made for once: it is not even there any more, and cannot start again.
        assert!(now().is_none_or(|n| !n.running));
        let e = act(&s, Do::Start).unwrap_err();
        assert!(!e.denied && e.text.contains(&w.0), "{e:?}");
    }
}
