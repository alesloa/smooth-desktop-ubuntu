//! Copying and moving, whole folders too. A file gets its name when it is complete. What is moved to another drive is
//! removed from the old one when all of it is safe on the new one, and only what nobody has changed in between.
use super::admin::{Over, Step};
use super::ctl::Stopped;
use super::run::{not_enough, End, Fail, Run};
use super::sys::{self, Id};
use super::Answer;
use crate::undo::{Act, Record, Stamp};
use smooth_kit::{t, tf};
use std::collections::{HashMap, HashSet};
use std::fs::Metadata;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// One file or folder this job has made.
pub(crate) struct Made {
    from: PathBuf,
    /// The source when it was read.
    was: Id,
    at: PathBuf,
    id: Id,
    folder: bool,
    /// Something else had this name before, and is gone.
    over: bool,
}
/// A whole that undo takes back at once: something made, with all that was made in it.
struct Unit {
    from: PathBuf,
    at: PathBuf,
    /// Of `log`. Empty: renamed, with no need to copy.
    log: std::ops::Range<usize>,
    /// What had this name before is gone. This stays when the job is taken back, or there would be neither.
    over: bool,
}
/// What other things of this job are called. Nobody is asked whether one of them may replace another: on many drives `a`
/// and `A` are one name, and the first would be gone.
#[derive(Default)]
struct Taken(HashMap<String, Vec<PathBuf>>);
impl Taken {
    fn key(p: &Path) -> String {
        p.to_string_lossy().to_lowercase()
    }
    fn add(&mut self, p: &Path) {
        self.0.entry(Taken::key(p)).or_default().push(p.into());
    }
    /// `now` is what has this name at the moment.
    fn has(&self, p: &Path, now: &Metadata) -> bool {
        self.0.get(&Taken::key(p)).is_some_and(|all| all.iter().any(|q| q == p || q.symlink_metadata().is_ok_and(|m| sys::same(&m, now))))
    }
}
enum Put {
    There(Option<Made>),
    /// On another drive.
    Far,
    /// Somebody has taken the name in the meantime.
    Taken,
}
struct Tree<'r, 'a> {
    run: &'r mut Run<'a>,
    moving: bool,
    log: Vec<Made>,
    units: Vec<Unit>,
    /// Folders this job has made: never copied themselves.
    mine: HashSet<(u64, u64)>,
    /// The size of this, and of all that is in it, is known.
    counted: Option<PathBuf>,
    taken: Taken,
    /// Folders that were moved into others, with their rights, and those of them that are gone.
    merged: HashMap<PathBuf, u32>,
    emptied: Vec<(PathBuf, u32)>,
}

pub(crate) fn copy(run: &mut Run, from: &[PathBuf], to: &Path) -> Result<(), Stopped> {
    let here = to.metadata().ok();
    let mut beside = HashSet::new();
    let pair = |f: &PathBuf| {
        let name = f.file_name()?;
        // Beside itself it gets another name.
        let own = f.parent().and_then(|d| d.metadata().ok()).zip(here.as_ref()).is_some_and(|(a, b)| sys::same(&a, b));
        let folder = f.symlink_metadata().is_ok_and(|m| m.is_dir());
        let mut at = to.join(if own { sys::free(to, name, folder) } else { name.into() });
        while own && !beside.insert(at.clone()) {
            at = to.join(sys::next(at.file_name().unwrap_or(name), folder));
        }
        Some((f.clone(), at))
    };
    copy_to(run, &from.iter().filter_map(pair).collect::<Vec<_>>())
}
pub(crate) fn copy_to(run: &mut Run, pairs: &[(PathBuf, PathBuf)]) -> Result<(), Stopped> {
    let Some(to) = pairs.first().and_then(|p| p.1.parent()).map(Path::to_path_buf) else { return Ok(()) };
    run.many |= pairs.len() > 1;
    run.enter(pairs.iter().map(|p| p.0.as_path()).chain([to.as_path()]))?;
    run.ctl.counting(true);
    let (mut bytes, mut clash) = (0, false);
    for (f, at) in pairs {
        let (b, n) = count(run, f)?;
        run.ctl.more(b, n);
        run.many |= n > 1;
        bytes += b;
        clash |= at.symlink_metadata().is_ok();
    }
    run.ctl.counting(false);
    if !clash && !sys::shares(&to) && !room(run, &to, bytes)? {
        return Ok(());
    }
    let mut t = Tree::new(run, false);
    // What was finished before a stop stays.
    let r = pairs.iter().try_for_each(|(f, at)| t.top(f, at));
    let (log, units) = (std::mem::take(&mut t.log), std::mem::take(&mut t.units));
    let records = units.into_iter().filter(|u| !u.over).map(|u| {
        let stamp = log[u.log].iter().filter_map(|m| Some(Stamp::part(m.at.strip_prefix(&u.at).ok()?, &m.id, m.folder))).collect();
        Record { from: Some(u.from), at: u.at, stamp }
    });
    let records = records.collect();
    run.act(Act::Copied(records));
    r
}

