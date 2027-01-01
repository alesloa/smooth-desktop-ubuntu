//! How long the last start took.

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Boot {
    /// Seconds: firmware, loader, kernel, system, session.
    pub parts: Vec<(&'static str, f32)>,
    pub all: f32,
    /// The services that took longest, in seconds.
    pub slowest: Vec<(String, f32)>,
}
pub fn last() -> Option<Boot> {
    None
}
