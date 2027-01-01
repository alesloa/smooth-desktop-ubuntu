//! The files of a folder without the rest of the window: `cargo run -p smooth-files --example view [FOLDER] [details|list|icons] [SIZE] [by-name|by-date|by-type] [sizes] [compact] [typing-filters] [race]`
//! What it asks the window for is printed. Opening a folder, going up, new names and moving files are done, but nothing
//! outside of the folder it was started with is opened or changed.
use files::view::FolderView;
use files::{Cmd, Host, How};
use gtk::prelude::*;
use smooth_fs::clip::{self, Clip};
use smooth_fs::listing::GroupBy;
use smooth_fs::prefs::{self, View};
use smooth_fs::{Entry, Location};
use smooth_kit::{fmt, gtk, task, Window};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

struct Small {
    top: PathBuf,
    win: gtk::Window,
    at: RefCell<Location>,
    view: RefCell<Option<FolderView>>,
}
impl Small {
    fn view(&self) -> FolderView {
        self.view.borrow().clone().expect("there from the start")
    }
    /// In the folder it was started with, also after all links on the way.
    fn may(&self, p: &Path) -> bool {
        let real = p.canonicalize().or_else(|_| p.parent().unwrap_or(p).canonicalize());
        let yes = real.is_ok_and(|r| r.starts_with(&self.top));
        if !yes {
            println!("left alone: {p:?}");
        }
        yes
    }
    fn show(&self, to: Location, select: Vec<PathBuf>) {
        if !to.folder().is_some_and(|f| f == self.top || self.may(f)) {
            return;
        }
        self.at.replace(to.clone());
        self.view().show(&to, select);
    }
}
impl Host for Small {
    fn window(&self) -> gtk::Window {
        self.win.clone()
    }
    fn location(&self) -> Location {
        self.at.borrow().clone()
    }
    fn selection(&self) -> Vec<Entry> {
        self.view().selection()
    }
    fn go(&self, to: Location, how: How) {
        println!("go {to:?} {how:?}");
        self.show(to, vec![]);
    }
    fn run(&self, cmd: Cmd) {
        println!("{cmd:?}");
        match cmd {
            Cmd::Open => {
                if let Some(e) = self.selection().into_iter().find(|e| e.folder) {
                    self.show(Location::Folder(e.path), vec![]);
                }
            }
            Cmd::Up => {
                let was = self.location();
                if let Some(up) = was.parent() {
                    self.show(up, was.folder().map(PathBuf::from).into_iter().collect());
                }
            }
            Cmd::RenameTo(p, new) if self.may(&p) && p.with_file_name(&new).symlink_metadata().is_err() => println!("{:?}", std::fs::rename(&p, p.with_file_name(new))),
            Cmd::Put { from, to, cut } if self.may(&to) && from.iter().all(|f| self.may(f)) => {
                for f in from {
                    let new = to.join(f.file_name().unwrap_or_default());
                    // The real ones ask. Here nothing is ever written over.
                    if new.symlink_metadata().is_ok() {
                        println!("there already: {new:?}");
                    } else {
                        println!("{:?}", if cut { std::fs::rename(&f, &new) } else { std::fs::copy(&f, &new).map(|_| ()) });
                    }
                }
            }
            Cmd::LinkTo { from, to } if self.may(&to) => {
                for f in from {
                    println!("{:?}", std::os::unix::fs::symlink(&f, to.join(f.file_name().unwrap_or_default())));
                }
            }
            _ => {}
        }
    }
    fn toast(&self, text: &str) {
        println!("toast {text}");
    }
}

