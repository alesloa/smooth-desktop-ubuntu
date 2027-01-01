//! Taking back what jobs did, for all windows together. Main thread.

/// What would be taken back, such as `Undo move of 3 items`.
pub fn undo_text() -> Option<String> {
    None
}
pub fn redo_text() -> Option<String> {
    None
}
/// As a job, shown like any other. Gives back what is there again.
pub async fn undo() -> crate::ops::Outcome {
    Default::default()
}
pub async fn redo() -> crate::ops::Outcome {
    Default::default()
}
