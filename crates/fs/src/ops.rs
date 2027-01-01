//! Changing files: everything that can take long, fail or need an answer is a job. Jobs run on threads; the rest of this
//! belongs to the main thread.
mod admin;
pub(crate) mod ctl;
mod pack;
pub(crate) mod remove;
pub(crate) mod rename;
pub(crate) mod run;
pub(crate) mod sys;
pub(crate) mod tree;

use crate::Entry;
use ctl::Ctl;
use smooth_kit::async_channel::{self, Receiver};
use smooth_kit::{t, tf};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::SeqCst};
use std::sync::Arc;

pub use admin::as_admin;

#[derive(Clone, Debug, PartialEq)]
pub enum Work {
    Copy {
        from: Vec<PathBuf>,
        to: PathBuf,
    },
    Move {
        from: Vec<PathBuf>,
        to: PathBuf,
    },
    /// Symbolic links in `to`.
    Link {
        from: Vec<PathBuf>,
        to: PathBuf,
    },
    /// One link with a name of its own.
    LinkAs {
        from: PathBuf,
        to: PathBuf,
        name: String,
    },
    Trash(Vec<PathBuf>),
    /// Gone for good. The window has asked before.
    Delete(Vec<PathBuf>),
    /// Out of the trash, back to where they were.
    Restore(Vec<Entry>),
    EmptyTrash,
    /// From, to. Names can change places in a circle.
    Rename(Vec<(PathBuf, PathBuf)>),
    /// The name is the one that is wanted; another one is taken if it is there already.
    NewFolder {
        at: PathBuf,
        name: String,
    },
    /// Empty, or a copy of a template.
    NewFile {
        at: PathBuf,
        name: String,
        template: Option<PathBuf>,
    },
    /// `inside`: only these paths in the archive; empty is everything.
    Extract {
        file: PathBuf,
        inside: Vec<String>,
        to: PathBuf,
    },
    /// The ending of `to` says which kind of archive it will be.
    Pack {
        from: Vec<PathBuf>,
        to: PathBuf,
        password: Option<String>,
    },
    /// The last thing that can be taken back. `undo::undo` and `undo::redo` start these.
    Undo,
    Redo,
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
#[allow(clippy::large_enum_variant)] // Few of them, and never many at once.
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
    ctl: Arc<Ctl>,
    end: Receiver<Outcome>,
}
impl Job {
    pub fn pause(&self, on: bool) {
        self.ctl.pause(on)
    }
    /// What is finished stays, what is half done goes again.
    pub fn stop(&self) {
        self.ctl.stop()
    }
    /// `all`: the same for everything of this kind that comes.
    pub fn answer(&self, a: Answer, all: bool) {
        self.ctl.answer(a, all)
    }
    /// How far it is now, for a window that opens later.
    pub fn progress(&self) -> Progress {
        self.ctl.now()
    }
    /// Waits for the end beside the one who reads `events`. One alone can wait.
    pub async fn outcome(&self) -> Outcome {
        self.end.recv().await.unwrap_or_default()
    }
}

static BUSY: AtomicUsize = AtomicUsize::new(0);
type Listener = Rc<dyn Fn(Job)>;
thread_local! {
    static LISTENER: RefCell<Option<Listener>> = const { RefCell::new(None) };
}

