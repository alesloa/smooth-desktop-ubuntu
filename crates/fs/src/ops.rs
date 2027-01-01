//! Changing files: everything that can take long, fail or need an answer is a job. Jobs run on threads; the rest of this
//! belongs to the main thread.
use crate::Entry;
use smooth_kit::async_channel::Receiver;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq)]
pub enum Work {
    Copy { from: Vec<PathBuf>, to: PathBuf },
    Move { from: Vec<PathBuf>, to: PathBuf },
    /// Symbolic links in `to`.
    Link { from: Vec<PathBuf>, to: PathBuf },
    Trash(Vec<PathBuf>),
    /// Gone for good. The window has asked before.
    Delete(Vec<PathBuf>),
    /// Out of the trash, back to where they were.
    Restore(Vec<Entry>),
    EmptyTrash,
    /// From, to. Names can change places in a circle.
    Rename(Vec<(PathBuf, PathBuf)>),
    /// The name is the one that is wanted; another one is taken if it is there already.
    NewFolder { at: PathBuf, name: String },
    /// Empty, or a copy of a template.
    NewFile { at: PathBuf, name: String, template: Option<PathBuf> },
    /// `inside`: only these paths in the archive; empty is everything.
    Extract { file: PathBuf, inside: Vec<String>, to: PathBuf },
    /// The ending of `to` says which kind of archive it will be.
    Pack { from: Vec<PathBuf>, to: PathBuf, password: Option<String> },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Progress {
    /// `Copying 12 items to Photos`
    pub title: String,
    /// What it is at now.
    pub item: String,
    pub bytes: u64,
    pub bytes_all: u64,
    pub items: u64,
    pub items_all: u64,
    /// Bytes in a second, smoothed, and how many seconds are left.
    pub rate: f64,
    pub left: Option<u64>,
    pub paused: bool,
    /// Still finding out how much there is.
    pub counting: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Trouble {
    /// There is something of that name. Two folders can be merged.
    Exists { old: Entry },
    /// `admin`: with the rights of an administrator it may work.
    Failed { why: String, admin: bool },
    /// The archive has a password, or the one given was wrong.
    Password { wrong: bool },
}
#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    pub item: Entry,
    pub trouble: Trouble,
    /// More of this kind may come: offer to answer them all at once.
    pub more: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    Replace,
    /// Replace only what is older.
    ReplaceOlder,
    KeepBoth,
    Merge,
    Skip,
    Retry,
    Admin,
    Password(String),
    Stop,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    /// What is there now that was not before: select it.
    pub made: Vec<PathBuf>,
    /// What did not work, and why.
    pub failed: Vec<(PathBuf, String)>,
    pub stopped: bool,
}
#[derive(Clone, Debug)]
pub enum Event {
    /// Some times in a second.
    Progress(Progress),
    /// The job waits for `Job::answer`.
    Ask(Question),
    /// The last one.
    Done(Outcome),
}

#[derive(Clone)]
pub struct Job {
    pub id: u64,
    pub work: Work,
    /// One reader alone: whoever started the job, or the progress window (`on_job`).
    pub events: Receiver<Event>,
}
impl Job {
    pub fn pause(&self, _on: bool) {}
    pub fn stop(&self) {}
    /// `all`: the same for everything of this kind that comes.
    pub fn answer(&self, _a: Answer, _all: bool) {}
}

/// Begins at once. Jobs on the same drive wait for each other. What can be taken back is written down in `undo`.
pub fn start(work: Work) -> Job {
    let (tx, events) = smooth_kit::async_channel::unbounded();
    let _ = tx.try_send(Event::Done(Outcome::default()));
    Job { id: 0, work, events }
}
/// Called with each job that starts. There is one listener, the progress window; it reads `events` and passes `Done` on to
/// those who wait with `outcome`.
pub fn on_job(_f: impl Fn(Job) + 'static) {}
/// Starts it and waits for the end, while the listener of `on_job` shows how far it is and asks the questions.
pub async fn run(work: Work) -> Outcome {
    let job = start(work);
    while let Ok(e) = job.events.recv().await {
        if let Event::Done(o) = e {
            return o;
        }
    }
    Outcome::default()
}
/// Jobs that are not done.
pub fn busy() -> usize {
    0
}
/// A name that is free in `dir`: `Photo.jpg`, `Photo (2).jpg`, …
pub fn free_name(dir: &std::path::Path, name: &str) -> String {
    let (stem, end) = match name.rfind('.').filter(|i| *i > 0) {
        Some(i) => name.split_at(i),
        None => (name, ""),
    };
    (1..).map(|n| if n == 1 { name.to_string() } else { format!("{stem} ({n}){end}") }).find(|n| dir.join(n).symlink_metadata().is_err()).unwrap_or_default()
}
