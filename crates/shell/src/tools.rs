//! The tools of Ubuntu itself, and what may be typed into a terminal: both are found by the search, the ones asked for
//! most are in the menu of the bar too.
use crate::search::hit;
use crate::state::*;
use crate::ui::g;
use smooth_core::{i18n::tr, search};
use smooth_platform::{apps, taskbar, util};

pub struct Tool {
    pub name: &'static str,
    /// The name of a desktop file, a page of the settings, or what one would type into a terminal.
    pub line: &'static str,
    pub glyph: char,
    /// What else it is called.
    also: &'static str,
}
const fn tool(name: &'static str, line: &'static str, glyph: char, also: &'static str) -> Tool {
    Tool { name, line, glyph, also }
}
/// The first `IN_MENU` are in the menu of the bar as well. All of these come with Ubuntu.
pub const IN_MENU: usize = 7;
pub const TOOLS: &[Tool] = &[
    tool("Logs", "org.gnome.Logs.desktop", g::PULSE, "journal|event log"),
    tool("System", "settings:system about", g::SYSTEM, "about"),
    tool("Network", "settings:network", g::ETHERNET, "ethernet|vpn"),
    tool("Disks", "org.gnome.DiskUtility.desktop", g::DISK, "partitions|format a disk"),
    tool("Disk usage", "org.gnome.baobab.desktop", g::DISK, "baobab|disk space"),
    tool("Terminal", TERMINAL, g::PROMPT, "console|shell|command line"),
    tool("Run", RUN, g::PROMPT, ""),
    tool("Network connections", "nm-connection-editor.desktop", g::ETHERNET, "nm-connection-editor"),
    tool("Extensions", "org.gnome.Shell.Extensions.desktop", g::APPS, "gnome extensions"),
    tool("Software sources", "software-properties-gtk.desktop", g::TOOLS, "repositories|ppa"),
    tool("Additional drivers", "software-properties-drivers.desktop", g::DEVICES, "drivers|nvidia"),
];
/// Starts the terminal the user has chosen.
const TERMINAL: &str = "xdg-terminal-exec";
/// The window of GNOME that takes a command.
const RUN: &str = "run:";

