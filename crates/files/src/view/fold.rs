//! In the table the keys reach the headings of the groups too, and fold them: as in the tree of a file manager.
use super::geom::Go;
use super::model::Section;
use super::Inner;
use smooth_fs::prefs::View;
use smooth_kit::gtk::gdk::Key;
use std::rc::Rc;

/// What has the focus: a file or a heading, by their numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Spot {
    File(usize),
    Head(usize),
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    To(Spot),
    /// Folds this group, or unfolds it.
    Turn(usize),
    /// The key is for a heading, but there is nothing to do.
    Stay,
}

/// Nothing where the key does the same as without groups. No way to go is Enter or the space bar.
fn step(all: &[Section], at: Spot, go: Option<Go>) -> Option<Step> {
    let head = |g: usize| Step::To(Spot::Head(g));
    let file = |i: usize| Step::To(Spot::File(i));
    match at {
        Spot::File(i) => {
            let g = all.iter().position(|s| (s.from..s.from + s.len).contains(&i))?;
            match go? {
                Go::Left => Some(head(g)),
                Go::Up if i == all[g].from => Some(head(g)),
                Go::Down if i + 1 == all[g].from + all[g].len && g + 1 < all.len() => Some(head(g + 1)),
                _ => None,
            }
        }
        Spot::Head(g) => {
            let one = all.get(g)?;
            let open = one.len > 0;
            Some(match go {
                None => Step::Turn(g),
                Some(Go::Left) if open => Step::Turn(g),
                Some(Go::Right) if !open => Step::Turn(g),
                Some(Go::Right) => file(one.from),
                Some(Go::Down) if open => file(one.from),
                Some(Go::Down) if g + 1 < all.len() => head(g + 1),
                Some(Go::Up) if g > 0 => match &all[g - 1] {
                    s if s.len > 0 => file(s.from + s.len - 1),
                    _ => head(g - 1),
                },
                Some(Go::Left | Go::Up | Go::Down) => Step::Stay,
                Some(_) => return None,
            })
        }
    }
}

impl Inner {
    /// The heading that has the focus. A file that gets it takes it away.
    pub(super) fn on_heading(&self) -> Option<usize> {
        let key = self.heading.get().filter(|_| self.chosen.borrow().focus.is_none())?;
        self.shown.borrow().sections.iter().position(|s| s.key == key)
    }
    /// Whether the key was for a heading.
    pub(super) fn heading_key(self: &Rc<Self>, k: Key) -> bool {
        let go = match k {
            Key::Up | Key::KP_Up => Some(Go::Up),
            Key::Down | Key::KP_Down => Some(Go::Down),
            Key::Left | Key::KP_Left => Some(Go::Left),
            Key::Right | Key::KP_Right => Some(Go::Right),
            Key::Return | Key::KP_Enter | Key::space => None,
            _ => return false,
        };
        let on = self.on_heading();
        if self.look.borrow().view != View::Details && on.is_none() {
            return false;
        }
        let what = {
            let shown = self.shown.borrow();
            let file = || self.chosen.borrow().focus.and_then(|f| shown.find(f)).map(Spot::File);
            on.map(Spot::Head).or_else(file).and_then(|at| step(&shown.sections, at, go))
        };
        match what {
            None => return false,
            Some(Step::Stay) => {}
            Some(Step::Turn(g)) => {
                self.fold(g);
                self.rows.soon(self);
            }
            Some(Step::To(Spot::Head(g))) => {
                self.heading.set(self.shown.borrow().sections.get(g).map(|s| s.key));
                self.choose(|c, _| *c = Default::default());
                let place = self.plan.borrow().heading(g);
                self.reveal_place(place, true);
            }
            Some(Step::To(Spot::File(i))) => {
                let Some(id) = self.shown.borrow().items.get(i).map(|i| i.id) else { return true };
                self.choose(|c, _| c.only(id));
                self.reveal(i, true);
            }
        }
        self.by_keys.set(true);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn groups(lens: &[(usize, usize)]) -> Vec<Section> {
        let mut from = 0;
        let one = |(k, (count, len)): (usize, &(usize, usize))| {
            from += len;
            Section { key: k as i64, title: String::new(), count: *count, from: from - len, len: *len }
        };
        lens.iter().enumerate().map(one).collect()
    }

    #[test]
    fn the_arrows_go_through_the_headings() {
        // Three files, a folded group of four, two files.
        let all = groups(&[(3, 3), (4, 0), (2, 2)]);
        let mut at = Spot::File(2);
        let mut way = vec![];
        while let Some(Step::To(to)) = step(&all, at, Some(Go::Down)) {
            way.push(to);
            at = to;
        }
        assert_eq!(way, [Spot::Head(1), Spot::Head(2), Spot::File(3)]);
        let up = |at| step(&all, at, Some(Go::Up));
        assert_eq!(up(Spot::File(3)), Some(Step::To(Spot::Head(2))));
        assert_eq!(up(Spot::Head(2)), Some(Step::To(Spot::Head(1))));
        assert_eq!(up(Spot::Head(1)), Some(Step::To(Spot::File(2))));
        assert_eq!(up(Spot::Head(0)), Some(Step::Stay));
        assert_eq!(up(Spot::File(1)), None, "within a group as ever");
    }
    #[test]
    fn left_folds_and_right_unfolds() {
        let all = groups(&[(3, 3), (4, 0)]);
        assert_eq!(step(&all, Spot::File(1), Some(Go::Left)), Some(Step::To(Spot::Head(0))));
        assert_eq!(step(&all, Spot::Head(0), Some(Go::Left)), Some(Step::Turn(0)));
        assert_eq!(step(&all, Spot::Head(0), Some(Go::Right)), Some(Step::To(Spot::File(0))));
        assert_eq!(step(&all, Spot::Head(1), Some(Go::Right)), Some(Step::Turn(1)));
        assert_eq!(step(&all, Spot::Head(1), Some(Go::Left)), Some(Step::Stay));
        for g in 0..2 {
            assert_eq!(step(&all, Spot::Head(g), None), Some(Step::Turn(g)), "Enter and the space bar");
        }
        assert_eq!(step(&all, Spot::File(1), None), None, "Enter opens a file");
        assert_eq!(step(&[], Spot::File(1), Some(Go::Left)), None, "no groups");
    }
}
