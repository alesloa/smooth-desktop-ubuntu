//! A bar of three glass islands and a panel over whatever is on the desktop, to look at and to measure.
//! `dev/headless.sh run <name> cargo run -p smooth-compose --example scene -- dark still 5`
//!
//! First `dark` or `light`; then what to do: `still`, `move` (the panel springs between two sizes, the islands along
//! with it), `menu` (glass on glass), `parts` (everything that moves on top of glass), `wall` (glass from a picture of
//! the wallpaper), `aside` (on another screen), `grow` (a panel out of an island and back, its text in place), or `thumbs` with the numbers of windows at the end; then for how many
//! seconds.
use serde_json::json;
use smooth_bridge as bridge;
use smooth_compose::comp::{self, *};
use smooth_compose::glass::Cast;
use smooth_compose::parts::{Caret, Frame, Lens, Marquee, Wave};
use smooth_compose::play::{self, Away, Carrier};
use smooth_compose::*;
use smooth_motion::{Motion, Spring};
use smooth_shapes::color::{rgb, Palette};
use smooth_shapes::{rect, Rect};
use std::error::Error;
use std::rc::Rc;
use std::time::{Duration, Instant};

const WINDOW: isize = 1;
const FRAME: Duration = Duration::from_millis(16);

struct Piece {
    glass: Glass,
    carrier: Carrier,
    holder: ContainerVisual,
    page: Layer,
}

struct Stage {
    gfx: Rc<Gfx>,
    root: ContainerVisual,
    size: (f32, f32),
    k: f32,
    pal: Palette,
    style: GlassStyle,
    motion: Motion,
}

impl Stage {
    fn piece(&self, cast: Cast, w: f32, h: f32, anchor: (f32, f32), draw: impl FnOnce(&mut Painter)) -> comp::Result<Piece> {
        let glass = Glass::new(&self.gfx, self.size)?;
        glass.cast(cast, 1.0);
        glass.style(&self.style, &self.pal, Duration::ZERO)?;
        glass.set_anchor(anchor.0, anchor.1)?;
        let page = self.gfx.layer()?;
        page.paint(w, h, self.k, draw)?;
        let holder = self.gfx.compositor.CreateContainerVisual()?;
        holder.Children()?.InsertAtTop(&page.visual)?;
        glass.pin(&holder, w * self.k, h * self.k)?;
        glass.content.Children()?.InsertAtTop(&holder)?;
        let carrier = Carrier::new(&self.gfx, &glass)?;
        self.root.Children()?.InsertAtTop(&carrier.visual)?;
        Ok(Piece { glass, carrier, holder, page })
    }
    fn shape(&self, x: f32, y: f32, w: f32, h: f32, radius: f32) -> Shape {
        let k = self.k;
        Shape { rect: rect(x * k, y * k, w * k, h * k), radius: radius * k }
    }
    fn text(&self, size: f32, weight: u16) -> TextStyle {
        TextStyle { size, weight, align: Align::Left, color: self.pal.text, wrap: false }
    }
}

fn island(p: &mut Painter, s: &Stage, icon: char, text: &str) {
    let h = p.size.1;
    p.icon(icon, rect(12.0, 0.0, 20.0, h), 16.0, s.pal.accent);
    p.text(text, rect(38.0, 0.0, 200.0, h), s.text(12.5, 600));
}
fn panel(p: &mut Painter, s: &Stage) {
    let (w, pal) = (p.size.0, &s.pal);
    p.text("Good afternoon, Ada", rect(18.0, 16.0, 260.0, 28.0), s.text(19.0, 600));
    p.text("16:29", rect(w - 120.0, 12.0, 102.0, 44.0), TextStyle { align: Align::Right, ..s.text(30.0, 600) });
    for i in 0..9 {
        let r = rect(18.0, 68.0 + i as f32 * 48.0, w - 36.0, 40.0);
        p.fill(r, 12.0, pal.card);
        p.icon('\u{E774}', rect(r.x + 10.0, r.y, 24.0, r.h), 16.0, pal.accent);
        p.text("Meet at the north entrance, 13:00", rect(r.x + 44.0, r.y, 260.0, r.h), s.text(13.0, 400));
    }
}

fn wait(for_: Duration) {
    comp::flush();
    std::thread::sleep(for_);
}

