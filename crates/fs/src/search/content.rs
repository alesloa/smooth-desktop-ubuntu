//! What is written in files: texts in any encoding, letters and tables of office programs, books, and PDF.
use crate::thumbs::outside;
use crate::Cancel;
use regex::bytes::{Regex, RegexBuilder};
use std::ffi::OsStr;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

/// Words that all have to be there.
pub struct Words(Vec<(Regex, bool)>);
impl Words {
    pub fn new(all: &[String]) -> Option<Words> {
        // Any space will do for a space: lines end where they have to.
        let one = |w: &String| {
            let pattern = w.split_whitespace().map(regex::escape).collect::<Vec<_>>().join(r"\s+");
            RegexBuilder::new(&pattern).case_insensitive(true).build().ok().map(|r| (r, w.is_ascii()))
        };
        all.iter().map(one).collect::<Option<_>>().map(Words)
    }
    fn in_text(&self, text: &[u8]) -> bool {
        self.0.iter().all(|w| w.0.is_match(text))
    }
    fn ascii(&self) -> bool {
        self.0.iter().all(|w| w.1)
    }
}
/// How much of a file is in memory, and how far a word may reach from one piece into the next.
const PIECE: usize = 1 << 20;
const OVER: usize = 1 << 12;
/// Documents are unpacked as a whole.
const DOCUMENT: u64 = 100 << 20;

