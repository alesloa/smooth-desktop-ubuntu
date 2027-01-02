//! The typefaces that come with the program. Nothing is installed: fontconfig takes them as files that only exist in
//! the memory of this process.
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::io::Write;
use std::os::fd::{FromRawFd, IntoRawFd};
use std::sync::Once;

/// Made by Microsoft to stand in for Segoe UI: the same widths, close shapes, and free to give away.
pub const TEXT: &str = "Selawik";
pub const ICONS: &str = "Smooth Icons";
pub const ICONS_FILLED: &str = "Smooth Icons Filled";

const FILES: [&[u8]; 9] = [
    include_bytes!("../fonts/selawk.ttf"),
    include_bytes!("../fonts/selawksb.ttf"),
    include_bytes!("../fonts/selawkb.ttf"),
    include_bytes!("../fonts/figures.ttf"),
    include_bytes!("../fonts/figuressb.ttf"),
    include_bytes!("../fonts/figuresb.ttf"),
    include_bytes!("../fonts/icons.ttf"),
    include_bytes!("../fonts/icons-filled.ttf"),
    include_bytes!("../fonts/weather.ttf"),
];

/// The typeface for text as files, for a program that is not ours and is to look like it.
pub fn selawik() -> [(&'static str, &'static [u8]); 3] {
    [("selawk.ttf", FILES[0]), ("selawksb.ttf", FILES[1]), ("selawkb.ttf", FILES[2])]
}

/// Selawik knows Latin letters only. Noto, which steps in for the others, is drawn larger than Segoe UI: 0.94
/// makes the letters that both have equally wide on average. Japanese syllables are set close, as in Yu Gothic UI. The
/// eight signs of the weather look as they do on Windows, and the 1 has a foot, as the one of Segoe UI Variable.
const RULES: &CStr = cr#"<?xml version="1.0"?>
<!DOCTYPE fontconfig SYSTEM "urn:fontconfig:fonts.dtd">
<fontconfig>
  <match target="pattern">
    <test name="family"><string>emoji</string></test>
    <edit name="family" mode="prepend_first" binding="strong"><string>Smooth Weather</string></edit>
  </match>
  <match target="pattern">
    <test name="family"><string>Selawik</string></test>
    <edit name="family" mode="prepend_first" binding="strong"><string>Smooth Figures</string></edit>
  </match>
  <match target="font">
    <test target="pattern" name="family"><string>Selawik</string></test>
    <test name="family"><string>Noto Sans</string></test>
    <edit name="pixelsize" mode="assign"><times><name>pixelsize</name><double>0.94</double></times></edit>
  </match>
  <match target="font">
    <test target="pattern" name="family"><string>Selawik</string></test>
    <test name="family"><string>Noto Sans CJK JP</string></test>
    <edit name="fontfeatures" mode="append"><string>palt</string></edit>
  </match>
</fontconfig>"#;

#[link(name = "fontconfig")]
extern "C" {
    fn FcConfigAppFontAddFile(config: *mut c_void, file: *const c_char) -> c_int;
    fn FcConfigGetCurrent() -> *mut c_void;
    fn FcConfigParseAndLoadFromMemory(config: *mut c_void, rules: *const c_char, complain: c_int) -> c_int;
}

/// Before the first text: fonts that come later are not looked at.
pub fn load() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        for font in FILES {
            if let Err(e) = add(font) {
                eprintln!("cannot load a typeface: {e}");
            }
        }
        if unsafe { FcConfigParseAndLoadFromMemory(FcConfigGetCurrent(), RULES.as_ptr(), 1) } == 0 {
            eprintln!("cannot load the rules for typefaces");
        }
    });
}

/// One more typeface that only this process can see.
pub fn add(font: &[u8]) -> std::io::Result<()> {
    let mut file = unsafe {
        let fd = libc::memfd_create(c"smooth-font".as_ptr(), libc::MFD_CLOEXEC);
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        std::fs::File::from_raw_fd(fd)
    };
    file.write_all(font)?;
    // It stays open as long as the program runs, because fonts are read piece by piece.
    let path = CString::new(format!("/proc/self/fd/{}", file.into_raw_fd()))?;
    // Zero stands for the configuration that is in use, which is where pango looks.
    match unsafe { FcConfigAppFontAddFile(std::ptr::null_mut(), path.as_ptr()) } {
        0 => Err(std::io::Error::other("fontconfig does not take it")),
        _ => Ok(()),
    }
}
