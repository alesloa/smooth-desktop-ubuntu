//! The colours of the apps and the style sheet made of them. They follow the settings of the bar: dark, light or like the
//! system, and its accent.
use gtk::gdk;
use gtk::gio::prelude::*;
use gtk::glib;
use smooth_core::config::Config;
pub use smooth_core::config::Theme;
pub use smooth_shapes::color::{rgb, Color};
use std::cell::{Cell, RefCell};

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Pal {
    pub dark: bool,
    /// The window, and the side pane.
    pub bg: Color,
    /// Thin lines between parts.
    pub line: Color,
    /// Under the pointer, and pressed or chosen.
    pub hover: Color,
    pub active: Color,
    pub accent: Color,
    /// Text and signs on the accent.
    pub on_accent: Color,
    pub text: Color,
    /// Text that matters less, and what cannot be used now.
    pub dim: Color,
    pub off: Color,
    /// Sunk: lists, and fields to type in.
    pub list: Color,
    pub field: Color,
    /// Raised: cards, menus, questions.
    pub card: Color,
    pub good: Color,
    pub warn: Color,
    pub bad: Color,
}
impl Pal {
    pub fn new(dark: bool, accent: Color) -> Pal {
        let white = Color::WHITE;
        let on_accent = if accent.contrast(rgb(0x101014)) > accent.contrast(white) { rgb(0x101014) } else { white };
        if dark {
            let (bg, text, dim) = (rgb(0x161618), rgb(0xf5f5f7), rgb(0x8e8e93));
            Pal {
                dark,
                bg,
                line: rgb(0x2e2e32),
                hover: rgb(0x242428),
                active: rgb(0x2c2c31),
                accent,
                on_accent,
                text,
                dim,
                off: dim.mix(bg, 0.45),
                list: bg.mix(Color::BLACK, 0.22),
                field: bg.mix(Color::BLACK, 0.35),
                card: bg.mix(text, 0.06),
                good: rgb(0x30d158),
                warn: rgb(0xffd60a),
                bad: rgb(0xff453a),
            }
        } else {
            let (bg, text, dim) = (rgb(0xf3f3f3), rgb(0x1a1a1a), rgb(0x616161));
            Pal {
                dark,
                bg,
                line: rgb(0xe0e0e0),
                hover: rgb(0xeaeaea),
                active: rgb(0xdcdcdc),
                accent,
                on_accent,
                text,
                dim,
                off: dim.mix(bg, 0.45),
                list: white,
                field: bg.mix(text, 0.06),
                card: white,
                good: rgb(0x16a34a),
                warn: rgb(0xb7791f),
                bad: rgb(0xd92d20),
            }
        }
    }
}

pub fn rgba(c: Color) -> gdk::RGBA {
    gdk::RGBA::new(c.r, c.g, c.b, c.a)
}
/// For style sheets.
pub fn css(c: Color) -> String {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("rgba({},{},{},{:.3})", b(c.r), b(c.g), b(c.b), c.a)
}

type Listener = Box<dyn Fn(&Pal)>;
const LOOKS: &str = "org.gnome.desktop.interface";

thread_local! {
    static NOW: Cell<Option<Pal>> = const { Cell::new(None) };
    static OWN: Cell<Option<Theme>> = const { Cell::new(None) };
    static SHEET: RefCell<Option<gtk::CssProvider>> = const { RefCell::new(None) };
    static MORE: RefCell<Vec<fn(&Pal) -> String>> = const { RefCell::new(vec![]) };
    static LISTENERS: RefCell<Vec<Listener>> = const { RefCell::new(vec![]) };
}

/// The colours now. Ask again in every paint.
pub fn pal() -> Pal {
    NOW.get().unwrap_or_else(|| {
        let p = read();
        NOW.set(Some(p));
        p
    })
}
/// Called after the colours have changed. For what is painted by hand: queue a draw.
pub fn on_change(f: impl Fn(&Pal) + 'static) {
    LISTENERS.with_borrow_mut(|l| l.push(Box::new(f)));
}
/// Rules of an app on top of those in here. They are made anew when the colours change.
pub fn add_css(f: fn(&Pal) -> String) {
    MORE.with_borrow_mut(|m| {
        if !m.iter().any(|g| std::ptr::fn_addr_eq(*g, f)) {
            m.push(f);
        }
    });
    sheet();
}

