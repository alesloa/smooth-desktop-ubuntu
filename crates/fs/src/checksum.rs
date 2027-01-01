//! Sums to compare files by.
use crate::Cancel;
use sha2::digest::{Digest, DynDigest};
use std::io::Read;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Md5,
    Sha1,
    Sha256,
    Sha512,
}
impl Kind {
    pub const ALL: [Kind; 4] = [Kind::Md5, Kind::Sha1, Kind::Sha256, Kind::Sha512];
    pub fn name(self) -> &'static str {
        match self {
            Kind::Md5 => "MD5",
            Kind::Sha1 => "SHA-1",
            Kind::Sha256 => "SHA-256",
            Kind::Sha512 => "SHA-512",
        }
    }
    /// How many digits it has.
    fn digits(self) -> usize {
        match self {
            Kind::Md5 => 32,
            Kind::Sha1 => 40,
            Kind::Sha256 => 64,
            Kind::Sha512 => 128,
        }
    }
}
/// On a thread. `step` hears how many bytes are done.
pub fn sum(path: &Path, kind: Kind, stop: &Cancel, step: &mut dyn FnMut(u64)) -> std::io::Result<String> {
    let mut from = crate::ops::sys::open_file(path)?;
    let mut sum: Box<dyn DynDigest> = match kind {
        Kind::Md5 => Box::new(md5::Md5::new()),
        Kind::Sha1 => Box::new(sha1::Sha1::new()),
        Kind::Sha256 => Box::new(sha2::Sha256::new()),
        Kind::Sha512 => Box::new(sha2::Sha512::new()),
    };
    let (mut buf, mut done) = (vec![0; 1 << 20], 0);
    loop {
        if stop.is() {
            return Err(std::io::ErrorKind::Interrupted.into());
        }
        let n = match from.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        sum.update(&buf[..n]);
        done += n as u64;
        step(done);
    }
    Ok(sum.finalize().iter().map(|b| format!("{b:02x}")).collect())
}
/// Which kind a text looks like, if it is such a sum at all. Spaces around it do not matter, other text does.
pub fn kind_of(text: &str) -> Option<Kind> {
    let text = text.trim();
    Kind::ALL.into_iter().find(|k| k.digits() == text.len() && text.bytes().all(|b| b.is_ascii_hexdigit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_sums() {
        let at = std::env::temp_dir().join(format!("smooth-sum-{}", std::process::id()));
        std::fs::write(&at, "abc").unwrap();
        let mut seen = 0;
        let mut of = |k| sum(&at, k, &Cancel::default(), &mut |n| seen = n).unwrap();
        assert_eq!(of(Kind::Md5), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(of(Kind::Sha1), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(of(Kind::Sha256), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert!(of(Kind::Sha512).starts_with("ddaf35a193617abacc417349ae204131"));
        assert_eq!(seen, 3);
        let stop = Cancel::default();
        stop.cancel();
        assert!(sum(&at, Kind::Md5, &stop, &mut |_| ()).is_err());
        std::fs::remove_file(&at).unwrap();
        assert!(sum(&at, Kind::Md5, &Cancel::default(), &mut |_| ()).is_err());
    }
    #[test]
    fn a_sum_is_alone_in_its_text() {
        let sum = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(kind_of(&format!(" \t{}\r\n", sum.to_uppercase())), Some(Kind::Sha256));
        for other in ["", &sum[1..], &format!("{sum}0"), &format!("{sum}  file.zip"), &sum.replace('b', "g"), &"é".repeat(32)] {
            assert_eq!(kind_of(other), None, "{other}");
        }
        assert_eq!((kind_of(&sum[..32]), kind_of(&sum.repeat(2))), (Some(Kind::Md5), Some(Kind::Sha512)));
    }
}
