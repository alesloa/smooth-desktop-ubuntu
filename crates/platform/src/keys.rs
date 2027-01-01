//! The keys the shell answers instead of GNOME. The extension takes them; which ones, and what they mean, is decided
//! here. Whatever is not in the table never leaves GNOME Shell, so typing stays immediate.
use crate::vk::*;
use crate::{bridge, Post};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering, Ordering::Relaxed};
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
    Settings,
    /// Alt+Space: the quick search.
    Find,
    /// Ctrl+Alt+Tab: a window switcher that stays open when the keys are let go of.
    SwitchOpen(bool),
    /// Super+E.
    Files,
    /// The keyboard has another layout now, whoever changed it.
    Layout,
    /// Ctrl+Shift+Esc.
    Tasks,
    /// The keys that were pressed while `RECORD`: the last one, with those of `CTRL`, `ALT`, `SHIFT` and `WIN_KEY` that were held.
    Chord(u16),
}

/// Handle standalone Super while leaving its combinations to GNOME.
pub static WIN_ONLY: AtomicBool = AtomicBool::new(false);
pub static WIN: AtomicBool = AtomicBool::new(false);
pub static ALT_TAB: AtomicBool = AtomicBool::new(false);
pub static VOLUME: AtomicBool = AtomicBool::new(false);
pub static CLIPS: AtomicBool = AtomicBool::new(false);
pub static NOTES: AtomicBool = AtomicBool::new(false);
/// Tell when the keyboard gets another layout.
pub static LAYOUT_SHOWN: AtomicBool = AtomicBool::new(false);
/// Our own file manager and task manager answer their keys.
pub static FILES: AtomicBool = AtomicBool::new(false);
pub static TASKS: AtomicBool = AtomicBool::new(false);
pub static FIND: AtomicBool = AtomicBool::new(false);
/// What opens the settings: 1 is Super+I, 2 is Super+Shift+I, 0 is nothing.
pub static SETTINGS_KEY: AtomicU32 = AtomicU32::new(0);
pub const CTRL: u16 = 0x100;
pub const ALT: u16 = 0x200;
pub const SHIFT: u16 = 0x400;
pub const WIN_KEY: u16 = 0x800;
/// Keys of the user's own for the quick search, the settings, what was copied and a screenshot, as in `Key::Chord`; 0 for none.
pub static CHORDS: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];
const OF_CHORDS: [Key; 4] = [Key::Find, Key::Settings, Key::Clips, Key::Native(VK_S.0, true)];
/// The next keys are not a wish but a new shortcut.
pub static RECORD: Recording = Recording(AtomicBool::new(false));

/// The extension hands over all keys while this is on, so it has to hear of it.
pub struct Recording(AtomicBool);
impl Recording {
    pub fn load(&self, order: Ordering) -> bool {
        self.0.load(order)
    }
    pub fn store(&self, on: bool, order: Ordering) {
        if self.0.swap(on, order) != on && POST.lock().unwrap().is_some() {
            tell(wanted(&On::now()));
        }
    }
}
/// Whether these keys can be a shortcut: a letter alone could not be typed any more.
pub fn fits(chord: u16) -> bool {
    chord & (CTRL | ALT | WIN_KEY) != 0 || (VK_F1.0..=VK_F24.0).contains(&(chord & 0xff))
}
/// As it is written on the keys.
pub fn chord_name(chord: u16) -> String {
    let held = [(WIN_KEY, "Super"), (CTRL, "Ctrl"), (ALT, "Alt"), (SHIFT, "Shift")].into_iter().filter(|k| chord & k.0 != 0).map(|k| k.1.to_string());
    held.chain(key_name(VIRTUAL_KEY(chord & 0xff))).collect::<Vec<_>>().join("+")
}
/// A chord as the extension knows it: what is held, and the keysym.
fn of_chord(chord: u32) -> Option<(u32, u32)> {
    let c = chord as u16;
    let held = [(SHIFT, S), (CTRL, C), (ALT, A), (WIN_KEY, SUPER)].iter().filter(|h| c & h.0 != 0).fold(0, |all, h| all | h.1);
    (chord != 0 && fits(c)).then(|| to_keysym(VIRTUAL_KEY(c & 0xff))).flatten().map(|sym| (held, sym))
}
fn to_chord(held: u32, sym: u32) -> Option<u16> {
    let held = [(SHIFT, S), (CTRL, C), (ALT, A), (WIN_KEY, SUPER)].iter().filter(|h| held & h.1 != 0).fold(0, |all, h| all | h.0);
    shortcut_key(sym).map(|k| k.0 | held)
}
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
    SNIP.lock().unwrap().map(|at| at.elapsed().as_secs())
}
/// Keys for a screenshot were pressed a moment ago, and what takes it may still have to come.
pub fn snip_coming() -> bool {
    SNIP.lock().unwrap().is_some_and(|at| at.elapsed().as_millis() < 3000)
}

