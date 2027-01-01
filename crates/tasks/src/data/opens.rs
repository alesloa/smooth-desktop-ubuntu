//! What processes have open: graphics cards, whose drivers count there what each program does with them, and connections.
//! Going through all open files of a browser takes a while, so each reading does it for some processes only. What was found
//! stays open and is asked every time. The kernel shows this for the processes of the user alone.
use super::file::{self, Kept};
use super::sockets::Traffic;
use super::Proc;
use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Duration;

/// What looking through open files may take of the processor in one reading.
const LOOK: Duration = Duration::from_micros(600);
/// The same when there is a connection that nobody is known to have. That is asked every few seconds.
const LOOK_HURRY: Duration = Duration::from_millis(3);
/// The same while some have never been looked at, as at the start.
const LOOK_NEW: Duration = Duration::from_millis(15);
/// Readings until a process is looked through again.
const AGAIN: u64 = 40;

#[derive(Default)]
pub struct Reader {
    procs: HashMap<u32, One>,
    /// Connections that belong to nobody we may look at.
    others: HashSet<u64>,
    net: HashMap<u32, Option<f64>>,
    number: u64,
}
#[derive(Default)]
struct One {
    started: i64,
    looked: Option<u64>,
    cards: Vec<Client>,
    sockets: Vec<u64>,
}
/// A program as its graphics driver sees it. It can have several.
struct Client {
    info: Kept,
    was: Info,
}
/// What `/proc/PID/fdinfo/N` says about a card.
#[derive(Clone, Debug, Default, PartialEq)]
struct Info {
    card: String,
    client: u64,
    engines: BTreeMap<String, Engine>,
    /// Bytes on the card, and in the memory of the computer.
    own: u64,
    shared: u64,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Engine {
    /// Nanoseconds, or cycles out of `all`.
    busy: u64,
    all: Option<u64>,
    /// How many of them there are.
    count: u32,
}
/// What is done with one card.
#[derive(Clone, Debug, Default)]
pub struct Work {
    /// Percent, by the names of the driver.
    pub engines: BTreeMap<String, f32>,
    pub own: u64,
    pub shared: u64,
}
#[derive(Debug, Default)]
pub struct Cards {
    /// By the slot of the card: `0000:c4:00.0`.
    pub work: HashMap<String, Work>,
    /// Of each process, the part that is busiest.
    pub procs: HashMap<u32, f32>,
}

fn info(text: &str) -> Option<Info> {
    let mut i = Info::default();
    let (mut resident, mut memory) = ((0, 0), (0, 0));
    for (k, v) in text.lines().filter_map(|l| l.strip_prefix("drm-")?.split_once(':')) {
        let mut words = v.split_whitespace();
        let Some(first) = words.next() else { continue };
        let n: u64 = first.parse().unwrap_or(0);
        let bytes = n * match words.next() {
            Some("KiB") => 1 << 10,
            Some("MiB") => 1 << 20,
            _ => 1,
        };
        let add = |to: &mut (u64, u64), region: &str| if region.starts_with("vram") || region.starts_with("local") { to.0 += bytes } else { to.1 += bytes };
        match k {
            "pdev" => i.card = first.into(),
            "client-id" => i.client = n,
            _ => {
                if let Some(e) = k.strip_prefix("engine-capacity-") {
                    i.engines.entry(e.into()).or_default().count = n as u32;
                } else if let Some(e) = k.strip_prefix("engine-").or(k.strip_prefix("cycles-")) {
                    i.engines.entry(e.into()).or_default().busy = n;
                } else if let Some(e) = k.strip_prefix("total-cycles-") {
                    i.engines.entry(e.into()).or_default().all = Some(n);
                } else if let Some(r) = k.strip_prefix("resident-") {
                    add(&mut resident, r);
                } else if let Some(r) = k.strip_prefix("memory-") {
                    add(&mut memory, r);
                }
            }
        }
    }
    (i.own, i.shared) = if resident == (0, 0) { memory } else { resident };
    (i.client > 0).then_some(i)
}
/// What this thread has had of the processor. Waiting for it, as on a busy computer, is no work.
fn worked() -> Duration {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t) };
    Duration::new(t.tv_sec as u64, t.tv_nsec as u32)
}
/// Percent of each engine since `was`.
fn load<'a>(now: &'a Info, was: &'a Info, secs: f64) -> impl Iterator<Item = (String, f32)> + 'a {
    now.engines.iter().filter_map(move |(name, e)| {
        let w = was.engines.get(name)?;
        let busy = e.busy.saturating_sub(w.busy) as f64;
        let all = match (e.all, w.all) {
            (Some(a), Some(b)) => a.saturating_sub(b) as f64,
            _ => secs * 1e9,
        };
        Some((name.clone(), if all > 0.0 { (busy / all * 100.0 / e.count.max(1) as f64).min(100.0) as f32 } else { 0.0 }))
    })
}

