//! Files and text dragged onto the bar from other programs, and the windows that dragging needs.
//!
//! What is dragged goes from one Wayland client to another. The bar is drawn inside GNOME Shell and is none, so for as
//! long as something is dragged there are real windows of ours without any looks: over everything that takes things, or
//! one that a drag of our own begins in (`take.rs`). `extension/drag.js` puts them where they belong. All of
//! this lives on one thread, which sleeps in between.
use crate::jobs::{Link, Msg};
use crate::take::{Load, OURS};
use crate::win::{push, Ev};
use serde_json::{json, Value};
use smithay_client_toolkit::reexports::protocols::wp::cursor_shape::v1::client::{wp_cursor_shape_device_v1, wp_cursor_shape_manager_v1::WpCursorShapeManagerV1};
use smithay_client_toolkit::reexports::protocols::wp::single_pixel_buffer::v1::client::wp_single_pixel_buffer_manager_v1::WpSinglePixelBufferManagerV1;
use smithay_client_toolkit::reexports::protocols::wp::viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter};
use smithay_client_toolkit::reexports::protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_toplevel::XdgToplevel, xdg_wm_base};
use smooth_platform::util::{number, thread};
use smooth_platform::{apps, bridge, clipboard, Error, Result};
use std::io::{Read, Write};
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::net::UnixStream;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use wayland_client::backend::{ObjectId, WaylandError};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::wl_data_device_manager::{DndAction, WlDataDeviceManager};
use wayland_client::protocol::{
    wl_buffer::WlBuffer, wl_compositor::WlCompositor, wl_data_device, wl_data_offer, wl_data_source, wl_pointer, wl_region::WlRegion, wl_registry::WlRegistry, wl_seat::WlSeat, wl_surface::WlSurface,
};
use wayland_client::{delegate_noop, event_created_child, Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum};

const FILES: &str = "text/uri-list";
/// What text may be called, the best first. The last ones come from programs for X11.
const TEXTS: [&str; 5] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "STRING", "TEXT"];
/// How long whoever took something may think about it. After that it counts as taken, as far as the picture on the
/// pointer is concerned.
const THINKING: Duration = Duration::from_secs(3);

/// Let things be dropped on a window.
pub fn accept(win: isize) {
    if let Some(h) = hand() {
        h.wake();
        bridge::tell("drag.accept", json!(win));
    }
}
pub fn refuse(win: isize) {
    bridge::tell("drag.refuse", json!(win));
}
/// Begin a drag of our own. The answer is `Msg::Taken`; `false` if there will be none.
pub fn give(link: Link, load: Load) -> bool {
    hand().is_some_and(|h| h.send(Job::Give(link, load)))
}

enum Job {
    /// Where things may be dropped now; nowhere when the drag is over.
    Over(Vec<Place>),
    Give(Link, Load),
    /// The pointer went on with something of ours.
    Moved,
    /// What this offer holds is an app.
    App(ObjectId),
    /// Never mind.
    Stop,
}
type Bell = Arc<dyn Fn(Job) + Send + Sync>;

