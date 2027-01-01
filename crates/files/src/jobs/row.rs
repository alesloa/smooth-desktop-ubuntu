//! One job in the window: what it does, a bar, the speed, the time that is left.
use super::parts::{self, label, short};
use gtk::prelude::*;
use smooth_fs::ops::{Outcome, Progress};
use smooth_kit::anim::Glide;
use smooth_kit::{fmt, gtk, icon, t, tf};

/// What the window says about a job.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Said {
    pub title: String,
    /// 0 to 1.
    pub part: f64,
    pub left: String,
    pub rate: String,
    /// The lines that can be hidden.
    pub more: Vec<String>,
}
pub fn part(p: &Progress) -> f64 {
    let (at, all) = if p.bytes_all > 0 { (p.bytes, p.bytes_all) } else { (p.items, p.items_all) };
    if p.counting || all == 0 {
        0.0
    } else {
        (at as f64 / all as f64).clamp(0.0, 1.0)
    }
}
pub fn said(p: &Progress, end: Option<&Outcome>) -> Said {
    let mut s = Said { title: p.title.clone(), part: part(p), ..Said::default() };
    if s.title.is_empty() {
        s.title = t!("Выполнение операции", "Working…", ar: "جارٍ العمل…", ja: "処理中…", pt: "Trabalhando…", zh: "正在执行操作…", es: "Trabajando…", de: "Arbeiten…", fr: "Opération en cours…", tr: "Çalışılıyor…", tw: "正在執行操作…", uk: "Виконується…", pl: "W toku…").into();
    }
    if p.items_all > 0 {
        s.more.push(tf!("файлов: {} из {}", "{} of {} items", ar: "{} من {} من الملفات", ja: "{} / {} ファイル", pt: "{} de {} arquivos", zh: "第 {} 个文件，共 {} 个", es: "{} de {} archivos", de: "{} von {} Dateien", fr: "{} sur {} fichiers", tr: "{} / {} dosya", tw: "第 {} 個檔案，共 {} 個", uk: "{} з {} файлів", pl: "Pliki: {} z {}", p.items, p.items_all));
    }
    if p.bytes_all > 0 {
        s.more.push(format!("{} / {}", fmt::size(p.bytes), fmt::size(p.bytes_all)));
    }
    if let Some(o) = end {
        s.title = match o {
            o if o.stopped => t!("Отменено", "Cancelled", ar: "أُلغي", ja: "キャンセルされました", pt: "Cancelado", zh: "已取消", es: "Cancelado", de: "Abgebrochen", fr: "Annulé", tr: "İptal edildi", tw: "已取消", uk: "Скасовано", pl: "Anulowano"),
            o if !o.failed.is_empty() => t!("Не удалось", "Failed", ar: "فشل", ja: "失敗", pt: "Falhou", zh: "失败", es: "Falló", de: "Fehlgeschlagen", fr: "Échec", tr: "Başarısız", tw: "失敗", uk: "Не вдалося", pl: "Niepowodzenie"),
            _ => {
                s.part = 1.0;
                t!("Готово", "Completed", ar: "اكتمل", ja: "完了", pt: "Concluído", zh: "已完成", es: "Completado", de: "Abgeschlossen", fr: "Terminé", tr: "Tamamlandı", tw: "已完成", uk: "Завершено", pl: "Ukończono")
            }
        }
        .into();
        return s;
    }
    s.left = match p.left {
        _ if p.paused => t!("Приостановлено", "Paused", ar: "متوقف مؤقتًا", ja: "一時停止中", pt: "Pausado", zh: "已暂停", es: "En pausa", de: "Angehalten", fr: "En pause", tr: "Duraklatıldı", tw: "已暫停", uk: "Призупинено", pl: "Wstrzymane").into(),
        Some(secs) if !p.counting => tf!("Осталось примерно: {}", "About {} remaining", ar: "تبقّى نحو {}", ja: "残り約 {}", pt: "Cerca de {} restante", zh: "剩余时间：约 {}", es: "Quedan aprox. {}", de: "Noch etwa {}", fr: "Environ {} restant", tr: "Yaklaşık {} kaldı", tw: "剩餘時間：約 {}", uk: "Залишилося приблизно: {}", pl: "Pozostało około: {}", time(secs)),
        _ => t!("Расчёт оставшегося времени…", "Calculating remaining time…", ar: "جارٍ حساب الوقت المتبقي…", ja: "残り時間を計算しています…", pt: "Calculando tempo restante…", zh: "正在计算剩余时间…", es: "Calculando el tiempo restante…", de: "Verbleibende Zeit wird berechnet…", fr: "Calcul du temps restant…", tr: "Kalan süre hesaplanıyor…", tw: "正在計算剩餘時間…", uk: "Обчислення часу, що залишився…", pl: "Obliczanie pozostałego czasu…").into(),
    };
    if !p.paused && p.rate > 0.0 && p.bytes_all > 0 {
        s.rate = fmt::rate(p.rate);
    }
    if !p.item.is_empty() {
        s.more.push(tf!("Текущий файл: {}", "Current file: {}", ar: "الملف الحالي: {}", ja: "現在のファイル: {}", pt: "Arquivo atual: {}", zh: "当前文件：{}", es: "Archivo actual: {}", de: "Aktuelle Datei: {}", fr: "Fichier actuel : {}", tr: "Geçerli dosya: {}", tw: "目前檔案：{}", uk: "Поточний файл: {}", pl: "Bieżący plik: {}", p.item));
    }
    s
}
/// `1 min 5 s`
fn time(secs: u64) -> String {
    let s = secs.max(1);
    match (s / 3600, s / 60 % 60, s % 60) {
        (0, 0, s) => tf!("{} с", "{} s", ar: "{} ثانية", ja: "{} 秒", pt: "{} s", zh: "{} 秒", es: "{} s", de: "{} s", fr: "{} s", tr: "{} sn", tw: "{} 秒", uk: "{} с", pl: "{} s", s),
        (0, m, 0) => {
            tf!("{} мин", "{} min", ar: "{} دقيقة", ja: "{} 分", pt: "{} min", zh: "{} 分钟", es: "{} min", de: "{} Min.", fr: "{} min", tr: "{} dk", tw: "{} 分鐘", uk: "{} хв", pl: "{} min", m)
        }
        (0, m, s) => {
            tf!("{} мин {} с", "{} min {} s", ar: "{} دقيقة {} ثانية", ja: "{} 分 {} 秒", pt: "{} min {} s", zh: "{} 分 {} 秒", es: "{} min {} s", de: "{} Min. {} s", fr: "{} min {} s", tr: "{} dk {} sn", tw: "{} 分 {} 秒", uk: "{} хв {} с", pl: "{} min {} s", m, s)
        }
        (h, m, _) => {
            tf!("{} ч {} мин", "{} h {} min", ar: "{} ساعة {} دقيقة", ja: "{} 時間 {} 分", pt: "{} h {} min", zh: "{} 小时 {} 分钟", es: "{} h {} min", de: "{} Std. {} Min.", fr: "{} h {} min", tr: "{} sa {} dk", tw: "{} 小時 {} 分鐘", uk: "{} год {} хв", pl: "{} godz. {} min", h, m)
        }
    }
}

