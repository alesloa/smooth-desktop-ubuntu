//! Tar, plain or packed with gzip, bzip2, xz, zstd. It has no list of what is in it: all of it is read, from the start.
use super::{damaged, no_archive, Item, Kind, Source, Work};
use crate::ops::run::Fail;
use std::cell::Cell;
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Packed {
    Plain,
    Gz,
    Bz2,
    Xz,
    Zst,
}
use Packed::*;
impl Packed {
    /// By the name of an archive that will be written.
    pub fn of(name: &str) -> Option<Packed> {
        let all = [(".tar", Plain), (".tar.gz", Gz), (".tgz", Gz), (".tar.bz2", Bz2), (".tbz2", Bz2), (".tar.xz", Xz), (".txz", Xz), (".tar.zst", Zst), (".tzst", Zst)];
        all.iter().find(|(e, _)| name.ends_with(e)).map(|a| a.1)
    }
}

/// How far into the file it has read. `false` stops.
pub(super) type Told<'a> = &'a dyn Fn(u64) -> bool;
struct Counted<'a> {
    file: File,
    at: u64,
    told: Told<'a>,
}
impl Read for Counted<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.file.read(buf)?;
        self.at += n as u64;
        if (self.told)(self.at) {
            Ok(n)
        } else {
            Err(io::Error::from_raw_os_error(libc::ECANCELED))
        }
    }
}
fn open<'a>(file: &Path, p: Packed, told: Told<'a>) -> io::Result<Box<dyn Read + 'a>> {
    let raw = BufReader::with_capacity(1 << 18, Counted { file: File::open(file)?, at: 0, told });
    Ok(match p {
        Plain => Box::new(raw),
        Gz => Box::new(flate2::bufread::MultiGzDecoder::new(raw)),
        Bz2 => Box::new(bzip2::bufread::MultiBzDecoder::new(raw)),
        Xz => Box::new(lzma_rust2::XzReader::new_mem_limit(raw, true, 2 << 20)),
        Zst => {
            let mut d = zstd::Decoder::with_buffer(raw)?;
            d.window_log_max(31)?;
            Box::new(d)
        }
    })
}
/// A name can be as long as it likes, and is read into memory. So no more than this may come between two files.
const BETWEEN: u64 = 8 << 20;
struct Fenced<R> {
    from: R,
    at: u64,
    /// As far as it may be read.
    end: Rc<Cell<u64>>,
}
impl<R: Read> Read for Fenced<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.at >= self.end.get() {
            return Err(io::Error::other("a name without an end"));
        }
        let n = self.from.read(buf)?;
        self.at += n as u64;
        Ok(n)
    }
}
pub(super) fn head(file: &Path, p: Packed, go: &dyn Fn() -> bool) -> Result<Vec<Item>, Fail> {
    let mut all = vec![];
    each(file, p, &|_| go(), &mut |i, _| {
        all.push(i.clone());
        Ok(())
    })?;
    Ok(all)
}
pub(super) fn each(file: &Path, p: Packed, told: Told, take: super::Take) -> Result<(), Fail> {
    let end = Rc::new(Cell::new(BETWEEN));
    let mut a = ::tar::Archive::new(Fenced { from: open(file, p, told).map_err(|e| wrong(e, no_archive()))?, at: 0, end: end.clone() });
    let mut at = 0;
    for e in a.entries().map_err(|e| wrong(e, no_archive()))? {
        let mut e = e.map_err(|e| wrong(e, if at == 0 { no_archive() } else { damaged() }))?;
        let (h, name) = (e.header(), e.path_bytes().into_owned());
        // A file with holes says how long it is with them. In the archive it is shorter.
        let long = if h.entry_type().is_gnu_sparse() { h.entry_size().unwrap_or(0) } else { e.size() };
        end.set(e.raw_file_position().saturating_add(long).saturating_add(BETWEEN));
        let to = || e.link_name_bytes().map(|l| l.into_owned());
        use ::tar::EntryType as T;
        let kind = match h.entry_type() {
            T::XGlobalHeader | T::XHeader | T::GNULongName | T::GNULongLink => continue,
            T::Directory => Kind::Folder,
            T::Symlink => Kind::Link(Some(to().unwrap_or_default())),
            T::Link => Kind::Same(Item::new(0, &to().unwrap_or_default(), Kind::File).name),
            T::Char | T::Block | T::Fifo => Kind::Other,
            // The first tars had no kind for folders.
            _ if name.ends_with(b"/") => Kind::Folder,
            _ => Kind::File,
        };
        let mut i = Item::new(at, &name, kind);
        i.time = h.mtime().map_or(0, |t| t as i64);
        i.mode = h.mode().ok();
        if i.kind == Kind::File {
            i.size = e.size();
        }
        at += 1;
        take(&i, &mut e)?;
    }
    if p == Plain {
        return Ok(());
    }
    end.set(u64::MAX);
    // The check sum stands at the very end. What others have put behind it is not ours to judge.
    match io::copy(&mut a.into_inner(), &mut io::sink()) {
        Err(e) if e.raw_os_error().is_some() => Err(e.into()),
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof || ["checksum", "corrupt", "crc", "mismatch"].iter().any(|w| e.to_string().to_lowercase().contains(w)) => Err(Fail::Part(damaged().into())),
        _ => Ok(()),
    }
}
fn wrong(e: io::Error, why: &str) -> Fail {
    if e.raw_os_error().is_some() {
        Fail::Io(e)
    } else {
        Fail::Part(why.into())
    }
}

pub(super) fn pack(all: &[Source], out: File, p: Packed, work: &mut Work) -> Result<File, Fail> {
    let out = BufWriter::with_capacity(1 << 18, out);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8) as u32;
    let out = match p {
        Plain => fill(all, out, work)?,
        Gz => fill(all, flate2::write::GzEncoder::new(out, flate2::Compression::default()), work)?.finish()?,
        Bz2 => fill(all, bzip2::write::BzEncoder::new(out, bzip2::Compression::best()), work)?.finish()?,
        Xz => {
            let mut o = lzma_rust2::XzOptions::with_preset(6);
            o.set_block_size(std::num::NonZeroU64::new(24 << 20));
            fill(all, lzma_rust2::XzWriterMt::new(out, o, threads)?, work)?.finish()?
        }
        Zst => {
            let mut z = zstd::Encoder::new(out, 0)?;
            z.multithread(threads)?;
            z.include_checksum(true)?;
            fill(all, z, work)?.finish()?
        }
    };
    Ok(out.into_inner().map_err(|e| e.into_error())?)
}
fn fill<W: Write>(all: &[Source], out: W, work: &mut Work) -> Result<W, Fail> {
    let mut b = ::tar::Builder::new(out);
    for s in all {
        let name = Path::new(std::ffi::OsStr::from_bytes(&s.name));
        let mut h = ::tar::Header::new_gnu();
        h.set_metadata(&s.m);
        if s.m.is_symlink() {
            b.append_link(&mut h, name, std::fs::read_link(&s.path)?)?;
        } else if s.m.is_dir() {
            h.set_size(0);
            b.append_data(&mut h, name.join(""), io::empty())?;
        } else {
            let mut data = work.feed(s)?;
            let r = b.append_data(&mut h, name, &mut data);
            data.end(r)?;
        }
    }
    Ok(b.into_inner()?)
}
