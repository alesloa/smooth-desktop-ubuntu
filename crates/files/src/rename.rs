//! New names for many files at once, with a list of what they will be.
use crate::jobs::parts::{self, label, lines, short};
use gtk::prelude::*;
use smooth_fs::{batch, ops, Entry};
use smooth_kit::{dialog, gio, glib, gtk, t, task, tf};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;

/// (old, new) of those whose name changes, and the first reason not to go on.
#[derive(Debug, Default, PartialEq)]
struct Plan {
    pairs: Vec<(PathBuf, PathBuf)>,
    problem: Option<String>,
}
/// `taken`: everything in the folders of the files, the files too.
fn plan(all: &[Entry], rules: &batch::Rules, taken: &HashSet<PathBuf>) -> Plan {
    let mut out = Plan::default();
    if rules.pattern.is_empty() && rules.find.is_empty() {
        return out;
    }
    for (e, new) in all.iter().zip(batch::names_among(all, rules, taken)) {
        match new {
            Ok(n) if n != e.name => out.pairs.push((e.path.clone(), e.path.with_file_name(n))),
            Ok(_) => {}
            Err(why) => {
                out.problem.get_or_insert(why);
            }
        }
    }
    out
}

pub fn open(parent: &gtk::Window, files: Vec<Entry>) {
    open_then(parent, files, |_| {})
}
/// `done` hears what became of it: the new names are in `made`.
pub fn open_then(parent: &gtk::Window, files: Vec<Entry>, done: impl FnOnce(&ops::Outcome) + 'static) {
    parts::sheet();
    let Some(first) = files.first() else { return };
    let (win, body) = dialog::window(
        parent,
        &tf!("Переименовать: {}", "Rename {} items", ar: "إعادة تسمية {} من العناصر", ja: "{} 個の項目の名前を変更", pt: "Renomear {} itens", zh: "重命名 {} 个项目", es: "Cambiar el nombre de {} elementos", de: "{} Elemente umbenennen", fr: "Renommer {} éléments", tr: "{} öğeyi yeniden adlandır", tw: "重新命名 {} 個項目", ko: "{}개 항목 이름 바꾸기", uk: "Перейменувати: {}", pl: "Zmień nazwy ({})", files.len()),
        520,
    );
    let stem = first.name.strip_suffix(&format!(".{}", first.name.rsplit('.').next().unwrap_or_default())).filter(|s| !s.is_empty() && !first.folder).unwrap_or(&first.name);
    let field = |name: &str, text: &str| {
        let b = gtk::Box::new(gtk::Orientation::Vertical, 4);
        b.set_hexpand(true);
        b.append(&label(name, &["dim"]));
        let e = gtk::Entry::builder().text(text).activates_default(true).build();
        b.append(&e);
        (b, e)
    };
    let (number, name) = field(
        t!("Новое имя", "New name", ar: "الاسم الجديد", ja: "新しい名前", pt: "Novo nome", zh: "新名称", es: "Nuevo nombre", de: "Neuer Name", fr: "Nouveau nom", tr: "Yeni ad", tw: "新名稱", ko: "새 이름", uk: "Нове ім'я", pl: "Nowa nazwa"),
        stem,
    );
    let (a, find) = field(
        t!("Найти", "Find", ar: "بحث", ja: "検索する文字列", pt: "Localizar", zh: "查找内容", es: "Buscar", de: "Suchen nach", fr: "Rechercher", tr: "Bul", tw: "尋找", ko: "찾을 내용", uk: "Знайти", pl: "Znajdź"),
        "",
    );
    let (b, with) = field(
        t!("Заменить на", "Replace with", ar: "استبدال بـ", ja: "置換後の文字列", pt: "Substituir por", zh: "替换为", es: "Reemplazar por", de: "Ersetzen durch", fr: "Remplacer par", tr: "Şununla değiştir", tw: "取代為", ko: "바꿀 내용", uk: "Замінити на", pl: "Zamień na"),
        "",
    );
    let swap = gtk::Box::builder().spacing(12).homogeneous(true).build();
    swap.append(&a);
    swap.append(&b);
    let regex = gtk::CheckButton::with_label(
        t!("Регулярное выражение", "Regular expression", de: "Regulärer Ausdruck", es: "Expresión regular", fr: "Expression régulière", pt: "Expressão regular", it: "Espressione regolare", uk: "Регулярний вираз", pl: "Wyrażenie regularne", ja: "正規表現", zh: "正则表达式", tw: "規則運算式"),
    );
    let second = gtk::Box::new(gtk::Orientation::Vertical, 8);
    second.append(&swap);
    second.append(&regex);
    let stack = gtk::Stack::new();
    stack.add_named(&number, Some("number"));
    stack.add_named(&second, Some("find"));

    let store = gio::ListStore::new::<glib::BoxedAnyObject>();
    let list = gtk::ListView::builder().model(&gtk::NoSelection::new(Some(store.clone()))).factory(&rows()).can_focus(false).build();
    list.add_css_class("names");
    let scroll = gtk::ScrolledWindow::builder().height_request(208).hscrollbar_policy(gtk::PolicyType::Never).child(&list).build();
    let problem = lines("", &["bad", "small"]);
    let (cancel, go) = (
        parts::button(parts::cancel(), None),
        parts::button(
            t!("Переименовать", "Rename", ar: "إعادة تسمية", ja: "名前の変更", pt: "Renomear", zh: "重命名", es: "Cambiar nombre", de: "Umbenennen", fr: "Renommer", tr: "Yeniden adlandır", tw: "重新命名", ko: "이름 바꾸기", uk: "Перейменувати", pl: "Zmień nazwę"),
            Some("primary"),
        ),
    );
    win.set_default_widget(Some(&go));
    let me = win.downgrade();
    cancel.connect_clicked(move |_| me.upgrade().iter().for_each(|w| w.close()));

    let files = Rc::new(files);
    let (taken, now, mode) = (Rc::new(RefCell::new(HashSet::new())), Rc::new(RefCell::new(Plan::default())), Rc::new(Cell::new(0)));
    let fresh: Rc<dyn Fn()> = {
        let (files, taken, now, mode, go, problem) = (files.clone(), taken.clone(), now.clone(), mode.clone(), go.clone(), problem.clone());
        let (name, find, with, regex) = (name.clone(), find.clone(), with.clone(), regex.clone());
        Rc::new(move || {
            let rules = if mode.get() == 0 {
                batch::Rules { pattern: name.text().into(), ..batch::Rules::default() }
            } else {
                batch::Rules { find: find.text().into(), replace: with.text().into(), regex: regex.is_active(), ..batch::Rules::default() }
            };
            let p = plan(&files, &rules, &taken.borrow());
            let name = |p: &PathBuf| p.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let all: Vec<_> = p.pairs.iter().map(|(a, b)| glib::BoxedAnyObject::new((name(a), name(b)))).collect();
            store.splice(0, store.n_items(), &all);
            problem.set_text(p.problem.as_deref().unwrap_or_default());
            go.set_sensitive(p.problem.is_none() && !p.pairs.is_empty());
            now.replace(p);
        })
    };
    for e in [&name, &find, &with] {
        let f = fresh.clone();
        e.connect_changed(move |_| f());
    }
    let f = fresh.clone();
    regex.connect_toggled(move |_| f());
    let modes = {
        let (fresh, stack, name, find) = (fresh.clone(), stack.clone(), name.clone(), find.clone());
        parts::modes(
            &[
                t!("Имя и номер", "Name and number", ar: "الاسم والرقم", ja: "名前と番号", pt: "Nome e número", zh: "名称和编号", es: "Nombre y número", de: "Name und Nummer", fr: "Nom et numéro", tr: "Ad ve numara", tw: "名稱和編號", ko: "이름과 번호", uk: "Ім'я та номер", pl: "Nazwa i numer"),
                t!("Найти и заменить", "Find and replace", ar: "بحث واستبدال", ja: "検索と置換", pt: "Localizar e substituir", zh: "查找和替换", es: "Buscar y reemplazar", de: "Suchen und ersetzen", fr: "Rechercher et remplacer", tr: "Bul ve değiştir", tw: "尋找和取代", ko: "찾기 및 바꾸기", uk: "Знайти й замінити", pl: "Znajdź i zamień"),
            ],
            0,
            move |i| {
                mode.set(i);
                stack.set_visible_child_name(["number", "find"][i]);
                [&name, &find][i].grab_focus();
                fresh();
            },
        )
    };
    body.append(&modes);
    body.append(&stack);
    body.append(&scroll);
    body.append(&problem);
    body.append(&parts::foot(&[&cancel, &go]));

    let (me, over, done) = (win.downgrade(), parent.clone(), Cell::new(Some(done)));
    go.connect_clicked(move |_| {
        let pairs = std::mem::take(&mut now.borrow_mut().pairs);
        me.upgrade().iter().for_each(|w| w.close());
        let (Some(done), false, over) = (done.take(), pairs.is_empty(), over.clone()) else { return };
        task::spawn(async move {
            let (n, end) = (pairs.len(), ops::run(ops::Work::Rename(pairs)).await);
            done(&end);
            // Of several, the window of the jobs has told already.
            if let [(p, why)] = &end.failed[..] {
                let what = format!("{}: {why}", p.file_name().unwrap_or(p.as_os_str()).to_string_lossy());
                let text = tf!("Не удалось переименовать:\n{}\n\nПереименовано: {} из {}", "Couldn't rename:\n{}\n\nRenamed: {} of {}", ar: "تعذرت إعادة التسمية:\n{}\n\nأُعيدت تسمية: {} من {}", ja: "名前を変更できませんでした:\n{}\n\n変更済み: {} / {}", pt: "Não foi possível renomear:\n{}\n\nRenomeados: {} de {}", zh: "无法重命名：\n{}\n\n已重命名：{} / {}", es: "No se pudo cambiar el nombre:\n{}\n\nCambiados: {} de {}", de: "Konnte nicht umbenannt werden:\n{}\n\nUmbenannt: {} von {}", fr: "Impossible de renommer :\n{}\n\nRenommés : {} sur {}", tr: "Yeniden adlandırılamadı:\n{}\n\nYeniden adlandırılan: {} / {}", tw: "無法重新命名：\n{}\n\n已重新命名：{} / {}", ko: "이름을 바꿀 수 없습니다:\n{}\n\n바꾼 항목: {} / {}", uk: "Не вдалося перейменувати:\n{}\n\nПерейменовано: {} з {}", pl: "Nie udało się zmienić nazwy:\n{}\n\nZmieniono: {} z {}", what, n - 1, n);
                dialog::ask(&over, t!("Переименовать", "Rename", ar: "إعادة تسمية", ja: "名前の変更", pt: "Renomear", zh: "重命名", es: "Cambiar nombre", de: "Umbenennen", fr: "Renommer", tr: "Yeniden adlandır", tw: "重新命名", ko: "이름 바꾸기", uk: "Перейменувати", pl: "Zmień nazwę"), &text, &[(t!("ОК", "OK", ar: "موافق", ja: "OK", pt: "OK", zh: "确定", es: "Aceptar", tw: "確定", uk: "ОК", de: "In Ordnung", pl: "OK"), dialog::Kind::Primary)]).await;
            }
        });
    });
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(move |_, k, _, _| {
        let a = scroll.vadjustment();
        let by = match k {
            gtk::gdk::Key::Page_Down => a.page_size(),
            gtk::gdk::Key::Page_Up => -a.page_size(),
            _ => return glib::Propagation::Proceed,
        };
        a.set_value(a.value() + by);
        glib::Propagation::Stop
    });
    win.add_controller(keys);
    fresh();
    win.present();
    name.grab_focus();

    let dirs: HashSet<PathBuf> = files.iter().filter_map(|e| Some(e.path.parent()?.to_path_buf())).collect();
    task::spawn(async move {
        let there = task::background(move || dirs.into_iter().filter_map(|d| std::fs::read_dir(d).ok()).flatten().flatten().map(|e| e.path()).collect()).await;
        taken.replace(there.unwrap_or_default());
        fresh();
    });
}
/// Old name, arrow, new name.
fn rows() -> gtk::SignalListItemFactory {
    let f = gtk::SignalListItemFactory::new();
    f.connect_setup(|_, item| {
        let row = gtk::CenterBox::builder().height_request(26).build();
        let side = |class: &[&str]| {
            let l = short("", class);
            l.set_hexpand(true);
            l.set_width_chars(1);
            l
        };
        let both = gtk::Grid::builder().column_homogeneous(true).column_spacing(28).hexpand(true).build();
        both.attach(&side(&["dim"]), 0, 0, 1, 1);
        both.attach(&side(&[]), 1, 0, 1, 1);
        let over = gtk::Overlay::builder().child(&both).hexpand(true).build();
        let arrow = label("→", &["dim"]);
        arrow.set_halign(gtk::Align::Center);
        over.add_overlay(&arrow);
        row.set_center_widget(Some(&over));
        item.downcast_ref::<gtk::ListItem>().iter().for_each(|i| i.set_child(Some(&row)));
    });
    f.connect_bind(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else { return };
        let both = item.child().and_downcast::<gtk::CenterBox>().and_then(|r| r.center_widget()).and_downcast::<gtk::Overlay>().and_then(|o| o.child()).and_downcast::<gtk::Grid>();
        if let (Some(both), Some(o)) = (both, item.item().and_downcast::<glib::BoxedAnyObject>()) {
            let names = o.borrow::<(String, String)>();
            for (i, n) in [&names.0, &names.1].into_iter().enumerate() {
                both.child_at(i as i32, 0).and_downcast::<gtk::Label>().iter().for_each(|l| l.set_text(n));
            }
        }
    });
    f
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(names: &[&str]) -> Vec<Entry> {
        names.iter().map(|n| Entry { path: PathBuf::from("/d").join(n), name: n.to_string(), ..Entry::default() }).collect()
    }
    fn find(a: &str, b: &str) -> batch::Rules {
        batch::Rules { find: a.into(), replace: b.into(), ..batch::Rules::default() }
    }
    fn there(names: &[&str]) -> HashSet<PathBuf> {
        names.iter().map(|n| PathBuf::from("/d").join(n)).collect()
    }

    #[test]
    fn only_names_that_change_are_renamed() {
        let all = files(&["a.txt", "b.txt"]);
        assert_eq!(plan(&all, &find("a", "c"), &there(&["a.txt", "b.txt"])), Plan { pairs: vec![("/d/a.txt".into(), "/d/c.txt".into())], problem: None });
        assert_eq!(plan(&all, &find("", "x"), &there(&["a.txt", "b.txt"])), Plan::default());
    }
    #[test]
    fn a_problem_stops_all_of_it() {
        let all = files(&["a.txt", "b.txt"]);
        assert!(plan(&all, &find("a", "b"), &there(&["a.txt", "b.txt"])).problem.is_some(), "two of one name");
        assert!(plan(&all, &find("a", "z"), &there(&["a.txt", "b.txt", "z.txt"])).problem.is_some(), "a name that is taken");
        assert!(plan(&all, &find("a", "/"), &there(&[])).problem.is_some(), "no name at all");
    }
}
