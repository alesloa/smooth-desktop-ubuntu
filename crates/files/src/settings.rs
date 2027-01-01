//! The settings of the file manager.
use crate::window::{names, Start, START};
use smooth_fs::prefs::{self, LookBy, Settings};
use smooth_kit::gtk::{self, gio, prelude::*};
use smooth_kit::{dialog, store, t};

mod keys;

type Get = fn(&Settings) -> bool;
type Set = fn(&mut Settings, bool);

fn switches() -> Vec<(&'static str, Vec<(&'static str, Get, Set)>)> {
    vec![
        (
            t!("Что показывать", "What is shown", de: "Was angezeigt wird", es: "Qué se muestra", fr: "Ce qui est affiché", pl: "Co jest widoczne"),
            vec![
                (t!("Скрытые файлы", "Hidden files", de: "Versteckte Dateien", es: "Archivos ocultos", fr: "Fichiers cachés", pl: "Ukryte pliki"), |s| s.hidden, |s, on| s.hidden = on),
                (
                    t!("Окончания имён", "Name endings", de: "Dateiendungen", es: "Extensiones de los nombres", fr: "Extensions des noms", pl: "Rozszerzenia nazw"),
                    |s| s.endings,
                    |s, on| s.endings = on,
                ),
                (
                    t!("Маленькие картинки файлов", "Small pictures of files", de: "Vorschaubilder", es: "Miniaturas de archivos", fr: "Miniatures des fichiers", pl: "Miniatury plików"),
                    |s| s.thumbnails,
                    |s, on| s.thumbnails = on,
                ),
                (
                    t!("Картинка крупнее рядом с указателем", "A bigger picture beside the pointer", de: "Größeres Bild neben dem Mauszeiger", es: "Una imagen más grande junto al puntero", fr: "Une image plus grande près du pointeur", pl: "Większy obraz obok wskaźnika"),
                    |s| s.hover,
                    |s, on| s.hover = on,
                ),
                (
                    t!("Размеры папок", "Sizes of folders", de: "Größe von Ordnern", es: "Tamaño de las carpetas", fr: "Taille des dossiers", pl: "Rozmiary folderów"),
                    |s| s.folder_sizes,
                    |s, on| s.folder_sizes = on,
                ),
                (
                    t!("Строки ближе друг к другу", "Rows closer together", de: "Engere Zeilen", es: "Filas más juntas", fr: "Lignes plus serrées", pl: "Wiersze bliżej siebie"),
                    |s| s.compact,
                    |s, on| s.compact = on,
                ),
                (t!("Боковая панель", "Side pane", de: "Seitenleiste", es: "Panel lateral", fr: "Volet latéral", pl: "Panel boczny"), |s| s.side_pane, |s, on| s.side_pane = on),
                (names::details(), |s| s.details_pane, |s, on| s.details_pane = on),
            ],
        ),
        (
            t!("Как работает", "How it works", de: "Wie es funktioniert", es: "Cómo funciona", fr: "Comment ça marche", pl: "Jak to działa"),
            vec![
                (
                    t!("Открывать одним щелчком", "Open with one click", de: "Mit einem Klick öffnen", es: "Abrir con un clic", fr: "Ouvrir d’un seul clic", pl: "Otwieraj jednym kliknięciem"),
                    |s| s.single_click,
                    |s, on| s.single_click = on,
                ),
                (
                    t!("Буквы оставляют только подходящие имена", "Typing leaves only names that fit", de: "Tippen zeigt nur passende Namen", es: "Al escribir quedan solo los nombres que coinciden", fr: "Taper ne laisse que les noms correspondants", pl: "Pisanie zostawia tylko pasujące nazwy"),
                    |s| s.typing_filters,
                    |s, on| s.typing_filters = on,
                ),
                (
                    t!("Спрашивать перед удалением в корзину", "Ask before moving to the trash", de: "Vor dem Verschieben in den Papierkorb fragen", es: "Preguntar antes de mover a la papelera", fr: "Demander avant de mettre à la corbeille", pl: "Pytaj przed przeniesieniem do kosza"),
                    |s| s.ask_before_trash,
                    |s, on| s.ask_before_trash = on,
                ),
                (
                    t!("Открывать архивы приложением по умолчанию", "Open archives with the usual app", de: "Archive mit der Standard-App öffnen", es: "Abrir los archivos comprimidos con la aplicación habitual", fr: "Ouvrir les archives avec l’application par défaut", pl: "Otwieraj archiwa w domyślnej aplikacji"),
                    |s| s.archives_outside,
                    |s, on| s.archives_outside = on,
                ),
                (
                    t!("Все папки в одном окне", "All folders in one window", ar: "كل المجلدات في نافذة واحدة", ja: "すべてのフォルダーを 1 つのウィンドウで", pt: "Todas as pastas em uma janela", zh: "所有文件夹使用同一窗口", es: "Todas las carpetas en una ventana", de: "Alle Ordner in einem Fenster", fr: "Tous les dossiers dans une seule fenêtre", tr: "Tüm klasörler tek pencerede", tw: "所有資料夾使用同一視窗", uk: "Усі теки в одному вікні", pl: "Wszystkie foldery w jednym oknie"),
                    |s| s.one_window,
                    |s, on| s.one_window = on,
                ),
                (
                    t!("Открывать вкладки прошлого раза", "Open the tabs of the last time", de: "Tabs vom letzten Mal öffnen", es: "Abrir las pestañas de la última vez", fr: "Rouvrir les onglets de la dernière fois", pl: "Otwieraj karty z ostatniego razu"),
                    |s| s.restore_tabs,
                    |s, on| s.restore_tabs = on,
                ),
            ],
        ),
    ]
}

