//! Shows a place with its icons, the side pane and the drives, and tells what changes: `model [address]`. With `--time` it
//! only reads the place and says how long that took. With `--mount` it connects to an address first and ejects it at the end.
use smooth_fs::listing::{self, GroupBy, Order};
use smooth_fs::{clip, drives, icons, open, places, prefs, Cancel, Entry, Location};
use smooth_kit::gtk::{self, glib, prelude::*};
use smooth_kit::{fmt, icon, task};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

fn main() -> glib::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let here = std::env::current_dir().unwrap_or_default();
    let at = args.iter().find(|a| !a.starts_with("--")).and_then(|a| Location::parse(a, &here)).unwrap_or(Location::Folder(here));
    if args.iter().any(|a| a == "--time") {
        time(&at);
        return glib::ExitCode::SUCCESS;
    }
    if args.iter().any(|a| a == "--mount") {
        gtk::init().expect("a screen");
        glib::MainContext::default().block_on(mount(&at.address()));
        return glib::ExitCode::SUCCESS;
    }
    smooth_kit::run("io.github.alesloa.Smooth.FsModel", move |app, _, _| show(app, &at))
}

fn time(at: &Location) {
    let (t, mut all, mut parts) = (Instant::now(), vec![], vec![]);
    let done = listing::read(at, false, &Cancel::default(), &mut |p| {
        parts.push((t.elapsed().as_millis(), p.len()));
        all.extend(p);
    });
    println!("{done:?}: {} in {:?}, parts (ms, number) {parts:?}", all.len(), t.elapsed());
    for e in all.iter().take(20) {
        println!("  {} | {} | {} | {} | {} | {:?}", e.name, e.mime, e.size, fmt::date(e.modified), e.path.display(), e.origin);
    }
    for (name, by, group) in [("name", listing::SortBy::Name, GroupBy::None), ("type", listing::SortBy::Type, GroupBy::Type), ("date", listing::SortBy::Modified, GroupBy::Modified)] {
        let t = Instant::now();
        listing::sort(&mut all, Order { by, ..Order::default() }, group);
        println!("sorted by {name} in {:?}", t.elapsed());
    }
}

async fn mount(uri: &str) {
    let tell = || drives::all().iter().for_each(|d| println!("  {} | {} | {:?} | network {} unmount {} eject {} | {}", d.id, d.name, d.root, d.network, d.can_unmount, d.can_eject, d.sign));
    let at = drives::mount_uri(uri, None).await;
    println!("{at:?}");
    tell();
    time(&at.map_or(Location::Uri(uri.into()), Location::Folder));
    time(&Location::Uri(uri.into()));
    let id = drives::all().into_iter().find(|d| d.can_unmount).map(|d| d.id).unwrap_or_default();
    println!("eject {id}: {:?}", drives::eject(&id, None).await);
    tell();
}

