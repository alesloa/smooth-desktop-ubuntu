//! Properties of a drive: a ring that shows how full it is.
use crate::jobs::parts::{self, label, row, short, table, value};
use gtk::prelude::*;
use smooth_fs::drives::Drive;
use smooth_kit::theme::pal;
use smooth_kit::{dialog, fmt, gtk, icon, t};

/// Fuller than this is a warning.
const FULL: f64 = 0.9;

pub fn open(parent: &gtk::Window, d: &Drive) {
    parts::sheet();
    let (win, body) = dialog::window(parent, super::title(), 400);
    let head = gtk::Box::builder().spacing(14).build();
    let sign = icon::label(d.sign, 40);
    sign.add_css_class("dim");
    head.append(&sign);
    let names = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(2).valign(gtk::Align::Center).build();
    names.append(&short(&d.name, &["strong"]));
    names.append(&label(what(d), &["dim"]));
    head.append(&names);
    body.append(&head);
    let used = d.total.saturating_sub(d.free);
    let part = if d.total == 0 { 0.0 } else { used as f64 / d.total as f64 };
    if d.total > 0 {
        body.append(&ring(part));
    }
    let t = table();
    if d.total > 0 {
        let bytes = |n: u64| value(&format!("{} ({})", fmt::size(n), super::bytes(n)));
        row(&t, t!("Занято", "Used", de: "Belegt", es: "Usado", fr: "Utilisé", pt: "Usado", it: "Usato", uk: "Зайнято", pl: "Zajęte", ja: "使用領域", zh: "已用空间", tw: "已使用空間"), &bytes(used));
        row(
            &t,
            t!("Свободно", "Free space", ja: "空き領域", pt: "Espaço livre", zh: "可用空间", es: "Espacio libre", tw: "可用空間", uk: "Вільно", fr: "Espace libre", de: "Freier Speicher", tr: "Boş alan", pl: "Wolne miejsce"),
            &bytes(d.free),
        );
        row(
            &t,
            t!("Ёмкость", "Capacity", ar: "السعة", ja: "容量", pt: "Capacidade", zh: "容量", es: "Capacidad", tw: "容量", uk: "Місткість", fr: "Capacité", de: "Kapazität", tr: "Kapasite", pl: "Pojemność"),
            &bytes(d.total),
        );
    }
    if !d.kind.is_empty() {
        row(
            &t,
            t!("Файловая система", "File system", de: "Dateisystem", es: "Sistema de archivos", fr: "Système de fichiers", pt: "Sistema de arquivos", it: "File system", uk: "Файлова система", pl: "System plików", ja: "ファイル システム", zh: "文件系统", tw: "檔案系統"),
            &value(&d.kind),
        );
    }
    if let Some(at) = &d.root {
        row(
            &t,
            t!("Расположение", "Location", ar: "الموقع", ja: "場所", pt: "Local", zh: "位置", es: "Ubicación", de: "Speicherort", fr: "Emplacement", tr: "Konum", tw: "位置", ko: "위치", uk: "Розташування", pl: "Lokalizacja"),
            &value(&at.to_string_lossy()),
        );
    }
    body.append(&t);
    super::finish(&win, &body);
}
fn what(d: &Drive) -> &'static str {
    if d.network {
        t!("Сетевой диск", "Network drive", de: "Netzlaufwerk", es: "Unidad de red", fr: "Lecteur réseau", pt: "Unidade de rede", it: "Unità di rete", uk: "Мережевий диск", pl: "Dysk sieciowy", ja: "ネットワーク ドライブ", zh: "网络驱动器", tw: "網路磁碟機")
    } else if d.removable {
        t!("Съёмный диск", "Removable drive", de: "Wechseldatenträger", es: "Unidad extraíble", fr: "Lecteur amovible", pt: "Unidade removível", it: "Unità rimovibile", uk: "Знімний диск", pl: "Dysk wymienny", ja: "リムーバブル ドライブ", zh: "可移动驱动器", tw: "卸除式磁碟機")
    } else {
        t!("Локальный диск", "Local drive", de: "Lokaler Datenträger", es: "Disco local", fr: "Disque local", pt: "Disco local", it: "Disco locale", uk: "Локальний диск", pl: "Dysk lokalny", ja: "ローカル ディスク", zh: "本地磁盘", tw: "本機磁碟")
    }
}
fn ring(part: f64) -> gtk::Overlay {
    let a = gtk::DrawingArea::builder().content_width(148).content_height(148).build();
    a.set_draw_func(move |_, c, w, h| {
        let p = pal();
        let (x, y, r, full) = (w as f64 / 2.0, h as f64 / 2.0, w.min(h) as f64 / 2.0 - 8.0, std::f64::consts::TAU);
        let color = |v: smooth_kit::Color| c.set_source_rgba(v.r.into(), v.g.into(), v.b.into(), v.a.into());
        c.set_line_width(14.0);
        color(p.bg.mix(p.text, 0.14));
        c.arc(x, y, r, 0.0, full);
        let _ = c.stroke();
        if part > 0.0 {
            c.set_line_cap(gtk::cairo::LineCap::Round);
            color(if part > FULL { p.bad } else { p.accent });
            c.arc(x, y, r, -full / 4.0, full * (part.min(1.0) - 0.25));
            let _ = c.stroke();
        }
    });
    let words = gtk::Box::builder().orientation(gtk::Orientation::Vertical).halign(gtk::Align::Center).valign(gtk::Align::Center).build();
    for (text, class) in [
        (format!("{:.0}%", part * 100.0), "title"),
        (t!("занято", "used", de: "belegt", es: "usado", fr: "utilisé", pt: "usado", it: "usato", uk: "зайнято", pl: "zajęte", ja: "使用中", zh: "已用", tw: "已使用").into(), "dim"),
    ] {
        let l = label(&text, &[class]);
        l.set_halign(gtk::Align::Center);
        words.append(&l);
    }
    let over = gtk::Overlay::builder().child(&a).halign(gtk::Align::Center).margin_top(6).margin_bottom(6).build();
    over.add_overlay(&words);
    over
}
