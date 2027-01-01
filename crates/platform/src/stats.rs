//! Processor, memory, disks, network traffic. Read only while something shows them.
use crate::util::process_path;
use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::fs::{canonicalize, read_dir, read_to_string, File};
use std::io::Read;
use std::net::{SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Disk {
    /// The folder it is mounted at; what a letter is elsewhere.
    pub path: String,
    pub label: String,
    pub free: u64,
    pub total: u64,
    /// How much of the time the drive it is on was at work, 0–1.
    pub busy: f32,
}
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Stats {
    /// 0–1.
    pub cpu: f32,
    pub mem_used: u64,
    pub mem_total: u64,
    pub disks: Vec<Disk>,
    /// Bytes per second.
    pub down: f64,
    pub up: f64,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Process {
    pub exe: String,
    pub cpu: f32,
    pub memory: u64,
}

#[derive(Default)]
pub struct Sampler {
    cpu: (u64, u64),
    net: Option<(u64, u64, Instant)>,
    /// Idle time and clock of each drive, by its name.
    drives: HashMap<String, (i64, i64)>,
    /// What `top()` has seen of each PID.
    per_process: HashMap<u32, Seen>,
    process_total: u64,
}

struct Seen {
    started: u64,
    /// Kernel and user time since then.
    used: u64,
    memory: u64,
    exe: String,
}

/// Idle time and all time of all cores together, in the ticks of the kernel.
fn cpu_times() -> (u64, u64) {
    cpu_line(&read_to_string("/proc/stat").unwrap_or_default())
}
fn cpu_line(stat: &str) -> (u64, u64) {
    let v: Vec<u64> = stat.lines().next().unwrap_or_default().split_whitespace().skip(1).map_while(|n| n.parse().ok()).collect();
    // Waiting for a disk is idle time too. What comes after the eighth, guests, is in the first two already.
    (v.iter().skip(3).take(2).sum(), v.iter().take(8).sum())
}
/// A line such as `MemTotal:  30042044 kB`, in bytes.
fn kilobytes(text: &str, name: &str) -> Option<u64> {
    let n = text.lines().find_map(|l| l.strip_prefix(name)?.strip_prefix(':'))?;
    Some(n.split_whitespace().next()?.parse::<u64>().ok()? << 10)
}

impl Sampler {
    pub fn sample(&mut self, disks: bool, disk_activity: bool) -> Stats {
        self.sample_requested(disks, disk_activity, true)
    }
    pub fn sample_requested(&mut self, disks: bool, disk_activity: bool, network: bool) -> Stats {
        let (idle, total) = cpu_times();
        let (di, dt) = (idle.saturating_sub(self.cpu.0), total.saturating_sub(self.cpu.1));
        let first = self.cpu.1 == 0;
        self.cpu = (idle, total);
        let m = read_to_string("/proc/meminfo").unwrap_or_default();
        // What the kernel would give back when asked counts as free.
        let (mem_total, mem_free) = kilobytes(&m, "MemTotal").zip(kilobytes(&m, "MemAvailable")).unwrap_or_default();
        let now = Instant::now();
        let net = network.then(traffic).map(|(rx, tx)| (rx, tx, now));
        let (mut down, mut up) = (0.0, 0.0);
        if let (Some((r0, t0, at)), Some((rx, tx, _))) = (self.net, net) {
            let s = (now - at).as_secs_f64().max(0.001);
            (down, up) = (rx.saturating_sub(r0) as f64 / s, tx.saturating_sub(t0) as f64 / s);
        }
        self.net = net;
        let on = if disks { mounts() } else { vec![] };
        let mut list: Vec<Disk> = on.iter().filter_map(disk).collect();
        if disk_activity && !list.is_empty() {
            self.activity(&mut list, &on);
        } else {
            self.drives.clear();
        }
        Stats { cpu: if first || dt == 0 { 0.0 } else { 1.0 - di as f32 / dt as f32 }, mem_used: mem_total.saturating_sub(mem_free), mem_total, disks: list, down, up }
    }

    /// Partitions of one drive share its activity.
    fn activity(&mut self, disks: &mut [Disk], on: &[Mount]) {
        let mut seen = HashMap::new();
        for d in disks {
            let Some(n) = on.iter().find(|m| m.path == d.path).and_then(|m| drive(&m.device)) else { continue };
            let Some(now) = seen.get(&n).copied().or_else(|| drive_times(&n)) else { continue };
            d.busy = self.drives.get(&n).map_or(0.0, |was| busy(*was, now));
            seen.insert(n, now);
        }
        self.drives = seen;
    }

    /// The `n` programs that take the most memory and the `n` that work the hardest, processes of one
    /// program added together. In no order.
    pub fn top(&mut self, n: usize) -> Vec<Process> {
        let mut by_exe: HashMap<String, (f32, u64)> = HashMap::new();
        let mut seen = HashMap::with_capacity(self.per_process.len());
        let (_, total) = cpu_times();
        let dt = total.saturating_sub(self.process_total).max(1);
        let mut buf = Vec::with_capacity(4096);
        let mut read = |pid: u32, what: &str| {
            buf.clear();
            File::open(format!("/proc/{pid}/{what}")).ok()?.read_to_end(&mut buf).ok()?;
            Some(String::from_utf8_lossy(&buf).into_owned())
        };
        for pid in processes() {
            let was = self.per_process.remove(&pid);
            // Threads of the kernel have no program, and those of other users do not tell.
            let new = if was.is_none() { process_path(pid) } else { None };
            if was.is_none() && new.is_none() {
                continue;
            }
            let Some((started, used)) = read(pid, "stat").and_then(|s| process_times(&s)) else { continue };
            let cpu = process_cpu(was.as_ref().map(|w| (w.started, w.used)), started, used, dt);
            // Most of them sleep, and then they have what they had.
            if let Some(w) = was.as_ref().filter(|w| (w.started, w.used) == (started, used)) {
                by_exe.entry(w.exe.clone()).or_insert((0.0, 0)).1 += w.memory;
                seen.extend(was.map(|w| (pid, w)));
                continue;
            }
            let Some(exe) = new.or_else(|| process_path(pid)) else { continue };
            let status = read(pid, "status").unwrap_or_default();
            // What it has for itself, wherever that is kept. Files and libraries are shared with others.
            let own = ["RssAnon", "VmSwap"].iter().filter_map(|n| kilobytes(&status, n)).sum::<u64>();
            let entry = by_exe.entry(exe.clone()).or_insert((0.0, 0));
            entry.0 += cpu;
            entry.1 += own;
            seen.insert(pid, Seen { started, used, memory: own, exe });
        }
        self.per_process = seen;
        self.process_total = total;
        hungriest(by_exe.into_iter().map(|(exe, (cpu, memory))| Process { exe, cpu, memory }).collect(), n)
    }
}
fn hungriest(mut all: Vec<Process>, n: usize) -> Vec<Process> {
    all.sort_by_key(|p| std::cmp::Reverse(p.memory));
    let mut busy: Vec<f32> = all.iter().map(|p| p.cpu).collect();
    busy.sort_by(|a, b| b.total_cmp(a));
    let least = busy.get(n.saturating_sub(1)).copied().unwrap_or(0.0);
    // Whoever is in both lists is already in the first.
    let mut rest = all.split_off(n.min(all.len()));
    rest.retain(|p| p.cpu > 0.0 && p.cpu >= least);
    all.extend(rest);
    all
}
fn processes() -> impl Iterator<Item = u32> {
    read_dir("/proc").into_iter().flatten().flatten().filter_map(|e| e.file_name().to_str()?.parse().ok())
}
/// The file of a running program with this name, such as `player`.
pub fn running(name: &str) -> Option<String> {
    processes().filter_map(process_path).find(|p| Path::new(p).file_name().is_some_and(|n| n == name))
}

/// When a process started and how long it has worked, both in ticks.
fn process_times(stat: &str) -> Option<(u64, u64)> {
    // The name in brackets may have spaces and brackets of its own.
    let v: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
    let n = |i: usize| v.get(i)?.parse::<u64>().ok();
    Some((n(19)?, n(11)? + n(12)?))
}
fn process_cpu(old: Option<(u64, u64)>, created: u64, used: u64, dt: u64) -> f32 {
    match old {
        // Ignore a reused PID so a new process does not inherit an old one's CPU delta.
        Some((old_created, old_used)) if old_created == created && dt > 0 => used.saturating_sub(old_used) as f32 / dt as f32,
        _ => 0.0,
    }
}

fn traffic() -> (u64, u64) {
    // Only the interface that leads to the internet; virtual ones would count twice.
    let count = |name: &str, what: &str| read_to_string(format!("/sys/class/net/{name}/statistics/{what}")).ok()?.trim().parse().ok();
    let both = |i: String| Some((count(&i, "rx_bytes")?, count(&i, "tx_bytes")?));
    way_out().and_then(both).unwrap_or_default()
}
/// The name of the interface the system would take to the internet. Connecting such a socket sends nothing, it only
/// chooses the way, with all the rules a VPN may have made.
fn way_out() -> Option<String> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("1.1.1.1:53").ok()?;
    let SocketAddr::V4(own) = s.local_addr().ok()? else { return None };
    unsafe {
        let mut all = std::ptr::null_mut();
        if libc::getifaddrs(&mut all) != 0 {
            return None;
        }
        let list = std::iter::successors(all.as_ref(), |i| i.ifa_next.as_ref());
        let ours = |i: &&libc::ifaddrs| {
            let a = i.ifa_addr as *const libc::sockaddr_in;
            !a.is_null() && (*a).sin_family as i32 == libc::AF_INET && (*a).sin_addr.s_addr.to_ne_bytes() == own.ip().octets()
        };
        let name = list.into_iter().find(ours).map(|i| CStr::from_ptr(i.ifa_name).to_string_lossy().into_owned());
        libc::freeifaddrs(all);
        name
    }
}

/// The part of the time between two readings of (idle time, clock) that was not idle.
fn busy(was: (i64, i64), now: (i64, i64)) -> f32 {
    let (idle, time) = (now.0 - was.0, now.1 - was.1);
    if time <= 0 {
        return 0.0;
    }
    (1.0 - idle as f64 / time as f64).clamp(0.0, 1.0) as f32
}
/// The name of the drive a partition is on, such as `nvme0n1`. A volume over several drives has none.
fn drive(device: &Path) -> Option<String> {
    let mut at = canonicalize(Path::new("/sys/class/block").join(device.file_name()?)).ok()?;
    // An encrypted or a logical volume lies on another device, that one maybe too.
    loop {
        let mut under = read_dir(at.join("slaves")).into_iter().flatten().flatten();
        match (under.next(), under.next()) {
            (Some(one), None) => at = canonicalize(one.path()).ok()?,
            (None, _) => break,
            _ => return None,
        }
    }
    let whole = if at.join("partition").exists() { at.parent()? } else { &at };
    Some(whole.file_name()?.to_string_lossy().into_owned())
}
/// How long a drive has been idle and the clock, in milliseconds. This does not wake it up.
fn drive_times(name: &str) -> Option<(i64, i64)> {
    let worked = worked(&read_to_string(format!("/sys/block/{name}/stat")).ok()?)?;
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t) };
    let clock = t.tv_sec * 1000 + t.tv_nsec / 1_000_000;
    Some((clock - worked, clock))
}
/// The time with something to do, the tenth number.
fn worked(stat: &str) -> Option<i64> {
    stat.split_whitespace().nth(9)?.parse().ok()
}

