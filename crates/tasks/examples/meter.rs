//! Prints what the meter measures, and what measuring it took: `meter [READINGS] [MILLISECONDS] [NAME]`. With a name only
//! the processes that are called so, in each reading. `RESTING=1` measures as it does when nobody looks.
use smooth_kit::fmt::{rate, size};
use tasks::data::{Meter, Proc, Snapshot};

fn main() {
    let arg = |n: usize, or: u64| std::env::args().nth(n).and_then(|a| a.parse().ok()).unwrap_or(or);
    let (count, every) = (arg(1, 3), arg(2, 1000));
    let name = std::env::args().nth(3);
    let m = Meter::start(every);
    m.set_resting(std::env::var_os("RESTING").is_some());
    let mut from = None;
    let mut last = None;
    for n in 0..count.max(2) {
        let Ok(s) = m.snapshots.recv_blocking() else { return };
        if let Some(name) = &name {
            s.procs.iter().filter(|p| p.name == *name).for_each(line);
        }
        // Without the first ones, which have everything to find out.
        if n == 2 {
            from = Some((work(), std::time::Instant::now()));
        }
        last = Some(s);
    }
    if let Some(s) = last.filter(|_| name.is_none()) {
        print(&s);
    }
    if let Some((was, at)) = from.filter(|f| f.1.elapsed().as_secs() > 1) {
        println!("\nThis took {:.2} % of one core.", (work() - was) / at.elapsed().as_secs_f64() * 100.0);
    }
}
/// Seconds of processor time so far.
fn work() -> f64 {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &mut t) };
    t.tv_sec as f64 + t.tv_nsec as f64 / 1e9
}
fn print(s: &Snapshot) {
    let c = &s.cpu;
    println!("Reading {} after {:.2} s", s.number, s.secs);
    println!(
        "CPU   {}: {} sockets, {} cores, {} threads, {} of {} MHz (base {}), caches {} {} {}, virtual machines {}",
        c.name,
        c.sockets,
        c.cores,
        c.threads,
        c.mhz,
        c.max_mhz,
        c.base_mhz,
        size(c.cache[0]),
        size(c.cache[1]),
        size(c.cache[2]),
        c.virt
    );
    println!(
        "      {:.1} %, kernel {:.1} %, {:?} °C, {:?} W, {} processes, {} threads, {} files, up {} s, {:?} {:?}",
        c.load, c.kernel, c.temp, c.watts, c.processes, c.threads_all, c.handles, c.uptime, c.average, c.kinds
    );
    println!("      each {:?}", c.each.iter().map(|q| q.back().map_or(0, |v| v.round() as i32)).collect::<Vec<_>>());
    let m = &s.mem;
    println!(
        "RAM   {} of {}, free {}, cached {}, buffers {}, dirty {}, shared {}, slab {}, promised {} of {}, swap {} of {}, zram {}",
        size(m.used),
        size(m.total),
        size(m.free),
        size(m.cached),
        size(m.buffers),
        size(m.dirty),
        size(m.shared),
        size(m.slab),
        size(m.committed),
        size(m.limit),
        size(m.swap_used),
        size(m.swap_total),
        size(m.zram)
    );
    println!("      {} {} {} MT/s, {} of {} slots", m.kind, m.form, m.speed, m.slots.0, m.slots.1);
    for d in &s.disks {
        println!(
            "DISK  {} {} ({}), {} with {} of {} used{}{}, {:?} °C, on {:?}",
            d.id,
            d.model,
            d.kind,
            size(d.size),
            size(d.used),
            size(d.formatted),
            if d.system { ", system" } else { "" },
            if d.swap { ", swap" } else { "" },
            d.temp,
            d.mounts
        );
        println!("      busy {:.1} %, read {}, write {}, answers in {:.2} ms", d.active, rate(d.read), rate(d.write), d.response);
    }
    for n in &s.nics {
        // Addresses stay out of what may be shown to others.
        println!(
            "NET   {} {} ({}), {} Mbit/s, Wi-Fi {} {:?} %, {} + {} addresses",
            n.id,
            n.name,
            n.kind,
            n.speed / 1_000_000,
            if n.ssid.is_some() { "with a name" } else { "-" },
            n.signal,
            n.ipv4.len(),
            n.ipv6.len()
        );
        println!("      down {}, up {}, so far {} and {}", rate(n.down), rate(n.up), size(n.down_all), size(n.up_all));
    }
    for g in &s.gpus {
        println!("{}   {} {} ({}) in {}: {:.0} %, {} MHz, {:?} °C, {:?} W", if g.npu { "NPU" } else { "GPU" }, g.id, g.name, g.driver, g.location, g.load, g.mhz, g.temp, g.watts);
        println!(
            "      own {} of {}, shared {} of {}, {}",
            size(g.mem_used),
            size(g.mem_total),
            size(g.shared_used),
            size(g.shared_total),
            g.engines.iter().map(|e| format!("{} {:.1} %", e.0, e.1)).collect::<Vec<_>>().join(", ")
        );
    }
    let mut apps: std::collections::BTreeMap<&str, (bool, u32, f32, u64, Option<&str>, Option<&str>)> = Default::default();
    for p in &s.procs {
        if let Some(a) = &p.app {
            let e = apps.entry(a).or_insert((p.shown, 0, 0.0, 0, p.app_name.as_deref(), p.icon.as_deref()));
            (e.1, e.2, e.3) = (e.1 + 1, e.2 + p.cpu, e.3 + p.mem);
        }
    }
    println!("\nApps");
    for (id, (shown, n, cpu, mem, name, icon)) in apps {
        println!("      {id:<44} {:<24} {n:>3} processes {cpu:>6.2} % {:>9} {} {}", name.unwrap_or("-"), size(mem), if shown { "shown " } else { "hidden" }, icon.unwrap_or("-"));
    }
    let mut all: Vec<_> = s.procs.iter().collect();
    all.sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then(b.mem.cmp(&a.mem)));
    println!("\n{:>7} {:<22} {:<10} {:>6} {:>6} {:>9} {:>10} {:>5} {:>10} {:>4} {:<30} Unit", "PID", "Name", "User", "CPU", "avg", "Memory", "Disk", "GPU", "Net", "Thr", "App");
    all.into_iter().take(40).for_each(line);
}
fn line(p: &Proc) {
    println!(
        "{:>7} {:<22.22} {:<10.10} {:>6.2} {:>6.2} {:>9} {:>10} {:>5} {:>10} {:>4} {:<30.30} {}",
        p.pid,
        p.name,
        p.user,
        p.cpu,
        p.avg,
        size(p.mem),
        p.disk.map_or("-".into(), rate),
        p.gpu.map_or("-".into(), |g| format!("{g:.1}")),
        p.net.map_or("-".into(), rate),
        p.threads,
        p.app_name.as_deref().or(p.app.as_deref()).unwrap_or("-"),
        p.unit.as_deref().unwrap_or("-")
    );
}