/// Begins at once. Jobs on the same drive wait for each other. What can be taken back is written down in `undo`.
pub fn start(work: Work) -> Job {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let (tx, events) = async_channel::unbounded();
    let (done, end) = async_channel::bounded(1);
    let id = NEXT.fetch_add(1, SeqCst);
    let ctl = Arc::new(Ctl::new(id, tx, title(&work)));
    let job = Job { id, work: work.clone(), events, ctl: ctl.clone(), end };
    BUSY.fetch_add(1, SeqCst);
    let body = move || {
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| perform(&ctl, &work)));
        let out = r.unwrap_or_else(|_| Outcome {
            failed: vec![(PathBuf::new(), t!("Внутренняя ошибка", "Something went wrong inside", de: "Ein innerer Fehler", es: "Error interno", fr: "Erreur interne").into())],
            ..Outcome::default()
        });
        ctl::leave(id);
        BUSY.fetch_sub(1, SeqCst);
        ctl.end(out.clone());
        let _ = done.try_send(out);
    };
    // Folders can lie deep in each other.
    if let Err(e) = std::thread::Builder::new().name("job".into()).stack_size(64 << 20).spawn(body) {
        eprintln!("cannot start a job: {e}");
        BUSY.fetch_sub(1, SeqCst);
    }
    if let Some(f) = LISTENER.with_borrow(|l| l.clone()) {
        f(job.clone());
    }
    job
}
fn perform(ctl: &Ctl, work: &Work) -> Outcome {
    let mut run = run::Run::new(ctl);
    let r = run.work(work);
    run.out.stopped = r.is_err() && !run.dead;
    if !matches!(work, Work::Undo | Work::Redo) {
        crate::undo::record(work, run.acts, run.barrier);
    }
    run.out
}
/// Called with each job that starts. There is one listener, the progress window; it reads `events`.
pub fn on_job(f: impl Fn(Job) + 'static) {
    LISTENER.set(Some(Rc::new(f)));
}
/// Starts it and waits for the end, while the listener of `on_job` shows how far it is and asks the questions. Without a
/// listener the answer to all of them is `Skip`.
pub async fn run(work: Work) -> Outcome {
    let job = start(work);
    if LISTENER.with_borrow(|l| l.is_none()) {
        while let Ok(e) = job.events.recv().await {
            if let Event::Ask(_) = e {
                job.answer(Answer::Skip, true);
            }
        }
    }
    job.outcome().await
}
/// Jobs that are not done.
pub fn busy() -> usize {
    BUSY.load(SeqCst)
}
/// A name that is free in `dir`: `Photo.jpg`, `Photo (2).jpg`, …
pub fn free_name(dir: &Path, name: &str) -> String {
    sys::free(dir, name.as_ref(), false).to_string_lossy().into_owned()
}

