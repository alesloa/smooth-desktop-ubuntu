//! Properties of files: general, rights, details.
mod drive;
mod rights;

use crate::jobs::parts::{self, label, lines, row, short, signed, table, value};
use gtk::prelude::*;
use rights::{common, Level, LEVELS, WHO};
use smooth_fs::drives::Drive;
use smooth_fs::info::{self, Total};
use smooth_fs::{icons, open as with, Cancel, Entry};
use smooth_kit::{async_channel, dialog, fmt, glib, gtk, t, task, tf};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

/// Properties of a drive, with how full it is.
pub fn open_drive(parent: &gtk::Window, d: &Drive) {
    drive::open(parent, d);
}
fn title() -> &'static str {
    t!("Свойства", "Properties", ar: "خصائص", ja: "プロパティ", pt: "Propriedades", zh: "属性", es: "Propiedades", de: "Eigenschaften", fr: "Propriétés", tr: "Özellikler", tw: "內容", uk: "Властивості", pl: "Właściwości")
}
/// `2,400,000 bytes`
fn bytes(n: u64) -> String {
    let n = grouped(n);
    tf!("{} байт", "{} bytes", de: "{} Bytes", es: "{} bytes", fr: "{} octets", pt: "{} bytes", it: "{} byte", uk: "{} байт", pl: "Bajty: {}", ja: "{} バイト", zh: "{} 字节", tw: "{} 位元組", n)
}
fn grouped(n: u64) -> String {
    let (s, sep) = (n.to_string(), if smooth_kit::lang::comma() { '\u{a0}' } else { ',' });
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(sep);
        }
        out.push(c);
    }
    out
}

pub fn open(parent: &gtk::Window, files: Vec<Entry>) {
    parts::sheet();
    if files.is_empty() {
        return;
    }
    let (win, body) = dialog::window(parent, title(), 460);
    body.append(&head(&files));
    let files = Rc::new(files);
    let pages = gtk::Stack::builder().vhomogeneous(false).interpolate_size(false).build();
    let stop = Cancel::default();
    pages.add_named(&general(&win, &files, &stop), Some("general"));
    let mut names = vec![t!("Общие", "General", de: "Allgemein", es: "General", fr: "Général", pt: "Geral", it: "Generale", uk: "Загальні", pl: "Ogólne", ja: "全般", zh: "常规", tw: "一般")];
    let mut keys = vec!["general"];
    // Nobody can change the rights of something in an archive.
    if files.iter().all(|e| e.inside.is_none() && !e.broken) {
        pages.add_named(&may(&files), Some("rights"));
        names
            .push(t!("Права", "Permissions", de: "Rechte", es: "Permisos", fr: "Droits", pt: "Permissões", it: "Permessi", uk: "Права", pl: "Uprawnienia", ja: "アクセス許可", zh: "权限", tw: "權限"));
        keys.push("rights");
    }
    let about = table();
    if let [e] = &files[..] {
        if !e.folder && e.inside.is_none() {
            pages.add_named(&about, Some("details"));
            names.push(t!("Таблица", "Details", ar: "التفاصيل", ja: "詳細", pt: "Detalhes", zh: "详细信息", es: "Detalles", de: "Details", fr: "Détails", tr: "Ayrıntılar", tw: "詳細資料", ko: "자세히", uk: "Таблиця", pl: "Szczegóły"));
            keys.push("details");
            fill(&about, e);
        }
    }
    if names.len() > 1 {
        let to = pages.clone();
        body.append(&parts::modes(&names, 0, move |i| to.set_visible_child_name(keys[i])));
    }
    body.append(&pages);
    win.connect_close_request(move |_| {
        stop.cancel();
        glib::Propagation::Proceed
    });
    finish(&win, &body);
}
/// The button at the foot. Several of these windows can be open, beside the files they are about.
fn finish(win: &gtk::Window, body: &gtk::Box) {
    let close = parts::button(parts::close(), Some("primary"));
    let me = win.downgrade();
    close.connect_clicked(move |_| me.upgrade().iter().for_each(|w| w.close()));
    body.append(&parts::foot(&[&close]));
    win.set_modal(false);
    win.set_default_widget(Some(&close));
    win.present();
    gtk::prelude::GtkWindowExt::set_focus(win, Some(&close));
}

