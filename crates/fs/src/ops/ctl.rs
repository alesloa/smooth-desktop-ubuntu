//! What a job and its window tell each other, and the queue of each drive.
use super::{Answer, Event, Progress, Question};
use smooth_kit::async_channel::Sender;
use smooth_kit::t;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The user has stopped the job.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Stopped;

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) struct Ctl {
    id: u64,
    tx: Sender<Event>,
    hand: Mutex<Hand>,
    wake: Condvar,
    /// Paused or stopped: the only thing that is looked at on the fast way.
    held: AtomicBool,
    meter: Mutex<Meter>,
}
#[derive(Default)]
struct Hand {
    paused: bool,
    stopped: bool,
    answer: Option<(Answer, bool)>,
    drives: Vec<u64>,
}
struct Meter {
    p: Progress,
    sent: Option<Instant>,
    /// Since when, and from how much on, the speed is measured.
    since: Instant,
    mark: f64,
}

const EVERY: Duration = Duration::from_millis(100);

impl Ctl {
    pub fn new(id: u64, tx: Sender<Event>, title: String) -> Ctl {
        let p = Progress { title, ..Progress::default() };
        Ctl { id, tx, hand: Mutex::default(), wake: Condvar::new(), held: false.into(), meter: Mutex::new(Meter { p, sent: None, since: Instant::now(), mark: 0.0 }) }
    }
    #[cfg(test)]
    pub fn id(&self) -> u64 {
        self.id
    }
    pub fn pause(&self, on: bool) {
        let mut h = lock(&self.hand);
        h.paused = on;
        self.held.store(h.paused || h.stopped, SeqCst);
        drop(h);
        self.wake.notify_all();
        lock(&self.meter).p.paused = on;
        self.show();
    }
    pub fn stop(&self) {
        lock(&self.hand).stopped = true;
        self.held.store(true, SeqCst);
        self.wake.notify_all();
    }
    pub fn answer(&self, a: Answer, all: bool) {
        if a == Answer::Stop {
            return self.stop();
        }
        lock(&self.hand).answer = Some((a, all));
        self.wake.notify_all();
    }
    pub fn stopped(&self) -> bool {
        self.held.load(SeqCst) && lock(&self.hand).stopped
    }

    /// Called at every step of the work: waits while the job is paused, and ends it when it is stopped. Others may use
    /// the drive in the meantime.
    pub fn go(&self) -> Result<(), Stopped> {
        if !self.held.load(SeqCst) {
            return Ok(());
        }
        let mut h = lock(&self.hand);
        let waits = h.paused && !h.stopped;
        if waits {
            leave(self.id);
            while h.paused && !h.stopped {
                h = self.wake.wait(h).unwrap_or_else(|e| e.into_inner());
            }
        }
        if h.stopped {
            return Err(Stopped);
        }
        let drives = h.drives.clone();
        drop(h);
        if waits {
            self.enter(drives)?;
            lock(&self.meter).restart();
        }
        Ok(())
    }
    /// Shows a question and waits for the answer. When there is nobody to ask, the answer is `Skip`.
    pub fn ask(&self, q: Question) -> Result<(Answer, bool), Stopped> {
        self.show();
        lock(&self.hand).answer = None;
        if self.tx.receiver_count() == 0 || self.tx.try_send(Event::Ask(q)).is_err() {
            return Ok((Answer::Skip, true));
        }
        leave(self.id);
        let mut h = lock(&self.hand);
        let got = loop {
            if h.stopped {
                return Err(Stopped);
            }
            if let Some(a) = h.answer.take() {
                break a;
            }
            if self.tx.receiver_count() == 0 {
                break (Answer::Skip, true);
            }
            h = self.wake.wait_timeout(h, Duration::from_secs(1)).unwrap_or_else(|e| e.into_inner()).0;
        };
        let drives = h.drives.clone();
        drop(h);
        self.enter(drives)?;
        lock(&self.meter).restart();
        Ok(got)
    }

    /// Waits until no earlier job works on any of these drives.
    pub fn enter(&self, drives: Vec<u64>) -> Result<(), Stopped> {
        lock(&self.hand).drives = drives.clone();
        if drives.is_empty() {
            return Ok(());
        }
        let mut told = false;
        let mut q = lock(&QUEUE);
        q.retain(|s| s.id != self.id);
        q.push(Slot { id: self.id, drives: drives.clone(), works: false });
        loop {
            let blocked = q.iter().any(|s| s.id != self.id && (s.works || s.id < self.id) && s.drives.iter().any(|d| drives.contains(d)));
            if !blocked {
                if let Some(s) = q.iter_mut().find(|s| s.id == self.id) {
                    s.works = true;
                }
                break;
            }
            if self.stopped() {
                q.retain(|s| s.id != self.id);
                FREE.notify_all();
                return Err(Stopped);
            }
            if !std::mem::replace(&mut told, true) {
                drop(q);
                self.item(t!("Ожидание другой операции", "Waiting for another job", de: "Wartet auf einen anderen Vorgang", es: "Esperando a otra operación", fr: "En attente d’une autre opération", pt: "Aguardando outra operação", uk: "Очікування іншої операції", pl: "Oczekiwanie na inną operację"));
                self.show();
                q = lock(&QUEUE);
                continue;
            }
            q = FREE.wait_timeout(q, Duration::from_millis(200)).unwrap_or_else(|e| e.into_inner()).0;
        }
        drop(q);
        if told {
            lock(&self.meter).restart();
        }
        Ok(())
    }

    // How far it is.

