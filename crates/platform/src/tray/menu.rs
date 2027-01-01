//! The menu a program has for its icon, as it sends it over the bus (`com.canonical.dbusmenu`).
use super::picture;
use crate::image::{self, Pixels};
use gio::prelude::*;
use glib::Variant;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const INTERFACE: &str = "com.canonical.dbusmenu";
/// How long a program may take to answer. A menu that comes later than this comes as a surprise.
const PATIENCE: i32 = 1000;
/// Menus nest a few levels at most; a deeper one goes round in circles.
const DEEPEST: usize = 16;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Mark {
    #[default]
    None,
    Check(bool),
    /// One of several.
    Radio(bool),
}
/// A line of a menu.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MenuItem {
    /// What `choose` wants to know.
    pub id: i32,
    pub label: String,
    pub enabled: bool,
    /// Only a line between others.
    pub separator: bool,
    pub mark: Mark,
    pub image: Option<Arc<Pixels>>,
    pub submenu: Option<Vec<MenuItem>>,
}

/// `_File` is File with a key to press, and `__` is one underscore. Line breaks have no place in a menu of ours.
fn label(s: &str) -> String {
    let s = crate::util::beginning(s);
    let plain: Vec<String> = s.split("__").map(|p| p.replace('_', "")).collect();
    plain.join("_").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Reads one node of a layout, `(ia{sv}av)`. `None` for what is not to be seen.
fn item(node: &Variant, picture: &dyn Fn(&glib::VariantDict) -> Option<Pixels>, depth: usize) -> Option<MenuItem> {
    if node.type_().as_str() != "(ia{sv}av)" || depth > DEEPEST {
        return None;
    }
    let p = glib::VariantDict::new(Some(&node.child_value(1)));
    let text = |k: &str| p.lookup::<String>(k).ok().flatten().unwrap_or_default();
    let on = |k: &str| p.lookup::<bool>(k).ok().flatten();
    if on("visible") == Some(false) {
        return None;
    }
    let children = node.child_value(2);
    let ticked = p.lookup::<i32>("toggle-state").ok().flatten() == Some(1);
    Some(MenuItem {
        id: node.child_value(0).get()?,
        label: label(&text("label")),
        enabled: on("enabled") != Some(false),
        separator: text("type") == "separator",
        mark: match text("toggle-type").as_str() {
            "checkmark" => Mark::Check(ticked),
            "radio" => Mark::Radio(ticked),
            _ => Mark::None,
        },
        image: picture(&p).map(Arc::new),
        submenu: (text("children-display") == "submenu" || children.n_children() > 0).then(|| tidy(children.iter().filter_map(|c| item(&c.as_variant()?, picture, depth + 1)).collect())),
    })
}
/// What is hidden leaves lines with nothing between them.
fn tidy(all: Vec<MenuItem>) -> Vec<MenuItem> {
    let mut v: Vec<MenuItem> = vec![];
    for i in all {
        if !i.separator || v.last().is_some_and(|l| !l.separator) {
            v.push(i);
        }
    }
    if v.last().is_some_and(|l| l.separator) {
        v.pop();
    }
    v
}
/// Submenus with nothing in them yet. Many are only filled when they are about to be seen.
fn unfilled(all: &[MenuItem], into: &mut Vec<i32>) {
    for i in all {
        match &i.submenu {
            Some(s) if s.is_empty() => into.push(i.id),
            Some(s) => unfilled(s, into),
            None => {}
        }
    }
}

/// Ask a program for its menu, and wait for it. `None` if it has none or does not answer.
pub fn read(bus: &gio::DBusConnection, owner: &str, path: &str, folder: &str) -> Option<Vec<MenuItem>> {
    let ask = |method: &str, args: Variant| bus.call_sync(Some(owner), path, INTERFACE, method, Some(&args), None, gio::DBusCallFlags::NO_AUTO_START, PATIENCE, gio::Cancellable::NONE);
    let own = Some(Path::new(folder)).filter(|p| p.is_absolute());
    let picture = |p: &glib::VariantDict| {
        let sent = p.lookup_value("icon-data", None).filter(|v| v.type_().as_str() == "ay" && v.size() > 0).and_then(|v| image::decode(v.data(), picture::SIZE).ok());
        sent.or_else(|| {
            let name = p.lookup::<String>("icon-name").ok().flatten().filter(|n| !n.is_empty())?;
            picture::named(own, &name)
        })
    };
    let layout = || {
        // Everything below the root, however deep, with all there is to know about it.
        let r = ask("GetLayout", (0i32, -1i32, Vec::<String>::new()).to_variant()).ok()?;
        item(&r.try_child_value(1)?, &picture, 0)?.submenu.filter(|v| !v.is_empty())
    };
    // Not everybody has this, and what it answers is often wrong, so the menu is read in any case.
    let _ = ask("AboutToShow", (0i32,).to_variant());
    let all = layout()?;
    let mut empty = vec![];
    unfilled(&all, &mut empty);
    if empty.is_empty() {
        return Some(all);
    }
    // One that has stopped answering would make the user wait for every single one of them.
    let start = Instant::now();
    for id in empty {
        if start.elapsed() < Duration::from_millis(PATIENCE as u64) {
            let _ = ask("AboutToShow", (id,).to_variant());
        }
    }
    layout()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    type Props<'a> = &'a [(&'a str, Variant)];
    fn node(id: i32, props: Props, children: Vec<Variant>) -> Variant {
        let props: HashMap<String, Variant> = props.iter().map(|(k, v)| (k.to_string(), v.clone())).collect();
        (id, props, children).to_variant()
    }
    fn read(v: &Variant) -> Vec<MenuItem> {
        item(v, &|_| None, 0).unwrap().submenu.unwrap()
    }

    #[test]
    fn labels_lose_their_underscores() {
        assert_eq!(label("_File"), "File");
        assert_eq!(label("Save _As…"), "Save As…");
        assert_eq!(label("snake__case"), "snake_case");
        assert_eq!(label("in the \nbackground"), "in the background");
        assert_eq!(label("a_"), "a");
        assert_eq!(label(""), "");
        assert!(label(&"no end ".repeat(1 << 16)).len() <= 5000);
    }
    #[test]
    fn a_menu_with_everything() {
        let line = |id| node(id, &[("type", "separator".to_variant())], vec![]);
        let root = node(
            0,
            &[("children-display", "submenu".to_variant())],
            vec![
                line(1),
                node(2, &[("label", "_Open".to_variant())], vec![]),
                line(3),
                node(4, &[("label", "Hidden".to_variant()), ("visible", false.to_variant())], vec![]),
                line(5),
                node(6, &[("label", "Loud".to_variant()), ("toggle-type", "checkmark".to_variant()), ("toggle-state", 1i32.to_variant()), ("enabled", false.to_variant())], vec![]),
                node(
                    7,
                    &[("label", "Status".to_variant()), ("children-display", "submenu".to_variant())],
                    vec![
                        node(8, &[("label", "Here".to_variant()), ("toggle-type", "radio".to_variant()), ("toggle-state", 0i32.to_variant())], vec![]),
                        node(9, &[("label", "Away".to_variant()), ("toggle-type", "radio".to_variant()), ("toggle-state", 1i32.to_variant())], vec![]),
                    ],
                ),
                node(10, &[("label", "Later".to_variant()), ("children-display", "submenu".to_variant())], vec![]),
                line(11),
            ],
        );
        let v = read(&root);
        assert_eq!(v.iter().map(|i| i.id).collect::<Vec<_>>(), [2, 3, 6, 7, 10], "no line at an end and never two in a row");
        assert_eq!((v[0].label.as_str(), v[0].enabled, v[0].mark, v[0].separator), ("Open", true, Mark::None, false));
        assert!(v[1].separator);
        assert_eq!((v[2].enabled, v[2].mark), (false, Mark::Check(true)));
        assert_eq!(v[3].submenu.as_ref().unwrap().iter().map(|i| i.mark).collect::<Vec<_>>(), [Mark::Radio(false), Mark::Radio(true)]);
        let mut empty = vec![];
        unfilled(&v, &mut empty);
        assert_eq!(empty, [10]);
    }
    #[test]
    fn whoever_falls_silent_does_not_hold_up_the_menu() {
        const XML: &str = r#"<node><interface name="com.canonical.dbusmenu">
            <method name="AboutToShow"><arg type="i" direction="in"/><arg type="b" direction="out"/></method>
            <method name="GetLayout"><arg type="i" direction="in"/><arg type="i" direction="in"/><arg type="as" direction="in"/><arg type="u" direction="out"/><arg type="(ia{sv}av)" direction="out"/></method>
        </interface></node>"#;
        let (near, far) = crate::bus::line(gio::DBusConnectionFlags::NONE);
        let (ready, there) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let context = glib::MainContext::new();
            let _ = context.with_thread_default(|| {
                let about = gio::DBusNodeInfo::for_xml(XML).unwrap().lookup_interface(INTERFACE).unwrap();
                let empty = |id| node(id, &[("label", "More".to_variant()), ("children-display", "submenu".to_variant())], vec![]);
                let answer = move |_: gio::DBusConnection, _: Option<&str>, _: &str, _: Option<&str>, method: &str, args: Variant, call: gio::DBusMethodInvocation| match method {
                    "GetLayout" => call.return_value(Some(&Variant::tuple_from_iter([1u32.to_variant(), node(0, &[], (1..20).map(empty).collect())]))),
                    _ if args.child_value(0).get() == Some(0i32) => call.return_value(Some(&(false,).to_variant())),
                    _ => std::mem::forget(call),
                };
                let _object = far.register_object("/menu", &about).method_call(answer).build().unwrap();
                let _ = ready.send(());
                glib::MainLoop::new(Some(&context), false).run();
            });
        });
        there.recv().unwrap();
        let start = std::time::Instant::now();
        assert_eq!(super::read(&near, "org.example.App", "/menu", "").map(|v| v.len()), Some(19));
        assert!(start.elapsed().as_secs() < 3, "{:?}", start.elapsed());
    }
    #[test]
    fn rubbish_is_no_menu() {
        assert_eq!(item(&"text".to_variant(), &|_| None, 0), None);
        // Of the wrong type, so as if it were not there.
        let v = read(&node(0, &[], vec![node(1, &[("label", 5i32.to_variant()), ("enabled", "no".to_variant())], vec![]), 7i32.to_variant()]));
        assert_eq!((v.len(), v[0].label.as_str(), v[0].enabled), (1, "", true));
    }
}
