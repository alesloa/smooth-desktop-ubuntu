//! Colours: the accent taken from the wallpaper and the palettes built from it.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

pub const fn rgb(hex: u32) -> Color {
    Color { r: ((hex >> 16) & 255) as f32 / 255.0, g: ((hex >> 8) & 255) as f32 / 255.0, b: (hex & 255) as f32 / 255.0, a: 1.0 }
}

impl Color {
    pub const WHITE: Color = rgb(0xffffff);
    pub const BLACK: Color = rgb(0);
    pub const fn alpha(self, a: f32) -> Color {
        Color { a, ..self }
    }
    pub fn mix(self, o: Color, t: f32) -> Color {
        let m = |a: f32, b: f32| a + (b - a) * t;
        Color { r: m(self.r, o.r), g: m(self.g, o.g), b: m(self.b, o.b), a: m(self.a, o.a) }
    }
    pub fn luminance(self) -> f32 {
        let f = |c: f32| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
        0.2126 * f(self.r) + 0.7152 * f(self.g) + 0.0722 * f(self.b)
    }
    pub fn contrast(self, o: Color) -> f32 {
        let (a, b) = (self.luminance(), o.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }
    pub fn hsl(self) -> (f32, f32, f32) {
        let (mx, mn) = (self.r.max(self.g).max(self.b), self.r.min(self.g).min(self.b));
        let (l, d) = ((mx + mn) / 2.0, mx - mn);
        if d < 1e-5 {
            return (0.0, 0.0, l);
        }
        let s = d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-5);
        let h = if mx == self.r {
            ((self.g - self.b) / d).rem_euclid(6.0)
        } else if mx == self.g {
            (self.b - self.r) / d + 2.0
        } else {
            (self.r - self.g) / d + 4.0
        };
        (h * 60.0, s.min(1.0), l)
    }
    pub fn from_hsl(h: f32, s: f32, l: f32) -> Color {
        let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
        let hp = h.rem_euclid(360.0) / 60.0;
        let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
        let (r, g, b) = match hp as u32 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let m = l - c / 2.0;
        Color { r: r + m, g: g + m, b: b + m, a: 1.0 }
    }
    pub fn hex(self) -> String {
        let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        format!("#{:02x}{:02x}{:02x}", q(self.r), q(self.g), q(self.b))
    }
    pub fn parse(s: &str) -> Option<Color> {
        let h = s.trim().trim_start_matches('#');
        (h.len() == 6).then(|| u32::from_str_radix(h, 16).ok()).flatten().map(rgb)
    }
}

/// The hue covering the most of an image, weighted towards colours that read as colours.
/// `None` for a grey image.
pub fn accent(rgba: &[u8]) -> Option<Color> {
    let mut w = [0f32; 36];
    let mut sum = [(0f32, 0f32, 0f32); 36];
    let mut n = 0f32;
    for p in rgba.as_chunks::<4>().0.iter().filter(|p| p[3] > 128) {
        let c = Color { r: p[0] as f32 / 255.0, g: p[1] as f32 / 255.0, b: p[2] as f32 / 255.0, a: 1.0 };
        let (h, s, l) = c.hsl();
        n += 1.0;
        let k = s * (1.0 - (2.0 * l - 1.0).abs()).powf(0.7);
        if k < 0.06 {
            continue;
        }
        let i = (h / 10.0) as usize % 36;
        w[i] += k;
        sum[i].0 += c.r * k;
        sum[i].1 += c.g * k;
        sum[i].2 += c.b * k;
    }
    let smooth = |i: usize| w[i] + 0.6 * (w[(i + 1) % 36] + w[(i + 35) % 36]);
    let i = (0..36).max_by(|&a, &b| smooth(a).total_cmp(&smooth(b)))?;
    if w[i] < n * 0.004 || w[i] == 0.0 {
        return None;
    }
    let c = Color { r: sum[i].0 / w[i], g: sum[i].1 / w[i], b: sum[i].2 / w[i], a: 1.0 };
    Some(vivid(c))
}

/// Same hue, in the range where it works as an accent on dark and light glass.
pub fn vivid(c: Color) -> Color {
    let (h, s, l) = c.hsl();
    readable(Color::from_hsl(h, s.clamp(0.55, 0.85), l.clamp(0.58, 0.68)))
}
/// Same colour, only lighter where it would be lost on dark glass. A grey one stays grey.
pub fn readable(mut out: Color) -> Color {
    // Blues and violets look darker than their lightness says.
    for _ in 0..8 {
        if out.contrast(rgb(0x131318)) >= 5.0 {
            break;
        }
        out = out.mix(Color::WHITE, 0.08);
    }
    out
}

