//! Taking back what jobs did, for all windows together. Main thread.
use crate::ops::ctl::Stopped;
use crate::ops::remove::{not_found, put_back, to_trash, Trashed};
use crate::ops::rename::rename;
use crate::ops::run::{already, good_name, End, Fail, Run};
use crate::ops::sys::{self, Id};
use crate::ops::{tree, Outcome, Work};
use smooth_kit::{t, tf};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

const MAX: usize = 64;

/// What a job has done, one part of it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Act {
    /// An empty folder.
    Folder(PathBuf),
    /// `empty`: it can be made again. What a template held is not known any more.
    File {
        made: Record,
        empty: bool,
    },
    /// `from` is where the link leads.
    Linked(Vec<Record>),
    Copied(Vec<Record>),
    /// Unpacked or packed.
    Made(Vec<Record>),
    /// Or renamed: where it was, where it is.
    Moved(Vec<(PathBuf, PathBuf)>),
    /// Folders that went when all that was in them was moved into others, the inner ones first, and their rights.
    Emptied(Vec<(PathBuf, u32)>),
    Trashed(Vec<Trashed>),
    /// Out of the trash, back to `from`.
    Restored(Vec<Trashed>),
}
impl Act {
    pub fn is_empty(&self) -> bool {
        match self {
            Act::Folder(_) | Act::File { .. } => false,
            Act::Linked(v) | Act::Copied(v) | Act::Made(v) => v.is_empty(),
            Act::Moved(v) => v.is_empty(),
            Act::Emptied(v) => v.is_empty(),
            Act::Trashed(v) | Act::Restored(v) => v.is_empty(),
        }
    }
}