/// Each to where it says. On the same drive this is only a new name.
pub(crate) fn go(run: &mut Run, pairs: &[(PathBuf, PathBuf)], quiet: bool) -> Result<(), Stopped> {
    run.many |= pairs.len() > 1;
    run.enter(pairs.iter().flat_map(|(a, b)| [a.as_path(), b.as_path()]))?;
    let inner: HashSet<&PathBuf> = outermost(pairs.iter().map(|p| &p.0)).into_iter().collect();
    let pairs: Vec<_> = pairs.iter().filter(|p| inner.contains(&p.0)).collect();
    if !quiet {
        run.ctl.more(0, pairs.len() as u64);
    }
    let mut t = Tree::new(run, true);
    let r = pairs.iter().try_for_each(|(from, to)| {
        // Where it is already, in whatever way it is written.
        let same_dir = || Some(sys::same(&from.parent()?.metadata().ok()?, &to.parent()?.metadata().ok()?));
        if from.file_name() == to.file_name() && same_dir() == Some(true) {
            return Ok(());
        }
        t.top(from, to)
    });
    let (units, emptied) = (std::mem::take(&mut t.units), std::mem::take(&mut t.emptied));
    run.act(Act::Moved(units.into_iter().filter(|u| !u.over).map(|u| (u.from, u.at)).collect()));
    run.act(Act::Emptied(emptied));
    r
}

/// Bytes and things in all of it. What cannot be read is told when it is its turn.
pub(crate) fn count(run: &Run, top: &Path) -> Result<(u64, u64), Stopped> {
    let (mut bytes, mut items) = (0, 0);
    let mut next = vec![top.to_path_buf()];
    while let Some(p) = next.pop() {
        run.ctl.go()?;
        let Ok(m) = p.symlink_metadata() else { continue };
        items += 1;
        if m.is_dir() {
            next.extend(std::fs::read_dir(&p).into_iter().flatten().flatten().map(|e| e.path()));
        } else if m.is_file() {
            bytes += m.len();
        }
    }
    Ok((bytes, items))
}
/// Without what is in another one of them anyway.
pub(crate) fn outermost<'p>(all: impl Iterator<Item = &'p PathBuf>) -> Vec<&'p PathBuf> {
    let mut seen = HashSet::new();
    let all: Vec<&PathBuf> = all.filter(|p| seen.insert(*p)).collect();
    all.into_iter().filter(|p| !p.ancestors().skip(1).any(|a| seen.contains(&a.to_path_buf()))).collect()
}
/// Whether that much fits there. The user can make room and try again.
pub(crate) fn room(run: &mut Run, at: &Path, bytes: u64) -> Result<bool, Stopped> {
    let r = run.attempt(at, None, |_| match sys::space(at) {
        Some(free) if free < bytes => Err(not_enough(bytes, free)),
        _ => Ok(()),
    })?;
    Ok(r == End::Done(()))
}
fn itself(src: &Path, moving: bool) -> String {
    if moving {
        tf!("Нельзя переместить {} в себя или свою подпапку", "Cannot move {} into itself or its subfolder", ar: "لا يمكن نقل {} إلى نفسه أو إلى مجلده الفرعي", ja: "{} を自身またはサブフォルダーに移動できません", pt: "Não é possível mover {} para dentro de si mesmo ou de uma subpasta", zh: "无法将 {} 移动到其自身或其子文件夹中", es: "No se puede mover {} dentro de sí mismo o de una subcarpeta", de: "{} kann nicht in sich selbst oder einen Unterordner verschoben werden", fr: "Impossible de déplacer {} dans lui-même ou un sous-dossier", tr: "{} kendisinin veya alt klasörünün içine taşınamaz", tw: "無法將 {} 移動至其自身或其子資料夾中", uk: "Не можна перемістити {} до себе або у свою підтеку", pl: "Nie można przenieść {} do niego samego ani do jego podfolderu", src.display())
    } else {
        tf!("Нельзя скопировать {} в себя или свою подпапку", "Cannot copy {} into itself or its subfolder", ja: "{} を自身またはサブフォルダーにコピーできません", pt: "Não é possível copiar {} para dentro de si mesmo ou de uma subpasta", zh: "无法将 {} 复制到其自身或其子文件夹中", es: "No se puede copiar {} dentro de sí mismo o de una subcarpeta", de: "{} kann nicht in sich selbst oder einen Unterordner kopiert werden", fr: "Impossible de copier {} dans lui-même ou un sous-dossier", tr: "{} kendisinin veya alt klasörünün içine kopyalanamaz", tw: "無法將 {} 複製到其自身或其子資料夾中", uk: "Не можна скопіювати {} до себе або у свою підтеку", pl: "Nie można skopiować {} do niego samego ani do jego podfolderu", src.display())
    }
}
fn left_out(run: &Run, src: &Path) -> Result<(), Stopped> {
    let (b, n) = count(run, src)?;
    run.ctl.less(b, n);
    Ok(())
}

