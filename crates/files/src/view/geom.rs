//! Where everything is. Only numbers, so that it can be tested, and so that a folder with 50,000 files costs no more than
//! one with 50: nothing here goes through the files one by one.
use smooth_fs::prefs::View;
use std::ops::Range;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}
impl Rect {
    pub const fn new(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect { x, y, w, h }
    }
    /// Between two corners, whichever way round they are.
    pub fn between(a: (f64, f64), b: (f64, f64)) -> Rect {
        Rect::new(a.0.min(b.0), a.1.min(b.1), (a.0 - b.0).abs(), (a.1 - b.1).abs())
    }
    pub fn right(&self) -> f64 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f64 {
        self.y + self.h
    }
    pub fn has(&self, x: f64, y: f64) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    pub fn meets(&self, o: &Rect) -> bool {
        self.right() > o.x && self.x < o.right() && self.bottom() > o.y && self.y < o.bottom()
    }
    pub fn inset(&self, x: f64, y: f64) -> Rect {
        Rect::new(self.x + x, self.y + y, (self.w - 2.0 * x).max(0.0), (self.h - 2.0 * y).max(0.0))
    }
}

/// The room between things, normal or compact.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Space {
    pub row: f64,
    pub list_row: f64,
    pub gap_x: f64,
    pub gap_y: f64,
    pub label: f64,
}
pub const NORMAL: Space = Space { row: 31.0, list_row: 28.0, gap_x: 12.0, gap_y: 6.0, label: 4.0 };
pub const COMPACT: Space = Space { row: 28.0, list_row: 24.0, gap_x: 6.0, gap_y: 2.0, label: 2.0 };

/// The height of a heading, and what is free left of the first cell.
pub const HEAD: f64 = 36.0;
pub const LEFT: f64 = 2.0;

/// What the layout is made from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Form {
    pub view: View,
    /// The side of a picture.
    pub zoom: f64,
    /// What can be seen, without the titles of the columns.
    pub w: f64,
    pub h: f64,
    /// A column of `List`.
    pub list_w: f64,
    /// A line of a name.
    pub line: f64,
    pub compact: bool,
}

/// A group with its heading. Without groups there is one, which has none.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Band {
    y: f64,
    head: f64,
    from: usize,
    len: usize,
    lines: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    Item(usize),
    Heading(usize),
    Nothing,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Go {
    Left,
    Right,
    Up,
    Down,
    PageUp,
    PageDown,
    First,
    Last,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub form: Form,
    /// A cell, with the room around it.
    pub cw: f64,
    pub ch: f64,
    cols: usize,
    /// Cells follow each other from top to bottom, then to the right.
    down: bool,
    bands: Vec<Band>,
    /// Everything.
    pub w: f64,
    pub h: f64,
    pub len: usize,
}

pub fn space(compact: bool) -> Space {
    if compact {
        COMPACT
    } else {
        NORMAL
    }
}

impl Plan {
    /// `groups` has the number of files in each group that is shown; `headed` says whether they have headings.
    pub fn new(form: Form, groups: &[usize], headed: bool) -> Plan {
        let s = space(form.compact);
        let (cw, ch) = match form.view {
            View::Details => (form.w, s.row),
            View::List => (form.list_w, s.list_row),
            View::Icons => ((form.zoom + 24.0).max(88.0) + s.gap_x, form.zoom + 4.0 + 2.0 * form.line + s.label + s.gap_y),
        };
        let across = if form.view == View::Details { 1 } else { (((form.w - LEFT) / cw.max(1.0)).floor() as usize).max(1) };
        let down = form.view == View::List;
        let len = groups.iter().sum();
        let (mut bands, mut y, mut from) = (Vec::with_capacity(groups.len()), 0.0, 0);
        let (mut w, head) = (form.w, if headed { HEAD } else { 0.0 });
        for &n in groups {
            // Alone it fills the height and goes on to the right.
            let lines = if down && !headed { (((form.h - 4.0) / ch).floor() as usize).max(1) } else { n.div_ceil(across) };
            bands.push(Band { y, head, from, len: n, lines });
            if down && !headed {
                w = w.max(LEFT + n.div_ceil(lines) as f64 * cw);
                y += form.h;
            } else {
                y += head + lines as f64 * ch;
            }
            from += n;
        }
        // The last row is not glued to the edge.
        let foot = if down && !headed || len == 0 { 0.0 } else { 6.0 };
        Plan { form, cw, ch, cols: across, down, bands, w, h: y + foot, len }
    }
    /// `List` without groups is turned to the side.
    pub fn sideways(&self) -> bool {
        self.down && self.bands.iter().all(|b| b.head == 0.0)
    }

