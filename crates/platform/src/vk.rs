//! Keys. The program speaks of them by the numbers Windows gives them, which are also what its tests are written
//! in; here the names X and Wayland have for them (keysyms) become those numbers.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
#[allow(non_camel_case_types)]
pub struct VIRTUAL_KEY(pub u16);

macro_rules! keys {
    ($($name:ident $code:literal $($sym:literal)*;)*) => {
        $(pub const $name: VIRTUAL_KEY = VIRTUAL_KEY($code);)*
        /// The keysyms of these, the usual one first.
        const NAMED: &[(VIRTUAL_KEY, &[u32])] = &[$(($name, &[$($sym),*])),*];
        /// Keys that have a name of their own, not a letter.
        fn named(sym: u32) -> Option<VIRTUAL_KEY> {
            match sym {
                $($($sym)|* => Some($name),)*
                _ => None,
            }
        }
    };
}
keys! {
    VK_BACK 0x08 0xff08;
    VK_TAB 0x09 0xff09 0xfe20 0xff89;
    VK_RETURN 0x0d 0xff0d 0xff8d;
    VK_PAUSE 0x13 0xff13;
    VK_CAPITAL 0x14 0xffe5;
    VK_ESCAPE 0x1b 0xff1b;
    VK_SPACE 0x20 0x0020 0xff80;
    VK_PRIOR 0x21 0xff55 0xff9a;
    VK_NEXT 0x22 0xff56 0xff9b;
    VK_END 0x23 0xff57 0xff9c;
    VK_HOME 0x24 0xff50 0xff95;
    VK_LEFT 0x25 0xff51 0xff96;
    VK_UP 0x26 0xff52 0xff97;
    VK_RIGHT 0x27 0xff53 0xff98;
    VK_DOWN 0x28 0xff54 0xff99;
    VK_SNAPSHOT 0x2c 0xff61;
    VK_INSERT 0x2d 0xff63 0xff9e;
    VK_DELETE 0x2e 0xffff 0xff9f;
    VK_LWIN 0x5b 0xffeb;
    VK_RWIN 0x5c 0xffec;
    VK_APPS 0x5d 0xff67;
    VK_LSHIFT 0xa0 0xffe1;
    VK_RSHIFT 0xa1 0xffe2;
    VK_LCONTROL 0xa2 0xffe3;
    VK_RCONTROL 0xa3 0xffe4;
    VK_LMENU 0xa4 0xffe9 0xffe7;
    VK_RMENU 0xa5 0xffea 0xffe8 0xfe03;
    VK_VOLUME_MUTE 0xad 0x1008ff12;
    VK_VOLUME_DOWN 0xae 0x1008ff11;
    VK_VOLUME_UP 0xaf 0x1008ff13;
}
// Either of two.
pub const VK_SHIFT: VIRTUAL_KEY = VIRTUAL_KEY(0x10);
pub const VK_CONTROL: VIRTUAL_KEY = VIRTUAL_KEY(0x11);
pub const VK_MENU: VIRTUAL_KEY = VIRTUAL_KEY(0x12);
pub const VK_F1: VIRTUAL_KEY = VIRTUAL_KEY(0x70);
pub const VK_F10: VIRTUAL_KEY = VIRTUAL_KEY(0x79);
pub const VK_F24: VIRTUAL_KEY = VIRTUAL_KEY(0x87);
pub const VK_1: VIRTUAL_KEY = VIRTUAL_KEY(b'1' as u16);
pub const VK_A: VIRTUAL_KEY = VIRTUAL_KEY(b'A' as u16);
pub const VK_C: VIRTUAL_KEY = VIRTUAL_KEY(b'C' as u16);
pub const VK_D: VIRTUAL_KEY = VIRTUAL_KEY(b'D' as u16);
pub const VK_E: VIRTUAL_KEY = VIRTUAL_KEY(b'E' as u16);
pub const VK_F: VIRTUAL_KEY = VIRTUAL_KEY(b'F' as u16);
pub const VK_I: VIRTUAL_KEY = VIRTUAL_KEY(b'I' as u16);
pub const VK_L: VIRTUAL_KEY = VIRTUAL_KEY(b'L' as u16);
pub const VK_M: VIRTUAL_KEY = VIRTUAL_KEY(b'M' as u16);
pub const VK_P: VIRTUAL_KEY = VIRTUAL_KEY(b'P' as u16);
pub const VK_R: VIRTUAL_KEY = VIRTUAL_KEY(b'R' as u16);
pub const VK_S: VIRTUAL_KEY = VIRTUAL_KEY(b'S' as u16);
pub const VK_V: VIRTUAL_KEY = VIRTUAL_KEY(b'V' as u16);
pub const VK_X: VIRTUAL_KEY = VIRTUAL_KEY(b'X' as u16);

/// The key behind a keysym. `None` for what has no number, such as letters of other scripts; whoever needs the
/// place of the key on the keyboard asks for the keysym of the Latin layout.
pub fn from_keysym(sym: u32) -> Option<VIRTUAL_KEY> {
    named(sym).or(match sym {
        0x30..=0x39 | 0x41..=0x5a => Some(VIRTUAL_KEY(sym as u16)),
        0x61..=0x7a => Some(VIRTUAL_KEY(sym as u16 - 0x20)),
        // The digits of the number pad.
        0xffb0..=0xffb9 => Some(VIRTUAL_KEY((sym - 0xffb0) as u16 + 0x60)),
        0xffbe..=0xffd5 => Some(VIRTUAL_KEY((sym - 0xffbe) as u16 + 0x70)),
        _ => None,
    })
}