impl<'r, 'a> Tree<'r, 'a> {
    fn new(run: &'r mut Run<'a>, moving: bool) -> Tree<'r, 'a> {
        Tree { run, moving, log: vec![], units: vec![], mine: HashSet::new(), counted: None, taken: Taken::default(), merged: HashMap::new(), emptied: vec![] }
    }
    fn top(&mut self, src: &Path, dst: &Path) -> Result<(), Stopped> {
        let (log, units, acts) = (self.log.len(), self.units.len(), self.run.acts.len());
        let m = src.symlink_metadata();
        if m.as_ref().is_ok_and(|m| m.is_dir()) && m.is_ok_and(|m| sys::inside(dst.parent().unwrap_or(dst), &m)) {
            self.run.failed(src, itself(src, self.moving));
            return Ok(());
        }
        let r = self.node(src, dst);
        if self.moving {
            if r.is_err() {
                self.take_back(log);
                let whole = |u: &Unit| u.log.is_empty();
                let kept: Vec<Unit> = self.units.drain(units..).filter(whole).collect();
                self.units.extend(kept);
            } else {
                self.remove_old(log, units);
            }
        }
        if r.is_err() {
            if !self.moving {
                self.take_back(log);
                self.units.truncate(units);
            }
            self.old_back(acts);
        }
        // What lies at the top is what the window selects.
        let parent = dst.parent();
        for u in &self.units[units..] {
            if u.at.parent() == parent && u.at.symlink_metadata().is_ok() {
                self.run.out.made.push(u.at.clone());
            }
        }
        r.map(drop)
    }

