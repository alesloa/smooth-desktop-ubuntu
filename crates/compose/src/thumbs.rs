//! Live pictures of other windows, drawn by the shell on top of everything else in ours.
use crate::comp::pictures;
use serde_json::{json, Value};
use smooth_shapes::Rect;
use std::time::Duration;

pub struct Thumbs {
    win: isize,
    /// The last list that was asked for. The extension leaves out windows that are gone.
    wanted: Vec<(isize, Rect)>,
    /// There may be some that still fade.
    there: bool,
}

/// How new pictures come and old ones go: together with the glass they are on.
#[derive(Clone, Copy, Default)]
pub struct Coming {
    pub wait: Duration,
    pub time: Duration,
    /// They open out of this point, from this part of their size, in this time.
    pub zoom: Option<((f32, f32), f32, Duration)>,
    /// How long the ones before them take to fade.
    pub out: Duration,
}
/// The way of the glass: the point it holds on to at its goal, and where that point is until then,
/// as `(seconds, x, y)` with position and speed.
#[derive(Clone, Default)]
pub struct Path {
    pub to: (f32, f32),
    pub steps: Vec<(f32, (f32, f32), (f32, f32))>,
}

impl Thumbs {
    pub fn new(win: isize) -> Thumbs {
        Thumbs { win, wanted: vec![], there: false }
    }
    /// Whether the pictures can still be seen. The shell paints them itself, so nothing takes them away.
    pub fn healthy(&self) -> bool {
        true
    }
    /// Whether this exact list is on show already.
    pub fn shows(&self, list: &[(isize, Rect)]) -> bool {
        self.wanted == list
    }
    /// Start over with the next preview, after the screens have changed.
    pub fn recover(&mut self) {
        self.clear();
    }
    /// Show exactly these windows at these places, in pixels of our window. All of them, also those on their way out,
    /// travel along with the glass. One that has only moved is moved: starting over makes it blink.
    pub fn show(&mut self, list: &[(isize, Rect)], radius: f32, how: Coming, path: &Path) {
        if self.shows(list) {
            return;
        }
        // Where the point would be without the way is its goal, so only the distance to that counts.
        let steps: Vec<Value> = match path.steps.len() {
            0 | 1 => vec![],
            _ => path.steps.iter().map(|(t, at, v)| json!([t, at.0 - path.to.0, at.1 - path.to.1, v.0, v.1])).collect(),
        };
        let mut tell = json!({ "wait": how.wait.as_secs_f32(), "time": how.time.as_secs_f32(), "out": how.out.as_secs_f32(), "to": [path.to.0, path.to.1], "steps": steps });
        if let Some((at, from, time)) = how.zoom {
            tell["zoom"] = json!([at.0, at.1, from, time.as_secs_f32()]);
        }
        pictures(self.win, radius, list.iter().map(|(w, r)| json!([w, r.x, r.y, r.w, r.h])).collect(), tell);
        self.there = true;
        self.wanted.clear();
        self.wanted.extend_from_slice(list);
    }
    /// Whether any of these windows is on show.
    pub fn any(&self, list: &[(isize, Rect)]) -> bool {
        self.wanted.iter().any(|w| list.iter().any(|l| l.0 == w.0))
    }
    /// Fade out, together with the glass if that leaves too and shrinks to this part of its size. What has faded goes by itself.
    pub fn leave(&mut self, time: Duration, size: Option<f32>) {
        if !self.wanted.is_empty() {
            self.wanted.clear();
            pictures(self.win, 0.0, vec![], json!({ "out": time.as_secs_f32(), "size": size }));
        }
    }
    /// Take all away at once, also what still fades.
    pub fn clear(&mut self) {
        self.wanted.clear();
        if std::mem::take(&mut self.there) {
            pictures(self.win, 0.0, vec![], json!({}));
        }
    }
}

impl Drop for Thumbs {
    fn drop(&mut self) {
        self.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::comp::listen;
    use smooth_shapes::rect;

    #[test]
    fn says_only_what_is_new_and_clears_up() {
        listen::start();
        let (a, b) = ([(1, rect(0.0, 0.0, 100.0, 60.0))], [(2, rect(0.0, 0.0, 100.0, 60.0))]);
        let (how, path) = (Coming { time: Duration::from_millis(500), zoom: Some(((5.0, 6.0), 0.5, Duration::from_secs(1))), ..Default::default() }, Path::default());
        let mut t = Thumbs::new(7);
        t.show(&a, 9.0, how, &path);
        assert!(t.shows(&a) && !t.shows(&b) && t.any(&a) && !t.any(&b));
        t.show(&a, 9.0, how, &path);
        let tell = json!({ "wait": 0.0, "time": 0.5, "out": 0.0, "to": [0.0, 0.0], "steps": [], "zoom": [5.0, 6.0, 0.5, 1.0] });
        assert_eq!(listen::ops(), [json!(["pictures", 7, 9.0, [[1, 0.0, 0.0, 100.0, 60.0]], tell])]);
        t.leave(Duration::from_millis(250), Some(0.5));
        t.leave(Duration::from_millis(250), None);
        assert!(!t.any(&a) && t.shows(&[]));
        drop(t);
        assert_eq!(listen::ops(), [json!(["pictures", 7, 0.0, [], { "out": 0.25, "size": 0.5 }]), json!(["pictures", 7, 0.0, [], {}])]);
    }
    #[test]
    fn a_way_is_told_from_its_goal() {
        listen::start();
        let path = Path { to: (100.0, 50.0), steps: vec![(0.0, (90.0, 50.0), (400.0, 0.0)), (0.025, (100.0, 50.0), (0.0, 0.0))] };
        Thumbs::new(7).show(&[(1, rect(0.0, 0.0, 100.0, 60.0))], 9.0, Coming::default(), &path);
        assert_eq!(listen::ops()[0][4]["steps"][0], json!([0.0, -10.0, 0.0, 400.0, 0.0]));
    }
}
