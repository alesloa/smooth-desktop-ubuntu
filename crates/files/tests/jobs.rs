//! By hand, on a screen that nobody uses: a window comes.
use files::jobs::{self, Say};
use smooth_fs::ops::{self, Event, Outcome, Progress, Work};
use smooth_kit::gtk::{self, prelude::*};
use smooth_kit::{async_channel, glib};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

#[test]
#[ignore]
fn escape_stops_a_job_that_can_be_seen() {
    std::env::set_var("SMOOTH_HOME", std::env::temp_dir().join(format!("smooth-jobs-{}", std::process::id())));
    gtk::init().unwrap();
    smooth_kit::start();
    let app = gtk::Application::new(None::<&str>, Default::default());
    app.register(gtk::gio::Cancellable::NONE).unwrap();
    let win = gtk::Window::new();
    let wait = |ms| {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            glib::MainContext::default().iteration(false);
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    assert!(!jobs::stop_shown(&win), "nothing is done");
    let (tx, rx) = async_channel::unbounded();
    let said = Rc::new(RefCell::new(vec![]));
    let s = said.clone();
    jobs::show(&app, rx, move |what| s.borrow_mut().push(what));
    tx.try_send(Event::Progress(Progress::default())).unwrap();
    wait(50);
    assert!(!jobs::stop_shown(&win), "nobody was told of it yet");
    wait(1000);
    assert!(jobs::stop_shown(&win));
    wait(50);
    assert_eq!(*said.borrow(), [Say::Stop]);
    tx.try_send(Event::Done(Outcome::default())).unwrap();
    wait(400);
    assert!(!jobs::stop_shown(&win), "it is over");

    // What is deleted for good stops at once, also before it can be seen.
    assert!(!jobs::stop_deletes(), "a copy is none of its business");
    jobs::start(&app);
    let dir = std::env::temp_dir().join(format!("smooth-jobs-gone-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    (0..20_000).for_each(|i| drop(std::fs::File::create(dir.join(i.to_string())).unwrap()));
    let (d, done) = (dir.clone(), Rc::new(RefCell::new(None)));
    let end = done.clone();
    smooth_kit::task::spawn(async move { _ = end.replace(Some(ops::run(Work::Delete(vec![d])).await)) });
    while done.borrow().is_none() && !jobs::stop_deletes() {
        wait(1);
    }
    wait(600);
    let left = std::fs::read_dir(&dir).map_or(0, |d| d.count());
    let _ = std::fs::remove_dir_all(&dir);
    assert!(left > 0 && done.borrow().as_ref().is_some_and(|o| o.stopped), "{left} are left");
    assert!(!jobs::stop_deletes(), "it is over");
}
