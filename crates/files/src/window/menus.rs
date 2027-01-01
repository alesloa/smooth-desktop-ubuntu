//! Small menus of the window itself. Those for files are in `crate::menu`.
use super::half::Half;
use super::{names, Win};
use crate::{Cmd, Host, How};
use smooth_fs::Location;
use smooth_kit::gtk::{self, prelude::*};
use smooth_kit::icon;
use smooth_kit::menu::{self, Item, Row};
use std::rc::Rc;

/// A menu that may have hundreds of rows: an icon, a name and what it stands for.
pub fn long_menu<T: Clone + 'static>(on: &impl IsA<gtk::Widget>, all: Vec<(&'static str, String, T)>, pick: impl Fn(T) + 'static) {
    let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let scroll = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).propagate_natural_width(true).max_content_height(420).child(&list).build();
    let pop = gtk::Popover::builder().has_arrow(false).halign(gtk::Align::Start).position(gtk::PositionType::Bottom).child(&scroll).build();
    pop.add_css_class("smooth");
    pop.set_parent(on);
    let pick = Rc::new(pick);
    for (sign, name, what) in all {
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        line.append(&icon::label(sign, 16));
        line.append(&gtk::Label::builder().label(name).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::Middle).max_width_chars(44).build());
        let b = gtk::Button::builder().child(&line).build();
        b.add_css_class("row");
        let (pop, pick) = (pop.downgrade(), pick.clone());
        b.connect_clicked(move |_| {
            if let Some(p) = pop.upgrade() {
                p.popdown();
            }
            pick(what.clone());
        });
        list.append(&b);
    }
    pop.connect_closed(|p| {
        let p = p.clone();
        smooth_kit::glib::idle_add_local_once(move || p.unparent());
    });
    pop.popup();
}

/// For a place in the side pane, in the address or on a page. `more` comes before the last group.
pub fn place_menu(host: &Rc<dyn Host>, on: &gtk::Widget, x: f64, y: f64, at: &Location, more: Vec<Item<Cmd>>) {
    #[derive(Clone)]
    enum Pick {
        Go(How),
        Run(Cmd),
        Copy(String),
        Properties,
    }
    let mut rows: Vec<Row<Pick>> = vec![
        Item::new(names::open(), Pick::Go(How::Here)).sign("folder_open").into(),
        Item::new(names::open_tab(), Pick::Go(How::Tab { front: false })).sign("tab_add").into(),
        Item::new(names::open_side(), Pick::Go(How::Side)).sign("layout_column_two").into(),
        Item::new(names::open_window(), Pick::Go(How::Window)).sign("window_new").into(),
    ];
    if !more.is_empty() {
        rows.push(Row::Line);
        rows.extend(more.into_iter().map(|i| {
            let (sign, enabled, danger) = (i.sign, i.enabled, i.danger);
            let mut n = Item::new(i.text, Pick::Run(i.cmd.unwrap_or(Cmd::SelectNone))).enabled(enabled);
            (n.sign, n.danger) = (sign, danger);
            Row::Item(n)
        }));
    }
    if let Some(p) = at.folder() {
        rows.push(Row::Line);
        let pin = if smooth_fs::places::is_pinned(p) {
            Item::new(names::unpin(), Pick::Run(Cmd::Unpin(p.into()))).sign("pin_off")
        } else {
            Item::new(names::pin(), Pick::Run(Cmd::Pin(p.into()))).sign("pin")
        };
        rows.push(pin.into());
        rows.push(Item::new(names::copy_path(), Pick::Copy(p.to_string_lossy().into())).sign("link").into());
        rows.push(Item::new(names::properties(), Pick::Properties).sign("info").into());
    }
    let (host, at, clip) = (host.clone(), at.clone(), on.clipboard());
    menu::show(on, x, y, rows, move |p| match p {
        Pick::Go(how) => host.go(at.clone(), how),
        Pick::Run(c) => host.run(c),
        Pick::Copy(t) => clip.set_text(&t),
        Pick::Properties => {
            if let Some(e) = at.folder().and_then(|p| smooth_fs::Entry::read(p).ok()) {
                crate::props::open(&host.window(), vec![e])
            }
        }
    });
}

pub fn tab(win: &Rc<Win>, h: &Rc<Half>, id: u64, x: f64, y: f64) {
    #[derive(Clone)]
    enum Pick {
        New,
        Close,
        Others,
        Window,
        Side,
        Reopen,
    }
    let n = h.tabs.borrow().len();
    let rows = vec![
        Item::new(names::new_tab(), Pick::New).sign("add").keys(super::keymap::of("new_tab")).into(),
        Item::new(names::reopen_tab(), Pick::Reopen).sign("history").keys(super::keymap::of("reopen_tab")).enabled(!win.closed.borrow().is_empty()).into(),
        Row::Line,
        Item::new(names::open_side(), Pick::Side).sign("layout_column_two").into(),
        Item::new(names::move_window(), Pick::Window).sign("window_new").enabled(n > 1).into(),
        Row::Line,
        Item::new(names::close_others(), Pick::Others).enabled(n > 1).into(),
        Item::new(names::close_tab(), Pick::Close).sign("dismiss").keys(super::keymap::of("close_tab")).into(),
    ];
    let (win, half) = (win.clone(), h.clone());
    menu::show(&h.strip.root, x, y, rows, move |p| {
        let h = &half;
        match p {
            Pick::New => win.new_tab(h),
            Pick::Close => win.close_tab(h, id),
            Pick::Reopen => win.reopen(h),
            Pick::Window => win.tear_off(h, id),
            Pick::Side => {
                if let Some(t) = h.act(id) {
                    win.go(h, &t, t.place(), How::Side, vec![])
                }
            }
            Pick::Others => {
                let ids: Vec<_> = h.tabs.borrow().iter().map(|t| t.id).filter(|i| *i != id).collect();
                ids.into_iter().for_each(|i| win.close_tab(h, i));
            }
        }
    });
}
