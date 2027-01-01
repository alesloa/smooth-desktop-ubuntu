//! The windows that ask for more, or that show more than a row can.
use super::row_actions::cancel;
use super::*;
use crate::data::Proc;
use crate::store::Rule;
use crate::sys::process::{self, ranks};
use smooth_kit::dialog::{self, answer, Kind};
use smooth_kit::fmt;

fn dim(text: &str) -> gtk::Label {
    let l = gtk::Label::builder().label(text).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).max_width_chars(60).build();
    l.add_css_class("dim");
    l
}
fn entry(text: &str, hint: &str) -> gtk::Entry {
    gtk::Entry::builder().text(text).placeholder_text(hint).activates_default(true).hexpand(true).build()
}
/// The keyboard begins on the button that Enter stands for.
pub(super) fn enter_is_yes(win: &gtk::Window) {
    win.connect_map(|w| {
        w.default_widget().iter().for_each(|b| {
            b.grab_focus();
        })
    });
}
/// A line of a form: what it is, and the field.
fn line(name: &str, w: &impl IsA<gtk::Widget>) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let l = gtk::Label::builder().label(name).xalign(0.0).width_chars(16).build();
    b.append(&l);
    b.append(w);
    b
}
fn save() -> &'static str {
    t!("Сохранить", "Save", de: "Speichern", es: "Guardar", fr: "Enregistrer", pl: "Zapisz", pt: "Salvar", it: "Salva", uk: "Зберегти", ja: "保存", zh: "保存")
}
/// A command in a field, with a button that looks for the program.
fn command(win: &gtk::Window, e: &gtk::Entry) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let look = gtk::Button::with_label(
        t!("Обзор…", "Browse…", ar: "استعراض…", ja: "参照…", pt: "Procurar…", zh: "浏览…", es: "Examinar…", tw: "瀏覽…", uk: "Огляд…", fr: "Parcourir…", de: "Durchsuchen…", tr: "Gözat…", pl: "Przeglądaj…"),
    );
    let (e2, win) = (e.clone(), win.downgrade());
    look.connect_clicked(move |_| {
        let (e, win) = (e2.clone(), win.upgrade());
        task::spawn(async move {
            if let Some(p) = gtk::FileDialog::new().open_future(win.as_ref()).await.ok().and_then(|f| f.path()) {
                e.set_text(&glib::shell_quote(&p).to_string_lossy());
            }
        });
    });
    row.append(e);
    row.append(&look);
    row
}

