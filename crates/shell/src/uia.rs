//! What screen readers and other tools see: every screen is a small tree of groups with buttons,
//! switches, sliders and fields in them.
//!
//! The answers come from a copy of what is shown, made after every repaint, so a question never
//! has to wait for the program or look into it halfway through a change. `platform/access.rs` gives them.
use crate::app::App;
use crate::overlay::Slot;
use crate::state::{Act, Field, What};
use crate::surface::Place;
use crate::ui::Role;
use crate::win::{self, Ev};
use smooth_core::config::Island;
use smooth_core::{rect, Rect};
use smooth_platform::access::{self, Kind, Node, Window};
use smooth_platform::util::{self, Monitor};
use std::cell::{Cell, RefCell};
use std::sync::{Arc, Once};

pub use smooth_platform::access::Ask;

thread_local! {
    /// What was chosen in a list last time, so that a change is said once.
    static CHOSEN: RefCell<String> = RefCell::default();
    /// The window that has the keyboard; 0 if it is none of ours.
    static KEYS: Cell<isize> = const { Cell::new(0) };
    /// The largest scale of all screens, and the screens in use when it was looked up.
    static LARGEST: RefCell<(Vec<Monitor>, f32)> = RefCell::default();
}

// Numbers for places: the surface, whether it is the scrolled part, and which one in it.
const GROUP: usize = 0x7ffff;
fn surface_no(s: Slot) -> usize {
    match s {
        Slot::Menu => 1,
        Slot::Sheet => 2,
        Slot::Pop => 3,
        Slot::Bar(i) => 4 + Island::ALL.iter().position(|x| *x == i).unwrap_or(0),
    }
}
fn encode(s: Slot, p: Place) -> usize {
    let (body, n) = match p {
        Place::Chrome(n) => (0, n),
        Place::Body(n) => (1, n),
    };
    surface_no(s) << 20 | body << 19 | (n & 0x3ffff)
}
pub fn decode(id: usize) -> Option<(Slot, Place)> {
    let slot = match id >> 20 {
        1 => Slot::Menu,
        2 => Slot::Sheet,
        3 => Slot::Pop,
        n => Slot::Bar(*Island::ALL.get(n.checked_sub(4)?)?),
    };
    let n = id & 0x3ffff;
    Some((slot, if id >> 19 & 1 == 1 { Place::Body(n) } else { Place::Chrome(n) }))
}

/// A box in pixels of a screen as everybody else on the desktop counts it; `extension/space.js` does the opposite.
fn on_desktop(r: Rect, m: &Monitor, largest: f32) -> Rect {
    let (x, y) = (m.x as f32 / largest, m.y as f32 / largest);
    rect(x + r.x / m.scale, y + r.y / m.scale, r.w / m.scale, r.h / m.scale)
}
fn largest(a: &App) -> f32 {
    let now = || a.screens.iter().map(|s| &s.m);
    if let Some(k) = LARGEST.with_borrow(|(of, k)| now().eq(of).then_some(*k)) {
        return k;
    }
    // There may be screens without a bar, and they count too.
    let all = util::monitors();
    let k = all.iter().chain(now()).fold(1.0, |k: f32, m| k.max(m.scale));
    LARGEST.set((now().cloned().collect(), k));
    k
}

