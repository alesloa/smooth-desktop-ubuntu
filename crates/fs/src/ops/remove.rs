//! The trash, and deleting for good.
use super::admin::Step;
use super::ctl::Stopped;
use super::run::{already, End, Fail, Run};
use super::sys::{self, Id};
use super::tree::{count, go, outermost};
use crate::undo::Act;
use crate::Entry;
use smooth_kit::gio::{self, prelude::*};
use smooth_kit::{glib, t, tf};
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{DirEntryExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// Something that went to the trash.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Trashed {
    /// Where it was.
    pub from: PathBuf,
    /// Where it is, in `files` of a trash.
    pub at: PathBuf,
    pub dev: u64,
    pub ino: u64,
}

pub(crate) fn trash(run: &mut Run, all: &[PathBuf]) -> Result<(), Stopped> {
    let all = outermost(all.iter());
    run.many = all.len() > 1;
    run.ctl.more(0, all.len() as u64);
    let mut gone = vec![];
    let r = all.into_iter().try_for_each(|p| {
        run.ctl.path(p);
        if let End::Done(t) = run.attempt(p, None, |_| to_trash(p))? {
            gone.push(t);
        }
        run.ctl.did(0, 1);
        Ok(())
    });
    run.act(Act::Trashed(gone));
    r
}
/// An app that runs as a test leaves the real trash alone, unless it was given one of its own.
fn off() -> bool {
    (cfg!(test) || std::env::var_os("SMOOTH_HOME").is_some()) && std::env::var_os("XDG_DATA_HOME").is_none_or(|d| !Path::new(&d).join("only-a-test").exists())
}
/// The system knows which trash is the right one. It does not say under which name, so that is found out.
pub(crate) fn to_trash(p: &Path) -> Result<Trashed, Fail> {
    let m = p.symlink_metadata()?;
    if off() {
        return Err(Fail::Say("no trash in a test".into()));
    }
    let closed = |e: &glib::Error| e.matches(gio::IOErrorEnum::PermissionDenied);
    let at = sys::opened(p, closed, || gio::File::for_path(p).trash(gio::Cancellable::NONE).map(|_| find(p, &m).unwrap_or_default()))
        .map_err(|e| match e.kind::<gio::IOErrorEnum>() {
        Some(gio::IOErrorEnum::NotSupported) => Fail::Say(t!("На этом диске нет корзины", "This drive has no trash", ja: "このドライブにはごみ箱がありません", pt: "Esta unidade não tem lixeira", zh: "此磁盘没有回收站", es: "Esta unidad no tiene papelera", de: "Dieses Laufwerk hat keinen Papierkorb", fr: "Ce disque n’a pas de corbeille", tr: "Bu sürücüde çöp kutusu yok", tw: "此磁碟沒有資源回收筒", ko: "이 드라이브에는 휴지통이 없습니다", uk: "На цьому диску немає кошика", pl: "Ten dysk nie ma kosza", it: "Questa unità non ha un cestino").into()),
        Some(k) => match k {
            gio::IOErrorEnum::PermissionDenied => std::io::Error::from_raw_os_error(libc::EACCES).into(),
            gio::IOErrorEnum::NotFound => std::io::Error::from_raw_os_error(libc::ENOENT).into(),
            gio::IOErrorEnum::NoSpace => std::io::Error::from_raw_os_error(libc::ENOSPC).into(),
            gio::IOErrorEnum::ReadOnly => std::io::Error::from_raw_os_error(libc::EROFS).into(),
            gio::IOErrorEnum::Busy => std::io::Error::from_raw_os_error(libc::EBUSY).into(),
            _ => Fail::Say(e.message().into()),
        },
        None => Fail::Say(e.message().into()),
    })?;
    Ok(Trashed { from: p.into(), at, dev: m.dev(), ino: m.ino() })
}
fn find(p: &Path, m: &std::fs::Metadata) -> Option<PathBuf> {
    let name = p.file_name()?;
    let it = |q: &Path| q.symlink_metadata().is_ok_and(|n| sys::same(&n, m));
    let mut dirs = vec![glib::user_data_dir().join("Trash")];
    let dir = std::fs::canonicalize(p.parent()?).ok()?;
    let top = dir.ancestors().take_while(|d| d.metadata().is_ok_and(|n| n.dev() == m.dev())).last().map(Path::to_path_buf);
    dirs.extend(top.into_iter().flat_map(|t| of_drive(&t)));
    dirs.iter().find_map(|d| {
        let files = d.join("files");
        (1..40).map(|n| files.join(numbered(name, n))).find(|q| it(q)).or_else(|| std::fs::read_dir(&files).ok()?.flatten().filter(|e| e.ino() == m.ino()).map(|e| e.path()).find(|q| it(q)))
    })
}
/// The names the trash gives: `a.2.txt`.
fn numbered(name: &OsStr, n: u32) -> OsString {
    let b = name.as_bytes();
    let dot = b.iter().position(|c| *c == b'.').unwrap_or(b.len());
    if n == 1 {
        name.into()
    } else {
        OsString::from_vec([&b[..dot], format!(".{n}").as_bytes(), &b[dot..]].concat())
    }
}
fn of_drive(top: &Path) -> [PathBuf; 2] {
    let uid = unsafe { libc::getuid() };
    [top.join(".Trash").join(uid.to_string()), top.join(format!(".Trash-{uid}"))]
}
/// All of them that are ours: of the home folder and of each drive.
pub(crate) fn trashes() -> Vec<PathBuf> {
    let uid = unsafe { libc::getuid() };
    if off() {
        return vec![];
    }
    let mut all = vec![glib::user_data_dir().join("Trash")];
    if std::env::var_os("SMOOTH_HOME").is_some() {
        return all;
    }
    let drives =
        sys::mounts().into_iter().filter(|(_, kind)| !matches!(kind.as_str(), "autofs" | "proc" | "sysfs" | "cgroup2" | "devpts" | "securityfs" | "debugfs" | "tracefs" | "bpf" | "pstore" | "nsfs"));
    all.extend(drives.flat_map(|(at, _)| of_drive(&at)).filter(|d| d.symlink_metadata().is_ok_and(|m| m.is_dir() && m.uid() == uid)));
    all.sort();
    all.dedup();
    all
}
pub(crate) fn empty(run: &mut Run, trashes: &[PathBuf]) -> Result<(), Stopped> {
    run.many = true;
    run.ctl.counting(true);
    let mut all = vec![];
    for t in trashes {
        for e in std::fs::read_dir(t.join("files")).into_iter().flatten().flatten() {
            let (b, n) = count(run, &e.path())?;
            run.ctl.more(b, n);
            all.push(e.path());
        }
    }
    run.ctl.counting(false);
    run.barrier = !all.is_empty();
    for p in &all {
        if wipe(run, p, p)? {
            forget(p);
        }
    }
    // What is left of things that were not there, and what the system was deleting itself.
    for t in trashes {
        for e in std::fs::read_dir(t.join("info")).into_iter().flatten().flatten() {
            let at = e.path();
            let file = at.file_stem().map(|n| t.join("files").join(n));
            if at.extension().is_some_and(|x| x == "trashinfo") && file.is_some_and(|f| f.symlink_metadata().is_err()) {
                let _ = std::fs::remove_file(at);
            }
        }
        for e in std::fs::read_dir(t.join("expunged")).into_iter().flatten().flatten() {
            wipe(run, &e.path(), &e.path())?;
        }
    }
    Ok(())
}
/// The note on where something in the trash was.
fn note(at: &Path) -> Option<PathBuf> {
    let files = at.parent().filter(|d| d.file_name() == Some(OsStr::new("files")))?;
    let mut name = at.file_name()?.to_os_string();
    name.push(".trashinfo");
    Some(files.parent()?.join("info").join(name))
}
fn forget(at: &Path) {
    if let Some(n) = note(at) {
        let _ = std::fs::remove_file(n);
    }
}

