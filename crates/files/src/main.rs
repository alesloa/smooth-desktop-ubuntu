//! `smooth-files [--select FILE…] [--new-window] [--service] [FOLDER…]`, and `smooth-files --as-admin JOB SUM`, which `pkexec`
//! starts and which never shows a window.
use smooth_kit::glib::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|a| a == "--as-admin") {
        let code = args.next().zip(args.next()).map_or(2, |(job, sum)| smooth_fs::ops::as_admin(job.as_ref(), &sum.to_string_lossy()));
        return ExitCode::from(code.clamp(0, 255) as u8);
    }
    smooth_kit::run("io.github.alesloa.Smooth.Files", files::window::open)
}
