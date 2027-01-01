//! Ending, stopping and ranking processes. `started` is that of the `Proc`: a number that belongs to another process by now is left alone.
use super::{Error, Result};
use smooth_kit::gio::{self, prelude::*};
use smooth_kit::glib::{self, variant::ToVariant};
use smooth_kit::{t, tf};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    /// Asks it to end.
    End,
    Kill,
    Stop,
    Go,
    /// Files and settings are to be read again.
    Reload,
}
impl Signal {
    fn number(self) -> i32 {
        match self {
            Signal::End => libc::SIGTERM,
            Signal::Kill => libc::SIGKILL,
            Signal::Stop => libc::SIGSTOP,
            Signal::Go => libc::SIGCONT,
            Signal::Reload => libc::SIGHUP,
        }
    }
}

/// Without these there is no session, or no computer. `systemd` is also the one that runs all apps of a user.
const VITAL: [&str; 22] = [
    "systemd",
    "init",
    "systemd-logind",
    "systemd-journald",
    "systemd-journal",
    "systemd-udevd",
    "dbus-daemon",
    "dbus-broker",
    "dbus-broker-launch",
    "dbus-broker-lau",
    "gnome-shell",
    "gnome-session",
    "gnome-session-binary",
    "gnome-session-b",
    "gnome-session-init-worker",
    "gnome-session-i",
    "gnome-session-ctl",
    "gdm",
    "gdm3",
    "gdm-session-worker",
    "gdm-session-wor",
    "gdm-wayland-session",
];
/// Whether a process by this name holds up the session or the system. Nobody ends these, rules neither.
pub fn vital(name: &str) -> bool {
    VITAL.contains(&name.to_lowercase().as_str())
}
fn protected(pid: u32) -> bool {
    let stat = Stat::of(pid);
    // 2 is the kernel, and the parent of all its threads.
    pid <= 2 || pid == std::process::id() || stat.as_ref().is_some_and(|s| s.parent == 2) || names(pid, stat).iter().any(|n| vital(n))
}
fn names(pid: u32, stat: Option<Stat>) -> Vec<String> {
    // A script can go by the name of a program that matters, and a program can call itself anything.
    let exe = std::fs::read_link(format!("/proc/{pid}/exe")).ok();
    match exe.as_ref().and_then(|e| e.file_name()) {
        Some(n) => vec![n.to_string_lossy().trim_end_matches(" (deleted)").to_string()],
        None => stat.map(|s| s.name).into_iter().collect(),
    }
}

/// What the kernel writes about a process.
struct Stat {
    name: String,
    parent: u32,
    /// Ticks since the computer was started.
    started: u64,
}
impl Stat {
    fn of(pid: u32) -> Option<Stat> {
        Stat::parse(&String::from_utf8_lossy(&std::fs::read(format!("/proc/{pid}/stat")).ok()?))
    }
    fn parse(text: &str) -> Option<Stat> {
        // The name can have brackets and spaces in it.
        let (head, rest) = text.rsplit_once(')')?;
        let mut f = rest.split_ascii_whitespace();
        Some(Stat { name: head.split_once('(')?.1.into(), parent: f.nth(1)?.parse().ok()?, started: f.nth(17)?.parse().ok()? })
    }
}
/// When a process was started, in seconds since 1970: the same number as that of its `Proc`, also after the clock was set.
pub use crate::data::started;