    /// Gives back whether all of it is there now, so that the source can go.
    fn node(&mut self, src: &Path, dst: &Path) -> Result<bool, Stopped> {
        let End::Done(m) = self.run.attempt(src, None, |_| Ok(src.symlink_metadata()?))? else { return Ok(false) };
        if m.is_dir() && self.mine.contains(&(m.dev(), m.ino())) {
            return Ok(false);
        }
        self.run.ctl.path(src);
        let mut dst = dst.to_path_buf();
        loop {
            let mut over = false;
            let old = self.run.attempt(src, None, |_| match dst.symlink_metadata() {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                r => Ok(Some(r?)),
            })?;
            let End::Done(old) = old else { return Ok(false) };
            if let Some(old) = old {
                let target = dst.metadata().ok();
                let old_dir = target.as_ref().is_some_and(|m| m.is_dir());
                if self.taken.has(&dst, &old) {
                    dst = self.other_name(&dst, m.is_dir());
                    continue;
                }
                if sys::same(&m, &old) || m.is_dir() && old_dir && target.is_some_and(|t| sys::same(&m, &t) || sys::inside(&dst, &m)) {
                    if self.moving && !m.is_dir() && m.nlink() > 1 {
                        // Another name of the same file, or the same name reached in another way?
                        let real = |p: &Path| Some(std::fs::canonicalize(p.parent()?).ok()?.join(p.file_name()?));
                        if real(src).is_some() && real(src) != real(&dst) {
                            let r = self.run.attempt(src, None, |_| Ok(std::fs::remove_file(src)?))?;
                            self.run.barrier = true;
                            return Ok(r == End::Done(()));
                        }
                    }
                    self.run.failed(src, itself(src, self.moving));
                    return Ok(false);
                }
                let both = if m.is_dir() == old_dir { Some(old_dir) } else { None };
                match (self.run.exists(src, &dst, both)?, both) {
                    (Answer::Merge | Answer::ReplaceOlder, Some(true)) => return self.merge(src, &dst),
                    (Answer::Replace, Some(false)) => over = true,
                    (Answer::ReplaceOlder, Some(false)) if (m.mtime(), m.mtime_nsec()) > (old.mtime(), old.mtime_nsec()) => over = true,
                    (Answer::Replace, _) => {
                        if sys::inside(src, &old) {
                            self.run.failed(src, itself(src, self.moving));
                            return Ok(false);
                        }
                        // A whole folder is not thrown away for good with one answer.
                        let r = self.run.attempt(&dst, None, |_| super::remove::to_trash(&dst))?;
                        let End::Done(t) = r else { return Ok(false) };
                        self.run.act(Act::Trashed(vec![t]));
                    }
                    (Answer::KeepBoth, _) => {
                        dst = self.other_name(&dst, m.is_dir());
                        continue;
                    }
                    _ => {
                        left_out(self.run, src)?;
                        return Ok(false);
                    }
                }
            }
            match self.put(src, &dst, &m, over)? {
                None => continue,
                Some(whole) => return Ok(whole),
            }
        }
    }
    fn other_name(&self, dst: &Path, folder: bool) -> PathBuf {
        let (dir, name) = (dst.parent().unwrap_or(dst), dst.file_name().unwrap_or_default());
        dir.join(sys::free(dir, name, folder))
    }

