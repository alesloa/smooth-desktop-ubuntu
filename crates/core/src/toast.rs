//! What a notification shows beside its words.

/// A picture, usually of whoever wrote them.
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub path: String,
    pub round: bool,
}
