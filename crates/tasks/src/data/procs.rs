//! Processes, from `/proc`. What is asked each time is one file that stays open; the rest is looked at when a process is
//! new, when it has become another program, and now and then.
use super::apps::{self, Apps};
use super::file::Kept;
use super::{Proc, State};
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// Seconds over which the load is averaged, as in the original.
const AVERAGE: f64 = 15.0;
/// Readings between two looks at who a process is.
const LOOK: u64 = 120;
/// Counting the memory exactly may take one part in so many of a core.
const EXACT: u32 = 500;

pub struct Reader {
    all: HashMap<u32, One>,
    users: HashMap<u32, String>,
    apps: Apps,
    /// Says which number was given out last. As long as that stays, nothing has started.
    load: Option<Kept>,
    last: u32,
    /// When all numbers were listed, in the time of `clock`.
    listed: f64,
    hz: f64,
    page: u64,
    cores: f64,
    number: u64,
    /// Seconds since the first reading.
    clock: f64,
    /// Nothing is counted exactly before this.
    rest: Instant,
}
/// One process, and what is needed to compare it with the next reading.
struct One {
    p: Proc,
    stat: Kept,
    statm: Option<Kept>,
    io: Option<Kept>,
    kernel: bool,
    comm: Vec<u8>,
    /// Of work until `at`, which is a time of `clock`.
    ticks: u64,
    at: f64,
    /// Readings without any work.
    idle: u32,
    /// Pages in memory, and how many of them others can have too.
    rss: u64,
    shared: u64,
    /// What its part of the common pages adds to those that are its own, once that was counted.
    extra: Option<u64>,
    exact: Option<Instant>,
    /// Bytes until then.
    moved: Option<(u64, f64)>,
    /// What children that have ended did. The kernel adds it to their parent, and it has been shown already.
    before: u64,
    /// It is one of ours, so the kernel tells more.
    allowed: bool,
    seen: u64,
    /// Of its command line and its group, to see whether they have changed.
    same: u64,
}
/// What is the same for all of them in one reading.
struct Round<'a> {
    users: &'a mut HashMap<u32, String>,
    apps: &'a Apps,
    hz: f64,
    page: u64,
    cores: f64,
    number: u64,
    clock: f64,
    secs: f64,
    first: bool,
    /// Also those that sleep.
    all: bool,
}

/// What `/proc/PID/stat` says.
#[derive(Debug, PartialEq)]
struct Stat<'a> {
    comm: &'a [u8],
    state: State,
    ppid: u32,
    kernel: bool,
    ticks: u64,
    nice: i32,
    threads: u32,
    born: u64,
    virt: u64,
    rss: u64,
}
fn stat(b: &[u8]) -> Option<Stat<'_>> {
    // A name can have spaces and brackets itself.
    let (open, close) = (b.iter().position(|c| *c == b'(')?, b.iter().rposition(|c| *c == b')')?);
    let mut it = b.get(close + 2..)?.split(|c| *c == b' ');
    let state = match it.next()? {
        b"R" => State::Running,
        b"D" => State::Blocked,
        b"T" | b"t" => State::Stopped,
        b"Z" | b"X" => State::Zombie,
        _ => State::Sleeping,
    };
    let mut n = [0i64; 21];
    for to in &mut n {
        *to = int(it.next()?);
    }
    Some(Stat {
        comm: &b[open + 1..close],
        state,
        ppid: n[0] as u32,
        kernel: n[5] & 0x0020_0000 != 0,
        ticks: (n[10] + n[11]) as u64,
        nice: n[15] as i32,
        threads: n[16] as u32,
        born: n[18] as u64,
        virt: n[19] as u64,
        rss: n[20].max(0) as u64,
    })
}
fn int(b: &[u8]) -> i64 {
    let (minus, digits) = match b.split_first() {
        Some((b'-', rest)) => (true, rest),
        _ => (false, b),
    };
    let n = digits.iter().take_while(|c| c.is_ascii_digit()).fold(0i64, |n, c| n.wrapping_mul(10).wrapping_add((c - b'0') as i64));
    if minus {
        -n
    } else {
        n
    }
}

