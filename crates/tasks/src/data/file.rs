//! The small files of `/proc` and `/sys`. Opening one costs as much as reading it, so what is read every time stays open.
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::path::Path;
use std::str::FromStr;

pub struct Kept(File);
impl Kept {
    pub fn open(path: impl AsRef<Path>) -> Option<Kept> {
        File::open(path).ok().map(Kept)
    }
    /// What the kernel hands out in one piece. Empty: the process or the device is gone.
    pub fn once<'a>(&self, buf: &'a mut Vec<u8>) -> &'a [u8] {
        if buf.len() < 16 << 10 {
            buf.resize(16 << 10, 0);
        }
        loop {
            match self.0.read_at(buf, 0) {
                Ok(n) if n == buf.len() => buf.resize(n * 2, 0),
                Ok(n) => return &buf[..n],
                Err(_) => return &[],
            }
        }
    }
    /// The same for lists, of which one call gives only a part.
    pub fn all<'a>(&self, buf: &'a mut Vec<u8>) -> &'a [u8] {
        let mut at = 0;
        loop {
            if buf.len() < at + (16 << 10) {
                buf.resize(at + (64 << 10), 0);
            }
            match self.0.read_at(&mut buf[at..], at as u64) {
                Ok(0) | Err(_) => return &buf[..at],
                Ok(n) => at += n,
            }
        }
    }
    pub fn number<T: FromStr>(&self) -> Option<T> {
        self.word(|s| s.parse().ok())
    }
    pub fn text(&self) -> Option<String> {
        self.word(|s| Some(s.into()))
    }
    fn word<T>(&self, f: impl FnOnce(&str) -> Option<T>) -> Option<T> {
        let mut b = [0; 64];
        let n = self.0.read_at(&mut b, 0).ok()?;
        f(std::str::from_utf8(&b[..n]).ok()?.trim())
    }
}

/// All of a file, without the space around it. `None` if it is not there or empty.
pub fn text(path: impl AsRef<Path>) -> Option<String> {
    let t = String::from_utf8_lossy(&std::fs::read(path).ok()?).trim().to_string();
    (!t.is_empty()).then_some(t)
}
pub fn number<T: FromStr>(path: impl AsRef<Path>) -> Option<T> {
    text(path)?.parse().ok()
}
/// The names in a folder, in order.
pub fn names(path: impl AsRef<Path>) -> Vec<String> {
    let mut all: Vec<String> = std::fs::read_dir(path).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    all.sort_by(|a, b| natural(a).cmp(&natural(b)));
    all
}
/// `cpu2` before `cpu10`.
fn natural(s: &str) -> (&str, u64, &str) {
    let at = s.find(|c: char| c.is_ascii_digit()).unwrap_or(s.len());
    let end = s[at..].find(|c: char| !c.is_ascii_digit()).map_or(s.len(), |n| at + n);
    (&s[..at], s[at..end].parse().unwrap_or(0), &s[end..])
}
/// `0-3,8` as numbers.
pub fn list(s: &str) -> Vec<usize> {
    let mut all = vec![];
    for part in s.trim().split(',').filter(|p| !p.is_empty()) {
        let (a, b) = part.split_once('-').unwrap_or((part, part));
        if let (Ok(a), Ok(b)) = (a.trim().parse::<usize>(), b.trim().parse::<usize>()) {
            all.extend(a..=b.min(a + 4096));
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_of_processors() {
        assert_eq!(list("0-3,8,10-11\n"), [0, 1, 2, 3, 8, 10, 11]);
        assert!(list("\n").is_empty());
    }
    #[test]
    fn numbers_in_names_are_in_order() {
        let mut v = ["cpu10", "cpu2", "cpufreq", "cpu0"];
        v.sort_by(|a, b| natural(a).cmp(&natural(b)));
        assert_eq!(v, ["cpu0", "cpu2", "cpu10", "cpufreq"]);
    }
    #[test]
    fn a_kept_file_says_what_is_new() {
        let path = std::env::temp_dir().join(format!("smooth-kept-{}", std::process::id()));
        std::fs::write(&path, "41\n").unwrap();
        let k = Kept::open(&path).unwrap();
        assert_eq!(k.number::<u32>(), Some(41));
        std::fs::write(&path, "x".repeat(200_000)).unwrap();
        let mut buf = vec![];
        assert_eq!((k.once(&mut buf).len(), k.number::<u32>()), (200_000, None));
        assert_eq!(k.all(&mut buf).len(), 200_000);
        std::fs::remove_file(path).unwrap();
    }
}
