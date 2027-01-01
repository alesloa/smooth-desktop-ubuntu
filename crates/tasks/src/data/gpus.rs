//! Graphics cards and what thinks (NPUs). AMD says most in `/sys`, Intel only what each program does, NVIDIA has a library.
use super::file::{self, Kept};
use super::nvml::{self, Nvml};
use super::opens::{Cards, Work};
use super::{nets, push, Gpu, Series};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Readings of a card that does nothing until it is left alone, and for how long: asking would keep it awake.
const IDLE: u32 = 15;
const ALONE: u32 = 30;

pub struct Reader {
    all: Vec<One>,
    nvml: Option<Nvml>,
    looked: bool,
    /// What a chip takes that has the processor and the graphics in one.
    chip: Option<f32>,
}
struct One {
    g: Gpu,
    /// Names of engines as they are shown, by those of the driver.
    awake: Option<Kept>,
    busy: Option<Kept>,
    video: Option<Kept>,
    own: Option<Kept>,
    shared: Option<Kept>,
    temp: Option<Kept>,
    watts: Option<Kept>,
    hertz: Option<Kept>,
    /// Microseconds an NPU by Intel has worked.
    worked: Option<(Kept, u64)>,
    unified: bool,
    /// Processor and graphics are one chip.
    chip: bool,
    idle: u32,
}

impl Reader {
    pub fn new() -> Reader {
        Reader { all: vec![], nvml: None, looked: false, chip: None }
    }
    pub fn chip(&self) -> Option<f32> {
        self.chip
    }
    /// `work` is what the processes do with the cards. NVIDIA adds to it.
    pub fn read(&mut self, work: &mut Cards, secs: f64, slow: bool, ram: u64) -> Vec<Gpu> {
        if !self.looked {
            self.looked = true;
            self.all = cards();
        }
        let none = Work::default();
        let Reader { all, nvml, chip, .. } = self;
        for o in all.iter_mut() {
            let of = work.work.get(&o.g.location).unwrap_or(&none);
            let asleep = o.awake.as_ref().is_some_and(|k| k.text().is_some_and(|t| t == "suspended"));
            let mut loads: HashMap<&str, f32> = HashMap::new();
            for (name, percent) in &of.engines {
                let e = loads.entry(engine(name, o.unified)).or_default();
                *e = e.max(*percent);
            }
            let mut total = 0f32;
            if asleep {
                (o.g.mhz, o.g.temp, o.g.watts, o.g.mem_used) = (0, None, None, 0);
            } else if o.g.driver == "nvidia" {
                // After a while without work it is left alone, so that it can go to sleep.
                o.idle += 1;
                if o.idle <= IDLE || o.idle > IDLE + ALONE {
                    if nvml.is_none() && slow {
                        *nvml = Nvml::open();
                    }
                    if let Some(c) = nvml.as_mut().and_then(|n| n.read(&o.g.location)) {
                        if c.load > 0.0 || o.awake.is_none() || o.idle > IDLE + ALONE {
                            o.idle = 0;
                        }
                        total = c.load;
                        loads.extend([("3D", c.load), ("Video encode", c.encode), ("Video decode", c.decode)]);
                        take(&mut o.g, c, &mut work.procs);
                    }
                }
            } else {
                let n = |k: &Option<Kept>| k.as_ref().and_then(|k| k.number::<u64>());
                total = n(&o.busy).unwrap_or(0) as f32;
                if let Some(v) = n(&o.video).filter(|v| *v <= 100) {
                    let e = loads.entry(engine("enc", o.unified)).or_default();
                    *e = e.max(v as f32);
                }
                if let Some((k, was)) = &mut o.worked {
                    let now = k.number::<u64>().unwrap_or(*was);
                    if secs > 0.0 {
                        total = (now.saturating_sub(*was) as f64 / 1e4 / secs).min(100.0) as f32;
                    }
                    *was = now;
                }
                o.g.mem_used = n(&o.own).unwrap_or(of.own);
                o.g.shared_used = n(&o.shared).unwrap_or(of.shared);
                o.g.mhz = n(&o.hertz).map_or(0, |h| if h > 100_000 { (h / 1_000_000) as u32 } else { h as u32 });
                if slow {
                    o.g.temp = n(&o.temp).map(|t| t as f32 / 1000.0);
                }
                let watts = n(&o.watts).map(|w| w as f32 / 1e6);
                if o.chip {
                    *chip = watts;
                } else {
                    o.g.watts = watts;
                }
            }
            if o.g.shared_total == 0 && o.g.mem_total == 0 && !o.g.npu {
                // It takes what it needs from the memory of the computer.
                o.g.shared_total = ram;
            }
            // The busiest part counts, as in the original.
            o.g.load = loads.values().copied().fold(total, f32::max);
            for name in loads.keys() {
                if !o.g.engines.iter().any(|e| e.0 == *name) {
                    o.g.engines.push((name.to_string(), 0.0, Series::new()));
                }
            }
            if let Some(e) = o.g.engines.iter_mut().find(|e| e.0 == "3D") {
                // What programs of others do is only in the sum.
                let e3d = loads.entry("3D").or_default();
                *e3d = e3d.max(total);
                e.1 = *e3d;
            }
            for (name, now, q) in &mut o.g.engines {
                *now = loads.get(name.as_str()).copied().unwrap_or(0.0);
                if secs > 0.0 {
                    push(q, *now);
                }
            }
            if secs > 0.0 {
                let (used, all) = if o.g.mem_total > 0 { (o.g.mem_used, o.g.mem_total) } else { (o.g.shared_used, o.g.shared_total) };
                push(&mut o.g.s_load, o.g.load);
                push(&mut o.g.s_mem, 100.0 * used as f32 / all.max(1) as f32);
            }
        }
        all.iter().map(|o| o.g.clone()).collect()
    }
}
fn take(g: &mut Gpu, c: nvml::Card, procs: &mut HashMap<u32, f32>) {
    (g.mem_used, g.mem_total, g.temp, g.watts, g.mhz) = (c.used, c.total, c.temp, c.watts, c.mhz);
    if !c.name.is_empty() {
        g.name = if c.name.starts_with("NVIDIA") { c.name } else { format!("NVIDIA {}", c.name) };
    }
    for (pid, percent) in c.procs {
        let e = procs.entry(pid).or_default();
        *e = e.max(percent);
    }
}

