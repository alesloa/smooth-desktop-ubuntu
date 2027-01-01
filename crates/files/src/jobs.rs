//! Progress of jobs, and the questions they have.
use smooth_kit::gtk;

/// Once, when the program starts: from then on every job is shown that takes longer than a moment.
pub fn start(_app: &gtk::Application) {}
/// Before something goes to the trash (if the settings say so) or is gone for good. `true` is yes.
pub async fn may_delete(_parent: &gtk::Window, _files: &[smooth_fs::Entry], _forever: bool) -> bool {
    false
}