pub fn has(path: &Path, size: u64, words: &Words, stop: &Cancel) -> bool {
    let end = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    match end.as_str() {
        "pdf" if size < DOCUMENT => outside::about(path, "pdftotext", &[OsStr::new("-q"), path.as_os_str(), OsStr::new("-")], DOCUMENT, stop).is_some_and(|t| words.in_text(&t)),
        "docx" | "docm" | "xlsx" | "xlsm" | "pptx" | "pptm" | "odt" | "ods" | "odp" | "epub" if size < DOCUMENT => document(path, stop).is_some_and(|t| words.in_text(&t)),
        _ => text(path, words, stop).unwrap_or(false),
    }
}
/// Everything between the tags of the parts that hold text.
fn document(path: &Path, stop: &Cancel) -> Option<Vec<u8>> {
    let mut zip = zip::ZipArchive::new(BufReader::new(File::open(path).ok()?)).ok()?;
    let mut all = vec![];
    for i in 0..zip.len() {
        if stop.is() || all.len() as u64 > DOCUMENT {
            break;
        }
        let Ok(f) = zip.by_index(i) else { continue };
        let Ok(name) = f.name().map(|n| n.to_lowercase()) else { continue };
        let of_word = name.starts_with("word/") && !name.contains("style") && !name.contains("theme") && !name.contains("font") && !name.contains("settings");
        let text = of_word || name == "content.xml" || name == "xl/sharedstrings.xml" || name.starts_with("ppt/slides/") || name.ends_with("html") || name.ends_with(".htm");
        if !text || name.ends_with(".rels") || name.contains("/media/") {
            continue;
        }
        let mut xml = vec![];
        let _ = f.take(DOCUMENT).read_to_end(&mut xml);
        strip(&xml, &mut all);
    }
    Some(all)
}
/// What is written in a letter, a table or a book, for reading.
pub fn written(path: &Path, stop: &Cancel) -> Option<String> {
    let all = document(path, stop)?;
    let text = String::from_utf8_lossy(&all[..all.len().min(512 << 10)]).into_owned();
    let mut out = String::new();
    let mut empty = true;
    for line in text.lines().map(str::trim_end) {
        // One empty line is a space between two parts, more are only noise.
        if !(line.is_empty() && empty) {
            out.push_str(line);
            out.push('\n');
        }
        empty = line.is_empty();
    }
    (!out.trim().is_empty()).then_some(out)
}
fn strip(xml: &[u8], to: &mut Vec<u8>) {
    let mut rest = xml;
    while let Some(i) = rest.iter().position(|c| *c == b'<') {
        unescape(&rest[..i], to);
        let Some(end) = rest[i..].iter().position(|c| *c == b'>') else { return };
        let tag = &rest[i + 1..i + end];
        // A paragraph, a cell or a line ends here. Other tags are in the middle of words.
        let name: Vec<u8> = tag.iter().skip_while(|c| **c == b'/').take_while(|c| !c.is_ascii_whitespace() && **c != b'/').copied().collect();
        if [&b"w:p"[..], b"w:tab", b"w:br", b"a:p", b"si", b"text:p", b"text:h", b"text:tab", b"text:s", b"text:line-break", b"p", b"br", b"div", b"li", b"td", b"h1", b"h2", b"h3", b"title"]
            .contains(&name.as_slice())
        {
            to.push(b'\n');
        }
        rest = &rest[i + end + 1..];
    }
    unescape(rest, to);
}
fn unescape(text: &[u8], to: &mut Vec<u8>) {
    if !text.contains(&b'&') {
        return to.extend(text);
    }
    let mut s = String::from_utf8_lossy(text).into_owned();
    for (a, b) in [("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&apos;", "'"), ("&#39;", "'"), ("&nbsp;", " "), ("&amp;", "&")] {
        s = s.replace(a, b);
    }
    to.extend(s.bytes());
}
/// Piece by piece. Programs, pictures and the like are left out: they have zeros where no text has any.
fn text(path: &Path, words: &Words, stop: &Cancel) -> std::io::Result<bool> {
    let mut from = File::open(path)?;
    let mut buf = vec![0; PIECE];
    let (mut have, mut first, mut wide) = (0, true, None);
    let mut seen = vec![false; words.0.len()];
    loop {
        if stop.is() {
            return Ok(false);
        }
        let mut n = 0;
        while have + n < PIECE {
            match from.read(&mut buf[have + n..])? {
                0 => break,
                k => n += k,
            }
        }
        if n == 0 {
            return Ok(false);
        }
        let all = &buf[..have + n];
        if std::mem::take(&mut first) {
            wide = match all {
                [0xff, 0xfe, ..] => Some(encoding_rs::UTF_16LE),
                [0xfe, 0xff, ..] => Some(encoding_rs::UTF_16BE),
                _ if all[..all.len().min(8000)].contains(&0) => return Ok(false),
                // ASCII is the same in all of the others.
                _ if words.ascii() || std::str::from_utf8(all).is_ok() || cut_only(all) => None,
                _ => Some(guess(all)),
            };
        }
        let decoded;
        let text = match wide {
            Some(e) => {
                decoded = e.decode_without_bom_handling(all).0;
                decoded.as_bytes()
            }
            None => all,
        };
        for (seen, w) in seen.iter_mut().zip(&words.0) {
            *seen = *seen || w.0.is_match(text);
        }
        if seen.iter().all(|s| *s) {
            return Ok(true);
        }
        let all = have + n;
        have = if all == PIECE { OVER } else { 0 };
        buf.copy_within(all - have..all, 0);
        if have == 0 {
            return Ok(false);
        }
    }
}
/// Good UTF-8, only that the end of the piece is in the middle of a letter.
fn cut_only(b: &[u8]) -> bool {
    std::str::from_utf8(b).is_err_and(|e| e.error_len().is_none() && b.len() - e.valid_up_to() < 4)
}
/// By its beginning. Programs, pictures and the like have zeros where no text has any.
pub fn is_text(head: &[u8]) -> bool {
    let strange = || head.iter().filter(|c| **c < 32 && !matches!(c, b'\t' | b'\n' | b'\r' | 12 | 27)).count();
    matches!(head, [0xff, 0xfe, ..] | [0xfe, 0xff, ..]) || (strange() <= 1 + head.len() / 50 && head.iter().take(512).filter(|c| **c == 0).count() <= 1)
}
/// In whatever it is written.
pub fn decode(b: &[u8]) -> String {
    match b {
        [0xff, 0xfe, ..] => encoding_rs::UTF_16LE.decode(b).0.into_owned(),
        [0xfe, 0xff, ..] => encoding_rs::UTF_16BE.decode(b).0.into_owned(),
        _ => match std::str::from_utf8(b) {
            Ok(t) => t.trim_start_matches('\u{feff}').into(),
            Err(e) if cut_only(b) => String::from_utf8_lossy(&b[..e.valid_up_to()]).trim_start_matches('\u{feff}').into(),
            Err(_) => guess(b).decode(b).0.into_owned(),
        },
    }
}
/// The encoding of a text that is not UTF-8.
fn guess(b: &[u8]) -> &'static encoding_rs::Encoding {
    let mut d = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Deny);
    d.feed(&b[..b.len().min(64 << 10)], true);
    d.guess(None, chardetng::Utf8Detection::Allow)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_words_in_texts_of_all_kinds() {
        let dir = std::env::temp_dir().join(format!("smooth-content-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let has = |name: &str, bytes: &[u8], q: &[&str]| {
            let p = dir.join(name);
            std::fs::write(&p, bytes).unwrap();
            let words = Words::new(&q.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap();
            has(&p, bytes.len() as u64, &words, &Cancel::default())
        };
        assert!(has("a.txt", b"Dear John,\nhello   World", &["hello world", "JOHN"]) && !has("a.txt", b"hello", &["hello", "john"]));
        assert!(has("b.txt", "Привет, МИР".as_bytes(), &["мир"]));
        assert!(has("c.txt", &encoding_rs::WINDOWS_1251.encode("Это письмо о погоде, и в нём есть привет").0, &["ПРИВЕТ"]), "an old encoding");
        let wide: Vec<u8> = [0xff, 0xfe].into_iter().chain("hello".encode_utf16().flat_map(u16::to_le_bytes)).collect();
        assert!(has("d.txt", &wide, &["hello"]));
        assert!(!has("e.bin", b"\0\0hello", &["hello"]), "a program");
        // A word on the border between two pieces, and two words far apart.
        let mut long = vec![b'x'; PIECE - 3];
        long.extend(b" border ");
        long.extend(vec![b'y'; PIECE]);
        long.extend(b" end");
        assert!(has("f.log", &long, &[" border", "end"]) && !has("f.log", &long, &["borders"]));
        std::fs::remove_dir_all(&dir).unwrap();
    }
    #[test]
    fn words_of_documents_are_whole() {
        let mut t = vec![];
        strip(b"<w:p><w:r><w:t>Hel</w:t></w:r><w:r><w:t>lo</w:t></w:r></w:p><w:p>A &amp; B</w:p>", &mut t);
        assert_eq!(String::from_utf8(t).unwrap().split('\n').filter(|l| !l.is_empty()).collect::<Vec<_>>(), ["Hello", "A & B"]);
    }
}
