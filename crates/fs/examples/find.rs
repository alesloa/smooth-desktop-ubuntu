//! What the crate knows about files, to look at: `cargo run -p smooth-fs --example find -- <what> <path> …`
//! `search <words> [folder]`, `about <files>`, `look <files>`, `size <folders>`, and `show <files>`: a window with their small
//! pictures.
use gtk::prelude::*;
use smooth_fs::preview::{self, Preview};
use smooth_fs::{info, search, thumbs, Cancel, Entry};
use smooth_kit::{glib, gtk, Window};
use std::path::{Path, PathBuf};
use std::time::Instant;

fn main() -> glib::ExitCode {
    let mut args = std::env::args().skip(1);
    let what = args.next().unwrap_or_default();
    let rest: Vec<String> = args.collect();
    let all: Vec<Entry> = rest.iter().filter_map(|p| Entry::read(Path::new(p)).ok()).collect();
    let (from, stop) = (Instant::now(), Cancel::default());
    match what.as_str() {
        "search" if !rest.is_empty() => {
            let q = search::Query::new(&rest[0], rest.get(1).map(Path::new));
            let (mut n, mut first) = (0, None);
            let end = search::find(&q, false, &stop, &mut |some| {
                first.get_or_insert(from.elapsed());
                some.iter().for_each(|e| println!("{}", e.path.display()));
                n += some.len();
            });
            eprintln!("{n} found, the first after {first:?}, all after {:?}, {end:?}", from.elapsed());
        }
        "about" => {
            for e in &all {
                println!("{}: {}, {}", e.name, info::kind(e), e.mime);
                for (name, value) in info::about(e) {
                    println!("    {name}: {value}");
                }
            }
        }
        "look" => {
            for e in &all {
                let from = Instant::now();
                println!("{}: {} ({:?})", e.name, said(&preview::load(e, 1000, &stop)), from.elapsed());
            }
        }
        "size" => {
            let t = info::measure(&rest.iter().map(PathBuf::from).collect::<Vec<_>>(), &stop, &mut |_| ());
            println!("{t:?} after {:?}", from.elapsed());
        }
        "show" => return show(all),
        _ => println!("search, about, look, size or show"),
    }
    glib::ExitCode::SUCCESS
}
fn said(p: &Preview) -> String {
    match p {
        Preview::Picture { pixels, w, h } => format!("picture {}×{} of {w}×{h}", pixels.width(), pixels.height()),
        Preview::Moving(all) => format!("{} pictures, {} ms each", all.len(), all[0].1),
        Preview::Text { text, lang, cut } => format!("text of {} letters, {lang:?}, cut: {cut}: {:?}", text.chars().count(), text.chars().take(40).collect::<String>()),
        Preview::Pages { pages, all } => format!("{} of {all} pages, {}×{}", pages.len(), pages[0].width(), pages[0].height()),
        Preview::Media { video, cover, title, artist, .. } => format!("{} {title:?} by {artist:?}, cover: {}", if *video { "film" } else { "music" }, cover.is_some()),
        Preview::Font(_) => "font".into(),
        Preview::Folder(all) => format!("folder of {}", all.len()),
        Preview::None => "nothing".into(),
    }
}
fn show(all: Vec<Entry>) -> glib::ExitCode {
    smooth_kit::run("io.github.alesloa.Smooth.Find", move |app, _, _| {
        let w = Window::new(app, "find", "Small pictures", "search", 1240, 860);
        let flow = gtk::FlowBox::builder().max_children_per_line(9).min_children_per_line(9).selection_mode(gtk::SelectionMode::None).valign(gtk::Align::Start).build();
        for e in &all {
            let col = gtk::Box::new(gtk::Orientation::Vertical, 4);
            let pic = gtk::Picture::builder().width_request(120).height_request(110).build();
            col.append(&pic);
            col.append(&gtk::Label::builder().label(&e.name).ellipsize(gtk::pango::EllipsizeMode::Middle).max_width_chars(14).build());
            flow.insert(&col, -1);
            let name = e.name.clone();
            let wait = thumbs::get(e, 120, move |t| match t {
                Some(t) => pic.set_paintable(Some(&t)),
                None => println!("no picture: {name}"),
            });
            // Nobody scrolls away here: it is wanted for as long as there is a window.
            std::mem::forget(wait);
        }
        w.set_body(&gtk::ScrolledWindow::builder().child(&flow).build());
        w.win.present();
    })
}
