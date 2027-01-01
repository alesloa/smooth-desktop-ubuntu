//! Disks that can be touched: what they do from `/proc/diskstats`, what they are from `/sys`, and which folders lie on them.
//! Loops, memory and the layers between (LVM, encryption, RAID) are none of their own; their folders count for the disks below.
use super::file::{self, Kept};
use super::{push, Disk};
use std::collections::{HashMap, HashSet};
use std::ffi::CString;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub struct Reader {
    stats: Option<Kept>,
    /// Tells when something is mounted.
    watch: Option<std::fs::File>,
    all: Vec<One>,
    /// Names of devices, so that new ones are noticed.
    seen: u64,
    looked: Option<Instant>,
    warm: Option<Instant>,
}
struct One {
    d: Disk,
    was: Option<Stat>,
    temp: Option<Kept>,
}
/// Since the start: operations, sectors of 512 bytes, and milliseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Stat {
    done: u64,
    read: u64,
    written: u64,
    waited: u64,
    busy: u64,
}
fn stats(text: &str) -> impl Iterator<Item = (&str, Stat)> {
    text.lines().filter_map(|l| {
        let mut it = l.split_ascii_whitespace().skip(2);
        let name = it.next()?;
        let mut n = [0u64; 11];
        for (to, s) in n.iter_mut().zip(it) {
            *to = s.parse().unwrap_or(0);
        }
        Some((name, Stat { done: n[0] + n[4], read: n[2], written: n[6], waited: n[3] + n[7], busy: n[9] }))
    })
}

impl Reader {
    pub fn new() -> Reader {
        Reader { stats: Kept::open("/proc/diskstats"), watch: std::fs::File::open("/proc/self/mountinfo").ok(), all: vec![], seen: 0, looked: None, warm: None }
    }
    pub fn read(&mut self, buf: &mut Vec<u8>, secs: f64, resting: bool) -> Vec<Disk> {
        let text = self.stats.as_ref().map(|k| String::from_utf8_lossy(k.all(buf)).into_owned()).unwrap_or_default();
        let now: HashMap<&str, Stat> = stats(&text).collect();
        let seen = now.keys().filter(|n| !n.starts_with("loop") && !n.starts_with("ram")).map(|n| n.bytes().fold(7u64, |h, b| h.wrapping_mul(31).wrapping_add(b as u64))).fold(0, u64::wrapping_add);
        let mounted = self.watch.as_ref().is_some_and(changed);
        if seen != self.seen || mounted || self.looked.is_none_or(|t| t.elapsed() > Duration::from_secs(20)) && !resting {
            self.look(seen != self.seen);
            (self.seen, self.looked) = (seen, Some(Instant::now()));
        }
        // It is the disk itself that is asked here: not often, so that it can sleep.
        let warm = !resting && self.warm.is_none_or(|t| t.elapsed() > Duration::from_secs(20));
        if warm {
            self.warm = Some(Instant::now());
        }
        for o in &mut self.all {
            let Some(&n) = now.get(o.d.id.as_str()) else { continue };
            if let Some(was) = o.was.replace(n).filter(|_| secs > 0.0) {
                let d = |a: u64, b: u64| a.saturating_sub(b) as f64;
                o.d.active = (d(n.busy, was.busy) / secs / 10.0).min(100.0) as f32;
                (o.d.read, o.d.write) = (d(n.read, was.read) * 512.0 / secs, d(n.written, was.written) * 512.0 / secs);
                o.d.response = (d(n.waited, was.waited) / d(n.done, was.done).max(1.0)) as f32;
                push(&mut o.d.s_active, o.d.active);
                push(&mut o.d.s_read, o.d.read as f32);
                push(&mut o.d.s_write, o.d.write as f32);
            }
            if warm {
                o.d.temp = o.temp.as_ref().and_then(|k| k.number::<f32>()).map(|t| t / 1000.0);
            }
        }
        self.all.iter().map(|o| o.d.clone()).collect()
    }
    /// Which disks there are, and what lies on them.
    fn look(&mut self, devices: bool) {
        if devices {
            let names: Vec<String> = file::names("/sys/block").into_iter().filter(|n| real(n)).collect();
            self.all.retain(|o| names.contains(&o.d.id));
            for n in &names {
                if !self.all.iter().any(|o| o.d.id == *n) {
                    self.all.push(One { d: about(n), was: None, temp: sensor(n) });
                }
            }
            self.all.sort_by_key(|o| names.iter().position(|n| *n == o.d.id));
        }
        for o in &mut self.all {
            o.d.mounts.clear();
            (o.d.formatted, o.d.used, o.d.system, o.d.swap) = (0, 0, false, false);
        }
        let mut counted = HashSet::new();
        for m in mounts(&file::text("/proc/self/mountinfo").unwrap_or_default()) {
            let on = below(&m);
            let mine: Vec<&mut One> = self.all.iter_mut().filter(|o| on.contains(&o.d.id)).collect();
            if mine.is_empty() {
                continue;
            }
            // The same one can be mounted in several places, and lie on several disks.
            let room = counted.insert(m.source.clone()).then(|| space(&m.at)).flatten().unwrap_or((0, 0));
            let parts = mine.len() as u64;
            for o in mine {
                o.d.formatted += room.0 / parts;
                o.d.used += room.1 / parts;
                o.d.system |= m.at == Path::new("/");
                if !o.d.mounts.contains(&m.at) {
                    o.d.mounts.push(m.at.clone());
                }
            }
        }
        for path in swaps(&file::text("/proc/swaps").unwrap_or_default()) {
            let Ok(s) = std::fs::metadata(&path) else { continue };
            let dev = if s.rdev() != 0 { s.rdev() } else { s.dev() };
            let on = disks_of(&device(dev));
            self.all.iter_mut().filter(|o| on.contains(&o.d.id)).for_each(|o| o.d.swap = true);
        }
        for o in &mut self.all {
            o.d.mounts.sort();
        }
    }
}

