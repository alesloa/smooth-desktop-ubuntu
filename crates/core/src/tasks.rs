//! Which app buttons the bar shows, and matching windows to apps.

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Task {
    pub id: String,
    pub windows: Vec<isize>,
    pub pinned: bool,
}

/// `order` is the user's arrangement and survives between calls; new apps go to its end.
/// `windows` are `(window, app id)`, front to back.
pub fn arrange(order: &mut Vec<String>, pins: &[String], windows: &[(isize, String)], hidden: &[String]) -> Vec<Task> {
    let mut seen = std::collections::HashSet::new();
    order.retain(|id| (pins.contains(id) || windows.iter().any(|w| w.1 == *id)) && seen.insert(id.clone()));
    for p in pins {
        if !order.contains(p) {
            // After the pin before it, so that pins keep their order when nothing was moved.
            let i = pins.iter().position(|x| x == p).unwrap_or(0);
            let at = pins[..i].iter().rev().find_map(|q| order.iter().position(|o| o == q)).map_or(0, |x| x + 1);
            order.insert(at, p.clone());
        }
    }
    // Older windows are at the back.
    for (_, id) in windows.iter().rev() {
        if !order.contains(id) {
            order.push(id.clone());
        }
    }
    order.iter().filter(|id| !hidden.contains(id)).map(|id| Task { id: id.clone(), windows: windows.iter().filter(|w| w.1 == *id).map(|w| w.0).collect(), pinned: pins.contains(id) }).collect()
}

/// Apps that had no window and have one now.
pub fn opened<'a>(before: &'a [Task], now: &'a [Task]) -> impl Iterator<Item = &'a Task> {
    now.iter().filter(|t| !t.windows.is_empty() && !before.iter().any(|b| b.id == t.id && !b.windows.is_empty()))
}

/// The window of an app to bring forward when one of its messages is clicked: the one in use, or else the
/// one that was used last. `windows` are front to back.
pub fn to_show(windows: &[isize], active: isize) -> Option<isize> {
    windows.iter().find(|w| **w == active).or(windows.first()).copied()
}

/// What is left of `tasks` for a screen that shows only its own windows. `pins`: whether pinned apps stay without one.
pub fn only(tasks: &[Task], pins: bool, here: impl Fn(isize) -> bool) -> Vec<Task> {
    let own = tasks.iter().map(|t| Task { id: t.id.clone(), windows: t.windows.iter().copied().filter(|w| here(*w)).collect(), pinned: t.pinned });
    own.filter(|t| !t.windows.is_empty() || pins && t.pinned).collect()
}

/// The bar of one screen: where the icons of the apps are, and a place for windows whose app has none there.
/// A place is `x, y, width, height` in pixels of the desktop.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Places {
    pub screen: isize,
    pub icons: Vec<(String, [i32; 4])>,
    pub rest: [i32; 4],
}

/// Where a window goes when it is put away, and where it comes from when it is back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Home {
    pub window: isize,
    pub screen: isize,
    pub at: [i32; 4],
}

/// The home of every window: the icon of its app on the screen it is on, or on the first one if there is no bar.
/// `windows` are `(window, app id, screen)`.
pub fn homes<'a>(windows: impl Iterator<Item = (isize, &'a str, isize)>, bars: &[Places]) -> Vec<Home> {
    let home = |(window, app, screen)| {
        let bar = bars.iter().find(|b| b.screen == screen).or(bars.first())?;
        let at = bar.icons.iter().find(|i| i.0 == app).map_or(bar.rest, |i| i.1);
        Some(Home { window, screen: bar.screen, at })
    };
    windows.filter_map(home).collect()
}

/// Pins first and in their order, then the rest as it was. For when the pins become known after the open windows.
pub fn pins_first(order: &mut [String], pins: &[String]) {
    order.sort_by_key(|id| pins.iter().position(|p| p == id).unwrap_or(pins.len()));
}

