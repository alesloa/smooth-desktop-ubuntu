//! Groups with headings: by the letter, the day, the type or the size.
use super::{natural, GroupBy};
use crate::Entry;
use smooth_kit::{glib, t};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

/// The group something is in: a number to sort the groups by, and its heading.
pub fn group(e: &Entry, by: GroupBy) -> (i64, String) {
    let n = number(e, by);
    let heading = match by {
        GroupBy::None => String::new(),
        GroupBy::Name => letters(n).into(),
        GroupBy::Modified => day(n).into(),
        GroupBy::Type => kind(e).text.to_string(),
        GroupBy::Size => size(n).into(),
    };
    (n, heading)
}
pub(super) fn number(e: &Entry, by: GroupBy) -> i64 {
    match by {
        GroupBy::None => 0,
        GroupBy::Name => match e.name.chars().next().map(natural::fold) {
            Some('0'..='9') => 0,
            Some('a'..='h') => 1,
            Some('i'..='p') => 2,
            Some('q'..='z') => 3,
            _ => 4,
        },
        GroupBy::Modified => bucket(e.modified, &bounds()),
        GroupBy::Type => kind(e).number,
        GroupBy::Size if e.folder => 0,
        GroupBy::Size => match e.size {
            0 => 1,
            1..0x4000 => 2,
            0x4000..0x10_0000 => 3,
            0x10_0000..0x800_0000 => 4,
            0x800_0000..0x4000_0000 => 5,
            0x4000_0000..0x1_0000_0000 => 6,
            _ => 7,
        },
    }
}
fn letters(n: i64) -> &'static str {
    match n {
        0 => "0 – 9",
        1 => "A – H",
        2 => "I – P",
        3 => "Q – Z",
        _ => t!("Другие", "Other", de: "Andere", es: "Otros", fr: "Autres", pl: "Inne", it: "Altri", pt: "Outros", uk: "Інші", tr: "Diğer", ja: "その他", zh: "其他"),
    }
}
fn size(n: i64) -> &'static str {
    match n {
        0 => t!("Папки", "Folders", de: "Ordner", es: "Carpetas", fr: "Dossiers", pl: "Foldery", it: "Cartelle", pt: "Pastas", uk: "Папки", tr: "Klasörler", ja: "フォルダー", zh: "文件夹"),
        1 => {
            t!("Пустые (0 КБ)", "Empty (0 KB)", de: "Leer (0 KB)", es: "Vacío (0 KB)", fr: "Vide (0 Ko)", pl: "Puste (0 KB)", it: "Vuoto (0 KB)", pt: "Vazio (0 KB)", uk: "Порожні (0 КБ)", tr: "Boş (0 KB)", ja: "空 (0 KB)", zh: "空 (0 KB)")
        }
        2 => {
            t!("Крошечные (0–16 КБ)", "Tiny (0 – 16 KB)", de: "Winzig (0 – 16 KB)", es: "Diminuto (0 – 16 KB)", fr: "Minuscule (0 – 16 Ko)", pl: "Bardzo małe (0 – 16 KB)", it: "Minuscolo (0 – 16 KB)", pt: "Minúsculo (0 – 16 KB)", uk: "Крихітні (0–16 КБ)", tr: "Çok küçük (0 – 16 KB)", ja: "極小 (0 ～ 16 KB)", zh: "极小 (0 - 16 KB)")
        }
        3 => {
            t!("Маленькие (16 КБ – 1 МБ)", "Small (16 KB – 1 MB)", de: "Klein (16 KB – 1 MB)", es: "Pequeño (16 KB – 1 MB)", fr: "Petit (16 Ko – 1 Mo)", pl: "Małe (16 KB – 1 MB)", it: "Piccolo (16 KB – 1 MB)", pt: "Pequeno (16 KB – 1 MB)", uk: "Малі (16 КБ – 1 МБ)", tr: "Küçük (16 KB – 1 MB)", ja: "小 (16 KB ～ 1 MB)", zh: "小 (16 KB - 1 MB)")
        }
        4 => {
            t!("Средние (1–128 МБ)", "Medium (1 – 128 MB)", de: "Mittel (1 – 128 MB)", es: "Mediano (1 – 128 MB)", fr: "Moyen (1 – 128 Mo)", pl: "Średnie (1 – 128 MB)", it: "Medio (1 – 128 MB)", pt: "Médio (1 – 128 MB)", uk: "Середні (1–128 МБ)", tr: "Orta (1 – 128 MB)", ja: "中 (1 ～ 128 MB)", zh: "中 (1 - 128 MB)")
        }
        5 => {
            t!("Большие (128 МБ – 1 ГБ)", "Large (128 MB – 1 GB)", de: "Groß (128 MB – 1 GB)", es: "Grande (128 MB – 1 GB)", fr: "Grand (128 Mo – 1 Go)", pl: "Duże (128 MB – 1 GB)", it: "Grande (128 MB – 1 GB)", pt: "Grande (128 MB – 1 GB)", uk: "Великі (128 МБ – 1 ГБ)", tr: "Büyük (128 MB – 1 GB)", ja: "大 (128 MB ～ 1 GB)", zh: "大 (128 MB - 1 GB)")
        }
        6 => {
            t!("Огромные (1–4 ГБ)", "Huge (1 – 4 GB)", de: "Sehr groß (1 – 4 GB)", es: "Enorme (1 – 4 GB)", fr: "Énorme (1 – 4 Go)", pl: "Ogromne (1 – 4 GB)", it: "Enorme (1 – 4 GB)", pt: "Enorme (1 – 4 GB)", uk: "Величезні (1–4 ГБ)", tr: "Çok büyük (1 – 4 GB)", ja: "特大 (1 ～ 4 GB)", zh: "巨大 (1 - 4 GB)")
        }
        _ => {
            t!("Гигантские (> 4 ГБ)", "Gigantic (> 4 GB)", de: "Riesig (> 4 GB)", es: "Gigantesco (> 4 GB)", fr: "Gigantesque (> 4 Go)", pl: "Gigantyczne (> 4 GB)", it: "Gigantesco (> 4 GB)", pt: "Gigantesco (> 4 GB)", uk: "Гігантські (> 4 ГБ)", tr: "Devasa (> 4 GB)", ja: "巨大 (> 4 GB)", zh: "特大 (> 4 GB)")
        }
    }
}
fn day(n: i64) -> &'static str {
    match [
        t!("Сегодня", "Today", ar: "اليوم", ja: "今日", pt: "Hoje", zh: "今天", es: "Hoy", de: "Heute", fr: "Aujourd’hui", tr: "Bugün", tw: "今天", uk: "Сьогодні", pl: "Dzisiaj"),
        t!("Вчера", "Yesterday", ar: "أمس", ja: "昨日", pt: "Ontem", zh: "昨天", es: "Ayer", de: "Gestern", fr: "Hier", tr: "Dün", tw: "昨天", uk: "Учора", pl: "Wczoraj"),
        t!("Ранее на этой неделе", "Earlier this week", ar: "في وقت سابق من هذا الأسبوع", ja: "今週", pt: "No início desta semana", zh: "本周早些时候", es: "Anteriormente esta semana", de: "Früher in dieser Woche", fr: "Plus tôt cette semaine", tr: "Bu hafta", tw: "本週較早", uk: "Раніше цього тижня", pl: "Wcześniej w tym tygodniu"),
        t!("На прошлой неделе", "Last week", ar: "الأسبوع الماضي", ja: "先週", pt: "Semana passada", zh: "上周", es: "La semana pasada", de: "Letzte Woche", fr: "La semaine dernière", tr: "Geçen hafta", tw: "上週", uk: "Минулого тижня", pl: "W zeszłym tygodniu"),
        t!("Ранее в этом месяце", "Earlier this month", ar: "في وقت سابق من هذا الشهر", ja: "今月", pt: "No início deste mês", zh: "本月早些时候", es: "Anteriormente este mes", de: "Früher in diesem Monat", fr: "Plus tôt ce mois-ci", tr: "Bu ay", tw: "本月較早", uk: "Раніше цього місяця", pl: "Wcześniej w tym miesiącu"),
        t!("В прошлом месяце", "Last month", ar: "الشهر الماضي", ja: "先月", pt: "Mês passado", zh: "上个月", es: "El mes pasado", de: "Letzter Monat", fr: "Le mois dernier", tr: "Geçen ay", tw: "上個月", uk: "Минулого місяця", pl: "W zeszłym miesiącu"),
        t!("Ранее в этом году", "Earlier this year", ar: "في وقت سابق من هذا العام", ja: "今年", pt: "No início deste ano", zh: "今年早些时候", es: "Anteriormente este año", de: "Früher in diesem Jahr", fr: "Plus tôt cette année", tr: "Bu yıl", tw: "今年較早", uk: "Раніше цього року", pl: "Wcześniej w tym roku"),
        t!("Давно", "A long time ago", ar: "منذ زمن طويل", ja: "ずっと前", pt: "Há muito tempo", zh: "很久以前", es: "Hace mucho tiempo", de: "Vor langer Zeit", fr: "Il y a longtemps", tr: "Uzun zaman önce", tw: "很久以前", uk: "Давно", pl: "Dawno temu"),
    ]
    .get(n as usize)
    {
        Some(s) => s,
        None => "",
    }
}

