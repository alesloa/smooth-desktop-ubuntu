//! A look into a file: what the space bar shows.
use crate::search::content;
use crate::thumbs::pic::Pic;
use crate::thumbs::{make, outside, pic};
use crate::{archive, info, listing, Cancel, Entry};
use smooth_kit::{gdk, gio};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

pub enum Preview {
    /// At most `max` wide and high, with the size it really has.
    Picture {
        pixels: gdk::Texture,
        w: u32,
        h: u32,
    },
    /// A GIF and the like: each picture and how many milliseconds it stays.
    Moving(Vec<(gdk::Texture, u32)>),
    /// The beginning of a text. `lang` is what it is written in, by the names of GtkSourceView such as `rust`, if that is known.
    Text {
        text: String,
        lang: Option<String>,
        cut: bool,
    },
    /// Pages of a document that are there so far, and how many it has. `page` gives the others.
    Pages {
        pages: Vec<gdk::Texture>,
        all: usize,
    },
    /// Music or a film: GTK plays it. `title` and `artist` are empty if the file does not say them.
    Media {
        path: PathBuf,
        video: bool,
        cover: Option<gdk::Texture>,
        title: String,
        artist: String,
    },
    Font(PathBuf),
    /// A folder or an archive: what is in it.
    Folder(Vec<Entry>),
    /// Only its icon and what is known about it.
    None,
}

/// How much of a text is shown. Nobody reads more in a preview, and a label with more is slow.
const TEXT: u64 = 512 << 10;
/// Letters in one line. Files made by programs have a million of them in one, and to lay that out takes seconds.
const LINE: usize = 2000;
/// Of the pictures of one that moves, together.
const MOVING: usize = 256 << 20;
/// Of a file in an archive that is unpacked to look at it.
const INSIDE: u64 = 64 << 20;

/// On a thread.
pub fn load(e: &Entry, max: u32, stop: &Cancel) -> Preview {
    let max = max.clamp(16, 8192);
    // A decoder that gives up on a broken file must not take its thread along.
    let look = || if let Some(inside) = &e.inside { packed(e, inside, max, stop) } else { look(e, max, stop) };
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(look)).ok().flatten().unwrap_or(Preview::None)
}
/// One page of what gave `Pages`, the first is 1. On a thread.
pub fn page(e: &Entry, n: usize, max: u32, stop: &Cancel) -> Option<gdk::Texture> {
    let max = max.clamp(16, 8192);
    let pic = if make::is_comic(&e.mime) { make::comic(&e.path, n.checked_sub(1)?..n, max, stop)?.0.pop() } else { make::page(&e.path, n, max, stop) };
    pic.map(|p| p.texture())
}

