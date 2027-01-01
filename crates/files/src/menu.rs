//! What a right click opens, and the menus under the buttons of the window.
use crate::window::keymap;
use crate::{extras, labels, Cmd, Host, How};
use smooth_fs::listing::{GroupBy, SortBy};
use smooth_fs::places::Place;
use smooth_fs::prefs::{self, Look, Settings, View};
use smooth_fs::{archive, clip, drives::Drive, icons, open, places, trash, undo, Entry, Location};
use smooth_kit::gio::prelude::*;
use smooth_kit::gtk::{self, prelude::*};
use smooth_kit::menu::{self, Item, Row};
use smooth_kit::{gio, glib, t, task};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;

mod extra;

/// What a row does: nearly always a command of the window, and for the few things that are none of its business a call.
#[derive(Clone)]
enum Do {
    Run(Cmd),
    Call(Rc<dyn Fn(&Rc<dyn Host>)>),
}
type Rows = Vec<Row<Do>>;

fn run(text: impl Into<String>, sign: &'static str, cmd: Cmd) -> Item<Do> {
    Item::new(text, Do::Run(cmd)).sign(sign)
}
fn call(text: impl Into<String>, sign: &'static str, f: impl Fn(&Rc<dyn Host>) + 'static) -> Item<Do> {
    Item::new(text, Do::Call(Rc::new(f))).sign(sign)
}
/// A setting that is on or off.
fn switch(text: impl Into<String>, sign: &'static str, on: bool, flip: fn(&mut Settings)) -> Item<Do> {
    call(text, sign, move |_| prefs::change(flip)).checked(on)
}
/// The same for one of `extras`.
fn extra((text, sign, field): extras::Switch) -> Item<Do> {
    call(text, sign, move |_| extras::change(|e| *field(e) ^= true)).checked(*field(&mut extras::extras()))
}
/// For a folder in the list. One in an archive, or one that only has an address, is no folder that could be remembered.
fn label_of(e: &Entry) -> Option<Row<Do>> {
    (e.folder && e.inside.is_none() && e.path.is_absolute()).then(|| label(&e.path))
}
fn themes() -> Row<Do> {
    let now = extras::extras().theme;
    let rows = extras::themes().map(|(own, text)| Item::new(text, Do::Call(Rc::new(move |_: &Rc<dyn Host>| extras::change(|e| e.theme = own)))).checked(own == now).into());
    Item::more(extras::theme_text(), rows.into()).sign("color").into()
}
/// "Color label" for a folder.
fn label(dir: &Path) -> Row<Do> {
    let dir = Rc::new(dir.to_path_buf());
    let set = |color| {
        let dir = dir.clone();
        Do::Call(Rc::new(move |h: &Rc<dyn Host>| labels::told(h, labels::set(&dir, color))))
    };
    Item::more(labels::menu_text(), labels::rows(&dir, set)).sign("tag").into()
}
/// No lines at the ends, and never two of them.
fn tidy(rows: Rows) -> Rows {
    let mut out: Rows = vec![];
    for r in rows {
        if !matches!(r, Row::Line) || !matches!(out.last(), None | Some(Row::Line)) {
            out.push(r);
        }
    }
    if matches!(out.last(), Some(Row::Line)) {
        out.pop();
    }
    out
}
fn show(host: &Rc<dyn Host>, on: &gtk::Widget, x: f64, y: f64, rows: Rows) {
    let host = host.clone();
    menu::show(on, x, y, tidy(rows), move |d| match d {
        Do::Run(c) => host.run(c),
        Do::Call(f) => f(&host),
    });
}

/// For the selection, or for the place itself if nothing is chosen.
pub fn files(host: &Rc<dyn Host>, on: &gtk::Widget, x: f64, y: f64, look: &Look) {
    let (chosen, at) = (host.selection(), host.location());
    let (host, on, look) = (host.clone(), on.clone(), look.clone());
    with_disk(chosen, at, move |chosen, at, disk| {
        let rows = match (&at, chosen.is_empty()) {
            (Location::Trash, true) => in_trash(),
            (Location::Trash, false) => trashed(),
            (Location::Archive { .. }, false) => packed(&chosen),
            (_, true) => empty(&at, &look, &disk),
            (_, false) => items(&chosen, &at, &disk),
        };
        show(&host, &on, x, y, rows);
    });
}
/// The button `New`.
pub fn new(host: &Rc<dyn Host>, on: &gtk::Widget) {
    let (host, on) = (host.clone(), on.clone());
    with_disk(vec![], host.location(), move |_, _, disk| show(&host, &on, 0.0, under(&on), fresh(&disk.templates)));
}
/// The button with the three dots: the menu of the folder, with the parts of the window below.
pub fn more(host: &Rc<dyn Host>, on: &gtk::Widget, look: &Look) {
    let (host, on, look) = (host.clone(), on.clone(), look.clone());
    with_disk(vec![], host.location(), move |_, at, disk| {
        let mut rows = if at == Location::Trash { in_trash() } else { empty(&at, &look, &disk) };
        let end = rows.iter().rposition(|r| matches!(r, Row::Line)).map_or(rows.len(), |i| i + 1);
        let window = vec![
            run(t!("Новая вкладка", "New tab", ja: "新しいタブ", pt: "Nova guia", zh: "新建标签页", es: "Nueva pestaña", de: "Neuer Tab", fr: "Nouvel onglet", tr: "Yeni sekme", tw: "新增分頁", uk: "Нова вкладка", ar: "علامة تبويب جديدة", pl: "Nowa karta"), "tab_add", Cmd::NewTab).keys(keymap::of("new_tab")).into(),
            run(t!("Новое окно", "New window", ja: "新しいウィンドウ", pt: "Nova janela", zh: "新建窗口", es: "Nueva ventana", de: "Neues Fenster", fr: "Nouvelle fenêtre", tr: "Yeni pencere", tw: "新增視窗", uk: "Нове вікно", pl: "Nowe okno"), "window_new", Cmd::NewWindow).keys("Ctrl+N").into(),
            run(split_text(), "layout_column_two", Cmd::Split).into(),
            run(t!("Настройки", "Settings", ar: "الإعدادات", ja: "設定", pt: "Configurações", zh: "设置", cs: "Nastavení", es: "Configuración", de: "Einstellungen", fr: "Paramètres", tr: "Ayarlar", tw: "設定", ko: "설정", uk: "Налаштування", pl: "Ustawienia"), "settings", Cmd::Settings).into(),
            Row::Line,
        ];
        rows.splice(end..end, window);
        show(&host, &on, 0.0, under(&on), rows);
    });
}
/// The button for the view.
pub fn view(host: &Rc<dyn Host>, on: &gtk::Widget, look: &Look) {
    show(host, on, 0.0, under(on), views(&host.location(), look, &prefs::settings()));
}
/// The button or the heading that says what the files are sorted by.
pub fn sort(host: &Rc<dyn Host>, on: &gtk::Widget, x: f64, y: f64, look: &Look) {
    show(host, on, x, y, sorts(&host.location(), look));
}
/// A drive on the page with all of them, or in the side pane.
pub fn drive(host: &Rc<dyn Host>, on: &gtk::Widget, x: f64, y: f64, d: &Drive) {
    show(host, on, x, y, of_drive(d));
}
/// A row of the side pane.
pub fn place(host: &Rc<dyn Host>, on: &gtk::Widget, x: f64, y: f64, p: &Place) {
    show(host, on, x, y, of_place(p, trash::is_empty()));
}

fn under(on: &gtk::Widget) -> f64 {
    f64::from(on.height()) + 3.0
}

