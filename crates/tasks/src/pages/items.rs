//! The devices of the page Performance and what is shown of each, made of a reading. Knows no widgets.
use super::graph::{round_max, Spec};
use crate::data::{Cpu, Disk, Gpu, Mem, Nic, Series, Snapshot, CAP};
use crate::store::Settings;
use smooth_kit::fmt::number;
use smooth_kit::theme::{rgb, Color};
use smooth_kit::{t, tf};
use std::collections::HashMap;

/// A device by what it is called, so that it stays the chosen one when others come and go.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Kind {
    #[default]
    Cpu,
    Mem,
    Disk(String),
    Nic(String),
    Gpu(String),
}
/// How the graphs of a device stand.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Form {
    #[default]
    Single,
    /// Two, one above the other.
    Stack,
    /// Two side by side in each row.
    Grid,
    /// One for each thread under one label.
    Tiles,
}
pub type Pairs = Vec<(String, String)>;
#[derive(Clone, Debug, Default)]
pub struct Item<'a> {
    pub kind: Kind,
    pub title: String,
    pub line1: String,
    pub line2: String,
    pub graphs: Vec<Spec<'a>>,
    pub form: Form,
    /// What the small graph on the left shows, when that is not the first one.
    pub thumb: Option<Spec<'a>>,
    pub device: String,
    /// Large numbers, and the list of smaller ones.
    pub stats: Pairs,
    pub facts: Pairs,
    /// What memory is made of: the text above the bar, and the share and colour of each part.
    pub parts: Option<(String, Vec<(f32, Color)>)>,
    pub legend: Vec<(Color, &'static str)>,
}

const GB: f64 = 1_073_741_824.0;
const MB: f64 = 1_048_576.0;

pub fn series_color(i: usize, dark: bool) -> Color {
    // blue, indigo, green, orange, purple
    let c = rgb([0x0a84ff, 0x5e5ce6, 0x30d158, 0xff9f0a, 0xbf5af2][i.min(4)]);
    if dark {
        c
    } else {
        c.mix(Color::BLACK, 0.18)
    }
}
pub fn gb(b: u64) -> String {
    tf!("{} ГБ", "{} GB", ar: "{} GB", ja: "{} GB", pt: "{} GB", zh: "{} GB", es: "{} GB", de: "{} GB", fr: "{} Go", tw: "{} GB", uk: "{} ГБ", pl: "{} GB", number(b as f64 / GB, 1))
}
fn of(used: u64, all: u64) -> String {
    format!("{}/{}", number(used as f64 / GB, 1), gb(all))
}
fn mb_s(x: f64, places: usize) -> String {
    tf!("{} МБ/с", "{} MB/s", ar: "{} MB/s", ja: "{} MB/秒", pt: "{} MB/s", zh: "{} MB/s", es: "{} MB/s", fr: "{} Mo/s", tr: "{} MB/sn", tw: "{} MB/s", uk: "{} МБ/с", de: "{} MB/s", pl: "{} MB/s", number(x / MB, places))
}
fn ghz(mhz: u32) -> String {
    tf!("{} ГГц", "{} GHz", ja: "{} GHz", pt: "{} GHz", zh: "{} GHz", es: "{} GHz", de: "{} GHz", tw: "{} GHz", uk: "{} ГГц", pl: "{} GHz", number(f64::from(mhz) / 1000.0, 2))
}
fn cache(b: u64) -> String {
    if b >= 1 << 20 {
        tf!("{} МБ", "{} MB", ar: "{} MB", ja: "{} MB", pt: "{} MB", zh: "{} MB", es: "{} MB", fr: "{} Mo", tw: "{} MB", uk: "{} МБ", de: "{} MB", pl: "{} MB", number(b as f64 / MB, 1))
    } else {
        tf!("{} КБ", "{} KB", ja: "{} KB", pt: "{} KB", zh: "{} KB", es: "{} KB", fr: "{} Ko", tw: "{} KB", uk: "{} КБ", de: "{} KB", pl: "{} KB", b >> 10)
    }
}
fn degrees(t: f32) -> String {
    format!("{} °C", number(t.into(), 0))
}
fn watts(w: f32) -> String {
    tf!("{} Вт", "{} W", uk: "{} Вт", number(w.into(), 1))
}
fn percent(v: f32) -> String {
    format!("{v:.0}%")
}
fn dash(s: &str) -> String {
    if s.is_empty() {
        "—".into()
    } else {
        s.into()
    }
}
fn yes(on: bool) -> String {
    if on {
        t!("Да", "Yes", ja: "はい", pt: "Sim", zh: "是", es: "Sí", de: "Ja", fr: "Oui", tr: "Evet", tw: "是", uk: "Так", pl: "Tak")
    } else {
        t!("Нет", "No", ja: "いいえ", pt: "Não", zh: "否", es: "No", de: "Nein", fr: "Non", tr: "Hayır", tw: "否", uk: "Ні", pl: "Nie")
    }
    .into()
}
/// Days, hours, minutes and seconds.
pub fn uptime(secs: u64) -> String {
    format!("{}:{:02}:{:02}:{:02}", secs / 86400, secs / 3600 % 24, secs / 60 % 60, secs % 60)
}
/// A speed of a network from bytes in a second: Kbps below 1000, then Mbps, then Gbps, or the same in bytes.
pub fn rate(bytes: f64, in_bytes: bool) -> String {
    if in_bytes {
        return smooth_kit::fmt::rate(bytes);
    }
    let kbps = bytes * 8.0 / 1000.0;
    let (v, k) = if kbps >= 1e6 {
        (kbps / 1e6, 2)
    } else if kbps >= 1e3 {
        (kbps / 1e3, 1)
    } else {
        (kbps, 0)
    };
    let n = if k == 0 && v < 1.0 { "0".to_string() } else { number(v, usize::from(v < 100.0)) };
    match k {
        0 => tf!("{} Кбит/с", "{} Kbps", ar: "{} Kbps", ja: "{} Kbps", pt: "{} Kbps", zh: "{} Kbps", es: "{} Kbps", de: "{} Kbit/s", tw: "{} Kbps", uk: "{} Кбіт/с", pl: "{} Kb/s", n),
        1 => tf!("{} Мбит/с", "{} Mbps", ar: "{} Mbps", ja: "{} Mbps", pt: "{} Mbps", zh: "{} Mbps", es: "{} Mbps", de: "{} Mbit/s", fr: "{} Mbit/s", tw: "{} Mbps", uk: "{} Мбіт/с", pl: "{} Mb/s", n),
        _ => tf!("{} Гбит/с", "{} Gbps", ar: "{} Gbps", ja: "{} Gbps", pt: "{} Gbps", zh: "{} Gbps", es: "{} Gbps", de: "{} Gbit/s", fr: "{} Gbit/s", tw: "{} Gbps", uk: "{} Гбіт/с", pl: "{} Gb/s", n),
    }
}
/// The time a graph spans at this many milliseconds between two readings.
pub fn span(every: u64) -> String {
    let secs = CAP as u64 * if every == 0 { 1000 } else { every } / 1000;
    if secs >= 120 && secs.is_multiple_of(60) {
        tf!("{} минуты", "{} minutes", ar: "{} دقيقة", ja: "{} 分", pt: "{} minutos", zh: "{} 分钟", es: "{} minutos", de: "{} Minuten", fr: "{} minutes", tr: "{} dakika", tw: "{} 分鐘", uk: "{} хвилин", pl: "{} min", secs / 60)
    } else {
        tf!("{} секунд", "{} seconds", ar: "{} ثانية", ja: "{} 秒", pt: "{} segundos", zh: "{} 秒", es: "{} segundos", de: "{} Sekunden", fr: "{} secondes", tr: "{} saniye", tw: "{} 秒", uk: "{} секунд", pl: "{} s", secs)
    }
}
fn peak<'a>(all: impl IntoIterator<Item = &'a Series>) -> f32 {
    all.into_iter().flatten().copied().fold(0.0, f32::max)
}
fn one<'a>(label: &str, right: String, data: &'a Series, c: Color, top: f32) -> Spec<'a> {
    Spec { label: label.into(), right, lines: vec![(data, c)], top, ..Spec::default() }
}

