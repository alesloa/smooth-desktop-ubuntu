//! The desktop picture: which it is, what it looks like, and changing it. GNOME has one for all screens, one for light
//! and one for dark, and shows that may change it with the time of day.
use crate::image::{self, Pixels};
use crate::{util, Post};
use gio::prelude::*;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use std::time::Duration;

const BACKGROUND: &str = "org.gnome.desktop.background";
const LOOKS: &str = "org.gnome.desktop.interface";

/// The picture shown at a point of the desktop, or a plain colour if there is none.
#[derive(Clone, Debug, PartialEq)]
pub enum Picture {
    File(String),
    Colour(u8, u8, u8),
}
/// The point makes no difference: GNOME shows the same on every screen.
pub fn current(_x: i32, _y: i32) -> Picture {
    let text = |k: &str| util::setting_text(BACKGROUND, k).unwrap_or_default();
    let shown = (text("picture-options") != "none").then(chosen).flatten();
    let file = shown.and_then(|f| if f.ends_with(".xml") { slide(&f).map(|s| s.0) } else { Some(f) });
    match file.filter(|f| Path::new(f).is_file()) {
        Some(f) => Picture::File(f),
        None => colour(&text("primary-color")).unwrap_or(Picture::Colour(20, 22, 30)),
    }
}
/// The file in the settings: a picture, or the description of a show.
fn chosen() -> Option<String> {
    let dark = util::setting_text(LOOKS, "color-scheme").is_some_and(|c| c == "prefer-dark");
    let path = |k: &str| {
        let uri = util::setting_text(BACKGROUND, k).filter(|u| !u.is_empty())?;
        let file = if uri.starts_with('/') { gio::File::for_path(uri) } else { gio::File::for_uri(&uri) };
        file.path().map(|p| p.to_string_lossy().into_owned())
    };
    dark.then(|| path("picture-uri-dark")).flatten().or_else(|| path("picture-uri"))
}
/// `#rgb`, `#rrggbb` or `#rrrrggggbbbb`.
fn colour(s: &str) -> Option<Picture> {
    let h = s.strip_prefix('#').filter(|h| h.is_ascii())?;
    let n = h.len() / 3;
    if ![1, 2, 4].contains(&n) || h.len() % 3 != 0 {
        return None;
    }
    let part = |i: usize| u8::from_str_radix(&h[i * n..][..n.min(2)], 16).ok().map(|v| if n == 1 { v * 17 } else { v });
    Some(Picture::Colour(part(0)?, part(1)?, part(2)?))
}

/// What a show has on now, and for how many seconds more.
fn slide(xml: &str) -> Option<(String, f64)> {
    slide_at(&std::fs::read_to_string(xml).ok()?, util::local_now())
}
/// How long to wait for the next picture. After a day it does no harm to look again.
fn wait(seconds: f64) -> Duration {
    Duration::from_secs_f64((seconds + 1.0).min(86_400.0))
}
fn slide_at(xml: &str, now: i64) -> Option<(String, f64)> {
    fn inside<'a>(s: &'a str, tag: &str) -> Option<&'a str> {
        let from = s.find(&format!("<{tag}>"))? + tag.len() + 2;
        Some(s[from..][..s[from..].find(&format!("</{tag}>"))?].trim())
    }
    // One picture may come in several sizes; the last is the largest.
    let file = |s: &str, tag: &str| {
        let f = inside(s, tag)?;
        Some(f.rfind("</size>").map_or(f, |end| f[..end].rsplit('>').next().unwrap_or(f)).trim().to_string())
    };
    let start = inside(xml, "starttime")?;
    let n = |tag: &str| inside(start, tag).and_then(|v| v.parse::<i32>().ok()).map(i64::from);
    let day = smooth_core::date::Date::new(n("year")? as i32, n("month")? as u8, n("day")? as u8).days();
    let start = day * 86400 + n("hour")? * 3600 + n("minute")? * 60 + n("second")?;
    let mut slides: Vec<(f64, String, Option<String>)> = vec![];
    let mut rest = xml;
    while let Some(at) = [rest.find("<static>"), rest.find("<transition")].into_iter().flatten().min() {
        let tag = if rest[at..].starts_with("<static>") { "</static>" } else { "</transition>" };
        let end = at + rest[at..].find(tag)?;
        let one = &rest[at..end];
        let first = file(one, "file").or_else(|| file(one, "from"))?;
        let long = inside(one, "duration")?.parse().ok().filter(|s| (0.0..1e9).contains(s))?;
        slides.push((long, first, file(one, "to")));
        rest = &rest[end + tag.len()..];
    }
    let total: f64 = slides.iter().map(|s| s.0).sum();
    if total <= 0.0 {
        return None;
    }
    let mut at = ((now - start) as f64).rem_euclid(total);
    for (long, first, then) in slides {
        if at < long {
            // Of two pictures that melt into each other the one there is more of.
            let half = long / 2.0;
            return Some(match then {
                Some(then) if at >= half => (then, long - at),
                Some(_) => (first, half - at),
                None => (first, long - at),
            });
        }
        at -= long;
    }
    None
}

