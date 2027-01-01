//! The icons. Segoe Fluent Icons may not be given away with a program, so what the shell asks for by the number it has
//! there is drawn with the closest sign of Fluent UI System Icons, by the same people and under the MIT License.
//! `fonts/` holds only the signs in this table.

/// A sign: which font it is in, where, and how large its square is, measured in the size that was asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sign {
    pub filled: bool,
    pub at: char,
    /// Segoe draws to the edges of the square; these leave a tenth free on each side, hence mostly 1.25. Where the
    /// drawing itself has other proportions, this makes it as large as the one it stands in for.
    pub grow: f32,
}

/// Number in Segoe Fluent Icons, filled or not, place in our font, size; with the name in Fluent UI System Icons. Those
/// from 100000 on are put together from parts of the sign that is named, to be closer to Segoe's.
#[rustfmt::skip]
const SIGNS: [(char, bool, char, f32); 114] = [
    ('\u{E701}', false, '\u{F8AC}', 1.25), // wifi_1
    ('\u{E702}', false, '\u{F1DE}', 1.25), // bluetooth
    ('\u{E706}', false, '\u{E1F7}', 1.25), // brightness_high
    ('\u{E707}', false, '\u{F0C89}', 1.25), // map_pin
    ('\u{E708}', false, '\u{F87D}', 1.25), // weather_moon
    ('\u{E70D}', false, '\u{F2A3}', 1.25), // chevron_down
    ('\u{E70E}', false, '\u{F2B6}', 1.25), // chevron_up
    ('\u{E70F}', false, '\u{F3DD}', 1.25), // edit
    ('\u{E710}', false, '\u{F109}', 1.1), // add
    ('\u{E711}', false, '\u{F369}', 1.15), // dismiss
    ('\u{E712}', false, '\u{E824}', 1.25), // more_horizontal
    ('\u{E713}', false, '\u{F6A9}', 1.25), // settings
    ('\u{E714}', false, '\u{F84C}', 1.25), // video
    ('\u{E718}', false, '\u{F601}', 1.3), // pin
    ('\u{E71A}', false, '\u{F72A}', 1.25), // stop
    ('\u{E71B}', false, '\u{F4E4}', 1.25), // link
    ('\u{E71D}', false, '\u{F8CB}', 1.1), // apps_list
    ('\u{E720}', false, '\u{E7F9}', 1.25), // mic
    ('\u{E721}', false, '\u{F68F}', 1.25), // search
    ('\u{E722}', false, '\u{F254}', 1.25), // camera
    ('\u{E72B}', false, '\u{F15B}', 1.25), // arrow_left
    ('\u{E72C}', false, '\u{F13D}', 1.4), // arrow_clockwise
    ('\u{E72E}', false, '\u{E78F}', 1.25), // lock_closed
    ('\u{E73E}', false, '\u{F294}', 1.0), // checkmark
    ('\u{E74D}', false, '\u{F34C}', 1.25), // delete
    ('\u{E74F}', false, '\u{100004}', 1.0), // speaker_mute
    ('\u{E756}', false, '\u{EE6F}', 1.25), // window_console
    ('\u{E765}', false, '\u{F4B8}', 1.25), // keyboard
    ('\u{E76B}', false, '\u{F2AA}', 1.25), // chevron_left
    ('\u{E76C}', false, '\u{F2B0}', 1.25), // chevron_right
    ('\u{E770}', false, '\u{F011A}', 1.25), // desktop_tower
    ('\u{E771}', false, '\u{100007}', 1.0), // paint_bucket_brush, the brush
    ('\u{E772}', false, '\u{F5EA}', 1.25), // phone_laptop
    ('\u{E774}', false, '\u{F45A}', 1.25), // globe
    ('\u{E776}', false, '\u{F103}', 1.25), // accessibility
    ('\u{E777}', false, '\u{F13F}', 1.4), // arrow_counterclockwise
    ('\u{E77A}', false, '\u{F603}', 1.25), // pin_off
    ('\u{E77B}', false, '\u{F5BD}', 1.25), // person
    ('\u{E77F}', false, '\u{F2D5}', 1.25), // clipboard_paste
    ('\u{E787}', false, '\u{E24E}', 1.25), // calendar_ltr
    ('\u{E7E8}', false, '\u{F60E}', 1.25), // power
    ('\u{E7F4}', false, '\u{F359}', 1.25), // desktop
    ('\u{E7F5}', false, '\u{F04E0}', 1.25), // speaker_box
    ('\u{E7F6}', false, '\u{E6EE}', 1.1), // headphones
    ('\u{E80F}', false, '\u{F480}', 1.25), // home
    ('\u{E823}', false, '\u{F2DD}', 1.25), // clock
    ('\u{E839}', false, '\u{E492}', 1.25), // desktop_flow
    ('\u{E83E}', false, '\u{F0AB5}', 0.82), // battery_charge_9
    ('\u{E83F}', false, '\u{E143}', 0.82), // battery_10
    ('\u{E850}', false, '\u{F1BB}', 0.82), // battery_0
    ('\u{E851}', false, '\u{F1BD}', 0.82), // battery_1
    ('\u{E852}', false, '\u{F1BF}', 0.82), // battery_2
    ('\u{E853}', false, '\u{F1C1}', 0.82), // battery_3
    ('\u{E854}', false, '\u{F1C3}', 0.82), // battery_4
    ('\u{E855}', false, '\u{F1C5}', 0.82), // battery_5
    ('\u{E856}', false, '\u{F1C7}', 0.82), // battery_6
    ('\u{E857}', false, '\u{F1C9}', 0.82), // battery_7
    ('\u{E858}', false, '\u{F1CB}', 0.82), // battery_8
    ('\u{E859}', false, '\u{F1CD}', 0.82), // battery_9
    ('\u{E85A}', false, '\u{F0AAB}', 0.82), // battery_charge_0
    ('\u{E85B}', false, '\u{F0AAC}', 0.82), // battery_charge_1
    ('\u{E85C}', false, '\u{F0AAE}', 0.82), // battery_charge_2
    ('\u{E85D}', false, '\u{F0AAF}', 0.82), // battery_charge_3
    ('\u{E85E}', false, '\u{F0AB0}', 0.82), // battery_charge_4
    ('\u{E85F}', false, '\u{F0AB1}', 0.82), // battery_charge_5
    ('\u{E860}', false, '\u{F0AB2}', 0.82), // battery_charge_6
    ('\u{E861}', false, '\u{F0AB3}', 0.82), // battery_charge_7
    ('\u{E862}', false, '\u{F0AB4}', 0.82), // battery_charge_8
    ('\u{E872}', false, '\u{F8B2}', 1.25), // wifi_4
    ('\u{E873}', false, '\u{F8B0}', 1.25), // wifi_3
    ('\u{E874}', false, '\u{F8AE}', 1.25), // wifi_2
    ('\u{E896}', false, '\u{F150}', 1.25), // arrow_download
    ('\u{E8A5}', false, '\u{F378}', 1.25), // document
    ('\u{E8A7}', false, '\u{F582}', 1.25), // open
    ('\u{E8B7}', false, '\u{F418}', 1.25), // folder
    ('\u{E8B9}', false, '\u{E725}', 1.25), // image_multiple
    ('\u{E8C6}', false, '\u{F33A}', 1.25), // cut
    ('\u{E8C8}', false, '\u{F32B}', 1.1), // copy
    ('\u{E8D2}', false, '\u{F7E4}', 1.25), // text_font
    ('\u{E8D7}', false, '\u{F4B6}', 1.25), // key
    ('\u{E8EF}', false, '\u{F20A}', 1.25), // calculator
    ('\u{E916}', false, '\u{ED88}', 1.25), // timer
    ('\u{E943}', false, '\u{E1D5}', 1.35), // braces
    ('\u{E945}', false, '\u{E618}', 1.25), // flash
    ('\u{E946}', false, '\u{F4A3}', 1.25), // info
    ('\u{E950}', false, '\u{100006}', 1.25), // developer_board without its core
    ('\u{E968}', false, '\u{F769}', 1.25), // server
    ('\u{E992}', false, '\u{100000}', 1.0), // speaker_0
    ('\u{E993}', false, '\u{100001}', 1.0), // speaker_1
    ('\u{E994}', false, '\u{100002}', 1.0), // speaker_2
    ('\u{E995}', false, '\u{100003}', 1.0), // speaker_2 with a third wave
    ('\u{E9D5}', false, '\u{EC92}', 1.25), // task_list_ltr
    ('\u{E9D9}', false, '\u{E9DC}', 1.25), // pulse
    ('\u{EA18}', false, '\u{F6BE}', 1.25), // shield
    ('\u{EA8F}', false, '\u{F114}', 1.25), // alert
    ('\u{EA93}', false, '\u{F0AAD}', 0.82), // battery_charge_10
    ('\u{EB5E}', false, '\u{EE59}', 1.25), // wifi_off
    ('\u{EC0A}', false, '\u{F4D1}', 1.25), // leaf_two
    ('\u{EC15}', false, '\u{100005}', 1.18), // desktop_signal without its foot
    ('\u{EC4A}', false, '\u{ED9B}', 1.25), // top_speed
    ('\u{EC7A}', false, '\u{EE87}', 1.25), // wrench_screwdriver
    ('\u{ED1A}', false, '\u{E5F5}', 1.25), // eye_off
    ('\u{EDA2}', false, '\u{EBC3}', 1.25), // storage
    ('\u{EEA0}', false, '\u{E9F3}', 1.25), // ram
    ('\u{EF3C}', false, '\u{E5FD}', 1.25), // eyedropper
    ('\u{F08C}', true, '\u{100008}', 1.25), // brightness_high, turned
    ('\u{F0E3}', false, '\u{E348}', 1.25), // clipboard_bullet_list_ltr
    ('\u{F272}', false, '\u{F7B8}', 1.25), // target_arrow
    ('\u{F384}', false, '\u{E6B9}', 1.25), // globe_prohibited
    ('\u{F3B1}', false, '\u{EAFA}', 1.25), // sign_out
    ('\u{F5B0}', true, '\u{F60F}', 1.25), // play
    ('\u{F8AC}', true, '\u{F632}', 1.25), // previous
    ('\u{F8AD}', true, '\u{F573}', 1.25), // next
    ('\u{F8AE}', true, '\u{F5AB}', 1.15), // pause
];