/// What only the disk knows, looked up beside the window.
#[derive(Default)]
struct Disk {
    templates: Vec<PathBuf>,
    scripts: Vec<Script>,
    /// Programs the user gives files to.
    own: Vec<smooth_fs::share::Own>,
    /// A link leads here.
    target: Option<PathBuf>,
    /// The user cannot write here without an administrator.
    guarded: bool,
    /// A program, by its rights and by its first bytes.
    program: bool,
}
#[derive(Debug, PartialEq)]
enum Script {
    File(PathBuf),
    Folder(String, Vec<Script>),
}
fn with_disk(chosen: Vec<Entry>, at: Location, then: impl FnOnce(Vec<Entry>, Location, Disk) + 'static) {
    let templates = glib::user_special_dir(glib::UserDirectory::Templates);
    let scripts = glib::user_data_dir().join("nautilus/scripts");
    task::spawn(async move {
        let got = task::background(move || {
            let one = if let [e] = &chosen[..] { Some(e) } else { None };
            let place = one.map(|e| e.path.as_path()).or(if chosen.is_empty() { at.folder() } else { None });
            let disk = Disk {
                templates: if chosen.is_empty() { inside(templates.as_deref().unwrap_or(Path::new(""))) } else { vec![] },
                scripts: if at.folder().is_some() || one.is_some() { read_scripts(&scripts, 3) } else { vec![] },
                own: if chosen.is_empty() { vec![] } else { smooth_fs::share::own() },
                target: one.filter(|e| e.link.is_some() && !e.broken).and_then(|e| e.path.canonicalize().ok()),
                guarded: place.is_some_and(|p| !may_write(p)),
                program: one.is_some_and(|e| !e.folder && e.mode & 0o111 != 0 && runs(&e.path)),
            };
            (chosen, at, disk)
        });
        if let Ok((chosen, at, disk)) = got.await {
            then(chosen, at, disk);
        }
    });
}
/// Templates and scripts, by name, without hidden ones.
fn inside(dir: &Path) -> Vec<PathBuf> {
    // A user without such a folder has the home folder in its place, and that one is no list of templates.
    if dir.as_os_str().is_empty() || dir == glib::home_dir() {
        return vec![];
    }
    let mut all: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| !named(p).starts_with('.') && !named(p).ends_with('~')).collect();
    all.sort_by_key(|p| named(p).to_lowercase());
    all
}
fn read_scripts(dir: &Path, deep: u8) -> Vec<Script> {
    inside(dir)
        .into_iter()
        .filter_map(|p| {
            let m = p.metadata().ok()?;
            if m.is_dir() {
                let all = if deep > 0 { read_scripts(&p, deep - 1) } else { vec![] };
                return (!all.is_empty()).then(|| Script::Folder(named(&p), all));
            }
            (m.permissions().mode() & 0o111 != 0).then_some(Script::File(p))
        })
        .collect()
}
fn may_write(p: &Path) -> bool {
    let can = gio::FILE_ATTRIBUTE_ACCESS_CAN_WRITE;
    gio::File::for_path(p).query_info(can, gio::FileQueryInfoFlags::NONE, gio::Cancellable::NONE).map_or(true, |i| i.boolean(can))
}
/// A program or a script, not a picture from a drive where every file may be run.
fn runs(p: &Path) -> bool {
    let mut head = [0; 4];
    p.is_file() && std::fs::File::open(p).and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head)).is_ok() && (head == *b"\x7fELF" || head.starts_with(b"#!"))
}
fn named(p: &Path) -> String {
    p.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}
fn stem(p: &Path) -> String {
    p.file_stem().map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

// Words that stand in more than one menu.
fn open_text() -> &'static str {
    t!("Открыть", "Open", ar: "فتح", ja: "開く", pt: "Abrir", zh: "打开", es: "Abrir", de: "Öffnen", fr: "Ouvrir", tr: "Aç", tw: "開啟", ko: "열기", uk: "Відкрити", pl: "Otwórz")
}
fn open_tab_text() -> &'static str {
    t!("Открыть в новой вкладке", "Open in new tab", ar: "فتح في علامة تبويب جديدة", ja: "新しいタブで開く", pt: "Abrir em nova guia", zh: "在新标签页中打开", es: "Abrir en nueva pestaña", de: "In neuem Tab öffnen", fr: "Ouvrir dans un nouvel onglet", tr: "Yeni sekmede aç", tw: "在新分頁中開啟", ko: "새 탭에서 열기", uk: "Відкрити в новій вкладці", pl: "Otwórz w nowej karcie")
}
fn copy_path_text() -> &'static str {
    t!("Копировать как путь", "Copy as path", ar: "نسخ كمسار", pt: "Copiar como caminho", zh: "复制文件地址", es: "Copiar como ruta", de: "Als Pfad kopieren", fr: "Copier en tant que chemin d’accès", tw: "複製為路徑", uk: "Копіювати як шлях", pl: "Kopiuj jako ścieżkę")
}
fn paste_text() -> &'static str {
    t!("Вставить", "Paste", ar: "لصق", ja: "貼り付け", pt: "Colar", zh: "粘贴", es: "Pegar", de: "Einfügen", fr: "Coller", tr: "Yapıştır", tw: "貼上", uk: "Вставити", pl: "Wklej")
}
fn terminal_text() -> &'static str {
    t!("Открыть в Терминале", "Open in Terminal", ar: "فتح في Terminal", ja: "ターミナルで開く", pt: "Abrir no Terminal", zh: "在终端中打开", es: "Abrir en Terminal", de: "In Terminal öffnen", fr: "Ouvrir dans le terminal", tr: "Terminal'de aç", tw: "在終端機中開啟", uk: "Відкрити в Терміналі", pl: "Otwórz w Terminalu")
}
fn properties_text() -> &'static str {
    t!("Свойства", "Properties", ar: "خصائص", ja: "プロパティ", pt: "Propriedades", zh: "属性", es: "Propiedades", de: "Eigenschaften", fr: "Propriétés", tr: "Özellikler", tw: "內容", uk: "Властивості", pl: "Właściwości")
}
fn location_text() -> &'static str {
    t!("Открыть расположение файла", "Open file location", ar: "فتح موقع الملف", ja: "ファイルの場所を開く", pt: "Abrir local do arquivo", zh: "打开文件所在位置", es: "Abrir ubicación del archivo", de: "Dateispeicherort öffnen", fr: "Ouvrir l’emplacement du fichier", tr: "Dosya konumunu aç", tw: "開啟檔案位置", uk: "Відкрити розташування файлу", pl: "Otwórz lokalizację pliku")
}
fn extract_text() -> &'static str {
    t!("Извлечь сюда", "Extract here", ja: "ここに展開", pt: "Extrair aqui", zh: "解压到此处", es: "Extraer aquí", de: "Hier entpacken", fr: "Extraire ici", tr: "Buraya çıkar", tw: "解壓縮至此處", uk: "Розпакувати сюди", ar: "استخراج هنا", pl: "Wyodrębnij tutaj")
}
fn empty_trash_text() -> &'static str {
    t!("Очистить корзину", "Empty trash", ar: "إفراغ سلة المحذوفات", ja: "ごみ箱を空にする", pt: "Esvaziar Lixeira", zh: "清空回收站", es: "Vaciar la Papelera de reciclaje", de: "Papierkorb leeren", fr: "Vider la Corbeille", tr: "Geri Dönüşüm Kutusu'nu boşalt", tw: "清理資源回收筒", uk: "Очистити Кошик", pl: "Opróżnij Kosz")
}
fn split_text() -> &'static str {
    t!("Две панели", "Split view", ja: "分割表示", pt: "Exibição dividida", zh: "拆分视图", es: "Vista dividida", de: "Geteilte Ansicht", fr: "Affichage partagé", tr: "Bölünmüş görünüm", tw: "分割檢視", uk: "Дві панелі", pl: "Widok podzielony")
}
fn admin(text: &'static str) -> Item<Do> {
    run(text, "shield_person", Cmd::AsAdmin)
}
fn as_admin_text() -> &'static str {
    t!("Открыть от имени администратора", "Open as administrator", ar: "فتح كمسؤول", ja: "管理者として開く", pt: "Abrir como administrador", zh: "以管理员身份打开", es: "Abrir como administrador", de: "Als Administrator öffnen", fr: "Ouvrir en tant qu'administrateur", tr: "Yönetici olarak aç", tw: "以系統管理員身分開啟", uk: "Відкрити від імені адміністратора", pl: "Otwórz jako administrator")
}