/// What to do for a line.
#[derive(Debug, PartialEq)]
enum Way<'a> {
    Page(&'a str),
    App(&'a str),
    Terminal,
    Dialog,
    /// In a terminal, because nobody can say whether a program has anything else to show.
    Command(&'a str),
}
fn way(line: &str) -> Option<Way<'_>> {
    let line = line.trim();
    Some(match line {
        "" => return None,
        TERMINAL => Way::Terminal,
        RUN => Way::Dialog,
        l if l.starts_with("settings:") => Way::Page(l),
        l if l.ends_with(".desktop") && !l.contains(char::is_whitespace) => Way::App(l),
        l => Way::Command(l),
    })
}
/// What a terminal is to do: run the line where the user is at home, and stay to show what came of it.
fn words(line: &str, admin: bool) -> [String; 4] {
    let first = if admin { "sudo " } else { "" };
    ["bash".into(), "-c".into(), format!("cd; {first}{line}; exec \"${{SHELL:-bash}}\""), "smooth".into()]
}
pub fn run(line: &str, admin: bool) -> bool {
    match way(line) {
        None => false,
        Some(Way::Page(p)) => util::open(p),
        Some(Way::App(id)) => apps::launch(id, admin).is_ok(),
        Some(Way::Dialog) => taskbar::run_dialog(),
        Some(Way::Terminal) if admin => terminal(&words("bash", true)),
        Some(Way::Terminal) => util::run(TERMINAL, "", false),
        Some(Way::Command(l)) => terminal(&words(l, admin)),
    }
}
fn terminal(words: &[String]) -> bool {
    let quote = |w: &String| glib::shell_quote(w).to_string_lossy().into_owned();
    util::run(TERMINAL, &words.iter().map(quote).collect::<Vec<_>>().join(" "), false)
}

/// Whether there is a program of that name to run.
fn known(name: &str) -> bool {
    // A name only: what has a folder is a path, and those are looked for elsewhere.
    !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || "._-+".contains(c)) && glib::find_program_in_path(name).is_some()
}
fn split(line: &str) -> (&str, &str) {
    line.trim().split_once(char::is_whitespace).map_or((line.trim(), ""), |(a, b)| (a, b.trim()))
}
/// The tools a query means, then the query itself where a terminal would understand it.
pub fn hits(st: &State, q: &str) -> Vec<Hit> {
    let mut v = vec![];
    for t in TOOLS {
        let names = [tr(t.name), t.name].into_iter().chain(t.also.split('|').filter(|a| !a.is_empty()));
        // A nickname counts from its start.
        let Some(s) = names.enumerate().filter_map(|(i, n)| search::score(q, n).filter(|s| i < 2 || *s >= 800)).max() else { continue };
        let by_name = search::score(q, t.name).or(search::score(q, tr(t.name))).is_some();
        let there = match way(t.line) {
            // It is there as an app already, unless it is called by its other name.
            Some(Way::App(id)) => st.app(id).is_some_and(|a| !by_name || search::score(q, &a.name).is_none()),
            Some(Way::Page(_)) => true,
            _ => !st.apps.iter().any(|a| a.name.eq_ignore_ascii_case(tr(t.name)) && by_name),
        };
        if there {
            v.push(hit(tr(t.name), tr("Ubuntu tools"), IconRef::Glyph(t.glyph), tr("Command"), Act::Run(t.line.into(), false), s - 20));
        }
    }
    let (name, args) = split(q);
    // "find my keys" is no command, "ping -c 3 example.org" is.
    if (args.is_empty() || args.starts_with(['/', '-', '~'])) && known(name) {
        // Many words are names of programs as well, so a single one comes after the web.
        let score = if args.is_empty() { 39 } else { 945 };
        let mut h = hit(q, tr("Run in a terminal"), IconRef::Glyph(g::PROMPT), tr("Command"), Act::Run(q.into(), false), score);
        h.more = vec![(g::SHIELD, tr("Run as administrator"), Act::Run(q.into(), true))];
        v.push(h);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    fn state(apps: &[(&str, &str)]) -> State {
        let look = util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        st.apps = apps.iter().map(|(id, n)| smooth_platform::apps::App { id: id.to_string(), name: n.to_string(), ..Default::default() }).collect();
        st
    }
    fn first(st: &State, q: &str) -> String {
        crate::search::results(st, q)[0].title.clone()
    }
    #[test]
    fn tools_are_found_by_what_they_are_called_elsewhere() {
        let st = state(&[("org.gnome.Logs.desktop", "Logs"), ("org.gnome.DiskUtility.desktop", "Disks")]);
        for (q, name) in [("event log", "Logs"), ("partitions", "Disks"), ("console", "Terminal")] {
            assert_eq!(first(&st, q), name, "{q}");
        }
    }
    #[test]
    fn a_tool_that_is_an_app_is_there_once() {
        let st = state(&[("org.gnome.Logs.desktop", "Logs"), ("org.gnome.Ptyxis.desktop", "Terminal")]);
        let n = |q: &str, name: &str| crate::search::results(&st, q).iter().filter(|h| h.title == name).count();
        assert_eq!((n("logs", "Logs"), n("terminal", "Terminal"), n("journal", "Logs")), (1, 1, 1));
        // One that is not installed is not offered.
        assert_eq!(n("partitions", "Disks"), 0);
    }
    #[test]
    fn what_a_terminal_understands() {
        let st = state(&[]);
        let runs = |q: &str| hits(&st, q).into_iter().find(|h| h.title == q && matches!(&h.act, Act::Run(l, false) if l == q)).map(|h| h.score);
        assert!(runs("ls -l /tmp").is_some_and(|s| s > 900) && runs("sort").is_some_and(|s| s < 40));
        for q in ["find my keys", "zzzzqq", "a/b", ""] {
            assert!(runs(q).is_none(), "{q}");
        }
    }
    #[test]
    fn a_line_goes_to_who_can_do_it() {
        assert_eq!(way("settings:system about"), Some(Way::Page("settings:system about")));
        assert_eq!(way("org.gnome.Logs.desktop"), Some(Way::App("org.gnome.Logs.desktop")));
        assert_eq!((way(" ls -l "), way(TERMINAL), way("  ")), (Some(Way::Command("ls -l")), Some(Way::Terminal), None));
        assert!(words("ls", true)[2].starts_with("cd; sudo ls;") && words("ls", false)[2].starts_with("cd; ls;"));
    }
}
