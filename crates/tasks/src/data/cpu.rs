//! The processor: load from `/proc/stat`, the rest from `/sys`.
use super::file::{self, Kept};
use super::{push, Cpu, Series};
use std::collections::HashSet;
use std::path::PathBuf;

const CPUS: &str = "/sys/devices/system/cpu";

pub struct Reader {
    stat: Option<Kept>,
    speeds: Vec<Kept>,
    temp: Option<Kept>,
    uptime: Option<Kept>,
    load: Option<Kept>,
    files: Option<Kept>,
    energy: Option<(Kept, u64, u64)>,
    was: Vec<Times>,
    now: Cpu,
}
/// Ticks since the start.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Times {
    idle: u64,
    kernel: u64,
    irq: u64,
    all: u64,
}
impl Times {
    /// Percent since `was`, and the part of the kernel.
    fn load(self, was: Times) -> (f32, f32) {
        let all = self.all.saturating_sub(was.all);
        if all == 0 {
            return (0.0, 0.0);
        }
        let part = |n: u64| (100.0 * n as f64 / all as f64).clamp(0.0, 100.0) as f32;
        // Waiting for disks can go backwards, so the busy time is what is left.
        let idle = self.idle.saturating_sub(was.idle).min(all);
        (part(all - idle), part(self.kernel.saturating_sub(was.kernel)))
    }
    fn irq(self, was: Times) -> f32 {
        let all = self.all.saturating_sub(was.all).max(1);
        (100.0 * self.irq.saturating_sub(was.irq) as f64 / all as f64).clamp(0.0, 100.0) as f32
    }
}
/// The first is that of all together.
fn times(text: &str) -> Vec<Times> {
    text.lines()
        .take_while(|l| l.starts_with("cpu"))
        .map(|l| {
            let mut n = [0u64; 8];
            for (to, s) in n.iter_mut().zip(l.split_ascii_whitespace().skip(1)) {
                *to = s.parse().unwrap_or(0);
            }
            // user nice system idle iowait irq softirq steal; the time of guests is in `user` already.
            Times { idle: n[3] + n[4], kernel: n[2] + n[5] + n[6], irq: n[5] + n[6], all: n.iter().sum() }
        })
        .collect()
}

