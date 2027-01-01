//! Icons by their name, as the icon themes of the desktop have them: the theme of the user, those it builds on, and
//! what programs bring along. <https://specifications.freedesktop.org/icon-theme-spec/latest/>
use crate::util;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

/// A folder of a theme and the sizes in pixels its pictures are good for.
#[derive(Debug, PartialEq)]
struct Dir {
    path: String,
    min: u32,
    max: u32,
    scale: u32,
}
#[derive(Debug, Default, PartialEq)]
struct Theme {
    dirs: Vec<Dir>,
    parents: Vec<String>,
}

const ENDINGS: [&str; 3] = ["png", "svg", "xpm"];
/// The theme of GNOME itself. Programs count on its names, but not every theme says that it builds on it.
const COMMON: &str = "Adwaita";
/// The theme every other one ends with, where programs put their own icons.
const LAST: &str = "hicolor";

/// The file of an icon that looks best at `size` pixels. `extra` is a folder of the program that asks, which goes
/// first. A name that is a path already stays what it is.
pub fn find(name: &str, size: u32, extra: Option<&Path>) -> Option<PathBuf> {
    first(&[name], size, extra)
}
/// The same for a list of names, the best one first. A theme that knows a later name comes before the next theme.
pub fn first(names: &[&str], size: u32, extra: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = names.iter().map(Path::new).find(|p| p.is_absolute()) {
        return p.is_file().then(|| p.to_path_buf());
    }
    let names: Vec<&str> = names.iter().map(|n| bare(n)).filter(|n| !n.is_empty()).collect();
    let flat = |dir: &Path| names.iter().find_map(|n| in_dir(dir, n));
    let bases: Vec<PathBuf> = extra.map(Path::to_path_buf).into_iter().chain(bases().iter().cloned()).collect();
    let chosen = util::setting_text("org.gnome.desktop.interface", "icon-theme").unwrap_or_default();
    extra
        .and_then(flat)
        .or_else(|| {
            chain(&chosen, theme).iter().find_map(|(name, t)| {
                let roots: Vec<PathBuf> = bases.iter().map(|b| b.join(name)).filter(|r| r.is_dir()).collect();
                names.iter().find_map(|n| in_theme(t, &roots, n, size))
            })
        })
        .or_else(|| bases.iter().map(PathBuf::as_path).chain([Path::new("/usr/share/pixmaps")]).find_map(flat))
}

/// Some give the file instead of the name.
fn bare(name: &str) -> &str {
    name.rsplit_once('.').filter(|(_, e)| ENDINGS.contains(e)).map_or(name, |n| n.0)
}
fn in_dir(dir: &Path, name: &str) -> Option<PathBuf> {
    ENDINGS.iter().map(|e| dir.join(format!("{name}.{e}"))).find(|p| p.is_file())
}
fn in_theme(t: &Theme, roots: &[PathBuf], name: &str, size: u32) -> Option<PathBuf> {
    let mut dirs: Vec<&Dir> = t.dirs.iter().collect();
    // A picture that is made smaller stays sharp, one that is made larger does not.
    dirs.sort_by_key(|d| (size > d.max, d.min.saturating_sub(size).max(size.saturating_sub(d.max)), d.scale));
    dirs.iter().find_map(|d| roots.iter().find_map(|r| in_dir(&r.join(&d.path), name)))
}

/// Where themes are, those of the user first.
fn bases() -> &'static [PathBuf] {
    static ALL: OnceLock<Vec<PathBuf>> = OnceLock::new();
    ALL.get_or_init(|| {
        let own = glib::user_data_dir();
        let mut v = vec![glib::home_dir().join(".icons"), own.join("icons")];
        v.extend(glib::system_data_dirs().iter().map(|d| d.join("icons")));
        // Other kinds of packages, for a session that has not heard of them.
        v.extend([own.join("flatpak/exports/share/icons"), "/var/lib/flatpak/exports/share/icons".into(), "/var/lib/snapd/desktop/icons".into()]);
        let mut seen = std::collections::HashSet::new();
        v.retain(|p| seen.insert(p.clone()));
        v
    })
}

