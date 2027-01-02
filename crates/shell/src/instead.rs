//! While Smooth runs, folders open in its file manager, from other programs as well, and "show in folder" of a browser
//! asks it too. Ubuntu knows both as settings of the user, and somebody may have made them before us. So what was there
//! is written down before anything is changed, and it comes back when Smooth ends, is switched off or removed. After a
//! crash the guard does that, or the next start. Whoever changes such a setting in the meantime keeps what they chose.
use crate::parts::{self, IDS};
use crate::{guard, install};
use serde::{Deserialize, Serialize};
use serde_json::json;
use smooth_core::config::General;
use smooth_core::i18n::tr;
use smooth_core::store::{self, write_atomic};
use smooth_platform::{bridge, util};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{ErrorKind, Result};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, Once};

/// A setting that may be somebody else's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Spot {
    /// The app that opens folders, in `mimeapps.list`.
    Folders,
    /// Who is started when a program wants a file shown in its folder.
    Show,
}
const SPOTS: [Spot; 2] = [Spot::Folders, Spot::Show];

/// What is remembered of a setting for as long as it is ours.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// What was there before; nothing if there was no such setting.
    was: Option<String>,
    /// What we have put there. More than one if the wish changed since.
    ours: Vec<String>,
    /// It has been put there. Until then nobody can have changed it.
    done: bool,
    /// Somebody has changed it since, so it is none of our business any more.
    theirs: bool,
}
type Memory = BTreeMap<Spot, Kept>;

/// Where all of it is.
struct Desk {
    list: PathBuf,
    service: PathBuf,
    /// Not in the data folder, which is another one for a second copy: both change the same settings.
    memory: PathBuf,
}
impl Desk {
    fn new(config: &Path, data: &Path) -> Desk {
        Desk { list: config.join("mimeapps.list"), service: data.join("dbus-1/services").join(format!("{NAME}.service")), memory: data.join("smooth/before.json") }
    }
    fn here() -> Desk {
        Desk::new(&glib::user_config_dir(), &glib::user_data_dir())
    }
    fn read(&self, s: Spot) -> Option<String> {
        match s {
            Spot::Folders => value(&std::fs::read_to_string(&self.list).ok()?),
            Spot::Show => std::fs::read_to_string(&self.service).ok(),
        }
    }
    fn write(&self, s: Spot, to: Option<&str>) -> Result<()> {
        match s {
            Spot::Folders => {
                let text = match std::fs::read_to_string(&self.list) {
                    Err(e) if e.kind() == ErrorKind::NotFound => String::new(),
                    // Better not to touch a file we cannot read.
                    t => t?,
                };
                put(&self.list, Some(with(&text, to)).filter(|t| !t.is_empty()).as_deref())
            }
            Spot::Show => put(&self.service, to),
        }
    }
    fn memory(&self) -> Memory {
        store::load(&self.memory)
    }
    fn remember(&self, m: &Memory) -> Result<()> {
        if m.is_empty() {
            return gone(&self.memory);
        }
        store::save(&self.memory, m)
    }