/// Whether a Start shortcut already lists a game found in a Steam library.
pub fn same_steam_game(id: &str, name: &str, game_id: &str, game_name: &str) -> bool {
    // The shortcut and the manifest can differ in punctuation or trailing spaces.
    if id.starts_with("steam://rungameid/") {
        id == game_id
    } else {
        name == game_name
    }
}

/// Two ways to write the id of an app: with its ending, or without it as many programs do.
fn same_id(a: &str, b: &str) -> bool {
    let bare = |s: &str| s.strip_suffix(".desktop").unwrap_or(s).to_ascii_lowercase();
    !a.is_empty() && bare(a) == bare(b)
}

/// Finds the installed app a window belongs to. `apps` are `(id, program behind the entry)`.
pub fn match_app(aumid: &str, exe: &str, apps: &[(&str, &str)]) -> Option<usize> {
    if let Some(i) = apps.iter().position(|a| same_id(a.0, aumid)) {
        return Some(i);
    }
    if exe.is_empty() {
        return None;
    }
    if let Some(i) = apps.iter().position(|a| a.1 == exe) {
        return Some(i);
    }
    // Launchers that update themselves: `…/name/name` starts `…/name/app-1.2/name`.
    let split = |p: &str| p.rfind('/').map(|i| (p[..=i].to_lowercase(), p[i + 1..].to_lowercase()));
    let (dir, name) = split(exe)?;
    let same_name = apps.iter().position(|a| split(a.1).is_some_and(|(d, n)| n == name && dir.starts_with(&d)));
    // Games are below the folder of Steam, but they are not Steam.
    if same_name.is_some() || dir.contains("/steamapps/") {
        return same_name;
    }
    // Programs that leave their windows to a helper further down: `…/steam` to `…/bin/steamwebhelper`,
    // `…/name-launcher` to `…/v1.2/name-client`.
    apps.iter().position(|a| {
        split(a.1).is_some_and(|(d, n)| {
            let own = n.trim_end_matches("launcher").trim_end_matches(['.', '-', '_', ' ']);
            own.len() > 2 && name.starts_with(own) && dir.len() > d.len() && dir.starts_with(&d)
        })
    })
}

/// Which task owns a media session? Each window supplies (task, app id, executable).
/// Some players publish only a file name. Two browser profiles can share that file.
pub fn media_owner<'a>(source: &str, windows: impl Iterator<Item = (&'a str, &'a str, &'a str)> + Clone) -> Option<&'a str> {
    if source.is_empty() {
        return None;
    }
    let mut exact = windows.clone().filter_map(|(task, app, _)| (same_id(source, app) || same_id(source, task)).then_some(task));
    if let Some(first) = exact.next() {
        return exact.all(|id| id == first).then_some(first);
    }
    let mut by_exe = windows.filter_map(|(task, _, exe)| (source == exe || exe.rsplit('/').next().is_some_and(|n| n.eq_ignore_ascii_case(source))).then_some(task));
    let first = by_exe.next()?;
    by_exe.all(|id| id == first).then_some(first)
}

/// Something pinned to the dock.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shortcut {
    pub id: String,
    /// What it starts, if that is all it does.
    pub program: String,
    /// The file of the entry.
    pub file: String,
}