fn look(e: &Entry, max: u32, stop: &Cancel) -> Option<Preview> {
    if e.folder {
        return folder(|all| listing::read(&crate::Location::Folder(e.path.clone()), false, stop, all).ok());
    }
    // A pipe would wait for ever.
    if e.broken || !std::fs::metadata(&e.path).ok()?.is_file() {
        return None;
    }
    let mut head = vec![];
    File::open(&e.path).ok()?.take(8000).read_to_end(&mut head).ok()?;
    if head.is_empty() {
        return None;
    }
    if archive::is(&e.name) {
        return archive::list(&e.path, "", None, stop).ok().filter(|l| !l.is_empty()).map(sorted);
    }
    let mime = kind(&e.name, &e.mime, &head);
    let picture = |pic: Option<Pic>| {
        let pic = pic?;
        let (w, h) = make::size(&e.path, &mime).unwrap_or((pic.w, pic.h));
        Some(Preview::Picture { pixels: pic.texture(), w, h })
    };
    match &*mime {
        m if make::is_comic(m) => {
            let (pages, all) = make::comic(&e.path, 0..3, max, stop)?;
            Some(Preview::Pages { pages: pages.iter().map(Pic::texture).collect(), all })
        }
        "application/pdf" => pages(&e.path, max, stop),
        "image/gif" | "image/webp" | "image/png" | "image/apng" => moving(&e.path, &head, max, stop).or_else(|| picture(make::make(&e.path, &mime, max, stop))),
        m if m.starts_with("audio/") || m.starts_with("video/") => {
            let video = m.starts_with("video/");
            let tags = info::tags(&e.path).unwrap_or_default();
            let cover = make::make(&e.path, m, max.min(1024), stop).map(|p| p.texture());
            Some(Preview::Media { path: e.path.clone(), video, cover, title: tags.title, artist: tags.artist })
        }
        m if make::is_font(m) => Some(Preview::Font(e.path.clone())),
        // Their own picture is as small as a stamp, so what is written in a letter says more.
        m if make::is_document(m) => {
            let written = || content::written(&e.path, stop).map(|t| text(t, None, false));
            let pic = || picture(make::make(&e.path, m, max, stop));
            if m.contains("text") || m.contains("word") || m.contains("sheet") {
                written().or_else(pic)
            } else {
                pic().or_else(written)
            }
        }
        // A broken drawing is still something to read, a broken photo is not.
        m if make::can(m) => picture(make::make(&e.path, m, max, stop)).or_else(|| if m.contains("svg") || m.starts_with("text/") { words(e, &head, m) } else { None }),
        m => words(e, &head, m),
    }
}
/// The type by the name, and by what is in it where the name says nothing or the wrong thing.
fn kind(name: &str, mime: &str, head: &[u8]) -> String {
    if head.starts_with(b"%PDF-") {
        return "application/pdf".into();
    }
    // TypeScript has the ending of films from the television, which begin with a G.
    if mime == "video/mp2t" && head[0] != b'G' {
        return "text/plain".into();
    }
    if mime.is_empty() || mime == "application/octet-stream" {
        return gio::content_type_guess(Some(name), Some(head)).0.to_string();
    }
    mime.into()
}
fn folder(read: impl FnOnce(&mut dyn FnMut(Vec<Entry>)) -> Option<()>) -> Option<Preview> {
    let mut all = vec![];
    read(&mut |some| all.extend(some))?;
    Some(sorted(all))
}
fn sorted(mut all: Vec<Entry>) -> Preview {
    all.sort_by(|a, b| listing::compare(a, b, listing::Order::default()));
    Preview::Folder(all)
}
/// A file in an archive is unpacked for the look. What has to stay on the disk to be shown has none.
fn packed(e: &Entry, inside: &str, max: u32, stop: &Cancel) -> Option<Preview> {
    let file = archive_of(&e.path, inside)?;
    if e.folder {
        return archive::list(&file, inside, None, stop).ok().map(sorted);
    }
    if e.size > INSIDE {
        return None;
    }
    let bytes = archive::read(&file, inside, None, INSIDE).ok()?;
    let scratch = outside::Scratch::new()?;
    let path = scratch.file(&Path::new(inside).file_name()?.to_string_lossy());
    std::fs::write(&path, bytes).ok()?;
    let out = Entry { mime: e.mime.clone(), ..Entry::read(&path).ok()? };
    look(&out, max, stop).filter(|p| !matches!(p, Preview::Media { .. } | Preview::Font(_)))
}
fn archive_of(path: &Path, inside: &str) -> Option<PathBuf> {
    let parts = inside.split('/').filter(|p| !p.is_empty()).count();
    path.ancestors().nth(parts).map(Path::to_path_buf)
}

