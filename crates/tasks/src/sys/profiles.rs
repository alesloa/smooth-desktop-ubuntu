//! The profiles Game and Work: programs that only get in the way are asked to close, and services stop. A file says what to
//! bring back, so that it also works after a crash or a restart. Which programs and services these are is not known here.
use super::process::{self, Signal};
use super::services::{self, Do, Service};
use super::{Error, Result};
use serde::{Deserialize, Serialize};
use smooth_kit::{store, t};
use std::collections::HashSet;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Id {
    Game,
    Work,
}
impl Id {
    fn key(self) -> &'static str {
        match self {
            Id::Game => "game",
            Id::Work => "work",
        }
    }
}

/// A program or a service, with the name that people know it by.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    pub id: String,
    pub name: String,
}
/// What a profile took away, and has to bring back.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Undo {
    profile: String,
    /// What would not start the last time. The next time is the last one: no profile stays on for ever.
    failed: Vec<String>,
    pub apps: Vec<Item>,
    /// Services of the user, and those of the system.
    pub user: Vec<Item>,
    pub system: Vec<Item>,
    /// Programs that were still open when nobody waited any longer. They were asked, and may have closed since.
    pub late: Vec<Item>,
}
impl Undo {
    pub fn id(&self) -> Option<Id> {
        [Id::Game, Id::Work].into_iter().find(|i| i.key() == self.profile)
    }
    pub fn all(&self) -> impl Iterator<Item = &Item> {
        self.apps.iter().chain(&self.user).chain(&self.system)
    }
}