fn show(app: &gtk::Application, at: &Location) {
    let win = smooth_kit::Window::new(app, "fs-model", &at.title(), at.sign(), 1100, 760);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    row.set_margin_start(12);
    let side = gtk::Box::new(gtk::Orientation::Vertical, 6);
    side.set_width_request(260);
    row.append(&side);
    let fill = {
        let side = side.clone();
        move || {
            while let Some(c) = side.first_child() {
                side.remove(&c);
            }
            let line = |sign: &str, text: String| {
                let b = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                b.append(&icon::label(sign, 16));
                b.append(&gtk::Label::new(Some(&text)));
                side.append(&b);
            };
            places::all().into_iter().for_each(|p| line(p.sign, p.name));
            line("history", places::frequent(3).iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", "));
            drives::all().into_iter().for_each(|d| line(d.sign, format!("{} {} {}/{} {}", d.name, d.kind, fmt::size(d.free), fmt::size(d.total), if d.can_eject { "⏏" } else { "" })));
        }
    };
    fill();
    drives::on_change(fill.clone());
    places::on_change(fill);

    let files = gtk::FlowBox::builder().max_children_per_line(6).selection_mode(gtk::SelectionMode::None).valign(gtk::Align::Start).build();
    row.append(&gtk::ScrolledWindow::builder().child(&files).hexpand(true).vexpand(true).build());
    let (said, said2) = (gtk::Label::new(Some("nothing has changed")), gtk::Label::new(None));
    let all = Rc::new(RefCell::new(Vec::<Entry>::new()));
    let (tx, rx) = smooth_kit::async_channel::unbounded();
    let from = at.clone();
    task::background(move || listing::read(&from, prefs::look(&from).group != GroupBy::None, &Cancel::default(), &mut |p| _ = tx.send_blocking(p)));
    let (shown, list, place) = (files.clone(), all.clone(), at.clone());
    task::spawn(async move {
        while let Ok(p) = rx.recv().await {
            list.borrow_mut().extend(p);
        }
        let look = prefs::look_with(&place, &list.borrow());
        listing::sort(&mut list.borrow_mut(), look.order, look.group);
        for e in list.borrow().iter().take(60) {
            shown.append(&cell(e));
        }
    });
    let s = said.clone();
    let watch = listing::watch(
        at,
        || {},
        move |c| {
            println!("{} {c:?}", smooth_kit::glib::DateTime::now_local().and_then(|t| t.format("%T.%f")).unwrap_or_default());
            s.set_text(&format!("{c:?}"));
        },
    );
    win.win.connect_destroy(move |_| _ = &watch);

    let tools = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    for (name, cut) in [("Copy", Some(false)), ("Cut", Some(true)), ("Paste", None)] {
        let b = gtk::Button::with_label(name);
        let (all, s, at) = (all.clone(), said2.clone(), at.clone());
        b.connect_clicked(move |_| match cut {
            Some(cut) => clip::set(&clip::Clip { paths: all.borrow().iter().take(2).map(|e| e.path.clone()).collect(), cut }),
            None => {
                let (s, at) = (s.clone(), at.clone());
                task::spawn(async move {
                    let text = match clip::get().await {
                        Some(c) => format!("{c:?}"),
                        None => format!("{:?}", clip::paste_data(at.folder().unwrap_or(std::path::Path::new("/nowhere"))).await),
                    };
                    s.set_text(&text);
                    println!("{text}");
                });
            }
        });
        tools.append(&b);
    }
    for name in ["Open", "Terminal"] {
        let b = gtk::Button::with_label(name);
        let (all, s, at) = (all.clone(), said2.clone(), at.clone());
        b.connect_clicked(move |_| {
            let done = match name {
                "Open" => open::open(&all.borrow().iter().filter(|e| &*e.mime == "text/plain").cloned().collect::<Vec<_>>()),
                _ => open::terminal(at.folder().unwrap_or(std::path::Path::new("/"))),
            };
            s.set_text(&format!("{name}: {done:?}"));
        });
        tools.append(&b);
    }
    tools.append(&said);
    tools.append(&said2);
    let body = gtk::Box::new(gtk::Orientation::Vertical, 8);
    body.append(&row);
    body.append(&tools);
    win.set_body(&body);
    win.win.present();
}
fn cell(e: &Entry) -> gtk::Widget {
    let over = gtk::Overlay::new();
    over.set_child(Some(&gtk::Image::builder().paintable(&icons::of(e, 64, 1)).pixel_size(64).build()));
    if let Some(b) = icons::badge(e, 24, 1) {
        over.add_overlay(&gtk::Image::builder().paintable(&b).pixel_size(24).halign(gtk::Align::Start).valign(gtk::Align::End).build());
    }
    let b = gtk::Box::new(gtk::Orientation::Vertical, 2);
    b.append(&over);
    b.append(&gtk::Label::builder().label(&e.name).ellipsize(gtk::pango::EllipsizeMode::Middle).max_width_chars(14).build());
    b.append(&gtk::Label::builder().label(&listing::group(e, GroupBy::Type).1).css_classes(["dim"]).ellipsize(gtk::pango::EllipsizeMode::End).max_width_chars(14).build());
    b.upcast()
}