/// The desktop at `w`×`h`, cropped the way GNOME fills the screen.
pub fn pixels(p: &Picture, w: u32, h: u32) -> Pixels {
    let plain = |r: u8, g: u8, b: u8| Pixels { w, h, bgra: [b, g, r, 255].repeat((w * h) as usize) };
    match p {
        Picture::Colour(r, g, b) => plain(*r, *g, *b),
        Picture::File(f) => kept(&util::data_dir().join("wallpaper"), f, w, h).unwrap_or_else(|| plain(20, 22, 30)),
    }
}
/// Reading a large picture takes a while, and after each start it is the same one. So what came of it stays in a folder.
fn kept(dir: &Path, file: &str, w: u32, h: u32) -> Option<Pixels> {
    let m = std::fs::metadata(file).ok()?;
    let mut key = DefaultHasher::new();
    (file, m.len(), m.modified().ok(), w, h).hash(&mut key);
    let at = dir.join(format!("{:016x}", key.finish()));
    let size = w as usize * h as usize * 4;
    if let Some(bgra) = std::fs::read(&at).ok().filter(|b| b.len() == size) {
        return Some(Pixels { w, h, bgra });
    }
    let p = crop(&image::load(file, w.max(h) * 2).ok()?, w, h);
    let part = at.with_extension(format!("{}-{w}", std::process::id()));
    let put = || {
        std::fs::create_dir_all(dir)?;
        std::fs::write(&part, &p.bgra)?;
        std::fs::rename(&part, &at)
    };
    if put().is_err() {
        let _ = std::fs::remove_file(&part);
    }
    forget(dir);
    Some(p)
}
/// Keeps what was made last: enough for some screens and a picture for light and one for dark.
fn forget(dir: &Path) {
    let all = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let mut all: Vec<_> = all.filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
    all.sort_by(|a, b| b.cmp(a));
    all.iter().skip(12).for_each(|f| drop(std::fs::remove_file(&f.1)));
}
fn crop(i: &Pixels, w: u32, h: u32) -> Pixels {
    let k = (w as f32 / i.w as f32).max(h as f32 / i.h as f32);
    let (sw, sh) = ((w as f32 / k) as u32, (h as f32 / k) as u32);
    let (x, y) = ((i.w - sw.min(i.w)) / 2, (i.h - sh.min(i.h)) / 2);
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for r in 0..h {
        let sy = (y + (r as f32 / k) as u32).min(i.h - 1);
        for c in 0..w {
            let sx = (x + (c as f32 / k) as u32).min(i.w - 1);
            let at = ((sy * i.w + sx) * 4) as usize;
            out.extend_from_slice(&i.bgra[at..at + 4]);
        }
    }
    Pixels { w, h, bgra: out }
}