/// The file with the way back. A test has one of its own.
#[derive(Clone, Copy)]
pub struct Book(pub &'static str);
pub const BOOK: Book = Book("tasks-profile.toml");
impl Book {
    /// Whether there is one, readable or not.
    pub fn there(self) -> bool {
        store::dir().join(self.0).exists()
    }
    /// `None`: no profile is on.
    pub fn read(self) -> Option<Undo> {
        Some(store::load::<Undo>(self.0)).filter(|u| u.id().is_some())
    }
    /// A profile with nothing to bring back is off.
    fn write(self, u: &Undo) -> Result<()> {
        if u.all().chain(&u.late).next().is_some() {
            return Ok(store::try_save(self.0, u)?);
        }
        match std::fs::remove_file(store::dir().join(self.0)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }
}
/// One switch at a time.
static ONE: Mutex<()> = Mutex::new(());

/// A program that is to close, with all of its processes and when they started.
#[derive(Clone, Debug)]
pub struct App {
    pub item: Item,
    pub procs: Vec<(u32, i64)>,
}
/// What came of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Done {
    pub apps: usize,
    pub services: usize,
    /// Names of those that are still there.
    pub stayed: Vec<String>,
}
/// How long a program may take to close.
pub const PATIENCE: Duration = Duration::from_secs(15);

pub fn on(book: Book, id: Id, apps: &[App], stop: &[(Item, Service)], patience: Duration) -> Result<Done> {
    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    if book.read().is_some() {
        // Its way back must not be written over.
        return Err(Error::new(
            t!("Сначала выключите профиль, который включён", "First switch off the profile that is on", de: "Schalte zuerst das aktive Profil aus", es: "Primero desactiva el perfil que está activo", fr: "Désactivez d’abord le profil activé", pl: "Najpierw wyłącz włączony profil", ja: "先にオンのプロファイルをオフにしてください", zh: "请先关闭已启用的配置"),
        ));
    }
    let of = |user: bool| stop.iter().filter(|s| s.1.user == user).map(|s| s.0.clone()).collect();
    let mut undo = Undo { profile: id.key().into(), failed: vec![], apps: apps.iter().map(|a| a.item.clone()).collect(), user: of(true), system: of(false), late: vec![] };
    // First the way back. If it cannot be written, or we end in the middle, nothing has gone without a trace.
    book.write(&undo)?;
    let mut stayed = close(apps, patience);
    undo.late.clone_from(&stayed);
    let (mut services, mut refused) = (0, false);
    for (item, s) in stop {
        // Whoever gave no password once is not asked again for the next one.
        let done = if refused && !s.user { false } else { services::act(s, Do::Stop).map_err(|e| refused |= e.denied && !s.user).is_ok() };
        if done {
            services += 1;
        } else {
            stayed.push(item.clone());
        }
    }
    for list in [&mut undo.apps, &mut undo.user, &mut undo.system] {
        list.retain(|i| !stayed.contains(i));
    }
    // If this fails, the file names more than has closed. That does no harm: what runs is not started again.
    if let Err(e) = book.write(&undo) {
        eprintln!("{}: {e}", book.0);
    }
    Ok(Done { apps: undo.apps.len(), services, stayed: stayed.into_iter().map(|i| i.name).collect() })
}
/// Asks programs to end, and waits for them. Gives back those that are still there: nothing is ended by force.
fn close(apps: &[App], patience: Duration) -> Vec<Item> {
    let (since, mut asked) = (Instant::now(), HashSet::new());
    loop {
        let mut here = vec![];
        for a in apps {
            let mut alive: Vec<(u32, i64, u32)> = a.procs.iter().filter_map(|&(pid, at)| Some((pid, at, process::parent(pid, at)?))).collect();
            let all = alive.len();
            alive.retain(|p| !process::around(&process::called(p.0)));
            // The first of each tree ends the others itself. Where that was only a script around the program, the program
            // is the first the next time.
            for &(pid, at, parent) in &alive {
                if !alive.iter().any(|p| p.0 == parent) && asked.insert(pid) {
                    let _ = process::signal(pid, at, Signal::End, false);
                }
            }
            if all > 0 {
                here.push(a.item.clone());
            }
        }
        if here.is_empty() || since.elapsed() >= patience {
            return here;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// How one thing came back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Came {
    Started,
    /// It runs already: somebody was faster, or the computer has started anew.
    Here,
    /// It is not installed any more.
    Gone,
    Failed,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Back {
    pub apps: usize,
    pub services: usize,
    /// Kept for the next try.
    pub failed: Vec<String>,
    /// Would not start for the second time, and is forgotten.
    pub lost: Vec<String>,
    pub gone: Vec<String>,
}
/// Brings all of it back. `service` also gets whether it is one of the user.
pub fn off(book: Book, mut app: impl FnMut(&str) -> Came, mut service: impl FnMut(&str, bool) -> Came) -> Result<Back> {
    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let mut back = Back::default();
    let Some(mut undo) = book.read() else { return Ok(back) };
    let before = std::mem::take(&mut undo.failed);
    let mut again = |list: &mut Vec<Item>, n: &mut usize, start: &mut dyn FnMut(&str) -> Came| {
        list.retain(|i| {
            match start(&i.id) {
                Came::Started => *n += 1,
                Came::Here => {}
                Came::Gone => back.gone.push(i.name.clone()),
                Came::Failed if before.contains(&i.id) => back.lost.push(i.name.clone()),
                Came::Failed => {
                    back.failed.push(i.name.clone());
                    undo.failed.push(i.id.clone());
                    return true;
                }
            }
            false
        })
    };
    let (mut apps, mut services) = (0, 0);
    // Those of the system last: they can wait for a password.
    again(&mut undo.user, &mut services, &mut |id| service(id, true));
    again(&mut undo.apps, &mut apps, &mut app);
    again(&mut undo.late, &mut apps, &mut app);
    again(&mut undo.system, &mut services, &mut |id| service(id, false));
    (back.apps, back.services) = (apps, services);
    book.write(&undo)?;
    Ok(back)
}
/// Starts a service again. `all`: those that there are now.
pub fn start(all: &[Service], id: &str, user: bool) -> Came {
    match all.iter().find(|s| s.user == user && s.id == id) {
        Some(s) if s.running => Came::Here,
        Some(s) => match services::act(s, Do::Start) {
            Ok(()) => Came::Started,
            Err(e) => {
                eprintln!("{id}: {e}");
                Came::Failed
            }
        },
        // No list at all says nothing about this one.
        None if all.iter().any(|s| s.user == user) => Came::Gone,
        None => Came::Failed,
    }
}

#[cfg(test)]
mod tests {
    use super::services::tests::Waits;
    use super::*;
    use std::os::unix::process::CommandExt;
    use std::process::{Child, Command};

    fn item(id: &str) -> Item {
        Item { id: id.into(), name: id.to_uppercase() }
    }
    /// A program of our own. Somebody has to ask for its end, or it would stay as a dead one.
    fn program(id: &str, script: &str) -> App {
        let mut c: Child = Command::new("bash").args(["-c", script]).process_group(0).spawn().unwrap();
        let pid = c.id();
        let at = process::started(pid).unwrap();
        std::thread::spawn(move || c.wait());
        // Until the program in the script is there.
        std::thread::sleep(Duration::from_millis(300));
        let kids = std::fs::read_to_string(format!("/proc/{pid}/task/{pid}/children")).unwrap_or_default();
        let kids = kids.split_whitespace().filter_map(|k| k.parse().ok());
        App { item: item(id), procs: [pid].into_iter().chain(kids).filter_map(|p| Some((p, process::started(p).filter(|_| p != 0)?))).map(|(p, s)| (p, if p == pid { at } else { s })).collect() }
    }
    /// It and all that it has started.
    fn tree(pid: u32) -> Vec<(u32, i64)> {
        let kids = std::fs::read_to_string(format!("/proc/{pid}/task/{pid}/children")).unwrap_or_default();
        process::started(pid).map(|at| (pid, at)).into_iter().chain(kids.split_whitespace().filter_map(|k| k.parse().ok()).flat_map(tree)).collect()
    }
    fn alive(a: &App) -> usize {
        a.procs.iter().filter(|p| process::parent(p.0, p.1).is_some()).count()
    }
    fn kept(book: Book) -> Option<(Vec<String>, Vec<String>)> {
        let ids = |l: Vec<Item>| l.into_iter().map(|i| i.id).collect();
        book.read().map(|u| (ids(u.apps), ids(u.user)))
    }
    const SHORT: Duration = Duration::from_millis(1500);

    #[test]
    fn a_profile_closes_what_it_was_given_and_nothing_else() {
        crate::store::own_home();
        let book = Book("profile-closes.toml");
        let (a, other) = (program("sdu-chat", "exec sleep 300"), program("sdu-other", "exec sleep 300"));
        // The script goes at once and leaves its program behind, as the one around Steam does.
        let wrapped = program("sdu-sync", "sleep 300; true");
        assert_eq!(wrapped.procs.len(), 2);
        let w = Waits::start("profile");
        let stop: Vec<(Item, Service)> = w.iter().map(|w| (item(&w.0), Service { id: w.0.clone(), user: true, running: true, ..Default::default() })).collect();
        let done = on(book, Id::Game, &[a.clone(), wrapped.clone()], &stop, PATIENCE).unwrap();
        assert_eq!(done, Done { apps: 2, services: stop.len(), stayed: vec![] });
        assert_eq!((alive(&a), alive(&wrapped), alive(&other)), (0, 0, 1));
        assert!(w.iter().all(|w| w.pid() == 0), "the service has stopped");
        assert_eq!(book.read().unwrap().id(), Some(Id::Game));
        assert_eq!(kept(book), Some((vec!["sdu-chat".into(), "sdu-sync".into()], stop.iter().map(|s| s.0.id.clone()).collect())));
        // The other profile would forget what this one has closed.
        assert!(on(book, Id::Work, &[], &[], SHORT).is_err());
        assert_eq!(book.read().unwrap().id(), Some(Id::Game));
        process::signal(other.procs[0].0, other.procs[0].1, Signal::End, false).unwrap();
        book.write(&Undo::default()).unwrap();
    }
    #[test]
    fn a_program_in_a_box_is_asked_itself() {
        crate::store::own_home();
        let Ok(mut c) = Command::new("bwrap").args(["--dev-bind", "/", "/", "--unshare-pid", "--proc", "/proc", "sleep", "300"]).spawn() else { return eprintln!("no bwrap here") };
        let pid = c.id();
        std::thread::sleep(Duration::from_millis(400));
        let a = App { item: item("sdu-boxed"), procs: tree(pid) };
        std::thread::spawn(move || c.wait());
        if a.procs.len() < 3 {
            return eprintln!("bwrap may not do it here");
        }
        let done = on(Book("profile-boxed.toml"), Id::Game, std::slice::from_ref(&a), &[], PATIENCE).unwrap();
        // The program in the box is the last one. It would stay for ever.
        let left = alive(&a);
        let _ = a.procs.last().map(|p| process::signal(p.0, p.1, Signal::Kill, false));
        assert_eq!((left, done), (0, Done { apps: 1, ..Default::default() }));
        Book("profile-boxed.toml").write(&Undo::default()).unwrap();
    }
    #[test]
    fn a_program_that_will_not_close_stays_open_and_comes_back_if_it_closes_later() {
        crate::store::own_home();
        let book = Book("profile-stays.toml");
        let a = program("sdu-stubborn", "trap '' TERM; while :; do sleep 0.1; done");
        let done = on(book, Id::Work, std::slice::from_ref(&a), &[], SHORT).unwrap();
        assert_eq!(done, Done { stayed: vec!["SDU-STUBBORN".into()], ..Default::default() });
        assert!(process::parent(a.procs[0].0, a.procs[0].1).is_some(), "it was not ended by force");
        let u = book.read().expect("it was asked, and can close at any time");
        assert_eq!((u.all().count(), u.late.as_slice()), (0, &[item("sdu-stubborn")][..]));
        process::signal(a.procs[0].0, a.procs[0].1, Signal::Kill, false).unwrap();
        // Whoever brings things back sees whether it runs, so nothing is started twice.
        let back = off(book, |id| if id == "sdu-stubborn" { Came::Started } else { Came::Gone }, |_, _| Came::Gone).unwrap();
        assert_eq!((back.apps, back.gone.len(), book.read()), (1, 0, None));
    }
    #[test]
    fn nothing_closes_when_the_way_back_cannot_be_written() {
        // In the way of the file that is written first. One in the way of the book itself would be put aside.
        let dir = crate::store::own_home().join("apps/profile-blocked.tmp");
        std::fs::create_dir_all(&dir).unwrap();
        let a = program("sdu-safe", "exec sleep 300");
        assert!(on(Book("profile-blocked.toml"), Id::Game, std::slice::from_ref(&a), &[], SHORT).is_err());
        assert_eq!(alive(&a), 1);
        process::signal(a.procs[0].0, a.procs[0].1, Signal::End, false).unwrap();
    }
    #[test]
    fn what_did_not_come_back_is_kept_for_the_next_try() {
        crate::store::own_home();
        let book = Book("profile-back.toml");
        let undo = Undo { profile: "game".into(), apps: ["a", "b", "c", "d"].map(item).into(), user: vec![item("u")], system: vec![item("s")], ..Default::default() };
        // As after a crash: the file is all there is.
        book.write(&undo).unwrap();
        let mut asked = vec![];
        let app = |id: &str| match id {
            "a" => Came::Started,
            "b" => Came::Here,
            "c" => Came::Gone,
            _ => Came::Failed,
        };
        let back = off(book, app, |id, user| {
            asked.push((id.to_string(), user));
            if user {
                Came::Started
            } else {
                Came::Failed
            }
        });
        assert_eq!(back.unwrap(), Back { apps: 1, services: 1, failed: vec!["D".into(), "S".into()], gone: vec!["C".into()], ..Default::default() });
        assert_eq!(asked, [("u".into(), true), ("s".into(), false)]);
        let left = book.read().unwrap();
        assert_eq!((left.id(), left.apps, left.user, left.system), (Some(Id::Game), vec![item("d")], vec![], vec![item("s")]));
        // One of them comes back at the second try, and the other one keeps no profile on for ever.
        let back = off(book, |_| Came::Started, |_, _| Came::Failed).unwrap();
        assert_eq!((back, book.read()), (Back { apps: 1, lost: vec!["S".into()], ..Default::default() }, None));
        assert!(!store::dir().join(book.0).exists());
        assert_eq!(off(book, |_| panic!(), |_, _| panic!()), Ok(Back::default()), "no profile is on");
    }
    #[test]
    fn a_service_that_nobody_knows_is_gone_only_if_others_are_known() {
        let s = |id: &str, user, running| Service { id: id.into(), user, running, ..Default::default() };
        let all = [s("a", true, true), s("b", false, true)];
        assert_eq!(start(&all, "a", true), Came::Here);
        assert_eq!(start(&all, "x", true), Came::Gone);
        assert_eq!(start(&all[1..], "a", true), Came::Failed, "the services of the user could not be read");
    }
}