impl Reader {
    pub fn new() -> Reader {
        let now = about();
        let speeds = (0..now.threads).filter_map(|i| Kept::open(format!("{CPUS}/cpu{i}/cpufreq/scaling_cur_freq"))).collect();
        let energy = ["intel-rapl:0", "amd-rapl:0"].iter().find_map(|d| {
            let dir = PathBuf::from("/sys/class/powercap").join(d);
            Some((Kept::open(dir.join("energy_uj"))?, 0, file::number(dir.join("max_energy_range_uj")).unwrap_or(0)))
        });
        Reader {
            stat: Kept::open("/proc/stat"),
            speeds,
            temp: sensor(),
            uptime: Kept::open("/proc/uptime"),
            load: Kept::open("/proc/loadavg"),
            files: Kept::open("/proc/sys/fs/file-nr"),
            energy,
            was: vec![],
            now,
        }
    }
    pub fn threads(&self) -> u32 {
        self.now.threads
    }
    /// `slow`: also what changes slowly.
    pub fn read(&mut self, buf: &mut Vec<u8>, secs: f64, first: bool, slow: bool) -> Cpu {
        let c = &mut self.now;
        if let Some(k) = &self.stat {
            let now = times(&String::from_utf8_lossy(k.once(buf)));
            if !first && now.len() == self.was.len() && !now.is_empty() {
                (c.load, c.kernel) = now[0].load(self.was[0]);
                // One second says little: a single download is enough.
                c.irq += (now[0].irq(self.was[0]) - c.irq) * (secs as f32 / 10.0).clamp(0.0, 1.0);
                push(&mut c.s_load, c.load);
                push(&mut c.s_kernel, c.kernel);
                c.each.resize_with(now.len() - 1, Series::new);
                c.each_kernel.resize_with(now.len() - 1, Series::new);
                for (i, (n, w)) in now.iter().zip(&self.was).skip(1).enumerate() {
                    let (all, kernel) = n.load(*w);
                    push(&mut c.each[i], all);
                    push(&mut c.each_kernel[i], kernel);
                }
            } else if !self.was.is_empty() && now.len() != self.was.len() {
                // A processor was switched on or off: the graphs would stand at the wrong ones.
                (c.each, c.each_kernel) = Default::default();
                c.threads = now.len().saturating_sub(1) as u32;
            }
            self.was = now;
        }
        if !self.speeds.is_empty() {
            let (sum, n) = self.speeds.iter().filter_map(|k| k.number::<u64>()).fold((0, 0), |a, v| (a.0 + v, a.1 + 1));
            c.mhz = (sum / n.max(1) / 1000) as u32;
        } else if slow {
            c.mhz = file::text("/proc/cpuinfo").map_or(0, |t| average_mhz(&t));
        }
        if slow {
            c.temp = self.temp.as_ref().and_then(|k| k.number::<f32>()).map(|t| t / 1000.0);
        }
        if let Some((k, was, range)) = &mut self.energy {
            if let Some(now) = k.number::<u64>() {
                let used = if now >= *was { now - *was } else { now + *range - *was };
                c.watts = (*was > 0 && secs > 0.0).then(|| (used as f64 / 1e6 / secs) as f32);
                *was = now;
            }
        }
        let mut words = |k: &Option<Kept>| k.as_ref().map(|k| String::from_utf8_lossy(k.once(buf)).split_whitespace().map(String::from).collect::<Vec<_>>()).unwrap_or_default();
        c.uptime = words(&self.uptime).first().and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0) as u64;
        c.handles = words(&self.files).first().and_then(|s| s.parse().ok()).unwrap_or(0);
        let load = words(&self.load);
        for (to, s) in c.average.iter_mut().zip(&load) {
            *to = s.parse().unwrap_or(0.0);
        }
        c.threads_all = load.get(3).and_then(|s| s.split_once('/')?.1.parse().ok()).unwrap_or(0);
        c.clone()
    }
}