/// One file, several, or folders.
fn items(all: &[Entry], at: &Location, disk: &Disk) -> Rows {
    let one = if let [e] = all { Some(e) } else { None };
    let folder = one.filter(|e| e.folder);
    let file = one.filter(|e| !e.folder);
    let found = matches!(at, Location::Search(_) | Location::Recent | Location::Home);
    let mut m: Rows = vec![run(open_text(), "open_folder", Cmd::Open).into()];
    if disk.program {
        m.push(admin(t!("Запуск от имени администратора", "Run as administrator", ar: "تشغيل كمسؤول", ja: "管理者として実行", pt: "Executar como administrador", zh: "以管理员身份运行", es: "Ejecutar como administrador", de: "Als Administrator ausführen", fr: "Exécuter en tant qu’administrateur", tr: "Yönetici olarak çalıştır", tw: "以系統管理員身分執行", ko: "관리자 권한으로 실행", uk: "Запуск від імені адміністратора", pl: "Uruchom jako administrator")).into());
    } else if disk.guarded {
        m.push(admin(as_admin_text()).into());
    }
    m.extend(file.and_then(extra::in_terminal));
    if file.is_some_and(|e| e.mime.contains("script") || e.mode & 0o111 != 0 && e.mime.starts_with("text/")) {
        if let Some(app) = open::apps("text/plain").into_iter().next() {
            m.push(run(t!("Изменить", "Edit", ar: "تحرير", ja: "編集", pt: "Editar", zh: "编辑", es: "Editar", de: "Bearbeiten", fr: "Modifier", tr: "Düzenle", tw: "編輯", ko: "편집", uk: "Змінити", pl: "Edytuj"), "edit", Cmd::OpenWith(Some(app))).into());
        }
    }
    if folder.is_some() {
        m.push(run(open_tab_text(), "open", Cmd::OpenIn(How::Tab { front: false })).into());
        m.push(run(t!("Открыть в новом окне", "Open in new window", ja: "新しいウィンドウで開く", pt: "Abrir em nova janela", zh: "在新窗口中打开", es: "Abrir en ventana nueva", de: "In neuem Fenster öffnen", fr: "Ouvrir dans une nouvelle fenêtre", tr: "Yeni pencerede aç", tw: "在新視窗中開啟", uk: "Відкрити в новому вікні", pl: "Otwórz w nowym oknie"), "window_new", Cmd::OpenIn(How::Window)).into());
    }
    if all.iter().all(|e| !e.folder) {
        m.push(Item::more(t!("Открыть в", "Open with", pl: "Otwórz w", de: "Öffnen mit", es: "Abrir con", fr: "Ouvrir avec", pt: "Abrir com", tr: "Şununla aç:", uk: "Відкрити в", ar: "فتح باستخدام", ja: "アプリで開く:", zh: "打开方式:", tw: "開啟方式:"), with(all)).sign("apps").into());
    }
    if file.is_some_and(|e| e.mime.starts_with("image/")) {
        m.push(run(t!("Сделать фоновым изображением рабочего стола", "Set as desktop background", ja: "デスクトップの背景に設定", pt: "Definir como plano de fundo da área de trabalho", zh: "设置为桌面背景", es: "Establecer como fondo de escritorio", de: "Als Desktophintergrund festlegen", fr: "Choisir comme arrière-plan du Bureau", tr: "Masaüstü arka planı olarak ayarla", tw: "設定為桌面背景", uk: "Зробити фоновим зображенням робочого стола", ar: "تعيين كخلفية لسطح المكتب", pl: "Ustaw jako tło pulpitu"), "desktop", Cmd::Wallpaper).into());
    }
    if found && one.is_some() {
        m.push(run(location_text(), "folder_open", Cmd::ShowInFolder).into());
    } else if let Some(to) = disk.target.as_deref().and_then(Path::parent).map(Into::into) {
        m.push(call(location_text(), "folder_open", move |h| h.go(Location::Folder(PathBuf::clone(&to)), How::Here)).into());
    }
    m.push(Row::Line);
    m.push(
        run(t!("Вырезать", "Cut", ar: "قص", ja: "切り取り", pt: "Recortar", zh: "剪切", es: "Cortar", de: "Ausschneiden", fr: "Couper", tw: "剪下", uk: "Вирізати", pl: "Wytnij"), "cut", Cmd::Cut)
            .into(),
    );
    m.push(run(t!("Копировать", "Copy", ar: "نسخ", ja: "コピー", pt: "Copiar", zh: "复制", es: "Copiar", de: "Kopieren", fr: "Copier", tr: "Kopyala", tw: "複製", ko: "복사", uk: "Копіювати", pl: "Kopiuj"), "copy", Cmd::Copy).into());
    m.extend(extra::paste_into(folder));
    m.push(run(copy_path_text(), "link", Cmd::CopyPath).into());
    if at.folder().is_some() {
        m.push(run(t!("Создать ярлык", "Create link", ar: "إنشاء اختصار", ja: "ショートカットの作成", pt: "Criar atalho", zh: "创建快捷方式", cs: "Vytvořit zástupce", es: "Crear acceso directo", de: "Verknüpfung erstellen", fr: "Créer un raccourci", tr: "Kısayol oluştur", tw: "建立捷徑", ko: "바로 가기 만들기", uk: "Створити ярлик", pl: "Utwórz skrót"), "link", Cmd::LinkHere).into());
    }
    if let Some(to) = glib::user_special_dir(glib::UserDirectory::Desktop).filter(|d| at.folder() != Some(d)) {
        let from = all.iter().map(|e| e.path.clone()).collect();
        m.push(run(t!("Отправить на рабочий стол (ярлык)", "Send to desktop (create link)", ar: "إرسال إلى سطح المكتب (إنشاء اختصار)", ja: "デスクトップへ送る (ショートカットの作成)", pt: "Enviar para a área de trabalho (criar atalho)", zh: "发送到桌面快捷方式", cs: "Odeslat na plochu (vytvořit zástupce)", es: "Enviar al escritorio (crear acceso directo)", de: "An Desktop senden (Verknüpfung erstellen)", fr: "Envoyer sur le Bureau (créer un raccourci)", tr: "Masaüstüne gönder (kısayol oluştur)", tw: "傳送到桌面 (建立捷徑)", ko: "바탕 화면으로 보내기(바로 가기 만들기)", uk: "Надіслати на робочий стіл (створити ярлик)", pl: "Wyślij na pulpit (utwórz skrót)"), "link", Cmd::LinkTo { from, to }).into());
    }
    m.push(run(t!("Переименовать", "Rename", ar: "إعادة تسمية", ja: "名前の変更", pt: "Renomear", zh: "重命名", es: "Cambiar nombre", de: "Umbenennen", fr: "Renommer", tr: "Yeniden adlandır", tw: "重新命名", ko: "이름 바꾸기", uk: "Перейменувати", pl: "Zmień nazwę"), "rename", Cmd::Rename).into());
    m.push(
        run(
            t!("Удалить", "Delete", ar: "حذف", ja: "削除", pt: "Excluir", zh: "删除", es: "Eliminar", de: "Löschen", fr: "Supprimer", tr: "Sil", tw: "刪除", uk: "Видалити", pl: "Usuń"),
            "delete",
            Cmd::Trash,
        )
        .into(),
    );
    m.push(Row::Line);
    m.extend(extra::share(all, &disk.own));
    if all.iter().all(|e| !e.folder && archive::is(&e.name)) {
        m.push(run(extract_text(), "arrow_download", Cmd::Extract { here: true }).into());
        m.push(run(t!("Извлечь в папку…", "Extract to…", ja: "フォルダーに展開…", pt: "Extrair para…", zh: "解压到…", es: "Extraer en…", de: "Entpacken nach…", fr: "Extraire vers…", tr: "Şuraya çıkar…", tw: "解壓縮至…", uk: "Розпакувати до…", pl: "Wyodrębnij do…"), "arrow_export", Cmd::Extract { here: false }).into());
    }
    m.push(Item::more(t!("Сжать в", "Compress to", ja: "圧縮", pt: "Compactar em", zh: "压缩为", es: "Comprimir en", de: "Komprimieren als", fr: "Compresser en", tr: "Sıkıştır", tw: "壓縮為", uk: "Стиснути в", pl: "Kompresuj do"), pack(archive::endings())).sign("folder_zip").into());
    m.push(run(terminal_text(), "window_console", Cmd::Terminal).keys(keymap::of("terminal")).into());
    m.extend(code(all.to_vec()));
    if let Some(e) = folder {
        m.push(if places::is_pinned(&e.path) { run(unpin_text(), "pin_off", Cmd::Unpin(e.path.clone())) } else { run(t!("Закрепить в быстром доступе", "Pin to Quick access", ar: "التثبيت في الوصول السريع", ja: "クイック アクセスにピン留め", pt: "Fixar no Acesso rápido", zh: "固定到快速访问", es: "Anclar a Acceso rápido", de: "An Schnellzugriff anheften", fr: "Épingler à l’accès rapide", tr: "Hızlı erişime sabitle", tw: "釘選到快速存取", uk: "Закріпити у швидкому доступі", pl: "Przypnij do Szybkiego dostępu"), "pin", Cmd::Pin(e.path.clone())) }.into());
        m.extend(label_of(e));
    }
    m.extend(scripts(&disk.scripts, all, at));
    m.push(Row::Line);
    m.extend(extra::sizes(all, None));
    if file.is_some() {
        m.push(run(t!("Контрольная сумма SHA-256", "Checksums", ar: "المجموع الاختباري SHA-256", ja: "SHA-256 チェックサム", pt: "Soma de verificação SHA-256", zh: "SHA-256 校验和", es: "Suma de comprobación SHA-256", de: "SHA-256-Prüfsumme", fr: "Somme de contrôle SHA-256", tr: "SHA-256 sağlama toplamı", tw: "SHA-256 總和檢查碼", ko: "SHA-256 체크섬", uk: "Контрольна сума SHA-256", pl: "Suma kontrolna SHA-256"), "number_symbol", Cmd::Checksum).into());
    }
    m.push(run(properties_text(), "info", Cmd::Properties).into());
    m
}
fn unpin_text() -> &'static str {
    t!("Открепить от быстрого доступа", "Unpin from Quick access", ar: "إلغاء التثبيت من الوصول السريع", ja: "クイック アクセスからピン留めを解除", pt: "Desafixar do Acesso rápido", zh: "从快速访问取消固定", es: "Desanclar de Acceso rápido", de: "Von Schnellzugriff lösen", fr: "Désépingler de l’accès rapide", tr: "Hızlı erişimden kaldır", tw: "從快速存取取消釘選", uk: "Відкріпити від швидкого доступу", pl: "Odepnij od Szybkiego dostępu")
}
/// The apps for these files by name, and the window with all of them.
fn with(all: &[Entry]) -> Rows {
    let mut apps: Vec<gio::AppInfo> = vec![];
    for (i, e) in all.iter().enumerate() {
        if all[..i].iter().any(|b| b.mime == e.mime) {
            continue;
        }
        let these = open::apps(&e.mime);
        // Only those that can open every one of them.
        if i == 0 {
            apps = these
        } else {
            apps.retain(|a| these.iter().any(|b| a.equal(b)))
        }
    }
    let mut seen: Vec<String> = vec![];
    apps.retain(|a| {
        let name = a.name().to_lowercase();
        let first = !seen.contains(&name);
        seen.push(name);
        first
    });
    apps.sort_by_key(|a| a.name().to_lowercase());
    let mut m: Rows = apps.into_iter().map(|a| run(a.name(), "apps", Cmd::OpenWith(Some(a.clone()))).picture(app_icon(&a)).into()).collect();
    m.push(Row::Line);
    m.push(run(t!("Выбрать другое приложение на этом компьютере…", "Choose another app on this PC…", ar: "اختيار تطبيق آخر على هذا الكمبيوتر…", ja: "この PC で別のアプリを選択…", pt: "Escolher outro aplicativo neste PC…", zh: "在这台电脑上选择其他应用…", es: "Elegir otra aplicación en este equipo…", de: "Andere App auf diesem PC auswählen …", fr: "Choisir une autre application sur ce PC…", tr: "Bu bilgisayarda başka bir uygulama seç…", tw: "在此電腦上選擇其他應用程式…", uk: "Обрати іншу програму на цьому комп'ютері…", pl: "Wybierz inną aplikację na tym komputerze…"), "more_horizontal", Cmd::OpenWith(None)).into());
    tidy(m)
}
fn app_icon(a: &gio::AppInfo) -> Option<smooth_kit::gdk::Paintable> {
    a.icon().map(|i| icons::lookup(&i, 16, 1))
}
/// `ZIP`, `ZIP with password…`, `TAR.GZ`, …
fn pack(endings: &[&str]) -> Rows {
    let name = |e: &str| e.trim_start_matches('.').to_uppercase();
    let locks = |e: &&str| matches!(e.trim_start_matches('.'), "zip" | "7z");
    let cmd = |e: &str, password| Cmd::Pack { ending: e.into(), password };
    let mut m: Rows = endings.iter().map(|e| run(name(e), "folder_zip", cmd(e, false)).into()).collect();
    m.push(Row::Line);
    for e in endings.iter().copied().filter(locks) {
        m.push(run(smooth_kit::tf!("{} с паролем…", "{} with password…", ja: "{} (パスワード付き)…", pt: "{} com senha…", zh: "{}（加密）…", es: "{} con contraseña…", de: "{} mit Passwort…", fr: "{} avec mot de passe…", tr: "Parolalı {}…", tw: "{}（加密）…", uk: "{} з паролем…", pl: "{} z hasłem…", name(e)), "key", cmd(e, true)).into());
    }
    tidy(m)
}
/// Visual Studio Code, if it is there.
fn code(what: Vec<Entry>) -> Option<Row<Do>> {
    let app = open::apps("text/plain")
        .into_iter()
        .chain(gio::AppInfo::all())
        .find(|a| a.id().is_some_and(|id| ["code.desktop", "code_code.desktop", "com.visualstudio.code.desktop"].contains(&id.as_str())))?;
    Some(
        call(t!("Открыть в VS Code", "Open in VS Code", ar: "فتح في VS Code", ja: "VS Code で開く", pt: "Abrir no VS Code", zh: "在 VS Code 中打开", es: "Abrir en VS Code", de: "In VS Code öffnen", fr: "Ouvrir dans VS Code", tr: "VS Code'da aç", tw: "在 VS Code 中開啟", uk: "Відкрити у VS Code", pl: "Otwórz w VS Code"), "braces", move |h| {
            if let Err(e) = open::open_with(&app, &what) {
                h.toast(&e);
            }
        })
        .into(),
    )
}