/// Something that was made, and how it was then: only if it is still like that may it go again.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Record {
    pub from: Option<PathBuf>,
    pub at: PathBuf,
    pub stamp: Stamp,
}
impl Record {
    pub fn of(from: Option<PathBuf>, at: &Path) -> Option<Record> {
        Some(Record { from, at: at.into(), stamp: look(at, &|| true)? })
    }
    fn unchanged(&self, run: &Run) -> Result<bool, Stopped> {
        let now = look(&self.at, &|| run.ctl.go().is_ok());
        run.ctl.go()?;
        let Some(now) = now else { return Ok(false) };
        // A new name that was taken back leaves a trace as well, but no other bytes.
        Ok(now == self.stamp || (now.count, now.loose) == (self.stamp.count, self.stamp.loose) && self.from.as_ref().is_some_and(|f| same_bytes(run, f, &self.at)))
    }
}
/// Of a whole folder, in any order: how many things are in it, and a number that changes when one of them does. What was
/// made is compared one by one, so that a file somebody put there during the job does not pass for one of ours.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Stamp {
    count: u64,
    sum: u64,
    /// The same without the time of the last change of any kind, which nobody can set.
    loose: u64,
}
impl Stamp {
    /// `rel`: where it is in the whole.
    pub fn part(rel: &Path, id: &Id, folder: bool) -> Stamp {
        let mut h = DefaultHasher::new();
        (rel, folder, id.dev, id.ino).hash(&mut h);
        if !folder {
            (id.len, id.written).hash(&mut h);
        }
        let loose = h.finish();
        // The other names of a file change it a little when they come and go.
        if !folder && id.links < 2 {
            id.changed.hash(&mut h);
        }
        Stamp { count: 1, sum: h.finish(), loose }
    }
}
impl FromIterator<Stamp> for Stamp {
    fn from_iter<I: IntoIterator<Item = Stamp>>(all: I) -> Stamp {
        all.into_iter().fold(Stamp::default(), |a, b| Stamp { count: a.count + b.count, sum: a.sum.wrapping_add(b.sum), loose: a.loose.wrapping_add(b.loose) })
    }
}
fn look(top: &Path, going: &dyn Fn() -> bool) -> Option<Stamp> {
    let (mut all, mut next, mut folders) = (vec![], vec![top.to_path_buf()], vec![]);
    while let Some(p) = next.pop() {
        let m = p.symlink_metadata().ok().filter(|_| going())?;
        let id = Id::new(&m);
        all.push(Stamp::part(p.strip_prefix(top).ok()?, &id, m.is_dir()));
        if m.is_dir() {
            for e in std::fs::read_dir(&p).ok()? {
                next.push(e.ok()?.path());
            }
            folders.push((p, id));
        }
    }
    // Something may have come into a folder that was read already.
    folders.iter().all(|(p, id)| Id::of(p) == Some(*id)).then(|| all.into_iter().collect())
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Name {
    Rename,
    Delete,
    Create,
    Move,
    Copy,
    Restore,
    Unpack,
    Pack,
}
impl Name {
    fn of(w: &Work) -> Name {
        match w {
            Work::Rename(_) => Name::Rename,
            Work::Trash(_) | Work::Delete(_) | Work::EmptyTrash => Name::Delete,
            Work::NewFolder { .. } | Work::NewFile { .. } | Work::Link { .. } | Work::LinkAs { .. } | Work::Undo | Work::Redo => Name::Create,
            Work::Move { .. } => Name::Move,
            Work::Copy { .. } => Name::Copy,
            Work::Restore(_) => Name::Restore,
            Work::Extract { .. } => Name::Unpack,
            Work::Pack { .. } => Name::Pack,
        }
    }
    fn text(self) -> &'static str {
        match self {
            Name::Rename => {
                t!("переименование", "rename", ja: "名前の変更", pt: "renomeação", zh: "重命名", cs: "přejmenování", es: "cambio de nombre", de: "Umbenennen", fr: "renommage", tr: "yeniden adlandırma", tw: "重新命名", ko: "이름 바꾸기", uk: "перейменування", pl: "zmiana nazwy")
            }
            Name::Delete => {
                t!("удаление", "delete", ja: "削除", pt: "exclusão", zh: "删除", cs: "odstranění", es: "eliminación", de: "Löschen", fr: "suppression", tr: "silme", tw: "刪除", ko: "삭제", uk: "видалення", pl: "usunięcie")
            }
            Name::Create => {
                t!("создание", "new item", ja: "新規作成", pt: "criação", zh: "新建", cs: "vytvoření", es: "creación", de: "Erstellen", fr: "création", tr: "oluşturma", tw: "新增", ko: "새로 만들기", uk: "створення", pl: "nowy element")
            }
            Name::Move => {
                t!("перемещение", "move", ja: "移動", pt: "movimentação", zh: "移动", cs: "přesunutí", es: "movimiento", de: "Verschieben", fr: "déplacement", tr: "taşıma", tw: "移動", ko: "이동", uk: "переміщення", pl: "przeniesienie")
            }
            Name::Copy => {
                t!("копирование", "copy", ja: "コピー", pt: "cópia", zh: "复制", cs: "kopírování", es: "copia", de: "Kopieren", fr: "copie", tr: "kopyalama", tw: "複製", ko: "복사", uk: "копіювання", pl: "kopiowanie")
            }
            Name::Restore => {
                t!("восстановление", "restore", ja: "復元", pt: "restauração", zh: "还原", cs: "obnovení", es: "restauración", de: "Wiederherstellen", fr: "restauration", tr: "geri yükleme", tw: "還原", ko: "복원", uk: "відновлення", pl: "przywrócenie")
            }
            Name::Unpack => {
                t!("распаковку", "extraction", ja: "展開", pt: "extração", zh: "解压", cs: "rozbalení", es: "extracción", de: "Entpacken", fr: "extraction", tr: "çıkarma", tw: "解壓縮", ko: "압축 풀기", uk: "розпакування", pl: "wypakowanie")
            }
            Name::Pack => {
                t!("упаковку", "packing", ja: "圧縮", pt: "compactação", zh: "压缩", cs: "zabalení", es: "compresión", de: "Packen", fr: "compression", tr: "paketleme", tw: "壓縮", ko: "압축", uk: "пакування", pl: "pakowanie")
            }
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
struct Done {
    name: Name,
    acts: Vec<Act>,
}

struct History<T> {
    items: Vec<T>,
    redo: Vec<T>,
    /// Something was done that cannot be taken back: say so once, when it is its turn.
    blocked: bool,
    /// Grow when something makes the one or the other list worthless, also for what is just being taken back.
    past: u64,
    future: u64,
}
#[derive(Debug, PartialEq)]
enum Take<T> {
    Empty,
    Unsupported,
    One(T, Mark),
}
/// Where it was in its list, how long the other list was, and when. Other jobs may end while it is taken back.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Mark {
    at: usize,
    other: usize,
    past: u64,
    future: u64,
}
fn push<T>(list: &mut Vec<T>, at: usize, item: T) {
    list.insert(at.min(list.len()), item);
    if list.len() > MAX {
        list.remove(0);
    }
}
impl<T> History<T> {
    const fn new() -> History<T> {
        History { items: vec![], redo: vec![], blocked: false, past: 0, future: 0 }
    }
    fn record(&mut self, item: T) {
        push(&mut self.items, MAX, item);
        self.redo.clear();
        self.future += 1;
    }
    fn unsupported(&mut self) {
        self.items.clear();
        self.redo.clear();
        self.blocked = true;
        self.past += 1;
        self.future += 1;
    }
    fn take(&mut self) -> Take<T> {
        if let Some(item) = self.items.pop() {
            return Take::One(item, self.mark(self.items.len(), self.redo.len()));
        }
        if std::mem::take(&mut self.blocked) {
            self.redo.clear();
            self.future += 1;
            return Take::Unsupported;
        }
        Take::Empty
    }
    fn mark(&self, at: usize, other: usize) -> Mark {
        Mark { at, other, past: self.past, future: self.future }
    }
    /// What did not work stays where it was, below what has come since.
    fn restore(&mut self, item: T, m: Mark) {
        if m.past == self.past {
            push(&mut self.items, m.at, item);
        }
    }
    /// It was taken back, and can be done again if nothing new was done since.
    fn undone(&mut self, item: T, m: Mark) {
        if m.future == self.future {
            push(&mut self.redo, MAX, item);
        }
    }
    fn take_redo(&mut self) -> Take<T> {
        match self.redo.pop() {
            Some(item) => Take::One(item, self.mark(self.redo.len(), self.items.len())),
            None => Take::Empty,
        }
    }
    fn restore_redo(&mut self, item: T, m: Mark) {
        if m.future == self.future {
            push(&mut self.redo, m.at, item);
        }
    }
    /// It was done again, before what has come since.
    fn redone(&mut self, item: T, m: Mark) {
        if m.past == self.past {
            push(&mut self.items, m.other, item);
        }
    }
}
#[cfg(not(test))]
fn history<R>(f: impl FnOnce(&mut History<Done>) -> R) -> R {
    static HISTORY: std::sync::Mutex<History<Done>> = std::sync::Mutex::new(History::new());
    f(&mut crate::ops::ctl::lock(&HISTORY))
}
/// Each test has its own.
#[cfg(test)]
fn history<R>(f: impl FnOnce(&mut History<Done>) -> R) -> R {
    thread_local!(static HISTORY: std::cell::RefCell<History<Done>> = const { std::cell::RefCell::new(History::new()) });
    HISTORY.with_borrow_mut(f)
}

/// On the thread of the job, before it says that it is done.
pub(crate) fn record(work: &Work, acts: Vec<Act>, barrier: bool) {
    history(|h| {
        if barrier {
            h.unsupported();
        }
        if !acts.is_empty() {
            h.record(Done { name: Name::of(work), acts });
        }
    })
}

/// What would be taken back, such as `Undo move`.
pub fn undo_text() -> Option<String> {
    history(|h| {
        h.items.last().map(|d| tf!("Отменить {}", "Undo {}", ja: "元に戻す - {}", pt: "Desfazer {}", zh: "撤消{}", cs: "Zpět: {}", es: "Deshacer {}", de: "{} rückgängig machen", fr: "Annuler : {}", tr: "Geri al: {}", tw: "復原{}", ko: "{} 실행 취소", uk: "Скасувати {}", pl: "Cofnij: {}", d.name.text()))
    })
}
pub fn redo_text() -> Option<String> {
    history(|h| {
        h.redo.last().map(|d| tf!("Повторить {}", "Redo {}", ja: "やり直し - {}", pt: "Refazer {}", zh: "恢复{}", cs: "Znovu: {}", es: "Rehacer {}", de: "{} wiederholen", fr: "Rétablir : {}", tr: "Yinele: {}", tw: "取消復原{}", ko: "{} 다시 실행", uk: "Повторити {}", pl: "Ponów: {}", d.name.text()))
    })
}
/// As a job, shown like any other. Gives back what is there again.
pub async fn undo() -> Outcome {
    crate::ops::run(Work::Undo).await
}
pub async fn redo() -> Outcome {
    crate::ops::run(Work::Redo).await
}

/// `Work::Undo` and `Work::Redo`. `alone`: no other job is at work.
pub(crate) fn work(run: &mut Run, back: bool, alone: bool) -> Result<(), Stopped> {
    if !alone {
        run.failed(Path::new(""), t!("Дождитесь окончания текущей операции", "Wait for the current file operation to finish", ar: "انتظر انتهاء عملية الملف الحالية", ja: "現在のファイル操作が終わるまでお待ちください", pt: "Aguarde o término da operação de arquivo atual", zh: "请等待当前文件操作完成", es: "Espere a que termine la operación de archivo actual", de: "Warten Sie, bis der aktuelle Dateivorgang beendet ist", fr: "Attendez la fin de l’opération de fichier en cours", tr: "Mevcut dosya işleminin bitmesini bekleyin", tw: "請等待目前的檔案操作完成", ko: "현재 파일 작업이 끝날 때까지 기다리세요", uk: "Дочекайтеся завершення поточної операції", pl: "Poczekaj na zakończenie bieżącej operacji na plikach").into());
        return Ok(());
    }
    let taken = history(|h| if back { h.take() } else { h.take_redo() });
    let (done, mark) = match taken {
        Take::Empty => return Ok(()),
        Take::Unsupported => {
            run.failed(Path::new(""), t!("Это действие нельзя отменить", "This action can't be undone", ar: "لا يمكن التراجع عن هذا الإجراء", ja: "この操作は元に戻せません", pt: "Esta ação não pode ser desfeita", zh: "此操作无法撤销", es: "Esta acción no se puede deshacer", de: "Diese Aktion kann nicht rückgängig gemacht werden", fr: "Cette action ne peut pas être annulée", tr: "Bu işlem geri alınamaz", tw: "此操作無法復原", ko: "이 작업은 실행 취소할 수 없습니다", uk: "Цю дію не можна скасувати", pl: "Tej czynności nie można cofnąć").into());
            return Ok(());
        }
        Take::One(d, mark) => (d, mark),
    };
    let name = done.name;
    let (r, fine, left) = acts(run, done.acts, back);
    history(|h| {
        if !left.is_empty() {
            let left = Done { name, acts: left };
            if back {
                h.restore(left, mark)
            } else {
                h.restore_redo(left, mark)
            }
        }
        if !fine.is_empty() {
            let fine = Done { name, acts: fine };
            if back {
                h.undone(fine, mark)
            } else {
                h.redone(fine, mark)
            }
        }
    });
    r
}
/// Takes them back, or does them again. Gives back what worked, as it is now, and what can be tried once more.
fn acts(run: &mut Run, acts: Vec<Act>, back: bool) -> (Result<(), Stopped>, Vec<Act>, Vec<Act>) {
    // Nothing is asked: what does not work is told at the end, and stays in the list.
    run.answers(crate::ops::Answer::Skip);
    let (mut fine, mut left, mut r) = (vec![], vec![], Ok(()));
    let order: Vec<Act> = if back { acts.into_iter().rev().collect() } else { acts };
    for a in order {
        if r.is_err() {
            left.push(a);
            continue;
        }
        let (mut f, mut l) = (vec![], vec![]);
        r = act(run, a, back, &mut f, &mut l);
        fine.extend(f.into_iter().filter(|a| !a.is_empty()));
        left.extend(l.into_iter().filter(|a| !a.is_empty()));
    }
    run.acts.clear();
    run.barrier = false;
    if back {
        fine.reverse();
        left.reverse();
    }
    (r, fine, left)
}
/// Does `f` for each. Those for which it gives back something are done; an error keeps them for the next try.
fn each<T: Clone>(run: &mut Run, all: Vec<T>, path: impl Fn(&T) -> PathBuf, fine: &mut Vec<T>, left: &mut Vec<T>, mut f: impl FnMut(&mut Run, &T) -> Result<Option<T>, Fail>) -> Result<(), Stopped> {
    run.ctl.more(0, all.len() as u64);
    let mut all = all.into_iter();
    while let Some(x) = all.next() {
        let p = path(&x);
        run.ctl.path(&p);
        match run.attempt(&p, None, |run| f(run, &x)) {
            Ok(End::Done(y)) => fine.extend(y),
            Ok(_) => left.push(x),
            Err(e) => {
                left.push(x);
                left.extend(all);
                return Err(e);
            }
        }
        run.ctl.did(0, 1);
    }
    Ok(())
}
fn act(run: &mut Run, a: Act, back: bool, fine: &mut Vec<Act>, left: &mut Vec<Act>) -> Result<(), Stopped> {
    match a {
        Act::Folder(p) => {
            let (mut f, mut l) = (vec![], vec![]);
            let r = each(
                run,
                vec![p],
                |p| p.clone(),
                &mut f,
                &mut l,
                |run, p| {
                    if back {
                        remove_folder(p)?;
                    } else {
                        sys::mkdir(p, 0o777)?;
                        run.out.made.push(p.clone());
                    }
                    Ok(Some(p.clone()))
                },
            );
            fine.extend(f.into_iter().map(Act::Folder));
            left.extend(l.into_iter().map(Act::Folder));
            r
        }
        Act::File { made, empty } => {
            let (mut f, mut l) = (vec![], vec![]);
            let r = each(
                run,
                vec![made],
                |r| r.at.clone(),
                &mut f,
                &mut l,
                |run, r| {
                    if back {
                        if r.at.symlink_metadata().is_err() {
                            return Ok(None);
                        }
                        if !r.unchanged(run)? {
                            return Err(Fail::Say(
                                tf!("Файл {} был изменён", "The file {} has been changed", ar: "تغيّر الملف {}", ja: "ファイル {} は変更されています", pt: "O arquivo {} foi alterado", zh: "文件 {} 已被修改", es: "El archivo {} ha cambiado", de: "Die Datei {} wurde geändert", fr: "Le fichier {} a été modifié", tr: "{} dosyası değiştirildi", tw: "檔案 {} 已被修改", ko: "{} 파일이 변경되었습니다", uk: "Файл {} було змінено", pl: "Plik {} został zmieniony", r.at.display()),
                            ));
                        }
                        std::fs::remove_file(&r.at)?;
                        return Ok(empty.then(|| r.clone()));
                    }
                    crate::ops::run::new_file(&r.at, None)?;
                    run.out.made.push(r.at.clone());
                    Ok(Record::of(None, &r.at))
                },
            );
            fine.extend(f.into_iter().map(|made| Act::File { made, empty }));
            left.extend(l.into_iter().map(|made| Act::File { made, empty }));
            r
        }
        Act::Linked(all) => {
            let (mut f, mut l) = (vec![], vec![]);
            let r = each(
                run,
                all,
                |r| r.at.clone(),
                &mut f,
                &mut l,
                |run, r| {
                    if back {
                        if !r.unchanged(run)? {
                            kept(run, &r.at);
                            return Ok(None);
                        }
                        std::fs::remove_file(&r.at)?;
                        return Ok(Some(r.clone()));
                    }
                    std::os::unix::fs::symlink(r.from.as_deref().unwrap_or(Path::new("")), &r.at)?;
                    run.out.made.push(r.at.clone());
                    Ok(Record::of(r.from.clone(), &r.at))
                },
            );
            fine.push(Act::Linked(f));
            left.push(Act::Linked(l));
            r
        }
        Act::Copied(all) | Act::Made(all) if back => {
            let again = all.iter().all(|r| r.from.is_some());
            let (mut f, mut l) = (vec![], vec![]);
            let r = each(
                run,
                all,
                |r| r.at.clone(),
                &mut f,
                &mut l,
                |run, r| {
                    if !r.unchanged(run)? {
                        // It is somebody's work now, and does not keep older things from being taken back.
                        kept(run, &r.at);
                        return Ok(None);
                    }
                    match to_trash(&r.at) {
                        Ok(_) => {}
                        // No trash there: for good, if the one it was copied from is still the same.
                        Err(Fail::Say(_)) if r.from.as_ref().is_some_and(|from| twins(from, &r.at)) => {
                            crate::ops::remove::delete(run, std::slice::from_ref(&r.at))?;
                        }
                        Err(e) => return Err(e),
                    }
                    Ok(again.then(|| r.clone()))
                },
            );
            fine.push(Act::Copied(f));
            left.push(if again { Act::Copied(l) } else { Act::Made(l) });
            r
        }
        Act::Made(_) => Ok(()),
        Act::Copied(all) => {
            let (mut f, mut l) = (vec![], vec![]);
            let r = each(
                run,
                all,
                |r| r.at.clone(),
                &mut f,
                &mut l,
                |run, r| {
                    let Some(from) = &r.from else { return Ok(None) };
                    free_way(from, &r.at, false)?;
                    let (acts, bad) = (run.acts.len(), run.out.failed.len());
                    tree::copy_to(run, &[(from.clone(), r.at.clone())])?;
                    let new = run.acts.drain(acts..).find_map(|a| if let Act::Copied(mut v) = a { v.pop() } else { None });
                    match run.out.failed.pop().filter(|_| run.out.failed.len() >= bad) {
                        Some((_, why)) if new.is_none() => Err(Fail::Say(why)),
                        Some(x) => {
                            run.out.failed.push(x);
                            Ok(new)
                        }
                        None => Ok(new),
                    }
                },
            );
            fine.push(Act::Copied(f));
            left.push(Act::Copied(l));
            r
        }
        Act::Moved(all) => {
            let (mut f, mut l) = (vec![], vec![]);
            let (acts, mut ready) = (run.acts.len(), vec![]);
            let mut r = each(
                run,
                all.clone(),
                |p| if back { p.1.clone() } else { p.0.clone() },
                &mut ready,
                &mut l,
                |_, (was, is)| {
                    let (a, b) = if back { (is, was) } else { (was, is) };
                    let circle = all.iter().any(|p| b == if back { &p.1 } else { &p.0 });
                    if circle && a.symlink_metadata().is_ok() {
                        return Ok(Some((was.clone(), is.clone())));
                    }
                    free_way(a, b, back)?;
                    Ok(Some((was.clone(), is.clone())))
                },
            );
            if r.is_ok() {
                let way: Vec<_> = ready.iter().map(|(was, is)| if back { (is.clone(), was.clone()) } else { (was.clone(), is.clone()) }).collect();
                r = rename(run, &way, true);
            }
            let moved: Vec<(PathBuf, PathBuf)> = run.acts.drain(acts..).filter_map(|a| if let Act::Moved(v) = a { Some(v) } else { None }).flatten().collect();
            for (was, is) in ready {
                let (a, b) = if back { (&is, &was) } else { (&was, &is) };
                match moved.iter().find(|m| m.0 == *a) {
                    Some(m) if m.1 == *b => f.push((was, is)),
                    // It is under yet another name now.
                    Some(m) => l.push(if back { (was, m.1.clone()) } else { (m.1.clone(), is) }),
                    None => l.push((was, is)),
                }
            }
            fine.push(Act::Moved(f));
            left.push(Act::Moved(l));
            r
        }
        Act::Emptied(mut all) => {
            let (mut f, mut l) = (vec![], vec![]);
            if back {
                all.reverse();
            }
            let r = each(
                run,
                all,
                |p| p.0.clone(),
                &mut f,
                &mut l,
                |_, (p, mode)| {
                    if !back {
                        // It stays if somebody has put something into it.
                        let _ = std::fs::remove_dir(p);
                    } else if !p.symlink_metadata().is_ok_and(|m| m.is_dir()) {
                        std::fs::create_dir_all(p.parent().unwrap_or(p))?;
                        sys::mkdir(p, 0o700).map_err(|e| if sys::code(&e) == libc::EEXIST { already(p) } else { e.into() })?;
                        std::fs::set_permissions(p, std::os::unix::fs::PermissionsExt::from_mode(*mode))?;
                    }
                    Ok(Some((p.clone(), *mode)))
                },
            );
            if back {
                f.reverse();
                l.reverse();
            }
            fine.push(Act::Emptied(f));
            left.push(Act::Emptied(l));
            r
        }
        Act::Trashed(all) => {
            let (mut f, mut l) = (vec![], vec![]);
            let r = trashed(run, all, back, &mut f, &mut l);
            fine.push(Act::Trashed(f));
            left.push(Act::Trashed(l));
            r
        }
        Act::Restored(all) => {
            let (mut f, mut l) = (vec![], vec![]);
            let r = trashed(run, all, !back, &mut f, &mut l);
            fine.push(Act::Restored(f));
            left.push(Act::Restored(l));
            r
        }
    }
}
/// Out of the trash, or into it again: the same things, not others that have the name now.
fn trashed(run: &mut Run, all: Vec<Trashed>, out: bool, f: &mut Vec<Trashed>, l: &mut Vec<Trashed>) -> Result<(), Stopped> {
    each(
        run,
        all,
        |t| t.from.clone(),
        f,
        l,
        |run, t| {
            if out {
                put_back(t)?;
                run.out.made.push(t.from.clone());
                return Ok(Some(t.clone()));
            }
            if Id::of(&t.from).is_none_or(|i| (i.dev, i.ino) != (t.dev, t.ino)) {
                return Err(not_found(&t.from));
            }
            to_trash(&t.from).map(Some)
        },
    )
}
fn kept(run: &mut Run, p: &Path) {
    if p.symlink_metadata().is_ok() {
        run.failed(p, tf!("Копия изменилась или её не удалось проверить. Сохранено: {}", "Copy changed or could not be verified. Kept: {}", ja: "コピーが変更されたか確認できないため保持しました: {}", pt: "Cópia alterada ou não verificada. Mantida: {}", zh: "副本已更改或无法验证，已保留：{}", cs: "Kopie se změnila nebo ji nelze ověřit. Zachováno: {}", es: "La copia cambió o no se pudo verificar. Se conservó: {}", de: "Kopie geändert oder nicht überprüfbar. Beibehalten: {}", fr: "Copie modifiée ou invérifiable. Conservée : {}", tr: "Kopya değişti veya doğrulanamadı. Korundu: {}", tw: "副本已變更或無法驗證，已保留：{}", ko: "복사본이 변경되었거나 확인할 수 없어 유지했습니다: {}", uk: "Копію змінено або не вдалося перевірити. Збережено: {}", ar: "تغيّرت النسخة أو تعذّر التحقق منها. تم الاحتفاظ بها: {}", pl: "Kopia zmieniła się lub nie udało się jej sprawdzić. Zachowano: {}", p.display()));
    }
}
/// `a` is there, `b` is not, and there is a folder for it.
fn free_way(a: &Path, b: &Path, make: bool) -> Result<(), Fail> {
    if a.symlink_metadata().is_err() {
        return Err(if make {
            Fail::Say(
                tf!("Перемещённый объект не найден: {}", "The moved item is no longer there: {}", ar: "لم يعد العنصر المنقول موجودًا هناك: {}", ja: "移動した項目はもうありません: {}", pt: "O item movido não está mais lá: {}", zh: "找不到被移动的项目：{}", es: "El elemento movido ya no está ahí: {}", de: "Das verschobene Element ist nicht mehr vorhanden: {}", fr: "L’élément déplacé n’est plus là : {}", tr: "Taşınan öğe artık orada değil: {}", tw: "找不到被移動的項目：{}", ko: "이동한 항목이 더 이상 없습니다: {}", uk: "Переміщений елемент не знайдено: {}", pl: "Przeniesionego elementu już tam nie ma: {}", a.display()),
            )
        } else {
            not_found(a)
        });
    }
    if b.symlink_metadata().is_ok() {
        return Err(already(b));
    }
    let dir = b.parent().unwrap_or(b);
    if make {
        std::fs::create_dir_all(dir)?;
    } else if dir.metadata().is_err() {
        return Err(not_found(dir));
    }
    good_name(&b.file_name().unwrap_or_default().to_string_lossy())
}
/// Never one that has been filled in the meantime, or is something else now.
fn remove_folder(p: &Path) -> Result<(), Fail> {
    match p.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
        Ok(m) if m.is_symlink() => {
            return Err(Fail::Say(
                tf!("Объект {} теперь является ссылкой и не был удалён", "The item {} is now a link and was not removed", ar: "أصبح العنصر {} رابطًا الآن ولم تتم إزالته", ja: "項目 {} はリンクになったため削除されませんでした", pt: "O item {} agora é um link e não foi removido", zh: "项目 {} 现在是一个链接，因此未删除", es: "El elemento {} ahora es un vínculo y no se eliminó", de: "Das Element {} ist jetzt eine Verknüpfung und wurde nicht entfernt", fr: "L’élément {} est maintenant un lien et n’a pas été supprimé", tr: "{} artık bir bağlantı olduğu için kaldırılmadı", tw: "項目 {} 現在是連結，因此未刪除", ko: "항목 {}이(가) 이제 링크이므로 삭제하지 않았습니다", uk: "Елемент {} тепер є посиланням і його не було видалено", pl: "Element {} jest teraz łączem i nie został usunięty", p.display()),
            ))
        }
        Ok(_) => {}
    }
    std::fs::remove_dir(p).map_err(|e| match sys::code(&e) {
        libc::ENOTEMPTY | libc::EEXIST => Fail::Say(tf!("Папка {} не пуста", "The folder {} is not empty", ar: "المجلد {} غير فارغ", ja: "フォルダー {} は空ではありません", pt: "A pasta {} não está vazia", zh: "文件夹 {} 不为空", es: "La carpeta {} no está vacía", de: "Der Ordner {} ist nicht leer", fr: "Le dossier {} n’est pas vide", tr: "{} klasörü boş değil", tw: "資料夾 {} 不是空的", ko: "{} 폴더가 비어 있지 않습니다", uk: "Тека {} не порожня", pl: "Folder {} nie jest pusty", p.display())),
        _ => e.into(),
    })
}
fn same_bytes(run: &Run, a: &Path, b: &Path) -> bool {
    use std::io::Read;
    let (Ok(x), Ok(y)) = (a.symlink_metadata(), b.symlink_metadata()) else { return false };
    if run.ctl.go().is_err() || x.file_type() != y.file_type() {
        return false;
    }
    if y.is_dir() {
        return std::fs::read_dir(b).is_ok_and(|mut d| d.all(|e| e.is_ok_and(|e| same_bytes(run, &a.join(e.file_name()), &e.path()))));
    }
    if !y.is_file() {
        return y.is_symlink() && std::fs::read_link(a).ok() == std::fs::read_link(b).ok();
    }
    let (Ok(mut f), Ok(mut g)) = (sys::open(a), sys::open(b)) else { return false };
    let (mut p, mut q) = (vec![0; 1 << 16], vec![0; 1 << 16]);
    x.len() == y.len()
        && loop {
            match f.read(&mut p) {
                Ok(0) => break true,
                Ok(n) if run.ctl.go().is_ok() && g.read_exact(&mut q[..n]).is_ok() && p[..n] == q[..n] => {}
                _ => break false,
            }
        }
}
/// Whether the source still has all that is in the copy: the same names, sizes and times.
fn twins(from: &Path, copy: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let (Ok(a), Ok(b)) = (from.symlink_metadata(), copy.symlink_metadata()) else { return false };
    if a.file_type() != b.file_type() {
        return false;
    }
    if !b.is_dir() {
        return a.len() == b.len() && (b.is_symlink() || a.mtime().abs_diff(b.mtime()) <= 2);
    }
    std::fs::read_dir(copy).is_ok_and(|mut d| d.all(|e| e.is_ok_and(|e| twins(&from.join(e.file_name()), &e.path()))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(items: &[i32], redo: &[i32]) -> History<i32> {
        History { items: items.to_vec(), redo: redo.to_vec(), ..History::new() }
    }
    fn one(t: Take<i32>) -> (i32, Mark) {
        match t {
            Take::One(n, m) => (n, m),
            t => panic!("{t:?}"),
        }
    }

    #[test]
    fn the_newest_64_are_kept() {
        let mut h = History::new();
        (0..65).for_each(|n| h.record(n));
        assert_eq!((h.items.len(), h.items[0], h.items[63]), (MAX, 1, 64));
    }
    #[test]
    fn what_cannot_be_undone_is_said_once() {
        let mut h = of(&[1, 2], &[9]);
        h.unsupported();
        assert!(h.items.is_empty() && h.redo.is_empty());
        // What is done after it can be taken back all the same.
        h.record(3);
        assert_eq!(one(h.take()).0, 3);
        assert_eq!(h.take(), Take::Unsupported);
        assert_eq!(h.take(), Take::Empty);
    }
    #[test]
    fn a_new_job_ends_what_could_be_done_again() {
        let mut h = of(&[1], &[10]);
        h.record(2);
        assert_eq!((h.items, h.redo), (vec![1, 2], vec![]));
    }
    #[test]
    fn a_job_that_ends_during_an_undo() {
        // It did not work: below what is newer.
        let mut h = of(&[1, 2], &[]);
        let (n, m) = one(h.take());
        h.record(3);
        h.restore(n, m);
        assert_eq!(h.items, [1, 2, 3]);
        // It worked: not again on top of what is newer.
        let (n, m) = one(h.take());
        h.record(4);
        h.undone(n, m);
        assert_eq!((&h.items[..], &h.redo[..]), (&[1, 2, 4][..], &[][..]));
        // And nothing of it is left once something cannot be taken back.
        let (n, m) = one(h.take());
        h.unsupported();
        h.restore(n, m);
        h.undone(n, m);
        assert!(h.items.is_empty() && h.redo.is_empty());
        assert_eq!(h.take(), Take::Unsupported);
    }
    #[test]
    fn a_job_that_ends_during_a_redo() {
        let mut h = of(&[5], &[10, 20]);
        let (n, m) = one(h.take_redo());
        h.restore_redo(n, m);
        assert_eq!(h.redo, [10, 20]);
        let (n, m) = one(h.take_redo());
        h.redone(n, m);
        assert_eq!((&h.items[..], &h.redo[..]), (&[5, 20][..], &[10][..]));
        let (n, m) = one(h.take_redo());
        h.record(7);
        h.redone(n, m);
        h.restore_redo(n, m);
        assert_eq!((&h.items[..], &h.redo[..]), (&[5, 20, 10, 7][..], &[][..]));
    }
}
