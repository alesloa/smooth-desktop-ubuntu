//! Opens the menus and the small windows of the file manager one by one, on files that are made up or given:
//! `cargo run -p smooth-files --example dialogs -- props FILE…`. Without a word it has a button for each of them.
//! `do copy FILE… FOLDER` is a real job, and so are `move`, `delete FILE…`, `trash FILE…`, `pack FILE… ARCHIVE`, `extract ARCHIVE FOLDER`.
use files::{chooser, jobs, menu, props, rename, sums, Cmd, Host, How};
use gtk::prelude::*;
use smooth_fs::drives::Drive;
use smooth_fs::ops::{self, Answer, Event, Outcome, Progress, Question, Trouble, Work};
use smooth_fs::prefs::Look;
use smooth_fs::{Entry, Location};
use smooth_kit::{async_channel, dialog, gtk, task, Window};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

struct Fake {
    win: gtk::Window,
    toasts: dialog::Toasts,
    at: RefCell<Location>,
    chosen: RefCell<Vec<Entry>>,
}
impl Host for Fake {
    fn window(&self) -> gtk::Window {
        self.win.clone()
    }
    fn location(&self) -> Location {
        self.at.borrow().clone()
    }
    fn selection(&self) -> Vec<Entry> {
        self.chosen.borrow().clone()
    }
    fn go(&self, to: Location, how: How) {
        self.toast(&format!("{} {how:?}", to.address()));
    }
    fn run(&self, cmd: Cmd) {
        println!("{cmd:?}");
        self.toast(&format!("{cmd:?}").chars().take(80).collect::<String>());
    }
    fn toast(&self, text: &str) {
        self.toasts.toast(text);
    }
}

const ALL: &[&str] = &[
    "file", "picture", "zip", "many", "folder", "empty", "trash", "trashed", "archive", "found", "drive", "new", "view", "sort", "more", "job", "jobs", "exists", "merge", "failed", "password",
    "delete", "forever", "props", "rights", "details", "several", "ring", "rename", "replace", "sums", "chooser",
];

fn file(name: &str) -> Entry {
    let folder = !name.contains('.');
    Entry {
        path: Path::new("/home/user/Pictures").join(name),
        name: name.into(),
        folder,
        mime: smooth_fs::entry::mime(name, folder),
        size: 2_400_000,
        modified: 1_798_000_000,
        mode: 0o644,
        ..Entry::default()
    }
}

