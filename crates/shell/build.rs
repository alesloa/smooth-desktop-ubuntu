//! Puts the extension, the look of Ubuntu's settings and the icon into the program, so that one file is all a user needs.
use std::fmt::Write;
use std::path::{Path, PathBuf};

/// The sizes of the icon that a theme has folders for.
const SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];

fn main() {
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let from = std::fs::canonicalize("../../extension").expect("the folder `extension`");
    // Seen from here, so that two checkouts with one folder for what they build do not take each other's.
    println!("cargo:rerun-if-changed=../../extension");
    println!("cargo:rerun-if-changed=res/smooth-desktop.ico");
    println!("cargo:rerun-if-changed=res/settings");

    let mut code = String::new();
    for (name, from) in [("EXTENSION", from), ("SETTINGS", std::fs::canonicalize("res/settings").expect("the look of the settings"))] {
        writeln!(code, "pub const {name}: &[(&str, &[u8])] = &[").unwrap();
        let mut all = vec![];
        collect(&from, &mut all);
        all.sort();
        for f in all {
            writeln!(code, "    ({:?}, include_bytes!({f:?})),", f.strip_prefix(&from).unwrap()).unwrap();
        }
        code += "];\n";
    }
    code += "pub const ICONS: &[(u32, &[u8])] = &[\n";
    let ico = std::fs::read("res/smooth-desktop.ico").expect("the icon");
    for size in SIZES {
        let to = out.join(format!("{size}.png"));
        std::fs::write(&to, picture(&ico, size).unwrap_or_else(|| panic!("smooth-desktop.ico has no PNG of {size}×{size}"))).unwrap();
        writeln!(code, "    ({size}, include_bytes!({to:?})),").unwrap();
    }
    code += "];\n";
    std::fs::write(out.join("files.rs"), code).unwrap();
}

/// Every file in the folder and below it, but for the hidden ones that editors leave.
fn collect(dir: &Path, all: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().map(|e| e.unwrap()) {
        if e.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        if e.path().is_dir() {
            collect(&e.path(), all);
        } else {
            all.push(e.path());
        }
    }
}

/// An `.ico` is a list of whole pictures: a head of 6 bytes, then 16 for each, with its width, length and place.
fn picture(ico: &[u8], size: u32) -> Option<&[u8]> {
    let number = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize;
    // 256 does not fit into a byte and is written as 0.
    let e = ico[6..].chunks_exact(16).take(ico[4] as usize).find(|e| u32::from(e[0]) == size % 256)?;
    let (len, at) = (number(&e[8..]), number(&e[12..]));
    ico.get(at..at + len).filter(|p| p.starts_with(b"\x89PNG"))
}