fn block(name: &str) -> PathBuf {
    Path::new("/sys/block").join(name)
}
/// One with a piece of hardware behind it and something in it: an empty card reader has no size.
fn real(name: &str) -> bool {
    !["loop", "ram", "zram", "dm-", "md", "nbd", "sr", "fd"].iter().any(|p| name.starts_with(p)) && block(name).join("device").exists() && size(name) > 0
}
fn size(name: &str) -> u64 {
    file::number::<u64>(block(name).join("size")).unwrap_or(0) * 512
}
fn about(name: &str) -> Disk {
    let dir = block(name);
    let path = std::fs::canonicalize(&dir).unwrap_or_default().to_string_lossy().into_owned();
    let get = |n: &str| file::text(dir.join("device").join(n));
    let maker = get("vendor").filter(|v| !v.starts_with("0x") && v != "ATA");
    let model = get("model").or_else(|| get("name")).unwrap_or_default();
    let model = [maker.unwrap_or_default(), model].join(" ").split_whitespace().collect::<Vec<_>>().join(" ");
    let spins = file::number::<u8>(dir.join("queue/rotational")) == Some(1);
    let card = get("type").filter(|_| name.starts_with("mmcblk"));
    Disk { id: name.into(), model, kind: kind(name, &path, spins, card.as_deref()).into(), size: size(name), ..Default::default() }
}
fn kind(name: &str, path: &str, spins: bool, card: Option<&str>) -> &'static str {
    match name {
        _ if path.contains("/usb") => "USB",
        n if n.starts_with("nvme") => "SSD (NVMe)",
        n if n.starts_with("mmcblk") => {
            if card == Some("SD") {
                "SD"
            } else {
                "eMMC"
            }
        }
        n if n.starts_with("vd") || n.starts_with("xvd") => "Virtual",
        _ if path.contains("/virtio") => "Virtual",
        _ if spins => "HDD",
        _ if path.contains("/ata") => "SSD (SATA)",
        _ => "SSD",
    }
}
fn sensor(name: &str) -> Option<Kept> {
    let path = std::fs::canonicalize(block(name)).ok()?;
    file::names("/sys/class/hwmon").iter().find_map(|h| {
        let dir = Path::new("/sys/class/hwmon").join(h);
        let of = std::fs::canonicalize(dir.join("device")).ok()?;
        let ours = matches!(file::text(dir.join("name"))?.as_str(), "nvme" | "drivetemp") && path.starts_with(of);
        ours.then(|| Kept::open(dir.join("temp1_input")))?
    })
}

