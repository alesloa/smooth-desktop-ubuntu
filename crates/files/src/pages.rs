//! Places that are no folders: the start page and all drives.
use crate::side::{follow, on_menu, opens, usage};
use crate::window::names;
use crate::{drops, menu, Cmd, Host};
use smooth_fs::drives::{self, Drive};
use smooth_fs::places::{self, Place};
use smooth_fs::{icons, listing, open, Entry, Location};
use smooth_kit::gtk::{self, gio, prelude::*};
use smooth_kit::{fmt, glib, task, theme};
use std::rc::Rc;

/// Whether the window shows this place with `page` and not with a `FolderView`.
pub fn is(at: &Location) -> bool {
    matches!(at, Location::Home | Location::Computer)
}
pub fn page(host: Rc<dyn Host>, at: &Location) -> gtk::Widget {
    theme::add_css(css);
    let body = gtk::Box::builder().orientation(gtk::Orientation::Vertical).margin_start(16).margin_end(16).margin_top(6).margin_bottom(16).build();
    let root = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&body).build();
    root.add_css_class("list");
    let fill: fn(&gtk::Box, &Rc<dyn Host>) = if *at == Location::Home { home } else { computer };
    fill(&body, &host);
    let weak = body.downgrade();
    follow(&root, move || {
        let Some(b) = weak.upgrade() else { return };
        while let Some(c) = b.first_child() {
            b.remove(&c);
        }
        fill(&b, &host);
    });
    root.upcast()
}

fn head(text: &str) -> gtk::Label {
    let l = gtk::Label::builder().label(text).xalign(0.0).margin_top(14).margin_bottom(8).margin_start(8).build();
    l.add_css_class("heading");
    l
}
fn tiles() -> gtk::FlowBox {
    gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .homogeneous(true)
        .column_spacing(4)
        .row_spacing(4)
        .min_children_per_line(1)
        .max_children_per_line(12)
        .halign(gtk::Align::Fill)
        .build()
}
fn add(f: &gtk::FlowBox, w: &impl IsA<gtk::Widget>) {
    let c = gtk::FlowBoxChild::builder().child(w).focusable(false).build();
    f.append(&c);
}
fn picture(icon: &gtk::gdk::Paintable, size: i32) -> gtk::Image {
    gtk::Image::builder().paintable(icon).pixel_size(size).build()
}

fn home(body: &gtk::Box, host: &Rc<dyn Host>) {
    let (often, recent) = (gtk::Box::new(gtk::Orientation::Vertical, 0), gtk::Box::new(gtk::Orientation::Vertical, 0));
    body.append(&often);
    body.append(&recent);
    let used = places::frequent(12);
    // At the beginning there are none: the folders everybody has are better than an empty page.
    let more: Vec<_> = places::all().into_iter().filter_map(|p| p.at.folder().map(Into::into)).collect();
    let host = host.clone();
    task::spawn(async move {
        let dirs = task::background(move || {
            let mut all: Vec<Entry> = vec![];
            for p in used.iter().chain(&more) {
                if all.len() < 8 && !all.iter().any(|e| e.path == *p) {
                    all.extend(Entry::read(p).ok().filter(|e| e.folder));
                }
            }
            all
        });
        let dirs = dirs.await.unwrap_or_default();
        if !dirs.is_empty() {
            often.append(&head(names::frequent()));
            let f = tiles();
            dirs.iter().for_each(|e| add(&f, &folder(&host, e)));
            often.append(&f);
        }
        let files = task::background(|| {
            let mut all = vec![];
            _ = listing::read(&Location::Recent, false, &Default::default(), &mut |p| all.extend(p));
            all.sort_by_key(|e: &Entry| std::cmp::Reverse(e.accessed.max(e.modified)));
            all.truncate(20);
            all
        });
        let files = files.await.unwrap_or_default();
        if !files.is_empty() {
            // All of them, with everything one can do with files.
            let all = gtk::Button::builder().label(names::recent_files()).halign(gtk::Align::Start).margin_top(14).margin_bottom(4).build();
            all.add_css_class("heading");
            all.add_css_class("flat");
            opens(&all, &host, &Location::Recent);
            recent.append(&all);
            files.iter().for_each(|e| recent.append(&file(&host, e)));
        }
    });
}
fn folder(host: &Rc<dyn Host>, e: &Entry) -> gtk::Button {
    let at = Location::Folder(e.path.clone());
    let name = places::known_name(&e.path).map_or_else(|| e.name.clone(), Into::into);
    let all = gtk::Box::builder().spacing(12).build();
    all.append(&picture(&icons::of(e, 48, 2), 48));
    let text = gtk::Box::builder().orientation(gtk::Orientation::Vertical).valign(gtk::Align::Center).build();
    text.append(&gtk::Label::builder().label(&name).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::Middle).build());
    let dir = gtk::Label::builder().label(short(&e.path)).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::Middle).build();
    dir.add_css_class("note");
    text.append(&dir);
    all.append(&text);
    let b = tile(&all);
    opens(&b, host, &at);
    let to = (host.clone(), at.clone());
    drops::accept(&b, move || Some(to.clone()));
    let (h, p) = (host.clone(), Place { name, sign: "folder", at, own: false });
    on_menu(&b, move |w, x, y| menu::place(&h, w, x, y, &p));
    b
}
fn tile(w: &impl IsA<gtk::Widget>) -> gtk::Button {
    let b = gtk::Button::builder().child(w).width_request(230).build();
    b.add_css_class("tile");
    b
}
/// Where it is, without the home folder.
fn short(p: &std::path::Path) -> String {
    let dir = p.parent().unwrap_or(p);
    match dir.strip_prefix(glib::home_dir()) {
        Ok(r) if r.as_os_str().is_empty() => "~".into(),
        Ok(r) => format!("~/{}", r.display()),
        Err(_) => dir.to_string_lossy().into_owned(),
    }
}
fn file(host: &Rc<dyn Host>, e: &Entry) -> gtk::Button {
    let all = gtk::Box::builder().spacing(12).build();
    let small = picture(&icons::of(e, 24, 2), 24);
    if smooth_fs::thumbs::possible(e) {
        let weak = small.downgrade();
        let wait = smooth_fs::thumbs::get(e, 48, move |t| {
            if let Some((i, t)) = weak.upgrade().zip(t) {
                i.set_paintable(Some(&t))
            }
        });
        // Nobody waits for it once the page is gone.
        let wait = std::cell::RefCell::new(Some(wait));
        small.connect_destroy(move |_| _ = wait.take());
    }
    all.append(&small);
    all.append(&gtk::Label::builder().label(&e.name).xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::Middle).build());
    let dir = gtk::Label::builder().label(short(&e.path)).xalign(0.0).width_chars(18).max_width_chars(26).ellipsize(gtk::pango::EllipsizeMode::Middle).build();
    dir.add_css_class("dim");
    all.append(&dir);
    let when = gtk::Label::builder().label(fmt::friendly(e.accessed.max(e.modified))).xalign(1.0).width_chars(15).build();
    when.add_css_class("dim");
    all.append(&when);
    let b = gtk::Button::builder().child(&all).build();
    b.add_css_class("recent");
    let (h, it) = (host.clone(), e.clone());
    b.connect_clicked(move |_| {
        if let Err(e) = open::open(std::slice::from_ref(&it)) {
            h.toast(&e)
        }
    });
    let (h, it) = (host.clone(), e.clone());
    on_menu(&b, move |w, x, y| {
        #[derive(Clone)]
        enum Pick {
            Open,
            Folder,
            Properties,
        }
        use smooth_kit::menu::{show, Item, Row};
        let rows = vec![
            Item::new(names::open(), Pick::Open).sign("open_folder").into(),
            Item::new(names::open_location(), Pick::Folder).sign("folder_open").into(),
            Row::Line,
            Item::new(names::properties(), Pick::Properties).sign("info").into(),
        ];
        let (h, it, b) = (h.clone(), it.clone(), w.clone().downcast::<gtk::Button>());
        show(w, x, y, rows, move |p| match (p, it.path.parent()) {
            (Pick::Open, _) => b.iter().for_each(|b| b.emit_clicked()),
            (Pick::Folder, Some(dir)) => h.go(Location::Folder(dir.into()), Default::default()),
            (Pick::Properties, _) => crate::props::open(&h.window(), vec![it.clone()]),
            _ => {}
        });
    });
    b
}

