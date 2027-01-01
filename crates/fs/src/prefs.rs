//! How each folder is shown, and the settings of the file manager. Kept with `kit::store`.
use crate::listing::{GroupBy, Order, SortBy};
use crate::{places, Entry, Location};
use serde::{Deserialize, Serialize};
use smooth_kit::gio::{self, prelude::*};
use smooth_kit::{glib, store, task};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum View {
    /// Rows with columns.
    Details,
    /// Small icons in columns that go on to the right.
    List,
    /// Pictures with the name below, `zoom` wide.
    #[default]
    Icons,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub view: View,
    pub order: Order,
    pub group: GroupBy,
    /// The side of a picture in `Icons`: 48 to 256.
    pub zoom: u16,
    /// The columns of `Details` from left to right with their widths, and without those that are hidden.
    pub columns: Vec<(SortBy, i32)>,
}
impl Default for Look {
    fn default() -> Look {
        Look { view: View::default(), order: Order::default(), group: GroupBy::None, zoom: 96, columns: vec![(SortBy::Name, 360), (SortBy::Modified, 150), (SortBy::Type, 140), (SortBy::Size, 90)] }
    }
}

/// What is remembered of one folder: what somebody has picked there, and how often it was opened.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Folder {
    #[serde(skip_serializing_if = "Option::is_none")]
    view: Option<(View, u16)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    order: Option<Order>,
    #[serde(skip_serializing_if = "Option::is_none")]
    group: Option<GroupBy>,
    score: f32,
    /// Of the last visit, in days since 1970.
    day: u32,
}
impl Folder {
    /// A visit counts half after a month.
    fn score_on(&self, today: u32) -> f32 {
        self.score * 0.5f32.powf(today.saturating_sub(self.day) as f32 / 30.0)
    }
    fn picked(&self) -> bool {
        self.view.is_some() || self.order.is_some() || self.group.is_some()
    }
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// What was picked for all folders.
    everywhere: Folder,
    /// By the kind of place: a folder, `trash`, `recent` or `search`.
    columns: BTreeMap<String, Vec<(SortBy, i32)>>,
    folders: BTreeMap<String, Folder>,
}
/// Folders nobody has picked anything for, and those with something: the least used ones are forgotten.
const LIMIT: usize = 400;
const PICKED_LIMIT: usize = 5000;
const FILE: &str = "files-folders.toml";
const SETTINGS_FILE: &str = "files.toml";

/// What a place is remembered by.
fn key(at: &Location) -> String {
    match at {
        Location::Search(_) => "search:".into(),
        Location::Folder(p) => p.to_string_lossy().into_owned(),
        at => at.address(),
    }
}
fn kind(at: &Location) -> &'static str {
    match at {
        Location::Trash => "trash",
        Location::Recent => "recent",
        Location::Search(_) => "search",
        _ => "folder",
    }
}
/// How a place is shown that nobody has changed.
fn usual(at: &Location) -> Look {
    use SortBy as S;
    let look = Look { view: View::Details, ..Look::default() };
    let down = |by| Order { by, down: true, ..Order::default() };
    match at {
        Location::Trash => Look { order: down(S::Deleted), columns: vec![(S::Name, 300), (S::Place, 240), (S::Deleted, 150), (S::Type, 140), (S::Size, 90)], ..look },
        Location::Recent => {
            Look { order: Order { folders_first: false, ..down(S::Modified) }, columns: vec![(S::Name, 300), (S::Place, 240), (S::Modified, 150), (S::Type, 140), (S::Size, 90)], ..look }
        }
        Location::Search(_) => Look { columns: vec![(S::Name, 300), (S::Place, 240), (S::Modified, 150), (S::Type, 140), (S::Size, 90)], ..look },
        Location::Folder(p) if places::is_downloads(p) => Look { order: down(S::Modified), ..look },
        Location::Folder(p) if pictures(p) => Look { view: View::Icons, ..look },
        _ => look,
    }
}
/// The folders of pictures and films, and everything in them.
fn pictures(p: &Path) -> bool {
    use glib::UserDirectory as D;
    [D::Pictures, D::Videos].into_iter().filter_map(glib::user_special_dir).any(|d| d != glib::home_dir() && p.starts_with(d))
}

