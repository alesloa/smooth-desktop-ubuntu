//! Live pictures of other windows, drawn by the shell on top of everything else in ours.
use crate::comp::pictures;
use serde_json::json;
use smooth_shapes::Rect;

pub struct Thumbs {
    win: isize,
    /// The last list that was asked for. The extension leaves out windows that are gone.
    wanted: Vec<(isize, Rect)>,
}

impl Thumbs {
    pub fn new(win: isize) -> Thumbs {
        Thumbs { win, wanted: vec![] }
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
    /// Show exactly these windows at these places, in pixels of our window. Each is fitted inside its place.
    /// One that has only moved is moved: starting over makes it blink.
    pub fn show(&mut self, list: &[(isize, Rect)], radius: f32) {
        if self.shows(list) {
            return;
        }
        pictures(self.win, radius, list.iter().map(|(w, r)| json!([w, r.x, r.y, r.w, r.h])).collect());
        self.wanted.clear();
        self.wanted.extend_from_slice(list);
    }
    /// Whether any of these windows is on show.
    pub fn any(&self, list: &[(isize, Rect)]) -> bool {
        self.wanted.iter().any(|w| list.iter().any(|l| l.0 == w.0))
    }
    pub fn clear(&mut self) {
        self.show(&[], 0.0);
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
        let mut t = Thumbs::new(7);
        t.show(&a, 9.0);
        assert!(t.shows(&a) && !t.shows(&b) && t.any(&a) && !t.any(&b));
        t.show(&a, 9.0);
        assert_eq!(listen::ops(), [json!(["pictures", 7, 9.0, [[1, 0.0, 0.0, 100.0, 60.0]]])]);
        t.show(&b, 9.0);
        t.recover();
        assert!(!t.any(&b) && t.shows(&[]));
        drop(t);
        assert_eq!(listen::ops(), [json!(["pictures", 7, 9.0, [[2, 0.0, 0.0, 100.0, 60.0]]]), json!(["pictures", 7, 0.0, []])]);
    }
}
