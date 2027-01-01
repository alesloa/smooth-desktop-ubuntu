//! The side pane: the folders everybody has, and those somebody pinned. The pins are the bookmarks all GTK programs share.
use crate::entry::is_address;
use crate::Location;
use serde::{Deserialize, Serialize};
use smooth_kit::gio::{self, prelude::*};
use smooth_kit::{glib, store, t};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub name: String,
    pub sign: &'static str,
    pub at: Location,
    /// Somebody put it there and can take it away.
    pub own: bool,
}

/// A folder of the user that has a name in every language.
struct Known {
    path: PathBuf,
    name: &'static str,
    sign: &'static str,
    /// In the icon theme.
    icon: &'static str,
}
fn known() -> Vec<Known> {
    use glib::UserDirectory as D;
    let home = glib::home_dir();
    [
        (D::Desktop, t!("Рабочий стол", "Desktop", ar: "سطح المكتب", ja: "デスクトップ", pt: "Área de Trabalho", zh: "桌面", es: "Escritorio", fr: "Bureau", tr: "Masaüstü", tw: "桌面", ko: "바탕 화면", uk: "Робочий стіл", de: "Desktop", pl: "Pulpit"), "desktop", "user-desktop"),
        (D::Downloads, t!("Загрузки", "Downloads", ar: "التنزيلات", ja: "ダウンロード", pt: "Downloads", zh: "下载", es: "Descargas", fr: "Téléchargements", tr: "İndirilenler", tw: "下載", ko: "다운로드", uk: "Завантаження", de: "Downloads", pl: "Pobrane"), "arrow_download", "folder-download"),
        (D::Documents, t!("Документы", "Documents", ar: "المستندات", ja: "ドキュメント", pt: "Documentos", zh: "文档", es: "Documentos", de: "Dokumente", tr: "Belgeler", tw: "文件", ko: "문서", uk: "Документи", pl: "Dokumenty"), "document", "folder-documents"),
        (D::Pictures, t!("Изображения", "Pictures", ar: "الصور", ja: "ピクチャ", pt: "Imagens", zh: "图片", es: "Imágenes", de: "Bilder", fr: "Images", tr: "Resimler", tw: "圖片", ko: "사진", uk: "Зображення", pl: "Obrazy"), "image", "folder-pictures"),
        (D::Music, t!("Музыка", "Music", ar: "الموسيقى", ja: "ミュージック", pt: "Música", zh: "音乐", es: "Música", de: "Musik", fr: "Musique", tr: "Müzik", tw: "音樂", ko: "음악", uk: "Музика", pl: "Muzyka"), "music_note_2", "folder-music"),
        (D::Videos, t!("Видео", "Videos", ar: "مقاطع الفيديو", ja: "ビデオ", pt: "Vídeos", zh: "视频", es: "Vídeos", fr: "Vidéos", tr: "Videolar", tw: "影片", ko: "동영상", uk: "Відео", de: "Videos", pl: "Wideo"), "video", "folder-videos"),
    ]
    .into_iter()
    // One that is turned off in `user-dirs.dirs` is the home folder itself.
    .filter_map(|(d, name, sign, icon)| glib::user_special_dir(d).filter(|p| *p != home).map(|path| Known { path, name, sign, icon }))
    .collect()
}
/// The name of one of the folders everybody has, in the language of the user: `Downloads`.
pub fn known_name(path: &Path) -> Option<&'static str> {
    known().into_iter().find(|k| k.path == path).map(|k| k.name)
}
/// Its icon in the theme, also for the home folder, templates and the public folder.
pub(crate) fn known_icon(path: &Path) -> Option<&'static str> {
    use glib::UserDirectory as D;
    if path == glib::home_dir() {
        return Some("user-home");
    }
    let more = [(D::Templates, "folder-templates"), (D::PublicShare, "folder-publicshare")];
    known().into_iter().find(|k| k.path == path).map(|k| k.icon).or_else(|| more.into_iter().find(|(d, _)| glib::user_special_dir(*d).as_deref() == Some(path)).map(|m| m.1))
}
pub(crate) fn is_downloads(path: &Path) -> bool {
    glib::user_special_dir(glib::UserDirectory::Downloads).as_deref() == Some(path)
}