impl Kept {
    fn look(&self, at: &Location, usual: Look) -> Look {
        let own = self.folders.get(&key(at));
        let all = Some(&self.everywhere).filter(|_| kind(at) == "folder");
        // What was picked for a folder is also for those in it, but what was picked for a whole drive is not.
        let above = || at.folder()?.ancestors().skip(1).filter(|d| d.parent().is_some()).find_map(|d| self.folders.get(&*d.to_string_lossy())?.view);
        let (view, zoom) = own.and_then(|f| f.view).or_else(above).or_else(|| all?.view).unwrap_or((usual.view, usual.zoom));
        Look {
            view,
            zoom: zoom.clamp(48, 256),
            order: own.and_then(|f| f.order).or_else(|| all?.order).unwrap_or(usual.order),
            group: own.and_then(|f| f.group).or_else(|| all?.group).unwrap_or(usual.group),
            columns: self.columns.get(kind(at)).filter(|c| !c.is_empty()).cloned().unwrap_or(usual.columns),
        }
    }
    /// Keeps only what is another one than before, so that the rest still follows the folders above.
    fn set(&mut self, at: &Location, was: &Look, look: &Look, today: u32) {
        if look.columns != was.columns {
            self.columns.insert(kind(at).into(), look.columns.clone());
        }
        let (view, order, group) = ((look.view, look.zoom) != (was.view, was.zoom), look.order != was.order, look.group != was.group);
        if view || order || group {
            let f = self.folders.entry(key(at)).or_insert_with(|| Folder { day: today, ..Folder::default() });
            f.view = if view { Some((look.view, look.zoom)) } else { f.view };
            f.order = if order { Some(look.order) } else { f.order };
            f.group = if group { Some(look.group) } else { f.group };
            self.prune(today);
        }
    }
    fn set_everywhere(&mut self, look: &Look) {
        // Only the trash knows when something was deleted. Folders would be in an order that no title shows.
        let order = Some(look.order).filter(|o| o.by != SortBy::Deleted);
        self.everywhere = Folder { view: Some((look.view, look.zoom)), order, group: Some(look.group), ..Folder::default() };
        // The trash and its like keep what they have.
        for (_, f) in self.folders.iter_mut().filter(|(k, _)| !k.ends_with(':')) {
            (f.view, f.order, f.group) = (None, None, None);
        }
        self.folders.retain(|_, f| f.picked() || f.score > 0.0);
    }
    fn set_order_everywhere(&mut self, order: Order) {
        self.everywhere.order = Some(order);
        self.folders.iter_mut().filter(|(k, _)| !k.ends_with(':')).for_each(|(_, f)| f.order = None);
        self.folders.retain(|_, f| f.picked() || f.score > 0.0);
    }
    fn visit(&mut self, path: &str, today: u32) {
        let f = self.folders.entry(path.into()).or_default();
        (f.score, f.day) = (f.score_on(today) + 1.0, today);
        self.prune(today);
    }
    fn prune(&mut self, today: u32) {
        for (picked, limit) in [(false, LIMIT), (true, PICKED_LIMIT)] {
            let mut some: Vec<(f32, u32, String)> = self.folders.iter().filter(|(_, f)| f.picked() == picked).map(|(k, f)| (f.score_on(today), f.day, k.clone())).collect();
            if some.len() > limit {
                // A few more than needed, so that this is not done for each visit.
                some.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                let gone = some.len() - limit + limit / 20;
                some.into_iter().take(gone).for_each(|(.., k)| _ = self.folders.remove(&k));
            }
        }
    }
    fn frequent(&self, today: u32) -> Vec<(&String, f32)> {
        let mut all: Vec<_> = self.folders.iter().map(|(k, f)| (k, f.score_on(today))).filter(|(k, s)| *s >= 0.5 && k.starts_with('/')).collect();
        all.sort_by(|a, b| b.1.total_cmp(&a.1));
        all
    }
}