/// The devices there are, in the order of the list.
pub fn kinds(s: &Snapshot, set: &Settings) -> Vec<Kind> {
    [Kind::Cpu, Kind::Mem]
        .into_iter()
        .chain(s.disks.iter().map(|d| Kind::Disk(d.id.clone())))
        .chain(s.nics.iter().map(|n| Kind::Nic(n.id.clone())))
        .chain(s.gpus.iter().filter(|g| !hidden(g, set)).map(|g| Kind::Gpu(g.id.clone())))
        .collect()
}
/// What a card is remembered by: its number can be another one after the next start.
pub fn place(g: &Gpu) -> &str {
    if g.location.is_empty() {
        &g.name
    } else {
        &g.location
    }
}
fn hidden(g: &Gpu, set: &Settings) -> bool {
    !g.npu && set.hidden_gpus.iter().any(|h| h == place(g))
}
/// All of them. Numbers and facts are made only for `full`: the list shows nothing of them.
pub fn items<'a>(s: &'a Snapshot, set: &Settings, dark: bool, full: &Kind) -> Vec<Item<'a>> {
    let col = |i| series_color(i, dark);
    let mut v = vec![cpu(&s.cpu, set, dark, *full == Kind::Cpu), memory(&s.mem, col(1), *full == Kind::Mem)];
    v.extend(s.disks.iter().enumerate().map(|(i, d)| disk(d, i, col(2), matches!(full, Kind::Disk(id) if *id == d.id))));
    // `Ethernet`, `Ethernet 2`
    let mut seen: HashMap<&str, usize> = HashMap::new();
    for n in &s.nics {
        let k = seen.entry(&n.kind).or_insert(0);
        *k += 1;
        let title = if *k > 1 { format!("{} {k}", n.kind) } else { n.kind.clone() };
        v.push(nic(n, title, set.net_bytes, col(3), matches!(full, Kind::Nic(id) if *id == n.id)));
    }
    let (mut gpus, mut npus) = (0, 0);
    for g in &s.gpus {
        let (name, k) = if g.npu { ("NPU", &mut npus) } else { ("GPU", &mut gpus) };
        // The others keep their numbers.
        if !hidden(g, set) {
            v.push(gpu(g, format!("{name} {k}"), col(4), matches!(full, Kind::Gpu(id) if *id == g.id)));
        }
        *k += 1;
    }
    v
}

/// The colour of a thread and the sign of its kind; a processor of one kind has none.
fn core_style(kind: Option<char>, dark: bool) -> (Color, Option<&'static str>) {
    match kind {
        Some('P') => (series_color(0, dark), Some("P")),
        Some('E') => (series_color(2, dark), Some("E")),
        Some('L') => (series_color(3, dark), Some("LP")),
        _ => (series_color(0, dark), None),
    }
}
fn core_legend(kinds: &[char], dark: bool) -> Vec<(Color, &'static str)> {
    [
        ('P', 0, t!("P — производительные", "P — Performance", ja: "P — 高性能", pt: "P — Desempenho", zh: "P — 性能核", cs: "P — Výkonná", es: "P — Rendimiento", de: "P — Leistung", fr: "P — Performance", tr: "P — Performans", tw: "P — 效能核心", ko: "P — 성능", uk: "P — продуктивні", pl: "P — wydajnościowe")),
        ('E', 2, t!("E — энергоэффективные", "E — Efficiency", ja: "E — 高効率", pt: "E — Eficiência", zh: "E — 能效核", cs: "E — Úsporná", es: "E — Eficiencia", de: "E — Effizienz", fr: "E — Efficacité", tr: "E — Verimlilik", tw: "E — 效率核心", ko: "E — 효율", uk: "E — енергоефективні", pl: "E — energooszczędne")),
        ('L', 3, t!("LP — сверхэкономичные", "LP — Low-power", ja: "LP — 低電力", pt: "LP — Baixo consumo", zh: "LP — 低功耗核", cs: "LP — Nízkoenergetická", es: "LP — Bajo consumo", de: "LP — Energiespar", fr: "LP — Basse conso", tr: "LP — Düşük güç", tw: "LP — 低功耗核心", ko: "LP — 저전력", uk: "LP — наднизького споживання", pl: "LP — o niskim poborze mocy")),
    ]
    .into_iter()
    .filter(|k| kinds.contains(&k.0))
    .map(|(_, c, text)| (series_color(c, dark), text))
    .collect()
}

