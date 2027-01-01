//! Measured once in a while on a thread of its own, and handed to the window as one `Snapshot` that nobody changes any more.
mod apps;
mod beside;
mod cpu;
mod disks;
mod file;
mod gpus;
mod mem;
mod nets;
mod nvml;
mod opens;
mod procs;
mod sockets;
mod titles;

#[cfg(test)]
pub(crate) use procs::set_clock;
pub use procs::started;

use smooth_kit::async_channel::{Receiver, Sender};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

/// Points of a graph: one for each reading, a minute at the usual speed.
pub const CAP: usize = 60;
pub type Series = VecDeque<f32>;
pub fn push(q: &mut Series, v: f32) {
    if q.len() == CAP {
        q.pop_front();
    }
    q.push_back(v);
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Running,
    Sleeping,
    /// Waits for a disk and cannot be ended now.
    Blocked,
    Stopped,
    Zombie,
}
#[derive(Clone, Debug, Default)]
pub struct Proc {
    pub pid: u32,
    pub ppid: u32,
    /// Of the program, such as `firefox`.
    pub name: String,
    pub exe: Option<PathBuf>,
    pub cmd: String,
    /// Seconds since 1970.
    pub started: i64,
    pub uid: u32,
    pub user: String,
    pub state: State,
    pub nice: i32,
    pub threads: u32,
    /// Percent of all cores together.
    pub cpu: f32,
    /// The same, over about half a minute.
    pub avg: f32,
    /// Bytes that are its own (proportional where the kernel says so cheaply).
    pub mem: u64,
    pub virt: u64,
    /// Bytes in a second, read and written. `None`: this one may not be looked at.
    pub disk: Option<f64>,
    /// The same for the network, as far as the kernel counts it: `None` also for those that use UDP right now.
    pub net: Option<f64>,
    /// Percent of the part of a card that is busiest with it.
    pub gpu: Option<f32>,
    /// The app it belongs to, from its cgroup or its desktop file: `org.mozilla.firefox`. Processes of one app are one row.
    pub app: Option<String>,
    pub app_name: Option<String>,
    /// Menus show that app: a program with windows, no helper.
    pub shown: bool,
    /// Another app has opened it: it runs in the unit of that one.
    pub guest: bool,
    /// An icon name of the theme, or a path.
    pub icon: Option<String>,
    /// A title of one of its windows, if it has any.
    pub title: Option<String>,
    /// The unit of systemd it runs in: `ssh.service`.
    pub unit: Option<String>,
    /// Flatpak, Snap, Docker, … in short.
    pub boxed: Option<&'static str>,
    /// Belongs to the kernel or the system: ending it can end the session.
    pub vital: bool,
}
#[derive(Clone, Debug, Default)]
pub struct Cpu {
    pub name: String,
    pub cores: u32,
    pub threads: u32,
    pub sockets: u32,
    pub base_mhz: u32,
    pub max_mhz: u32,
    pub mhz: u32,
    /// L1, L2, L3 in bytes.
    pub cache: [u64; 3],
    pub virt: bool,
    /// Percent, and the part of it that the kernel takes.
    pub load: f32,
    pub kernel: f32,
    /// The part of it that goes to the signals of devices, over some seconds: what their drivers take.
    pub irq: f32,
    pub temp: Option<f32>,
    /// Of the whole chip, with the graphics if they are in there.
    pub watts: Option<f32>,
    pub processes: u32,
    pub threads_all: u32,
    pub handles: u64,
    /// Seconds.
    pub uptime: u64,
    pub s_load: Series,
    pub s_kernel: Series,
    pub each: Vec<Series>,
    pub each_kernel: Vec<Series>,
    /// The kind of each thread where there are several: `P`, `E`, `L` for those with the lowest power.
    pub kinds: Vec<char>,
    /// Load over 1, 5 and 15 minutes.
    pub average: [f32; 3],
}
#[derive(Clone, Debug, Default)]
pub struct Mem {
    pub total: u64,
    pub used: u64,
    pub free: u64,
    pub cached: u64,
    pub buffers: u64,
    pub dirty: u64,
    pub shared: u64,
    pub slab: u64,
    pub committed: u64,
    pub limit: u64,
    pub swap_total: u64,
    pub swap_used: u64,
    pub zram: u64,
    /// `DDR5`, MHz, slots used and there, `SODIMM`; empty or 0 without rights to ask.
    pub kind: String,
    pub speed: u32,
    pub slots: (u32, u32),
    pub form: String,
    /// Percent of `total`.
    pub s_used: Series,
}
#[derive(Clone, Debug, Default)]
pub struct Disk {
    /// `nvme0n1`
    pub id: String,
    pub model: String,
    /// `SSD (NVMe)`, `HDD`, `USB`
    pub kind: String,
    pub mounts: Vec<PathBuf>,
    pub size: u64,
    pub formatted: u64,
    pub used: u64,
    pub system: bool,
    pub swap: bool,
    /// Percent of the time it is busy.
    pub active: f32,
    /// Bytes in a second.
    pub read: f64,
    pub write: f64,
    /// Milliseconds.
    pub response: f32,
    pub temp: Option<f32>,
    pub s_active: Series,
    /// Bytes in a second.
    pub s_read: Series,
    pub s_write: Series,
}
#[derive(Clone, Debug, Default)]
pub struct Nic {
    /// `wlp3s0`
    pub id: String,
    pub name: String,
    /// `Ethernet`, `Wi-Fi`, `VPN`, `Bluetooth`
    pub kind: String,
    /// Of the Wi-Fi it is on.
    pub ssid: Option<String>,
    /// Percent.
    pub signal: Option<u8>,
    pub ipv4: Vec<String>,
    pub ipv6: Vec<String>,
    pub mac: String,
    /// Bits in a second, 0 if nobody knows.
    pub speed: u64,
    /// Bytes in a second, and since the start.
    pub down: f64,
    pub up: f64,
    pub down_all: u64,
    pub up_all: u64,
    /// Bytes in a second.
    pub s_down: Series,
    pub s_up: Series,
}
#[derive(Clone, Debug, Default)]
pub struct Gpu {
    pub id: String,
    pub name: String,
    pub driver: String,
    /// It thinks, it does not draw.
    pub npu: bool,
    pub load: f32,
    /// Its parts, such as `3D`, `Copy`, `Video decode`, each with its own graph.
    pub engines: Vec<(String, f32, Series)>,
    /// Its own memory, and what it may take from that of the computer.
    pub mem_used: u64,
    pub mem_total: u64,
    pub shared_used: u64,
    pub shared_total: u64,
    pub temp: Option<f32>,
    pub watts: Option<f32>,
    pub mhz: u32,
    /// The slot, `0000:c4:00.0`.
    pub location: String,
    pub s_load: Series,
    /// Percent of its own memory, or of the shared one if it has none.
    pub s_mem: Series,
}
/// Each reading, with the graphs so far.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    /// Counts up. The first one has no speeds yet.
    pub number: u64,
    /// Seconds since the one before.
    pub secs: f32,
    pub procs: Vec<Proc>,
    /// The titles are known: a process without one has no window.
    pub titles: bool,
    pub cpu: Cpu,
    pub mem: Mem,
    pub disks: Vec<Disk>,
    pub nics: Vec<Nic>,
    pub gpus: Vec<Gpu>,
}

