//! What can be typed into the search: words, `*` and `?`, and what stands before a colon.
use smooth_kit::{glib, t};

/// Small letters without their accents, so that `zrodlo` finds `Źródło`, also when a Mac wrote the name.
pub fn plain(s: &str) -> String {
    if s.is_ascii() {
        return s.to_ascii_lowercase();
    }
    s.chars().filter(|c| !('\u{300}'..='\u{36f}').contains(c)).map(smooth_core::search::fold).collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    All,
    Apps,
    Files,
    Folders,
}
/// From the first to the last, both count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub from: i64,
    pub to: i64,
}
impl Range {
    pub fn has(&self, v: i64) -> bool {
        (self.from..=self.to).contains(&v)
    }
    fn both(self, o: Range) -> Range {
        Range { from: self.from.max(o.from), to: self.to.min(o.to) }
    }
}

/// A question, taken apart.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Want {
    pub kind: Kind,
    /// Without the first dot. One of them is enough.
    pub endings: Vec<String>,
    /// All of them have to be in the name, in any order.
    pub words: Vec<String>,
    /// With `*` or `?`: each has to be the whole name.
    pub patterns: Vec<String>,
    /// The words and patterns as they were typed, for names with spaces such as `photo (*).jpg`.
    pub whole: String,
    /// All of them have to be in the file, in any order.
    pub content: Vec<String>,
    pub size: Option<Range>,
    pub date: Option<Range>,
}

/// Splits at spaces. What is between quotes stays together, and is taken as it is: then the second is true.
fn parts(text: &str) -> Vec<(String, bool)> {
    let (mut all, mut now, mut quoted, mut inside) = (vec![], String::new(), false, false);
    for c in text.chars() {
        match c {
            '"' | '“' | '”' | '„' => (inside, quoted) = (!inside, true),
            c if c.is_whitespace() && !inside => {
                if !now.is_empty() {
                    all.push((std::mem::take(&mut now), quoted));
                }
                quoted = false;
            }
            c => now.push(c),
        }
    }
    if !now.is_empty() {
        all.push((now, quoted));
    }
    all
}