impl App {
    pub(super) fn ask_run(&self) {
        let (win, body) = dialog::window(
            &self.w.win,
            t!("Запустить новую задачу", "Run new task", ar: "تشغيل مهمة جديدة", ja: "新しいタスクの実行", pt: "Executar nova tarefa", zh: "运行新任务", es: "Ejecutar nueva tarea", de: "Neuen Task ausführen", fr: "Exécuter une nouvelle tâche", tr: "Yeni görev çalıştır", tw: "執行新工作", uk: "Запустити нове завдання", pl: "Uruchom nowe zadanie"),
            460,
        );
        body.append(&dim(t!("Введите программу, папку, файл или адрес.", "Type a program, a folder, a file or an address.", de: "Ein Programm, einen Ordner, eine Datei oder eine Adresse eingeben.", es: "Escriba un programa, una carpeta, un archivo o una dirección.", fr: "Saisissez un programme, un dossier, un fichier ou une adresse.", pl: "Wpisz program, folder, plik lub adres.", pt: "Digite um programa, uma pasta, um arquivo ou um endereço.", it: "Digita un programma, una cartella, un file o un indirizzo.", uk: "Введіть програму, папку, файл або адресу.", ja: "プログラム、フォルダー、ファイル、またはアドレスを入力してください。", zh: "输入程序、文件夹、文件或网址。")));
        let e = entry("", "");
        body.append(&command(&win, &e));
        let admin = gtk::CheckButton::with_label(
            t!("Запустить как администратор", "Run as administrator", de: "Als Administrator ausführen", es: "Ejecutar como administrador", fr: "Exécuter en tant qu’administrateur", pl: "Uruchom jako administrator", pt: "Executar como administrador", it: "Esegui come amministratore", uk: "Запустити як адміністратор", ja: "管理者として実行", zh: "以管理员身份运行"),
        );
        body.append(&admin);
        let a = self.rc();
        task::spawn(async move {
            e.grab_focus();
            let ok = t!("Запустить", "Run", de: "Ausführen", es: "Ejecutar", fr: "Exécuter", pl: "Uruchom", pt: "Executar", it: "Esegui", uk: "Запустити", ja: "実行", zh: "运行");
            if answer(&win, &body, &[(cancel(), Kind::Plain), (ok, Kind::Primary)]).await != Some(1) || e.text().trim().is_empty() {
                return;
            }
            let (text, admin) = (e.text().trim().to_string(), admin.is_active());
            if let Ok(Err(e)) = task::background(move || process::run(&text, admin)).await {
                a.toast(&e.text);
            }
        });
    }
    pub(super) fn ask_startup(&self) {
        let (win, body) = dialog::window(
            &self.w.win,
            t!("Добавить программу в автозагрузку", "Add a program to startup", de: "Programm zum Autostart hinzufügen", es: "Agregar un programa al inicio", fr: "Ajouter un programme au démarrage", pl: "Dodaj program do autostartu", pt: "Adicionar um programa à inicialização", it: "Aggiungi un programma all’avvio", uk: "Додати програму до автозавантаження", ja: "スタートアップにプログラムを追加", zh: "将程序添加到启动项"),
            460,
        );
        let (name, cmd) = (entry("", ""), entry("", ""));
        body.append(&line(t!("Имя", "Name", ar: "الاسم", ja: "名前", pt: "Nome", zh: "名称", es: "Nombre", fr: "Nom", tr: "Ad", tw: "名稱", ko: "이름", uk: "Ім'я", de: "Name", pl: "Nazwa"), &name));
        body.append(&line(
            t!("Команда", "Command", ar: "الأمر", ja: "コマンド", pt: "Comando", zh: "命令", es: "Comando", de: "Befehl", fr: "Commande", tr: "Komut", tw: "命令", uk: "Команда", pl: "Polecenie"),
            &command(&win, &cmd),
        ));
        let a = self.rc();
        task::spawn(async move {
            let ok = answer(&win, &body, &[(cancel(), Kind::Plain), (save(), Kind::Primary)]).await == Some(1);
            let (mut n, c) = (name.text().trim().to_string(), cmd.text().trim().to_string());
            if !ok || c.is_empty() {
                return;
            }
            if n.is_empty() {
                n = c.split_whitespace().next().and_then(|p| p.trim_matches('\'').rsplit('/').next()).unwrap_or(&c).to_string();
            }
            if let Ok(Err(e)) = task::background(move || sys::startup::add(&n, &c)).await {
                a.toast(&e.text);
            }
            a.read_soon();
        });
    }

