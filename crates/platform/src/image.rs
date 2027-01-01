//! Pictures: reading, writing, and the little that is done with them in main memory.
use crate::{Error, Result};
use gdk_pixbuf::{prelude::*, Pixbuf, PixbufLoader};
use std::cell::Cell;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::rc::Rc;

/// Premultiplied BGRA.
#[derive(Clone, PartialEq, Eq)]
pub struct Pixels {
    pub w: u32,
    pub h: u32,
    pub bgra: Vec<u8>,
}
impl std::fmt::Debug for Pixels {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Pixels({}×{})", self.w, self.h)
    }
}

impl Pixels {
    pub fn rgba(&self) -> Vec<u8> {
        self.bgra.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0], p[3]]).collect()
    }
    /// Shrink by averaging; used for colour extraction and blurring.
    pub fn shrink(&self, w: u32, h: u32) -> Pixels {
        let (w, h) = (w.clamp(1, self.w.max(1)), h.clamp(1, self.h.max(1)));
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            let (y0, y1) = (y * self.h / h, ((y + 1) * self.h / h).max(y * self.h / h + 1));
            for x in 0..w {
                let (x0, x1) = (x * self.w / w, ((x + 1) * self.w / w).max(x * self.w / w + 1));
                let mut s = [0u32; 4];
                for yy in y0..y1 {
                    for p in self.bgra[((yy * self.w + x0) * 4) as usize..((yy * self.w + x1) * 4) as usize].as_chunks::<4>().0 {
                        for i in 0..4 {
                            s[i] += p[i] as u32;
                        }
                    }
                }
                let n = (y1 - y0) * (x1 - x0);
                out.extend(s.map(|v| (v / n) as u8));
            }
        }
        Pixels { w, h, bgra: out }
    }
    /// Three box passes: close to a Gaussian and fast.
    pub fn blur(&mut self, radius: usize) {
        let (w, h) = (self.w as usize, self.h as usize);
        if w == 0 || h == 0 || radius == 0 {
            return;
        }
        let mut tmp = vec![0u8; self.bgra.len()];
        let pass = |src: &[u8], dst: &mut [u8], n: usize, lines: usize, step: usize, line: usize| {
            for l in 0..lines {
                let at = |i: isize| l * line + (i.clamp(0, n as isize - 1) as usize) * step;
                for c in 0..4 {
                    let r = radius as isize;
                    let mut sum: u32 = (-r..=r).map(|i| src[at(i) + c] as u32).sum();
                    for i in 0..n as isize {
                        dst[at(i) + c] = ((sum + r as u32) / (2 * r as u32 + 1)) as u8;
                        sum = sum + src[at(i + r + 1) + c] as u32 - src[at(i - r) + c] as u32;
                    }
                }
            }
        };
        for _ in 0..3 {
            pass(&self.bgra, &mut tmp, w, h, 4, w * 4);
            pass(&tmp, &mut self.bgra, h, w, w * 4, 4);
        }
    }
}

/// The most pixels we open, which is more than any camera makes. A file of a few kilobytes can hold a thousand times
/// as many, and they would fill the memory.
pub(crate) const MOST: u64 = 1 << 28;
/// What is said about a picture that is too large to open.
const HUGE: &str = "a picture of an impossible size";

fn wrong(e: impl std::fmt::Display) -> Error {
    Error(e.to_string())
}