struct Mount {
    path: String,
    device: PathBuf,
}
/// Where the disks are mounted that are built in, or behave like it.
fn mounts() -> Vec<Mount> {
    let mut v = mounted(&read_to_string("/proc/self/mountinfo").unwrap_or_default());
    // `/dev/mapper/…` is a link to the device itself.
    for m in &mut v {
        m.device = canonicalize(&m.device).unwrap_or(std::mem::take(&mut m.device));
    }
    let stays = |d: String| read_to_string(format!("/sys/block/{d}/removable")).is_ok_and(|r| r.trim() == "0");
    // A volume over several drives stays, and the system has to be somewhere.
    v.retain(|m| m.path == "/" || drive(&m.device).is_none_or(stays));
    v
}
/// The disks in the kernel's list of mounts, the system first, each of them once.
fn mounted(info: &str) -> Vec<Mount> {
    let mut v: Vec<(&str, Mount)> = info
        .lines()
        .filter_map(|l| {
            let (l, r) = l.split_once(" - ")?;
            let (mut l, mut r) = (l.split(' ').skip(3), r.split(' '));
            let (root, path, kind, device) = (l.next()?, plain(l.next()?), r.next()?, plain(r.next()?));
            // Snaps are files, and what starts the computer has no letter on Windows either.
            let real = device.starts_with("/dev/") && !device.starts_with("/dev/loop") && !device.starts_with("/dev/fuse") && kind != "squashfs";
            let boot = ["/boot", "/efi"].iter().any(|b| Path::new(&path).starts_with(b));
            (path == "/" || real && !boot).then(|| (root, Mount { path, device: device.into() }))
        })
        .collect();
    // Of a folder shown in a second place, the whole disk counts.
    v.sort_by(|(a, m), (b, n)| (m.path != "/", a.len(), &m.path).cmp(&(n.path != "/", b.len(), &n.path)));
    let mut out: Vec<Mount> = vec![];
    for (_, m) in v {
        if !out.iter().any(|o| o.device == m.device) {
            out.push(m);
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}
/// The kernel writes a space as `\040`, in the names of labels it is `\x20`.
fn plain(s: &str) -> String {
    let mut parts = s.split('\\');
    let mut out = parts.next().unwrap_or_default().as_bytes().to_vec();
    for p in parts {
        let (digits, base) = if p.starts_with('x') { (1..3, 16) } else { (0..3, 8) };
        match p.get(digits.clone()).and_then(|d| u8::from_str_radix(d, base).ok()) {
            Some(c) => {
                out.push(c);
                out.extend(&p.as_bytes()[digits.end..]);
            }
            None => {
                out.push(b'\\');
                out.extend(p.as_bytes());
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}
/// The folders of the disks that are built in, or behave like it.
pub fn fixed() -> Vec<String> {
    mounts().into_iter().map(|m| m.path).collect()
}
pub fn disks() -> Vec<Disk> {
    mounts().iter().filter_map(disk).collect()
}
fn disk(m: &Mount) -> Option<Disk> {
    let path = CString::new(m.path.as_bytes()).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(path.as_ptr(), &mut s) } != 0 {
        return None;
    }
    let (free, total) = (s.f_bavail * s.f_frsize, s.f_blocks * s.f_frsize);
    (total > 0).then(|| Disk { path: m.path.clone(), label: label(&m.device), free, total, busy: 0.0 })
}
/// What the user has called a disk, or nothing.
fn label(device: &Path) -> String {
    let mut all = read_dir("/dev/disk/by-label").into_iter().flatten().flatten();
    all.find(|e| canonicalize(e.path()).is_ok_and(|p| p == device)).map_or(String::new(), |e| plain(&e.file_name().to_string_lossy()))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn activity_is_the_time_not_idle() {
        assert_eq!(busy((0, 0), (75, 100)), 0.25);
        assert_eq!(busy((50, 100), (50, 200)), 1.0);
        // The two clocks are not read at the very same moment.
        assert_eq!(busy((0, 0), (101, 100)), 0.0);
        assert_eq!(busy((10, 100), (10, 100)), 0.0);
        // After a drive was taken out and another has its number.
        assert_eq!(busy((500, 900), (1, 2)), 0.0);
    }
    #[test]
    fn process_cpu_ignores_reused_pids() {
        assert_eq!(process_cpu(None, 10, 50, 100), 0.0);
        assert_eq!(process_cpu(Some((10, 20)), 10, 45, 100), 0.25);
        assert_eq!(process_cpu(Some((10, 20)), 99, 45, 100), 0.0);
    }
    #[test]
    fn the_hungriest_by_both_measures() {
        let p = |exe: &str, cpu, memory| Process { exe: exe.into(), cpu, memory };
        let all = vec![p("a", 0.0, 1), p("b", 0.5, 2), p("c", 0.9, 30), p("d", 0.0, 20), p("e", 0.1, 3)];
        let names = |n| hungriest(all.clone(), n).into_iter().map(|p| p.exe).collect::<String>();
        assert_eq!((names(1), names(2), names(3), names(9)), ("c".into(), "cdb".into(), "cdeb".into(), "cdeba".into()));
        // Nobody works: that is no reason to name them all.
        assert_eq!(hungriest(vec![p("a", 0.0, 1), p("b", 0.0, 2)], 1).len(), 1);
    }
    #[test]
    fn finds_a_program_that_runs() {
        let me = std::env::current_exe().unwrap();
        assert_eq!(running(me.file_name().unwrap().to_str().unwrap()).as_deref(), me.to_str());
        assert_eq!(running("no-such-program"), None);
    }
    #[test]
    fn sample_skips_disks_and_clears_drive_history_when_unused() {
        let mut s = Sampler::default();
        s.drives.insert("sda".into(), (10, 20));
        s.net = Some((0, 0, Instant::now()));
        let out = s.sample_requested(false, false, false);
        assert!(s.net.is_none() && (out.down, out.up) == (0.0, 0.0));
        assert!(out.disks.is_empty());
        assert!(s.drives.is_empty());
    }
    #[test]
    fn reads_what_the_kernel_writes() {
        // Guests, the last two, are part of the first two.
        assert_eq!(cpu_line("cpu  10 5 20 700 30 1 2 4 9 9\ncpu0 1 1 1 1\n"), (730, 772));
        assert_eq!(cpu_line(""), (0, 0));
        let m = "MemTotal:       1000 kB\nMemFree:          10 kB\nMemAvailable:    250 kB\n";
        assert_eq!((kilobytes(m, "MemTotal"), kilobytes(m, "MemAvailable"), kilobytes(m, "Mem")), (Some(1_024_000), Some(256_000), None));
        let p = "42 (a) b (c)) S 1 42 42 0 -1 4194560 100 0 0 0 70 30 5 5 20 0 4 0 9000 1 2";
        assert_eq!((process_times(p), process_times("42 (a) S 1"), process_times("")), (Some((9000, 100)), None, None));
        assert_eq!((worked("1 2 3 4 5 6 7 8 0 1234 11 0 0"), worked("1 2")), (Some(1234), None));
    }
    #[test]
    fn a_disk_is_listed_once_and_the_system_first() {
        let info = r"30 1 0:5 / /proc rw - proc proc rw
31 1 259:9 / /mnt/my\040data rw,relatime shared:3 - ext4 /dev/sdb1 rw
32 1 259:9 /music /home/music rw - ext4 /dev/sdb1 rw
33 1 0:30 /@home /home rw - btrfs /dev/sda2 rw
34 1 0:30 /@ / rw - btrfs /dev/sda2 rw
35 1 7:1 / /snap/x/1 ro - squashfs /dev/loop1 ro
36 1 259:1 / /boot/efi rw - vfat /dev/sda1 rw
37 1 0:50 / /mnt/share rw - cifs //server/share rw
38 1 0:51 / /run/user/1/doc rw - fuse.portal portal rw
nonsense";
        let v = mounted(info);
        assert_eq!(v.iter().map(|m| (m.path.as_str(), m.device.to_str().unwrap())).collect::<Vec<_>>(), [("/", "/dev/sda2"), ("/mnt/my data", "/dev/sdb1")]);
        // A system on something that is no device, such as ZFS or a live medium.
        assert_eq!(mounted("1 0 0:40 / / rw - zfs rpool/ROOT/ubuntu rw")[0].path, "/");
    }
    #[test]
    fn names_are_read_as_they_were_given() {
        assert_eq!((plain(r"a\040b\134c"), plain(r"My\x20Disk"), plain(r"100%\"), plain(r"\9ż")), ("a b\\c".into(), "My Disk".into(), "100%\\".into(), "\\9ż".into()));
    }
    #[test]
    fn this_computer_has_a_processor_memory_and_a_disk() {
        let mut s = Sampler::default();
        assert_eq!(s.sample(false, false).cpu, 0.0, "one look says nothing yet");
        std::thread::sleep(std::time::Duration::from_millis(50));
        let now = s.sample(true, true);
        assert!((0.0..=1.0).contains(&now.cpu) && now.mem_used > 0 && now.mem_used < now.mem_total, "{now:?}");
        assert!(now.disks.first().is_some_and(|d| d.path == "/" && d.free <= d.total), "{:?}", now.disks);
        assert!(s.top(3).first().is_some_and(|p| p.exe.starts_with('/') && p.memory > 0));
    }
}