impl Reader {
    /// Looks for new ones. If a connection has nobody yet, at those first that have had some before.
    pub fn look(&mut self, procs: &[Proc], traffic: Option<&Traffic>) {
        let hurry = traffic.is_some_and(|t| {
            let known = self.sockets();
            t.moved.iter().filter(|(_, n)| **n > 0).any(|(s, _)| !known.contains_key(s) && !self.others.contains(s)) || t.unknown.iter().any(|s| !known.contains_key(s) && !self.others.contains(s))
        });
        self.number += 1;
        let own: HashMap<u32, i64> = procs.iter().filter(|p| p.disk.is_some()).map(|p| (p.pid, p.started)).collect();
        self.procs.retain(|pid, o| own.get(pid) == Some(&o.started));
        for (&pid, &started) in &own {
            self.procs.entry(pid).or_insert_with(|| One { started, ..Default::default() });
        }
        let number = self.number;
        // A program opens a card some time after it has started, and connections all the time.
        // New ones go first. In a hurry it is those that do something, otherwise those that have waited longest.
        let busy: HashMap<u32, u32> = procs.iter().map(|p| (p.pid, (p.cpu * 100.0) as u32)).collect();
        let mut due: Vec<(bool, Reverse<u32>, u64, Reverse<i64>, u32)> = self
            .procs
            .iter()
            .filter_map(|(&pid, o)| {
                let after = if hurry && !o.sockets.is_empty() { 2 } else { AGAIN };
                let at = o.looked.map_or(0, |l| l + after);
                let does = if hurry || at == 0 { busy.get(&pid).copied().unwrap_or(0) } else { 0 };
                (at <= number).then_some((at > 0, Reverse(does), at, Reverse(o.started), pid))
            })
            .collect();
        due.sort_unstable();
        let from = worked();
        for (known, .., pid) in due {
            if let Some(o) = self.procs.get_mut(&pid) {
                let early = o.looked.is_none();
                o.look(pid);
                o.looked = Some(if early { number.saturating_sub(AGAIN - 4) } else { number });
            }
            let most = if !known {
                LOOK_NEW
            } else if hurry {
                LOOK_HURRY
            } else {
                LOOK
            };
            if worked().saturating_sub(from) > most {
                return;
            }
        }
        // Everybody has been looked at: what is left belongs to processes of others.
        if let Some(t) = traffic.filter(|_| hurry) {
            let known = self.sockets();
            self.others = t.moved.keys().chain(&t.unknown).filter(|s| !known.contains_key(s)).copied().collect();
        }
    }
    /// Gives the processes what their connections have carried. Without new numbers they keep the last ones.
    pub fn share(&mut self, procs: &mut [Proc], traffic: Option<&Traffic>) {
        if let Some(t) = traffic {
            let whose = self.sockets();
            let mut all: HashMap<u32, Option<f64>> = self.procs.iter().filter(|(_, o)| o.looked.is_some()).map(|(p, _)| (*p, Some(0.0))).collect();
            for (s, bytes) in &t.moved {
                if let Some(Some(sum)) = whose.get(s).and_then(|p| all.get_mut(p)) {
                    *sum += if t.secs > 0.0 { *bytes as f64 / t.secs } else { 0.0 };
                }
            }
            for s in &t.unknown {
                whose.get(s).and_then(|p| all.insert(*p, None));
            }
            self.net = all;
        }
        for p in procs {
            p.net = self.net.get(&p.pid).copied().flatten();
        }
    }
    /// What the cards do for each.
    pub fn cards(&mut self, buf: &mut Vec<u8>, secs: f64) -> Cards {
        let mut all = Cards::default();
        // Programs can share what they have opened.
        let mut counted = HashSet::new();
        for (&pid, o) in &mut self.procs {
            let mut mine: BTreeMap<(String, String), f32> = BTreeMap::new();
            o.cards.retain_mut(|c| {
                let Some(now) = info(&String::from_utf8_lossy(c.info.once(buf))).filter(|i| i.client == c.was.client) else { return false };
                let first = counted.insert((now.card.clone(), now.client));
                let card = all.work.entry(now.card.clone()).or_default();
                if first {
                    (card.own, card.shared) = (card.own + now.own, card.shared + now.shared);
                }
                for (name, percent) in load(&now, &c.was, secs) {
                    *mine.entry((now.card.clone(), name.clone())).or_default() += percent;
                    let sum = card.engines.entry(name).or_default();
                    if first {
                        *sum = (*sum + percent).min(100.0);
                    }
                }
                c.was = now;
                true
            });
            if !o.cards.is_empty() {
                all.procs.insert(pid, mine.values().copied().fold(0.0, f32::max).min(100.0));
            }
        }
        all
    }
    /// Who has each connection, by the number of its file.
    fn sockets(&self) -> HashMap<u64, u32> {
        self.procs.iter().flat_map(|(&pid, o)| o.sockets.iter().map(move |s| (*s, pid))).collect()
    }
}