fn main() -> std::result::Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [mode, what, seconds, windows @ ..] = &args[..] else { return Err("dark or light, what to do, for how many seconds".into()) };
    let (dark, end) = (mode == "dark", Instant::now() + Duration::from_secs_f32(seconds.parse()?));
    bridge::connect(json!({ "home": std::env::temp_dir(), "trial": true }))?;
    let screens = bridge::call("desk.monitors", json!(null))?;
    let screen = screens.as_array().and_then(|s| s.iter().find(|s| s["primary"] == (what != "aside"))).ok_or("no screen")?;
    let n = |name: &str| screen[name].as_f64().unwrap_or_default() as f32;
    let (w, h, k) = (n("w"), n("h"), n("scale"));
    println!("{w}×{h} at {k}");
    bridge::call("win.open", json!({ "id": WINDOW, "kind": "show", "x": n("x"), "y": n("y"), "w": w, "h": h }))?;
    bridge::tell("win.visible", json!({ "id": WINDOW, "on": true }));

    let gfx = Gfx::new()?;
    let c = &gfx.compositor;
    let target = c.CreateDesktopWindowTarget(WINDOW)?;
    let root = c.CreateContainerVisual()?;
    root.SetSize(Vector2 { X: w, Y: h })?;
    target.SetRoot(&root)?;
    // A picture that is smaller than the screen, as the blurred one of the wallpaper is.
    let wall = gfx.layer()?;
    wall.paint(192.0, 108.0, 1.0, |p| p.fill_gradient(p.area(), 0.0, &[(0.0, rgb(0xd04060)), (0.5, rgb(0x40c080)), (1.0, rgb(0x3050d0))], true))?;
    wall.stretch()?;
    let backdrop = if what == "wall" { Backdrop::Wallpaper(wall.brush().cast()?) } else { Backdrop::Live };
    let style = GlassStyle::new(&gfx, backdrop, k, if dark { 1.0 } else { 0.55 }, Under::default())?;
    let s = Stage { gfx: gfx.clone(), root, size: (w, h), k, pal: Palette::new(dark, rgb(0x8b7cf6), 0.62), style, motion: Motion::default() };
    let (mid, low) = (w / k / 2.0, h / k);

    // The bar.
    let at = [(mid - 330.0, 190.0), (mid - 130.0, 260.0), (mid + 140.0, 190.0)];
    let bar = [('\u{E943}', "4 today"), ('\u{E701}', "Thu 14  16:29"), ('\u{E77F}', "482 913")]
        .into_iter()
        .zip(at)
        .map(|((icon, text), (x, w))| {
            let p = s.piece(Cast::Island, w, 40.0, (0.5, 1.0), |p| island(p, &s, icon, text))?;
            p.glass.move_to(s.shape(x, low - 50.0, w, 40.0, 20.0), None)?;
            p.glass.show()?;
            p.carrier.stow()?;
            Ok(p)
        })
        .collect::<comp::Result<Vec<_>>>()?;
    for (i, p) in bar.iter().enumerate() {
        p.carrier.enter(Away { x: 0.0, y: 60.0 * k, scale: 0.8 }, s.motion.emerge(0.5), FRAME * 3 * i as u32, Duration::from_millis(160))?;
    }
    // The panel, open.
    let big = s.piece(Cast::Panel, 456.0, 520.0, (0.5, 1.0), |p| panel(p, &s))?;
    let (open, small) = (s.shape(mid - 228.0, low - 590.0, 456.0, 520.0, 26.0), s.shape(mid - 130.0, low - 290.0, 260.0, 220.0, 26.0));
    big.glass.move_to(open, None)?;
    big.glass.pop_in((w / 2.0, h), s.motion.popover())?;
    wait(Duration::from_millis(700));

    match what.as_str() {
        "still" | "wall" | "aside" => (),
        "move" => {
            let mut grown = true;
            while Instant::now() < end {
                grown = !grown;
                big.glass.move_to(if grown { open } else { small }, s.motion.panel())?;
                for (p, (x, w)) in bar.iter().zip(at) {
                    let by = if grown { 0.0 } else { 40.0 };
                    p.glass.move_to(s.shape(x + by / 2.0, low - 50.0, w - by, 40.0, 20.0), s.motion.panel())?;
                }
                wait(Duration::from_millis(500));
            }
        }
        "menu" => {
            let m = s.piece(Cast::Menu, 220.0, 180.0, (0.0, 0.0), |p| (0..4).for_each(|i| p.text("Open the folder", rect(18.0, 12.0 + i as f32 * 40.0, 180.0, 36.0), s.text(13.0, 400))))?;
            m.glass.over()?;
            m.glass.style(&s.style, &s.pal, Duration::ZERO)?;
            // Half on the panel, half beside it.
            m.glass.move_to(s.shape(mid + 120.0, low - 480.0, 220.0, 180.0, 14.0), None)?;
            m.glass.pop_in(((mid + 120.0) * k, (low - 480.0) * k), s.motion.popover())?;
            wait(end.saturating_duration_since(Instant::now()));
        }
        "grow" => {
            big.glass.hide()?;
            big.glass.fix(&big.holder, open.rect)?;
            let from = s.shape(at[1].0, low - 50.0, at[1].1, 40.0, 20.0);
            while Instant::now() < end {
                big.glass.move_to(from, None)?;
                big.glass.grow_in(s.motion.tile_time())?;
                big.glass.move_to(open, s.motion.panel().map(|p| Spring::new(p.omega * 1.45, 0.86)))?;
                wait(Duration::from_millis(900));
                big.glass.move_to(from, s.motion.retreat())?;
                big.glass.fade_out(s.motion.popover(), s.motion.popover())?;
                wait(Duration::from_millis(600));
            }
        }
        "parts" => parts(&s, &big, open.rect, end)?,
        "thumbs" => {
            let mut t = Thumbs::new(WINDOW);
            let list = |dx: f32| -> comp::Result<Vec<(isize, Rect)>> {
                windows
                    .iter()
                    .enumerate()
                    .map(|(i, w)| Ok((w.parse().map_err(|_| comp::Error::new("a window is a number"))?, rect((60.0 + dx + i as f32 * 300.0) * k, 80.0 * k, 280.0 * k, 180.0 * k))))
                    .collect()
            };
            let mut dx = 0.0;
            while Instant::now() < end {
                t.show(&list(dx)?, 9.0 * k, Coming { time: FRAME * 12, zoom: Some(((w / 2.0, 0.0), 0.8, FRAME * 12)), ..Default::default() }, &Path::default());
                dx = (dx + 4.0) % 200.0;
                wait(FRAME * 4);
            }
        }
        other => return Err(format!("nobody knows how to {other}").into()),
    }
    wait(end.saturating_duration_since(Instant::now()));
    // The window goes first and what hung in it after, the hard way round.
    bridge::tell("win.destroy", json!(WINDOW));
    // Whether anybody has complained is in the log of GNOME Shell; this only says that it still answers.
    bridge::call("desk.idle", json!(null))?;
    println!("done, {} pages", 1 + bar.iter().filter(|p| !p.page.stale()).count());
    Ok(())
}

