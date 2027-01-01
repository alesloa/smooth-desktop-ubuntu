//! `smooth-tasks [PAGE]`, or `smooth-tasks --undo-profile` to bring back what the profile Game or Work has closed.
fn main() -> smooth_kit::glib::ExitCode {
    if std::env::args().any(|a| a == "--undo-profile") {
        return tasks::pages::profiles::undo();
    }
    smooth_kit::run("io.github.alesloa.Smooth.Tasks", tasks::app::open)
}