/// The way to the thread with the windows.
struct Hand {
    jobs: Mutex<Sender<Job>>,
    bell: UnixStream,
}
impl Hand {
    fn send(&self, j: Job) -> bool {
        let there = self.jobs.lock().unwrap().send(j).is_ok();
        self.wake();
        there
    }
    fn wake(&self) {
        let _ = (&self.bell).write(&[1]);
    }
}
fn hand() -> Option<&'static Hand> {
    static HAND: OnceLock<Option<Hand>> = OnceLock::new();
    let new = || {
        let (bell, ear) = UnixStream::pair().ok()?;
        bell.set_nonblocking(true).ok()?;
        ear.set_nonblocking(true).ok()?;
        let (tx, rx) = channel();
        // Other programs can read the titles of windows, but not guess this one beforehand.
        let token = glib::uuid_string_random().to_string();
        bridge::tell("drag.token", json!(token));
        bridge::on("drag", |name, p| {
            let job = match name {
                "drag.over" => Job::Over(p.as_array().into_iter().flatten().map(Place::new).collect()),
                "drag.moved" => Job::Moved,
                _ => Job::Stop,
            };
            if let Some(Some(h)) = HAND.get() {
                h.send(job);
            }
        });
        let back: Bell = Arc::new(|j| {
            if let Some(Some(h)) = HAND.get() {
                h.send(j);
            }
        });
        thread("drag", move || {
            if let Err(e) = run(token, &rx, ear, back) {
                eprintln!("no dragging: {e}");
            }
            // Whoever still waits for an answer gets one.
            for j in rx.try_iter() {
                if let Job::Give(link, _) = j {
                    OURS.store(false, Relaxed);
                    link.send(Msg::Taken(false));
                }
            }
        });
        Some(Hand { jobs: Mutex::new(tx), bell })
    };
    HAND.get_or_init(new).as_ref()
}

/// Where a window without looks belongs, with the boxes in it that take the pointer. Sizes are in the units of GNOME.
#[derive(Clone, Debug, Default, PartialEq)]
struct Place {
    /// What the extension calls it.
    name: String,
    /// The window of the bar it stands for.
    win: isize,
    /// The corner in pixels of the desktop.
    corner: (i32, i32),
    scale: f64,
    size: (i32, i32),
    boxes: Vec<[i32; 4]>,
}
impl Place {
    fn new(v: &Value) -> Place {
        Place {
            name: v["name"].as_str().unwrap_or_default().into(),
            win: v["win"].as_i64().unwrap_or(0) as isize,
            corner: (number(&v["x"]), number(&v["y"])),
            scale: v["scale"].as_f64().unwrap_or(1.0),
            size: (number(&v["w"]), number(&v["h"])),
            boxes: v["boxes"].as_array().into_iter().flatten().map(|b| [0, 1, 2, 3].map(|i| number(&b[i]))).collect(),
        }
    }
    fn pixels(&self, x: f64, y: f64) -> (i32, i32) {
        (self.corner.0 + (x * self.scale).round() as i32, self.corner.1 + (y * self.scale).round() as i32)
    }
}

/// A window without looks.
struct Cover {
    place: Place,
    surface: WlSurface,
    frame: xdg_surface::XdgSurface,
    top: XdgToplevel,
    view: WpViewport,
    buffer: WlBuffer,
    /// GNOME has said that it may be shown.
    ready: bool,
}
impl Drop for Cover {
    fn drop(&mut self) {
        self.view.destroy();
        self.top.destroy();
        self.frame.destroy();
        self.surface.destroy();
        self.buffer.destroy();
    }
}

/// Something of another program over one of our windows.
struct Guest {
    offer: wl_data_offer::WlDataOffer,
    place: Place,
    kinds: Vec<&'static str>,
    /// Where the pointer is over it, and whether it is an app. That is known only when its list has been read.
    at: (i32, i32),
    app: bool,
}
/// Something of ours on its way.
struct Ours {
    link: Link,
    load: Load,
    source: wl_data_source::WlDataSource,
    cover: Cover,
    /// Nothing to see: the picture on the pointer is drawn by the shell. GNOME complains without one when it is cancelled.
    icon: WlSurface,
    /// The press it began with has come.
    begun: bool,
    let_go: Option<Instant>,
}

struct State {
    con: Connection,
    qh: QueueHandle<State>,
    token: String,
    /// How another thread gets a word in.
    bell: Bell,
    compositor: WlCompositor,
    wm: xdg_wm_base::XdgWmBase,
    views: WpViewporter,
    pixels: WpSinglePixelBufferManagerV1,
    manager: WlDataDeviceManager,
    device: wl_data_device::WlDataDevice,
    /// The pointer itself is needed as well: without one GNOME does not say which press it was.
    _pointer: wl_pointer::WlPointer,
    shape: Option<wp_cursor_shape_device_v1::WpCursorShapeDeviceV1>,
    covers: Vec<Cover>,
    /// What the latest offer has, before it is known whether it is for us.
    offered: Option<(wl_data_offer::WlDataOffer, Vec<String>)>,
    guest: Option<Guest>,
    ours: Option<Ours>,
    /// Handed over, but whoever took it may still come for the rest.
    past: Option<wl_data_source::WlDataSource>,
}

