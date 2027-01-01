//! The settings of the task manager. Each works at once.
use super::cards::{self, Group, Words};
use super::Body;
use crate::app::Host;
use crate::data::Snapshot;
use crate::store::{self, Settings};
use crate::sys::startup;
use smooth_kit::gtk::{self, prelude::*};
use smooth_kit::menu::{self, Item};
use smooth_kit::{dialog, t, task};
use std::cell::Cell;
use std::rc::Rc;

/// How often there is a reading, in words and in milliseconds.
pub fn speeds() -> [(&'static str, u64); 4] {
    [
        (t!("Высокая", "High", ar: "عالية", ja: "高", pt: "Alta", zh: "高", es: "Alta", de: "Hoch", fr: "Élevée", tr: "Yüksek", tw: "高", uk: "Висока", pl: "Wysoki"), 500),
        (t!("Обычная", "Normal", ar: "عادي", ja: "標準", pt: "Normal", zh: "正常", es: "Normal", de: "Normal", fr: "Normale", tr: "Normal", tw: "一般", uk: "Звичайна", pl: "Normalna"), 1000),
        (t!("Низкая", "Low", ar: "منخفضة", ja: "低", pt: "Baixa", zh: "低", es: "Baja", de: "Niedrig", fr: "Faible", tr: "Düşük", tw: "低", uk: "Низька", pl: "Niski"), 4000),
        (
            t!("Приостановлено", "Paused", ar: "متوقف مؤقتًا", ja: "一時停止", pt: "Pausado", zh: "已暂停", es: "En pausa", de: "Angehalten", fr: "Suspendu", tr: "Duraklatıldı", tw: "已暫停", uk: "Призупинено", pl: "Wstrzymane"),
            0,
        ),
    ]
}
/// What it opens with, by the names that are kept.
fn starts() -> [(&'static str, &'static str); 11] {
    [
        (t!("Последняя открытая", "The last one", de: "Die letzte", es: "La última", fr: "La dernière", pl: "Ostatnia", ja: "前回のページ", zh: "上次的页面"), ""),
        (
            t!("Процессы", "Processes", ar: "العمليات", ja: "プロセス", pt: "Processos", zh: "进程", es: "Procesos", de: "Prozesse", fr: "Processus", tr: "İşlemler", tw: "處理程序", uk: "Процеси", pl: "Procesy"),
            "processes",
        ),
        (
            t!("Производительность", "Performance", ar: "الأداء", ja: "パフォーマンス", pt: "Desempenho", zh: "性能", es: "Rendimiento", de: "Leistung", fr: "Performances", tr: "Performans", tw: "效能", uk: "Продуктивність", pl: "Wydajność"),
            "performance",
        ),
        (
            t!("Журнал приложений", "App history", ar: "محفوظات التطبيق", ja: "アプリの履歴", pt: "Histórico de apps", zh: "应用历史记录", es: "Historial de aplicaciones", de: "App-Verlauf", fr: "Historique des applications", tr: "Uygulama geçmişi", tw: "應用程式歷程記錄", uk: "Журнал програм", pl: "Historia aplikacji"),
            "history",
        ),
        (
            t!("Автозагрузка", "Startup", ar: "بدء التشغيل", ja: "スタートアップ", pt: "Inicialização", zh: "启动项", es: "Inicio", de: "Autostart", fr: "Démarrage", tr: "Başlangıç", tw: "開機啟動", uk: "Автозавантаження", pl: "Autostart"),
            "startup",
        ),
        (
            t!("Пользователи", "Users", ar: "المستخدمون", ja: "ユーザー", pt: "Usuários", zh: "用户", es: "Usuarios", de: "Benutzer", fr: "Utilisateurs", tr: "Kullanıcılar", tw: "使用者", uk: "Користувачі", pl: "Użytkownicy"),
            "users",
        ),
        (
            t!("Подробности", "Details", ar: "التفاصيل", ja: "詳細", pt: "Detalhes", zh: "详细信息", es: "Detalles", fr: "Détails", tr: "Ayrıntılar", tw: "詳細資料", uk: "Подробиці", de: "Details", pl: "Szczegóły"),
            "details",
        ),
        (t!("Службы", "Services", ar: "الخدمات", ja: "サービス", pt: "Serviços", zh: "服务", es: "Servicios", de: "Dienste", tr: "Hizmetler", tw: "服務", uk: "Служби", pl: "Usługi"), "services"),
        (t!("Правила", "Rules", ar: "القواعد", ja: "ルール", pt: "Regras", zh: "规则", es: "Reglas", de: "Regeln", fr: "Règles", tr: "Kurallar", tw: "規則", uk: "Правила", pl: "Reguły"), "rules"),
        (
            t!("Ускорение", "Boost", ja: "高速化", pt: "Acelerar", zh: "加速", es: "Acelerar", de: "Beschleunigen", fr: "Accélérer", tr: "Hızlandır", tw: "加速", uk: "Прискорення", pl: "Przyspieszenie"),
            "boost",
        ),
        (
            t!("Параметры", "Settings", ar: "الإعدادات", ja: "設定", pt: "Configurações", zh: "设置", es: "Configuración", de: "Einstellungen", fr: "Paramètres", tr: "Ayarlar", tw: "設定", ko: "설정", uk: "Параметри", pl: "Ustawienia"),
            "settings",
        ),
    ]
}

/// A setting that is on or off.
struct Turn {
    words: (&'static str, &'static str),
    get: fn(&Settings) -> bool,
    set: fn(&mut Settings, bool),
}
macro_rules! turn {
    ($field:ident, $title:expr, $text:expr) => {
        Turn { words: ($title, $text), get: |s| s.$field, set: |s, on| s.$field = on }
    };
}
fn window() -> Vec<Turn> {
    vec![
        turn!(
            tray,
            t!("Закрытие окна сворачивает в трей", "Closing the window minimizes to tray", ar: "إغلاق النافذة يصغّرها إلى علبة النظام", ja: "ウィンドウを閉じるとトレイに最小化", pt: "Fechar a janela minimiza para a bandeja", zh: "关闭窗口时最小化到托盘", es: "Cerrar la ventana la minimiza a la bandeja", de: "Beim Schließen des Fensters in den Infobereich minimieren", fr: "La fermeture de la fenêtre réduit l’application dans la zone de notification", tr: "Pencereyi kapatınca tepsiye küçült", tw: "關閉視窗時最小化至系統匣", uk: "Закриття вікна згортає його в трей", pl: "Zamknięcie okna minimalizuje do zasobnika"),
            t!("Программа продолжит собирать историю и применять правила; вернуть окно можно через значок в трее", "The program keeps collecting history and applying rules; bring the window back from the tray icon", ar: "يواصل البرنامج جمع السجل وتطبيق القواعد؛ أعد النافذة من أيقونة علبة النظام", ja: "プログラムは履歴の収集とルールの適用を続けます。ウィンドウはトレイ アイコンから戻せます", pt: "O programa continua coletando o histórico e aplicando as regras; traga a janela de volta pelo ícone na bandeja", zh: "程序会持续收集历史记录并应用规则；可通过托盘图标将窗口调回来", es: "El programa sigue recopilando el historial y aplicando las reglas; vuelve a abrir la ventana desde el icono de la bandeja", de: "Das Programm sammelt weiter den Verlauf und wendet Regeln an; das Fenster holen Sie über das Symbol im Infobereich zurück", fr: "Le programme continue à collecter l’historique et à appliquer les règles\u{00A0}; affichez de nouveau la fenêtre depuis l’icône de la zone de notification", tr: "Program geçmiş toplamaya ve kuralları uygulamaya devam eder; tepsi simgesinden pencereyi geri getir", tw: "程式會持續收集歷程記錄並套用規則；可從系統匣圖示重新喚出視窗", uk: "Програма й далі збиратиме історію та застосовуватиме правила; повернути вікно можна через значок у треї", pl: "Program nadal zbiera historię i stosuje reguły; okno przywrócisz ikoną w zasobniku")
        ),
        turn!(
            nav_wide,
            t!("Названия страниц слева", "Names of the pages on the left", de: "Namen der Seiten links", es: "Nombres de las páginas a la izquierda", fr: "Noms des pages à gauche", pl: "Nazwy stron po lewej", ja: "左側にページ名を表示", zh: "在左侧显示页面名称"),
            t!("Иначе только значки", "Otherwise only their signs", de: "Sonst nur ihre Symbole", es: "Si no, solo sus iconos", fr: "Sinon, seulement leurs icônes", pl: "W przeciwnym razie tylko ikony", ja: "オフのときはアイコンだけを表示します", zh: "否则只显示图标")
        ),
    ]
}
fn processes() -> Vec<Turn> {
    vec![
        turn!(
            ask_before_end,
            t!("Спрашивать перед завершением процессов", "Ask before ending processes", ar: "السؤال قبل إنهاء العمليات", ja: "プロセスを終了する前に確認する", pt: "Perguntar antes de finalizar processos", zh: "结束进程前询问", es: "Preguntar antes de finalizar procesos", de: "Vor dem Beenden von Prozessen nachfragen", fr: "Demander avant de terminer des processus", tr: "İşlemleri sonlandırmadan önce sor", tw: "結束處理程序前先詢問", uk: "Запитувати перед завершенням процесів", pl: "Pytaj przed zakończeniem procesów"),
            t!("Когда завершается несколько процессов сразу или дерево процессов", "When several processes end at once, or a process tree", ar: "عند إنهاء عدة عمليات دفعة واحدة، أو شجرة عمليات", ja: "複数のプロセスまたはプロセス ツリーをまとめて終了するとき", pt: "Quando vários processos são finalizados de uma vez, ou uma árvore de processos", zh: "同时结束多个进程或结束进程树时", es: "Cuando se finalizan varios procesos a la vez o un árbol de procesos", de: "Wenn mehrere Prozesse auf einmal oder eine Prozessstruktur beendet werden", fr: "Quand plusieurs processus ou une arborescence sont terminés d’un coup", tr: "Birden fazla işlem birden veya bir işlem ağacı sonlandırılırken", tw: "同時結束多個處理程序或處理程序樹狀目錄時", uk: "Коли завершується кілька процесів одразу або дерево процесів", pl: "Gdy kończy się kilka procesów naraz lub drzewo procesów")
        ),
        turn!(
            sections,
            t!("Приложения и фоновые процессы отдельно", "Apps and background processes apart", de: "Apps und Hintergrundprozesse getrennt", es: "Aplicaciones y procesos en segundo plano por separado", fr: "Applications et processus d’arrière-plan séparés", pl: "Aplikacje i procesy w tle osobno", ja: "アプリとバックグラウンド プロセスを分ける", zh: "应用和后台进程分开显示"),
            t!("Иначе один общий список", "Otherwise one list of all", de: "Sonst eine Liste für alle", es: "Si no, una sola lista", fr: "Sinon, une seule liste", pl: "W przeciwnym razie jedna wspólna lista", ja: "オフのときは 1 つの一覧にまとめます", zh: "否则合为一个列表")
        ),
        turn!(
            kernel_processes,
            t!("Показывать процессы ядра", "Show processes of the kernel", de: "Prozesse des Kernels anzeigen", es: "Mostrar los procesos del núcleo", fr: "Afficher les processus du noyau", pl: "Pokazuj procesy jądra", ja: "カーネルのプロセスを表示", zh: "显示内核进程"),
            t!("Они есть всегда, и завершить их нельзя", "They are always there and cannot be ended", de: "Sie sind immer da und lassen sich nicht beenden", es: "Siempre están y no se pueden finalizar", fr: "Ils sont toujours là et ne peuvent pas être arrêtés", pl: "Są zawsze i nie można ich zakończyć", ja: "常に動いていて、終了できません", zh: "它们始终存在，无法结束")
        ),
        turn!(
            suspicious,
            t!("Отмечать подозрительные процессы", "Mark suspicious processes", de: "Verdächtige Prozesse markieren", es: "Marcar los procesos sospechosos", fr: "Signaler les processus suspects", pl: "Oznaczaj podejrzane procesy", ja: "不審なプロセスに印を付ける", zh: "标记可疑进程"),
            t!("Запущен из временной папки, файл удалён, чужое имя. Это подсказка, а не антивирус", "Run from a temporary folder, its file is gone, or it has the name of another. A hint, not a virus scanner", de: "Aus einem temporären Ordner gestartet, Datei fehlt oder fremder Name. Ein Hinweis, kein Virenscanner", es: "Se ejecuta desde una carpeta temporal, su archivo ya no existe o usa el nombre de otro. Es una pista, no un antivirus", fr: "Lancé depuis un dossier temporaire, fichier disparu ou nom d’un autre. Un indice, pas un antivirus", pl: "Uruchomiony z folderu tymczasowego, brak pliku albo cudza nazwa. To wskazówka, nie antywirus", ja: "一時フォルダーから実行、ファイルがない、別の名前を装うなど。目安であり、ウイルス対策ではありません", zh: "从临时文件夹运行、文件已不存在或冒用其他名称。仅为提示，不是杀毒软件")
        ),
    ]
}
fn graphs() -> Vec<Turn> {
    vec![
        turn!(
            each_core,
            t!("График для каждого потока процессора", "A graph for each thread of the processor", de: "Ein Diagramm für jeden Thread des Prozessors", es: "Un gráfico para cada hilo del procesador", fr: "Un graphique par thread du processeur", pl: "Wykres dla każdego wątku procesora", ja: "スレッドごとにグラフを表示", zh: "每个处理器线程一个图形"),
            t!("Иначе один общий", "Otherwise one for all of it", de: "Sonst eines für alle", es: "Si no, uno para todo", fr: "Sinon, un seul pour tout", pl: "W przeciwnym razie jeden wspólny", ja: "オフのときは全体で 1 つです", zh: "否则整体一个图形")
        ),
        turn!(
            kernel_times,
            t!("Показать время ядра", "Show kernel times", ar: "إظهار أوقات النواة", ja: "カーネル時間を表示", pt: "Mostrar tempos de kernel", zh: "显示内核时间", es: "Mostrar tiempos de kernel", de: "Kernelzeiten anzeigen", fr: "Afficher les temps du noyau", tr: "Çekirdek sürelerini göster", tw: "顯示核心時間", uk: "Показувати час ядра", pl: "Pokaż czasy jądra"),
            t!("Вторая область внизу графика: сколько занимает сама система", "A second area at the foot of the graph: what the system itself takes", de: "Eine zweite Fläche unten im Diagramm: was das System selbst braucht", es: "Una segunda zona al pie del gráfico: lo que usa el propio sistema", fr: "Une seconde zone au bas du graphique : ce que prend le système", pl: "Drugi obszar u dołu wykresu: ile zajmuje sam system", ja: "グラフの下側の 2 つ目の領域は、システム自体が使っている分です", zh: "图形底部的第二个区域：系统自身的占用")
        ),
        turn!(
            net_bytes,
            t!("Скорость сети в байтах", "Speed of the network in bytes", de: "Netzwerkgeschwindigkeit in Byte", es: "Velocidad de la red en bytes", fr: "Vitesse du réseau en octets", pl: "Szybkość sieci w bajtach", ja: "ネットワーク速度をバイトで表示", zh: "以字节显示网络速度"),
            t!("Иначе в битах, как у провайдера: 100 Мбит/с это 12,5 МБ/с", "Otherwise in bits, as providers count: 100 Mbps are 12.5 MB/s", de: "Sonst in Bit, wie Anbieter zählen: 100 Mbit/s sind 12,5 MB/s", es: "Si no, en bits, como los proveedores: 100 Mbps son 12,5 MB/s", fr: "Sinon en bits, comme les fournisseurs : 100 Mbit/s font 12,5 Mo/s", pl: "W przeciwnym razie w bitach, jak u dostawców: 100 Mb/s to 12,5 MB/s", ja: "オフのときはビットで表示します。100 Mbps は 12.5 MB/秒です", zh: "否则以比特显示，与运营商一致：100 Mbps 即 12.5 MB/s")
        ),
    ]
}

struct Page {
    root: gtk::ScrolledWindow,
    turns: Vec<(gtk::Switch, fn(&Settings) -> bool)>,
    own: gtk::Switch,
    start: gtk::Label,
    speed: gtk::Label,
    /// The switches are being set to what is kept: nobody turned them.
    showing: Rc<Cell<bool>>,
}
impl Body for Page {
    fn widget(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }
    fn update(&self, _s: &Snapshot) {}
}

pub fn new(host: Rc<dyn Host>) -> Rc<dyn Body> {
    cards::add_css();
    let showing = Rc::new(Cell::new(false));
    let mut turns = vec![];
    let mut add = |g: &Group, all: Vec<Turn>| {
        for t in all {
            let quiet = showing.clone();
            let (words, s) = cards::switch(t.words.0, t.words.1, false, move |on| {
                if !quiet.get() {
                    store::change(|s| (t.set)(s, on));
                }
            });
            g.add(&words.all);
            turns.push((s, t.get));
        }
    };
    let general = Group::new(t!("Окно", "Window", de: "Fenster", es: "Ventana", fr: "Fenêtre", pl: "Okno", ja: "ウィンドウ", zh: "窗口"));
    let start_name = t!("Открывать на странице", "Opens with", de: "Startseite", es: "Se abre con", fr: "S’ouvre sur", pl: "Otwiera się na stronie", ja: "起動時のページ", zh: "打开时显示");
    let (start_button, start) = cards::choice(start_name);
    general.add(&Words::new(start_name, t!("Страница, которую видно первой", "The page that you see first", de: "Die Seite, die du zuerst siehst", es: "La página que ves primero", fr: "La page que vous voyez en premier", pl: "Strona, którą widać najpierw", ja: "最初に表示するページです", zh: "首先看到的页面")).end(&start_button).all);
    let speed_name = t!("Частота обновления", "Update speed", ar: "سرعة التحديث", ja: "更新頻度", pt: "Velocidade de atualização", zh: "更新速度", es: "Velocidad de actualización", de: "Aktualisierungsgeschwindigkeit", fr: "Vitesse de mise à jour", tr: "Güncelleme hızı", tw: "更新速度", uk: "Частота оновлення", pl: "Szybkość aktualizacji");
    let (speed_button, speed) = cards::choice(speed_name);
    general.add(&Words::new(speed_name, t!("Чем реже, тем меньше работы для процессора", "The slower, the less work for the processor", de: "Je seltener, desto weniger Arbeit für den Prozessor", es: "Cuanto más lenta, menos trabajo para el procesador", fr: "Plus c’est lent, moins le processeur travaille", pl: "Im rzadziej, tym mniej pracy dla procesora", ja: "遅いほどプロセッサの負担が減ります", zh: "越慢，处理器的负担越小")).end(&speed_button).all);
    add(&general, window());
    let (own_words, own) = {
        let (quiet, host) = (showing.clone(), host.clone());
        cards::switch(
            t!("Запускать при входе в систему", "Start when you sign in", de: "Beim Anmelden starten", es: "Iniciar al abrir la sesión", fr: "Démarrer à l’ouverture de session", pl: "Uruchamiaj po zalogowaniu", ja: "サインイン時に起動", zh: "登录时启动"),
            t!("Сразу в трей, без окна", "Straight to the tray, no window", ar: "مباشرة إلى علبة النظام، دون نافذة", ja: "ウィンドウを表示せず、直接トレイへ", pt: "Direto na bandeja, sem janela", zh: "直接进托盘，不显示窗口", es: "Directo a la bandeja, sin ventana", de: "Direkt in den Infobereich, ohne Fenster", fr: "Directement dans la zone de notification, sans fenêtre", tr: "Doğrudan tepsiye, pencere açma", tw: "直接進入系統匣，不顯示視窗", uk: "Одразу в трей, без вікна", pl: "Od razu do zasobnika, bez okna"),
            false,
            move |on| {
                if quiet.get() {
                    return;
                }
                let host = host.clone();
                task::spawn(async move {
                    match task::background(move || startup::set_own(on)).await {
                        Ok(Err(e)) => host.toast(&e.text),
                        Ok(Ok(())) => store::change(|s| starts_with_session(s, on)),
                        Err(_) => {}
                    }
                });
            },
        )
    };
    general.add(&own_words.all);
    let procs = Group::new(
        t!("Процессы", "Processes", ar: "العمليات", ja: "プロセス", pt: "Processos", zh: "进程", es: "Procesos", de: "Prozesse", fr: "Processus", tr: "İşlemler", tw: "處理程序", uk: "Процеси", pl: "Procesy"),
    );
    add(&procs, processes());
    let perf = Group::new(
        t!("Производительность", "Performance", ar: "الأداء", ja: "パフォーマンス", pt: "Desempenho", zh: "性能", es: "Rendimiento", de: "Leistung", fr: "Performances", tr: "Performans", tw: "效能", uk: "Продуктивність", pl: "Wydajność"),
    );
    add(&perf, graphs());
    let past = Group::new(
        t!("Журнал приложений", "App history", ar: "محفوظات التطبيق", ja: "アプリの履歴", pt: "Histórico de apps", zh: "应用历史记录", es: "Historial de aplicaciones", de: "App-Verlauf", fr: "Historique des applications", tr: "Uygulama geçmişi", tw: "應用程式歷程記錄", uk: "Журнал програм", pl: "Historia aplikacji"),
    );
    add(
        &past,
        vec![turn!(
            history,
            t!("Вести журнал приложений", "Keep a history of the apps", de: "Verlauf der Apps führen", es: "Guardar el historial de las aplicaciones", fr: "Garder un historique des applications", pl: "Prowadź historię aplikacji", ja: "アプリの履歴を残す", zh: "保留应用历史记录"),
            t!("Сколько процессора, памяти, диска и сети взяло каждое приложение за день. Остаётся на этом компьютере", "How much processor, memory, disk and network each app took on a day. It stays on this computer", de: "Wie viel Prozessor, Speicher, Datenträger und Netzwerk jede App am Tag brauchte. Bleibt auf diesem Computer", es: "Cuánto procesador, memoria, disco y red usó cada aplicación en un día. Se queda en este equipo", fr: "Ce que chaque application a pris en un jour : processeur, mémoire, disque et réseau. Reste sur cet ordinateur", pl: "Ile procesora, pamięci, dysku i sieci zużyła każda aplikacja w ciągu dnia. Zostaje na tym komputerze", ja: "各アプリが 1 日に使ったプロセッサ、メモリ、ディスク、ネットワーク。このコンピューターにだけ保存されます", zh: "每个应用一天内使用的处理器、内存、磁盘和网络。仅保存在这台计算机上")
        )],
    );
    let forget = {
        let host = host.clone();
        cards::button(t!("Очистить", "Clear", de: "Löschen", es: "Borrar", fr: "Effacer", pl: "Wyczyść", ja: "消去", zh: "清除"), move |_| {
            let host = host.clone();
            task::spawn(async move {
                let (title, text) = (
                    t!("Очистить журнал приложений?", "Clear the history of the apps?", de: "Verlauf der Apps löschen?", es: "¿Borrar el historial de las aplicaciones?", fr: "Effacer l’historique des applications ?", pl: "Wyczyścić historię aplikacji?", ja: "アプリの履歴を消去しますか?", zh: "清除应用历史记录？"),
                    t!("Вернуть его нельзя. Сами приложения не меняются.", "It cannot be brought back. The apps themselves do not change.", de: "Er lässt sich nicht wiederherstellen. Die Apps selbst ändern sich nicht.", es: "No se puede recuperar. Las aplicaciones no cambian.", fr: "Il ne peut pas être récupéré. Les applications ne changent pas.", pl: "Nie można jej przywrócić. Same aplikacje się nie zmienią.", ja: "元に戻せません。アプリ自体は変わりません。", zh: "无法恢复。应用本身不会改变。"),
                );
                let buttons = [
                    (
                        t!("Отмена", "Cancel", ar: "إلغاء", ja: "キャンセル", pt: "Cancelar", zh: "取消", es: "Cancelar", de: "Abbrechen", fr: "Annuler", tr: "İptal", tw: "取消", uk: "Скасувати", pl: "Anuluj"),
                        dialog::Kind::Plain,
                    ),
                    (t!("Очистить", "Clear", de: "Löschen", es: "Borrar", fr: "Effacer", pl: "Wyczyść", ja: "消去", zh: "清除"), dialog::Kind::Danger),
                ];
                if dialog::ask(&host.window(), title, text, &buttons).await == Some(1) {
                    store::forget();
                    host.toast(t!("Журнал очищен", "The history is empty now", de: "Der Verlauf ist jetzt leer", es: "El historial está vacío", fr: "L’historique est vide", pl: "Historia jest pusta", ja: "履歴を消去しました", zh: "历史记录已清除"));
                }
            });
        })
    };
    past.add(
        &Words::new(
            t!("Очистить журнал", "Clear the history", de: "Verlauf löschen", es: "Borrar el historial", fr: "Effacer l’historique", pl: "Wyczyść historię", ja: "履歴を消去", zh: "清除历史记录"),
            "",
        )
        .end(&forget)
        .all,
    );

    let root = cards::page(&[&general, &procs, &perf, &past]);
    let page = Rc::new(Page { root, turns, own, start, speed, showing });
    let me = Rc::downgrade(&page);
    start_button.connect_clicked(move |b| {
        let now = store::settings().start_page;
        let me = me.clone();
        menu::show(b, 0.0, f64::from(b.height()), starts().into_iter().map(|(name, id)| Item::new(name, id).checked(id == now).into()).collect(), move |id: &'static str| {
            store::change(|s| s.start_page = id.into());
            me.upgrade().iter().for_each(|p| p.show());
        });
    });
    let me = Rc::downgrade(&page);
    speed_button.connect_clicked(move |b| {
        let now = store::settings().every;
        let me = me.clone();
        menu::show(b, 0.0, f64::from(b.height()), speeds().into_iter().map(|(name, ms)| Item::new(name, ms).checked(ms == now).into()).collect(), move |ms: u64| {
            store::change(|s| s.every = ms);
            me.upgrade().iter().for_each(|p| p.show());
        });
    });
    page.show();
    let me = Rc::downgrade(&page);
    store::on_change(move |_| me.upgrade().iter().for_each(|p| p.show()));
    // Another page may have changed some of them.
    let me = Rc::downgrade(&page);
    page.root.connect_map(move |_| {
        if let Some(p) = me.upgrade() {
            p.show();
            p.look();
        }
    });
    page
}
impl Page {
    /// What is kept now.
    fn show(&self) {
        let set = store::settings();
        self.showing.set(true);
        self.turns.iter().for_each(|(s, get)| s.set_active(get(&set)));
        self.showing.set(false);
        self.start.set_text(starts().iter().find(|(_, id)| *id == set.start_page).unwrap_or(&starts()[0]).0);
        self.speed.set_text(speeds().iter().min_by_key(|(_, ms)| ms.abs_diff(set.every)).map_or("", |s| s.0));
    }
    /// Whether it starts with the session is not ours to keep: somebody may have changed it elsewhere.
    fn look(self: &Rc<Self>) {
        let me = Rc::downgrade(self);
        task::spawn(async move {
            let on = task::background(startup::own).await.unwrap_or(false);
            if let Some(p) = me.upgrade() {
                p.showing.set(true);
                p.own.set_active(on);
                p.showing.set(false);
            }
        });
    }
}