/// One line of the bookmarks: an address, and a name if somebody gave it one.
#[derive(Clone, Debug, PartialEq)]
struct Mark {
    uri: String,
    name: Option<String>,
}
impl Mark {
    fn at(&self) -> Option<Location> {
        if self.uri.starts_with("file:") {
            return glib::filename_from_uri(&self.uri).ok().map(|(p, _)| Location::Folder(p));
        }
        is_address(&self.uri).then(|| Location::Uri(self.uri.clone()))
    }
    fn of(path: &Path) -> Option<Mark> {
        let uri = match path.to_str().filter(|p| is_address(p)) {
            Some(a) => a.to_string(),
            None => glib::filename_to_uri(path, None).ok()?.into(),
        };
        Some(Mark { uri, name: None })
    }
    fn is(&self, path: &Path) -> bool {
        match self.at() {
            Some(Location::Folder(p)) => p == path,
            Some(Location::Uri(u)) => Some(u.trim_end_matches('/')) == path.to_str().map(|p| p.trim_end_matches('/')),
            _ => false,
        }
    }
}
fn parse(text: &str) -> Vec<Mark> {
    text.lines().map(str::trim).filter(|l| !l.is_empty()).map(|l| l.split_once(' ').map_or((l, None), |(u, n)| (u, Some(n.to_string())))).map(|(u, name)| Mark { uri: u.into(), name }).collect()
}
fn format(all: &[Mark]) -> String {
    all.iter().map(|m| m.name.as_ref().map_or_else(|| format!("{}\n", m.uri), |n| format!("{} {n}\n", m.uri))).collect()
}

/// The file Nautilus and the file dialogs of GTK have as well. A test reads that one, and writes one of its own.
fn file() -> PathBuf {
    let shared = glib::user_config_dir().join("gtk-3.0/bookmarks");
    if std::env::var_os("SMOOTH_HOME").is_none() {
        return std::fs::canonicalize(&shared).unwrap_or(shared);
    }
    let own = store::root().join("bookmarks");
    if !own.exists() {
        let _ = std::fs::create_dir_all(store::root());
        let _ = std::fs::write(&own, std::fs::read(shared).unwrap_or_default());
    }
    own
}
fn marks() -> Vec<Mark> {
    std::fs::read_to_string(file()).map(|t| parse(&t)).unwrap_or_default()
}
/// A new file in the place of the old one, so that nobody reads half of it.
fn write(all: &[Mark]) {
    let f = file();
    let new = f.with_file_name(format!("bookmarks.{}.new", std::process::id()));
    let _ = f.parent().map(std::fs::create_dir_all);
    if let Err(e) = std::fs::write(&new, format(all)).and_then(|_| std::fs::rename(&new, &f)) {
        let _ = std::fs::remove_file(&new);
        eprintln!("cannot keep the pinned folders: {e}");
    }
}

/// The known folders somebody took away: they are no bookmarks, and would come back otherwise.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Away {
    folders: Vec<PathBuf>,
}
const AWAY: &str = "files-places.toml";

/// What is pinned, in order: known folders nobody has moved or taken away, then the bookmarks.
fn pins(marks: &[Mark], known: &[Known], away: &[PathBuf]) -> Vec<Mark> {
    let more = known.iter().filter(|k| !away.contains(&k.path) && !marks.iter().any(|m| m.is(&k.path)));
    more.filter_map(|k| Mark::of(&k.path)).chain(marks.iter().cloned()).collect()
}
fn place(m: &Mark, known: &[Known]) -> Option<Place> {
    let at = m.at()?;
    let k = at.folder().and_then(|p| known.iter().find(|k| k.path == p));
    let name = m.name.clone().or_else(|| k.map(|k| k.name.into())).unwrap_or_else(|| match &at {
        Location::Folder(p) if *p == glib::home_dir() => home_name().into(),
        Location::Uri(u) => glib::uri_unescape_string(u.trim_end_matches('/').rsplit('/').next().unwrap_or(u), None::<&str>).map_or_else(|| u.clone(), Into::into),
        at => at.title(),
    });
    Some(Place { name, sign: k.map_or(at.sign(), |k| k.sign), at, own: true })
}
pub fn home_name() -> &'static str {
    t!("Домашняя папка", "Home folder", de: "Persönlicher Ordner", es: "Carpeta personal", fr: "Dossier personnel", pl: "Katalog domowy", it: "Cartella Home", pt: "Pasta pessoal", uk: "Домашня тека", tr: "Ev klasörü", ja: "ホームフォルダー", zh: "主文件夹")
}
/// From top to bottom. Main thread, as is everything here.
pub fn all() -> Vec<Place> {
    let fixed = |at: Location| Place { name: at.title(), sign: at.sign(), at, own: false };
    let known = known();
    let mut all = vec![fixed(Location::Home)];
    // Who does not want such a list has turned it off for all programs.
    use smooth_kit::gtk;
    if !gtk::is_initialized() || gtk::Settings::default().is_none_or(|s| s.is_gtk_recent_files_enabled()) {
        all.push(fixed(Location::Recent));
    }
    all.extend(pins(&marks(), &known, &store::load::<Away>(AWAY).folders).iter().filter_map(|m| place(m, &known)));
    all.extend([Location::Trash, Location::Computer].map(fixed));
    all
}