/// Copy what is shown now.
pub fn publish(a: &App) {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| access::start(Arc::new(|(win, id, what)| win::push(Ev::Ask(win, id, what)))));
    let (largest, keys) = (largest(a), KEYS.get());
    let all = a.screens.iter().map(|s| {
        let mut out = Window { id: s.input, active: s.input == keys, ..Default::default() };
        let slots = [Slot::Menu, Slot::Sheet, Slot::Pop].into_iter().chain(s.bar.iter().map(|b| Slot::Bar(b.0)));
        for slot in slots {
            let Some(f) = s.surface(slot).filter(|_| !matches!(slot, Slot::Bar(i) if !s.side.shows(i))) else { continue };
            let group = surface_no(slot) << 20 | GROUP;
            let place = |r: Rect| on_desktop(crate::surface::px(r, s.scale), &s.m, largest);
            out.nodes.push(Node {
                id: group,
                parent: 0,
                name: crate::views::title(&a.st, &f.what),
                kind: Kind::Group,
                r: place(f.rect),
                value: 0.0,
                text: String::new(),
                caret: 0,
                anchor: 0,
                secret: false,
                hidden: false,
            });
            for p in f.page.order() {
                let (Some(spot), Some(r)) = (f.page.spot(p), f.page.place(p)) else { continue };
                let field = match spot.act {
                    Act::Field(x) => Some(x),
                    _ => None,
                };
                let id = encode(slot, p);
                if field.is_some() && field == a.st.field {
                    out.focus = id;
                }
                let secret = field == Some(Field::WifiPassword);
                let draft = field.filter(|_| !secret).and_then(|x| a.st.drafts.get(&x)).cloned().unwrap_or_default();
                out.nodes.push(Node {
                    id,
                    parent: group,
                    name: if spot.detail.is_empty() { spot.label.clone() } else { format!("{}, {}", spot.label, spot.detail) },
                    kind: match spot.role {
                        Role::Button => Kind::Button,
                        Role::Toggle(on) => Kind::Toggle(on),
                        Role::Radio(on) => Kind::Radio(on),
                        Role::Slider => Kind::Slider,
                        Role::Field => Kind::Field,
                    },
                    r: place(r.offset(f.rect.x, f.rect.y)),
                    value: spot.value,
                    text: draft.text,
                    caret: draft.caret,
                    anchor: draft.anchor,
                    secret,
                    hidden: matches!(p, Place::Body(_)) && !f.page.in_view(r),
                });
            }
        }
        if let Some((_, slot, p)) = a.focus.filter(|f| f.0 == s.input) {
            out.focus = encode(slot, p);
        }
        // Without the keyboard nothing in the window has it either.
        out.focus = if out.active { out.focus } else { 0 };
        out
    });
    access::show(all.collect());
    // The keyboard stays in the field while the arrows move through a list: say what is chosen.
    let chosen = match a.panel() {
        Some(What::Start | What::Find) => a.st.results.get(a.st.selected).map(|h| format!("{}, {}", h.title, h.kind)),
        Some(What::Clips) => a.st.clips.get(a.st.selected).and_then(|id| a.st.stash.get(*id)).map(crate::views::clips::title),
        Some(What::Switcher) => a.st.switch.get(a.st.selected).and_then(|h| a.st.wins.iter().find(|w| w.hwnd == *h)).map(|w| w.title.clone()),
        _ => None,
    };
    let chosen = chosen.unwrap_or_default();
    if CHOSEN.with_borrow(|c| *c != chosen) {
        announce(a, &chosen);
        CHOSEN.set(chosen);
    }
}
/// Say something that has no place of its own, such as a notification.
pub fn announce(a: &App, text: &str) {
    if text.is_empty() || !access::listening() {
        return;
    }
    if let Some(s) = a.screens.iter().find(|s| s.m.id == a.st.monitor) {
        access::announce(s.input, text);
    }
}
/// The keyboard is somewhere else now.
pub fn focused(a: &App) {
    if a.focus.is_some() && access::listening() {
        publish(a);
    }
}
/// The keyboard came to a window or left it. Nothing is repainted for that, so it has to be said.
pub fn active(a: &App, win: isize, on: bool) {
    if on || KEYS.get() == win {
        KEYS.set(if on { win } else { 0 });
        publish(a);
    }
}
/// The window is about to go.
pub fn forget(win: isize) {
    access::forget(win);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numbers_lead_back_to_places() {
        let slots = [Slot::Menu, Slot::Sheet, Slot::Pop].into_iter().chain(Island::ALL.iter().map(|i| Slot::Bar(*i)));
        for s in slots {
            for p in [Place::Chrome(0), Place::Chrome(7), Place::Body(0), Place::Body(900)] {
                assert_eq!(decode(encode(s, p)), Some((s, p)));
            }
        }
        assert_eq!(decode(0), None);
    }
    #[test]
    fn boxes_are_where_gnome_has_them() {
        // Two screens as `extension/space.js` numbers them: 1920 wide at 100 %, then one at 200 %.
        let m = |x: i32, scale: f32| Monitor { id: 1, name: String::new(), x, y: 0, w: 1920, h: 1080, scale, primary: false };
        assert_eq!(on_desktop(rect(10.0, 20.0, 30.0, 40.0), &m(0, 1.0), 2.0), rect(10.0, 20.0, 30.0, 40.0));
        assert_eq!(on_desktop(rect(10.0, 20.0, 30.0, 40.0), &m(3840, 2.0), 2.0), rect(1925.0, 10.0, 15.0, 20.0));
    }
}