fn main() -> gtk::glib::ExitCode {
    smooth_kit::run("io.github.alesloa.Smooth.FolderView", |app, args, cwd| {
        let w = Window::new(app, "view", "Files", "folder", 1100, 700);
        let top = args.first().map_or(cwd.clone(), |a| cwd.join(a));
        let top = top.canonicalize().unwrap_or(top);
        let host = Rc::new(Small { top: top.clone(), win: w.win.clone().upcast(), at: RefCell::new(Location::Home), view: RefCell::new(None) });
        let view = FolderView::new(host.clone());
        host.view.replace(Some(view.clone()));
        let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
        body.append(&view.widget());
        let foot = gtk::Label::builder().xalign(0.0).margin_start(12).margin_top(6).margin_bottom(6).build();
        body.append(&foot);
        let (begin, first) = (Instant::now(), Cell::new(true));
        view.on_count(move |n| {
            if !n.busy && first.replace(false) {
                println!("{} files after {} ms", n.all, begin.elapsed().as_millis());
            }
            foot.set_text(&format!("{} files, {} chosen, {}{}", n.all, n.chosen, fmt::size(n.bytes), if n.busy { ", reading" } else { "" }));
        });
        w.set_body(&body);
        host.show(Location::Folder(top), vec![]);
        let mut look = view.look();
        for a in args.iter().skip(1) {
            match a.as_str() {
                "details" => look.view = View::Details,
                "list" => look.view = View::List,
                "icons" => look.view = View::Icons,
                "by-name" => look.group = GroupBy::Name,
                "by-date" => look.group = GroupBy::Modified,
                "by-type" => look.group = GroupBy::Type,
                "sizes" => prefs::change(|s| s.folder_sizes = true),
                "race" => race(&view.widget()),
                "compact" => prefs::change(|s| s.compact = true),
                "typing-filters" => prefs::change(|s| s.typing_filters = true),
                z => look.zoom = z.parse().unwrap_or(look.zoom),
            }
        }
        view.set_look(look);
        let keys = gtk::EventControllerKey::new();
        let v = view.clone();
        let h = host.clone();
        keys.connect_key_pressed(move |_, k, _, mods| {
            let ctrl = mods.contains(gtk::gdk::ModifierType::CONTROL_MASK);
            match k {
                gtk::gdk::Key::x | gtk::gdk::Key::c if ctrl => clip::set(&Clip { paths: v.selection().into_iter().map(|e| e.path).collect(), cut: k == gtk::gdk::Key::x }),
                gtk::gdk::Key::v if ctrl => {
                    let (h, v) = (h.clone(), v.clone());
                    task::spawn(async move {
                        let (Some(c), Some(to)) = (clip::get().await, h.location().folder().map(Path::to_path_buf)) else { return };
                        v.select(c.paths.iter().filter_map(|p| p.file_name()).map(|n| to.join(n)).collect());
                        h.run(Cmd::Put { from: c.paths, to, cut: c.cut });
                    });
                }
                gtk::gdk::Key::F2 => v.rename(),
                gtk::gdk::Key::F5 => v.reload(),
                _ => return gtk::glib::Propagation::Proceed,
            }
            gtk::glib::Propagation::Stop
        });
        w.win.add_controller(keys);
        w.win.present();
        view.focus();
        // Keeps the host for as long as the window is there.
        w.win.connect_destroy(move |_| _ = &host);
    })
}

/// Scrolls through everything for some seconds, and says what a frame costs.
fn race(view: &gtk::Widget) {
    let from = Cell::new(0);
    let costs = Rc::new(RefCell::new(vec![]));
    view.add_tick_callback(move |view, clock| {
        let now = clock.frame_time();
        if from.get() == 0 {
            let (costs, begin) = (costs.clone(), Rc::new(Cell::new(Instant::now())));
            let b = begin.clone();
            clock.connect_before_paint(move |_| b.set(Instant::now()));
            clock.connect_after_paint(move |_| costs.borrow_mut().push(begin.get().elapsed()));
            from.set(now);
        }
        let s = (now - from.get()) as f64 / 1e6 - 2.0;
        let mut next = view.first_child();
        while let Some(w) = next {
            if let Some(a) = w.downcast_ref::<gtk::ScrolledWindow>().map(|w| w.vadjustment()).filter(|_| s > 0.0) {
                // Slow, then fast.
                a.set_value(if s < 2.5 { s * 1500.0 } else { s * 60000.0 } % a.upper());
            }
            next = w.first_child().filter(|_| !w.is::<gtk::ScrolledWindow>()).or_else(|| w.next_sibling());
        }
        if s < 5.0 {
            return gtk::glib::ControlFlow::Continue;
        }
        let mut c = costs.borrow().iter().skip(costs.borrow().len() / 3).map(|d| d.as_secs_f64() * 1000.0).collect::<Vec<_>>();
        c.sort_by(f64::total_cmp);
        println!("{} frames in 7 s, one costs {:.1} ms, 95 % under {:.1}, at most {:.1}", costs.borrow().len(), c[c.len() / 2], c[c.len() * 95 / 100], c[c.len() - 1]);
        gtk::glib::ControlFlow::Break
    });
}