/// A theme for this app alone. `None`: that of the bar.
pub fn set_own(t: Option<Theme>) {
    if OWN.replace(t) != t && NOW.get().is_some() {
        refresh();
    }
}
/// The settings of the bar.
pub fn config() -> Config {
    Config::load(&crate::store::root().join("config.toml"))
}
/// The settings of the desktop. A computer with another desktop may not have them, and to ask for them would end the program.
fn system() -> Option<gtk::gio::Settings> {
    gtk::gio::SettingsSchemaSource::default()?.lookup(LOOKS, true)?;
    Some(gtk::gio::Settings::new(LOOKS))
}
fn read() -> Pal {
    let look = config().look;
    let system = system();
    // An older GNOME has no colour of its own.
    let chosen = |key: &str| system.as_ref().filter(|s| s.settings_schema().is_some_and(|x| x.has_key(key))).map(|s| s.string(key)).unwrap_or_default();
    let dark = is_dark(OWN.get().unwrap_or(look.theme), &chosen("color-scheme"));
    let accent = Color::parse(&look.accent).unwrap_or_else(|| gnome_accent(&chosen("accent-color")));
    Pal::new(dark, accent)
}
/// As the bar has it. `default` is what Ubuntu begins with, and it is light.
fn is_dark(theme: Theme, system: &str) -> bool {
    match theme {
        Theme::Dark => true,
        Theme::Light => false,
        Theme::Auto => system == "prefer-dark",
    }
}
fn gnome_accent(name: &str) -> Color {
    rgb(match name {
        "teal" => 0x2190a4,
        "green" => 0x3a944a,
        "yellow" => 0xc88800,
        "orange" => 0xed5b00,
        "red" => 0xe62d42,
        "pink" => 0xd56199,
        "purple" => 0x9141ac,
        "slate" => 0x6f8396,
        _ => 0x0a84ff,
    })
}

pub(crate) fn start() {
    let provider = gtk::CssProvider::new();
    if let Some(d) = gdk::Display::default() {
        gtk::style_context_add_provider_for_display(&d, &provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 10);
    }
    SHEET.set(Some(provider));
    sheet();
    let system = system();
    if let Some(s) = &system {
        s.connect_changed(None, |_, key| {
            if matches!(key, "color-scheme" | "accent-color" | "enable-animations") {
                refresh();
            }
        });
    }
    let file = gtk::gio::File::for_path(crate::store::root().join("config.toml"));
    let watch = file.monitor_file(gtk::gio::FileMonitorFlags::WATCH_MOVES, gtk::gio::Cancellable::NONE);
    if let Ok(w) = &watch {
        w.connect_changed(|_, _, _, _| {
            glib::timeout_add_local_once(std::time::Duration::from_millis(150), refresh);
        });
    }
    // Both listen for as long as the program runs.
    std::mem::forget((system, watch));
}
fn refresh() {
    // A window keeps the words it was built with, so the language stays for as long as there is one.
    if gtk::Window::list_toplevels().is_empty() {
        crate::lang::forget();
    }
    let p = read();
    if NOW.replace(Some(p)) != Some(p) {
        sheet();
        LISTENERS.with_borrow(|l| l.iter().for_each(|f| f(&p)));
    }
}
fn sheet() {
    let p = pal();
    if let Some(s) = gtk::Settings::default() {
        // Setting it reads the whole theme again, even if it is the same.
        if s.is_gtk_application_prefer_dark_theme() != p.dark {
            s.set_gtk_application_prefer_dark_theme(p.dark);
        }
    }
    let more: String = MORE.with_borrow(|m| m.iter().map(|f| f(&p)).collect());
    SHEET.with_borrow(|s| {
        if let Some(s) = s {
            s.load_from_string(&(base(&p) + &more));
        }
    });
}