    pub fn counting(&self, on: bool) {
        let mut m = lock(&self.meter);
        m.p.counting = on;
        if !on {
            m.restart();
        }
        drop(m);
        self.show();
    }
    /// More to do than was known.
    pub fn more(&self, bytes: u64, items: u64) {
        let mut m = lock(&self.meter);
        m.p.bytes_all += bytes;
        m.p.items_all += items;
        self.tick(m);
    }
    /// Something is left out after all.
    pub fn less(&self, bytes: u64, items: u64) {
        let mut m = lock(&self.meter);
        m.p.bytes_all = m.p.bytes_all.saturating_sub(bytes).max(m.p.bytes);
        m.p.items_all = m.p.items_all.saturating_sub(items).max(m.p.items);
        self.tick(m);
    }
    pub fn item(&self, name: &str) {
        let mut m = lock(&self.meter);
        if m.p.item != name {
            m.p.item = name.into();
        }
        self.tick(m);
    }
    pub fn path(&self, p: &Path) {
        self.item(&p.file_name().map_or_else(|| p.to_string_lossy(), |n| n.to_string_lossy()));
    }
    pub fn did(&self, bytes: u64, items: u64) {
        let mut m = lock(&self.meter);
        m.p.bytes += bytes;
        m.p.items += items;
        m.p.bytes_all = m.p.bytes_all.max(m.p.bytes);
        m.p.items_all = m.p.items_all.max(m.p.items);
        self.tick(m);
    }
    /// For work that counts by itself.
    pub fn at(&self, bytes: u64, all: u64, name: &str) {
        let mut m = lock(&self.meter);
        (m.p.bytes, m.p.bytes_all) = (bytes, all.max(bytes));
        if m.p.item != name {
            m.p.item = name.into();
        }
        self.tick(m);
    }
    pub fn now(&self) -> Progress {
        lock(&self.meter).p.clone()
    }
    /// Back to what `now` said: the same part is done once more.
    pub fn back(&self, to: &Progress) {
        let mut m = lock(&self.meter);
        (m.p.bytes, m.p.items) = (to.bytes, to.items);
        m.restart();
    }
    /// The last one. Nothing comes after it.
    pub fn end(&self, o: super::Outcome) {
        self.show();
        let _ = self.tx.try_send(Event::Done(o));
        self.tx.close();
    }
    fn tick(&self, mut m: MutexGuard<Meter>) {
        if m.sent.is_none_or(|t| t.elapsed() >= EVERY) {
            m.measure();
            let _ = self.tx.try_send(Event::Progress(m.p.clone()));
        }
    }
    pub fn show(&self) {
        let mut m = lock(&self.meter);
        m.measure();
        let _ = self.tx.try_send(Event::Progress(m.p.clone()));
    }
}
impl Meter {
    fn restart(&mut self) {
        self.since = Instant::now();
        self.mark = self.done();
    }
    /// Bytes, or items where there are no bytes to count.
    fn done(&self) -> f64 {
        if self.p.bytes_all > 0 {
            self.p.bytes as f64
        } else {
            self.p.items as f64
        }
    }
    fn measure(&mut self) {
        self.sent = Some(Instant::now());
        let (secs, done) = (self.since.elapsed().as_secs_f64(), self.done());
        if secs < 0.3 {
            return;
        }
        let new = (done - self.mark).max(0.0) / secs;
        // What was measured in the last seconds counts most.
        let weight = if self.p.rate == 0.0 { 1.0 } else { 1.0 - (-secs / 3.0).exp() };
        self.p.rate += (new - self.p.rate) * weight;
        self.restart();
        let all = if self.p.bytes_all > 0 { self.p.bytes_all } else { self.p.items_all } as f64;
        self.p.left = (self.p.rate > 0.0 && !self.p.counting).then(|| ((all - done).max(0.0) / self.p.rate).ceil().min(359_999.0) as u64);
    }
}

struct Slot {
    id: u64,
    drives: Vec<u64>,
    works: bool,
}
static QUEUE: Mutex<Vec<Slot>> = Mutex::new(vec![]);
static FREE: Condvar = Condvar::new();

/// The job does not need its drives any more, or not for now.
pub(crate) fn leave(id: u64) {
    lock(&QUEUE).retain(|s| s.id != id);
    FREE.notify_all();
}

/// The drive something is on, as a number. Two partitions of one disk are one drive.
pub(crate) fn drive(path: &Path) -> Option<u64> {
    let dev = path.ancestors().find_map(|p| p.symlink_metadata().ok())?.dev();
    let sys = std::fs::canonicalize(format!("/sys/dev/block/{}:{}", libc::major(dev), libc::minor(dev)));
    let whole = sys.ok().filter(|p| p.join("partition").exists()).and_then(|p| std::fs::read_to_string(p.parent()?.join("dev")).ok());
    let whole = whole.and_then(|s| {
        let (a, b) = s.trim().split_once(':')?;
        Some(libc::makedev(a.parse().ok()?, b.parse().ok()?))
    });
    Some(whole.unwrap_or(dev))
}
pub(crate) fn drives<'a>(paths: impl IntoIterator<Item = &'a Path>) -> Vec<u64> {
    let mut all: Vec<u64> = vec![];
    let mut seen: Vec<&Path> = vec![];
    for p in paths {
        // Thousands of files from one folder are asked about once.
        let dir = p.parent().unwrap_or(p);
        if seen.contains(&dir) {
            continue;
        }
        if seen.len() < 64 {
            seen.push(dir);
        }
        all.extend(drive(p).filter(|d| !all.contains(d)));
    }
    all
}