/// When the groups of dates begin, the newest first: today, yesterday, this week, last week, this month, last month, this year.
#[derive(Clone, Copy, Debug)]
struct Bounds {
    from: [i64; 7],
    /// Midnight: then they are others.
    until: i64,
}
fn bucket(time: i64, b: &Bounds) -> i64 {
    b.from.iter().position(|from| time >= *from).unwrap_or(7) as i64
}
fn bounds() -> Bounds {
    thread_local!(static NOW: Cell<Option<Bounds>> = const { Cell::new(None) });
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    if let Some(b) = NOW.get().filter(|b| (b.from[0]..b.until).contains(&now)) {
        return b;
    }
    let b = glib::DateTime::from_unix_local(now).ok().and_then(|d| bounds_at(&d, first_day())).unwrap_or(Bounds { from: [i64::MAX; 7], until: 0 });
    NOW.set(Some(b));
    b
}
/// `first` is the day a week begins with: 1 is Monday, 7 is Sunday.
fn bounds_at(now: &glib::DateTime, first: i32) -> Option<Bounds> {
    let (y, m, d) = now.ymd();
    let start = |y: i32, m: i32, d: i32| glib::DateTime::new(&now.timezone(), y, m, d, 0, 0, 0.0).ok();
    let today = start(y, m, d)?;
    let back = |days: i32| {
        let (y, m, d) = today.add_days(-days).ok()?.ymd();
        start(y, m, d)
    };
    let week = (now.day_of_week() - first).rem_euclid(7);
    let last_month = if m == 1 { start(y - 1, 12, 1) } else { start(y, m - 1, 1) };
    let from = [Some(today.clone()), back(1), back(week), back(week + 7), start(y, m, 1), last_month, start(y, 1, 1)];
    let mut unix = [0; 7];
    for (u, d) in unix.iter_mut().zip(from) {
        *u = d?.to_unix();
    }
    Some(Bounds { from: unix, until: back(-1)?.to_unix() })
}
/// What the country of the user begins its weeks with.
fn first_day() -> i32 {
    const FIRST_WEEKDAY: libc::nl_item = 0x20068;
    const WEEK_1STDAY: libc::nl_item = 0x20066;
    // SAFETY: the first answers with a pointer to one byte, the second with a number in place of the pointer.
    let (day, from) = unsafe {
        let p = libc::nl_langinfo(FIRST_WEEKDAY);
        (if p.is_null() { 1 } else { *p as i32 }, libc::nl_langinfo(WEEK_1STDAY) as usize as u32)
    };
    // `day` counts from a Sunday (1997-11-30) or a Monday (1997-12-01).
    let sunday = from != 19971201;
    (day - 1 - i32::from(sunday)).rem_euclid(7) + 1
}

