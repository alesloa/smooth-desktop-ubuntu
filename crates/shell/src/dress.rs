//! The settings of Ubuntu in the look of Smooth. It is the same program with every page it has: GLib lets a program read
//! files of ours in the place of those that are built into it, if a variable says so when it starts. So there is a small
//! script with its name that sets the variable, and the desktop starts that one. Nothing of Ubuntu is changed, and without
//! our files it looks as it did before.
use crate::{install, instead};
use smooth_platform::util;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// What `build.rs` has put into the program: the style, the signs on the buttons of the window, and the icons of the pages.
use crate::install::files::SETTINGS;

const PROGRAM: &str = "/usr/bin/gnome-control-center";
const SERVICE: &str = "org.gnome.Settings";
/// In each file of ours that has the name of somebody else's. Whatever does not have it is not touched.
const MARK: &str = "# io.github.alesloa.Smooth: the settings of Ubuntu in the look of Smooth. Settings → Appearance switches it off.";

/// Where all of it is.
struct Places {
    /// The program of Ubuntu, the library that draws its windows, and the folder with an entry for each page.
    program: PathBuf,
    library: PathBuf,
    pages: PathBuf,
    /// Those of the user: for programs, and for everything else.
    bin: PathBuf,
    data: PathBuf,
}
type Files = Vec<(PathBuf, Vec<u8>)>;

impl Places {
    fn here() -> Places {
        Places {
            program: PROGRAM.into(),
            library: format!("/usr/lib/{}-linux-gnu/libadwaita-1.so.0", std::env::consts::ARCH).into(),
            pages: "/usr/share/applications".into(),
            bin: install::home(),
            data: glib::user_data_dir(),
        }
    }
    fn look(&self) -> PathBuf {
        self.data.join("smooth/settings")
    }
    fn icons(&self) -> PathBuf {
        self.data.join("icons/hicolor/scalable/apps")
    }
    fn fonts(&self) -> PathBuf {
        self.data.join("fonts/smooth")
    }
    fn script(&self) -> PathBuf {
        self.bin.join("gnome-control-center")
    }
    fn service(&self) -> PathBuf {
        self.data.join("dbus-1/services").join(format!("{SERVICE}.service"))
    }
    fn entries(&self) -> PathBuf {
        self.data.join("applications")
    }

    /// Everything there is to write. Nothing where the program is missing, or where the variable cannot hold our folder:
    /// it has a colon between two files.
    fn files(&self) -> Files {
        let look = self.look();
        if !self.program.is_file() || !install::plain(&look) || !install::plain(&self.script()) {
            return vec![];
        }
        let mut all: Files = vec![];
        for (name, b) in SETTINGS {
            let to = name.strip_prefix("icons/").map_or_else(|| look.join(name), |n| self.icons().join(n));
            all.push((to, b.to_vec()));
        }
        all.extend(smooth_compose::fonts::selawik().map(|(name, b)| (self.fonts().join(name), b.to_vec())));
        let (window, page) = (window(&self.program), page(&self.library));
        let layouts = [("cc-window.ui", "/org/gnome/Settings/gtk/cc-window.ui", window), ("page.ui", "/org/gnome/Adwaita/ui/adw-preferences-page.ui", page)];
        let mut more = String::new();
        for (name, of, text) in layouts {
            let Some(text) = text else { continue };
            more += &format!(":{of}={}", look.join(name).display());
            all.push((look.join(name), text.into_bytes()));
        }
        for (name, text) in self.theirs() {
            all.push((self.entries().join(name), text.into_bytes()));
        }
        all.push((self.service(), format!("{MARK}\n[D-BUS Service]\nName={SERVICE}\nExec={} --gapplication-service\n", self.script().display()).into_bytes()));
        all.push((self.script(), self.start(&more).into_bytes()));
        all
    }
    /// What starts the program. The layouts are those of the version that is there now with a little more in them, so after
    /// an update of Ubuntu they wait until we have looked at the new one.
    fn start(&self, more: &str) -> String {
        let (program, library, look) = (self.program.display(), self.library.display(), self.look());
        let look = look.display();
        let now = [&self.program, &self.library].map(|f| stamp(f)).concat();
        format!(
            "#!/bin/sh\n{MARK}\n\
             if [ -f {look}/style.css ]; then\n\
             \tall=/org/gnome/Settings/style.css={look}/style.css:/org/gnome/Settings/smooth={look}/smooth\n\
             \tif [ \"$(stat -Lc %Y.%s, {program} {library} 2>/dev/null | tr -d '\\n')\" = '{now}' ]; then\n\
             \t\tall=$all{more}\n\
             \tfi\n\
             \texport G_RESOURCE_OVERLAYS=\"$all${{G_RESOURCE_OVERLAYS:+:$G_RESOURCE_OVERLAYS}}\"\n\
             fi\n\
             exec {program} \"$@\"\n"
        )
    }
    /// The entry of each page, as Ubuntu has it but for the icon: the list of pages takes its icons from there.
    fn theirs(&self) -> Vec<(String, String)> {
        pages(&self.pages)
            .filter_map(|(file, page)| {
                let icon = format!("smooth-settings-{page}-symbolic");
                // A page we have no icon for keeps its own.
                SETTINGS.iter().find(|f| f.0 == format!("icons/{icon}.svg"))?;
                let text = std::fs::read_to_string(self.pages.join(&file)).ok()?;
                let lines = text.lines().map(|l| if l.starts_with("Icon=") { format!("Icon={icon}\n") } else { format!("{l}\n") });
                Some((file, format!("{MARK}\n{}", lines.collect::<String>())))
            })
            .collect()
    }

