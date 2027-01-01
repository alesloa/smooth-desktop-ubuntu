//! A made-up screen for screen readers, to try `access` without the shell: it prints what it is asked for and does it.
//! `cargo run -p smooth-platform --example access`; every line on its input is announced.
use smooth_core::rect;
use smooth_platform::access::{self, Ask, Kind, Node, Window};
use std::sync::{mpsc, Arc};

fn main() {
    let node = |id: usize, parent: usize, name: &str, kind: Kind, x: f32| {
        let r = if parent == 0 { rect(100.0, 100.0, 600.0, 80.0) } else { rect(100.0 + x, 110.0, 60.0, 60.0) };
        Node { id, parent, name: name.into(), kind, r, value: 0.0, text: String::new(), caret: 0, anchor: 0, secret: false, hidden: false }
    };
    let mut w = Window {
        id: 1,
        active: false,
        focus: 0,
        nodes: vec![
            node(1, 0, "Quick settings", Kind::Group, 0.0),
            node(2, 1, "Add a row", Kind::Button, 10.0),
            node(3, 1, "Wi-Fi, home", Kind::Toggle(true), 80.0),
            node(4, 1, "Dark", Kind::Radio(false), 150.0),
            node(5, 1, "Volume", Kind::Slider, 220.0),
            node(6, 1, "Search", Kind::Field, 290.0),
        ],
    };
    w.nodes[4].value = 0.4;
    let (tx, rx) = mpsc::channel();
    let post = tx.clone();
    access::start(Arc::new(move |(_, id, ask)| drop(post.send((id, ask)))));
    access::show(vec![w.clone()]);
    std::thread::spawn(move || std::io::stdin().lines().map_while(Result::ok).for_each(|l| drop(tx.send((0, Ask::Text(l))))));
    while let Ok((id, ask)) = rx.recv() {
        println!("asked: {id} {ask:?}");
        let more = w.nodes.len() + 1;
        let Some(n) = w.nodes.iter_mut().find(|n| n.id == id) else {
            if let Ask::Text(t) = ask {
                access::announce(1, &t);
            }
            continue;
        };
        let mut row = false;
        match (ask, n.kind) {
            (Ask::Press, Kind::Toggle(on)) => n.kind = Kind::Toggle(!on),
            (Ask::Press, Kind::Radio(_)) => n.kind = Kind::Radio(true),
            (Ask::Press, _) => row = true,
            (Ask::Value(v), _) => n.value = v,
            (Ask::Text(t), _) => {
                n.caret = t.chars().count();
                n.anchor = n.caret;
                n.text = t;
            }
            (Ask::Focus, _) => {
                w.focus = id;
                w.active = true;
            }
        }
        if row {
            w.nodes.push(node(more, 1, &format!("Row {more}"), Kind::Button, 360.0));
        }
        access::show(vec![w.clone()]);
    }
}
