//! The place of GNOME's top bar and of the dock, and always being able to bring them back.
//!
//! The extension puts them out of sight, and it puts everything back when the line to this program ends, however
//! that happens. So nothing is written down beforehand, and no other process has anything to repair.
use crate::util::{Monitor, RECT};
use crate::{bridge, util};
use serde_json::{json, Value};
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

/// The screen-edge rectangle a strip reserves on `m`.
pub fn strip_rect(m: &Monitor, top: bool, height: i32) -> RECT {
    let h = height.max(0);
    let (from, to) = if top { (m.y, m.y + h) } else { (m.y + m.h - h, m.y + m.h) };
    RECT { left: m.x, top: from, right: m.x + m.w, bottom: to }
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
    pub fn set(&self, m: &Monitor, top: bool, height: i32) {
        let r = strip_rect(m, top, height);
        bridge::tell("bar.strip", json!({ "id": self.hwnd, "screen": m.id, "top": top, "height": r.bottom - r.top }));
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
        let bottom = strip_rect(&m, false, 60);
        assert_eq!((bottom.left, bottom.top, bottom.right, bottom.bottom), (-1920, 1260, 0, 1320));
        let top = strip_rect(&m, true, 60);
        assert_eq!((top.left, top.top, top.right, top.bottom), (-1920, 120, 0, 180));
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