impl Want {
    pub fn parse(text: &str) -> Want {
        let mut w = Want::default();
        let mut whole = vec![];
        let mut all = parts(text.trim()).into_iter().peekable();
        while let Some((part, quoted)) = all.next() {
            let Some((key, mut value)) = part.split_once(':').and_then(|(k, v)| Some((key(k)?, v.to_string()))) else {
                whole.push(part.clone());
                w.name(&part, quoted);
                continue;
            };
            // `file:///a.txt` is an address.
            if value.starts_with("//") {
                whole.push(part.clone());
                w.name(&part, quoted);
                continue;
            }
            // `size: >10mb`
            if value.is_empty() && matches!(key, Key::Text | Key::Size | Key::Date | Key::Ending) {
                value = all.next().map_or(String::new(), |p| p.0);
            }
            match key {
                Key::Kind(k) => w.kind = k,
                Key::Dot(e) => {
                    w.kind = Kind::Files;
                    w.endings.push(e);
                }
                Key::Ending => {
                    w.kind = Kind::Files;
                    w.endings.extend(value.split([';', ',']).map(|e| plain(e.trim_start_matches(['*', '.']))).filter(|e| !e.is_empty()));
                    continue;
                }
                Key::Text => {
                    if !value.is_empty() {
                        w.content.push(value);
                    }
                    continue;
                }
                Key::Size | Key::Date => {
                    let range = if matches!(key, Key::Size) { size(&value) } else { date(&value) };
                    // What makes no sense finds nothing, and does not find everything.
                    let range = range.unwrap_or(Range { from: 1, to: 0 });
                    let to = if matches!(key, Key::Size) { &mut w.size } else { &mut w.date };
                    *to = Some(to.map_or(range, |r| r.both(range)));
                    continue;
                }
            }
            if !value.is_empty() {
                whole.push(value.clone());
                w.name(&value, quoted);
            }
        }
        w.whole = plain(&whole.join(" "));
        w
    }
    fn name(&mut self, part: &str, quoted: bool) {
        let part = plain(part);
        if part.contains(['*', '?']) && !quoted {
            self.patterns.push(part)
        } else {
            self.words.push(part)
        }
    }
    /// There is nothing to look for.
    pub fn empty(&self) -> bool {
        self.kind == Kind::All && self.any_name() && self.content.is_empty() && self.size.is_none() && self.date.is_none()
    }
    /// The name does not matter.
    pub fn any_name(&self) -> bool {
        self.words.is_empty() && self.patterns.is_empty() && self.endings.is_empty()
    }
    /// A name as `plain` gives it.
    pub fn fits(&self, name: &str, folder: bool) -> bool {
        let kind = match self.kind {
            Kind::All => true,
            Kind::Apps => false,
            Kind::Files => !folder,
            Kind::Folders => folder,
        };
        let size = self.size.is_none() && self.content.is_empty() || !folder;
        let ending = || self.endings.is_empty() || self.endings.iter().any(|e| name.strip_suffix(e.as_str()).is_some_and(|n| n.ends_with('.')));
        let words = || self.words.iter().all(|w| name.contains(w.as_str())) && self.patterns.iter().all(|p| matches(name, p));
        kind && size && ending() && (words() || (!self.patterns.is_empty() && matches(name, &self.whole)))
    }
    /// How good a name is, less is better: the name itself, its beginning, the beginnings of words in it, somewhere in it.
    pub fn rank(&self, name: &str) -> u8 {
        if self.words.is_empty() {
            return 0;
        }
        let whole = self.words.join(" ");
        if name == whole || name.rsplit_once('.').is_some_and(|n| n.0 == whole) {
            return 0;
        }
        if name.starts_with(&whole) {
            return 1;
        }
        let begins = |w: &String| name.match_indices(w.as_str()).any(|(i, _)| !name[..i].chars().next_back().is_some_and(char::is_alphanumeric));
        if self.words.iter().all(begins) {
            2
        } else {
            3
        }
    }
    /// Pieces that are in every name that fits, for an index that knows no patterns.
    pub fn pieces(&self) -> Vec<&str> {
        let longest = self.patterns.iter().filter_map(|p| p.split(['*', '?']).max_by_key(|s| s.len()));
        self.words.iter().map(String::as_str).chain(longest).filter(|p| !p.is_empty()).collect()
    }
    /// The same keys on the other keyboard: `сфкпщ` is `cargo`. Nothing if that makes no difference.
    pub fn other_keys(&self) -> Option<Want> {
        if self.words.is_empty() || !self.patterns.is_empty() {
            return None;
        }
        let words: Vec<String> = self.words.iter().map(|w| plain(&flip(w))).collect();
        (words != self.words).then(|| Want { whole: words.join(" "), words, ..self.clone() })
    }
}

