//! A sample of a typeface that is not installed. It is set with a font map of its own, so that no other text of the program
//! ever comes near to the file, and all of it is gone when the sample is painted.
use super::Body;
use smooth_kit::gtk::prelude::*;
use smooth_kit::{cairo, gdk, glib, gtk, pango, t, Color};
use std::ffi::{c_char, c_int, c_void, CString};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::rc::Rc;

pub const WIDE: f64 = 660.0;
const EDGE: f64 = 22.0;
/// Twice as many pixels as units, for screens that have them.
const SHARP: f64 = 2.0;

#[link(name = "fontconfig")]
extern "C" {
    fn FcConfigCreate() -> *mut c_void;
    fn FcConfigDestroy(config: *mut c_void);
    fn FcConfigAppFontAddFile(config: *mut c_void, file: *const c_char) -> c_int;
}
#[link(name = "pangoft2-1.0")]
extern "C" {
    fn pango_fc_font_map_set_config(map: *mut c_void, config: *mut c_void);
}
#[link(name = "pangocairo-1.0")]
extern "C" {
    fn pango_cairo_font_map_new() -> *mut c_void;
    fn pango_cairo_show_layout(to: *mut c_void, layout: *mut c_void);
}

pub struct Sample {
    pub pixels: gdk::Texture,
    pub high: f64,
}
/// On a thread. `None` if it is no typeface at all.
pub fn sample(file: &Path, ink: Color) -> Option<Sample> {
    use glib::translate::{from_glib_full, ToGlibPtr};
    let name = CString::new(file.as_os_str().as_bytes()).ok()?;
    // The map holds the configuration from then on.
    let map: pango::FontMap = unsafe {
        let config = FcConfigCreate();
        if config.is_null() {
            return None;
        }
        let ok = FcConfigAppFontAddFile(config, name.as_ptr()) != 0;
        let raw = pango_cairo_font_map_new();
        if ok && !raw.is_null() {
            pango_fc_font_map_set_config(raw, config);
        }
        FcConfigDestroy(config);
        let map: Option<pango::FontMap> = from_glib_full(raw.cast::<pango::ffi::PangoFontMap>());
        map.filter(|_| ok)?
    };
    let family = map.list_families().into_iter().next()?;
    let context = map.create_context();
    let line = |text: &str, px: f64| {
        let l = pango::Layout::new(&context);
        let mut d = pango::FontDescription::from_string(&family.name());
        d.set_absolute_size(px * f64::from(pango::SCALE));
        l.set_font_description(Some(&d));
        l.set_text(text);
        l.set_width(((WIDE - 2.0 * EDGE) * f64::from(pango::SCALE)) as i32);
        l.set_wrap(pango::WrapMode::WordChar);
        l
    };
    let knows = |text: &str| line(text, 16.0).unknown_glyphs_count() == 0;
    let own = t!("Съешь же ещё этих мягких французских булок", "The quick brown fox jumps over the lazy dog", de: "Zwölf Boxkämpfer jagen Viktor quer über den großen Sylter Deich", es: "El veloz murciélago hindú comía feliz cardillo y kiwi", fr: "Portez ce vieux whisky au juge blond qui fume", pl: "Pchnąć w tę łódź jeża lub ośm skrzyń fig", ja: "いろはにほへと ちりぬるを", zh: "天地玄黄 宇宙洪荒", ko: "다람쥐 헌 쳇바퀴에 타고파");
    let words = [own, "The quick brown fox jumps over the lazy dog"].into_iter().find(|w| knows(w));
    let mut lines = vec![];
    if knows("ABCabc") {
        lines.push((line(&family.name(), 30.0), 14.0));
        lines.push((line("ABCDEFGHIJKLMNOPQRSTUVWXYZ", 19.0), 4.0));
        lines.push((line("abcdefghijklmnopqrstuvwxyz", 19.0), 4.0));
        lines.push((line("0123456789 .:,;!?&@#%()", 19.0), 16.0));
    }
    if let Some(w) = words {
        lines.extend([12.0, 18.0, 26.0, 38.0].map(|px| (line(w, px), 10.0)));
    } else {
        // Signs, or a script of its own: whatever there is in it.
        let has = signs(&context, &line("A", 30.0).font_description().unwrap_or_default());
        lines.push((line(&has, 30.0), 0.0));
    }
    let high = (lines.iter().map(|(l, gap)| f64::from(l.pixel_size().1) + gap).sum::<f64>() + 2.0 * EDGE).clamp(80.0, 1400.0).ceil();
    let (w, h) = ((WIDE * SHARP) as i32, (high * SHARP) as i32);
    let mut to = cairo::ImageSurface::create(cairo::Format::ARgb32, w, h).ok()?;
    {
        let c = cairo::Context::new(&to).ok()?;
        c.scale(SHARP, SHARP);
        c.set_source_rgba(ink.r.into(), ink.g.into(), ink.b.into(), ink.a.into());
        let mut y = EDGE;
        for (l, gap) in &lines {
            c.move_to(EDGE, y);
            let raw: *mut pango::ffi::PangoLayout = l.to_glib_none().0;
            unsafe { pango_cairo_show_layout(c.to_raw_none().cast(), raw.cast()) };
            y += f64::from(l.pixel_size().1) + gap;
        }
    }
    let stride = to.stride() as usize;
    let bytes = glib::Bytes::from(&*to.data().ok()?);
    Some(Sample { pixels: gdk::MemoryTexture::new(w, h, gdk::MemoryFormat::B8g8r8a8Premultiplied, &bytes, stride).upcast(), high })
}
/// The sample on a card.
pub struct Sheet {
    root: gtk::ScrolledWindow,
    high: f64,
}
impl Sheet {
    pub fn new(s: &Sample) -> Rc<Sheet> {
        let pic = gtk::Picture::builder()
            .paintable(&s.pixels)
            .content_fit(gtk::ContentFit::Contain)
            .can_shrink(true)
            .valign(gtk::Align::Start)
            .width_request(WIDE as i32)
            .height_request(s.high as i32)
            .build();
        let root = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::External).child(&pic).build();
        root.add_css_class("inside");
        Rc::new(Sheet { root, high: s.high })
    }
}
impl Body for Sheet {
    fn widget(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }
    fn size(&self, (w, h): (f64, f64)) -> (f64, f64) {
        (WIDE.min(w), self.high.min(h))
    }
    fn large(&self) -> bool {
        true
    }
    fn key(&self, k: gdk::Key) -> bool {
        super::scroll_key(&self.root.vadjustment(), k)
    }
}
/// The first letters a typeface has, with room between them.
fn signs(context: &pango::Context, d: &pango::FontDescription) -> String {
    let Some(f) = context.load_font(d) else { return String::new() };
    let has = (0x21..0x1FFFFu32).filter_map(char::from_u32).filter(|c| !c.is_control() && !c.is_whitespace() && f.has_char(*c));
    has.take(150).flat_map(|c| [c, ' ']).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_is_no_typeface_has_no_sample() {
        let ink = smooth_kit::theme::rgb(0xffffff);
        let dir = std::env::temp_dir().join(format!("smooth-look-font-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let bad = dir.join("bad.ttf");
        std::fs::write(&bad, b"\0\x01\0\0 this is none").unwrap();
        assert!(sample(&bad, ink).is_none() && sample(&dir.join("gone.ttf"), ink).is_none());
        let good = Path::new(env!("CARGO_MANIFEST_DIR")).join("../kit/fonts/app-icons.ttf");
        let s = sample(&good, ink).expect("signs are shown as well");
        assert!(s.pixels.width() == 1320 && s.high >= 80.0);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
