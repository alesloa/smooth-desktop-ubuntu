//! `New` > `Shortcut…` and `Add new file type…`: two small windows that ask, and what comes of the answers.
use gtk::prelude::*;
use smooth_fs::ops::{self, Outcome, Work};
use smooth_fs::{open, Entry};
use smooth_kit::dialog;
use smooth_kit::{async_channel, glib, gtk, t, task, tf};
use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq)]
enum Plan {
    /// To a file or a folder.
    Link { to: PathBuf, name: String },
    /// For a program with arguments or an address of the web: a small file that starts it.
    Starter { name: String, text: String },
}
/// What was typed, as a link. `program` says whether a path is one, and nothing if there is no such path.
fn plan(target: &str, args: &str, name: &str, program: impl Fn(&Path) -> Option<bool>) -> Option<Plan> {
    let (target, args, name) = (target.trim().trim_matches('"').trim(), args.trim(), name.trim());
    let web = target.split_once("://").filter(|(kind, rest)| *kind != "file" && !rest.is_empty() && kind.chars().all(|c| c.is_ascii_alphanumeric()));
    if let Some((_, rest)) = web {
        let name = if name.is_empty() { rest.split('/').next().unwrap_or(rest) } else { name };
        return Some(starter(name, &[("Type", "Link"), ("URL", target), ("Icon", "text-html")]));
    }
    let path = match target.strip_prefix('~').filter(|r| r.is_empty() || r.starts_with('/')) {
        Some(rest) => glib::home_dir().join(rest.trim_start_matches('/')),
        None if target.starts_with("file://") => glib::filename_from_uri(target).ok()?.0,
        // A program can be known by its name alone.
        None if !target.is_empty() && !target.contains('/') => glib::find_program_in_path(target)?,
        None => target.into(),
    };
    let runs = program(&path).filter(|_| path.is_absolute())?;
    let own = || path.file_name().map_or_else(|| target.to_string(), |n| n.to_string_lossy().into_owned());
    if !runs || args.is_empty() {
        return Some(Plan::Link { name: if name.is_empty() { own() } else { name.into() }, to: path });
    }
    // With a quote that has no end, as in `it's`, nothing could be started: then the words are taken as they are.
    let args = match glib::shell_parse_argv(args) {
        Ok(_) => args.to_string(),
        Err(_) => args.split_whitespace().map(|w| glib::shell_quote(w).to_string_lossy().into_owned()).collect::<Vec<_>>().join(" "),
    };
    // `%` stands for files there.
    let line = format!("{} {args}", glib::shell_quote(&path).to_string_lossy()).replace('%', "%%");
    let dir = path.parent().unwrap_or(Path::new("/")).to_string_lossy();
    Some(starter(if name.is_empty() { own() } else { name.into() }.as_str(), &[("Type", "Application"), ("Exec", &line), ("Path", &dir), ("Icon", "application-x-executable")]))
}
fn starter(name: &str, keys: &[(&str, &str)]) -> Plan {
    let f = glib::KeyFile::new();
    f.set_string("Desktop Entry", "Name", name);
    keys.iter().for_each(|(k, v)| f.set_string("Desktop Entry", k, v));
    Plan::Starter { name: format!("{}.desktop", name.replace('/', "-")), text: f.to_data().into() }
}
/// Through the jobs, so that it can be taken back.
async fn make(p: Plan, at: PathBuf) -> Outcome {
    match p {
        Plan::Link { to, name } => ops::run(Work::LinkAs { from: to, to: at, name }).await,
        Plan::Starter { name, text } => {
            let like = std::env::temp_dir().join(format!("smooth-link-{}-{}", std::process::id(), glib::monotonic_time()));
            let file = like.clone();
            let write = move || {
                use std::os::unix::fs::OpenOptionsExt;
                let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o700).open(file)?;
                std::io::Write::write_all(&mut f, text.as_bytes())
            };
            if let Ok(Err(e)) = task::background(write).await {
                return Outcome { failed: vec![(like, e.to_string())], ..Outcome::default() };
            }
            let done = ops::run(Work::NewFile { at, name, template: Some(like.clone()) }).await;
            drop(task::background(move || std::fs::remove_file(like)));
            done
        }
    }
}