enum Key {
    Kind(Kind),
    /// `.pdf:`
    Dot(String),
    Ending,
    Text,
    Size,
    Date,
}
/// Understood in English and in the language in use.
fn key(k: &str) -> Option<Key> {
    if let Some(end) = k.strip_prefix('.') {
        let whole = !end.is_empty() && end.chars().count() <= 12 && end.chars().all(|c| c.is_alphanumeric() || "._-+".contains(c));
        return whole.then(|| Key::Dot(plain(end)));
    }
    let k = plain(k);
    let is = |english: &[&str], own: &[&str]| english.contains(&k.as_str()) || own.iter().any(|o| plain(o) == k);
    Some(match () {
        _ if is(
            &["app", "apps"],
            &[
                t!("приложение", "app", de: "programm", es: "aplicación", fr: "appli", pl: "program", pt: "aplicativo", it: "app", uk: "програма", tr: "uygulama", ja: "アプリ", zh: "应用", tw: "應用程式", ko: "앱", ar: "تطبيق"),
            ],
        ) =>
        {
            Key::Kind(Kind::Apps)
        }
        _ if is(
            &["file", "files"],
            &[
                t!("файл", "file", de: "datei", es: "archivo", fr: "fichier", pl: "plik", pt: "arquivo", it: "file", uk: "файл", tr: "dosya", ja: "ファイル", zh: "文件", tw: "檔案", ko: "파일", ar: "ملف"),
            ],
        ) =>
        {
            Key::Kind(Kind::Files)
        }
        _ if is(
            &["folder", "folders"],
            &[
                t!("папка", "folder", de: "ordner", es: "carpeta", fr: "dossier", pl: "folder", pt: "pasta", it: "cartella", uk: "тека", tr: "klasör", ja: "フォルダー", zh: "文件夹", tw: "資料夾", ko: "폴더", ar: "مجلد"),
            ],
        ) =>
        {
            Key::Kind(Kind::Folders)
        }
        _ if is(
            &["text", "content", "contents"],
            &[t!("текст", "text", de: "inhalt", es: "texto", fr: "texte", pl: "tekst", pt: "texto", it: "testo", uk: "текст", tr: "metin", ja: "内容", zh: "内容", tw: "內容", ko: "내용", ar: "نص")],
        ) =>
        {
            Key::Text
        }
        _ if is(
            &["size"],
            &[
                t!("размер", "size", de: "größe", es: "tamaño", fr: "taille", pl: "rozmiar", pt: "tamanho", it: "dimensione", uk: "розмір", tr: "boyut", ja: "サイズ", zh: "大小", tw: "大小", ko: "크기", ar: "حجم"),
            ],
        ) =>
        {
            Key::Size
        }
        _ if is(
            &["date", "modified", "datemodified"],
            &[t!("дата", "date", de: "datum", es: "fecha", fr: "date", pl: "data", pt: "data", it: "data", uk: "дата", tr: "tarih", ja: "日付", zh: "日期", tw: "日期", ko: "날짜", ar: "تاريخ")],
        ) =>
        {
            Key::Date
        }
        _ if is(&["ext", "type"], &[]) => Key::Ending,
        _ => return None,
    })
}

/// `>10mb`, `<=2gb`, `10mb..1gb`, `300kb`, and the words Windows has for them.
fn size(s: &str) -> Option<Range> {
    const K: i64 = 1024;
    const M: i64 = K * K;
    let words = [
        ("empty", 0, 0),
        ("tiny", 1, 16 * K),
        ("small", 16 * K + 1, M),
        ("medium", M + 1, 128 * M),
        ("large", 128 * M + 1, 1024 * M),
        ("huge", 1024 * M + 1, 4096 * M),
        ("gigantic", 4096 * M + 1, i64::MAX),
    ];
    let low = s.to_lowercase();
    if let Some(w) = words.iter().find(|w| w.0 == low) {
        return Some(Range { from: w.1, to: w.2 });
    }
    compared(&low, |s| {
        let end = s.find(|c: char| c.is_alphabetic()).unwrap_or(s.len());
        let (number, unit) = (s[..end].trim().replace(',', "."), s[end..].trim());
        let v: f64 = number.parse().ok()?;
        let times = match unit {
            "" | "b" | "б" => 1,
            "k" | "kb" | "kib" | "к" | "кб" => K,
            "m" | "mb" | "mib" | "м" | "мб" => M,
            "g" | "gb" | "gib" | "г" | "гб" => K * M,
            "t" | "tb" | "tib" | "т" | "тб" => M * M,
            _ => return None,
        } as f64;
        // Without a sign it is what is shown as this number: 10 MB goes from 9.5 to 10.5.
        let half = if times == 1.0 { 0.0 } else { 0.5 / 10f64.powi(number.split_once('.').map_or(0, |n| n.1.len()) as i32) };
        Some((Range { from: ((v - half).max(0.0) * times) as i64, to: ((v + half) * times) as i64 }, (v * times) as i64, (v * times) as i64))
    })
}
/// `value` gives what it is without a sign, and what it is as a beginning and as an end.
fn compared(s: &str, value: impl Fn(&str) -> Option<(Range, i64, i64)>) -> Option<Range> {
    if let Some((a, b)) = s.split_once("..") {
        let from = if a.is_empty() { i64::MIN } else { value(a)?.1 };
        return Some(Range { from, to: if b.is_empty() { i64::MAX } else { value(b)?.2 } });
    }
    let after = |sign: &str| s.strip_prefix(sign).map(|s| value(s.trim()));
    if let Some(v) = after(">=") {
        return Some(Range { from: v?.1, to: i64::MAX });
    }
    if let Some(v) = after("<=") {
        return Some(Range { from: i64::MIN, to: v?.2 });
    }
    if let Some(v) = after(">") {
        return Some(Range { from: v?.2.saturating_add(1), to: i64::MAX });
    }
    if let Some(v) = after("<") {
        return Some(Range { from: i64::MIN, to: v?.1.saturating_sub(1) });
    }
    value(s.strip_prefix('=').unwrap_or(s)).map(|v| v.0)
}

