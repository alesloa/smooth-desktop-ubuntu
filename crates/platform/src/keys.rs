//! The keys the shell answers instead of GNOME. The extension takes them; which ones, and what they mean, is decided
//! here. Whatever is not in the table never leaves GNOME Shell, so typing stays immediate.
use crate::vk::*;
use crate::{bridge, Post};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering, Ordering::Relaxed};
use std::sync::{Mutex, Once};
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Key {
    /// The Super key on its own.
    Win,
    /// Super+1…9, counted from 0; with Shift: a new window.
    App(usize, bool),
    Quick,
    /// Super+N: the notifications in the home panel.
    Notifications,
    Tray,
    Search,
    /// Super+V: what was copied.
    Clips,
    /// Ctrl+Super+V: the volume of each app, and where the sound goes.
    Sound,
    /// Alt+Tab pressed; true goes backwards.
    Switch(bool),
    /// Alt released: go to the chosen window.
    SwitchDone,
    /// A key pressed while the switcher is open.
    SwitchKey(u16),
    /// The same for a letter that only some keyboards have.
    SwitchLetter(char),
    VolumeUp,
    VolumeDown,
    Mute,
    /// A shortcut that Windows has and GNOME does nothing for. With Shift?
    Native(u16, bool),
}

/// Handle standalone Super while leaving its combinations to GNOME.
pub static WIN_ONLY: AtomicBool = AtomicBool::new(false);
pub static WIN: AtomicBool = AtomicBool::new(false);
pub static ALT_TAB: AtomicBool = AtomicBool::new(false);
pub static VOLUME: AtomicBool = AtomicBool::new(false);
pub static CLIPS: AtomicBool = AtomicBool::new(false);
pub static NOTES: AtomicBool = AtomicBool::new(false);
/// True from Alt+Tab until the shell closes the window switcher.
pub static SWITCHING: Switching = Switching(AtomicBool::new(false));

/// The extension keeps the whole keyboard while the switcher is open, so it has to hear when it is closed.
pub struct Switching(AtomicBool);
impl Switching {
    pub fn load(&self, order: Ordering) -> bool {
        self.0.load(order)
    }
    pub fn store(&self, on: bool, order: Ordering) {
        if self.0.swap(on, order) && !on {
            bridge::tell("keys.free", Value::Null);
        }
    }
}

/// When keys for a screenshot were pressed last.
static SNIP: Mutex<Option<Instant>> = Mutex::new(None);

/// Seconds since keys for a screenshot were pressed: Print Screen or Super+Shift+S.
pub fn since_snip() -> Option<u64> {
    SNIP.lock().unwrap().map(|t| t.elapsed().as_secs())
}

const SHIFT: u32 = 1;
const CONTROL: u32 = 2;
const ALT: u32 = 4;
const SUPER: u32 = 8;
// Keysyms.
const TAB: u32 = 0xff09;
const UP: u32 = 0xff52;
const DOWN: u32 = 0xff54;
const ESCAPE: u32 = 0xff1b;
const LOUDER: u32 = 0x1008_ff13;
const QUIETER: u32 = 0x1008_ff11;
const MUTE: u32 = 0x1008_ff12;

#[derive(Clone, Copy)]
struct On {
    win_only: bool,
    win: bool,
    alt_tab: bool,
    volume: bool,
    clips: bool,
    notes: bool,
    switching: bool,
}
impl On {
    fn now() -> On {
        On {
            win_only: WIN_ONLY.load(Relaxed),
            win: WIN.load(Relaxed),
            alt_tab: ALT_TAB.load(Relaxed),
            volume: VOLUME.load(Relaxed),
            clips: CLIPS.load(Relaxed),
            notes: NOTES.load(Relaxed),
            switching: SWITCHING.load(Relaxed),
        }
    }
}