pub(crate) fn restore(run: &mut Run, all: &[Entry]) -> Result<(), Stopped> {
    let all: Vec<_> = all.iter().map(|e| (e.path.clone(), e.origin.clone().unwrap_or_default())).collect();
    back(run, &all)
}
pub(crate) fn back(run: &mut Run, all: &[(PathBuf, PathBuf)]) -> Result<(), Stopped> {
    run.many = all.len() > 1;
    run.ctl.more(0, all.len() as u64);
    for (at, to) in all {
        let ready = run.attempt(to, None, |_| {
            if !note(at).is_some_and(|n| n.exists()) || !to.is_absolute() {
                return Err(not_found(at));
            }
            at.symlink_metadata()?;
            Ok(std::fs::create_dir_all(to.parent().unwrap_or(to))?)
        })?;
        if ready == End::Done(()) {
            let r = go(run, &[(at.clone(), to.clone())], true);
            if at.symlink_metadata().is_err() {
                forget(at);
            }
            r?;
        }
    }
    // For undo these are no moves: they go to the trash again.
    run.acts.retain(|a| !matches!(a, Act::Emptied(_)));
    for a in &mut run.acts {
        if let Act::Moved(pairs) = a {
            *a = Act::Restored(pairs.iter().filter_map(|(at, to)| Id::of(to).map(|i| Trashed { from: to.clone(), at: at.clone(), dev: i.dev, ino: i.ino })).collect());
        }
    }
    Ok(())
}
pub(crate) fn not_found(p: &Path) -> Fail {
    Fail::Say(
        tf!("Не найдено: {}", "Not found: {}", ar: "غير موجود: {}", ja: "見つかりません: {}", pt: "Não encontrado: {}", zh: "找不到：{}", es: "No encontrado: {}", de: "Nicht gefunden: {}", fr: "Introuvable : {}", tr: "Bulunamadı: {}", tw: "找不到：{}", ko: "찾을 수 없습니다: {}", uk: "Не знайдено: {}", pl: "Nie znaleziono: {}", p.display()),
    )
}
/// Out of the trash to exactly this place, or not at all.
pub(crate) fn put_back(t: &Trashed) -> Result<(), Fail> {
    let m = t.at.symlink_metadata().map_err(|_| not_found(&t.from))?;
    if (m.dev(), m.ino()) != (t.dev, t.ino) {
        return Err(not_found(&t.from));
    }
    std::fs::create_dir_all(t.from.parent().unwrap_or(&t.from))?;
    match sys::rename_new(&t.at, &t.from) {
        Err(e) if sys::code(&e) == libc::EEXIST => Err(already(&t.from)),
        Err(e) => Err(e.into()),
        Ok(()) => {
            forget(&t.at);
            Ok(())
        }
    }
}