fn cpu<'a>(c: &'a Cpu, set: &Settings, dark: bool, full: bool) -> Item<'a> {
    let base = series_color(0, dark);
    let util = t!("% использования", "% utilization", ja: "使用率 (%)", pt: "% de utilização", zh: "% 利用率", es: "% de uso", de: "% Auslastung", fr: " % d’utilisation", tr: "% kullanım", tw: "% 使用率", uk: "% використання", pl: "% użycia");
    let whole = || Spec { shade: Some((&c.s_kernel, base)).filter(|k| set.kernel_times && !k.0.is_empty()), ..one(util, "100%".into(), &c.s_load, base, 100.0) };
    let tiles = set.each_core && !c.each.is_empty();
    let graphs = if tiles && full {
        c.each
            .iter()
            .enumerate()
            .map(|(i, q)| {
                let (color, tag) = core_style(c.kinds.get(i).copied(), dark);
                let shade = c.each_kernel.get(i).filter(|k| set.kernel_times && !k.is_empty()).map(|k| (k, color));
                Spec { shade, tag, ..one(util, "100%".into(), q, color, 100.0) }
            })
            .collect()
    } else {
        vec![whole()]
    };
    let mut i = Item {
        kind: Kind::Cpu,
        title: t!("ЦП", "CPU", ar: "CPU", ja: "CPU", pt: "CPU", zh: "CPU", es: "CPU", fr: "Processeur", tw: "CPU", uk: "ЦП", de: "CPU", pl: "Procesor").into(),
        line1: tf!("{:.0}%  {} ГГц", "{:.0}%  {} GHz", ja: "{:.0}%  {} GHz", pt: "{:.0}%  {} GHz", zh: "{:.0}%  {} GHz", es: "{:.0}%  {} GHz", de: "{:.0} %  {} GHz", fr: "{ :.0} %  {} GHz", tr: "%{:.0}  {} GHz", tw: "{:.0}%  {} GHz", uk: "{:.0}%  {} ГГц", pl: "{:.0}%  {} GHz", c.load, number(f64::from(c.mhz) / 1000.0, 2)),
        graphs,
        form: if tiles && full { Form::Tiles } else { Form::Single },
        thumb: (tiles && full).then(|| one("", String::new(), &c.s_load, base, 100.0)),
        device: c.name.clone(),
        legend: if tiles && full { core_legend(&c.kinds, dark) } else { vec![] },
        ..Item::default()
    };
    if full {
        i.stats = vec![
            (t!("Использование", "Utilization", ar: "الاستخدام", ja: "使用率", pt: "Utilização", zh: "利用率", es: "Uso", de: "Auslastung", fr: "Utilisation", tr: "Kullanım", tw: "使用率", ko: "사용률", uk: "Використання", pl: "Użycie").into(), percent(c.load)),
            (t!("Скорость", "Speed", ja: "速度", pt: "Velocidade", zh: "速度", es: "Velocidad", de: "Geschwindigkeit", fr: "Vitesse", tr: "Hız", tw: "速度", uk: "Швидкість", pl: "Szybkość").into(), ghz(c.mhz)),
            (t!("Процессы", "Processes", ar: "العمليات", ja: "プロセス", pt: "Processos", zh: "进程", es: "Procesos", de: "Prozesse", fr: "Processus", tr: "İşlemler", tw: "處理程序", uk: "Процеси", pl: "Procesy").into(), c.processes.to_string()),
            (t!("Потоки", "Threads", ja: "スレッド", pt: "Threads", zh: "线程", es: "Subprocesos", de: "Threads", tr: "İş parçacıkları", tw: "執行緒", uk: "Потоки", pl: "Wątki").into(), c.threads_all.to_string()),
            (t!("Дескрипторы", "Handles", ja: "ハンドル", pt: "Identificadores", zh: "句柄", es: "Identificadores", de: "Handles", tr: "Tanıtıcılar", tw: "控制代碼", uk: "Дескриптори", pl: "Dojścia").into(), c.handles.to_string()),
            (t!("Время работы", "Up time", ja: "稼働時間", pt: "Tempo de atividade", zh: "运行时间", es: "Tiempo activo", de: "Betriebszeit", fr: "Durée de fonctionnement", tr: "Çalışma süresi", tw: "運作時間", uk: "Час роботи", pl: "Czas pracy").into(), uptime(c.uptime)),
        ];
        let mut f: Pairs = vec![];
        if c.base_mhz > 0 {
            f.push((t!("Базовая скорость:", "Base speed:", ja: "基本速度:", pt: "Velocidade base:", zh: "基准速度：", es: "Velocidad base:", de: "Basisgeschwindigkeit:", fr: "Vitesse de base :", tr: "Temel hız:", tw: "基本速度：", uk: "Базова швидкість:", pl: "Szybkość podstawowa:").into(), ghz(c.base_mhz)));
        }
        if c.max_mhz > 0 {
            f.push((
                t!("Наибольшая скорость:", "Highest speed:", de: "Höchste Geschwindigkeit:", es: "Velocidad máxima:", fr: "Vitesse maximale :", pl: "Najwyższa szybkość:", uk: "Найбільша швидкість:")
                    .into(),
                ghz(c.max_mhz),
            ));
        }
        f.push((t!("Сокетов:", "Sockets:", ja: "ソケット:", pt: "Soquetes:", zh: "插槽：", es: "Sockets:", de: "Sockel:", fr: "Sockets :", tr: "Yuva sayısı:", tw: "通訊端：", uk: "Сокетів:", pl: "Gniazda:").into(), c.sockets.to_string()));
        f.push((
            t!("Ядер:", "Cores:", ja: "コア:", pt: "Núcleos:", zh: "核心数：", es: "Núcleos:", de: "Kerne:", fr: "Cœurs :", tr: "Çekirdek sayısı:", tw: "核心：", uk: "Ядер:", pl: "Rdzenie:").into(),
            c.cores.to_string(),
        ));
        f.push((t!("Логических процессоров:", "Logical processors:", ja: "論理プロセッサ:", pt: "Processadores lógicos:", zh: "逻辑处理器：", es: "Procesadores lógicos:", de: "Logische Prozessoren:", fr: "Processeurs logiques :", tr: "Mantıksal işlemciler:", tw: "邏輯處理器：", uk: "Логічних процесорів:", pl: "Procesory logiczne:").into(), c.threads.to_string()));
        f.push((t!("Виртуализация:", "Virtualization:", ja: "仮想化:", pt: "Virtualização:", zh: "虚拟化：", es: "Virtualización:", de: "Virtualisierung:", fr: "Virtualisation :", tr: "Sanallaştırma:", tw: "虛擬化：", uk: "Віртуалізація:", pl: "Wirtualizacja:").into(), if c.virt { t!("Включено", "Enabled", ar: "مفعّل", ja: "有効", pt: "Ativada", zh: "已启用", es: "Activada", de: "Aktiviert", fr: "Activée", tr: "Etkin", tw: "已啟用", ko: "사용", uk: "Увімкнено", pl: "Włączone") } else { t!("Отключено", "Disabled", ar: "معطّل", ja: "無効", pt: "Desativada", zh: "已禁用", es: "Desactivada", de: "Deaktiviert", fr: "Désactivée", tr: "Devre dışı", tw: "已停用", ko: "사용 안 함", uk: "Вимкнено", pl: "Wyłączone") }.into()));
        let caches = [
            t!("Кэш L1:", "L1 cache:", ja: "L1 キャッシュ:", pt: "Cache L1:", zh: "L1 缓存：", es: "Caché L1:", de: "L1-Cache:", fr: "Cache L1 :", tr: "L1 önbellek:", tw: "L1 快取：", uk: "Кеш L1:", pl: "Pamięć podręczna L1:"),
            t!("Кэш L2:", "L2 cache:", ja: "L2 キャッシュ:", pt: "Cache L2:", zh: "L2 缓存：", es: "Caché L2:", de: "L2-Cache:", fr: "Cache L2 :", tr: "L2 önbellek:", tw: "L2 快取：", uk: "Кеш L2:", pl: "Pamięć podręczna L2:"),
            t!("Кэш L3:", "L3 cache:", ja: "L3 キャッシュ:", pt: "Cache L3:", zh: "L3 缓存：", es: "Caché L3:", de: "L3-Cache:", fr: "Cache L3 :", tr: "L3 önbellek:", tw: "L3 快取：", uk: "Кеш L3:", pl: "Pamięć podręczna L3:"),
        ];
        f.extend(caches.into_iter().zip(c.cache).filter(|x| x.1 > 0).map(|(k, b)| (k.into(), cache(b))));
        f.extend(c.temp.map(|v| (temperature().into(), degrees(v))));
        f.extend(c.watts.map(|v| (power().into(), watts(v))));
        f.push((t!("Средняя нагрузка (1, 5, 15 мин):", "Load average (1, 5, 15 min):", de: "Mittlere Last (1, 5, 15 min):", es: "Carga media (1, 5, 15 min):", fr: "Charge moyenne (1, 5, 15 min) :", pl: "Średnie obciążenie (1, 5, 15 min):", uk: "Середнє навантаження (1, 5, 15 хв):").into(), c.average.map(|v| number(v.into(), 2)).join("  ")));
        i.facts = f;
    }
    i
}
fn temperature() -> &'static str {
    t!("Температура:", "Temperature:", ar: "درجة الحرارة:", ja: "温度:", pt: "Temperatura:", zh: "温度：", es: "Temperatura:", de: "Temperatur:", fr: "Température :", tr: "Sıcaklık:", tw: "溫度：", uk: "Температура:", pl: "Temperatura:")
}
fn power() -> &'static str {
    t!("Мощность:", "Power:", pt: "Energia:", es: "Potencia:", de: "Leistung:", fr: "Puissance :", uk: "Потужність:", pl: "Moc:")
}

