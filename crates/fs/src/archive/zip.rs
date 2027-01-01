//! Zip.
use super::{damaged, local, no_archive, seven, whole, Item, Kind, Source, Take, Work};
use crate::ops::run::Fail;
use ::zip::read::ZipReadOptions;
use ::zip::result::ZipError;
use ::zip::write::{FullFileOptions, SimpleFileOptions, ZipFileBuilder};
use ::zip::{AesMode, CompressionMethod, DateTime, ExtraField, PreparedZipFile, System, ZipArchive, ZipWriter};
use smooth_kit::{glib, tf};
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

fn open(file: &Path) -> Result<ZipArchive<BufReader<File>>, Fail> {
    ZipArchive::new(BufReader::with_capacity(1 << 17, File::open(file)?)).map_err(|e| match e {
        ZipError::Io(e) if e.raw_os_error().is_some() => e.into(),
        _ => Fail::Say(no_archive().into()),
    })
}
/// `None`: two items have the same name, and only the other program can tell them apart.
pub(super) fn head(file: &Path) -> Result<Option<Vec<Item>>, Fail> {
    let z = open(file)?;
    if z.has_duplicate_names() && seven::program().is_some() {
        return Ok(None);
    }
    let meta = z.metadata();
    let mut all = Vec::with_capacity(z.len());
    for at in 0..z.len() {
        let e = meta.entry(at).map_err(|_| Fail::Say(no_archive().into()))?;
        let unix = matches!(e.system(), System::Unix | System::OsDarwin);
        let mut name = if unix || std::str::from_utf8(e.name_raw()).is_ok() { e.name_raw().to_vec() } else { old_name(e.name_raw()).into_bytes() };
        if !unix {
            name.iter_mut().filter(|b| **b == b'\\').for_each(|b| *b = b'/');
        }
        let kind = match () {
            _ if e.is_dir() || name.ends_with(b"/") => Kind::Folder,
            _ if e.is_symlink() => Kind::Link(None),
            _ => Kind::File,
        };
        let mut i = Item::new(at, &name, kind);
        i.size = if i.kind == Kind::Folder { 0 } else { e.size() };
        i.time = e.last_modified().filter(|t| t.is_valid()).map_or(0, |t| local(t.year() as i32, t.month() as i32, t.day() as i32, t.hour() as i32, t.minute() as i32, t.second() as i32));
        i.mode = e.unix_mode().filter(|m| unix && m & 0o777 != 0);
        i.locked = e.encrypted() && i.kind != Kind::Folder;
        all.push(i);
    }
    Ok(Some(all))
}
const CP437_HIGH: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■\u{a0}";
/// Tools of Windows write names in the old code page of its language. The user most likely speaks the same.
pub(super) fn old_name(b: &[u8]) -> String {
    let lang = glib::language_names().first().map(|l| l.to_string()).unwrap_or_default();
    let page = match lang.get(..2).unwrap_or_default() {
        "zh" if lang.contains("TW") || lang.contains("HK") => "CP950",
        "zh" => "CP936",
        "ja" => "CP932",
        "ko" => "CP949",
        "ru" | "uk" | "be" | "bg" => "CP866",
        "pl" | "cs" | "sk" | "hu" | "sl" | "hr" | "ro" => "CP852",
        "tr" => "CP857",
        "de" | "fr" | "es" | "pt" | "it" | "nl" | "sv" | "da" | "fi" => "CP850",
        _ => "",
    };
    decode(b, page)
}
pub(super) fn decode(b: &[u8], page: &str) -> String {
    if !page.is_empty() {
        if let Some(s) = glib::convert(b, "UTF-8", page).ok().and_then(|(s, _)| String::from_utf8(s.to_vec()).ok()) {
            return s;
        }
    }
    let high: Vec<char> = CP437_HIGH.chars().collect();
    b.iter().map(|&c| if c < 0x80 { c as char } else { high[c as usize - 0x80] }).collect()
}
pub(super) fn each(file: &Path, items: &[Item], password: Option<&str>, want: &dyn Fn(&Item) -> bool, take: Take) -> Result<(), Fail> {
    let mut z = open(file)?;
    let all = items.iter().fold(0u64, |n, i| n.saturating_add(i.size));
    if all / 200 > file.metadata()?.len() && z.has_overlapping_files().unwrap_or(true) {
        // Many files that share the same data: made to fill a drive.
        return Err(Fail::Say(damaged().into()));
    }
    for i in items.iter().filter(|i| want(i)) {
        let o = ZipReadOptions::new().password(password.filter(|_| i.locked).map(str::as_bytes));
        let mut e = z.by_index_with_options(i.at, o).map_err(|e| wrong(i, e, password))?;
        let exact = e.extra_data_fields().find_map(|f| if let ExtraField::ExtendedTimestamp(t) = f { t.mod_time() } else { None });
        let i = Item { time: exact.map_or(i.time, |t| t as i32 as i64), ..i.clone() };
        take(&i, &mut e)?;
    }
    Ok(())
}
fn wrong(i: &Item, e: ZipError, password: Option<&str>) -> Fail {
    match e {
        ZipError::Io(e) => super::broken(i, e, password),
        ZipError::InvalidPassword | ZipError::UnsupportedArchive(ZipError::PASSWORD_REQUIRED) => Fail::Password { wrong: password.is_some() },
        ZipError::CompressionMethodNotSupported(m) => Fail::Part(format!(
            "{}: {}",
            i.text,
            tf!("Метод сжатия {} не поддерживается", "compression method {} is not supported", ar: "طريقة الضغط {} غير مدعومة", zh: "不支持压缩方法 {}", tw: "不支援壓縮方法 {}", ja: "圧縮方式 {} はサポートされていません", pt: "Método de compressão {} não aceito", cs: "Metoda komprese {} není podporována", es: "Método de compresión {} no admitido", de: "Kompressionsmethode {} wird nicht unterstützt", fr: "Méthode de compression {} non prise en charge", tr: "{} sıkıştırma yöntemi desteklenmiyor", ko: "압축 방식 {}은 지원되지 않습니다", uk: "Метод стиснення {} не підтримується", pl: "metoda kompresji {} nie jest obsługiwana", m)
        )),
        _ => Fail::Part(format!("{}: {}", i.text, damaged())),
    }
}
impl From<ZipError> for Fail {
    fn from(e: ZipError) -> Fail {
        match e {
            ZipError::Io(e) => e.into(),
            e => Fail::Say(e.to_string()),
        }
    }
}