/// Every key we take: what is held with it, its keysym, and what it means.
fn table(on: &On) -> Vec<(u32, u32, Key)> {
    let mut v = vec![];
    if on.volume {
        // Whatever else is held, except Super.
        v.extend((0..SUPER).flat_map(|held| [(held, LOUDER, Key::VolumeUp), (held, QUIETER, Key::VolumeDown), (held, MUTE, Key::Mute)]));
    }
    if on.clips {
        v.push((SUPER, 'v' as u32, Key::Clips));
    }
    if on.win {
        // Ctrl+Esc is the standard fallback for Start; Ctrl+Shift+Esc stays with whoever has it.
        v.push((CONTROL, ESCAPE, Key::Win));
        v.push((SUPER | CONTROL, 'v' as u32, Key::Sound));
        v.extend((0..9).flat_map(|n| [(SUPER, '1' as u32 + n, Key::App(n as usize, false)), (SUPER | SHIFT, '1' as u32 + n, Key::App(n as usize, true))]));
        v.extend([('a', Key::Quick), ('b', Key::Tray), ('s', Key::Search), ('q', Key::Search)].map(|(c, k)| (SUPER, c as u32, k)));
        if on.notes {
            v.push((SUPER, 'n' as u32, Key::Notifications));
        }
    }
    v
}
/// The shortcuts of Windows that the shell can carry out by itself. The extension only takes those nobody else has, so
/// what GNOME does with Super+D or Super+L stays with GNOME.
fn spare(on: &On) -> Vec<(u32, u32)> {
    if !on.win {
        return vec![];
    }
    let letters = ['d', 'e', 'i', 'l', 'm', 'p', 'r'].map(|c| (SUPER, c as u32));
    letters.into_iter().chain([(SUPER, UP), (SUPER, DOWN), (SUPER | SHIFT, 's' as u32)]).collect()
}
/// The table for the extension. After those in `hold` it keeps the keyboard until Alt is let go of.
fn wanted(on: &On) -> Value {
    let list: Vec<_> = table(on).iter().map(|k| (k.0, k.1)).collect();
    let hold: Vec<_> = [0, SHIFT, CONTROL, CONTROL | SHIFT].iter().filter(|_| on.alt_tab).map(|with| (ALT | with, TAB)).collect();
    let alone = on.win || on.win_only;
    json!({ "on": alone || !list.is_empty() || !hold.is_empty(), "alone": alone, "list": list, "hold": hold, "spare": spare(on) })
}

/// What an event of the extension means.
fn meaning(on: &On, name: &str, p: &Value) -> Option<Key> {
    match name {
        "keys.win" => (on.win || on.win_only).then_some(Key::Win),
        "keys.let_go" => on.switching.then_some(Key::SwitchDone),
        "keys.down" => {
            let n = |i: usize| p["key"][i].as_u64().unwrap_or(0) as u32;
            pressed(on, n(0), n(1), p["again"] == true).or_else(|| letter(on, n(0), p["text"].as_str()?))
        }
        _ => None,
    }
}
fn pressed(on: &On, held: u32, sym: u32, again: bool) -> Option<Key> {
    if let Some((.., k)) = table(on).into_iter().find(|k| (k.0, k.1) == (held, sym)) {
        return (!again || matches!(k, Key::VolumeUp | Key::VolumeDown)).then_some(k);
    }
    if spare(on).contains(&(held, sym)) {
        return from_keysym(sym).filter(|_| !again).map(|k| Key::Native(k.0, held & SHIFT != 0));
    }
    if held & (ALT | SUPER) == ALT && sym == TAB && on.alt_tab {
        return Some(Key::Switch(held & SHIFT != 0));
    }
    if !on.switching || held & ALT == 0 {
        return None;
    }
    // Shift and the like only go with other keys.
    from_keysym(sym).filter(|k| !matches!(k.0, 0xa0..=0xa5 | 0x5b | 0x5c)).map(|k| Key::SwitchKey(k.0))
}

fn letter(on: &On, held: u32, text: &str) -> Option<Key> {
    let c = text.chars().next().filter(|c| c.is_alphanumeric() && !c.is_ascii())?;
    (on.switching && held & ALT != 0).then_some(Key::SwitchLetter(c))
}

static POST: Mutex<Option<Post<Key>>> = Mutex::new(None);
/// What the extension was told last.
static TOLD: Mutex<Value> = Mutex::new(Value::Null);

fn heard(name: &str, p: &Value) {
    let Some(post) = POST.lock().unwrap().clone() else { return };
    let key = meaning(&On::now(), name, p);
    if name == "keys.picture" || key == Some(Key::Native(VK_S.0, true)) {
        *SNIP.lock().unwrap() = Some(Instant::now());
    }
    let Some(key) = key else { return };
    // Before the shell gets to it, so the next key already goes to the switcher. The extension knows of both.
    match key {
        Key::Switch(_) => SWITCHING.0.store(true, Relaxed),
        Key::SwitchDone => SWITCHING.0.store(false, Relaxed),
        _ => {}
    }
    post(key);
}
fn tell(what: Value) {
    let mut told = TOLD.lock().unwrap();
    if *told != what {
        bridge::tell("keys.take", what.clone());
        *told = what;
    }
}

