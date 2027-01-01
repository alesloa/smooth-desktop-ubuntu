//! How an app is taken off the computer. Whoever brought it takes it away again: the package system, snap, flatpak, or
//! the user alone. What the desktop needs to run stays, and in doubt nothing goes.
use crate::search::fold;
use std::collections::{HashMap, HashSet};

/// Who brought an app.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum By {
    #[default]
    Package,
    Snap,
    Flatpak,
    /// A flatpak that only this user has.
    OwnFlatpak,
    /// Nobody but the user, or a program such as a browser: there is only an entry in the menu.
    File,
}

/// What goes when an app goes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub by: By,
    /// Its name there: of the package, of the snap, the id of the flatpak, or the path of the entry.
    pub key: String,
    /// What to call it in a question.
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Remove {
    /// A part of the system, or nobody knows how.
    #[default]
    No,
    /// The number Steam knows a game by.
    Steam(String),
    Entry(Entry),
}

impl Entry {
    /// What removes it. The system asks for the password, in a window of its own. An entry of the user goes to the trash instead.
    pub fn command(&self) -> Option<Vec<String>> {
        let line: &[&str] = match self.by {
            By::Package => &["pkexec", "apt-get", "remove", "-y", "--"],
            By::Snap => &["pkexec", "snap", "remove", "--"],
            By::Flatpak => &["flatpak", "uninstall", "--system", "-y", "--"],
            By::OwnFlatpak => &["flatpak", "uninstall", "--user", "-y", "--"],
            By::File => return None,
        };
        Some(line.iter().copied().chain([self.key.as_str()]).map(String::from).collect())
    }
}

/// The name without what changes from version to version: `7-Zip 24.08 (x64)` → `7-zip`.
fn plain(name: &str) -> String {
    let (mut s, mut depth) = (String::new(), 0);
    for c in name.chars() {
        match c {
            '(' => depth += 1,
            ')' if depth > 0 => depth -= 1,
            c if depth == 0 => s.extend(fold(c).to_lowercase()),
            _ => {}
        }
    }
    let extra = |w: &&str| {
        let v = w.trim_start_matches('v');
        let number = v.contains('.') && v.chars().all(|c| c.is_ascii_digit() || c == '.');
        !number && !["x64", "x86", "64-bit", "32-bit", "version", "wersja", "-"].contains(w)
    };
    s.split_whitespace().filter(extra).collect::<Vec<_>>().join(" ")
}
/// What to ask about: the app, or what goes with it if that is known by another name.
pub fn title(app: &str, e: &Entry) -> String {
    if plain(app) == plain(&e.name) { app } else { e.name.trim() }.to_string()
}

/// Which package each file belongs to, from the answer of `dpkg -S`: path and package.
pub fn owners(answer: &str) -> Vec<(&str, &str)> {
    // `mail, mail-common:amd64: /usr/share/applications/mail.desktop`
    answer
        .lines()
        .filter(|l| !l.starts_with("diversion "))
        .filter_map(|l| {
            let at = l.find(": /")?;
            let first = l[..at].split(',').next()?.trim();
            Some((&l[at + 2..], first.split(':').next()?))
        })
        .collect()
}

/// What makes the desktop: whoever removes one of these, or something they need, has none any more.
const DESKTOP: [&str; 4] = ["ubuntu-desktop", "ubuntu-desktop-minimal", "ubuntu-session", "gnome-shell"];

