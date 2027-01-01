//! Prints what the system side of the task manager reads, and changes nothing: `cargo run -p smooth-tasks --example system [PART]`, such as `services` or `boot`.
//! Three parts only run when they are named: `tray` puts the icon there for 20 seconds (or as many as the next word says), `rules` carries out those in `$SMOOTH_HOME/apps/tasks-rules.toml` for 15 seconds, and
//! `history` adds 5 seconds to the one there.
use tasks::{data, store, suspect, sys, tray};

/// Two readings, so that there is a load.
fn reading() -> std::sync::Arc<data::Snapshot> {
    let meter = data::Meter::start(1000);
    meter.snapshots.recv_blocking().expect("a first reading");
    meter.snapshots.recv_blocking().expect("a second reading")
}

fn main() {
    let only = std::env::args().nth(1);
    let part = |name: &str, f: &dyn Fn()| {
        if only.as_deref().is_none_or(|o| o == name) {
            let since = std::time::Instant::now();
            println!("== {name}");
            f();
            println!("   in {:.0?}", since.elapsed());
        }
    };
    part("services", &|| match sys::services::all() {
        Ok(all) => all.iter().for_each(|s| {
            let state = if s.failed {
                "failed"
            } else if s.running {
                "running"
            } else {
                ""
            };
            println!("{} {:<58} {:<8} {:<10} {:>7} {:>9}  {}", if s.user { 'u' } else { 's' }, s.id, state, s.start, s.pid, s.mem.map(smooth_kit::fmt::size).unwrap_or_default(), s.about);
        }),
        Err(e) => println!("{e}"),
    });
    part("startup", &|| {
        for i in sys::startup::all() {
            let own = if sys::startup::removable(&i) {
                "own"
            } else if i.vital {
                "vital"
            } else {
                ""
            };
            println!("{:<3} {:<5} {:<60} {:>6} ms  {:<28} {} | {}", if i.enabled { "on" } else { "off" }, own, i.name, i.impact.map_or("?".into(), |m| m.to_string()), i.publisher, i.id, i.command);
        }
    });
    part("users", &|| sys::users::all().iter().for_each(|s| println!("{s:?}")));
    part("boot", &|| {
        let b = sys::boot::last().unwrap_or_default();
        b.parts.iter().for_each(|(n, s)| println!("{n:<16} {s:>7.3} s"));
        println!("{:<16} {:>7.3} s", "all", b.all);
        b.slowest.iter().for_each(|(n, s)| println!("  {s:>7.3} s  {n}"));
    });
    part("power", &|| {
        println!("{:?} of {:?}, held back: {:?}", sys::power::profile(), sys::power::profiles(), sys::power::held_back());
        println!("files in memory that could go: {}", smooth_kit::fmt::size(sys::power::caches()));
    });
    part("suspect", &|| {
        let s = reading();
        let all = || s.procs.iter().map(|p| (p, suspect::reasons(p))).filter(|(_, r)| !r.is_empty()).collect::<Vec<_>>();
        // It does not wait: the first time it does not know the packages yet, and a file has to be missing for a moment.
        all();
        std::thread::sleep(std::time::Duration::from_secs(6));
        let since = std::time::Instant::now();
        let found = all();
        println!("{} of {} processes, looked at in {:.1?}", found.len(), s.procs.len(), since.elapsed());
        let since = std::time::Instant::now();
        all();
        println!("the next time in {:.1?}", since.elapsed());
        for (p, r) in found {
            println!("{:>7} {:<24} {:?}", p.pid, p.name, p.exe.as_deref().unwrap_or("?".as_ref()));
            r.iter().for_each(|r| println!("        {} {}", suspect::word(r.weight), r.text));
        }
    });
    let named = only.as_deref();
    if named == Some("rules") {
        let meter = data::Meter::start(1000);
        store::rules().iter().for_each(|r| println!("{r:?}"));
        for _ in 0..15 {
            let s = meter.snapshots.recv_blocking().expect("a reading");
            let since = std::time::Instant::now();
            let said = store::enforce(&s);
            println!("{:>3} {:>9.1?} {}", s.number, since.elapsed(), said.join("; "));
        }
    }
    if named == Some("history") {
        let meter = data::Meter::start(1000);
        for _ in 0..5 {
            store::remember(&meter.snapshots.recv_blocking().expect("a reading"));
        }
        let since = std::time::Instant::now();
        let all = store::history(7);
        println!("{} apps in {:.1?}", all.len(), since.elapsed());
        all.iter().take(20).for_each(|p| {
            println!("{:>8.1} s {:>10} {:>10} {:>10}  {:<28} {:<40} {:?}", p.cpu, smooth_kit::fmt::size(p.mem), smooth_kit::fmt::size(p.disk), smooth_kit::fmt::size(p.net), p.name, p.app, p.icon)
        });
    }
    if named == Some("tray") {
        use smooth_kit::glib;
        let ends = glib::MainLoop::new(None, false);
        let (l, l2) = (ends.clone(), ends.clone());
        let t = tray::Tray::new(|| println!("open"), move || l.quit()).expect("a session bus");
        let meter = data::Meter::start(1000);
        let secs = std::env::args().nth(2).and_then(|s| s.parse().ok()).unwrap_or(20);
        glib::timeout_add_seconds_local_once(secs, move || l2.quit());
        glib::spawn_future_local(async move {
            while let Ok(s) = meter.snapshots.recv().await {
                t.update(&s);
                println!("{:.0} %, somebody shows it: {}", s.cpu.load, t.shown());
            }
        });
        ends.run();
    }
}
