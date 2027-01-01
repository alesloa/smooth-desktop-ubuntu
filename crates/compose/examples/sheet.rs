//! Paints everything the painter can do on one sheet, at three scales, and says how long a panel takes.
//! `cargo run -p smooth-compose --example sheet -- sheet.png`
use smooth_compose::*;
use smooth_shapes::{color::Color, rect, Rect};
use std::time::Instant;

const W: f32 = 760.0;
const H: f32 = 820.0;

fn grey(a: f32) -> Color {
    Color { r: 1.0, g: 1.0, b: 1.0, a }
}
fn blue() -> Color {
    Color { r: 0.42, g: 0.64, b: 1.0, a: 1.0 }
}
fn style(size: f32, weight: u16) -> TextStyle {
    TextStyle { size, weight, align: Align::Left, color: grey(0.95), wrap: false }
}

/// Text in every size and weight the shell uses.
fn texts(p: &mut Painter) {
    for (i, size) in [11.0, 12.0, 12.5, 13.0, 14.5, 15.0, 19.0, 30.0].into_iter().enumerate() {
        let y = 8.0 + i as f32 * 26.0 + if i == 7 { 8.0 } else { 0.0 };
        for (n, weight) in [400, 500, 600, 700].into_iter().enumerate() {
            p.text(if size > 20.0 { "16:29 Hafg" } else { "Hamburg 16:29 · 0,5 %" }, rect(12.0 + n as f32 * 184.0, y - 6.0, 180.0, 38.0), style(size, weight));
        }
    }
}
fn scripts(p: &mut Painter) {
    let lines = [
        "Zażółć gęślą jaźń, Łódź",
        "Příliš žluťoučký kůň",
        "Tiếng Việt: Cài đặt mạng",
        "Привет, мир",
        "日本語 設定 骨 直",
        "简体中文 设置 骨 直",
        "한국어 설정",
        "العربية 123 abc",
        "☀️ 🌙 ⛅ ☁️ 🌫️ 🌧️ 🌨️ ⛈️ 17°",
        "👩‍👩‍👧 👍🏽 🇵🇱 ok",
    ];
    for (i, t) in lines.into_iter().enumerate() {
        p.text(t, rect(12.0 + (i / 5) as f32 * 190.0, 240.0 + (i % 5) as f32 * 22.0, 186.0, 20.0), style(13.0, 400));
    }
    let long = "The harbour office opens at eight. Bring the blue folder and the second key, and ask for the pilot at the north entrance.";
    let place = rect(400.0, 240.0, 160.0, 50.0);
    p.stroke(place, 0.0, 1.0, grey(0.2));
    p.text(long, place, TextStyle { wrap: true, ..style(12.0, 400) });
    for (i, align) in [Align::Left, Align::Center, Align::Right].into_iter().enumerate() {
        let a = rect(400.0, 296.0 + i as f32 * 20.0, 160.0, 18.0);
        p.stroke(a, 4.0, 1.0, grey(0.2));
        p.text(if i == 0 { long } else { "Centred, jgpq" }, a, TextStyle { align, ..style(12.0, 400) });
    }
}
fn shapes(p: &mut Painter) {
    for (i, v) in [0.0, 0.05, 0.42, 0.78, 1.0].into_iter().enumerate() {
        p.ring(590.0 + i as f32 * 34.0, 258.0, 13.0, 4.0, v, blue(), grey(0.15));
    }
    let wave: Vec<f32> = (0..40).map(|i| 0.5 + 0.4 * (i as f32 * 0.4).sin()).collect();
    p.chart(rect(575.0, 280.0, 170.0, 40.0), &wave, 1.6, blue(), true);
    p.fill_gradient(rect(575.0, 326.0, 80.0, 24.0), 8.0, &[(0.0, blue()), (1.0, Color { r: 0.9, g: 0.4, b: 0.7, a: 1.0 })], true);
    p.fill(rect(662.0, 326.0, 40.0, 24.0), 12.0, grey(0.2));
    p.stroke(rect(708.0, 326.0, 36.0, 24.0), 8.0, 1.0, grey(0.6));
    p.circle(674.0, 338.0, 8.0, grey(1.0));
}
/// Every sign with its number below, in a frame of the size it was asked for.
fn icons(p: &mut Painter) {
    for (i, c) in ('\u{E000}'..='\u{F8FF}').filter(|c| glyphs::sign(*c).is_some()).enumerate() {
        let (x, y) = (12.0 + (i % 14) as f32 * 53.0, 370.0 + (i / 14) as f32 * 50.0);
        let a = rect(x + 8.0, y, 28.0, 28.0);
        p.stroke(a.center(20.0, 20.0), 0.0, 0.5, grey(0.18));
        p.icon(c, a, 20.0, grey(0.95));
        p.text(&format!("{:X}", c as u32), rect(x, y + 28.0, 44.0, 14.0), TextStyle { align: Align::Center, color: grey(0.5), ..style(10.0, 400) });
    }
    for (i, size) in [10.0, 12.0, 14.0, 16.0, 24.0].into_iter().enumerate() {
        for (n, c) in ['\u{E721}', '\u{E701}', '\u{E713}', '\u{E995}', '\u{E70D}', '\u{E711}'].into_iter().enumerate() {
            p.icon(c, rect(12.0 + i as f32 * 150.0 + n as f32 * (size + 4.0), 780.0, size, 24.0), size, grey(0.95));
        }
    }
}
/// What a panel of the shell looks like, more or less: a head, a search box, rows, and two cards.
fn panel(p: &mut Painter, a: Rect) {
    p.inner(a, |p| {
        p.fill(p.area(), 18.0, grey(0.06));
        p.text("Good afternoon, Ada", rect(18.0, 16.0, 260.0, 28.0), style(19.0, 600));
        p.text("16:29", rect(280.0, 12.0, 102.0, 44.0), TextStyle { align: Align::Right, ..style(30.0, 600) });
        p.fill(rect(18.0, 60.0, p.size.0 - 36.0, 40.0), 12.0, grey(0.08));
        p.icon('\u{E721}', rect(28.0, 60.0, 24.0, 40.0), 16.0, grey(0.7));
        p.text("Search apps, files and the web", rect(60.0, 60.0, 280.0, 40.0), style(15.0, 400));
        for i in 0..7 {
            let r = rect(18.0, 112.0 + i as f32 * 48.0, p.size.0 - 36.0, 44.0);
            p.fill(r, 10.0, grey(0.05));
            p.icon(['\u{E701}', '\u{E702}', '\u{E713}', '\u{E995}', '\u{E8B7}', '\u{E787}', '\u{E774}'][i], rect(r.x + 8.0, r.y, 28.0, r.h), 18.0, blue());
            p.text("Meet at the north entrance", rect(r.x + 46.0, r.y + 4.0, 220.0, 20.0), style(13.0, 600));
            p.text("The harbour office opens at eight, bring the folder", rect(r.x + 46.0, r.y + 22.0, 220.0, 18.0), TextStyle { color: grey(0.6), ..style(12.0, 400) });
            p.text(&format!("1{i}:30"), rect(r.right() - 60.0, r.y, 50.0, r.h), TextStyle { align: Align::Right, ..style(12.5, 400) });
        }
        let wave: Vec<f32> = (0..60).map(|i| 0.5 + 0.4 * (i as f32 * 0.3).sin()).collect();
        for i in 0..2 {
            let c = rect(18.0 + i as f32 * 186.0, 456.0, 178.0, 126.0);
            p.fill(c, 14.0, grey(0.07));
            p.stroke(c, 14.0, 1.0, grey(0.1));
            p.ring(c.x + 30.0, c.y + 32.0, 16.0, 4.0, 0.42 + i as f32 * 0.3, blue(), grey(0.15));
            p.text("Processor", rect(c.x + 58.0, c.y + 14.0, 110.0, 18.0), style(12.5, 600));
            p.text("42 %", rect(c.x + 58.0, c.y + 32.0, 110.0, 18.0), style(12.5, 400));
            p.chart(rect(c.x + 10.0, c.y + 66.0, 158.0, 50.0), &wave, 1.6, blue(), true);
        }
    });
}
fn save(px: Vec<u8>, w: u32, h: u32, to: &str) {
    let s = cairo::ImageSurface::create_for_data(px, cairo::Format::ARgb32, w as i32, h as i32, w as i32 * 4).unwrap();
    s.write_to_png(&mut std::fs::File::create(to).unwrap()).unwrap();
}

