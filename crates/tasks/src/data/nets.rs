//! Network cards that are connected: bytes from `/proc/net/dev`, the rest from `/sys`. NetworkManager is asked for the
//! Wi-Fi, and only asked.
use super::beside::Beside;
use super::file::{self, Kept};
use super::{push, Nic};
use smooth_kit::{gio, glib};
use std::collections::HashMap;
use std::ffi::CStr;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub struct Reader {
    bytes: Option<Kept>,
    all: Vec<One>,
    looked: Option<Instant>,
    /// Names of cards with a Wi-Fi.
    air: Option<Beside<Vec<String>, HashMap<String, Air>>>,
}
struct One {
    n: Nic,
    was: Option<(u64, u64)>,
    on: bool,
}
#[derive(Clone, Debug, Default, PartialEq)]
struct Air {
    ssid: Option<String>,
    signal: Option<u8>,
    speed: u64,
}

impl Reader {
    pub fn new() -> Reader {
        Reader { bytes: Kept::open("/proc/net/dev"), all: vec![], looked: None, air: None }
    }
    pub fn read(&mut self, buf: &mut Vec<u8>, secs: f64, resting: bool) -> Vec<Nic> {
        let text = self.bytes.as_ref().map(|k| String::from_utf8_lossy(k.all(buf)).into_owned()).unwrap_or_default();
        let now = counts(&text);
        let new = now.iter().any(|(n, _)| !self.all.iter().any(|o| o.n.id == *n));
        self.all.retain(|o| now.iter().any(|(n, _)| *n == o.n.id));
        if new || !resting && self.looked.is_none_or(|t| t.elapsed() > Duration::from_secs(4)) {
            self.looked = Some(Instant::now());
            self.look(now.iter().map(|n| n.0));
        }
        let air = self.air.as_ref().map(Beside::said).unwrap_or_default();
        for o in &mut self.all {
            let Some(&(_, (down, up))) = now.iter().find(|(n, _)| *n == o.n.id) else { continue };
            (o.n.down_all, o.n.up_all) = (down, up);
            if let Some(was) = o.was.replace((down, up)).filter(|_| secs > 0.0) {
                o.n.down = down.saturating_sub(was.0) as f64 / secs;
                o.n.up = up.saturating_sub(was.1) as f64 / secs;
                push(&mut o.n.s_down, o.n.down as f32);
                push(&mut o.n.s_up, o.n.up as f32);
            }
            if o.n.kind == "Wi-Fi" {
                let a = air.get(&o.n.id).cloned().unwrap_or_default();
                (o.n.ssid, o.n.signal, o.n.speed) = (a.ssid, a.signal, a.speed);
            }
        }
        self.all.iter().filter(|o| o.on).map(|o| o.n.clone()).collect()
    }
    fn look<'a>(&mut self, names: impl Iterator<Item = &'a str>) {
        for id in names {
            if !self.all.iter().any(|o| o.n.id == id) {
                // Those that are not for people are kept too, so that they are not looked at again.
                self.all.push(One { n: about(id), was: None, on: false });
            }
        }
        let mut at = addresses();
        for o in &mut self.all {
            (o.n.ipv4, o.n.ipv6) = at.remove(&o.n.id).unwrap_or_default();
            let up = file::text(dir(&o.n.id).join("operstate")).is_some_and(|s| s == "up" || s == "unknown");
            o.on = up && !o.n.kind.is_empty();
            if o.on && o.n.kind != "Wi-Fi" {
                o.n.speed = file::number::<i64>(dir(&o.n.id).join("speed")).map_or(0, |m| m.max(0) as u64 * 1_000_000);
            }
        }
        // Programs make more cards of the same radio for their own ends; those without an address are not for people.
        let mut radios: HashMap<Option<String>, usize> = HashMap::new();
        for (i, o) in self.all.iter().enumerate().filter(|(_, o)| o.n.kind == "Wi-Fi") {
            let first = radios.entry(file::text(dir(&o.n.id).join("phy80211/name"))).or_insert(i);
            if index(&o.n.id) < index(&self.all[*first].n.id) {
                *first = i;
            }
        }
        for (i, o) in self.all.iter_mut().enumerate().filter(|(_, o)| o.n.kind == "Wi-Fi") {
            o.on &= radios.values().any(|r| *r == i) || !o.n.ipv4.is_empty();
        }
        let wifi: Vec<String> = self.all.iter().filter(|o| o.on && o.n.kind == "Wi-Fi").map(|o| o.n.id.clone()).collect();
        if !wifi.is_empty() {
            self.air.get_or_insert_with(|| Beside::new(|names: Vec<String>| names.into_iter().filter_map(|n| Some((n.clone(), ask(&n)?))).collect())).ask(wifi);
        }
    }
}