/// The type as the list shows it, and how it is sorted.
pub(super) struct Kind {
    text: Arc<str>,
    key: String,
    number: i64,
}
/// Finding a description reads files, and there are few types and many files.
pub(super) fn kind(e: &Entry) -> Rc<Kind> {
    type Key = (Arc<str>, String, bool);
    thread_local!(static ALL: RefCell<HashMap<Key, Rc<Kind>>> = RefCell::default());
    let key: Key = (e.mime.clone(), e.ending(), e.link.is_some());
    if let Some(k) = ALL.with_borrow(|a| a.get(&key).cloned()) {
        return k;
    }
    let text: Arc<str> = crate::info::kind(e).into();
    let fold: String = text.chars().map(natural::fold).collect();
    let k = Rc::new(Kind { number: if e.folder { 0 } else { rank(&fold) }, text, key: fold });
    ALL.with_borrow_mut(|a| a.insert(key, k.clone()));
    k
}
pub(super) fn kind_key(e: &Entry) -> (String, String) {
    (kind(e).key.clone(), e.ending())
}
/// Eight letters as a number, and a sum of the rest so that two types never share one.
fn rank(text: &str) -> i64 {
    let letter = |c: char| match c {
        '0'..='9' => c as i64 - 47,
        'a'..='z' => c as i64 - 86,
        _ if c.is_ascii() => 0,
        // The small letters of an alphabet lie in a row; from 0x430 on it is the Cyrillic one.
        _ => 37 + (c as i64 - 0x430).rem_euclid(27),
    };
    let head = text.chars().chain(std::iter::repeat(' ')).take(8).fold(0, |n, c| n * 64 + letter(c));
    let sum = text.bytes().fold(7u32, |n, b| n.wrapping_mul(31).wrapping_add(b.into()));
    1 + (head << 14 | i64::from(sum & 0x3fff))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entry::mime;

    #[test]
    fn date_groups_follow_the_calendar() {
        let at = |y, m, d, h| glib::DateTime::from_utc(y, m, d, h, 0, 0.0).unwrap();
        let day = |b: &Bounds, y, m, d| bucket(at(y, m, d, 12).to_unix(), b);
        // A Wednesday.
        let b = bounds_at(&at(2026, 7, 15, 9), 1).unwrap();
        let days = [
            (2026, 7, 16),
            (2026, 7, 15),
            (2026, 7, 14),
            (2026, 7, 13),
            (2026, 7, 12),
            (2026, 7, 6),
            (2026, 7, 5),
            (2026, 7, 1),
            (2026, 6, 30),
            (2026, 6, 1),
            (2026, 5, 31),
            (2026, 1, 1),
            (2025, 12, 31),
        ];
        assert_eq!(days.map(|(y, m, d)| day(&b, y, m, d)), [0, 0, 1, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7]);
        assert_eq!(b.until, at(2026, 7, 16, 0).to_unix());
        // A week that begins on Sunday has one more day.
        let b = bounds_at(&at(2026, 7, 15, 9), 7).unwrap();
        assert_eq!([(2026, 7, 12), (2026, 7, 11), (2026, 7, 5), (2026, 7, 4)].map(|(y, m, d)| day(&b, y, m, d)), [2, 3, 3, 4]);
        // In January, last month is of last year.
        let b = bounds_at(&at(2026, 1, 20, 9), 1).unwrap();
        assert_eq!([(2026, 1, 2), (2025, 12, 31), (2025, 12, 1), (2025, 11, 30)].map(|(y, m, d)| day(&b, y, m, d)), [4, 5, 5, 7]);
        assert!((1..=7).contains(&first_day()));
    }
    #[test]
    fn headings() {
        let e = |name: &str, size| Entry { name: name.into(), mime: mime(name, false), size, ..Entry::default() };
        let of = |name: &str, size, by| group(&e(name, size), by).1;
        assert_eq!([of("Élan", 0, GroupBy::Name), of("7up", 0, GroupBy::Name), of("zoo", 0, GroupBy::Name), of("_x", 0, GroupBy::Name)], ["A – H", "0 – 9", "Q – Z", "Other"]);
        assert_eq!(
            [of("a", 0, GroupBy::Size), of("a", 16383, GroupBy::Size), of("a", 2 << 20, GroupBy::Size), of("a", 5 << 30, GroupBy::Size)],
            ["Empty (0 KB)", "Tiny (0 – 16 KB)", "Medium (1 – 128 MB)", "Gigantic (> 4 GB)"]
        );
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        assert_eq!(group(&Entry { modified: now, ..e("a", 0) }, GroupBy::Modified), (0, "Today".into()));
        assert_eq!(group(&Entry { modified: 5, ..e("a", 0) }, GroupBy::Modified), (7, "A long time ago".into()));
        let (jpg, png, dir) = (group(&e("a.jpg", 0), GroupBy::Type), group(&e("a.png", 0), GroupBy::Type), group(&Entry { folder: true, mime: mime("", true), ..e("a", 0) }, GroupBy::Type));
        assert!(dir.0 < jpg.0 && jpg.0 < png.0 && jpg.1 != png.1, "{dir:?} {jpg:?} {png:?}");
    }
    #[test]
    fn types_keep_their_order_as_numbers() {
        let v = ["7-zip archive", "html document", "jpeg image", "opendocument text", "png image", "документ", "изображение"];
        assert!(v.windows(2).all(|w| rank(w[0]) < rank(w[1])));
        assert_ne!(rank("opendocument text"), rank("opendocument spreadsheet"));
        assert!(rank("яяяяяяяяяя") > 0);
    }
}
