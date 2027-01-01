//! A place the window can show. Most are folders.
use crate::search::Query;
use smooth_kit::{glib, t};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub enum Location {
    /// The start page: often used folders and recent files.
    Home,
    /// All drives.
    Computer,
    Folder(PathBuf),
    Trash,
    Recent,
    /// Inside an archive. `inside` has `/` between folders and none at the ends; empty is the top.
    Archive { file: PathBuf, inside: String },
    Search(Box<Query>),
    /// A place that is not mounted yet, such as `smb://nas/photos` or `network:///`.
    Uri(String),
}

impl Location {
    /// What somebody typed or another program gave: a path, one that begins with `~`, one relative to `base`, `file://` and
    /// other addresses, or what `address` gives back.
    pub fn parse(text: &str, base: &Path) -> Option<Location> {
        let text = text.trim();
        match text {
            "" => return None,
            "home:" => return Some(Location::Home),
            "computer:" | "computer:///" => return Some(Location::Computer),
            "trash:" | "trash:///" => return Some(Location::Trash),
            "recent:" | "recent:///" => return Some(Location::Recent),
            _ => {}
        }
        if text.starts_with("file:") {
            return glib::filename_from_uri(text).ok().map(|(p, _)| Location::Folder(p));
        }
        if text.contains("://") {
            return Some(Location::Uri(text.into()));
        }
        let path = match text.strip_prefix('~') {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => glib::home_dir().join(rest.trim_start_matches('/')),
            _ => base.join(text),
        };
        Some(Location::Folder(path))
    }
    /// What stands in the address bar when it is edited.
    pub fn address(&self) -> String {
        match self {
            Location::Home => "home:".into(),
            Location::Computer => "computer:".into(),
            Location::Trash => "trash:".into(),
            Location::Recent => "recent:".into(),
            Location::Folder(p) => p.to_string_lossy().into_owned(),
            Location::Archive { file, inside } => file.join(inside).to_string_lossy().into_owned(),
            Location::Search(q) => q.text.clone(),
            Location::Uri(u) => u.clone(),
        }
    }
    /// For the tab and the title of the window.
    pub fn title(&self) -> String {
        let name = |p: &Path| p.file_name().map_or_else(|| "/".into(), |n| n.to_string_lossy().into_owned());
        match self {
            Location::Home => t!("Главная", "Home", de: "Start", es: "Inicio", fr: "Accueil", pl: "Start", ja: "ホーム", zh: "主页").into(),
            Location::Computer => t!("Этот компьютер", "This PC", de: "Dieser PC", es: "Este equipo", fr: "Ce PC", pl: "Ten komputer", ja: "PC", zh: "此电脑").into(),
            Location::Trash => t!("Корзина", "Trash", de: "Papierkorb", es: "Papelera", fr: "Corbeille", pl: "Kosz", ja: "ごみ箱", zh: "回收站").into(),
            Location::Recent => t!("Недавние файлы", "Recent files", de: "Zuletzt verwendet", es: "Archivos recientes", fr: "Fichiers récents", pl: "Ostatnie pliki", ja: "最近のファイル", zh: "最近的文件").into(),
            Location::Folder(p) => name(p),
            Location::Archive { file, inside } => inside.rsplit('/').find(|s| !s.is_empty()).map_or_else(|| name(file), Into::into),
            Location::Search(q) => q.text.clone(),
            Location::Uri(u) => u.clone(),
        }
    }
    /// An icon of the kit.
    pub fn sign(&self) -> &'static str {
        match self {
            Location::Home => "home",
            Location::Computer => "desktop",
            Location::Trash => "delete",
            Location::Recent => "history",
            Location::Folder(_) => "folder",
            Location::Archive { .. } => "folder_zip",
            Location::Search(_) => "search",
            Location::Uri(_) => "globe",
        }
    }
    /// One up.
    pub fn parent(&self) -> Option<Location> {
        match self {
            Location::Folder(p) => p.parent().map(|p| Location::Folder(p.into())).or(Some(Location::Computer)),
            Location::Archive { file, inside } if inside.is_empty() => file.parent().map(|p| Location::Folder(p.into())),
            Location::Archive { file, inside } => Some(Location::Archive { file: file.clone(), inside: inside.rsplit_once('/').map_or(String::new(), |p| p.0.into()) }),
            _ => None,
        }
    }
    /// The parts of the address, each with the place it opens. The last one is this place.
    pub fn crumbs(&self) -> Vec<(String, Location)> {
        let mut all = vec![(self.title(), self.clone())];
        let mut at = self.clone();
        while let Some(p) = at.parent().filter(|p| *p != Location::Computer) {
            all.push((p.title(), p.clone()));
            at = p;
        }
        all.reverse();
        all
    }
    /// The folder on the disk, if it is one: where new files and pasted ones go.
    pub fn folder(&self) -> Option<&Path> {
        match self {
            Location::Folder(p) => Some(p),
            _ => None,
        }
    }
}
