//! What the View menu adds to the files: boxes to choose them with, stripes, and small signs for their kind.
use super::columns::{self, TITLES};
use super::geom::Rect;
use super::model::Item;
use super::paint::{fill, name_x, outline, sign, text};
use super::Inner;
use crate::extras::Extras;
use smooth_fs::listing::SortBy;
use smooth_fs::prefs::View;
use smooth_fs::Entry;
use smooth_kit::gtk::{self, prelude::*};
use smooth_kit::theme::rgb;
use smooth_kit::{anim, Color, Pal};
use std::rc::Rc;

const BOX: f64 = 16.0;
/// What a box takes from the room of the name.
pub const ASIDE: f64 = 22.0;
/// A finger is not that exact.
const NEAR: f64 = 3.0;
/// The name while the columns fit what is in them.
const NAME: (f64, f64) = (320.0, 600.0);

/// The colour of every other row. Only just to be seen.
pub fn stripe(p: &Pal, i: usize) -> Option<Color> {
    (i % 2 == 1).then(|| p.list.mix(if p.dark { Color::WHITE } else { Color::BLACK }, 0.035))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Badge {
    Image,
    Video,
    Audio,
    Document,
    Archive,
}
/// Folders and links have none: their icon says it already.
pub fn badge(e: &Entry) -> Option<Badge> {
    const ALL: [(Badge, &str); 5] = [
        (Badge::Image, "png jpg jpeg webp gif bmp ico tif tiff avif heic heif svg raw dng cr2 nef arw psd"),
        (Badge::Video, "mp4 mkv mov avi webm wmv m4v flv ts mts m2ts mpg mpeg 3gp"),
        (Badge::Audio, "mp3 wav flac ogg opus aac m4a wma aiff mid midi"),
        (Badge::Document, "pdf doc docx xls xlsx ppt pptx txt md rtf odt ods odp csv epub"),
        (Badge::Archive, "zip 7z rar tar gz tgz bz2 xz zst cab iso"),
    ];
    let ending = e.name.rsplit_once('.').filter(|n| !n.0.is_empty() && !e.folder && e.link.is_none())?.1;
    ALL.iter().find(|(_, all)| all.split(' ').any(|x| x.eq_ignore_ascii_case(ending))).map(|b| b.0)
}
impl Badge {
    fn sign(self) -> &'static str {
        match self {
            Badge::Image => "image",
            Badge::Video => "video",
            Badge::Audio => "music_note_2",
            Badge::Document => "document",
            Badge::Archive => "folder_zip",
        }
    }
    fn tint(self, dark: bool) -> Color {
        let (light, night) = match self {
            Badge::Image => (0x1876D2, 0x60C6FF),
            Badge::Video => (0x7C3ACA, 0xC292FF),
            Badge::Audio => (0xC2306C, 0xFF8EB8),
            Badge::Document => (0x246CB2, 0x86CCFF),
            Badge::Archive => (0xA86810, 0xFFCA66),
        };
        rgb(if dark { night } else { light })
    }
}
/// The lower right corner of a picture, clear of the arrow of a link and of the box.
fn badge_at(r: &Rect) -> Rect {
    let edge = r.w.min(r.h);
    let side = (edge / 3.0).floor().clamp(14.0, 22.0).min((edge / 2.0).floor());
    let inset = (edge / 24.0).floor().min(4.0).min((edge / 2.0).floor() - side).max(0.0);
    Rect::new(r.right() - inset - side, r.bottom() - inset - side, side, side)
}
fn near(r: &Rect, x: f64, y: f64) -> bool {
    Rect::new(r.x - NEAR, r.y - NEAR, r.w + 2.0 * NEAR, r.h + 2.0 * NEAR).has(x, y)
}