/// The picture, the name and the type.
fn head(files: &[Entry]) -> gtk::Box {
    let b = gtk::Box::builder().spacing(14).build();
    b.append(&parts::picture(&files[0], 56));
    let (name, kind) = match files {
        [e] => (e.name.clone(), kind(e)),
        _ => (tf!("Выбрано: {}", "{} items selected", ar: "تم تحديد {} من العناصر", ja: "{} 個の項目を選択", pt: "{} itens selecionados", zh: "已选择 {} 项", es: "{} elementos seleccionados", de: "{} Elemente ausgewählt", fr: "{} éléments sélectionnés", tr: "{} öğe seçildi", tw: "已選取 {} 個項目", ko: "{}개 항목 선택됨", uk: "Вибрано елементів: {}", pl: "Zaznaczone elementy: {}", files.len()), common(files, kind).unwrap_or_else(|| t!("Разные типы", "Several types", de: "Verschiedene Typen", es: "Varios tipos", fr: "Plusieurs types", pt: "Vários tipos", it: "Tipi diversi", uk: "Різні типи", pl: "Różne typy", ja: "複数の種類", zh: "多种类型", tw: "多種類型").into())),
    };
    let words = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(2).valign(gtk::Align::Center).build();
    let name_ = short(&name, &["strong"]);
    name_.set_tooltip_text(Some(&name));
    words.append(&name_);
    words.append(&label(&kind, &["dim"]));
    b.append(&words);
    b
}
fn kind(e: &Entry) -> String {
    if e.broken {
        return t!("Ссылка в никуда", "Link that leads nowhere", de: "Verknüpfung ohne Ziel", es: "Enlace sin destino", fr: "Lien sans cible", pt: "Link sem destino", it: "Collegamento senza destinazione", uk: "Посилання в нікуди", pl: "Łącze donikąd", ja: "リンク切れ", zh: "失效的链接", tw: "失效的連結").into();
    }
    let k = info::kind(e);
    if e.link.is_some() {
        tf!("Ссылка: {}", "Link to: {}", de: "Verknüpfung: {}", es: "Enlace: {}", fr: "Lien : {}", pt: "Link: {}", it: "Collegamento: {}", uk: "Посилання: {}", pl: "Łącze: {}", ja: "リンク: {}", zh: "链接：{}", tw: "連結：{}", k)
    } else {
        k
    }
}

