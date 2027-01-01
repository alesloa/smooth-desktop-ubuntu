//! What the apps remember: small TOML files in `apps` in the data folder of Smooth.
use serde::{de::DeserializeOwned, Serialize};
use std::path::PathBuf;

/// The data folder of Smooth, `SMOOTH_HOME` if that is set.
pub fn root() -> PathBuf {
    std::env::var_os("SMOOTH_HOME").map(PathBuf::from).unwrap_or_else(|| gtk::glib::user_data_dir().join("smooth"))
}
pub fn dir() -> PathBuf {
    root().join("apps")
}
/// A file that is missing is the same as one with the defaults. One that makes no sense too, and it is kept as `.bad`:
/// the next `save` would take its place.
pub fn load<T: DeserializeOwned + Default>(name: &str) -> T {
    let file = dir().join(name);
    let Some(text) = smooth_core::store::read(&file) else { return T::default() };
    toml::from_str(&text).unwrap_or_else(|e| {
        eprintln!("cannot read {name}, it is kept as .bad: {e}");
        let _ = std::fs::rename(&file, file.with_extension("bad"));
        T::default()
    })
}
pub fn save<T: Serialize>(name: &str, value: &T) {
    if let Err(e) = try_save(name, value) {
        eprintln!("cannot keep {name}: {e}");
    }
}
/// For what must not go on when it cannot be kept.
pub fn try_save<T: Serialize>(name: &str, value: &T) -> std::io::Result<()> {
    let text = toml::to_string_pretty(value).map_err(std::io::Error::other)?;
    let _ = std::fs::create_dir_all(dir());
    smooth_core::store::write_atomic(&dir().join(name), text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_makes_no_sense_is_kept() {
        let home = std::env::temp_dir().join(format!("sdu-kit-{}", std::process::id()));
        std::env::set_var("SMOOTH_HOME", &home);
        type Kept = std::collections::BTreeMap<String, u32>;
        assert_eq!(load::<Kept>("a.toml"), Kept::new());
        assert!(!dir().join("a.bad").exists(), "there was none");
        save("a.toml", &Kept::from([("one".into(), 1)]));
        assert_eq!(load::<Kept>("a.toml")["one"], 1);
        let text = "one = 1\ntwo = 2 and a half\n";
        std::fs::write(dir().join("a.toml"), text).unwrap();
        assert_eq!(load::<Kept>("a.toml"), Kept::new());
        save("a.toml", &Kept::new());
        assert_eq!(std::fs::read_to_string(dir().join("a.bad")).unwrap(), text);
        std::fs::remove_dir_all(home).unwrap();
    }
}