/// The name only as wide as it has to be. The others keep their widths, and what is left over stays empty.
pub fn snug(widths: &mut [f64], name: Option<usize>, wanted: f64) {
    if let Some(w) = name.and_then(|k| widths.get_mut(k)).filter(|_| wanted > 0.0) {
        *w = w.min(wanted);
    }
}

impl Inner {
    pub(super) fn extras_changed(self: &Rc<Self>, e: Extras) {
        let old = self.extras.replace(e);
        if old.boxes == e.boxes && old.stripes == e.stripes && old.fitted == e.fitted && old.badges == e.badges {
            return;
        }
        self.close_field(false);
        self.name_w.set((0.0, false));
        self.keep_place(|| {
            self.made.forget_texts();
            self.measure_names();
        });
        self.canvas.queue_draw();
        self.head.queue_draw();
    }
    /// The wheel moves the files step by step when Ubuntu shows no animations, too.
    pub(super) fn glides(&self) -> bool {
        self.extras.get().smooth && anim::enabled()
    }
    /// How far the icon moves to the right for the box before it.
    pub(super) fn aside(&self) -> f64 {
        if self.extras.get().boxes {
            ASIDE
        } else {
            0.0
        }
    }
    /// From the left edge of the name column to the icon.
    pub(super) fn icon_x(&self, left: f64) -> f64 {
        name_x(left) + self.aside()
    }
    fn name_column(&self) -> Option<(f64, f64)> {
        let (look, widths) = (self.look.borrow(), self.widths.borrow());
        let k = look.columns.iter().position(|c| c.0 == SortBy::Name)?;
        Some((widths.iter().take(k).sum(), widths.get(k).copied().filter(|w| *w > 0.0)?))
    }
    /// The box of a file, in the coordinates of the content.
    pub(super) fn box_of(&self, i: usize) -> Option<Rect> {
        if !self.extras.get().boxes {
            return None;
        }
        let c = self.plan.borrow().card(i);
        let mid = (c.y + (c.h - BOX) / 2.0).floor();
        Some(match self.look.borrow().view {
            View::Icons => Rect::new(c.x, c.y, BOX, BOX),
            View::List => Rect::new(c.x + 7.0, mid, BOX, BOX),
            View::Details => {
                let left = self.name_column()?.0;
                Rect::new(left + name_x(left) - 2.0, mid, BOX, BOX)
            }
        })
    }
    /// The one in the title of the names, which is for all files.
    pub(super) fn box_of_all(&self) -> Option<Rect> {
        let left = self.name_column().filter(|_| self.extras.get().boxes && self.usable())?.0;
        Some(Rect::new(left + name_x(left) - 2.0, ((TITLES - 2.0 - BOX) / 2.0).round() + 1.0, BOX, BOX))
    }
    pub(super) fn all_chosen(&self) -> bool {
        let (shown, chosen) = (self.shown.borrow(), self.chosen.borrow());
        !shown.items.is_empty() && shown.items.len() == chosen.ids.len()
    }
    /// A press on a box changes its file and no other one. `x` and `y` are those of the content.
    pub(super) fn press_box(self: &Rc<Self>, i: usize, x: f64, y: f64) -> bool {
        let Some(id) = self.box_of(i).filter(|r| near(r, x, y)).and_then(|_| Some(self.shown.borrow().items.get(i)?.id)) else { return false };
        self.choose(|c, _| c.toggle(id));
        true
    }
    /// All or none.
    pub(super) fn press_box_of_all(self: &Rc<Self>, x: f64, y: f64) -> bool {
        if !self.box_of_all().is_some_and(|r| near(&r, x, y)) {
            return false;
        }
        let none = self.all_chosen();
        self.choose(|c, items| c.ids = if none { Default::default() } else { items.iter().map(|i| i.id).collect() });
        true
    }
    pub(super) fn paint_box(&self, s: &gtk::Snapshot, p: &Pal, r: &Rect, checked: bool) {
        if !checked {
            fill(s, r, p.list, 4.0);
            return outline(s, r, p.dim, 4.0, 1.0);
        }
        fill(s, r, p.accent, 4.0);
        crate::labels::tick(s, r.x as f32, r.y as f32, p.on_accent);
    }
    /// `r`: the square the picture stands in.
    pub(super) fn paint_badge(&self, s: &gtk::Snapshot, p: &Pal, item: &Item, r: &Rect) {
        let Some(b) = badge(&item.e).filter(|_| self.extras.get().badges) else { return };
        let r = badge_at(r);
        fill(s, &r, if p.dark { p.bg.mix(Color::BLACK, 0.35) } else { p.card }, 5.0);
        outline(s, &r, p.line.mix(p.text, if p.dark { 0.30 } else { 0.24 }), 5.0, 1.0);
        let px = (r.w * 0.62).clamp(8.0, 14.0) as i32;
        // One text for all files of a kind.
        let l = self.made(b as u64, 200 + px as u8, || sign(&self.canvas, b.sign(), px));
        let (w, h) = l.pixel_size();
        text(s, &l, r.x + (r.w - f64::from(w)) / 2.0, r.y + (r.h - f64::from(h)) / 2.0, p.text.mix(b.tint(p.dark), 0.55));
    }

