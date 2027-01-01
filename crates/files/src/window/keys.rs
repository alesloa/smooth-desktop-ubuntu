//! Which key does what: those of the original, and those of Nautilus that are free there. Ctrl+N opens a window, as in Nautilus
//! and in the Explorer of Windows; in the original it is a second key for a new tab.
use super::Win;
use crate::{Cmd, How};
use smooth_fs::prefs::View;
use smooth_kit::glib::Propagation::{self, Proceed, Stop};
use smooth_kit::gtk::gdk::{Key, ModifierType as M};
use smooth_kit::gtk::{self, prelude::*};
use std::rc::Rc;

/// Where the keyboard is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    /// A field to type in: its own keys stay with it.
    Typing,
    /// The files.
    Files,
    Elsewhere,
}
pub(super) const PLAIN: M = M::empty();
pub(super) const CTRL: M = M::CONTROL_MASK;
pub(super) const ALT: M = M::ALT_MASK;
pub(super) const SHIFT: M = M::SHIFT_MASK;

pub fn cmd(key: Key, mods: M, at: Focus) -> Option<Cmd> {
    let mods = mods & (CTRL | ALT | SHIFT);
    let (ctrl_shift, alt_shift) = (CTRL | SHIFT, ALT | SHIFT);
    let key = key.to_lower();
    if at == Focus::Typing && stays(key, mods) {
        return None;
    }
    let files = at == Focus::Files;
    Some(match (key, mods) {
        // Tabs.
        (Key::t, CTRL) => Cmd::NewTab,
        (Key::n, CTRL) => Cmd::NewWindow,
        (Key::w, CTRL) => Cmd::CloseTab,
        (Key::t, m) if m == ctrl_shift => Cmd::ReopenTab,
        (Key::Tab | Key::Page_Down, CTRL) => Cmd::NextTab(1),
        (Key::Page_Up, CTRL) => Cmd::NextTab(-1),
        (Key::ISO_Left_Tab | Key::Tab, m) if m == ctrl_shift => Cmd::NextTab(-1),
        (Key::_9, CTRL | ALT) => Cmd::TabAt(usize::MAX),
        (k, CTRL | ALT) if (Key::_1..=Key::_8).contains(&k) => Cmd::TabAt(digit(k)),
        (Key::w, m) if m == ctrl_shift => Cmd::Close,
        // Going.
        (Key::Up, ALT) => Cmd::Up,
        (Key::Left, ALT) | (Key::BackSpace, PLAIN) | (Key::Back, _) => Cmd::Back,
        (Key::Right, ALT) | (Key::Forward, _) => Cmd::Forward,
        (Key::Home, ALT) => Cmd::HomeFolder,
        (Key::F5, PLAIN) | (Key::r, CTRL) => Cmd::Reload,
        (Key::l, CTRL) | (Key::F4, PLAIN) | (Key::d, ALT) => Cmd::Address,
        (Key::slash, PLAIN) if files => Cmd::AddressWith('/'),
        (Key::asciitilde, _) if files => Cmd::AddressWith('~'),
        (Key::f, CTRL) | (Key::F3, PLAIN) => Cmd::Search,
        (Key::f, m) if m == ctrl_shift => Cmd::Filter,
        // How it looks.
        (Key::h, CTRL) => Cmd::Hidden,
        (Key::m, CTRL) => Cmd::ToggleView,
        (Key::p, m) if m == ALT || m == alt_shift => Cmd::DetailsPane,
        (Key::F9, PLAIN) => Cmd::SidePane,
        (Key::F11, PLAIN) => Cmd::Fullscreen,
        (Key::backslash, CTRL) => Cmd::Split,
        (Key::F6, PLAIN) => Cmd::OtherSide,
        (Key::plus | Key::equal | Key::KP_Add, m) if m.contains(CTRL) => Cmd::Zoom(1),
        (Key::minus | Key::KP_Subtract, CTRL) => Cmd::Zoom(-1),
        (Key::_0 | Key::KP_0, CTRL) => Cmd::Zoom(0),
        // Files.
        (Key::c | Key::Insert, CTRL) => Cmd::Copy,
        (Key::x, CTRL) => Cmd::Cut,
        (Key::v, CTRL) | (Key::Insert, SHIFT) => Cmd::Paste,
        (Key::c, m) if m == ctrl_shift => Cmd::CopyPath,
        (Key::v, m) if m == ctrl_shift => Cmd::PasteLinks,
        (Key::a, CTRL) => Cmd::SelectAll,
        (Key::i, m) if m == ctrl_shift => Cmd::SelectOther,
        (Key::z, CTRL) => Cmd::Undo,
        (Key::y, CTRL) => Cmd::Redo,
        (Key::z, m) if m == ctrl_shift => Cmd::Redo,
        (Key::n, m) if m == ctrl_shift => Cmd::NewFolder,
        (Key::F2, PLAIN) => Cmd::Rename,
        (Key::Delete | Key::KP_Delete, PLAIN) | (Key::d, CTRL) => Cmd::Trash,
        (Key::Delete | Key::KP_Delete, SHIFT) => Cmd::DeleteForever,
        (Key::Return | Key::KP_Enter, ALT) | (Key::i, CTRL) => Cmd::Properties,
        (Key::Return | Key::KP_Enter, PLAIN) | (Key::Down, ALT) if files => Cmd::Open,
        (Key::Return | Key::KP_Enter, CTRL) if files => Cmd::OpenIn(How::Tab { front: false }),
        (Key::Return | Key::KP_Enter, SHIFT) if files => Cmd::OpenIn(How::Window),
        (Key::Return | Key::KP_Enter, m) if files && m == ctrl_shift => Cmd::OpenIn(How::Side),
        (Key::space, PLAIN) if files => Cmd::QuickLook,
        (Key::Menu, PLAIN) | (Key::F10, SHIFT) => Cmd::Menu,
        (Key::comma, CTRL) => Cmd::Settings,
        _ => {
            // With Shift the number row gives other letters, on each keyboard different ones: see `presses`.
            return None;
        }
    })
}
/// Keys a field to type in has for itself.
pub(super) fn stays(key: Key, mods: M) -> bool {
    let own = match key {
        Key::c | Key::x | Key::v | Key::a | Key::z | Key::y | Key::d | Key::i | Key::minus | Key::plus | Key::equal | Key::_0 | Key::backslash => !mods.contains(ALT),
        Key::Left | Key::Right | Key::Up | Key::Down | Key::Home | Key::End | Key::Insert | Key::Delete | Key::BackSpace | Key::Return | Key::KP_Enter | Key::space | Key::slash | Key::asciitilde => {
            mods != ALT
        }
        _ => mods == PLAIN || mods == SHIFT,
    };
    own && !(Key::F1..=Key::F12).contains(&key)
}
/// Ctrl+Shift and a number of the number row: the views, as in Explorer.
pub fn view(digit: u32) -> Option<(View, Option<u16>)> {
    Some(match digit {
        1 => (View::Icons, Some(256)),
        2 => (View::Icons, Some(96)),
        3 | 4 => (View::Icons, Some(48)),
        5 => (View::List, None),
        6 => (View::Details, None),
        _ => return None,
    })
}
fn digit(k: Key) -> usize {
    k.to_unicode().and_then(|c| c.to_digit(10)).map_or(0, |d| d as usize - 1)
}
/// Keys that mean something else while a list of files has them: those go to the list first.
fn bare(key: Key, mods: M) -> bool {
    (mods & (CTRL | ALT)).is_empty() && !(Key::F1..=Key::F12).contains(&key)
}