/// What does not change while the computer runs.
fn about() -> Cpu {
    let mut c = Cpu::default();
    names(&file::text("/proc/cpuinfo").unwrap_or_default(), &mut c);
    let online = file::list(&file::text(format!("{CPUS}/online")).unwrap_or_default());
    if !online.is_empty() {
        c.threads = online.len() as u32;
    }
    let of = |i: usize, name: &str| file::text(format!("{CPUS}/cpu{i}/{name}"));
    let (mut cores, mut sockets) = (HashSet::new(), HashSet::new());
    let mut caches = HashSet::new();
    for &i in &online {
        sockets.insert(of(i, "topology/physical_package_id"));
        cores.insert(of(i, "topology/core_cpus_list").or_else(|| of(i, "topology/thread_siblings_list")));
        for d in file::names(format!("{CPUS}/cpu{i}/cache")).iter().filter(|d| d.starts_with("index")) {
            let get = |n: &str| of(i, &format!("cache/{d}/{n}"));
            let (Some(level), Some(size)) = (get("level").and_then(|l| l.parse::<usize>().ok()), get("size")) else { continue };
            // Each one once, however many threads share it.
            if (1..=3).contains(&level) && caches.insert((level, get("type"), get("shared_cpu_list"))) {
                c.cache[level - 1] += bytes(&size);
            }
        }
    }
    c.cores = cores.len().max(1) as u32;
    c.sockets = sockets.len().max(1) as u32;
    let mhz = |name: &str| online.iter().filter_map(|&i| of(i, name)?.parse::<u32>().ok()).max();
    c.max_mhz = mhz("cpufreq/cpuinfo_max_freq").map_or(0, |k| k / 1000);
    if let Some(base) = mhz("cpufreq/base_frequency").map(|k| k / 1000).or_else(|| mhz("acpi_cppc/nominal_freq")).filter(|m| *m > 0) {
        c.base_mhz = base;
    }
    if c.base_mhz == 0 {
        c.base_mhz = c.max_mhz;
    }
    c.kinds = kinds(&online);
    c
}
/// `512K`
fn bytes(s: &str) -> u64 {
    let n = s.trim_end_matches(|c: char| !c.is_ascii_digit());
    let by = match s.as_bytes().last() {
        Some(b'K') => 1 << 10,
        Some(b'M') => 1 << 20,
        Some(b'G') => 1 << 30,
        _ => 1,
    };
    n.parse::<u64>().unwrap_or(0) * by
}
/// Name, threads, base speed and virtualization from `/proc/cpuinfo`.
fn names(text: &str, c: &mut Cpu) {
    let get = |k: &str| text.lines().find_map(|l| l.split_once(':').filter(|(n, _)| n.trim() == k).map(|(_, v)| v.trim()));
    let name = get("model name").or(get("Model")).or(get("Hardware")).unwrap_or_default();
    // `@ 3.60GHz` is the base speed of older ones by Intel.
    let (name, at) = name.split_once(" @ ").unwrap_or((name, ""));
    c.base_mhz = at.strip_suffix("GHz").and_then(|g| g.trim().parse::<f32>().ok()).map_or(0, |g| (g * 1000.0).round() as u32);
    c.name = name.replace("(R)", "").replace("(TM)", "").replace("(tm)", "").replace(" CPU", "").split_whitespace().collect::<Vec<_>>().join(" ");
    c.threads = text.lines().filter(|l| l.starts_with("processor")).count() as u32;
    c.virt = get("flags").or(get("Features")).is_some_and(|f| f.split_whitespace().any(|w| w == "svm" || w == "vmx"));
}
fn average_mhz(text: &str) -> u32 {
    let all: Vec<f32> = text.lines().filter(|l| l.starts_with("cpu MHz")).filter_map(|l| l.split_once(':')?.1.trim().parse().ok()).collect();
    (all.iter().sum::<f32>() / all.len().max(1) as f32) as u32
}
/// Empty where all are of one kind.
fn kinds(online: &[usize]) -> Vec<char> {
    let cpus = |of: &str| file::text(format!("/sys/devices/{of}/cpus")).map(|t| file::list(&t)).unwrap_or_default();
    let (small, low) = (cpus("cpu_atom"), cpus("cpu_lowpower"));
    if !small.is_empty() || !low.is_empty() {
        let far = |i: usize| !file::names(format!("{CPUS}/cpu{i}/cache")).iter().any(|d| file::number::<u32>(format!("{CPUS}/cpu{i}/cache/{d}/level")) == Some(3));
        return by_place(online, &small, &low, far);
    }
    // ARM, and processors of AMD with small cores, say how strong each one is.
    let of = |n: &str| online.iter().map(|i| file::number::<u32>(format!("{CPUS}/cpu{i}/{n}"))).collect::<Option<Vec<_>>>();
    let strength = of("cpu_capacity").or_else(|| file::text("/proc/cpuinfo")?.contains("amd_htr_cores").then(|| of("cpufreq/cpuinfo_max_freq"))?);
    strength.map(|s| by_strength(&s)).unwrap_or_default()
}
/// Of Intel. Small cores that stand apart from the large cache (`far`) are those for the lowest power.
fn by_place(online: &[usize], small: &[usize], low: &[usize], far: impl Fn(usize) -> bool) -> Vec<char> {
    let shared = online.iter().any(|i| !far(*i));
    online
        .iter()
        .map(|i| {
            if low.contains(i) || small.contains(i) && shared && far(*i) {
                'L'
            } else if small.contains(i) {
                'E'
            } else {
                'P'
            }
        })
        .collect()
}
fn by_strength(all: &[u32]) -> Vec<char> {
    let top = all.iter().copied().max().unwrap_or(0) as f32;
    let kinds: Vec<char> = all.iter().map(|s| if (*s as f32) < top * 0.85 { 'E' } else { 'P' }).collect();
    if kinds.contains(&'E') {
        kinds
    } else {
        vec![]
    }
}