    fn band_of(&self, i: usize) -> Option<&Band> {
        let k = self.bands.partition_point(|b| b.from <= i);
        // Empty ones begin where the next one does.
        self.bands[..k].iter().rev().find(|b| b.len > 0).filter(|b| i < b.from + b.len)
    }
    /// The last one that begins above `y`.
    fn band_at(&self, y: f64) -> Option<usize> {
        self.bands.partition_point(|b| b.y <= y).checked_sub(1)
    }
    fn cell(&self, b: &Band, i: usize) -> (usize, usize) {
        let k = i - b.from;
        if self.down {
            (k / b.lines.max(1), k % b.lines.max(1))
        } else {
            (k % self.cols, k / self.cols)
        }
    }
    fn index(&self, b: &Band, col: usize, line: usize) -> Option<usize> {
        let k = if self.down { (line < b.lines).then(|| col * b.lines + line)? } else { (col < self.cols).then(|| line * self.cols + col)? };
        (k < b.len).then_some(b.from + k)
    }
    fn columns(&self, b: &Band) -> usize {
        if self.down {
            b.len.div_ceil(b.lines.max(1))
        } else {
            self.cols
        }
    }

    /// All of the place a file has.
    pub fn rect(&self, i: usize) -> Rect {
        let Some(b) = self.band_of(i) else { return Rect::default() };
        let (col, line) = self.cell(b, i);
        let left = if self.form.view == View::Details { 0.0 } else { LEFT };
        Rect::new(left + col as f64 * self.cw, b.y + b.head + line as f64 * self.ch, self.cw, self.ch)
    }
    /// What lights up. The room around it belongs to nobody.
    pub fn card(&self, i: usize) -> Rect {
        self.card_in(self.rect(i))
    }
    fn card_in(&self, r: Rect) -> Rect {
        match self.form.view {
            View::Details | View::Icons => r.inset(6.0, 2.0),
            View::List => r.inset(3.0, 1.0),
        }
    }
    pub fn heading(&self, g: usize) -> Rect {
        self.bands.get(g).map_or(Rect::default(), |b| Rect::new(0.0, b.y, self.form.w, b.head))
    }
    /// The headings that can be seen in `r`.
    pub fn headings(&self, r: &Rect) -> Range<usize> {
        let to = self.bands.partition_point(|b| b.y < r.bottom());
        let from = self.bands.partition_point(|b| b.y + b.head <= r.y);
        from.min(to)..to
    }
    pub fn hit(&self, x: f64, y: f64) -> Hit {
        let Some(g) = self.band_at(y) else { return Hit::Nothing };
        let b = &self.bands[g];
        if b.head > 0.0 && y < b.y + b.head {
            return Hit::Heading(g);
        }
        let left = if self.form.view == View::Details { 0.0 } else { LEFT };
        if x < left {
            return Hit::Nothing;
        }
        let (col, line) = (((x - left) / self.cw) as usize, ((y - b.y - b.head) / self.ch) as usize);
        match self.index(b, col, line) {
            Some(i) if self.card(i).has(x, y) => Hit::Item(i),
            _ => Hit::Nothing,
        }
    }
    /// Every file whose place, or with `cards` whose card, is touched by `r`.
    pub fn each_in(&self, r: &Rect, cards: bool, mut f: impl FnMut(usize)) {
        let left = if self.form.view == View::Details { 0.0 } else { LEFT };
        let start = self.bands.partition_point(|b| b.y + b.head + b.lines as f64 * self.ch <= r.y);
        for b in self.bands[start..].iter().take_while(|b| b.y < r.bottom().max(r.y + 0.1)) {
            let top = b.y + b.head;
            let cut = |v: f64, size: f64, max: usize| ((v / size).floor().max(0.0) as usize).min(max);
            let lines = cut(r.y - top, self.ch, b.lines)..cut(r.bottom() - top, self.ch, b.lines.saturating_sub(1)) + 1;
            let n = self.columns(b);
            let cols = cut(r.x - left, self.cw, n)..cut(r.right() - left, self.cw, n.saturating_sub(1)) + 1;
            if r.bottom() < top {
                continue;
            }
            let mut one = |col, line| {
                if let Some(i) = self.index(b, col, line) {
                    if !cards || self.card(i).meets(&Rect::new(r.x, r.y, r.w.max(0.1), r.h.max(0.1))) {
                        f(i)
                    }
                }
            };
            if self.down {
                cols.for_each(|c| lines.clone().for_each(|l| one(c, l)));
            } else {
                lines.for_each(|l| cols.clone().for_each(|c| one(c, l)));
            }
        }
    }
    /// The one that is closest to a point.
    pub fn near(&self, x: f64, y: f64) -> Option<usize> {
        let g = self.band_at(y).unwrap_or(0);
        let b = self.bands.get(g..)?.iter().find(|b| b.len > 0).or_else(|| self.bands[..g].iter().rev().find(|b| b.len > 0))?;
        let line = (((y - b.y - b.head) / self.ch).floor().max(0.0) as usize).min(b.lines.saturating_sub(1));
        let col = (((x - LEFT) / self.cw).floor().max(0.0) as usize).min(self.columns(b).saturating_sub(1));
        Some(self.index(b, col, line).unwrap_or(b.from + b.len - 1))
    }
    /// Where a key goes from `i`. `None`: this view has nothing there.
    pub fn go(&self, i: usize, to: Go) -> Option<usize> {
        let last = self.len.checked_sub(1)?;
        let b = self.band_of(i)?;
        let (col, line) = self.cell(b, i);
        let r = self.rect(i);
        let mid = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        match (to, self.down) {
            (Go::First, _) => Some(0),
            (Go::Last, _) => Some(last),
            (Go::Left, false) | (Go::Up, true) => (self.form.view != View::Details).then(|| i.saturating_sub(1)),
            (Go::Right, false) | (Go::Down, true) => (self.form.view != View::Details).then(|| (i + 1).min(last)),
            (Go::Up, false) => {
                if line > 0 {
                    return self.index(b, col, line - 1);
                }
                let above = self.bands.iter().rev().find(|o| o.len > 0 && o.from < b.from)?;
                self.index(above, col, above.lines - 1).or(Some(above.from + above.len - 1))
            }
            (Go::Down, false) => {
                if line + 1 < b.lines {
                    return self.index(b, col, line + 1).or(Some(b.from + b.len - 1));
                }
                let below = self.bands.iter().find(|o| o.len > 0 && o.from > b.from)?;
                self.index(below, col, 0).or(Some(below.from + below.len - 1))
            }
            (Go::Left, true) => self.index(b, col.checked_sub(1)?, line),
            (Go::Right, true) => (col + 1 < self.columns(b)).then(|| self.index(b, col + 1, line).unwrap_or(b.from + b.len - 1)),
            (Go::PageUp | Go::PageDown, _) => {
                let way = if to == Go::PageUp { -1.0 } else { 1.0 };
                if self.sideways() {
                    let page = ((self.form.w / self.cw).floor() - 1.0).max(1.0) * self.cw;
                    self.near(mid.0 + way * page, mid.1)
                } else {
                    let page = ((self.form.h / self.ch).floor() - 1.0).max(1.0) * self.ch;
                    self.near(mid.0, mid.1 + way * page)
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(view: View) -> Form {
        Form { view, zoom: 96.0, w: 850.0, h: 480.0, list_w: 220.0, line: 17.0, compact: false }
    }
    fn seen(p: &Plan, r: Rect, cards: bool) -> Vec<usize> {
        let mut v = vec![];
        p.each_in(&r, cards, |i| v.push(i));
        v
    }

    #[test]
    fn icons_have_the_cells_of_the_original() {
        let p = Plan::new(form(View::Icons), &[13], false);
        assert_eq!((p.cw, p.cols), (132.0, 6));
        assert_eq!(p.rect(6).y, p.ch);
        assert_eq!(p.hit(68.0, 50.0), Hit::Item(0));
        assert_eq!(p.hit(68.0, p.ch * 2.0 + 50.0), Hit::Item(12));
        assert_eq!(p.hit(200.0, p.ch * 2.0 + 50.0), Hit::Nothing, "behind the last one");
        assert_eq!(p.hit(LEFT + 2.0, 50.0), Hit::Nothing, "between two cards");
    }
    #[test]
    fn every_place_leads_back_to_its_file() {
        for view in [View::Details, View::List, View::Icons] {
            for (groups, headed) in [(vec![57], false), (vec![5, 0, 23, 1, 28], true)] {
                let p = Plan::new(form(view), &groups, headed);
                for i in 0..57 {
                    let c = p.card(i);
                    assert_eq!(p.hit(c.x + c.w / 2.0, c.y + c.h / 2.0), Hit::Item(i), "{view:?} {groups:?}");
                    assert_eq!(p.near(c.x + c.w / 2.0, c.y + c.h / 2.0), Some(i));
                }
                assert_eq!(seen(&p, Rect::new(0.0, 0.0, 1e9, 1e9), true).len(), 57, "{view:?}");
            }
        }
    }
    #[test]
    fn only_what_is_seen_is_visited() {
        let p = Plan::new(form(View::Details), &[50_000], false);
        let v = seen(&p, Rect::new(0.0, 31.0 * 20_000.0 + 5.0, 850.0, 480.0), false);
        assert_eq!((v[0], v.len()), (20_000, 16));
        let p = Plan::new(form(View::List), &[50_000], false);
        assert!(p.sideways());
        assert!(seen(&p, Rect::new(220.0 * 1000.0, 0.0, 850.0, 480.0), false).len() <= 17 * 5);
    }
    #[test]
    fn a_band_that_shrinks_lets_go_of_rows() {
        let p = Plan::new(form(View::Details), &[8], false);
        assert_eq!(seen(&p, Rect::between((0.0, 1.0), (200.0, 31.0 * 3.0 + 5.0)), true), [0, 1, 2, 3]);
        assert_eq!(seen(&p, Rect::between((0.0, 1.0), (200.0, 5.0)), true), [0]);
        assert_eq!(seen(&p, Rect::between((0.0, 31.0), (0.0, 31.0)), true), [] as [usize; 0], "between two rows");
    }
    #[test]
    fn keys_cross_the_groups() {
        let p = Plan::new(form(View::Icons), &[8, 0, 3], true);
        assert_eq!(p.go(1, Go::Down), Some(7));
        assert_eq!(p.go(4, Go::Down), Some(7), "nothing below it: the last one of the group");
        assert_eq!(p.go(7, Go::Down), Some(9));
        assert_eq!(p.go(10, Go::Up), Some(7), "the group above ends earlier");
        assert_eq!(p.go(7, Go::Right), Some(8));
        assert_eq!(p.go(10, Go::Down), None);
        assert_eq!(p.go(0, Go::Up), None);
        let p = Plan::new(form(View::Details), &[100], false);
        assert_eq!((p.go(3, Go::Left), p.go(3, Go::Down), p.go(0, Go::PageDown), p.go(99, Go::PageUp)), (None, Some(4), Some(14), Some(85)));
        let p = Plan::new(form(View::List), &[40], false);
        assert_eq!((p.go(3, Go::Right), p.go(3, Go::Down), p.go(20, Go::Left), p.go(30, Go::Right)), (Some(20), Some(4), Some(3), Some(39)));
    }
    #[test]
    fn headings_are_found() {
        let p = Plan::new(form(View::Details), &[2, 0, 30], true);
        assert_eq!(p.hit(50.0, 10.0), Hit::Heading(0));
        assert_eq!(p.hit(50.0, HEAD + 62.0 + 5.0), Hit::Heading(1), "a folded one");
        assert_eq!(p.headings(&Rect::new(0.0, 0.0, 850.0, 480.0)), 0..3);
        assert_eq!(p.headings(&Rect::new(0.0, 400.0, 850.0, 480.0)), 3..3);
    }
}