    /// `None`: the name is taken after all.
    fn put(&mut self, src: &Path, dst: &Path, m: &Metadata, over: bool) -> Result<Option<bool>, Stopped> {
        let (moving, first) = (self.moving, self.log.len());
        let why = if over { Over::Replace } else { Over::Ask };
        let step = || if moving { Step::Move { from: src.into(), to: dst.into(), over: why } } else { Step::Copy { from: src.into(), to: dst.into(), over: why } };
        // What is in a folder that has to be copied has to be copied too.
        if moving && !self.counted.as_ref().is_some_and(|c| src.starts_with(c)) {
            let r = self.run.attempt(src, Some(&step), |_| {
                let r = if over { std::fs::rename(src, dst) } else { sys::rename_new(src, dst) };
                match r {
                    Ok(()) => Ok(Put::There(None)),
                    Err(e) if sys::code(&e) == libc::EXDEV => {
                        // Before all of it is copied for nothing.
                        sys::may_change(src.parent().unwrap_or(src))?;
                        Ok(Put::Far)
                    }
                    Err(e) if sys::code(&e) == libc::EEXIST && !over => Ok(Put::Taken),
                    Err(e) => Err(e.into()),
                }
            })?;
            match r {
                End::Done(Put::There(_)) => {
                    self.run.ctl.did(0, 1);
                    self.run.barrier |= over;
                    self.taken.add(dst);
                    self.units.push(Unit { from: src.into(), at: dst.into(), log: 0..0, over });
                    return Ok(Some(true));
                }
                End::Done(Put::Taken) => return Ok(None),
                End::Done(Put::Far) => {
                    let (b, n) = count(self.run, src)?;
                    self.run.many |= n > 1;
                    self.run.ctl.less(0, 1);
                    self.run.ctl.more(b, n);
                    if !sys::shares(dst.parent().unwrap_or(dst)) && !room(self.run, dst.parent().unwrap_or(dst), b)? {
                        return Ok(Some(false));
                    }
                    self.counted = Some(src.into());
                }
                _ => return Ok(Some(false)),
            }
        }
        if m.is_dir() {
            return self.folder(src, dst, m, &step);
        }
        let r = self.run.attempt(src, Some(&step), |run| file(run, src, dst, m, over, moving))?;
        match r {
            End::Done(Put::There(Some(made))) => {
                self.run.ctl.did(0, 1);
                self.run.barrier |= over;
                self.taken.add(dst);
                if made.was.links > 1 {
                    // Another name for the same file changes the file a little.
                    self.log.iter_mut().filter(|l| (l.id.dev, l.id.ino) == (made.id.dev, made.id.ino)).for_each(|l| l.id = made.id);
                }
                self.log.push(made);
                self.units.push(Unit { from: src.into(), at: dst.into(), log: first..first + 1, over });
                Ok(Some(true))
            }
            End::Done(_) => Ok(None),
            _ => Ok(Some(false)),
        }
    }
    fn folder(&mut self, src: &Path, dst: &Path, m: &Metadata, step: &dyn Fn() -> Step) -> Result<Option<bool>, Stopped> {
        let (first, units) = (self.log.len(), self.units.len());
        let r = self.run.attempt(src, Some(step), |_| match sys::mkdir(dst, 0o700) {
            Err(e) if sys::code(&e) == libc::EEXIST => Ok(None),
            r => r.map(|_| Id::of(dst)).map_err(Fail::from),
        })?;
        let id = match r {
            End::Done(Some(id)) => id,
            End::Done(None) => return Ok(None),
            _ => return Ok(Some(false)),
        };
        self.mine.insert((id.dev, id.ino));
        self.taken.add(dst);
        self.log.push(Made { from: src.into(), was: Id::new(m), at: dst.into(), id, folder: true, over: false });
        let whole = self.children(src, dst)?;
        // At the end, because what is written into a folder changes its time, and a folder can be closed for writing.
        let _ = sys::folder_attributes(src, dst, m, self.moving);
        self.run.ctl.did(0, 1);
        if whole || !self.moving {
            self.units.truncate(units);
            self.units.push(Unit { from: src.into(), at: dst.into(), log: first..self.log.len(), over: false });
        }
        Ok(Some(whole))
    }
    /// Puts what is in one folder into another one that was there before.
    fn merge(&mut self, src: &Path, dst: &Path) -> Result<bool, Stopped> {
        let far = self.log.len();
        if let Some(m) = src.symlink_metadata().ok().filter(|_| self.moving) {
            self.merged.insert(src.into(), m.mode() & 0o7777);
        }
        let whole = self.children(src, dst)?;
        self.run.ctl.did(0, 1);
        if whole && self.moving && self.log.len() == far {
            // Everything was renamed out of it. It stays if somebody has put something into it.
            let gone = std::fs::remove_dir(src);
            self.emptied.extend(self.merged.remove_entry(src).filter(|_| gone.is_ok()));
        } else if whole && self.moving {
            // Copied: it goes together with what was in it.
            if let Some((was, id)) = Id::of(src).zip(Id::of(dst)) {
                self.log.insert(far, Made { from: src.into(), was, at: dst.into(), id, folder: true, over: true });
                for u in self.units.iter_mut().filter(|u| u.log.start >= far && !u.log.is_empty()) {
                    u.log = u.log.start + 1..u.log.end + 1;
                }
            }
        }
        Ok(whole)
    }
    fn children(&mut self, src: &Path, dst: &Path) -> Result<bool, Stopped> {
        let over = || if self.moving { Step::Move { from: src.into(), to: dst.into(), over: Over::Merge } } else { Step::Copy { from: src.into(), to: dst.into(), over: Over::Merge } };
        let step = over();
        let r = self.run.attempt(src, Some(&|| step.clone()), |_| Ok(std::fs::read_dir(src)?.map(|e| e.map(|e| e.file_name())).collect::<Result<Vec<_>, _>>()?))?;
        let End::Done(mut names) = r else { return Ok(false) };
        names.sort();
        let mut whole = true;
        for n in names {
            whole &= self.node(&src.join(&n), &dst.join(&n))?;
        }
        Ok(whole)
    }