/// Measures until it is dropped.
pub struct Meter {
    pub snapshots: Receiver<Arc<Snapshot>>,
    tell: mpsc::Sender<Tell>,
}
enum Tell {
    Every(u64),
    Now,
    Resting(bool),
}
/// Between two readings while nobody looks, at least.
const REST: Duration = Duration::from_secs(5);

impl Meter {
    /// One at once, one half a second later so that there are speeds, and then one each `every` milliseconds.
    pub fn start(every: u64) -> Meter {
        // A window that is busy gets the newest ones later, not all of them.
        let (to, snapshots) = smooth_kit::async_channel::bounded(3);
        let (tell, told) = mpsc::channel();
        let run = move || measure(every, &to, &told);
        if let Err(e) = std::thread::Builder::new().name("meter".into()).spawn(run) {
            eprintln!("cannot measure: {e}");
        }
        Meter { snapshots, tell }
    }
    /// 0 stands still.
    pub fn set_every(&self, ms: u64) {
        let _ = self.tell.send(Tell::Every(ms));
    }
    /// Now, whatever the time.
    pub fn now(&self) {
        let _ = self.tell.send(Tell::Now);
    }
    /// Nobody looks at the window: only what the history and the tray need is measured.
    pub fn set_resting(&self, on: bool) {
        let _ = self.tell.send(Tell::Resting(on));
    }
}

fn measure(mut every: u64, to: &Sender<Arc<Snapshot>>, told: &mpsc::Receiver<Tell>) {
    let mut all = Sources::new();
    let (mut resting, mut asked) = (false, false);
    let mut last = Instant::now();
    let mut next = Some(last);
    loop {
        let wait = next.map(|t| t.saturating_duration_since(Instant::now()));
        let word = match wait {
            Some(w) => told.recv_timeout(w),
            None => told.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected),
        };
        let pace = |every: u64, resting: bool| (every > 0).then(|| if resting { REST.max(Duration::from_millis(every)) } else { Duration::from_millis(every) });
        match word {
            Ok(Tell::Every(ms)) => {
                every = ms;
                next = pace(every, resting).map(|p| last + p);
            }
            Ok(Tell::Resting(on)) => {
                resting = on;
                next = pace(every, resting).map(|p| last + p);
            }
            Ok(Tell::Now) => (asked, next) = (true, Some(Instant::now())),
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                last = Instant::now();
                let s = all.read(resting, std::mem::take(&mut asked));
                let first = s.number == 1;
                if to.force_send(Arc::new(s)).is_err() {
                    return;
                }
                next = if first { Some(last + Duration::from_millis(500)) } else { pace(every, resting).map(|p| last + p) };
            }
        }
    }
}

