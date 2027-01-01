//! Memory, from `/proc/meminfo`. What the modules are is only for root to read, but udev has noted it when the computer started.
use super::file::{self, Kept};
use super::{push, Mem};
use std::collections::HashMap;

pub struct Reader {
    info: Option<Kept>,
    zram: Vec<Kept>,
    now: Mem,
}
impl Reader {
    pub fn new() -> Reader {
        let mut now = Mem::default();
        if let Some(t) = file::text("/run/udev/data/+dmi:id") {
            modules(&t, &mut now);
        }
        let zram = file::names("/sys/block").iter().filter(|n| n.starts_with("zram")).filter_map(|n| Kept::open(format!("/sys/block/{n}/mm_stat"))).collect();
        Reader { info: Kept::open("/proc/meminfo"), zram, now }
    }
    pub fn read(&mut self, buf: &mut Vec<u8>, first: bool) -> Mem {
        if let Some(k) = &self.info {
            parse(&String::from_utf8_lossy(k.once(buf)), &mut self.now);
        }
        self.now.zram = self.zram.iter().filter_map(|k| std::str::from_utf8(k.once(buf)).ok()?.split_whitespace().nth(2)?.parse::<u64>().ok()).sum();
        if !first {
            push(&mut self.now.s_used, 100.0 * self.now.used as f32 / self.now.total.max(1) as f32);
        }
        self.now.clone()
    }
}

/// `used` is what programs cannot have without something being put away, as `free` counts it.
fn parse(text: &str, m: &mut Mem) {
    let all: HashMap<&str, u64> = text
        .lines()
        .filter_map(|l| {
            let (name, rest) = l.split_once(':')?;
            Some((name, rest.split_whitespace().next()?.parse::<u64>().ok()? * 1024))
        })
        .collect();
    let get = |k: &str| all.get(k).copied().unwrap_or(0);
    m.total = get("MemTotal");
    m.free = get("MemFree");
    m.cached = get("Cached") + get("SReclaimable");
    m.buffers = get("Buffers");
    // Kernels before 3.14 do not say what is available.
    let available = all.get("MemAvailable").copied().unwrap_or(m.free + m.cached + m.buffers);
    m.used = m.total.saturating_sub(available);
    m.dirty = get("Dirty") + get("Writeback");
    m.shared = get("Shmem");
    m.slab = get("Slab");
    m.committed = get("Committed_AS");
    m.limit = get("CommitLimit");
    m.swap_total = get("SwapTotal");
    m.swap_used = m.swap_total.saturating_sub(get("SwapFree"));
}

/// `E:MEMORY_DEVICE_0_TYPE=DDR5` and so on, in the notes of udev.
fn modules(text: &str, m: &mut Mem) {
    let all: HashMap<&str, &str> = text.lines().filter_map(|l| l.strip_prefix("E:MEMORY_")?.split_once('=')).collect();
    let there = all.get("ARRAY_NUM_DEVICES").and_then(|n| n.parse().ok()).unwrap_or(0u32);
    let mut used = 0;
    for i in 0..there.max(64) {
        let get = |k: &str| all.get(format!("DEVICE_{i}_{k}").as_str()).copied();
        // An empty slot has no size.
        if get("SIZE").and_then(|s| s.parse::<u64>().ok()).unwrap_or(0) == 0 || get("PRESENT") == Some("0") {
            continue;
        }
        used += 1;
        if used == 1 {
            let known = |k: &str| get(k).filter(|v| !matches!(*v, "Unknown" | "Other" | "<OUT OF SPEC>")).unwrap_or_default().to_string();
            (m.kind, m.form) = (known("TYPE"), known("FORM_FACTOR"));
            m.speed = get("CONFIGURED_SPEED_MTS").or(get("SPEED_MTS")).and_then(|s| s.parse().ok()).unwrap_or(0);
        }
    }
    m.slots = (used, there.max(used));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_is_counted_as_free_does() {
        let mut m = Mem::default();
        parse("MemTotal:       1000 kB\nMemFree:         100 kB\nMemAvailable:    600 kB\nBuffers:          50 kB\nCached:          300 kB\nSReclaimable:     40 kB\nShmem: 20 kB\nSwapTotal: 80 kB\nSwapFree: 30 kB\nHugePages_Total:       0\nDirty: 3 kB\nWriteback: 1 kB\n", &mut m);
        assert_eq!((m.total, m.used, m.free), (1000 << 10, 400 << 10, 100 << 10));
        assert_eq!((m.cached, m.buffers, m.shared, m.swap_used, m.dirty), (340 << 10, 50 << 10, 20 << 10, 50 << 10, 4 << 10));
        parse("MemTotal: 1000 kB\nMemFree: 100 kB\nBuffers: 50 kB\nCached: 300 kB\n", &mut m);
        assert_eq!(m.used, 550 << 10, "an old kernel");
    }
    #[test]
    fn modules_of_the_notes_of_udev() {
        let mut m = Mem::default();
        modules("I:1\nE:MEMORY_ARRAY_NUM_DEVICES=4\nE:MEMORY_DEVICE_0_PRESENT=0\nE:MEMORY_DEVICE_0_TYPE=Unknown\nE:MEMORY_DEVICE_1_SIZE=17179869184\nE:MEMORY_DEVICE_1_TYPE=DDR4\nE:MEMORY_DEVICE_1_FORM_FACTOR=DIMM\nE:MEMORY_DEVICE_1_SPEED_MTS=3600\nE:MEMORY_DEVICE_1_CONFIGURED_SPEED_MTS=3200\nE:MEMORY_DEVICE_3_SIZE=17179869184\n", &mut m);
        assert_eq!((m.kind.as_str(), m.form.as_str(), m.speed, m.slots), ("DDR4", "DIMM", 3200, (2, 4)));
        let mut none = Mem::default();
        modules("E:ID_VENDOR=x\n", &mut none);
        assert_eq!((none.slots, none.kind.as_str()), ((0, 0), ""));
    }
}