/// Nothing if it stands still.
fn moving(path: &Path, head: &[u8], max: u32, stop: &Cancel) -> Option<Preview> {
    use image::codecs::{gif::GifDecoder, png::PngDecoder, webp::WebPDecoder};
    use image::AnimationDecoder;
    let from = pic::file(path)?;
    let (w, h) = pic::size(path)?;
    if w as u64 * h as u64 > 40_000_000 {
        return None;
    }
    let frames = match head {
        [b'G', b'I', b'F', ..] => GifDecoder::new(from).ok()?.into_frames(),
        [b'R', b'I', b'F', b'F', ..] => Some(WebPDecoder::new(from).ok()?).filter(|d| d.has_animation())?.into_frames(),
        [0x89, b'P', b'N', b'G', ..] => Some(PngDecoder::new(from).ok()?).filter(|d| d.is_apng().unwrap_or(false))?.apng().ok()?.into_frames(),
        _ => return None,
    };
    let (mut all, mut bytes) = (vec![], 0);
    // What is there before a broken part is shown.
    for f in frames.map_while(Result::ok) {
        if stop.is() {
            return None;
        }
        let (n, d) = f.delay().numer_denom_ms();
        let ms = n / d.max(1);
        let f = f.into_buffer();
        let pic = Pic::plain(f.width(), f.height(), f.into_raw()).fit(max);
        bytes += pic.px.len();
        if bytes > MOVING && !all.is_empty() {
            break;
        }
        // Browsers do the same: many files say 0 and mean "as usual".
        all.push((pic.texture(), if ms < 20 { 100 } else { ms }));
    }
    (all.len() > 1).then_some(Preview::Moving(all))
}

/// The first ones at once. The others come when somebody turns to them.
fn pages(path: &Path, max: u32, stop: &Cancel) -> Option<Preview> {
    let out = outside::about(path, "pdfinfo", &[path.as_os_str()], 1 << 20, stop);
    // Both come from the same makers: what this one cannot read, the other cannot draw.
    let all = String::from_utf8_lossy(&out?).lines().find_map(|l| l.strip_prefix("Pages:")?.trim().parse::<usize>().ok());
    let first = all.unwrap_or(1).min(3);
    let pages: Vec<Option<Pic>> = std::thread::scope(|s| {
        let all: Vec<_> = (1..=first).map(|n| s.spawn(move || make::page(path, n, max, stop))).collect();
        all.into_iter().map(|t| t.join().ok().flatten()).collect()
    });
    let pages: Vec<gdk::Texture> = pages.into_iter().map_while(|p| p.map(|p| p.texture())).collect();
    if pages.is_empty() {
        None
    } else {
        Some(Preview::Pages { all: all.unwrap_or(1).max(pages.len()), pages })
    }
}

