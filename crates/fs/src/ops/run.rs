//! One job at work: what it asks, what it remembers, and what each kind of work does.
use super::ctl::{drives, Ctl, Stopped};
use super::{admin, remove, sys, tree, Answer, Outcome, Question, Trouble, Work};
use crate::undo::{Act, Record};
use crate::Entry;
use smooth_kit::{fmt, t, tf};
use std::collections::HashMap;
use std::ffi::OsString;
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub(crate) enum Fail {
    Stop,
    Io(io::Error),
    /// Told as it is.
    Say(String),
    /// An archive that is damaged or not clean. What came out of it before is good.
    Part(String),
    Password {
        wrong: bool,
    },
}
impl From<io::Error> for Fail {
    fn from(e: io::Error) -> Fail {
        Fail::Io(e)
    }
}
impl From<Stopped> for Fail {
    fn from(_: Stopped) -> Fail {
        Fail::Stop
    }
}
impl Fail {
    pub fn is(&self, errno: i32) -> bool {
        matches!(self, Fail::Io(e) if sys::code(e) == errno)
    }
    pub fn why(&self) -> String {
        match self {
            Fail::Io(e) => why(e),
            Fail::Say(s) | Fail::Part(s) => s.clone(),
            Fail::Stop => t!("Отменено", "Cancelled", ar: "أُلغي", ja: "キャンセルされました", pt: "Cancelado", zh: "已取消", es: "Cancelado", de: "Abgebrochen", fr: "Annulé", tr: "İptal edildi", tw: "已取消", uk: "Скасовано", pl: "Anulowano").into(),
            Fail::Password { .. } => t!("Нужен пароль", "It needs a password", ja: "パスワードが必要です", pt: "Precisa de uma senha", zh: "需要密码", es: "Necesita una contraseña", de: "Ein Kennwort ist nötig", fr: "Un mot de passe est nécessaire", tr: "Parola gerekiyor", tw: "需要密碼", ko: "암호가 필요합니다", uk: "Потрібен пароль", pl: "Wymaga hasła").into(),
        }
    }
    /// The rights of an administrator would help.
    pub fn admin(&self) -> bool {
        self.is(libc::EACCES) || self.is(libc::EPERM)
    }
    /// The drive is no longer there, so nothing else will work. One bad spot on it gives `EIO` too.
    fn gone(&self, at: &Path) -> bool {
        let lost = [libc::ENODEV, libc::ENXIO, libc::ESTALE, libc::ENOTCONN, libc::EHOSTDOWN, libc::EHOSTUNREACH, libc::ETIMEDOUT];
        lost.iter().any(|e| self.is(*e)) || self.is(libc::EIO) && at.parent().is_some_and(|d| std::fs::read_dir(d).is_err())
    }
}
/// What went wrong, in words that say what to do.
pub(crate) fn why(e: &io::Error) -> String {
    match sys::code(e) {
        libc::ENOSPC | libc::EDQUOT => t!("На диске нет места", "The drive is full", ja: "ドライブの空き容量がありません", pt: "A unidade está cheia", zh: "磁盘已满", es: "La unidad está llena", de: "Das Laufwerk ist voll", fr: "Le disque est plein", tr: "Sürücü dolu", tw: "磁碟已滿", ko: "드라이브가 가득 찼습니다", uk: "На диску немає місця", pl: "Dysk jest pełny", it: "L’unità è piena"),
        libc::EACCES | libc::EPERM => t!("Нет прав", "You don’t have the rights for this", ja: "権限がありません", pt: "Você não tem permissão para isso", zh: "没有权限", es: "No tienes permiso para esto", de: "Dafür fehlen die Rechte", fr: "Vous n’avez pas les droits nécessaires", tr: "Bunun için izniniz yok", tw: "沒有權限", ko: "권한이 없습니다", uk: "Немає прав", pl: "Brak uprawnień", it: "Non hai i permessi necessari"),
        libc::ENAMETOOLONG => t!("Имя слишком длинное для этого диска", "The name is too long for this drive", ja: "このドライブには名前が長すぎます", pt: "O nome é longo demais para esta unidade", zh: "名称对此磁盘来说太长", es: "El nombre es demasiado largo para esta unidad", de: "Der Name ist zu lang für dieses Laufwerk", fr: "Le nom est trop long pour ce disque", tr: "Ad bu sürücü için çok uzun", tw: "名稱對此磁碟來說太長", ko: "이 드라이브에는 이름이 너무 깁니다", uk: "Назва задовга для цього диска", pl: "Nazwa jest za długa dla tego dysku", it: "Il nome è troppo lungo per questa unità"),
        libc::EINVAL | libc::EILSEQ => t!("Этот диск не допускает такое имя", "This drive does not allow that name", ja: "このドライブではその名前を使えません", pt: "Esta unidade não permite esse nome", zh: "此磁盘不允许该名称", es: "Esta unidad no permite ese nombre", de: "Dieses Laufwerk erlaubt den Namen nicht", fr: "Ce disque n’accepte pas ce nom", tr: "Bu sürücü bu ada izin vermiyor", tw: "此磁碟不允許該名稱", ko: "이 드라이브에서 사용할 수 없는 이름입니다", uk: "Цей диск не дозволяє таку назву", pl: "Ten dysk nie pozwala na taką nazwę", it: "Questa unità non consente quel nome"),
        libc::EROFS => t!("Диск только для чтения", "The drive can only be read", ja: "ドライブは読み取り専用です", pt: "A unidade é somente leitura", zh: "磁盘是只读的", es: "La unidad es de solo lectura", de: "Das Laufwerk ist schreibgeschützt", fr: "Le disque est en lecture seule", tr: "Sürücü salt okunur", tw: "磁碟是唯讀的", ko: "읽기 전용 드라이브입니다", uk: "Диск лише для читання", pl: "Dysk jest tylko do odczytu", it: "L’unità è di sola lettura"),
        libc::EFBIG => t!("Файл слишком велик для этого диска", "The file is too big for this drive", ja: "このドライブにはファイルが大きすぎます", pt: "O arquivo é grande demais para esta unidade", zh: "文件对此磁盘来说太大", es: "El archivo es demasiado grande para esta unidad", de: "Die Datei ist zu groß für dieses Laufwerk", fr: "Le fichier est trop gros pour ce disque", tr: "Dosya bu sürücü için çok büyük", tw: "檔案對此磁碟來說太大", ko: "이 드라이브에는 파일이 너무 큽니다", uk: "Файл завеликий для цього диска", pl: "Plik jest za duży dla tego dysku", it: "Il file è troppo grande per questa unità"),
        libc::ENODEV | libc::ENXIO | libc::EIO | libc::ESTALE | libc::ENOTCONN | libc::EHOSTDOWN | libc::EHOSTUNREACH | libc::ETIMEDOUT => t!("Диск отключён или не отвечает", "The drive is gone or does not answer", ja: "ドライブが取り外されたか応答しません", pt: "A unidade foi removida ou não responde", zh: "磁盘已断开或没有响应", es: "La unidad ya no está o no responde", de: "Das Laufwerk ist weg oder antwortet nicht", fr: "Le disque a disparu ou ne répond pas", tr: "Sürücü çıkarılmış ya da yanıt vermiyor", tw: "磁碟已中斷連線或沒有回應", ko: "드라이브가 없거나 응답하지 않습니다", uk: "Диск від’єднано або він не відповідає", pl: "Dysk został odłączony lub nie odpowiada", it: "L’unità non c’è più o non risponde"),
        libc::ENOENT => t!("Этого больше нет", "It is no longer there", ja: "もう存在しません", pt: "Não está mais lá", zh: "已不存在", es: "Ya no está ahí", de: "Es ist nicht mehr da", fr: "Il n’est plus là", tr: "Artık orada değil", tw: "已不存在", ko: "더 이상 없습니다", uk: "Цього вже немає", pl: "Już tego tam nie ma", it: "Non c’è più"),
        libc::EBUSY | libc::ETXTBSY => t!("Сейчас используется", "It is in use", ja: "使用中です", pt: "Está em uso", zh: "正在使用中", es: "Está en uso", de: "Es wird gerade benutzt", fr: "Il est en cours d’utilisation", tr: "Kullanımda", tw: "正在使用中", ko: "사용 중입니다", uk: "Зараз використовується", pl: "Jest w użyciu", it: "È in uso"),
        libc::EEXIST | libc::ENOTEMPTY => t!("Такое имя уже есть", "There is something of that name already", ja: "同じ名前の項目が既にあります", pt: "Já existe algo com esse nome", zh: "已有同名项目", es: "Ya hay algo con ese nombre", de: "Etwas mit diesem Namen gibt es schon", fr: "Un élément porte déjà ce nom", tr: "Bu adda bir öğe zaten var", tw: "已有同名項目", ko: "같은 이름의 항목이 이미 있습니다", uk: "Така назва вже є", pl: "Coś o tej nazwie już istnieje", it: "Esiste già qualcosa con quel nome"),
        _ => return e.to_string(),
    }
    .into()
}
pub(crate) fn not_enough(needs: u64, free: u64) -> Fail {
    Fail::Say(
        tf!("Не хватает места: нужно {}, свободно {}", "Not enough space: it needs {}, and {} is free", ja: "空き容量が足りません: 必要 {}、空き {}", pt: "Espaço insuficiente: precisa de {}, e há {} livres", zh: "空间不足：需要 {}，可用 {}", es: "No hay espacio suficiente: necesita {} y hay {} libres", de: "Zu wenig Platz: {} sind nötig, {} sind frei", fr: "Espace insuffisant : il faut {}, et {} sont libres", tr: "Yeterli alan yok: {} gerekli, {} boş", tw: "空間不足：需要 {}，可用 {}", ko: "공간이 부족합니다: {} 필요, {} 사용 가능", uk: "Бракує місця: потрібно {}, вільно {}", pl: "Za mało miejsca: potrzeba {}, wolne {}", it: "Spazio insufficiente: servono {}, liberi {}", fmt::size(needs), fmt::size(free)),
    )
}
fn no_folder() -> String {
    t!("Этой папки больше нет", "This folder is no longer there", ar: "لم يعد هذا المجلد موجودًا", ja: "このフォルダーはもう存在しません", pt: "Esta pasta não está mais lá", zh: "此文件夹已不存在", es: "Esta carpeta ya no está ahí", de: "Diesen Ordner gibt es nicht mehr", fr: "Ce dossier n’existe plus", tr: "Bu klasör artık yok", tw: "此資料夾已不存在", ko: "이 폴더가 더 이상 없습니다", uk: "Цієї папки вже немає", pl: "Tego folderu już nie ma", it: "Questa cartella non c’è più").into()
}
pub(crate) fn already(p: &Path) -> Fail {
    Fail::Say(
        tf!("Уже существует: {}", "Already exists: {}", ar: "موجود بالفعل: {}", ja: "既に存在します: {}", pt: "Já existe: {}", zh: "已存在：{}", es: "Ya existe: {}", de: "Bereits vorhanden: {}", fr: "Existe déjà : {}", tr: "Zaten var: {}", tw: "已存在：{}", ko: "이미 있습니다: {}", uk: "Уже існує: {}", pl: "Już istnieje: {}", p.display()),
    )
}
/// A name that is one: nothing that leads elsewhere.
pub(crate) fn good_name(name: &str) -> Result<(), Fail> {
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\0']) {
        return Err(Fail::Say(t!("Такое имя недопустимо", "That name is not possible", ja: "その名前は使えません", pt: "Esse nome não é possível", zh: "该名称无效", es: "Ese nombre no es posible", de: "Dieser Name ist nicht möglich", fr: "Ce nom est impossible", tr: "Bu ad kullanılamaz", tw: "該名稱無效", ko: "사용할 수 없는 이름입니다", uk: "Така назва неможлива", pl: "Taka nazwa jest niemożliwa", it: "Quel nome non è possibile").into()));
    }
    Ok(())
}