/// Take the keys the switches ask for. Call it again when one of them has changed.
pub fn start(post: Post<Key>) {
    static LISTEN: Once = Once::new();
    LISTEN.call_once(|| bridge::on("keys", heard));
    POST.lock().unwrap().get_or_insert(post);
    tell(wanted(&On::now()));
}
/// Give all of them back.
pub fn stop() {
    if POST.lock().unwrap().take().is_some() {
        tell(json!({ "on": false, "alone": false, "list": [], "hold": [], "spare": [] }));
        SWITCHING.store(false, Relaxed);
    }
}

/// Press Ctrl+V for the user; in a terminal, where that means something else, Ctrl+Shift+V.
pub fn paste() {
    bridge::tell("keys.paste", Value::Null);
}
/// Is something held down that would turn Ctrl+V into something else, or Enter, which would repeat?
pub fn busy() -> bool {
    bridge::call("keys.busy", Value::Null).is_ok_and(|v| v == true)
}

#[cfg(test)]
mod tests {
    use super::*;
    const ALL: On = On { win_only: false, win: true, alt_tab: true, volume: true, clips: true, notes: true, switching: false };
    const OFF: On = On { win_only: false, win: false, alt_tab: false, volume: false, clips: false, notes: false, switching: false };
    fn press(on: &On, held: u32, c: char) -> Option<Key> {
        pressed(on, held, c as u32, false)
    }
    /// Does the extension take it at all?
    fn takes(on: &On, held: u32, sym: u32) -> bool {
        let w = wanted(on);
        w["on"] == true && ["list", "hold"].iter().any(|l| w[l].as_array().unwrap().contains(&json!([held, sym])))
    }

