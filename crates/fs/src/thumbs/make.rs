//! Which file gets its picture from where.
use super::pic::{self, Pic};
use super::{outside, psd};
use crate::Cancel;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::Read;
use std::path::Path;

const DOCUMENTS: [&str; 5] = ["application/vnd.oasis.opendocument.", "application/vnd.openxmlformats-officedocument.", "application/epub+zip", "application/x-krita", "image/openraster"];
/// Photos as the camera saw them. They have a finished JPEG inside.
const RAW: [&str; 9] =
    ["image/x-canon-cr2", "image/x-canon-cr3", "image/x-nikon-nef", "image/x-sony-arw", "image/x-adobe-dng", "image/x-fuji-raf", "image/x-olympus-orf", "image/x-panasonic-rw2", "image/x-pentax-pef"];
const PSD: [&str; 3] = ["image/vnd.adobe.photoshop", "image/x-psd", "application/x-photoshop"];
/// What is read right here.
const PICTURES: [&str; 20] = [
    "image/jpeg",
    "image/png",
    "image/apng",
    "image/gif",
    "image/webp",
    "image/bmp",
    "image/tiff",
    "image/x-tga",
    "image/vnd.microsoft.icon",
    "image/x-icon",
    "image/qoi",
    "image/x-qoi",
    "image/x-portable-bitmap",
    "image/x-portable-graymap",
    "image/x-portable-pixmap",
    "image/x-portable-anymap",
    "image/x-dds",
    "image/x-exr",
    "image/vnd.radiance",
    "image/x-hdr",
];