pub fn sign(segoe: char) -> Option<Sign> {
    let i = SIGNS.binary_search_by_key(&segoe, |s| s.0).ok()?;
    let (_, filled, at, grow) = SIGNS[i];
    Some(Sign { filled, at, grow })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every icon number in the sources, in whatever crate. The windows of the apps have a font of their own.
    fn used() -> std::collections::BTreeSet<char> {
        let mut found = std::collections::BTreeSet::new();
        let mut folders = vec![std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/.."))];
        while let Some(f) = folders.pop() {
            for e in std::fs::read_dir(f).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() && !p.ends_with("examples") {
                    folders.push(p);
                } else if p.extension().is_some_and(|x| x == "rs") && !p.ends_with("compose/src/glyphs.rs") && !p.ends_with("kit/src/icons.rs") {
                    let text = std::fs::read_to_string(&p).unwrap();
                    let numbers = text.split("\\u{").skip(1).filter_map(|t| u32::from_str_radix(t.split('}').next()?, 16).ok());
                    found.extend(numbers.filter(|n| (0xE000..0xF900).contains(n)).filter_map(char::from_u32));
                }
            }
        }
        found
    }

    #[test]
    fn every_icon_has_a_sign() {
        assert!(SIGNS.windows(2).all(|w| w[0].0 < w[1].0), "in order");
        let used = used();
        assert!(used.len() > 100, "{} were found", used.len());
        for c in used {
            assert!(sign(c).is_some(), "{:X} has no sign", c as u32);
        }
        assert_eq!(sign('a'), None);
    }
    #[test]
    fn every_sign_is_drawn_in_its_square() {
        use smooth_shapes::{color::Color, rect};
        let gfx = crate::Gfx::new().unwrap();
        for (c, ..) in SIGNS {
            let px = gfx.offscreen(96, 96, 2.0, |p| p.icon(c, rect(8.0, 8.0, 32.0, 32.0), 32.0, Color { r: 1.0, g: 1.0, b: 1.0, a: 1.0 })).unwrap();
            let on: Vec<(usize, usize)> = px.chunks_exact(4).enumerate().filter(|(_, p)| p[3] > 100).map(|(i, _)| (i % 96, i / 96)).collect();
            assert!(on.len() > 20, "{:X} is empty", c as u32);
            assert!(on.iter().all(|(x, y)| (12..84).contains(x) && (12..84).contains(y)), "{:X} sticks out", c as u32);
        }
    }
}