/// The colours of a window that is no glass: those of the apps, and of the settings of the bar.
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

    /// What is laid on in small amounts to set one part off from another.
    fn ink(&self) -> Color {
        if self.dark {
            Color::WHITE
        } else {
            Color::BLACK
        }
    }
    /// The pages on the left.
    pub fn nav(&self) -> Color {
        self.bg.mix(self.text, 0.028)
    }
    /// A card with rows, the line between two of them, and a row under the pointer.
    pub fn group(&self) -> Color {
        self.bg.mix(self.ink(), 0.05)
    }
    pub fn split(&self) -> Color {
        self.group().mix(self.ink(), 0.07)
    }
    pub fn lit(&self) -> Color {
        self.group().mix(self.ink(), 0.045)
    }
    /// What the parts of a choice and typed text lie in, and the part that is chosen.
    pub fn trough(&self) -> Color {
        if self.dark {
            self.bg.mix(Color::BLACK, 0.35)
        } else {
            self.group().mix(self.ink(), 0.05)
        }
    }
    pub fn raised(&self) -> Color {
        if self.dark {
            self.group().mix(self.ink(), 0.13)
        } else {
            Color::WHITE
        }
    }
    /// The search of an app.
    pub fn search(&self) -> Color {
        self.field.mix(self.text, if self.dark { 0.09 } else { 0.0 })
    }
    /// The edge of what floats: menus and hints.
    pub fn edge(&self) -> Color {
        self.text.alpha(0.10)
    }
}

/// What the names of the accent colours stand for in GNOME.
pub fn gnome_accent(name: &str) -> Option<u32> {
    Some(match name {
        "blue" => BLUE,
        "teal" => 0x2190a4,
        "green" => 0x3a944a,
        "yellow" => 0xc88800,
        "orange" => 0xed5b00,
        "red" => 0xe62d42,
        "pink" => 0xd56199,
        "purple" => 0x9141ac,
        "slate" => 0x6f8396,
        "brown" => 0xb39169,
        _ => return None,
    })
}
/// The one that nobody chose.
const BLUE: u32 = 0x3584e4;
/// The accent of the apps: what was chosen for the bar, or else that of the desktop, with a clearer blue.
pub fn app_accent(chosen: &str, desktop: Option<u32>) -> Color {
    Color::parse(chosen).unwrap_or_else(|| rgb(desktop.filter(|c| *c != BLUE).unwrap_or(0x0a84ff)))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub dark: bool,
    pub text: Color,
    pub dim: Color,
    pub faint: Color,
    pub card: Color,
    /// Buttons and the empty part of sliders, rings and switches.
    pub track: Color,
    /// What fields and pickers sit in, and what lies on top there: the chosen item.
    pub well: Color,
    pub raised: Color,
    /// Under the pointer.
    pub glow: Color,
    pub line: Color,
    pub accent: Color,
    pub on_accent: Color,
    /// Glass tint, top and bottom.
    pub tint: (Color, Color),
    /// The opaque fallback when Windows' transparency effects are off.
    pub solid: Color,
    pub rim: Color,
    pub good: Color,
    pub warn: Color,
    pub bad: Color,
}