/// Asks for a link in `at` and makes it. Nothing if somebody thought better of it.
pub async fn link(parent: &gtk::Window, at: PathBuf) -> Option<Outcome> {
    let title = t!("Новый ярлык", "New shortcut", ar: "اختصار جديد", ja: "新しいショートカット", pt: "Novo atalho", zh: "新建快捷方式", es: "Nuevo acceso directo", de: "Neue Verknüpfung", fr: "Nouveau raccourci", tr: "Yeni kısayol", tw: "新增捷徑", ko: "새 바로 가기", uk: "Новий ярлик", pl: "Nowy skrót");
    let browse = t!("Обзор…", "Browse…", ar: "استعراض…", ja: "参照…", pt: "Procurar…", zh: "浏览…", es: "Examinar…", de: "Durchsuchen…", fr: "Parcourir…", tr: "Gözat…", tw: "瀏覽…", ko: "찾아보기…", uk: "Огляд…", pl: "Przeglądaj…");
    let form = Form::new(parent, title);
    let target = form.field(t!("Расположение файла или папки", "Location of the file or folder", ar: "موقع الملف أو المجلد", ja: "ファイルまたはフォルダーの場所", pt: "Local do arquivo ou da pasta", zh: "文件或文件夹的位置", es: "Ubicación del archivo o la carpeta", de: "Speicherort der Datei oder des Ordners", fr: "Emplacement du fichier ou du dossier", tr: "Dosyanın veya klasörün konumu", tw: "檔案或資料夾的位置", ko: "파일 또는 폴더의 위치", uk: "Розташування файлу або папки", pl: "Lokalizacja pliku lub folderu"), "", Some(browse));
    let args = form.field(t!("Аргументы (необязательно)", "Arguments (optional)", ar: "الوسائط (اختياري)", ja: "引数 (省略可)", pt: "Argumentos (opcional)", zh: "参数（可选）", es: "Argumentos (opcional)", de: "Argumente (optional)", fr: "Arguments (facultatif)", tr: "Bağımsız değişkenler (isteğe bağlı)", tw: "引數（選填）", ko: "인수(선택 사항)", uk: "Аргументи (необов'язково)", pl: "Argumenty (opcjonalnie)"), "", None);
    let name = form.field(t!("Имя ярлыка (необязательно)", "Name of the shortcut (optional)", ar: "اسم الاختصار (اختياري)", ja: "ショートカットの名前 (省略可)", pt: "Nome do atalho (opcional)", zh: "快捷方式名称（可选）", es: "Nombre del acceso directo (opcional)", de: "Name der Verknüpfung (optional)", fr: "Nom du raccourci (facultatif)", tr: "Kısayolun adı (isteğe bağlı)", tw: "捷徑名稱（選填）", ko: "바로 가기 이름(선택 사항)", uk: "Назва ярлика (необов'язково)", pl: "Nazwa skrótu (opcjonalnie)"), "", None);
    let create =
        t!("Создать", "Create", ar: "إنشاء", ja: "作成", pt: "Criar", zh: "创建", es: "Crear", de: "Erstellen", fr: "Créer", tr: "Oluştur", tw: "建立", ko: "만들기", uk: "Створити", pl: "Utwórz");
    let wrong = t!("Введите полный путь к файлу или папке", "Enter the full path of a file or folder", ar: "أدخل المسار الكامل لملف أو مجلد", ja: "ファイルまたはフォルダーの完全なパスを入力してください", pt: "Insira o caminho completo de um arquivo ou pasta", zh: "请输入文件或文件夹的完整路径", es: "Escribe la ruta completa de un archivo o una carpeta", de: "Geben Sie den vollständigen Pfad einer Datei oder eines Ordners ein", fr: "Entrez le chemin complet d’un fichier ou d’un dossier", tr: "Bir dosyanın veya klasörün tam yolunu girin", tw: "請輸入檔案或資料夾的完整路徑", ko: "파일 또는 폴더의 전체 경로를 입력하세요", uk: "Введіть повний шлях до файлу або папки", pl: "Podaj pełną ścieżkę pliku lub folderu");
    let answers = form.ask(create);
    let plan = loop {
        answers.recv().await.ok()?;
        let typed = [&target, &args, &name].map(|e| e.text().to_string());
        // The path can be on a slow drive.
        let found = task::background(move || plan(&typed[0], &typed[1], &typed[2], |p| Entry::read(p).ok().filter(|e| !e.broken).map(|e| open::can_run(&e)))).await;
        match found.ok().flatten() {
            Some(p) => break p,
            None => form.wrong(wrong, &target),
        }
    };
    form.win.destroy();
    Some(make(plan, at).await)
}