fn computer(body: &gtk::Box, host: &Rc<dyn Host>) {
    let all = drives::all();
    for (name, far) in [(names::drives(), false), (names::network(), true)] {
        let some: Vec<_> = all.iter().filter(|d| d.network == far).collect();
        if some.is_empty() {
            continue;
        }
        body.append(&head(name));
        let f = tiles();
        some.into_iter().for_each(|d| add(&f, &drive(host, d)));
        body.append(&f);
    }
}
fn drive(host: &Rc<dyn Host>, d: &Drive) -> gtk::Button {
    let name = if d.network {
        "folder-remote"
    } else if d.removable {
        "drive-removable-media"
    } else {
        "drive-harddisk"
    };
    let all = gtk::Box::builder().spacing(12).build();
    all.append(&picture(&icons::lookup(&gio::ThemedIcon::new(name), 48, 2), 48));
    let text = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(4).valign(gtk::Align::Center).hexpand(true).build();
    text.append(&gtk::Label::builder().label(&d.name).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).build());
    let note = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).build();
    note.add_css_class("note");
    if d.total > 0 {
        text.append(&usage(d));
        note.set_text(&names::free_of(&fmt::size(d.free), &fmt::size(d.total)));
    } else {
        note.set_text(if d.root.is_none() { names::not_mounted() } else { &d.kind });
    }
    text.append(&note);
    all.append(&text);
    let b = tile(&all);
    b.add_css_class("big");
    match &d.root {
        Some(r) => {
            let at = Location::Folder(r.clone());
            opens(&b, host, &at);
            let to = (host.clone(), at);
            drops::accept(&b, move || Some(to.clone()));
        }
        None => {
            let (h, id) = (host.clone(), d.id.clone());
            b.connect_clicked(move |_| h.run(Cmd::Mount(id.clone())));
        }
    }
    let (h, d) = (host.clone(), d.clone());
    on_menu(&b, move |w, x, y| menu::drive(&h, w, x, y, &d));
    b
}

fn css(p: &theme::Pal) -> String {
    let c = theme::css;
    format!(
        "
.smooth button.tile {{ background: transparent; padding: 10px; border-radius: 10px; }}
.smooth button.tile:hover, .smooth button.recent:hover, .smooth button.flat:hover {{ background: {hover}; }}
.smooth button.tile:drop(active) {{ background: {chosen}; box-shadow: none; }}
.smooth button.tile.big progressbar.usage trough, .smooth button.tile.big progressbar.usage progress {{ min-height: 8px; border-radius: 4px; }}
.smooth button.recent {{ background: transparent; min-height: 36px; padding: 0 12px 0 10px; }}
.smooth button.flat {{ background: transparent; padding: 0 8px; }}
.smooth flowboxchild {{ padding: 0; background: transparent; outline: none; }}
",
        hover = c(p.hover),
        chosen = c(p.accent.alpha(0.3))
    )
}
