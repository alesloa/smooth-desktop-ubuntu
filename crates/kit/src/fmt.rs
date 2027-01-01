//! Numbers, sizes and times as people read them.
use crate::{t, tf};

/// A number with `places` after the dot, or the comma.
pub fn number(v: f64, places: usize) -> String {
    let s = format!("{v:.places$}");
    if crate::lang::comma() {
        s.replace('.', ",")
    } else {
        s
    }
}
/// `1.4 MB`. 1024 to the next unit, as the original has it.
pub fn size(bytes: u64) -> String {
    let units = t!(["Б", "КБ", "МБ", "ГБ", "ТБ"], ["B", "KB", "MB", "GB", "TB"]);
    let (mut v, mut u) = (bytes as f64, 0);
    while v >= 1000.0 && u < 4 {
        v /= 1024.0;
        u += 1;
    }
    let places = if u == 0 || v >= 100.0 {
        0
    } else if v >= 10.0 {
        1
    } else {
        2
    };
    format!("{} {}", number(v, places), units[u])
}
/// `1.4 MB/s`
pub fn rate(bytes: f64) -> String {
    format!("{}{}", size(bytes.max(0.0) as u64), t!("/с", "/s"))
}
/// Seconds as `2:05` or `1:02:05`.
pub fn clock(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}
fn local(unix: i64) -> Option<gtk::glib::DateTime> {
    gtk::glib::DateTime::from_unix_local(unix).ok()
}
/// The day and the time, as the system writes them: `12/30/2026 14:05`.
pub fn date(unix: i64) -> String {
    local(unix).and_then(|d| d.format("%x %H:%M").ok()).map(|s| s.to_string()).unwrap_or_default()
}
/// The same, with `Today, 14:05` and `Yesterday, 14:05` for those.
pub fn friendly(unix: i64) -> String {
    let (Some(d), Ok(now)) = (local(unix), gtk::glib::DateTime::now_local()) else { return String::new() };
    let time = d.format("%H:%M").map(|s| s.to_string()).unwrap_or_default();
    let day = |x: &gtk::glib::DateTime| (x.year(), x.day_of_year());
    if day(&d) == day(&now) {
        return tf!("Сегодня, {}", "Today, {}", ja: "今日 {}", pt: "Hoje, {}", zh: "今天 {}", es: "Hoy, {}", de: "Heute, {}", fr: "Aujourd’hui, {}", tr: "Bugün, {}", tw: "今天 {}", uk: "Сьогодні, {}", pl: "Dzisiaj, {}", it: "Oggi, {}", time);
    }
    if now.add_days(-1).is_ok_and(|y| day(&y) == day(&d)) {
        return tf!("Вчера, {}", "Yesterday, {}", ja: "昨日 {}", pt: "Ontem, {}", zh: "昨天 {}", es: "Ayer, {}", de: "Gestern, {}", fr: "Hier, {}", tr: "Dün, {}", tw: "昨天 {}", uk: "Учора, {}", pl: "Wczoraj, {}", it: "Ieri, {}", time);
    }
    date(unix)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_have_three_digits() {
        for (n, s) in [(0, "0 B"), (999, "999 B"), (1000, "0.98 KB"), (1536, "1.50 KB"), (15 << 20, "15.0 MB"), (734 << 20, "734 MB"), (3 << 40, "3.00 TB")] {
            assert_eq!(size(n), s);
        }
        assert_eq!((clock(125), clock(3725)), ("2:05".into(), "1:02:05".into()));
    }
}