/// Classes an app can use: `icon`, `tool` (a flat button with a sign), `primary`, `danger`, `dim`, `title`, `heading`,
/// `card`, `line`, `field`, `list`, `pane`.
fn base(p: &Pal) -> String {
    let (bg, line, hover, active, accent, on) = (css(p.bg), css(p.line), css(p.hover), css(p.active), css(p.accent), css(p.on_accent));
    let (text, dim, off, list, field, card, bad) = (css(p.text), css(p.dim), css(p.off), css(p.list), css(p.field), css(p.card), css(p.bad));
    let (press, chosen, edge) = (css(p.active.mix(p.text, 0.06)), css(p.accent.alpha(0.35)), css(p.text.alpha(0.10)));
    format!(
        "
window.smooth {{ background: {bg}; color: {text}; font-family: Selawik, sans-serif; font-size: 13px; border-radius: 12px; }}
window.smooth.maximized, window.smooth.fullscreen, window.smooth.tiled {{ border-radius: 0; }}
window.smooth label {{ color: inherit; }}
.smooth .icon {{ font-family: 'Smooth App Icons'; font-weight: normal; }}
.smooth .dim {{ color: {dim}; }}
.smooth .title {{ font-size: 24px; }}
.smooth .heading {{ font-size: 15px; font-weight: 600; }}
.smooth .pane {{ background: {bg}; }}
.smooth .list {{ background: {list}; }}
.smooth .card {{ background: {card}; border-radius: 10px; }}
.smooth .line {{ background: {line}; min-width: 1px; min-height: 1px; }}
.smooth headerbar, .smooth .titlebar {{ background: transparent; box-shadow: none; border: none; min-height: 32px; padding: 0; }}
.smooth button {{ background: {active}; color: {text}; border: none; box-shadow: none; outline: none; border-radius: 8px; min-height: 32px; min-width: 32px; padding: 0 14px; font-weight: normal; transition: background 120ms; text-shadow: none; }}
.smooth button:hover {{ background: {press}; }}
.smooth button:focus-visible {{ box-shadow: inset 0 0 0 2px {accent}; }}
.smooth button:disabled {{ color: {off}; }}
.smooth button.primary {{ background: {accent}; color: {on}; }}
.smooth button.danger {{ background: {bad}; color: white; }}
.smooth button.primary:disabled, .smooth button.danger:disabled {{ background: {active}; color: {off}; }}
.smooth button.tool {{ background: transparent; padding: 0; min-width: 34px; min-height: 34px; }}
.smooth button.tool:hover {{ background: {hover}; }}
.smooth button.tool:active, .smooth button.tool:checked {{ background: {active}; }}
.smooth button.caption {{ background: transparent; border-radius: 0; min-width: 46px; min-height: 32px; padding: 0; }}
.smooth button.caption:hover {{ background: {active}; }}
.smooth button.caption.close:hover {{ background: #e81123; color: white; }}
window.smooth:not(.maximized) button.caption.close {{ border-top-right-radius: 12px; }}
.smooth entry, .smooth text.field {{ background: {field}; color: {text}; border: none; box-shadow: none; outline: none; border-radius: 8px; min-height: 32px; padding: 0 10px; caret-color: {text}; }}
.smooth entry:focus-within {{ box-shadow: inset 0 -2px 0 0 {accent}; }}
.smooth entry.error, .smooth entry.error:focus-within {{ box-shadow: inset 0 -2px 0 0 {bad}; }}
.smooth selection {{ background: {chosen}; color: inherit; }}
.smooth scrollbar {{ background: transparent; border: none; }}
.smooth scrollbar slider {{ background: {dim}; opacity: 0.45; min-width: 4px; min-height: 4px; border-radius: 4px; }}
.smooth scrollbar:hover slider {{ opacity: 0.8; min-width: 8px; min-height: 8px; }}
.smooth switch {{ background: {active}; border-radius: 12px; min-width: 40px; min-height: 20px; border: none; box-shadow: none; }}
.smooth switch:checked {{ background: {accent}; }}
.smooth switch slider {{ background: {dim}; min-width: 14px; min-height: 14px; margin: 3px; border-radius: 7px; box-shadow: none; border: none; }}
.smooth switch:checked slider {{ background: {on}; }}
.smooth progressbar trough {{ background: {active}; min-height: 4px; border-radius: 2px; border: none; }}
.smooth progressbar progress {{ background: {accent}; min-width: 0; min-height: 4px; margin: 0; border-radius: 2px; border: none; }}
popover.smooth > contents, tooltip.background {{ background: {card}; color: {text}; border: 1px solid {edge}; border-radius: 12px; padding: 5px; box-shadow: 0 10px 30px rgba(0,0,0,0.35); font-family: Selawik, sans-serif; font-size: 13px; }}
/* Its window is no larger than itself: of a shadow only the corners would be seen. */
tooltip.background {{ border-radius: 8px; padding: 4px 8px; box-shadow: none; }}
popover.smooth > arrow {{ background: transparent; border: none; }}
popover.smooth button.row {{ background: transparent; border-radius: 7px; min-height: 30px; padding: 0 10px; }}
popover.smooth button.row:hover, popover.smooth button.row:focus {{ background: {press}; box-shadow: none; }}
popover.smooth button.row.danger {{ color: {bad}; background: transparent; }}
"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn like_the_system_is_dark_only_when_the_system_is() {
        for (system, dark) in [("default", false), ("prefer-light", false), ("prefer-dark", true)] {
            assert_eq!(is_dark(Theme::Auto, system), dark, "{system}");
            assert!(is_dark(Theme::Dark, system) && !is_dark(Theme::Light, system), "{system}");
        }
    }
}