fn dir(id: &str) -> PathBuf {
    Path::new("/sys/class/net").join(id)
}
fn index(id: &str) -> u32 {
    file::number(dir(id).join("ifindex")).unwrap_or(u32::MAX)
}
/// Name, and bytes received and sent.
fn counts(text: &str) -> Vec<(&str, (u64, u64))> {
    text.lines()
        .filter_map(|l| {
            let (name, rest) = l.split_once(':')?;
            let n: Vec<u64> = rest.split_ascii_whitespace().filter_map(|s| s.parse().ok()).collect();
            Some((name.trim(), (*n.first()?, *n.get(8)?)))
        })
        .collect()
}
fn about(id: &str) -> Nic {
    let uevent = file::text(dir(id).join("uevent")).unwrap_or_default();
    let notes = file::text(format!("/run/udev/data/n{}", index(id))).unwrap_or_default();
    let kind = kind(file::number(dir(id).join("type")).unwrap_or(0), dir(id).join("device").exists(), &uevent);
    let name = card(&notes).filter(|_| kind != "VPN").unwrap_or_else(|| id.to_string());
    Nic { id: id.into(), name, kind: kind.into(), mac: file::text(dir(id).join("address")).filter(|a| a.len() == 17).unwrap_or_default(), ..Default::default() }
}
/// Empty for what is no connection of this computer: loops, and the cables of containers and virtual machines.
fn kind(number: u32, hardware: bool, uevent: &str) -> &'static str {
    let is = |k: &str| uevent.lines().any(|l| l.strip_prefix("DEVTYPE=") == Some(k));
    match number {
        1 if is("wlan") => "Wi-Fi",
        1 | 512 if is("wwan") => "Mobile",
        1 if is("bluetooth") => "Bluetooth",
        1 if hardware => "Ethernet",
        // 65534: tunnels of programs, and WireGuard. 512: dialled.
        65534 | 512 => "VPN",
        // Mobile cards without a header.
        519 => "Mobile",
        _ => "",
    }
}
/// The maker and the model, as udev found them in its list.
pub(super) fn card(notes: &str) -> Option<String> {
    let get = |k: &str| notes.lines().find_map(|l| l.strip_prefix("E:")?.strip_prefix(k)?.strip_prefix('='));
    let model = get("ID_MODEL_FROM_DATABASE").map(String::from).or_else(|| get("ID_MODEL").map(|m| m.replace('_', " ")))?;
    let maker = get("ID_VENDOR_FROM_DATABASE").unwrap_or_default();
    let maker = maker.split(" [").next().unwrap_or_default();
    let maker = maker
        .split([' ', ','])
        .filter(|w| !w.is_empty() && !matches!(w.trim_end_matches('.'), "Corporation" | "Corp" | "Inc" | "Co" | "Ltd" | "Limited" | "Technology" | "Technologies" | "Semiconductor" | "Communications"))
        .collect::<Vec<_>>()
        .join(" ");
    Some(if model.starts_with(&maker) { model } else { format!("{maker} {model}") })
}
/// Of each card. Those that only reach the next computer come last.
fn addresses() -> HashMap<String, (Vec<String>, Vec<String>)> {
    let mut all: HashMap<String, (Vec<String>, Vec<String>)> = HashMap::new();
    let mut local = vec![];
    unsafe {
        let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut list) != 0 {
            return all;
        }
        let mut at = list;
        while let Some(a) = at.as_ref() {
            at = a.ifa_next;
            let Some(family) = a.ifa_addr.as_ref().map(|f| f.sa_family as i32) else { continue };
            let name = CStr::from_ptr(a.ifa_name).to_string_lossy().into_owned();
            if family == libc::AF_INET {
                let ip = Ipv4Addr::from(u32::from_be((*a.ifa_addr.cast::<libc::sockaddr_in>()).sin_addr.s_addr));
                all.entry(name).or_default().0.push(ip.to_string());
            } else if family == libc::AF_INET6 {
                let ip = Ipv6Addr::from((*a.ifa_addr.cast::<libc::sockaddr_in6>()).sin6_addr.s6_addr);
                if ip.is_unicast_link_local() {
                    local.push((name, ip));
                } else {
                    all.entry(name).or_default().1.push(ip.to_string());
                }
            }
        }
        libc::freeifaddrs(list);
    }
    for (name, ip) in local {
        all.entry(name).or_default().1.push(ip.to_string());
    }
    all
}