/// The installed packages that must stay, from the list of the package system (`/var/lib/dpkg/status`): those it calls
/// essential or important, the desktop, and everything these need.
pub fn needed(status: &str) -> HashSet<&str> {
    struct Package<'a> {
        root: bool,
        needs: Vec<&'a str>,
        gives: &'a str,
    }
    // `libc6 (>= 2.34), python3:any` → the names.
    fn names(s: &str, by: char) -> impl Iterator<Item = &str> {
        s.split(by).filter_map(|n| n.trim().split([' ', '(', ':', '[']).next()).filter(|n| !n.is_empty())
    }
    let mut all: HashMap<&str, Package> = HashMap::new();
    for block in status.split("\n\n") {
        let field = |k: &str| block.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix(':')).map_or("", str::trim);
        if !field("Status").ends_with(" installed") {
            continue;
        }
        let name = field("Package");
        let root = field("Essential") == "yes" || field("Protected") == "yes" || ["required", "important"].contains(&field("Priority")) || DESKTOP.contains(&name);
        let needs = [field("Pre-Depends"), field("Depends")].into_iter().flat_map(|f| f.split(',')).filter(|c| !c.trim().is_empty()).collect();
        all.insert(name, Package { root, needs, gives: field("Provides") });
    }
    let mut givers: HashMap<&str, Vec<&str>> = HashMap::new();
    for (name, p) in &all {
        names(p.gives, ',').for_each(|g| givers.entry(g).or_default().push(name));
    }
    let mut stay = HashSet::new();
    let mut next: Vec<&str> = all.iter().filter(|p| p.1.root).map(|p| *p.0).collect();
    while let Some(name) = next.pop() {
        if !stay.insert(name) {
            continue;
        }
        for choice in &all[name].needs {
            // Where another one would do as well, neither has to stay.
            let can: HashSet<&str> = names(choice, '|').flat_map(|n| all.get_key_value(n).map(|k| *k.0).into_iter().chain(givers.get(n).into_iter().flatten().copied())).collect();
            if can.len() == 1 {
                next.extend(can);
            }
        }
    }
    stay
}
/// The packages that would go, from the answer of `apt-get -s remove`.
pub fn going(answer: &str) -> Vec<&str> {
    answer.lines().filter_map(|l| l.strip_prefix("Remv ")?.split([' ', ':']).next()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn e(by: By, key: &str, name: &str) -> Entry {
        Entry { by, key: key.into(), name: name.into() }
    }
    #[test]
    fn whoever_brought_it_takes_it_away() {
        let line = |by| e(by, "x", "").command().map(|c| c.join(" ")).unwrap_or_default();
        assert_eq!(line(By::Package), "pkexec apt-get remove -y -- x");
        assert_eq!(line(By::Snap), "pkexec snap remove -- x");
        assert_eq!(line(By::Flatpak), "flatpak uninstall --system -y -- x");
        assert_eq!(line(By::OwnFlatpak), "flatpak uninstall --user -y -- x");
        assert_eq!(line(By::File), "");
    }
    #[test]
    fn the_question_names_what_goes() {
        assert_eq!(title("Dock", &e(By::Package, "", "Dock version 3.1")), "Dock");
        assert_eq!(title("7-Zip Help", &e(By::Package, "", "7-Zip 24.08")), "7-Zip 24.08");
    }
    #[test]
    fn reads_whose_a_file_is() {
        let t = "gimp: /usr/share/applications/gimp.desktop\nmail, mail-common:amd64: /usr/share/a: b.desktop\ndiversion by x from: /a\nlib:amd64: /c\ndpkg-query: no path found matching pattern /d\n";
        assert_eq!(owners(t), [("/usr/share/applications/gimp.desktop", "gimp"), ("/usr/share/a: b.desktop", "mail"), ("/c", "lib")]);
    }
    #[test]
    fn what_the_desktop_needs_stays() {
        let p = |name: &str, more: &str| format!("Package: {name}\nStatus: install ok installed\n{more}");
        let status = [
            p("bash", "Essential: yes\nPre-Depends: libc (>= 2)"),
            p("libc", ""),
            p("login", "Priority: required\nDepends: pam | other-pam"),
            p("ubuntu-desktop-minimal", "Depends: files:any (>= 1), viewer | reader, sound-server\nRecommends: calculator"),
            p("files", "Depends: thumbs"),
            p("thumbs", ""),
            p("viewer", ""),
            p("reader", ""),
            p("pam", ""),
            p("pipes", "Provides: sound-server (= 1), other"),
            p("calculator", "Depends: files"),
            "Package: gone\nStatus: deinstall ok config-files\nEssential: yes".into(),
        ]
        .join("\n\n");
        let mut v: Vec<&str> = needed(&status).into_iter().collect();
        v.sort();
        assert_eq!(v, ["bash", "files", "libc", "login", "pam", "pipes", "thumbs", "ubuntu-desktop-minimal"]);
    }
    #[test]
    fn reads_what_would_go() {
        let t = "NOTE: This is only a simulation!\nThe following packages will be REMOVED:\n  gimp gimp-data\nRemv gimp [3.0] [gimp-data:amd64 ]\nRemv gimp-data:amd64 [3.0]\n";
        assert_eq!(going(t), ["gimp", "gimp-data"]);
    }
}