fn memory(m: &Mem, color: Color, full: bool) -> Item<'_> {
    let title =
        t!("Память", "Memory", ar: "الذاكرة", ja: "メモリ", pt: "Memória", zh: "内存", es: "Memoria", de: "Arbeitsspeicher", fr: "Mémoire", tr: "Bellek", tw: "記憶體", uk: "Пам'ять", pl: "Pamięć");
    let all = m.total.max(1);
    let mut i = Item {
        kind: Kind::Mem,
        title: title.into(),
        line1: format!("{} ({:.0}%)", of(m.used, m.total), m.used as f64 * 100.0 / all as f64),
        graphs: vec![one(
            t!("Использование памяти", "Memory usage", ar: "استخدام الذاكرة", ja: "メモリ使用量", pt: "Uso de memória", zh: "内存使用量", es: "Uso de memoria", de: "Arbeitsspeicherauslastung", fr: "Utilisation de la mémoire", tr: "Bellek kullanımı", tw: "記憶體使用量", uk: "Використання пам'яті", pl: "Użycie pamięci"),
            gb(m.total),
            &m.s_used,
            color,
            100.0,
        )],
        device: format!("{} {}", gb(m.total), m.kind).trim_end().into(),
        ..Item::default()
    };
    if !full {
        return i;
    }
    let swap = t!("Подкачка", "Swap", de: "Auslagerung", es: "Intercambio", fr: "Échange", pl: "Wymiana", uk: "Підкачка");
    let buffers = t!("Буферы", "Buffers", de: "Puffer", es: "Búferes", fr: "Tampons", pl: "Bufory", uk: "Буфери");
    i.stats = vec![
        (t!("Используется", "In use", ar: "قيد الاستخدام", ja: "使用中", pt: "Em uso", zh: "使用中", es: "En uso", de: "In Verwendung", fr: "Utilisée", tr: "Kullanımda", tw: "使用中", uk: "Використовується", pl: "W użyciu").into(), gb(m.used)),
        (t!("Доступно", "Available", ar: "متوفر", ja: "利用可能", pt: "Disponível", zh: "可用", es: "Disponible", de: "Verfügbar", fr: "Disponible", tr: "Kullanılabilir", tw: "可用", uk: "Доступно", pl: "Dostępne").into(), gb(m.total.saturating_sub(m.used))),
        (t!("Кэшировано", "Cached", ar: "مخزّن مؤقتًا", ja: "キャッシュ済み", pt: "Em cache", zh: "已缓存", es: "En caché", de: "Zwischengespeichert", fr: "En cache", tr: "Önbelleğe alınmış", tw: "已快取", uk: "Кешовано", pl: "Buforowane").into(), gb(m.cached)),
        (buffers.into(), gb(m.buffers)),
        (t!("Выделено", "Committed", ar: "مُثبّت", ja: "コミット済み", pt: "Confirmada", zh: "已提交", es: "Confirmada", de: "Zugesichert", fr: "Validée", tr: "Taahhüt edilen", tw: "已認可", uk: "Виділено", pl: "Zadeklarowane").into(), of(m.committed, m.limit)),
        (swap.into(), if m.swap_total > 0 { of(m.swap_used, m.swap_total) } else { "—".into() }),
    ];
    let mut f: Pairs = vec![];
    if m.zram > 0 {
        f.push((t!("Сжато в памяти (zram):", "Compressed in memory (zram):", de: "Komprimiert im Speicher (zram):", es: "Comprimida en memoria (zram):", fr: "Compressée en mémoire (zram) :", pl: "Skompresowane w pamięci (zram):", uk: "Стиснуто в пам’яті (zram):").into(), gb(m.zram)));
    }
    f.push((t!("Общая:", "Shared:", de: "Gemeinsam genutzt:", es: "Compartida:", fr: "Partagée :", pl: "Współdzielona:", uk: "Спільна:").into(), gb(m.shared)));
    f.push((t!("Ядро (slab):", "Kernel (slab):", de: "Kernel (Slab):", es: "Kernel (slab):", fr: "Noyau (slab) :", pl: "Jądro (slab):", uk: "Ядро (slab):").into(), gb(m.slab)));
    f.push((t!("Ждёт записи на диск:", "Waiting to be written:", de: "Wartet auf das Schreiben:", es: "Pendiente de escribir:", fr: "En attente d’écriture :", pl: "Czeka na zapis:", uk: "Чекає запису на диск:").into(), cache(m.dirty)));
    if m.speed > 0 {
        f.push((t!("Скорость:", "Speed:", ar: "السرعة:", ja: "速度:", pt: "Velocidade:", zh: "速度：", es: "Velocidad:", de: "Geschwindigkeit:", fr: "Vitesse :", tr: "Hız:", tw: "速度：", uk: "Швидкість:", pl: "Szybkość:").into(), tf!("{} МТ/с", "{} MT/s", ar: "{} MT/s", ja: "{} MT/秒", pt: "{} MT/s", zh: "{} MT/s", es: "{} MT/s", tr: "{} MT/sn", tw: "{} MT/s", uk: "{} МТ/с", de: "{} MT/s", pl: "{} MT/s", m.speed)));
    }
    if m.slots.0 > 0 {
        f.push((t!("Использовано слотов:", "Slots used:", ar: "الفتحات المستخدمة:", ja: "使用中のスロット:", pt: "Slots usados:", zh: "已用插槽：", es: "Ranuras usadas:", de: "Verwendete Steckplätze:", fr: "Emplacements utilisés :", tr: "Kullanılan yuvalar:", tw: "已使用插槽：", uk: "Використано слотів:", pl: "Użyte gniazda:").into(), tf!("{} из {}", "{} of {}", ar: "{} من {}", ja: "{} / {}", pt: "{} de {}", zh: "{} / {}", es: "{} de {}", de: "{} von {}", fr: "{} sur {}", tr: "{} / {}", tw: "{} / {}", uk: "{} із {}", pl: "{} z {}", m.slots.0, m.slots.1.max(m.slots.0))));
    }
    if !m.form.is_empty() {
        f.push((t!("Форм-фактор:", "Form factor:", ar: "عامل الشكل:", ja: "フォーム ファクター:", pt: "Formato:", zh: "外形规格：", es: "Factor de forma:", de: "Formfaktor:", fr: "Format :", tr: "Biçim faktörü:", tw: "外型規格：", uk: "Формфактор:", pl: "Typ obudowy:").into(), m.form.clone()));
    }
    if !m.kind.is_empty() {
        f.push((
            t!("Тип:", "Type:", ar: "النوع:", ja: "種類:", pt: "Tipo:", zh: "类型：", es: "Tipo:", de: "Typ:", fr: "Type :", tr: "Tür:", tw: "類型：", uk: "Тип:", pl: "Typ:").into(),
            m.kind.clone(),
        ));
    }
    i.facts = f;
    // What counts twice, such as shared memory in the cache, must not push the last part out of the bar.
    let mut room = m.total;
    let mut part = |b: u64, c: Color| {
        let b = b.min(room);
        room -= b;
        (b as f32 / all as f32, c)
    };
    let bar = vec![part(m.used, color), part(m.buffers, color.mix(Color::WHITE, 0.25)), part(m.cached.min(m.total.saturating_sub(m.used + m.buffers + m.free)), color.mix(rgb(0x808080), 0.6))];
    let words = [
        tf!("Используется {}", "In use {}", ar: "قيد الاستخدام {}", ja: "使用中 {}", pt: "Em uso {}", zh: "使用中 {}", es: "En uso {}", de: "In Verwendung {}", fr: "Utilisée {}", tr: "Kullanımda {}", tw: "使用中 {}", uk: "Використовується {}", pl: "W użyciu {}", gb(m.used)),
        format!("{buffers} {}", gb(m.buffers)),
        format!(
            "{} {}",
            t!("Кэшировано", "Cached", ar: "مخزّن مؤقتًا", ja: "キャッシュ済み", pt: "Em cache", zh: "已缓存", es: "En caché", de: "Zwischengespeichert", fr: "En cache", tr: "Önbelleğe alınmış", tw: "已快取", uk: "Кешовано", pl: "Buforowane"),
            gb(m.cached)
        ),
        tf!("Свободно {}", "Free {}", ar: "الحر {}", ja: "空き {}", pt: "Livre {}", zh: "可用 {}", es: "Libre {}", de: "Frei {}", fr: "Libre {}", tr: "Boş {}", tw: "可用 {}", uk: "Вільно {}", pl: "Wolne {}", gb(m.free)),
    ];
    i.parts = Some((
        tf!("Состав памяти: {}", "Memory composition: {}", ar: "تكوين الذاكرة: {}", ja: "メモリの構成: {}", pt: "Composição da memória: {}", zh: "内存构成：{}", es: "Composición de la memoria: {}", de: "Speicherzusammensetzung: {}", fr: "Composition de la mémoire : {}", tr: "Bellek bileşimi: {}", tw: "記憶體組成：{}", uk: "Склад пам'яті: {}", pl: "Skład pamięci: {}", words.join(" · ")),
        bar,
    ));
    i
}

