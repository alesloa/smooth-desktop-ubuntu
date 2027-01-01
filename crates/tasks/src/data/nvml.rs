//! The library of the NVIDIA driver, if it is there. Its cards say nothing in `/sys`.
use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_uint, c_ulonglong, c_void, CStr};

type Device = *mut c_void;
type Get<T> = unsafe extern "C" fn(Device, *mut T) -> c_int;

pub struct Nvml {
    lib: *mut c_void,
    cards: HashMap<String, Device>,
    /// When the work of processes was asked for last, in its own count.
    since: u64,
}
// It may be used from any thread.
unsafe impl Send for Nvml {}

#[repr(C)]
#[derive(Default)]
struct Two<T> {
    a: T,
    b: T,
}
#[repr(C)]
#[derive(Default)]
struct Memory {
    total: c_ulonglong,
    free: c_ulonglong,
    used: c_ulonglong,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Sample {
    pid: c_uint,
    time: c_ulonglong,
    graphics: c_uint,
    memory: c_uint,
    encode: c_uint,
    decode: c_uint,
}
#[repr(C)]
struct Pci {
    old: [c_char; 16],
    domain: c_uint,
    bus: c_uint,
    device: c_uint,
    id: c_uint,
    sub: c_uint,
    bus_id: [c_char; 32],
}

/// A card right now. `None` is what this one does not say.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Card {
    pub name: String,
    pub load: f32,
    pub encode: f32,
    pub decode: f32,
    pub used: u64,
    pub total: u64,
    pub temp: Option<f32>,
    pub watts: Option<f32>,
    pub mhz: u32,
    pub procs: HashMap<u32, f32>,
}