pub fn open(parent: &gtk::Window) {
    crate::jobs::parts::sheet();
    let (win, body) = dialog::window(parent, names::settings(), 460);
    // The bar to scroll lies on the right edge.
    let list = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(2).margin_end(14).build();
    let scroll = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).max_content_height(560).child(&list).build();
    body.append(&scroll);
    let now = prefs::settings();
    for (title, all) in switches() {
        list.append(&head(title));
        for (name, get, set) in all {
            let s = gtk::Switch::builder().active(get(&now)).valign(gtk::Align::Center).build();
            s.connect_active_notify(move |s| {
                let on = s.is_active();
                if get(&prefs::settings()) != on {
                    prefs::change(|p| set(p, on));
                }
            });
            list.append(&row(name, &s));
        }
    }
    let ways = [LookBy::Both, LookBy::Tap, LookBy::Hold];
    let names = [
        t!("Нажать или удерживать", "Tap or hold", de: "Tippen oder halten", es: "Pulsar o mantener", fr: "Appuyer ou maintenir", pl: "Naciśnij lub przytrzymaj"),
        t!("Только нажать", "Only tap", de: "Nur tippen", es: "Solo pulsar", fr: "Appuyer seulement", pl: "Tylko naciśnij"),
        t!("Только удерживать", "Only hold", de: "Nur halten", es: "Solo mantener", fr: "Maintenir seulement", pl: "Tylko przytrzymaj"),
    ];
    let pick = gtk::DropDown::from_strings(&names);
    pick.set_valign(gtk::Align::Center);
    pick.set_selected(ways.iter().position(|w| *w == now.look_by).unwrap_or(0) as u32);
    pick.connect_selected_notify(move |p| prefs::change(|s| s.look_by = ways[p.selected() as usize % ways.len()]));
    list.append(&row(t!("Просмотр файла пробелом", "Space bar shows a file", de: "Leertaste zeigt eine Datei", es: "La barra espaciadora muestra un archivo", fr: "La barre d’espace montre un fichier", pl: "Spacja pokazuje plik"), &pick));
    let change = gtk::Button::builder().label(t!("Изменить…", "Change…", de: "Ändern…", es: "Cambiar…", fr: "Modifier…", pl: "Zmień…")).valign(gtk::Align::Center).build();
    let me = win.downgrade();
    change.connect_clicked(move |_| me.upgrade().iter().for_each(keys::open));
    list.append(&row(keys::title(), &change));
    list.append(&head(t!("С чего начинать", "Where to begin", de: "Womit es beginnt", es: "Dónde empezar", fr: "Par où commencer", pl: "Od czego zacząć")));
    let start: Start = store::load(START);
    let entry = gtk::Entry::builder().text(&start.folder).placeholder_text("~").width_chars(22).valign(gtk::Align::Center).build();
    entry.connect_changed(|e| store::save(START, &Start { folder: e.text().trim().into() }));
    list.append(&row(
        t!("Папка нового окна", "Folder of a new window", de: "Ordner eines neuen Fensters", es: "Carpeta de una ventana nueva", fr: "Dossier d’une nouvelle fenêtre", pl: "Folder nowego okna"),
        &entry,
    ));
    // Only when it is installed, not in a build that somebody tries out.
    let id = "io.github.alesloa.Smooth.Files.desktop";
    if let Some(app) = gio::AppInfo::all().into_iter().find(|a| a.id().is_some_and(|i| i == id)) {
        let usual = || gio::AppInfo::default_for_type("inode/directory", false).and_then(|a| a.id()).is_some_and(|i| i == id);
        let b = gtk::Button::builder().label(t!("Сделать", "Use it", de: "Verwenden", es: "Usar", fr: "Utiliser", pl: "Użyj")).sensitive(!usual()).valign(gtk::Align::Center).build();
        b.connect_clicked(move |b| b.set_sensitive(app.set_as_default_for_type("inode/directory").is_err()));
        list.append(&row(t!("Открывать папки этой программой", "Open folders with this app", de: "Ordner mit dieser App öffnen", es: "Abrir carpetas con esta aplicación", fr: "Ouvrir les dossiers avec cette application", pl: "Otwieraj foldery tą aplikacją"), &b));
    }
    win.present();
}
fn head(text: &str) -> gtk::Label {
    let l = gtk::Label::builder().label(text).xalign(0.0).margin_top(10).margin_bottom(2).build();
    l.add_css_class("dim");
    l
}
fn row(name: &str, with: &impl IsA<gtk::Widget>) -> gtk::Box {
    let b = gtk::Box::builder().spacing(16).height_request(34).build();
    b.append(&gtk::Label::builder().label(name).xalign(0.0).hexpand(true).wrap(true).build());
    b.append(with);
    b
}