/// `Disk 0 (/)`: in the brackets is where it is seen, in short.
fn disk_title(n: usize, d: &Disk) -> String {
    let place = d.mounts.iter().min_by_key(|m| m.as_os_str().len()).map(|m| m.file_name().map_or("/".into(), |f| f.to_string_lossy().into_owned())).unwrap_or_default();
    let mut title = tf!("Диск {} ({})", "Disk {} ({})", ja: "ディスク {} ({})", pt: "Disco {} ({})", zh: "磁盘 {}（{}）", es: "Disco {} ({})", de: "Datenträger {} ({})", fr: "Disque {} ({})", tw: "磁碟 {}（{}）", uk: "Диск {} ({})", pl: "Dysk {} ({})", n, place);
    if place.is_empty() {
        title.truncate(title.trim_end_matches([' ', '(', ')', '（', '）']).len());
    }
    title
}
fn disk(d: &Disk, n: usize, c: Color, full: bool) -> Item<'_> {
    let active = t!("Время активности", "Active time", ja: "アクティブな時間", pt: "Tempo ativo", zh: "活动时间", es: "Tiempo activo", de: "Aktive Zeit", fr: "Temps d’activité", tr: "Etkin süre", tw: "作用時間", uk: "Час активності", pl: "Czas aktywności");
    let title = disk_title(n, d);
    let mut i = Item {
        kind: Kind::Disk(d.id.clone()),
        title,
        line1: if d.kind.is_empty() {
            t!("Локальный диск", "Local disk", ja: "ローカル ディスク", pt: "Disco local", zh: "本地磁盘", es: "Disco local", de: "Lokaler Datenträger", fr: "Disque local", tr: "Yerel disk", tw: "本機磁碟", uk: "Локальний диск", pl: "Dysk lokalny").into()
        } else {
            d.kind.clone()
        },
        line2: percent(d.active),
        graphs: vec![one(active, "100%".into(), &d.s_active, c, 100.0)],
        form: Form::Stack,
        device: d.model.replace('_', " "),
        ..Item::default()
    };
    if full {
        let top = round_max(peak([&d.s_read, &d.s_write]) / MB as f32, 1.0);
        i.graphs.push(Spec { lines: vec![(&d.s_read, c), (&d.s_write, c.mix(Color::WHITE, 0.45))], ..one(t!("Скорость передачи данных", "Transfer rate", ja: "転送速度", pt: "Taxa de transferência", zh: "传输速率", es: "Velocidad de transferencia", de: "Übertragungsrate", fr: "Débit de transfert", tr: "Aktarım hızı", tw: "傳輸速率", uk: "Швидкість передавання даних", pl: "Szybkość transferu"), mb_s(f64::from(top) * MB, 0), &d.s_read, c, top * MB as f32) });
        i.stats = vec![
            (active.into(), percent(d.active)),
            (t!("Средний отклик", "Average response time", ja: "平均応答時間", pt: "Tempo médio de resposta", zh: "平均响应时间", es: "Tiempo medio de respuesta", de: "Durchschnittliche Antwortzeit", fr: "Temps de réponse moyen", tr: "Ortalama yanıt süresi", tw: "平均回應時間", uk: "Середній час відгуку", pl: "Średni czas odpowiedzi").into(), tf!("{} мс", "{} ms", ja: "{} ms", pt: "{} ms", zh: "{} ms", es: "{} ms", de: "{} ms", tw: "{} 毫秒", uk: "{} мс", pl: "{} ms", number(d.response.into(), 1))),
            (t!("Скорость чтения", "Read speed", ja: "読み取り速度", pt: "Velocidade de leitura", zh: "读取速度", es: "Velocidad de lectura", de: "Lesegeschwindigkeit", fr: "Vitesse de lecture", tr: "Okuma hızı", tw: "讀取速度", uk: "Швидкість читання", pl: "Szybkość odczytu").into(), mb_s(d.read, 1)),
            (t!("Скорость записи", "Write speed", ja: "書き込み速度", pt: "Velocidade de gravação", zh: "写入速度", es: "Velocidad de escritura", de: "Schreibgeschwindigkeit", fr: "Vitesse d’écriture", tr: "Yazma hızı", tw: "寫入速度", uk: "Швидкість запису", pl: "Szybkość zapisu").into(), mb_s(d.write, 1)),
        ];
        let mut f: Pairs = vec![(t!("Ёмкость:", "Capacity:", ja: "容量:", pt: "Capacidade:", zh: "容量：", es: "Capacidad:", de: "Kapazität:", fr: "Capacité\u{00A0}:", tr: "Kapasite:", tw: "容量：", uk: "Ємність:", pl: "Pojemność:").into(), gb(d.size.max(d.formatted))), (t!("Форматированный объём:", "Formatted:", ja: "フォーマット済み:", pt: "Formatada:", zh: "已格式化：", es: "Formateado:", de: "Formatiert:", fr: "Formaté\u{00A0}:", tr: "Biçimlendirilmiş:", tw: "已格式化：", uk: "Відформатований обсяг:", pl: "Sformatowano:").into(), gb(d.formatted))];
        if !d.mounts.is_empty() {
            f.push((t!("Свободно:", "Free space:", ja: "空き領域:", pt: "Espaço livre:", zh: "可用空间：", cs: "Volné místo:", es: "Espacio libre:", de: "Freier Speicher:", fr: "Espace libre\u{00A0}:", tr: "Boş alan:", tw: "可用空間：", ko: "사용 가능한 공간:", uk: "Вільно:", pl: "Wolne miejsce:").into(), gb(d.formatted.saturating_sub(d.used))));
        }
        f.push((t!("Системный диск:", "System disk:", ja: "システム ディスク:", pt: "Disco do sistema:", zh: "系统盘：", es: "Disco del sistema:", de: "Systemdatenträger:", fr: "Disque système\u{00A0}:", tr: "Sistem diski:", tw: "系統磁碟：", uk: "Системний диск:", pl: "Dysk systemowy:").into(), yes(d.system)));
        f.push((t!("Подкачка:", "Swap:", de: "Auslagerung:", es: "Intercambio:", fr: "Échange :", pl: "Wymiana:", uk: "Підкачка:").into(), yes(d.swap)));
        f.push((
            t!("Тип:", "Type:", ar: "النوع:", ja: "種類:", pt: "Tipo:", zh: "类型：", es: "Tipo:", de: "Typ:", fr: "Type :", tr: "Tür:", tw: "類型：", uk: "Тип:", pl: "Typ:").into(),
            dash(&d.kind),
        ));
        f.push((t!("Устройство:", "Device:", de: "Gerät:", es: "Dispositivo:", fr: "Périphérique :", pl: "Urządzenie:", uk: "Пристрій:").into(), format!("/dev/{}", d.id)));
        if !d.mounts.is_empty() {
            f.push((
                t!("Подключён в:", "Mounted at:", de: "Eingehängt in:", es: "Montado en:", fr: "Monté sur :", pl: "Zamontowany w:", uk: "Змонтовано в:").into(),
                d.mounts.iter().map(|m| m.display().to_string()).collect::<Vec<_>>().join(", "),
            ));
        }
        f.extend(d.temp.map(|v| (temperature().into(), degrees(v))));
        i.facts = f;
    }
    i
}

