//! Keys. The program speaks of them by the numbers Windows gives them, which are also what its tests are written
//! in; here the names X and Wayland have for them (keysyms) become those numbers.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
#[allow(non_camel_case_types)]
pub struct VIRTUAL_KEY(pub u16);

macro_rules! keys {
    ($($name:ident $code:literal $($sym:literal)*;)*) => {
        $(pub const $name: VIRTUAL_KEY = VIRTUAL_KEY($code);)*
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
pub const VK_F10: VIRTUAL_KEY = VIRTUAL_KEY(0x79);
pub const VK_1: VIRTUAL_KEY = VIRTUAL_KEY(b'1' as u16);
pub const VK_A: VIRTUAL_KEY = VIRTUAL_KEY(b'A' as u16);
pub const VK_C: VIRTUAL_KEY = VIRTUAL_KEY(b'C' as u16);
pub const VK_D: VIRTUAL_KEY = VIRTUAL_KEY(b'D' as u16);
pub const VK_E: VIRTUAL_KEY = VIRTUAL_KEY(b'E' as u16);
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
}