fn run(token: String, jobs: &Receiver<Job>, mut ear: UnixStream, bell: Bell) -> Result<()> {
    let wrong = |e: &dyn std::fmt::Display| Error(e.to_string());
    let con = Connection::connect_to_env().map_err(|e| wrong(&e))?;
    let (all, mut queue): (_, EventQueue<State>) = registry_queue_init(&con).map_err(|e| wrong(&e))?;
    let qh = queue.handle();
    let seat: WlSeat = all.bind(&qh, 1..=8, ()).map_err(|e| wrong(&e))?;
    let manager: WlDataDeviceManager = all.bind(&qh, 3..=3, ()).map_err(|e| wrong(&e))?;
    let pointer = seat.get_pointer(&qh, ());
    let shapes: Option<WpCursorShapeManagerV1> = all.bind(&qh, 1..=1, ()).ok();
    let mut me = State {
        compositor: all.bind(&qh, 4..=6, ()).map_err(|e| wrong(&e))?,
        wm: all.bind(&qh, 1..=5, ()).map_err(|e| wrong(&e))?,
        views: all.bind(&qh, 1..=1, ()).map_err(|e| wrong(&e))?,
        pixels: all.bind(&qh, 1..=1, ()).map_err(|e| wrong(&e))?,
        device: manager.get_data_device(&seat, &qh, ()),
        shape: shapes.map(|s| s.get_pointer(&pointer, &qh, ())),
        manager,
        _pointer: pointer,
        con,
        qh,
        token,
        bell,
        covers: vec![],
        offered: None,
        guest: None,
        ours: None,
        past: None,
    };
    loop {
        for j in jobs.try_iter() {
            me.job(j);
        }
        me.settle();
        queue.dispatch_pending(&mut me).map_err(|e| wrong(&e))?;
        let _ = me.con.flush();
        let Some(read) = queue.prepare_read() else { continue };
        let mut fds = [read.connection_fd().as_raw_fd(), ear.as_raw_fd()].map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 });
        let wait = me.ours.as_ref().and_then(|o| o.let_go).map_or(-1, |t| THINKING.saturating_sub(t.elapsed()).as_millis() as i32 + 1);
        unsafe { libc::poll(fds.as_mut_ptr(), 2, wait) };
        if fds[0].revents != 0 {
            match read.read() {
                Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                r => drop(r.map_err(|e| wrong(&e))?),
            }
        } else {
            drop(read);
        }
        while ear.read(&mut [0; 64]).is_ok_and(|n| n == 64) {}
    }
}

impl State {
    fn job(&mut self, j: Job) {
        match j {
            Job::Over(list) => {
                self.covers.retain(|c| list.iter().any(|p| p.name == c.place.name));
                for p in list {
                    match self.covers.iter().position(|c| c.place.name == p.name) {
                        Some(i) => {
                            self.covers[i].place = p;
                            self.shape(&self.covers[i]);
                        }
                        None => {
                            let c = self.cover(p);
                            self.covers.push(c);
                        }
                    }
                }
            }
            Job::Give(link, load) => self.give(link, load),
            Job::Moved => {
                if let Some(o) = &self.ours {
                    o.link.send(Msg::Dragged);
                }
            }
            Job::App(id) => {
                if let Some(g) = self.guest.as_mut().filter(|g| g.offer.id() == id) {
                    g.app = true;
                    push(Ev::Drag(g.place.win, Some(g.at), true));
                }
            }
            Job::Stop => self.done(false),
        }
    }
    fn cover(&self, place: Place) -> Cover {
        let qh = &self.qh;
        let surface = self.compositor.create_surface(qh, ());
        let frame = self.wm.get_xdg_surface(&surface, qh, ());
        let top = frame.get_toplevel(qh, ());
        top.set_title(format!("{} {}", self.token, place.name));
        top.set_app_id("smooth".into());
        let (view, buffer) = (self.views.get_viewport(&surface, qh, ()), self.pixels.create_u32_rgba_buffer(0, 0, 0, 0, qh, ()));
        // The first answer to an empty window says that it may be shown.
        surface.commit();
        Cover { place, surface, frame, top, view, buffer, ready: false }
    }
    /// As big as it has to be, taking the pointer in the boxes and nowhere else.
    fn shape(&self, c: &Cover) {
        if !c.ready {
            return;
        }
        c.view.set_destination(c.place.size.0.max(1), c.place.size.1.max(1));
        let r = self.compositor.create_region(&self.qh, ());
        for [x, y, w, h] in &c.place.boxes {
            r.add(*x, *y, *w, *h);
        }
        c.surface.set_input_region(Some(&r));
        c.surface.commit();
        r.destroy();
    }