impl Reader {
    pub fn new(cores: u32) -> Reader {
        room();
        let conf = |n| unsafe { libc::sysconf(n) }.max(1);
        Reader {
            all: HashMap::new(),
            users: HashMap::new(),
            apps: Apps::default(),
            load: Kept::open("/proc/loadavg"),
            last: 0,
            listed: 0.0,
            hz: conf(libc::_SC_CLK_TCK) as f64,
            page: conf(libc::_SC_PAGESIZE) as u64,
            cores: cores.max(1) as f64,
            number: 0,
            clock: 0.0,
            rest: Instant::now(),
        }
    }
    /// In the order of their numbers. `every_one`: also those that have been asleep for long.
    pub fn read(&mut self, buf: &mut Vec<u8>, secs: f64, resting: bool, every_one: bool) -> Vec<Proc> {
        self.number += 1;
        self.clock += secs;
        let first = self.number == 1;
        if first || self.number.is_multiple_of(30) {
            self.apps.refresh();
        }
        let last = self.load.as_ref().and_then(|k| k.text()?.rsplit(' ').next()?.parse().ok()).unwrap_or(0);
        let Reader { all, users, apps, hz, page, cores, number, clock, .. } = self;
        let mut round = Round { users, apps, hz: *hz, page: *page, cores: *cores, number: *number, clock: *clock, secs, first, all: every_one };
        let mut gone: Vec<u32> = all.iter_mut().filter_map(|(pid, o)| (!o.read(buf, &mut round)).then_some(*pid)).collect();
        // Listing them takes the kernel longer than one would think: with very many every other second is enough.
        if last != self.last && (every_one || all.len() < 700 || round.clock - self.listed > 1.9) || !gone.is_empty() && every_one || last == 0 {
            (self.last, self.listed) = (last, round.clock);
            let there: HashSet<u32> = pids().into_iter().collect();
            gone.extend(all.keys().filter(|pid| !there.contains(pid)));
            for pid in there {
                if let Entry::Vacant(free) = all.entry(pid) {
                    if let Some(mut o) = One::new(pid) {
                        if o.read(buf, &mut round) {
                            free.insert(o);
                        }
                    }
                }
            }
        }
        let ended: HashMap<u32, One> = gone.iter().filter_map(|pid| all.remove_entry(pid)).collect();
        self.bury(&ended);
        if !resting && !first {
            self.exact(buf);
        }
        let mut all: Vec<Proc> = self.all.values().map(|o| o.p.clone()).collect();
        all.sort_unstable_by_key(|p| p.pid);
        inherit(&mut all);
        all
    }
    fn bury(&mut self, ended: &HashMap<u32, One>) {
        for o in ended.values() {
            let Some((done, _)) = o.moved.filter(|m| m.0 > 0) else { continue };
            let mut up = o.p.ppid;
            while let Some(next) = ended.get(&up).filter(|n| n.p.ppid != up) {
                up = next.p.ppid;
            }
            if let Some(parent) = self.all.get_mut(&up) {
                parent.before += done;
            }
        }
    }
    /// Common pages are shared out among those that have them. The kernel needs up to 20 ms to count them for a big program,
    /// so it is done for one after the other, with long breaks; until it is their turn again they keep what was added the
    /// last time. The small ones go first: there it matters most, and they take no time.
    fn exact(&mut self, buf: &mut Vec<u8>) {
        if Instant::now() < self.rest {
            return;
        }
        let from = Instant::now();
        let waits = |o: &&One| o.allowed && o.rss > 0 && o.exact.is_none_or(|t| from - t > Duration::from_secs(60));
        let mut next: Vec<(Option<Instant>, u64, u32)> = self.all.values().filter(waits).map(|o| (o.exact, o.rss, o.p.pid)).collect();
        next.sort_unstable();
        for (_, _, pid) in next {
            let Some(o) = self.all.get_mut(&pid) else { continue };
            o.exact = Some(from);
            let Some(k) = Kept::open(format!("/proc/{pid}/smaps_rollup")) else { continue };
            if let Some((pss, own)) = rollup(k.once(buf)) {
                o.extra = Some(pss.saturating_sub(own));
            }
            if from.elapsed() > Duration::from_micros(500) {
                break;
            }
        }
        self.rest = Instant::now() + from.elapsed() * EXACT;
    }
}