/// Where the numbers come from, with what each has to remember.
struct Sources {
    number: u64,
    last: Instant,
    /// When the slow things were asked last.
    slow: Option<Instant>,
    counted: Option<Instant>,
    buf: Vec<u8>,
    procs: procs::Reader,
    cpu: cpu::Reader,
    mem: mem::Reader,
    disks: disks::Reader,
    nets: nets::Reader,
    opens: opens::Reader,
    sockets: sockets::Reader,
    gpus: gpus::Reader,
    titles: titles::Reader,
}
impl Sources {
    fn new() -> Sources {
        let cpu = cpu::Reader::new();
        Sources {
            number: 0,
            last: Instant::now(),
            slow: None,
            counted: None,
            buf: vec![],
            procs: procs::Reader::new(cpu.threads()),
            cpu,
            mem: mem::Reader::new(),
            disks: disks::Reader::new(),
            nets: nets::Reader::new(),
            opens: opens::Reader::default(),
            sockets: sockets::Reader::new(),
            gpus: gpus::Reader::new(),
            titles: titles::Reader::new(),
        }
    }
    /// `asked`: somebody has done something and wants to see it.
    fn read(&mut self, resting: bool, asked: bool) -> Snapshot {
        self.number += 1;
        let first = self.number == 1;
        let now = Instant::now();
        let secs = if first { 0.0 } else { (now - self.last).as_secs_f64() };
        self.last = now;
        let slow = !resting && self.slow.is_none_or(|t| now - t >= Duration::from_secs(3));
        if slow {
            self.slow = Some(now);
        }
        let mut s = Snapshot { number: self.number, secs: secs as f32, ..Default::default() };
        // Right after one another, so that the processes add up to the load of the processor.
        s.cpu = self.cpu.read(&mut self.buf, secs, first, slow);
        s.procs = self.procs.read(&mut self.buf, secs, resting, asked);
        s.cpu.processes = s.procs.len() as u32;
        s.mem = self.mem.read(&mut self.buf, first);
        s.disks = self.disks.read(&mut self.buf, secs, resting);
        s.nics = self.nets.read(&mut self.buf, secs, resting);
        // The kernel goes through a big table for this, however few connections there are. Also while nobody looks: the
        // history adds up who has moved what.
        let count = self.counted.is_none_or(|t| now - t >= Duration::from_secs(3));
        if count {
            self.counted = Some(now);
        }
        let traffic = if count { self.sockets.read(&mut self.buf) } else { None };
        self.opens.look(&s.procs, traffic.as_ref());
        self.opens.share(&mut s.procs, traffic.as_ref());
        if !resting {
            let mut work = self.opens.cards(&mut self.buf, secs);
            s.gpus = self.gpus.read(&mut work, secs, slow, s.mem.total);
            for p in &mut s.procs {
                p.gpu = work.procs.get(&p.pid).copied().or(p.disk.map(|_| 0.0));
            }
            s.cpu.watts = s.cpu.watts.or(self.gpus.chip());
            s.titles = self.titles.read(&mut s.procs);
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn next(m: &Meter) -> Arc<Snapshot> {
        m.snapshots.recv_blocking().unwrap()
    }
    #[test]
    fn graphs_have_an_end() {
        let mut q = Series::new();
        (0..CAP + 30).for_each(|i| push(&mut q, i as f32));
        assert_eq!((q.len(), q[0]), (CAP, 30.0));
    }
    #[test]
    fn readings_come_by_themselves_and_when_asked() {
        let m = Meter::start(0);
        let (a, b) = (next(&m), next(&m));
        assert_eq!((a.number, a.cpu.s_load.len(), b.number, b.cpu.s_load.len()), (1, 0, 2, 1));
        assert!(b.cpu.threads > 0 && !b.cpu.name.is_empty() && b.cpu.each.len() == b.cpu.threads as usize);
        assert!(b.mem.total > b.mem.used && b.mem.used > 0);
        assert!(b.procs.iter().any(|p| p.pid == std::process::id()) && b.procs.iter().all(|p| (0.0..=100.0).contains(&p.cpu)));
        std::thread::sleep(Duration::from_millis(300));
        assert!(m.snapshots.is_empty(), "it stands still");
        m.now();
        assert_eq!(next(&m).number, 3);
        m.set_every(100);
        assert_eq!((next(&m).number, next(&m).number), (4, 5));
        m.set_resting(true);
        // A busy computer may still owe us some.
        let quiet = (0..20).any(|_| {
            while m.snapshots.try_recv().is_ok() {}
            std::thread::sleep(Duration::from_millis(300));
            m.snapshots.is_empty()
        });
        assert!(quiet, "nobody looks");
    }
    #[test]
    fn the_network_is_counted_while_nobody_looks() {
        let m = Meter::start(0);
        (0..2).for_each(|_| _ = next(&m));
        m.set_resting(true);
        let own = (0..5).any(|_| {
            m.now();
            next(&m).procs.iter().any(|p| p.pid == std::process::id() && p.net.is_some())
        });
        assert!(own, "the history has nothing to add up");
    }
}
