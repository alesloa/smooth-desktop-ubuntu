//! The folder view as the window uses it. It needs a display, but opens no window; without one there is nothing to test.
use files::view::{Count, FolderView};
use files::{Cmd, Host, How};
use smooth_fs::listing::{GroupBy, SortBy};
use smooth_fs::prefs::View;
use smooth_fs::{Entry, Location};
use smooth_kit::gtk::prelude::*;
use smooth_kit::{glib, gtk};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

struct Nobody(RefCell<Vec<Cmd>>);
impl Host for Nobody {
    fn window(&self) -> gtk::Window {
        gtk::Window::new()
    }
    fn location(&self) -> Location {
        Location::Home
    }
    fn selection(&self) -> Vec<Entry> {
        vec![]
    }
    fn go(&self, _: Location, _: How) {}
    fn run(&self, cmd: Cmd) {
        self.0.borrow_mut().push(cmd)
    }
    fn toast(&self, _: &str) {}
}
/// Lets everything happen until `done`, or fails.
#[track_caller]
fn until(what: &str, done: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < end, "waited in vain: {what}");
        glib::MainContext::default().iteration(false);
        std::thread::sleep(Duration::from_millis(1));
    }
}
fn names(all: Vec<Entry>) -> Vec<String> {
    all.into_iter().map(|e| e.name).collect()
}

#[test]
fn a_folder_from_the_first_look_to_its_end() {
    let dir = std::env::temp_dir().join(format!("smooth-view-{}", std::process::id()));
    let at = dir.join("files");
    std::fs::create_dir_all(at.join("sub")).unwrap();
    for (n, size) in [("b 10.txt", 3), ("b 2.txt", 5), ("a.png", 1), (".hidden", 1)] {
        std::fs::write(at.join(n), vec![b'x'; size]).unwrap();
    }
    std::env::set_var("SMOOTH_HOME", dir.join("home"));
    if gtk::init().is_err() {
        return std::fs::remove_dir_all(dir).unwrap();
    }
    smooth_kit::start();
    let host = Rc::new(Nobody(RefCell::default()));
    let v = FolderView::new(host);
    let last = Rc::new(Cell::new(Count::default()));
    let l = last.clone();
    v.on_count(move |c| l.set(c));
    let is = |want: &[&str]| names(v.entries()) == want;

    // What was asked for before it is there is chosen once it is.
    v.show(&Location::Folder(at.clone()), vec![at.join("b 2.txt")]);
    until("the files, folders first and numbers by their value", || is(&["sub", "a.png", "b 2.txt", "b 10.txt"]));
    until("the count", || last.get() == Count { all: 4, chosen: 1, bytes: 5, busy: false });
    assert_eq!(names(v.selection()), ["b 2.txt"]);

    v.filter("B ");
    until("only what has it in its name", || is(&["b 2.txt", "b 10.txt"]));
    assert_eq!(names(v.selection()), ["b 2.txt"]);
    v.filter("");
    v.select_other();
    assert_eq!(names(v.selection()), ["sub", "a.png", "b 10.txt"]);
    v.select_all();
    assert_eq!(v.selection().len(), 4);

    let mut look = v.look();
    (look.view, look.order.by, look.order.down) = (View::Details, SortBy::Size, true);
    v.set_look(look.clone());
    until("the biggest first", || is(&["sub", "b 2.txt", "b 10.txt", "a.png"]));
    look.group = GroupBy::Type;
    v.set_look(look);
    until("groups lose nothing", || v.entries().len() == 4);

    // The selection outlives changes of the folder, and something that is still to come is taken when it comes.
    v.select(vec![at.join("b 2.txt")]);
    std::fs::write(at.join("c.txt"), "new").unwrap();
    until("a new file", || v.entries().len() == 5);
    assert_eq!(names(v.selection()), ["b 2.txt"]);
    v.select(vec![at.join("d.txt")]);
    std::fs::write(at.join("d.txt"), "pasted").unwrap();
    until("the pasted one is chosen", || names(v.selection()) == ["d.txt"]);
    std::fs::remove_file(at.join("d.txt")).unwrap();
    until("a file that went is not chosen", || v.entries().len() == 5 && v.selection().is_empty());

    // Another place at once after the first: nothing of the first comes late.
    v.show(&Location::Folder(at.clone()), vec![]);
    v.show(&Location::Folder(at.join("sub")), vec![]);
    until("an empty folder", || !last.get().busy);
    for _ in 0..50 {
        glib::MainContext::default().iteration(false);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(v.entries().is_empty());
    back(&v, &dir.join("many"), || last.get().busy);
    gone(&v, &at);
    std::fs::remove_dir_all(dir).unwrap();
}
/// The way back leads to where it was scrolled, also when the files come in parts.
fn back(v: &FolderView, at: &Path, busy: impl Fn() -> bool) {
    std::fs::create_dir_all(at).unwrap();
    (0..900).for_each(|i| std::fs::write(at.join(format!("{i}.txt")), "").unwrap());
    let w = v.widget();
    w.measure(gtk::Orientation::Horizontal, -1);
    w.allocate(700, 500, -1, None);
    v.show(&Location::Folder(at.into()), vec![]);
    v.scroll_back(1000.0);
    until("all of them", || v.entries().len() == 900 && !busy());
    assert_eq!(v.scroll(), 1000.0);
}
fn gone(v: &FolderView, at: &Path) {
    let away: PathBuf = at.with_file_name("moved");
    v.show(&Location::Folder(at.into()), vec![]);
    until("it is there", || !v.entries().is_empty());
    std::fs::rename(at, away).unwrap();
    until("it is gone", || v.entries().is_empty());
}