/// The signs that have a key of their own on an American keyboard. Only for shortcuts: what is typed goes by its text.
const SIGNS: [(u16, char); 11] = [(0xba, ';'), (0xbb, '='), (0xbc, ','), (0xbd, '-'), (0xbe, '.'), (0xbf, '/'), (0xc0, '`'), (0xdb, '['), (0xdc, '\\'), (0xdd, ']'), (0xde, '\'')];
/// The same for a key that is to be a shortcut. Those held together with others are none.
pub fn shortcut_key(sym: u32) -> Option<VIRTUAL_KEY> {
    let sign = || SIGNS.iter().find(|s| s.1 as u32 == sym).map(|s| VIRTUAL_KEY(s.0));
    from_keysym(sym).or_else(sign).filter(|k| !is_modifier(*k) && *k != VK_CAPITAL)
}
/// Shift and the like, which only go with other keys.
pub fn is_modifier(k: VIRTUAL_KEY) -> bool {
    matches!(k.0, 0xa0..=0xa5 | 0x5b | 0x5c)
}
/// The way back: the keysym to ask the extension for.
pub fn to_keysym(k: VIRTUAL_KEY) -> Option<u32> {
    Some(match k.0 {
        0x30..=0x39 => k.0 as u32,
        0x41..=0x5a => k.0 as u32 + 0x20,
        0x60..=0x69 => k.0 as u32 - 0x60 + 0xffb0,
        0x70..=0x87 => k.0 as u32 - 0x70 + 0xffbe,
        _ => match NAMED.iter().find(|n| n.0 == k) {
            Some(n) => *n.1.first()?,
            None => SIGNS.iter().find(|s| s.0 == k.0)?.1 as u32,
        },
    })
}
/// What is written on a key. `None` for one without a name.
pub fn key_name(k: VIRTUAL_KEY) -> Option<String> {
    Some(match k {
        VIRTUAL_KEY(0x30..=0x39 | 0x41..=0x5a) => char::from(k.0 as u8).to_string(),
        VIRTUAL_KEY(0x60..=0x69) => format!("Num {}", k.0 - 0x60),
        VIRTUAL_KEY(0x70..=0x87) => format!("F{}", k.0 - VK_F1.0 + 1),
        VK_BACK => "Backspace".into(),
        VK_TAB => "Tab".into(),
        VK_RETURN => "Enter".into(),
        VK_PAUSE => "Pause".into(),
        VK_ESCAPE => "Esc".into(),
        VK_SPACE => "Space".into(),
        VK_PRIOR => "Page Up".into(),
        VK_NEXT => "Page Down".into(),
        VK_END => "End".into(),
        VK_HOME => "Home".into(),
        VK_LEFT => "←".into(),
        VK_UP => "↑".into(),
        VK_RIGHT => "→".into(),
        VK_DOWN => "↓".into(),
        VK_SNAPSHOT => "Print".into(),
        VK_INSERT => "Insert".into(),
        VK_DELETE => "Delete".into(),
        VK_APPS => "Menu".into(),
        VK_VOLUME_MUTE => "Mute".into(),
        VK_VOLUME_DOWN => "Volume Down".into(),
        VK_VOLUME_UP => "Volume Up".into(),
        _ => SIGNS.iter().find(|s| s.0 == k.0)?.1.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keysyms_become_the_numbers_windows_has() {
        assert_eq!(from_keysym(0xff1b), Some(VK_ESCAPE));
        assert_eq!(from_keysym('v' as u32), Some(VK_V));
        assert_eq!(from_keysym('V' as u32), Some(VK_V));
        assert_eq!(from_keysym(0xffc7), Some(VK_F10));
        assert_eq!(from_keysym(0xff8d), Some(VK_RETURN));
        assert_eq!(from_keysym(0x06c1), None);
    }
    #[test]
    fn every_key_for_a_shortcut_finds_its_way_back_and_has_a_name() {
        let syms = (0x20..0x7f).chain(0xff00..=0xffff).chain([0x1008ff11, 0x1008ff12, 0x1008ff13]);
        let keys: std::collections::HashSet<VIRTUAL_KEY> = syms.filter_map(shortcut_key).collect();
        assert!(keys.len() > 90, "{}", keys.len());
        for k in keys {
            assert_eq!(to_keysym(k).and_then(shortcut_key), Some(k));
            assert!(key_name(k).is_some_and(|n| !n.is_empty()), "{k:?}");
        }
        assert_eq!((to_keysym(VK_S), to_keysym(VK_F10), to_keysym(VIRTUAL_KEY(0xba)), to_keysym(VIRTUAL_KEY(0xff))), (Some('s' as u32), Some(0xffc7), Some(';' as u32), None));
        assert_eq!((shortcut_key(0xffe1), shortcut_key(0xffeb), from_keysym(';' as u32)), (None, None, None));
    }
}