    fn take(&self, s: Spot, want: &str) -> Result<()> {
        let mut all = self.memory();
        let now = self.read(s);
        let mut k = all.get(&s).cloned().unwrap_or_else(|| Kept { was: now.as_deref().and_then(|n| without_us(s, n)), ..Default::default() });
        let ours = now.as_deref().is_some_and(|n| k.ours.iter().any(|o| same(s, o, n)));
        if k.theirs {
            return Ok(());
        }
        if k.done && !ours {
            k.theirs = true;
            all.insert(s, k);
            return self.remember(&all);
        }
        if k.done && now.as_deref().is_some_and(|n| same(s, want, n)) {
            return Ok(());
        }
        if !ours {
            // We ended between writing it down and changing it, and there may be something newer since.
            k.was = now.as_deref().and_then(|n| without_us(s, n));
        }
        if !k.ours.iter().any(|o| o == want) {
            k.ours.push(want.into());
        }
        let whole = match (s, &k.was) {
            // Whoever was there comes next, for the day on which our program is no longer there.
            (Spot::Folders, Some(was)) => format!("{want};{was}"),
            _ => want.to_string(),
        };
        k.done = false;
        all.insert(s, k);
        self.remember(&all)?;
        self.write(s, Some(&whole))?;
        all.entry(s).or_default().done = true;
        self.remember(&all)
    }
    /// Says whether anything was changed.
    fn give(&self, s: Spot) -> Result<bool> {
        let mut all = self.memory();
        let Some(now) = self.read(s) else {
            all.remove(&s).map_or(Ok(()), |_| self.remember(&all))?;
            return Ok(false);
        };
        let back = match all.get(&s) {
            Some(k) if k.ours.iter().any(|o| same(s, o, &now)) => Some(k.was.clone()),
            Some(_) => None,
            // What was written down is lost, and our name must not stay behind.
            None => Some(without_us(s, &now)).filter(|w| w.as_ref() != Some(&now)),
        };
        if let Some(was) = &back {
            self.write(s, was.as_deref())?;
        }
        if all.remove(&s).is_some() {
            self.remember(&all)?;
        }
        Ok(back.is_some())
    }
    /// Says whether the bus has to look again.
    fn apply(&self, want: &[Option<String>; 2]) -> bool {
        let before = self.read(Spot::Show);
        for (s, w) in SPOTS.into_iter().zip(want) {
            let done = match w {
                Some(w) => self.take(s, w),
                None => self.give(s).map(drop),
            };
            if let Err(e) = done {
                eprintln!("{s:?}: {e}");
            }
        }
        self.read(Spot::Show) != before
    }
}

/// Whether the setting is still what we have made of it. Others may write the same list in another way.
fn same(s: Spot, ours: &str, now: &str) -> bool {
    match s {
        Spot::Folders => first(ours) == first(now),
        Spot::Show => ours == now,
    }
}
fn first(list: &str) -> &str {
    list.split(';').next().unwrap_or_default().trim()
}
/// What was there without us; the same if we are not in it.
fn without_us(s: Spot, now: &str) -> Option<String> {
    match s {
        Spot::Folders if first(now) == IDS[0] => now.split_once(';').map(|n| n.1.to_string()).filter(|n| !n.trim().is_empty()),
        Spot::Show if now.contains(install::FILES) => None,
        _ => Some(now.to_string()),
    }
}

const GROUP: &str = "[Default Applications]";
const KIND: &str = "inode/directory";
fn is_kind(line: &str) -> bool {
    line.split_once('=').is_some_and(|l| l.0.trim() == KIND)
}
/// The lines of the group, as their numbers.
fn group(lines: &[&str]) -> Option<std::ops::Range<usize>> {
    let at = lines.iter().position(|l| l.trim() == GROUP)? + 1;
    Some(at..lines[at..].iter().position(|l| l.trim_start().starts_with('[')).map_or(lines.len(), |n| at + n))
}
fn value(text: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().collect();
    // Of two the last one counts.
    lines[group(&lines)?].iter().rev().find(|l| is_kind(l))?.split_once('=').map(|l| l.1.trim().to_string())
}
/// The list with this one line changed, and everything else as somebody has written it.
fn with(text: &str, to: Option<&str>) -> String {
    let mut lines: Vec<&str> = text.lines().collect();
    let new = to.map(|t| format!("{KIND}={t}"));
    match (group(&lines), &new) {
        (None, None) => return text.into(),
        (None, Some(n)) => {
            if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                lines.push("");
            }
            lines.extend([GROUP, n]);
        }
        (Some(r), _) => {
            let old: Vec<usize> = r.clone().filter(|i| is_kind(lines[*i])).collect();
            match (&new, old.last()) {
                (Some(n), Some(i)) => lines[*i] = n,
                // Below the others, and above the empty line that may follow.
                (Some(n), None) => {
                    let at = r.clone().rev().find(|i| !lines[*i].trim().is_empty()).map_or(r.start, |i| i + 1);
                    lines.insert(at, n);
                }
                (None, _) => {
                    for i in old.iter().rev() {
                        lines.remove(*i);
                    }
                    // A head with nothing below it was ours.
                    if group(&lines).is_some_and(|r| !old.is_empty() && lines[r].iter().all(|l| l.trim().is_empty())) {
                        let r = group(&lines).unwrap_or_default();
                        lines.drain(r.start - 1..r.end);
                        while lines.last().is_some_and(|l| l.trim().is_empty()) {
                            lines.pop();
                        }
                    }
                }
            }
        }
    }
    let end = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let all = lines.join(end);
    // Some editors write none after the last line, and that stays so.
    let last = !all.is_empty() && (text.is_empty() || text.ends_with('\n'));
    all + if last { end } else { "" }
}