/// A process that is held, and is the one that was meant: whatever happens, its number means no other one in here.
struct Held {
    pid: u32,
    fd: OwnedFd,
    ticks: u64,
}
impl Held {
    fn new(pid: u32, at: i64) -> Result<Held> {
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::pid_t, 0) };
        if fd < 0 {
            return Err(failed(pid));
        }
        let fd = unsafe { OwnedFd::from_raw_fd(fd as i32) };
        // First the hold, then the question.
        match (Stat::of(pid), started(pid)) {
            (Some(s), Some(now)) if now == at => Ok(Held { pid, fd, ticks: s.started }),
            _ => Err(gone()),
        }
    }
    fn signal(&self, s: Signal) -> Result<()> {
        let r = unsafe { libc::syscall(libc::SYS_pidfd_send_signal, self.fd.as_raw_fd(), s.number(), std::ptr::null::<libc::siginfo_t>(), 0) };
        if r != 0 {
            return Err(failed(self.pid));
        }
        // One that is stopped hears nothing before it goes on, and would have to be ended by force.
        if s == Signal::End {
            let _ = self.signal(Signal::Go);
        }
        Ok(())
    }
    /// Whether it still runs.
    fn here(&self) -> bool {
        let mut p = libc::pollfd { fd: self.fd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        unsafe { libc::poll(&mut p, 1, 0) == 0 }
    }
    /// For each of its threads, for they have a rank and cores of their own. Those that come meanwhile take after the one that made them.
    fn each_thread(&self, f: impl Fn(libc::pid_t) -> i32) -> Result<()> {
        let mut done: Vec<libc::pid_t> = vec![];
        for _ in 0..3 {
            let all = std::fs::read_dir(format!("/proc/{}/task", self.pid)).into_iter().flatten().flatten();
            let new: Vec<libc::pid_t> = all.filter_map(|e| e.file_name().to_str()?.parse().ok()).filter(|t| !done.contains(t)).collect();
            if !self.here() {
                return Err(gone());
            }
            if new.is_empty() {
                break;
            }
            for t in new {
                if f(t) != 0 {
                    let e = std::io::Error::last_os_error();
                    // That thread is through already.
                    if e.raw_os_error() != Some(libc::ESRCH) {
                        return Err(e.into());
                    }
                }
                done.push(t);
            }
        }
        Ok(())
    }
}
fn failed(pid: u32) -> Error {
    let e = std::io::Error::last_os_error();
    match e.raw_os_error() {
        Some(libc::ESRCH) => gone(),
        // No such number can be: nothing was held.
        Some(libc::EINVAL) if pid == 0 => gone(),
        // The kernel calls it `operation not permitted`.
        Some(libc::EPERM) => Error { text: super::bus::no_rights(), denied: true },
        _ => e.into(),
    }
}
fn gone() -> Error {
    Error::new(
        t!("Этот процесс уже завершён", "This process has already ended", de: "Dieser Prozess ist schon beendet", es: "Este proceso ya ha finalizado", fr: "Ce processus est déjà terminé", pl: "Ten proces już się zakończył", ja: "このプロセスはすでに終了しています", zh: "该进程已结束"),
    )
}
fn refused() -> Error {
    Error::new(
        t!("Без этого процесса система не работает: он защищён", "The system cannot do without this process: it is protected", de: "Ohne diesen Prozess läuft das System nicht: er ist geschützt", es: "El sistema no funciona sin este proceso: está protegido", fr: "Le système ne peut pas se passer de ce processus : il est protégé", pl: "System nie działa bez tego procesu: jest chroniony", ja: "システムに必要なプロセスのため保護されています", zh: "系统离不开此进程：它受到保护"),
    )
}

/// What Flatpak puts around a program. The box does not hear that it is to end and the program in it has to be asked, and
/// without the line to the bus the program would fall over instead of closing. Both go when the program has gone.
pub(crate) fn around(name: &str) -> bool {
    matches!(name, "bwrap" | "xdg-dbus-proxy")
}
/// The name that the kernel has for it.
pub(super) fn called(pid: u32) -> String {
    Stat::of(pid).map_or_else(String::new, |s| s.name)
}
/// The parent of a process that still runs, and is the one that was meant.
pub(crate) fn parent(pid: u32, at: i64) -> Option<u32> {
    let p = Held::new(pid, at).ok()?;
    Stat::of(pid).filter(|_| p.here()).map(|s| s.parent)
}

