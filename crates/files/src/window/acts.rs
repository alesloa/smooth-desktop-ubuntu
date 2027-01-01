//! Does what the user wants: every `Cmd` ends here.
use super::half::{Half, Tab};
use super::{names, Win};
use crate::{packed, Cmd, Host, How};
use smooth_fs::ops::{self, Outcome, Work};
use smooth_fs::prefs::{self, Look, View};
use smooth_fs::{archive, clip, drives, open, places, undo, Entry, Location};
use smooth_kit::dialog::ask_text;
use smooth_kit::gtk::{self, gdk, gio, prelude::*};
use smooth_kit::{glib, task};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

pub fn run(w: &Rc<Win>, h: &Rc<Half>, t: &Rc<Tab>, cmd: Cmd) {
    let host: Rc<dyn Host> = t.seat.clone();
    let parent: gtk::Window = w.kit.win.clone().upcast();
    let at = t.place();
    let dir = at.folder().map(Path::to_path_buf);
    let chosen = t.files().map(|v| v.selection()).unwrap_or_default();
    let paths = || chosen.iter().map(|e| e.path.clone()).collect::<Vec<_>>();
    let on = On { w: w.clone(), h: h.clone(), t: t.clone() };
    let in_archive = matches!(at, Location::Archive { .. });
    // What is in an archive can be looked at and taken out, no more.
    if in_archive && matches!(cmd, Cmd::Cut | Cmd::Trash | Cmd::DeleteForever | Cmd::Rename | Cmd::Duplicate | Cmd::LinkHere | Cmd::FolderWithSelection | Cmd::Pack { .. }) {
        return;
    }
    match cmd {
        Cmd::Open => on.open(chosen),
        Cmd::OpenIn(how) => {
            for e in chosen {
                if let Some(to) = inner(&e) {
                    w.go(h, t, to, how, vec![]);
                }
            }
        }
        Cmd::OpenWith(Some(app)) => {
            if let Err(e) = open::open_with(&app, &chosen) {
                w.toast(&e)
            }
        }
        Cmd::OpenWith(None) => crate::chooser::open(&parent, chosen),
        Cmd::ShowInFolder => {
            if let Some(p) = chosen.first().and_then(|e| e.path.parent()) {
                w.go(h, t, Location::Folder(p.into()), How::Here, paths());
            }
        }

        Cmd::Copy if in_archive => on.spawn(|on| async move {
            if let Some(paths) = on.unpack(&at, &chosen).await {
                clip::set(&clip::Clip { paths, cut: false });
            }
        }),
        Cmd::Cut | Cmd::Copy => {
            if !chosen.is_empty() {
                clip::set(&clip::Clip { paths: paths(), cut: cmd == Cmd::Cut });
            }
        }
        Cmd::CopyPath => {
            let all = if chosen.is_empty() { vec![at.address()] } else { paths().iter().map(|p| p.to_string_lossy().into_owned()).collect() };
            parent.clipboard().set_text(&all.join("\n"));
        }
        Cmd::Paste => {
            if let Some(to) = dir {
                on.paste(to)
            }
        }
        Cmd::PasteInto(to) => on.paste(to),
        Cmd::PasteLinks => on.spawn(|on| async move {
            if let Some((to, c)) = dir.zip(clip::get().await) {
                on.work(Work::Link { from: c.paths, to }).await;
            }
        }),
        Cmd::Put { from, to, cut } => on.job(if cut { Work::Move { from, to } } else { Work::Copy { from, to } }),
        Cmd::LinkTo { from, to } => on.job(Work::Link { from, to }),
        Cmd::TakeOut { file, inside, to } => on.job(Work::Extract { file, inside, to }),
        Cmd::Trash | Cmd::DeleteForever if chosen.is_empty() => {}
        Cmd::Trash | Cmd::DeleteForever => {
            let forever = cmd == Cmd::DeleteForever || at == Location::Trash;
            let from = paths();
            on.spawn(move |on| async move {
                if crate::jobs::may_delete(&parent, &chosen, forever).await {
                    on.work(if forever { Work::Delete(from) } else { Work::Trash(from) }).await;
                }
            });
        }
        Cmd::Restore => on.job(Work::Restore(chosen)),
        Cmd::RestoreAll => on.spawn(move |on| async move {
            let shown = on.t.files().and_then(|v| filtered(&v.filter_text(), || v.entries()));
            let all = match shown {
                Some(all) => all,
                None => task::background(|| smooth_fs::trash::list(&Default::default())).await.unwrap_or_default(),
            };
            if !all.is_empty() {
                on.work(Work::Restore(all)).await;
            }
        }),
        Cmd::EmptyTrash => on.spawn(move |on| async move {
            let all = task::background(|| smooth_fs::trash::list(&Default::default())).await.unwrap_or_default();
            if !all.is_empty() && crate::jobs::may_empty(&parent, all.len()).await {
                on.work(Work::EmptyTrash).await;
            }
        }),
        Cmd::Duplicate => {
            if let Some(to) = dir.filter(|_| !chosen.is_empty()) {
                on.job(Work::Copy { from: paths(), to })
            }
        }
        Cmd::LinkHere => {
            if let Some(to) = dir.filter(|_| !chosen.is_empty()) {
                on.job(Work::Link { from: paths(), to })
            }
        }
        Cmd::Rename => match (&chosen[..], t.files()) {
            ([_], Some(v)) => v.rename(),
            ([_, _, ..], _) => crate::rename::open_then(&parent, chosen, move |done| on.show(done.clone())),
            _ => {}
        },
        Cmd::RenameTo(from, name) => {
            let to = from.with_file_name(&name);
            if to != from && !name.is_empty() {
                on.job(Work::Rename(vec![(from, to)]));
            }
        }
        Cmd::NewFolder => {
            if let Some(at) = dir {
                on.make(Work::NewFolder { at, name: names::new_folder().into() })
            }
        }
        Cmd::NewFile(template) => {
            if let Some(at) = dir {
                let name = template.as_ref().and_then(|p| p.file_name()).map_or_else(|| names::text_file().into(), |n| n.to_string_lossy().into_owned());
                on.make(Work::NewFile { at, name, template })
            }
        }
        Cmd::NewLink => {
            if let Some(at) = dir {
                on.spawn(move |on| async move {
                    if let Some(done) = crate::newlink::link(&parent, at).await {
                        on.show(done)
                    }
                })
            }
        }
        Cmd::NewType => on.spawn(move |on| async move {
            if let Some(done) = crate::newlink::kind(&parent).await {
                on.show(done)
            }
        }),
        Cmd::FolderWithSelection => {
            let from = paths();
            let Some(at) = dir.filter(|_| !from.is_empty()) else { return };
            on.spawn(move |on| async move {
                let made = ops::run(Work::NewFolder { at, name: names::new_folder().into() }).await;
                let Some(to) = made.made.first().cloned() else { return on.tell(&made) };
                on.tell(&ops::run(Work::Move { from, to: to.clone() }).await);
                on.name(to).await;
            });
        }
        Cmd::Extract { here } => on.extract(&at, chosen, here),
        Cmd::Pack { ending, password } => {
            let from = paths();
            let Some((first, to)) = from.first().cloned().zip(dir) else { return };
            on.spawn(move |on| async move {
                let secret = if password {
                    let Some(p) = ask_text(&parent, names::password(), "", names::ok(), true).await else { return };
                    Some(p)
                } else {
                    None
                };
                // One gives its own name, several that of their folder.
                let name = match from.len() {
                    1 => stem(&first, first.is_dir()),
                    _ => stem(&to, true),
                };
                let to = to.join(ops::free_name(&to, &format!("{name}.{}", ending.trim_start_matches('.'))));
                on.work(Work::Pack { from, to, password: secret }).await;
            });
        }
        Cmd::Undo | Cmd::Redo => {
            let back = cmd == Cmd::Undo;
            on.spawn(move |on| async move {
                let done = if back { undo::undo().await } else { undo::redo().await };
                on.show(done);
            });
        }

        Cmd::SelectAll => _ = t.files().map(|v| v.select_all()),
        Cmd::SelectNone => _ = t.files().map(|v| v.select_none()),
        Cmd::SelectOther => _ = t.files().map(|v| v.select_other()),
        Cmd::Properties => on.spawn(move |_| async move {
            let all = match dir.filter(|_| chosen.is_empty()) {
                Some(d) => task::background(move || Entry::read(&d).into_iter().collect()).await.unwrap_or_default(),
                None => chosen,
            };
            if !all.is_empty() {
                crate::props::open(&parent, all);
            }
        }),
        Cmd::Checksum => {
            if let Some(e) = chosen.into_iter().find(|e| !e.folder) {
                crate::sums::open(&parent, e)
            }
        }
        Cmd::QuickLook => {
            let look = w.look();
            if look.is_open() {
                return look.close();
            }
            let (Some(v), Some(first)) = (t.files(), chosen.first()) else { return };
            let all = if chosen.len() > 1 { chosen.clone() } else { v.entries() };
            let i = all.iter().position(|e| e.path == first.path).unwrap_or(0);
            look.show(all, i);
        }
        Cmd::Sizes => _ = t.files().map(|v| v.measure()),
        Cmd::RunInTerminal => {
            if let Some(Err(e)) = chosen.first().filter(|e| open::can_run(e)).map(open::run_in_terminal) {
                w.toast(&e)
            }
        }
        Cmd::Terminal | Cmd::TerminalAsAdmin => {
            let start = if cmd == Cmd::Terminal { open::terminal } else { open::terminal_as_admin };
            let to = match &chosen[..] {
                [e] if e.folder && !in_archive => Some(e.path.clone()),
                _ => dir.or_else(|| chosen.first().and_then(|e| e.path.parent().map(Into::into))),
            };
            if let Some(Err(e)) = to.map(|p| start(&p)) {
                w.toast(&e)
            }
        }
        Cmd::AsAdmin => on.as_admin(chosen, dir),
        Cmd::Pin(p) => places::pin(&p, None),
        Cmd::Unpin(p) => places::unpin(&p),
        Cmd::Wallpaper => {
            if let Some(e) = chosen.first() {
                wallpaper(&e.path)
            }
        }
        Cmd::Mount(id) => on.spawn(move |on| async move {
            match drives::mount(&id, Some(&parent)).await {
                Ok(p) => on.w.go(&on.h, &on.t, Location::Folder(p), How::Here, vec![]),
                Err(e) if e.is_empty() => {}
                Err(e) => on.w.toast(&e),
            }
        }),
        Cmd::Eject(id) => on.spawn(move |on| async move {
            if let Some(root) = drives::all().iter().find(|d| d.id == id).and_then(|d| d.root.clone()) {
                leave(&root);
            }
            match drives::eject(&id, Some(&parent)).await {
                Err(e) if !e.is_empty() => on.w.toast(&e),
                _ => {}
            }
        }),

        Cmd::View(v) => w.view_as(t, v, None),
        Cmd::Look(l) => w.set_look(t, l),
        Cmd::ToggleView => {
            if let Some(v) = t.files() {
                w.view_as(t, if v.look().view == View::Icons { View::Details } else { View::Icons }, None)
            }
        }
        Cmd::Zoom(by) => {
            if let Some(v) = t.files() {
                if by != 0 {
                    v.zoom(by);
                    return w.each(|h| h.update());
                }
                w.set_look(t, Look { zoom: Look::default().zoom, ..v.look() })
            }
        }
        Cmd::Sort(by, down) => {
            if let Some(v) = t.files() {
                let mut l = v.look();
                (l.order.by, l.order.down) = (by, down);
                w.set_look(t, l);
            }
        }
        Cmd::Group(by) => {
            if let Some(v) = t.files() {
                let mut l = v.look();
                l.group = by;
                w.set_look(t, l);
            }
        }
        Cmd::Hidden => prefs::change(|s| s.hidden = !s.hidden),
        Cmd::SidePane => prefs::change(|s| s.side_pane = !s.side_pane),
        Cmd::DetailsPane => prefs::change(|s| s.details_pane = !s.details_pane),
        Cmd::Split => w.split(h),
        Cmd::OtherSide => {
            if let Some(o) = w.other(h) {
                w.to_front(&o);
                o.focus();
            }
        }

        Cmd::Back => w.step(h, t, -1),
        Cmd::Forward => w.step(h, t, 1),
        Cmd::Up => {
            if t.under.borrow().is_some() {
                w.step(h, t, -1);
            } else if let Some(p) = at.parent() {
                w.go(h, t, p, How::Here, vec![]);
            }
        }
        Cmd::Reload => match t.files() {
            Some(v) => v.reload(),
            None => h.show(t, &at, vec![]),
        },
        Cmd::Address => h.address.edit(None),
        Cmd::AddressWith(c) => h.address.edit(Some(c)),
        Cmd::HomeFolder => w.go(h, t, Location::Folder(glib::home_dir()), How::Here, vec![]),
        // There the names are all there is to search.
        Cmd::Search if at == Location::Trash => h.address.filter(),
        Cmd::Search => h.address.search(),
        Cmd::Filter => h.address.filter(),
        Cmd::NewTab => w.new_tab(h),
        Cmd::NewWindow => w.go(h, t, at, How::Window, vec![]),
        Cmd::CloseTab => w.close_tab(h, t.id),
        Cmd::ReopenTab => w.reopen(h),
        Cmd::NextTab(by) => {
            let n = h.tabs.borrow().len() as i32;
            h.pick((h.active.get() as i32 + by).rem_euclid(n.max(1)) as usize);
            h.focus();
        }
        Cmd::TabAt(i) => {
            let n = h.tabs.borrow().len();
            // The last key of the row is the last tab, whatever its number.
            if i < n || i == usize::MAX {
                h.pick(i.min(n - 1));
                h.focus();
            }
        }
        Cmd::Fullscreen => {
            let win = &w.kit.win;
            if win.is_fullscreen() {
                win.unfullscreen()
            } else {
                win.fullscreen()
            }
        }
        Cmd::Menu => {
            if let Some(v) = t.files() {
                crate::menu::files(&host, &v.widget(), 48.0, 48.0, &v.look())
            }
        }
        Cmd::Settings => crate::settings::open(&parent),
        Cmd::Close => w.kit.win.close(),
    }
}