    /// `old`: the rule to change and its number.
    pub(super) fn ask_rule(&self, old: Option<(usize, Rule)>, program: String) {
        let title = if old.is_some() {
            t!("Изменить правило", "Change rule", de: "Regel ändern", es: "Cambiar regla", fr: "Modifier la règle", pl: "Zmień regułę", pt: "Alterar regra", it: "Modifica regola", uk: "Змінити правило", ja: "ルールを変更", zh: "更改规则")
        } else {
            t!("Новое правило", "New rule", de: "Neue Regel", es: "Nueva regla", fr: "Nouvelle règle", pl: "Nowa reguła", pt: "Nova regra", it: "Nuova regola", uk: "Нове правило", ja: "新しいルール", zh: "新建规则")
        };
        let (at, r) = match old {
            Some((i, r)) => (Some(i), r),
            None => (None, Rule { program, enabled: true, secs: 60, ..Default::default() }),
        };
        let (win, body) = dialog::window(&self.w.win, title, 480);
        let program = entry(&r.program, "firefox");
        body.append(&line(
            t!("Программа", "Program", de: "Programm", es: "Programa", fr: "Programme", pl: "Program", pt: "Programa", it: "Programma", uk: "Програма", ja: "プログラム", zh: "程序"),
            &program,
        ));

        let when = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let only = gtk::CheckButton::with_label(
            t!("только если ЦП выше", "only when CPU is above", de: "nur wenn CPU über", es: "solo si la CPU supera", fr: "seulement si le CPU dépasse", pl: "tylko gdy CPU powyżej", pt: "só quando a CPU passar de", it: "solo se la CPU supera", uk: "лише якщо ЦП вище", ja: "CPU が次を超えたとき", zh: "仅当 CPU 高于"),
        );
        only.set_active(r.above > 0.0);
        let above = gtk::SpinButton::with_range(1.0, 100.0, 5.0);
        above.set_value(if r.above > 0.0 { r.above.into() } else { 25.0 });
        let secs = gtk::SpinButton::with_range(1.0, 3600.0, 10.0);
        secs.set_value(r.secs.max(1).into());
        let (pc, s) = (gtk::Label::new(Some("%,")), gtk::Label::new(Some(t!("с", "s", zh: "秒", ja: "秒"))));
        let parts: [&gtk::Widget; 5] = [only.upcast_ref(), above.upcast_ref(), pc.upcast_ref(), secs.upcast_ref(), s.upcast_ref()];
        parts.iter().for_each(|w| when.append(*w));
        only.bind_property("active", &above, "sensitive").sync_create().build();
        only.bind_property("active", &secs, "sensitive").sync_create().build();
        body.append(&line(
            t!("Условие", "Condition", ar: "الشرط", ja: "条件", pt: "Condição", zh: "条件", es: "Condición", de: "Bedingung", tr: "Koşul", tw: "條件", uk: "Умова", pl: "Warunek"),
            &when,
        ));

        let same = t!("Не менять", "Leave as it is", de: "Nicht ändern", es: "No cambiar", fr: "Ne pas modifier", pl: "Bez zmian", pt: "Não alterar", it: "Non modificare", uk: "Не змінювати", ja: "変更しない", zh: "保持不变");
        let all = ranks();
        let rank = gtk::DropDown::from_strings(&[&[same][..], &all.map(|r| r.0)[..]].concat());
        rank.set_selected(r.nice.and_then(|n| all.iter().position(|r| r.1 == n)).map_or(0, |i| i as u32 + 1));
        body.append(&line(t!("Приоритет", "Priority", ar: "الأولوية", ja: "優先度", pt: "Prioridade", zh: "优先级", es: "Prioridad", de: "Priorität", fr: "Priorité", tr: "Öncelik", tw: "優先順序", uk: "Пріоритет", pl: "Priorytet"), &rank));
        let cores = entry(
            &r.cores.as_deref().map(model::core_text).unwrap_or_default(),
            t!("все, или 0-3, 8", "all, or 0-3, 8", de: "alle, oder 0-3, 8", es: "todos, o 0-3, 8", fr: "tous, ou 0-3, 8", pl: "wszystkie lub 0-3, 8"),
        );
        body.append(&line(t!("Ядра процессора", "CPU cores", ar: "أنوية CPU", ja: "CPU コア", pt: "Núcleos da CPU", zh: "CPU 核心", es: "Núcleos de CPU", de: "CPU-Kerne", fr: "Cœurs du processeur", tr: "CPU çekirdekleri", tw: "CPU 核心", uk: "Ядра процесора", pl: "Rdzenie procesora"), &cores));
        let end = gtk::CheckButton::with_label(
            t!("завершить программу", "end the program", de: "Programm beenden", es: "finalizar el programa", fr: "arrêter le programme", pl: "zakończ program", pt: "encerrar o programa", it: "termina il programma", uk: "завершити програму", ja: "プログラムを終了", zh: "结束程序"),
        );
        end.set_active(r.end);
        body.append(&line("", &end));
        body.append(&dim(t!("Если ничего не выбрано, правило только сообщит.", "With nothing chosen the rule only tells you.", de: "Ohne Auswahl meldet die Regel nur.", es: "Si no elige nada, la regla solo avisa.", fr: "Sans choix, la règle ne fait que prévenir.", pl: "Bez wyboru reguła tylko powiadamia.", pt: "Sem escolha, a regra só avisa.", it: "Senza scelte, la regola avvisa soltanto.", uk: "Якщо нічого не вибрано, правило лише повідомить.", ja: "何も選ばない場合は通知のみです。", zh: "如果什么都不选，规则只会通知。")));
        // What cannot be read would be lost without a word, and the rule would be another one.
        let check = {
            let (win, program, cores) = (win.downgrade(), program.clone(), cores.clone());
            move || {
                let read = parse_cores(&cores.text()).is_some();
                if read {
                    cores.remove_css_class("error");
                } else {
                    cores.add_css_class("error");
                }
                let save = win.upgrade().and_then(|w| w.default_widget());
                save.iter().for_each(|b| b.set_sensitive(read && !program.text().trim().is_empty()));
            }
        };
        let c = check.clone();
        program.connect_changed(move |_| c());
        let c = check.clone();
        cores.connect_changed(move |_| c());
        win.connect_default_widget_notify(move |_| check());
        let a = self.rc();
        task::spawn(async move {
            if answer(&win, &body, &[(cancel(), Kind::Plain), (save(), Kind::Primary)]).await != Some(1) {
                return;
            }
            let name = program.text().trim().to_lowercase();
            if name.is_empty() {
                return;
            }
            let new = Rule {
                program: name,
                above: if only.is_active() { above.value() as f32 } else { 0.0 },
                secs: secs.value() as u32,
                nice: (rank.selected() as usize).checked_sub(1).and_then(|i| all.get(i)).map(|r| r.1),
                cores: parse_cores(&cores.text()).flatten(),
                end: end.is_active(),
                ..r
            };
            let mut rules = store::rules();
            match at.and_then(|i| rules.get_mut(i)) {
                Some(r) => *r = new,
                None => rules.push(new),
            }
            a.put_rules(rules);
        });
    }
    pub(super) fn ask_cores(&self, procs: Vec<Proc>) {
        let n = std::thread::available_parallelism().map_or(1, |n| n.get());
        let now = process::cores(procs[0].pid);
        let (win, body) = dialog::window(
            &self.w.win,
            t!("Ядра процессора", "CPU cores", ar: "أنوية CPU", ja: "CPU コア", pt: "Núcleos da CPU", zh: "CPU 核心", es: "Núcleos de CPU", de: "CPU-Kerne", fr: "Cœurs du processeur", tr: "CPU çekirdekleri", tw: "CPU 核心", uk: "Ядра процесора", pl: "Rdzenie procesora"),
            420,
        );
        let grid = gtk::Grid::builder().column_spacing(14).row_spacing(8).column_homogeneous(true).build();
        let boxes: Vec<gtk::CheckButton> = (0..n)
            .map(|i| {
                let c = gtk::CheckButton::with_label(&i.to_string());
                c.set_active(now.is_empty() || now.contains(&i));
                grid.attach(&c, (i % 8) as i32, (i / 8) as i32, 1, 1);
                c
            })
            .collect();
        body.append(&grid);
        let a = self.rc();
        task::spawn(async move {
            let ok = answer(&win, &body, &[(cancel(), Kind::Plain), (save(), Kind::Primary)]).await == Some(1);
            let on: Vec<usize> = (0..n).filter(|i| boxes[*i].is_active()).collect();
            if ok && !on.is_empty() {
                // The rows may have gone on since, but these are the ones that were meant. Some can have ended.
                let left = model::still_there(procs, &a.data.borrow().snap.procs);
                if !left.is_empty() {
                    a.pin(left, on);
                }
            }
        });
    }

