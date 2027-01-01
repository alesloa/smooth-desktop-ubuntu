//! Where everything on the page Performance goes. Plain numbers, as in the original, so that it can be tested.
use super::items::Form;
use super::paint::Area;

/// What the right side has to hold.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Has {
    pub form: Form,
    pub graphs: usize,
    pub parts: bool,
    pub stats: usize,
    pub facts: usize,
    /// Only the graphs, without the list and the numbers.
    pub summary: bool,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sheet {
    pub graph: Area,
    pub parts_y: i32,
    pub stats: Vec<Area>,
    pub facts: Vec<Area>,
    pub key_w: i32,
    pub height: i32,
}
const COLS: i32 = 2;

/// `w` is the room beside the margins, `view` the height that can be seen at once.
pub fn sheet(w: i32, view: i32, has: Has) -> Sheet {
    if has.summary {
        return Sheet { graph: (0, 56, w, (view - 78).max(60)), height: view.max(138), ..Sheet::default() };
    }
    let (share, least) = match has.form {
        Form::Single => (0.50, 160),
        Form::Stack => (0.50, 180),
        Form::Grid | Form::Tiles => (0.56, 210),
    };
    let block = ((f64::from(view) * share).round() as i32).max(least);
    let parts_y = 56 + block + 30;
    let stats_y = if has.parts { parts_y + 22 + 28 + 18 } else { parts_y };
    let gap = 20;
    let col = 200.min(((w - (COLS - 1) * gap) / COLS).max(110));
    let rows = (has.stats as i32 + COLS - 1) / COLS;
    let stats_end = if rows == 0 { stats_y } else { stats_y + (rows - 1) * 66 + 48 };
    // The facts go right of the numbers when there is room, otherwise below them.
    let beside_x = COLS * (col + gap) + 40;
    let beside = w - beside_x >= 380;
    let (fx, fy) = if beside { (beside_x.max(w - 520), stats_y) } else { (0, if rows == 0 { stats_y } else { stats_end + 18 }) };
    let end = if beside { fx - 12 } else { w };
    let stats = (0..has.stats as i32).map(|i| (i % COLS * (col + gap), stats_y + i / COLS * 66)).map(|(x, y)| (x, y, (col + gap - 6).min(end - x), 48)).collect();
    let facts = (0..has.facts as i32).map(|i| (fx, fy + i * 22, w - fx, 22)).collect();
    Sheet { graph: (0, 56, w, block), parts_y, stats, facts, key_w: 230.min(((w - fx) * 3 / 5).max(80)), height: stats_end.max(fy + has.facts as i32 * 22) + 12 }
}

/// The areas of `n` graphs with their labels inside `w`×`h`.
pub fn graphs(form: Form, n: usize, w: i32, h: i32) -> Vec<Area> {
    let n = n as i32;
    let gap = 10;
    match form {
        Form::Single => vec![(0, 0, w, h)],
        Form::Stack if n < 2 => vec![(0, 0, w, h)],
        Form::Stack => {
            let first = (f64::from(h) * 0.62) as i32;
            vec![(0, 0, w, first - gap / 2), (0, first + gap / 2, w, h - first - gap / 2)]
        }
        Form::Grid | Form::Tiles => {
            let (cols, gap) = if form == Form::Grid { (2.min(n).max(1), gap) } else { (tile_cols(n, w, h), 4) };
            let rows = (n + cols - 1) / cols.max(1);
            let (cw, ch) = ((w - gap * (cols - 1)) / cols, (h - gap * (rows - 1)) / rows.max(1));
            (0..n).map(|i| (i % cols * (cw + gap), i / cols * (ch + gap), cw, ch)).collect()
        }
    }
}
/// How many columns `n` tiles take in `w`×`h`: as many as bring them closest to a square. 8 threads in a wide area are 4×2.
pub fn tile_cols(n: i32, w: i32, h: i32) -> i32 {
    if n <= 1 || w <= 0 || h <= 0 {
        return 1;
    }
    // How far from a square, and a little for each empty place: without that four would stand as 3 and 1.
    let score = |c: i32| {
        let rows = (n + c - 1) / c;
        let (tw, th) = (f64::from(w) / f64::from(c), f64::from(h) / f64::from(rows));
        (tw / th).max(th / tw) + 0.35 * f64::from(c * rows - n)
    };
    (1..=n).min_by(|a, b| score(*a).total_cmp(&score(*b))).unwrap_or(1)
}

