//! `smooth-files [--select FILE…] [--new-window] [FOLDER…]`
fn main() -> smooth_kit::glib::ExitCode {
    smooth_kit::run("io.github.alesloa.Smooth.Files", files::window::open)
}