#[derive(Debug, PartialEq)]
struct Mount {
    dev: u64,
    at: PathBuf,
    kind: String,
    source: String,
}
/// Mounted file systems that lie on a device.
fn mounts(text: &str) -> Vec<Mount> {
    text.lines()
        .filter_map(|l| {
            let (before, after) = l.split_once(" - ")?;
            let mut a = after.split(' ');
            let (kind, source) = (a.next()?, a.next()?);
            let b: Vec<&str> = before.split(' ').collect();
            let (major, minor) = b.get(2)?.split_once(':')?;
            let m = Mount { dev: libc::makedev(major.parse().ok()?, minor.parse().ok()?), at: spaces(b.get(4)?).into(), kind: kind.into(), source: spaces(source) };
            // Snaps are files that are mounted; a container shows its files once more.
            (m.source.starts_with("/dev/")
                && !m.source.starts_with("/dev/loop")
                && m.kind != "squashfs"
                && !m.kind.starts_with("fuse.")
                && b.get(3).is_some_and(|root| *root == "/" || m.kind == "btrfs"))
            .then_some(m)
        })
        .collect()
}
/// `\040` is a space there.
fn spaces(s: &str) -> String {
    s.replace("\\040", " ").replace("\\011", "\t").replace("\\012", "\n").replace("\\134", "\\")
}
fn swaps(text: &str) -> Vec<String> {
    text.lines().skip(1).filter_map(|l| l.split_whitespace().next()).filter(|p| !p.starts_with("/dev/zram")).map(spaces).collect()
}
/// The disks a file system lies on. Btrfs can have several, and numbers that belong to no device.
fn below(m: &Mount) -> Vec<String> {
    if m.kind == "btrfs" {
        let Ok(name) = std::fs::canonicalize(&m.source) else { return vec![] };
        let name = name.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let pool = file::names("/sys/fs/btrfs").iter().map(|u| file::names(format!("/sys/fs/btrfs/{u}/devices"))).find(|d| d.contains(&name));
        return pool.unwrap_or(vec![name]).iter().flat_map(|n| disks_of(&Path::new("/sys/class/block").join(n))).collect();
    }
    disks_of(&device(m.dev))
}
fn device(dev: u64) -> PathBuf {
    format!("/sys/dev/block/{}:{}", libc::major(dev), libc::minor(dev)).into()
}
/// Down through LVM, encryption and RAID to the disks.
fn disks_of(dev: &Path) -> Vec<String> {
    fn down(dev: &Path, found: &mut Vec<String>, depth: u8) {
        let Ok(dir) = std::fs::canonicalize(dev) else { return };
        let under = file::names(dir.join("slaves"));
        if !under.is_empty() && depth < 8 {
            return under.iter().for_each(|n| down(&dir.join("slaves").join(n), found, depth + 1));
        }
        let whole = if dir.join("partition").exists() { dir.parent().map(Path::to_path_buf).unwrap_or_default() } else { dir };
        let name = whole.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if !name.is_empty() && !found.contains(&name) {
            found.push(name);
        }
    }
    let mut found = vec![];
    down(dev, &mut found, 0);
    found
}
/// All of it, and what is used.
fn space(at: &Path) -> Option<(u64, u64)> {
    let path = CString::new(at.as_os_str().as_bytes()).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    (unsafe { libc::statvfs(path.as_ptr(), &mut s) } == 0).then(|| (s.f_blocks * s.f_frsize, s.f_blocks.saturating_sub(s.f_bfree) * s.f_frsize))
}
/// The kernel marks the list of mounts when it has changed since the last time.
fn changed(f: &std::fs::File) -> bool {
    let mut p = libc::pollfd { fd: f.as_raw_fd(), events: libc::POLLPRI, revents: 0 };
    unsafe { libc::poll(&mut p, 1, 0) > 0 && p.revents & (libc::POLLPRI | libc::POLLERR) != 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_of_statistics() {
        let t = "   7       0 loop0 17 0 48 1 0 0 0 0 0 3 1 0 0 0 0 0 0\n 259       0 nvme0n1 100 5 800 30 200 7 1600 90 0 55 120 0 0 0 0 4 2\n   8 0 sda 1 2 3 4 5 6 7 8 0 9 10\n";
        let all: Vec<_> = stats(t).collect();
        assert_eq!(all[1], ("nvme0n1", Stat { done: 300, read: 800, written: 1600, waited: 120, busy: 55 }));
        assert_eq!(all[2].1.busy, 9, "an old kernel has fewer columns");
    }
    #[test]
    fn only_file_systems_on_devices() {
        let t = r"46 1 259:2 / / rw,relatime shared:1 - ext4 /dev/nvme0n1p2 rw
35 46 0:25 / /run rw shared:2 - tmpfs tmpfs rw
70 46 7:3 / /snap/core/1 ro shared:3 - squashfs /dev/loop3 ro
90 46 8:17 / /media/user/My\040Disk rw shared:4 - exfat /dev/sdb1 rw
91 46 0:40 /@home /home rw shared:5 - btrfs /dev/mapper/luks-1 rw
92 46 259:2 /var/lib/x /var/y rw shared:6 - ext4 /dev/nvme0n1p2 rw
";
        let all = mounts(t);
        assert_eq!(all.iter().map(|m| (m.at.to_str().unwrap(), m.kind.as_str())).collect::<Vec<_>>(), [("/", "ext4"), ("/media/user/My Disk", "exfat"), ("/home", "btrfs")]);
        assert_eq!(all[1].dev, libc::makedev(8, 17));
        assert_eq!(swaps("Filename\t\t\t\tType\t\tSize\n/swap.img file 1 2 -1\n/dev/zram0 partition 1 2 100\n/dev/dm-1 partition 1 2 3\n"), ["/swap.img", "/dev/dm-1"]);
    }
    #[test]
    fn kinds_of_disks() {
        for (name, path, spins, card, is) in [
            ("nvme0n1", "/sys/devices/pci0000:00/nvme/nvme0/nvme0n1", false, None, "SSD (NVMe)"),
            ("sda", "/sys/devices/pci0000:00/0000:00:17.0/ata1/host0/block/sda", true, None, "HDD"),
            ("sda", "/sys/devices/pci0000:00/0000:00:17.0/ata1/host0/block/sda", false, None, "SSD (SATA)"),
            ("sdb", "/sys/devices/pci0000:00/0000:00:14.0/usb2/2-1/host4/block/sdb", false, None, "USB"),
            ("mmcblk0", "/sys/devices/platform/mmc", false, Some("SD"), "SD"),
            ("vda", "/sys/devices/pci0000:00/virtio1/block/vda", true, None, "Virtual"),
        ] {
            assert_eq!(kind(name, path, spins, card), is);
        }
    }
    #[test]
    fn the_disk_of_the_system_is_found() {
        let mut r = Reader::new();
        let all = r.read(&mut vec![], 0.0, false);
        assert!(all.iter().all(|d| d.size > 0 && d.used <= d.formatted && d.formatted <= d.size + (1 << 30)), "{all:?}");
        // A computer for tests can have its system on a network or on a layer.
        if let Some(d) = all.iter().find(|d| d.system) {
            assert!(d.mounts.contains(&"/".into()) && d.used > 0);
        }
    }
}
