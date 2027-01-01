//! Pages, columns and rows, made of the data. Knows no widgets, so that all of it can be tested.
use crate::data::Snapshot;
use crate::store::{Minute, Past, Rule};
use crate::suspect::Reason;
use crate::sys::{services::Service, startup::Item, users::Session};
use smooth_kit::{fmt, t, tf};
use std::collections::HashMap;
use std::sync::Arc;

mod build;
pub mod order;
mod rows;
mod search;
pub mod typeahead;

pub use build::{build_rows, BuildCtx};
pub(crate) use build::{core_text, service_key};
pub(crate) use rows::LOW;
pub use rows::{held_up_by, keep_order, rank_name, severity, severity_word, skip_header, state_name, still_there, tree};
pub use search::find_marks;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Page {
    #[default]
    Processes,
    Performance,
    History,
    Startup,
    Users,
    Details,
    Services,
    Rules,
    Boost,
    Settings,
    /// The other view of the history, which has no place of its own on the left.
    Minutes,
}
/// The pages from top to bottom: what they are called on the command line and in the settings, and their icon.
pub const PAGES: [(Page, &str, &str); 10] = [
    (Page::Processes, "processes", "pulse_square"),
    (Page::Performance, "performance", "data_area"),
    (Page::History, "history", "history"),
    (Page::Startup, "startup", "top_speed"),
    (Page::Users, "users", "person"),
    (Page::Details, "details", "text_bullet_list"),
    (Page::Services, "services", "settings_cog_multiple"),
    (Page::Rules, "rules", "warning"),
    (Page::Boost, "boost", "rocket"),
    (Page::Settings, "settings", "settings"),
];
impl Page {
    pub fn id(self) -> &'static str {
        PAGES.iter().find(|p| p.0 == self).map_or("minutes", |p| p.1)
    }
    /// Where it is on the left.
    pub fn listed(self) -> Page {
        if self == Page::Minutes {
            Page::History
        } else {
            self
        }
    }
    pub fn parse(s: &str) -> Option<Page> {
        let s = s.trim_start_matches('-').to_lowercase();
        PAGES.iter().find(|p| p.1 == s).map(|p| p.0)
    }
    pub fn title(self) -> &'static str {
        match self {
            Page::Processes => {
                t!("Процессы", "Processes", ar: "العمليات", ja: "プロセス", pt: "Processos", zh: "进程", es: "Procesos", de: "Prozesse", fr: "Processus", tr: "İşlemler", tw: "處理程序", uk: "Процеси", pl: "Procesy")
            }
            Page::Performance => {
                t!("Производительность", "Performance", ar: "الأداء", ja: "パフォーマンス", pt: "Desempenho", zh: "性能", es: "Rendimiento", de: "Leistung", fr: "Performances", tr: "Performans", tw: "效能", uk: "Продуктивність", pl: "Wydajność")
            }
            Page::History | Page::Minutes => {
                t!("Журнал приложений", "App history", ar: "محفوظات التطبيق", ja: "アプリの履歴", pt: "Histórico de apps", zh: "应用历史记录", es: "Historial de aplicaciones", de: "App-Verlauf", fr: "Historique des applications", tr: "Uygulama geçmişi", tw: "應用程式歷程記錄", uk: "Журнал програм", pl: "Historia aplikacji")
            }
            Page::Startup => {
                t!("Автозагрузка", "Startup", ar: "بدء التشغيل", ja: "スタートアップ", pt: "Inicialização", zh: "启动项", es: "Inicio", de: "Autostart", fr: "Démarrage", tr: "Başlangıç", tw: "開機啟動", uk: "Автозавантаження", pl: "Autostart")
            }
            Page::Users => {
                t!("Пользователи", "Users", ar: "المستخدمون", ja: "ユーザー", pt: "Usuários", zh: "用户", es: "Usuarios", de: "Benutzer", fr: "Utilisateurs", tr: "Kullanıcılar", tw: "使用者", uk: "Користувачі", pl: "Użytkownicy")
            }
            Page::Details => {
                t!("Подробности", "Details", ar: "التفاصيل", ja: "詳細", pt: "Detalhes", zh: "详细信息", es: "Detalles", fr: "Détails", tr: "Ayrıntılar", tw: "詳細資料", uk: "Подробиці", de: "Details", pl: "Szczegóły")
            }
            Page::Services => {
                t!("Службы", "Services", ar: "الخدمات", ja: "サービス", pt: "Serviços", zh: "服务", es: "Servicios", de: "Dienste", tr: "Hizmetler", tw: "服務", uk: "Служби", pl: "Usługi")
            }
            Page::Rules => {
                t!("Правила", "Rules", ar: "القواعد", ja: "ルール", pt: "Regras", zh: "规则", es: "Reglas", de: "Regeln", fr: "Règles", tr: "Kurallar", tw: "規則", uk: "Правила", pl: "Reguły")
            }
            Page::Boost => {
                t!("Ускорение", "Boost", ja: "高速化", pt: "Acelerar", zh: "加速", es: "Acelerar", de: "Beschleunigen", fr: "Accélérer", tr: "Hızlandır", tw: "加速", uk: "Прискорення", pl: "Przyspieszenie")
            }
            Page::Settings => {
                t!("Параметры", "Settings", ar: "الإعدادات", ja: "設定", pt: "Configurações", zh: "设置", es: "Configuración", de: "Einstellungen", fr: "Paramètres", tr: "Ayarlar", tw: "設定", uk: "Параметри", pl: "Ustawienia")
            }
        }
    }
    pub fn has_table(self) -> bool {
        !matches!(self, Page::Performance | Page::Boost | Page::Settings)
    }
    /// The page after this one (or before it), round and round.
    pub fn next(self, back: bool) -> Page {
        let (n, i) = (PAGES.len(), PAGES.iter().position(|p| p.0 == self.listed()).unwrap_or(0));
        PAGES[(i + if back { n - 1 } else { 1 }) % n].0
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Align {
    Left,
    Right,
}
/// Columns with a sum in the head and heat in the cells.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Metric {
    Cpu,
    Mem,
    Disk,
    Net,
    Gpu,
}
#[derive(Clone, Copy, Debug)]
pub struct Col {
    pub title: &'static str,
    /// 0 is all the room that is left.
    pub w: f32,
    pub align: Align,
    pub metric: Option<Metric>,
    /// Shown until somebody hides it.
    pub shown: bool,
}
const fn col(title: &'static str, w: f32, align: Align) -> Col {
    Col { title, w, align, metric: None, shown: true }
}
const fn more(title: &'static str, w: f32, align: Align) -> Col {
    Col { title, w, align, metric: None, shown: false }
}
const fn sum(title: &'static str, w: f32, m: Metric) -> Col {
    Col { title, w, align: Align::Right, metric: Some(m), shown: true }
}