/// The scripts Nautilus has in its menu, called as Nautilus does it.
fn scripts(all: &[Script], chosen: &[Entry], at: &Location) -> Option<Row<Do>> {
    fn rows(all: &[Script], paths: &Rc<Vec<PathBuf>>, dir: &Rc<PathBuf>) -> Rows {
        all.iter()
            .map(|s| match s {
                Script::Folder(name, all) => Item::more(name, rows(all, paths, dir)).sign("folder").into(),
                Script::File(file) => {
                    let (file, paths, dir) = (file.clone(), paths.clone(), dir.clone());
                    call(named(&file), "document", move |h| {
                        if let Err(e) = start_script(&file, &paths, &dir) {
                            h.toast(&e.to_string());
                        }
                    })
                    .into()
                }
            })
            .collect()
    }
    let dir = at.folder().map(Into::into).or_else(|| chosen.first()?.path.parent().map(PathBuf::from))?;
    let paths = Rc::new(chosen.iter().map(|e| e.path.clone()).collect());
    (!all.is_empty()).then(|| {
        Item::more(
            t!("Сценарии", "Scripts", ja: "スクリプト", pt: "Scripts", zh: "脚本", es: "Scripts", de: "Skripte", fr: "Scripts", tr: "Betikler", tw: "指令稿", uk: "Сценарії", pl: "Skrypty"),
            rows(all, &paths, &Rc::new(dir)),
        )
        .sign("code")
        .into()
    })
}
/// <https://help.ubuntu.com/community/NautilusScriptsHowto>: the files as arguments, relative to the folder, and in the surroundings.
fn start_script(file: &Path, paths: &[PathBuf], dir: &Path) -> std::io::Result<()> {
    let uri = |p: &Path| glib::filename_to_uri(p, None).map_or_else(|_| String::new(), Into::into);
    let lines = |f: &dyn Fn(&PathBuf) -> std::ffi::OsString| {
        let mut s = std::ffi::OsString::new();
        for p in paths {
            s.push(f(p));
            s.push("\n");
        }
        s
    };
    let mut child = std::process::Command::new(file)
        .args(paths.iter().map(|p| p.strip_prefix(dir).unwrap_or(p)))
        .current_dir(dir)
        .env("NAUTILUS_SCRIPT_SELECTED_FILE_PATHS", lines(&|p| p.into()))
        .env("NAUTILUS_SCRIPT_SELECTED_URIS", lines(&|p| uri(p).into()))
        .env("NAUTILUS_SCRIPT_CURRENT_URI", uri(dir))
        .stdin(std::process::Stdio::null())
        .spawn()?;
    // Somebody has to hear that it is done, or it stays in the list of processes.
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Things inside an archive. They are no files, so there is little to do with them.
fn packed(all: &[Entry]) -> Rows {
    let mut m: Rows = vec![];
    if all.len() == 1 {
        m.push(run(open_text(), "open_folder", Cmd::Open).into());
    }
    m.push(run(t!("Копировать", "Copy", ar: "نسخ", ja: "コピー", pt: "Copiar", zh: "复制", es: "Copiar", de: "Kopieren", fr: "Copier", tr: "Kopyala", tw: "複製", ko: "복사", uk: "Копіювати", pl: "Kopiuj"), "copy", Cmd::Copy).into());
    m.push(run(extract_text(), "arrow_download", Cmd::Extract { here: true }).into());
    m
}
fn trashed() -> Rows {
    vec![
        run(t!("Восстановить", "Restore", ar: "استعادة", ja: "元に戻す", pt: "Restaurar", zh: "还原", es: "Restaurar", de: "Wiederherstellen", fr: "Restaurer", tr: "Geri yükle", tw: "還原", uk: "Відновити", pl: "Przywróć"), "arrow_undo", Cmd::Restore).into(),
        run(t!("Удалить навсегда", "Delete permanently", ja: "完全に削除", pt: "Excluir permanentemente", zh: "永久删除", es: "Eliminar permanentemente", de: "Endgültig löschen", fr: "Supprimer définitivement", tr: "Kalıcı olarak sil", tw: "永久刪除", uk: "Видалити остаточно", ar: "حذف نهائي", pl: "Usuń trwale"), "delete", Cmd::DeleteForever).into(),
        Row::Line,
        run(properties_text(), "info", Cmd::Properties).into(),
    ]
}
fn in_trash() -> Rows {
    let some = !trash::is_empty();
    let all = t!("Восстановить все", "Restore all", ar: "استعادة الكل", ja: "すべて元に戻す", pt: "Restaurar tudo", zh: "全部还原", es: "Restaurar todo", de: "Alle wiederherstellen", fr: "Tout restaurer", tr: "Hepsini geri yükle", tw: "全部還原", uk: "Відновити всі", pl: "Przywróć wszystko");
    vec![
        run(empty_trash_text(), "delete", Cmd::EmptyTrash).enabled(some).into(),
        run(all, "arrow_undo", Cmd::RestoreAll).enabled(some).into(),
        Row::Line,
        select_row(),
        run(refresh_text(), "arrow_clockwise", Cmd::Reload).into(),
    ]
}
fn refresh_text() -> &'static str {
    t!("Обновить", "Refresh", ar: "التحديث", ja: "最新の情報に更新", pt: "Atualizar", zh: "刷新", es: "Actualizar", de: "Aktualisieren", fr: "Actualiser", tr: "Yenile", tw: "重新整理", uk: "Оновити", pl: "Odśwież")
}
fn select_row() -> Row<Do> {
    Item::more(
        t!("Выделение", "Select", ar: "تحديد", ja: "選択", pt: "Selecionar", zh: "选择", cs: "Vybrat", es: "Seleccionar", de: "Auswählen", fr: "Sélection", tr: "Seç", tw: "選取", ko: "선택", uk: "Виділення", pl: "Zaznaczanie"),
        vec![
            run(t!("Выделить все", "Select all", ar: "تحديد الكل", ja: "すべて選択", pt: "Selecionar tudo", zh: "全选", cs: "Vybrat vše", es: "Seleccionar todo", de: "Alles auswählen", fr: "Sélectionner tout", tr: "Tümünü seç", tw: "全選", ko: "모두 선택", uk: "Виділити все", pl: "Zaznacz wszystko"), "select_all_on", Cmd::SelectAll).keys("Ctrl+A").into(),
            run(t!("Снять выделение", "Select none", ar: "إلغاء التحديد", ja: "選択解除", pt: "Limpar seleção", zh: "全部取消", cs: "Zrušit výběr", es: "No seleccionar nada", de: "Nichts auswählen", fr: "Ne rien sélectionner", tr: "Hiçbirini seçme", tw: "全部不選", ko: "선택 안 함", uk: "Зняти виділення", pl: "Usuń zaznaczenie"), "checkbox_unchecked", Cmd::SelectNone).into(),
            run(t!("Обратить выделение", "Invert selection", ar: "عكس التحديد", ja: "選択の切り替え", pt: "Inverter seleção", zh: "反向选择", cs: "Invertovat výběr", es: "Invertir selección", de: "Auswahl umkehren", fr: "Inverser la sélection", tr: "Seçimi ters çevir", tw: "反向選擇", ko: "선택 영역 반전", uk: "Обернути виділення", pl: "Odwróć zaznaczenie"), "arrow_swap", Cmd::SelectOther).into(),
        ],
    )
    .sign("multiselect_ltr")
    .into()
}

