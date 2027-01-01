//! Battery, power modes, screen brightness.
use crate::bus::{self, prop, At, Props};
use crate::{bridge, Post};
use gio::{BusType, DBusConnection};
use serde_json::{json, Value};
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Battery {
    pub percent: u8,
    pub charging: bool,
    pub plugged: bool,
    pub saver: bool,
    pub minutes: Option<u32>,
}
const UPOWER: &str = "org.freedesktop.UPower";
const DEVICE: &str = "org.freedesktop.UPower.Device";
/// Numbers of UPower: what a battery is doing.
const CHARGING: u32 = 1;
const DISCHARGING: u32 = 2;

/// All batteries as one, as UPower adds them up for the top bar. The interface asks for it, and UPower can be busy, as
/// after sleep. Then what it said last still counts.
pub fn battery() -> Option<Battery> {
    static LAST: Mutex<Option<Battery>> = Mutex::new(None);
    latest(&bus::get(BusType::System)?, &mut LAST.lock().unwrap_or_else(PoisonError::into_inner))
}
fn latest(bus: &DBusConnection, last: &mut Option<Battery>) -> Option<Battery> {
    if let Ok(now) = look(bus) {
        *last = now;
    }
    *last
}
fn look(bus: &DBusConnection) -> Result<Option<Battery>, glib::Error> {
    let Some(all) = At { bus, name: UPOWER, path: "/org/freedesktop/UPower/devices/DisplayDevice" }.props_soon(DEVICE)? else { return Ok(None) };
    if prop(&all, "IsPresent") != Some(true) {
        return Ok(None);
    }
    let lines = At { bus, name: UPOWER, path: "/org/freedesktop/UPower" }.props_soon(UPOWER)?;
    let profile = At { bus, name: PROFILES, path: PROFILES_PATH }.props_soon(PROFILES)?.and_then(|p| prop::<String>(&p, "ActiveProfile"));
    Ok(battery_of(&all, || prop(&lines?, "OnBattery"), || profile.is_some_and(|p| mode_of(&p) == Some(Mode::Efficiency))))
}
fn battery_of(p: &Props, on_battery: impl FnOnce() -> Option<bool>, saver: impl FnOnce() -> bool) -> Option<Battery> {
    if prop(p, "IsPresent") != Some(true) {
        return None;
    }
    let state = prop::<u32>(p, "State")?;
    // 0: it has just been unplugged, and nobody knows yet.
    let left = prop::<i64>(p, "TimeToEmpty").filter(|s| *s > 0 && state == DISCHARGING);
    Some(Battery {
        percent: prop::<f64>(p, "Percentage")?.round().clamp(0.0, 100.0) as u8,
        charging: state == CHARGING,
        plugged: !on_battery()?,
        saver: saver(),
        minutes: left.map(|s| (s / 60) as u32),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Efficiency,
    Balanced,
    Performance,
}
const PROFILES: &str = "org.freedesktop.UPower.PowerProfiles";
const PROFILES_PATH: &str = "/org/freedesktop/UPower/PowerProfiles";

fn mode_of(profile: &str) -> Option<Mode> {
    Some(match profile {
        "power-saver" => Mode::Efficiency,
        "balanced" => Mode::Balanced,
        "performance" => Mode::Performance,
        _ => return None,
    })
}
/// The power mode in the settings of GNOME. `None` when nothing here can change it.
pub fn mode() -> Option<Mode> {
    let bus = bus::get(BusType::System)?;
    let p = At { bus: &bus, name: PROFILES, path: PROFILES_PATH }.props(PROFILES)?;
    mode_of(&prop::<String>(&p, "ActiveProfile")?)
}
fn set_mode(m: Mode) {
    let Some(bus) = bus::get(BusType::System) else { return };
    let profile = match m {
        Mode::Efficiency => "power-saver",
        Mode::Balanced => "balanced",
        Mode::Performance => "performance",
    };
    // Refused on a computer that has no such mode; what is asked next tells which one is on.
    let _ = At { bus: &bus, name: PROFILES, path: PROFILES_PATH }.set(PROFILES, "ActiveProfile", profile);
}

#[derive(Clone, Copy, Debug)]
pub enum Pick {
    Refresh,
    Mode(Mode),
}
/// Sets and tells the mode away from the interface, which must not wait for a service.
pub fn schemes(post: Post<Option<Mode>>) -> Sender<Pick> {
    let (tx, rx) = channel::<Pick>();
    crate::util::thread("schemes", move || {
        let mut next = rx.recv().ok();
        while let Some(first) = next {
            for p in std::iter::once(first).chain(rx.try_iter()) {
                match p {
                    Pick::Refresh => {}
                    Pick::Mode(m) => set_mode(m),
                }
            }
            let now = mode();
            // What was picked meanwhile makes this answer an old one.
            next = rx.try_recv().ok();
            if next.is_none() {
                post(now);
                next = rx.recv().ok();
            }
        }
    });
    tx
}

/// One screen whose brightness can be changed, 0–1.
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub monitor: isize,
    pub level: f32,
}
#[derive(Clone, Copy, Debug)]
pub enum Cmd {
    Refresh,
    Set(isize, f32),
    /// GNOME has made a screen brighter or darker.
    Changed,
}

/// A screen as the extension tells it.
#[derive(Debug, PartialEq)]
struct Place {
    monitor: isize,
    /// How bright GNOME has made it. It can do that with the panel of a laptop and with whatever shows HDR.
    level: Option<f32>,
    /// What it is plugged into; more than one when it is duplicated.
    cables: Vec<String>,
}
fn places(v: &Value) -> Vec<Place> {
    let one = |p: &Value| {
        let cables = p["cables"].as_array()?.iter().filter_map(|c| Some(c.as_str()?.to_string())).collect();
        Some(Place { monitor: p["id"].as_i64()? as isize, level: p["level"].as_f64().map(|l| l as f32), cables })
    };
    v.as_array().into_iter().flatten().filter_map(one).collect()
}

/// The language of monitors on a cable, DDC/CI: whom to talk to, who is talking, and the number of the brightness.
const MONITOR: libc::c_ulong = 0x37;
const US: u8 = 0x51;
const BRIGHTNESS: u8 = 0x10;
/// `ioctl` for the address that reading and writing are about.
const I2C_SLAVE: libc::c_ulong = 0x0703;
/// How long a monitor may think after it was told something.
const THINKING: Duration = Duration::from_millis(50);

fn sum(start: u8, b: &[u8]) -> u8 {
    b.iter().fold(start, |a, x| a ^ x)
}
/// A message to the monitor. Its address goes over the wire as well and so counts for the sum.
fn message(body: &[u8]) -> Vec<u8> {
    let mut m = vec![US, 0x80 | body.len() as u8];
    m.extend_from_slice(body);
    m.push(sum((MONITOR as u8) << 1, &m));
    m
}
/// The brightness and the most there is, from the answer to a question about it.
fn answer(b: &[u8; 11]) -> Option<(u16, u16)> {
    let [from, len, op, wrong, code, _, max_hi, max_lo, now_hi, now_lo, check] = *b;
    let ours = from == (MONITOR as u8) << 1 && len == 0x88 && op == 2 && wrong == 0 && code == BRIGHTNESS && check == sum(0x50, &b[..10]);
    let max = u16::from_be_bytes([max_hi, max_lo]);
    (ours && max > 0).then(|| (u16::from_be_bytes([now_hi, now_lo]).min(max), max))
}
/// Ask, and set if asked to, over a wire that takes a message or gives an answer.
fn talk(wire: &mut (impl Read + Write), set: Option<f32>) -> Option<f32> {
    let say = |wire: &mut dyn Write, body: &[u8]| {
        let r = wire.write_all(&message(body));
        std::thread::sleep(THINKING);
        r
    };
    // Now and then one of them misses a message.
    let (now, max) = (0..3).find_map(|_| {
        say(wire, &[1, BRIGHTNESS]).ok()?;
        let mut b = [0u8; 11];
        wire.read_exact(&mut b).ok()?;
        answer(&b)
    })?;
    let Some(v) = set else { return Some(now as f32 / max as f32) };
    let [hi, lo] = ((max as f32 * v).round() as u16).to_be_bytes();
    say(wire, &[3, BRIGHTNESS, hi, lo]).ok().map(|_| v)
}
/// The wires that may lead to a monitor: the one inside DisplayPort first, then the one beside the picture.
fn wires(drm: &Path, connector: &str) -> Vec<PathBuf> {
    // Mutter leaves out the letter of the usual kind of HDMI.
    let kernel = connector.strip_prefix("HDMI-").filter(|n| n.parse::<u32>().is_ok()).map_or(connector.to_string(), |n| format!("HDMI-A-{n}"));
    let names = |dir: &Path| -> Vec<String> { std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect() };
    let Some(card) = names(drm).into_iter().find(|n| n.starts_with("card") && n.split_once('-').is_some_and(|(_, c)| c == kernel)) else { return vec![] };
    let card = drm.join(card);
    let beside = std::fs::read_link(card.join("ddc")).ok().and_then(|p| Some(p.file_name()?.to_string_lossy().into_owned()));
    names(&card).into_iter().chain(beside).filter(|n| n.starts_with("i2c-")).map(|n| Path::new("/dev").join(n)).collect()
}
/// A monitor on a cable, through DDC/CI. Each call takes a tenth of a second. Without the right to use the wires,
/// which Linux does not give by itself, there is nothing to set.
fn external(cables: &[String], set: Option<f32>) -> Option<f32> {
    let mut out = None;
    for c in cables {
        let level = wires(Path::new("/sys/class/drm"), c).iter().find_map(|w| {
            let mut f = File::options().read(true).write(true).open(w).ok()?;
            let there = unsafe { libc::ioctl(f.as_raw_fd(), I2C_SLAVE, MONITOR) } == 0;
            there.then(|| talk(&mut f, set)).flatten()
        });
        out = level.or(out);
    }
    out
}

/// GNOME is asked first; everything else only by way of its own cable.
fn level(p: &Place, set: Option<f32>) -> Option<f32> {
    let own = match (p.level, set) {
        (Some(_), Some(v)) => bridge::call("light.set", json!({ "id": p.monitor, "level": v })).is_ok_and(|r| r == true).then_some(v),
        (own, _) => own,
    };
    own.or_else(|| external(&p.cables, set))
}

/// Does anything show that a screen was turned up or down with its own buttons? If not, nobody asks for it.
pub static WATCHED: AtomicBool = AtomicBool::new(false);

/// When to ask the screens on a cable again. They say nothing by themselves, and asking them is slow and keeps a
/// processor waiting. Whoever is turning one up or down is followed closely, and with nobody there it has time.
fn again(turned: Option<Duration>, idle: bool) -> Duration {
    Duration::from_millis(match turned {
        Some(t) if t.as_secs() < 8 => 500,
        _ if idle => 15_000,
        _ => 3_500,
    })
}
/// The levels of these screens where they are others than before.
fn news(screens: &mut [Screen], now: impl Fn(isize) -> Option<f32>) -> bool {
    let mut changed = false;
    for s in screens {
        if let Some(v) = now(s.monitor).filter(|v| (v - s.level).abs() >= 0.009) {
            (s.level, changed) = (v, true);
        }
    }
    changed
}

pub fn brightness(post: Post<Vec<Screen>>) -> Sender<Cmd> {
    let (tx, rx) = channel::<Cmd>();
    let told = tx.clone();
    bridge::on("light.changed", move |_, _| {
        let _ = told.send(Cmd::Changed);
    });
    crate::util::thread("brightness", move || {
        let ask = || places(&bridge::call("light.list", Value::Null).unwrap_or_default());
        let mut screens: Vec<Screen> = vec![];
        // Those that only their own cable tells about.
        let mut cabled: Vec<Place> = vec![];
        // When somebody last turned a knob of the screen itself.
        let mut turned: Option<Instant> = None;
        loop {
            let first = if cabled.is_empty() {
                rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
            } else if WATCHED.load(Relaxed) {
                rx.recv_timeout(again(turned.map(|t| t.elapsed()), crate::util::idle_for(Duration::from_secs(45))))
            } else {
                rx.recv_timeout(Duration::from_secs(5))
            };
            let first = match first {
                Ok(c) => c,
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {
                    if WATCHED.load(Relaxed) && news(&mut screens, |m| external(&cabled.iter().find(|p| p.monitor == m)?.cables, None)) {
                        turned = Some(Instant::now());
                        post(screens.clone());
                    }
                    continue;
                }
            };
            // A dragged slider sends many values; only the last one for each screen matters.
            let (mut look, mut told, mut set) = (false, false, vec![]);
            for c in std::iter::once(first).chain(rx.try_iter()) {
                match c {
                    Cmd::Refresh => look = true,
                    Cmd::Changed => told = true,
                    Cmd::Set(m, v) => {
                        set.retain(|s: &(isize, f32)| s.0 != m);
                        set.push((m, v.clamp(0.0, 1.0)));
                    }
                }
            }
            let all = ask();
            for (m, v) in set {
                if all.iter().find(|p| p.monitor == m).and_then(|p| level(p, Some(v))).is_some() {
                    // What we have set ourselves is no news.
                    screens.iter_mut().filter(|s| s.monitor == m).for_each(|s| s.level = v);
                }
            }
            if look {
                let all = ask();
                screens = all.iter().filter_map(|p| Some(Screen { monitor: p.monitor, level: level(p, None)? })).collect();
                cabled = all.into_iter().filter(|p| p.level.is_none() && screens.iter().any(|s| s.monitor == p.monitor)).collect();
                post(screens.clone());
            } else if told && news(&mut screens, |m| all.iter().find(|p| p.monitor == m)?.level) {
                post(screens.clone());
            }
        }
    });
    tx
}

#[cfg(test)]
mod tests {
    use super::*;
    use glib::variant::ToVariant;

    fn upower(state: u32, percent: f64, left: i64) -> Props {
        Props::from([("IsPresent".into(), true.to_variant()), ("State".into(), state.to_variant()), ("Percentage".into(), percent.to_variant()), ("TimeToEmpty".into(), left.to_variant())])
    }
    #[test]
    fn batteries_as_windows_counts_them() {
        let of = |state, percent, left, on_battery| battery_of(&upower(state, percent, left), || Some(on_battery), || false);
        let b = |percent, charging, plugged, minutes| Some(Battery { percent, charging, plugged, saver: false, minutes });
        assert_eq!(of(DISCHARGING, 77.6, 3 * 3600 + 119, true), b(78, false, false, Some(181)));
        assert_eq!(of(DISCHARGING, 77.4, 0, true), b(77, false, false, None), "just unplugged");
        assert_eq!(of(CHARGING, 50.0, 0, false), b(50, true, true, None));
        assert_eq!(of(CHARGING, 50.0, 900, false), b(50, true, true, None), "time left is not time to full");
        assert_eq!(of(4, 100.4, 0, false), b(100, false, true, None), "full");
        assert_eq!(of(5, 80.0, 0, false), b(80, false, true, None), "held at a threshold");
    }
    #[test]
    fn a_service_that_is_busy_does_not_hold_up_the_interface() {
        // It hears nothing until it is told to start.
        let (near, _far) = bus::line(gio::DBusConnectionFlags::DELAY_MESSAGE_PROCESSING);
        let before = Some(Battery { percent: 61, charging: false, plugged: false, saver: false, minutes: None });
        let start = std::time::Instant::now();
        assert_eq!(latest(&near, &mut before.clone()), before, "the battery is still there");
        assert!(start.elapsed() < Duration::from_secs(1), "{:?}", start.elapsed());
        // One that answers that there is no such thing is not busy.
        let (near, _far) = bus::line(gio::DBusConnectionFlags::NONE);
        assert_eq!(latest(&near, &mut before.clone()), None);
    }
    #[test]
    fn no_battery_asks_no_further() {
        let mut p = upower(DISCHARGING, 50.0, 0);
        p.insert("IsPresent".into(), false.to_variant());
        assert_eq!(battery_of(&p, || panic!("asked"), || panic!("asked")), None);
        assert_eq!(battery_of(&Props::new(), || None, || false), None);
    }
    #[test]
    fn profiles_are_modes() {
        assert_eq!(["power-saver", "balanced", "performance", "x"].map(mode_of), [Some(Mode::Efficiency), Some(Mode::Balanced), Some(Mode::Performance), None]);
    }
    #[test]
    fn a_screen_is_the_one_the_extension_names() {
        let v = json!([{ "id": 7, "level": 0.5, "cables": ["eDP-1"] }, { "id": 8, "level": null, "cables": ["DP-1", "HDMI-1"] }, { "level": 1 }]);
        let p = places(&v);
        assert_eq!(p[0], Place { monitor: 7, level: Some(0.5), cables: vec!["eDP-1".into()] });
        assert_eq!(p[1], Place { monitor: 8, level: None, cables: vec!["DP-1".into(), "HDMI-1".into()] });
        assert_eq!((p.len(), places(&Value::Null).len()), (2, 0));
    }

    #[test]
    fn a_screen_is_asked_as_often_as_it_is_worth() {
        let secs = |n| Some(Duration::from_secs(n));
        assert_eq!([again(None, false), again(secs(2), true), again(secs(9), false), again(None, true)].map(|d| d.as_millis()), [3500, 500, 3500, 15000]);
        let mut s = vec![Screen { monitor: 1, level: 0.5 }, Screen { monitor: 2, level: 0.5 }];
        assert!(!news(&mut s, |_| Some(0.504)) && !news(&mut s, |_| None), "the same, and one that does not answer");
        assert!(news(&mut s, |m| Some(if m == 2 { 0.7 } else { 0.5 })));
        assert_eq!((s[0].level, s[1].level), (0.5, 0.7));
    }
    /// A monitor on a wire: 0x32 of 0x64, and deaf for the first messages.
    struct Desk {
        deaf: u8,
        max: u16,
        now: u16,
        heard: Vec<Vec<u8>>,
    }
    impl Write for Desk {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            if self.deaf > 0 {
                self.deaf -= 1;
                return Err(std::io::ErrorKind::NotConnected.into());
            }
            if let [_, _, 3, BRIGHTNESS, hi, lo, _] = b {
                self.now = u16::from_be_bytes([*hi, *lo]);
            }
            self.heard.push(b.to_vec());
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    impl Read for Desk {
        fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
            let ([mh, ml], [nh, nl]) = (self.max.to_be_bytes(), self.now.to_be_bytes());
            let mut a = vec![0x6e, 0x88, 2, 0, BRIGHTNESS, 0, mh, ml, nh, nl];
            a.push(sum(0x50, &a));
            b.copy_from_slice(&a);
            Ok(b.len())
        }
    }
    #[test]
    fn speaks_the_language_of_monitors() {
        // As in the examples of the DDC/CI and MCCS standards.
        assert_eq!(message(&[1, BRIGHTNESS]), [0x51, 0x82, 0x01, 0x10, 0xac]);
        assert_eq!(message(&[3, BRIGHTNESS, 0, 50]), [0x51, 0x84, 0x03, 0x10, 0x00, 0x32, 0x9a]);
        let mut d = Desk { deaf: 2, max: 100, now: 50, heard: vec![] };
        assert_eq!(talk(&mut d, None), Some(0.5));
        assert_eq!(talk(&mut d, Some(0.254)), Some(0.254));
        assert_eq!((d.now, d.heard.last().unwrap().len()), (25, 7));
        d.deaf = 3;
        assert_eq!(talk(&mut d, None), None, "no DDC, no slider");
    }
    #[test]
    fn nonsense_from_a_monitor_is_no_brightness() {
        let good = |max: u8, now: u8| {
            let mut b = [0x6e, 0x88, 2, 0, BRIGHTNESS, 0, 0, max, 0, now, 0];
            b[10] = sum(0x50, &b[..10]);
            b
        };
        assert_eq!((answer(&good(100, 30)), answer(&good(100, 120)), answer(&good(0, 0))), (Some((30, 100)), Some((100, 100)), None));
        for i in 0..11 {
            let mut b = good(100, 30);
            b[i] ^= 0x40;
            assert_eq!(answer(&b), None, "byte {i}");
        }
        let mut unsupported = good(100, 30);
        unsupported[3] = 1;
        unsupported[10] ^= 1;
        assert_eq!((answer(&unsupported), answer(&[0; 11])), (None, None));
    }
    #[test]
    fn finds_the_wires_of_a_screen() {
        let d = std::env::temp_dir().join(format!("smooth-drm-{}", std::process::id()));
        for p in ["card1/x", "card1-DP-1/i2c-12", "card1-DP-10/i2c-13", "card1-HDMI-A-1"] {
            std::fs::create_dir_all(d.join(p)).unwrap();
        }
        std::os::unix::fs::symlink("../../../i2c-3", d.join("card1-DP-1/ddc")).unwrap();
        std::os::unix::fs::symlink("../../../i2c-4", d.join("card1-HDMI-A-1/ddc")).unwrap();
        let of = |c| wires(&d, c).iter().map(|p| p.display().to_string()).collect::<Vec<_>>();
        assert_eq!(of("DP-1"), ["/dev/i2c-12", "/dev/i2c-3"]);
        assert_eq!(of("HDMI-1"), ["/dev/i2c-4"]);
        assert_eq!((of("DP-2").len(), of("eDP-1").len()), (0, 0));
        std::fs::remove_dir_all(&d).unwrap();
    }
}