/// Asks for a password through polkit if `admin`.
pub fn signal(pid: u32, started: i64, s: Signal, admin: bool) -> Result<()> {
    if s != Signal::Go && protected(pid) {
        return Err(refused());
    }
    if admin {
        return Deed::Signal(s).one_by_root(pid, started);
    }
    Held::new(pid, started)?.signal(s)
}
/// Asks it to end, and ends it if it has not after `ms`. For processes that are not to be talked to.
pub fn end_or_kill(pid: u32, at: i64, ms: u64) -> Result<()> {
    if protected(pid) {
        return Err(refused());
    }
    let p = Held::new(pid, at)?;
    p.signal(Signal::End)?;
    let until = std::time::Instant::now() + std::time::Duration::from_millis(ms);
    while p.here() {
        if std::time::Instant::now() >= until {
            return p.signal(Signal::Kill);
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    Ok(())
}

/// What can be done to several processes at once.
#[derive(Clone, Debug)]
pub enum Deed {
    Signal(Signal),
    Nice(i32),
    Cores(Vec<usize>),
}
impl Deed {
    /// To one, without a password.
    pub fn to(&self, pid: u32, started: i64) -> Result<()> {
        match self {
            Deed::Signal(s) => signal(pid, started, *s, false),
            Deed::Nice(n) => set_nice(pid, started, *n, false),
            Deed::Cores(c) => set_cores(pid, started, c),
        }
    }
    /// To all of these, with one password. Those it was done to come back.
    pub fn by_root(&self, all: &[(u32, i64)]) -> Result<Vec<u32>> {
        let stops = matches!(self, Deed::Signal(s) if *s != Signal::Go);
        let meant = all.iter().filter(|p| !stops || !protected(p.0)).filter_map(|p| Held::new(p.0, p.1).ok());
        let args: Vec<String> = meant.flat_map(|p| [p.pid.to_string(), p.ticks.to_string()]).collect();
        if args.is_empty() {
            return Err(gone());
        }
        let out = root(&self.script(), &args)?;
        let done: Vec<u32> = out.lines().filter_map(|l| l.parse().ok()).collect();
        if matches!(self, Deed::Nice(_)) {
            done.iter().for_each(|p| weigh(*p));
        }
        Ok(done)
    }
    fn one_by_root(&self, pid: u32, started: i64) -> Result<()> {
        self.by_root(&[(pid, started)])?.first().map(|_| ()).ok_or_else(gone)
    }
    /// For a shell, with pairs: a process, and how many ticks after the computer it was started. Typing a password takes a
    /// while, so this is looked at again. It says which ones it was done to.
    fn script(&self) -> String {
        let deed = match self {
            // As `Held::signal` does it.
            Deed::Signal(Signal::End) => format!("kill -s {} \"$1\" && {{ kill -s {} \"$1\" 2>/dev/null || true; }}", Signal::End.number(), Signal::Go.number()),
            Deed::Signal(s) => format!("kill -s {} \"$1\"", s.number()),
            // `renice` does one thread only, as the kernel does.
            Deed::Nice(n) => format!("(cd \"/proc/$1/task\" && renice -n {n} -p * >/dev/null)"),
            Deed::Cores(c) => format!("taskset -a -c -p {} \"$1\" >/dev/null", c.iter().map(usize::to_string).collect::<Vec<_>>().join(",")),
        };
        format!(r#"while [ $# -gt 1 ]; do s=$(sed 's/.*) //' "/proc/$1/stat" | cut -d' ' -f20) && [ "$s" = "$2" ] && {deed} && echo "$1"; shift 2; done; true"#)
    }
}
/// Runs a short script with the rights of an administrator, and gives back what it says.
pub(super) fn root(script: &str, args: &[String]) -> Result<String> {
    asked(Command::new("pkexec").args(["/bin/sh", "-c", script, "sh"]).args(args))
}
fn asked(c: &mut Command) -> Result<String> {
    let out = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).output()?;
    match out.status.code() {
        Some(0) => Ok(String::from_utf8_lossy(&out.stdout).into_owned()),
        // Nobody typed a password.
        Some(126) => Err(Error::new(t!("Отменено", "Cancelled", de: "Abgebrochen", es: "Cancelado", fr: "Annulé", pl: "Anulowano", ja: "キャンセルしました", zh: "已取消"))),
        Some(127) => Err(Error { text: super::bus::no_rights(), denied: true }),
        _ => {
            let text = String::from_utf8_lossy(&out.stderr).trim().to_string();
            if text.is_empty() {
                Err(gone())
            } else {
                Err(Error::new(text))
            }
        }
    }
}

/// Names of ranks with the `nice` they mean, the highest first.
pub fn ranks() -> [(&'static str, i32); 6] {
    [
        (t!("Реального времени", "Realtime", de: "Echtzeit", es: "Tiempo real", fr: "Temps réel", pl: "Czasu rzeczywistego", ja: "リアルタイム", zh: "实时"), -20),
        (t!("Высокий", "High", de: "Hoch", es: "Alta", fr: "Haute", pl: "Wysoki", ja: "高", zh: "高"), -10),
        (t!("Выше среднего", "Above normal", de: "Höher als normal", es: "Por encima de lo normal", fr: "Supérieure à la normale", pl: "Powyżej normalnego", ja: "通常以上", zh: "高于正常"), -5),
        (t!("Обычный", "Normal", de: "Normal", es: "Normal", fr: "Normale", pl: "Normalny", ja: "通常", zh: "正常"), 0),
        (t!("Ниже среднего", "Below normal", de: "Niedriger als normal", es: "Por debajo de lo normal", fr: "Inférieure à la normale", pl: "Poniżej normalnego", ja: "通常以下", zh: "低于正常"), 5),
        (t!("Низкий", "Low", de: "Niedrig", es: "Baja", fr: "Basse", pl: "Niski", ja: "低", zh: "低"), 19),
    ]
}
/// The name of the rank that is nearest.
pub fn rank(nice: i32) -> &'static str {
    ranks().into_iter().min_by_key(|r| (r.1 - nice).abs()).map_or("", |r| r.0)
}
/// The rank it has now.
pub fn nice(pid: u32) -> Option<i32> {
    // -1 is a rank as well as the sign for an error.
    unsafe {
        *libc::__errno_location() = 0;
        let n = libc::getpriority(libc::PRIO_PROCESS, pid);
        (*libc::__errno_location() == 0).then_some(n)
    }
}
pub fn set_nice(pid: u32, started: i64, nice: i32, admin: bool) -> Result<()> {
    if admin {
        return Deed::Nice(nice).one_by_root(pid, started);
    }
    Held::new(pid, started)?.each_thread(|t| unsafe { libc::setpriority(libc::PRIO_PROCESS, t as libc::id_t, nice) })?;
    weigh(pid);
    Ok(())
}
/// Ranks count only among processes of one unit, and each app has a unit of its own: between two apps, the lowest rank and
/// the highest get the same. So the unit gets the weight that goes with the highest rank in it.
fn weigh(pid: u32) {
    let of = |pid: u32| unsafe { libc::getpriority(libc::PRIO_PROCESS, pid) };
    let Some((unit, group)) = unit(pid) else { return };
    let Some(nice) = pids(&group).into_iter().map(of).min() else { return };
    if let Err(e) = set_weight(&unit, nice) {
        eprintln!("{unit}: {e}");
    }
}
fn set_weight(unit: &str, nice: i32) -> Result<()> {
    let args = (unit, true, vec![("CPUWeight", weight(nice).to_variant())]).to_variant();
    super::services::manager(&super::bus::get(true)?).act(super::services::MANAGER, "SetUnitProperties", Some(&args)).map(|_| ())
}
/// Gives the app of a process the weight that goes with a rank, and leaves the ranks in it alone. Nobody may raise a rank
/// without a password, but everybody may say which of their apps goes first.
pub(crate) fn favour(pid: u32, started: i64, nice: i32) -> Result<()> {
    let _held = Held::new(pid, started)?;
    set_weight(&unit(pid).ok_or_else(refused)?.0, nice)
}
/// Whether its app has that weight.
pub(crate) fn favoured(pid: u32, nice: i32) -> bool {
    let now = unit(pid).and_then(|(_, group)| std::fs::read_to_string(group.join("cpu.weight")).ok()).and_then(|t| t.trim().parse::<u64>().ok());
    now == Some(if nice == 0 { 100 } else { weight(nice) })
}
fn unit(pid: u32) -> Option<(String, PathBuf)> {
    let (unit, group) = unit_of(&std::fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()?)?;
    Some((unit, PathBuf::from(format!("/sys/fs/cgroup{group}"))))
}
/// What the kernel makes of a rank, with 100 for the usual one. The largest number takes the setting back.
fn weight(nice: i32) -> u64 {
    if nice == 0 {
        u64::MAX
    } else {
        (100.0 * 1.25f64.powi(-nice)).round().clamp(1.0, 10_000.0) as u64
    }
}
/// The unit of an app in the session, and its group, from what the kernel says about a process.
fn unit_of(cgroup: &str) -> Option<(String, String)> {
    let path = cgroup.lines().find_map(|l| l.strip_prefix("0::"))?;
    let (manager, inside) = path.split_once("/app.slice/")?;
    manager.contains("/user@").then_some(())?;
    let mut group = format!("{manager}/app.slice");
    for part in inside.split('/') {
        group = format!("{group}/{part}");
        if part.ends_with(".scope") || part.ends_with(".service") {
            return Some((part.into(), group));
        }
    }
    None
}
/// All processes of a group and of those in it.
fn pids(group: &Path) -> Vec<u32> {
    let mut out: Vec<u32> = std::fs::read_to_string(group.join("cgroup.procs")).unwrap_or_default().lines().filter_map(|l| l.parse().ok()).collect();
    for e in std::fs::read_dir(group).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())) {
        out.extend(pids(&e.path()));
    }
    out
}