/// The menu of `New`: a folder, a text, and what lies in the templates of the user.
fn fresh(templates: &[PathBuf]) -> Rows {
    let file = |name: &str, label: String, template| {
        let like = Entry { name: name.into(), mime: smooth_fs::entry::mime(name, false), ..Entry::default() };
        run(label, "document", Cmd::NewFile(template)).picture(gtk::gdk::Display::default().map(|_| icons::of(&like, 16, 1)))
    };
    let mut m: Rows = vec![run(t!("Новая папка", "New folder", ar: "مجلد جديد", ja: "新しいフォルダー", pt: "Nova pasta", zh: "新建文件夹", es: "Nueva carpeta", de: "Neuer Ordner", fr: "Nouveau dossier", tr: "Yeni klasör", tw: "新增資料夾", ko: "새 폴더", uk: "Нова тека", pl: "Nowy folder"), "folder_add", Cmd::NewFolder).keys(keymap::of("new_folder")).into()];
    m.push(run(t!("Ярлык…", "Shortcut…", ar: "اختصار…", ja: "ショートカット…", pt: "Atalho…", zh: "快捷方式…", es: "Acceso directo…", de: "Verknüpfung…", fr: "Raccourci…", tr: "Kısayol…", tw: "捷徑…", ko: "바로 가기…", uk: "Ярлик…", pl: "Skrót…"), "link", Cmd::NewLink).into());
    if !templates.iter().any(|p| p.extension().is_some_and(|e| e == "txt")) {
        m.push(file("a.txt", t!("Новый текстовый файл", "New text file", ar: "ملف نصي جديد", ja: "新しいテキスト ドキュメント", pt: "Novo arquivo de texto", zh: "新建文本文件", es: "Nuevo archivo de texto", de: "Neue Textdatei", fr: "Nouveau fichier texte", tr: "Yeni metin dosyası", tw: "新增文字檔", ko: "새 텍스트 파일", uk: "Новий текстовий файл", pl: "Nowy plik tekstowy").into(), None).into());
    }
    if !templates.is_empty() {
        m.push(Row::Line);
        m.extend(templates.iter().map(|p| file(&named(p), stem(p), Some(p.clone())).into()));
    }
    m.push(Row::Line);
    if crate::newlink::templates().is_some() {
        m.push(run(t!("Добавить тип файла…", "Add new file type…", ar: "إضافة نوع ملف جديد…", ja: "ファイルの種類を追加…", pt: "Adicionar tipo de arquivo…", zh: "新建文件类型…", es: "Agregar tipo de archivo…", de: "Dateityp hinzufügen…", fr: "Ajouter un type de fichier…", tr: "Dosya türü ekle…", tw: "新增檔案類型…", uk: "Додати новий тип файлу…", pl: "Dodaj nowy typ pliku…"), "document_add", Cmd::NewType).into());
    }
    m
}