type Heard<T> = RefCell<Vec<Rc<T>>>;
thread_local! {
    static KEPT: RefCell<Option<Kept>> = const { RefCell::new(None) };
    /// What has to be written: the folders, the settings.
    static UNSAVED: Cell<(bool, bool)> = const { Cell::new((false, false)) };
    static SETTINGS: RefCell<Option<Settings>> = const { RefCell::new(None) };
    static ON_LOOK: Heard<dyn Fn()> = const { RefCell::new(vec![]) };
    static ON_CHANGE: Heard<dyn Fn(&Settings)> = const { RefCell::new(vec![]) };
}
fn kept<R>(f: impl FnOnce(&mut Kept) -> R) -> R {
    KEPT.with_borrow_mut(|k| f(k.get_or_insert_with(|| store::load(FILE))))
}
fn today() -> u32 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| (d.as_secs() / 86400) as u32)
}

/// How a place was shown the last time, or how places like it are. Main thread, as is everything here.
pub fn look(at: &Location) -> Look {
    kept(|k| k.look(at, usual(at)))
}
/// The same once the first files are known: a folder full of pictures opens as icons if nobody has said otherwise.
pub fn look_with(at: &Location, first: &[Entry]) -> Look {
    let media = |e: &&Entry| e.mime.starts_with("image/") || e.mime.starts_with("video/");
    let files = first.iter().filter(|e| !e.folder).count();
    let most = files > 3 && first.iter().filter(media).count() * 4 >= files * 3;
    let mut usual = usual(at);
    if most && matches!(at, Location::Folder(_) | Location::Uri(_)) && !at.folder().is_some_and(places::is_downloads) {
        usual.view = View::Icons;
    }
    kept(|k| k.look(at, usual))
}
/// `look` is how the place is shown from now on. Only what somebody changed is kept for it.
pub fn set_look(at: &Location, look: &Look) {
    let was = self::look(at);
    if was != *look {
        kept(|k| k.set(at, &was, look, today()));
        look_changed();
    }
}
/// "Apply to all folders": what was picked for single folders goes.
pub fn set_look_everywhere(look: &Look) {
    kept(|k| k.set_everywhere(look));
    look_changed();
}
/// "Use this order in all folders": the one picked for a single folder goes, its view stays.
pub fn set_order_everywhere(order: Order) {
    kept(|k| k.set_order_everywhere(order));
    look_changed();
}
fn look_changed() {
    save_soon(true, false);
    ON_LOOK.with_borrow(Clone::clone).iter().for_each(|f| f());
}
/// Some place is shown in another way now. Windows that show one ask `look` again.
pub fn on_look(f: impl Fn() + 'static) {
    ON_LOOK.with_borrow_mut(|l| l.push(Rc::new(f)));
}