pub fn columns(p: Page) -> Vec<Col> {
    use Align::*;
    use Metric::*;
    let parent = t!("Родительский PID", "Parent PID", de: "Übergeordnete PID", es: "PID principal", fr: "PID parent", pl: "PID nadrzędny", pt: "PID pai", it: "PID padre", uk: "Батьківський PID", ja: "親 PID", zh: "父 PID");
    let threads = t!("Потоки", "Threads", ja: "スレッド", pt: "Threads", zh: "线程", es: "Subprocesos", de: "Threads", tr: "İş parçacıkları", tw: "執行緒", uk: "Потоки", pl: "Wątki");
    let priority = t!("Приоритет", "Priority", ar: "الأولوية", ja: "優先度", pt: "Prioridade", zh: "优先级", es: "Prioridad", de: "Priorität", fr: "Priorité", tr: "Öncelik", tw: "優先順序", uk: "Пріоритет", pl: "Priorytet");
    let service = t!("Служба", "Service", de: "Dienst", es: "Servicio", fr: "Service", pl: "Usługa", pt: "Serviço", it: "Servizio", uk: "Служба", ja: "サービス", zh: "服务");
    match p {
        Page::Processes => vec![
            col(t!("Имя", "Name", ar: "الاسم", ja: "名前", pt: "Nome", zh: "名称", es: "Nombre", fr: "Nom", tr: "Ad", tw: "名稱", ko: "이름", uk: "Ім'я", de: "Name", pl: "Nazwa"), 270.0, Left),
            col(t!("Состояние", "Status", ar: "الحالة", ja: "状態", pt: "Status", zh: "状态", es: "Estado", fr: "État", tr: "Durum", tw: "狀態", uk: "Стан", de: "Status", pl: "Stan"), 104.0, Left),
            sum(t!("ЦП", "CPU", ar: "CPU", ja: "CPU", pt: "CPU", zh: "CPU", es: "CPU", fr: "Processeur", tw: "CPU", uk: "ЦП", de: "CPU", pl: "Procesor"), 84.0, Cpu),
            sum(
                t!("Память", "Memory", ar: "الذاكرة", ja: "メモリ", pt: "Memória", zh: "内存", es: "Memoria", de: "Arbeitsspeicher", fr: "Mémoire", tr: "Bellek", tw: "記憶體", uk: "Пам'ять", pl: "Pamięć"),
                92.0,
                Mem,
            ),
            sum(t!("Диск", "Disk", ar: "القرص", ja: "ディスク", pt: "Disco", zh: "磁盘", es: "Disco", de: "Datenträger", fr: "Disque", tw: "磁碟", uk: "Диск", pl: "Dysk"), 84.0, Disk),
            // The head holds a speed, no percent.
            sum(
                t!("Сеть", "Network", ar: "الشبكة", ja: "ネットワーク", pt: "Rede", zh: "网络", es: "Red", de: "Netzwerk", fr: "Réseau", tr: "Ağ", tw: "網路", ko: "네트워크", uk: "Мережа", pl: "Sieć"),
                108.0,
                Net,
            ),
            sum("GPU", 76.0, Gpu),
            col(
                t!("Подозрительное", "Suspicious", ar: "مشبوه", ja: "不審", pt: "Suspeito", zh: "可疑", es: "Sospechoso", de: "Verdächtig", fr: "Suspect", tr: "Şüpheli", tw: "可疑", uk: "Підозріле", pl: "Podejrzane"),
                120.0,
                Left,
            ),
            more("PID", 70.0, Right),
            more(
                t!("Пользователь", "User", ar: "المستخدم", ja: "ユーザー", pt: "Usuário", zh: "用户", es: "Usuario", de: "Benutzer", fr: "Utilisateur", tr: "Kullanıcı", tw: "使用者", uk: "Користувач", pl: "Użytkownik"),
                110.0,
                Left,
            ),
            more(service, 180.0, Left),
            more(
                t!("Командная строка", "Command line", ar: "سطر الأوامر", ja: "コマンド ライン", pt: "Linha de comando", zh: "命令行", es: "Línea de comandos", de: "Befehlszeile", fr: "Ligne de commande", tr: "Komut satırı", tw: "命令列", uk: "Командний рядок", pl: "Wiersz polecenia"),
                420.0,
                Left,
            ),
        ],
        Page::Users => vec![
            col(
                t!("Пользователь", "User", ar: "المستخدم", ja: "ユーザー", pt: "Usuário", zh: "用户", es: "Usuario", de: "Benutzer", fr: "Utilisateur", tr: "Kullanıcı", tw: "使用者", uk: "Користувач", pl: "Użytkownik"),
                270.0,
                Left,
            ),
            col(t!("Состояние", "Status", ar: "الحالة", ja: "状態", pt: "Status", zh: "状态", es: "Estado", fr: "État", tr: "Durum", tw: "狀態", uk: "Стан", de: "Status", pl: "Stan"), 150.0, Left),
            col(
                t!("Процессы", "Processes", ar: "العمليات", ja: "プロセス", pt: "Processos", zh: "进程", es: "Procesos", de: "Prozesse", fr: "Processus", tr: "İşlemler", tw: "處理程序", uk: "Процеси", pl: "Procesy"),
                90.0,
                Right,
            ),
            sum(t!("ЦП", "CPU", ar: "CPU", ja: "CPU", pt: "CPU", zh: "CPU", es: "CPU", fr: "Processeur", tw: "CPU", uk: "ЦП", de: "CPU", pl: "Procesor"), 84.0, Cpu),
            sum(
                t!("Память", "Memory", ar: "الذاكرة", ja: "メモリ", pt: "Memória", zh: "内存", es: "Memoria", de: "Arbeitsspeicher", fr: "Mémoire", tr: "Bellek", tw: "記憶體", uk: "Пам'ять", pl: "Pamięć"),
                92.0,
                Mem,
            ),
            sum(t!("Диск", "Disk", ar: "القرص", ja: "ディスク", pt: "Disco", zh: "磁盘", es: "Disco", de: "Datenträger", fr: "Disque", tw: "磁碟", uk: "Диск", pl: "Dysk"), 84.0, Disk),
            sum(
                t!("Сеть", "Network", ar: "الشبكة", ja: "ネットワーク", pt: "Rede", zh: "网络", es: "Red", de: "Netzwerk", fr: "Réseau", tr: "Ağ", tw: "網路", ko: "네트워크", uk: "Мережа", pl: "Sieć"),
                108.0,
                Net,
            ),
            sum("GPU", 76.0, Gpu),
        ],
        Page::Details => vec![
            col(t!("Имя", "Name", ar: "الاسم", ja: "名前", pt: "Nome", zh: "名称", es: "Nombre", fr: "Nom", tr: "Ad", tw: "名稱", ko: "이름", uk: "Ім'я", de: "Name", pl: "Nazwa"), 200.0, Left),
            col("PID", 74.0, Right),
            col(t!("Состояние", "Status", ar: "الحالة", ja: "状態", pt: "Status", zh: "状态", es: "Estado", fr: "État", tr: "Durum", tw: "狀態", uk: "Стан", de: "Status", pl: "Stan"), 110.0, Left),
            col(
                t!("Пользователь", "User", ar: "المستخدم", ja: "ユーザー", pt: "Usuário", zh: "用户", es: "Usuario", de: "Benutzer", fr: "Utilisateur", tr: "Kullanıcı", tw: "使用者", uk: "Користувач", pl: "Użytkownik"),
                100.0,
                Left,
            ),
            col(t!("ЦП", "CPU", ar: "CPU", ja: "CPU", pt: "CPU", zh: "CPU", es: "CPU", fr: "Processeur", tw: "CPU", uk: "ЦП", de: "CPU", pl: "Procesor"), 70.0, Right),
            col(
                t!("Память", "Memory", ar: "الذاكرة", ja: "メモリ", pt: "Memória", zh: "内存", es: "Memoria", de: "Arbeitsspeicher", fr: "Mémoire", tr: "Bellek", tw: "記憶體", uk: "Пам'ять", pl: "Pamięć"),
                92.0,
                Right,
            ),
            col(
                t!("Выделено", "Commit size", ar: "حجم التثبيت", ja: "コミット サイズ", pt: "Tamanho da confirmação", zh: "提交大小", es: "Tamaño de confirmación", fr: "Taille de validation", tw: "認可大小", uk: "Виділено", de: "Zugesicherter Speicher", pl: "Zadeklarowana"),
                110.0,
                Right,
            ),
            col(t!("Диск", "Disk", ar: "القرص", ja: "ディスク", pt: "Disco", zh: "磁盘", es: "Disco", de: "Datenträger", fr: "Disque", tw: "磁碟", uk: "Диск", pl: "Dysk"), 92.0, Right),
            col(priority, 110.0, Left),
            col(threads, 74.0, Right),
            col(
                t!("Командная строка", "Command line", ar: "سطر الأوامر", ja: "コマンド ライン", pt: "Linha de comando", zh: "命令行", es: "Línea de comandos", de: "Befehlszeile", fr: "Ligne de commande", tr: "Komut satırı", tw: "命令列", uk: "Командний рядок", pl: "Wiersz polecenia"),
                0.0,
                Left,
            ),
            more(parent, 90.0, Right),
            more(
                t!("ЦП, среднее", "CPU, average", de: "CPU, Mittel", es: "CPU, media", fr: "CPU, moyenne", pl: "CPU, średnio", pt: "CPU, média", it: "CPU, media", uk: "ЦП, середнє", ja: "CPU 平均", zh: "CPU 平均"),
                100.0,
                Right,
            ),
            more(
                t!("Сеть", "Network", ar: "الشبكة", ja: "ネットワーク", pt: "Rede", zh: "网络", es: "Red", de: "Netzwerk", fr: "Réseau", tr: "Ağ", tw: "網路", ko: "네트워크", uk: "Мережа", pl: "Sieć"),
                92.0,
                Right,
            ),
            more("GPU", 64.0, Right),
            more(t!("Запущен", "Started", de: "Gestartet", es: "Iniciado", fr: "Démarré", pl: "Uruchomiono", pt: "Iniciado", it: "Avviato", uk: "Запущено", ja: "開始", zh: "启动时间"), 140.0, Left),
            more(service, 180.0, Left),
            more(
                t!("Контейнер", "Container", de: "Container", es: "Contenedor", fr: "Conteneur", pl: "Kontener", pt: "Contêiner", it: "Contenitore", uk: "Контейнер", ja: "コンテナー", zh: "容器"),
                90.0,
                Left,
            ),
            more(t!("Файл", "File", de: "Datei", es: "Archivo", fr: "Fichier", pl: "Plik", pt: "Arquivo", it: "File", uk: "Файл", ja: "ファイル", zh: "文件"), 300.0, Left),
        ],
        Page::Services => vec![
            col(t!("Имя", "Name", ar: "الاسم", ja: "名前", pt: "Nome", zh: "名称", es: "Nombre", fr: "Nom", tr: "Ad", tw: "名稱", ko: "이름", uk: "Ім'я", de: "Name", pl: "Nazwa"), 250.0, Left),
            col("PID", 74.0, Right),
            col(
                t!("Описание", "Description", ar: "الوصف", ja: "説明", pt: "Descrição", zh: "描述", es: "Descripción", de: "Beschreibung", tr: "Açıklama", tw: "描述", uk: "Опис", pl: "Opis"),
                340.0,
                Left,
            ),
            col(t!("Состояние", "Status", ar: "الحالة", ja: "状態", pt: "Status", zh: "状态", es: "Estado", fr: "État", tr: "Durum", tw: "狀態", uk: "Стан", de: "Status", pl: "Stan"), 110.0, Left),
            col(
                t!("Автозагрузка", "Startup", ar: "بدء التشغيل", ja: "スタートアップ", pt: "Inicialização", zh: "启动项", es: "Inicio", de: "Autostart", fr: "Démarrage", tr: "Başlangıç", tw: "開機啟動", uk: "Автозавантаження", pl: "Autostart"),
                120.0,
                Left,
            ),
            col(
                t!("Память", "Memory", ar: "الذاكرة", ja: "メモリ", pt: "Memória", zh: "内存", es: "Memoria", de: "Arbeitsspeicher", fr: "Mémoire", tr: "Bellek", tw: "記憶體", uk: "Пам'ять", pl: "Pamięć"),
                92.0,
                Right,
            ),
            col(t!("Для кого", "For", de: "Für", es: "Para", fr: "Pour", pl: "Dla", pt: "Para", it: "Per", uk: "Для кого", ja: "対象", zh: "范围"), 110.0, Left),
        ],
        Page::Startup => vec![
            col(t!("Имя", "Name", ar: "الاسم", ja: "名前", pt: "Nome", zh: "名称", es: "Nombre", fr: "Nom", tr: "Ad", tw: "名稱", ko: "이름", uk: "Ім'я", de: "Name", pl: "Nazwa"), 240.0, Left),
            col(
                t!("Издатель", "Publisher", ar: "الناشر", ja: "発行元", pt: "Editor", zh: "发布者", es: "Editor", de: "Herausgeber", fr: "Éditeur", tr: "Yayıncı", tw: "發行者", uk: "Видавець", pl: "Wydawca"),
                180.0,
                Left,
            ),
            col(t!("Состояние", "Status", ar: "الحالة", ja: "状態", pt: "Status", zh: "状态", es: "Estado", fr: "État", tr: "Durum", tw: "狀態", uk: "Стан", de: "Status", pl: "Stan"), 100.0, Left),
            col(
                t!("Замедляет загрузку", "Slows boot by", ar: "يبطئ الإقلاع بمقدار", ja: "起動を遅らせる時間", pt: "Atrasa a inicialização em", zh: "拖慢启动", es: "Retrasa el arranque", de: "Verlangsamt den Start um", fr: "Ralentit le démarrage de", tr: "Açılış gecikmesi", tw: "拖慢開機", uk: "Сповільнює завантаження на", pl: "Spowalnia start o"),
                130.0,
                Right,
            ),
            col(
                t!("Команда", "Command", ar: "الأمر", ja: "コマンド", pt: "Comando", zh: "命令", es: "Comando", de: "Befehl", fr: "Commande", tr: "Komut", tw: "命令", uk: "Команда", pl: "Polecenie"),
                0.0,
                Left,
            ),
        ],
        Page::History => vec![
            col(t!("Имя", "Name", ar: "الاسم", ja: "名前", pt: "Nome", zh: "名称", es: "Nombre", fr: "Nom", tr: "Ad", tw: "名稱", ko: "이름", uk: "Ім'я", de: "Name", pl: "Nazwa"), 300.0, Left),
            col(
                t!("Время ЦП", "CPU time", de: "CPU-Zeit", es: "Tiempo de CPU", fr: "Temps processeur", pl: "Czas CPU", pt: "Tempo de CPU", it: "Tempo CPU", uk: "Час ЦП", ja: "CPU 時間", zh: "CPU 时间"),
                120.0,
                Right,
            ),
            col(
                t!("Память, максимум", "Most memory", de: "Speicher, Spitze", es: "Memoria, máximo", fr: "Mémoire, maximum", pl: "Pamięć, szczyt", pt: "Memória, pico", it: "Memoria, massimo", uk: "Пам’ять, максимум", ja: "最大メモリ", zh: "内存峰值"),
                130.0,
                Right,
            ),
            col(t!("Диск", "Disk", ar: "القرص", ja: "ディスク", pt: "Disco", zh: "磁盘", es: "Disco", de: "Datenträger", fr: "Disque", tw: "磁碟", uk: "Диск", pl: "Dysk"), 120.0, Right),
            col(
                t!("Сеть", "Network", ar: "الشبكة", ja: "ネットワーク", pt: "Rede", zh: "网络", es: "Red", de: "Netzwerk", fr: "Réseau", tr: "Ağ", tw: "網路", ko: "네트워크", uk: "Мережа", pl: "Sieć"),
                120.0,
                Right,
            ),
        ],
        Page::Minutes => vec![
            col(t!("Время", "Time", de: "Zeit", es: "Hora", fr: "Heure", pl: "Czas", pt: "Hora", it: "Ora", uk: "Час", ja: "時刻", zh: "时间"), 170.0, Left),
            col(t!("ЦП", "CPU", ar: "CPU", ja: "CPU", pt: "CPU", zh: "CPU", es: "CPU", fr: "Processeur", tw: "CPU", uk: "ЦП", de: "CPU", pl: "Procesor"), 90.0, Right),
            col(
                t!("Память", "Memory", ar: "الذاكرة", ja: "メモリ", pt: "Memória", zh: "内存", es: "Memoria", de: "Arbeitsspeicher", fr: "Mémoire", tr: "Bellek", tw: "記憶體", uk: "Пам'ять", pl: "Pamięć"),
                90.0,
                Right,
            ),
            col(t!("Диск", "Disk", ar: "القرص", ja: "ディスク", pt: "Disco", zh: "磁盘", es: "Disco", de: "Datenträger", fr: "Disque", tw: "磁碟", uk: "Диск", pl: "Dysk"), 120.0, Right),
            col(
                t!("Сеть", "Network", ar: "الشبكة", ja: "ネットワーク", pt: "Rede", zh: "网络", es: "Red", de: "Netzwerk", fr: "Réseau", tr: "Ağ", tw: "網路", ko: "네트워크", uk: "Мережа", pl: "Sieć"),
                120.0,
                Right,
            ),
            col(
                t!("Больше всех занимало процессор", "Busiest program", de: "Aktivstes Programm", es: "Programa más activo", fr: "Programme le plus actif", pl: "Najbardziej aktywny program", pt: "Programa mais ativo", it: "Programma più attivo", uk: "Найактивніша програма", ja: "最も CPU を使ったプログラム", zh: "最繁忙的程序"),
                0.0,
                Left,
            ),
        ],
        Page::Rules => vec![
            col(
                t!("Процесс", "Process", ar: "العملية", ja: "プロセス", pt: "Processo", zh: "进程", es: "Proceso", de: "Prozess", fr: "Processus", tr: "İşlem", tw: "處理程序", uk: "Процес", pl: "Proces"),
                220.0,
                Left,
            ),
            col(t!("Условие", "Condition", ar: "الشرط", ja: "条件", pt: "Condição", zh: "条件", es: "Condición", de: "Bedingung", tr: "Koşul", tw: "條件", uk: "Умова", pl: "Warunek"), 280.0, Left),
            col(t!("Действие", "Action", ar: "الإجراء", ja: "操作", pt: "Ação", zh: "操作", es: "Acción", de: "Aktion", tr: "Eylem", tw: "動作", uk: "Дія", pl: "Akcja"), 260.0, Left),
            col(
                t!("Сработало, раз", "Times triggered", ar: "مرات التفعيل", ja: "発動回数", pt: "Vezes acionada", zh: "触发次数", es: "Veces activada", de: "Ausgelöst (Anzahl)", fr: "Nombre de déclenchements", tr: "Tetiklenme sayısı", tw: "觸發次數", uk: "Спрацювало, разів", pl: "Liczba wyzwoleń"),
                130.0,
                Right,
            ),
        ],
        _ => vec![],
    }
}
/// The columns as they are until somebody changes them.
pub fn usual(p: Page) -> order::Order {
    columns(p).iter().enumerate().map(|(i, c)| (i, c.shown)).collect()
}
/// The column, and whether the largest is on top.
pub fn default_sort(p: Page) -> (usize, bool) {
    match p {
        Page::Processes => (2, true),
        Page::Users => (3, true),
        Page::Details => (4, true),
        Page::History => (1, true),
        Page::Minutes => (0, true),
        _ => (0, false),
    }
}

