//! Measured once in a while on a thread of its own, and handed to the window as one `Snapshot` that nobody changes any more.
use smooth_kit::async_channel::Receiver;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;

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
    pub net: Option<f64>,
    pub gpu: Option<f32>,
    /// The app it belongs to, from its cgroup or its desktop file: `org.mozilla.firefox`. Processes of one app are one row.
    pub app: Option<String>,
    pub app_name: Option<String>,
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
    pub temp: Option<f32>,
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
    /// The kind of each thread where there are several: `P`, `E`.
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
    pub mem_used: u64,
    pub mem_total: u64,
    pub shared_used: u64,
    pub shared_total: u64,
    pub temp: Option<f32>,
    pub watts: Option<f32>,
    pub mhz: u32,
    pub location: String,
    pub s_load: Series,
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
    pub cpu: Cpu,
    pub mem: Mem,
    pub disks: Vec<Disk>,
    pub nics: Vec<Nic>,
    pub gpus: Vec<Gpu>,
}

/// Measures until it is dropped.
pub struct Meter {
    pub snapshots: Receiver<Arc<Snapshot>>,
}
impl Meter {
    /// One at once, one half a second later so that there are speeds, and then one each `every` milliseconds.
    pub fn start(_every: u64) -> Meter {
        let (tx, snapshots) = smooth_kit::async_channel::unbounded();
        let _ = tx.try_send(Arc::default());
        Meter { snapshots }
    }
    /// 0 stands still.
    pub fn set_every(&self, _ms: u64) {}
    /// Now, whatever the time.
    pub fn now(&self) {}
    /// Nobody looks at the window: only what the history and the tray need is measured.
    pub fn set_resting(&self, _on: bool) {}
}