/// Puts a folder there, before the one at `index` of `all` or at the end. One that is there already moves.
pub fn pin(path: &Path, index: Option<usize>) {
    let before = index.and_then(|i| all().into_iter().skip(i).find(|p| p.own)).map(|p| match p.at {
        Location::Uri(u) => u.into(),
        at => at.folder().map(Path::to_path_buf).unwrap_or_default(),
    });
    let mut away: Away = store::load(AWAY);
    if away.folders.iter().any(|f| f == path) {
        away.folders.retain(|f| f != path);
        store::save(AWAY, &away);
    }
    write(&put(marks(), path, index.is_some(), before.as_deref()));
    tell();
}
/// `move_it`: one that is there goes to the new place, otherwise it stays.
fn put(mut all: Vec<Mark>, path: &Path, move_it: bool, before: Option<&Path>) -> Vec<Mark> {
    let was = all.iter().position(|m| m.is(path));
    if before == Some(path) || (was.is_some() && !move_it) {
        return all;
    }
    let Some(mark) = was.map(|i| all.remove(i)).or_else(|| Mark::of(path)) else { return all };
    // Known folders that are no bookmarks stand before all bookmarks.
    let at = before.map_or(all.len(), |b| all.iter().position(|m| m.is(b)).unwrap_or(0));
    all.insert(at, mark);
    all
}
pub fn unpin(path: &Path) {
    if known().iter().any(|k| k.path == path) {
        let mut away: Away = store::load(AWAY);
        if !away.folders.iter().any(|f| f == path) {
            away.folders.push(path.into());
            store::save(AWAY, &away);
        }
    }
    let mut all = marks();
    let n = all.len();
    all.retain(|m| !m.is(path));
    if all.len() != n {
        write(&all);
    }
    tell();
}
pub fn is_pinned(path: &Path) -> bool {
    pins(&marks(), &known(), &store::load::<Away>(AWAY).folders).iter().any(|m| m.is(path))
}

type Listener = Rc<dyn Fn()>;
thread_local! {
    static LISTENERS: RefCell<Vec<Listener>> = const { RefCell::new(vec![]) };
    static MONITOR: RefCell<Option<gio::FileMonitor>> = const { RefCell::new(None) };
}
fn tell() {
    LISTENERS.with_borrow(Clone::clone).iter().for_each(|f| f());
}
/// Also when another program changes the bookmarks.
pub fn on_change(f: impl Fn() + 'static) {
    LISTENERS.with_borrow_mut(|l| l.push(Rc::new(f)));
    MONITOR.with_borrow_mut(|m| {
        if m.is_none() {
            *m = gio::File::for_path(file()).monitor_file(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE).ok();
            if let Some(m) = m {
                m.connect_changed(|_, _, _, e| {
                    if !matches!(e, gio::FileMonitorEvent::AttributeChanged | gio::FileMonitorEvent::Changed) {
                        tell()
                    }
                });
            }
        }
    });
}
/// Somebody opened this folder. Often used ones are on the start page.
pub fn used(path: &Path) {
    crate::prefs::visited(path);
}
/// The folders opened most, the first one most often.
pub fn frequent(n: usize) -> Vec<PathBuf> {
    crate::prefs::frequent(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known() -> Vec<Known> {
        ["Desktop", "Music"].map(|n| Known { path: Path::new("/home/user").join(n), name: "known", sign: "folder", icon: "" }).into()
    }
    const TEXT: &str = "file:///home/user/Music\nfile:///home/user/My%20work Work\nsmb://nas/photos\n";

    #[test]
    fn bookmarks_keep_their_names_and_order() {
        let all = parse(TEXT);
        assert_eq!(format(&all), TEXT);
        let names = |away: &[PathBuf]| pins(&all, &known(), away).iter().filter_map(|m| place(m, &known())).map(|p| p.name).collect::<Vec<_>>();
        assert_eq!(names(&[]), ["known", "known", "Work", "photos"]);
        assert_eq!(names(&["/home/user/Desktop".into()]), ["known", "Work", "photos"]);
        assert_eq!(place(&all[2], &[]).unwrap().at, Location::Uri("smb://nas/photos".into()));
    }
    #[test]
    fn pins_go_where_they_are_dropped() {
        let order = |v: Vec<Mark>| v.into_iter().map(|m| m.uri.rsplit('/').next().unwrap().to_string()).collect::<Vec<_>>();
        let put = |p: &str, move_it, before: Option<&str>| order(put(parse(TEXT), Path::new(p), move_it, before.map(Path::new)));
        assert_eq!(put("/a/new one", false, None), ["Music", "My%20work", "photos", "new%20one"]);
        assert_eq!(put("/new", true, Some("/home/user/My work")), ["Music", "new", "My%20work", "photos"]);
        assert_eq!(put("smb://nas/photos", true, Some("/home/user/Music")), ["photos", "Music", "My%20work"]);
        assert_eq!(put("/home/user/Music", true, None), ["My%20work", "photos", "Music"]);
        assert_eq!(put("/home/user/Music", false, None), ["Music", "My%20work", "photos"], "pinning it again changes nothing");
        assert_eq!(put("/home/user/Music", true, Some("/home/user/Music")), ["Music", "My%20work", "photos"]);
        assert_eq!(put("/new", true, Some("/home/user/Desktop")), ["new", "Music", "My%20work", "photos"]);
    }
}
