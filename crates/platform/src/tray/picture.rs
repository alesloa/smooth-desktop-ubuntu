//! The picture of an icon: what the program sends as pixels or by name, and the small one in its corner.
use crate::image::{self, Pixels};
use crate::theme;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// Icons take 16 points on the bar. Twice that is sharp on every screen, for halving loses nothing.
pub const SIZE: u32 = 32;
/// KDE gives the small picture in the corner 10 of the 16 points, and programs draw for that.
const BADGE: u32 = 20;
/// For drawings in one colour: that of the text around them, as 0xRRGGBB. Until somebody says which, as far from white
/// glass as from black.
pub static INK: AtomicU32 = AtomicU32::new(0x808080);
/// Larger than any icon; a program that says so is confused.
const MOST: i32 = 4096;

/// Pixels as they travel: width, height, and alpha, red, green, blue for each pixel, not multiplied.
fn pixmap(w: i32, h: i32, argb: &[u8]) -> Option<Pixels> {
    if !(1..=MOST).contains(&w) || !(1..=MOST).contains(&h) {
        return None;
    }
    let src = argb.get(..w as usize * h as usize * 4)?;
    let mut bgra = Vec::with_capacity(src.len());
    for p in src.as_chunks::<4>().0 {
        let by = |v: u8| ((v as u32 * p[0] as u32 + 127) / 255) as u8;
        bgra.extend([by(p[3]), by(p[2]), by(p[1]), p[0]]);
    }
    Some(Pixels { w: w as u32, h: h as u32, bgra })
}
/// Of the sizes in an `a(iiay)` the smallest that is large enough, or else the largest.
pub fn best(all: &glib::Variant, size: u32) -> Option<Pixels> {
    if all.type_().as_str() != "a(iiay)" {
        return None;
    }
    let sizes = all.iter().filter_map(|p| Some((p.child_value(0).get::<i32>()?, p.child_value(1).get::<i32>()?, p.child_value(2))));
    let mut sizes: Vec<_> = sizes.collect();
    sizes.sort_by_key(|(w, h, _)| {
        let side = (*w).min(*h);
        if side >= size as i32 {
            (0, side)
        } else {
            (1, -side)
        }
    });
    let p = sizes.iter().find_map(|(w, h, data)| pixmap(*w, *h, data.data()))?;
    let k = p.w.max(p.h) / size;
    Some(if k >= 2 { p.shrink(p.w / k, p.h / k) } else { p })
}

/// Draw everything in one colour, as strong as it was.
fn dye(mut p: Pixels, ink: u32) -> Pixels {
    let [b, g, r, _] = ink.to_le_bytes();
    for q in p.bgra.as_chunks_mut::<4>().0 {
        let by = |v: u8| ((v as u32 * q[3] as u32 + 127) / 255) as u8;
        (q[0], q[1], q[2]) = (by(b), by(g), by(r));
    }
    p
}
fn load(file: &Path, size: u32) -> Option<Pixels> {
    let p = image::load(file.to_str()?, size).ok()?;
    Some(if symbolic(file) { dye(p, INK.load(Relaxed)) } else { p })
}
/// Drawn in one colour, to be shown in that of the text around it.
fn symbolic(file: &Path) -> bool {
    file.file_stem().is_some_and(|s| {
        let s = s.to_string_lossy();
        s.ends_with("-symbolic") || s.ends_with(".symbolic")
    })
}

/// `a-b-symbolic` may also be `a-symbolic`, `a-b` or `a`: names go from the exact to the general.
fn names(name: &str) -> Vec<String> {
    let shorter = |name: &str| std::iter::successors(Some(name.to_string()), |n| n.rsplit_once('-').map(|(n, _)| n.to_string())).filter(|n| !n.is_empty()).collect::<Vec<_>>();
    match name.strip_suffix("-symbolic") {
        Some(plain) => {
            let plain = shorter(plain);
            plain.iter().map(|n| format!("{n}-symbolic")).chain(plain.iter().cloned()).collect()
        }
        None => shorter(name),
    }
}
/// The file with exactly this name. `own` is a folder the program brings along.
fn exact(own: Option<&Path>, name: &str, size: u32) -> Option<PathBuf> {
    // A name leads nowhere else, only a whole path does.
    if name.contains('/') && !name.starts_with('/') {
        None
    } else {
        theme::find(name, size, own)
    }
}
/// The file with the closest more general name.
fn akin(own: Option<&Path>, name: &str, size: u32) -> Option<PathBuf> {
    if name.contains('/') {
        return None;
    }
    names(name).iter().skip(1).find_map(|n| theme::find(n, size, own))
}
/// A picture of the desktop's theme or of the program's own folder.
pub fn named(own: Option<&Path>, name: &str) -> Option<Pixels> {
    exact(own, name, SIZE).or_else(|| akin(own, name, SIZE)).and_then(|f| load(&f, SIZE))
}

