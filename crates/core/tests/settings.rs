//! Nobody loses a setting with a new version.
use smooth_core::config::{Config, Island};
use toml::{Table, Value};

/// Every setting there was in the bar before 1.0.13, each of them changed.
const OLD: &str = include_str!("settings-0.6.toml");

fn leaves(t: &Table, path: &str, out: &mut Vec<(String, Value)>) {
    for (k, v) in t {
        let path = format!("{path}/{k}");
        match v {
            Value::Table(t) => leaves(t, &path, out),
            v => out.push((path, v.clone())),
        }
    }
}
fn all(text: &str) -> Vec<(String, Value)> {
    let mut v = vec![];
    leaves(&text.parse().unwrap(), "", &mut v);
    v
}
fn find<'a>(v: &'a [(String, Value)], path: &str) -> Option<&'a Value> {
    v.iter().find(|x| x.0 == path).map(|x| &x.1)
}
fn written(c: &Config) -> String {
    let p = std::env::temp_dir().join(format!("smooth-settings-{}-{:?}.toml", std::process::id(), std::thread::current().id()));
    c.save(&p).unwrap();
    let t = std::fs::read_to_string(&p).unwrap();
    let _ = std::fs::remove_file(p);
    t
}

#[test]
fn a_file_of_the_old_bar_keeps_every_value() {
    let (old, usual) = (all(OLD), all(&written(&Config::default())));
    assert!(old.len() > 65);
    for (path, v) in &old {
        assert_ne!(find(&usual, path), Some(v), "{path} says nothing: it is the same as without the file");
    }
    let c = Config::parse(OLD);
    let now = all(&written(&c));
    for (path, v) in &old {
        assert_eq!(find(&now, path), Some(v), "{path}");
    }
    assert_eq!(Config::parse(&written(&c)), c);
    assert!(Island::ALL.iter().all(|i| c.bar.order.contains(i)), "the file has every island");
}

#[test]
fn putting_back_the_settings_keeps_what_is_ones_own() {
    let mut c = Config::parse(OLD);
    c.restore();
    let (old, now) = (all(OLD), all(&written(&c)));
    for path in
        ["/general/name", "/bar/pins", "/bar/start_pins", "/bar/hidden_apps", "/bar/tray_pins", "/alerts/muted", "/games/exes", "/feeds/github", "/feeds/calendars", "/ai/sources", "/ai/accounts/one"]
    {
        assert_eq!(find(&now, path), find(&old, path), "{path}");
    }
    assert_ne!(find(&now, "/ai/count"), find(&old, "/ai/count"));
}