/// A right click beside the files.
fn empty(at: &Location, look: &Look, disk: &Disk) -> Rows {
    let set = prefs::settings();
    if matches!(at, Location::Home | Location::Computer) {
        return vec![run(refresh_text(), "arrow_clockwise", Cmd::Reload).into()];
    }
    let dir = at.folder().map(PathBuf::from);
    let mut m: Rows = vec![];
    if let Some(dir) = &dir {
        m.push(
            Item::more(
                t!("Создать", "New", ar: "جديد", ja: "新規作成", pt: "Novo", zh: "新建", es: "Nuevo", de: "Neu", fr: "Nouveau", tr: "Yeni", tw: "新增", ko: "새로 만들기", uk: "Створити", pl: "Nowy"),
                fresh(&disk.templates),
            )
            .sign("add")
            .into(),
        );
        if clip::has_any() {
            m.push(run(paste_text(), "clipboard_paste", Cmd::Paste).into());
            m.push(paste_link(dir.clone()));
        }
    }
    if let Some(t) = undo::undo_text() {
        m.push(run(t, "arrow_undo", Cmd::Undo).keys(keymap::of("undo")).into());
    }
    if let Some(t) = undo::redo_text() {
        m.push(run(t, "arrow_redo", Cmd::Redo).keys(keymap::of("redo")).into());
    }
    if let Some(dir) = &dir {
        let here = Entry { path: dir.clone(), name: at.title(), folder: true, mime: smooth_fs::entry::mime("", true), ..Entry::default() };
        m.push(run(terminal_text(), "window_console", Cmd::Terminal).keys(keymap::of("terminal")).into());
        m.extend(code(vec![here]));
        if disk.guarded {
            m.push(admin(as_admin_text()).into());
            m.push(extra::terminal_as_admin());
        }
        m.extend(scripts(&disk.scripts, &[], at));
    }
    m.push(Row::Line);
    m.push(
        Item::more(
            t!("Просмотр", "View", ar: "عرض", ja: "表示", pt: "Exibir", zh: "查看", es: "Ver", de: "Ansicht", fr: "Affichage", tr: "Görünüm", tw: "檢視", ko: "보기", uk: "Перегляд", pl: "Widok"),
            views(at, look, &set),
        )
        .sign("eye")
        .into(),
    );
    m.push(Item::more(t!("Сортировка", "Sort by", ar: "فرز حسب", ja: "並べ替え", pt: "Classificar por", zh: "排序方式", es: "Ordenar por", de: "Sortieren nach", fr: "Trier par", tr: "Sırala", tw: "排序方式", uk: "Сортування", pl: "Sortuj według"), sorts(at, look)).sign("arrow_sort").into());
    m.push(select_row());
    m.push(switch(t!("Предпросмотр при наведении", "Preview on hover", ar: "معاينة عند التمرير", ja: "ポイントしてプレビュー", pt: "Pré-visualizar ao passar o mouse", zh: "悬停预览", es: "Vista previa al pasar el ratón", de: "Vorschau beim Zeigen", fr: "Aperçu au survol", tr: "Üzerine gelince önizle", tw: "滑鼠游標停留時預覽", uk: "Попередній перегляд при наведенні", pl: "Podgląd po najechaniu"), "image", set.hover, |s| s.hover = !s.hover).into());
    m.push(run(t!("Скрытые элементы", "Hidden items", ar: "العناصر المخفية", ja: "隠しファイル", pt: "Itens ocultos", zh: "隐藏的项目", es: "Elementos ocultos", de: "Ausgeblendete Elemente", fr: "Éléments masqués", tr: "Gizli öğeler", tw: "隱藏的項目", uk: "Приховані елементи", pl: "Ukryte elementy"), "eye_off", Cmd::Hidden).checked(set.hidden).keys(keymap::of("toggle_hidden")).into());
    for (text, sign, by) in [
        (
            t!("Группировать по дате", "Group by date", ar: "تجميع حسب التاريخ", ja: "日付でグループ化", pt: "Agrupar por data", zh: "按日期分组", es: "Agrupar por fecha", de: "Nach Datum gruppieren", fr: "Grouper par date", tr: "Tarihe göre grupla", tw: "依日期分組", uk: "Групувати за датою", pl: "Grupuj według daty"),
            "history",
            GroupBy::Modified,
        ),
        (
            t!("Группировать по типу", "Group by type", ar: "تجميع حسب النوع", ja: "種類でグループ化", pt: "Agrupar por tipo", zh: "按类型分组", es: "Agrupar por tipo", de: "Nach Typ gruppieren", fr: "Grouper par type", tr: "Türe göre grupla", tw: "依類型分組", ko: "유형별로 그룹화", uk: "Групувати за типом", pl: "Grupuj według typu"),
            "document",
            GroupBy::Type,
        ),
    ] {
        let on = look.group == by;
        m.push(run(text, sign, Cmd::Group(if on { GroupBy::None } else { by })).checked(on).into());
    }
    m.extend(extra::sizes(&[], Some(look)));
    m.push(switch(t!("Автовычисление размеров папок", "Auto-calculate folder sizes", ar: "حساب أحجام المجلدات تلقائيًا", ja: "フォルダーサイズを自動計算", pt: "Calcular tamanho das pastas automaticamente", zh: "自动计算文件夹大小", es: "Calcular tamaño de carpetas automáticamente", de: "Ordnergrößen automatisch berechnen", fr: "Calculer automatiquement la taille des dossiers", tr: "Klasör boyutlarını otomatik hesapla", tw: "自動計算資料夾大小", ko: "폴더 크기 자동 계산", cs: "Automaticky počítat velikost složek", uk: "Автоматично обчислювати розміри тек"), "data_area", set.folder_sizes, |s| s.folder_sizes = !s.folder_sizes).into());
    m.push(switch(ask_first_text(), "delete", set.ask_before_trash, |s| s.ask_before_trash = !s.ask_before_trash).into());
    m.push(extra::start_folder(at));
    m.push(Row::Line);
    m.push(run(refresh_text(), "arrow_clockwise", Cmd::Reload).into());
    if let Some(dir) = dir {
        m.push(properties_of(dir));
    }
    m
}
fn ask_first_text() -> &'static str {
    t!("Спрашивать перед удалением в корзину", "Ask before moving to the trash", ar: "السؤال قبل النقل إلى سلة المحذوفات", ja: "ごみ箱に移動する前に確認する", pt: "Perguntar antes de mover para a Lixeira", zh: "移到回收站前先询问", es: "Preguntar antes de mover a la Papelera de reciclaje", de: "Vor dem Verschieben in den Papierkorb nachfragen", fr: "Demander avant de placer dans la Corbeille", tr: "Geri Dönüşüm Kutusu'na taşımadan önce sor", tw: "移至資源回收筒前先詢問", ko: "휴지통으로 이동하기 전에 확인", uk: "Запитувати перед переміщенням до Кошика", pl: "Pytaj przed przeniesieniem do Kosza")
}
/// Links to what is on the clipboard.
fn paste_link(to: PathBuf) -> Row<Do> {
    call(t!("Вставить ярлык", "Paste link", ar: "لصق الاختصار", ja: "ショートカットの貼り付け", pt: "Colar atalho", zh: "粘贴快捷方式", cs: "Vložit zástupce", es: "Pegar acceso directo", de: "Verknüpfung einfügen", fr: "Coller le raccourci", tr: "Kısayol yapıştır", tw: "貼上捷徑", ko: "바로 가기 붙여넣기", uk: "Вставити ярлик", pl: "Wklej skrót"), "link", move |h| {
        let (h, to) = (h.clone(), to.clone());
        task::spawn(async move {
            if let Some(c) = clip::get().await.filter(|c| !c.paths.is_empty()) {
                h.run(Cmd::LinkTo { from: c.paths, to });
            }
        });
    })
    .into()
}
/// Of a folder that is not in the list: the command is for what is chosen there.
fn properties_of(path: PathBuf) -> Row<Do> {
    call(properties_text(), "info", move |h| match Entry::read(&path) {
        Ok(e) => crate::props::open(&h.window(), vec![e]),
        Err(e) => h.toast(&e.to_string()),
    })
    .into()
}

fn sorts(at: &Location, look: &Look) -> Rows {
    let o = look.order;
    // Dates and sizes are mostly wanted with the newest and biggest on top.
    let first = |b| if b == o.by { o.down } else { matches!(b, SortBy::Modified | SortBy::Size | SortBy::Created | SortBy::Deleted) };
    let mut by = vec![
        (SortBy::Name, "text_font", t!("По имени", "Name", ar: "الاسم", ja: "名前", pt: "Nome", zh: "名称", es: "Nombre", fr: "Nom", tr: "Ad", tw: "名稱", uk: "За назвою", de: "Name", pl: "Nazwa")),
        (
            SortBy::Modified,
            "calendar_ltr",
            t!("Дата изменения", "Date modified", ar: "تاريخ التعديل", ja: "更新日時", pt: "Data de modificação", zh: "修改日期", es: "Fecha de modificación", de: "Änderungsdatum", fr: "Date de modification", tr: "Değiştirilme tarihi", tw: "修改日期", ko: "수정한 날짜", uk: "Дата змінення", pl: "Data modyfikacji"),
        ),
        (SortBy::Type, "document", t!("Тип", "Type", ar: "النوع", ja: "種類", pt: "Tipo", zh: "类型", es: "Tipo", de: "Typ", fr: "Type", tr: "Tür", tw: "類型", ko: "유형", uk: "Тип", pl: "Typ")),
        (
            SortBy::Size,
            "data_area",
            t!("Размер", "Size", ar: "الحجم", ja: "サイズ", pt: "Tamanho", zh: "大小", es: "Tamaño", de: "Größe", fr: "Taille", tr: "Boyut", tw: "大小", ko: "크기", uk: "Розмір", pl: "Rozmiar"),
        ),
    ];
    match at {
        Location::Trash => {
            by.push((SortBy::Place, "folder", t!("Откуда удалено", "Deleted from", ar: "حُذف من", ja: "元の場所", pt: "Excluído de", zh: "原位置", es: "Eliminado de", de: "Gelöscht aus", fr: "Supprimé de", tr: "Silindiği konum", tw: "原位置", uk: "Звідки видалено", pl: "Usunięto z")));
            by.push((SortBy::Deleted, "delete", t!("Удалено", "Deleted", ar: "تاريخ الحذف", ja: "削除日時", pt: "Excluído em", zh: "删除时间", es: "Eliminado", de: "Gelöscht", fr: "Supprimé", tr: "Silinme tarihi", tw: "刪除日期", uk: "Видалено", pl: "Usunięto")));
        }
        Location::Search(_) | Location::Recent => by.push((SortBy::Place, "folder", t!("Расположение", "Location", ar: "الموقع", ja: "場所", pt: "Local", zh: "位置", es: "Ubicación", de: "Speicherort", fr: "Emplacement", tr: "Konum", tw: "位置", ko: "위치", uk: "Розташування", pl: "Lokalizacja"))),
        _ => by.push((SortBy::Created, "calendar_ltr", t!("Дата создания", "Date created", ja: "作成日時", pt: "Data de criação", zh: "创建日期", es: "Fecha de creación", de: "Erstelldatum", fr: "Date de création", tr: "Oluşturulma tarihi", tw: "建立日期", uk: "Дата створення", pl: "Data utworzenia"))),
    }
    let mut m: Rows = by.into_iter().map(|(b, sign, text)| run(text, sign, Cmd::Sort(b, first(b))).checked(o.by == b).into()).collect();
    m.push(Row::Line);
    m.push(run(t!("По возрастанию", "Ascending", ar: "تصاعدي", ja: "昇順", pt: "Crescente", zh: "升序", es: "Ascendente", de: "Aufsteigend", fr: "Croissant", tr: "Artan", tw: "遞增", uk: "За зростанням", pl: "Rosnąco"), "arrow_up", Cmd::Sort(o.by, false)).checked(!o.down).into());
    m.push(run(t!("По убыванию", "Descending", ar: "تنازلي", ja: "降順", pt: "Decrescente", zh: "降序", es: "Descendente", de: "Absteigend", fr: "Décroissant", tr: "Azalan", tw: "遞減", uk: "За спаданням", pl: "Malejąco"), "arrow_down", Cmd::Sort(o.by, true)).checked(o.down).into());
    m.push(Row::Line);
    let mut other = look.clone();
    other.order.folders_first = !o.folders_first;
    m.push(run(t!("Папки сверху", "Folders first", ar: "المجلدات أولًا", ja: "フォルダーを先頭に表示", pt: "Pastas primeiro", zh: "文件夹优先", es: "Carpetas primero", de: "Ordner zuerst", fr: "Dossiers en premier", tr: "Önce klasörler", tw: "資料夾優先", uk: "Теки зверху", pl: "Najpierw foldery"), "folder", Cmd::Look(other)).checked(o.folders_first).into());
    // The trash and its like have an order of their own.
    if at.folder().is_some() {
        m.push(Row::Line);
        m.push(extra::order_everywhere(o));
    }
    m
}