fn nic(n: &Nic, title: String, in_bytes: bool, c: Color, full: bool) -> Item<'_> {
    let speed = |b: f64| rate(b, in_bytes);
    // Round in the unit that is shown.
    let unit = if in_bytes { 1024.0 } else { 125.0 };
    let top = round_max(peak([&n.s_down, &n.s_up]) / unit, if in_bytes { 100.0 } else { 1000.0 });
    let label = t!("Пропускная способность", "Throughput", ar: "الإنتاجية", ja: "スループット", pt: "Taxa de transferência", zh: "吞吐量", es: "Rendimiento", de: "Durchsatz", fr: "Débit", tr: "Verim", tw: "輸送量", uk: "Пропускна здатність", pl: "Przepływność");
    let mut i = Item {
        kind: Kind::Nic(n.id.clone()),
        title,
        line1: n.ssid.clone().unwrap_or_else(|| n.id.clone()),
        line2: tf!("О: {} П: {}", "S: {} R: {}", ar: "S: {} R: {}", ja: "送: {} 受: {}", pt: "E: {} R: {}", zh: "发送：{} 接收：{}", es: "Env.: {} Rec.: {}", fr: "E : {} R : {}", tw: "傳送：{} 接收：{}", uk: "В: {} О: {}", de: "S: {} R: {}", pl: "W: {} O: {}", speed(n.up), speed(n.down)),
        graphs: vec![Spec { lines: vec![(&n.s_down, c), (&n.s_up, c.mix(Color::WHITE, 0.4))], ..one(label, speed(f64::from(top * unit)), &n.s_down, c, top * unit) }],
        device: n.name.clone(),
        ..Item::default()
    };
    if full {
        i.stats = vec![
            (
                t!("Отправка", "Send", ar: "إرسال", ja: "送信", pt: "Enviar", zh: "发送", es: "Enviar", de: "Senden", fr: "Envoyés", tr: "Gönder", tw: "傳送", uk: "Надсилання", pl: "Wysyłanie")
                    .into(),
                speed(n.up),
            ),
            (
                t!("Получение", "Receive", ar: "تلقّي", ja: "受信", pt: "Receber", zh: "接收", es: "Recibir", de: "Empfangen", fr: "Reçus", tr: "Al", tw: "接收", uk: "Отримання", pl: "Odbieranie")
                    .into(),
                speed(n.down),
            ),
        ];
        let mut f: Pairs = vec![(t!("Имя адаптера:", "Adapter name:", ar: "اسم المحوّل:", ja: "アダプター名:", pt: "Nome do adaptador:", zh: "适配器名称：", es: "Nombre del adaptador:", de: "Adaptername:", fr: "Nom de l’adaptateur :", tr: "Bağdaştırıcı adı:", tw: "介面卡名稱：", uk: "Назва адаптера:", pl: "Nazwa karty:").into(), dash(&n.name)), (t!("Устройство:", "Device:", de: "Gerät:", es: "Dispositivo:", fr: "Périphérique :", pl: "Urządzenie:", uk: "Пристрій:").into(), n.id.clone()), (t!("Тип подключения:", "Connection type:", ar: "نوع الاتصال:", ja: "接続の種類:", pt: "Tipo de conexão:", zh: "连接类型：", es: "Tipo de conexión:", de: "Verbindungstyp:", fr: "Type de connexion :", tr: "Bağlantı türü:", tw: "連線類型：", uk: "Тип підключення:", pl: "Typ połączenia:").into(), n.kind.clone())];
        f.extend(n.ssid.iter().map(|s| (t!("Сеть Wi-Fi:", "Wi-Fi network:", de: "WLAN:", es: "Red Wi-Fi:", fr: "Réseau Wi-Fi :", pl: "Sieć Wi-Fi:", uk: "Мережа Wi-Fi:").into(), s.clone())));
        f.extend(n.signal.map(|s| {
            (
                t!("Уровень сигнала:", "Signal strength:", de: "Signalstärke:", es: "Intensidad de la señal:", fr: "Force du signal :", pl: "Siła sygnału:", uk: "Рівень сигналу:").into(),
                format!("{s}%"),
            )
        }));
        if n.speed > 0 {
            f.push((t!("Скорость канала:", "Link speed:", ar: "سرعة الارتباط:", ja: "リンク速度:", pt: "Velocidade do link:", zh: "链接速度：", es: "Velocidad de vínculo:", de: "Verbindungsgeschwindigkeit:", fr: "Vitesse de liaison :", tr: "Bağlantı hızı:", tw: "連結速度：", uk: "Швидкість каналу:", pl: "Szybkość łącza:").into(), rate(n.speed as f64 / 8.0, false)));
        }
        let address = |v: &[String]| v.join(", ");
        if !n.ipv4.is_empty() {
            f.push((t!("Адрес IPv4:", "IPv4 address:", de: "IPv4-Adresse:", es: "Dirección IPv4:", fr: "Adresse IPv4 :", pl: "Adres IPv4:", uk: "Адреса IPv4:").into(), address(&n.ipv4)));
        }
        if !n.ipv6.is_empty() {
            f.push((t!("Адрес IPv6:", "IPv6 address:", de: "IPv6-Adresse:", es: "Dirección IPv6:", fr: "Adresse IPv6 :", pl: "Adres IPv6:", uk: "Адреса IPv6:").into(), address(&n.ipv6)));
        }
        if !n.mac.is_empty() {
            f.push((t!("MAC-адрес:", "MAC address:", de: "MAC-Adresse:", es: "Dirección MAC:", fr: "Adresse MAC :", pl: "Adres MAC:", uk: "MAC-адреса:").into(), n.mac.clone()));
        }
        f.push((
            t!("Отправлено всего:", "Sent in all:", de: "Insgesamt gesendet:", es: "Enviado en total:", fr: "Envoyé au total :", pl: "Wysłano łącznie:", uk: "Надіслано загалом:").into(),
            smooth_kit::fmt::size(n.up_all),
        ));
        f.push((
            t!("Получено всего:", "Received in all:", de: "Insgesamt empfangen:", es: "Recibido en total:", fr: "Reçu au total :", pl: "Odebrano łącznie:", uk: "Отримано загалом:").into(),
            smooth_kit::fmt::size(n.down_all),
        ));
        i.facts = f;
    }
    i
}

