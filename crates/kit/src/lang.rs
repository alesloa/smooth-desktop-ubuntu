//! Texts stand where they are used, in all languages, as in the original: `t!("русский", "english", de: "deutsch", ..)`.
//! A language without an arm shows the English text.
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Lang {
    En,
    Ru,
    Ja,
    Pt,
    Zh,
    Cs,
    Es,
    De,
    Fr,
    Tr,
    ZhTw,
    Ko,
    Uk,
    Ar,
    Pl,
    It,
    Hu,
    Vi,
}
const ALL: [(Lang, &str); 18] = [
    (Lang::En, "en"),
    (Lang::Ru, "ru"),
    (Lang::Ja, "ja"),
    (Lang::Pt, "pt"),
    (Lang::Zh, "zh-cn"),
    (Lang::Cs, "cs"),
    (Lang::Es, "es"),
    (Lang::De, "de"),
    (Lang::Fr, "fr"),
    (Lang::Tr, "tr"),
    (Lang::ZhTw, "zh-tw"),
    (Lang::Ko, "ko"),
    (Lang::Uk, "uk"),
    (Lang::Ar, "ar"),
    (Lang::Pl, "pl"),
    (Lang::It, "it"),
    (Lang::Hu, "hu"),
    (Lang::Vi, "vi"),
];
const UNREAD: u8 = u8::MAX;
static NOW: AtomicU8 = AtomicU8::new(UNREAD);

/// The language Smooth speaks: the one chosen in its settings, or that of the system. Tests are in English.
pub fn lang() -> Lang {
    if cfg!(test) {
        return Lang::En;
    }
    let now = NOW.load(Relaxed);
    if let Some(l) = ALL.iter().find(|l| l.0 as u8 == now) {
        return l.0;
    }
    let chosen = crate::theme::config().general.language;
    let system = gtk::glib::language_names().first().map(|s| s.to_string()).unwrap_or_default();
    let l = parse(&if chosen == smooth_core::i18n::AUTO { system } else { chosen });
    smooth_core::i18n::set_language(ALL[l as usize].1);
    NOW.store(l as u8, Relaxed);
    l
}
/// Read the setting again the next time.
pub(crate) fn forget() {
    NOW.store(UNREAD, Relaxed);
}
/// `pt_BR.UTF-8`, `zh-TW` or `pl`.
fn parse(s: &str) -> Lang {
    let s = s.to_ascii_lowercase().replace('_', "-");
    if ["zh-tw", "zh-hk", "zh-mo", "zh-hant"].iter().any(|p| s.starts_with(p)) {
        return Lang::ZhTw;
    }
    ALL.iter().find(|(_, code)| s.get(..2) == Some(&code[..2])).map_or(Lang::En, |l| l.0)
}

/// Whether numbers have a comma where English has a dot.
pub fn comma() -> bool {
    !matches!(lang(), Lang::En | Lang::Ja | Lang::Zh | Lang::ZhTw | Lang::Ko | Lang::Ar)
}

#[macro_export]
macro_rules! lang {
    () => {
        $crate::lang()
    };
}
#[macro_export]
macro_rules! t {
    ($ru:expr, $en:expr $(, $k:ident : $v:expr)* $(,)?) => {{
        let l = $crate::lang();
        #[allow(clippy::never_loop)]
        'text: loop {
            $( if l == $crate::__lang!($k) { break 'text $v; } )*
            break 'text if l == $crate::Lang::Ru { $ru } else { $en };
        }
    }};
}
/// `format!` in the language: the templates first, then the arguments.
#[macro_export]
macro_rules! tf {
    (@arms $ru:literal $en:literal [$($acc:tt)*] , $k:ident : $v:literal $($rest:tt)*) => {
        $crate::tf!(@arms $ru $en [$($acc)* ($k $v)] $($rest)*)
    };
    (@arms $ru:literal $en:literal $arms:tt $($args:tt)*) => {
        $crate::tf!(@pick $ru $en $arms [$($args)*])
    };
    (@pick $ru:literal $en:literal [$(($k:ident $v:literal))*] $args:tt) => {{
        let l = $crate::lang();
        #[allow(clippy::never_loop)]
        'text: loop {
            $( if l == $crate::__lang!($k) { break 'text $crate::tf!(@fmt $v $args); } )*
            break 'text if l == $crate::Lang::Ru { $crate::tf!(@fmt $ru $args) } else { $crate::tf!(@fmt $en $args) };
        }
    }};
    (@fmt $f:literal [$(, $a:expr)* $(,)?]) => { format!($f $(, $a)*) };
    ($ru:literal, $en:literal $($rest:tt)*) => { $crate::tf!(@arms $ru $en [] $($rest)*) };
}
#[doc(hidden)]
#[macro_export]
macro_rules! __lang {
    (ja) => {
        $crate::Lang::Ja
    };
    (pt) => {
        $crate::Lang::Pt
    };
    (zh) => {
        $crate::Lang::Zh
    };
    (cs) => {
        $crate::Lang::Cs
    };
    (tw) => {
        $crate::Lang::ZhTw
    };
    (ko) => {
        $crate::Lang::Ko
    };
    (tr) => {
        $crate::Lang::Tr
    };
    (fr) => {
        $crate::Lang::Fr
    };
    (de) => {
        $crate::Lang::De
    };
    (es) => {
        $crate::Lang::Es
    };
    (uk) => {
        $crate::Lang::Uk
    };
    (ar) => {
        $crate::Lang::Ar
    };
    (pl) => {
        $crate::Lang::Pl
    };
    (it) => {
        $crate::Lang::It
    };
    (hu) => {
        $crate::Lang::Hu
    };
    (vi) => {
        $crate::Lang::Vi
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_are_known_by_what_the_system_calls_them() {
        for (name, l) in [("pt_BR.UTF-8", Lang::Pt), ("zh_TW", Lang::ZhTw), ("zh_CN.utf8", Lang::Zh), ("C", Lang::En), ("en_US", Lang::En), ("vi", Lang::Vi), ("", Lang::En)] {
            assert_eq!(parse(name), l, "{name}");
        }
        assert!(ALL.iter().enumerate().all(|(i, l)| l.0 as usize == i), "in the order of the numbers");
    }
    #[test]
    fn texts_and_templates() {
        assert_eq!(t!("да", "yes", de: "ja"), "yes");
        assert_eq!(tf!("{} из {}", "{} of {}", de: "{} von {}", 2, 3), "2 of 3");
    }
}