/// A file with this in it, or none.
fn put(f: &Path, text: Option<&str>) -> Result<()> {
    let Some(text) = text else { return gone(f) };
    // It may be a link to where somebody keeps all their settings.
    let f = std::fs::canonicalize(f).unwrap_or_else(|_| f.into());
    let allowed = f.metadata().map(|m| m.permissions());
    write_atomic(&f, text.as_bytes())?;
    allowed.map_or(Ok(()), |a| std::fs::set_permissions(&f, a))
}
fn gone(f: &Path) -> Result<()> {
    match std::fs::remove_file(f) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// What programs ask when they want a file shown in its folder.
const NAME: &str = "org.freedesktop.FileManager1";
pub fn service_file() -> PathBuf {
    Desk::here().service
}
fn service() -> String {
    format!("[D-BUS Service]\nName={NAME}\nExec={} --service\n", install::word(&parts::program(0)))
}
fn wants(g: &General) -> [Option<String>; 2] {
    match parts::chosen(0, g) {
        _ if !g.own_files => [None, None],
        // A program without a desktop file cannot be the usual one for anything.
        Some(id) => [Some(id.to_string()).filter(|i| !i.starts_with('/')), None],
        None => [Some(IDS[0].into()), Some(service())],
    }
}
/// Only one process at a time changes them: the guard of the last copy may still be at it.
fn alone() -> Option<File> {
    let at = lock_file();
    std::fs::create_dir_all(at.parent()?).ok()?;
    let f = File::options().create(true).append(true).open(at).ok()?;
    f.lock().ok().map(|_| f)
}
pub fn lock_file() -> PathBuf {
    guard::latch().with_file_name("before.lock")
}
/// The bus looks for services only when it is told to.
pub fn look_again() {
    const BUS: &str = "org.freedesktop.DBus";
    let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) else { return };
    let _ = bus.call_sync(Some(BUS), "/org/freedesktop/DBus", BUS, "ReloadConfig", None, None, gio::DBusCallFlags::NONE, 1000, gio::Cancellable::NONE);
}

/// What the settings say now. Only the installed copy changes anything: any other may be gone tomorrow.
pub fn wish(g: &General) {
    static LAST: Mutex<Option<[Option<String>; 2]>> = Mutex::new(None);
    menu();
    if !install::installed() {
        return;
    }
    let want = wants(g);
    let mut last = LAST.lock().unwrap();
    if last.as_ref() == Some(&want) {
        return;
    }
    let one = alone();
    let changed = Desk::here().apply(&want);
    drop(one);
    *last = Some(want);
    if changed {
        look_again();
    }
}
/// Everything as it was before us. Safe to call at any time, from any process.
pub fn give_back() {
    give_back_if(|| true);
}
/// The question is asked when nobody else can change anything any more: another copy may just be starting.
pub fn give_back_if(alright: impl FnOnce() -> bool) {
    let one = alone();
    let changed = alright() && Desk::here().apply(&[None, None]);
    drop(one);
    if changed {
        look_again();
    }
}
/// The same when a copy ends, if it is the one that has changed anything.
pub fn ended() {
    if install::installed() {
        give_back();
    }
}