    pub(super) fn show_properties(&self, p: &Proc) {
        let d = self.data.borrow();
        let parent = d.snap.procs.iter().find(|q| q.pid == p.ppid).map_or(String::new(), |q| format!("{} ({})", q.name, q.pid));
        let signs = d.reasons.get(&p.pid).map(|r| r.iter().map(|r| r.text.clone()).collect::<Vec<_>>().join("\n")).unwrap_or_default();
        drop(d);
        let (win, body) = dialog::window(&self.w.win, p.app_name.as_deref().unwrap_or(&p.name), 560);
        let grid = gtk::Grid::builder().column_spacing(16).row_spacing(7).build();
        let cores = process::cores(p.pid);
        let all = [
            (t!("Имя", "Name", ar: "الاسم", ja: "名前", pt: "Nome", zh: "名称", es: "Nombre", fr: "Nom", tr: "Ad", tw: "名稱", ko: "이름", uk: "Ім'я", de: "Name", pl: "Nazwa"), p.name.clone()),
            ("PID", p.pid.to_string()),
            (
                t!("Родительский процесс", "Parent process", de: "Übergeordneter Prozess", es: "Proceso principal", fr: "Processus parent", pl: "Proces nadrzędny", pt: "Processo pai", it: "Processo padre", uk: "Батьківський процес", ja: "親プロセス", zh: "父进程"),
                parent,
            ),
            (
                t!("Пользователь", "User", ar: "المستخدم", ja: "ユーザー", pt: "Usuário", zh: "用户", es: "Usuario", de: "Benutzer", fr: "Utilisateur", tr: "Kullanıcı", tw: "使用者", uk: "Користувач", pl: "Użytkownik"),
                format!("{} ({})", p.user, p.uid),
            ),
            (
                t!("Состояние", "Status", ar: "الحالة", ja: "状態", pt: "Status", zh: "状态", es: "Estado", fr: "État", tr: "Durum", tw: "狀態", uk: "Стан", de: "Status", pl: "Stan"),
                model::state_name(p.state).into(),
            ),
            (
                t!("Запущен", "Started", de: "Gestartet", es: "Iniciado", fr: "Démarré", pl: "Uruchomiono", pt: "Iniciado", it: "Avviato", uk: "Запущено", ja: "開始", zh: "启动时间"),
                fmt::date(p.started),
            ),
            (
                t!("Приоритет", "Priority", ar: "الأولوية", ja: "優先度", pt: "Prioridade", zh: "优先级", es: "Prioridad", de: "Priorität", fr: "Priorité", tr: "Öncelik", tw: "優先順序", uk: "Пріоритет", pl: "Priorytet"),
                model::rank_name(p.nice),
            ),
            (
                t!("Ядра процессора", "CPU cores", ar: "أنوية CPU", ja: "CPU コア", pt: "Núcleos da CPU", zh: "CPU 核心", es: "Núcleos de CPU", de: "CPU-Kerne", fr: "Cœurs du processeur", tr: "CPU çekirdekleri", tw: "CPU 核心", uk: "Ядра процесора", pl: "Rdzenie procesora"),
                model::core_text(&cores),
            ),
            (
                t!("Память", "Memory", ar: "الذاكرة", ja: "メモリ", pt: "Memória", zh: "内存", es: "Memoria", de: "Arbeitsspeicher", fr: "Mémoire", tr: "Bellek", tw: "記憶體", uk: "Пам'ять", pl: "Pamięć"),
                model::fmt_mem(p.mem),
            ),
            (
                t!("Потоки", "Threads", ja: "スレッド", pt: "Threads", zh: "线程", es: "Subprocesos", de: "Threads", tr: "İş parçacıkları", tw: "執行緒", uk: "Потоки", pl: "Wątki"),
                p.threads.to_string(),
            ),
            (
                t!("Служба", "Service", de: "Dienst", es: "Servicio", fr: "Service", pl: "Usługa", pt: "Serviço", it: "Servizio", uk: "Служба", ja: "サービス", zh: "服务"),
                p.unit.clone().filter(|u| u.ends_with(".service")).unwrap_or_default(),
            ),
            (
                t!("Контейнер", "Container", de: "Container", es: "Contenedor", fr: "Conteneur", pl: "Kontener", pt: "Contêiner", it: "Contenitore", uk: "Контейнер", ja: "コンテナー", zh: "容器"),
                p.boxed.unwrap_or_default().into(),
            ),
            (
                t!("Файл", "File", de: "Datei", es: "Archivo", fr: "Fichier", pl: "Plik", pt: "Arquivo", it: "File", uk: "Файл", ja: "ファイル", zh: "文件"),
                p.exe.as_ref().map(|e| e.display().to_string()).unwrap_or_default(),
            ),
            (
                t!("Командная строка", "Command line", ar: "سطر الأوامر", ja: "コマンド ライン", pt: "Linha de comando", zh: "命令行", es: "Línea de comandos", de: "Befehlszeile", fr: "Ligne de commande", tr: "Komut satırı", tw: "命令列", uk: "Командний рядок", pl: "Wiersz polecenia"),
                p.cmd.clone(),
            ),
            (
                t!("Подозрительное", "Suspicious", ar: "مشبوه", ja: "不審", pt: "Suspeito", zh: "可疑", es: "Sospechoso", de: "Verdächtig", fr: "Suspect", tr: "Şüpheli", tw: "可疑", uk: "Підозріле", pl: "Podejrzane"),
                signs,
            ),
        ];
        for (i, (name, value)) in all.into_iter().filter(|a| !a.1.is_empty()).enumerate() {
            let n = dim(name);
            n.set_valign(gtk::Align::Start);
            n.set_wrap(false);
            let v = gtk::Label::builder()
                .label(one_paragraph(&value))
                .selectable(true)
                .xalign(0.0)
                .wrap(true)
                .wrap_mode(gtk::pango::WrapMode::WordChar)
                .width_chars(40)
                .max_width_chars(58)
                .lines(8)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .hexpand(true)
                .can_focus(false)
                .build();
            grid.attach(&n, 0, i as i32, 1, 1);
            grid.attach(&v, 1, i as i32, 1, 1);
        }
        body.append(&grid);
        enter_is_yes(&win);
        let (a, exe) = (self.rc(), p.exe.clone());
        task::spawn(async move {
            let close = (t!("Закрыть", "Close", de: "Schließen", es: "Cerrar", fr: "Fermer", pl: "Zamknij", pt: "Fechar", it: "Chiudi", uk: "Закрити", ja: "閉じる", zh: "关闭"), Kind::Primary);
            let Some(exe) = exe else {
                answer(&win, &body, &[close]).await;
                return;
            };
            if answer(&win, &body, &[(t!("Открыть расположение файла", "Open file location", ar: "فتح موقع الملف", ja: "ファイルの場所を開く", pt: "Abrir local do arquivo", zh: "打开文件所在位置", es: "Abrir ubicación del archivo", de: "Dateispeicherort öffnen", fr: "Ouvrir l’emplacement du fichier", tr: "Dosya konumunu aç", tw: "開啟檔案位置", uk: "Відкрити розташування файлу", pl: "Otwórz lokalizację pliku"), Kind::Plain), close]).await == Some(0) {
                a.reveal(exe);
            }
        });
    }
    pub(super) fn show_log(&self, s: sys::services::Service) {
        let (win, body) = dialog::window(&self.w.win, &s.id, 820);
        win.set_resizable(true);
        let text = gtk::TextView::builder().editable(false).cursor_visible(false).monospace(true).wrap_mode(gtk::WrapMode::WordChar).build();
        text.add_css_class("log");
        let scroll = gtk::ScrolledWindow::builder().child(&text).min_content_height(420).vexpand(true).build();
        body.append(&scroll);
        task::spawn(async move {
            let read = {
                let text = text.clone();
                async move {
                    let got = task::background(move || sys::services::log(&s, 300)).await;
                    let b = text.buffer();
                    b.set_text(&match got {
                        Ok(Ok(t)) if t.trim().is_empty() => t!("Записей нет.", "Nothing was written.", de: "Keine Einträge.", es: "No hay entradas.", fr: "Aucune entrée.", pl: "Brak wpisów.", pt: "Sem registros.", it: "Nessuna voce.", uk: "Записів немає.", ja: "記録はありません。", zh: "没有记录。").into(),
                        Ok(Ok(t)) => t,
                        Ok(Err(e)) => e.text,
                        Err(_) => String::new(),
                    });
                    // The newest stands at the end.
                    let end = b.create_mark(None, &b.end_iter(), false);
                    glib::idle_add_local_once(move || text.scroll_to_mark(&end, 0.0, true, 0.0, 1.0));
                }
            };
            task::spawn(read);
            let close = t!("Закрыть", "Close", de: "Schließen", es: "Cerrar", fr: "Fermer", pl: "Zamknij", pt: "Fechar", it: "Chiudi", uk: "Закрити", ja: "閉じる", zh: "关闭");
            answer(&win, &body, &[(close, Kind::Primary)]).await;
        });
    }
}