/// The pins, with programs exchanged for the app they stand for. That is a helper pinned from its window, which goes
/// by its path. Entries can always be started, also those the list of apps leaves out. A pin that nobody recognises
/// stays as it is.
pub fn mend(pins: &[String], shortcuts: &[Shortcut], apps: &[(&str, &str)]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for p in pins {
        let known = !p.starts_with('/') || shortcuts.iter().any(|s| s.id == *p) || apps.iter().any(|a| a.0 == p);
        let app = if known { None } else { match_app("", p, apps) };
        let id = app.map_or(p.as_str(), |i| apps[i].0).to_string();
        if !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

/// The id under which a dropped program or entry is pinned: that of the app if it is in the list, or else its path.
pub fn id_of(s: &Shortcut, apps: &[(&str, &str)]) -> String {
    if let Some(a) = apps.iter().find(|a| same_id(a.0, &s.id)).or_else(|| apps.iter().find(|a| !s.program.is_empty() && a.1 == s.program)) {
        return a.0.to_string();
    }
    [&s.program, &s.file, &s.id].into_iter().find(|p| !p.is_empty()).cloned().unwrap_or_default()
}
/// Put an app among the pins, or to another place: before `next`, or after all others.
pub fn put_pin(list: &mut Vec<String>, id: &str, next: Option<&str>) {
    if next == Some(id) {
        return;
    }
    list.retain(|p| p != id);
    let at = next.and_then(|n| list.iter().position(|p| p == n)).unwrap_or(list.len());
    list.insert(at, id.to_string());
}

/// A window that names itself like something pinned belongs to that one, also when the list of apps leaves it out.
/// Apps in the list keep their own names.
pub fn own_shortcut<'a>(aumid: &str, shortcuts: &'a [Shortcut], apps: &[(&str, &str)]) -> Option<&'a str> {
    let s = shortcuts.iter().find(|s| same_id(&s.id, aumid))?;
    (!apps.iter().any(|a| same_id(a.0, aumid))).then_some(&s.id)
}

