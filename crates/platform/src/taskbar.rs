//! The place of GNOME's top bar and of the dock, and always being able to bring them back.
//!
//! The extension puts them out of sight, and it puts everything back when the line to this program ends, however
//! that happens. So nothing is written down beforehand, and no other process has anything to repair.
use crate::util::{Monitor, RECT};
use crate::{bridge, util};
use serde_json::{json, Value};
use smooth_core::config::Edge;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::channel;
use std::time::Duration;

fn done(method: &str) -> bool {
    bridge::call(method, Value::Null).is_ok_and(|v| v == true)
}
/// Hide all windows, or bring back those that were hidden. The extension keeps track of them.
pub fn toggle_desktop() -> bool {
    done("bar.desktop")
}
/// Open the window that runs a command: GNOME's own, the one of Alt+F2. It takes the keyboard by itself.
pub fn run_dialog() -> bool {
    done("bar.run")
}

/// Wait until all that was asked so far is done, but not for longer than that. The extension does one thing after the
/// other, so an answer to anything means that the rest is behind it.
pub fn finish(time: Duration) -> bool {
    let (tx, rx) = channel();
    util::thread("taskbar", move || {
        let _ = tx.send(bridge::call("bar.hidden", Value::Null).is_ok());
    });
    rx.recv_timeout(time).unwrap_or(false)
}

static HIDDEN: AtomicBool = AtomicBool::new(false);

/// By this process. In any other there is nothing to give back.
pub fn hidden() -> bool {
    HIDDEN.load(SeqCst) && bridge::connected()
}
/// The extension also sees to what is shown again later, docks that are built anew included.
pub fn hide() {
    HIDDEN.store(true, SeqCst);
    bridge::tell("bar.hide", Value::Null);
}
/// Put everything back, without waiting for it longer than that. The extension does what is not done by then.
pub fn give_back(time: Duration) {
    restore();
    if !time.is_zero() {
        finish(time);
    }
}
/// Put everything back. Safe to call at any time, from any process: without a line it is back already.
pub fn restore() {
    HIDDEN.store(false, SeqCst);
    bridge::tell("bar.show", Value::Null);
}

/// The part of `m` along an edge, that many pixels deep.
pub fn strip_rect(m: &Monitor, edge: Edge, deep: i32) -> RECT {
    let (d, all) = (deep.max(0), RECT { left: m.x, top: m.y, right: m.x + m.w, bottom: m.y + m.h });
    match edge {
        Edge::Bottom => RECT { top: all.bottom - d, ..all },
        Edge::Top => RECT { bottom: all.top + d, ..all },
        Edge::Left => RECT { right: all.left + d, ..all },
        Edge::Right => RECT { left: all.right - d, ..all },
    }
}
/// The name of an edge on the line.
fn side(edge: Edge) -> &'static str {
    match edge {
        Edge::Bottom => "bottom",
        Edge::Top => "top",
        Edge::Left => "left",
        Edge::Right => "right",
    }
}

/// Reserves a strip along the screen edge, so maximised windows do not go under the bar.
pub struct Strip {
    hwnd: isize,
}
impl Strip {
    /// `hwnd` is the window it is for. Nobody but us can take the strip away, so there is nothing to be told about it.
    pub fn new(hwnd: isize) -> Strip {
        Strip { hwnd }
    }
    /// `gap`: how much is kept free at the other edges.
    pub fn set(&self, m: &Monitor, edge: Edge, deep: i32, gap: i32) {
        bridge::tell("bar.strip", json!({ "id": self.hwnd, "screen": m.id, "edge": side(edge), "deep": deep.max(0), "gap": gap.max(0) }));
    }
}
impl Drop for Strip {
    fn drop(&mut self) {
        bridge::tell("bar.forget", json!(self.hwnd));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_strip_lies_along_its_edge() {
        let m = crate::util::Monitor { id: 1, name: String::new(), x: -1920, y: 120, w: 1920, h: 1200, scale: 1.0, primary: false };
        for (edge, at) in [(Edge::Top, (-1920, 120, 0, 180)), (Edge::Bottom, (-1920, 1260, 0, 1320)), (Edge::Left, (-1920, 120, -1860, 1320)), (Edge::Right, (-60, 120, 0, 1320))] {
            let r = strip_rect(&m, edge, 60);
            assert_eq!((r.left, r.top, r.right, r.bottom), at, "{}", side(edge));
        }
        let none = strip_rect(&m, Edge::Top, -5);
        assert_eq!(none.top, none.bottom);
    }
    /// As in the guard, and in `--restore`.
    #[test]
    fn without_a_line_there_is_nothing_to_give_back() {
        hide();
        assert!(!hidden());
        give_back(Duration::from_millis(50));
        assert!(!finish(Duration::from_millis(50)) && !toggle_desktop() && !run_dialog());
    }
}