/// Files up to this size are squeezed on all processors, some at a time.
const SMALL: u64 = 4 << 20;

pub(super) fn pack(all: &[Source], out: File, password: Option<&str>, work: &mut Work) -> Result<File, Fail> {
    let mut z = ZipWriter::new(BufWriter::with_capacity(1 << 18, out));
    let small = |s: &Source| password.is_none() && s.m.is_file() && s.m.len() <= SMALL && std::str::from_utf8(&s.name).is_ok();
    let mut next = 0;
    while let Some(s) = all.get(next) {
        if small(s) {
            let mut bytes = 0;
            let n = all[next..].iter().take(512).take_while(|s| {
                bytes += s.m.len();
                small(s) && bytes <= 64 << 20
            });
            let some = &all[next..next + n.count()];
            for (s, ready) in some.iter().zip(squeeze(some)) {
                z.add_prepared_file(ready?)?;
                work.did(s.m.len(), &s.name)?;
            }
            next += some.len();
            continue;
        }
        next += 1;
        let mut o = options(&s.m)?;
        if let Some(p) = password {
            o = o.with_aes_encryption(AesMode::Aes256, p);
        }
        if s.m.is_dir() {
            let name = [&s.name[..], b"/"].concat();
            z.start_file_with_options(typed(options(&s.m)?, &s.m).name(&name))?;
        } else if s.m.is_symlink() {
            z.start_file_with_options(typed(o, &s.m).name(&s.name))?;
            z.write_all(std::fs::read_link(&s.path)?.as_os_str().as_bytes())?;
        } else {
            z.start_file_with_options(o.name(&s.name))?;
            let mut data = work.feed(s)?;
            let r = io::copy(&mut BufReader::with_capacity(1 << 18, &mut data), &mut z).map(drop);
            data.end(r)?;
        }
    }
    Ok(z.finish()?.into_inner().map_err(|e| e.into_error())?)
}
/// A folder or a link: nothing worth squeezing, and what it is stands in the rights.
fn typed<'a>(o: FullFileOptions<'a, 'a>, m: &std::fs::Metadata) -> FullFileOptions<'a, 'a> {
    o.compression_method(CompressionMethod::Stored).external_attributes(m.mode() << 16 | (m.is_dir() as u32) << 4)
}
fn options<'a>(m: &std::fs::Metadata) -> Result<FullFileOptions<'a, 'a>, Fail> {
    let o = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated).unix_permissions(m.mode() & 0o777).large_file(m.len() >= 0xF000_0000);
    let t = glib::DateTime::from_unix_local(m.mtime()).ok();
    // In steps of two seconds, and only from 1980 on; the exact time comes along.
    let t = t.and_then(|t| DateTime::from_date_and_time(t.year() as u16, t.month() as u8, t.day_of_month() as u8, t.hour() as u8, t.minute() as u8, t.second() as u8).ok());
    let o = o.last_modified_time(t.unwrap_or_default());
    Ok(match i32::try_from(m.mtime()) {
        Ok(t) => o.into_full_options().with_extended_timestamp(Some(t as u32), None, None)?,
        Err(_) => o.into_full_options(),
    })
}
fn squeeze(all: &[Source]) -> Vec<Result<PreparedZipFile, Fail>> {
    let one = |s: &Source| {
        let mut b = ZipFileBuilder::new(std::str::from_utf8(&s.name).unwrap_or_default(), options(&s.m)?)?;
        b.write_all(&whole(s)?)?;
        Ok(b.finish()?)
    };
    let (next, threads) = (AtomicUsize::new(0), std::thread::available_parallelism().map_or(1, |n| n.get()).min(all.len()));
    let work = || {
        let mut done = vec![];
        loop {
            let n = next.fetch_add(1, Relaxed);
            let Some(s) = all.get(n) else { return done };
            done.push((n, one(s)));
        }
    };
    let mut done: Vec<_> = std::thread::scope(|t| {
        let hands: Vec<_> = (0..threads).map(|_| t.spawn(work)).collect();
        hands.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    });
    done.sort_by_key(|d| d.0);
    done.into_iter().map(|d| d.1).collect()
}