/// Lay a small picture over the lower right corner.
fn badge(mut p: Pixels, small: &Pixels) -> Pixels {
    let (w, h) = (small.w.min(p.w), small.h.min(p.h));
    for y in 0..h {
        for x in 0..w {
            let from = ((y * small.w + x) * 4) as usize;
            let to = (((p.h - h + y) * p.w + p.w - w + x) * 4) as usize;
            let over = &small.bgra[from..from + 4];
            let clear = 255 - over[3] as u32;
            for (d, s) in p.bgra[to..to + 4].iter_mut().zip(over) {
                *d = (*s as u32 + (*d as u32 * clear + 127) / 255).min(255) as u8;
            }
        }
    }
    p
}

/// What an item says about its pictures.
#[derive(Default)]
pub struct Source {
    /// Name and pixels, by what they are for.
    pub normal: (String, Option<glib::Variant>),
    pub attention: (String, Option<glib::Variant>),
    pub overlay: (String, Option<glib::Variant>),
    /// A folder with the program's own pictures.
    pub folder: String,
}
/// `urgent`: the program wants to be looked at, and may have another picture for that.
pub fn picture(s: &Source, urgent: bool) -> Option<Pixels> {
    let own = Some(Path::new(&s.folder)).filter(|p| p.is_absolute());
    let get = |(name, pixels): &(String, Option<glib::Variant>), size: u32| {
        let exact = exact(own, name, size).and_then(|f| load(&f, size));
        let sent = || pixels.as_ref().and_then(|v| best(v, size));
        exact.or_else(sent).or_else(|| akin(own, name, size).and_then(|f| load(&f, size)))
    };
    let main = urgent.then(|| get(&s.attention, SIZE)).flatten().or_else(|| get(&s.normal, SIZE))?;
    let Some(small) = get(&s.overlay, BADGE) else { return Some(main) };
    // Both in the size they are for, or else a large picture has a badge nobody can read.
    let main = within(main, SIZE);
    let side = main.w.min(main.h) * BADGE / SIZE;
    Some(badge(main, &within(small, side)))
}
/// Made smaller if it is larger than that.
fn within(p: Pixels, side: u32) -> Pixels {
    let long = p.w.max(p.h);
    if long > side {
        p.shrink(p.w * side / long, p.h * side / long)
    } else {
        p
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glib::prelude::*;

    fn sent(sizes: &[(i32, u8)]) -> glib::Variant {
        sizes.iter().map(|(n, v)| (*n, *n, vec![*v; (n * n * 4) as usize])).collect::<Vec<_>>().to_variant()
    }
    #[test]
    fn pixels_arrive_in_network_order() {
        // Orange, half of it, nothing, and white.
        let argb = [[255, 255, 128, 0], [128, 255, 128, 0], [0, 255, 255, 255], [255, 255, 255, 255]].concat();
        let p = pixmap(2, 2, &argb).unwrap();
        assert_eq!(p.bgra, [[0, 128, 255, 255], [0, 64, 128, 128], [0, 0, 0, 0], [255, 255, 255, 255]].concat());
        assert_eq!(pixmap(2, 2, &argb[..15]), None, "too short");
        assert_eq!(pixmap(0, 2, &argb), None);
        assert_eq!(pixmap(-1, i32::MIN, &argb), None);
        assert_eq!(pixmap(i32::MAX, i32::MAX, &argb), None);
    }
    #[test]
    fn the_size_that_needs_the_least_scaling() {
        let of = |sizes: &[(i32, u8)]| best(&sent(sizes), 32).map(|p| (p.w, p.bgra[3]));
        assert_eq!(of(&[(16, 1), (48, 2), (32, 3), (22, 4)]), Some((32, 3)));
        assert_eq!(of(&[(16, 1), (22, 4)]), Some((22, 4)), "the largest of the small ones");
        assert_eq!(of(&[(16, 1), (48, 2)]), Some((48, 2)));
        assert_eq!(of(&[(256, 9)]), Some((32, 9)), "far too large ones are made smaller");
        assert_eq!(of(&[]), None);
        assert_eq!(best(&"text".to_variant(), 32), None);
        // A broken size does not spoil the good ones.
        assert_eq!(best(&vec![(32, 32, vec![0u8; 5]), (16, 16, vec![7u8; 1024])].to_variant(), 32).map(|p| p.w), Some(16));
    }
    #[test]
    fn names_become_more_general() {
        assert_eq!(names("mail-unread-new"), ["mail-unread-new", "mail-unread", "mail"]);
        assert_eq!(names("a-b-symbolic"), ["a-b-symbolic", "a-symbolic", "a-b", "a"]);
        assert!(symbolic(Path::new("/x/mail-symbolic.svg")) && symbolic(Path::new("/x/mail-symbolic.symbolic.png")));
        assert!(!symbolic(Path::new("/x/mail.svg")));
    }
    #[test]
    fn a_program_brings_its_own_pictures() {
        let own = std::env::temp_dir().join(format!("smooth-tray-{}", std::process::id()));
        std::fs::create_dir_all(&own).unwrap();
        std::fs::write(own.join("smooth-test.png"), b"").unwrap();
        let file = own.join("smooth-test.png");
        let found = [exact(Some(&own), "smooth-test", 32), akin(Some(&own), "smooth-test-busy-symbolic", 32), exact(None, file.to_str().unwrap(), 32)];
        let none = [exact(Some(&own), "smooth-test-busy", 32), exact(None, "smooth-test", 32), exact(Some(&own.join("x")), "../smooth-test", 32)];
        std::fs::remove_dir_all(&own).unwrap();
        assert_eq!(found, [Some(file.clone()), Some(file.clone()), Some(file)]);
        assert_eq!(none, [None, None, None]);
    }
    #[test]
    fn a_drawing_in_one_colour_gets_that_of_the_text() {
        let p = dye(Pixels { w: 2, h: 1, bgra: vec![0, 0, 0, 255, 0, 0, 0, 100] }, 0xff8000);
        assert_eq!(p.bgra, [0, 128, 255, 255, 0, 50, 100, 100]);
    }
    #[test]
    fn without_a_word_about_the_text_it_is_seen_on_dark_and_on_light_glass() {
        use smooth_core::color::{rgb, Color, Palette};
        let ink = rgb(INK.load(Relaxed));
        for dark in [true, false] {
            let glass = Palette::new(dark, Color::WHITE, 0.95).solid;
            assert!(ink.contrast(glass) >= 3.0, "{dark}: {}", ink.contrast(glass));
        }
    }
    #[test]
    fn a_badge_covers_the_corner() {
        let main = Pixels { w: 16, h: 16, bgra: vec![100; 16 * 16 * 4] };
        let p = badge(main, &Pixels { w: 10, h: 10, bgra: [0, 0, 255, 255].repeat(100) });
        let at = |x: usize, y: usize| &p.bgra[(y * 16 + x) * 4..][..4];
        assert_eq!((at(5, 5), at(6, 6), at(15, 15), at(15, 5)), (&[100; 4][..], &[0, 0, 255, 255][..], &[0, 0, 255, 255][..], &[100; 4][..]));
    }
    #[test]
    fn attention_and_the_badge_on_a_large_picture() {
        let none = || (String::new(), None);
        let of = |n: i32, v: u8| (String::new(), Some(sent(&[(n, v)])));
        let mut s = Source { normal: of(48, 255), attention: none(), overlay: of(64, 0), folder: String::new() };
        assert_eq!(picture(&s, true).map(|p| (p.w, p.h)), Some((32, 32)), "the usual one if there is none for attention");
        s.overlay = (String::new(), Some(vec![(64i32, 64i32, [255u8, 0, 0, 0].repeat(64 * 64))].to_variant()));
        let p = picture(&s, false).unwrap();
        let black = p.bgra.as_chunks::<4>().0.iter().filter(|q| q[0] == 0).count();
        assert_eq!((p.w, black), (32, 20 * 20));
        s.attention = of(22, 200);
        s.overlay = none();
        assert_eq!((picture(&s, true).map(|p| p.w), picture(&s, false).map(|p| p.w)), (Some(22), Some(48)));
    }
}