/// A label cuts each paragraph by itself. A script in a command line has many, and the window would be higher than the screen.
fn one_paragraph(s: &str) -> String {
    s.split(|c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')).filter(|l| !l.trim().is_empty()).collect::<Vec<_>>().join(" ")
}
/// `0-3, 8` as numbers. `Some(None)` are all of them: nothing, or a word. `None` cannot be read, or has no core that is here.
fn parse_cores(s: &str) -> Option<Option<Vec<usize>>> {
    if !s.contains(|c: char| c.is_numeric()) {
        return Some(None);
    }
    let mut v = vec![];
    for part in s.split([',', ' ']).filter(|p| !p.is_empty()) {
        let (a, b) = part.split_once(['-', '–']).unwrap_or((part, part));
        let (a, b): (usize, usize) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
        v.extend(a..=b.min(1023));
    }
    v.sort();
    v.dedup();
    let here = std::thread::available_parallelism().map_or(1, |n| n.get());
    v.first().is_some_and(|&c| c < here).then_some(Some(v))
}

#[cfg(test)]
mod tests {
    use super::{one_paragraph, parse_cores};

    #[test]
    fn cores_are_read_as_they_are_written() {
        let of = |s: &str| parse_cores(s).unwrap();
        assert_eq!(of("0-3, 8"), Some(vec![0, 1, 2, 3, 8]));
        assert_eq!(of("2,0 0"), Some(vec![0, 2]));
        assert_eq!((of(""), of("all")), (None, None));
        assert_eq!(of(&crate::model::core_text(&[0, 1, 2, 5])), Some(vec![0, 1, 2, 5]));
    }
    #[test]
    fn a_script_in_a_command_line_is_one_paragraph() {
        assert_eq!(one_paragraph("sh -c if a\r\nthen\n\n  b\nfi"), "sh -c if a then   b fi");
        assert_eq!(one_paragraph("/opt/a b/c  d"), "/opt/a b/c  d");
    }
    #[test]
    fn cores_that_cannot_be_read_are_not_all_of_them() {
        for s in ["0-3; 8", "1.2", "-1", "3-1", "0x1", "1000"] {
            assert_eq!(parse_cores(s), None, "{s}");
        }
    }
}
