//! What changes in a place, gathered.
use crate::Location;
use smooth_kit::gio::{self, prelude::*};
use smooth_kit::glib;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// These are new, different or gone: read them again.
    Touched(Vec<PathBuf>),
    /// So much has changed that the place is best read again.
    All,
    /// The place itself is no longer there.
    Gone,
}
/// Listens for as long as it is kept.
pub struct Watch(#[allow(dead_code)] Box<dyn std::any::Any>);

/// One change is told after this, so that what belongs together comes together,
const SOON: Duration = Duration::from_millis(50);
/// and while there are more and more of them, this often.
const OFTEN: Duration = Duration::from_millis(400);
const MANY: usize = 300;

struct Gather {
    paths: RefCell<std::collections::HashSet<PathBuf>>,
    all: Cell<bool>,
    gone: Cell<bool>,
    last: Cell<Option<Instant>>,
    timer: RefCell<Option<glib::SourceId>>,
    tell: Box<dyn Fn(Change)>,
}
impl Gather {
    fn soon(self: &Rc<Self>) {
        if self.timer.borrow().is_some() {
            return;
        }
        let wait = self.last.get().map_or(SOON, |t| OFTEN.saturating_sub(t.elapsed()).max(SOON));
        let me = Rc::downgrade(self);
        *self.timer.borrow_mut() = Some(glib::timeout_add_local_once(wait, move || {
            let Some(me) = me.upgrade() else { return };
            me.timer.borrow_mut().take();
            me.last.set(Some(Instant::now()));
            let paths = me.paths.take();
            let all = me.all.take() || paths.len() > MANY;
            match () {
                _ if me.gone.get() => (me.tell)(Change::Gone),
                _ if all => (me.tell)(Change::All),
                _ if !paths.is_empty() => (me.tell)(Change::Touched(paths.into_iter().collect())),
                _ => {}
            }
        }));
    }
    fn touch(&self, p: Option<PathBuf>) {
        if let Some(p) = p.filter(|_| self.paths.borrow().len() <= MANY) {
            self.paths.borrow_mut().insert(p);
        }
    }
}
impl Drop for Gather {
    fn drop(&mut self) {
        if let Some(t) = self.timer.take() {
            t.remove();
        }
    }
}
struct Ears(Vec<gio::FileMonitor>, #[allow(dead_code)] Rc<Gather>);
impl Drop for Ears {
    fn drop(&mut self) {
        self.0.iter().for_each(|m| _ = m.cancel());
    }
}

/// Tells what changes in a place, at most a few times in a second. Main thread.
pub fn watch(at: &Location, change: impl Fn(Change) + 'static) -> Option<Watch> {
    use gio::FileMonitorEvent as E;
    let g = Rc::new(Gather { paths: RefCell::default(), all: Cell::new(false), gone: Cell::new(false), last: Cell::new(None), timer: RefCell::default(), tell: Box::new(change) });
    let flags = gio::FileMonitorFlags::WATCH_MOVES;
    let monitors: Vec<gio::FileMonitor> = match at {
        Location::Folder(dir) => {
            let m = gio::File::for_path(dir).monitor_directory(flags, gio::Cancellable::NONE).ok()?;
            let (weak, dir) = (Rc::downgrade(&g), dir.clone());
            m.connect_changed(move |_, file, other, event| {
                let Some(g) = weak.upgrade() else { return };
                let (path, other) = (file.path(), other.and_then(|o| o.path()));
                match event {
                    E::Unmounted => g.gone.set(true),
                    E::PreUnmount => return,
                    _ if path.as_deref() == Some(&dir) => match event {
                        E::Deleted | E::MovedOut | E::Renamed | E::Moved => g.gone.set(true),
                        // Its own date or rights: nothing in the list.
                        _ => return,
                    },
                    _ => {
                        let hides = |p: &Option<PathBuf>| p.as_deref().and_then(Path::file_name).is_some_and(|n| n == ".hidden");
                        if hides(&path) || hides(&other) {
                            g.all.set(true);
                        }
                        g.touch(path);
                        g.touch(other.filter(|p| p.parent() == Some(&dir)));
                    }
                }
                g.soon();
            });
            vec![m]
        }
        // Files that stand for the whole place.
        Location::Trash | Location::Recent | Location::Archive { .. } => {
            let files = match at {
                Location::Trash => crate::trash::near(),
                Location::Archive { file, .. } => vec![file.clone()],
                _ => vec![super::recent_file()],
            };
            let (archive, folders) = (matches!(at, Location::Archive { .. }), *at == Location::Trash);
            let listen = |p: PathBuf| {
                let f = gio::File::for_path(p);
                let m = if folders { f.monitor_directory(flags, gio::Cancellable::NONE) } else { f.monitor_file(flags, gio::Cancellable::NONE) }.ok()?;
                let weak = Rc::downgrade(&g);
                m.connect_changed(move |_, _, _, event| {
                    let Some(g) = weak.upgrade() else { return };
                    if matches!(event, E::AttributeChanged | E::PreUnmount) {
                        return;
                    }
                    // Programs write a new file and put it in the place of the old one.
                    g.gone.set(archive && matches!(event, E::Deleted | E::MovedOut | E::Unmounted));
                    g.all.set(true);
                    g.soon();
                });
                Some(m)
            };
            files.into_iter().filter_map(listen).collect()
        }
        Location::Uri(uri) => {
            let m = gio::File::for_uri(uri).monitor_directory(flags, gio::Cancellable::NONE).ok()?;
            let weak = Rc::downgrade(&g);
            m.connect_changed(move |_, _, _, _| {
                if let Some(g) = weak.upgrade() {
                    g.all.set(true);
                    g.soon();
                }
            });
            vec![m]
        }
        Location::Home | Location::Computer | Location::Search(_) => return None,
    };
    Some(Watch(Box::new(Ears(monitors, g))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entry::main_loop;

    #[test]
    fn changes_come_together() {
        let d = crate::entry::scratch("watch");
        std::fs::write(d.join("a"), "1").unwrap();
        main_loop(|wait| {
            let heard = Rc::new(RefCell::new(Vec::<Change>::new()));
            let h = heard.clone();
            let w = watch(&Location::Folder(d.clone()), move |c| h.borrow_mut().push(c)).unwrap();
            let touched = |n: &str| heard.borrow().iter().any(|c| matches!(c, Change::Touched(p) if p.contains(&d.join(n))));
            std::fs::write(d.join("b"), "1").unwrap();
            assert!(wait(&|| touched("b")), "{heard:?}");
            heard.borrow_mut().clear();
            std::fs::rename(d.join("a"), d.join("c")).unwrap();
            assert!(wait(&|| touched("a") && touched("c")), "{heard:?}");
            heard.borrow_mut().clear();
            for i in 0..1000 {
                std::fs::write(d.join(format!("n{i}")), "").unwrap();
            }
            assert!(wait(&|| heard.borrow().contains(&Change::All)), "{heard:?}");
            assert!(heard.borrow().len() < 4, "{}", heard.borrow().len());
            std::fs::write(d.join(".hidden"), "b").unwrap();
            heard.borrow_mut().clear();
            assert!(wait(&|| heard.borrow().contains(&Change::All)));
            std::fs::remove_dir_all(&d).unwrap();
            assert!(wait(&|| heard.borrow().contains(&Change::Gone)), "{heard:?}");
            drop(w);
        });
    }
}
