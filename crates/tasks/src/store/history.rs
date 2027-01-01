//! What each app took on each day: one small file for a day, of which only that of today is ever written again.
use super::{lock, minutes};
use crate::data::Snapshot;
use serde::{Deserialize, Serialize};
use smooth_kit::{glib, store};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub(super) const FOLDER: &str = "history";
const SAVE: Duration = Duration::from_secs(180);
/// Days.
const KEEP: i32 = 31;
/// Apps of one day. Who builds programs starts thousands with names of their own.
const MOST: usize = 300;

/// One line of the history: what an app took on a day.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Past {
    pub app: String,
    pub name: String,
    pub icon: Option<String>,
    /// Seconds of processor time.
    pub cpu: f64,
    /// Bytes.
    pub disk: u64,
    pub net: u64,
    /// The most memory it had.
    pub mem: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Took {
    #[serde(skip_serializing_if = "String::is_empty")]
    name: String,
    icon: Option<String>,
    cpu: f64,
    disk: f64,
    net: f64,
    mem: u64,
}
impl Took {
    /// Seconds of work, with a moment for each megabyte that was moved.
    fn weight(&self) -> f64 {
        self.cpu + (self.disk + self.net) / 1e6 / 100.0
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Day {
    app: BTreeMap<String, Took>,
}
impl Day {
    fn file(date: &str) -> String {
        format!("{FOLDER}/{date}.toml")
    }
    fn add(&mut self, s: &Snapshot) {
        let secs = f64::from(s.secs.max(0.0));
        let threads = f64::from(if s.cpu.threads > 0 { s.cpu.threads } else { std::thread::available_parallelism().map_or(1, |n| n.get() as u32) });
        let mut mem: HashMap<&str, u64> = HashMap::new();
        for p in s.procs.iter().filter(|p| p.pid > 2 && p.ppid != 2 && !p.name.is_empty()) {
            let key = p.app.as_deref().unwrap_or(&p.name);
            let many = |v: Option<f64>| v.filter(|v| v.is_finite() && *v > 0.0).unwrap_or(0.0) * secs;
            *mem.entry(key).or_default() += p.mem;
            if !self.app.contains_key(key) {
                self.app.insert(key.into(), Took::default());
            }
            let t = self.app.get_mut(key).expect("it was put there");
            t.cpu += many(Some(p.cpu.into())) / 100.0 * threads;
            t.disk += many(p.disk);
            t.net += many(p.net);
            // An app can have had another name before an update.
            if let Some(n) = p.app_name.as_ref().filter(|n| **n != t.name) {
                t.name.clone_from(n);
            }
            if p.icon.is_some() && p.icon != t.icon {
                t.icon.clone_from(&p.icon);
            }
        }
        for (key, m) in mem {
            self.app.entry(key.into()).and_modify(|t| t.mem = t.mem.max(m));
        }
    }
    /// What is worth a line in the file.
    fn worth(&self) -> Day {
        let mut all: Vec<_> = self.app.iter().filter(|(_, t)| t.weight() >= 0.1).collect();
        all.sort_by(|a, b| b.1.weight().total_cmp(&a.1.weight()));
        all.truncate(MOST);
        let short = |t: &Took| Took { cpu: (t.cpu * 10.0).round() / 10.0, disk: t.disk.round(), net: t.net.round(), ..t.clone() };
        Day { app: all.into_iter().map(|(k, t)| (k.clone(), short(t))).collect() }
    }
}

/// The day that is being written.
struct Today {
    date: String,
    day: Day,
    saved: Instant,
    unsaved: bool,
}
impl Today {
    fn open(date: String) -> Today {
        Today { day: store::load(&Day::file(&date)), date, saved: Instant::now(), unsaved: false }
    }
    fn save(&mut self) {
        // Nothing is thrown out of the memory while it is small, or an app that does little would never come to be counted.
        let worth = self.day.worth();
        store::save(&Day::file(&self.date), &worth);
        if self.day.app.len() > MOST * 10 {
            self.day = worth;
        }
        (self.saved, self.unsaved) = (Instant::now(), false);
    }
}
static TODAY: Mutex<Option<Today>> = Mutex::new(None);

/// `back` days ago, here.
pub(super) fn date(back: i32) -> String {
    let now = glib::DateTime::now_local().and_then(|n| n.add_days(-back)).and_then(|d| d.format("%Y-%m-%d"));
    now.map_or_else(|_| "1970-01-01".into(), |s| s.to_string())
}
fn days() -> Vec<(String, PathBuf)> {
    files(".toml")
}
/// The days on the disk, and no other file that somebody has put there.
pub(super) fn files(end: &str) -> Vec<(String, PathBuf)> {
    let all = std::fs::read_dir(store::dir().join(FOLDER)).into_iter().flatten().flatten();
    all.filter_map(|e| Some((e.file_name().to_str()?.strip_suffix(end)?.to_string(), e.path()))).filter(|(d, _)| is_date(d)).collect()
}
fn is_date(d: &str) -> bool {
    d.len() == 10 && d.bytes().enumerate().all(|(i, b)| if i == 4 || i == 7 { b == b'-' } else { b.is_ascii_digit() })
}

/// Adds a reading. Written to the disk every few minutes and at the end.
pub fn remember(s: &Snapshot) {
    super::flush_at_end();
    let today = date(0);
    minutes::add(s, glib::real_time() / 1_000_000, &today, &minutes::oldest());
    add(s, today, &date(KEEP));
}
fn add(s: &Snapshot, date: String, oldest: &str) {
    let mut now = lock(&TODAY);
    if now.as_ref().is_none_or(|t| t.date != date) {
        now.as_mut().filter(|t| t.unsaved).into_iter().for_each(Today::save);
        *now = Some(Today::open(date));
        for (_, file) in days().iter().filter(|(d, _)| d.as_str() < oldest) {
            let _ = std::fs::remove_file(file);
        }
    }
    let t = now.as_mut().expect("it was just put there");
    t.day.add(s);
    t.unsaved = true;
    if t.saved.elapsed() >= SAVE {
        t.save();
    }
}
/// The sums of the last days, 1 being today. Who took the most processor time comes first.
pub fn history(days: u32) -> Vec<Past> {
    let now = lock(&TODAY).as_ref().map(|t| (t.date.clone(), t.day.clone()));
    let mut sum: HashMap<String, Past> = HashMap::new();
    for back in (0..days.min(KEEP as u32 + 1) as i32).rev() {
        let date = date(back);
        let day = match &now {
            Some((d, day)) if *d == date => day.worth(),
            _ => store::load(&Day::file(&date)),
        };
        for (app, t) in day.app {
            let p = sum.entry(app.clone()).or_insert_with(|| Past { app, ..Default::default() });
            p.cpu += t.cpu;
            p.disk += t.disk as u64;
            p.net += t.net as u64;
            p.mem = p.mem.max(t.mem);
            // The last day knows best.
            if !t.name.is_empty() {
                p.name = t.name;
            }
            p.icon = t.icon.or(p.icon.take());
        }
    }
    let mut all: Vec<Past> = sum.into_values().collect();
    all.iter_mut().filter(|p| p.name.is_empty()).for_each(|p| p.name.clone_from(&p.app));
    all.sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then_with(|| a.app.cmp(&b.app)));
    all
}
pub fn forget() {
    minutes::forget();
    let mut now = lock(&TODAY);
    *now = None;
    for (_, file) in days() {
        if let Err(e) = std::fs::remove_file(&file) {
            eprintln!("cannot delete {}: {e}", file.display());
        }
    }
}
pub(super) fn flush() {
    if let Ok(mut t) = TODAY.try_lock() {
        t.as_mut().filter(|t| t.unsaved).into_iter().for_each(Today::save);
    }
}

/// Two tests look at the same folder.
#[cfg(test)]
pub(super) static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{Cpu, Proc};