/// The lines of a device in the list, as top and height: the title, and as many of its `details` as fit. With many
/// devices each of them is lower than 76.
pub fn item_lines(h: i32, details: usize) -> Vec<(i32, i32)> {
    if h >= 66 {
        return [(10, 20), (30, 18), (46, 18)].into_iter().take(1 + details).collect();
    }
    let (title, line) = (20, 17);
    let n = ((h - title) / line).clamp(0, details as i32);
    let top = ((h - title - n * line) / 2).max(0);
    std::iter::once((top, title.min(h))).chain((0..n).map(|i| (top + title + i * line, line))).collect()
}
/// The width of the label on the left and of the one on the right in `w`: each what it needs, or its share.
pub fn split(w: i32, left: i32, right: i32, gap: i32) -> (i32, i32) {
    let room = (w - gap).max(0);
    let l = if left + right <= room || right <= room / 2 {
        room - right
    } else if left <= room / 2 {
        left
    } else {
        room / 2
    };
    (l, room - l)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_lines_never_leave_their_item() {
        for h in 20..=76 {
            for details in 0..=2 {
                let lines = item_lines(h, details);
                assert!((1..=1 + details).contains(&lines.len()));
                assert!(lines.iter().all(|&(t, lh)| t >= 0 && t + lh <= h), "h={h}: {lines:?}");
                if h < 66 {
                    assert!(lines.windows(2).all(|w| w[0].0 + w[0].1 <= w[1].0), "lines overlap at h={h}");
                }
            }
        }
        assert_eq!([76, 66, 60, 54, 50, 37, 30].map(|h| item_lines(h, 2).len()), [3, 3, 3, 3, 2, 2, 1]);
    }
    #[test]
    fn tiles_stay_close_to_square() {
        for ((n, w, h), cols) in [((8, 1200, 600), 4), ((4, 1200, 600), 2), ((1, 1200, 600), 1), ((2, 1200, 600), 2), ((4, 300, 1200), 1), ((5, 0, 0), 1)] {
            assert_eq!(tile_cols(n, w, h), cols, "{n} in {w}x{h}");
        }
        for n in 1..=64 {
            let all = graphs(Form::Tiles, n, 720, 340);
            assert_eq!(all.len(), n);
            assert!(all.iter().all(|a| a.0 >= 0 && a.1 >= 0 && a.0 + a.2 <= 720 && a.1 + a.3 <= 340 && a.2 > 0 && a.3 > 0), "{n}: {all:?}");
        }
    }
    #[test]
    fn facts_go_beside_the_numbers_when_there_is_room() {
        let has = Has { stats: 6, facts: 8, graphs: 1, ..Has::default() };
        let wide = sheet(1000, 600, has);
        assert_eq!((wide.facts[0].1, wide.facts[0].0), (wide.stats[0].1, 480));
        let slim = sheet(700, 600, has);
        assert!(slim.facts[0].0 == 0 && slim.facts[0].1 > slim.stats[5].1 + slim.stats[5].3);
        for w in 200..1600 {
            let s = sheet(w, 600, has);
            assert!(s.facts.iter().all(|a| a.0 + a.2 <= w && a.1 + a.3 <= s.height), "{w}");
            assert!(s.key_w < w);
        }
    }
    #[test]
    fn labels_share_a_line() {
        assert_eq!(split(490, 130, 210, 12), (268, 210));
        assert_eq!(split(200, 300, 40, 10), (150, 40));
        assert_eq!(split(200, 40, 300, 10), (40, 150));
        assert_eq!(split(200, 300, 300, 10), (95, 95));
    }
}