fn open(what: &str, host: &Rc<Fake>, on: &gtk::Widget, given: &[PathBuf]) {
    let it: Rc<dyn Host> = host.clone();
    let given: Vec<Entry> = given.iter().filter_map(|p| Entry::read(p).ok()).collect();
    let (x, y, look) = (40.0, 60.0, Look::default());
    let mut at = Location::Folder("/home/user/Pictures".into());
    let chosen = match what {
        "file" => vec![file("Notes.md")],
        "picture" => vec![file("Ember.jpg")],
        "zip" => vec![file("Photos.zip")],
        "many" => vec![file("Ember.jpg"), file("Lagoon.jpg"), file("Rose.jpg")],
        "folder" => vec![file("Research")],
        "trashed" => vec![file("Old.txt")],
        "found" => vec![file("Peach.jpg")],
        "archive" => vec![file("Tide.jpg")],
        "delete" | "props" | "rights" | "details" | "sums" | "chooser" => vec![file("Ember.jpg")],
        "forever" | "several" => vec![file("Ember.jpg"), file("Research"), file("Notes.md")],
        "rename" | "replace" => ["Ember", "Lagoon", "Rose", "Peach", "Tide", "Dune", "Moss", "Fern", "Cove", "Iris", "Opal"].map(|n| file(&format!("{n}.jpg"))).into(),
        _ => vec![],
    };
    match what {
        "trash" | "trashed" => at = Location::Trash,
        "found" => at = Location::Recent,
        "archive" => at = Location::Archive { file: "/home/user/Photos.zip".into(), inside: String::new() },
        _ => {}
    }
    host.at.replace(at);
    host.chosen.replace(if given.is_empty() { chosen } else { given });
    let (win, chosen) = (host.window(), host.selection());
    match what {
        "job" => work(&win, 1, None),
        "jobs" => work(&win, 3, None),
        "exists" => work(&win, 1, Some(Trouble::Exists { old: Entry { size: 1_900_000, modified: 1_797_000_000, ..file("Ember.jpg") } })),
        "merge" => work(&win, 1, Some(Trouble::Exists { old: file("Research") })),
        "failed" => work(&win, 1, Some(Trouble::Failed { why: "Permission denied".into(), admin: true })),
        "password" => work(&win, 1, Some(Trouble::Password { wrong: true })),
        "delete" => {
            smooth_fs::prefs::change(|s| s.ask_before_trash = true);
            task::spawn(async move { println!("{}", jobs::may_delete(&win, &chosen, false).await) });
        }
        "forever" => {
            task::spawn(async move { println!("{}", jobs::may_delete(&win, &chosen, true).await) });
        }
        "props" | "rights" | "details" | "several" => props::open(&win, chosen),
        "ring" => props::open_drive(&win, &stick()),
        "rename" | "replace" => rename::open(&win, chosen),
        "sums" => sums::open(&win, chosen[0].clone()),
        "chooser" => chooser::open(&win, chosen),
        "new" => menu::new(&it, on),
        "view" => menu::view(&it, on, &look),
        "sort" => menu::sort(&it, on, x, y, &look),
        "more" => menu::more(&it, on, &look),
        "drive" => menu::drive(&it, on, x, y, &stick()),
        _ => menu::files(&it, on, x, y, &look),
    }
}
/// Jobs that only look like some. `trouble` comes in the middle.
fn work(win: &gtk::Window, n: u64, trouble: Option<Trouble>) {
    let app = win.application().expect("an app");
    for i in 0..n {
        let (tx, rx) = async_channel::unbounded();
        let (answers, next) = async_channel::unbounded();
        jobs::show(&app, rx, move |s| {
            println!("{s:?}");
            let _ = answers.try_send(s);
        });
        let trouble = trouble.clone();
        task::spawn(async move {
            let mut p = Progress {
                title: ["Copying 12 items to Photos", "Moving 3 items to Archive", "Extracting Photos.zip"][i as usize].into(),
                item: "Ember.jpg".into(),
                bytes_all: 4 << 30,
                items_all: 12,
                rate: 120e6,
                ..Progress::default()
            };
            let mut stopped = false;
            while p.bytes < p.bytes_all && !stopped {
                task_sleep(100).await;
                if !p.paused {
                    p.bytes = (p.bytes + (40 << 20) / (i + 1)).min(p.bytes_all);
                    p.items = p.bytes * 12 / p.bytes_all;
                    p.left = Some((p.bytes_all - p.bytes) / 120_000_000);
                }
                if let (Some(t), true) = (&trouble, p.bytes == 200 << 20) {
                    let name = if matches!(t, Trouble::Exists { old } if old.folder) {
                        "Research"
                    } else if matches!(t, Trouble::Password { .. }) {
                        "Photos.zip"
                    } else {
                        "Ember.jpg"
                    };
                    let item = Entry { path: Path::new("/media/user/Holiday").join(name), ..file(name) };
                    let _ = tx.try_send(Event::Ask(Question { item, trouble: t.clone(), more: true }));
                    while let Ok(s) = next.recv().await {
                        stopped = s == jobs::Say::Stop || s == jobs::Say::Answer(Answer::Stop, false) || s == jobs::Say::Answer(Answer::Stop, true);
                        if stopped || matches!(s, jobs::Say::Answer(..)) {
                            break;
                        }
                    }
                }
                while let Ok(s) = next.try_recv() {
                    match s {
                        jobs::Say::Pause(on) => p.paused = on,
                        jobs::Say::Stop => stopped = true,
                        _ => {}
                    }
                }
                let _ = tx.try_send(Event::Progress(p.clone()));
            }
            let _ = tx.try_send(Event::Done(Outcome { stopped, ..Outcome::default() }));
        });
    }
}
/// A job on real files, with everything that belongs to it.
fn real(what: &str, mut files: Vec<PathBuf>) {
    let work = match what {
        "delete" => Work::Delete(files),
        "trash" => Work::Trash(files),
        _ => {
            let Some(to) = files.pop() else { return };
            match what {
                "copy" => Work::Copy { from: files, to },
                "move" => Work::Move { from: files, to },
                "pack" => Work::Pack { from: files, to, password: None },
                "extract" => Work::Extract { file: files.remove(0), inside: vec![], to },
                _ => return,
            }
        }
    };
    task::spawn(async move { println!("{:?}", ops::run(work).await) });
}
async fn task_sleep(ms: u64) {
    gtk::glib::timeout_future(Duration::from_millis(ms)).await
}
/// For pictures: presses one of the buttons side by side in the window on top, and types into its first field.
fn press(what: &str) {
    let at = match what {
        "rights" | "replace" => 1,
        "details" => 2,
        _ => return,
    };
    fn all(w: &gtk::Widget, out: &mut Vec<gtk::Widget>) {
        out.push(w.clone());
        let mut c = w.first_child();
        while let Some(x) = c {
            all(&x, out);
            c = x.next_sibling();
        }
    }
    let mut found = vec![];
    gtk::Window::list_toplevels().iter().for_each(|w| all(w, &mut found));
    found.iter().filter(|w| w.has_css_class("mode")).nth(at).and_then(|w| w.downcast_ref::<gtk::ToggleButton>()).iter().for_each(|b| b.set_active(true));
    for (e, t) in found.iter().filter_map(|w| w.downcast_ref::<gtk::Entry>()).skip(1).zip(["e", "a"]) {
        e.set_text(t);
    }
}
fn stick() -> Drive {
    Drive {
        id: "stick".into(),
        name: "Holiday".into(),
        sign: "usb_stick",
        root: Some("/media/user/Holiday".into()),
        total: 64 << 30,
        free: 21 << 30,
        kind: "exfat".into(),
        removable: true,
        can_eject: true,
        can_unmount: true,
        ..Drive::default()
    }
}

