//! Smooth, a shell for Ubuntu.
mod acts;
mod app;
mod clips;
mod dress;
mod drop;
mod guard;
mod icons;
mod input;
mod install;
mod instead;
mod jobs;
mod layout;
mod overlay;
mod parts;
mod pick;
mod render;
mod search;
mod state;
mod surface;
mod take;
mod tools;
mod ui;
mod uia;
mod update;
mod views;
mod win;

use smooth_platform::{taskbar, util};
use std::time::{Duration, Instant};

const HELP: &str = "smooth [option]
  (nothing)     start, or open the settings of the running copy
  --try         start beside Ubuntu's own bar and dock: nothing is hidden, no keys are taken
  --quit        end the running copy
  --restore     end it even if it hangs, and bring Ubuntu's own bar and dock back, and the app that opened folders
  --install     copy Smooth, its file manager and its task manager to your programs, with menu entries and the GNOME extension
  --uninstall   remove all of that
  --version";

/// How long to wait for GNOME where there is nothing else to do.
const PATIENCE: Duration = Duration::from_secs(2);
/// How a copy tells the next one how many have lost GNOME right away.
const SHORT: &str = "SMOOTH_SHORT";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize| args.get(i).map_or("", |s| s.as_str());
    let first = arg(0);
    let end = |r: smooth_platform::Result<()>| {
        if let Err(e) = r {
            install::failed(&e);
            std::process::exit(1);
        }
    };
    smooth_core::i18n::set_language(util::system_look().language);
    match first {
        "" | "--try" => run(first == "--try"),
        "--render" => {
            if let Err(e) = render::run(&args[1..]) {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        "--guard" => guard::detach(arg(1).parse().unwrap_or(0)),
        "--watch" => guard::watch(arg(1).parse().unwrap_or(0)),
        "--handover" => update::hand_over(arg(1).parse().unwrap_or(0), arg(2), &args[3.min(args.len())..]),
        "--restore" => {
            // GNOME's own bars come back when the copy that has hidden them is gone, and not before.
            let gone = win::call(win::Call::Quit).is_none_or(|pid| guard::dismiss(pid, Duration::from_secs(5)));
            instead::give_back();
            if !gone {
                end(install::stop().map(drop));
            }
        }
        // Comes back only when it is gone, so that whatever follows can start a new one.
        "--quit" => end(install::stop().map(drop)),
        "--install" => end(install::install()),
        "--uninstall" => end(install::uninstall()),
        "--claude-statusline" => install::claude_line(),
        "--version" => println!("{} {}", smooth_core::APP, env!("CARGO_PKG_VERSION")),
        "--help" | "-h" => println!("{HELP}"),
        other => {
            eprintln!("unknown option: {other}\n{HELP}");
            std::process::exit(2);
        }
    }
}

fn run(trial: bool) {
    let since = Instant::now();
    while !guard::alone() {
        // The other copy may be about to end. Then this one takes its place.
        match win::call(win::Call::Show) {
            Some(pid) if !guard::ended(pid, Duration::from_millis(1500)) => return,
            _ if since.elapsed() > Duration::from_secs(5) => return,
            _ => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    let var = |k: &str| std::env::var(k).ok();
    let screens = var("SMOOTH_SCREEN").map_or(0, |s| s.split(',').filter_map(|n| n.trim().parse::<u32>().ok()).filter(|n| *n < 32).fold(0, |bits, n| bits | 1 << n));
    let short = var(SHORT).and_then(|n| n.parse().ok()).unwrap_or(0);
    let how = app::Run { trial, hands_off: var("SMOOTH_TEST").is_some(), screens, short };
    if !trial {
        // A copy that did not end properly may have left the bar and the dock hidden.
        taskbar::give_back(PATIENCE);
        // Nor may an update that was cut off leave programs of two versions.
        update::repair();
        // Nor may what was set before be mixed up with what that copy has set.
        instead::ended();
        guard::start();
    }
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |p| {
        let text = format!("{} {}\n{p}\n{}\n", smooth_core::APP, env!("CARGO_PKG_VERSION"), std::backtrace::Backtrace::force_capture());
        let _ = std::fs::write(util::data_dir().join("crash.txt"), text);
        before(p);
    }));
    let end = std::panic::catch_unwind(|| app::start(how));
    win::close_doors();
    if !trial {
        instead::ended();
    }
    match end {
        Ok(Ok(None)) => {}
        // GNOME Shell or the extension has started anew, and so do we: nothing of ours is left there.
        Ok(Ok(Some(short))) => {
            let _ = guard::apart(&install::exe()).args(trial.then_some("--try")).env(SHORT, short.to_string()).spawn();
        }
        Ok(Err(e)) => {
            taskbar::give_back(PATIENCE);
            install::failed(&e);
            std::process::exit(1);
        }
        Err(_) => {
            taskbar::give_back(PATIENCE);
            std::process::exit(guard::PANIC as i32);
        }
    }
}