fn views(at: &Location, look: &Look, set: &Settings) -> Rows {
    // Ctrl and the wheel also stop between the sizes that have a name.
    let now = match (look.view, look.zoom) {
        (View::Icons, 192..) => 1,
        (View::Icons, 81..) => 2,
        (View::Icons, _) => 3,
        (View::List, _) => 5,
        (View::Details, _) => 6,
    };
    let mut m: Rows = vec![];
    for (n, sign, view, zoom, text) in [
        (
            1,
            "image",
            View::Icons,
            256,
            t!("Огромные значки", "Extra large icons", ar: "أيقونات كبيرة جدًا", ja: "特大アイコン", pt: "Ícones extra grandes", zh: "超大图标", es: "Íconos muy grandes", de: "Extra große Symbole", fr: "Très grandes icônes", tr: "Çok büyük simgeler", tw: "超大圖示", ko: "아주 큰 아이콘", uk: "Величезні значки", pl: "Bardzo duże ikony"),
        ),
        (
            2,
            "grid",
            View::Icons,
            96,
            t!("Крупные значки", "Large icons", ar: "أيقونات كبيرة", ja: "大きいアイコン", pt: "Ícones grandes", zh: "大图标", es: "Íconos grandes", de: "Große Symbole", fr: "Grandes icônes", tr: "Büyük simgeler", tw: "大圖示", ko: "큰 아이콘", uk: "Великі значки", pl: "Duże ikony"),
        ),
        (
            3,
            "grid_dots",
            View::Icons,
            48,
            t!("Обычные значки", "Medium icons", ar: "أيقونات متوسطة", ja: "中アイコン", pt: "Ícones médios", zh: "中等图标", es: "Íconos medianos", de: "Mittelgroße Symbole", fr: "Icônes moyennes", tr: "Orta boy simgeler", tw: "中圖示", ko: "보통 아이콘", uk: "Звичайні значки", pl: "Średnie ikony"),
        ),
        (
            5,
            "text_bullet_list",
            View::List,
            look.zoom,
            t!("Список", "List", ar: "قائمة", ja: "一覧", pt: "Lista", zh: "列表", es: "Lista", de: "Liste", fr: "Liste", tr: "Liste", tw: "清單", ko: "목록", uk: "Список", pl: "Lista"),
        ),
        (
            6,
            "table",
            View::Details,
            look.zoom,
            t!("Таблица", "Details", ar: "التفاصيل", ja: "詳細", pt: "Detalhes", zh: "详细信息", es: "Detalles", de: "Details", fr: "Détails", tr: "Ayrıntılar", tw: "詳細資料", ko: "자세히", uk: "Таблиця", pl: "Szczegóły"),
        ),
    ] {
        let to = Look { view, zoom, ..look.clone() };
        m.push(run(text, sign, Cmd::Look(to)).keys(format!("Ctrl+Shift+{n}")).checked(n == now).into());
    }
    m.push(Row::Line);
    if !matches!(at, Location::Search(_) | Location::Archive { .. }) {
        let all = look.clone();
        m.push(call(extras::apply_all_text(), "folder_arrow_up", move |_| prefs::set_look_everywhere(&all)).into());
        m.push(Row::Line);
    }
    m.push(switch(t!("Уменьшить интервал между элементами (компактный вид)", "Decrease space between items (compact view)", ar: "تقليل المسافة بين العناصر (عرض مضغوط)", ja: "項目の間隔を縮小 (コンパクト表示)", pt: "Diminuir o espaçamento entre itens (exibição compacta)", zh: "减小项目间距（紧凑视图）", es: "Disminuir el espacio entre elementos (vista compacta)", de: "Abstand zwischen Elementen verringern (kompakte Ansicht)", fr: "Réduire l’espacement entre les éléments (affichage compact)", tr: "Öğeler arasındaki boşluğu azalt (kompakt görünüm)", tw: "減少項目間的間距（精簡檢視）", ko: "항목 사이의 간격 줄이기(간단히 보기)", cs: "Zmenšit mezery mezi položkami (kompaktní zobrazení)", uk: "Зменшити проміжок між елементами (компактний вигляд)", pl: "Zmniejsz odstępy między elementami (widok kompaktowy)"), "arrow_minimize", set.compact, |s| s.compact = !s.compact).into());
    m.extend(extras::switches().map(|x| extra(x).into()));
    m.push(switch(t!("Всегда отображать значки, а не эскизы", "Always show icons, never thumbnails", ja: "常にアイコンを表示し、縮小版は表示しない", pt: "Sempre mostrar ícones, nunca miniaturas", zh: "始终显示图标，从不显示缩略图", cs: "Vždy zobrazovat ikony, nikdy ne miniatury", es: "Mostrar siempre iconos, nunca vistas en miniatura", de: "Immer Symbole statt Miniaturansichten anzeigen", fr: "Toujours afficher des icônes, jamais des miniatures", tr: "Her zaman simge göster, küçük resim gösterme", tw: "一律顯示圖示，不顯示縮圖", ko: "항상 아이콘으로 표시하고 미리 보기는 표시하지 않음", uk: "Завжди показувати значки, а не ескізи", pl: "Zawsze pokazuj ikony, nigdy miniatury"), "document", !set.thumbnails, |s| s.thumbnails = !s.thumbnails).into());
    if matches!(at, Location::Computer | Location::Home) {
        // These pages have one look, but the side pane stands beside them as well.
        m = extras::switches().into_iter().filter(|x| x.1 == "color").map(|x| extra(x).into()).collect();
    }
    m.push(themes());
    m.push(Row::Line);
    m.push(run(t!("Боковая панель", "Side pane", ja: "サイド ウィンドウ", pt: "Painel lateral", zh: "侧边栏", es: "Panel lateral", de: "Seitenleiste", fr: "Volet latéral", tr: "Yan bölme", tw: "側邊窗格", uk: "Бічна панель", pl: "Panel boczny"), "panel_left", Cmd::SidePane).checked(set.side_pane).into());
    m.push(run(t!("Панель сведений", "Details pane", ja: "詳細ウィンドウ", pt: "Painel de detalhes", zh: "详细信息窗格", es: "Panel de detalles", de: "Detailbereich", fr: "Volet Détails", tr: "Ayrıntılar bölmesi", tw: "詳細資料窗格", ko: "세부 정보 창", uk: "Панель відомостей", ar: "جزء التفاصيل", pl: "Okienko szczegółów"), "panel_right", Cmd::DetailsPane).checked(set.details_pane).into());
    m
}

fn of_drive(d: &Drive) -> Rows {
    let id = d.id.clone();
    let Some(root) = d.root.clone() else {
        return vec![run(open_text(), "open_folder", Cmd::Mount(id)).into()];
    };
    let mut m = of_folder(&root);
    if d.can_eject {
        m.insert(
            2,
            run(
                t!("Извлечь", "Eject", ja: "取り出し", pt: "Ejetar", zh: "弹出", es: "Expulsar", de: "Auswerfen", fr: "Éjecter", tr: "Çıkar", tw: "退出", uk: "Витягти", pl: "Wysuń"),
                "arrow_exit",
                Cmd::Eject(id),
            )
            .into(),
        );
    } else if d.can_unmount {
        m.insert(2, run(t!("Отключить", "Disconnect", ja: "切断", pt: "Desconectar", zh: "断开连接", es: "Desconectar", de: "Trennen", fr: "Déconnecter", tr: "Bağlantıyı kes", tw: "中斷連線", uk: "Від’єднати", pl: "Odłącz"), "plug_disconnected", Cmd::Eject(id)).into());
    }
    m.extend(extra::usage(&root));
    let d = d.clone();
    m.push(call(properties_text(), "info", move |h| crate::props::open_drive(&h.window(), &d)).into());
    m
}
fn of_place(p: &Place, trash_empty: bool) -> Rows {
    let Some(dir) = p.at.folder() else {
        let (at, tab) = (p.at.clone(), p.at.clone());
        let mut m: Rows =
            vec![call(open_text(), "open_folder", move |h| h.go(at.clone(), How::Here)).into(), call(open_tab_text(), "open", move |h| h.go(tab.clone(), How::Tab { front: false })).into()];
        if p.at == Location::Trash {
            m.push(Row::Line);
            m.push(run(empty_trash_text(), "delete", Cmd::EmptyTrash).enabled(!trash_empty).into());
        }
        return m;
    };
    let mut m = of_folder(dir);
    if p.own {
        m.insert(2, run(unpin_text(), "pin_off", Cmd::Unpin(dir.into())).into());
    }
    m.push(properties_of(dir.into()));
    m
}
/// A folder that is not in the list, without its properties.
fn of_folder(dir: &Path) -> Rows {
    let go = |how| {
        let at = Location::Folder(dir.into());
        move |h: &Rc<dyn Host>| h.go(at.clone(), how)
    };
    let (path, term) = (dir.to_string_lossy().into_owned(), dir.to_path_buf());
    vec![
        call(open_text(), "open_folder", go(How::Here)).into(),
        call(open_tab_text(), "open", go(How::Tab { front: false })).into(),
        Row::Line,
        call(copy_path_text(), "link", move |h| h.window().clipboard().set_text(&path)).into(),
        call(terminal_text(), "window_console", move |h| {
            if let Err(e) = open::terminal(&term) {
                h.toast(&e);
            }
        })
        .into(),
        label(dir),
    ]
}

