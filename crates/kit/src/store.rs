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
/// A file that is missing or wrong is the same as one with the defaults.
pub fn load<T: DeserializeOwned + Default>(name: &str) -> T {
    std::fs::read_to_string(dir().join(name)).ok().and_then(|t| toml::from_str(&t).ok()).unwrap_or_default()
}
pub fn save<T: Serialize>(name: &str, value: &T) {
    let text = match toml::to_string_pretty(value) {
        Ok(t) => t,
        Err(e) => return eprintln!("cannot keep {name}: {e}"),
    };
    let _ = std::fs::create_dir_all(dir());
    if let Err(e) = smooth_core::store::write_atomic(&dir().join(name), text.as_bytes()) {
        eprintln!("cannot keep {name}: {e}");
    }
}
