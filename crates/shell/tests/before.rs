//! The real program gives back what was set before it, whatever state a copy that was cut off has left behind. It runs
//! with a home of its own and without a desktop, so nothing here reaches the one somebody is working on.
use std::path::{Path, PathBuf};
use std::process::Command;

const OURS: &str = "io.github.alesloa.Smooth.Files.desktop";
const THEIRS: &str = "org.gnome.Nautilus.desktop";

struct Home(PathBuf);
impl Home {
    fn new(name: &str) -> Home {
        let at = std::env::temp_dir().join(format!("smooth-before-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&at);
        for d in ["config", "data/smooth", "data/dbus-1/services", "run"] {
            std::fs::create_dir_all(at.join(d)).unwrap();
        }
        Home(at)
    }
    fn list(&self) -> PathBuf {
        self.0.join("config/mimeapps.list")
    }
    fn service(&self) -> PathBuf {
        self.0.join("data/dbus-1/services/org.freedesktop.FileManager1.service")
    }
    fn memory(&self) -> PathBuf {
        self.0.join("data/smooth/before.json")
    }
    fn restore(&self) {
        let at = |d: &str| self.0.join(d);
        let mut c = Command::new(env!("CARGO_BIN_EXE_smooth"));
        c.arg("--restore").env_clear().env("HOME", &self.0).env("SMOOTH_HOME", at("smooth")).env("XDG_RUNTIME_DIR", at("run"));
        c.env("XDG_CONFIG_HOME", at("config")).env("XDG_DATA_HOME", at("data")).env("XDG_CACHE_HOME", at("cache"));
        c.env("GSETTINGS_BACKEND", "memory").env("DBUS_SESSION_BUS_ADDRESS", format!("unix:path={}", at("run/none").display()));
        assert!(c.status().unwrap().success());
    }
}
impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn list(app: &str) -> String {
    format!("[Default Applications]\ntext/plain=x.desktop\ninode/directory={app}\n")
}
fn text(f: &Path) -> Option<String> {
    std::fs::read_to_string(f).ok()
}
fn memory(was: &str, ours: &str, done: bool) -> String {
    format!(r#"{{"folders":{{"was":{was},"ours":["{ours}"],"done":{done},"theirs":false}}}}"#)
}

#[test]
fn a_copy_that_was_cut_off_is_cleaned_up_after() {
    let both = format!("{OURS};{THEIRS}");
    let was = format!("\"{THEIRS}\"");
    // What is in the list, what was written down, and what has to be in the list afterwards.
    let cases = [
        ("running", &both, Some(memory(&was, OURS, true)), THEIRS),
        ("written down, not changed", &THEIRS.to_string(), Some(memory(&was, OURS, false)), THEIRS),
        ("changed, not noted", &both, Some(memory(&was, OURS, false)), THEIRS),
        ("given back, not forgotten", &THEIRS.to_string(), Some(memory(&was, OURS, true)), THEIRS),
        ("somebody has chosen another", &"other.desktop".to_string(), Some(memory(&was, OURS, true)), "other.desktop"),
        ("the memory is lost", &both, None, THEIRS),
        ("the memory is broken", &both, Some("{".into()), THEIRS),
    ];
    for (name, now, kept, then) in cases {
        let h = Home::new("cut");
        std::fs::write(h.list(), list(now)).unwrap();
        if let Some(k) = kept {
            std::fs::write(h.memory(), k).unwrap();
        }
        // Once more changes nothing.
        for _ in 0..2 {
            h.restore();
            assert_eq!(text(&h.list()), Some(list(then)), "{name}");
        }
        assert!(name.ends_with("broken") || !h.memory().exists(), "{name}");
    }
}

#[test]
fn a_service_of_ours_goes_and_another_stays() {
    let h = Home::new("service");
    for (exec, stays) in [("/home/user/.local/bin/smooth-files --service", false), ("/usr/bin/nautilus --gapplication-service", true)] {
        let s = format!("[D-BUS Service]\nName=org.freedesktop.FileManager1\nExec={exec}\n");
        std::fs::write(h.service(), &s).unwrap();
        h.restore();
        assert_eq!(text(&h.service()), stays.then_some(s));
    }
    assert!(!h.list().exists(), "nothing is written where nothing was");
}
