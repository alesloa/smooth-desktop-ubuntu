//! What is kept on the disk, in a home folder of its own. One test alone, because the folders come from the environment.
use smooth_fs::listing::{self, GroupBy, Order, SortBy};
use smooth_fs::prefs::{self, View};
use smooth_fs::{open, places, trash, Cancel, Entry, Location};
use smooth_kit::gio::prelude::*;
use smooth_kit::glib;
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

fn wait(done: impl Fn() -> bool) -> bool {
    let (t, ctx) = (Instant::now(), glib::MainContext::default());
    while !done() && t.elapsed() < Duration::from_secs(3) {
        ctx.iteration(false);
        std::thread::sleep(Duration::from_millis(2));
    }
    done()
}
fn names() -> Vec<String> {
    places::all().into_iter().map(|p| p.name).collect()
}
fn read(at: &Location) -> Vec<smooth_fs::Entry> {
    let mut all = vec![];
    listing::read(at, false, &Cancel::default(), &mut |p| all.extend(p)).unwrap();
    all
}

#[test]
fn a_home_folder_of_its_own() {
    let home = std::env::temp_dir().join(format!("smooth-fs-model-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let dir = |p: &str| {
        let d = home.join(p);
        std::fs::create_dir_all(&d).unwrap();
        d
    };
    let (config, data) = (dir("config"), dir("data"));
    let folders = ["Desktop", "Downloads", "Music", "Pictures"].map(|n| (n, dir(n)));
    let text: String = folders.iter().map(|(n, p)| format!("XDG_{}_DIR=\"{}\"\n", if *n == "Downloads" { "DOWNLOAD".into() } else { n.to_uppercase() }, p.display())).collect();
    std::fs::write(config.join("user-dirs.dirs"), text).unwrap();
    for (k, v) in [("HOME", &home), ("XDG_CONFIG_HOME", &config), ("XDG_DATA_HOME", &data), ("SMOOTH_HOME", &dir("smooth"))] {
        std::env::set_var(k, v);
    }
    let at = |p: &str| Location::Folder(home.join(p));

    // Pins: known folders are there by themselves, can be moved and taken away, and the bookmarks of GTK count.
    let marks = dir("config/gtk-3.0").join("bookmarks");
    let shared = format!("file://{}/Music\nfile://{}/work Job\n", home.display(), home.display());
    std::fs::write(&marks, &shared).unwrap();
    assert_eq!(names(), ["Home", "Recent files", "Desktop", "Downloads", "Pictures", "Music", "Job", "Trash", "This PC"]);
    let heard = Rc::new(Cell::new(0));
    let h = heard.clone();
    places::on_change(move || h.set(h.get() + 1));
    let new = dir("new one");
    places::pin(&new, Some(6));
    places::pin(&home.join("Downloads"), None);
    assert_eq!(names(), ["Home", "Recent files", "Desktop", "Pictures", "Music", "new one", "Job", "Downloads", "Trash", "This PC"]);
    places::unpin(&home.join("Desktop"));
    places::unpin(&home.join("Music"));
    places::unpin(&new);
    assert!(!places::is_pinned(&new) && !places::is_pinned(&home.join("Music")) && places::is_pinned(&home.join("Pictures")));
    assert_eq!(names(), ["Home", "Recent files", "Pictures", "Job", "Downloads", "Trash", "This PC"]);
    places::pin(&home.join("Desktop"), None);
    assert_eq!(names()[5], "Desktop", "one that was taken away comes back");
    assert!(heard.get() >= 6);
    assert_eq!(std::fs::read_to_string(&marks).unwrap(), shared, "a test leaves the real bookmarks alone");

    // Looks: by the kind of folder, by what is in it, and by what somebody picked.
    assert_eq!(prefs::look(&at("Downloads")).order, Order { by: SortBy::Modified, down: true, folders_first: true });
    assert_eq!((prefs::look(&at("Pictures/2026")).view, prefs::look(&at("work")).view), (View::Icons, View::Details));
    for i in 0..5 {
        std::fs::write(new.join(format!("{i}.jpg")), "").unwrap();
    }
    assert_eq!(prefs::look_with(&at("new one"), &read(&at("new one"))).view, View::Icons);
    let look = prefs::Look { view: View::List, group: GroupBy::Type, ..prefs::look(&at("work")) };
    prefs::set_look(&at("work"), &look);
    assert_eq!(prefs::look(&at("work")), look);
    assert_eq!(prefs::look(&at("work/below")).view, View::List);
    places::used(&new);
    places::used(&new);
    places::used(&home.join("Pictures"));
    places::used(&home.join("is not there"));
    assert_eq!(places::frequent(5), [new.clone(), home.join("Pictures")]);
    let told = Rc::new(Cell::new(0));
    let t = told.clone();
    prefs::on_change(move |s| t.set(s.side_width));
    prefs::change(|s| s.side_width = 300);
    assert_eq!((prefs::settings().side_width, told.get()), (300, 300));
    let kept = home.join("smooth/apps");
    assert!(wait(|| kept.join("files-folders.toml").exists() && kept.join("files.toml").exists()));
    let all = std::fs::read_to_string(kept.join("files-folders.toml")).unwrap();
    assert!(all.contains("new one") && all.contains("type"), "{all}");
    // Another thread has nothing in memory and reads the files.
    let (a, l) = (at("work"), look.clone());
    std::thread::spawn(move || assert_eq!((prefs::look(&a), prefs::settings().side_width), (l, 300))).join().unwrap();

    // The trash and the recent files.
    assert!(trash::is_empty());
    let (files, info) = (dir("data/Trash/files"), dir("data/Trash/info"));
    let changed = Rc::new(Cell::new(false));
    let c = changed.clone();
    let _watch = listing::watch(&Location::Trash, || {}, move |_| c.set(true)).unwrap();
    std::fs::write(files.join("x.txt"), "gone").unwrap();
    std::fs::write(info.join("x.txt.trashinfo"), "[Trash Info]\nPath=/a/old%20name.txt\nDeletionDate=2026-07-15T10:20:30\n").unwrap();
    assert!(wait(|| changed.get()));
    assert!(!trash::is_empty());
    let all = trash::list(&Cancel::default());
    let e = all.iter().find(|e| e.path == files.join("x.txt")).unwrap();
    assert_eq!((e.name.as_str(), e.origin.as_deref()), ("old name.txt", Some(Path::new("/a/old name.txt"))));

    let mut list = glib::BookmarkFile::new();
    for (i, n) in ["0.jpg", "1.jpg", "gone.jpg", "2.jpg"].iter().enumerate() {
        let uri = glib::filename_to_uri(new.join(n), None).unwrap();
        list.set_mime_type(&uri, "image/jpeg");
        list.add_application(&uri, Some("test"), Some("test %u"));
        let day = glib::DateTime::from_unix_utc(1_700_000_000 + i as i64).unwrap();
        list.set_modified_date_time(&uri, &day);
        list.set_visited_date_time(&uri, &day);
        list.set_is_private(&uri, *n == "1.jpg");
    }
    list.to_file(data.join("recently-used.xbel")).unwrap();
    let recent: Vec<PathBuf> = read(&Location::Recent).into_iter().map(|e| e.path).collect();
    assert_eq!(recent, [new.join("2.jpg"), new.join("0.jpg")], "the newest first, without those that are gone or private");

    // The usual app, and all files for one app in one go.
    let (said, apps) = (home.join("said"), dir("data/applications"));
    for n in ["One", "Two"] {
        let tool = home.join(n);
        std::fs::write(&tool, format!("#!/bin/sh\necho {n} $# >> '{}'\n", said.display())).unwrap();
        std::fs::set_permissions(&tool, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        std::fs::write(apps.join(format!("{n}.desktop")), format!("[Desktop Entry]\nType=Application\nName={n}\nExec={} %F\nMimeType=image/jpeg;\n", tool.display())).unwrap();
    }
    let usual = || open::apps("image/jpeg").first().map(|a| a.name().to_string());
    assert!(wait(|| open::all_apps().iter().filter(|a| ["One", "Two"].contains(&a.name().as_str())).count() == 2));
    for n in ["One", "Two"] {
        let app = open::all_apps().into_iter().find(|a| a.name() == n).unwrap();
        open::set_usual(&app, "image/jpeg").unwrap();
        assert!(wait(|| usual().as_deref() == Some(n)), "{:?}", usual());
    }
    let pictures: Vec<Entry> = read(&at("new one"));
    assert!(pictures.iter().all(open::can_open));
    open::open(&pictures).unwrap();
    assert!(wait(|| std::fs::read_to_string(&said).is_ok_and(|t| t == "Two 5\n")), "{:?}", std::fs::read_to_string(&said));
    let one = open::apps("image/jpeg").into_iter().find(|a| a.name() == "One").unwrap();
    open::open_with(&one, &pictures[..2]).unwrap();
    assert!(wait(|| std::fs::read_to_string(&said).is_ok_and(|t| t == "Two 5\nOne 2\n")), "{:?}", std::fs::read_to_string(&said));
    std::fs::remove_dir_all(home).unwrap();
}