    // Out

    fn give(&mut self, link: Link, load: Load) {
        // `false` when the button is up again already.
        let place = bridge::call("drag.out", Value::Null).ok().filter(|v| v.is_object());
        let kinds = load.kinds();
        let (Some(place), false, None) = (place, kinds.is_empty(), &self.ours) else {
            OURS.store(false, Relaxed);
            link.send(Msg::Taken(false));
            return;
        };
        if let Some(p) = self.past.take() {
            p.destroy();
        }
        let source = self.manager.create_data_source(&self.qh, ());
        kinds.into_iter().for_each(|k| source.offer(k));
        // Only ever a copy: the picture belongs to the stash, and what was copied stays where it is.
        source.set_actions(DndAction::Copy);
        let cover = self.cover(Place::new(&place));
        let icon = self.compositor.create_surface(&self.qh, ());
        self.ours = Some(Ours { link, load, source, cover, icon, begun: false, let_go: None });
    }
    fn done(&mut self, yes: bool) {
        let Some(o) = self.ours.take() else { return };
        OURS.store(false, Relaxed);
        if yes && o.let_go.is_some_and(|t| t.elapsed() >= THINKING) {
            self.past = Some(o.source);
        } else {
            // This also ends a drag that is still under way.
            o.source.destroy();
        }
        o.icon.destroy();
        o.link.send(Msg::Taken(yes));
    }
    /// Nobody has to say what became of what they took, and some do not.
    fn settle(&mut self) {
        if self.ours.as_ref().and_then(|o| o.let_go).is_some_and(|t| t.elapsed() >= THINKING) {
            self.done(true);
        }
    }

    // In