/// What the system's reader made of a picture, turned the way the camera was held.
pub fn from_pixbuf(p: &Pixbuf) -> Pixels {
    let p = p.apply_embedded_orientation().unwrap_or_else(|| p.clone());
    let (w, h, line, n) = (p.width() as usize, p.height() as usize, p.rowstride() as usize, p.n_channels() as usize);
    let src = p.read_pixel_bytes();
    let mut bgra = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for q in src[y * line..][..w * n].chunks_exact(n) {
            let a = if n == 4 { q[3] as u32 } else { 255 };
            let by = |v: u8| ((v as u32 * a + 127) / 255) as u8;
            bgra.extend_from_slice(&[by(q[2]), by(q[1]), by(q[0]), a as u8]);
        }
    }
    Pixels { w: w as u32, h: h as u32, bgra }
}
/// Decode a picture file, scaled down so that its longer side is at most `max` (0: as it is). A drawing (SVG) is made
/// in the size asked for.
pub fn load(path: &str, max: u32) -> Result<Pixels> {
    let drawn = path.rsplit('.').next().is_some_and(|e| e.eq_ignore_ascii_case("svg") || e.eq_ignore_ascii_case("svgz"));
    read(open(path.as_ref())?, max, drawn)
}
pub fn decode(bytes: &[u8], max: u32) -> Result<Pixels> {
    read(bytes, max, false)
}
/// A file somebody else has named. It may be a pipe nobody writes into, or a device without an end; opening one is
/// enough to wait for ever.
pub(crate) fn open(path: &Path) -> std::io::Result<File> {
    if std::fs::metadata(path)?.is_file() {
        File::open(path)
    } else {
        Err(std::io::ErrorKind::InvalidInput.into())
    }
}
/// Piece by piece, so that what is no picture is left after the first one, however long it is.
fn read(mut from: impl Read, max: u32, drawn: bool) -> Result<Pixels> {
    let l = PixbufLoader::new();
    let huge = Rc::new(Cell::new(false));
    let seen = huge.clone();
    // Asked before anything is decoded, so one pass is enough.
    l.connect_size_prepared(move |l, w, h| {
        seen.set(too_large(w as u64, h as u64));
        if seen.get() {
            l.set_size(1, 1);
        } else if max > 0 && (drawn || w.max(h) > max as i32) {
            let k = max as f64 / w.max(h) as f64;
            let side = |v: i32| ((v as f64 * k).round() as i32).max(1);
            l.set_size(side(w), side(h));
        }
    });
    let fed = feed(&l, &mut from);
    // It has to be closed even when it has failed.
    let closed = l.close().map_err(wrong);
    if huge.get() {
        return Err(Error::new(HUGE));
    }
    fed.and(closed)?;
    Ok(from_pixbuf(&l.pixbuf().ok_or_else(|| Error::new("not a picture"))?))
}
fn feed(l: &PixbufLoader, from: &mut impl Read) -> Result<()> {
    let mut piece = vec![0; 1 << 16];
    let mut first = true;
    loop {
        let n = from.read(&mut piece)?;
        if n == 0 {
            return Ok(());
        }
        if std::mem::take(&mut first) && png_size(&piece[..n]).is_some_and(|(w, h)| too_large(w, h)) {
            return Err(Error::new(HUGE));
        }
        l.write(&piece[..n]).map_err(wrong)?;
    }
}
fn too_large(w: u64, h: u64) -> bool {
    w * h > MOST
}
/// What a PNG file says about its size. The system's reader decodes all of it even when nobody wants it any more, and
/// no other kind packs so much into so little.
fn png_size(b: &[u8]) -> Option<(u64, u64)> {
    let side = |at: usize| Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?) as u64);
    b.starts_with(b"\x89PNG\r\n\x1a\n").then_some((side(16)?, side(20)?))
}
pub fn save_png(path: &std::path::Path, p: &Pixels) -> Result<()> {
    std::fs::write(path, png(p)?)?;
    Ok(())
}
/// The bytes of a PNG file.
pub fn png(p: &Pixels) -> Result<Vec<u8>> {
    let s = cairo::ImageSurface::create_for_data(p.bgra.clone(), cairo::Format::ARgb32, p.w as i32, p.h as i32, p.w as i32 * 4).map_err(wrong)?;
    let mut out = vec![];
    s.write_to_png(&mut out).map_err(wrong)?;
    Ok(out)
}

