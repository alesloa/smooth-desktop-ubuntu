//! A place the window can show. Most are folders.
use crate::search::Query;
use smooth_kit::gio::prelude::*;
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
    Archive {
        file: PathBuf,
        inside: String,
    },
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
        if crate::entry::is_address(text) {
            return Some(Location::Uri(text.into()));
        }
        // As Windows writes a folder of another computer.
        if let Some(share) = text.strip_prefix(r"\\").filter(|s| !s.is_empty()) {
            return Some(Location::Uri(format!("smb://{}", share.replace('\\', "/"))));
        }
        let path = match text.strip_prefix('~') {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => glib::home_dir().join(rest.trim_start_matches('/')),
            _ => base.join(text),
        };
        let path = tidy(&path);
        Some(in_archive(&path).unwrap_or(Location::Folder(path)))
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
            Location::Recent => {
                t!("Недавние файлы", "Recent files", de: "Zuletzt verwendet", es: "Archivos recientes", fr: "Fichiers récents", pl: "Ostatnie pliki", ja: "最近のファイル", zh: "最近的文件").into()
            }
            Location::Folder(p) => gvfs(p).unwrap_or_else(|| name(p)),
            Location::Archive { file, inside } => inside.rsplit('/').find(|s| !s.is_empty()).map_or_else(|| name(file), Into::into),
            Location::Search(q) => q.text.clone(),
            Location::Uri(u) if u.starts_with("network:") => t!("Сеть", "Network", de: "Netzwerk", es: "Red", fr: "Réseau", pl: "Sieć", ja: "ネットワーク", zh: "网络").into(),
            Location::Uri(u) => {
                let last = u.trim_end_matches('/').rsplit('/').next().unwrap_or(u);
                glib::uri_unescape_string(last, None::<&str>).map_or_else(|| u.clone(), Into::into)
            }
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
            Location::Folder(p) if gvfs(p).is_some() => Some(Location::Computer),
            Location::Folder(p) => p.parent().map(|p| Location::Folder(p.into())).or(Some(Location::Computer)),
            Location::Archive { file, inside } if inside.is_empty() => file.parent().map(|p| Location::Folder(p.into())),
            Location::Archive { file, inside } => Some(Location::Archive { file: file.clone(), inside: inside.rsplit_once('/').map_or(String::new(), |p| p.0.into()) }),
            Location::Uri(u) => {
                let up = smooth_kit::gio::File::for_uri(u).parent()?.uri();
                // `smb://nas` has the whole network above it, which is another address.
                (up.trim_end_matches('/') != u.trim_end_matches('/') && !up.ends_with(":///")).then(|| Location::Uri(up.into()))
            }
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

/// Without `.` and `..`, and without asking the disk.
fn tidy(path: &Path) -> PathBuf {
    use std::path::Component as C;
    path.components().fold(PathBuf::new(), |mut all, c| {
        match c {
            C::CurDir => {}
            C::ParentDir => _ = all.pop(),
            c => all.push(c),
        }
        all
    })
}
/// `/home/user/a.zip/inside`, if that is an archive and no folder of that name.
fn in_archive(path: &Path) -> Option<Location> {
    let named = |p: &&Path| p.file_name().and_then(|n| n.to_str()).is_some_and(crate::archive::is);
    let file = path.ancestors().filter(named).find(|p| p.is_file())?;
    Some(Location::Archive { file: file.into(), inside: path.strip_prefix(file).ok()?.to_string_lossy().into_owned() })
}
/// The name of a place in the network that GIO shows as a folder: `/run/user/1000/gvfs/smb-share:server=nas,share=photos`.
fn gvfs(path: &Path) -> Option<String> {
    let mut up = path.parent()?.components().rev();
    if up.next()?.as_os_str() != "gvfs" || !path.starts_with("/run/user") {
        return None;
    }
    let name = path.file_name()?.to_string_lossy().into_owned();
    let Some((_, all)) = name.split_once(':') else { return Some(name) };
    let value = |k: &str| all.split(',').find_map(|p| p.strip_prefix(k)?.strip_prefix('=')).and_then(|v| glib::uri_unescape_string(v, None::<&str>));
    let host = value("server").or_else(|| value("host"));
    match (value("share"), host) {
        (Some(s), Some(h)) => Some(format!("{s} ({h})")),
        (s, h) => Some(s.or(h).map_or(name.clone(), Into::into)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> Location {
        Location::parse(text, Path::new("/home/user")).unwrap()
    }
    #[test]
    fn what_people_type() {
        let folder = |p: &str| Location::Folder(p.into());
        for (text, is) in [
            ("/a/b/", folder("/a/b")),
            (" music ", folder("/home/user/music")),
            ("../x/./y", folder("/home/x/y")),
            ("/../..", folder("/")),
            ("~/x", Location::Folder(glib::home_dir().join("x"))),
            ("~x", folder("/home/user/~x")),
            ("file:///a%20b", folder("/a b")),
            ("trash:///", Location::Trash),
            ("computer:", Location::Computer),
        ] {
            assert_eq!(at(text), is, "{text}");
        }
        assert_eq!(at("smb://nas/a"), Location::Uri("smb://nas/a".into()));
        assert_eq!(at(r"\\nas\my photos"), Location::Uri("smb://nas/my photos".into()));
        assert_eq!(Location::parse("  ", Path::new("/")), None);
    }
    #[test]
    fn every_address_leads_back() {
        let d = crate::entry::scratch("location");
        std::fs::write(d.join("a.zip"), "").unwrap();
        std::fs::create_dir(d.join("b.zip")).unwrap();
        let zip = |inside: &str| Location::Archive { file: d.join("a.zip"), inside: inside.into() };
        for l in [Location::Home, Location::Recent, Location::Folder(d.clone()), Location::Folder(d.join("b.zip")), zip(""), zip("in/side"), Location::Uri("network:///".into())] {
            assert_eq!(at(&l.address()), l);
        }
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn up_and_the_parts_of_the_address() {
        let parts = |l: &Location| l.crumbs().into_iter().map(|c| c.0).collect::<Vec<_>>();
        assert_eq!(parts(&at("/home/user")), ["/", "home", "user"]);
        assert_eq!(parts(&Location::Archive { file: "/a/b.zip".into(), inside: "c/d".into() }), ["/", "a", "b.zip", "c", "d"]);
        assert_eq!(parts(&at("/run/user/1000/gvfs/smb-share:server=nas,share=my%20photos/2026")), ["my photos (nas)", "2026"]);
        assert_eq!(parts(&at("sftp://example.org/srv/www")).last().unwrap(), "www");
        assert_eq!(at("/").parent(), Some(Location::Computer));
        assert_eq!(at("network:///").parent(), None);
    }
}