    /// What is there of ours.
    fn there(&self) -> Vec<PathBuf> {
        let mut all: Vec<PathBuf> = [self.script(), self.service()].into();
        all.extend(pages(&self.entries()).map(|(file, _)| self.entries().join(file)));
        all.retain(|f| ours(f));
        let named = |dir: PathBuf, start: &'static str| names(&dir).filter(move |n| n.starts_with(start)).map(move |n| dir.join(n)).collect::<Vec<_>>();
        all.extend(named(self.icons(), "smooth-settings-"));
        all.extend(named(self.fonts(), ""));
        all.extend(named(self.look().join("smooth"), ""));
        all.extend(named(self.look(), "").into_iter().filter(|f| f.is_file()));
        all
    }
    /// Says whether anything is different now.
    fn apply(&self, on: bool) -> bool {
        let want = if on { self.files() } else { vec![] };
        let mut changed = false;
        for f in self.there().iter().filter(|f| !want.iter().any(|w| w.0 == **f)) {
            install::erase(f);
            changed = true;
        }
        for (to, b) in &want {
            let same = std::fs::read(to).is_ok_and(|now| now == *b);
            // Names that only we use need no mark.
            let named = [self.script(), self.service()].contains(to) || to.starts_with(self.entries());
            if same || named && to.exists() && !ours(to) {
                continue;
            }
            // The script comes last, so that it never sets a variable for files that are not there.
            if let Err(e) = install::write(to, b).and_then(|_| if *to == self.script() { runs(to) } else { Ok(()) }) {
                eprintln!("{e}");
                break;
            }
            changed = true;
        }
        changed
    }
}

fn runs(f: &Path) -> smooth_platform::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(f, std::fs::Permissions::from_mode(0o755)).map_err(|e| smooth_platform::Error::new(format!("{}: {e}", f.display())))
}
fn ours(f: &Path) -> bool {
    std::fs::read_to_string(f).is_ok_and(|t| t.contains(MARK))
}
fn names(dir: &Path) -> impl Iterator<Item = String> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok())
}
/// The entries of pages in a folder, each with the name of its page.
fn pages(dir: &Path) -> impl Iterator<Item = (String, String)> {
    names(dir).filter_map(|n| {
        let page = n.strip_prefix("gnome-")?.strip_suffix("-panel.desktop")?.to_string();
        Some((n, page))
    })
}
/// The same as `stat -Lc %Y.%s,` says.
fn stamp(f: &Path) -> String {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(f).map(|m| format!("{}.{},", m.mtime(), m.size())).unwrap_or_default()
}