/// What NetworkManager knows about the Wi-Fi of a card.
fn ask(card: &str) -> Option<Air> {
    const NM: &str = "org.freedesktop.NetworkManager";
    let bus = gio::bus_get_sync(gio::BusType::System, gio::Cancellable::NONE).ok()?;
    let call = |path: &str, face: &str, method: &str, args: glib::Variant| {
        bus.call_sync(Some(NM), path, face, method, Some(&args), None, gio::DBusCallFlags::NO_AUTO_START, 2000, gio::Cancellable::NONE).ok()
    };
    let all = |path: &str, face: &str| call(path, "org.freedesktop.DBus.Properties", "GetAll", (face,).into()).map(|v| glib::VariantDict::new(Some(&v.child_value(0))));
    let device = call("/org/freedesktop/NetworkManager", NM, "GetDeviceByIpIface", (card,).into())?;
    let radio = all(device.child_value(0).str()?, "org.freedesktop.NetworkManager.Device.Wireless")?;
    let mut a = Air { speed: radio.lookup::<u32>("Bitrate").ok().flatten().unwrap_or(0) as u64 * 1000, ..Default::default() };
    let on = radio.lookup_value("ActiveAccessPoint", None)?;
    let point = on.str().filter(|p| p.len() > 1).and_then(|p| all(p, "org.freedesktop.NetworkManager.AccessPoint"));
    if let Some(p) = point {
        a.signal = p.lookup::<u8>("Strength").ok().flatten();
        a.ssid = p.lookup::<Vec<u8>>("Ssid").ok().flatten().filter(|s| !s.is_empty()).map(|s| String::from_utf8_lossy(&s).into_owned());
    }
    Some(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_of_cards() {
        let t = "Inter-|   Receive     |  Transmit\n face |bytes    packets errs\n    lo: 43 5 0 0 0 0 0 0 43 5 0 0 0 0 0 0\nwlp3s0:1308 11 0 33 0 0 0 0 1112 22 0 0 0 0 0 0\n";
        assert_eq!(counts(t), [("lo", (43, 43)), ("wlp3s0", (1308, 1112))]);
    }
    #[test]
    fn cables_of_containers_are_left_out() {
        for (number, hardware, event, is) in [
            (1, true, "INTERFACE=enp2s0", "Ethernet"),
            (1, true, "DEVTYPE=wlan\nINTERFACE=wlp3s0", "Wi-Fi"),
            (65534, false, "INTERFACE=tun0", "VPN"),
            (65534, false, "DEVTYPE=wireguard", "VPN"),
            (1, false, "DEVTYPE=bluetooth", "Bluetooth"),
            (1, false, "INTERFACE=veth12", ""),
            (1, false, "DEVTYPE=bridge\nINTERFACE=docker0", ""),
            (772, false, "INTERFACE=lo", ""),
            (803, true, "DEVTYPE=wlan", ""),
        ] {
            assert_eq!(kind(number, hardware, event), is, "{event}");
        }
    }
    #[test]
    fn names_of_cards() {
        assert_eq!(card("E:ID_VENDOR_FROM_DATABASE=Intel Corporation\nE:ID_MODEL_FROM_DATABASE=Wi-Fi 6 AX200 (NGW)\n").as_deref(), Some("Intel Wi-Fi 6 AX200 (NGW)"));
        assert_eq!(card("E:ID_VENDOR_FROM_DATABASE=Realtek Semiconductor Co., Ltd.\nE:ID_MODEL=USB_10_100_LAN\n").as_deref(), Some("Realtek USB 10 100 LAN"));
        assert_eq!(card("E:ID_NET_NAME=x\n"), None);
    }
}
