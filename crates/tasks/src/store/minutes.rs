//! What the whole computer did in each minute, and which program was the busiest: a line a minute, a small file a day.
//! Lines are only ever added to a file, a few at a time.
use super::history::{date, files, FOLDER};
use super::lock;
use crate::data::Snapshot;
use smooth_kit::store;
use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::sync::Mutex;

const END: &str = ".tsv";
/// Days.
const KEEP: i32 = 7;
/// Minutes that wait for the disk together.
const WAIT: usize = 3;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Minute {
    /// Its first second, since 1970.
    pub at: i64,
    /// How much of it was seen: the program can have been started in the middle.
    pub secs: f32,
    /// Percent, on average.
    pub cpu: f32,
    pub mem: f32,
    /// Bytes.
    pub disk: u64,
    pub net: u64,
    /// Who took the most processor time.
    pub top: String,
}
impl Minute {
    fn line(&self) -> String {
        let top = self.top.replace(['\t', '\n', '\r'], " ");
        format!("{}\t{:.1}\t{:.1}\t{:.1}\t{}\t{}\t{top}\n", self.at, self.secs, self.cpu, self.mem, self.disk, self.net)
    }
    /// Nothing for a line that a crash has cut off.
    fn parse(line: &str) -> Option<Minute> {
        let mut v = line.splitn(7, '\t');
        let m = Minute {
            at: v.next()?.parse().ok()?,
            secs: v.next()?.parse().ok()?,
            cpu: v.next()?.parse().ok()?,
            mem: v.next()?.parse().ok()?,
            disk: v.next()?.parse().ok()?,
            net: v.next()?.parse().ok()?,
            top: v.next()?.into(),
        };
        (m.at % 60 == 0 && m.secs > 0.0 && m.cpu.is_finite() && m.mem.is_finite()).then_some(m)
    }
    fn add(&mut self, o: &Minute) {
        let all = self.secs + o.secs;
        let mean = |a: f32, b: f32| if all > 0.0 { (a * self.secs + b * o.secs) / all } else { 0.0 };
        (self.cpu, self.mem) = (mean(self.cpu, o.cpu), mean(self.mem, o.mem));
        // The program of the longer part.
        if self.top.is_empty() || o.secs > self.secs && !o.top.is_empty() {
            self.top.clone_from(&o.top);
        }
        self.secs = all;
        self.disk += o.disk;
        self.net += o.net;
    }
}
fn of(s: &Snapshot, at: i64) -> Minute {
    let sum = |v: f64| if v.is_finite() && v > 0.0 { (v * f64::from(s.secs)) as u64 } else { 0 };
    Minute {
        at,
        secs: s.secs,
        cpu: s.cpu.load,
        mem: if s.mem.total > 0 { s.mem.used as f32 * 100.0 / s.mem.total as f32 } else { 0.0 },
        disk: sum(s.disks.iter().map(|d| d.read + d.write).sum()),
        // What goes through a VPN goes through a real card as well.
        net: sum(s.nics.iter().filter(|n| n.kind != "VPN").map(|n| n.down + n.up).sum()),
        top: String::new(),
    }
}

/// The minute that is going on, and those that are not on the disk yet.
#[derive(Default)]
struct Now {
    date: String,
    minute: Minute,
    /// Processor time of the programs in this minute.
    busy: HashMap<String, f32>,
    wait: Vec<Minute>,
}
impl Now {
    fn so_far(&self) -> Option<Minute> {
        let top = self.busy.iter().max_by(|a, b| a.1.total_cmp(b.1).then_with(|| b.0.cmp(a.0))).map(|b| b.0.clone());
        (self.minute.secs > 0.0).then(|| Minute { top: top.unwrap_or_default(), ..self.minute.clone() })
    }
    fn close(&mut self) {
        self.wait.extend(self.so_far());
        self.minute = Minute::default();
        self.busy.clear();
    }
    fn write(&mut self) {
        let text: String = self.wait.drain(..).map(|m| m.line()).collect();
        if text.is_empty() {
            return;
        }
        let file = store::dir().join(FOLDER).join(format!("{}{END}", self.date));
        let _ = std::fs::create_dir_all(store::dir().join(FOLDER));
        let done = std::fs::OpenOptions::new().append(true).create(true).open(&file).and_then(|mut f| f.write_all(text.as_bytes()));
        if let Err(e) = done {
            eprintln!("cannot keep {}: {e}", file.display());
        }
    }
}
static NOW: Mutex<Option<Now>> = Mutex::new(None);