// What is held, as the extension counts it.
const S: u32 = 1;
const C: u32 = 2;
const A: u32 = 4;
const SUPER: u32 = 8;
// Keysyms.
const TAB: u32 = 0xff09;
const LEFT: u32 = 0xff51;
const RIGHT: u32 = 0xff53;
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
    layout_shown: bool,
    files: bool,
    tasks: bool,
    find: bool,
    settings: u32,
    chords: [u32; 4],
    record: bool,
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
            layout_shown: LAYOUT_SHOWN.load(Relaxed),
            files: FILES.load(Relaxed),
            tasks: TASKS.load(Relaxed),
            find: FIND.load(Relaxed),
            settings: SETTINGS_KEY.load(Relaxed),
            chords: [0, 1, 2, 3].map(|i: usize| CHORDS[i].load(Relaxed)),
            record: RECORD.load(Relaxed),
            switching: SWITCHING.load(Relaxed),
        }
    }
}

/// Every key we take: what is held with it, its keysym, and what it means.
fn table(on: &On) -> Vec<(u32, u32, Key)> {
    // Keys of the user's own come before everything.
    let mut v: Vec<(u32, u32, Key)> = on.chords.iter().zip(OF_CHORDS).filter_map(|(c, k)| of_chord(*c).map(|(held, sym)| (held, sym, k))).collect();
    if on.volume {
        // Whatever else is held, except Super.
        v.extend((0..SUPER).flat_map(|held| [(held, LOUDER, Key::VolumeUp), (held, QUIETER, Key::VolumeDown), (held, MUTE, Key::Mute)]));
    }
    if on.clips {
        v.push((SUPER, 'v' as u32, Key::Clips));
    }
    if on.find {
        v.push((A, ' ' as u32, Key::Find));
    }
    if on.tasks {
        v.push((C | S, ESCAPE, Key::Tasks));
    }
    if on.alt_tab {
        v.extend([(C | A, TAB, Key::SwitchOpen(false)), (C | A | S, TAB, Key::SwitchOpen(true))]);
    }
    match on.settings {
        1 => v.push((SUPER, 'i' as u32, Key::Settings)),
        2 => v.push((SUPER | S, 'i' as u32, Key::Settings)),
        _ => {}
    }
    if on.files {
        v.push((SUPER, 'e' as u32, Key::Files));
    }
    if on.win {
        // Ctrl+Esc is the standard fallback for Start.
        v.push((C, ESCAPE, Key::Win));
        v.push((SUPER | C, 'v' as u32, Key::Sound));
        v.extend((0..9).flat_map(|n| [(SUPER, '1' as u32 + n, Key::App(n as usize, false)), (SUPER | S, '1' as u32 + n, Key::App(n as usize, true))]));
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
    letters.into_iter().chain([(SUPER, UP), (SUPER, DOWN), (SUPER, LEFT), (SUPER, RIGHT), (SUPER | S, 's' as u32)]).collect()
}
/// The table for the extension. After those in `hold` it keeps the keyboard until Alt is let go of.
fn wanted(on: &On) -> Value {
    let list: Vec<_> = table(on).iter().map(|k| (k.0, k.1)).collect();
    let hold: Vec<_> = [0, S].iter().filter(|_| on.alt_tab).map(|with| (A | with, TAB)).collect();
    let alone = on.win || on.win_only;
    json!({ "on": alone || on.record || !list.is_empty() || !hold.is_empty(), "alone": alone, "list": list, "hold": hold, "spare": spare(on), "record": on.record })
}

/// What an event of the extension means.
fn meaning(on: &On, name: &str, p: &Value) -> Option<Key> {
    match name {
        "keys.win" => (on.win || on.win_only).then_some(Key::Win),
        "keys.let_go" => on.switching.then_some(Key::SwitchDone),
        "layout.changed" => on.layout_shown.then_some(Key::Layout),
        "keys.down" if on.record => {
            let n = |i: usize| p["key"][i].as_u64().unwrap_or(0) as u32;
            to_chord(n(0), n(1)).filter(|_| p["again"] != true).map(Key::Chord)
        }
        "keys.down" => {
            let n = |i: usize| p["key"][i].as_u64().unwrap_or(0) as u32;
            pressed(on, n(0), n(1), p["again"] == true).or_else(|| letter(on, n(0), p["text"].as_str()?))
        }
        _ => None,
    }
}
fn pressed(on: &On, held: u32, sym: u32, again: bool) -> Option<Key> {
    // While the switcher of Alt+Tab is open, Ctrl makes no difference.
    let stays = |k: &Key| on.switching && matches!(k, Key::SwitchOpen(_));
    if let Some((.., k)) = table(on).into_iter().find(|k| (k.0, k.1) == (held, sym) && !stays(&k.2)) {
        return (!again || matches!(k, Key::VolumeUp | Key::VolumeDown | Key::SwitchOpen(_))).then_some(k);
    }
    if spare(on).contains(&(held, sym)) {
        return from_keysym(sym).filter(|_| !again).map(|k| Key::Native(k.0, held & S != 0));
    }
    if held & (A | SUPER) == A && sym == TAB && on.alt_tab {
        return Some(Key::Switch(held & S != 0));
    }
    if !on.switching || held & A == 0 {
        return None;
    }
    from_keysym(sym).filter(|k| !is_modifier(*k)).map(|k| Key::SwitchKey(k.0))
}

fn letter(on: &On, held: u32, text: &str) -> Option<Key> {
    let c = text.chars().next().filter(|c| c.is_alphanumeric() && !c.is_ascii())?;
    (on.switching && held & A != 0).then_some(Key::SwitchLetter(c))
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
    LISTEN.call_once(|| {
        bridge::on("keys", heard);
        crate::layout::watch(|| heard("layout.changed", &Value::Null));
    });
    POST.lock().unwrap().get_or_insert(post);
    tell(wanted(&On::now()));
}
/// Give all of them back.
pub fn stop() {
    if POST.lock().unwrap().take().is_some() {
        tell(json!({ "on": false, "alone": false, "list": [], "hold": [], "spare": [], "record": false }));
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
    const OFF: On = On {
        win_only: false,
        win: false,
        alt_tab: false,
        volume: false,
        clips: false,
        notes: false,
        layout_shown: false,
        files: false,
        tasks: false,
        find: false,
        settings: 0,
        chords: [0; 4],
        record: false,
        switching: false,
    };
    const ALL: On = On { win: true, alt_tab: true, volume: true, clips: true, notes: true, ..OFF };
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
        for (held, c) in [(SUPER, 'w'), (SUPER | S, 'n'), (SUPER | C, '1'), (SUPER | S, 'v')] {
            assert!(!takes(&ALL, held, c as u32) && press(&ALL, held, c).is_none());
        }
        // Whether these are free is for the extension to find out.
        for c in ['d', 'e', 'l'] {
            assert!(!takes(&ALL, SUPER, c as u32) && wanted(&ALL)["spare"].as_array().unwrap().contains(&json!([SUPER, c as u32])));
        }
        assert_eq!(press(&ALL, SUPER, 'e'), Some(Key::Native(VK_E.0, false)));
        assert_eq!(press(&ALL, SUPER | S, 's'), Some(Key::Native(VK_S.0, true)));
        assert_eq!(pressed(&ALL, SUPER, 'e' as u32, true), None, "holding the key does not repeat");
        assert_eq!(press(&On { win: false, ..ALL }, SUPER, 'e'), None);
    }
    #[test]
    fn game_mode_keeps_win_combinations_native() {
        let on = On { win_only: true, ..OFF };
        assert_eq!(meaning(&on, "keys.win", &Value::Null), Some(Key::Win));
        assert_eq!(wanted(&on), json!({ "on": true, "alone": true, "list": [], "hold": [], "spare": [], "record": false }));
        for c in ['a', 's', 'v', 'e', '1'] {
            assert_eq!(press(&on, SUPER, c), None);
        }
        assert_eq!((pressed(&on, A, TAB, false), pressed(&on, 0, LOUDER, false)), (None, None));
    }
    #[test]
    fn game_switcher_works_with_or_without_start() {
        for win_only in [false, true] {
            let on = On { win_only, alt_tab: true, ..OFF };
            assert!(takes(&on, A, TAB) && takes(&on, A | S, TAB) && wanted(&on)["alone"] == win_only);
            assert_eq!(pressed(&on, A, TAB, false), Some(Key::Switch(false)));
            let on = On { switching: true, ..on };
            assert_eq!(pressed(&on, A | S, TAB, false), Some(Key::Switch(true)));
            assert_eq!(meaning(&on, "keys.let_go", &Value::Null), Some(Key::SwitchDone));
        }
    }
    #[test]
    fn numbered_apps() {
        assert_eq!(press(&ALL, SUPER, '3'), Some(Key::App(2, false)));
        assert_eq!(press(&ALL, SUPER | S, '1'), Some(Key::App(0, true)));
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
        assert_eq!(wanted(&On { clips: true, ..OFF }), json!({ "on": true, "alone": false, "list": [[SUPER, 'v' as u32]], "hold": [], "spare": [], "record": false }));
    }
    #[test]
    fn sound_shortcut() {
        assert_eq!(press(&ALL, SUPER | C, 'v'), Some(Key::Sound));
        assert_eq!(pressed(&ALL, SUPER | C, 'v' as u32, true), None);
        // Ctrl+Super+Shift+V and win: false stay with GNOME.
        assert_eq!(press(&ALL, SUPER | C | S, 'v'), None);
        assert_eq!(press(&On { win: false, ..ALL }, SUPER | C, 'v'), None);
    }
    #[test]
    fn volume_keys() {
        for held in [0, S, C, A] {
            assert_eq!(pressed(&ALL, held, LOUDER, true), Some(Key::VolumeUp), "it goes on while the key is held");
            assert_eq!(pressed(&ALL, held, QUIETER, false), Some(Key::VolumeDown));
            assert_eq!((pressed(&ALL, held, MUTE, false), pressed(&ALL, held, MUTE, true)), (Some(Key::Mute), None));
        }
        assert!(!takes(&ALL, SUPER, LOUDER));
        // Also while the switcher is open.
        assert_eq!(pressed(&On { switching: true, ..ALL }, A, LOUDER, false), Some(Key::VolumeUp));
    }
    #[test]
    fn alt_tab() {
        assert_eq!(pressed(&ALL, A, TAB, false), Some(Key::Switch(false)));
        let on = On { switching: true, ..ALL };
        assert_eq!(pressed(&on, A, TAB, true), Some(Key::Switch(false)), "it goes on while the key is held");
        assert_eq!(press(&on, A, '1'), Some(Key::SwitchKey(0x31)));
        assert_eq!(pressed(&on, A, ESCAPE, false), Some(Key::SwitchKey(VK_ESCAPE.0)));
        // Shift, for going back, is no key of its own.
        assert_eq!(pressed(&on, A, 0xffe1, false), None);
        // A letter with a key of its own, as on a German keyboard, where others have a semicolon.
        let own = |on: &On, text: &str| meaning(on, "keys.down", &json!({ "key": [A, 0x3b], "text": text }));
        assert_eq!((own(&on, "ö"), own(&on, ";"), own(&ALL, "ö")), (Some(Key::SwitchLetter('ö')), None, None));
        // The switcher is gone, and Alt still down.
        assert_eq!((press(&ALL, A, '1'), meaning(&ALL, "keys.let_go", &Value::Null)), (None, None));
        assert!(!takes(&On { alt_tab: false, ..ALL }, A, TAB));
    }
    #[test]
    fn ctrl_esc_opens_start() {
        assert_eq!(pressed(&ALL, C, ESCAPE, false), Some(Key::Win));
        assert_eq!(pressed(&ALL, C, ESCAPE, true), None, "holding the key does not repeat");
        // Ctrl+Shift+Esc stays with whoever has it, and handing Super back to GNOME leaves Ctrl+Esc alone.
        assert!(!takes(&ALL, C | S, ESCAPE) && !takes(&On { win: false, ..ALL }, C, ESCAPE));
    }
    #[test]
    fn our_own_programs_answer_their_keys() {
        let on = On { files: true, tasks: true, find: true, settings: 1, ..ALL };
        assert_eq!(press(&on, SUPER, 'e'), Some(Key::Files));
        assert_eq!(pressed(&on, C | S, ESCAPE, false), Some(Key::Tasks));
        assert_eq!((press(&on, A, ' '), press(&on, A | S, ' '), press(&on, A | C, ' ')), (Some(Key::Find), None, None));
        assert_eq!((press(&on, SUPER, 'i'), press(&on, SUPER | S, 'i')), (Some(Key::Settings), None));
        let shift = On { settings: 2, ..on };
        assert_eq!((press(&shift, SUPER, 'i'), press(&shift, SUPER | S, 'i')), (Some(Key::Native(VK_I.0, false)), Some(Key::Settings)));
        assert!(!takes(&on, SUPER, ' ' as u32), "GNOME changes the layout by itself");
        // Now they are ours, whoever else has them.
        for (held, sym) in [(SUPER, 'e' as u32), (C | S, ESCAPE), (A, ' ' as u32), (SUPER, 'i' as u32)] {
            assert!(takes(&on, held, sym) && !takes(&ALL, held, sym));
        }
    }
    #[test]
    fn ctrl_keeps_the_switcher_open() {
        assert_eq!((pressed(&ALL, A | C, TAB, false), pressed(&ALL, A | C | S, TAB, false)), (Some(Key::SwitchOpen(false)), Some(Key::SwitchOpen(true))));
        // Nothing is held for it until Alt is let go of.
        assert!(!wanted(&ALL)["hold"].as_array().unwrap().contains(&json!([A | C, TAB])));
        assert_eq!(pressed(&On { switching: true, ..ALL }, A | C, TAB, false), Some(Key::Switch(false)));
    }
    #[test]
    fn keys_of_the_users_own() {
        let chord = CTRL | ALT | (VK_F1.0 + 8);
        assert_eq!(chord_name(chord), "Ctrl+Alt+F9");
        assert_eq!(chord_name(WIN_KEY | SHIFT | b'K' as u16), "Super+Shift+K");
        assert_eq!([b'K' as u16, SHIFT | b'K' as u16, VK_F1.0, ALT | VK_SPACE.0].map(fits), [false, false, true, true]);
        let on = On { chords: [chord as u32, 0, 0, (WIN_KEY | b'D' as u16) as u32], ..ALL };
        assert!(takes(&on, C | A, 0xffc6) && takes(&on, SUPER, 'd' as u32));
        assert_eq!((pressed(&on, C | A, 0xffc6, false), press(&on, SUPER, 'd')), (Some(Key::Find), Some(Key::Native(VK_S.0, true))));
        assert_eq!(pressed(&on, C | A, 0xffc6, true), None, "holding the key does not repeat");
        // One that would keep a letter from being typed is not taken, whatever is written in the settings.
        assert!(!takes(&On { chords: [b'K' as u32; 4], ..ALL }, 0, 'k' as u32));
    }
    #[test]
    fn a_new_shortcut_is_heard_and_nothing_else() {
        let on = On { record: true, ..ALL };
        let down = |held: u32, sym: u32, again: bool| meaning(&on, "keys.down", &json!({ "key": [held, sym], "again": again, "text": "" }));
        assert_eq!((wanted(&on)["record"].clone(), wanted(&On { record: true, ..OFF })["on"].clone()), (json!(true), json!(true)));
        assert_eq!(down(SUPER | S, 'k' as u32, false), Some(Key::Chord(WIN_KEY | SHIFT | b'K' as u16)));
        assert_eq!(down(SUPER, 'v' as u32, false), Some(Key::Chord(WIN_KEY | VK_V.0)), "not what was copied");
        assert_eq!(down(0, ESCAPE, false), Some(Key::Chord(VK_ESCAPE.0)));
        assert_eq!((down(C, 0xffe3, false), down(C, 'k' as u32, true)), (None, None));
        for c in [CTRL | b'1' as u16, WIN_KEY | VK_DELETE.0, ALT | 0xbc] {
            let (held, sym) = of_chord(c as u32).unwrap();
            assert_eq!(to_chord(held, sym), Some(c));
        }
    }
    #[test]
    fn another_layout_is_told_if_somebody_shows_it() {
        assert_eq!(meaning(&ALL, "layout.changed", &Value::Null), None);
        assert_eq!(meaning(&On { layout_shown: true, ..OFF }, "layout.changed", &Value::Null), Some(Key::Layout));
    }
    #[test]
    fn everything_off_changes_nothing() {
        assert_eq!(wanted(&OFF), json!({ "on": false, "alone": false, "list": [], "hold": [], "spare": [], "record": false }));
        assert_eq!(meaning(&OFF, "keys.win", &Value::Null), None);
    }
    #[test]
    fn the_extension_takes_what_has_a_meaning() {
        for k in table(&ALL) {
            assert_eq!(meaning(&ALL, "keys.down", &json!({ "key": [k.0, k.1], "again": false })), Some(k.2));
        }
    }
}