/// `today`, `yesterday`, `week`, `last week`, `2026`, `2026-05`, `2026-05-17`, and each with a sign before it.
fn date(s: &str) -> Option<Range> {
    date_from(&s.to_lowercase(), &glib::DateTime::now_local().ok()?)
}
fn date_from(s: &str, now: &glib::DateTime) -> Option<Range> {
    let midnight = |d: &glib::DateTime| glib::DateTime::from_local(d.year(), d.month(), d.day_of_month(), 0, 0, 0.0).ok();
    let today = midnight(now)?;
    let days = |d: &glib::DateTime, n: i32| midnight(&d.add_days(n).ok()?);
    let until = |from: glib::DateTime, to: glib::DateTime| Some(Range { from: from.to_unix(), to: to.to_unix() - 1 });
    let first = |y: i32, m: i32| glib::DateTime::from_local(y, m, 1, 0, 0, 0.0).ok();
    compared(s, |s| {
        let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
        let week = days(&today, 1 - today.day_of_week())?;
        let month = first(now.year(), now.month())?;
        let is = |english: &[&str], own: &str| english.contains(&s.as_str()) || s == own.replace(' ', "");
        let r = match () {
            _ if is(
                &["today"],
                t!("сегодня", "today", de: "heute", es: "hoy", fr: "aujourd’hui", pl: "dzisiaj", pt: "hoje", it: "oggi", uk: "сьогодні", tr: "bugün", ja: "今日", zh: "今天", tw: "今天"),
            ) =>
            {
                until(today.clone(), days(&today, 1)?)
            }
            _ if is(
                &["yesterday"],
                t!("вчера", "yesterday", de: "gestern", es: "ayer", fr: "hier", pl: "wczoraj", pt: "ontem", it: "ieri", uk: "учора", tr: "dün", ja: "昨日", zh: "昨天", tw: "昨天"),
            ) =>
            {
                until(days(&today, -1)?, today.clone())
            }
            _ if is(
                &["week", "thisweek"],
                t!("неделя", "week", de: "woche", es: "semana", fr: "semaine", pl: "tydzień", pt: "semana", it: "settimana", uk: "тиждень", tr: "hafta", ja: "今週", zh: "本周", tw: "本週"),
            ) =>
            {
                until(week.clone(), days(&week, 7)?)
            }
            _ if is(&["lastweek"], "lastweek") => until(days(&week, -7)?, week.clone()),
            _ if is(
                &["month", "thismonth"],
                t!("месяц", "month", de: "monat", es: "mes", fr: "mois", pl: "miesiąc", pt: "mês", it: "mese", uk: "місяць", tr: "ay", ja: "今月", zh: "本月", tw: "本月"),
            ) =>
            {
                until(month.clone(), month.add_months(1).ok()?)
            }
            _ if is(&["lastmonth"], "lastmonth") => until(month.add_months(-1).ok()?, month.clone()),
            _ if is(&["year", "thisyear"], t!("год", "year", de: "jahr", es: "año", fr: "année", pl: "rok", pt: "ano", it: "anno", uk: "рік", tr: "yıl", ja: "今年", zh: "今年", tw: "今年")) => {
                until(first(now.year(), 1)?, first(now.year() + 1, 1)?)
            }
            _ if is(&["lastyear"], "lastyear") => until(first(now.year() - 1, 1)?, first(now.year(), 1)?),
            _ => {
                // 2026-05-17, 17.05.2026 and 2026/5.
                let mut n: Vec<i32> = s.split(['-', '/', '.']).map(|n| n.parse().ok()).collect::<Option<_>>()?;
                if n.last().is_some_and(|y| *y > 999) && n.len() > 1 {
                    n.reverse();
                }
                if !(1900..=2200).contains(n.first()?) {
                    return None;
                }
                match n[..] {
                    [y] => until(first(y, 1)?, first(y + 1, 1)?),
                    [y, m] => until(first(y, m)?, first(y, m)?.add_months(1).ok()?),
                    [y, m, d] => {
                        let day = glib::DateTime::from_local(y, m, d, 0, 0, 0.0).ok()?;
                        until(day.clone(), days(&day, 1)?)
                    }
                    _ => None,
                }
            }
        }?;
        Some((r, r.from, r.to))
    })
}