fn name(p: &Path) -> String {
    p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned())
}
/// `Photo.jpg`, or `12 items`.
fn what(all: &[PathBuf]) -> String {
    match all {
        [one] => name(one),
        _ => {
            tf!("объектов: {}", "{} items", ja: "{} 個の項目", pt: "{} itens", zh: "{} 个项目", es: "{} elementos", de: "{} Elemente", fr: "{} éléments", tr: "{} öğe", tw: "{} 個項目", ko: "{}개 항목", uk: "об’єктів: {}", pl: "elementy: {}", it: "{} elementi", all.len())
        }
    }
}
fn title(w: &Work) -> String {
    match w {
        Work::Copy { from, to } => tf!("Копирование: {} → {}", "Copying {} to {}", ja: "コピー中: {} → {}", pt: "Copiando {} para {}", zh: "正在复制 {} 到 {}", es: "Copiando {} en {}", de: "{} nach {} kopieren", fr: "Copie de {} vers {}", tr: "Kopyalanıyor: {} → {}", tw: "正在複製 {} 到 {}", ko: "복사 중: {} → {}", uk: "Копіювання: {} → {}", pl: "Kopiowanie: {} → {}", it: "Copia di {} in {}", what(from), name(to)),
        Work::Move { from, to } => tf!("Перемещение: {} → {}", "Moving {} to {}", ja: "移動中: {} → {}", pt: "Movendo {} para {}", zh: "正在移动 {} 到 {}", es: "Moviendo {} a {}", de: "{} nach {} verschieben", fr: "Déplacement de {} vers {}", tr: "Taşınıyor: {} → {}", tw: "正在移動 {} 到 {}", ko: "이동 중: {} → {}", uk: "Переміщення: {} → {}", pl: "Przenoszenie: {} → {}", it: "Spostamento di {} in {}", what(from), name(to)),
        Work::Link { .. } | Work::LinkAs { .. } => t!("Создание ссылки", "Creating a link", ja: "リンクを作成中", pt: "Criando um link", zh: "正在创建链接", es: "Creando un enlace", de: "Link erstellen", fr: "Création d’un lien", tr: "Bağlantı oluşturuluyor", tw: "正在建立連結", ko: "링크 만드는 중", uk: "Створення посилання", pl: "Tworzenie łącza", it: "Creazione di un collegamento").into(),
        Work::Trash(v) => tf!("В корзину: {}", "Moving {} to the trash", ja: "ごみ箱へ移動中: {}", pt: "Movendo {} para a lixeira", zh: "正在将 {} 移到回收站", es: "Moviendo {} a la papelera", de: "{} in den Papierkorb verschieben", fr: "Mise à la corbeille de {}", tr: "Çöp kutusuna taşınıyor: {}", tw: "正在將 {} 移到資源回收筒", ko: "휴지통으로 이동 중: {}", uk: "До кошика: {}", pl: "Do kosza: {}", it: "Spostamento di {} nel cestino", what(v)),
        Work::Delete(v) => tf!("Удаление: {}", "Deleting {}", ja: "削除中: {}", pt: "Excluindo {}", zh: "正在删除 {}", es: "Eliminando {}", de: "{} löschen", fr: "Suppression de {}", tr: "Siliniyor: {}", tw: "正在刪除 {}", ko: "삭제 중: {}", uk: "Видалення: {}", pl: "Usuwanie: {}", it: "Eliminazione di {}", what(v)),
        Work::Restore(v) => tf!("Восстановление: {}", "Restoring {}", ja: "復元中: {}", pt: "Restaurando {}", zh: "正在还原 {}", es: "Restaurando {}", de: "{} wiederherstellen", fr: "Restauration de {}", tr: "Geri yükleniyor: {}", tw: "正在還原 {}", ko: "복원 중: {}", uk: "Відновлення: {}", pl: "Przywracanie: {}", it: "Ripristino di {}", if let [one] = v.as_slice() { one.name.clone() } else { what(&v.iter().map(|e| e.path.clone()).collect::<Vec<_>>()) }),
        Work::EmptyTrash => t!("Очистка корзины", "Emptying the trash", ja: "ごみ箱を空にしています", pt: "Esvaziando a lixeira", zh: "正在清空回收站", es: "Vaciando la papelera", de: "Papierkorb leeren", fr: "Vidage de la corbeille", tr: "Çöp kutusu boşaltılıyor", tw: "正在清理資源回收筒", ko: "휴지통 비우는 중", uk: "Очищення кошика", pl: "Opróżnianie kosza", it: "Svuotamento del cestino").into(),
        Work::Rename(_) => t!("Переименование", "Renaming", ja: "名前を変更中", pt: "Renomeando", zh: "正在重命名", es: "Cambiando el nombre", de: "Umbenennen", fr: "Renommage", tr: "Yeniden adlandırılıyor", tw: "正在重新命名", ko: "이름 바꾸는 중", uk: "Перейменування", pl: "Zmiana nazwy", it: "Rinomina").into(),
        Work::NewFolder { name, .. } | Work::NewFile { name, .. } => tf!("Создание: {}", "Creating {}", ja: "作成中: {}", pt: "Criando {}", zh: "正在创建 {}", es: "Creando {}", de: "{} erstellen", fr: "Création de {}", tr: "Oluşturuluyor: {}", tw: "正在建立 {}", ko: "만드는 중: {}", uk: "Створення: {}", pl: "Tworzenie: {}", it: "Creazione di {}", name),
        Work::Extract { file, .. } => tf!("Распаковка {}", "Extracting {}", ar: "جارٍ استخراج {}", ja: "{} を展開中", pt: "Extraindo {}", zh: "正在解压 {}", es: "Extrayendo {}", de: "{} wird entpackt", fr: "Extraction de {}", tr: "{} çıkarılıyor", tw: "正在解壓縮 {}", uk: "Розпакування {}", pl: "Wyodrębnianie {}", name(file)),
        Work::Pack { to, .. } => tf!("Упаковка {}", "Packing {}", ar: "جارٍ حزم {}", ja: "{} を圧縮中", pt: "Compactando {}", zh: "正在压缩 {}", es: "Comprimiendo {}", de: "{} wird gepackt", fr: "Création de l’archive {}", tr: "{} paketleniyor", tw: "正在壓縮 {}", uk: "Пакування {}", pl: "Pakowanie {}", name(to)),
        Work::Undo => crate::undo::undo_text().unwrap_or_default(),
        Work::Redo => crate::undo::redo_text().unwrap_or_default(),
    }
}

#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
mod tests_wide;
