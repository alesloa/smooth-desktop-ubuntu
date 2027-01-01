//! How long the last start took.
use super::bus::{self, At};
use super::services::{list, manager, Unit, MANAGER, SYSTEMD};
use smooth_kit::glib::{variant::ToVariant, VariantDict};
use smooth_kit::t;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Boot {
    /// Seconds: firmware, loader, kernel, system, session.
    pub parts: Vec<(&'static str, f32)>,
    pub all: f32,
    /// The services that took longest, in seconds.
    pub slowest: Vec<(String, f32)>,
    /// From the kernel to the end of the system, the newest first: this start and some before it, as far as the journal goes back.
    /// It does not know how long firmware and loader took.
    pub starts: Vec<f32>,
}

/// Microseconds, as systemd keeps them. 0: it was not so, or nobody knows. Firmware and loader count backwards from the kernel.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Marks {
    firmware: u64,
    loader: u64,
    initrd: u64,
    user: u64,
    finish: u64,
    /// How long the session took on its own.
    session: u64,
}
impl Marks {
    /// `None` while the computer is still starting.
    fn parts(&self) -> Option<Vec<(&'static str, f32)>> {
        if self.finish == 0 {
            return None;
        }
        let kernel = if self.initrd > 0 { self.initrd } else { self.user };
        let parts = [
            (
                t!("Прошивка", "Firmware", de: "Firmware", es: "Firmware", fr: "Microprogramme", pl: "Oprogramowanie układowe", ja: "ファームウェア", zh: "固件"),
                self.firmware.saturating_sub(self.loader),
            ),
            (t!("Загрузчик", "Boot loader", de: "Bootloader", es: "Cargador de arranque", fr: "Chargeur d’amorçage", pl: "Program rozruchowy", ja: "ブートローダー", zh: "引导程序"), self.loader),
            (t!("Ядро", "Kernel", de: "Kernel", es: "Kernel", fr: "Noyau", pl: "Jądro", ja: "カーネル", zh: "内核"), kernel),
            (
                t!("Начальный диск", "Initial disk", de: "Startabbild", es: "Disco inicial", fr: "Disque initial", pl: "Dysk początkowy", ja: "初期ディスク", zh: "初始磁盘"),
                if self.initrd > 0 { self.user.saturating_sub(self.initrd) } else { 0 },
            ),
            (t!("Система", "System", de: "System", es: "Sistema", fr: "Système", pl: "System", ja: "システム", zh: "系统"), self.finish.saturating_sub(self.user)),
            (t!("Сеанс", "Session", de: "Sitzung", es: "Sesión", fr: "Session", pl: "Sesja", ja: "セッション", zh: "会话"), self.session),
        ];
        Some(parts.into_iter().filter(|p| p.1 > 0).map(|(n, us)| (n, secs(us))).collect())
    }
}
fn secs(us: u64) -> f32 {
    (us as f64 / 1e6) as f32
}
fn mark(d: &VariantDict, what: &str) -> u64 {
    d.lookup(&format!("{what}TimestampMonotonic")).ok().flatten().unwrap_or(0)
}