fn main() {
    let out = std::env::args().nth(1).expect("where to write the picture");
    let gfx = Gfx::new().unwrap();
    let night = Color { r: 0.09, g: 0.08, b: 0.16, a: 1.0 };
    let (mut sheet, mut rows) = (vec![], 0);
    let wide = (W * 2.0) as usize * 4;
    for scale in [1.0, 1.25, 2.0f32] {
        let (w, h) = ((W * scale) as u32, (H * scale) as u32);
        let px = gfx.offscreen(w, h, scale, |p| {
            p.fill(p.area(), 0.0, night);
            texts(p);
            scripts(p);
            shapes(p);
            icons(p);
        });
        for row in px.unwrap().chunks_exact(w as usize * 4) {
            sheet.extend_from_slice(row);
            sheet.resize(sheet.len().next_multiple_of(wide), 0);
        }
        rows += h;
    }
    save(sheet, wide as u32 / 4, rows, &out);

    let one = |g: &Gfx| {
        let t = Instant::now();
        let px = g.offscreen(600, 900, 1.5, |p| panel(p, rect(0.0, 0.0, 400.0, 600.0))).unwrap();
        (t.elapsed().as_micros(), px)
    };
    gfx.trim();
    println!("panel, 400×600 at scale 1.5, the first time: {} µs", one(&gfx).0);
    let mut t: Vec<u128> = (0..200).map(|_| one(&gfx).0).collect();
    t.sort();
    println!("again, 200 times: middle {} µs, slowest {} µs", t[100], t[199]);
    for (side, to, n) in [(256, 32.0, 40), (96, 24.0, 40), (640, 96.0, 1), (4096, 400.0, 1), (32, 32.0f32, 40)] {
        let many: Vec<_> = (0..n).map(|_| Bitmap::new(side, side, vec![200; (side * side * 4) as usize])).collect();
        let took = |pictures: &[std::rc::Rc<Bitmap>]| {
            let t = Instant::now();
            let draw = |p: &mut Painter| pictures.iter().enumerate().for_each(|(i, b)| p.image(b, rect((i % 8) as f32 * 40.0, (i / 8) as f32 * 40.0, to, to), 6.0, 1.0));
            gfx.offscreen(600, 600, 1.5, draw).unwrap();
            t.elapsed().as_micros()
        };
        let (none, first) = (took(&[]), took(&many));
        println!("{n} pictures of {side} made {to} wide: {first} µs, again {} µs, of which {none} µs for nothing", took(&many));
    }
    let px = gfx.offscreen(600, 900, 1.5, |p| {
        p.fill(p.area(), 0.0, night);
        panel(p, rect(0.0, 0.0, 400.0, 600.0));
    });
    save(px.unwrap(), 600, 900, &out.replace(".png", "-panel.png"));
}
