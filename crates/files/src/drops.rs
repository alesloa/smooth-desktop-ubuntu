//! Files that are dropped: on a folder, on a tab, on the address, in the side pane. What happens to them is said here, once for
//! all of these places.
use crate::{Cmd, Host};
use smooth_fs::Location;
use smooth_kit::gdk::{self, DragAction, ModifierType};
use smooth_kit::gtk::{self, prelude::*};
use smooth_kit::menu::{Item, Row};
use smooth_kit::{glib, t, task};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

/// How long something is held over a tab or a folder until that opens.
const HOLD: Duration = Duration::from_millis(700);

/// What one of our windows drags, and whether with the right button.
#[derive(Clone)]
struct Ours {
    files: Rc<[PathBuf]>,
    right: bool,
    /// The files are still in this archive, at these paths.
    packed: Option<(PathBuf, Vec<String>)>,
}
thread_local! {
    static OURS: RefCell<Option<Ours>> = const { RefCell::new(None) };
    /// The folder it was asked for last, and whether all files are on its disk. Nothing while the disks are asked.
    static NEAR: RefCell<Option<(PathBuf, Option<bool>)>> = const { RefCell::new(None) };
    /// What the system heard from us last. On Wayland it says the same back, if no key is down.
    static TOLD: Cell<DragAction> = const { Cell::new(DragAction::empty()) };
}
/// A drag of our own begins.
pub fn begin(files: Vec<PathBuf>, right: bool) {
    start(Ours { files: files.into(), right, packed: None });
}
/// The same for files that are still in an archive.
pub fn begin_packed(file: PathBuf, inside: Vec<String>) {
    start(Ours { files: inside.iter().map(|p| file.join(p)).collect(), right: false, packed: Some((file, inside)) });
}
fn start(o: Ours) {
    NEAR.take();
    TOLD.set(DragAction::empty());
    OURS.set(Some(o));
}
pub fn end() {
    OURS.take();
}
/// The files that one of our windows drags, if it is one.
pub fn ours() -> Option<Rc<[PathBuf]>> {
    OURS.with_borrow(|o| o.as_ref().map(|o| o.files.clone()))
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum What {
    Copy,
    Move,
    Link,
    Ask,
}
/// What is known about a drop.
#[derive(Clone, Copy)]
struct Facts {
    /// From one of our windows.
    ours: bool,
    right: bool,
    keys: ModifierType,
    /// X11 names every way that the other side offers. Wayland names the one it has chosen from ours, theirs and the keys.
    ways: DragAction,
    told: DragAction,
    wayland: bool,
}
impl Facts {
    fn of(d: &gdk::Drop) -> Facts {
        let right = OURS.with_borrow(|o| o.as_ref().map(|o| o.right));
        // On Wayland the pointer knows nothing of the keys while something is dragged, and the keyboard only in front.
        let keys = d.device().seat().keyboard().map_or(ModifierType::empty(), |k| k.modifier_state()) | d.device().modifier_state();
        // With Alt the system says "ask" to the side that drags, and nothing to the other one.
        let alt = d.drag().is_some_and(|d| d.selected_action() == DragAction::ASK);
        Facts {
            ours: right.is_some(),
            right: right == Some(true),
            keys: if alt { keys | ModifierType::ALT_MASK } else { keys },
            ways: d.actions(),
            told: TOLD.get(),
            wayland: d.display().type_().name() == "GdkWaylandDisplay",
        }
    }
    /// Without a key: our own files move on their disk and are copied to another one. The files of another program stay
    /// where they are, unless it offers nothing but to move them.
    fn usual(&self, near: bool) -> What {
        if self.ours && near || !self.ours && self.ways == DragAction::MOVE {
            What::Move
        } else {
            What::Copy
        }
    }
    /// The rule for every place where files can be dropped. `near`: all of them are on the disk of that folder.
    fn what(&self, near: bool) -> What {
        if self.right {
            return What::Ask;
        }
        match by_keys(self.keys) {
            // What may not be moved is copied.
            Some(What::Move) if !self.ours && !self.ways.contains(DragAction::MOVE) => return What::Copy,
            Some(w) => return w,
            None => {}
        }
        match self.ways {
            DragAction::COPY if self.ours && self.told == DragAction::COPY => self.usual(near),
            DragAction::COPY => What::Copy,
            DragAction::LINK => What::Link,
            DragAction::ASK if self.ours => What::Link,
            DragAction::ASK => What::Ask,
            // No way is chosen although both are there: that is how Alt looks from here.
            w if self.wayland && !self.ours && w.contains(DragAction::COPY | DragAction::MOVE) => What::Ask,
            _ => self.usual(near),
        }
    }
}
fn by_keys(m: ModifierType) -> Option<What> {
    let (ctrl, shift, alt) = (m.contains(ModifierType::CONTROL_MASK), m.contains(ModifierType::SHIFT_MASK), m.contains(ModifierType::ALT_MASK));
    match (ctrl, shift, alt) {
        (_, _, true) | (true, true, _) => Some(What::Link),
        (true, ..) => Some(What::Copy),
        (_, true, _) => Some(What::Move),
        _ => None,
    }
}

/// Another program only names the kinds of its data, not the type that is made of them here.
pub fn kinds() -> gdk::ContentFormatsBuilder {
    gdk::ContentFormats::builder().add_type(gdk::FileList::static_type()).add_mime_type("text/uri-list").add_mime_type("application/vnd.portal.filetransfer")
}
pub fn target(kinds: gdk::ContentFormatsBuilder) -> gtk::DropTargetAsync {
    gtk::DropTargetAsync::new(Some(kinds.build()), EVERY)
}
/// With Alt the system says "ask", which means a link here.
pub const EVERY: DragAction = DragAction::COPY.union(DragAction::MOVE).union(DragAction::LINK).union(DragAction::ASK);

/// Files in an archive, when one of our windows drags such.
pub fn packed() -> Option<(PathBuf, Vec<String>)> {
    OURS.with_borrow(|o| o.as_ref().and_then(|o| o.packed.clone()))
}
/// The answer to the system while files are held over a place.
pub fn over(d: &gdk::Drop, to: &Location) -> DragAction {
    if packed().is_some() {
        return if to.folder().is_some() { DragAction::COPY } else { DragAction::empty() };
    }
    let dir = match to {
        Location::Folder(dir) => dir,
        Location::Trash => return tell(DragAction::MOVE),
        _ => return DragAction::empty(),
    };
    // Into itself is not a way.
    if ours().is_some_and(|o| o.iter().any(|p| dir.starts_with(p))) {
        return DragAction::empty();
    }
    let f = Facts::of(d);
    let near = f.ours && near_by(dir);
    // Wayland looks at the keys itself and wants to know what we would do without them.
    tell(match if f.wayland { f.usual(near) } else { f.what(near) } {
        _ if f.wayland && !f.ours => DragAction::COPY,
        What::Move => DragAction::MOVE,
        What::Link => DragAction::LINK,
        What::Copy | What::Ask => DragAction::COPY,
    })
}
pub fn tell(a: DragAction) -> DragAction {
    TOLD.set(a);
    a
}
/// The pointer does not wait for the disks: until they answer it is a copy.
fn near_by(dir: &Path) -> bool {
    if let Some(near) = NEAR.with_borrow(|n| n.as_ref().filter(|n| n.0 == dir).map(|n| n.1)) {
        return near.unwrap_or(false);
    }
    let Some(from) = ours() else { return false };
    let dir = dir.to_path_buf();
    NEAR.set(Some((dir.clone(), None)));
    task::spawn(async move {
        let near = one_disk(from.to_vec(), dir.clone()).await;
        NEAR.with_borrow_mut(|n| n.iter_mut().filter(|n| n.0 == dir).for_each(|n| n.1 = Some(near)));
    });
    false
}
async fn one_disk(from: Vec<PathBuf>, to: PathBuf) -> bool {
    use std::os::unix::fs::MetadataExt;
    let same = task::background(move || {
        let there = std::fs::metadata(to).map(|m| m.dev()).ok();
        there.is_some() && from.iter().all(|f| f.symlink_metadata().map(|m| m.dev()).ok() == there)
    });
    same.await.unwrap_or(false)
}

pub async fn files(d: &gdk::Drop) -> Vec<PathBuf> {
    let list = d.read_value_future(gdk::FileList::static_type(), glib::Priority::DEFAULT).await;
    let list = list.ok().and_then(|v| v.get::<gdk::FileList>().ok());
    list.iter().flat_map(|l| l.files()).filter_map(|f| f.path()).collect()
}
/// Takes what was let go at a point of `on`. `coming` hears of the files and their folder before they are there.
pub fn take(d: &gdk::Drop, on: &impl IsA<gtk::Widget>, (x, y): (f64, f64), host: &Rc<dyn Host>, to: Location, coming: impl Fn(&[PathBuf], &Path) + 'static) -> bool {
    if !matches!(to, Location::Folder(_) | Location::Trash) {
        return false;
    }
    if let Some((file, inside)) = packed() {
        let Location::Folder(to) = to else { return false };
        d.finish(DragAction::COPY);
        coming(&ours().unwrap_or_default(), &to);
        host.run(Cmd::TakeOut { file, inside, to });
        return true;
    }
    let (facts, ours) = (Facts::of(d), ours());
    let (d, on, host) = (d.clone(), on.clone().upcast::<gtk::Widget>(), host.clone());
    task::spawn(async move {
        let from = match ours {
            Some(o) => o.to_vec(),
            None => files(&d).await,
        };
        let Location::Folder(to) = to else {
            // What may only be copied does not go away.
            let may = !from.is_empty() && (facts.ours || facts.ways.contains(DragAction::MOVE));
            d.finish(if may { DragAction::MOVE } else { DragAction::empty() });
            if may {
                trash(&host, from).await;
            }
            return;
        };
        let what = facts.what(facts.ours && one_disk(from.clone(), to.clone()).await);
        // The files are taken care of here, so the other side has nothing to delete. "Ask" and "link" are no ways to end.
        d.finish(match what {
            _ if from.is_empty() => DragAction::empty(),
            What::Move => DragAction::MOVE,
            _ => DragAction::COPY,
        });
        let moves = !useful(&from, &to, true).is_empty();
        let put = move |what| {
            let from = useful(&from, &to, what == What::Move);
            if from.is_empty() {
                return;
            }
            coming(&from, &to);
            let to = to.clone();
            host.run(match what {
                What::Link => Cmd::LinkTo { from, to },
                _ => Cmd::Put { from, to, cut: what == What::Move },
            });
        };
        if what == What::Ask {
            ask(&on, x, y, moves, put)
        } else {
            put(what)
        }
    });
    true
}
/// What can be put there at all: nothing into itself, and nothing moves to where it is already.
pub fn useful(from: &[PathBuf], to: &Path, cut: bool) -> Vec<PathBuf> {
    from.iter().filter(|f| !(to.starts_with(f) || cut && f.parent() == Some(to))).cloned().collect()
}
/// Files can be dropped on `w`; `to` says where they go, and who sees to it.
pub fn accept(w: &impl IsA<gtk::Widget>, to: impl Fn() -> Option<(Rc<dyn Host>, Location)> + 'static) {
    let (drop, to) = (target(kinds()), Rc::new(to));
    let held = |to: Rc<dyn Fn() -> Option<(Rc<dyn Host>, Location)>>| move |_: &gtk::DropTargetAsync, d: &gdk::Drop, _: f64, _: f64| to().map_or(DragAction::empty(), |(_, to)| over(d, &to));
    drop.connect_drag_enter(held(to.clone()));
    drop.connect_drag_motion(held(to.clone()));
    drop.connect_drop(move |t, d, x, y| match (t.widget(), to()) {
        (Some(w), Some((host, to))) => take(d, &w, (x, y), &host, to, |_, _| ()),
        _ => false,
    });
    w.add_controller(drop);
}
async fn trash(host: &Rc<dyn Host>, from: Vec<PathBuf>) {
    let files = task::background({
        let from = from.clone();
        move || from.iter().filter_map(|p| smooth_fs::Entry::read(p).ok()).collect::<Vec<_>>()
    });
    if crate::jobs::may_delete(&host.window(), &files.await.unwrap_or_default(), false).await {
        smooth_fs::ops::run(smooth_fs::ops::Work::Trash(from)).await;
    }
}
fn ask(on: &gtk::Widget, x: f64, y: f64, moves: bool, put: impl Fn(What) + 'static) {
    let rows: Vec<Row<Option<What>>> = vec![
        Item::new(t!("Копировать", "Copy here", ar: "نسخ هنا", ja: "ここにコピー", pt: "Copiar para aqui", zh: "复制到此处", cs: "Kopírovat sem", es: "Copiar aquí", de: "Hierher kopieren", fr: "Copier ici", tr: "Buraya kopyala", tw: "複製到這裡", ko: "여기에 복사", it: "Copia qui", uk: "Копіювати сюди", pl: "Kopiuj tutaj"), Some(What::Copy)).sign("copy").into(),
        Item::new(t!("Переместить", "Move here", ar: "نقل هنا", ja: "ここに移動", pt: "Mover para aqui", zh: "移动到此处", cs: "Přesunout sem", es: "Mover aquí", de: "Hierher verschieben", fr: "Déplacer ici", tr: "Buraya taşı", tw: "移動到這裡", ko: "여기로 이동", it: "Sposta qui", uk: "Перемістити сюди", pl: "Przenieś tutaj"), Some(What::Move)).sign("cut").enabled(moves).into(),
        Item::new(t!("Создать ссылку", "Create link here", ar: "إنشاء رابط هنا", ja: "ここにリンクを作成", pt: "Criar atalho aqui", zh: "在此处创建链接", cs: "Vytvořit zde odkaz", es: "Crear enlace aquí", de: "Verknüpfung hier erstellen", fr: "Créer un lien ici", tr: "Burada bağlantı oluştur", tw: "在這裡建立連結", ko: "여기에 링크 만들기", it: "Crea collegamento qui", uk: "Створити посилання тут", pl: "Utwórz łącze tutaj"), Some(What::Link)).sign("link").into(),
        Row::Line,
        Item::new(t!("Отмена", "Cancel", ar: "إلغاء الأمر", ja: "キャンセル", pt: "Cancelar", zh: "取消", cs: "Zrušit", es: "Cancelar", de: "Abbrechen", fr: "Annuler", tr: "İptal", tw: "取消", ko: "취소", uk: "Скасувати", pl: "Anuluj"), None).into(),
    ];
    smooth_kit::menu::show(on, x, y, rows, move |w| w.into_iter().for_each(&put));
}

/// Calls `held` once when files rest over `w` for a moment.
pub fn held_over(w: &impl IsA<gtk::Widget>, held: impl Fn(f64, f64) -> Option<()> + 'static) {
    let hover = gtk::DropControllerMotion::new();
    let wait: Rc<RefCell<Option<glib::SourceId>>> = Rc::default();
    let at = Rc::new(Cell::new((0.0, 0.0)));
    let held = Rc::new(held);
    hover.connect_enter({
        let (wait, at) = (wait.clone(), at.clone());
        move |c, x, y| {
            at.set((x, y));
            if !c.drop().is_some_and(|d| kinds().build().match_(&d.formats())) {
                return;
            }
            let (wait2, at, held) = (wait.clone(), at.clone(), held.clone());
            let id = glib::timeout_add_local_once(HOLD, move || {
                wait2.take();
                let (x, y) = at.get();
                held(x, y);
            });
            if let Some(old) = wait.replace(Some(id)) {
                old.remove();
            }
        }
    });
    hover.connect_motion(move |_, x, y| at.set((x, y)));
    hover.connect_leave(move |_| {
        if let Some(id) = wait.take() {
            id.remove();
        }
    });
    w.add_controller(hover);
}

#[cfg(test)]
mod tests {
    use super::*;
    use What::*;

    const C: DragAction = DragAction::COPY;
    const M: DragAction = DragAction::MOVE;
    const NONE: ModifierType = ModifierType::empty();
    const CTRL: ModifierType = ModifierType::CONTROL_MASK;
    const SHIFT: ModifierType = ModifierType::SHIFT_MASK;
    const ALT: ModifierType = ModifierType::ALT_MASK;

    fn ours(keys: ModifierType) -> Facts {
        Facts { ours: true, right: false, keys, ways: EVERY, told: DragAction::empty(), wayland: false }
    }
    fn theirs(keys: ModifierType, ways: DragAction) -> Facts {
        Facts { ours: false, ways, ..ours(keys) }
    }
    /// Near and far.
    fn both(f: Facts) -> [What; 2] {
        [f.what(true), f.what(false)]
    }

    #[test]
    fn our_files_move_on_their_disk() {
        assert_eq!(ours(NONE).what(true), Move);
    }
    #[test]
    fn our_files_are_copied_to_another_disk() {
        assert_eq!(ours(NONE).what(false), Copy);
    }
    #[test]
    fn files_of_another_program_are_copied() {
        for ways in [C | M, C, EVERY, C | DragAction::LINK] {
            assert_eq!(both(theirs(NONE, ways)), [Copy; 2], "{ways:?}");
        }
    }
    #[test]
    fn they_move_when_the_program_offers_nothing_else() {
        assert_eq!(both(theirs(NONE, M)), [Move; 2]);
    }
    #[test]
    fn ctrl_copies() {
        assert_eq!(both(ours(CTRL)), [Copy; 2]);
        for ways in [C | M, C, M] {
            assert_eq!(both(theirs(CTRL, ways)), [Copy; 2], "{ways:?}");
        }
    }
    #[test]
    fn shift_moves() {
        assert_eq!(both(ours(SHIFT)), [Move; 2]);
        assert_eq!(both(theirs(SHIFT, C | M)), [Move; 2]);
        assert_eq!(both(theirs(SHIFT, C)), [Copy; 2], "it may not be moved");
    }
    #[test]
    fn alt_links() {
        for keys in [ALT, CTRL | SHIFT] {
            assert_eq!(both(ours(keys)), [Link; 2]);
            assert_eq!(both(theirs(keys, C | M)), [Link; 2]);
        }
    }
    #[test]
    fn the_right_button_asks() {
        for keys in [NONE, CTRL, SHIFT, ALT] {
            assert_eq!(both(Facts { right: true, ..ours(keys) }), [Ask; 2]);
        }
    }
    /// There the system looks at the keys and names the way.
    #[test]
    fn on_wayland_the_system_chooses() {
        let wayland = |f: Facts, ways, told| Facts { wayland: true, ways, told, ..f };
        let (our, their) = (ours(NONE), theirs(NONE, C));
        assert_eq!(both(wayland(our, M, M)), [Move, Copy], "no key");
        assert_eq!(both(wayland(our, C, C)), [Move, Copy], "no key, and the last place was on another disk");
        assert_eq!(both(wayland(our, C, M)), [Copy; 2], "Ctrl");
        assert_eq!(both(wayland(our, M, C)), [Move, Copy], "late news of the last place take nothing away from another disk");
        assert_eq!(both(wayland(their, C, C)), [Copy; 2], "no key, or Ctrl");
        assert_eq!(both(wayland(their, M, C)), [Move; 2], "Shift, or nothing else is offered");
        assert_eq!(both(wayland(their, C | M, C)), [Ask; 2], "Alt");
    }
    #[test]
    fn another_disk_is_far() {
        let near = |from: &[&str], to: &str| glib::MainContext::new().block_on(one_disk(from.iter().map(PathBuf::from).collect(), to.into()));
        assert!(near(&["/usr/bin", "/usr/lib"], "/usr"));
        assert!(!near(&["/proc/self"], "/usr"));
        assert!(!near(&["/usr/bin", "/proc/self"], "/usr"), "one of them is elsewhere");
        assert!(!near(&["/usr/bin"], "/usr/no such folder"));
        assert!(!near(&["/usr/no such file"], "/usr"));
    }
    #[test]
    fn nothing_is_put_into_itself() {
        let n = |from: &[&str], to: &str, cut| useful(&from.iter().map(PathBuf::from).collect::<Vec<_>>(), Path::new(to), cut).len();
        assert_eq!(n(&["/a/b"], "/a/b/c", false), 0);
        assert_eq!(n(&["/a/b"], "/a/b", false), 0);
        assert_eq!(n(&["/a/b"], "/a", true), 0, "it is there already");
        assert_eq!(n(&["/a/b"], "/a", false), 1, "a second one");
        assert_eq!(n(&["/a/b"], "/a/bc", true), 1);
        assert_eq!(n(&["/a/b", "/c/d"], "/a", true), 1, "the other one goes");
    }
    #[test]
    fn files_of_other_programs_are_welcome() {
        for kind in ["text/uri-list", "application/vnd.portal.filetransfer"] {
            assert!(kinds().build().match_(&gdk::ContentFormats::new(&[kind])), "{kind}");
        }
        assert!(!kinds().build().match_(&gdk::ContentFormats::new(&["text/plain"])));
    }
}
