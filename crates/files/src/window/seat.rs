//! What a part of the window knows of it: the `Host` of one side, or of one tab. A tab can move to another side or window,
//! and its parts follow with it.
use super::half::{Half, Tab};
use super::Win;
use crate::{Cmd, Host, How};
use smooth_fs::{Entry, Location};
use smooth_kit::gtk::{self, prelude::*};
use std::cell::RefCell;
use std::rc::{Rc, Weak};

#[derive(Default)]
pub struct Seat {
    win: RefCell<Weak<Win>>,
    half: RefCell<Weak<Half>>,
    tab: RefCell<Weak<Tab>>,
}
impl Seat {
    pub fn at(&self, win: &Weak<Win>, half: &Weak<Half>) {
        self.win.replace(win.clone());
        self.half.replace(half.clone());
    }
    pub fn of(&self, tab: &Rc<Tab>) {
        self.tab.replace(Rc::downgrade(tab));
    }
    pub fn find(&self) -> Option<(Rc<Win>, Rc<Half>, Rc<Tab>)> {
        let win = self.win.borrow().upgrade()?;
        let half = self.half.borrow().upgrade().or_else(|| win.half())?;
        let tab = self.tab.borrow().upgrade().or_else(|| half.tab())?;
        Some((win, half, tab))
    }
}
impl Host for Seat {
    fn window(&self) -> gtk::Window {
        self.win.borrow().upgrade().map_or_else(gtk::Window::new, |w| w.kit.win.clone().upcast())
    }
    fn location(&self) -> Location {
        self.find().map_or(Location::Home, |(.., t)| t.place())
    }
    fn selection(&self) -> Vec<Entry> {
        self.find().and_then(|(.., t)| t.files().map(|v| v.selection())).unwrap_or_default()
    }
    fn go(&self, to: Location, how: How) {
        if let Some((w, h, t)) = self.find() {
            w.go(&h, &t, to, how, vec![])
        }
    }
    fn run(&self, cmd: Cmd) {
        if let Some((w, h, t)) = self.find() {
            super::acts::run(&w, &h, &t, cmd)
        }
    }
    fn toast(&self, text: &str) {
        if let Some(w) = self.win.borrow().upgrade() {
            w.toast(text)
        }
    }
}