    // --- columns that fit ---

    /// The details while "Size columns to fit" is on.
    pub(super) fn fitted(&self) -> bool {
        self.extras.get().fitted && self.look.borrow().view == View::Details
    }
    pub(super) fn measure_fitted(&self) {
        // The width somebody has given it stays for as long as the folder does.
        if !self.fitted() || self.name_w.get().1 {
            return;
        }
        let shown = self.shown.borrow();
        // The first ones say enough, and a folder with very many files opens as fast as before.
        let most = self.widest(shown.items.iter().take(2000).map(|i| self.name_of(i)), 0.0);
        self.name_w.set(((most + self.icon_x(0.0) + 26.0 + 10.0).ceil().clamp(NAME.0, NAME.1), false));
    }
    /// The divider right of `k` was dragged: only this column gets another width.
    pub(super) fn drag_fitted(&self, k: usize, from: &[f64], target: f64) {
        let Some((by, _)) = self.look.borrow().columns.get(k).copied() else { return };
        let others: f64 = from.iter().sum::<f64>() - from.get(k).copied().unwrap_or(0.0);
        let least = columns::least(by);
        let w = target.min(f64::from(self.canvas.width()) - others).max(least);
        if by == SortBy::Name {
            self.name_w.set((w, true));
        }
        let mut all = from.to_vec();
        all[k] = w;
        self.set_widths(&all);
    }
    /// What is at `x` in the titles. The last column has a divider too when there is room behind it.
    pub(super) fn title_spot(&self, x: f64) -> Option<columns::Spot> {
        let widths = self.widths.borrow();
        let end: f64 = widths.iter().sum();
        let last = widths.iter().rposition(|w| *w > 0.0).filter(|_| self.fitted() && (x - end).abs() <= columns::GRIP);
        last.map(columns::Spot::Divider).or_else(|| columns::spot(x, &widths))
    }
}

