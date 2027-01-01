//! `smooth-tasks [PAGE]`
fn main() -> smooth_kit::glib::ExitCode {
    smooth_kit::run("io.github.alesloa.Smooth.Tasks", tasks::app::open)
}
