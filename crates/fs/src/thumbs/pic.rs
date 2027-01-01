//! A picture in memory, and reading the usual kinds of files into one. All of it is safe code in this program: a broken file is
//! an error, not the end.
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageReader, Limits};
use smooth_kit::gtk::prelude::*;
use smooth_kit::{gdk, glib};
use std::fs::File;
use std::io::{BufRead, BufReader, Seek};
use std::path::Path;
use std::sync::Mutex;

/// Red, green, blue and how much covers, which the colours are multiplied with already.
#[derive(Clone, Debug, PartialEq)]
pub struct Pic {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}
/// A picture needs four bytes for each dot. Bigger ones are left alone.
pub const MOST: u64 = 400_000_000;
/// From here on one at a time, so that a folder of them does not fill the memory.
const HUGE: u64 = 40_000_000;
static ALONE: Mutex<()> = Mutex::new(());

impl Pic {
    pub fn texture(&self) -> gdk::Texture {
        let bytes = glib::Bytes::from(&self.px);
        gdk::MemoryTexture::new(self.w as i32, self.h as i32, gdk::MemoryFormat::R8g8b8a8Premultiplied, &bytes, self.w as usize * 4).upcast()
    }
    /// From colours that are not multiplied yet.
    pub fn plain(w: u32, h: u32, mut px: Vec<u8>) -> Pic {
        for p in px.chunks_exact_mut(4).filter(|p| p[3] < 255) {
            let a = p[3] as u16;
            p[..3].iter_mut().for_each(|c| *c = ((*c as u16 * a + 127) / 255) as u8);
        }
        Pic { w, h, px }
    }
    /// As files keep it.
    pub fn unmultiplied(&self) -> Vec<u8> {
        let mut px = self.px.clone();
        for p in px.chunks_exact_mut(4).filter(|p| p[3] > 0 && p[3] < 255) {
            let a = p[3] as u16;
            p[..3].iter_mut().for_each(|c| *c = ((*c as u16 * 255 + a / 2) / a).min(255) as u8);
        }
        px
    }
    /// Made smaller, so that it fits into `max` × `max`: each dot is the mean of those it stands for.
    pub fn fit(self, max: u32) -> Pic {
        let (w, h) = fitted(self.w, self.h, max);
        if (w, h) == (self.w, self.h) {
            return self;
        }
        let (columns, rows) = (shares(self.w, w), shares(self.h, h));
        let mut px = vec![0u8; w as usize * h as usize * 4];
        let long = self.w as usize * 4;
        let mut wide = vec![0u32; w as usize * 4];
        let mut sum = vec![0u64; w as usize * 4];
        for (y, (first, parts)) in rows.iter().enumerate() {
            sum.fill(0);
            for (i, part) in parts.iter().enumerate() {
                let row = &self.px[(first + i) * long..][..long];
                for (to, (first, parts)) in wide.chunks_exact_mut(4).zip(&columns) {
                    let mut c = [0u32; 4];
                    for (p, part) in row[first * 4..].chunks_exact(4).zip(parts) {
                        (0..4).for_each(|i| c[i] += p[i] as u32 * part);
                    }
                    to.copy_from_slice(&c);
                }
                sum.iter_mut().zip(&wide).for_each(|(s, v)| *s += *v as u64 * *part as u64);
            }
            let to = &mut px[y * w as usize * 4..][..w as usize * 4];
            to.iter_mut().zip(&sum).for_each(|(t, s)| *t = ((s + (1 << 31)) >> 32) as u8);
        }
        Pic { w, h, px }
    }
    /// As the number of EXIF says: 1 stays as it is, 6 is turned to the right.
    pub fn turned(self, how: u8) -> Pic {
        let Some(how) = Orientation::from_exif(how).filter(|h| *h != Orientation::NoTransforms) else { return self };
        let Some(all) = image::RgbaImage::from_raw(self.w, self.h, self.px) else { return Pic { w: 1, h: 1, px: vec![0; 4] } };
        let mut all = DynamicImage::ImageRgba8(all);
        all.apply_orientation(how);
        Pic { w: all.width(), h: all.height(), px: all.into_rgba8().into_raw() }
    }
    /// On white paper.
    pub fn on_paper(mut self) -> Pic {
        for p in self.px.chunks_exact_mut(4) {
            let free = 255 - p[3];
            p[..3].iter_mut().for_each(|c| *c = c.saturating_add(free));
            p[3] = 255;
        }
        self
    }
}
/// The size that fits into `max` × `max`, never bigger than it is.
pub fn fitted(w: u32, h: u32, max: u32) -> (u32, u32) {
    let big = w.max(h).max(1);
    if big <= max {
        return (w, h);
    }
    let to = |v: u32| ((v as u64 * max as u64 + big as u64 / 2) / big as u64).max(1) as u32;
    (to(w), to(h))
}
/// For each new dot the first old one, and how much of each counts. The parts of one are 65536 together.
fn shares(from: u32, to: u32) -> Vec<(usize, Vec<u32>)> {
    let step = from as f64 / to as f64;
    (0..to)
        .map(|i| {
            let (a, b) = (i as f64 * step, ((i + 1) as f64 * step).min(from as f64));
            let (first, last) = (a as usize, (b.ceil() as usize).min(from as usize));
            let mut parts: Vec<u32> = (first..last).map(|k| (((b.min(k as f64 + 1.0) - a.max(k as f64)) / step) * 65536.0) as u32).collect();
            let missing = 65536 - parts.iter().sum::<u32>().min(65536);
            let middle = parts.len() / 2;
            parts[middle] += missing;
            (first, parts)
        })
        .collect()
}