pub fn set(path: &str) -> bool {
    let Some(s) = util::settings(BACKGROUND, "picture-uri") else { return false };
    let uri = util::uri(path);
    let put = |k: &str| !s.settings_schema().is_some_and(|x| x.has_key(k)) || s.set_string(k, &uri).is_ok();
    // Dark and light have one each, and whoever chooses a picture wants to see it.
    let done = put("picture-uri") && put("picture-uri-dark");
    if done && s.string("picture-options") == "none" {
        let _ = s.set_string("picture-options", "zoom");
    }
    // This thread may be gone before it is written.
    gio::Settings::sync();
    done
}

/// Pictures to choose from: next to the current one, in Pictures/Wallpapers, those added in the settings, and the ones
/// that come with the system.
pub fn choices(max: usize) -> Vec<String> {
    let mut dirs = vec![];
    if let Picture::File(f) = current(0, 0) {
        dirs.extend(Path::new(&f).parent().map(|p| p.to_path_buf()));
    }
    dirs.extend(glib::user_special_dir(glib::UserDirectory::Pictures).map(|p| p.join("Wallpapers")));
    dirs.push(glib::user_data_dir().join("backgrounds"));
    for d in glib::system_data_dirs() {
        let d = d.join("backgrounds");
        let mut below: Vec<_> = std::fs::read_dir(&d).into_iter().flatten().flatten().map(|f| f.path()).filter(|p| p.is_dir()).collect();
        below.sort();
        dirs.push(d);
        dirs.extend(below);
    }
    let mut out: Vec<String> = vec![];
    for d in dirs {
        let mut v: Vec<_> = std::fs::read_dir(d)
            .into_iter()
            .flatten()
            .flatten()
            .map(|f| f.path())
            .filter(|p| p.extension().is_some_and(|e| ["jpg", "jpeg", "png", "bmp", "webp", "jxl", "svg"].contains(&e.to_string_lossy().to_lowercase().as_str())))
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        v.sort();
        for p in v {
            if !out.contains(&p) {
                out.push(p);
            }
        }
    }
    out.truncate(max);
    out
}