/// Adds a reading. `unix`: when it was.
pub(super) fn add(s: &Snapshot, unix: i64, date: &str, oldest: &str) {
    // The first one has nothing to compare with.
    if !(s.secs.is_finite() && s.secs > 0.0) {
        return;
    }
    let mut now = lock(&NOW);
    let now = now.get_or_insert_with(Now::default);
    let at = unix - unix.rem_euclid(60);
    if now.minute.at != at {
        now.close();
    }
    if now.date != date {
        now.close();
        now.write();
        now.date = date.into();
        for (_, file) in files(END).iter().filter(|(d, _)| d.as_str() < oldest) {
            let _ = std::fs::remove_file(file);
        }
    }
    if now.wait.len() >= WAIT {
        now.write();
    }
    now.minute.at = at;
    now.minute.add(&of(s, at));
    for p in s.procs.iter().filter(|p| p.cpu > 0.0 && p.pid > 2 && p.ppid != 2) {
        let name = p.app_name.as_ref().unwrap_or(&p.name);
        match now.busy.get_mut(name) {
            Some(b) => *b += p.cpu * s.secs,
            None => drop(now.busy.insert(name.clone(), p.cpu * s.secs)),
        }
    }
}
/// The day before which nothing is kept.
pub(super) fn oldest() -> String {
    date(KEEP - 1)
}
/// All that is kept, the newest first. Each minute is there once, also when the program was started again in it.
pub fn minutes() -> Vec<Minute> {
    let mut all: BTreeMap<i64, Minute> = BTreeMap::new();
    let mut put = |m: Minute| {
        all.entry(m.at).and_modify(|o| o.add(&m)).or_insert(m);
    };
    // Held while the files are read, or those that go to the disk now would be seen twice or not at all.
    let now = lock(&NOW);
    for (_, file) in files(END) {
        let text = std::fs::read(&file).unwrap_or_default();
        String::from_utf8_lossy(&text).lines().filter_map(Minute::parse).for_each(&mut put);
    }
    if let Some(n) = now.as_ref() {
        n.wait.iter().cloned().chain(n.so_far()).for_each(&mut put);
    }
    all.into_values().rev().collect()
}
pub(super) fn forget() {
    let mut now = lock(&NOW);
    *now = None;
    for (_, file) in files(END) {
        if let Err(e) = std::fs::remove_file(&file) {
            eprintln!("cannot delete {}: {e}", file.display());
        }
    }
}
pub(super) fn flush() {
    if let Ok(mut n) = NOW.try_lock() {
        n.iter_mut().for_each(|n| {
            n.close();
            n.write();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{Cpu, Disk, Mem, Nic, Proc};

    fn seen(load: f32, procs: &[(&str, f32)]) -> Snapshot {
        let proc = |(i, (name, cpu)): (usize, &(&str, f32))| Proc { pid: 100 + i as u32, ppid: 1, name: name.to_string(), cpu: *cpu, ..Default::default() };
        let nic = |kind: &str| Nic { kind: kind.into(), down: 100.0, ..Default::default() };
        Snapshot {
            secs: 5.0,
            procs: procs.iter().enumerate().map(proc).collect(),
            cpu: Cpu { load, ..Default::default() },
            mem: Mem { total: 200, used: 50, ..Default::default() },
            disks: vec![Disk { read: 10.0, write: 10.0, ..Default::default() }],
            nics: vec![nic("Wi-Fi"), nic("VPN")],
            ..Default::default()
        }
    }

    #[test]
    fn a_broken_line_is_no_minute() {
        let m = Minute { at: 120, secs: 60.0, cpu: 12.5, mem: 40.0, disk: 7, net: 8, top: "a\tb\nc".into() };
        assert_eq!(Minute::parse(m.line().trim_end_matches('\n')), Some(Minute { top: "a b c".into(), ..m }));
        for bad in ["", "120\t60", "120\t60\t1\t1\t1\t1", "121\t60\t1\t1\t1\t1\tx", "120\tNaN\t1\t1\t1\t1\tx", "120\t60\tinf\t1\t1\t1\tx"] {
            assert_eq!(Minute::parse(bad), None, "{bad:?}");
        }
    }
    /// All that uses the files is in one test, for they are the same ones for all.
    #[test]
    fn minutes_are_kept_for_some_days_and_each_is_there_once() {
        let _one = lock(&super::super::history::ONE_AT_A_TIME);
        let dir = super::super::own_home().join("apps").join(FOLDER);
        std::fs::create_dir_all(&dir).unwrap();
        let lines = |date: &str| std::fs::read_to_string(dir.join(format!("{date}{END}"))).unwrap_or_default().lines().count();
        for (day, text) in [("2026-01-01", "60\t60\t1\t1\t1\t1\told\n"), ("2026-02-01", "60000\t60\t1\t1\t1\t1\tkept\n60060\t60\t1")] {
            std::fs::write(dir.join(format!("{day}{END}")), text).unwrap();
        }
        let tick = |s: &Snapshot, unix| add(s, unix, "2026-02-02", "2026-01-28");

        tick(&Snapshot { secs: 0.0, ..seen(99.0, &[]) }, 120_000);
        assert_eq!(minutes().len(), 2, "the first reading has no speeds, and has thrown nothing away");
        // Short and wild is less than long and steady.
        tick(&seen(10.0, &[("steady", 30.0), ("wild", 50.0)]), 120_001);
        tick(&seen(30.0, &[("steady", 30.0)]), 120_059);
        let all = minutes();
        let now = Minute { at: 120_000, secs: 10.0, cpu: 20.0, mem: 25.0, disk: 200, net: 1000, top: "steady".into() };
        assert_eq!((all[0].clone(), all[1].top.as_str(), all.len()), (now.clone(), "kept", 2), "the old one is gone, the one cut off is none");

        // Not each minute goes to the disk by itself.
        tick(&seen(1.0, &[("b", 1.0)]), 120_060);
        tick(&seen(1.0, &[("c", 1.0)]), 120_120);
        assert_eq!((lines("2026-02-02"), minutes().len()), (0, 4));
        tick(&seen(1.0, &[("d", 1.0)]), 120_180);
        assert_eq!((lines("2026-02-02"), minutes().len()), (3, 5));

        // Ended and started again within a minute.
        flush();
        assert_eq!(lines("2026-02-02"), 4);
        *lock(&NOW) = None;
        tick(&seen(3.0, &[("d", 1.0)]), 120_190);
        let all = minutes();
        assert_eq!((all.len(), all[0].at, all[0].secs, all[0].cpu), (5, 120_180, 10.0, 2.0));
        assert_eq!(all[3], now);

        // After midnight the rest goes to the day it belongs to.
        add(&seen(1.0, &[]), 120_240, "2026-02-03", "2026-01-28");
        assert_eq!((lines("2026-02-02"), lines("2026-02-03"), minutes()[0].top.as_str()), (5, 0, ""));

        std::fs::write(dir.join("notes.tsv"), "mine").unwrap();
        forget();
        assert_eq!(minutes(), []);
        assert!(dir.join("notes.tsv").exists(), "not ours");
    }
}