/// Somebody has opened this folder. Written down a moment later, without waiting for the disk.
pub(crate) fn visited(path: &Path) {
    let Some(path) = path.to_str() else { return };
    kept(|k| k.visit(path, today()));
    save_soon(true, false);
}
/// Zooming and dragging an edge change something many times in a second, and the disk can be slow.
fn save_soon(folders: bool, settings: bool) {
    let was = UNSAVED.get();
    UNSAVED.set((was.0 | folders, was.1 | settings));
    if was != (false, false) {
        return;
    }
    thread_local!(static AT_END: Cell<bool> = const { Cell::new(false) });
    if let Some(app) = gio::Application::default().filter(|_| !AT_END.replace(true)) {
        app.connect_shutdown(|_| save_now(|work| work()));
    }
    glib::timeout_add_local_once(Duration::from_millis(300), || save_now(|work| drop(task::background(work))));
}
fn save_now(on: impl FnOnce(Box<dyn FnOnce() + Send>)) {
    let (folders, settings) = UNSAVED.take();
    let folders = folders.then(|| kept(|k| k.clone()));
    let settings = settings.then(self::settings);
    if folders.is_none() && settings.is_none() {
        return;
    }
    // One after the other, and an old state never after a new one.
    static ONE: std::sync::Mutex<u64> = std::sync::Mutex::new(0);
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    on(Box::new(move || {
        let mut last = ONE.lock().unwrap_or_else(|e| e.into_inner());
        if *last < n {
            *last = n;
            folders.iter().for_each(|f| store::save(FILE, f));
            settings.iter().for_each(|s| store::save(SETTINGS_FILE, s));
        }
    }));
}
pub(crate) fn frequent(n: usize) -> Vec<PathBuf> {
    let all: Vec<PathBuf> = kept(|k| k.frequent(today()).into_iter().map(|(p, _)| p.into()).collect());
    let home = glib::home_dir();
    // Only a drive that is awake is asked whether the folder is still there. One that is not plugged in is no mount, so its
    // folders count as gone.
    all.into_iter().filter(|p| *p != home && p.parent().is_some() && (crate::drives::may_be_slow(p) || p.is_dir())).take(n).collect()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub hidden: bool,
    pub endings: bool,
    /// Letters typed in a folder leave only the names with them. Otherwise they go to the next name that begins with them.
    pub typing_filters: bool,
    pub single_click: bool,
    pub ask_before_trash: bool,
    /// Archives open in the usual app for them, not like folders.
    pub archives_outside: bool,
    /// What other programs ask for comes in a tab of the window that is there.
    pub one_window: bool,
    pub compact: bool,
    pub side_pane: bool,
    pub side_width: i32,
    pub details_pane: bool,
    pub details_width: i32,
    /// Sizes of folders in the list.
    pub folder_sizes: bool,
    pub thumbnails: bool,
    /// The bigger picture beside the pointer.
    pub hover: bool,
    /// Open the tabs of the last time.
    pub restore_tabs: bool,
    pub look_by: LookBy,
}
/// How the space bar shows a file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LookBy {
    /// A tap leaves it open, and held it is there for as long as the key is down.
    #[default]
    Both,
    Hold,
    Tap,
}
impl Default for Settings {
    fn default() -> Settings {
        Settings {
            hidden: false,
            endings: true,
            typing_filters: false,
            single_click: false,
            ask_before_trash: false,
            archives_outside: false,
            one_window: true,
            compact: false,
            side_pane: true,
            side_width: 230,
            details_pane: false,
            details_width: 260,
            folder_sizes: false,
            thumbnails: true,
            hover: true,
            restore_tabs: false,
            look_by: LookBy::Both,
        }
    }
}
pub fn settings() -> Settings {
    SETTINGS.with_borrow_mut(|s| s.get_or_insert_with(|| store::load(SETTINGS_FILE)).clone())
}
/// Changes, keeps and tells everybody who listens.
pub fn change(f: impl FnOnce(&mut Settings)) {
    let was = settings();
    let mut s = was.clone();
    f(&mut s);
    if s == was {
        return;
    }
    SETTINGS.set(Some(s.clone()));
    save_soon(false, true);
    ON_CHANGE.with_borrow(Clone::clone).iter().for_each(|f| f(&s));
}
pub fn on_change(f: impl Fn(&Settings) + 'static) {
    ON_CHANGE.with_borrow_mut(|l| l.push(Rc::new(f)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(p: &str) -> Location {
        Location::Folder(p.into())
    }
    fn icons(zoom: u16) -> Look {
        Look { view: View::Icons, zoom, ..plain() }
    }
    fn plain() -> Look {
        Look { view: View::Details, ..Look::default() }
    }
    #[test]
    fn a_folder_without_a_view_takes_the_one_of_the_nearest_folder_above() {
        let mut k = Kept::default();
        for (p, l) in [("/home/user/Pictures", icons(128)), ("/home/user/Pictures/Scans", Look { view: View::List, ..plain() }), ("/", icons(256))] {
            let was = k.look(&at(p), plain());
            k.set(&at(p), &was, &l, 1);
        }
        let view = |p: &str| Some(k.look(&at(p), plain())).map(|l| (l.view, l.zoom)).unwrap();
        assert_eq!(view("/home/user/Pictures/2026/May"), (View::Icons, 128));
        assert_eq!(view("/home/user/Pictures/Scans/Bills").0, View::List);
        assert_eq!(view("/home/user/Pictures2").0, View::Details, "and what was picked for a whole drive is not passed on");
        assert_eq!(view("/"), (View::Icons, 256));
    }
    #[test]
    fn only_what_was_changed_is_kept() {
        let mut k = Kept::default();
        let down = Order { by: SortBy::Size, down: true, ..Order::default() };
        k.set(&at("/a"), &plain(), &Look { order: down, ..plain() }, 1);
        assert_eq!((k.folders["/a"].order, k.folders["/a"].view), (Some(down), None));
        k.set_everywhere(&Look { group: GroupBy::Type, ..icons(64) });
        let l = k.look(&at("/a"), plain());
        assert_eq!((l.view, l.zoom, l.group, l.order), (View::Icons, 64, GroupBy::Type, Order::default()), "one for all replaces those for single folders");
        assert_eq!(k.look(&Location::Trash, usual(&Location::Trash)).order.by, SortBy::Deleted, "but the trash stays as it is");
        let wide = Look { columns: vec![(SortBy::Name, 500)], ..k.look(&at("/a"), plain()) };
        k.set(&at("/a"), &k.look(&at("/a"), plain()), &wide, 1);
        assert_eq!(k.look(&at("/b"), plain()).columns, [(SortBy::Name, 500)], "widths are for all folders");
        assert_ne!(k.look(&Location::Recent, usual(&Location::Recent)).columns, [(SortBy::Name, 500)]);
    }
    #[test]
    fn one_order_for_all_leaves_the_views_alone() {
        let mut k = Kept::default();
        let by = |by| Order { by, ..Order::default() };
        k.set(&at("/a"), &plain(), &Look { order: by(SortBy::Type), ..icons(64) }, 1);
        k.set(&Location::Trash, &plain(), &Look { order: by(SortBy::Type), ..plain() }, 1);
        k.set_order_everywhere(by(SortBy::Size));
        let l = k.look(&at("/a"), plain());
        assert_eq!((l.order.by, l.view, l.zoom), (SortBy::Size, View::Icons, 64));
        assert_eq!(k.look(&at("/b"), plain()).order.by, SortBy::Size);
        assert_eq!(k.look(&Location::Trash, usual(&Location::Trash)).order.by, SortBy::Type, "the trash keeps its own");
    }
    #[test]
    fn rarely_used_folders_are_forgotten_but_not_what_was_picked() {
        let mut k = Kept::default();
        k.set(&at("/picked"), &plain(), &icons(96), 0);
        (0..9).for_each(|_| k.visit("/often", 0));
        (0..LIMIT + 5).for_each(|i| k.visit(&format!("/{i}"), 1));
        assert!(k.folders.len() <= LIMIT + 1 && k.folders.contains_key("/picked") && k.folders.contains_key("/often") && !k.folders.contains_key("/0"));
        assert!(k.folders.contains_key(&format!("/{}", LIMIT + 4)), "the one just opened stays");
        assert_eq!(k.frequent(1)[0].0, "/often");
    }
    #[test]
    fn old_visits_count_less() {
        let mut k = Kept::default();
        (0..4).for_each(|_| k.visit("/old", 0));
        (0..3).for_each(|_| k.visit("/new", 60));
        assert_eq!(k.frequent(60), [(&"/new".to_string(), 3.0), (&"/old".to_string(), 1.0)]);
    }
    #[test]
    fn the_order_of_the_trash_is_none_for_folders() {
        let (trash, dir) = (usual(&Location::Trash), Location::Folder("/srv/x".into()));
        let mut k = Kept::default();
        k.set_everywhere(&Look { view: View::List, ..trash });
        let look = k.look(&dir, usual(&dir));
        assert_eq!((look.view, look.order), (View::List, Order::default()), "no folder knows when its files were deleted");
    }
}