pub fn listen(win: &Rc<Win>) {
    for phase in [gtk::PropagationPhase::Capture, gtk::PropagationPhase::Bubble] {
        let keys = gtk::EventControllerKey::builder().propagation_phase(phase).build();
        let weak = Rc::downgrade(win);
        keys.connect_key_pressed(move |_, key, code, mods| weak.upgrade().map_or(Proceed, |w| press(&w, key, code, mods, phase)));
        win.kit.win.add_controller(keys);
    }
}
fn press(win: &Rc<Win>, key: Key, code: u32, mods: M, phase: gtk::PropagationPhase) -> Propagation {
    let focus = gtk::prelude::GtkWindowExt::focus(&win.kit.win);
    // What is being deleted is still marked in the list, which would take Escape for itself.
    if key == Key::Escape && phase == gtk::PropagationPhase::Capture && !focus.as_ref().is_some_and(|f| f.is::<gtk::Text>()) && crate::jobs::stop_deletes() {
        return Stop;
    }
    if bare(key, mods) != (phase == gtk::PropagationPhase::Bubble) {
        return Proceed;
    }
    let Some((half, tab)) = win.here() else { return Proceed };
    let at = match &focus {
        Some(f) if f.is::<gtk::Text>() || f.is::<gtk::TextView>() => Focus::Typing,
        Some(f) if f.is_ancestor(&tab.root) || *f == *tab.root.upcast_ref::<gtk::Widget>() => Focus::Files,
        None => Focus::Files,
        _ => Focus::Elsewhere,
    };
    if key == Key::Escape {
        return win.escape(&half, &tab);
    }
    // The number row by its place on the keyboard: 10 is the key `1`.
    if mods & (CTRL | ALT | SHIFT) == CTRL | SHIFT && at != Focus::Typing {
        if let Some((v, zoom)) = code.checked_sub(9).and_then(view) {
            win.view_as(&tab, v, zoom);
            return Stop;
        }
    }
    let Some(c) = super::keymap::cmd(&super::keymap::now(), key, mods, at) else { return Proceed };
    super::acts::run(win, &half, &tab, c);
    Stop
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_of_the_original() {
        for (k, m, c) in [
            (Key::t, CTRL, Cmd::NewTab),
            (Key::n, CTRL, Cmd::NewWindow),
            (Key::N, CTRL | SHIFT, Cmd::NewFolder),
            (Key::T, CTRL | SHIFT, Cmd::ReopenTab),
            (Key::ISO_Left_Tab, CTRL | SHIFT, Cmd::NextTab(-1)),
            (Key::_1, CTRL, Cmd::TabAt(0)),
            (Key::_8, CTRL, Cmd::TabAt(7)),
            (Key::_9, CTRL, Cmd::TabAt(usize::MAX)),
            (Key::BackSpace, PLAIN, Cmd::Back),
            (Key::Up, ALT, Cmd::Up),
            (Key::F3, PLAIN, Cmd::Search),
            (Key::d, ALT, Cmd::Address),
            (Key::d, CTRL, Cmd::Trash),
            (Key::Delete, SHIFT, Cmd::DeleteForever),
            (Key::C, CTRL | SHIFT, Cmd::CopyPath),
            (Key::V, CTRL | SHIFT, Cmd::PasteLinks),
            (Key::Return, ALT, Cmd::Properties),
            (Key::space, PLAIN, Cmd::QuickLook),
            (Key::p, ALT, Cmd::DetailsPane),
            (Key::Insert, SHIFT, Cmd::Paste),
        ] {
            assert_eq!(cmd(k, m, Focus::Files), Some(c), "{k:?} {m:?}");
        }
        assert_eq!(cmd(Key::t, CTRL | M::LOCK_MASK, Focus::Files), Some(Cmd::NewTab), "with Caps Lock");
    }
    #[test]
    fn what_is_typed_stays_in_its_field() {
        for (k, m) in [
            (Key::c, CTRL),
            (Key::a, CTRL),
            (Key::z, CTRL),
            (Key::Delete, PLAIN),
            (Key::BackSpace, PLAIN),
            (Key::space, PLAIN),
            (Key::Return, PLAIN),
            (Key::slash, PLAIN),
            (Key::Insert, SHIFT),
            (Key::a, PLAIN),
        ] {
            assert_eq!(cmd(k, m, Focus::Typing), None, "{k:?}");
        }
        assert_eq!(cmd(Key::w, CTRL, Focus::Typing), Some(Cmd::CloseTab));
        assert_eq!(cmd(Key::F5, PLAIN, Focus::Typing), Some(Cmd::Reload));
        assert_eq!(cmd(Key::Left, ALT, Focus::Typing), Some(Cmd::Back));
    }
    #[test]
    fn enter_on_a_button_is_for_the_button() {
        assert_eq!(cmd(Key::Return, PLAIN, Focus::Elsewhere), None);
        assert_eq!(cmd(Key::space, PLAIN, Focus::Elsewhere), None);
        assert_eq!(cmd(Key::Return, PLAIN, Focus::Files), Some(Cmd::Open));
    }
}