/// Both apps in the menu of the desktop, where GNOME draws it.
fn menu() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        bridge::on("desk.chosen", |_, what| {
            let files = what == "files";
            util::thread("open", move || parts::launch(IDS[if files { 0 } else { 1 }]));
        });
        bridge::tell("desk.menu", json!([["files", tr("Files")], ["tasks", tr("Task Manager")]]));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A desktop of its own, with a folder for the settings and one for the data.
    struct Own(PathBuf, Desk);
    impl Own {
        fn new(name: &str) -> Own {
            let dir = std::env::temp_dir().join(format!("smooth-instead-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("config")).unwrap();
            let desk = Desk::new(&dir.join("config"), &dir.join("data"));
            Own(dir, desk)
        }
        fn list(&self) -> String {
            std::fs::read_to_string(&self.1.list).unwrap_or_default()
        }
        fn set(&self, text: &str) {
            std::fs::write(&self.1.list, text).unwrap();
        }
        fn opens(&self) -> String {
            self.1.read(Spot::Folders).map(|v| first(&v).to_string()).unwrap_or_default()
        }
        /// As the desktop does it when somebody chooses another app in its settings.
        fn choose(&self, id: &str) {
            self.1.write(Spot::Folders, Some(&format!("{id};"))).unwrap();
        }
    }
    impl Drop for Own {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    const SERVICE: &str = "[D-BUS Service]\nExec=/x/smooth-files --service\n";
    const LIST: &str =
        "[Added Associations]\ntext/plain=a.desktop;\n\n[Default Applications]\n# mine\ntext/html=web.desktop\ninode/directory=nemo.desktop;thunar.desktop;\n\n[Removed Associations]\nx/y=z.desktop\n";
    fn on() -> [Option<String>; 2] {
        [Some(IDS[0].into()), Some(SERVICE.into())]
    }
    const OFF: [Option<String>; 2] = [None, None];

    #[test]
    fn it_all_comes_back() {
        let d = Own::new("back");
        d.set(LIST);
        assert!(d.1.apply(&on()));
        assert_eq!(d.list(), LIST.replace("=nemo", &format!("={};nemo", IDS[0])));
        assert_eq!(d.1.read(Spot::Show).as_deref(), Some(SERVICE));
        assert!(d.1.apply(&OFF));
        assert_eq!(d.list(), LIST);
        assert!(!d.1.service.exists() && !d.1.memory.exists());
    }
    #[test]
    fn where_nothing_was_nothing_stays() {
        let d = Own::new("nothing");
        d.1.apply(&on());
        assert_eq!(d.list(), format!("{GROUP}\n{KIND}={}\n", IDS[0]));
        d.1.apply(&OFF);
        assert!(!d.1.list.exists() && !d.1.service.exists() && !d.1.memory.exists());
        let before = "[Added Associations]\na/b=c.desktop\n";
        d.set(before);
        d.1.apply(&on());
        d.1.apply(&OFF);
        assert_eq!(d.list(), before);
    }
    #[test]
    fn starting_and_ending_twice_loses_nothing() {
        let d = Own::new("twice");
        d.set(LIST);
        std::fs::create_dir_all(d.1.service.parent().unwrap()).unwrap();
        std::fs::write(&d.1.service, "theirs").unwrap();
        for _ in 0..2 {
            d.1.apply(&on());
            // Two copies, or the same one that was not able to give anything back.
            d.1.apply(&on());
            assert_eq!(d.opens(), IDS[0]);
            d.1.apply(&OFF);
            d.1.apply(&OFF);
            assert_eq!((d.list().as_str(), d.1.read(Spot::Show).as_deref()), (LIST, Some("theirs")));
        }
    }
    #[test]
    fn whoever_changes_it_keeps_it() {
        let d = Own::new("theirs");
        d.set(LIST);
        d.1.apply(&on());
        d.choose("dolphin.desktop");
        std::fs::write(&d.1.service, "another").unwrap();
        // A change of some other setting does not take it again.
        d.1.apply(&on());
        d.1.apply(&on());
        assert_eq!(d.opens(), "dolphin.desktop");
        d.1.apply(&OFF);
        assert_eq!((d.opens().as_str(), d.1.read(Spot::Show).as_deref()), ("dolphin.desktop", Some("another")));
        // The next start takes their choice as what was before.
        d.1.apply(&on());
        assert_eq!(d.opens(), IDS[0]);
        d.1.apply(&OFF);
        assert_eq!(d.opens(), "dolphin.desktop");
    }
    #[test]
    fn choosing_what_was_before_is_a_choice_too() {
        let d = Own::new("same");
        d.set(LIST);
        d.1.apply(&on());
        d.choose("nemo.desktop");
        d.1.apply(&on());
        assert_eq!(d.opens(), "nemo.desktop");
    }
    #[test]
    fn another_app_can_take_our_place_in_between() {
        let d = Own::new("other");
        d.set(LIST);
        d.1.apply(&on());
        d.1.apply(&[Some("pcmanfm.desktop".into()), None]);
        assert!(d.opens() == "pcmanfm.desktop" && !d.1.service.exists());
        d.1.apply(&on());
        assert_eq!(d.opens(), IDS[0]);
        d.1.apply(&OFF);
        assert_eq!(d.list(), LIST);
    }
    /// It may end at any point. Each step is a file that is written, so every state between two of them is tried.
    #[test]
    fn a_crash_between_two_steps_loses_nothing() {
        let (ours, was) = (format!("{};nemo.desktop;thunar.desktop;", IDS[0]), "nemo.desktop;thunar.desktop;");
        let kept = |done| Kept { was: Some(was.into()), ours: vec![IDS[0].into()], done, theirs: false };
        // Taking: written down, changed, and that written down. Giving back: changed, and then forgotten.
        for (now, memory) in [(was, Some(kept(false))), (&ours, Some(kept(false))), (&ours, Some(kept(true))), (was, Some(kept(true))), (was, None)] {
            for again in [false, true] {
                let d = Own::new("crash");
                d.set(&with(LIST, Some(now)));
                d.1.remember(&memory.clone().map(|k| (Spot::Folders, k)).into_iter().collect()).unwrap();
                // The guard gives back, or the next copy does before it begins.
                d.1.apply(&OFF);
                assert_eq!(d.list(), LIST, "{now} {memory:?}");
                if again {
                    d.1.apply(&on());
                    assert_eq!(d.opens(), IDS[0]);
                    d.1.apply(&OFF);
                    assert_eq!(d.list(), LIST);
                }
            }
        }
        // Changed by somebody after it was written down, and before anything of ours was there.
        let d = Own::new("crash-changed");
        d.set(&with(LIST, Some("dolphin.desktop")));
        d.1.remember(&[(Spot::Folders, kept(false))].into_iter().collect()).unwrap();
        d.1.apply(&on());
        assert_eq!(d.opens(), IDS[0]);
        d.1.apply(&OFF);
        assert_eq!(d.opens(), "dolphin.desktop");
    }
    #[test]
    fn our_name_does_not_stay_when_the_memory_is_lost() {
        let d = Own::new("lost");
        d.set(LIST);
        d.1.apply(&on());
        std::fs::remove_file(&d.1.memory).unwrap();
        // Also if it is taken once more before it is given back.
        d.1.apply(&on());
        d.1.apply(&OFF);
        assert!(d.list() == LIST && !d.1.service.exists());
        d.1.apply(&on());
        std::fs::write(&d.1.memory, "no json").unwrap();
        d.1.apply(&OFF);
        assert!(d.list() == LIST && !d.1.service.exists());
    }
    #[test]
    fn a_link_stays_a_link() {
        let d = Own::new("link");
        let real = d.0.join("dotfiles.list");
        std::fs::write(&real, LIST).unwrap();
        std::os::unix::fs::symlink(&real, &d.1.list).unwrap();
        d.1.apply(&on());
        assert!(d.1.list.is_symlink() && std::fs::read_to_string(&real).unwrap().contains(IDS[0]));
        d.1.apply(&OFF);
        assert!(d.1.list.is_symlink() && std::fs::read_to_string(&real).unwrap() == LIST);
    }
    #[test]
    fn one_line_changes_and_no_other() {
        assert_eq!(value(LIST).as_deref(), Some("nemo.desktop;thunar.desktop;"));
        assert_eq!(value("[Added Associations]\ninode/directory=a.desktop\n"), None);
        assert_eq!(with("", Some("a")), format!("{GROUP}\n{KIND}=a\n"));
        assert_eq!(with(&with("[Default Applications]\na/b=c\n\n[X]\n", Some("a")), None), "[Default Applications]\na/b=c\n\n[X]\n");
        assert_eq!(with("[X]\na=b\n", None), "[X]\na=b\n");
    }
    /// Another editor may have written it, with other ends of its lines or with none after the last.
    #[test]
    fn the_ends_of_the_lines_stay() {
        for text in [LIST.to_string(), LIST.replace('\n', "\r\n"), LIST.trim_end().into(), "[X]\na=b".into(), "[X]\r\na=b".into(), format!("{GROUP}\n{KIND}=a")] {
            let was = value(&text);
            let ours = with(&text, Some("b"));
            assert_eq!((value(&ours).as_deref(), with(&ours, was.as_deref())), (Some("b"), text));
        }
    }
}