/// "Apply to all folders" and the rows of "Theme" as somebody picks them. It needs GTK, which only one test can have: see `window::strip`.
#[cfg(test)]
pub fn check(host: &Rc<dyn Host>) {
    let (one, other) = (Location::Folder("/srv/one".into()), Location::Folder("/srv/other".into()));
    let pick = |rows: Rows, text: &str| {
        let cmd = rows.into_iter().find_map(|r| if let Row::Item(i) = r { i.cmd.filter(|_| i.text == text) } else { None });
        let Some(Do::Call(f)) = cmd else { panic!("no row {text}") };
        f(host);
    };
    let look = Look { view: View::List, ..prefs::look(&other) };
    assert!(prefs::look(&other).view != View::List);
    pick(views(&one, &look, &Settings::default()), extras::apply_all_text());
    assert!(prefs::look(&other).view == View::List && prefs::look(&one).view == View::List);

    let theme = |text: &str| {
        let Row::Item(all) = themes() else { panic!("no themes") };
        pick(all.sub, text);
        smooth_kit::theme::pal().dark
    };
    assert_eq!((theme("Dark"), theme("Light"), theme("Dark")), (true, false, true), "the windows that are open change at once");
}
#[cfg(test)]
mod tests {
    use super::*;

    fn texts(rows: &Rows) -> Vec<String> {
        rows.iter()
            .map(|r| match r {
                Row::Item(i) => i.text.clone(),
                Row::Line => "-".into(),
                Row::Head(t) => t.clone(),
                Row::Bar(_) => "bar".into(),
            })
            .collect()
    }
    fn file(name: &str) -> Entry {
        Entry { path: Path::new("/home/user").join(name), name: name.into(), mime: smooth_fs::entry::mime(name, false), mode: 0o644, ..Entry::default() }
    }

    #[test]
    fn lines_only_stand_between_rows() {
        let item = || run("a", "add", Cmd::Open).into();
        assert_eq!(texts(&tidy(vec![Row::Line, item(), Row::Line, Row::Line, item(), Row::Line])), ["a", "-", "a"]);
        assert!(tidy(vec![Row::Line]).is_empty());
    }
    #[test]
    fn an_archive_has_few_rows_and_the_trash_others() {
        assert_eq!(texts(&packed(&[file("a")])), ["Open", "Copy", "Extract here"]);
        assert_eq!(texts(&packed(&[file("a"), file("b")])), ["Copy", "Extract here"]);
        assert_eq!(texts(&trashed()), ["Restore", "Delete permanently", "-", "Properties"]);
    }
    #[test]
    fn an_order_can_be_for_all_folders_but_not_from_the_trash() {
        let last = |at: &Location| texts(&sorts(at, &Look::default())).pop().unwrap();
        assert_eq!(last(&Location::Folder("/home/user".into())), "Use this order in all folders");
        assert_eq!(last(&Location::Trash), "Folders first");
    }
    #[test]
    fn a_new_order_begins_with_what_is_wanted_most() {
        let rows = sorts(&Location::Folder("/home/user".into()), &Look::default());
        let down = |name: &str| {
            rows.iter().find_map(|r| match r {
                Row::Item(Item { text, cmd: Some(Do::Run(Cmd::Sort(_, down))), .. }) if text == name => Some(*down),
                _ => None,
            })
        };
        assert_eq!((down("Name"), down("Date modified"), down("Size"), down("Type")), (Some(false), Some(true), Some(true), Some(false)));
    }
    #[test]
    fn only_some_archives_take_a_password() {
        assert_eq!(texts(&pack(&[".zip", ".tar.gz", ".7z"])), ["ZIP", "TAR.GZ", "7Z", "-", "ZIP with password…", "7Z with password…"]);
        assert_eq!(texts(&pack(&["tar.xz"])), ["TAR.XZ"]);
    }
    #[test]
    fn a_drive_can_go_when_it_is_there() {
        let d = Drive { id: "x".into(), root: Some("/media/stick".into()), can_eject: true, ..Drive::default() };
        let mut rows = of_drive(&d);
        // That one is there when its program is.
        rows.retain(|r| !matches!(r, Row::Item(i) if i.text == "What takes up space"));
        assert_eq!(texts(&rows), ["Open", "Open in new tab", "Eject", "-", "Copy as path", "Open in Terminal", "Color label", "Properties"]);
        assert_eq!(texts(&of_drive(&Drive::default())), ["Open"]);
    }
    #[test]
    fn views_tick_the_size_that_is_nearest() {
        let ticked = |look: Look| {
            let rows = views(&Location::Trash, &look, &Settings::default());
            rows.iter().filter_map(|r| if let Row::Item(i) = r { Some(i) } else { None }).find(|i| i.checked == Some(true)).map(|i| i.keys.clone()).unwrap()
        };
        assert_eq!(ticked(Look::default()), "Ctrl+Shift+2");
        assert_eq!(ticked(Look { zoom: 64, ..Look::default() }), "Ctrl+Shift+3");
        assert_eq!(ticked(Look { view: View::Details, ..Look::default() }), "Ctrl+Shift+6");
    }
    #[test]
    fn the_view_menu_has_all_switches_and_each_is_ticked_when_it_is_on() {
        let rows = |at: &Location| views(at, &Look::default(), &Settings::default());
        let (folder, all) = (Location::Folder("/srv".into()), |r: &Rows| extras::switches().iter().filter(|s| texts(r).iter().any(|t| t == s.0)).count());
        assert_eq!(all(&rows(&folder)), extras::switches().len());
        let has = |at: &Location, text: &str| texts(&rows(at)).iter().any(|t| t == text);
        assert!(has(&folder, "Apply to all folders") && has(&folder, "Theme") && has(&Location::Trash, "Apply to all folders"));
        assert!(!has(&Location::Computer, "Apply to all folders") && !has(&Location::Computer, "Item check boxes") && !has(&Location::Computer, "Large icons"));
        assert!(has(&Location::Computer, "Colored icons in the left pane") && has(&Location::Computer, "Side pane"));
        for s in extras::switches() {
            let on = |r: Rows| r.iter().find_map(|r| if let Row::Item(i) = r { (i.text == s.0).then_some(i.checked?) } else { None });
            crate::home::with(|| {
                let was = on(rows(&folder)).unwrap();
                extras::change(|e| *(s.2)(e) ^= true);
                assert_eq!(on(rows(&folder)), Some(!was), "{}", s.0);
                extras::change(|e| *(s.2)(e) ^= true);
            });
        }
    }
    #[test]
    fn a_folder_can_get_a_colour_but_no_file_and_nothing_in_an_archive() {
        let dir = Entry { path: "/x/dir".into(), name: "dir".into(), folder: true, ..Entry::default() };
        assert_eq!(crate::home::with(|| texts(&label_of(&dir).into_iter().collect())), ["Color label"]);
        assert!(label_of(&Entry { folder: false, ..dir.clone() }).is_none());
        assert!(label_of(&Entry { inside: Some("dir".into()), ..dir.clone() }).is_none() && label_of(&Entry { path: "dir".into(), ..dir }).is_none());
    }
    #[test]
    fn scripts_get_what_nautilus_gives_them() {
        let dir = std::env::temp_dir().join(format!("smooth-scripts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("more")).unwrap();
        for (name, mode) in [("say", 0o755), ("notes", 0o644), ("more/deep", 0o755), (".hidden", 0o755)] {
            std::fs::write(
                dir.join(name),
                "#!/bin/sh\nprintf '%s|' \"$@\" > out.part\nprintf '%s' \"$NAUTILUS_SCRIPT_SELECTED_FILE_PATHS$NAUTILUS_SCRIPT_CURRENT_URI\" >> out.part\nmv out.part out\n",
            )
            .unwrap();
            std::fs::set_permissions(dir.join(name), std::fs::Permissions::from_mode(mode)).unwrap();
        }
        assert_eq!(read_scripts(&dir, 3), [Script::Folder("more".into(), vec![Script::File(dir.join("more/deep"))]), Script::File(dir.join("say"))]);
        start_script(&dir.join("say"), &[dir.join("a b"), dir.join("c")], &dir).unwrap();
        let out = (0..200).find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(20));
            std::fs::read_to_string(dir.join("out")).ok()
        });
        let d = dir.display();
        assert_eq!(out.unwrap(), format!("a b|c|{d}/a b\n{d}/c\nfile://{d}"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
