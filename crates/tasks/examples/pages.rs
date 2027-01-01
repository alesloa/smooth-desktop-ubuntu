//! The pages that are no tables, with made-up numbers: `cargo run -p smooth-tasks --example pages -- performance cores`
//! Words: `performance`, `boost`, `settings`; `cores`, `kernel`; `small` for a low window; `many` for a lot of devices;
//! `busy` for a computer with a lot to do; `real` for the numbers of this one. The apps that `boost` closes are programs that sleep:
//! the profiles Game and Work have a list of their own with them, and with `stop=NAME.service` a service of yours. The power profiles are real:
//! with `DBUS_SYSTEM_BUS_ADDRESS` at a bus of its own and the word `power`, they are made up as well.
use smooth_kit::gio::{self, prelude::*};
use smooth_kit::gtk::{self, glib, prelude::*};
use smooth_kit::{dialog, Window};
use std::cell::{Cell, RefCell};
use std::process::{Child, Command};
use std::rc::Rc;
use std::sync::Arc;
use tasks::app::Host;
use tasks::data::*;
use tasks::model::Page;
use tasks::pages::profiles::{List, Lists, What};
use tasks::pages::{self, Body, Make};

/// The same numbers each time.
struct Dice(Cell<u64>);
impl Dice {
    fn roll(&self) -> f32 {
        let x = self.0.get().wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        self.0.set(x);
        (x >> 40) as f32 / (1u64 << 24) as f32
    }
    /// From `v` a step further, towards `to` and by chance, within 0 and `top`.
    fn walk(&self, v: f32, to: f32, top: f32) -> f32 {
        let leap = if self.roll() > 0.93 { self.roll() * top * 0.6 } else { 0.0 };
        (v + (to - v) * 0.35 + (self.roll() - 0.5) * top * 0.14 + leap).clamp(0.0, top)
    }
}