/// A theme and everything it builds on, in the order to look in.
fn chain(name: &str, read: impl Fn(&str) -> Option<Arc<Theme>>) -> Vec<(String, Arc<Theme>)> {
    fn add(name: &str, read: &impl Fn(&str) -> Option<Arc<Theme>>, out: &mut Vec<(String, Arc<Theme>)>) {
        if name == LAST || out.iter().any(|t| t.0 == name) {
            return;
        }
        let Some(t) = read(name) else { return };
        out.push((name.into(), t.clone()));
        t.parents.iter().for_each(|p| add(p, read, out));
    }
    let mut out = vec![];
    add(name, &read, &mut out);
    add(COMMON, &read, &mut out);
    out.extend(read(LAST).map(|t| (LAST.to_string(), t)));
    out
}
/// What a theme says about itself, read once.
fn theme(name: &str) -> Option<Arc<Theme>> {
    static KNOWN: Mutex<Option<HashMap<String, Arc<Theme>>>> = Mutex::new(None);
    let mut known = KNOWN.lock().unwrap();
    let known = known.get_or_insert_default();
    if let Some(t) = known.get(name) {
        return Some(t.clone());
    }
    let text = bases().iter().find_map(|b| std::fs::read_to_string(b.join(name).join("index.theme")).ok())?;
    let t = Arc::new(parse(&text));
    known.insert(name.into(), t.clone());
    Some(t)
}
fn parse(text: &str) -> Theme {
    let mut groups: HashMap<&str, HashMap<&str, &str>> = HashMap::new();
    let mut group = "";
    for l in text.lines().map(str::trim) {
        if let Some(g) = l.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            group = g;
        } else if let Some((k, v)) = l.split_once('=').filter(|_| !l.starts_with('#')) {
            groups.entry(group).or_default().insert(k.trim_end(), v.trim_start());
        }
    }
    let list = |k: &str| groups.get("Icon Theme").and_then(|g| g.get(k)).map(|v| v.split(',').map(str::trim).filter(|v| !v.is_empty()).collect::<Vec<_>>()).unwrap_or_default();
    let dir = |path: &str| {
        let g = groups.get(path)?;
        let n = |k: &str| g.get(k).and_then(|v| v.parse::<u32>().ok());
        let (size, scale) = (n("Size")?, n("Scale").unwrap_or(1).max(1));
        let (min, max) = match g.get("Type").copied() {
            Some("Fixed") => (size, size),
            Some("Scalable") => (n("MinSize").unwrap_or(size), n("MaxSize").unwrap_or(size)),
            _ => (size.saturating_sub(n("Threshold").unwrap_or(2)), size + n("Threshold").unwrap_or(2)),
        };
        Some(Dir { path: path.into(), min: min * scale, max: max * scale, scale })
    };
    let dirs = list("Directories").into_iter().chain(list("ScaledDirectories")).filter_map(dir).collect();
    Theme { dirs, parents: list("Inherits").into_iter().map(String::from).collect() }
}

#[cfg(test)]
mod tests {
    use super::*;
    const INDEX: &str = "[Icon Theme]\nName=T\nInherits=Base, hicolor\nDirectories=16/apps,48/apps,48@2/apps,any/apps,none\n\n[16/apps]\nSize=16\nType=Fixed\n[48/apps]\n# in between\nSize=48\n[48@2/apps]\nSize=48\nScale=2\nType=Fixed\n[any/apps]\nSize=64\nType=Scalable\nMinSize=100\nMaxSize=512\n";
    #[test]
    fn reads_what_a_theme_says() {
        let t = parse(INDEX);
        assert_eq!(t.parents, ["Base", "hicolor"]);
        let d = |path: &str, min, max, scale| Dir { path: path.into(), min, max, scale };
        assert_eq!(t.dirs, [d("16/apps", 16, 16, 1), d("48/apps", 46, 50, 1), d("48@2/apps", 96, 96, 2), d("any/apps", 100, 512, 1)]);
        assert_eq!(parse(""), Theme::default());
    }
    #[test]
    fn the_last_theme_comes_last_and_circles_end() {
        let of = |parents: &[&str]| Some(Arc::new(Theme { dirs: vec![], parents: parents.iter().map(|p| p.to_string()).collect() }));
        let read = |n: &str| match n {
            "a" => of(&["b", "hicolor", "gone", "c"]),
            "b" => of(&["a"]),
            "c" | "hicolor" | "Old" => of(&[]),
            "Adwaita" => of(&["Old", "hicolor"]),
            "d" => of(&["Adwaita", "c"]),
            _ => None,
        };
        let names = |n: &str| chain(n, read).into_iter().map(|t| t.0).collect::<Vec<_>>();
        assert_eq!(names("a"), ["a", "b", "c", "Adwaita", "Old", "hicolor"]);
        assert_eq!(names("d"), ["d", "Adwaita", "Old", "c", "hicolor"]);
        assert_eq!(names("gone"), ["Adwaita", "Old", "hicolor"]);
    }
    #[test]
    fn the_nearest_size_that_is_not_too_small() {
        let root = std::env::temp_dir().join(format!("smooth-theme-{}", std::process::id()));
        for d in ["16/apps", "48/apps", "48@2/apps"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
            std::fs::write(root.join(d).join("x.png"), b"").unwrap();
        }
        std::fs::write(root.join("y.svg"), b"").unwrap();
        let t = parse(INDEX);
        let at = |size| in_theme(&t, std::slice::from_ref(&root), "x", size).unwrap().parent().unwrap().parent().unwrap().file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!([16, 20, 50, 64, 96, 400].map(at), ["16", "48", "48", "48@2", "48@2", "48@2"]);
        let own = find("y.svg", 24, Some(&root));
        let path = find(&root.join("16/apps/x.png").to_string_lossy(), 24, None);
        let none = find("smooth-no-such-icon", 24, Some(&root));
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(own, Some(root.join("y.svg")));
        assert_eq!(path, Some(root.join("16/apps/x.png")));
        assert_eq!(none, None);
    }
}
