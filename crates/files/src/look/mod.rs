//! The look into a file with the space bar, and the bigger picture beside the pointer.
//!
//! A card with the file, its name and what it is stands by the file it belongs to; pictures, texts and documents take as much
//! of the screen as they need. The keyboard stays with the files, so everything here is heard from their window. Nothing of
//! it is there while no card is open.
use crate::{Cmd, Host};
use smooth_fs::Entry;
use smooth_kit::gtk::{self, prelude::*};
use smooth_kit::{gdk, graphene, theme};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

mod canvas;
mod card;
mod code;
mod font;
mod full;
mod hover;
mod inside;
mod load;
mod open;
mod pages;
mod picture;
mod player;
mod pop;
mod text;

use open::Open;

thread_local! {
    /// How many cards are open.
    static SHOWN: Cell<usize> = const { Cell::new(0) };
}

/// What a card shows of a file: a picture, a text, a film.
trait Body {
    fn widget(&self) -> gtk::Widget;
    /// How large it wants to be where there is this much room.
    fn size(&self, most: (f64, f64)) -> (f64, f64);
    /// The same when it has the screen to itself.
    fn whole(&self, most: (f64, f64)) -> (f64, f64) {
        self.size(most)
    }
    /// It fills the card. Otherwise its name and what is known stand beside it.
    fn large(&self) -> bool {
        false
    }
    /// It is worth the whole screen.
    fn full(&self) -> bool {
        false
    }
    fn turns(&self) -> bool {
        false
    }
    /// Quarters to the right.
    fn turn(&self, _by: i32) {}
    /// Whether it took the key.
    fn key(&self, _k: gdk::Key) -> bool {
        false
    }
    /// Its controls.
    fn under(&self) -> Option<gtk::Widget> {
        None
    }
    /// Called when it wants another size than before.
    fn on_size(&self, _f: Box<dyn Fn()>) {}
    /// The card stands still.
    fn start(&self) {}
    /// It went into another frame.
    fn framed(&self) {}
    /// Nobody looks at it any more.
    fn stop(&self) {}
}
fn scroll_key(a: &gtk::Adjustment, k: gdk::Key) -> bool {
    let page = a.page_size() * 0.9;
    a.set_value(match k {
        gdk::Key::Page_Down | gdk::Key::KP_Page_Down => a.value() + page,
        gdk::Key::Page_Up | gdk::Key::KP_Page_Up => a.value() - page,
        gdk::Key::Home | gdk::Key::KP_Home => 0.0,
        gdk::Key::End | gdk::Key::KP_End => a.upper(),
        _ => return false,
    });
    true
}

type Moved = Box<dyn Fn(&Entry)>;
type Spot = Box<dyn Fn(&Entry) -> Option<graphene::Rect>>;

#[derive(Clone)]
pub struct QuickLook(Rc<Inner>);
struct Inner {
    host: Rc<dyn Host>,
    moved: RefCell<Vec<Moved>>,
    spot: RefCell<Option<Spot>>,
    now: RefCell<Option<Rc<Open>>>,
}
impl Inner {
    fn close(&self) {
        let now = self.now.take();
        if let Some(o) = now {
            o.leave();
        }
    }
    /// Enter, and the button.
    fn open_file(&self) {
        self.close();
        self.host.run(Cmd::Open);
    }
    fn moved(&self, e: &Entry) {
        self.moved.borrow().iter().for_each(|f| f(e));
    }
    fn spot(&self, e: &Entry) -> Option<graphene::Rect> {
        let (win, r) = (self.host.window(), self.spot.borrow().as_ref().and_then(|f| f(e))?);
        // What is scrolled away has no place: the system shows nothing that belongs to a point outside of the window.
        r.intersection(&graphene::Rect::new(0.0, 0.0, win.width() as f32, win.height() as f32)).filter(|r| r.width() >= 1.0 && r.height() >= 1.0)
    }
}
impl QuickLook {
    pub fn new(host: Rc<dyn Host>) -> QuickLook {
        style();
        open::thrifty();
        QuickLook(Rc::new(Inner { host, moved: RefCell::default(), spot: RefCell::default(), now: RefCell::default() }))
    }
    /// Shows `all[at]`, or the next one if it is open. The arrows go on to those beside it.
    ///
    /// Call it when the space bar goes down. What happens to the key from then on, letting go included, is seen to here. Call
    /// it again when something else is chosen while it is open.
    pub fn show(&self, all: Vec<Entry>, at: usize) {
        if at >= all.len() {
            return;
        }
        let now = self.0.now.borrow().clone();
        if let Some(o) = now {
            return o.change(all, at);
        }
        let o = Open::new(&self.0, self.0.host.window(), all, at);
        self.0.now.replace(Some(o.clone()));
        o.begin();
    }
    pub fn is_open(&self) -> bool {
        self.0.now.borrow().is_some()
    }
    pub fn close(&self) {
        self.0.close();
    }
    /// It went on to another file: the folder selects that one.
    pub fn on_move(&self, f: impl Fn(&Entry) + 'static) {
        self.0.moved.borrow_mut().push(Box::new(f));
    }
    /// Where a file is in the window, in the coordinates of the window: the card stands there and grows out of it. In a list
    /// that is the icon with the name. Without this the card stands in the middle of the window.
    pub fn place(&self, f: impl Fn(&Entry) -> Option<graphene::Rect> + 'static) {
        self.0.spot.replace(Some(Box::new(f)));
    }
}
/// A bigger picture beside the pointer while it rests on a file. `at` says which one is at a point of `on`.
pub fn hover(on: &impl IsA<gtk::Widget>, at: impl Fn(f64, f64) -> Option<Entry> + 'static) {
    hover::hover(on, at);
}

fn style() {
    theme::add_css(|p| {
        let (card, text, dim, edge) = (theme::css(p.card), theme::css(p.text), theme::css(p.dim), theme::css(p.text.alpha(0.12)));
        let (track, raised, list) = (theme::css(p.text.alpha(0.09)), theme::css(p.text.alpha(0.17)), theme::css(p.list));
        format!(
            "
popover.bare > contents {{ background: none; border: none; box-shadow: none; padding: 0; margin: 0; min-width: 0; min-height: 0; }}
.look {{ background: {card}; color: {text}; border-radius: 16px; box-shadow: 0 0 0 1px {edge}, 0 8px 22px rgba(0,0,0,0.32); font-size: 12px; }}
.look .name {{ font-size: 16px; }}
.look .times {{ font-size: 11px; }}
.look .own {{ border-radius: 8px; }}
.look .film {{ background: black; }}
.look .inside {{ background: {list}; border-radius: 8px; }}
.look .sheet {{ border-radius: 8px; }}
.smooth .look button {{ min-width: 24px; min-height: 24px; padding: 0; border-radius: 12px; font-size: 12px; background: transparent; color: {dim}; }}
.smooth .look button:hover {{ background: {track}; color: {text}; }}
.smooth .look button.pill {{ padding: 0 11px; background: {track}; color: {text}; }}
.smooth .look button.pill:hover {{ background: {raised}; }}
.floating {{ border-radius: 8px; box-shadow: 0 0 0 1px {edge}, 0 4px 14px rgba(0,0,0,0.32); background: {card}; }}
window.smooth.whole {{ background: black; color: white; border-radius: 0; }}
window.smooth.whole .look {{ background: rgba(30,30,32,0.88); color: white; border-radius: 16px; padding: 6px 10px; }}
window.smooth.whole .look button {{ color: white; }}
window.smooth.whole .look .dim {{ color: rgba(255,255,255,0.65); }}
"
        )
    });
}
