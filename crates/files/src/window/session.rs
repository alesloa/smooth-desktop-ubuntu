//! The tabs of the last time.
use super::{trail, Target, Win};
use serde::{Deserialize, Serialize};
use smooth_fs::Location;
use std::path::Path;
use std::rc::Rc;

const FILE: &str = "files-tabs.toml";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Side {
    pub active: usize,
    pub tabs: Vec<String>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    /// How much of the window the left side has.
    pub share: f32,
    pub side: Vec<Side>,
}

pub fn of(win: &Win) -> Saved {
    let side = win
        .halves
        .borrow()
        .iter()
        .map(|h| {
            let tabs = h
                .tabs
                .borrow()
                .iter()
                .map(|t| {
                    // A search is not searched again: the place it began in comes back.
                    let under = t.under.borrow().clone();
                    under.unwrap_or_else(|| t.place()).address()
                })
                .collect();
            Side { active: h.active.get(), tabs }
        })
        .collect();
    Saved { share: win.share.get(), side }
}
pub fn save(win: &Rc<Win>) {
    smooth_kit::store::save(FILE, &of(win));
}
pub fn load() -> Saved {
    smooth_kit::store::load(FILE)
}
/// What is there no longer is left out. On a thread.
pub fn targets(s: Saved) -> (f32, Vec<(usize, Vec<Target>)>) {
    let sides = s
        .side
        .into_iter()
        .map(|side| {
            let all: Vec<_> = side
                .tabs
                .iter()
                .enumerate()
                .filter_map(|(i, t)| match trail::settle(Location::parse(t, Path::new("/"))?) {
                    trail::Goal::Go(at) => Some((i, Target::new(at))),
                    _ => None,
                })
                .collect();
            let active = all.iter().position(|(i, _)| *i >= side.active).unwrap_or(all.len().saturating_sub(1));
            (active, all.into_iter().map(|(_, t)| t).collect::<Vec<_>>())
        })
        .filter(|(_, t)| !t.is_empty())
        .collect();
    (s.share, sides)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_of_folders_that_are_gone_are_left_out() {
        let side = |active, tabs: &[&str]| Side { active, tabs: tabs.iter().map(|s| s.to_string()).collect() };
        let s = Saved { share: 0.4, side: vec![side(2, &["/", "/not/there", "trash:"]), side(0, &["/not/there"])] };
        let text = toml(&s);
        assert!(text.contains("share"), "{text}");
        let (share, all) = targets(s);
        assert_eq!((share, all), (0.4, vec![(1, vec![Target::new(Location::Folder("/".into())), Target::new(Location::Trash)])]));
    }
    fn toml(s: &Saved) -> String {
        format!("{s:?}")
    }
}