/// The names of engines in the language.
fn engine(name: &str) -> String {
    match name.to_ascii_lowercase().as_str() {
        "copy" => t!("Копирование", "Copy", ar: "نسخ", ja: "コピー", pt: "Copiar", zh: "复制", es: "Copia", de: "Kopieren", fr: "Copie", tr: "Kopyala", tw: "複製", uk: "Копіювання", pl: "Kopiuj").into(),
        "compute" => t!("Вычисления", "Compute", ar: "الحوسبة", ja: "コンピューティング", pt: "Computação", zh: "计算", es: "Cómputo", de: "Berechnung", fr: "Calcul", tr: "Hesaplama", tw: "計算", uk: "Обчислення", pl: "Obliczenia").into(),
        "video" => t!("Видео", "Video", ar: "فيديو", ja: "ビデオ", pt: "Vídeo", zh: "视频", es: "Video", de: "Video", fr: "Vidéo", tr: "Video", tw: "視訊", uk: "Відео", pl: "Wideo").into(),
        "video processing" => t!("Обработка видео", "Video processing", ar: "معالجة الفيديو", ja: "ビデオ処理", pt: "Processamento de vídeo", zh: "视频处理", es: "Procesamiento de video", de: "Videoverarbeitung", fr: "Traitement vidéo", tr: "Video işleme", tw: "視訊處理", uk: "Обробка відео", pl: "Przetwarzanie wideo").into(),
        "video encode" => t!("Видеокодирование", "Video encode", ar: "ترميز الفيديو", ja: "ビデオ エンコード", pt: "Codificação de vídeo", zh: "视频编码", es: "Codificación de video", de: "Videocodierung", fr: "Encodage vidéo", tr: "Video kodlama", tw: "視訊編碼", uk: "Кодування відео", pl: "Kodowanie wideo").into(),
        "video decode" => t!("Видеодекодирование", "Video decode", ar: "فك ترميز الفيديو", ja: "ビデオ デコード", pt: "Decodificação de vídeo", zh: "视频解码", es: "Decodificación de video", de: "Videodecodierung", fr: "Décodage vidéo", tr: "Video çözme", tw: "視訊解碼", uk: "Декодування відео", pl: "Dekodowanie wideo").into(),
        _ => name.into(),
    }
}
fn gpu(g: &Gpu, title: String, c: Color, full: bool) -> Item<'_> {
    let util = t!("Использование", "Utilization", ar: "الاستخدام", ja: "使用率", pt: "Utilização", zh: "利用率", es: "Uso", de: "Auslastung", fr: "Utilisation", tr: "Kullanım", tw: "使用率", ko: "사용률", uk: "Використання", pl: "Użycie");
    let load = percent(g.load);
    let mut i = Item {
        kind: Kind::Gpu(g.id.clone()),
        title,
        line1: g.name.clone(),
        line2: match g.temp {
            Some(t) => format!("{load} ({})", degrees(t)),
            None => load.clone(),
        },
        graphs: vec![one(util, "100%".into(), &g.s_load, c, 100.0)],
        form: Form::Stack,
        device: g.name.clone(),
        ..Item::default()
    };
    if !full {
        return i;
    }
    let own = g.mem_total > 0;
    let (label, all) = match (g.npu, own) {
        (true, _) => (
            t!("Общая память", "Shared memory", ar: "الذاكرة المشتركة", ja: "共有メモリ", pt: "Memória compartilhada", zh: "共享内存", es: "Memoria compartida", de: "Gemeinsam genutzter Speicher", fr: "Mémoire partagée", tr: "Paylaşılan bellek", tw: "共用記憶體", ko: "공유 메모리", uk: "Спільна пам'ять", pl: "Pamięć współużytkowana"),
            g.shared_total.max(g.mem_total),
        ),
        (_, true) => (
            t!("Использование выделенной памяти GPU", "Dedicated GPU memory usage", ar: "استخدام ذاكرة GPU المخصصة", ja: "専用 GPU メモリ使用量", pt: "Uso de memória dedicada da GPU", zh: "专用 GPU 内存使用量", es: "Uso de memoria de GPU dedicada", de: "Auslastung des dedizierten GPU-Speichers", fr: "Utilisation de la mémoire dédiée du GPU", tr: "Ayrılmış GPU belleği kullanımı", tw: "專用 GPU 記憶體使用量", uk: "Використання виділеної пам'яті GPU", pl: "Użycie dedykowanej pamięci GPU"),
            g.mem_total,
        ),
        _ => (
            t!("Использование общей памяти GPU", "Shared GPU memory usage", ar: "استخدام ذاكرة GPU المشتركة", ja: "共有 GPU メモリ使用量", pt: "Uso de memória compartilhada da GPU", zh: "共享 GPU 内存使用量", es: "Uso de memoria de GPU compartida", de: "Auslastung des gemeinsam genutzten GPU-Speichers", fr: "Utilisation de la mémoire partagée du GPU", tr: "Paylaşılan GPU belleği kullanımı", tw: "共用 GPU 記憶體使用量", uk: "Використання спільної пам'яті GPU", pl: "Użycie współużytkowanej pamięci GPU"),
            g.shared_total,
        ),
    };
    if !g.npu && !g.engines.is_empty() {
        i.thumb = i.graphs.pop();
        i.graphs = g.engines.iter().map(|(name, _, q)| one(&engine(name), "100%".into(), q, c, 100.0)).collect();
        i.form = Form::Grid;
    }
    // An NPU often does not say how much it has.
    if !g.s_mem.is_empty() && all > 0 {
        i.graphs.push(one(label, gb(all), &g.s_mem, c, 100.0));
    }
    i.stats = vec![(util.into(), load)];
    if g.npu {
        if all > 0 {
            i.stats.push((label.into(), of(g.shared_used.max(g.mem_used), all)));
        }
    } else {
        i.stats.push((t!("Общая память GPU", "Shared GPU memory", ar: "ذاكرة GPU المشتركة", ja: "共有 GPU メモリ", pt: "Memória compartilhada da GPU", zh: "共享 GPU 内存", es: "Memoria de GPU compartida", de: "Gemeinsam genutzter GPU-Speicher", fr: "Mémoire partagée du GPU", tr: "Paylaşılan GPU belleği", tw: "共用 GPU 記憶體", uk: "Спільна пам'ять GPU", pl: "Współużytkowana pamięć GPU").into(), of(g.shared_used, g.shared_total)));
        i.stats.push((t!("Память GPU", "GPU memory", ar: "ذاكرة GPU", ja: "GPU メモリ", pt: "Memória da GPU", zh: "GPU 内存", es: "Memoria de GPU", de: "GPU-Speicher", fr: "Mémoire du GPU", tr: "GPU belleği", tw: "GPU 記憶體", uk: "Пам'ять GPU", pl: "Pamięć GPU").into(), of(g.mem_used + g.shared_used, g.mem_total + g.shared_total)));
        i.stats.push((t!("Температура GPU", "GPU temperature", ar: "درجة حرارة GPU", ja: "GPU 温度", pt: "Temperatura da GPU", zh: "GPU 温度", es: "Temperatura de la GPU", de: "GPU-Temperatur", fr: "Température du GPU", tr: "GPU sıcaklığı", tw: "GPU 溫度", uk: "Температура GPU", pl: "Temperatura GPU").into(), g.temp.map_or("—".into(), degrees)));
    }
    let mut f: Pairs = vec![];
    if own && !g.npu {
        f.push((t!("Выделенная память GPU:", "Dedicated GPU memory:", ar: "ذاكرة GPU المخصصة:", ja: "専用 GPU メモリ:", pt: "Memória dedicada da GPU:", zh: "专用 GPU 内存：", es: "Memoria de GPU dedicada:", de: "Dedizierter GPU-Speicher:", fr: "Mémoire dédiée du GPU :", tr: "Ayrılmış GPU belleği:", tw: "專用 GPU 記憶體：", uk: "Виділена пам'ять GPU:", pl: "Dedykowana pamięć GPU:").into(), of(g.mem_used, g.mem_total)));
    }
    if g.mhz > 0 {
        f.push((t!("Скорость:", "Speed:", ar: "السرعة:", ja: "速度:", pt: "Velocidade:", zh: "速度：", es: "Velocidad:", de: "Geschwindigkeit:", fr: "Vitesse :", tr: "Hız:", tw: "速度：", uk: "Швидкість:", pl: "Szybkość:").into(), ghz(g.mhz)));
    }
    f.extend(g.watts.map(|v| (power().into(), watts(v))));
    f.push((t!("Драйвер:", "Driver:", de: "Treiber:", es: "Controlador:", fr: "Pilote :", pl: "Sterownik:", uk: "Драйвер:").into(), dash(&g.driver)));
    f.push((t!("Физическое расположение:", "Physical location:", ar: "الموقع الفعلي:", ja: "物理的な場所:", pt: "Local físico:", zh: "物理位置：", es: "Ubicación física:", de: "Physischer Standort:", fr: "Emplacement physique :", tr: "Fiziksel konum:", tw: "實體位置：", ko: "실제 위치:", uk: "Фізичне розташування:", pl: "Lokalizacja fizyczna:").into(), dash(&g.location)));
    i.facts = f;
    i
}