pub struct Row {
    pub root: gtk::Box,
    title: gtk::Label,
    percent: gtk::Label,
    bar: gtk::ProgressBar,
    glide: Glide,
    left: gtk::Label,
    rate: gtk::Label,
    more: [gtk::Label; 3],
    rows: gtk::Box,
    /// Two big ones under a job that is alone, two small ones beside each of several.
    big: gtk::Box,
    small: gtk::Box,
    pause: [gtk::Button; 2],
    stop: [gtk::Button; 2],
    turn: [gtk::Button; 2],
}
impl Row {
    /// What a click on each of its buttons does. `turn` shows more or less.
    pub fn new(pause: impl Fn() + Clone + 'static, stop: impl Fn() + Clone + 'static, turn: impl Fn() + Clone + 'static) -> Row {
        let root = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(8).margin_start(24).margin_end(24).margin_top(4).margin_bottom(18).build();
        let (title, percent) = (short("", &["job-title"]), label("", &["job-title", "accent"]));
        title.set_ellipsize(gtk::pango::EllipsizeMode::End);
        title.set_hexpand(true);
        let small = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let line = |all: [&gtk::Widget; 2]| {
            let b = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            all.iter().for_each(|w| b.append(*w));
            b
        };
        let head = line([title.upcast_ref(), percent.upcast_ref()]);
        head.append(&small);
        root.append(&head);
        let bar = gtk::ProgressBar::new();
        bar.add_css_class("job");
        root.append(&bar);
        let (left, rate) = (label("", &["dim"]), label("", &["dim"]));
        left.set_hexpand(true);
        root.append(&line([left.upcast_ref(), rate.upcast_ref()]));
        let rows = gtk::Box::new(gtk::Orientation::Vertical, 2);
        let more = [0; 3].map(|_| short("", &["dim", "small"]));
        more.iter().for_each(|l| rows.append(l));
        root.append(&rows);
        let pause = [parts::button("", None), icon::button("pause", "")].map(|b| {
            let f = pause.clone();
            b.connect_clicked(move |_| f());
            b
        });
        let stop = [parts::button(parts::cancel(), Some("primary")), icon::button("dismiss", parts::cancel())].map(|b| {
            let f = stop.clone();
            b.connect_clicked(move |_| f());
            b
        });
        let turn = [parts::signed("chevron_up", ""), icon::button("chevron_up", "")].map(|b| {
            let f = turn.clone();
            b.connect_clicked(move |_| f());
            b
        });
        turn[0].add_css_class("quiet");
        turn[0].set_hexpand(true);
        turn[0].set_halign(gtk::Align::Start);
        let big = parts::foot(&[&turn[0], &pause[0], &stop[0]]);
        big.set_halign(gtk::Align::Fill);
        small.append(&turn[1]);
        small.append(&pause[1]);
        small.append(&stop[1]);
        root.append(&big);
        let weak = bar.downgrade();
        let glide = Glide::new(&bar, 0.0, move |v| weak.upgrade().iter().for_each(|b| b.set_fraction(v)));
        Row { root, title, percent, bar, glide, left, rate, more, rows, big, small, pause, stop, turn }
    }
    pub fn show(&self, p: &Progress, end: Option<&Outcome>) {
        let s = said(p, end);
        self.title.set_text(&s.title);
        self.percent.set_text(&format!("{:.0}%", (s.part * 100.0).floor()));
        // Back at once when there turns out to be more to do, and on softly.
        if s.part < self.glide.target() || !self.bar.is_mapped() {
            self.glide.jump(s.part)
        } else {
            self.glide.to(s.part, 180)
        }
        let waits = p.paused || end.is_some_and(|o| o.stopped);
        let class = |w: &gtk::Widget, c: &str, on: bool| if on { w.add_css_class(c) } else { w.remove_css_class(c) };
        class(self.bar.upcast_ref(), "waits", waits);
        class(self.left.upcast_ref(), "accent", p.paused && end.is_none());
        class(self.left.upcast_ref(), "dim", !p.paused || end.is_some());
        self.left.set_text(&s.left);
        self.rate.set_text(&s.rate);
        for (i, l) in self.more.iter().enumerate() {
            let text = s.more.get(i).map_or("", |t| t.as_str());
            l.set_text(text);
        }
        let name = if p.paused {
            t!("Возобновить", "Resume", ar: "استئناف", ja: "再開", pt: "Retomar", zh: "继续", es: "Reanudar", de: "Fortsetzen", fr: "Reprendre", tr: "Devam ettir", tw: "繼續", uk: "Продовжити", pl: "Wznów")
        } else {
            t!("Пауза", "Pause", ar: "إيقاف مؤقت", ja: "一時停止", pt: "Pausar", zh: "暂停", es: "Pausar", de: "Anhalten", fr: "Suspendre", tr: "Duraklat", tw: "暫停", uk: "Пауза", pl: "Wstrzymaj")
        };
        self.pause[0].set_label(name);
        self.pause[1].set_tooltip_text(Some(name));
        if let Some(l) = self.pause[1].child().and_downcast::<gtk::Label>() {
            icon::set(&l, if p.paused { "play" } else { "pause" }, 20);
        }
        self.pause.iter().for_each(|b| b.set_visible(end.is_none()));
        if end.is_some() {
            self.stop[0].set_label(parts::close());
            self.stop[1].set_tooltip_text(Some(parts::close()));
        }
    }
    pub fn lay(&self, alone: bool, more: bool) {
        self.big.set_visible(alone);
        self.small.set_visible(!alone);
        self.rows.set_visible(more);
        let (sign, name) = if more {
            (
                "chevron_up",
                t!("Меньше сведений", "Fewer details", de: "Weniger Details", es: "Menos detalles", fr: "Moins de détails", pt: "Menos detalhes", it: "Meno dettagli", uk: "Менше відомостей", pl: "Mniej szczegółów", ja: "簡易表示", zh: "简略信息", tw: "較少詳細資料"),
            )
        } else {
            (
                "chevron_down",
                t!("Больше сведений", "More details", de: "Mehr Details", es: "Más detalles", fr: "Plus de détails", pt: "Mais detalhes", it: "Più dettagli", uk: "Більше відомостей", pl: "Więcej szczegółów", ja: "詳細情報", zh: "详细信息", tw: "詳細資料"),
            )
        };
        if let Some(inner) = self.turn[0].child() {
            inner.first_child().and_downcast::<gtk::Label>().iter().for_each(|l| icon::set(l, sign, 16));
            inner.last_child().and_downcast::<gtk::Label>().iter().for_each(|l| l.set_text(name));
        }
        self.turn[1].child().and_downcast::<gtk::Label>().iter().for_each(|l| icon::set(l, sign, 20));
        self.turn[1].set_tooltip_text(Some(name));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_job_says_how_far_it_is() {
        let p = Progress { title: "Copying".into(), item: "a.jpg".into(), bytes: 512, bytes_all: 1024, items: 1, items_all: 4, rate: 2048.0, left: Some(75), ..Progress::default() };
        let s = said(&p, None);
        assert_eq!((s.part, s.left.as_str(), s.rate.as_str()), (0.5, "About 1 min 15 s remaining", "2.00 KB/s"));
        assert_eq!(s.more, ["1 of 4 items", "512 B / 1.00 KB", "Current file: a.jpg"]);
        let s = said(&Progress { paused: true, ..p.clone() }, None);
        assert_eq!((s.left.as_str(), s.rate.as_str()), ("Paused", ""));
        let s = said(&Progress { counting: true, ..p }, None);
        assert_eq!((s.part, s.left.as_str()), (0.0, "Calculating remaining time…"));
    }
    #[test]
    fn without_bytes_the_items_count() {
        let p = Progress { items: 3, items_all: 4, rate: 9.0, ..Progress::default() };
        assert_eq!((said(&p, None).part, said(&p, None).rate), (0.75, String::new()));
        assert_eq!(said(&Progress::default(), None).title, "Working…");
    }
    #[test]
    fn the_end_has_three_names() {
        let end = |o: Outcome| said(&Progress::default(), Some(&o));
        assert_eq!((end(Outcome::default()).title.as_str(), end(Outcome::default()).part), ("Completed", 1.0));
        assert_eq!(end(Outcome { stopped: true, ..Outcome::default() }).title, "Cancelled");
        assert_eq!(end(Outcome { failed: vec![("a".into(), "why".into())], ..Outcome::default() }).title, "Failed");
    }
    #[test]
    fn times_are_short() {
        assert_eq!([0, 30, 120, 75, 3725].map(time), ["1 s", "30 s", "2 min", "1 min 15 s", "1 h 2 min"]);
    }
}