impl One {
    fn new(pid: u32) -> Option<One> {
        let stat = Kept::open(format!("/proc/{pid}/stat"))?;
        let p = Proc { pid, ..Default::default() };
        Some(One {
            p,
            stat,
            statm: None,
            io: None,
            kernel: false,
            comm: vec![],
            ticks: 0,
            at: 0.0,
            idle: 0,
            rss: 0,
            shared: 0,
            extra: None,
            exact: None,
            moved: None,
            before: 0,
            allowed: false,
            seen: 0,
            same: 0,
        })
    }
    /// False when it is gone.
    fn read(&mut self, buf: &mut Vec<u8>, r: &mut Round) -> bool {
        let ema = (1.0 - (-r.secs / AVERAGE).exp()) as f32;
        // Nearly all do nothing, for hours. Those that have slept for a while are not asked every time; what they did
        // since the last time is not lost.
        let pause = match self.idle {
            0..=3 => 1,
            _ if self.kernel => 4,
            4..=10 => 1,
            11..=40 => 2,
            _ => 4,
        };
        if !r.all && !(r.number + self.p.pid as u64).is_multiple_of(pause) {
            self.p.avg -= ema * self.p.avg;
            return true;
        }
        let Some(s) = stat(self.stat.once(buf)) else { return false };
        let new = self.seen == 0;
        if new {
            self.kernel = s.kernel;
            self.p.started = boot() + (s.born as f64 / r.hz) as i64;
            self.at = r.clock - r.secs;
            // What it did before the first reading is not what it does now.
            self.ticks = if r.first { s.ticks } else { 0 };
        }
        let other = self.comm != s.comm;
        if other {
            self.comm = s.comm.to_vec();
        }
        let (worked, secs) = (s.ticks.saturating_sub(self.ticks), r.clock - self.at);
        self.idle = if worked > 0 { 0 } else { self.idle + 1 };
        self.p.cpu = if secs > 0.0 { ((worked as f64 / r.hz / secs / r.cores * 100.0) as f32).min(100.0) } else { 0.0 };
        self.p.avg = if self.seen < 2 { self.p.cpu } else { self.p.avg + ema * (self.p.cpu - self.p.avg) };
        (self.ticks, self.at) = (s.ticks, r.clock);
        self.seen += 1;
        (self.p.state, self.p.ppid, self.p.nice, self.p.threads, self.p.virt) = (s.state, s.ppid, s.nice, s.threads, s.virt);
        let rss = s.rss;
        let pid = self.p.pid;
        if self.kernel {
            if other {
                self.p.name = String::from_utf8_lossy(&self.comm).into_owned();
                self.p.user = r.users.entry(0).or_insert_with(|| user(0)).clone();
                self.p.vital = true;
            }
            return true;
        }
        if rss != self.rss {
            self.rss = rss;
            let k = self.statm.take().or_else(|| Kept::open(format!("/proc/{pid}/statm")));
            self.shared = k.as_ref().and_then(|k| shared(k.once(buf))).unwrap_or(0);
            self.statm = k;
        }
        let common = self.shared * r.page;
        // The kernel counts for each processor and adds that up later, so that small ones seem to have nothing.
        self.p.mem = (self.rss.saturating_sub(self.shared) * r.page + self.extra.unwrap_or(0).min(common)).max(self.rss.min(32) * r.page);
        // Who starts a program is for a moment that program itself, and a browser moves into a group of its own later.
        if other || self.seen == 2 || self.seen == 5 || (r.number + pid as u64).is_multiple_of(LOOK) {
            self.look(buf, r.users, r.apps, other);
        }
        // Who did not run did not read or write either. Work is counted in hundredths of a second, and writing takes less.
        if self.idle <= 10 || self.moved.is_none() {
            self.disk(buf, r.clock);
        } else if self.p.disk.is_some() {
            self.p.disk = Some(0.0);
        }
        true
    }
    /// Who it is.
    fn look(&mut self, buf: &mut Vec<u8>, users: &mut HashMap<u32, String>, apps: &Apps, other: bool) {
        let pid = self.p.pid;
        let mut get = |name: &str| Kept::open(format!("/proc/{pid}/{name}")).map(|k| String::from_utf8_lossy(k.all(buf)).into_owned()).unwrap_or_default();
        let (line, group) = (get("cmdline"), get("cgroup"));
        let same = {
            use std::hash::{DefaultHasher, Hash, Hasher};
            let mut h = DefaultHasher::new();
            (&line, &group).hash(&mut h);
            h.finish()
        };
        if std::mem::replace(&mut self.same, same) == same && !other {
            return;
        }
        self.p.uid = get("status").lines().find_map(|l| l.strip_prefix("Uid:")?.split_whitespace().nth(1)?.parse().ok()).unwrap_or(0);
        self.p.user = users.entry(self.p.uid).or_insert_with(|| user(self.p.uid)).clone();
        let words: Vec<String> = line.split('\0').map(String::from).collect();
        let words = &words[..words.iter().rposition(|w| !w.is_empty()).map_or(0, |n| n + 1)];
        self.p.exe = std::fs::read_link(format!("/proc/{pid}/exe")).ok();
        self.p.name = name(&String::from_utf8_lossy(&self.comm), self.p.exe.as_deref(), words);
        self.p.cmd = words.join(" ");
        self.p.vital = vital(pid, &self.p.name);
        let place = apps::place(&group);
        // What runs inside of an AppImage says nothing; the file of the image does.
        let image = self.p.exe.as_ref().is_some_and(|e| e.starts_with("/tmp/.mount_")).then(|| get("environ").split('\0').find_map(|v| v.strip_prefix("APPIMAGE=").map(PathBuf::from))).flatten();
        let app = if pid == 1 { None } else { apps.find(&place, image.as_deref().or(self.p.exe.as_deref()), words) };
        self.p.shown = app.as_ref().is_some_and(|a| a.shown);
        self.p.guest = app.as_ref().is_some_and(|a| a.guest);
        self.p.icon = app.as_ref().and_then(|a| a.icon.clone());
        self.p.app_name = app.as_ref().map(|a| a.name.clone()).filter(|n| !n.is_empty());
        self.p.app = app.map(|a| a.id);
        self.p.boxed = place.boxed.or(image.map(|_| "AppImage"));
        self.p.unit = place.unit;
    }
    fn disk(&mut self, buf: &mut Vec<u8>, clock: f64) {
        let k = if self.moved.is_some() { self.io.take() } else { Kept::open(format!("/proc/{}/io", self.p.pid)) };
        let now = k.as_ref().and_then(|k| moved(k.once(buf)));
        self.io = k;
        self.allowed = now.is_some();
        let before = std::mem::take(&mut self.before);
        self.p.disk = now.map(|now| {
            let Some((was, at)) = self.moved.replace((now, clock)) else { return 0.0 };
            let new = now.saturating_sub(was);
            if clock > at {
                new.checked_sub(before).unwrap_or(new) as f64 / (clock - at)
            } else {
                0.0
            }
        });
        if now.is_none() {
            // Asking once more changes nothing.
            self.moved = Some((0, clock));
        }
    }
}