impl Nvml {
    pub fn open() -> Option<Nvml> {
        Nvml::from(c"libnvidia-ml.so.1")
    }
    fn from(file: &CStr) -> Option<Nvml> {
        unsafe {
            let lib = libc::dlopen(file.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
            if lib.is_null() {
                return None;
            }
            let mut s = Nvml { lib, cards: HashMap::new(), since: 0 };
            let init: unsafe extern "C" fn() -> c_int = s.get(c"nvmlInit_v2")?;
            let count: unsafe extern "C" fn(*mut c_uint) -> c_int = s.get(c"nvmlDeviceGetCount_v2")?;
            let by: unsafe extern "C" fn(c_uint, *mut Device) -> c_int = s.get(c"nvmlDeviceGetHandleByIndex_v2")?;
            let pci: Get<Pci> = s.get(c"nvmlDeviceGetPciInfo_v3")?;
            let mut n = 0;
            if init() != 0 || count(&mut n) != 0 {
                return None;
            }
            for i in 0..n {
                let (mut d, mut p): (Device, Pci) = (std::ptr::null_mut(), std::mem::zeroed());
                if by(i, &mut d) == 0 && pci(d, &mut p) == 0 {
                    s.cards.insert(format!("{:04x}:{:02x}:{:02x}.0", p.domain, p.bus, p.device), d);
                }
            }
            Some(s)
        }
    }
    unsafe fn get<T: Copy>(&self, name: &CStr) -> Option<T> {
        const { assert!(size_of::<T>() == size_of::<*mut c_void>()) };
        let f = libc::dlsym(self.lib, name.as_ptr());
        (!f.is_null()).then(|| std::mem::transmute_copy(&f))
    }
    unsafe fn ask<T: Default>(&self, d: Device, name: &CStr) -> Option<T> {
        let f: Get<T> = self.get(name)?;
        let mut v = T::default();
        (f(d, &mut v) == 0).then_some(v)
    }
    pub fn read(&mut self, slot: &str) -> Option<Card> {
        let d = *self.cards.get(slot)?;
        let mut c = Card::default();
        unsafe {
            if let Some(name) = self.get::<unsafe extern "C" fn(Device, *mut c_char, c_uint) -> c_int>(c"nvmlDeviceGetName") {
                let mut b = [0 as c_char; 96];
                if name(d, b.as_mut_ptr(), b.len() as c_uint) == 0 {
                    c.name = CStr::from_ptr(b.as_ptr()).to_string_lossy().into_owned();
                }
            }
            c.load = self.ask::<Two<c_uint>>(d, c"nvmlDeviceGetUtilizationRates")?.a as f32;
            // With how many microseconds each value covers, which nobody needs.
            let coder = |name: &CStr| {
                let f: unsafe extern "C" fn(Device, *mut c_uint, *mut c_uint) -> c_int = self.get(name)?;
                let (mut v, mut over) = (0, 0);
                (f(d, &mut v, &mut over) == 0).then_some(v as f32)
            };
            c.encode = coder(c"nvmlDeviceGetEncoderUtilization").unwrap_or(0.0);
            c.decode = coder(c"nvmlDeviceGetDecoderUtilization").unwrap_or(0.0);
            if let Some(m) = self.ask::<Memory>(d, c"nvmlDeviceGetMemoryInfo") {
                (c.used, c.total) = (m.used, m.total);
            }
            c.watts = self.ask::<c_uint>(d, c"nvmlDeviceGetPowerUsage").map(|w| w as f32 / 1000.0);
            let of = |name: &CStr| {
                let f: unsafe extern "C" fn(Device, c_uint, *mut c_uint) -> c_int = self.get(name)?;
                let mut v = 0;
                (f(d, 0, &mut v) == 0).then_some(v)
            };
            c.temp = of(c"nvmlDeviceGetTemperature").map(|t| t as f32);
            c.mhz = of(c"nvmlDeviceGetClockInfo").unwrap_or(0);
            type Samples = unsafe extern "C" fn(Device, *mut Sample, *mut c_uint, c_ulonglong) -> c_int;
            if let Some(f) = self.get::<Samples>(c"nvmlDeviceGetProcessUtilization") {
                let mut all = [Sample::default(); 128];
                let mut n = all.len() as c_uint;
                if f(d, all.as_mut_ptr(), &mut n, self.since) == 0 {
                    for s in &all[..all.len().min(n as usize)] {
                        self.since = self.since.max(s.time);
                        // Names of its fields: 0 to 100, and nonsense for those that have ended.
                        let most = [s.graphics, s.encode, s.decode].into_iter().filter(|v| *v <= 100).max().unwrap_or(0);
                        let e = c.procs.entry(s.pid).or_default();
                        *e = e.max(most as f32);
                    }
                }
            }
        }
        Some(c)
    }
}
impl Drop for Nvml {
    fn drop(&mut self) {
        unsafe {
            if let Some(end) = self.get::<unsafe extern "C" fn() -> c_int>(c"nvmlShutdown") {
                end();
            }
            libc::dlclose(self.lib);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made like the header of NVIDIA says, by the compiler that linking needs anyway.
    const LIBRARY: &str = r#"
#include <string.h>
typedef struct { char old[16]; unsigned domain, bus, device, id, sub; char bus_id[32]; } Pci;
typedef struct { unsigned long long total, free, used; } Memory;
typedef struct { unsigned gpu, memory; } Use;
typedef struct { unsigned pid; unsigned long long time; unsigned sm, mem, enc, dec; } Sample;
static int card;
int nvmlInit_v2(void) { return 0; }
int nvmlShutdown(void) { return 0; }
int nvmlDeviceGetCount_v2(unsigned *n) { *n = 1; return 0; }
int nvmlDeviceGetHandleByIndex_v2(unsigned i, void **d) { *d = &card; return i; }
int nvmlDeviceGetPciInfo_v3(void *d, Pci *p) { memset(p, 0, sizeof *p); p->bus = 0x0a; strcpy(p->bus_id, "00000000:0A:00.0"); return d != &card; }
int nvmlDeviceGetName(void *d, char *name, unsigned n) { strncpy(name, "GeForce RTX 4070", n); return 0; }
int nvmlDeviceGetUtilizationRates(void *d, Use *u) { u->gpu = 42; u->memory = 7; return 0; }
int nvmlDeviceGetEncoderUtilization(void *d, unsigned *v, unsigned *us) { *v = 5; *us = 167000; return 0; }
int nvmlDeviceGetDecoderUtilization(void *d, unsigned *v, unsigned *us) { return 3; }
int nvmlDeviceGetMemoryInfo(void *d, Memory *m) { m->total = 12ull << 30; m->used = 3ull << 30; m->free = 9ull << 30; return 0; }
int nvmlDeviceGetPowerUsage(void *d, unsigned *mw) { *mw = 61500; return 0; }
int nvmlDeviceGetTemperature(void *d, unsigned which, unsigned *t) { *t = 48; return which; }
int nvmlDeviceGetClockInfo(void *d, unsigned which, unsigned *mhz) { *mhz = 1920; return which; }
int nvmlDeviceGetProcessUtilization(void *d, Sample *s, unsigned *n, unsigned long long since) {
    if (since >= 900) return 6;
    memset(s, 0, 3 * sizeof *s);
    s[0].pid = 10; s[0].time = 800; s[0].sm = 30;
    s[1].pid = 10; s[1].time = 900; s[1].sm = 12; s[1].enc = 35;
    s[2].pid = 11; s[2].time = 850; s[2].sm = 4000000000u;
    *n = 3;
    return 0;
}
"#;
    #[test]
    fn a_library_like_that_of_nvidia() {
        let dir = std::env::temp_dir().join(format!("smooth-nvml-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (code, lib) = (dir.join("ml.c"), dir.join("ml.so"));
        std::fs::write(&code, LIBRARY).unwrap();
        let made = std::process::Command::new("cc").args(["-shared", "-fPIC", "-o"]).args([&lib, &code]).status().unwrap();
        let path = std::ffi::CString::new(lib.to_str().unwrap()).unwrap();
        let n = Nvml::from(&path);
        std::fs::remove_dir_all(&dir).unwrap();
        let mut n = n.unwrap();
        assert!(made.success() && n.read("0000:01:00.0").is_none(), "another card");
        let c = n.read("0000:0a:00.0").unwrap();
        let procs = HashMap::from([(10, 35.0), (11, 0.0)]);
        let all = Card { name: "GeForce RTX 4070".into(), load: 42.0, encode: 5.0, decode: 0.0, used: 3 << 30, total: 12 << 30, temp: Some(48.0), watts: Some(61.5), mhz: 1920, procs };
        assert_eq!(c, all);
        assert!(n.read("0000:0a:00.0").unwrap().procs.is_empty(), "nothing since then");
        assert!(Nvml::from(c"no-such-library.so").is_none());
    }
}