/// The layout of a window as it is inside a program, where it is one piece of plain text.
fn layout(f: &Path, class: &str) -> Option<String> {
    let all = std::fs::read(f).ok()?;
    let find = |from: usize, what: &[u8]| all[from..].windows(what.len()).position(|w| w == what).map(|n| from + n);
    let at = find(0, format!("<template class=\"{class}\"").as_bytes())?;
    let start = all[..at].windows(5).rposition(|w| w == b"<?xml")?;
    let end = find(at, b"</interface>")? + b"</interface>".len();
    String::from_utf8(all[start..end].to_vec()).ok()
}
/// From `head` to the end of that child, if there is only one.
fn child<'a>(text: &'a str, head: &str) -> Option<&'a str> {
    const END: &str = "</object></child>";
    let at = text.find(head).filter(|_| text.matches(head).count() == 1)?;
    let end = at + text[at..].find(END)? + END.len();
    // Something else in it would end first.
    Some(&text[at..end]).filter(|c| c.matches("<object").count() == 1)
}
/// The side pane begins with a sign and its name, as in the task manager, and the search is beside the menu.
fn window(program: &Path) -> Option<String> {
    const SEARCH: &str = r#"<child><object class="GtkToggleButton" id="search_button">"#;
    const TITLE: &str = r#"<property name="centering-policy">loose</property><property name="title-widget"><object class="GtkBox"><property name="hexpand">true</property><property name="spacing">10</property><child><object class="GtkImage"><property name="icon-name">smooth-settings-system-symbolic</property><style><class name="smooth-sign"/></style></object></child><child><object class="GtkLabel"><property name="label" translatable="yes">Settings</property><style><class name="title"/></style></object></child></object></property>"#;
    let text = layout(program, "CcWindow")?;
    let search = child(&text, SEARCH)?;
    let menu = child(&text, r#"<child type="end"><object class="GtkMenuButton">"#)?;
    let both = format!("{menu}{}", search.replacen("<child>", "<child type=\"end\">", 1));
    Some(text.replacen(menu, &both, 1).replacen(search, TITLE, 1))
}
/// Pages are as wide as their window.
fn page(library: &Path) -> Option<String> {
    const HEAD: &str = r#"<object class="AdwClamp">"#;
    let text = layout(library, "AdwPreferencesPage")?;
    let wide = format!(r#"{HEAD}<property name="maximum-size">1100</property><property name="tightening-threshold">1100</property>"#);
    (text.matches(HEAD).count() == 1).then(|| text.replacen(HEAD, &wide, 1))
}

/// Only one of us at a time.
static ONE: Mutex<()> = Mutex::new(());

/// What the settings say now. Only the installed copy changes anything: any other may be gone tomorrow.
pub fn wish(on: bool) {
    static LAST: Mutex<Option<bool>> = Mutex::new(None);
    if !install::installed() || LAST.lock().unwrap().replace(on) == Some(on) {
        return;
    }
    // It reads the whole program of Ubuntu, and the bar need not wait for that.
    util::thread("dress", || {
        let _one = ONE.lock().unwrap();
        // Somebody who clicks fast has changed their mind since.
        let now = LAST.lock().unwrap().unwrap_or_default();
        tell(Places::here().apply(now));
    });
}
/// Nothing of it stays.
pub fn off() {
    let _one = ONE.lock().unwrap();
    tell(Places::here().apply(false));
}
fn tell(changed: bool) {
    if changed {
        instead::look_again();
        install::look_again();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: &str = r#"<?xml version="1.0"?><interface><template class="CcWindow" parent="W"><child type="top"><object class="AdwHeaderBar"><child><object class="GtkToggleButton" id="search_button"><property name="a">b</property></object></child><child type="end"><object class="GtkMenuButton"><property name="c">d</property></object></child></object></child></template></interface>"#;
    const PAGE: &str = r#"<?xml version="1.0"?><interface><template class="AdwPreferencesPage" parent="W"><object class="AdwClamp"><property name="child"/></object></template></interface>"#;

    /// An Ubuntu and a user of its own.
    struct Own(PathBuf, Places);
    impl Own {
        fn new(name: &str) -> Own {
            let dir = std::env::temp_dir().join(format!("smooth-dress-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let p = Places { program: dir.join("usr/settings"), library: dir.join("usr/library"), pages: dir.join("usr/pages"), bin: dir.join("bin"), data: dir.join("data") };
            std::fs::create_dir_all(&p.pages).unwrap();
            std::fs::create_dir_all(&p.bin).unwrap();
            std::fs::write(&p.program, [b"\x7fELF\0<?xml other?>\0", WINDOW.as_bytes(), b"\0<interface></interface>"].concat()).unwrap();
            std::fs::write(&p.library, [b"\x7fELF\0", PAGE.as_bytes(), b"\0"].concat()).unwrap();
            std::fs::write(p.pages.join("gnome-wifi-panel.desktop"), "[Desktop Entry]\nName=Wi-Fi\nIcon=theirs\nExec=gnome-control-center wifi\n").unwrap();
            std::fs::write(p.pages.join("gnome-teapot-panel.desktop"), "[Desktop Entry]\nIcon=theirs\n").unwrap();
            Own(dir, p)
        }
        /// What the program is told when somebody starts it.
        fn told(&self) -> String {
            std::fs::write(&self.1.program, "#!/bin/sh\necho \"$G_RESOURCE_OVERLAYS|$*\"\n").unwrap();
            runs(&self.1.program).unwrap();
            self.starts()
        }
        fn starts(&self) -> String {
            let o = std::process::Command::new(self.1.script()).args(["wifi", "a b"]).env_remove("G_RESOURCE_OVERLAYS").output().unwrap();
            String::from_utf8(o.stdout).unwrap().trim().into()
        }
        fn left(&self) -> Vec<PathBuf> {
            fn all(d: &Path, to: &mut Vec<PathBuf>) {
                for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
                    if e.path().is_dir() {
                        all(&e.path(), to);
                    } else {
                        to.push(e.path());
                    }
                }
            }
            let mut v = vec![];
            all(&self.1.bin, &mut v);
            all(&self.1.data, &mut v);
            v
        }
    }
    impl Drop for Own {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn read(f: PathBuf) -> String {
        std::fs::read_to_string(f).unwrap_or_default()
    }

    #[test]
    fn it_comes_and_goes_as_a_whole() {
        let d = Own::new("whole");
        assert!(d.1.apply(true) && !d.1.apply(true), "the second time there is nothing to do");
        let entry = read(d.1.entries().join("gnome-wifi-panel.desktop"));
        assert!(entry.contains("\nIcon=smooth-settings-wifi-symbolic\n") && entry.contains("\nName=Wi-Fi\n"), "{entry}");
        assert!(d.1.icons().join("smooth-settings-wifi-symbolic.svg").is_file());
        assert!(!d.1.entries().join("gnome-teapot-panel.desktop").exists(), "we have no icon for it");
        assert!(read(d.1.service()).contains(&format!("\nExec={} --gapplication-service\n", d.1.script().display())));
        assert!(d.1.apply(false) && !d.1.apply(false));
        assert_eq!(d.left(), Vec::<PathBuf>::new());
    }
    #[test]
    fn the_layouts_are_those_of_the_program_with_a_little_more() {
        let d = Own::new("layout");
        d.1.apply(true);
        let (w, p) = (read(d.1.look().join("cc-window.ui")), read(d.1.look().join("page.ui")));
        assert!(w.starts_with("<?xml version") && w.ends_with("</interface>"), "{w}");
        assert!(w.find("title-widget") < w.find("GtkMenuButton") && w.find("GtkMenuButton") < w.find("search_button"), "{w}");
        assert!(w.contains(r#"<child type="end"><object class="GtkToggleButton" id="search_button"><property name="a">b</property></object></child>"#), "{w}");
        assert!(p.contains(r#"<object class="AdwClamp"><property name="maximum-size">1100</property>"#), "{p}");
        // A version that is made in another way keeps its own.
        std::fs::write(&d.1.program, WINDOW.replace("search_button", "find_button")).unwrap();
        d.1.apply(true);
        assert!(!d.1.look().join("cc-window.ui").exists() && !read(d.1.script()).contains("cc-window.ui"));
        assert!(d.1.look().join("style.css").is_file());
    }
    #[test]
    fn after_an_update_of_ubuntu_old_layouts_are_not_used() {
        let d = Own::new("update");
        d.1.apply(true);
        let told = d.told();
        assert!(told.contains("style.css=") && !told.contains(".ui=") && told.ends_with("|wifi a b"), "{told}");
        std::fs::write(&d.1.library, PAGE).unwrap();
        d.1.apply(true);
        let told = d.starts();
        assert!(told.contains("adw-preferences-page.ui=") && told.ends_with("|wifi a b"), "{told}");
        // The files are gone, and the program starts all the same.
        std::fs::remove_dir_all(d.1.look()).unwrap();
        assert_eq!(d.starts(), "|wifi a b");
    }
    #[test]
    fn what_somebody_else_has_made_stays() {
        let d = Own::new("else");
        let theirs = [d.1.script(), d.1.service(), d.1.entries().join("gnome-wifi-panel.desktop")];
        for f in &theirs {
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, "theirs").unwrap();
        }
        d.1.apply(true);
        assert!(theirs.iter().all(|f| read(f.clone()) == "theirs"));
        d.1.apply(false);
        let mut left = d.left();
        left.sort();
        let mut want = theirs.to_vec();
        want.sort();
        assert_eq!(left, want);
    }
    #[test]
    fn without_the_program_there_is_nothing_to_dress() {
        let d = Own::new("none");
        std::fs::remove_file(&d.1.program).unwrap();
        assert!(!d.1.apply(true) && d.left().is_empty());
    }
    /// Where the tests run on an Ubuntu with its settings, those have to be understood.
    #[test]
    fn the_ones_of_this_computer_are_understood() {
        let p = Places::here();
        if p.program.is_file() && p.library.is_file() {
            assert!(window(&p.program).is_some() && page(&p.library).is_some());
        }
    }
}