fn general(win: &gtk::Window, files: &Rc<Vec<Entry>>, stop: &Cancel) -> gtk::Grid {
    let t = table();
    let one = if let [e] = &files[..] { Some(e) } else { None };
    if files.iter().all(|e| !e.folder && e.inside.is_none() && !e.broken) && common(files, |e| e.mime.clone()).is_some() {
        row(&t, t!("Открывается в", "Opens with", de: "Öffnen mit", es: "Se abre con", fr: "S’ouvre avec", pt: "Abre com", it: "Si apre con", uk: "Відкривається в", pl: "Otwierane w", ja: "プログラム", zh: "打开方式", tw: "開啟檔案"), &opens(win, files)).set_valign(gtk::Align::Center);
    }
    if let Some(at) = common(files, |e| e.origin.as_ref().unwrap_or(&e.path).parent().map(|p| p.to_path_buf())).flatten() {
        let name = if files[0].origin.is_some() {
            t!("Было в", "It was in", de: "War in", es: "Estaba en", fr: "Était dans", pt: "Estava em", it: "Era in", uk: "Було в", pl: "Było w", ja: "元の場所", zh: "原位置", tw: "原始位置")
        } else {
            t!("Расположение", "Location", ar: "الموقع", ja: "場所", pt: "Local", zh: "位置", es: "Ubicación", de: "Speicherort", fr: "Emplacement", tr: "Konum", tw: "位置", ko: "위치", uk: "Розташування", pl: "Lokalizacja")
        };
        row(&t, name, &value(&at.to_string_lossy()));
    }
    if let Some(to) = one.and_then(|e| e.link.as_ref()) {
        row(
            &t,
            t!("Ведёт к", "Leads to", de: "Ziel", es: "Lleva a", fr: "Mène à", pt: "Leva a", it: "Porta a", uk: "Веде до", pl: "Prowadzi do", ja: "リンク先", zh: "指向", tw: "指向"),
            &value(&to.to_string_lossy()),
        );
    }
    let (size, disk, holds) = (value(""), value(""), value(""));
    row(
        &t,
        t!("Размер", "Size", ar: "الحجم", ja: "サイズ", pt: "Tamanho", zh: "大小", es: "Tamaño", de: "Größe", fr: "Taille", tr: "Boyut", tw: "大小", ko: "크기", uk: "Розмір", pl: "Rozmiar"),
        &size,
    );
    let inside = files.iter().any(|e| e.inside.is_some());
    if !inside {
        row(
            &t,
            t!("На диске", "On the disk", de: "Auf dem Datenträger", es: "En el disco", fr: "Sur le disque", pt: "No disco", it: "Sul disco", uk: "На диску", pl: "Na dysku", ja: "ディスク上", zh: "占用空间", tw: "磁碟大小"),
            &disk,
        );
    }
    let many = files.len() > 1 || files[0].folder;
    if many && !inside {
        row(&t, t!("Содержит", "Contains", de: "Enthält", es: "Contiene", fr: "Contient", pt: "Contém", it: "Contiene", uk: "Містить", pl: "Zawiera", ja: "内容", zh: "包含", tw: "包含"), &holds);
    }
    let first = Total { bytes: files.iter().map(|e| e.size).sum(), ..Total::default() };
    let put = move |t: Total, done: bool| {
        // More may come as long as it counts.
        let on = if done { "" } else { " …" };
        size.set_text(&format!("{} ({}){on}", fmt::size(t.bytes), bytes(t.bytes)));
        disk.set_text(&if done { format!("{} ({})", fmt::size(t.on_disk), bytes(t.on_disk)) } else { "…".into() });
        holds.set_text(&format!("{}{on}", contents(t)));
    };
    put(first, inside);
    if !inside {
        measure(files.iter().map(|e| e.path.clone()).collect(), stop.clone(), put);
    }
    if let Some(e) = one {
        let mut times = vec![];
        if e.deleted != 0 {
            times.push((t!("Удалено", "Deleted", de: "Gelöscht", es: "Eliminado", fr: "Supprimé", pt: "Excluído", it: "Eliminato", uk: "Видалено", pl: "Usunięto", ja: "削除日時", zh: "删除时间", tw: "刪除時間"), e.deleted));
        }
        times.push((t!("Дата изменения", "Date modified", ar: "تاريخ التعديل", ja: "更新日時", pt: "Data de modificação", zh: "修改日期", es: "Fecha de modificación", de: "Änderungsdatum", fr: "Date de modification", tr: "Değiştirilme tarihi", tw: "修改日期", ko: "수정한 날짜", uk: "Дата змінення", pl: "Data modyfikacji"), e.modified));
        times.push((t!("Дата создания", "Date created", de: "Erstellt am", es: "Fecha de creación", fr: "Date de création", pt: "Data de criação", it: "Data di creazione", uk: "Дата створення", pl: "Data utworzenia", ja: "作成日時", zh: "创建日期", tw: "建立日期"), e.created));
        times.push((t!("Открывали", "Last opened", de: "Zuletzt geöffnet", es: "Último acceso", fr: "Dernier accès", pt: "Último acesso", it: "Ultimo accesso", uk: "Останній доступ", pl: "Ostatnio otwarty", ja: "アクセス日時", zh: "访问时间", tw: "存取日期"), e.accessed));
        for (name, at) in times.into_iter().filter(|(_, at)| *at != 0) {
            row(&t, name, &value(&fmt::friendly(at)));
        }
    }
    t
}
/// `Files: 12, folders: 3`, which is right for one of them as well.
fn contents(t: Total) -> String {
    tf!("файлов: {}, папок: {}", "Files: {}, folders: {}", de: "Dateien: {}, Ordner: {}", es: "Archivos: {}, carpetas: {}", fr: "Fichiers : {}, dossiers : {}", pt: "Arquivos: {}, pastas: {}", it: "File: {}, cartelle: {}", uk: "файлів: {}, папок: {}", pl: "plików: {}, folderów: {}", ja: "ファイル {}、フォルダー {}", zh: "{} 个文件，{} 个文件夹", tw: "{} 個檔案，{} 個資料夾", grouped(t.files), grouped(t.folders))
}
/// Adds up on a thread, and tells what it has on the way.
fn measure(mut paths: Vec<PathBuf>, stop: Cancel, put: impl Fn(Total, bool) + 'static) {
    let (tx, rx) = async_channel::unbounded();
    task::background(move || {
        let (t2, s) = (tx.clone(), stop.clone());
        // A link alone is next to nothing. Of interest is what it leads to.
        paths.iter_mut().filter(|p| p.is_symlink()).for_each(|p| *p = p.canonicalize().unwrap_or(p.clone()));
        let all = info::measure(&paths, &stop, &mut |t| {
            let _ = t2.try_send((t, false));
        });
        if !s.is() {
            let _ = tx.try_send((all, true));
        }
    });
    task::spawn(async move {
        while let Ok((t, done)) = rx.recv().await {
            put(t, done);
        }
    });
}
/// The usual app, and a button for another one.
fn opens(win: &gtk::Window, files: &Rc<Vec<Entry>>) -> gtk::Box {
    let b = gtk::Box::builder().spacing(8).valign(gtk::Align::Center).build();
    let (image, name) = (gtk::Image::builder().pixel_size(20).build(), label("", &[]));
    name.set_hexpand(true);
    name.set_ellipsize(gtk::pango::EllipsizeMode::End);
    let fresh = {
        let (files, image, name) = (files.clone(), image.clone(), name.clone());
        move || {
            let app = with::apps(&files[0].mime).into_iter().next();
            image.set_visible(app.is_some());
            match &app {
                Some(a) => {
                    a.icon().iter().for_each(|i| image.set_paintable(Some(&icons::lookup(i, 20, 2))));
                    name.set_text(&a.display_name());
                }
                None => name.set_text(t!("Нет приложения", "No app", de: "Keine App", es: "Ninguna aplicación", fr: "Aucune application", pt: "Nenhum aplicativo", it: "Nessuna app", uk: "Немає застосунку", pl: "Brak aplikacji", ja: "アプリなし", zh: "无应用", tw: "沒有應用程式")),
            }
        }
    };
    fresh();
    let change = parts::button(
        t!("Изменить…", "Change…", de: "Ändern…", es: "Cambiar…", fr: "Modifier…", pt: "Alterar…", it: "Cambia…", uk: "Змінити…", pl: "Zmień…", ja: "変更…", zh: "更改…", tw: "變更…"),
        None,
    );
    let (me, files) = (win.downgrade(), files.clone());
    change.connect_clicked(move |_| me.upgrade().iter().for_each(|w| crate::chooser::open_for(w, files.to_vec(), true, fresh.clone())));
    b.append(&image);
    b.append(&name);
    b.append(&change);
    b
}

