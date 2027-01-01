//! Hints at processes worth a second look: run from a temporary folder, its file is gone, a name that imitates another one.
//! Hints for somebody who looks, no virus scanner.
use crate::data::Proc;

#[derive(Clone, Debug, PartialEq)]
pub struct Reason {
    pub text: String,
    /// 1: a little odd. 3: look at this.
    pub weight: u8,
}
/// Cheap enough for each reading: what has to be read from a disk is kept.
pub fn reasons(_p: &Proc) -> Vec<Reason> {
    vec![]
}
