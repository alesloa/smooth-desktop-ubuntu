//! The page `Boost`: what makes a slow computer faster for a while. All of it can be taken back.
use super::bus::{self, At};
use super::{Error, Result};
use smooth_kit::gio::DBusConnection;
use smooth_kit::glib::Variant;
use smooth_kit::t;
use std::collections::HashMap;

/// The name of today, and the one before it.
const NAMES: [(&str, &str); 2] = [("org.freedesktop.UPower.PowerProfiles", "/org/freedesktop/UPower/PowerProfiles"), ("net.hadess.PowerProfiles", "/net/hadess/PowerProfiles")];

/// Asks the first of the two that answers.
fn with<T>(f: impl Fn(&At, &str) -> Option<T>) -> Option<T> {
    let bus: DBusConnection = bus::get(false).ok()?;
    NAMES.iter().find_map(|(name, path)| f(&At { bus: &bus, name, path }, name))
}
/// The power profiles of the desktop: `power-saver`, `balanced`, `performance`.
pub fn profiles() -> Vec<String> {
    let all: Vec<HashMap<String, Variant>> = with(|at, i| at.prop(i, "Profiles")).unwrap_or_default();
    all.iter().filter_map(|p| p.get("Profile")?.get()).collect()
}
pub fn profile() -> Option<String> {
    with(|at, i| at.prop(i, "ActiveProfile"))
}
pub fn set_profile(id: &str) -> Result<()> {
    with(|at, i| at.prop::<String>(i, "ActiveProfile").map(|_| at.set(i, "ActiveProfile", id))).unwrap_or_else(|| {
        Err(Error::new(t!("На этом компьютере нет профилей питания", "This computer has no power profiles", de: "Dieser Computer hat keine Energieprofile", es: "Este equipo no tiene perfiles de energía", fr: "Cet ordinateur n’a pas de profils d’alimentation", pl: "Ten komputer nie ma profili zasilania", ja: "このコンピューターには電源プロファイルがありません", zh: "这台计算机没有电源配置文件")))
    })
}
/// Why `performance` is slower than it could be, in a word of the system: `lap-detected`, `high-operating-temperature`.
pub fn held_back() -> Option<String> {
    with(|at, i| at.prop::<String>(i, "PerformanceDegraded")).filter(|s| !s.is_empty())
}

/// Bytes of files that are kept in memory and could go.
pub fn caches() -> u64 {
    std::fs::read_to_string("/proc/meminfo").map_or(0, |t| kept(&t))
}
fn kept(meminfo: &str) -> u64 {
    let of = |key: &str| meminfo.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix(':')?.trim().strip_suffix(" kB")?.parse::<u64>().ok()).unwrap_or(0) * 1024;
    // Shared memory is counted with the files, but it is in use. What is not written yet has to be written first.
    (of("Cached") + of("Buffers") + of("SReclaimable")).saturating_sub(of("Shmem") + of("Dirty") + of("Mapped"))
}
/// Lets go of files kept in memory. Needs a password.
pub fn drop_caches() -> Result<u64> {
    let before = caches();
    super::process::root("sync && echo 3 > /proc/sys/vm/drop_caches", &[])?;
    Ok(before.saturating_sub(caches()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_could_go_is_not_all_of_the_cache() {
        let text = "MemTotal:       59000000 kB\nMemFree:  100 kB\nBuffers:  50 kB\nCached:  1000 kB\nSwapCached:  7 kB\nDirty: 10 kB\nMapped: 200 kB\nShmem:  300 kB\nSReclaimable: 60 kB\n";
        assert_eq!(kept(text), (1000 + 50 + 60 - 300 - 10 - 200) * 1024);
        assert_eq!(kept(""), 0);
    }
    #[test]
    fn the_profile_in_use_is_one_of_them() {
        // Only read: whoever uses this computer has chosen one.
        if let Some(p) = profile() {
            assert!(profiles().contains(&p), "{p}");
        }
    }
}