/// The cores it may run on.
pub fn cores(pid: u32) -> Vec<usize> {
    let mut set: libc::cpu_set_t = unsafe { std::mem::zeroed() };
    if unsafe { libc::sched_getaffinity(pid as libc::pid_t, size_of::<libc::cpu_set_t>(), &mut set) } != 0 {
        return vec![];
    }
    (0..libc::CPU_SETSIZE as usize).filter(|c| unsafe { libc::CPU_ISSET(*c, &set) }).collect()
}
pub fn set_cores(pid: u32, started: i64, cores: &[usize]) -> Result<()> {
    let mut set: libc::cpu_set_t = unsafe { std::mem::zeroed() };
    let usable = cores.iter().filter(|c| **c < libc::CPU_SETSIZE as usize);
    usable.for_each(|c| unsafe { libc::CPU_SET(*c, &mut set) });
    if unsafe { libc::CPU_COUNT(&set) } == 0 {
        return Err(Error::new(
            t!("Нужно хотя бы одно ядро", "At least one core is needed", de: "Mindestens ein Kern ist nötig", es: "Se necesita al menos un núcleo", fr: "Il faut au moins un cœur", pl: "Potrzebny jest co najmniej jeden rdzeń", ja: "少なくとも 1 つのコアが必要です", zh: "至少需要一个核心"),
        ));
    }
    Held::new(pid, started)?.each_thread(|t| unsafe { libc::sched_setaffinity(t, size_of::<libc::cpu_set_t>(), &set) })
}