    #[test]
    fn win_alone_opens_start() {
        assert_eq!(wanted(&ALL)["alone"], true);
        assert_eq!(meaning(&ALL, "keys.win", &Value::Null), Some(Key::Win));
    }
    #[test]
    fn shortcuts_of_gnome_stay_with_gnome() {
        for (held, c) in [(SUPER, 'w'), (SUPER | SHIFT, 'n'), (SUPER | CONTROL, '1'), (SUPER | SHIFT, 'v')] {
            assert!(!takes(&ALL, held, c as u32) && press(&ALL, held, c).is_none());
        }
        // Whether these are free is for the extension to find out.
        for c in ['d', 'e', 'l'] {
            assert!(!takes(&ALL, SUPER, c as u32) && wanted(&ALL)["spare"].as_array().unwrap().contains(&json!([SUPER, c as u32])));
        }
        assert_eq!(press(&ALL, SUPER, 'e'), Some(Key::Native(VK_E.0, false)));
        assert_eq!(press(&ALL, SUPER | SHIFT, 's'), Some(Key::Native(VK_S.0, true)));
        assert_eq!(pressed(&ALL, SUPER, 'e' as u32, true), None, "holding the key does not repeat");
        assert_eq!(press(&On { win: false, ..ALL }, SUPER, 'e'), None);
    }
    #[test]
    fn game_mode_keeps_win_combinations_native() {
        let on = On { win_only: true, ..OFF };
        assert_eq!(meaning(&on, "keys.win", &Value::Null), Some(Key::Win));
        assert_eq!(wanted(&on), json!({ "on": true, "alone": true, "list": [], "hold": [], "spare": [] }));
        for c in ['a', 's', 'v', 'e', '1'] {
            assert_eq!(press(&on, SUPER, c), None);
        }
        assert_eq!((pressed(&on, ALT, TAB, false), pressed(&on, 0, LOUDER, false)), (None, None));
    }
    #[test]
    fn game_switcher_works_with_or_without_start() {
        for win_only in [false, true] {
            let on = On { win_only, alt_tab: true, ..OFF };
            assert!(takes(&on, ALT, TAB) && takes(&on, ALT | SHIFT, TAB) && wanted(&on)["alone"] == win_only);
            assert_eq!(pressed(&on, ALT, TAB, false), Some(Key::Switch(false)));
            let on = On { switching: true, ..on };
            assert_eq!(pressed(&on, ALT | SHIFT, TAB, false), Some(Key::Switch(true)));
            assert_eq!(meaning(&on, "keys.let_go", &Value::Null), Some(Key::SwitchDone));
        }
    }
    #[test]
    fn numbered_apps() {
        assert_eq!(press(&ALL, SUPER, '3'), Some(Key::App(2, false)));
        assert_eq!(press(&ALL, SUPER | SHIFT, '1'), Some(Key::App(0, true)));
        assert_eq!(pressed(&ALL, SUPER, '3' as u32, true), None, "holding the key does not repeat");
        assert_eq!(press(&ALL, SUPER, '0'), None);
    }
    #[test]
    fn win_n_opens_notifications() {
        assert_eq!(press(&ALL, SUPER, 'n'), Some(Key::Notifications));
        // With nothing to show here, it stays with GNOME.
        assert!(!takes(&On { notes: false, ..ALL }, SUPER, 'n' as u32));
    }
    #[test]
    fn what_was_copied() {
        // With and without the Super key itself.
        for on in [ALL, On { win: false, ..ALL }] {
            assert!(takes(&on, SUPER, 'v' as u32));
            assert_eq!(press(&on, SUPER, 'v'), Some(Key::Clips));
        }
        assert!(!takes(&On { clips: false, ..ALL }, SUPER, 'v' as u32));
        // Nothing else is touched when only this is on.
        assert_eq!(wanted(&On { clips: true, ..OFF }), json!({ "on": true, "alone": false, "list": [[SUPER, 'v' as u32]], "hold": [], "spare": [] }));
    }
    #[test]
    fn sound_shortcut() {
        assert_eq!(press(&ALL, SUPER | CONTROL, 'v'), Some(Key::Sound));
        assert_eq!(pressed(&ALL, SUPER | CONTROL, 'v' as u32, true), None);
        // Ctrl+Super+Shift+V and win: false stay with GNOME.
        assert_eq!(press(&ALL, SUPER | CONTROL | SHIFT, 'v'), None);
        assert_eq!(press(&On { win: false, ..ALL }, SUPER | CONTROL, 'v'), None);
    }
    #[test]
    fn volume_keys() {
        for held in [0, SHIFT, CONTROL, ALT] {
            assert_eq!(pressed(&ALL, held, LOUDER, true), Some(Key::VolumeUp), "it goes on while the key is held");
            assert_eq!(pressed(&ALL, held, QUIETER, false), Some(Key::VolumeDown));
            assert_eq!((pressed(&ALL, held, MUTE, false), pressed(&ALL, held, MUTE, true)), (Some(Key::Mute), None));
        }
        assert!(!takes(&ALL, SUPER, LOUDER));
        // Also while the switcher is open.
        assert_eq!(pressed(&On { switching: true, ..ALL }, ALT, LOUDER, false), Some(Key::VolumeUp));
    }
    #[test]
    fn alt_tab() {
        assert_eq!(pressed(&ALL, ALT, TAB, false), Some(Key::Switch(false)));
        let on = On { switching: true, ..ALL };
        assert_eq!(pressed(&on, ALT, TAB, true), Some(Key::Switch(false)), "it goes on while the key is held");
        assert_eq!(press(&on, ALT, '1'), Some(Key::SwitchKey(0x31)));
        assert_eq!(pressed(&on, ALT, ESCAPE, false), Some(Key::SwitchKey(VK_ESCAPE.0)));
        // Shift, for going back, is no key of its own.
        assert_eq!(pressed(&on, ALT, 0xffe1, false), None);
        // A letter with a key of its own, as on a German keyboard, where others have a semicolon.
        let own = |on: &On, text: &str| meaning(on, "keys.down", &json!({ "key": [ALT, 0x3b], "text": text }));
        assert_eq!((own(&on, "ö"), own(&on, ";"), own(&ALL, "ö")), (Some(Key::SwitchLetter('ö')), None, None));
        // The switcher is gone, and Alt still down.
        assert_eq!((press(&ALL, ALT, '1'), meaning(&ALL, "keys.let_go", &Value::Null)), (None, None));
        assert!(!takes(&On { alt_tab: false, ..ALL }, ALT, TAB));
    }
    #[test]
    fn ctrl_esc_opens_start() {
        assert_eq!(pressed(&ALL, CONTROL, ESCAPE, false), Some(Key::Win));
        assert_eq!(pressed(&ALL, CONTROL, ESCAPE, true), None, "holding the key does not repeat");
        // Ctrl+Shift+Esc stays with whoever has it, and handing Super back to GNOME leaves Ctrl+Esc alone.
        assert!(!takes(&ALL, CONTROL | SHIFT, ESCAPE) && !takes(&On { win: false, ..ALL }, CONTROL, ESCAPE));
    }
    #[test]
    fn everything_off_changes_nothing() {
        assert_eq!(wanted(&OFF), json!({ "on": false, "alone": false, "list": [], "hold": [], "spare": [] }));
        assert_eq!(meaning(&OFF, "keys.win", &Value::Null), None);
    }
    #[test]
    fn the_extension_takes_what_has_a_meaning() {
        for k in table(&ALL) {
            assert_eq!(meaning(&ALL, "keys.down", &json!({ "key": [k.0, k.1], "again": false })), Some(k.2));
        }
    }
}