/// Files and folders by their paths, as if they had been chosen.
pub fn open_paths(w: &Rc<Win>, h: &Rc<Half>, t: &Rc<Tab>, all: Vec<PathBuf>) {
    let on = On { w: w.clone(), h: h.clone(), t: t.clone() };
    on.spawn(move |on| async move {
        let all = task::background(move || all.iter().filter_map(|p| Entry::read(p).ok()).collect::<Vec<_>>()).await;
        on.open(all.unwrap_or_default());
    });
}

/// The place a file opens as, if it is none for an app.
fn inner(e: &Entry) -> Option<Location> {
    let zip = || e.inside.is_none() && !e.broken && archive::is(&e.name) && e.path.is_absolute();
    e.place().or_else(|| zip().then(|| Location::Archive { file: e.path.clone(), inside: String::new() }))
}
/// With a filter, all is what can be seen: nobody expects the rest to come back with it.
fn filtered<T>(filter: &str, shown: impl FnOnce() -> T) -> Option<T> {
    (!filter.is_empty()).then(shown)
}
/// Whether an archive is for another app. One that is open already is gone through here.
fn goes_out(to: &Location, outside: bool) -> bool {
    outside && matches!(to, Location::Archive { inside, .. } if inside.is_empty())
}
/// The name without its ending. `Photos.tar.gz` has two of them.
fn stem(p: &Path, folder: bool) -> String {
    let name = p.file_name().map_or_else(|| "files".into(), |n| n.to_string_lossy().into_owned());
    if folder {
        return name;
    }
    let cut = name.rfind('.').filter(|i| *i > 0).map_or(&name[..], |i| &name[..i]);
    cut.strip_suffix(".tar").filter(|s| !s.is_empty()).unwrap_or(cut).into()
}
/// Tabs on a drive that goes away would keep it from going.
fn leave(root: &Path) {
    for w in super::all() {
        w.each(|h| {
            let there: Vec<_> = h.tabs.borrow().iter().filter(|t| matches!(t.place(), Location::Folder(p) if p.starts_with(root))).cloned().collect();
            for t in there {
                h.show(&t, &Location::Computer, vec![]);
            }
        });
    }
}
fn wallpaper(p: &Path) {
    let Some(schema) = gio::SettingsSchemaSource::default().and_then(|s| s.lookup("org.gnome.desktop.background", true)) else { return };
    let set = gio::Settings::new_full(&schema, None::<&gio::SettingsBackend>, None);
    let uri = gio::File::for_path(p).uri();
    for key in ["picture-uri", "picture-uri-dark"].into_iter().filter(|k| schema.has_key(k)) {
        _ = set.set_string(key, &uri);
    }
}
/// Where files out of archives lie while an app has them.
/// The tab a command was given in. It can have gone elsewhere when the work is done.
#[derive(Clone)]
struct On {
    w: Rc<Win>,
    h: Rc<Half>,
    t: Rc<Tab>,
}
/// Its files lie anywhere, so it is not told what happens to them: after a job it is read again.
fn hears_nothing(at: &Location) -> bool {
    matches!(at, Location::Search(_) | Location::Recent)
}
impl On {
    fn spawn<F: std::future::Future<Output = ()> + 'static>(&self, f: impl FnOnce(On) -> F) {
        task::spawn(f(self.clone()));
    }
    fn job(&self, work: Work) {
        self.spawn(|on| async move { on.work(work).await });
    }
    async fn work(&self, work: Work) {
        // The app stays until it is done, also without a window.
        let _hold = self.w.kit.win.application().map(|a| a.hold());
        let done = ops::run(work).await;
        self.show(done);
    }
    /// Chooses what is new here.
    fn show(&self, done: Outcome) {
        self.tell(&done);
        let here = self.t.place();
        let new: Vec<_> = done.made.into_iter().filter(|p| here.folder().is_some_and(|d| p.parent() == Some(d))).collect();
        if let Some(v) = self.t.files().filter(|_| !new.is_empty()) {
            v.select(new);
        }
        if let Some(v) = self.t.files().filter(|_| hears_nothing(&here)) {
            v.reload();
        }
    }
    fn tell(&self, done: &Outcome) {
        if let Some((p, why)) = done.failed.first() {
            self.w.toast(&names::failed(p, why));
        }
    }
    /// Something new, whose name is asked for right away.
    fn make(&self, work: Work) {
        self.spawn(|on| async move {
            let done = ops::run(work).await;
            on.tell(&done);
            if let Some(p) = done.made.into_iter().next() {
                on.name(p).await;
            }
        });
    }
    async fn name(&self, p: PathBuf) {
        let Some(v) = self.t.files() else { return };
        v.select(vec![p.clone()]);
        // The folder tells of the new one a moment later.
        for _ in 0..40 {
            if matches!(&v.selection()[..], [e] if e.path == p) {
                return v.rename();
            }
            glib::timeout_future(Duration::from_millis(50)).await;
        }
    }
    fn paste(&self, to: PathBuf) {
        self.spawn(|on| async move {
            match clip::get().await {
                Some(c) if c.cut => {
                    let from = crate::drops::useful(&c.paths, &to, true);
                    if !from.is_empty() {
                        on.work(Work::Move { from, to }).await;
                        // What was cut can be pasted once.
                        clip::set(&clip::Clip::default());
                    }
                }
                Some(c) => on.work(Work::Copy { from: c.paths, to }).await,
                None => {
                    let made = clip::paste_data(&to).await.into_iter().collect();
                    on.show(Outcome { made, ..Outcome::default() });
                }
            }
        });
    }
    fn open(&self, all: Vec<Entry>) {
        let at = self.t.place();
        let one = all.len() == 1;
        let outside = prefs::settings().archives_outside;
        let (places, files): (Vec<_>, Vec<_>) = all.into_iter().map(|e| (inner(&e).filter(|p| !goes_out(p, outside)), e)).partition(|(p, _)| p.is_some());
        for to in places.into_iter().filter_map(|(p, _)| p) {
            self.w.go(&self.h, &self.t, to, if one { How::Here } else { How::Tab { front: false } }, vec![]);
        }
        let files: Vec<Entry> = files.into_iter().map(|(_, e)| e).collect();
        if files.is_empty() {
            return;
        }
        match at {
            // An app would not know where such a file is from.
            Location::Trash => crate::props::open(&self.w.kit.win.clone().upcast(), files),
            Location::Archive { .. } => self.spawn(|on| async move {
                let Some(out) = on.unpack(&at, &files).await else { return };
                let out = task::background(move || out.iter().filter_map(|p| Entry::read(p).ok()).collect::<Vec<_>>()).await;
                on.launch(&out.unwrap_or_default());
            }),
            _ => self.launch(&files),
        }
    }
    fn launch(&self, files: &[Entry]) {
        if let [e] = files {
            if !e.broken && !open::can_open(e) {
                return crate::chooser::open(self.w.kit.win.upcast_ref(), files.to_vec());
            }
        }
        if let Err(e) = open::open(files) {
            self.w.toast(&e);
        }
    }
    async fn unpack(&self, at: &Location, chosen: &[Entry]) -> Option<Vec<PathBuf>> {
        let Location::Archive { file, .. } = at else { return None };
        let inside: Vec<String> = chosen.iter().filter_map(|e| e.inside.clone()).collect();
        packed::unpack(&*self.t.seat, file, &inside).await
    }
    fn extract(&self, at: &Location, chosen: Vec<Entry>, here: bool) {
        let jobs: Vec<(PathBuf, Vec<String>)> = match at {
            Location::Archive { file, .. } => vec![(file.clone(), chosen.iter().filter_map(|e| e.inside.clone()).collect())],
            _ => chosen.iter().filter(|e| archive::is(&e.name)).map(|e| (e.path.clone(), vec![])).collect(),
        };
        self.spawn(|on| async move {
            let to = if here {
                None
            } else {
                let d = gtk::FileDialog::builder().title(names::extract_to()).modal(true).build();
                let Ok(f) = d.select_folder_future(Some(&on.w.kit.win)).await else { return };
                f.path()
            };
            for (file, inside) in jobs {
                let Some(dir) = to.clone().or_else(|| file.parent().map(Into::into)) else { continue };
                let to = dir.join(ops::free_name(&dir, &stem(&file, false)));
                on.work(Work::Extract { file, inside, to }).await;
            }
        });
    }
    /// Programs are started with the rights of an administrator, everything else is opened through `admin:`.
    fn as_admin(&self, chosen: Vec<Entry>, dir: Option<PathBuf>) {
        let program = |e: &Entry| !e.folder && e.mode & 0o111 != 0;
        if let [e] = &chosen[..] {
            if program(e) {
                let dir = e.path.parent().map(Path::to_path_buf).unwrap_or_default();
                if let Err(e) = std::process::Command::new("pkexec").arg(&e.path).current_dir(dir).spawn() {
                    self.w.toast(&e.to_string());
                }
                return;
            }
        }
        let Some((path, folder)) = chosen.first().map(|e| (e.path.clone(), e.folder)).or(dir.map(|d| (d, true))) else { return };
        let Some(uri) = gio::File::for_path(path).uri().strip_prefix("file://").map(|p| format!("admin://{p}")) else { return };
        if folder {
            return self.w.go(&self.h, &self.t, Location::Uri(uri), How::Here, vec![]);
        }
        let context = gdk::Display::default().map(|d| d.app_launch_context());
        if let Err(e) = gio::AppInfo::launch_default_for_uri(&uri, context.as_ref()) {
            self.w.toast(e.message());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archives_give_their_name() {
        assert_eq!(stem(Path::new("/a/Photos.tar.gz"), false), "Photos");
        assert_eq!(stem(Path::new("/a/Photos 1.2.zip"), false), "Photos 1.2");
        assert_eq!(stem(Path::new("/a/.hidden"), false), ".hidden");
        assert_eq!(stem(Path::new("/a/My.folder"), true), "My.folder");
    }
    #[test]
    fn with_a_filter_all_is_what_can_be_seen() {
        assert_eq!(filtered("report", || 2), Some(2));
        assert_eq!(filtered("", || 2), None, "the whole trash, hidden files too");
    }
    #[test]
    fn archives_can_be_for_another_app() {
        let zip = |inside: &str| Location::Archive { file: "/a/b.zip".into(), inside: inside.into() };
        assert!(goes_out(&zip(""), true) && !goes_out(&zip(""), false));
        assert!(!goes_out(&zip("c"), true) && !goes_out(&Location::Folder("/a".into()), true));
    }
    #[test]
    fn what_was_found_is_read_again_after_a_job() {
        let found = Location::Search(Box::new(smooth_fs::search::Query::new("a", None)));
        assert!(hears_nothing(&found) && hears_nothing(&Location::Recent));
        assert!(!hears_nothing(&Location::Folder("/home/user".into())) && !hears_nothing(&Location::Trash), "these are watched");
    }
    #[test]
    fn archives_open_like_folders() {
        let e = |name: &str, folder| Entry { path: Path::new("/a").join(name), name: name.into(), folder, ..Entry::default() };
        assert_eq!(inner(&e("b", true)), Some(Location::Folder("/a/b".into())));
        assert_eq!(inner(&e("b.zip", false)), Some(Location::Archive { file: "/a/b.zip".into(), inside: String::new() }));
        assert_eq!(inner(&e("b.txt", false)), None);
        let inside = |n: &str, folder| Entry { inside: Some(n.into()), ..e(&format!("b.zip/{n}"), folder) };
        assert_eq!(inner(&inside("c/d", true)), Some(Location::Archive { file: "/a/b.zip".into(), inside: "c/d".into() }));
        assert_eq!(inner(&inside("c.zip", false)), None, "taken out first");
    }
}