    /// The job was stopped: what it has copied goes again, unless somebody has changed it, or it is the only one there is.
    fn take_back(&mut self, first: usize) {
        let all: Vec<Made> = self.log.drain(first..).collect();
        // A folder that was finished can be closed for writing by now, as the one it comes from.
        let closed = |m: &&Made| m.folder && !m.over && m.at.symlink_metadata().is_ok_and(|n| (n.dev(), n.ino()) == (m.id.dev, m.id.ino));
        all.iter().filter(closed).for_each(|m| _ = std::fs::set_permissions(&m.at, std::fs::Permissions::from_mode(0o700)));
        for m in all.into_iter().rev() {
            if m.over || m.from.symlink_metadata().is_err() {
                continue;
            }
            if m.folder {
                let _ = std::fs::remove_dir(&m.at);
            } else if Id::of(&m.at) == Some(m.id) {
                let _ = std::fs::remove_file(&m.at);
            }
        }
    }
    /// The folders that made room for what has gone again.
    fn old_back(&mut self, acts: usize) {
        let gone = self.run.acts.split_off(acts.min(self.run.acts.len()));
        let left = gone.into_iter().filter(|a| !matches!(a, Act::Trashed(all) if all.iter().all(|t| super::remove::put_back(t).is_ok())));
        self.run.acts.extend(left);
    }
    /// All of it is on the other drive now.
    fn remove_old(&mut self, first: usize, units: usize) {
        if self.log.len() == first {
            return;
        }
        let (top, at) = (self.log[first].from.clone(), self.log[first].at.clone());
        if let Err(e) = sys::sync(at.parent().unwrap_or(&at)) {
            // It is not sure that it can be read there. Two are better than none.
            self.run.failed(&self.log[first].from, super::run::why(&e));
            self.run.barrier = true;
            self.units.truncate(units);
            self.log.truncate(first);
            return;
        }
        let mut left: Vec<PathBuf> = vec![];
        for m in self.log.drain(first..).rev() {
            let r = if m.folder {
                match super::remove::folder(&m.from, &top) {
                    // Something new, or something that was left out, is still in it.
                    Err(e) if matches!(sys::code(&e), libc::ENOTEMPTY | libc::EEXIST) => {
                        left.push(m.from);
                        continue;
                    }
                    r => {
                        self.emptied.extend(self.merged.remove_entry(&m.from).filter(|_| r.is_ok()));
                        r
                    }
                }
            } else if Id::of(&m.from).is_none_or(|now| m.was.still(&now)) {
                super::remove::file(&m.from, &top)
            } else {
                Err(std::io::Error::other(
                    t!("файл изменился во время копирования", "the file changed while it was being copied", ar: "تغيّر الملف أثناء نسخه", ja: "コピー中にファイルが変更されました", pt: "o arquivo mudou durante a cópia", zh: "文件在复制过程中发生了变化", es: "el archivo cambió durante la copia", de: "die Datei wurde während des Kopierens geändert", fr: "le fichier a changé pendant la copie", tr: "dosya kopyalanırken değişti", tw: "檔案在複製期間已變更", uk: "файл змінився під час копіювання", pl: "plik zmienił się podczas kopiowania"),
                ))
            };
            if let Err(e) = r.or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }) {
                let why = if e.raw_os_error().is_some() { super::run::why(&e) } else { e.to_string() };
                let why = tf!("Скопировано, но не удалось удалить {}: {}", "Copied, but {} could not be removed: {}", ar: "نُسخ، لكن تعذرت إزالة {}: {}", ja: "コピーしましたが、{} を削除できませんでした: {}", pt: "Copiado, mas não foi possível remover {}: {}", zh: "已复制，但无法删除 {}：{}", es: "Copiado, pero no se pudo eliminar {}: {}", de: "Kopiert, aber {} konnte nicht entfernt werden: {}", fr: "Copié, mais impossible de supprimer {} : {}", tr: "Kopyalandı, ancak {} kaldırılamadı: {}", tw: "已複製，但無法刪除 {}：{}", uk: "Скопійовано, але не вдалося видалити {}: {}", pl: "Skopiowano, ale nie udało się usunąć {}: {}", m.from.display(), why);
                self.run.out.failed.push((m.from.clone(), why));
                self.run.barrier = true;
                left.push(m.from);
            }
        }
        let rest = self.units.split_off(units);
        self.units.extend(rest.into_iter().filter(|u| !left.iter().any(|l| l.starts_with(&u.from))));
    }
}
/// Gives something finished its name.
fn name(temp: sys::Temp, dst: &Path, over: bool) -> Result<bool, Fail> {
    let r = if over { std::fs::rename(&temp.0, dst) } else { sys::rename_new(&temp.0, dst) };
    match r {
        Ok(()) => temp.done(),
        Err(e) if !over && sys::code(&e) == libc::EEXIST => return Ok(false),
        Err(e) => return Err(e.into()),
    }
    Ok(true)
}
/// Copies one thing that is no folder.
fn file(run: &mut Run, src: &Path, dst: &Path, m: &Metadata, over: bool, moving: bool) -> Result<Put, Fail> {
    let dir = dst.parent().unwrap_or(dst);
    let temp = sys::Temp(sys::temp(dir));
    let made = |was| Ok(Put::There(Id::of(dst).map(|id| Made { from: src.into(), was, at: dst.into(), id, folder: false, over })));
    if !m.is_file() {
        let r = if m.is_symlink() { std::os::unix::fs::symlink(std::fs::read_link(src)?, &temp.0) } else { sys::special(&temp.0, m) };
        if let Err(e) = r {
            if sys::code(&e) == libc::EPERM && sys::may_change(dir).is_ok() {
                return Err(Fail::Say(t!("Этот диск не умеет хранить ссылки", "This drive cannot hold links", ja: "このドライブはリンクを保存できません", pt: "Esta unidade não aceita links", zh: "此磁盘不支持链接", es: "Esta unidad no admite enlaces", de: "Dieses Laufwerk kann keine Links speichern", fr: "Ce disque n’accepte pas les liens", tr: "Bu sürücü bağlantı saklayamaz", tw: "此磁碟不支援連結", ko: "이 드라이브에는 링크를 저장할 수 없습니다", uk: "Цей диск не може зберігати посилання", pl: "Ten dysk nie przechowuje łączy", it: "Questa unità non può contenere collegamenti").into()));
            }
            return Err(e.into());
        }
        sys::attributes_of_link(&temp.0, m, moving)?;
        return if name(temp, dst, over)? { made(Id::new(m)) } else { Ok(Put::Taken) };
    }
    let from = sys::open(src)?;
    let m = from.metadata()?;
    if !m.is_file() {
        return Err(std::io::Error::from_raw_os_error(libc::ENOENT).into());
    }
    let key = (m.dev(), m.ino());
    if let Some((first, id)) = run.links.get(&key).filter(|_| m.nlink() > 1) {
        // The same file under one more name, as it is where it comes from.
        if Id::of(first).is_some_and(|n| id.still(&n)) && std::fs::hard_link(first, &temp.0).is_ok() {
            if !name(temp, dst, over)? {
                return Ok(Put::Taken);
            }
            run.ctl.did(m.len(), 0);
            return made(Id::new(&m));
        }
    }
    sys::fits(dir, m.len())?;
    let to = sys::create(&temp.0)?;
    let far = to.metadata()?.dev() != m.dev();
    let ctl = run.ctl;
    sys::copy(&from, &to, &m, far, &mut |n| {
        ctl.did(n, 0);
        Ok(ctl.go()?)
    })?;
    sys::attributes(&from, &to, &m, moving)?;
    sys::close(to)?;
    if !name(temp, dst, over)? {
        return Ok(Put::Taken);
    }
    if let Some(id) = Id::of(dst).filter(|_| m.nlink() > 1) {
        run.links.insert(key, (dst.into(), id));
    }
    made(Id::new(&m))
}