/// What the switches do to a view with files in it. It needs GTK, which only one test can have: see `window::strip`.
#[cfg(test)]
pub fn check(host: &Rc<dyn crate::Host>, dir: &std::path::Path) {
    use crate::extras;
    use smooth_fs::Location;
    use smooth_kit::{glib, gsk, theme};
    let until = |what: &str, done: &dyn Fn() -> bool| {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !done() {
            assert!(std::time::Instant::now() < end, "waited in vain: {what}");
            glib::MainContext::default().iteration(false);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    };
    for name in ["a.png", "b.txt", "c.zip", "d.rs"] {
        std::fs::write(dir.join(name), "x").unwrap();
    }
    let v = super::FolderView::new(host.clone());
    v.show(&Location::Folder(dir.into()), vec![]);
    let me = v.0.clone();
    until("the files", &|| me.usable() && me.shown.borrow().items.len() == 4);
    let _ = me.root.measure(gtk::Orientation::Horizontal, -1);
    me.root.allocate(900, 500, -1, None);
    let see = |view: View| {
        let look = smooth_fs::prefs::Look { view, ..me.look.borrow().clone() };
        me.take_look(look);
        me.root.allocate(900, 500, -1, None);
    };
    // How often a colour is painted.
    let colours = |c: Color| {
        fn count(n: &gsk::RenderNode, c: &gtk::gdk::RGBA) -> usize {
            let of = |n: gsk::RenderNode| count(&n, c);
            let near = |a: f32, b: f32| (a - b).abs() < 0.002;
            if let Some(n) = n.downcast_ref::<gsk::ColorNode>() {
                let k = n.color();
                return usize::from(near(k.red(), c.red()) && near(k.green(), c.green()) && near(k.blue(), c.blue()) && near(k.alpha(), c.alpha()));
            }
            if let Some(n) = n.downcast_ref::<gsk::ContainerNode>() {
                return (0..n.n_children()).map(|i| of(n.child(i))).sum();
            }
            if let Some(n) = n.downcast_ref::<gsk::RoundedClipNode>() {
                return of(n.child());
            }
            if let Some(n) = n.downcast_ref::<gsk::ClipNode>() {
                return of(n.child());
            }
            if let Some(n) = n.downcast_ref::<gsk::TransformNode>() {
                return of(n.child());
            }
            n.downcast_ref::<gsk::OpacityNode>().map_or(0, |n| of(n.child()))
        }
        let s = gtk::Snapshot::new();
        // Another folder fades in.
        me.made.came.set(-1_000_000);
        me.paint(&s);
        s.to_node().map_or(0, |n| count(&n, &theme::rgba(c)))
    };
    let p = theme::pal();

    see(View::Details);
    for name in ["a.txt", "ملف عربي.pdf", "קובץ.docx", "(ملف).txt"] {
        let l = super::paint::line(&me.canvas, name, 0.0, 400.0, gtk::pango::EllipsizeMode::Middle);
        assert_eq!(l.pixel_extents().1.x(), 0, "{name}: beside its icon, where a press takes the file");
    }
    let odd = stripe(&p, 1).unwrap();
    assert_eq!(colours(odd), 0);
    extras::change(|e| e.stripes = true);
    assert_eq!(colours(odd), 2, "two rows of four");
    see(View::Icons);
    assert_eq!(colours(odd), 0, "only the details have rows");

    let plate = if p.dark { p.bg.mix(Color::BLACK, 0.35) } else { p.card };
    assert_eq!(colours(plate), 0);
    extras::change(|e| e.badges = true);
    assert_eq!(colours(plate), 3, "all but the program text");

    for view in [View::Icons, View::List, View::Details] {
        see(view);
        let x = me.icon_x(0.0);
        assert_eq!((me.box_of(0), me.box_of_all(), me.press_box(0, 20.0, 15.0)), (None, None, false), "{view:?}");
        extras::change(|e| e.boxes = true);
        assert_eq!(me.icon_x(0.0), x + ASIDE);
        let at = |i: usize| me.box_of(i).map(|r| (r.x + 8.0, r.y + 8.0)).unwrap();
        let press = |i: usize| me.press_box(i, at(i).0, at(i).1);
        assert!(press(1) && press(3));
        assert_eq!(v.selection().len(), 2, "{view:?}: without Ctrl");
        assert!(press(1) && v.selection().len() == 1 && me.chosen.borrow().focus == me.shown.borrow().items.get(1).map(|i| i.id));
        assert!(!me.press_box(1, at(1).0 + 30.0, at(1).1), "beside the box it is a press on the file");
        v.select_none();
        extras::change(|e| e.boxes = false);
    }
    extras::change(|e| e.boxes = true);
    let all = me.box_of_all().unwrap();
    assert!(!me.press_box_of_all(all.x + 60.0, all.y) && v.selection().is_empty());
    assert!(me.press_box_of_all(all.x + 8.0, all.y + 8.0) && me.all_chosen() && v.selection().len() == 4);
    assert!(me.press_box_of_all(all.x + 8.0, all.y + 8.0) && v.selection().is_empty());

    let wide = |k: usize| me.widths.borrow()[k];
    let (name, date) = (wide(0), wide(1));
    assert!((me.widths.borrow().iter().sum::<f64>() - 900.0).abs() < 1.0);
    extras::change(|e| e.fitted = true);
    assert!(wide(0) < name && wide(0) >= NAME.0 && wide(1) == date, "{:?}", me.widths.borrow());
    assert!(me.plan.borrow().rect(0).w < 900.0, "the rows end where the columns do");
    let from = me.widths.borrow().clone();
    me.drag_fitted(1, &from, date + 20.0);
    assert_eq!((wide(0), wide(1), wide(2)), (from[0], date + 20.0, from[2]), "a drag changes one column");
    let end: f64 = me.widths.borrow().iter().sum();
    assert_eq!(me.title_spot(end - 1.0), Some(columns::Spot::Divider(3)), "and the last one has a divider");
    extras::change(|e| e.fitted = false);
    assert!((me.widths.borrow().iter().sum::<f64>() - 900.0).abs() < 1.0);

    assert_eq!(me.glides(), anim::enabled(), "on from the start, if Ubuntu moves at all");
    extras::change(|e| e.smooth = false);
    assert!(!me.glides());
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_kit::theme;

    #[test]
    fn every_other_row_is_a_little_different() {
        let p = theme::pal();
        assert_eq!(stripe(&p, 0), None);
        let odd = stripe(&p, 1).unwrap();
        assert!(odd != p.list && stripe(&p, 2).is_none() && stripe(&p, 3) == Some(odd));
    }
    #[test]
    fn a_badge_goes_by_the_ending() {
        let of = |name: &str| badge(&Entry { name: name.into(), ..Entry::default() });
        assert_eq!(of("a.PNG"), Some(Badge::Image));
        assert_eq!(of("film.tar.gz"), Some(Badge::Archive));
        assert_eq!((of("song.opus"), of("clip.mkv"), of("bill.pdf")), (Some(Badge::Audio), Some(Badge::Video), Some(Badge::Document)));
        assert_eq!((of("main.rs"), of("zip"), of(".zip")), (None, None, None));
        assert_eq!(badge(&Entry { name: "photos.zip".into(), folder: true, ..Entry::default() }), None);
        assert_eq!(badge(&Entry { name: "a.png".into(), link: Some("b.png".into()), ..Entry::default() }), None);
    }
    #[test]
    fn a_badge_stays_in_its_quarter() {
        for px in [48.0, 64.0, 96.0, 256.0] {
            let b = badge_at(&Rect::new(10.0, 20.0, px, px));
            assert!(b.x >= 10.0 + px / 2.0 && b.y >= 20.0 + px / 2.0 && b.right() <= 10.0 + px && b.bottom() <= 20.0 + px, "{px}: {b:?}");
            assert!((14.0..=22.0).contains(&b.w), "{px}: {b:?}");
        }
    }
    #[test]
    fn a_name_that_fits_leaves_the_rest_empty() {
        let mut w = [470.0, 150.0, 140.0, 90.0];
        snug(&mut w, Some(0), 330.0);
        assert_eq!(w, [330.0, 150.0, 140.0, 90.0]);
        snug(&mut w, Some(0), 600.0);
        assert_eq!(w[0], 330.0, "never wider than there is room for");
        snug(&mut w, None, 10.0);
        snug(&mut w, Some(0), 0.0);
        assert_eq!(w, [330.0, 150.0, 140.0, 90.0]);
    }
}