pub fn is_psd(mime: &str) -> bool {
    PSD.contains(&mime)
}
pub fn is_document(mime: &str) -> bool {
    DOCUMENTS.iter().any(|d| mime.starts_with(d))
}
/// TypeScript has the ending of films from the television. Those are made of packets that are all of one size.
pub fn is_script(mime: &str, size: u64) -> bool {
    mime == "video/mp2t" && !size.is_multiple_of(188) && !size.is_multiple_of(192)
}
pub fn is_font(mime: &str) -> bool {
    mime.starts_with("font/") || mime.starts_with("application/x-font") || mime == "application/vnd.ms-opentype"
}
/// How big a picture is when it is shown, which takes only a look at its beginning.
pub fn size(path: &Path, mime: &str) -> Option<(u32, u32)> {
    if is_psd(mime) {
        return psd::size(path);
    }
    let mut head = vec![];
    File::open(path).ok()?.take(256 << 10).read_to_end(&mut head).ok()?;
    if mime.starts_with("image/svg") {
        return svg(&String::from_utf8_lossy(&head));
    }
    if head.get(4..8) == Some(b"ftyp") {
        return heif(&head);
    }
    if mime == "image/jxl" {
        return jxl(&head);
    }
    let turned = pic::exif(path).and_then(|e| e.get_field(exif::Tag::Orientation, exif::In::PRIMARY)?.value.get_uint(0));
    let (w, h) = if RAW.contains(&mime) { return None } else { pic::size(path)? };
    Some(if turned.is_some_and(|t| (5..=8).contains(&t)) { (h, w) } else { (w, h) })
}
/// As big as it wants to be.
fn svg(text: &str) -> Option<(u32, u32)> {
    let tag = &text[text.find("<svg")?..];
    let tag = &tag[..tag.find('>')?];
    let value = |name: &str| {
        let at = tag.match_indices(name).find(|(i, _)| tag[..*i].ends_with(char::is_whitespace) && tag[i + name.len()..].starts_with('='))?.0 + name.len() + 1;
        let quote = tag[at..].chars().next()?;
        tag[at + 1..].split(quote).next()
    };
    let px = |s: &str| s.trim_end_matches("px").trim().parse::<f64>().ok().map(|v| v.round() as u32);
    value("width").and_then(px).zip(value("height").and_then(px)).or_else(|| {
        let b: Vec<f64> = value("viewBox")?.split([' ', ',']).filter_map(|n| n.parse().ok()).collect();
        Some((b.get(2)?.round() as u32, b.get(3)?.round() as u32))
    })
}
/// JPEG XL writes its size with as few bits as it can, the lowest first.
fn jxl(head: &[u8]) -> Option<(u32, u32)> {
    let at = if head.starts_with(&[0xff, 0x0a]) { 0 } else { memchr::memmem::find(head, b"jxlc").map(|i| i + 4).or_else(|| memchr::memmem::find(head, b"jxlp").map(|i| i + 8))? };
    let bytes = head.get(at..)?.strip_prefix(&[0xff, 0x0a])?;
    let all = bytes.iter().take(12).enumerate().fold(0u128, |a, (i, b)| a | (*b as u128) << (i * 8));
    let mut used = 0;
    let mut bits = |n: u32| {
        let v = (all >> used) as u32 & ((1 << n) - 1);
        used += n;
        v
    };
    let small = bits(1) == 1;
    let side = |bits: &mut dyn FnMut(u32) -> u32| {
        if small {
            (bits(5) + 1) * 8
        } else {
            let n = [9, 13, 18, 30][bits(2) as usize];
            bits(n) + 1
        }
    };
    let h = side(&mut bits);
    let (a, b) = match bits(3) {
        0 => return Some((side(&mut bits), h)),
        r => [(1, 1), (12, 10), (4, 3), (3, 2), (16, 9), (5, 4), (2, 1)][r as usize - 1],
    };
    Some(((h as u64 * a / b) as u32, h))
}
/// HEIC and AVIF: each part says its size, and the whole is the biggest.
fn heif(head: &[u8]) -> Option<(u32, u32)> {
    let number = |i: usize| head.get(i..i + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
    let (w, h) = memchr::memmem::find_iter(head, b"ispe").filter_map(|i| Some((number(i + 8)?, number(i + 12)?))).max_by_key(|(w, h)| *w as u64 * *h as u64)?;
    let turned = memchr::memmem::find(head, b"irot").and_then(|i| head.get(i + 4)).is_some_and(|a| a & 1 == 1);
    Some(if turned { (h, w) } else { (w, h) })
}
pub fn can(mime: &str) -> bool {
    PICTURES.contains(&mime)
        || is_psd(mime)
        || RAW.contains(&mime)
        || outside::can(mime)
        || mime.starts_with("audio/")
        || (mime.starts_with("video/") && outside::able("ffmpegthumbnailer"))
        || (mime == "application/pdf" && outside::able("pdftoppm"))
        || (mime == "font/woff2" && outside::able("gnome-thumbnail-font"))
        || is_document(mime)
        || is_comic(mime)
}
/// At most `px` on a side. Nothing if the file has no picture, or is broken.
pub fn make(path: &Path, mime: &str, px: u32, stop: &Cancel) -> Option<Pic> {
    let own = || match mime {
        m if is_psd(m) => psd::read(path, px, &|| !stop.is()),
        m if PICTURES.contains(&m) => pic::open(path, px).map(|p| p.0),
        m if m.starts_with("audio/") => pic::from_bytes(&cover(path)?, px).map(|p| p.0),
        m if m.starts_with("video/") => video(path, px, stop),
        "application/pdf" => page(path, 1, px, stop),
        m if RAW.contains(&m) => raw(path, px),
        "font/woff2" => outside::make(path, "font/woff", px, stop),
        m if is_document(m) => document(path, px),
        m if is_comic(m) => comic(path, 0..1, px, stop)?.0.pop(),
        // The ending can be wrong.
        m if m.starts_with("image/") && ours(path) => pic::open(path, px).map(|p| p.0),
        _ => None,
    };
    // A decoder that gives up on a broken file must not take its thread along.
    let own = std::panic::catch_unwind(std::panic::AssertUnwindSafe(own)).ok().flatten();
    // Others know no more about a broken one of these, and take seconds to see it.
    let enough = || mime.starts_with("audio/") || (mime.starts_with("image/") && (ours(path) || vast(path, mime))) || (mime.starts_with("video/") && outside::able("ffmpegthumbnailer"));
    own.or_else(|| if stop.is() || enough() { None } else { outside::make(path, mime, px, stop) })
}
/// Too big for us, and the tools of the system end with a crash on it. A drawing is as small as it is asked for.
fn vast(path: &Path, mime: &str) -> bool {
    !mime.starts_with("image/svg") && size(path, mime).is_some_and(|(w, h)| w as u64 * h as u64 > pic::MOST)
}
/// By its first bytes.
fn ours(path: &Path) -> bool {
    let mut head = [0; 12];
    let read = File::open(path).and_then(|mut f| f.read_exact(&mut head)).is_ok();
    read && (head.starts_with(b"\x89PNG") || head.starts_with(b"\xff\xd8\xff") || head.starts_with(b"GIF8") || head.starts_with(b"BM") || &head[8..] == b"WEBP")
}
/// Without the strips of film that the file in `/usr/share/thumbnailers` asks for.
fn video(path: &Path, px: u32, stop: &Cancel) -> Option<Pic> {
    let px_ = px.to_string();
    outside::picture(path, "ffmpegthumbnailer", |out| ["-i".into(), path.into(), "-o".into(), out.into(), "-s".into(), OsString::from(&px_), "-c".into(), "png".into()].into(), px, stop)
}
/// One page of a PDF, the first is 1.
pub fn page(path: &Path, page: usize, px: u32, stop: &Cancel) -> Option<Pic> {
    let (n, px_) = (page.to_string(), px.to_string());
    let args = ["-f", &n, "-l", &n, "-singlefile", "-scale-to", &px_, "-jpeg", "-jpegopt", "quality=92"].map(OsStr::new);
    let args: Vec<&OsStr> = args.into_iter().chain([path.as_os_str()]).collect();
    pic::from_bytes(&outside::about(path, "pdftoppm", &args, 64 << 20, stop)?, px).map(|p| p.0)
}
/// Gives up after a while. A file that was not loaded to its end is full of zeros, and looking for music in them takes minutes.
pub struct Patient {
    file: File,
    left: usize,
    until: std::time::Instant,
}
impl Read for Patient {
    fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
        let n = self.file.read(to)?;
        self.left = self.left.checked_sub(n).filter(|_| std::time::Instant::now() < self.until).ok_or_else(|| std::io::Error::other("too much to read"))?;
        Ok(n)
    }
}
impl std::io::Seek for Patient {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        self.file.seek(to)
    }
}
/// A piece of music, to read its tags.
pub fn sound(path: &Path, options: lofty::config::ParseOptions) -> Option<lofty::file::TaggedFile> {
    let from = std::io::BufReader::new(Patient { file: File::open(path).ok()?, left: 96 << 20, until: std::time::Instant::now() + std::time::Duration::from_secs(10) });
    let mut probe = lofty::probe::Probe::new(from).guess_file_type().ok()?;
    if probe.file_type().is_none() {
        probe = probe.set_file_type(lofty::file::FileType::from_path(path)?);
    }
    probe.options(options).read().ok()
}
/// The picture in the tags of a piece of music, the one of the front if there are more.
pub fn cover(path: &Path) -> Option<Vec<u8>> {
    use lofty::file::TaggedFileExt;
    use lofty::picture::PictureType;
    let file = sound(path, lofty::config::ParseOptions::new().read_properties(false))?;
    let all: Vec<_> = file.tags().iter().flat_map(|t| t.pictures()).collect();
    all.iter().find(|p| p.pic_type() == PictureType::CoverFront).or(all.first()).map(|p| p.data().to_vec())
}
/// The picture a document brings along, or the cover of a book.
fn document(path: &Path, px: u32) -> Option<Pic> {
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(File::open(path).ok()?)).ok()?;
    let name = ["mergedimage.png", "Thumbnails/thumbnail.png", "docProps/thumbnail.jpeg", "docProps/thumbnail.jpg", "docProps/thumbnail.png"]
        .into_iter()
        .find(|n| zip.index_for_name(n).is_some())
        .map(String::from);
    let name = match name {
        Some(n) => n,
        None => {
            let mut all: Vec<(bool, u64, String)> = vec![];
            for i in 0..zip.len() {
                let f = zip.by_index_raw(i).ok()?;
                let Ok(name) = f.name().map(String::from) else { continue };
                let low = name.to_lowercase();
                if [".jpg", ".jpeg", ".png"].iter().any(|e| low.ends_with(e)) {
                    all.push((low.contains("cover"), f.size(), name));
                }
            }
            // Only books have one that nobody names. The pictures in a letter say little about it.
            all.into_iter().filter(|p| p.0).max()?.2
        }
    };
    let mut bytes = vec![];
    zip.by_name(&name).ok()?.take(64 << 20).read_to_end(&mut bytes).ok()?;
    pic::from_bytes(&bytes, px).map(|p| p.0)
}
pub fn is_comic(mime: &str) -> bool {
    matches!(mime, "application/vnd.comicbook+zip" | "application/x-cbz")
}
/// The pages of a comic are pictures in a zip, in the order of their names. Those of `pages`, and how many there are.
pub fn comic(path: &Path, pages: std::ops::Range<usize>, px: u32, stop: &Cancel) -> Option<(Vec<Pic>, usize)> {
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(File::open(path).ok()?)).ok()?;
    let picture = |n: &String| {
        let n = n.to_lowercase();
        [".jpg", ".jpeg", ".png", ".webp", ".gif"].iter().any(|e| n.ends_with(e)) && !n.starts_with("__macosx")
    };
    let mut all: Vec<String> = (0..zip.len()).filter_map(|i| zip.by_index_raw(i).ok()?.name().ok().map(String::from)).filter(picture).collect();
    // 2 comes before 10.
    all.sort_by_cached_key(|n| {
        let mut key = String::new();
        let mut digits = String::new();
        for c in n.to_lowercase().chars().chain(['\0']) {
            if c.is_ascii_digit() {
                digits.push(c);
                continue;
            }
            if !digits.is_empty() {
                key.push_str(&format!("{:0>12}", std::mem::take(&mut digits)));
            }
            key.push(c);
        }
        key
    });
    let mut got = vec![];
    for name in all.iter().skip(pages.start).take(pages.len()) {
        if stop.is() {
            return None;
        }
        let mut bytes = vec![];
        zip.by_name(name).ok()?.take(64 << 20).read_to_end(&mut bytes).ok()?;
        got.push(pic::from_bytes(&bytes, px)?.0);
    }
    (!got.is_empty()).then_some((got, all.len()))
}
/// The biggest JPEG in the file that can be read. What the camera measured is packed as JPEG too, but of a kind that is no picture.
fn raw(path: &Path, px: u32) -> Option<Pic> {
    let mut all = vec![];
    File::open(path).ok()?.take(150 << 20).read_to_end(&mut all).ok()?;
    let starts = memchr::memmem::find_iter(&all, b"\xff\xd8\xff").take(50);
    let mut found: Vec<(u64, usize)> = starts.filter_map(|i| pic::size_of(&all[i..]).map(|(w, h)| (w as u64 * h as u64, i))).collect();
    found.sort_unstable();
    let pic = found.iter().rev().find_map(|(_, i)| pic::from_bytes(&all[*i..], px))?.0;
    // The picture inside is seldom turned, and says nothing about it.
    let exif = exif::Reader::new().read_from_container(&mut std::io::Cursor::new(&all)).ok();
    let turn = exif.and_then(|e| e.get_field(exif::Tag::Orientation, exif::In::PRIMARY)?.value.get_uint(0));
    Some(pic.turned(turn.unwrap_or(1) as u8))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_of_a_comic_are_in_order() {
        use std::io::Write;
        let at = std::env::temp_dir().join(format!("smooth-comic-{}.cbz", std::process::id()));
        let mut z = zip::ZipWriter::new(File::create(&at).unwrap());
        for (name, w) in [("p/10.png", 10), ("p/2.png", 2), ("p/1.png", 1), ("info.xml", 0)] {
            z.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            let mut v = std::io::Cursor::new(vec![]);
            if w > 0 {
                image::RgbImage::new(w, 10).write_to(&mut v, image::ImageFormat::Png).unwrap();
            }
            z.write_all(v.get_ref()).unwrap();
        }
        z.finish().unwrap();
        let (got, all) = comic(&at, 1..9, 64, &Cancel::default()).unwrap();
        std::fs::remove_file(&at).unwrap();
        assert_eq!((got.iter().map(|p| p.w).collect::<Vec<_>>(), all), (vec![2, 10], 3));
    }
    #[test]
    fn nobody_is_asked_about_a_vast_picture() {
        let at = std::env::temp_dir().join(format!("smooth-vast-{}", std::process::id()));
        let is = |text: &str, mime| {
            std::fs::write(&at, text).unwrap();
            vast(&at, mime)
        };
        assert!(is("P6 30000 30000 255\n", "image/x-portable-pixmap"));
        assert!(!is("P6 3000 3000 255\n", "image/x-portable-pixmap"));
        assert!(!is("<svg width=\"30000\" height=\"30000\">", "image/svg+xml"));
        assert!(!is("no picture", "image/x-portable-pixmap"));
        std::fs::remove_file(&at).unwrap();
    }
    #[test]
    fn sizes() {
        assert_eq!(svg("<?xml?><svg xmlns=\"x\" stroke-width=\"9\" width=\"24px\" height='12'>"), Some((24, 12)));
        assert_eq!(svg("<svg width=\"100%\"\n viewBox=\"0 0 48.4 24\">"), Some((48, 24)));
        assert_eq!(svg("<svg>"), None);
        // 800 high and 3:2: no small one, 9 bits are too few, so 13 with 799, and then the 4.
        let bits = 1u32 << 1 | 799 << 3 | 4 << 16;
        let code = [&[0xff, 0x0a][..], &bits.to_le_bytes(), &[0; 9]].concat();
        assert_eq!((jxl(&code), jxl(&[b"\0\0\0\x0cJXL \r\n\x87\n\0\0\0\0jxlc", &code[..]].concat()), jxl(b"no")), (Some((1200, 800)), Some((1200, 800)), None));
        let part = |w: u32, h: u32| [&b"\0\0\0\x14ispe\0\0\0\0"[..], &w.to_be_bytes(), &h.to_be_bytes()].concat();
        let file = [b"\0\0\0\x18ftypheic".to_vec(), part(512, 512), part(4032, 3024), part(320, 240)].concat();
        assert_eq!((heif(&file), heif(&[file.clone(), b"\0\0\0\x09irot\x03".to_vec()].concat()), heif(b"ispe")), (Some((4032, 3024)), Some((3024, 4032)), None));
    }

    #[test]
    fn the_biggest_picture_inside_a_raw_photo() {
        let jpeg = |w, h| {
            let mut v = std::io::Cursor::new(vec![]);
            image::RgbImage::from_pixel(w, h, image::Rgb([200, 0, 0])).write_to(&mut v, image::ImageFormat::Jpeg).unwrap();
            v.into_inner()
        };
        // A TIFF that says only how it was held: turned to the right.
        let head = [&b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0"[..]].concat();
        let all = [head, jpeg(16, 8), vec![0; 99], jpeg(80, 40), b"\xff\xd8\xff\xc3 no picture".to_vec()].concat();
        let at = std::env::temp_dir().join(format!("smooth-raw-{}.nef", std::process::id()));
        std::fs::write(&at, all).unwrap();
        let p = raw(&at, 64).unwrap();
        std::fs::remove_file(&at).unwrap();
        assert_eq!((p.w, p.h), (32, 64));
    }
}