/// What a picture or a film says of itself.
fn fill(t: &gtk::Grid, e: &Entry) {
    let (t, e) = (t.clone(), e.clone());
    task::spawn(async move {
        let own = [
            (t!("Тип", "Type", ar: "النوع", ja: "種類", pt: "Tipo", zh: "类型", es: "Tipo", de: "Typ", fr: "Type", tr: "Tür", tw: "類型", ko: "유형", uk: "Тип", pl: "Typ"), kind(&e)),
            (t!("Тип MIME", "MIME type"), e.mime.to_string()),
        ];
        for (name, text) in own {
            row(&t, name, &value(&text));
        }
        let all = task::background(move || info::about(&e)).await.unwrap_or_default();
        for (name, text) in all {
            row(&t, &name, &value(&text));
        }
    });
}

/// Who may do what. A change is carried out at once.
fn may(files: &Rc<Vec<Entry>>) -> gtk::Box {
    let b = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).build();
    let t = table();
    b.append(&t);
    let wrong = lines("", &["bad", "small"]);
    wrong.set_visible(false);
    let mine = files.iter().all(info::is_mine);
    let folders = common(files, |e| e.folder);
    let folder = folders == Some(true);
    // What the files have now, in step with what was chosen.
    let now = Rc::new(RefCell::new(files.to_vec()));
    let set: Rc<dyn Fn(Vec<(PathBuf, u32, u32)>, bool)> = {
        let (now, wrong) = (now.clone(), wrong.clone());
        Rc::new(move |all, below| {
            for (path, mode, mask) in all.iter().filter(|_| !below) {
                now.borrow_mut().iter_mut().filter(|e| e.path == *path).for_each(|e| e.mode = e.mode & !mask | mode);
            }
            let wrong = wrong.clone();
            task::spawn(async move {
                let end = task::background(move || all.iter().try_for_each(|(p, mode, mask)| info::set_mode(p, *mode, *mask, below))).await;
                let why = end.ok().and_then(|r| r.err()).map(|e| e.to_string());
                wrong.set_visible(why.is_some());
                wrong.set_text(&why.unwrap_or_default());
            });
        })
    };
    let owner = common(files, |e| e.uid).map(info::user).unwrap_or_default();
    let group = common(files, |e| e.gid).map(info::group).unwrap_or_default();
    let who = [
        (
            t!("Владелец", "Owner", de: "Besitzer", es: "Propietario", fr: "Propriétaire", pt: "Proprietário", it: "Proprietario", uk: "Власник", pl: "Właściciel", ja: "所有者", zh: "所有者", tw: "擁有者"),
            owner.clone(),
        ),
        (t!("Группа", "Group", de: "Gruppe", es: "Grupo", fr: "Groupe", pt: "Grupo", it: "Gruppo", uk: "Група", pl: "Grupa", ja: "グループ", zh: "组", tw: "群組"), group),
        (t!("Остальные", "Others", de: "Andere", es: "Otros", fr: "Autres", pt: "Outros", it: "Altri", uk: "Інші", pl: "Inni", ja: "その他", zh: "其他人", tw: "其他人"), String::new()),
    ];
    for ((name, of), bit) in who.into_iter().zip(WHO) {
        let line = gtk::Box::builder().spacing(12).build();
        let l = short(&of, &[]);
        l.set_hexpand(true);
        line.append(&l);
        let level = common(files, |e| Level::of(e.mode, bit));
        line.append(&levels(level, folder, mine, {
            let (now, set) = (now.clone(), set.clone());
            move |l| {
                let bits = |e: &Entry| {
                    let (mode, mask) = l.bits(bit, e.folder);
                    (e.path.clone(), mode, mask)
                };
                let all = now.borrow().iter().map(bits).collect();
                set(all, false)
            }
        }));
        let l = row(&t, name, &line);
        l.set_valign(gtk::Align::Center);
    }
    if folders == Some(false) {
        let c = gtk::CheckButton::with_label(
            t!("Можно запускать как программу", "May run as a program", de: "Darf als Programm ausgeführt werden", es: "Se puede ejecutar como programa", fr: "Peut être exécuté comme un programme", pt: "Pode ser executado como programa", it: "Può essere eseguito come programma", uk: "Можна запускати як програму", pl: "Może działać jako program", ja: "プログラムとして実行できる", zh: "可作为程序运行", tw: "可作為程式執行"),
        );
        let on = common(files, rights::runs);
        c.set_active(on == Some(true));
        c.set_inconsistent(on.is_none());
        c.set_sensitive(mine);
        let (now, set) = (now.clone(), set.clone());
        c.connect_toggled(move |c| {
            c.set_inconsistent(false);
            let all = now.borrow().iter().map(|e| (e.path.clone(), rights::run_bits(e, c.is_active()), 0o111)).collect();
            set(all, false)
        });
        b.append(&c);
    }
    if folder && mine {
        let inside = signed(
            "folder_open",
            t!("Применить ко всему внутри", "Use this for everything inside", de: "Für den ganzen Inhalt übernehmen", es: "Aplicar a todo el contenido", fr: "Appliquer à tout le contenu", pt: "Aplicar a todo o conteúdo", it: "Applica a tutto il contenuto", uk: "Застосувати до всього всередині", pl: "Zastosuj do całej zawartości", ja: "中のすべてに適用", zh: "应用于全部内容", tw: "套用到所有內容"),
        );
        inside.set_halign(gtk::Align::Start);
        let busy = Cell::new(false);
        inside.connect_clicked(move |b| {
            if !busy.replace(true) {
                b.set_sensitive(false);
                let all = now.borrow().iter().map(|e| (e.path.clone(), e.mode & 0o666, 0o666)).collect();
                set(all, true);
            }
        });
        b.append(&inside);
    }
    if !mine {
        let text = if owner.is_empty() {
            t!("Менять права может только владелец.", "Only the owner can change this.", de: "Nur der Besitzer kann das ändern.", es: "Solo el propietario puede cambiar esto.", fr: "Seul le propriétaire peut changer cela.", pt: "Só o proprietário pode mudar isto.", it: "Solo il proprietario può cambiarlo.", uk: "Змінити це може лише власник.", pl: "Może to zmienić tylko właściciel.", ja: "変更できるのは所有者だけです。", zh: "只有所有者可以更改。", tw: "只有擁有者可以變更。").to_string()
        } else {
            tf!("Менять права может только {}.", "Only {} can change this.", de: "Nur {} kann das ändern.", es: "Solo {} puede cambiar esto.", fr: "Seul {} peut changer cela.", pt: "Só {} pode mudar isto.", it: "Solo {} può cambiarlo.", uk: "Змінити це може лише {}.", pl: "Może to zmienić tylko {}.", ja: "変更できるのは {} だけです。", zh: "只有 {} 可以更改。", tw: "只有 {} 可以變更。", owner)
        };
        b.append(&lines(&text, &["dim"]));
    }
    b.append(&wrong);
    b
}
/// `None` has a line of its own on top, which goes when something is chosen.
fn levels(at: Option<Level>, folder: bool, on: bool, pick: impl Fn(Level) + 'static) -> gtk::DropDown {
    let mut names: Vec<&str> = LEVELS.iter().map(|l| l.name(folder)).collect();
    if at.is_none() {
        names.push("—");
    }
    let d = gtk::DropDown::from_strings(&names);
    d.set_selected(at.and_then(|l| LEVELS.iter().position(|x| *x == l)).unwrap_or(LEVELS.len()) as u32);
    d.set_width_request(190);
    d.set_sensitive(on);
    d.connect_selected_notify(move |d| LEVELS.get(d.selected() as usize).iter().for_each(|l| pick(**l)));
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_numbers_are_grouped() {
        assert_eq!([0, 999, 1000, 2_400_000].map(grouped), ["0", "999", "1,000", "2,400,000"]);
        assert_eq!(contents(Total { files: 1200, folders: 3, ..Total::default() }), "Files: 1,200, folders: 3");
    }
}