    fn seen(procs: Vec<Proc>) -> Snapshot {
        Snapshot { secs: 2.0, procs, cpu: Cpu { threads: 16, ..Default::default() }, ..Default::default() }
    }
    fn app(pid: u32, cpu: f32, mem: u64) -> Proc {
        Proc {
            pid,
            ppid: 1,
            name: "web content".into(),
            app: Some("org.example.Web".into()),
            app_name: Some("Web".into()),
            icon: Some("web".into()),
            cpu,
            mem,
            disk: Some(1000.0),
            ..Default::default()
        }
    }

    #[test]
    fn processes_of_an_app_are_one_line() {
        let mut d = Day::default();
        let kernel = Proc { pid: 77, ppid: 2, name: "kworker/0:1".into(), cpu: 50.0, ..Default::default() };
        let tool = Proc { pid: 78, ppid: 1, name: "tool".into(), cpu: 0.01, mem: 9, net: Some(f64::NAN), ..Default::default() };
        d.add(&seen(vec![app(100, 25.0, 300), app(101, 25.0, 200), kernel, tool]));
        d.add(&seen(vec![app(100, 0.0, 100)]));
        let t = &d.app["org.example.Web"];
        // Half of 16 threads for two seconds.
        assert_eq!((t.cpu, t.disk, t.net, t.mem, t.name.as_str()), (16.0, 6000.0, 0.0, 500, "Web"));
        assert_eq!(d.app.keys().collect::<Vec<_>>(), ["org.example.Web", "tool"]);
        assert_eq!(d.worth().app.len(), 1, "3 thousandths of a second are not worth a line");
    }
    #[test]
    fn a_day_stays_small() {
        let many = |i: u32| Proc { pid: 100 + i, ppid: 1, name: format!("build-{i}"), cpu: i as f32, ..Default::default() };
        let mut d = Day::default();
        d.add(&seen((0..2000).map(many).collect()));
        let w = d.worth();
        assert_eq!(w.app.len(), MOST);
        assert!(w.app.contains_key("build-1999") && !w.app.contains_key("build-1"));
    }
    /// All that uses the files is in one test, for they are the same ones for all.
    #[test]
    fn days_are_written_summed_up_and_forgotten() {
        let _one = lock(&ONE_AT_A_TIME);
        let dir = super::super::own_home().join("apps").join(FOLDER);
        std::fs::create_dir_all(&dir).unwrap();
        let old = Day { app: [("org.example.Web".to_string(), Took { name: "Old name".into(), cpu: 10.0, mem: 9000, ..Default::default() })].into() };
        store::save(&Day::file(&date(3)), &old);
        store::save(&Day::file(&date(KEEP + 5)), &old);
        std::fs::write(dir.join("notes.toml"), "mine").unwrap();
        // One that a full disk has left broken is a day without a line.
        std::fs::write(dir.join(format!("{}.toml", date(1))), "[app.").unwrap();

        // Yesterday evening, and then today.
        add(&seen(vec![app(100, 50.0, 1)]), date(2), &date(KEEP));
        add(&seen(vec![app(100, 25.0, 1)]), date(0), &date(KEEP));
        assert!(!dir.join(format!("{}.toml", date(KEEP + 5))).exists(), "too old");
        assert_eq!(store::load::<Day>(&Day::file(&date(2))).app["org.example.Web"].cpu, 16.0, "written when the day was over");
        let cpu = |days| history(days).iter().map(|p| p.cpu).sum::<f64>();
        assert_eq!((cpu(1), cpu(2), cpu(3), cpu(4), cpu(500)), (8.0, 8.0, 24.0, 34.0, 34.0));
        let all = history(7);
        assert_eq!((all.len(), all[0].name.as_str(), all[0].icon.as_deref(), all[0].mem), (1, "Web", Some("web"), 9000));

        // Started again on the same day, it goes on where it was.
        flush();
        *lock(&TODAY) = None;
        assert_eq!(cpu(1), 8.0);
        add(&seen(vec![app(100, 25.0, 1)]), date(0), &date(KEEP));
        assert_eq!(cpu(1), 16.0);

        forget();
        assert_eq!(history(30), []);
        assert!(dir.join("notes.toml").exists(), "not ours");
        assert!(is_date("2027-01-01") && !is_date("2027-01-1") && !is_date("2027_01_01"));
    }
}
