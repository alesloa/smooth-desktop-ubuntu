//! No word is cut off in any language. The program draws the pages that are mostly words, and says what did not fit.
//! Each language has a process of its own, for there can be only one in a program.
use std::process::Command;

const VIEWS: [&str; 15] = [
    "notes",
    "quick",
    "quick-display",
    "power",
    "settings-general",
    "settings-look",
    "settings-bar",
    "settings-home",
    "settings-search",
    "settings-alerts",
    "settings-keys",
    "settings-ai",
    "settings-feeds",
    "settings-privacy",
    "settings-about",
];

fn cut(language: &str, n: usize, view: &str) -> Vec<String> {
    let home = std::env::temp_dir().join(format!("smooth-fits-{}-{language}-{n}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    // Without the typefaces that somebody has added at home, so that the widths are those of every Ubuntu.
    let mut c = Command::new(env!("CARGO_BIN_EXE_smooth"));
    c.args(["--render", view]).arg(home.join("out.png")).args([language, "whole"]).env_clear().env("HOME", &home).env("SMOOTH_HOME", home.join("smooth"));
    c.env("GSETTINGS_BACKEND", "memory").env("DBUS_SESSION_BUS_ADDRESS", format!("unix:path={}", home.join("none").display()));
    let out = c.output().unwrap();
    let _ = std::fs::remove_dir_all(&home);
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{language} {view}: {said}");
    said.lines().filter_map(|l| l.strip_prefix("does not fit: ")).map(|t| format!("{language} {view}: {t}")).collect()
}

/// The typeface that comes with the program has Latin letters only. For the others Ubuntu has these.
fn there(family: &str) -> bool {
    Command::new("fc-list").args([family, "family"]).output().is_ok_and(|o| !o.stdout.is_empty())
}

#[test]
fn no_word_is_cut_off() {
    let mut languages = vec!["en", "cs", "de", "es", "fr", "hu", "it", "pl", "pt", "tr"];
    languages.extend(there("Noto Sans").then_some("ru"));
    languages.extend(there("Noto Sans CJK JP").then_some("ja"));
    let bad: Vec<String> = std::thread::scope(|s| {
        let all: Vec<_> = languages.into_iter().map(|l| s.spawn(move || VIEWS.iter().enumerate().flat_map(|(n, v)| cut(l, n, v)).collect::<Vec<_>>())).collect();
        all.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