/// Trim transparent margins, so icons from different sources end up the same size.
pub fn trim(p: Pixels) -> Pixels {
    let (w, h) = (p.w as usize, p.h as usize);
    let on = |x: usize, y: usize| p.bgra[(y * w + x) * 4 + 3] > 12;
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for y in 0..h {
        for x in 0..w {
            if on(x, y) {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
            }
        }
    }
    if x1 <= x0 {
        return p;
    }
    // Keep it square and centred.
    let s = (x1 - x0).max(y1 - y0);
    if s * 100 >= w.max(h) * 92 {
        return p;
    }
    let (cx, cy) = (x0 + x1, y0 + y1);
    let mut out = vec![0u8; s * s * 4];
    for y in 0..s {
        for x in 0..s {
            let (sx, sy) = ((cx + 2 * x) as isize - s as isize, (cy + 2 * y) as isize - s as isize);
            let (sx, sy) = (sx / 2, sy / 2);
            if sx >= 0 && sy >= 0 && (sx as usize) < w && (sy as usize) < h {
                let i = (sy as usize * w + sx as usize) * 4;
                out[(y * s + x) * 4..][..4].copy_from_slice(&p.bgra[i..i + 4]);
            }
        }
    }
    Pixels { w: s as u32, h: s as u32, bgra: out }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn trimming_keeps_the_drawing() {
        let mut p = Pixels { w: 32, h: 32, bgra: vec![0; 32 * 32 * 4] };
        for y in 12..20 {
            for x in 8..24 {
                p.bgra[(y * 32 + x) * 4 + 3] = 255;
            }
        }
        let t = trim(p);
        assert_eq!((t.w, t.h), (16, 16));
        assert_eq!(t.bgra.as_chunks::<4>().0.iter().filter(|q| q[3] == 255).count(), 8 * 16);
    }
    #[test]
    fn blur_keeps_brightness() {
        let mut p = Pixels { w: 40, h: 20, bgra: vec![100; 40 * 20 * 4] };
        p.blur(6);
        assert!(p.bgra.iter().all(|v| *v == 100));
        assert_eq!(p.shrink(4, 4).bgra, vec![100; 64]);
    }
    #[test]
    fn a_png_comes_back_as_it_was() {
        // Blue, half of it transparent, and nothing at all.
        let p = Pixels { w: 2, h: 2, bgra: [[255, 0, 0, 255], [128, 0, 0, 128], [0, 0, 0, 0], [10, 20, 30, 255]].concat() };
        assert_eq!(decode(&png(&p).unwrap(), 0).unwrap().bgra, p.bgra);
        let wide = Pixels { w: 40, h: 10, bgra: vec![255; 1600] };
        let small = decode(&png(&wide).unwrap(), 20).unwrap();
        assert_eq!((small.w, small.h), (20, 5));
        assert!(decode(b"nothing", 0).is_err());
    }
    #[test]
    fn what_is_no_picture_neither_hangs_nor_fills_the_memory() {
        let at = |name: &str| std::env::temp_dir().join(format!("smooth-{}-{name}", std::process::id()));
        // Whoever opens a pipe nobody writes into waits for ever, and `/dev/zero` has no end.
        let pipe = at("pipe");
        assert_eq!(unsafe { libc::mkfifo(std::ffi::CString::new(pipe.to_str().unwrap()).unwrap().as_ptr(), 0o600) }, 0);
        let (tx, rx) = std::sync::mpsc::channel();
        let paths = [pipe.to_string_lossy().into_owned(), "/dev/zero".into(), "/tmp".into(), "/does/not/exist".into()];
        std::thread::spawn(move || paths.iter().for_each(|p| tx.send(load(p, 64).is_err()).unwrap()));
        for _ in 0..4 {
            assert_eq!(rx.recv_timeout(std::time::Duration::from_secs(1)), Ok(true));
        }
        std::fs::remove_file(&pipe).unwrap();
        // The beginning of a PNG file that says it is 40000 pixels wide and as high.
        let mut huge = png(&Pixels { w: 1, h: 1, bgra: vec![0; 4] }).unwrap();
        huge[16..24].copy_from_slice(&[0, 0, 0x9c, 0x40, 0, 0, 0x9c, 0x40]);
        assert_eq!(decode(&huge, 64), Err(Error::new(HUGE)));
    }
    #[test]
    fn drawings_are_made_in_the_size_asked_for_and_pictures_only_shrink() {
        let path = std::env::temp_dir().join(format!("smooth-{}.svg", std::process::id()));
        std::fs::write(&path, r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="8"><rect width="16" height="8"/></svg>"#).unwrap();
        let size = |max: u32| load(path.to_str().unwrap(), max).map(|p| (p.w, p.h));
        assert_eq!((size(0), size(64), size(4)), (Ok((16, 8)), Ok((64, 32)), Ok((4, 2))));
        std::fs::write(&path, png(&Pixels { w: 30, h: 2, bgra: vec![9; 240] }).unwrap()).unwrap();
        let other = path.with_extension("png");
        std::fs::rename(&path, &other).unwrap();
        let size = |max: u32| load(other.to_str().unwrap(), max).map(|p| (p.w, p.h));
        assert_eq!((size(0), size(64), size(10)), (Ok((30, 2)), Ok((30, 2)), Ok((10, 1))));
        std::fs::remove_file(&other).unwrap();
    }
}