/// It goes straight to the tray then. Without the icon it would end as soon as it has started.
fn starts_with_session(s: &mut Settings, on: bool) {
    s.tray |= on;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_starts_with_the_session_has_its_icon() {
        for (was, on, tray) in [(false, true, true), (true, true, true), (true, false, true), (false, false, false)] {
            let mut s = Settings { tray: was, ..Default::default() };
            starts_with_session(&mut s, on);
            assert_eq!(s.tray, tray, "{was} {on}");
        }
    }

    #[test]
    fn each_switch_turns_its_own_setting() {
        let all: Vec<Turn> = [window(), processes(), graphs()].into_iter().flatten().collect();
        for t in &all {
            let mut s = Settings::default();
            let was = (t.get)(&s);
            (t.set)(&mut s, !was);
            assert_eq!((t.get)(&s), !was);
            assert_ne!(s, Settings::default());
            (t.set)(&mut s, was);
            assert_eq!(s, Settings::default(), "{}: nothing else", t.words.0);
        }
    }
    #[test]
    fn what_is_kept_by_default_has_a_name() {
        let s = Settings::default();
        assert!(speeds().iter().any(|x| x.1 == s.every) && starts().iter().any(|x| x.1 == s.start_page) && starts().iter().any(|x| x.1 == s.last_page));
    }
}