struct Demo {
    win: gtk::Window,
    toasts: dialog::Toasts,
    now: RefCell<Arc<Snapshot>>,
    go: RefCell<Option<Box<dyn Fn(Page)>>>,
    apps: RefCell<Vec<Child>>,
}
impl Demo {
    /// Without the apps that have been closed.
    fn living(&self, mut s: Snapshot) -> Snapshot {
        self.apps.borrow_mut().retain_mut(|c| {
            let ended = c.try_wait().is_ok_and(|e| e.is_some());
            if ended {
                s.procs.retain(|p| p.pid != c.id() && p.ppid != c.id());
            }
            !ended
        });
        s
    }
}
impl Drop for Demo {
    fn drop(&mut self) {
        self.apps.borrow_mut().iter_mut().for_each(|c| _ = c.kill());
    }
}
/// Gives the apps that can be closed a process that can be.
fn alive(s: &mut Snapshot) -> Vec<Child> {
    let mut out = vec![];
    for name in ["steam", "dropbox", "slack"] {
        let Ok(c) = Command::new("sleep").arg("600").spawn() else { continue };
        for p in s.procs.iter_mut().filter(|p| p.app.as_deref() == Some(name)) {
            if p.name == name {
                (p.pid, p.started) = (c.id(), tasks::data::started(c.id()).unwrap_or(0));
            } else {
                p.ppid = c.id();
            }
        }
        out.push(c);
    }
    out
}
/// Never the real list: this is a computer that somebody uses.
fn boost(host: Rc<dyn Host>) -> Rc<dyn Body> {
    let services = std::env::args().filter_map(|a| a.strip_prefix("stop=").map(str::to_string)).map(|s| (&*s.leak(), true)).collect();
    let real = std::env::args().any(|a| a == "real");
    let of = |all: &[(&'static str, What)]| if real { vec![] } else { all.to_vec() };
    let game = List { apps: of(&[("dropbox", What::Sync), ("slack", What::Chat)]), services };
    pages::boost::with(host, Lists { game, work: List { apps: of(&[("steam", What::Games)]), services: vec![] } })
}
/// Power profiles that are only a word in here.
fn power() -> Option<()> {
    std::env::var_os("DBUS_SYSTEM_BUS_ADDRESS")?;
    const XML: &str = "<node><interface name='org.freedesktop.UPower.PowerProfiles'><property name='Profiles' type='aa{sv}' access='read'/><property name='ActiveProfile' type='s' access='readwrite'/><property name='PerformanceDegraded' type='s' access='read'/></interface></node>";
    let bus = gio::bus_get_sync(gio::BusType::System, gio::Cancellable::NONE).ok()?;
    let info = gio::DBusNodeInfo::for_xml(XML).ok()?.lookup_interface("org.freedesktop.UPower.PowerProfiles")?;
    let now = Arc::new(std::sync::Mutex::new("balanced".to_string()));
    let kept = now.clone();
    bus.register_object("/org/freedesktop/UPower/PowerProfiles", &info)
        .property(move |_, _, _, _, key| match key {
            "Profiles" => ["power-saver", "balanced", "performance"].map(|p| std::collections::HashMap::from([("Profile", p.to_variant())])).to_vec().to_variant(),
            "ActiveProfile" => now.lock().unwrap().to_variant(),
            _ => "".to_variant(),
        })
        .set_property(move |_, _, _, _, _, v| {
            println!("power: {v}");
            *kept.lock().unwrap() = v.get().unwrap_or_default();
            true
        })
        .build()
        .ok()?;
    gio::bus_own_name_on_connection(&bus, "org.freedesktop.UPower.PowerProfiles", gio::BusNameOwnerFlags::NONE, |_, _| (), |_, _| ());
    Some(())
}
impl Host for Demo {
    fn window(&self) -> gtk::Window {
        self.win.clone()
    }
    fn snapshot(&self) -> Arc<Snapshot> {
        self.now.borrow().clone()
    }
    fn go(&self, page: Page) {
        self.go.borrow().iter().for_each(|f| f(page));
    }
    fn refresh(&self) {
        self.toast("refresh");
    }
    fn show_process(&self, pid: u32) {
        self.toast(&format!("process {pid}"));
    }
    fn toast(&self, text: &str) {
        println!("{text}");
        self.toasts.toast(text);
    }
}

fn first(many: bool) -> Snapshot {
    const G: u64 = 1 << 30;
    let proc = |pid: u32, name: &str, app: &str, title: &str, cpu: f32, mem: u64| Proc {
        pid,
        name: name.into(),
        app: (!app.is_empty()).then(|| app.into()),
        app_name: (!title.is_empty()).then(|| title.into()),
        icon: (!app.is_empty()).then(|| app.into()),
        uid: 1000,
        user: "user".into(),
        cpu,
        avg: cpu,
        mem: mem << 20,
        ..Proc::default()
    };
    let disk = |id: &str, model: &str, kind: &str, mount: &[&str], size: u64| Disk {
        id: id.into(),
        model: model.into(),
        kind: kind.into(),
        mounts: mount.iter().map(Into::into).collect(),
        size: size * G,
        formatted: size * G - 2 * G,
        used: size * G / 3,
        ..Disk::default()
    };
    let gpu = |id: &str, name: &str, npu: bool, mem: u64| Gpu {
        id: id.into(),
        name: name.into(),
        driver: if npu { "amdxdna" } else { "amdgpu" }.into(),
        npu,
        mem_total: mem * G,
        shared_total: 12 * G,
        engines: if npu { vec![] } else { ["3D", "Copy", "Video encode", "Video decode"].map(|n| (n.to_string(), 0.0, Series::new())).into() },
        temp: (!npu).then_some(52.0),
        watts: (!npu).then_some(11.4),
        mhz: if npu { 0 } else { 1240 },
        location: "PCI 0000:c5:00.0".into(),
        ..Gpu::default()
    };
    let nic = |id: &str, name: &str, kind: &str, speed: u64| Nic {
        id: id.into(),
        name: name.into(),
        kind: kind.into(),
        ipv4: vec!["192.0.2.17".into()],
        ipv6: vec!["2001:db8::17".into()],
        mac: "02:00:00:00:00:17".into(),
        speed,
        down_all: 48 * G,
        up_all: 3 * G,
        ..Nic::default()
    };
    let mut s = Snapshot {
        secs: 1.0,
        procs: vec![
            proc(1, "systemd", "", "", 0.1, 14),
            proc(4100, "cargo", "org.gnome.Ptyxis", "Terminal", 31.0, 900),
            proc(4200, "firefox", "org.mozilla.firefox", "Firefox", 9.0, 2900),
            proc(4201, "Isolated Web Co", "org.mozilla.firefox", "Firefox", 3.0, 1200),
            proc(4300, "steam", "steam", "Steam", 1.2, 640),
            proc(4301, "steamwebhelper", "steam", "Steam", 2.1, 1100),
            proc(4400, "dropbox", "dropbox", "Dropbox", 0.4, 310),
            proc(4500, "slack", "slack", "Slack", 0.9, 720),
        ],
        cpu: Cpu {
            name: "AMD Ryzen 7 8845HS w/ Radeon 780M Graphics".into(),
            cores: 8,
            threads: 16,
            sockets: 1,
            base_mhz: 3800,
            max_mhz: 5100,
            mhz: 4530,
            cache: [512 << 10, 8 << 20, 16 << 20],
            virt: true,
            temp: Some(61.0),
            watts: Some(18.2),
            processes: 462,
            threads_all: 4277,
            handles: 18_240,
            uptime: 2 * 86400 + 3 * 3600 + 312,
            each: vec![Series::new(); 16],
            each_kernel: vec![Series::new(); 16],
            kinds: if many { "PPPPPPPPEEEEEELL".chars().collect() } else { vec![] },
            average: [2.1, 1.84, 1.2],
            ..Cpu::default()
        },
        mem: Mem {
            total: 24 * G,
            used: 10 * G,
            free: 4 * G,
            cached: 9 * G,
            buffers: G / 2,
            dirty: 37 << 20,
            shared: G,
            slab: G * 3 / 2,
            committed: 21 * G,
            limit: 32 * G,
            swap_total: 8 * G,
            swap_used: G / 2,
            zram: G / 4,
            kind: "DDR5".into(),
            speed: 5600,
            slots: (2, 2),
            form: "SODIMM".into(),
            ..Mem::default()
        },
        disks: vec![disk("nvme0n1", "Samsung_SSD_990_PRO_1TB", "SSD (NVMe)", &["/", "/boot/efi"], 931), disk("sda", "WDC_WD40EFAX", "HDD", &["/media/user/Backup"], 3726)],
        nics: vec![nic("enp2s0", "Intel Ethernet Controller I226-V", "Ethernet", 2_500_000_000), nic("wlp3s0", "MediaTek MT7922", "Wi-Fi", 1_200_000_000)],
        gpus: vec![gpu("card1", "AMD Radeon 780M", false, 4), gpu("accel0", "AMD XDNA", true, 0)],
        ..Snapshot::default()
    };
    (s.disks[0].system, s.disks[0].swap, s.disks[0].temp) = (true, true, Some(44.0));
    (s.nics[1].ssid, s.nics[1].signal) = (Some("Lighthouse".into()), Some(74));
    if many {
        s.disks.extend((0..4).map(|i| disk(&format!("sd{}", ["b", "c", "d", "e"][i]), "Flash", "USB", &[], 58)));
        s.nics.push(nic("enp5s0", "USB Ethernet", "Ethernet", 1_000_000_000));
    }
    s
}
fn next(s: &Snapshot, d: &Dice, busy: bool) -> Snapshot {
    let mut s = s.clone();
    let wave = (s.number as f32 / 23.0).sin() * 0.5 + 0.5;
    s.number += 1;
    let last = |q: &Series| q.back().copied().unwrap_or(0.0);
    let c = &mut s.cpu;
    for i in 0..c.each.len() {
        let v = d.walk(last(&c.each[i]), 8.0 + 30.0 * wave + if i % 5 == 0 { 20.0 } else { 0.0 }, 100.0);
        push(&mut c.each[i], v);
        push(&mut c.each_kernel[i], v * 0.3);
    }
    c.load = c.each.iter().map(last).sum::<f32>() / c.each.len() as f32;
    c.kernel = c.load * 0.3;
    push(&mut c.s_load, c.load);
    push(&mut c.s_kernel, c.kernel);
    c.mhz = 3800 + (c.load * 12.0) as u32;
    c.uptime += 1;
    let m = &mut s.mem;
    m.used = (m.total as f32 * (0.38 + 0.05 * wave + 0.01 * d.roll())) as u64;
    push(&mut m.s_used, (m.used as f64 * 100.0 / m.total as f64) as f32);
    for (i, k) in s.disks.iter_mut().enumerate() {
        k.active = if i == 0 { d.walk(k.active, 6.0, 100.0) } else { 0.0 };
        k.read = f64::from(k.active) * 2.6e6 * f64::from(0.2 + wave * 3.0);
        k.write = f64::from(k.active) * 0.9e6;
        k.response = 0.2 + k.active / 50.0;
        push(&mut k.s_active, k.active);
        push(&mut k.s_read, k.read as f32);
        push(&mut k.s_write, k.write as f32);
    }
    for (i, n) in s.nics.iter_mut().enumerate() {
        n.down = if i == 1 { 0.0 } else { f64::from(d.walk(n.down as f32, 4e5 * wave, 9e6)) };
        n.up = n.down * 0.2;
        push(&mut n.s_down, n.down as f32);
        push(&mut n.s_up, n.up as f32);
    }
    for g in &mut s.gpus {
        g.load = if g.npu { 0.0 } else { d.walk(g.load, 20.0, 100.0) };
        push(&mut g.s_load, g.load);
        for (i, e) in g.engines.iter_mut().enumerate() {
            e.1 = if i == 0 { g.load } else { d.walk(e.1, 2.0, 30.0) };
            push(&mut e.2, e.1);
        }
        g.mem_used = g.mem_total / 3;
        g.shared_used = g.shared_total / 20;
        push(&mut g.s_mem, 33.0);
    }
    if busy {
        s.cpu.temp = Some(97.0);
        m_busy(&mut s);
    }
    s
}
fn m_busy(s: &mut Snapshot) {
    (s.mem.used, s.mem.swap_used) = (s.mem.total / 20 * 19, s.mem.swap_total / 4 * 3);
    (s.disks[1].active, s.disks[1].response) = (96.0, 140.0);
    s.procs[3].net = Some(6.2e6);
}

fn main() -> glib::ExitCode {
    smooth_kit::run("io.github.alesloa.Smooth.TasksPages", |app, args, _| {
        let has = |w: &str| args.iter().any(|a| a == w);
        tasks::store::change(|s| (s.each_core, s.kernel_times) = (has("cores"), has("kernel")));
        let w = Window::new(app, "tasks-pages", "Task Manager", "pulse_square", 1084, if has("small") { 480 } else { 792 });
        let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let toasts = dialog::Toasts::new(&col);
        w.set_body(&toasts.over);
        let dice = Dice(Cell::new(7));
        let mut s = first(has("many"));
        (0..55).for_each(|_| s = next(&s, &dice, false));
        let apps = alive(&mut s);
        let busy = has("busy");
        if has("power") {
            power();
        }
        let host = Rc::new(Demo { win: w.win.clone().upcast(), toasts, now: RefCell::new(Arc::new(s)), go: RefCell::default(), apps: RefCell::new(apps) });
        let all: Vec<(&'static str, Page, Make)> = vec![("Performance", Page::Performance, pages::performance::new), ("Boost", Page::Boost, boost), ("Settings", Page::Settings, pages::settings::new)];
        let head = gtk::Box::builder().spacing(8).margin_start(20).margin_end(12).margin_top(8).margin_bottom(9).build();
        let stack = gtk::Stack::new();
        let bodies: Rc<Vec<Rc<dyn Body>>> = Rc::new(
            all.iter()
                .map(|&(name, _, make)| {
                    let b = make(host.clone());
                    stack.add_named(&b.widget(), Some(name));
                    let button = gtk::Button::with_label(name);
                    let st = stack.clone();
                    button.connect_clicked(move |_| st.set_visible_child_name(name));
                    head.append(&button);
                    b.tools().iter().for_each(|t| head.append(t));
                    b
                })
                .collect(),
        );
        let st = stack.clone();
        let names: Vec<(&str, Page)> = all.iter().map(|a| (a.0, a.1)).collect();
        host.go.replace(Some(Box::new(move |p| names.iter().filter(|n| n.1 == p).for_each(|n| st.set_visible_child_name(n.0)))));
        all.iter().filter(|a| has(&a.0.to_lowercase())).for_each(|a| stack.set_visible_child_name(a.0));
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        line.add_css_class("line");
        col.append(&head);
        col.append(&line);
        col.append(&stack);
        w.win.present();
        if has("real") {
            let meter = Meter::start(1000);
            glib::spawn_future_local(async move {
                // All of it: it measures for as long as it is there.
                let meter = meter;
                while let Ok(s) = meter.snapshots.recv().await {
                    host.now.replace(s.clone());
                    bodies.iter().filter(|b| b.widget().is_mapped()).for_each(|b| b.update(&s));
                }
            });
            return;
        }
        glib::timeout_add_seconds_local(1, move || {
            let s = Arc::new(host.living(next(&host.snapshot(), &dice, busy)));
            host.now.replace(s.clone());
            bodies.iter().filter(|b| b.widget().is_mapped()).for_each(|b| b.update(&s));
            glib::ControlFlow::Continue
        });
    })
}