/// `.MD` is `md`. Nothing if a file cannot end like that.
fn ending(typed: &str) -> Option<String> {
    let e = typed.trim().trim_start_matches(['*', '.']).to_lowercase();
    let good = !e.is_empty() && !e.ends_with('.') && e.chars().all(|c| c.is_alphanumeric() || "-_+.".contains(c));
    good.then_some(e)
}
/// The name of the template, which is the text of its row in the menu as well.
fn kind_name(name: &str, ending: &str) -> String {
    let name = name.trim().replace('/', " ");
    let name = if name.is_empty() {
        tf!("Файл {}", "{} file", de: "{}-Datei", es: "Archivo {}", fr: "Fichier {}", pt: "Arquivo {}", it: "File {}", uk: "Файл {}", pl: "Plik {}", ja: "{} ファイル", zh: "{} 文件", tw: "{} 檔案", ko: "{} 파일", tr: "{} dosyası", ar: "ملف {}", ending.to_uppercase())
    } else {
        name
    };
    format!("{name}.{ending}")
}
/// The folder whose files are in the menu `New`.
pub(crate) fn templates() -> Option<PathBuf> {
    glib::user_special_dir(glib::UserDirectory::Templates).filter(|d| *d != glib::home_dir())
}
/// Asks for a type, and puts an empty file of it in the templates.
pub async fn kind(parent: &gtk::Window) -> Option<Outcome> {
    let at = templates()?;
    let title = t!("Новый тип файла", "New file type", ar: "نوع ملف جديد", ja: "新しいファイルの種類", pt: "Novo tipo de arquivo", zh: "新建文件类型", es: "Nuevo tipo de archivo", de: "Neuer Dateityp", fr: "Nouveau type de fichier", tr: "Yeni dosya türü", tw: "新增檔案類型", uk: "Новий тип файлу", pl: "Nowy typ pliku");
    let form = Form::new(parent, title);
    let end = form.field(t!("Расширение (например, .md)", "Extension (for example .md)", ar: "الامتداد (على سبيل المثال .md)", ja: "拡張子 (例: .md)", pt: "Extensão (por exemplo, .md)", zh: "文件扩展名（例如 .md）", es: "Extensión (por ejemplo, .md)", de: "Erweiterung (zum Beispiel .md)", fr: "Extension (par exemple .md)", tr: "Uzantı (örneğin .md)", tw: "副檔名（例如 .md）", uk: "Розширення (наприклад, .md)", pl: "Rozszerzenie (na przykład .md)"), "", None);
    let hint = t!("Например, Документ Markdown", "For example, Markdown document", ar: "على سبيل المثال، مستند Markdown", ja: "例: Markdown ドキュメント", pt: "Por exemplo, documento Markdown", zh: "例如 Markdown 文档", es: "Por ejemplo, documento Markdown", de: "Zum Beispiel Markdown-Dokument", fr: "Par exemple, document Markdown", tr: "Örneğin Markdown belgesi", tw: "例如 Markdown 文件", uk: "Наприклад, Документ Markdown", pl: "Na przykład dokument Markdown");
    let name = form.field(t!("Название типа (необязательно)", "Type name (optional)", ar: "اسم النوع (اختياري)", ja: "種類の名前 (省略可)", pt: "Nome do tipo (opcional)", zh: "类型名称（可选）", es: "Nombre del tipo (opcional)", de: "Typname (optional)", fr: "Nom du type (facultatif)", tr: "Tür adı (isteğe bağlı)", tw: "類型名稱（選填）", uk: "Назва типу (необов'язково)", pl: "Nazwa typu (opcjonalnie)"), hint, None);
    let add = t!("Добавить", "Add", ar: "إضافة", ja: "追加", pt: "Adicionar", zh: "添加", es: "Agregar", de: "Hinzufügen", fr: "Ajouter", tr: "Ekle", tw: "新增", uk: "Додати", pl: "Dodaj");
    let wrong = t!("Введите правильное расширение, например .md", "Enter a valid extension, for example .md", ar: "أدخل امتدادًا صالحًا، على سبيل المثال .md", ja: "有効な拡張子を入力してください (例: .md)", pt: "Digite uma extensão válida, por exemplo .md", zh: "请输入有效的扩展名，例如 .md", es: "Escriba una extensión válida, por ejemplo .md", de: "Geben Sie eine gültige Erweiterung ein, zum Beispiel .md", fr: "Saisissez une extension valide, par exemple .md", tr: "Geçerli bir uzantı girin, örneğin .md", tw: "請輸入有效的副檔名，例如 .md", uk: "Введіть правильне розширення, наприклад .md", pl: "Podaj prawidłowe rozszerzenie, na przykład .md");
    let answers = form.ask(add);
    let end = loop {
        answers.recv().await.ok()?;
        match ending(&end.text()) {
            Some(e) => break e,
            None => form.wrong(wrong, &end),
        }
    };
    let name = kind_name(&name.text(), &end);
    form.win.destroy();
    let dir = at.clone();
    _ = task::background(move || std::fs::create_dir_all(dir)).await;
    Some(ops::run(Work::NewFile { at, name, template: None }).await)
}