fn words(e: &Entry, head: &[u8], mime: &str) -> Option<Preview> {
    if !content::is_text(head) {
        return None;
    }
    let mut all = vec![];
    File::open(&e.path).ok()?.take(TEXT + 1).read_to_end(&mut all).ok()?;
    let cut = all.len() as u64 > TEXT;
    all.truncate(TEXT as usize);
    Some(text(content::decode(&all), lang(&e.name, mime, head), cut))
}
fn text(all: String, lang: Option<String>, mut cut: bool) -> Preview {
    let mut text = String::with_capacity(all.len());
    for line in all.trim_end().lines() {
        let end = line.char_indices().nth(LINE).map(|(i, _)| i);
        // What no font can show: GTK takes no zeros, and the signs for colours of a terminal are noise.
        text.extend(line[..end.unwrap_or(line.len())].chars().filter(|c| *c == '\t' || !c.is_control()));
        if end.is_some() {
            text.push('…');
            cut = true;
        }
        text.push('\n');
    }
    text.pop();
    Preview::Text { text, lang, cut }
}
/// By the names of GtkSourceView.
fn lang(name: &str, mime: &str, head: &[u8]) -> Option<String> {
    let name = name.to_lowercase();
    let whole = match name.as_str() {
        "makefile" | "gnumakefile" => "makefile",
        "dockerfile" | "containerfile" => "dockerfile",
        "cmakelists.txt" => "cmake",
        "meson.build" | "meson_options.txt" => "meson",
        "cargo.lock" | "poetry.lock" | "uv.lock" => "toml",
        ".bashrc" | ".profile" | ".bash_aliases" | ".zshrc" | ".bash_profile" | "pkgbuild" => "sh",
        ".gitconfig" | ".editorconfig" | ".npmrc" => "ini",
        "gemfile" | "rakefile" => "ruby",
        _ => "",
    };
    let by_end = || match name.rsplit_once('.')?.1 {
        "rs" => Some("rust"),
        "py" | "pyw" | "pyi" => Some("python3"),
        "js" | "mjs" | "cjs" => Some("js"),
        "jsx" => Some("jsx"),
        "ts" | "mts" | "cts" => Some("typescript"),
        "tsx" => Some("typescript-jsx"),
        "json" | "jsonc" | "webmanifest" | "ipynb" => Some("json"),
        "html" | "htm" | "xhtml" | "vue" | "svelte" => Some("html"),
        "xml" | "svg" | "ui" | "xaml" | "plist" | "csproj" | "xsl" | "rss" => Some("xml"),
        "css" => Some("css"),
        "scss" => Some("scss"),
        "less" => Some("less"),
        "md" | "markdown" => Some("markdown"),
        "toml" => Some("toml"),
        "yaml" | "yml" => Some("yaml"),
        "ini" | "cfg" | "conf" | "properties" | "env" | "service" | "timer" | "socket" | "reg" => Some("ini"),
        "desktop" => Some("desktop"),
        "sh" | "bash" | "zsh" | "fish" => Some("sh"),
        "ps1" | "psm1" => Some("powershell"),
        "bat" | "cmd" => Some("dosbatch"),
        "c" => Some("c"),
        "h" => Some("chdr"),
        "cpp" | "cc" | "cxx" | "ino" => Some("cpp"),
        "hpp" | "hh" | "hxx" => Some("cpphdr"),
        "cs" => Some("c-sharp"),
        "java" => Some("java"),
        "kt" | "kts" => Some("kotlin"),
        "swift" => Some("swift"),
        "go" => Some("go"),
        "rb" => Some("ruby"),
        "php" => Some("php"),
        "pl" | "pm" => Some("perl"),
        "lua" => Some("lua"),
        "r" => Some("r"),
        "jl" => Some("julia"),
        "hs" => Some("haskell"),
        "scala" => Some("scala"),
        "dart" => Some("dart"),
        "vala" => Some("vala"),
        "sql" => Some("sql"),
        "tex" | "sty" => Some("latex"),
        "diff" | "patch" => Some("diff"),
        "cmake" => Some("cmake"),
        "glsl" | "vert" | "frag" => Some("glsl"),
        "csv" => Some("csv"),
        "po" | "pot" => Some("gettext-translation"),
        _ => None,
    };
    let first = head.split(|c| *c == b'\n').next().map(String::from_utf8_lossy).unwrap_or_default();
    let by_first = || match first.strip_prefix("#!")? {
        l if l.contains("python") => Some("python3"),
        l if l.contains("node") || l.contains("deno") || l.contains("bun") => Some("js"),
        l if l.contains("perl") => Some("perl"),
        l if l.contains("ruby") => Some("ruby"),
        l if l.contains("sh") => Some("sh"),
        _ => None,
    };
    let by_type = || match mime {
        "application/json" => Some("json"),
        "application/xml" | "text/xml" => Some("xml"),
        "text/html" => Some("html"),
        "application/x-shellscript" => Some("sh"),
        "text/x-python" | "text/x-python3" => Some("python3"),
        _ => None,
    };
    Some(whole).filter(|w| !w.is_empty()).or_else(by_end).or_else(by_first).or_else(by_type).map(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);
    impl Dir {
        fn new(name: &str) -> Dir {
            let d = std::env::temp_dir().join(format!("smooth-preview-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&d).unwrap();
            Dir(d)
        }
        fn look(&self, name: &str, bytes: &[u8]) -> Preview {
            let p = self.0.join(name);
            std::fs::write(&p, bytes).unwrap();
            load(&Entry::read(&p).unwrap(), 64, &Cancel::default())
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn written(p: Preview) -> (String, Option<String>, bool) {
        match p {
            Preview::Text { text, lang, cut } => (text, lang, cut),
            _ => panic!("no text"),
        }
    }

    #[test]
    fn texts() {
        let d = Dir::new("text");
        assert_eq!(written(d.look("a.rs", b"fn main() {\r\n\tx\0y\x1b[0m\r\n}\r\n\r\n")), ("fn main() {\n\txy[0m\n}".into(), Some("rust".into()), false));
        let old = encoding_rs::WINDOWS_1251.encode("Это письмо о погоде, и в нём есть привет").0;
        assert!(written(d.look("old.txt", &old)).0.ends_with("есть привет"));
        let wide: Vec<u8> = [0xff, 0xfe].into_iter().chain("grün\n".encode_utf16().flat_map(u16::to_le_bytes)).collect();
        assert_eq!(written(d.look("wide.txt", &wide)).0, "grün");
        assert_eq!(written(d.look("tool", b"#!/usr/bin/env python3\nprint()")).1.as_deref(), Some("python3"));
        assert_eq!(written(d.look("a.ts", b"let a: number = 1;")).1.as_deref(), Some("typescript"), "no film");
        let (text, _, cut) = written(d.look("long.json", "ж".repeat(5000).as_bytes()));
        assert!(cut && text.chars().count() == LINE + 1);
        let (text, _, cut) = written(d.look("big.log", "ä line\n".repeat(100_000).as_bytes()));
        assert!(cut && text.len() <= TEXT as usize && !text.contains('\u{fffd}'), "the cut is not in a letter");
    }
    #[test]
    fn what_cannot_be_shown() {
        let d = Dir::new("none");
        for (name, bytes) in
            [("empty.txt", &b""[..]), ("a.bin", b"\x7fELF\0\0\0\x01"), ("broken.png", b"\x89PNG\r\n\x1a\n\0\0"), ("broken.gif", b"GIF89a\x01"), ("broken.jpg", b"\xff\xd8\xff\xe0 what is this")]
        {
            assert!(matches!(d.look(name, bytes), Preview::None), "{name}");
        }
        let pipe = d.0.join("pipe");
        let c = std::ffi::CString::new(pipe.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        assert!(matches!(load(&Entry::read(&pipe).unwrap(), 64, &Cancel::default()), Preview::None));
    }
    #[test]
    fn folders() {
        let d = Dir::new("folder");
        for n in ["b.txt", "a.txt", ".hidden"] {
            std::fs::write(d.0.join(n), "x").unwrap();
        }
        std::fs::create_dir(d.0.join("z")).unwrap();
        let Preview::Folder(all) = load(&Entry::read(&d.0).unwrap(), 64, &Cancel::default()) else { panic!() };
        assert_eq!(all.iter().map(|e| &*e.name).collect::<Vec<_>>(), ["z", "a.txt", "b.txt"]);
        assert_eq!(archive_of(Path::new("/x/a.zip/b/c.txt"), "b/c.txt"), Some("/x/a.zip".into()));
    }
    #[test]
    fn pictures_that_move() {
        let d = Dir::new("gif");
        let gif = |n: u8| {
            let mut v = vec![];
            let mut to = image::codecs::gif::GifEncoder::new(&mut v);
            for i in 0..n {
                to.encode_frame(image::Frame::from_parts(
                    image::RgbaImage::from_pixel(128, 64, image::Rgba([i * 90, 0, 0, 255])),
                    0,
                    0,
                    image::Delay::from_numer_denom_ms(if i == 0 { 0 } else { 250 }, 1),
                ))
                .unwrap();
            }
            drop(to);
            v
        };
        let Preview::Moving(all) = d.look("a.gif", &gif(3)) else { panic!("it moves") };
        use smooth_kit::gdk::prelude::TextureExt;
        assert_eq!(all.iter().map(|f| (f.0.width(), f.0.height(), f.1)).collect::<Vec<_>>(), [(64, 32, 100), (64, 32, 250), (64, 32, 250)]);
        let Preview::Picture { pixels, w, h } = d.look("one.gif", &gif(1)) else { panic!("it stands still") };
        assert_eq!((pixels.width(), w, h), (64, 128, 64));
    }
}
