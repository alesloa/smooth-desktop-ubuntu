//! A menu and the button it hangs on. It needs a display, but opens no window; without one there is nothing to test.
use smooth_kit::gtk::{self, glib, prelude::*};
use smooth_kit::menu;
use std::sync::atomic::{AtomicUsize, Ordering};

static WRONG: AtomicUsize = AtomicUsize::new(0);

#[test]
fn a_menu_leaves_its_button_before_that_ends() {
    if gtk::init().is_err() {
        return;
    }
    glib::log_set_writer_func(|_, fields| {
        let text = fields.iter().find(|f| f.key() == "MESSAGE").and_then(|f| f.value_str()).unwrap_or_default().to_string();
        eprintln!("{text}");
        if text.contains("children left") || text.contains("assertion") {
            WRONG.fetch_add(1, Ordering::Relaxed);
        }
        glib::LogWriterOutput::Handled
    });
    let pair = || {
        let (b, pop) = (gtk::Button::with_label("…"), gtk::Popover::new());
        pop.set_parent(&b);
        menu::until_closed(&pop, &b);
        (b.downgrade(), b, pop)
    };
    let rest = || while glib::MainContext::default().iteration(false) {};
    // What is chosen takes the button away at once, as a page does that is built anew.
    let (gone, b, pop) = pair();
    pop.emit_by_name::<()>("closed", &[]);
    drop(b);
    assert!(gone.upgrade().is_some() && pop.parent().is_some(), "the row that was chosen is still at work");
    rest();
    assert!(gone.upgrade().is_none() && pop.parent().is_none());
    // The button goes while its menu is open, as when the window closes.
    let (gone, b, pop) = pair();
    drop(b);
    assert!(gone.upgrade().is_none() && pop.parent().is_none());
    pop.emit_by_name::<()>("closed", &[]);
    rest();
    // And a button that stays loses only the menu.
    let (_, b, pop) = pair();
    pop.emit_by_name::<()>("closed", &[]);
    rest();
    assert!(pop.parent().is_none() && b.first_child().is_some_and(|c| c.next_sibling().is_none()));
    assert_eq!(WRONG.load(Ordering::Relaxed), 0);
}
