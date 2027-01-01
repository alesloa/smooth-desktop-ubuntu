//! The pictures all programs of the desktop share, as
//! <https://specifications.freedesktop.org/thumbnail-spec/latest/> has them.
use super::pic::Pic;
use smooth_kit::gio::prelude::*;
use smooth_kit::{gio, glib};
use std::fs;
use std::io::BufReader;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

const SIZES: [(u32, &str); 4] = [(128, "normal"), (256, "large"), (512, "x-large"), (1024, "xx-large")];
const FAILED: &str = concat!("fail/smooth-", env!("CARGO_PKG_VERSION"));

pub struct Store(pub PathBuf);
/// A file, as the time and the size it had say.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct File {
    pub path: PathBuf,
    pub modified: i64,
    pub size: u64,
}
pub enum Found {
    Pic(Pic),
    /// It was tried, and the file has not changed since.
    Failed,
    Nothing,
}

/// The size that is kept for somebody who wants `px`.
pub fn bucket(px: u32) -> u32 {
    SIZES.iter().find(|s| s.0 >= px).unwrap_or(&SIZES[3]).0
}
impl Store {
    pub fn usual() -> Store {
        // A test must not leave its files in the cache of the user.
        Store(match std::env::var_os("SMOOTH_HOME") {
            Some(home) => PathBuf::from(home).join("thumbnails"),
            None => glib::user_cache_dir().join("thumbnails"),
        })
    }
    /// A file of the cache is a small picture itself.
    pub fn has(&self, path: &Path) -> bool {
        path.starts_with(&self.0)
    }
    /// One of the size that is wanted, or a bigger one.
    pub fn find(&self, file: &File, px: u32) -> Found {
        let uri = uri(&file.path);
        let name = name(&uri);
        for (_, dir) in SIZES.iter().filter(|s| s.0 >= bucket(px)) {
            if let Some(p) = read(&self.0.join(dir).join(&name), &uri, file) {
                return Found::Pic(p);
            }
        }
        // Those that came along with the files, on a disc or a stick.
        if let (Some(dir), Some(own)) = (file.path.parent(), file.path.file_name()) {
            let own = self::name(&glib::uri_escape_string(own.to_string_lossy().as_ref(), None::<&str>, false));
            for (_, size) in SIZES.iter().filter(|s| s.0 >= bucket(px)) {
                let at = dir.join(".sh_thumbnails").join(size).join(&own);
                if let Some(p) = at.exists().then(|| read(&at, "", file)).flatten() {
                    return Found::Pic(p);
                }
            }
        }
        if read(&self.0.join(FAILED).join(&name), &uri, file).is_some() {
            Found::Failed
        } else {
            Found::Nothing
        }
    }
    pub fn keep(&self, file: &File, px: u32, pic: &Pic) -> std::io::Result<()> {
        let dir = SIZES.iter().find(|s| s.0 == bucket(px)).map_or("normal", |s| s.1);
        self.write(dir, file, pic)
    }
    /// Nobody has to try this one again until it changes.
    pub fn failed(&self, file: &File) -> std::io::Result<()> {
        self.write(FAILED, file, &Pic { w: 1, h: 1, px: vec![0; 4] })
    }
    fn write(&self, dir: &str, file: &File, pic: &Pic) -> std::io::Result<()> {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let dir = self.0.join(dir);
        fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
        let uri = uri(&file.path);
        let half = dir.join(format!(".smooth-{}-{}", std::process::id(), COUNT.fetch_add(1, Relaxed)));
        let done = (|| {
            let to = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&half)?;
            let mut png = png::Encoder::new(std::io::BufWriter::new(to), pic.w, pic.h);
            png.set_color(png::ColorType::Rgba);
            png.set_depth(png::BitDepth::Eight);
            png.set_compression(png::Compression::Fast);
            for (key, value) in [("Thumb::URI", uri.clone()), ("Thumb::MTime", file.modified.to_string()), ("Thumb::Size", file.size.to_string()), ("Software", "Smooth".into())] {
                png.add_text_chunk(key.into(), value)?;
            }
            let mut png = png.write_header()?;
            png.write_image_data(&pic.unmultiplied())?;
            png.finish()?;
            fs::rename(&half, dir.join(name(&uri)))
        })();
        if done.is_err() {
            let _ = fs::remove_file(&half);
        }
        done
    }
}
fn uri(path: &Path) -> String {
    gio::File::for_path(path).uri().into()
}
fn name(uri: &str) -> String {
    format!("{}.png", glib::compute_checksum_for_string(glib::ChecksumType::Md5, uri).unwrap_or_default())
}
/// Bytes of a text in a picture: an address can be long.
const LONGEST: usize = 64 << 10;
/// Only if it was made from the file as it is now. An empty `uri` is not compared.
fn read(at: &Path, uri: &str, file: &File) -> Option<Pic> {
    let mut png = png::Decoder::new(BufReader::new(crate::ops::sys::open_file(at).ok()?));
    png.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
    let mut png = png.read_info().ok()?;
    {
        let info = png.info();
        if info.width > 2048 || info.height > 2048 {
            return None;
        }
        // Somebody else can have made it, and a small one can hold gigabytes of text.
        let long = info.utf8_text.iter().filter_map(|t| {
            let mut t = t.clone();
            t.decompress_text_with_limit(LONGEST).ok()?;
            Some((t.keyword.clone(), t.get_text().ok()?))
        });
        let packed = info.compressed_latin1_text.iter().filter_map(|t| {
            let mut t = t.clone();
            t.decompress_text_with_limit(LONGEST).ok()?;
            Some((t.keyword.clone(), t.get_text().ok()?))
        });
        let texts: Vec<(String, String)> = info.uncompressed_latin1_text.iter().map(|t| (t.keyword.clone(), t.text.clone())).chain(long).chain(packed).collect();
        let text = |key: &str| texts.iter().find(|t| t.0 == key).map(|t| t.1.trim());
        let time = text("Thumb::MTime")?.split('.').next()?.parse::<i64>().ok()?;
        let same = time == file.modified && (uri.is_empty() || text("Thumb::URI").is_none_or(|u| u == uri));
        if !same || text("Thumb::Size").and_then(|s| s.parse().ok()).is_some_and(|s: u64| s != file.size) {
            return None;
        }
    }
    let mut px = vec![0; png.output_buffer_size()?];
    let info = png.next_frame(&mut px).ok()?;
    px.truncate(info.buffer_size());
    let px = match info.color_type {
        png::ColorType::Rgba => px,
        png::ColorType::GrayscaleAlpha => px.chunks_exact(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        png::ColorType::Rgb => px.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::Grayscale => px.iter().flat_map(|p| [*p, *p, *p, 255]).collect(),
        png::ColorType::Indexed => return None,
    };
    Some(Pic::plain(info.width, info.height, px))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(name: &str) -> Store {
        let dir = std::env::temp_dir().join(format!("smooth-thumbs-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        Store(dir)
    }
    #[test]
    fn names_are_those_of_the_specification() {
        assert_eq!(name(&uri(Path::new("/home/jens/photos/me.png"))), "c6ee772d9e49320e97ec29a7eb5b1697.png");
        assert_eq!(uri(Path::new("/a b/ü#.png")), "file:///a%20b/%C3%BC%23.png");
    }
    /// A small picture on a stick, with a text in it that is packed and very long.
    #[test]
    fn a_text_without_an_end_is_not_read() {
        let s = store("bomb");
        let file = File { path: s.0.join("a.jpg"), modified: 1_700_000_000, size: 5 };
        let dir = s.0.join(".sh_thumbnails/normal");
        fs::create_dir_all(&dir).unwrap();
        let at = dir.join(name("a.jpg"));
        for (spaces, good) in [(10, true), (8 << 20, false)] {
            let mut png = png::Encoder::new(fs::File::create(&at).unwrap(), 1, 1);
            png.set_color(png::ColorType::Rgba);
            png.add_ztxt_chunk("Thumb::MTime".into(), format!("{}{}", file.modified, " ".repeat(spaces))).unwrap();
            png.write_header().unwrap().write_image_data(&[255; 4]).unwrap();
            assert_eq!(matches!(s.find(&file, 128), Found::Pic(_)), good);
        }
        let _ = fs::remove_dir_all(&s.0);
    }
    #[test]
    fn a_picture_is_good_for_as_long_as_the_file_is_the_same() {
        let s = store("same");
        let file = File { path: "/home/user/a b.jpg".into(), modified: 1_700_000_000, size: 5 };
        let pic = Pic { w: 2, h: 1, px: vec![255, 0, 0, 255, 50, 50, 50, 100] };
        assert!(matches!(s.find(&file, 128), Found::Nothing));
        s.keep(&file, 200, &pic).unwrap();
        assert!(matches!(s.find(&file, 128), Found::Pic(p) if p == pic), "a bigger one will do");
        assert!(matches!(s.find(&file, 300), Found::Nothing), "a smaller one will not");
        assert!(matches!(s.find(&File { modified: 1_700_000_001, ..file.clone() }, 128), Found::Nothing));
        assert!(matches!(s.find(&File { size: 6, ..file.clone() }, 128), Found::Nothing));
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: PathBuf| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(s.0.join("large")), 0o700);
        assert_eq!(mode(s.0.join("large").join(name(&uri(&file.path)))), 0o600);
        let _ = fs::remove_dir_all(&s.0);
    }
    #[test]
    fn what_failed_is_not_tried_again() {
        let s = store("failed");
        let file = File { path: "/home/user/broken.mp4".into(), modified: 7, size: 5 };
        s.failed(&file).unwrap();
        assert!(matches!(s.find(&file, 128), Found::Failed));
        assert!(matches!(s.find(&File { modified: 8, ..file }, 128), Found::Nothing));
        let _ = fs::remove_dir_all(&s.0);
    }
}