/// Reports whenever the desktop shows another picture; sleeps in between.
pub fn watch(post: Post<()>) {
    util::thread("wallpaper-watch", move || {
        let context = glib::MainContext::new();
        let _ = context.with_thread_default(|| {
            let (Some(s), looks) = (util::settings(BACKGROUND, "picture-uri"), util::settings(LOOKS, "color-scheme")) else { return };
            let changed = Arc::new(AtomicBool::new(false));
            let mark = || {
                let c = changed.clone();
                move |_: &gio::Settings, _: &str| c.store(true, Relaxed)
            };
            s.connect_changed(None, mark());
            if let Some(l) = &looks {
                l.connect_changed(Some("color-scheme"), mark());
                // GNOME only tells about keys somebody has asked for.
                l.string("color-scheme");
            }
            let mut seen = current(0, 0);
            loop {
                // A show goes on by itself.
                let left = chosen().filter(|f| f.ends_with(".xml")).and_then(|f| slide(&f)).map(|s| wait(s.1));
                let alarm = left.map(|d| {
                    let c = changed.clone();
                    let a = glib::timeout_source_new(d, None, glib::Priority::DEFAULT, move || {
                        c.store(true, Relaxed);
                        glib::ControlFlow::Break
                    });
                    a.attach(Some(&context));
                    a
                });
                while !changed.swap(false, Relaxed) {
                    context.iteration(true);
                }
                // Several keys change at once.
                while context.iteration(false) {}
                changed.store(false, Relaxed);
                if let Some(a) = alarm {
                    a.destroy();
                }
                let now = current(0, 0);
                if now != seen {
                    seen = now;
                    post(());
                }
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    const SHOW: &str = "<background><starttime><year>2020</year><month>01</month><day>02</day><hour>03</hour><minute>00</minute><second>00</second></starttime>
        <!-- day --><static><duration>100.0</duration><file>/a.png</file></static>
        <transition type=\"overlay\"><duration>10.0</duration><from>/a.png</from><to>/b.png</to></transition>
        <static><duration>90.0</duration><file><size width=\"10\" height=\"10\">/b-s.png</size><size width=\"99\" height=\"99\">/b.png</size></file></static></background>";
    #[test]
    fn a_show_goes_round() {
        let start = smooth_core::date::Date::new(2020, 1, 2).days() * 86400 + 3 * 3600;
        let at = |s: i64| slide_at(SHOW, start + s).unwrap();
        assert_eq!(at(0), ("/a.png".into(), 100.0));
        assert_eq!(at(103), ("/a.png".into(), 2.0));
        assert_eq!(at(106), ("/b.png".into(), 4.0));
        assert_eq!(at(110), ("/b.png".into(), 90.0));
        assert_eq!(at(200), at(0));
        assert_eq!(at(-90), ("/b.png".into(), 90.0), "it may start tomorrow");
        assert_eq!(slide_at("<background></background>", 0), None);
        // Times that are none, and days no calendar has. Whatever comes of it, it has to be a time to wait.
        for (from, to) in [("100.0", "inf"), ("100.0", "NaN"), ("100.0", "-300"), ("100.0", "1e300"), ("2020", "2147483647"), ("<hour>03", "<hour>9223372036854775807"), ("<month>01", "<month>-7")] {
            let s = slide_at(&SHOW.replacen(from, to, 1), start);
            assert!(s.as_ref().is_none_or(|s| wait(s.1) <= Duration::from_secs(86_400)), "{to}: {s:?}");
        }
    }
    #[test]
    fn reads_colours() {
        assert_eq!(colour("#023c88"), Some(Picture::Colour(2, 60, 136)));
        assert_eq!(colour("#fff"), Some(Picture::Colour(255, 255, 255)));
        assert_eq!(colour("#0202ffff8888"), Some(Picture::Colour(2, 255, 136)));
        assert!(colour("").is_none() && colour("#12345").is_none() && colour("red").is_none() && colour("#ééé").is_none());
    }
    #[test]
    fn a_picture_is_only_made_once() {
        let d = std::env::temp_dir().join(format!("smooth-wallpaper-{}", std::process::id()));
        let (cache, file) = (d.join("kept"), d.join("a.png").to_string_lossy().into_owned());
        std::fs::create_dir_all(&d).unwrap();
        let put = |v: u8, w: u32| std::fs::write(&file, image::png(&Pixels { w, h: 2, bgra: [v, v, v, 255].repeat(w as usize * 2) }).unwrap()).unwrap();
        let files = || std::fs::read_dir(&cache).unwrap().count();
        put(10, 2);
        let first = kept(&cache, &file, 2, 2).unwrap();
        assert_eq!((first.bgra[0], files()), (10, 1));
        // What is in the folder counts, not the picture.
        let own = std::fs::read_dir(&cache).unwrap().flatten().next().unwrap().path();
        std::fs::write(&own, [77; 16]).unwrap();
        assert_eq!(kept(&cache, &file, 2, 2).unwrap().bgra, [77; 16]);
        std::fs::write(&own, [77; 9]).unwrap();
        assert_eq!(kept(&cache, &file, 2, 2).unwrap().bgra[0], 10, "half of one is none");
        put(20, 9);
        assert_eq!(kept(&cache, &file, 2, 2).unwrap().bgra[0], 20, "another picture of the same name");
        for w in 1..20 {
            kept(&cache, &file, w, 1).unwrap();
        }
        let left = files();
        std::fs::remove_dir_all(&d).unwrap();
        assert_eq!(left, 12);
        assert!(kept(&cache, &file, 2, 2).is_none());
    }
    #[test]
    fn fills_the_screen_from_the_middle() {
        let p = Pixels { w: 4, h: 1, bgra: (0..4u8).flat_map(|v| [v, v, v, 255]).collect() };
        let c = crop(&p, 2, 1);
        assert_eq!((c.w, c.h, c.bgra[0], c.bgra[4]), (2, 1, 1, 2));
    }
}