    fn enter(&mut self, serial: u32, surface: &WlSurface, x: f64, y: f64, offer: Option<wl_data_offer::WlDataOffer>) {
        self.leave();
        let (Some(offer), Some((_, has))) = (offer, self.offered.take()) else { return };
        let kinds: Vec<_> = [FILES].into_iter().chain(TEXTS).filter(|k| has.iter().any(|h| h == k)).collect();
        let place = self.covers.iter().find(|c| c.surface == *surface).map(|c| c.place.clone());
        let (Some(place), Some(first), false) = (place, kinds.first(), OURS.load(Relaxed)) else {
            offer.accept(serial, None);
            offer.destroy();
            return;
        };
        offer.accept(serial, Some(first.to_string()));
        offer.set_actions(DndAction::Copy, DndAction::Copy);
        let at = place.pixels(x, y);
        push(Ev::Drag(place.win, Some(at), false));
        if kinds[0] == FILES {
            self.look(&offer);
        }
        self.guest = Some(Guest { offer, place, kinds, at, app: false });
    }
    /// Apps can be pinned where they are dropped, which is shown before they are.
    fn look(&self, offer: &wl_data_offer::WlDataOffer) {
        let Ok((mut from, to)) = std::io::pipe() else { return };
        offer.receive(FILES.into(), to.as_fd());
        drop(to);
        let (id, bell) = (offer.id(), self.bell.clone());
        thread("look", move || {
            let mut b = vec![];
            let _ = from.by_ref().take(64 << 10).read_to_end(&mut b);
            if clipboard::dropped(&b).iter().any(|f| apps::may_start(f)) {
                bell(Job::App(id));
            }
        });
    }
    fn leave(&mut self) {
        if let Some(g) = self.guest.take() {
            g.offer.destroy();
            push(Ev::Drag(g.place.win, None, false));
        }
    }
    fn dropped(&mut self) {
        let Some(g) = self.guest.take() else { return };
        let con = self.con.clone();
        // Whoever has it may take a while to hand it over.
        thread("dropped", move || {
            let get = |kind: &str| -> std::io::Result<Vec<u8>> {
                let (mut from, to) = std::io::pipe()?;
                g.offer.receive(kind.into(), to.as_fd());
                con.flush().map_err(std::io::Error::other)?;
                // Ours has to be closed, or there would never be an end.
                drop(to);
                let mut b = vec![];
                from.read_to_end(&mut b)?;
                Ok(b)
            };
            let (lists, words): (Vec<&&str>, Vec<&&str>) = g.kinds.iter().partition(|k| **k == FILES);
            let list = lists.first().and_then(|k| get(k).ok()).unwrap_or_default();
            let files = clipboard::dropped(&list);
            // The address of a page is a list too, but not one of files.
            let pages = !list.split(|c| *c == b'\n').any(|l| l.starts_with(b"file:"));
            let read = || words.iter().find_map(|k| clipboard::text_in(&get(k).ok()?)).or_else(|| clipboard::text_in(&list));
            let text = pages.then(read).flatten();
            g.offer.finish();
            g.offer.destroy();
            let _ = con.flush();
            push(Ev::Drop(g.place.win, files, text));
        });
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for State {
    fn event(_: &mut Self, wm: &xdg_wm_base::XdgWmBase, e: xdg_wm_base::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_wm_base::Event::Ping { serial } = e {
            wm.pong(serial);
        }
    }
}
impl Dispatch<xdg_surface::XdgSurface, ()> for State {
    fn event(me: &mut Self, frame: &xdg_surface::XdgSurface, e: xdg_surface::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let xdg_surface::Event::Configure { serial } = e else { return };
        frame.ack_configure(serial);
        let all = me.covers.iter_mut().chain(me.ours.as_mut().map(|o| &mut o.cover));
        for c in all.filter(|c| c.frame == *frame) {
            c.ready = true;
            c.surface.attach(Some(&c.buffer), 0, 0);
        }
        let all = me.covers.iter().chain(me.ours.as_ref().map(|o| &o.cover));
        all.filter(|c| c.frame == *frame).for_each(|c| me.shape(c));
    }
}
impl Dispatch<wl_pointer::WlPointer, ()> for State {
    fn event(me: &mut Self, _: &wl_pointer::WlPointer, e: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match e {
            wl_pointer::Event::Enter { serial, .. } => {
                if let Some(s) = &me.shape {
                    s.set_shape(serial, wp_cursor_shape_device_v1::Shape::Default);
                }
            }
            wl_pointer::Event::Button { serial, state: WEnum::Value(wl_pointer::ButtonState::Pressed), .. } => {
                let Some(o) = me.ours.as_mut().filter(|o| !o.begun) else { return };
                o.begun = true;
                me.device.start_drag(Some(&o.source), &o.cover.surface, Some(&o.icon), serial);
                // It has done its duty and lets the pointer through, but the drag ends when it is gone.
                o.cover.place.boxes.clear();
                let c = &me.ours.as_ref().unwrap().cover;
                me.shape(c);
            }
            _ => {}
        }
    }
}
impl Dispatch<wl_data_device::WlDataDevice, ()> for State {
    fn event(me: &mut Self, _: &wl_data_device::WlDataDevice, e: wl_data_device::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        use wl_data_device::Event;
        match e {
            Event::DataOffer { id } => me.offered = Some((id, vec![])),
            Event::Enter { serial, surface, x, y, id } => me.enter(serial, &surface, x, y, id),
            Event::Motion { x, y, .. } => {
                if let Some(g) = &mut me.guest {
                    g.at = g.place.pixels(x, y);
                    push(Ev::Drag(g.place.win, Some(g.at), g.app));
                }
            }
            Event::Leave => me.leave(),
            Event::Drop => me.dropped(),
            // What was copied is the business of `clipboard`.
            Event::Selection { id: Some(offer) } => {
                me.offered = None;
                offer.destroy();
            }
            _ => {}
        }
    }
    event_created_child!(State, wl_data_device::WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (wl_data_offer::WlDataOffer, ()),
    ]);
}
impl Dispatch<wl_data_offer::WlDataOffer, ()> for State {
    fn event(me: &mut Self, offer: &wl_data_offer::WlDataOffer, e: wl_data_offer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let (wl_data_offer::Event::Offer { mime_type }, Some((o, has))) = (e, &mut me.offered) {
            if o == offer {
                has.push(mime_type);
            }
        }
    }
}
impl Dispatch<wl_data_source::WlDataSource, ()> for State {
    fn event(me: &mut Self, source: &wl_data_source::WlDataSource, e: wl_data_source::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        use wl_data_source::Event;
        if me.past.as_ref() == Some(source) {
            if matches!(e, Event::DndFinished | Event::Cancelled) {
                me.past = None;
                source.destroy();
            }
            return;
        }
        let Some(o) = me.ours.as_mut().filter(|o| o.source == *source) else { return };
        match e {
            Event::Send { mime_type, fd } => {
                let b = o.load.bytes(&mime_type);
                // Whoever asks may be slow to read, and may have made a pipe that does not wait for anybody. Then
                // only as much as fits in there would arrive.
                thread("give", move || {
                    unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFL, 0) };
                    let _ = std::fs::File::from(fd).write_all(&b);
                });
            }
            Event::DndDropPerformed => o.let_go = Some(Instant::now()),
            Event::DndFinished => me.done(true),
            Event::Cancelled => me.done(false),
            _ => {}
        }
    }
}
impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(_: &mut Self, _: &WlRegistry, _: <WlRegistry as Proxy>::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}
/// The extension closes what is left when it goes away.
impl Dispatch<XdgToplevel, ()> for State {
    fn event(me: &mut Self, top: &XdgToplevel, e: xdg_toplevel::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if !matches!(e, xdg_toplevel::Event::Close) {
            return;
        }
        me.covers.retain(|c| c.top != *top);
        if me.ours.as_ref().is_some_and(|o| o.cover.top == *top) {
            me.done(false);
        }
    }
}
delegate_noop!(State: ignore WlSeat);
delegate_noop!(State: ignore WlSurface);
delegate_noop!(State: ignore WlBuffer);
delegate_noop!(State: WlCompositor);
delegate_noop!(State: WlRegion);
delegate_noop!(State: WlDataDeviceManager);
delegate_noop!(State: WpViewporter);
delegate_noop!(State: WpViewport);
delegate_noop!(State: WpSinglePixelBufferManagerV1);
delegate_noop!(State: WpCursorShapeManagerV1);
delegate_noop!(State: wp_cursor_shape_device_v1::WpCursorShapeDeviceV1);

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_place_counts_in_pixels() {
        let p = Place::new(&json!({"name": "3.0", "win": 3, "x": 1920, "y": 0, "scale": 1.5, "w": 1280, "h": 720, "boxes": [[1, 2, 3, 4]]}));
        assert_eq!((p.name.as_str(), p.win, p.size), ("3.0", 3, (1280, 720)));
        assert_eq!(p.boxes, [[1, 2, 3, 4]]);
        assert_eq!(p.pixels(10.0, 20.0), (1935, 30));
    }
}