/// The sensor of the processor itself.
fn sensor() -> Option<Kept> {
    for h in file::names("/sys/class/hwmon") {
        let dir = PathBuf::from("/sys/class/hwmon").join(h);
        let Some(name) = file::text(dir.join("name")) else { continue };
        if !matches!(name.as_str(), "k10temp" | "zenpower" | "coretemp" | "cpu_thermal" | "k8temp" | "via_cputemp") {
            continue;
        }
        let label = |i: u32| file::text(dir.join(format!("temp{i}_label"))).unwrap_or_default();
        let best = (1..=12).find(|i| ["Tdie", "Tctl", "Package id 0"].contains(&label(*i).as_str())).unwrap_or(1);
        if let Some(k) = Kept::open(dir.join(format!("temp{best}_input"))) {
            return Some(k);
        }
    }
    let zone = file::names("/sys/class/thermal").into_iter().find(|z| file::text(format!("/sys/class/thermal/{z}/type")).is_some_and(|t| t == "x86_pkg_temp" || t.starts_with("cpu")))?;
    Kept::open(format!("/sys/class/thermal/{zone}/temp"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_is_what_is_not_idle() {
        let a = times("cpu  100 0 50 800 50 0 0 0 0 0\ncpu0 100 0 50 800 50 0 0 0 0 0\nintr 1 2\n");
        let b = times("cpu  130 10 70 860 70 5 5 0 9 0\ncpu0 130 10 70 860 70 5 5 0 9 0\nintr 1 2\n");
        assert_eq!(a.len(), 2);
        let (load, kernel) = b[0].load(a[0]);
        assert!((load - 46.67).abs() < 0.01 && (kernel - 20.0).abs() < 0.01, "{load} {kernel}");
        assert!((b[0].irq(a[0]) - 6.67).abs() < 0.01 && a[0].irq(b[0]) == 0.0);
        assert_eq!(a[0].load(a[0]), (0.0, 0.0));
        assert_eq!(a[0].load(b[0]), (0.0, 0.0), "backwards after a sleep");
    }
    #[test]
    fn names_of_processors() {
        let mut c = Cpu::default();
        names("processor\t: 0\nmodel name\t: Intel(R) Core(TM) i7-9700K CPU @ 3.60GHz\nflags\t\t: fpu vmx sse\nprocessor\t: 1\nmodel name\t: x\n", &mut c);
        assert_eq!((c.name.as_str(), c.base_mhz, c.threads, c.virt), ("Intel Core i7-9700K", 3600, 2, true));
        names("processor : 0\nmodel name : AMD Ryzen 7 8845HS w/ Radeon 780M Graphics\nflags : fpu\n", &mut c);
        assert_eq!((c.name.as_str(), c.base_mhz, c.virt), ("AMD Ryzen 7 8845HS w/ Radeon 780M Graphics", 0, false));
        assert_eq!(average_mhz("cpu MHz\t\t: 1000.5\ncpu MHz\t\t: 3000.5\n"), 2000);
    }
    #[test]
    fn caches_and_kinds() {
        assert_eq!((bytes("32K"), bytes("16M"), bytes("7")), (32 << 10, 16 << 20, 7));
        assert_eq!(by_strength(&[1024, 1024, 400, 400]), ['P', 'P', 'E', 'E']);
        assert!(by_strength(&[5137, 5137, 5000]).is_empty());
        let all = [0, 1, 2, 3, 4, 5];
        assert_eq!(by_place(&all, &[2, 3, 4, 5], &[], |i| i > 3), ['P', 'P', 'E', 'E', 'L', 'L'], "they are small ones without the large cache");
        assert_eq!(by_place(&all, &[2, 3], &[4, 5], |i| i > 3), ['P', 'P', 'E', 'E', 'L', 'L'], "the kernel counts them apart");
        assert_eq!(by_place(&all, &[2, 3, 4, 5], &[], |_| true), ['P', 'P', 'E', 'E', 'E', 'E'], "nobody knows the caches");
    }
}