impl One {
    fn look(&mut self, pid: u32) {
        self.sockets.clear();
        let mut known: HashSet<(String, u64)> = self.cards.iter().map(|c| (c.was.card.clone(), c.was.client)).collect();
        for e in std::fs::read_dir(format!("/proc/{pid}/fd")).into_iter().flatten().flatten() {
            let Ok(to) = std::fs::read_link(e.path()) else { continue };
            let Some(to) = to.to_str() else { continue };
            if let Some(n) = to.strip_prefix("socket:[").and_then(|n| n.strip_suffix(']')?.parse().ok()) {
                self.sockets.push(n);
            } else if to.starts_with("/dev/dri/") || to.starts_with("/dev/accel/") {
                let path = format!("/proc/{pid}/fdinfo/{}", e.file_name().to_string_lossy());
                let Some(was) = file::text(&path).and_then(|t| info(&t)) else { continue };
                if known.insert((was.card.clone(), was.client)) {
                    self.cards.extend(Kept::open(&path).map(|info| Client { info, was }));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AMD: &str = "pos:\t0\nflags:\t02100002\ndrm-driver:\tamdgpu\ndrm-client-id:\t387\ndrm-pdev:\t0000:c4:00.0\ndrm-total-vram:\t12 KiB\ndrm-resident-gtt:\t2 MiB\ndrm-resident-vram:\t12 KiB\ndrm-memory-vram:\t12 KiB\ndrm-memory-gtt: \t2048 KiB\ndrm-engine-gfx:\t5000000000 ns\ndrm-engine-enc:\t100 ns\n";
    #[test]
    fn a_card_of_amd() {
        let was = info(AMD).unwrap();
        assert_eq!((was.card.as_str(), was.client, was.own, was.shared), ("0000:c4:00.0", 387, 12 << 10, 2 << 20));
        let now = info(&AMD.replace("5000000000", "5250000000")).unwrap();
        assert_eq!(load(&now, &was, 1.0).collect::<Vec<_>>(), [("enc".into(), 0.0), ("gfx".into(), 25.0)]);
        assert_eq!(info("pos: 0\nino: 1\n"), None);
    }
    #[test]
    fn cards_of_intel() {
        let i915 =
            "drm-driver: i915\ndrm-client-id: 7\ndrm-pdev: 0000:00:02.0\ndrm-resident-system0: 64 MiB\ndrm-engine-render: 100 ns\ndrm-engine-video: 400000000 ns\ndrm-engine-capacity-video: 2\n";
        let was = info(i915).unwrap();
        let now = info(&i915.replace("400000000", "1400000000")).unwrap();
        assert_eq!((was.shared, load(&now, &was, 1.0).collect::<Vec<_>>()[1].clone()), (64 << 20, ("video".into(), 50.0)));
        let xe = "drm-driver: xe\ndrm-client-id: 9\ndrm-pdev: 0000:00:02.0\ndrm-resident-vram0: 1 MiB\ndrm-cycles-rcs: 1000\ndrm-total-cycles-rcs: 100000\ndrm-engine-capacity-rcs: 1\n";
        let was = info(xe).unwrap();
        let now = info(&xe.replace("cycles-rcs: 1000\n", "cycles-rcs: 1750\n").replace("100000", "101000")).unwrap();
        assert_eq!((was.own, load(&now, &was, 9.0).collect::<Vec<_>>()), (1 << 20, vec![("rcs".into(), 75.0)]));
    }
    #[test]
    fn open_connections_of_this_process_are_found() {
        let s = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let file = std::fs::read_link(format!("/proc/self/fd/{}", std::os::fd::AsRawFd::as_raw_fd(&s))).unwrap();
        let file: u64 = file.to_str().unwrap().trim_matches(|c: char| !c.is_ascii_digit()).parse().unwrap();
        let mut r = Reader::default();
        let mut me = [Proc { pid: std::process::id(), disk: Some(0.0), ..Default::default() }, Proc { pid: 1, ..Default::default() }];
        let mut t = Traffic { secs: 2.0, moved: [(file, 3000), (7, 50)].into(), ..Default::default() };
        r.look(&me, Some(&t));
        r.share(&mut me, Some(&t));
        assert_eq!((me[0].net, me[1].net), (Some(1500.0), None));
        t.unknown.insert(file);
        r.share(&mut me, Some(&t));
        assert_eq!(me[0].net, None, "nobody knows how much");
        r.look(&[], None);
        assert!(r.sockets().is_empty(), "it has ended");
    }
}