pub(crate) fn delete(run: &mut Run, all: &[PathBuf]) -> Result<(), Stopped> {
    let all = outermost(all.iter());
    run.many = all.len() > 1;
    run.enter(all.iter().map(|p| p.as_path()))?;
    run.ctl.counting(true);
    for p in &all {
        let (b, n) = count(run, p)?;
        run.ctl.more(b, n);
        run.many |= n > 1;
    }
    run.ctl.counting(false);
    run.barrier = true;
    let trashes: Vec<PathBuf> = trashes().iter().map(|t| t.join("files")).collect();
    for p in all {
        let free = run.attempt(p, None, |_| no_drive_in(p))?;
        if free == End::Done(()) && wipe(run, p, p)? && trashes.iter().any(|t| p.parent() == Some(t)) {
            forget(p);
        }
    }
    Ok(())
}
/// A drive that is mounted in a folder does not go with the folder.
pub(crate) fn no_drive_in(p: &Path) -> Result<(), Fail> {
    if !p.symlink_metadata()?.is_dir() {
        return Ok(());
    }
    let real = std::fs::canonicalize(p)?;
    match sys::mounts().into_iter().find(|(m, _)| m.starts_with(&real)) {
        Some((m, _)) => Err(Fail::Say(
            tf!("Здесь подключён другой диск: {}", "Another drive is mounted in it: {}", ja: "別のドライブがマウントされています: {}", pt: "Outra unidade está montada ali: {}", zh: "其中挂载了另一个磁盘：{}", es: "Hay otra unidad montada ahí: {}", de: "Darin ist ein anderes Laufwerk eingehängt: {}", fr: "Un autre disque y est monté : {}", tr: "İçinde başka bir sürücü bağlı: {}", tw: "其中掛載了另一個磁碟：{}", ko: "다른 드라이브가 연결되어 있습니다: {}", uk: "Тут підключено інший диск: {}", pl: "Jest w nim zamontowany inny dysk: {}", it: "Contiene un’altra unità montata: {}", m.display()),
        )),
        None => Ok(()),
    }
}
/// Gives back whether all of it is gone. Links go, never what they lead to.
fn wipe(run: &mut Run, p: &Path, top: &Path) -> Result<bool, Stopped> {
    run.ctl.path(p);
    let step = || Step::Delete { at: p.into() };
    let r = run.attempt(p, Some(&step), |_| {
        let m = match p.symlink_metadata() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            r => r?,
        };
        if !m.is_dir() {
            file(p, top)?;
            return Ok(Some((m.len(), vec![])));
        }
        open_up(p, &m);
        Ok(Some((0, std::fs::read_dir(p)?.map(|e| e.map(|e| e.file_name())).collect::<Result<Vec<_>, _>>()?)))
    })?;
    let names = match r {
        End::Done(None) | End::Admin => return Ok(true),
        End::Skipped => return Ok(false),
        End::Done(Some((n, names))) if names.is_empty() && p.symlink_metadata().is_err() => {
            run.ctl.did(n, 1);
            return Ok(true);
        }
        End::Done(Some((_, names))) => names,
    };
    let mut whole = true;
    for n in names {
        whole &= wipe(run, &p.join(n), top)?;
    }
    if whole {
        let r = run.attempt(p, Some(&step), |_| Ok(folder(p, top)?))?;
        whole = r != End::Skipped;
    }
    run.ctl.did(0, 1);
    Ok(whole)
}
/// A folder of ours that is closed for writing would keep what is in it.
fn open_up(dir: &Path, m: &std::fs::Metadata) {
    if m.uid() == unsafe { libc::geteuid() } && m.mode() & 0o700 != 0o700 {
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(m.mode() & 0o777 | 0o700));
    }
}
fn removing(p: &Path, top: &Path, f: impl Fn() -> std::io::Result<()>) -> std::io::Result<()> {
    f().or_else(|e| {
        let Some(dir) = p.parent().filter(|d| sys::code(&e) == libc::EACCES && d.starts_with(top)) else { return Err(e) };
        open_up(dir, &dir.symlink_metadata()?);
        f()
    })
}
/// `top` is what the user has chosen: only folders in it are opened for writing.
pub(crate) fn file(p: &Path, top: &Path) -> std::io::Result<()> {
    removing(p, top, || std::fs::remove_file(p))
}
pub(crate) fn folder(p: &Path, top: &Path) -> std::io::Result<()> {
    removing(p, top, || std::fs::remove_dir(p))
}
