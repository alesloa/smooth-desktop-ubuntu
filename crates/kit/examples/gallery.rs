//! Shows what there is in the kit: `cargo run -p smooth-kit --example gallery`
use gtk::prelude::*;
use smooth_kit::menu::{Item, Row};
use smooth_kit::{dialog, gtk, icon, menu, task, Window};

fn main() -> gtk::glib::ExitCode {
    smooth_kit::run("io.github.alesloa.Smooth.Gallery", |app, args, _| {
        let w = Window::new(app, "gallery", "Gallery", "apps", 900, 560);
        let col = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(14).margin_top(14).margin_start(14).margin_end(14).build();
        let tools = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        for s in [
            "arrow_left",
            "arrow_right",
            "arrow_up",
            "arrow_clockwise",
            "add",
            "cut",
            "copy",
            "clipboard_paste",
            "rename",
            "delete",
            "window_console",
            "search",
            "grid",
            "info",
            "more_horizontal",
            "folder",
            "hard_drive",
            "image",
            "document",
            "pulse_square",
            "gauge",
        ] {
            tools.append(&icon::button(s, s));
        }
        col.append(&tools);
        let title = gtk::Label::builder().label("CPU 10% 4.53 GHz").xalign(0.0).build();
        title.add_css_class("title");
        col.append(&title);
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        for (t, c) in [("Plain", ""), ("Primary", "primary"), ("Danger", "danger")] {
            let b = gtk::Button::with_label(t);
            if !c.is_empty() {
                b.add_css_class(c);
            }
            row.append(&b);
        }
        row.append(&gtk::Entry::builder().placeholder_text("A field").build());
        row.append(&gtk::Switch::builder().active(true).valign(gtk::Align::Center).build());
        row.append(&gtk::Switch::builder().valign(gtk::Align::Center).build());
        row.append(&gtk::ProgressBar::builder().fraction(0.6).valign(gtk::Align::Center).build());
        col.append(&row);
        let t = dialog::Toasts::new(&col);
        w.set_body(&t.over);
        w.win.present();
        if args.iter().any(|a| a == "toast") {
            t.toast("3 items copied");
        }
        if args.iter().any(|a| a == "menu") {
            menu::show(&col, 60.0, 130.0, rows(), |c: u8| println!("{c}"));
        }
        if args.iter().any(|a| a == "ask") {
            let win = w.win.clone();
            task::spawn(async move {
                let n =
                    dialog::ask(&win, "Delete 3 items for good?", "They do not go to the trash. This cannot be undone.", &[("Cancel", dialog::Kind::Plain), ("Delete", dialog::Kind::Danger)]).await;
                println!("{n:?}");
            });
        }
    })
}
fn rows() -> Vec<Row<u8>> {
    vec![
        Row::Bar(["cut", "copy", "rename", "delete"].map(|s| Item::new(s, 0).sign(s)).into()),
        Row::Line,
        Item::new("Open", 1).sign("folder_open").keys("Enter").into(),
        Item::more("Open with", vec![Item::new("Text Editor", 2).into(), Item::more("More", vec![Item::new("Browser", 6).into()]).into()]).sign("open").into(),
        Item::new("Hidden files", 3).checked(true).keys("Ctrl+H").into(),
        Item::new("Paste", 4).sign("clipboard_paste").keys("Ctrl+V").enabled(false).into(),
        Row::Line,
        Item::new("Delete", 5).sign("delete").danger().into(),
    ]
}