impl Palette {
    /// What lies over the chosen one in a list of an app. It is above the words, which have the same colour.
    pub fn chosen(&self) -> Color {
        self.text.alpha(0.075)
    }
    /// The colours of an app for what the bar draws by itself: no glass, and nothing shines through.
    pub fn flat(p: &Pal) -> Self {
        let ink = p.ink();
        Self {
            dark: p.dark,
            text: p.text,
            dim: p.dim,
            faint: p.dim,
            card: p.group(),
            track: p.active,
            well: p.trough(),
            raised: p.raised(),
            glow: ink.alpha(0.045),
            line: p.line,
            accent: p.accent,
            on_accent: p.on_accent,
            tint: (p.bg, p.bg),
            solid: p.bg,
            rim: p.edge(),
            good: p.good,
            warn: p.warn,
            bad: p.bad,
        }
    }
    pub fn new(dark: bool, accent: Color, strength: f32) -> Self {
        let (h, _, _) = accent.hsl();
        let strength = strength.clamp(0.3, 0.95);
        let on_accent = if accent.contrast(rgb(0x101014)) >= accent.contrast(Color::WHITE) { rgb(0x101014) } else { Color::WHITE };
        if dark {
            let base = Color::from_hsl(h, 0.16, 0.075);
            let deep = Color::from_hsl(h, 0.20, 0.055);
            Self {
                dark,
                text: rgb(0xf6f6f8),
                dim: Color::WHITE.alpha(0.66),
                faint: Color::WHITE.alpha(0.42),
                card: Color::WHITE.alpha(0.065),
                track: Color::WHITE.alpha(0.12),
                well: Color::WHITE.alpha(0.065),
                raised: Color::WHITE.alpha(0.17),
                glow: Color::WHITE.alpha(0.065),
                line: Color::WHITE.alpha(0.09),
                accent,
                on_accent,
                tint: (base.alpha(strength), deep.alpha((strength + 0.08).min(0.97))),
                solid: Color::from_hsl(h, 0.10, 0.09),
                rim: Color::WHITE.alpha(0.12),
                good: rgb(0x4ade80),
                warn: rgb(0xfbbf24),
                bad: rgb(0xf87171),
            }
        } else {
            // White glass needs more body than black, or a dark wallpaper makes it look dirty.
            let strength = 1.0 - (1.0 - strength) * 0.62;
            let base = Color::from_hsl(h, 0.30, 0.97);
            let mut accent = accent;
            while accent.contrast(Color::WHITE) < 4.5 {
                accent = accent.mix(Color::BLACK, 0.06);
            }
            Self {
                dark,
                text: rgb(0x16161a),
                dim: Color::BLACK.alpha(0.62),
                faint: Color::BLACK.alpha(0.44),
                card: Color::WHITE.alpha(0.46),
                track: Color::BLACK.alpha(0.08),
                well: Color::BLACK.alpha(0.055),
                raised: Color::WHITE.alpha(0.88),
                glow: Color::BLACK.alpha(0.045),
                line: Color::BLACK.alpha(0.08),
                accent,
                on_accent: Color::WHITE,
                tint: (base.alpha(strength), base.mix(Color::from_hsl(h, 0.35, 0.9), 0.6).alpha((strength + 0.06).min(0.97))),
                solid: Color::from_hsl(h, 0.16, 0.95),
                rim: Color::WHITE.alpha(0.55),
                good: rgb(0x16a34a),
                warn: rgb(0xb45309),
                bad: rgb(0xdc2626),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_apps_have_the_accent_of_the_bar_or_else_that_of_the_desktop() {
        assert_eq!(app_accent("#4ade80", gnome_accent("red")), rgb(0x4ade80));
        for chosen in ["", "windows"] {
            assert_eq!(app_accent(chosen, gnome_accent("orange")), rgb(0xed5b00));
            // Nobody chose the blue of GNOME, and it is hard to see on a dark window.
            assert_eq!((app_accent(chosen, gnome_accent("blue")), app_accent(chosen, None)), (rgb(0x0a84ff), rgb(0x0a84ff)));
        }
    }
    #[test]
    fn nothing_shines_through_a_window() {
        for dark in [true, false] {
            let p = Pal::new(dark, rgb(0x0a84ff));
            let c = Palette::flat(&p);
            assert!([c.tint.0, c.tint.1, c.solid, c.card, c.track, c.well, c.raised].iter().all(|c| c.a == 1.0));
            // A card can be told from the window, and the chosen part from what it lies in.
            assert!(p.group() != p.bg && p.nav() != p.bg && p.split() != p.group() && p.raised() != p.trough());
            // Where you type is seen on a card, in the light theme too.
            assert!(p.trough().contrast(p.group()) > 1.08, "{}", p.trough().contrast(p.group()));
            assert!(p.text.contrast(p.group()) > 7.0 && p.dim.contrast(p.group()) > 4.5, "{}", p.dim.contrast(p.group()));
        }
    }
    #[test]
    fn hsl_round_trip() {
        for c in [0x336699, 0xffcc00, 0x10ff80, 0x7f7f7f, 0xd76689] {
            let (h, s, l) = rgb(c).hsl();
            assert_eq!(Color::from_hsl(h, s, l).hex(), rgb(c).hex());
        }
    }
    #[test]
    fn a_dull_colour_becomes_readable_and_keeps_its_hue() {
        let c = readable(rgb(0x7b797d));
        assert!(c.contrast(rgb(0x131318)) >= 5.0);
        assert!(c.hsl().1 < 0.1, "grey stays grey");
        assert_eq!(readable(Color::WHITE), Color::WHITE);
    }
    #[test]
    fn accent_follows_the_image() {
        let img = |hex: u32, n: usize| [(hex >> 16) as u8, (hex >> 8) as u8, hex as u8, 255].repeat(n);
        let mut px = img(0x808080, 600);
        px.extend(img(0xd05070, 300));
        px.extend(img(0x3060c0, 100));
        let (h, ..) = accent(&px).unwrap().hsl();
        assert!(!(20.0..=330.0).contains(&h), "{h}");
        assert_eq!(accent(&img(0x404040, 100)), None);
        assert_eq!(accent(&[]), None);
    }
    #[test]
    fn text_is_readable_on_every_accent() {
        for h in (0..360).step_by(15) {
            for dark in [true, false] {
                let p = Palette::new(dark, vivid(Color::from_hsl(h as f32, 0.9, 0.4)), 0.7);
                assert!(p.text.contrast(p.solid) > 7.0);
                assert!(p.on_accent.contrast(p.accent) > 3.0, "hue {h} dark {dark}: {}", p.on_accent.contrast(p.accent));
            }
        }
    }
}