/// What an app starts belongs to it as well, as long as it stays in the same group. That goes also for an app that another
/// one has opened: the group would give what it starts to the other one.
fn inherit(all: &mut [Proc]) {
    for i in 0..all.len() {
        let has = all[i].app.is_some();
        if all[i].guest || all[i].unit.is_none() {
            continue;
        }
        let mut at = i;
        for _ in 0..8 {
            let Ok(up) = all.binary_search_by_key(&all[at].ppid, |p| p.pid) else { break };
            if up == at || all[up].unit != all[i].unit {
                break;
            }
            let from = &all[up];
            if from.guest || !has && from.app.is_some() {
                let from = from.clone();
                (all[i].app, all[i].app_name, all[i].icon, all[i].shown) = (from.app, from.app_name, from.icon, from.shown);
                break;
            }
            at = up;
        }
    }
}

/// Each process keeps a file open here, which can be more than the usual 1024.
fn room() {
    let mut r = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    unsafe {
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut r) == 0 && r.rlim_cur < 16384 {
            r.rlim_cur = r.rlim_max.min(16384);
            libc::setrlimit(libc::RLIMIT_NOFILE, &r);
        }
    }
}
fn pids() -> Vec<u32> {
    std::fs::read_dir("/proc").into_iter().flatten().flatten().filter_map(|e| e.file_name().to_str()?.parse().ok()).collect()
}
/// When the computer started, in seconds since 1970. The clock can be set while it runs, so it is asked for once.
fn boot() -> i64 {
    static AT: OnceLock<i64> = OnceLock::new();
    *AT.get_or_init(btime)
}
fn btime() -> i64 {
    let at = super::file::text("/proc/stat").and_then(|t| t.lines().find_map(|l| l.strip_prefix("btime ")?.trim().parse::<i64>().ok())).unwrap_or(0);
    #[cfg(test)]
    let at = at + SET.load(std::sync::atomic::Ordering::Relaxed);
    at
}
/// For tests: the clock of the computer is set by so many seconds.
#[cfg(test)]
static SET: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
#[cfg(test)]
pub(crate) fn set_clock(secs: i64) {
    boot();
    SET.store(secs, std::sync::atomic::Ordering::Relaxed);
}
/// `started` of the process that has this number now: what has to be the same before a process is ended.
pub fn started(pid: u32) -> Option<i64> {
    let b = std::fs::read(format!("/proc/{pid}/stat")).ok()?;
    Some(boot() + (stat(&b)?.born as f64 / unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as f64) as i64)
}
fn shared(statm: &[u8]) -> Option<u64> {
    statm.split(|c| *c == b' ').nth(2).map(|n| int(n) as u64)
}
/// What has reached a disk, read and written.
fn moved(io: &[u8]) -> Option<u64> {
    let t = std::str::from_utf8(io).ok()?;
    let get = |k: &str| t.lines().find_map(|l| l.strip_prefix(k)?.trim().parse::<u64>().ok());
    Some(get("read_bytes:")? + get("write_bytes:")?.saturating_sub(get("cancelled_write_bytes:").unwrap_or(0)))
}
/// The fair share of all memory, and the pages that no other file or process has.
fn rollup(b: &[u8]) -> Option<(u64, u64)> {
    let t = std::str::from_utf8(b).ok()?;
    let get = |k: &str| t.lines().find_map(|l| l.strip_prefix(k)?.trim().strip_suffix("kB")?.trim().parse::<u64>().ok());
    Some((get("Pss:")? * 1024, get("Anonymous:")? * 1024))
}
fn user(uid: u32) -> String {
    let mut buf = vec![0u8; 16 << 10];
    let mut p: libc::passwd = unsafe { std::mem::zeroed() };
    let mut found = std::ptr::null_mut();
    unsafe {
        if libc::getpwuid_r(uid, &mut p, buf.as_mut_ptr().cast(), buf.len(), &mut found) == 0 && !found.is_null() {
            return std::ffi::CStr::from_ptr(p.pw_name).to_string_lossy().into_owned();
        }
    }
    uid.to_string()
}