/// Everything small that moves on its own.
fn parts(s: &Stage, big: &Piece, at: Rect, end: Instant) -> comp::Result<()> {
    let (gfx, k, pal) = (&s.gfx, s.k, &s.pal);
    let above = big.glass.above.Children()?;
    let inside = big.glass.content.Children()?;
    let row = |i: f32| rect(at.x + 18.0 * k, at.y + (68.0 + i * 48.0) * k, at.w - 36.0 * k, 40.0 * k);
    let frame = Frame::new(gfx, s.size, 2.0 * k, pal.accent)?;
    inside.InsertAtTop(&frame.visual)?;
    let wave = Wave::new(gfx, rect(at.right() - 60.0 * k, row(1.0).y + 8.0 * k, 30.0 * k, 24.0 * k), pal.accent)?;
    inside.InsertAtTop(&wave.visual)?;
    let text = "A song with a name that is much too long for the place it has got here";
    let line = Marquee::new(gfx, rect(at.x + 62.0 * k, row(2.0).y + 10.0 * k, 160.0 * k, 20.0 * k), k, text, s.text(13.0, 600))?;
    inside.InsertAtTop(&line.visual)?;
    let caret = Caret::new(gfx, pal.text)?;
    caret.place(rect(row(3.0).x + 300.0 * k, row(3.0).y + 10.0 * k, 1.5 * k, 20.0 * k), None)?;
    inside.InsertAtTop(&caret.visual)?;
    // A hop starts and ends at 0.
    let ground = gfx.compositor.CreateContainerVisual()?;
    ground.SetOffset(Vector3 { X: 0.0, Y: at.y - 40.0 * k, Z: 0.0 })?;
    above.InsertAtTop(&ground)?;
    let lens = Lens::new(gfx)?;
    let icons = (0..5).map(|i| {
        let l = gfx.layer()?;
        l.paint(28.0, 28.0, k, |p| p.fill(p.area(), 8.0, pal.accent))?;
        l.visual.SetOffset(Vector3 { X: at.x + (40.0 + i as f32 * 40.0) * k, Y: 0.0, Z: 0.0 })?;
        l.visual.SetCenterPoint(Vector3 { X: 14.0 * k, Y: 28.0 * k, Z: 0.0 })?;
        lens.attach(&l.visual, 90.0 * k, 1.5, false)?;
        ground.Children()?.InsertAtTop(&l.visual)?;
        Ok(l)
    });
    let icons = icons.collect::<comp::Result<Vec<_>>>()?;
    lens.strength(1.0, Duration::from_millis(120))?;
    let mut i = 0;
    while Instant::now() < end {
        let r = row((i % 5) as f32);
        frame.go(r, 12.0 * k, s.motion.follow(), Duration::from_millis(120))?;
        let loud = |n: f32| [0.2, 0.9, 0.5, 0.7, 0.3].map(|v: f32| (v + n * 0.37).fract());
        wave.set(&[loud(i as f32), loud(i as f32 + 0.5)], Duration::from_millis(300))?;
        lens.follow(at.x + (40.0 + (i * 23 % 200) as f32) * k)?;
        play::hop(&icons[i % 5].visual, (0.0, -14.0 * k), s.motion.hop())?;
        let light = play::bloom(gfx, r, 12.0 * k, (2.0 * k, s.motion.feedback()), (r.x + 40.0 * k, r.cy()), pal.accent.alpha(0.5), s.motion.bloom())?;
        inside.InsertAtTop(&light)?;
        wait(Duration::from_millis(400));
        inside.Remove(&light)?;
        i += 1;
    }
    Ok(())
}