/// What became of one thing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum End<T> {
    Done(T),
    Skipped,
    /// The helper with the rights of an administrator has done it.
    Admin,
}

/// Answers that are the same for all.
#[derive(Default)]
struct Same {
    files: Option<Answer>,
    folders: Option<Answer>,
    mixed: Option<Answer>,
    skip: bool,
    admin: bool,
}
impl Same {
    fn of(&mut self, both: Option<bool>) -> &mut Option<Answer> {
        match both {
            Some(true) => &mut self.folders,
            Some(false) => &mut self.files,
            None => &mut self.mixed,
        }
    }
}

pub(crate) struct Run<'a> {
    pub ctl: &'a Ctl,
    pub out: Outcome,
    /// For `undo`, in the order it was done.
    pub acts: Vec<Act>,
    /// Something happened that cannot be taken back.
    pub barrier: bool,
    /// The drive went away: the rest was not tried.
    pub dead: bool,
    /// More than one thing is touched, so that an answer can be for all.
    pub many: bool,
    same: Same,
    /// For the helper, all at once at the end: it asks for the password each time it starts.
    later: Vec<admin::Step>,
    /// Files with several names, and where the first one went.
    pub links: HashMap<(u64, u64), (PathBuf, sys::Id)>,
}

impl<'a> Run<'a> {
    pub fn new(ctl: &'a Ctl) -> Run<'a> {
        Run { ctl, out: Outcome::default(), acts: vec![], barrier: false, dead: false, many: false, same: Same::default(), later: vec![], links: HashMap::new() }
    }
    pub fn failed(&mut self, p: &Path, why: String) {
        self.out.failed.push((p.into(), why));
    }
    /// Does one thing until it works, or until the user has had enough of it. `admin` is what the helper would do instead.
    pub fn attempt<T>(&mut self, item: &Path, admin: Option<&dyn Fn() -> admin::Step>, mut f: impl FnMut(&mut Self) -> Result<T, Fail>) -> Result<End<T>, Stopped> {
        loop {
            self.ctl.go()?;
            let before = self.ctl.now();
            let e = match f(self) {
                Ok(v) => return Ok(End::Done(v)),
                Err(Fail::Stop) => return Err(Stopped),
                Err(e) => e,
            };
            self.ctl.go()?;
            self.ctl.back(&before);
            let can = admin.filter(|_| e.admin());
            if let (Some(step), true) = (can, self.same.admin) {
                self.later.push(step());
                self.barrier = true;
                return Ok(End::Admin);
            }
            if self.same.skip {
                self.failed(item, e.why());
                // Told once is enough.
                self.dead = e.gone(item);
                return if self.dead { Err(Stopped) } else { Ok(End::Skipped) };
            }
            let q = Question { item: entry(item), trouble: Trouble::Failed { why: e.why(), admin: can.is_some() }, more: self.many };
            match (self.ctl.ask(q)?, can) {
                ((Answer::Retry, _), _) => {}
                ((Answer::Admin, all), Some(step)) => {
                    self.barrier = true;
                    if all {
                        self.same.admin = true;
                        self.later.push(step());
                        return Ok(End::Admin);
                    }
                    match admin::ask(self.ctl, &[step()]) {
                        Ok(bad) if bad.is_empty() => {
                            self.out.made.extend(step().makes().map(Path::to_path_buf));
                            return Ok(End::Admin);
                        }
                        Ok(bad) => {
                            self.out.failed.extend(bad);
                            return Ok(End::Skipped);
                        }
                        Err(Fail::Stop) => return Err(Stopped),
                        Err(_) => {} // Not allowed after all: the question again.
                    }
                }
                ((_, all), _) => {
                    self.same.skip |= all;
                    self.failed(item, e.why());
                    if e.gone(item) {
                        self.dead = true;
                        return Err(Stopped);
                    }
                    return Ok(End::Skipped);
                }
            }
        }
    }
    /// What to do without asking, for the helper.
    pub fn answers(&mut self, a: Answer) {
        self.same = Same { files: Some(a.clone()), folders: Some(a.clone()), mixed: Some(a), skip: true, admin: false };
    }
    /// There is something where `item` has to go. `both`: two folders, or two files; `None` is one of each.
    pub fn exists(&mut self, item: &Path, old: &Path, both: Option<bool>) -> Result<Answer, Stopped> {
        if let Some(a) = self.same.of(both) {
            return Ok(a.clone());
        }
        let (a, all) = self.ctl.ask(Question { item: entry(item), trouble: Trouble::Exists { old: entry(old) }, more: self.many })?;
        if all {
            *self.same.of(both) = Some(a.clone());
        }
        Ok(a)
    }

    /// The whole job. What it did before it was stopped is in `self`.
    pub fn work(&mut self, work: &Work) -> Result<(), Stopped> {
        let r = self.part(work);
        if r.is_ok() && !self.later.is_empty() {
            let later = std::mem::take(&mut self.later);
            match admin::ask(self.ctl, &later) {
                Ok(bad) => self.out.failed.extend(bad),
                Err(Fail::Stop) => return Err(Stopped),
                Err(e) => later.iter().for_each(|s| self.failed(s.item(), e.why())),
            }
            self.out.made.extend(later.iter().filter_map(|s| s.makes()).filter(|p| p.symlink_metadata().is_ok()).map(Path::to_path_buf));
        }
        r
    }
    fn part(&mut self, work: &Work) -> Result<(), Stopped> {
        let into = match work {
            Work::Copy { to, .. } | Work::Move { to, .. } | Work::Link { to, .. } | Work::LinkAs { to, .. } => Some(to.as_path()),
            Work::NewFolder { at, .. } | Work::NewFile { at, .. } => Some(at.as_path()),
            Work::Pack { to, .. } => to.parent(),
            _ => None,
        };
        // Otherwise each thing would say of itself that it is missing.
        if let Some(d) = into.filter(|d| matches!(d.metadata(), Err(e) if e.kind() == io::ErrorKind::NotFound)) {
            self.failed(d, no_folder());
            return Ok(());
        }
        match work {
            Work::Copy { from, to } => tree::copy(self, from, to),
            Work::Move { from, to } => tree::go(self, &from.iter().filter_map(|f| Some((f.clone(), to.join(f.file_name()?)))).collect::<Vec<_>>(), false),
            Work::Link { from, to } => self.link(from, to, None),
            Work::LinkAs { from, to, name } => self.link(std::slice::from_ref(from), to, Some(name)),
            Work::Trash(all) => remove::trash(self, all),
            Work::Delete(all) => remove::delete(self, all),
            Work::Restore(all) => remove::restore(self, all),
            Work::EmptyTrash => remove::empty(self, &remove::trashes()),
            Work::Rename(all) => super::rename::rename(self, all, false),
            Work::NewFolder { at, name } => self.new_thing(at, name, None, true),
            Work::NewFile { at, name, template } => self.new_thing(at, name, template.as_deref(), false),
            Work::Extract { file, inside, to } => super::pack::extract(self, file, inside, to),
            Work::Pack { from, to, password } => super::pack::pack(self, from, to, password.as_deref()),
            Work::Undo | Work::Redo => crate::undo::work(self, *work == Work::Undo, cfg!(test) || super::busy() == 1),
        }
    }

    /// `name`: otherwise a link is called like what it leads to.
    fn link(&mut self, from: &[PathBuf], to: &Path, name: Option<&str>) -> Result<(), Stopped> {
        self.many = from.len() > 1;
        self.ctl.more(0, from.len() as u64);
        let mut made = vec![];
        for f in from {
            self.ctl.path(f);
            let Some(name) = name.map(std::ffi::OsStr::new).or(f.file_name()) else { continue };
            let at = || to.join(sys::free(to, name, f.is_dir()));
            let step = || admin::Step::Link { to: f.clone(), at: at() };
            let r = self.attempt(f, Some(&step), |_| {
                name.to_str().map_or(Ok(()), good_name)?;
                let at = at();
                std::os::unix::fs::symlink(f, &at)?;
                Ok(at)
            })?;
            if let End::Done(at) = r {
                made.extend(Record::of(Some(f.clone()), &at));
                self.out.made.push(at);
            }
            self.ctl.did(0, 1);
        }
        self.act(Act::Linked(made));
        Ok(())
    }
    fn new_thing(&mut self, at: &Path, name: &str, template: Option<&Path>, folder: bool) -> Result<(), Stopped> {
        let free = || at.join(sys::free(at, &OsString::from(name), folder));
        let step = || if folder { admin::Step::Folder { at: free() } } else { admin::Step::File { at: free(), like: template.map(Into::into) } };
        let r = self.attempt(&at.join(name), Some(&step), |_| {
            good_name(name)?;
            let to = free();
            if folder {
                sys::mkdir(&to, 0o777)?
            } else {
                new_file(&to, template)?
            }
            Ok(to)
        })?;
        if let End::Done(to) = r {
            let act = Record::of(None, &to).map(|r| if folder { Act::Folder(to.clone()) } else { Act::File { made: r, empty: template.is_none() } });
            self.acts.extend(act);
            self.out.made.push(to);
        }
        Ok(())
    }
    pub fn act(&mut self, a: Act) {
        if !a.is_empty() {
            self.acts.push(a);
        }
    }
    /// Jobs that read and write a lot wait here for others on the same drives.
    pub fn enter<'p>(&self, paths: impl IntoIterator<Item = &'p Path>) -> Result<(), Stopped> {
        self.ctl.enter(drives(paths))
    }
}

/// A new file with the rights new files have, and what is in the template.
pub(crate) fn new_file(to: &Path, template: Option<&Path>) -> Result<(), Fail> {
    let Some(from) = template else {
        std::fs::OpenOptions::new().write(true).create_new(true).open(to)?;
        return Ok(());
    };
    let from = std::fs::File::open(from)?;
    let temp = sys::Temp(sys::temp(to.parent().unwrap_or(to)));
    let f = std::fs::OpenOptions::new().write(true).create_new(true).open(&temp.0)?;
    sys::copy(&from, &f, &from.metadata()?, false, &mut |_| Ok(()))?;
    // A script as a template gives a script that may be run, by those who may read it.
    let runs = from.metadata()?.mode() & 0o111;
    if runs != 0 {
        let mut may = f.metadata()?.permissions();
        may.set_mode(may.mode() | (may.mode() >> 2 & 0o111));
        f.set_permissions(may)?;
    }
    sys::rename_new(&temp.0, to)?;
    temp.done();
    Ok(())
}
/// What the question is about, also if it cannot be read.
pub(crate) fn entry(p: &Path) -> Entry {
    Entry::read(p).unwrap_or_else(|_| Entry { path: p.into(), name: p.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned()), ..Entry::default() })
}