/// `*` is any run of signs, also none, `?` is exactly one. Everything else is itself.
fn matches(name: &str, pattern: &str) -> bool {
    let (n, p): (Vec<char>, Vec<char>) = (name.chars().collect(), pattern.chars().collect());
    let (mut ni, mut pi) = (0, 0);
    // The last `*`, to try the rest again one sign later.
    let mut star: Option<(usize, usize)> = None;
    while ni < n.len() {
        if pi < p.len() && p[pi] == '*' {
            star = Some((pi, ni));
            pi += 1;
        } else if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            (ni, pi) = (ni + 1, pi + 1);
        } else if let Some((s, at)) = star {
            star = Some((s, at + 1));
            (pi, ni) = (s + 1, at + 1);
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|c| *c == '*')
}

/// The same keys typed in the other layout (QWERTY and ЙЦУКЕН).
fn flip(q: &str) -> String {
    const EN: &str = "qwertyuiop[]asdfghjkl;'zxcvbnm,.`";
    const RU: &str = "йцукенгшщзхъфывапролджэячсмитьбюё";
    let other = |c: char, from: &str, to: &str| from.chars().position(|x| x == c).and_then(|i| to.chars().nth(i));
    q.chars().map(|c| other(c, EN, RU).or_else(|| other(c, RU, EN)).unwrap_or(c)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fits(q: &str, name: &str) -> bool {
        Want::parse(q).fits(&plain(name), false)
    }
    #[test]
    fn a_word_before_a_colon_limits_the_search() {
        let w = Want::parse(" Apps: visual code ");
        assert_eq!((w.kind, w.words), (Kind::Apps, vec!["visual".to_string(), "code".into()]));
        let w = Want::parse(".EXE:chrome");
        assert_eq!((w.kind, w.endings, w.words), (Kind::Files, vec!["exe".to_string()], vec!["chrome".to_string()]));
        assert_eq!(Want::parse(".tar.gz:").endings, ["tar.gz"]);
        assert_eq!((Want::parse("file:a b").kind, Want::parse("folders:x").kind), (Kind::Files, Kind::Folders));
        for q in ["chrome", "10:30", "file:///C:/a.txt", "https://a.b", r"c:\x", ". :x", "note: this", ":x", ".:x"] {
            let w = Want::parse(q);
            assert!(w.kind == Kind::All && w.endings.is_empty() && !w.words.is_empty(), "{q}");
        }
        assert!(fits(".pdf:bill", "Bill 2026.PDF") && !fits(".pdf:bill", "bill.txt") && !fits(".pdf:", "pdf") && !fits(".pdf:", "a.notpdf"));
        assert!(!Want::parse(".pdf:").fits("a.pdf", true) && Want::parse("folder:").fits("a", true) && !Want::parse("app:a").fits("a", false));
        assert!(Want::parse("  ").empty() && !Want::parse(".pdf:").empty());
    }
    #[test]
    fn words_in_any_order_and_without_accents() {
        assert!(fits("2026 invoice", "Invoice March 2026.pdf") && !fits("2026 invoice", "Invoice 2025.pdf"));
        assert!(fits("zrodlo", "Źródło.txt") && fits("é", "cafe.txt") && fits("café", "CAFE\u{301}.txt"));
        assert!(fits("\"y r\"", "My Report") && !fits("\"y r\"", "myreport"));
    }
    #[test]
    fn stars_and_question_marks_are_for_the_whole_name() {
        for (q, name, yes) in [
            ("*.png", "Photo.PNG", true),
            ("*.png", "photo.png.bak", false),
            ("report_????.pdf", "report_2026.pdf", true),
            ("report_????.pdf", "report_26.pdf", false),
            ("*.*.txt", "a.b.c.txt", true),
            ("*", "readme", true),
            ("readme*", "readme", true),
            ("read?", "readme", false),
            ("фото*.png", "Фото 1.PNG", true),
            ("name (*).jpg", "name (1).jpg", true),
            ("name (*).jpg", "name 1.jpg", false),
            ("*.pdf bill", "the bill.pdf", true),
            ("*.pdf bill", "the letter.pdf", false),
            ("*a*b", "xaxxabb", true),
        ] {
            assert_eq!(fits(q, name), yes, "{q} {name}");
        }
    }
    #[test]
    fn sizes() {
        let r = |s: &str| size(s).map(|r| (r.from, r.to));
        assert_eq!(r(">10mb"), Some((10 * 1024 * 1024 + 1, i64::MAX)));
        assert_eq!(r("<=1,5 kb"), Some((i64::MIN, 1536)));
        assert_eq!(r("1k..2k"), Some((1024, 2048)));
        assert_eq!(r("10mb"), Some(((9.5 * 1048576.0) as i64, (10.5 * 1048576.0) as i64)));
        assert_eq!((r("100"), r("empty")), (Some((100, 100)), Some((0, 0))));
        assert_eq!((r("big"), r(">"), r("5 apples")), (None, None, None));
        let w = Want::parse("size: >1kb size:<2kb *.txt");
        assert_eq!(w.size, Some(Range { from: 1025, to: 2047 }));
        assert!(!Want::parse("size:nonsense").size.unwrap().has(0), "finds nothing");
    }
    #[test]
    fn dates() {
        // A Thursday.
        let now = glib::DateTime::from_local(2026, 5, 14, 15, 30, 0.0).unwrap();
        let at = |y, m, d, h| glib::DateTime::from_local(y, m, d, h, 0, 0.0).unwrap().to_unix();
        let has = |s: &str, t: i64| date_from(s, &now).unwrap().has(t);
        assert!(has("today", at(2026, 5, 14, 0)) && has("today", at(2026, 5, 14, 23)) && !has("today", at(2026, 5, 15, 0)));
        assert!(has("yesterday", at(2026, 5, 13, 9)) && !has("yesterday", at(2026, 5, 14, 0)));
        assert!(has("week", at(2026, 5, 11, 0)) && !has("week", at(2026, 5, 10, 23)) && has("last week", at(2026, 5, 10, 23)));
        assert!(has("2026", at(2026, 12, 31, 23)) && has("2026-05", at(2026, 5, 1, 0)) && !has("2026-05", at(2026, 6, 1, 0)));
        assert!(has("17.04.2026", at(2026, 4, 17, 12)) && has(">2026-05-01", at(2026, 5, 2, 0)) && !has(">2026-05-01", at(2026, 5, 1, 12)));
        assert!(has("2025..2026-02", at(2026, 2, 28, 12)) && !has("2025..2026-02", at(2026, 3, 1, 0)));
        for no in ["soon", "2026-13", "12", "2026-02-30", ""] {
            assert!(date_from(no, &now).is_none(), "{no}");
        }
    }
    #[test]
    fn content_keeps_its_letters() {
        let w = Want::parse("text:\"Hello World\" *.md");
        assert_eq!((w.content, w.patterns), (vec!["Hello World".to_string()], vec!["*.md".to_string()]));
    }
    #[test]
    fn the_other_keyboard() {
        let other = |q: &str| Want::parse(q).other_keys().map(|w| w.words.join(" "));
        assert_eq!(other("сфкпщ").as_deref(), Some("cargo"));
        assert_eq!(other("ljrevtyns").as_deref(), Some("документы"));
        assert_eq!((other("123"), other("*.txt")), (None, None));
    }
    #[test]
    fn better_names_come_first() {
        let rank = |name: &str| Want::parse("report").rank(name);
        assert_eq!(["report.pdf", "report 2.pdf", "my report.pdf", "misreported.pdf"].map(rank), [0, 1, 2, 3]);
    }
}