/// What the rows are made of.
#[derive(Clone, Default)]
pub struct Data {
    pub snap: Arc<Snapshot>,
    pub reasons: HashMap<u32, Vec<Reason>>,
    /// `None`: not read yet.
    pub services: Option<Vec<Service>>,
    pub startup: Option<Vec<Item>>,
    pub history: Option<Vec<Past>>,
    /// Each with its time in words: to find those takes longer than all the rest, so it is not done for each row again.
    pub minutes: Option<Vec<(String, Minute)>>,
    pub sessions: Vec<Session>,
    pub rules: Vec<Rule>,
    pub show: Show,
}
/// What the settings say about the rows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Show {
    /// Apps and background processes apart.
    pub sections: bool,
    pub kernel: bool,
    pub suspicious: bool,
    pub net_bytes: bool,
}
impl Default for Show {
    fn default() -> Show {
        Show { sections: true, kernel: false, suspicious: true, net_bytes: false }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub key: String,
    pub depth: u8,
    pub expandable: bool,
    pub expanded: bool,
    /// Of the theme, or a path. Empty: the one for programs.
    pub icon: Option<String>,
    pub cells: Vec<String>,
    /// Value and scale, for the columns with heat.
    pub heat: Vec<Option<(f32, f32)>>,
    /// Numbers to sort by; what is NaN goes by its text.
    pub sortv: Vec<f64>,
    /// How suspicious: 0 to 3.
    pub sev: u8,
    pub tip: String,
    pub pids: Vec<u32>,
    /// Of a section: no row to choose, and only the first cell is shown.
    pub header: bool,
}

pub fn fmt_cpu(v: f32) -> String {
    if v < 0.05 {
        "0%".into()
    } else {
        format!("{}%", fmt::number(v.into(), 1))
    }
}
pub fn fmt_gpu(v: Option<f32>) -> String {
    format!("{:.0}%", v.unwrap_or(0.0))
}
pub fn thousands(n: u64) -> String {
    let s = n.to_string();
    let gap = if smooth_kit::lang::comma() { '\u{a0}' } else { ',' };
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(gap);
        }
        out.push(c);
    }
    out
}
pub fn fmt_mem(b: u64) -> String {
    let mb = b as f64 / 1_048_576.0;
    let n = if mb >= 1000.0 { thousands(mb as u64) } else { fmt::number(mb, if mb >= 100.0 { 0 } else { 1 }) };
    tf!("{} МБ", "{} MB", ar: "{} MB", ja: "{} MB", pt: "{} MB", zh: "{} MB", es: "{} MB", fr: "{} Mo", tw: "{} MB", uk: "{} МБ", de: "{} MB", pl: "{} MB", n)
}
pub fn fmt_disk(bps: Option<f64>) -> String {
    let Some(bps) = bps else { return "—".into() };
    let mb = bps / 1_048_576.0;
    if mb < 0.05 {
        t!("0 МБ/с", "0 MB/s", ar: "0 MB/s", ja: "0 MB/秒", pt: "0 MB/s", zh: "0 MB/s", es: "0 MB/s", fr: "0 Mo/s", tr: "0 MB/sn", tw: "0 MB/s", uk: "0 МБ/с", de: "0 MB/s", pl: "0 MB/s").into()
    } else {
        tf!("{} МБ/с", "{} MB/s", ar: "{} MB/s", ja: "{} MB/秒", pt: "{} MB/s", zh: "{} MB/s", es: "{} MB/s", fr: "{} Mo/s", tr: "{} MB/sn", tw: "{} MB/s", uk: "{} МБ/с", de: "{} MB/s", pl: "{} MB/s", fmt::number(mb, 1))
    }
}
pub fn fmt_net(bps: Option<f64>, bytes: bool) -> String {
    let Some(v) = bps else { return "—".into() };
    if bytes {
        return fmt_disk(Some(v));
    }
    let mbit = v * 8.0 / 1e6;
    if mbit < 0.05 {
        t!("0 Мбит/с", "0 Mbps", ar: "0 Mbps", ja: "0 Mbps", pt: "0 Mbps", zh: "0 Mbps", es: "0 Mbps", de: "0 Mbit/s", fr: "0 Mbit/s", tw: "0 Mbps", uk: "0 Мбіт/с", pl: "0 Mb/s").into()
    } else {
        tf!("{} Мбит/с", "{} Mbps", ar: "{} Mbps", ja: "{} Mbps", pt: "{} Mbps", zh: "{} Mbps", es: "{} Mbps", de: "{} Mbit/s", fr: "{} Mbit/s", tw: "{} Mbps", uk: "{} Мбіт/с", pl: "{} Mb/s", fmt::number(mbit, if mbit < 100.0 { 1 } else { 0 }))
    }
}
/// Seconds of the processor: `0:00:07`.
pub fn fmt_cpu_time(secs: f64) -> String {
    let s = secs as u64;
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

/// What the head says about a column: the text, and a percentage for its heat.
pub fn total(s: &Snapshot, m: Metric, net_bytes: bool) -> (String, f32) {
    let pct = |v: f32| (format!("{v:.0}%"), v);
    match m {
        Metric::Cpu => pct(s.cpu.load),
        Metric::Mem => pct(if s.mem.total > 0 { s.mem.used as f32 * 100.0 / s.mem.total as f32 } else { 0.0 }),
        Metric::Disk => pct(s.disks.iter().map(|d| d.active).fold(0.0, f32::max)),
        Metric::Gpu => pct(s.gpus.iter().filter(|g| !g.npu).map(|g| g.load).fold(0.0, f32::max)),
        Metric::Net => {
            // What goes through a VPN goes through a real card as well.
            let real = || s.nics.iter().filter(|n| n.kind != "VPN");
            let all: f64 = real().map(|n| n.down + n.up).sum();
            let busy = real().filter(|n| n.speed > 0).map(|n| (n.down.max(n.up) * 800.0 / n.speed as f64) as f32).fold(0.0, f32::max);
            (fmt_net(Some(all), net_bytes), busy.min(100.0))
        }
    }
}

/// What stands where rows would be.
pub fn empty_text(read: bool, search: &str) -> &'static str {
    if !read {
        t!("Загрузка…", "Loading…", ja: "読み込み中…", pt: "Carregando…", zh: "加载中…", cs: "Načítání…", es: "Cargando…", de: "Wird geladen…", fr: "Chargement…", tr: "Yükleniyor…", tw: "載入中…", ko: "불러오는 중…", uk: "Завантаження…", ar: "جارٍ التحميل…", pl: "Ładowanie…")
    } else if !search.trim().is_empty() {
        t!("Ничего не найдено", "Nothing found", ja: "見つかりません", pt: "Nada encontrado", zh: "未找到任何内容", es: "No se encontró nada", de: "Nichts gefunden", fr: "Aucun résultat", tr: "Bir şey bulunamadı", tw: "找不到任何項目", ko: "검색 결과가 없습니다", uk: "Нічого не знайдено", ar: "لم يتم العثور على شيء", pl: "Nic nie znaleziono")
    } else {
        t!("Нет данных", "No data", ar: "لا توجد بيانات", ja: "データなし", pt: "Sem dados", zh: "无数据", es: "Sin datos", de: "Keine Daten", fr: "Aucune donnée", tr: "Veri yok", tw: "無資料", uk: "Немає даних", pl: "Brak danych")
    }
}

#[cfg(test)]
mod tests;