pub fn last() -> Option<Boot> {
    let bus = bus::get(false).ok()?;
    let m = manager(&bus);
    let d = m.props(MANAGER).ok()?;
    let session = bus::get(true).ok().and_then(|b| manager(&b).props(MANAGER).ok()).map_or(0, |d| mark(&d, "Finish").saturating_sub(mark(&d, "Userspace")));
    let marks = Marks { firmware: mark(&d, "Firmware"), loader: mark(&d, "Loader"), initrd: mark(&d, "InitRD"), user: mark(&d, "Userspace"), finish: mark(&d, "Finish"), session };
    let parts = marks.parts()?;
    let units: Vec<Unit> = m.ask(MANAGER, "ListUnitsByPatterns", Some(&(list(&[]), list(&["*.service"])).to_variant())).ok()?.child_value(0).get()?;
    let mut slowest: Vec<(String, f32)> = units
        .into_iter()
        .filter_map(|u| {
            let d = At { bus: &bus, name: SYSTEMD, path: u.6.as_str() }.props("org.freedesktop.systemd1.Unit").ok()?;
            // For one that has run again since, only the last time is known, and that was no part of the start.
            let took = took(mark(&d, "InactiveExit"), mark(&d, "ActiveEnter"), mark(&d, "InactiveEnter"), marks.finish)?;
            Some((u.0, secs(took)))
        })
        .collect();
    slowest.sort_by(|a, b| b.1.total_cmp(&a.1));
    slowest.truncate(10);
    Some(Boot { all: parts.iter().map(|p| p.1).sum(), parts, slowest, starts: starts() })
}
fn starts() -> Vec<f32> {
    // `Startup finished in …`, said by the first process.
    let args = ["--quiet", "--no-pager", "--output=json", "--output-fields=KERNEL_USEC,INITRD_USEC,USERSPACE_USEC", "--reverse", "--lines=6", "MESSAGE_ID=b07a249cd024414a82dd00cd181378ff", "_PID=1"];
    let out = std::process::Command::new("journalctl").args(args).stdin(std::process::Stdio::null()).output();
    out.map(|o| String::from_utf8_lossy(&o.stdout).lines().filter_map(start).collect()).unwrap_or_default()
}
fn start(line: &str) -> Option<f32> {
    let v: serde_json::Value = serde_json::from_str(line).ok()?;
    let of = |k: &str| v.get(k)?.as_str()?.parse::<u64>().ok();
    Some(secs(of("KERNEL_USEC")? + of("INITRD_USEC").unwrap_or(0) + of("USERSPACE_USEC")?))
}
/// From the moment it was wanted until it was there, or through if it is one that does its work and ends.
fn took(from: u64, there: u64, through: u64, finish: u64) -> Option<u64> {
    let to = if there >= from { there } else { through };
    (from > 0 && from < finish && to > from).then(|| to - from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_those_of_systemd_analyze() {
        // `4.841s (firmware) + 16.313s (loader) + 632ms (kernel) + 2.157s (initrd) + 18.900s (userspace)`
        let m = Marks { firmware: 21_155_405, loader: 16_313_986, initrd: 632_632, user: 2_790_016, finish: 21_690_499, session: 183_000 };
        let p = m.parts().unwrap();
        let shown: Vec<String> = p.iter().map(|(n, s)| format!("{n} {s:.2}")).collect();
        assert_eq!(shown, ["Firmware 4.84", "Boot loader 16.31", "Kernel 0.63", "Initial disk 2.16", "System 18.90", "Session 0.18"]);
        // A virtual computer without firmware and initrd.
        let p = Marks { user: 500_000, finish: 2_000_000, ..Default::default() }.parts().unwrap();
        assert_eq!(p, [("Kernel", 0.5), ("System", 1.5)]);
        assert_eq!(Marks { user: 500_000, ..Default::default() }.parts(), None, "still starting");
    }
    #[test]
    fn earlier_starts_are_in_the_journal() {
        let line = r#"{"KERNEL_USEC":"632632","INITRD_USEC":"2157384","USERSPACE_USEC":"18900483","_BOOT_ID":"x"}"#;
        assert_eq!(start(line), Some(21.690499));
        assert_eq!(start(r#"{"KERNEL_USEC":"500000","USERSPACE_USEC":"1500000"}"#), Some(2.0), "without an initial disk");
        assert_eq!(start("-- No entries --"), None);
    }
    #[test]
    fn only_what_ran_during_the_start_counts() {
        assert_eq!(took(100, 300, 0, 1000), Some(200));
        assert_eq!(took(100, 0, 400, 1000), Some(300), "one that does its work and ends");
        assert_eq!(took(2000, 9000, 0, 1000), None, "it ran hours later");
        assert_eq!(took(0, 0, 0, 1000), None);
        assert_eq!(took(100, 0, 0, 1000), None, "not there yet");
    }
}