fn base(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}
/// What runs programs that are files of text: the name of those says more.
pub(super) fn runs_others(program: &str) -> bool {
    let stem = program.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.' || c == '-');
    matches!(
        stem,
        "python" | "perl" | "ruby" | "node" | "nodejs" | "bun" | "deno" | "gjs" | "gjs-console" | "bash" | "sh" | "dash" | "zsh" | "fish" | "java" | "mono" | "php" | "lua" | "electron" | "env"
    )
}
/// The kernel keeps 15 letters of a name, and a program can give itself another one: browsers call theirs `Web Content`.
/// So it is the file of the program, if that is not one that runs others or is called by its version.
fn name(comm: &str, exe: Option<&Path>, words: &[String]) -> String {
    let exe = exe.map(|e| e.to_string_lossy().trim_end_matches(" (deleted)").to_string()).unwrap_or_default();
    let exe = base(&exe);
    let first = words.first().map(|w| base(w.split(' ').next().unwrap_or(w)).trim_start_matches('-')).unwrap_or_default();
    let script = words.iter().skip(1).find(|w| !w.starts_with('-')).map(|w| base(w)).unwrap_or_default();
    let cut = comm.len() >= 15;
    if let Some(n) = [exe, first, script].into_iter().find(|n| !n.is_empty() && (*n == comm || cut && n.starts_with(comm))) {
        return n.to_string();
    }
    let real = exe.chars().any(|c| c.is_alphabetic()) && !runs_others(exe);
    if real {
        exe.to_string()
    } else {
        comm.to_string()
    }
}
/// Ending one of these ends the session or stops the computer.
fn vital(pid: u32, name: &str) -> bool {
    const ALL: [&str; 32] = [
        "systemd",
        "(sd-pam)",
        "init",
        "dbus-daemon",
        "dbus-broker",
        "dbus-broker-launch",
        "gnome-shell",
        "gnome-session-binary",
        "gnome-session-init-worker",
        "gnome-session-service",
        "gnome-session-ctl",
        "gdm",
        "gdm3",
        "gdm-session-worker",
        "gdm-wayland-session",
        "gdm-x-session",
        "Xwayland",
        "Xorg",
        "sddm",
        "sddm-helper",
        "lightdm",
        "kwin_wayland",
        "kwin_x11",
        "plasmashell",
        "ksmserver",
        "startplasma-wayland",
        "polkitd",
        "NetworkManager",
        "wpa_supplicant",
        "login",
        "accounts-daemon",
        "agetty",
    ];
    pid == 1 || ALL.contains(&name) || name.starts_with("systemd-")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_of_the_kernel() {
        let s = stat(b"4242 (a (b) c) S 7 4242 4242 0 -1 4194304 492 0 0 0 250 50 0 0 20 -5 9 0 9573159 18214912 1873 18446744073709551615 1 1 0 0").unwrap();
        assert_eq!(s, Stat { comm: b"a (b) c", state: State::Sleeping, ppid: 7, kernel: false, ticks: 300, nice: -5, threads: 9, born: 9573159, virt: 18214912, rss: 1873 });
        let k = stat(b"2 (kthreadd) I 0 0 0 0 -1 2129984 0 0 0 0 0 11 0 0 20 0 1 0 2 0 0 184467").unwrap();
        assert!(k.kernel && k.ticks == 11);
        assert!(stat(b"").is_none() && stat(b"1 (x) S 2").is_none());
    }
    #[test]
    fn names_are_those_of_programs() {
        let n = |comm: &str, exe: &str, cmd: &[&str]| name(comm, (!exe.is_empty()).then(|| Path::new(exe)), &cmd.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(n("gnome-terminal-", "/usr/libexec/gnome-terminal-server", &["/usr/libexec/gnome-terminal-server"]), "gnome-terminal-server");
        assert_eq!(n("Isolated Web Co", "/usr/lib/firefox/firefox", &["/usr/lib/firefox/firefox", "-contentproc"]), "firefox");
        assert_eq!(n("unattended-upgr", "/usr/bin/python3.14", &["/usr/bin/python3", "/usr/share/unattended-upgrades/unattended-upgrade-shutdown", "--wait"]), "unattended-upgrade-shutdown");
        assert_eq!(n("python3", "/usr/bin/python3.14", &["python3", "x.py"]), "python3");
        assert_eq!(n("tool", "/home/user/.local/share/tool/versions/2.1.3", &["tool"]), "tool", "called by its version");
        assert_eq!(n("sshd-session", "", &["sshd-session: user [priv]"]), "sshd-session");
        assert_eq!(n("MainThread", "/usr/bin/node", &["node", "/x/server.js"]), "MainThread");
        assert_eq!(n("app", "/opt/app/app (deleted)", &["/opt/app/app"]), "app");
        assert_eq!(n("bash", "/usr/bin/bash", &["-bash"]), "bash");
    }
    #[test]
    fn what_reached_a_disk() {
        assert_eq!(
            moved(
                b"rchar: 9
wchar: 9
syscr: 1
syscw: 1
read_bytes: 4096
write_bytes: 8192
cancelled_write_bytes: 4096
"
            ),
            Some(8192)
        );
        assert_eq!(moved(b""), None);
        assert_eq!(
            rollup(
                b"5c27-7ffd ---p 0 0 0 [rollup]
Rss:   7656 kB
Pss:   1686 kB
Pss_Dirty: 1380 kB
Anonymous:   1380 kB
"
            ),
            Some((1686 << 10, 1380 << 10))
        );
    }
    #[test]
    fn children_in_the_same_group_belong_to_the_app() {
        let p = |pid, ppid, unit: &str, app: Option<&str>| Proc { pid, ppid, unit: Some(unit.into()), app: app.map(Into::into), ..Default::default() };
        let mut all =
            vec![p(1, 0, "init.scope", None), p(5, 1, "a.service", Some("a")), p(6, 5, "a.service", None), p(7, 6, "a.service", None), p(8, 7, "other.scope", None), p(9, 9, "a.service", None)];
        inherit(&mut all);
        assert_eq!(all.iter().map(|p| p.app.as_deref()).collect::<Vec<_>>(), [None, Some("a"), Some("a"), Some("a"), None, None]);
    }
    #[test]
    fn what_a_guest_starts_belongs_to_the_guest() {
        let p = |pid, ppid, app: &str, guest| Proc { pid, ppid, unit: Some("chat.scope".into()), app: Some(app.into()), guest, ..Default::default() };
        // The chat has opened an editor, and that runs a shell with something in it.
        let mut all = vec![p(5, 1, "chat", false), p(6, 5, "chat", false), p(7, 1, "editor", true), p(8, 7, "chat", false), p(9, 8, "chat", false)];
        inherit(&mut all);
        assert_eq!(all.iter().map(|p| p.app.as_deref().unwrap()).collect::<Vec<_>>(), ["chat", "chat", "editor", "editor", "editor"]);
    }
    #[test]
    fn what_ended_children_did_is_not_shown_twice() {
        let one = |pid, ppid, moved: u64| {
            let mut o = One::new(std::process::id()).unwrap();
            (o.p.pid, o.p.ppid, o.moved) = (pid, ppid, Some((moved, 0.0)));
            (pid, o)
        };
        let mut r = Reader::new(1);
        r.all = HashMap::from([one(5, 1, 100)]);
        r.bury(&HashMap::from([one(6, 5, 1000), one(7, 6, 20), one(8, 4, 3)]));
        assert_eq!(r.all[&5].before, 1020);
    }
    #[test]
    fn a_child_is_seen_with_its_work() {
        let mut r = Reader::new(1);
        let mut buf = vec![];
        r.read(&mut buf, 0.0, false, false);
        // It ends by itself, whatever goes wrong here.
        let mut child = std::process::Command::new("timeout").args(["5", "sh", "-c", "while :; do :; done"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        let from = Instant::now();
        std::thread::sleep(Duration::from_millis(600));
        let all = r.read(&mut buf, from.elapsed().as_secs_f64(), false, true);
        let p = all.iter().find(|p| p.ppid == child.id()).cloned();
        let _ = std::process::Command::new("kill").arg(child.id().to_string()).status();
        let _ = child.wait();
        let p = p.unwrap();
        // It gets little of a busy computer.
        assert!(p.cpu > 1.0 && all.iter().any(|q| q.pid == p.ppid && q.ppid == std::process::id()), "{p:?}");
        assert!(p.virt > 0 && p.disk.is_some() && !p.user.is_empty() && p.cmd.starts_with("sh -c"), "{p:?}");
        assert_eq!(started(p.pid), None);
        let me = all.iter().find(|p| p.pid == std::process::id()).unwrap();
        assert!(me.mem > 0 && me.threads > 1, "{me:?}");
        assert_eq!(started(me.pid), Some(me.started));
        assert!(!r.read(&mut buf, 1.0, false, true).iter().any(|q| q.pid == p.pid));
    }
}
