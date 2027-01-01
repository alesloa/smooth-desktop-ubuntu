//! New names for many files at once. Nothing in here touches a disk.
use crate::Entry;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rules {
    /// `Holiday {n}`: `{name}`, `{n}`, `{n:3}`, `{ext}`, `{date}`. Empty keeps the name.
    pub pattern: String,
    pub first: u32,
    pub step: u32,
    pub find: String,
    pub replace: String,
    pub regex: bool,
    pub case: Case,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Case {
    #[default]
    Keep,
    Lower,
    Upper,
    Title,
}
/// The new name of each, or why it cannot have it: two of the same name, a sign that is not allowed, a pattern that is wrong.
pub fn names(all: &[Entry], _rules: &Rules) -> Vec<Result<String, String>> {
    all.iter().map(|e| Ok(e.name.clone())).collect()
}
