//! "Open with…": every app that can open the file, with a field to search.
use crate::jobs::parts::{self, label, short};
use gtk::prelude::*;
use smooth_fs::{info, open as with, Entry};
use smooth_kit::{dialog, gdk, gio, glib, gtk, icon, t, task, tf};
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

/// Those made for the type first, then all others by name. No name twice, none without one.
fn order<T>(usual: Vec<(String, T)>, all: Vec<(String, T)>) -> (Vec<(String, T)>, usize) {
    let mut seen = HashSet::new();
    let mut fresh = |v: Vec<(String, T)>| v.into_iter().filter(|(n, _)| !n.trim().is_empty() && seen.insert(n.to_lowercase())).collect::<Vec<_>>();
    let (mut out, mut rest) = (fresh(usual), fresh(all));
    rest.sort_by_key(|(n, _)| n.to_lowercase());
    let n = out.len();
    out.append(&mut rest);
    (out, n)
}
/// Every word that was typed is somewhere in the name.
fn fits(name: &str, typed: &str) -> bool {
    let name = name.to_lowercase();
    typed.to_lowercase().split_whitespace().all(|w| name.contains(w))
}

pub fn open(parent: &gtk::Window, files: Vec<Entry>) {
    open_for(parent, files, false, || {});
}
/// `usual`: nothing is opened, the app is only made the usual one for this type. `done` is called after that.
pub(crate) fn open_for(parent: &gtk::Window, files: Vec<Entry>, usual: bool, done: impl Fn() + 'static) {
    parts::sheet();
    let only = usual;
    let Some(first) = files.first() else { return };
    let (win, body) = dialog::window(
        parent,
        t!("Выберите приложение", "Choose an app", ar: "اختيار تطبيق", ja: "アプリを選択", pt: "Escolha um aplicativo", zh: "选择应用", es: "Elige una aplicación", de: "App auswählen", fr: "Choisir une application", tr: "Bir uygulama seçin", tw: "選擇應用程式", uk: "Виберіть програму", pl: "Wybierz aplikację"),
        380,
    );
    body.append(&short(&if files.len() == 1 { first.name.clone() } else { tf!("Выбрано: {}", "{} items selected", ar: "تم تحديد {} من العناصر", ja: "{} 個の項目を選択", pt: "{} itens selecionados", zh: "已选择 {} 项", es: "{} elementos seleccionados", de: "{} Elemente ausgewählt", fr: "{} éléments sélectionnés", tr: "{} öğe seçildi", tw: "已選取 {} 個項目", ko: "{}개 항목 선택됨", uk: "Вибрано елементів: {}", pl: "Zaznaczone elementy: {}", files.len()) }, &["dim"]));
    let mime = first.mime.clone();
    let named = |v: Vec<gio::AppInfo>| v.into_iter().map(|a| (a.display_name().to_string(), a)).collect::<Vec<_>>();
    let (apps, usual) = order(named(with::apps(&mime)), named(with::all_apps()));

    let field = gtk::SearchEntry::builder().placeholder_text(t!("Поиск приложений", "Search apps", ar: "البحث في التطبيقات", ja: "アプリを検索", pt: "Pesquisar aplicativos", zh: "搜索应用", es: "Buscar aplicaciones", de: "Apps suchen", fr: "Rechercher des applications", tr: "Uygulama ara", tw: "搜尋應用程式", uk: "Пошук програм", pl: "Szukaj aplikacji")).search_delay(0).build();
    body.append(&field);
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::Browse).activate_on_single_click(false).build();
    list.add_css_class("apps");
    for (name, app) in &apps {
        list.append(&row(name, app));
    }
    list.set_placeholder(Some(&{
        let l = label(t!("Приложения не найдены", "No apps found", ar: "لم يتم العثور على تطبيقات", ja: "アプリが見つかりません", pt: "Nenhum aplicativo encontrado", zh: "未找到应用", es: "No se encontraron aplicaciones", de: "Keine Apps gefunden", fr: "Aucune application trouvée", tr: "Uygulama bulunamadı", tw: "找不到應用程式", uk: "Програми не знайдено", pl: "Nie znaleziono aplikacji"), &["dim"]);
        l.set_halign(gtk::Align::Center);
        l.set_margin_top(24);
        l
    }));
    if usual > 0 && usual < apps.len() {
        list.set_header_func(move |row, _| {
            let line = (row.index() == usual as i32).then(|| {
                let l = gtk::Box::builder().margin_top(4).margin_bottom(4).build();
                l.add_css_class("line");
                l
            });
            row.set_header(line.as_ref());
        });
    }
    let scroll = gtk::ScrolledWindow::builder().height_request(300).hscrollbar_policy(gtk::PolicyType::Never).child(&list).build();
    body.append(&scroll);
    let browse = parts::signed(
        "folder_open",
        t!("Найти приложение на этом компьютере…", "Browse for a program on this computer…", ar: "استعراض بحثًا عن تطبيق على هذا الكمبيوتر…", ja: "この PC でアプリを探す…", pt: "Procurar um aplicativo neste PC…", zh: "在这台电脑上查找应用…", es: "Buscar una aplicación en este equipo…", de: "Auf diesem PC nach einer App suchen …", fr: "Rechercher une application sur ce PC…", tr: "Bu bilgisayarda uygulama ara…", tw: "在此電腦上尋找應用程式…", uk: "Знайти програму на цьому комп'ютері…", pl: "Wyszukaj aplikację na tym komputerze…"),
    );
    browse.add_css_class("quiet");
    browse.set_halign(gtk::Align::Start);
    browse.set_margin_start(10);
    body.append(&browse);
    // One type alone can have a usual app.
    let same = files.iter().all(|e| e.mime == mime && !e.folder);
    let always = gtk::CheckButton::with_label(
        &tf!("Всегда открывать так: {}", "Always use it for this type: {}", de: "Immer für diesen Typ verwenden: {}", es: "Usarla siempre para este tipo: {}", fr: "Toujours l’utiliser pour ce type : {}", pt: "Usar sempre para este tipo: {}", it: "Usala sempre per questo tipo: {}", uk: "Завжди для цього типу: {}", pl: "Zawsze dla tego typu: {}", ja: "この種類では常に使う: {}", zh: "始终用于此类型：{}", tw: "一律用於此類型：{}", info::kind(first)),
    );
    always.set_visible(same && !only);
    always.child().and_downcast::<gtk::Label>().iter().for_each(|l| l.set_ellipsize(gtk::pango::EllipsizeMode::End));
    body.append(&always);
    let (cancel, go) = (
        parts::button(parts::cancel(), None),
        parts::button(
            t!("Открыть", "Open", ar: "فتح", ja: "開く", pt: "Abrir", zh: "打开", es: "Abrir", de: "Öffnen", fr: "Ouvrir", tr: "Aç", tw: "開啟", ko: "열기", uk: "Відкрити", pl: "Otwórz"),
            Some("primary"),
        ),
    );
    body.append(&parts::foot(&[&cancel, &go]));
    let me = win.downgrade();
    cancel.connect_clicked(move |_| me.upgrade().iter().for_each(|w| w.close()));

    let apps = Rc::new(apps);
    let start: Rc<dyn Fn(&gio::AppInfo)> = {
        let (me, files) = (win.downgrade(), files.clone());
        Rc::new(move |app| {
            let Some(w) = me.upgrade() else { return };
            let set = if only || (same && always.is_active()) { with::set_usual(app, &mime) } else { Ok(()) };
            let Err(why) = (if only { Ok(()) } else { with::open_with(app, &files) }).and(set) else {
                done();
                return w.close();
            };
            let title = tf!("Не удалось запустить {}", "Couldn't start {}", ar: "تعذر بدء {}", ja: "{} を起動できませんでした", pt: "Não foi possível iniciar {}", zh: "无法启动 {}", es: "No se pudo iniciar {}", tw: "無法啟動 {}", uk: "Не вдалося запустити {}", fr: "Impossible de démarrer {}", de: "{} konnte nicht gestartet werden", tr: "{} başlatılamadı", pl: "Nie udało się uruchomić {}", app.display_name());
            task::spawn(async move {
                dialog::ask(&w, &title, &why, &[(t!("ОК", "OK", ar: "موافق", ja: "OK", pt: "OK", zh: "确定", es: "Aceptar", tw: "確定", uk: "ОК", de: "In Ordnung", pl: "OK"), dialog::Kind::Primary)])
                    .await
            });
        })
    };
    let take: Rc<dyn Fn()> = {
        let (list, apps, start) = (list.clone(), apps.clone(), start.clone());
        Rc::new(move || {
            if let Some(a) = list.selected_row().filter(|r| r.is_child_visible()).and_then(|r| apps.get(r.index() as usize)) {
                start(&a.1)
            }
        })
    };
    let f = take.clone();
    go.connect_clicked(move |_| f());
    let f = take.clone();
    list.connect_row_activated(move |_, _| f());
    let f = take.clone();
    field.connect_activate(move |_| f());
    let me = win.downgrade();
    field.connect_stop_search(move |_| me.upgrade().iter().for_each(|w| w.close()));
    let typed = Rc::new(RefCell::new(String::new()));
    let (now, all) = (typed.clone(), apps.clone());
    list.set_filter_func(move |r| all.get(r.index() as usize).is_some_and(|a| fits(&a.0, &now.borrow())));
    {
        let (list, scroll, go, apps) = (list.clone(), scroll.clone(), go.clone(), apps.clone());
        field.connect_search_changed(move |f| {
            typed.replace(f.text().into());
            list.invalidate_filter();
            let first = apps.iter().position(|a| fits(&a.0, &typed.borrow()));
            list.select_row(first.and_then(|i| list.row_at_index(i as i32)).as_ref());
            go.set_sensitive(first.is_some());
            scroll.vadjustment().set_value(0.0);
        });
    }
    list.select_row(list.row_at_index(0).as_ref());
    // The keys move in the list while the field has them.
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(move |_, k, _, _| {
        let by = match k {
            gdk::Key::Down => 1,
            gdk::Key::Up => -1,
            gdk::Key::Page_Down => 7,
            gdk::Key::Page_Up => -7,
            _ => return glib::Propagation::Proceed,
        };
        step(&list, &scroll, by);
        glib::Propagation::Stop
    });
    field.add_controller(keys);
    let me = win.downgrade();
    browse.connect_clicked(move |_| {
        let (Some(w), start) = (me.upgrade(), start.clone()) else { return };
        task::spawn(async move {
            let pick = gtk::FileDialog::builder().title(t!("Выберите приложение", "Choose an app", ar: "اختيار تطبيق", ja: "アプリを選択", pt: "Escolha um aplicativo", zh: "选择应用", es: "Elige una aplicación", de: "App auswählen", fr: "Choisir une application", tr: "Bir uygulama seçin", tw: "選擇應用程式", uk: "Виберіть програму", pl: "Wybierz aplikację")).initial_folder(&gio::File::for_path("/usr/bin")).build();
            let Some(path) = pick.open_future(Some(&w)).await.ok().and_then(|f| f.path()) else { return };
            let line = glib::shell_quote(&path).to_string_lossy().into_owned();
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            if let Ok(app) = gio::AppInfo::create_from_commandline(line, Some(&name), gio::AppInfoCreateFlags::NONE) {
                start(&app)
            }
        });
    });
    win.present();
    field.grab_focus();
}
fn row(name: &str, app: &gio::AppInfo) -> gtk::ListBoxRow {
    let b = gtk::Box::builder().spacing(12).margin_start(10).margin_end(10).height_request(36).build();
    match app.icon() {
        Some(i) => b.append(&gtk::Image::builder().gicon(&i).pixel_size(24).build()),
        None => b.append(&icon::label("apps", 24)),
    }
    let l = label(name, &[]);
    l.set_ellipsize(gtk::pango::EllipsizeMode::End);
    b.append(&l);
    let row = gtk::ListBoxRow::builder().child(&b).focusable(false).build();
    row.set_tooltip_text(app.description().as_deref());
    row
}
/// Moves the choice over the rows that can be seen.
fn step(list: &gtk::ListBox, scroll: &gtk::ScrolledWindow, by: i32) {
    let all: Vec<gtk::ListBoxRow> = (0..).map_while(|i| list.row_at_index(i)).filter(|r| r.is_child_visible()).collect();
    if all.is_empty() {
        return;
    }
    let at = list.selected_row().and_then(|r| all.iter().position(|x| *x == r)).unwrap_or(0) as i32;
    let row = &all[(at + by).clamp(0, all.len() as i32 - 1) as usize];
    list.select_row(Some(row));
    if let Some(r) = row.compute_bounds(list) {
        scroll.vadjustment().clamp_page(r.y().into(), (r.y() + r.height()).into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_usual_apps_come_first_and_no_name_comes_twice() {
        let v = |n: &[&str]| n.iter().map(|n| (n.to_string(), ())).collect::<Vec<_>>();
        let (all, n) = order(v(&["Viewer", "Paint"]), v(&["zip", "Paint", "", "Editor", "viewer"]));
        assert_eq!((all.iter().map(|a| a.0.as_str()).collect::<Vec<_>>(), n), (vec!["Viewer", "Paint", "Editor", "zip"], 2));
    }
    #[test]
    fn all_words_have_to_be_there() {
        assert!(fits("Image Viewer", "view im") && fits("Files", "") && !fits("Files", "view"));
    }
}
