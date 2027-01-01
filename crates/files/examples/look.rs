//! The look into a file without the file manager: `cargo run -p smooth-files --example look FOLDER [FILE]`. It lists the
//! folder. The space bar looks into the file that is chosen, and the pointer shows a bigger picture where it rests.
use files::look::{hover, QuickLook};
use files::{Cmd, Host, How};
use gtk::prelude::*;
use smooth_fs::{Entry, Location};
use smooth_kit::{glib, graphene, gtk, Window};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

struct Bench {
    win: gtk::Window,
    dir: PathBuf,
    all: Vec<Entry>,
    list: gtk::ListBox,
    look: RefCell<Option<QuickLook>>,
}
impl Bench {
    fn at(&self) -> Option<usize> {
        self.list.selected_row().map(|r| r.index() as usize)
    }
}
impl Host for Bench {
    fn window(&self) -> gtk::Window {
        self.win.clone()
    }
    fn location(&self) -> Location {
        Location::Folder(self.dir.clone())
    }
    fn selection(&self) -> Vec<Entry> {
        self.at().map(|i| self.all[i].clone()).into_iter().collect()
    }
    fn go(&self, to: Location, _how: How) {
        println!("go {to:?}");
    }
    fn run(&self, cmd: Cmd) {
        match (cmd, self.at(), self.look.borrow().clone()) {
            (Cmd::QuickLook, Some(i), Some(l)) => l.show(self.all.clone(), i),
            (c, ..) => println!("run {c:?} {:?}", self.selection().first().map(|e| e.name.clone())),
        }
    }
    fn toast(&self, text: &str) {
        println!("toast {text}");
    }
}

fn main() -> glib::ExitCode {
    smooth_kit::run("io.github.alesloa.Smooth.LookBench", |app, args, cwd| {
        let dir = cwd.join(args.first().map_or(".", String::as_str));
        let mut all: Vec<Entry> = std::fs::read_dir(&dir).into_iter().flatten().flatten().filter_map(|e| Entry::read(&e.path()).ok()).collect();
        all.sort_by(|a, b| a.name.cmp(&b.name));
        let w = Window::new(app, "look-bench", "Look", "eye", 900, 620);
        let list = gtk::ListBox::new();
        for e in &all {
            list.append(&gtk::Label::builder().label(&e.name).xalign(0.0).margin_start(12).height_request(28).build());
        }
        let scroll = gtk::ScrolledWindow::builder().child(&list).build();
        w.set_body(&scroll);
        let me = Rc::new(Bench { win: w.win.clone().upcast(), dir, all, list: list.clone(), look: RefCell::default() });
        let look = QuickLook::new(me.clone());
        me.look.replace(Some(look.clone()));
        let b = me.clone();
        look.place(move |e| {
            let row = b.list.row_at_index(b.all.iter().position(|x| x.path == e.path)? as i32)?;
            let r = row.compute_bounds(&b.win)?;
            Some(graphene::Rect::new(r.x() + 12.0, r.y(), 160.0, r.height()))
        });
        let b = me.clone();
        look.on_move(move |e| {
            let row = b.all.iter().position(|x| x.path == e.path).and_then(|i| b.list.row_at_index(i as i32));
            if let Some(r) = row {
                b.list.select_row(Some(&r));
                r.grab_focus();
            }
        });
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let b = me.clone();
        keys.connect_key_pressed(move |_, k, _, _| {
            if k == smooth_kit::gdk::Key::space {
                b.run(Cmd::QuickLook);
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        list.add_controller(keys);
        // Another file is chosen by a click while the card is open.
        let (b, l) = (me.clone(), look.clone());
        list.connect_row_selected(move |_, _| {
            if let Some(i) = b.at().filter(|_| l.is_open()) {
                l.show(b.all.clone(), i);
            }
        });
        let b = me.clone();
        hover(&list, move |_, y| b.list.row_at_y(y as i32).map(|r| b.all[r.index() as usize].clone()));
        w.win.present();
        if let Some(r) = args.get(1).and_then(|n| me.all.iter().position(|e| e.name == *n)).or(Some(0)).and_then(|i| list.row_at_index(i as i32)) {
            list.select_row(Some(&r));
            r.grab_focus();
        }
    })
}