#[cfg(test)]
mod dropped {
    use super::*;
    #[test]
    fn a_dropped_program_is_the_app_that_is_known() {
        let apps = [("org.some.App.desktop", "/usr/bin/some"), ("other.desktop", "")];
        let s = |id: &str, program: &str, file: &str| Shortcut { id: id.into(), program: program.into(), file: file.into() };
        assert_eq!(id_of(&s("/usr/bin/some", "/usr/bin/some", "x"), &apps), "org.some.App.desktop");
        assert_eq!(id_of(&s("other", "", "/home/a/Desktop/other.desktop"), &apps), "other.desktop");
        // Not in the list: the program, and an entry with arguments by its file.
        assert_eq!(id_of(&s("/opt/p", "/opt/p", "/opt/p"), &apps), "/opt/p");
        assert_eq!(id_of(&s("/opt/p", "", "/home/a/p.desktop"), &apps), "/home/a/p.desktop");
        assert_eq!(id_of(&s("steam://rungameid/7", "", ""), &apps), "steam://rungameid/7");
    }
    #[test]
    fn a_pin_goes_before_the_next() {
        let mut v: Vec<String> = ["a", "b", "c"].map(String::from).to_vec();
        put_pin(&mut v, "x", Some("b"));
        put_pin(&mut v, "a", None);
        put_pin(&mut v, "c", Some("c"));
        put_pin(&mut v, "y", Some("not there"));
        assert_eq!(v, ["x", "b", "c", "a", "y"]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }
    fn ids(t: &[Task]) -> String {
        t.iter().map(|t| t.id.as_str()).collect()
    }
    #[test]
    fn steam_shortcuts_can_have_different_titles() {
        let id = "steam://rungameid/10";
        assert!(same_steam_game(id, "Game", id, "Game "));
        assert!(same_steam_game(id, "Game Edition", id, "Game: Edition"));
    }
    #[test]
    fn steam_games_can_share_a_title() {
        assert!(!same_steam_game("steam://rungameid/10", "Game", "steam://rungameid/20", "Game"));
    }
    #[test]
    fn shortcuts_without_a_steam_id_still_match_by_name() {
        let id = "steam://rungameid/10";
        assert!(same_steam_game("Shortcut", "Game", id, "Game"));
        assert!(!same_steam_game("Shortcut", "Other", id, "Game"));
    }
    #[test]
    fn a_message_shows_the_window_in_use() {
        assert_eq!(to_show(&[], 7), None);
        assert_eq!(to_show(&[1, 2], 7), Some(1));
        // Already in front: that one stays, instead of the next one coming or it being put away.
        assert_eq!(to_show(&[1], 1), Some(1));
        assert_eq!(to_show(&[1, 2], 2), Some(2));
    }
    #[test]
    fn apps_that_were_opened() {
        let t = |id: &str, windows: &[isize]| Task { id: id.into(), windows: windows.to_vec(), pinned: false };
        let before = [t("a", &[]), t("b", &[1]), t("c", &[2])];
        let now = [t("a", &[3]), t("b", &[1, 4]), t("c", &[]), t("d", &[5]), t("e", &[])];
        assert_eq!(opened(&before, &now).map(|t| t.id.as_str()).collect::<String>(), "ad");
        assert_eq!(opened(&now, &now).count(), 0);
    }
    #[test]
    fn pins_first_then_open_ones() {
        let mut o = vec![];
        let w = [(1, "x".to_string()), (2, "b".into()), (3, "y".into()), (4, "x".into())];
        let t = arrange(&mut o, &s(&["a", "b"]), &w, &[]);
        assert_eq!(ids(&t), "abxy");
        assert_eq!((t[2].windows.as_slice(), t[2].pinned, t[0].windows.len()), (&[1, 4][..], false, 0));
        // Moved by the user: the arrangement holds, a closed app leaves, a new pin finds its place.
        o = s(&["x", "a", "b", "y"]);
        let t = arrange(&mut o, &s(&["a", "c", "b"]), &w[..2], &[]);
        assert_eq!(ids(&t), "xacb");
        assert_eq!(ids(&arrange(&mut o, &s(&["a"]), &w, &s(&["x"]))), "aby");
    }
    #[test]
    fn a_screen_with_only_its_own_windows() {
        let w = [(1, "x".to_string()), (2, "b".into()), (3, "y".into()), (4, "x".into())];
        let all = arrange(&mut vec![], &s(&["a", "b"]), &w, &[]);
        let there = only(&all, false, |h| h == 3 || h == 4);
        assert_eq!(ids(&there), "xy");
        assert_eq!(there[0].windows, [4], "not the one on the other screen");
        let main = only(&all, true, |h| h == 1);
        assert_eq!((ids(&main).as_str(), main[1].windows.len()), ("abx", 0), "pins stay, without a mark");
    }
    #[test]
    fn a_window_goes_to_its_icon() {
        let bar = |screen, x| Places { screen, icons: vec![("a".into(), [x, 900, 32, 32]), ("b".into(), [x + 40, 900, 32, 32])], rest: [x + 80, 900, 32, 32] };
        let at = |w: &[(isize, &str, isize)], bars: &[Places]| homes(w.iter().copied(), bars).iter().map(|h| (h.window, h.screen, h.at[0])).collect::<Vec<_>>();
        let both = [bar(1, 100), bar(2, 2000)];
        assert_eq!(at(&[(10, "b", 1), (11, "b", 1), (12, "a", 2)], &both), [(10, 1, 140), (11, 1, 140), (12, 2, 2000)]);
        assert_eq!(at(&[(13, "z", 2)], &both), [(13, 2, 2080)], "no icon: still the bar, never the corner of the screen");
        assert_eq!(at(&[(14, "a", 2)], &both[..1]), [(14, 1, 100)], "no bar on its screen");
        assert_eq!(at(&[(15, "a", 1)], &[]), []);
    }
    #[test]
    fn a_helper_belongs_to_its_app() {
        let apps = [("steam.desktop", "/opt/steam/steam"), ("vpn.desktop", "/opt/vpn/vpn-launcher"), ("go.desktop", "/opt/go")];
        assert_eq!(match_app("", "/opt/steam/bin/cef/steamwebhelper", &apps), Some(0));
        assert_eq!(match_app("", "/opt/vpn/v5.1/vpn-client", &apps), Some(1));
        assert_eq!(match_app("", "/opt/steam/steamapps/common/World/steamworld", &apps), None, "a game is not Steam");
        assert_eq!(match_app("", "/opt/steam/steamreport", &apps), None, "next to the app, not below it");
        assert_eq!(match_app("", "/opt/other/gopher", &apps), None, "too short a name to go by");
    }
    #[test]
    fn pins_that_are_programs_are_exchanged() {
        let apps = [("web.desktop", "/opt/web/web"), ("steam.desktop", "/opt/steam/steam")];
        let shortcuts = [Shortcut { id: "hidden.desktop".into(), program: "/usr/bin/hidden".into(), file: "/usr/share/applications/hidden.desktop".into() }];
        let pins = s(&["web.desktop", "/opt/steam/bin/cef/steamwebhelper", "hidden.desktop", "gone.desktop", "/opt/other", "steam.desktop"]);
        let good = mend(&pins, &shortcuts, &apps);
        assert_eq!(good, s(&["web.desktop", "steam.desktop", "hidden.desktop", "gone.desktop", "/opt/other"]));
        assert_eq!(mend(&good, &shortcuts, &apps), good);
        assert_eq!(mend(&pins, &shortcuts, &[]), pins, "before the apps are known");
    }
    #[test]
    fn a_pin_outside_the_list_keeps_its_windows() {
        let apps = [("web.desktop", "/opt/web/web")];
        let shortcuts = ["web.desktop", "hidden.desktop"].map(|id| Shortcut { id: id.into(), ..Default::default() });
        assert_eq!(own_shortcut("hidden.desktop", &shortcuts, &apps), Some("hidden.desktop"));
        assert_eq!(own_shortcut("web.desktop", &shortcuts, &apps), None, "an app of its own");
        assert_eq!(own_shortcut("", &shortcuts, &apps), None);
        assert_eq!(own_shortcut("window:12", &shortcuts, &apps), None);
    }
    #[test]
    fn pins_that_come_late_still_lead() {
        let w = [(1, "c".to_string()), (2, "x".into()), (3, "a".into())];
        let mut o = vec![];
        arrange(&mut o, &[], &w, &[]);
        let pins = s(&["a", "b", "c"]);
        pins_first(&mut o, &pins);
        assert_eq!(ids(&arrange(&mut o, &pins, &w, &[])), "abcx");
    }
    #[test]
    fn media_owner_needs_one_task_even_with_several_windows() {
        let work = ("work.desktop", "browser-work.desktop", "/opt/apps/browser");
        let home = ("home.desktop", "browser-home.desktop", work.2);
        let windows = [work, home, work];
        assert_eq!(media_owner("Browser-WORK", windows.into_iter()), Some("work.desktop"));
        assert_eq!(media_owner("browser", windows.into_iter()), None);
        assert_eq!(media_owner(work.2, windows.into_iter()), None);
        assert_eq!(media_owner("BROWSER", [work, work].into_iter()), Some("work.desktop"));
        assert_eq!(media_owner("", [("task", "", "")].into_iter()), None);
    }

    #[test]
    fn whose_window() {
        let apps = [("brave.desktop", "/opt/brave/brave"), ("discord.desktop", "/home/a/Discord/Discord"), ("org.gnome.Nautilus.desktop", "/usr/bin/nautilus")];
        assert_eq!(match_app("org.gnome.Nautilus.desktop", "/usr/bin/other", &apps), Some(2));
        assert_eq!(match_app("Brave", "/other", &apps), Some(0));
        assert_eq!(match_app("window:7", "/usr/bin/nautilus", &apps), Some(2));
        assert_eq!(match_app("", "/home/a/Discord/app-1.0/Discord", &apps), Some(1));
        assert_eq!(match_app("", "/home/a/Discord/app-1.0/tool", &apps), None);
        assert_eq!(match_app("unknown", "/home/a/tool", &apps), None);
        assert_eq!(match_app("", "", &[("a", "")]), None);
    }
}