/// The first picture of a file, turned the way it was taken, at most `max` on a side, and the size it really has.
pub fn open(path: &Path, max: u32) -> Option<(Pic, u32, u32)> {
    read(reader(path)?, max)
}
pub fn from_bytes(bytes: &[u8], max: u32) -> Option<(Pic, u32, u32)> {
    read(ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?, max)
}
/// Most decoders take the whole file into memory, and no picture is as big as this.
const MOST_BYTES: u64 = 1 << 30;
pub fn file(path: &Path) -> Option<BufReader<File>> {
    let f = crate::ops::sys::open_file(path).ok()?;
    (f.metadata().ok()?.len() <= MOST_BYTES).then(|| BufReader::new(f))
}
/// What is in it counts, not its ending. Only TGA has nothing to know it by.
fn reader(path: &Path) -> Option<ImageReader<BufReader<File>>> {
    let mut r = ImageReader::new(file(path)?).with_guessed_format().ok()?;
    if r.format().is_none() && path.extension().is_some_and(|e| e.eq_ignore_ascii_case("tga")) {
        r.set_format(image::ImageFormat::Tga);
    }
    r.format().map(|_| r)
}
/// What the camera wrote. Of a photo it is at the beginning, of others the whole file is read for it.
pub fn exif(path: &Path) -> Option<exif::Exif> {
    let mut f = file(path)?;
    if !f.fill_buf().ok()?.starts_with(&[0xff, 0xd8]) && f.get_ref().metadata().ok()?.len() > 200 << 20 {
        return None;
    }
    let read = || exif::Reader::new().continue_on_error(true).read_from_container(&mut f).or_else(|e| e.distill_partial_result(|_| ())).ok();
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(read)).ok().flatten()
}
fn read<R: BufRead + Seek>(mut r: ImageReader<R>, max: u32) -> Option<(Pic, u32, u32)> {
    let mut limits = Limits::default();
    limits.max_alloc = Some(MOST * 4);
    r.limits(limits);
    let mut from = r.into_decoder().ok()?;
    let (w, h) = from.dimensions();
    let dots = w as u64 * h as u64;
    if dots == 0 || dots > MOST {
        return None;
    }
    let _alone = (dots > HUGE).then(|| ALONE.lock().unwrap_or_else(|e| e.into_inner()));
    let turn = from.orientation().ok();
    let all = match DynamicImage::from_decoder(from).ok()? {
        p @ (DynamicImage::ImageRgb32F(_) | DynamicImage::ImageRgba32F(_)) => shown(p.into_rgba32f()),
        p => p.into_rgba8(),
    };
    let small = Pic::plain(w, h, all.into_raw()).fit(max);
    let turn = turn.map_or(1, |t| t.to_exif());
    Some((small.turned(turn), if turn > 4 { h } else { w }, if turn > 4 { w } else { h }))
}
/// Light as it was measured can be brighter than any screen. What is too bright comes closer to white, but never reaches it.
fn shown(p: image::Rgba32FImage) -> image::RgbaImage {
    let (w, h) = p.dimensions();
    let light = |v: f32| {
        let v = if v.is_nan() { 0.0 } else { v.clamp(0.0, 65504.0) };
        ((v / (1.0 + v)).sqrt() * 255.0).round() as u8
    };
    let px = p.pixels().flat_map(|p| [light(p[0]), light(p[1]), light(p[2]), (p[3].clamp(0.0, 1.0) * 255.0).round() as u8]).collect();
    image::RgbaImage::from_raw(w, h, px).unwrap_or_default()
}
/// How big it is, which takes only a look at its beginning. Not turned.
pub fn size(path: &Path) -> Option<(u32, u32)> {
    reader(path)?.into_dimensions().ok()
}
pub fn size_of(bytes: &[u8]) -> Option<(u32, u32)> {
    ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?.into_dimensions().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_smaller_picture_is_the_mean_of_the_big_one() {
        let px: Vec<u8> = (0..16).flat_map(|i| if i % 2 == 0 { [255, 0, 0, 255] } else { [0, 0, 255, 255] }).collect();
        let p = Pic { w: 4, h: 4, px }.fit(2);
        assert_eq!((p.w, p.h), (2, 2));
        assert!(p.px.chunks(4).all(|p| p == [128, 0, 128, 255]), "{:?}", p.px);
        let white = Pic { w: 1000, h: 7, px: vec![255; 28000] }.fit(33);
        assert_eq!((white.w, white.h), (33, 1));
        assert!(white.px.iter().all(|c| *c == 255), "nothing is lost by rounding");
    }
    #[test]
    fn small_ones_stay_as_they_are() {
        assert_eq!(fitted(20, 10, 96), (20, 10));
        assert_eq!(fitted(4000, 3000, 256), (256, 192));
        assert_eq!(fitted(9000, 3, 256), (256, 1));
    }
    #[test]
    fn what_covers_half_keeps_its_colour() {
        let p = Pic::plain(1, 1, vec![200, 100, 0, 128]);
        assert_eq!(p.px, [100, 50, 0, 128]);
        assert!(p.unmultiplied().iter().zip([200u8, 100, 0, 128]).all(|(a, b)| a.abs_diff(b) < 2));
        assert_eq!(p.on_paper().px, [227, 177, 127, 255]);
    }
    #[test]
    fn a_file_of_many_gigabytes_is_left_alone() {
        let at = std::env::temp_dir().join(format!("smooth-hole-{}.jpg", std::process::id()));
        let f = File::create(&at).unwrap();
        // They take no space on the disk, but would in memory.
        for size in [900 << 20, 50 << 30] {
            f.set_len(size).unwrap();
            let begin = std::time::Instant::now();
            assert!(open(&at, 64).is_none() && super::size(&at).is_none() && exif(&at).is_none());
            assert!(begin.elapsed().as_secs() < 5, "it was read");
        }
        std::fs::remove_file(&at).unwrap();
    }
    #[test]
    fn broken_files_are_no_pictures() {
        assert!(from_bytes(b"", 64).is_none());
        assert!(from_bytes(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\xff\xff\xff\xff\xff\xff\xff\xff\x08\x06\0\0\0", 64).is_none());
        assert!(from_bytes(b"GIF89a\xff\xff\xff\xff", 64).is_none());
    }
}