/// How an engine is called here. `unified`: newer chips by AMD have one for all video, which the driver counts as the encoder.
fn engine(name: &str, unified: bool) -> &str {
    match name {
        "gfx" | "render" | "rcs" | "gpu" | "fragment" => "3D",
        "compute" | "ccs" => "Compute",
        "dma" | "copy" | "bcs" => "Copy",
        "enc" | "enc_1" | "dec" | "jpeg" if unified => "Video",
        "dec" | "jpeg" => "Video decode",
        "enc" | "enc_1" => "Video encode",
        "video" | "vcs" => "Video",
        "video-enhance" | "vecs" | "vpe" => "Video processing",
        n if n.starts_with("npu") => "NPU",
        n => n,
    }
}

fn cards() -> Vec<One> {
    let mut all = vec![];
    for n in file::names("/sys/class/drm") {
        if n.strip_prefix("card").is_some_and(|r| r.bytes().all(|b| b.is_ascii_digit())) {
            all.extend(about(&n, &Path::new("/sys/class/drm").join(&n).join("device"), false));
        }
    }
    for n in file::names("/sys/class/accel") {
        all.extend(about(&n, &Path::new("/sys/class/accel").join(&n).join("device"), true));
    }
    all
}
fn about(id: &str, dir: &Path, npu: bool) -> Option<One> {
    let uevent = file::text(dir.join("uevent"))?;
    let get = |k: &str| uevent.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('=')).unwrap_or_default().to_string();
    let driver = get("DRIVER");
    // Made up by programs, or what the screen hangs on before the real driver is there.
    if matches!(driver.as_str(), "" | "evdi" | "vkms" | "vgem" | "simple-framebuffer" | "simpledrm") {
        return None;
    }
    let keep = |n: &str| Kept::open(dir.join(n));
    let sensors = file::names(dir.join("hwmon")).first().map(|h| dir.join("hwmon").join(h)).unwrap_or_else(|| PathBuf::from("/nowhere"));
    let sensor = |n: &str| Kept::open(sensors.join(n));
    let slot = get("PCI_SLOT_NAME");
    let amd = driver == "amdgpu";
    let unified = amd && file::number::<u32>(dir.join("ip_discovery/die/0/UVD/0/major")).is_some_and(|v| v >= 4);
    let mut g = Gpu { id: id.into(), name: name(dir, &slot, npu), driver, npu, location: slot, ..Default::default() };
    g.mem_total = file::number(dir.join("mem_info_vram_total")).or_else(|| file::number(dir.join("lmem_total_bytes"))).unwrap_or(0);
    g.shared_total = file::number(dir.join("mem_info_gtt_total")).unwrap_or(0);
    let parts: &[&str] = match g.driver.as_str() {
        _ if npu => &[],
        "amdgpu" if unified => &["3D", "Copy", "Compute", "Video"],
        "amdgpu" => &["3D", "Copy", "Video encode", "Video decode"],
        "i915" | "xe" => &["3D", "Copy", "Video", "Video processing"],
        "nvidia" => &["3D", "Video encode", "Video decode"],
        _ => &["3D"],
    };
    g.engines = parts.iter().map(|p| (p.to_string(), 0.0, Series::new())).collect();
    let worked = keep("npu_busy_time_us").map(|k| {
        let was = k.number().unwrap_or(0);
        (k, was)
    });
    // The second number of the version says for what kind of chip its table of measures is made.
    let chip = amd && std::fs::read(dir.join("gpu_metrics")).is_ok_and(|b| matches!(b.get(2), Some(2 | 3)));
    Some(One {
        awake: keep("power/runtime_status").filter(|_| file::text(dir.join("power/control")).is_some_and(|c| c == "auto")),
        busy: keep("gpu_busy_percent"),
        video: keep("vcn_busy_percent"),
        own: keep("mem_info_vram_used"),
        shared: keep("mem_info_gtt_used").or_else(|| keep("npu_memory_utilization")),
        temp: sensor("temp1_input"),
        watts: sensor("power1_average").or_else(|| sensor("power1_input")),
        hertz: sensor("freq1_input").or_else(|| keep("npu_current_frequency_mhz")).or_else(|| keep(&format!("drm/{id}/gt_act_freq_mhz"))).or_else(|| keep("tile0/gt0/freq0/act_freq")),
        worked,
        unified,
        chip,
        idle: 0,
        g,
    })
}
fn name(dir: &Path, slot: &str, npu: bool) -> String {
    let id = |n: &str| file::text(dir.join(n)).unwrap_or_default().trim_start_matches("0x").to_uppercase();
    let maker = id("vendor");
    if npu && maker == "1022" {
        return "AMD Ryzen AI".into();
    }
    if maker == "1002" {
        if let Some(n) = file::text("/usr/share/libdrm/amdgpu.ids").and_then(|t| marketing(&t, &id("device"), &id("revision"))) {
            return n;
        }
    }
    let notes = file::text(format!("/run/udev/data/+pci:{slot}")).unwrap_or_default();
    nets::card(&notes).map(|n| brackets(&n)).unwrap_or_else(|| file::text(dir.join("of_node/compatible")).unwrap_or_else(|| if npu { "NPU" } else { "GPU" }.into()))
}
/// `1900, C5, AMD Radeon 780M Graphics`, with a tab after each comma.
fn marketing(list: &str, device: &str, revision: &str) -> Option<String> {
    list.lines().find_map(|l| {
        let mut it = l.split(',').map(str::trim);
        (it.next()? == device && it.next()? == revision).then(|| it.next().map(String::from))?
    })
}
/// `NVIDIA GA104 [GeForce RTX 3070]`: what is sold stands in the brackets.
fn brackets(n: &str) -> String {
    match n.split_once(" [").and_then(|(a, b)| Some((a, b.split_once(']')?.0))) {
        Some((chip, sold)) => format!("{} {sold}", chip.split(' ').next().unwrap_or_default()),
        None => n.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_graphics_cards() {
        let list = "# List\n1.0.0\n1900,\tC4,\tAMD Radeon 780M Graphics\n1900,\tC6,\tAMD Radeon 760M Graphics\n";
        assert_eq!(marketing(list, "1900", "C6").as_deref(), Some("AMD Radeon 760M Graphics"));
        assert_eq!(marketing(list, "1901", "C6"), None);
        assert_eq!(brackets("NVIDIA GA104 [GeForce RTX 3070]"), "NVIDIA GeForce RTX 3070");
        assert_eq!(brackets("Intel TigerLake-LP GT2 [Iris Xe Graphics]"), "Intel Iris Xe Graphics");
        assert_eq!(brackets("Intel Meteor Lake NPU"), "Intel Meteor Lake NPU");
    }
    #[test]
    fn engines_have_one_name_for_all_makers() {
        assert_eq!(["gfx", "render", "rcs"].map(|n| engine(n, false)), ["3D"; 3]);
        assert_eq!((engine("enc", true), engine("enc", false), engine("vecs", false), engine("other", false)), ("Video", "Video encode", "Video processing", "other"));
    }
    #[test]
    fn what_programs_do_adds_up_to_the_card() {
        let mut r = Reader::new();
        let mut work = Cards::default();
        let all = r.read(&mut work, 0.0, true, 1 << 30);
        for g in &all {
            assert!(!g.name.is_empty() && !g.driver.is_empty() && g.s_load.is_empty(), "{g:?}");
            let busy = Work { engines: [("gfx".to_string(), 40.0)].into(), ..Default::default() };
            work.work.insert(g.location.clone(), busy);
        }
        for g in r.read(&mut work, 1.0, true, 1 << 30) {
            assert!(g.load >= 40.0 && g.s_load.len() == 1 && g.engines.iter().any(|e| e.0 == "3D" && e.1 >= 40.0), "{g:?}");
        }
    }
}