fn main() -> gtk::glib::ExitCode {
    smooth_kit::run("io.github.alesloa.Smooth.Dialogs", |app, args, cwd| {
        let w = Window::new(app, "dialogs", "Dialogs", "apps", 900, 820);
        let all = gtk::FlowBox::builder().max_children_per_line(9).selection_mode(gtk::SelectionMode::None).valign(gtk::Align::Start).margin_start(12).margin_end(12).build();
        let toasts = dialog::Toasts::new(&all);
        w.set_body(&toasts.over);
        let host = Rc::new(Fake { win: w.win.clone().upcast(), toasts, at: RefCell::new(Location::Home), chosen: RefCell::default() });
        for what in ALL {
            let b = gtk::Button::with_label(what);
            let host = host.clone();
            b.connect_clicked(move |b| open(what, &host, b.upcast_ref(), &[]));
            all.append(&b);
        }
        w.win.present();
        jobs::start(app);
        if let [go, what, files @ ..] = &args[..] {
            if go == "do" {
                return real(what, files.iter().map(|f| cwd.join(f)).collect());
            }
        }
        if let Some((what, files)) = args.split_first() {
            let then = what.clone();
            let (what, files) = (what.clone(), files.iter().map(|f| cwd.join(f)).collect::<Vec<_>>());
            let on = all.child_at_index(0).and_then(|c| c.child()).expect("a button");
            // A menu needs a window that is there.
            gtk::glib::timeout_add_local_once(Duration::from_millis(400), move || open(&what, &host, &on, &files));
            gtk::glib::timeout_add_local_once(Duration::from_millis(1200), move || press(&then));
        }
    })
}