/// Runs a command as from a terminal, or opens what it names.
pub fn run(command: &str, admin: bool) -> Result<()> {
    launch(&words(command)?, admin)
}
/// What is to be started for what somebody typed.
fn words(command: &str) -> Result<Vec<String>> {
    let command = command.trim();
    let v = |w: &[&str]| Ok(w.iter().map(|s| s.to_string()).collect());
    if command.is_empty() {
        return Err(Error::new(
            t!("Введите команду", "Type a command", de: "Gib einen Befehl ein", es: "Escribe un comando", fr: "Saisissez une commande", pl: "Wpisz polecenie", ja: "コマンドを入力してください", zh: "请输入命令"),
        ));
    }
    // All of it can be a name with spaces.
    let whole = home(command);
    if whole.is_absolute() && whole.exists() {
        return opened(&whole);
    }
    let parts: Vec<String> = glib::shell_parse_argv(command).unwrap_or_default().iter().map(|w| w.to_string_lossy().into_owned()).collect();
    if let [one] = &parts[..] {
        let file = home(one);
        if file.is_absolute() && file.exists() {
            return opened(&file);
        }
        if let Some((kind, _)) = one.split_once(':').filter(|(k, _)| k.len() > 1 && k.bytes().all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b))) {
            return match gio::AppInfo::default_for_uri_scheme(kind) {
                Some(_) => v(&["gio", "open", one]),
                None => Err(unknown(one)),
            };
        }
    }
    // Pipes, variables and the like are for a shell.
    if parts.is_empty() || command.contains(['|', '&', ';', '<', '>', '(', ')', '$', '`', '*', '?', '~', '\n']) || parts[0].contains('=') {
        return v(&["sh", "-c", command]);
    }
    let Some(program) = glib::find_program_in_path(&parts[0]) else { return Err(unknown(&parts[0])) };
    let mut all = vec![program.to_string_lossy().into_owned()];
    all.extend_from_slice(&parts[1..]);
    // One that lives in a terminal needs one around it.
    let texts = gio::AppInfo::all().iter().filter(|a| a.executable().is_some_and(|e| e.file_name() == program.file_name())).filter_map(|a| a.id()).any(|id| {
        let k = glib::KeyFile::new();
        k.load_from_data_dirs(Path::new("applications").join(id), glib::KeyFileFlags::NONE).is_ok() && k.boolean("Desktop Entry", "Terminal").unwrap_or(false)
    });
    if texts && glib::find_program_in_path("xdg-terminal-exec").is_some() {
        all.insert(0, "xdg-terminal-exec".into());
    }
    Ok(all)
}
fn home(s: &str) -> PathBuf {
    match s.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => glib::home_dir().join(rest.trim_start_matches('/')),
        _ => s.into(),
    }
}
fn opened(file: &Path) -> Result<Vec<String>> {
    let name = file.to_string_lossy().into_owned();
    Ok(if super::startup::runs(file) { vec![name] } else { vec!["gio".into(), "open".into(), name] })
}
fn unknown(what: &str) -> Error {
    Error::new(
        tf!("Не найдено: {}", "Not found: {}", de: "Nicht gefunden: {}", es: "No se encuentra: {}", fr: "Introuvable : {}", pl: "Nie znaleziono: {}", ja: "見つかりません: {}", zh: "找不到：{}", what),
    )
}
/// What a program has to know to have a window, and on the screen that we are on.
const WINDOWS: [&str; 7] = ["DISPLAY", "WAYLAND_DISPLAY", "XAUTHORITY", "XDG_RUNTIME_DIR", "XDG_CURRENT_DESKTOP", "DBUS_SESSION_BUS_ADDRESS", "LANG"];
/// On its own in the session: it stays when we go, and its load is not ours.
fn launch(argv: &[String], admin: bool) -> Result<()> {
    let name: String = Path::new(&argv[0]).file_name().unwrap_or_default().to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    let unit = format!("--unit=app-smooth-{name}-{:x}", glib::real_time());
    // It is there for as long as any of its processes is, for many go to the background.
    let mut c = if admin { Command::new("pkexec") } else { Command::new("systemd-run") };
    if admin {
        c.arg("systemd-run");
    } else {
        c.args(["--user", "--slice=app.slice", "--setenv=PATH"]);
    }
    c.args(WINDOWS.iter().filter_map(|k| Some(format!("--setenv={k}={}", std::env::var(k).ok()?))));
    c.args(["--quiet", "--collect", "--property=ExitType=cgroup", &unit, &format!("--description={name}")]);
    c.arg(format!("--working-directory={}", if admin { PathBuf::from("/root") } else { glib::home_dir() }.display()));
    // `$` and `%` have a meaning for systemd too.
    c.args(["--expand-environment=no", "--"]).args(argv);
    asked(&mut c).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::super::services::tests::Waits;
    use super::*;

    struct Child(std::process::Child);
    impl Child {
        fn new() -> Child {
            Child(Command::new("sleep").arg("600").spawn().unwrap())
        }
        fn pid(&self) -> u32 {
            self.0.id()
        }
        fn state(&self) -> char {
            std::fs::read_to_string(format!("/proc/{}/stat", self.pid())).unwrap().rsplit(") ").next().unwrap().chars().next().unwrap()
        }
        fn becomes(&self, c: char) -> bool {
            (0..100).any(|_| {
                std::thread::sleep(std::time::Duration::from_millis(10));
                self.state() == c
            })
        }
    }
    impl Drop for Child {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[test]
    fn what_the_kernel_writes_is_read_with_any_name() {
        let s = Stat::parse("77 (a) b (c) S 5 77 77 0 -1 4194560 1 2 3 4 5 6 7 8 20 0 1 0 987654 100 1").unwrap();
        assert_eq!((s.name.as_str(), s.parent, s.started), ("a) b (c", 5, 987654));
        let now = glib::real_time() / 1_000_000;
        assert!((started(std::process::id()).unwrap() - now).abs() < 120);
    }
    #[test]
    fn a_process_stops_goes_on_and_ends() {
        let mut c = Child::new();
        let at = started(c.pid()).unwrap();
        for (s, state) in [(Signal::Stop, 'T'), (Signal::Go, 'S'), (Signal::End, 'Z')] {
            signal(c.pid(), at, s, false).unwrap();
            assert!(c.becomes(state), "{s:?}");
        }
        c.0.wait().unwrap();
        assert_eq!(signal(c.pid(), at, Signal::Kill, false), Err(gone()));
    }
    #[test]
    fn a_process_that_is_stopped_hears_that_it_is_to_end() {
        let c = Child::new();
        let at = started(c.pid()).unwrap();
        signal(c.pid(), at, Signal::Stop, false).unwrap();
        assert!(c.becomes('T'));
        signal(c.pid(), at, Signal::End, false).unwrap();
        assert!(c.becomes('Z'));
        // The same for an administrator.
        let c = Child::new();
        signal(c.pid(), started(c.pid()).unwrap(), Signal::Stop, false).unwrap();
        assert_eq!(by_hand(Deed::Signal(Signal::End), &[(&c, 0)]), [c.pid()]);
        assert!(c.becomes('Z'));
    }
    #[test]
    fn another_process_with_the_same_number_is_left_alone() {
        let c = Child::new();
        let at = started(c.pid()).unwrap();
        assert_eq!(signal(c.pid(), at - 60, Signal::Kill, false), Err(gone()));
        assert_eq!(set_nice(c.pid(), at + 60, 5, false), Err(gone()));
        assert_eq!(set_cores(c.pid(), 0, &[0]), Err(gone()));
        assert!(c.becomes('S'));
        // The same for an administrator: the script looks again after the password.
        assert!(by_hand(Deed::Signal(Signal::End), &[(&c, 1)]).is_empty() && c.state() == 'S');
        assert!(!by_hand(Deed::Signal(Signal::End), &[(&c, 0)]).is_empty() && c.becomes('Z'));
    }
    /// What the shell of an administrator does, without one: to all of these, with so many ticks added.
    fn by_hand(d: Deed, all: &[(&Child, u64)]) -> Vec<u32> {
        let args = all.iter().flat_map(|(c, more)| [c.pid().to_string(), (Stat::of(c.pid()).unwrap().started + more).to_string()]);
        let out = Command::new("sh").args(["-c", &d.script(), "sh"]).args(args).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap().lines().map(|l| l.parse().unwrap()).collect()
    }
    #[test]
    fn one_password_does_for_all_of_them() {
        let (a, b, c) = (Child::new(), Child::new(), Child::new());
        // The one in the middle is another process by now, and the last one still gets its turn.
        assert_eq!(by_hand(Deed::Nice(7), &[(&a, 0), (&b, 1), (&c, 0)]), [a.pid(), c.pid()]);
        assert_eq!([&a, &b, &c].map(|c| nice(c.pid())), [Some(7), Some(0), Some(7)]);
        assert_eq!(by_hand(Deed::Cores(vec![0]), &[(&a, 0), (&b, 0)]), [a.pid(), b.pid()]);
        assert_eq!(by_hand(Deed::Signal(Signal::Kill), &[(&a, 0), (&b, 1), (&c, 0)]), [a.pid(), c.pid()]);
        assert!(a.becomes('Z') && c.becomes('Z') && b.state() == 'S');
    }
    #[test]
    fn a_clock_that_is_set_ends_no_process() {
        let c = Child::new();
        let at = started(c.pid()).unwrap();
        // The network has come, and with it the right time.
        crate::data::set_clock(3600);
        signal(c.pid(), at, Signal::Stop, false).unwrap();
        assert!(c.becomes('T'));
    }
    #[test]
    fn what_holds_up_the_session_is_protected() {
        for pid in [0, 1, 2, std::process::id()] {
            assert_eq!(signal(pid, started(pid).unwrap_or(0), Signal::Kill, false), Err(refused()), "{pid}");
        }
        assert!(vital("gnome-shell") && vital("Systemd") && !vital("firefox") && !vital("bash"));
        // The one that runs all apps of this user.
        let manager = Command::new("systemctl").args(["show", "--value", "-p", "MainPID", &format!("user@{}.service", unsafe { libc::getuid() })]).output();
        if let Some(pid) = manager.ok().and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse().ok()).filter(|p| *p > 0) {
            assert!(protected(pid));
        }
    }
    #[test]
    fn a_process_of_somebody_else_needs_an_administrator() {
        let of_root = std::fs::read_dir("/proc").unwrap().flatten().filter_map(|e| e.file_name().to_str()?.parse().ok()).find(|p| {
            use std::os::unix::fs::MetadataExt;
            std::fs::metadata(format!("/proc/{p}")).is_ok_and(|m| m.uid() == 0) && !protected(*p)
        });
        let Some(pid) = of_root.filter(|_| unsafe { libc::getuid() } != 0) else { return };
        // Going on changes nothing for one that is not stopped, even if it worked.
        let e = signal(pid, started(pid).unwrap(), Signal::Go, false).unwrap_err();
        assert!(e.denied, "{e:?}");
    }
    #[test]
    fn ranks_and_cores_are_those_of_all_threads() {
        // With four threads beside the first.
        let Ok(python) = Command::new("python3").args(["-c", "import threading, time\nfor _ in range(4): threading.Thread(target=time.sleep, args=(600,)).start()"]).spawn() else { return };
        let c = Child(python);
        let threads = || -> Vec<u32> { std::fs::read_dir(format!("/proc/{}/task", c.pid())).unwrap().flatten().map(|e| e.file_name().to_str().unwrap().parse().unwrap()).collect() };
        while threads().len() < 5 {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let at = started(c.pid()).unwrap();
        set_nice(c.pid(), at, 5, false).unwrap();
        assert!(threads().iter().all(|t| unsafe { libc::getpriority(libc::PRIO_PROCESS, *t) } == 5));
        let all = cores(c.pid());
        assert!(!all.is_empty());
        set_cores(c.pid(), at, &all[..1]).unwrap();
        assert!(threads().iter().all(|t| cores(*t) == all[..1]));
        assert!(!set_cores(c.pid(), at, &[]).unwrap_err().denied);
        // Higher than it was is for an administrator, unless the limits of this user say otherwise.
        let mut limit: libc::rlimit = unsafe { std::mem::zeroed() };
        unsafe { libc::getrlimit(libc::RLIMIT_NICE, &mut limit) };
        if limit.rlim_cur == 0 && unsafe { libc::getuid() } != 0 {
            assert!(set_nice(c.pid(), at, -5, false).unwrap_err().denied);
        }
        assert_eq!((rank(0), rank(7), rank(19), rank(-20)), ("Normal", "Below normal", "Low", "Realtime"));
    }
    #[test]
    fn an_app_weighs_as_much_as_its_highest_rank() {
        assert_eq!((weight(0), weight(19), weight(5), weight(-5), weight(-10), weight(-20)), (u64::MAX, 1, 33, 305, 931, 8674));
        let g = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-x.slice/app-x-1.scope/deeper\n";
        let root = "/user.slice/user-1000.slice/user@1000.service/app.slice/app-x.slice/app-x-1.scope";
        assert_eq!(unit_of(g), Some(("app-x-1.scope".into(), root.into())));
        assert_eq!(unit_of("0::/system.slice/ssh.service\n"), None);

        let Some(w) = Waits::start("weight") else { return eprintln!("no systemd here") };
        let now = || {
            let out = Command::new("systemctl").args(["--user", "show", "--value", "-p", "CPUWeight", &w.0]).output().unwrap();
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };
        let pid = w.pid();
        // Linux leaves the rank of a program alone if that may do something we may not. On some servers the session gives its
        // programs such a right, and the tests run outside of it.
        let rights = |p: u32| {
            let all = std::fs::read_to_string(format!("/proc/{p}/status")).unwrap();
            u64::from_str_radix(all.lines().find_map(|l| l.strip_prefix("CapPrm:")).unwrap().trim(), 16).unwrap()
        };
        let (its, ours) = (rights(pid), rights(std::process::id()));
        if its & !ours != 0 {
            assert!(set_nice(pid, started(pid).unwrap(), 0, false).unwrap_err().denied);
            return eprintln!("the programs of this session may do more than we");
        }
        let set = |to: i32| set_nice(pid, started(pid).unwrap(), to, false).unwrap_or_else(|e| panic!("{e:?}, rank {:?}, rights {its:x} {ours:x}", nice(pid)));
        set(0);
        assert_eq!(now(), "[not set]");
        set(19);
        assert_eq!(now(), "1");
    }
    #[test]
    fn one_that_does_not_listen_is_ended_all_the_same() {
        let mut c = Child(Command::new("sh").args(["-c", "trap '' TERM; while :; do sleep 0.05; done"]).spawn().unwrap());
        std::thread::sleep(std::time::Duration::from_millis(100));
        // Nobody asks how it ended before we do, so it stays as a `Z`.
        end_or_kill(c.pid(), started(c.pid()).unwrap(), 150).unwrap();
        assert!(c.becomes('Z') && !c.0.wait().unwrap().success());
    }
    #[test]
    fn a_line_is_a_command_a_file_or_an_address() {
        let of = |s: &str| words(s).map(|w| w.join("|")).map_err(|e| e.text);
        assert_eq!(of("sleep '1 2' 3").unwrap(), format!("{}|1 2|3", glib::find_program_in_path("sleep").unwrap().display()));
        assert_eq!(of("echo $HOME | cat").unwrap(), "sh|-c|echo $HOME | cat");
        assert_eq!(of("A=1 sleep 2").unwrap(), "sh|-c|A=1 sleep 2");
        assert_eq!(of("no-such-program-here -v").unwrap_err(), "Not found: no-such-program-here");
        assert_eq!(of("/bin/sh").unwrap(), "/bin/sh");
        assert_eq!(of("/etc").unwrap(), "gio|open|/etc");
        assert!(of(" ").is_err());
        let f = std::env::temp_dir().join(format!("sdu run {}.txt", std::process::id()));
        std::fs::write(&f, "").unwrap();
        assert_eq!(of(f.to_str().unwrap()).unwrap(), format!("gio|open|{}", f.display()));
        std::fs::remove_file(f).unwrap();
    }
    #[test]
    fn what_is_run_is_no_child_of_ours() {
        // Shows that there is a systemd that can do it.
        if Waits::start("run").is_none() {
            return eprintln!("no systemd here");
        }
        let f = std::env::temp_dir().join(format!("sdu-run-{}", std::process::id()));
        run(&format!("echo $PPID '%n' > {0}.new; mv {0}.new {0}", f.display()), false).unwrap();
        let text = (0..200).find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(10));
            std::fs::read_to_string(&f).ok()
        });
        let _ = std::fs::remove_file(&f);
        let text = text.expect("it ran");
        let (parent, rest) = text.trim().split_once(' ').unwrap();
        assert!(parent != std::process::id().to_string() && rest == "%n", "{text}");
    }
    #[test]
    #[ignore = "asks for the password of an administrator five times"]
    fn an_administrator_may_do_more() {
        let Some(w) = Waits::start("admin") else { return eprintln!("no systemd here") };
        let (pid, at) = (w.pid(), started(w.pid()).unwrap());
        assert!(set_nice(pid, at, -5, false).is_err_and(|e| e.denied));
        set_nice(pid, at, -5, true).unwrap();
        assert_eq!(nice(pid), Some(-5));
        let letter = || std::fs::read_to_string(format!("/proc/{pid}/stat")).ok().and_then(|t| t.rsplit_once(") ")?.1.chars().next());
        signal(pid, at, Signal::Stop, true).unwrap();
        assert_eq!(letter(), Some('T'));
        signal(pid, at, Signal::Go, true).unwrap();
        assert_ne!(letter(), Some('T'));
        signal(pid, at, Signal::End, true).unwrap();
        let file = std::env::temp_dir().join(format!("sdu-admin-{pid}"));
        run(&format!("sh -c 'id -u > {}'", file.display()), true).unwrap();
        let said = (0..100).find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(20));
            std::fs::read_to_string(&file).ok().filter(|t| !t.is_empty())
        });
        assert_eq!(said.as_deref(), Some("0\n"));
        assert_ne!(started(pid), Some(at), "it has ended");
        // In a folder for everybody, but it belongs to the administrator.
        root("rm -- \"$1\"", &[file.display().to_string()]).unwrap();
    }
}