/// Some lines to fill in. It stays open until they are right.
struct Form {
    win: gtk::Window,
    body: gtk::Box,
    wrong: gtk::Label,
}
impl Form {
    fn new(parent: &gtk::Window, title: &str) -> Form {
        crate::jobs::parts::sheet();
        let (win, body) = dialog::window(parent, title, 460);
        let wrong = crate::jobs::parts::lines("", &["bad"]);
        wrong.set_visible(false);
        Form { win, body, wrong }
    }
    fn field(&self, name: &str, hint: &str, browse: Option<&str>) -> gtk::Entry {
        let b = gtk::Box::new(gtk::Orientation::Vertical, 4);
        let l = crate::jobs::parts::label(name, &["dim"]);
        let e = gtk::Entry::builder().hexpand(true).activates_default(true).placeholder_text(hint).build();
        l.set_mnemonic_widget(Some(&e));
        b.append(&l);
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.append(&e);
        if let Some(text) = browse {
            let (pick, win, to) = (gtk::Button::with_label(text), self.win.clone(), e.downgrade());
            let win = win.downgrade();
            pick.connect_clicked(move |_| {
                let (win, to) = (win.upgrade(), to.clone());
                task::spawn(async move {
                    let d = gtk::FileDialog::builder().modal(true).build();
                    let got = d.open_future(win.as_ref()).await.ok().and_then(|f| f.path());
                    if let Some((p, e)) = got.zip(to.upgrade()) {
                        e.set_text(&p.to_string_lossy())
                    }
                });
            });
            row.append(&pick);
        }
        b.append(&row);
        self.body.append(&b);
        e
    }
    /// Each time the button is pressed. It ends when the window is closed.
    fn ask(&self, ok: &str) -> async_channel::Receiver<()> {
        self.body.append(&self.wrong);
        let (tx, rx) = async_channel::unbounded();
        let (cancel, go) = (crate::jobs::parts::button(crate::jobs::parts::cancel(), None), crate::jobs::parts::button(ok, Some("primary")));
        self.body.append(&crate::jobs::parts::foot(&[&cancel, &go]));
        let me = self.win.downgrade();
        cancel.connect_clicked(move |_| me.upgrade().iter().for_each(|w| w.close()));
        let press = tx.clone();
        go.connect_clicked(move |_| _ = press.try_send(()));
        self.win.connect_close_request(move |_| {
            tx.close();
            glib::Propagation::Proceed
        });
        self.win.set_default_widget(Some(&go));
        self.win.present();
        rx
    }
    fn wrong(&self, text: &str, at: &gtk::Entry) {
        self.wrong.set_text(text);
        self.wrong.set_visible(true);
        at.grab_focus();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(target: &str, args: &str, name: &str) -> Option<Plan> {
        plan(target, args, name, |p| match p.to_str()? {
            "/opt/tool" => Some(true),
            "/home/user/a b.txt" | "/" => Some(false),
            _ => None,
        })
    }
    fn link(to: &str, name: &str) -> Option<Plan> {
        Some(Plan::Link { to: to.into(), name: name.into() })
    }
    #[test]
    fn a_link_has_the_name_that_was_typed_or_that_of_its_target() {
        assert_eq!(of(" \"/home/user/a b.txt\" ", "", ""), link("/home/user/a b.txt", "a b.txt"));
        assert_eq!(of("file:///home/user/a%20b.txt", "x", "Mine"), link("/home/user/a b.txt", "Mine"));
        assert_eq!(of("/opt/tool", "", ""), link("/opt/tool", "tool"));
        for wrong in ["", "/nowhere", "a/b", "no such program"] {
            assert_eq!(of(wrong, "", ""), None, "{wrong}");
        }
    }
    #[test]
    fn a_program_with_arguments_and_the_web_get_a_file_that_starts_them() {
        let Some(Plan::Starter { name, text }) = of("/opt/tool", "--say '50%'", "My tool") else { panic!() };
        assert_eq!(name, "My tool.desktop");
        assert!(text.contains("Exec='/opt/tool' --say '50%%'") && text.contains("Path=/opt") && text.contains("Type=Application"), "{text}");
        let Some(Plan::Starter { text, .. }) = of("/opt/tool", "--say it's", "") else { panic!() };
        let f = glib::KeyFile::new();
        f.load_from_data(&text, glib::KeyFileFlags::NONE).unwrap();
        assert_eq!(glib::shell_parse_argv(f.string("Desktop Entry", "Exec").unwrap()).unwrap(), ["/opt/tool", "--say", "it's"]);
        let Some(Plan::Starter { name, text }) = of("https://example.org/a?b=c", "", "") else { panic!() };
        assert_eq!(name, "example.org.desktop");
        assert!(text.contains("Type=Link") && text.contains("URL=https://example.org/a?b=c"), "{text}");
    }
    #[test]
    fn a_type_is_a_template_with_its_name() {
        assert_eq!(
            ["md", ".MD ", "*.tar.gz", "", ".", "a/b", "a b"].map(ending),
            ["md", "md", "tar.gz"].map(|e| Some(e.to_string())).into_iter().chain([None, None, None, None]).collect::<Vec<_>>()[..]
        );
        assert_eq!(kind_name(" Markdown document ", "md"), "Markdown document.md");
        assert_eq!(kind_name("", "md"), "MD file.md");
    }
}
