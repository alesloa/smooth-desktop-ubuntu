//! A computer without the settings of GNOME, such as one with another desktop. Alone in here: it changes what the whole process sees.

use smooth_kit::theme;

#[test]
fn colours_are_there_without_the_settings_of_gnome() {
    let none = std::env::temp_dir().join(format!("smooth-bare-{}", std::process::id()));
    std::fs::create_dir_all(&none).unwrap();
    // Nothing else runs yet that could read them.
    unsafe {
        for k in ["XDG_DATA_DIRS", "XDG_DATA_HOME", "SMOOTH_HOME"] {
            std::env::set_var(k, &none);
        }
        std::env::remove_var("GSETTINGS_SCHEMA_DIR");
    }
    assert!(gtk::gio::SettingsSchemaSource::default().is_none_or(|s| s.lookup("org.gnome.desktop.interface", true).is_none()));
    // It is light, as Ubuntu begins.
    assert!(!theme::pal().dark);
    std::fs::remove_dir_all(none).unwrap();
}