/// Everything there is about a device, to be pasted elsewhere.
pub fn text(i: &Item) -> String {
    let mut out = i.title.clone();
    if !i.device.is_empty() {
        out += &format!("\t{}", i.device);
    }
    out.push('\n');
    for (k, v) in i.stats.iter().chain(&i.facts) {
        // labels end with `:`, `：` or ` :`
        out += &format!("{}\t{v}\n", k.trim_end_matches([':', '：']).trim_end());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cores(n: usize, kinds: &str) -> Snapshot {
        let mut s = Snapshot::default();
        s.cpu.s_load = Series::from([25.0, 30.0]);
        s.cpu.s_kernel = Series::from([10.0, 12.0]);
        s.cpu.each = vec![Series::from([20.0, 40.0]); n];
        s.cpu.each_kernel = vec![Series::from([5.0, 10.0]); n];
        s.cpu.kinds = kinds.chars().collect();
        s
    }
    fn set(each_core: bool, kernel_times: bool) -> Settings {
        Settings { each_core, kernel_times, ..Settings::default() }
    }

    #[test]
    fn a_processor_of_one_kind_is_blue_and_has_no_signs() {
        let s = cores(4, "");
        let all = items(&s, &set(true, true), true, &Kind::Cpu);
        assert_eq!((all[0].form, all[0].graphs.len(), all[0].legend.len()), (Form::Tiles, 4, 0));
        assert!(all[0].graphs.iter().all(|g| g.lines[0].1 == series_color(0, true) && g.tag.is_none() && g.shade.is_some()));
    }
    #[test]
    fn kinds_of_cores_have_their_colours_and_signs() {
        let s = cores(6, "PPEELL");
        let all = items(&s, &set(true, false), true, &Kind::Cpu);
        assert_eq!(all[0].legend.iter().map(|l| l.0).collect::<Vec<_>>(), [0, 2, 3].map(|i| series_color(i, true)));
        assert_eq!(all[0].graphs.iter().map(|g| g.tag.unwrap()).collect::<String>(), "PPEELPLP");
        assert!(all[0].graphs.iter().all(|g| g.shade.is_none()));
        // The list on the left and the whole processor have neither.
        for (one, full) in [(set(false, false), Kind::Cpu), (set(true, false), Kind::Mem)] {
            let all = items(&s, &one, true, &full);
            assert!(all[0].legend.is_empty() && all[0].graphs.len() == 1 && all[0].graphs[0].tag.is_none());
        }
    }
    #[test]
    fn the_parts_of_memory_never_leave_the_bar() {
        let g = |n: u64| n << 30;
        for (used, cached, buffers, free) in [(10, 9, 1, 4), (20, 9, 1, 0), (24, 24, 24, 24), (0, 0, 0, 24)] {
            let s = Snapshot { mem: Mem { total: g(24), used: g(used), cached: g(cached), buffers: g(buffers), free: g(free), ..Mem::default() }, ..Snapshot::default() };
            let all = items(&s, &Settings::default(), true, &Kind::Mem);
            let (text, parts) = all[1].parts.clone().unwrap();
            assert!(parts.iter().map(|p| p.0).sum::<f32>() <= 1.001, "{parts:?}");
            assert!(text.contains(&format!("In use {used}.0 GB")), "{text}");
        }
    }
    #[test]
    fn disks_and_networks_are_told_apart() {
        let disk = |id: &str, mounts: &[&str]| Disk { id: id.into(), mounts: mounts.iter().map(Into::into).collect(), ..Disk::default() };
        let nic = |id: &str| Nic { id: id.into(), kind: "Ethernet".into(), ..Nic::default() };
        let s = Snapshot { disks: vec![disk("nvme0n1", &["/boot/efi", "/"]), disk("sda", &["/media/user/Backup"]), disk("sdb", &[])], nics: vec![nic("a"), nic("b")], ..Snapshot::default() };
        let all = items(&s, &Settings::default(), true, &Kind::Cpu);
        assert_eq!(all[2..].iter().map(|i| i.title.as_str()).collect::<Vec<_>>(), ["Disk 0 (/)", "Disk 1 (Backup)", "Disk 2", "Ethernet", "Ethernet 2"]);
        assert!(kinds(&s, &Settings::default()).iter().eq(all.iter().map(|i| &i.kind)));
    }
    #[test]
    fn a_hidden_card_leaves_the_others_their_numbers() {
        let gpu = |id: &str, name: &str, location: &str, npu| Gpu { id: id.into(), name: name.into(), location: location.into(), npu, ..Gpu::default() };
        let s = Snapshot { gpus: vec![gpu("card0", "A", "0000:01:00.0", false), gpu("card1", "B", "", false), gpu("accel0", "C", "0000:02:00.0", true)], ..Snapshot::default() };
        let shown = |hidden: &[&str]| {
            let set = Settings { hidden_gpus: hidden.iter().map(|h| h.to_string()).collect(), ..Settings::default() };
            let all = items(&s, &set, true, &Kind::Cpu);
            assert!(kinds(&s, &set).iter().eq(all.iter().map(|i| &i.kind)));
            all[2..].iter().map(|i| i.title.clone()).collect::<Vec<_>>()
        };
        assert_eq!(shown(&[]), ["GPU 0", "GPU 1", "NPU 0"]);
        assert_eq!(shown(&["0000:01:00.0", "0000:02:00.0"]), ["GPU 1", "NPU 0"], "by its place, and only graphics cards");
        assert_eq!(shown(&["B"]), ["GPU 0", "NPU 0"], "by its name where it has no place");
    }
    #[test]
    fn speeds_and_their_scale_are_easy_to_read() {
        assert_eq!([0.0, 60.0, 2_488.0, 525_000.0, 312_500_000.0].map(|b| rate(b, false)), ["0 Kbps", "0 Kbps", "19.9 Kbps", "4.2 Mbps", "2.5 Gbps"]);
        assert_eq!(rate(2048.0, true), "2.00 KB/s");
        let n = Nic { id: "a".into(), s_down: Series::from([525_000.0]), ..Nic::default() };
        let s = Snapshot { nics: vec![n], ..Snapshot::default() };
        assert_eq!(items(&s, &Settings::default(), true, &Kind::Cpu)[2].graphs[0].right, "5.0 Mbps");
        let d = Disk { id: "sda".into(), s_read: Series::from([40e6]), ..Disk::default() };
        let s = Snapshot { disks: vec![d], ..Snapshot::default() };
        assert_eq!(items(&s, &Settings::default(), true, &Kind::Disk("sda".into()))[2].graphs[1].right, "50 MB/s");
    }
    #[test]
    fn times_are_written_as_in_the_original() {
        assert_eq!([1000, 500, 4000, 0].map(span), ["60 seconds", "30 seconds", "4 minutes", "60 seconds"]);
        assert_eq!(uptime(2 * 86400 + 3 * 3600 + 312), "2:03:05:12");
    }
    #[test]
    fn a_copy_has_every_number_without_the_colons() {
        let s = cores(2, "");
        let t = text(&items(&s, &Settings::default(), true, &Kind::Cpu)[0]);
        assert!(t.starts_with("CPU\n") && t.contains("\nUtilization\t0%\n") && t.contains("\nSockets\t0\n"), "{t}");
    }
    #[test]
    fn a_card_without_engines_shows_its_load() {
        let g = Gpu { id: "x".into(), s_load: Series::from([1.0]), ..Gpu::default() };
        let s = Snapshot {
            gpus: vec![g.clone(), Gpu { id: "n".into(), npu: true, ..g.clone() }, Gpu { id: "y".into(), engines: vec![("3D".into(), 1.0, Series::new()), ("Copy".into(), 0.0, Series::new())], ..g }],
            ..Snapshot::default()
        };
        let titles = items(&s, &Settings::default(), true, &Kind::Gpu("y".into()));
        assert_eq!(titles[2..].iter().map(|i| i.title.as_str()).collect::<Vec<_>>(), ["GPU 0", "NPU 0", "GPU 1"]);
        assert_eq!((titles[4].form, titles[4].graphs.len()), (Form::Grid, 2));
        assert_eq!(items(&s, &Settings::default(), true, &Kind::Gpu("x".into()))[2].graphs.len(), 1);
    }
}
