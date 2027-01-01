//! Archives: zip as the original has it, and with what Ubuntu brings along 7z, tar and its friends, rar.
mod seven;
mod tar;
#[cfg(test)]
mod tests;
mod unpack;
mod zip;

use crate::ops::run::{already, Fail};
use crate::ops::sys::{self, Id};
use crate::{entry, Cancel, Entry};
use smooth_kit::{glib, t, tf};
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsStr;
use std::fs::{File, Metadata};
use std::io::{self, Read};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
pub(crate) use unpack::{open_up, unpack};

#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    /// It has one, or the one given was wrong.
    Password {
        wrong: bool,
    },
    Stopped,
    Other(String),
}
impl From<Fail> for Error {
    fn from(f: Fail) -> Error {
        match f {
            Fail::Stop => Error::Stopped,
            Fail::Password { wrong } => Error::Password { wrong },
            f => Error::Other(f.why()),
        }
    }
}
/// Whether a file opens like a folder, by its name.
pub fn is(name: &str) -> bool {
    let name = name.to_lowercase();
    let all = [".zip", ".7z", ".rar", ".tar", ".tar.gz", ".tgz", ".tar.xz", ".txz", ".tar.zst", ".tzst", ".tar.bz2", ".tbz2"];
    all.iter().any(|e| name.len() > e.len() && name.ends_with(e))
}
/// The endings `pack` can write, the usual one first.
pub fn endings() -> &'static [&'static str] {
    if seven::program().is_some() {
        &["zip", "7z", "tar.gz", "tar.xz", "tar.zst", "tar"]
    } else {
        &["zip", "tar.gz", "tar.xz", "tar.zst", "tar"]
    }
}
/// What is in one folder of it. The head of an archive is read once and kept for as long as the file is the same.
pub fn list(file: &Path, inside: &str, password: Option<&str>, stop: &Cancel) -> Result<Vec<Entry>, Error> {
    let head = head(file, password, &|| !stop.is())?;
    let inside = inside.trim_matches('/');
    let under = if inside.is_empty() { String::new() } else { format!("{inside}/") };
    /// What is there of one name: a folder that is only part of a path has no item.
    #[derive(Default)]
    struct Row<'a> {
        folder: bool,
        item: Option<&'a Item>,
    }
    let mut rows: BTreeMap<&str, Row> = BTreeMap::new();
    for i in head.items.iter().filter(|i| !i.leads_out()) {
        let Some((first, rest)) = i.text.strip_prefix(&under).map(|r| r.split_once('/').map_or((r, None), |(a, b)| (a, Some(b)))) else { continue };
        if first.is_empty() {
            continue;
        }
        let row = rows.entry(first).or_default();
        if rest.is_some() {
            row.folder = true;
            row.item = row.item.filter(|i| i.kind == Kind::Folder);
        } else if i.kind == Kind::Folder || !row.folder && (i.direct || !row.item.is_some_and(|o| o.direct)) {
            row.folder |= i.kind == Kind::Folder;
            row.item = Some(i);
        }
    }
    let show = |(name, Row { folder, item }): (&str, Row)| Entry {
        path: file.join(format!("{under}{name}")),
        name: name.into(),
        folder,
        link: item.and_then(|i| if let Kind::Link(Some(to)) = &i.kind { Some(OsStr::from_bytes(to).into()) } else { None }),
        size: item.filter(|_| !folder).map_or(0, |i| i.size),
        modified: item.map_or(0, |i| i.time),
        mode: item.and_then(|i| i.mode).unwrap_or(0),
        hidden: name.starts_with('.') || name.ends_with('~'),
        mime: entry::mime(name, folder),
        inside: Some(format!("{under}{name}")),
        ..Entry::default()
    };
    Ok(rows.into_iter().map(show).collect())
}
/// One file as bytes, at most `max`, for a look into it.
pub fn read(file: &Path, inside: &str, password: Option<&str>, max: u64) -> Result<Vec<u8>, Error> {
    let head = head(file, password, &|| true)?;
    let names = pick(&head.items, &[inside.trim_matches('/').into()]);
    let is = |i: &&Item| names.contains_key(&i.at) && i.kind != Kind::Folder;
    let Some(item) = head.items.iter().find(is) else { return Err(Fail::from(io::Error::from_raw_os_error(libc::ENOENT)).into()) };
    let (mut out, mut found) = (vec![], false);
    let r = each(file, &head, password, &Cell::new(0), &|i| i.at == item.at, &mut |_, data| {
        found = true;
        data.take(max).read_to_end(&mut out).map_err(|e| broken(item, e, password))?;
        // The rest is of no interest.
        Err(Fail::Stop)
    });
    match r {
        Err(Fail::Stop) | Ok(()) if found => Ok(out),
        Ok(()) => Err(Fail::Part(damaged().into()).into()),
        Err(e) => Err(e.into()),
    }
}
/// How far it is: bytes done, bytes in all, and the name of the item. `false` stops.
pub type Step<'a> = &'a mut dyn FnMut(u64, u64, &str) -> bool;
/// Into `to`, never outside of it, whatever the names in the archive say. Gives back what lies at the top of it.
pub fn extract(file: &Path, inside: &[String], to: &Path, password: Option<&str>, step: Step) -> Result<Vec<PathBuf>, Error> {
    let go = |step| {
        std::fs::create_dir_all(to)?;
        let hall = Hall::new(to)?;
        unpack(file, inside, &hall.0, password, step)?;
        let mut made = vec![];
        for (name, folder) in hall.all()? {
            let at = loop {
                let at = to.join(sys::free(to, &name, folder));
                match sys::rename_new(&hall.0.join(&name), &at) {
                    Err(e) if sys::code(&e) == libc::EEXIST => continue,
                    r => break r.map(|_| at),
                }
            };
            made.push(at?);
        }
        Ok::<_, Fail>(made)
    };
    Ok(go(step)?)
}
/// Writes beside `to` first, so that half an archive is never there.
pub fn pack(from: &[PathBuf], to: &Path, password: Option<&str>, step: Step) -> Result<(), Error> {
    Ok(write(from, to, password, step)?)
}

/// A hidden folder beside the real place. Nobody else can look into it, so a link that leads elsewhere cannot get into
/// the way while it is filled.
pub(crate) struct Hall(pub PathBuf);
impl Hall {
    pub fn new(beside: &Path) -> io::Result<Hall> {
        let at = sys::temp(beside);
        sys::mkdir(&at, 0o700)?;
        Ok(Hall(at))
    }
    /// What lies in it, and whether it is a folder.
    pub fn all(&self) -> io::Result<Vec<(std::ffi::OsString, bool)>> {
        let mut all = std::fs::read_dir(&self.0)?.map(|e| e.and_then(|e| Ok((e.file_name(), e.file_type()?.is_dir())))).collect::<io::Result<Vec<_>>>()?;
        all.sort();
        Ok(all)
    }
}
impl Drop for Hall {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Kind {
    Folder,
    File,
    /// Where it leads, if the head says so; if not it is in the data.
    Link(Option<Vec<u8>>),
    /// The same file as another item of this name.
    Same(Vec<u8>),
    /// A pipe or a device, which nobody wants out of an archive.
    Other,
}
/// One thing in an archive.
#[derive(Clone, Debug)]
struct Item {
    /// The how manieth it is.
    at: usize,
    /// Without `/` and `./` at the start and `/` at the end.
    name: Vec<u8>,
    /// The name as it is shown, and as `Entry::inside` has it.
    text: String,
    /// The name was written like this.
    direct: bool,
    kind: Kind,
    size: u64,
    /// Seconds since 1970, 0 if nobody knows.
    time: i64,
    mode: Option<u32>,
    locked: bool,
    crc: Option<u32>,
}
impl Item {
    fn new(at: usize, raw: &[u8], kind: Kind) -> Item {
        let start = raw.iter().take_while(|b| **b == b'/').count();
        let end = raw.iter().rev().take_while(|b| **b == b'/').count();
        let plain = if start < raw.len() { &raw[start..raw.len() - end] } else { &[] };
        let name = plain.split(|b| *b == b'/').filter(|p| !p.is_empty() && *p != b".").collect::<Vec<_>>().join(&b'/');
        Item { at, text: String::from_utf8_lossy(&name).into_owned(), direct: name == plain, name, kind, size: 0, time: 0, mode: None, locked: false, crc: None }
    }
    fn leads_out(&self) -> bool {
        self.name.split(|b| *b == b'/').any(|p| p == b"..")
    }
}

/// What kind of archive it is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Form {
    Zip,
    Tar(tar::Packed),
    /// 7z, rar, and what else the program can read.
    Seven,
}
impl Form {
    /// By what is in it; a wrong name is no reason not to open it.
    fn of(file: &Path) -> Result<Form, Fail> {
        use tar::Packed::*;
        let mut b = [0u8; 512];
        let (mut f, mut n) = (sys::open_file(file)?, 0);
        while n < b.len() {
            match f.read(&mut b[n..])? {
                0 => break,
                r => n += r,
            }
        }
        let starts = [
            (&b"PK\x03\x04"[..], Form::Zip),
            (b"PK\x05\x06", Form::Zip),
            (b"7z\xBC\xAF\x27\x1C", Form::Seven),
            (b"Rar!\x1A\x07", Form::Seven),
            (b"\x1F\x8B", Form::Tar(Gz)),
            (b"BZh", Form::Tar(Bz2)),
            (b"\xFD7zXZ\0", Form::Tar(Xz)),
            (b"\x28\xB5\x2F\xFD", Form::Tar(Zst)),
        ];
        if let Some((_, form)) = starts.iter().find(|(s, _)| b.starts_with(s)) {
            return Ok(*form);
        }
        let name = file.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        match () {
            _ if &b[257..262] == b"ustar" || name.ends_with(".tar") => Ok(Form::Tar(Plain)),
            _ if name.ends_with(".zip") => Ok(Form::Zip), // With a program before it.
            _ if name.ends_with(".rar") || name.ends_with(".7z") => Ok(Form::Seven),
            _ => Err(Fail::Say(no_archive().into())),
        }
    }
}

/// Everything that is in an archive.
struct Head {
    form: Form,
    items: Vec<Item>,
    /// The names have a password too.
    secret: bool,
}
type Known = (PathBuf, Id, Option<String>, Arc<Head>);
static KNOWN: Mutex<Vec<Known>> = Mutex::new(vec![]);

fn head(file: &Path, password: Option<&str>, go: &dyn Fn() -> bool) -> Result<Arc<Head>, Fail> {
    let lock = || KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    let id = Id::new(&file.metadata()?);
    let known = lock().iter().find(|k| k.0 == file && k.1 == id && (k.2.is_none() || k.2.as_deref() == password)).map(|k| k.3.clone());
    if let Some(h) = known {
        return Ok(h);
    }
    let head = Arc::new(match Form::of(file)? {
        Form::Zip => match zip::head(file)? {
            Some(items) => Head { form: Form::Zip, items, secret: false },
            None => seven::head(file, password, go)?,
        },
        Form::Tar(p) => Head { form: Form::Tar(p), items: tar::head(file, p, go)?, secret: false },
        Form::Seven => seven::head(file, password, go)?,
    });
    let mut all = lock();
    all.retain(|k| k.0 != file);
    if all.len() >= 4 {
        all.remove(0);
    }
    all.push((file.into(), id, password.filter(|_| head.secret).map(Into::into), head.clone()));
    Ok(head)
}
/// Gives the data of each item that is wanted, in the order of the archive. `read`: how far into the file it is, for tar.
fn each(file: &Path, head: &Head, password: Option<&str>, read: &Cell<u64>, want: &dyn Fn(&Item) -> bool, take: Take) -> Result<(), Fail> {
    match head.form {
        Form::Zip => zip::each(file, &head.items, password, want, take),
        Form::Seven => seven::each(file, &head.items, password, want, take),
        Form::Tar(p) => {
            let told = |n| {
                read.set(n);
                true
            };
            tar::each(file, p, &told, &mut |i, data| if want(i) { take(i, data) } else { Ok(()) })
        }
    }
}
type Take<'a> = &'a mut dyn FnMut(&Item, &mut dyn Read) -> Result<(), Fail>;

/// The items that belong to the chosen names, and how they are called when what is above them is cut off.
fn pick(items: &[Item], names: &[String]) -> HashMap<usize, Vec<u8>> {
    let chosen: HashSet<&str> = names.iter().map(|n| n.trim_matches('/')).collect();
    let (mut out, mut exact, mut other) = (HashMap::new(), HashSet::new(), vec![]);
    for i in items {
        // The item itself, or a folder above it.
        let ends = i.text.match_indices('/').map(|m| m.0).chain([i.text.len()]);
        let Some((depth, key)) = ends.enumerate().find_map(|(n, end)| chosen.get(&i.text[..end]).map(|k| (n, *k))) else { continue };
        let short = || i.name.split(|b| *b == b'/').skip(depth).collect::<Vec<_>>().join(&b'/');
        if key == i.text && i.kind != Kind::Folder {
            // A file that was chosen has to be the one that the list shows, even if `./file` came first.
            if !i.direct {
                other.push((key, i.at, short()));
                continue;
            }
            exact.insert(key);
        }
        out.insert(i.at, short());
    }
    let other: BTreeMap<&str, (usize, Vec<u8>)> = other.into_iter().filter(|o| !exact.contains(o.0)).map(|(k, at, name)| (k, (at, name))).collect();
    out.extend(other.into_values());
    // The data of a file with several names is under the first one only. If that is not wanted, this is its name.
    let first: HashMap<&[u8], usize> = items.iter().filter(|i| i.kind == Kind::File).map(|i| (&i.name[..], i.at)).collect();
    for i in items {
        let Kind::Same(of) = &i.kind else { continue };
        let Some(at) = first.get(&of[..]).filter(|at| !out.contains_key(*at)) else { continue };
        if let Some(name) = out.remove(&i.at) {
            out.insert(*at, name);
        }
    }
    out
}

// Packing.

/// Something to pack, and its name in the archive.
struct Source {
    path: PathBuf,
    name: Vec<u8>,
    m: Metadata,
}
fn sources(from: &[PathBuf], step: Step) -> Result<(Vec<Source>, u64), Fail> {
    let (mut all, mut bytes, mut tops) = (vec![], 0, HashSet::new());
    for top in from {
        let Some(name) = top.file_name() else { continue };
        let folder = top.is_dir() && !top.is_symlink();
        let mut name = name.to_os_string();
        // From two folders, but of the same name.
        while !tops.insert(name.clone()) {
            name = sys::next(&name, folder);
        }
        let mut next = vec![(top.clone(), name.into_vec())];
        while let Some((path, name)) = next.pop() {
            let at = |e: io::Error| Fail::Say(format!("{}: {}", path.display(), Fail::from(e).why()));
            let m = path.symlink_metadata().map_err(at)?;
            if m.is_dir() {
                let mut inner = std::fs::read_dir(&path).and_then(|d| d.map(|e| e.map(|e| e.file_name())).collect::<io::Result<Vec<_>>>()).map_err(at)?;
                inner.sort_by(|a, b| b.cmp(a));
                next.extend(inner.into_iter().map(|n| (path.join(&n), [&name[..], b"/", n.as_bytes()].concat())));
            } else if !m.is_file() && !m.is_symlink() {
                continue;
            }
            bytes += if m.is_file() { m.len() } else { 0 };
            if all.len() % 1000 == 0 && !step(0, 0, &String::from_utf8_lossy(&name)) {
                return Err(Fail::Stop);
            }
            all.push(Source { path, name, m });
        }
    }
    Ok((all, bytes))
}
fn write(from: &[PathBuf], to: &Path, password: Option<&str>, step: Step) -> Result<(), Fail> {
    let dir = to.parent().unwrap_or(to);
    let name = to.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let form = tar::Packed::of(&name);
    if password.is_some() && form.is_some() {
        return Err(Fail::Say(t!("У таких архивов не бывает пароля", "This kind of archive has no password", ja: "この形式のアーカイブにはパスワードを設定できません", pt: "Este tipo de arquivo não aceita senha", zh: "此类压缩包不支持密码", es: "Este tipo de archivo no admite contraseña", de: "Diese Art von Archiv kennt kein Kennwort", fr: "Ce type d’archive n’accepte pas de mot de passe", tr: "Bu tür arşivlerde parola olmaz", tw: "此類壓縮檔不支援密碼", ko: "이 종류의 압축 파일에는 암호를 걸 수 없습니다", uk: "Такі архіви не мають пароля", pl: "Ten rodzaj archiwum nie ma hasła").into()));
    }
    if to.symlink_metadata().is_ok() {
        return Err(already(to));
    }
    let temp = sys::Temp(sys::temp(dir));
    if name.ends_with(".7z") {
        seven::pack(from, &temp.0, password, step)?;
    } else {
        let (all, bytes) = sources(from, step)?;
        let out = sys::create(&temp.0)?;
        let mut work = Work { done: 0, all: bytes, step };
        let out = match form {
            Some(p) => tar::pack(&all, out, p, &mut work)?,
            None => zip::pack(&all, out, password, &mut work)?,
        };
        sys::close(out)?;
    }
    unpack::open_up(&temp.0, None, 0)?;
    match sys::rename_new(&temp.0, to) {
        Ok(()) => temp.done(),
        Err(e) if sys::code(&e) == libc::EEXIST => return Err(already(to)),
        Err(e) => return Err(e.into()),
    }
    Ok(())
}
/// How far the packing is.
struct Work<'a> {
    done: u64,
    all: u64,
    step: Step<'a>,
}
impl Work<'_> {
    fn did(&mut self, n: u64, name: &[u8]) -> Result<(), Fail> {
        self.done += n;
        if (self.step)(self.done.min(self.all), self.all, &String::from_utf8_lossy(name)) {
            Ok(())
        } else {
            Err(Fail::Stop)
        }
    }
    fn feed<'w>(&'w mut self, s: &'w Source) -> Result<Feed<'w>, Fail>
    where
        Self: 'w,
    {
        let from = sys::open(&s.path).map_err(|e| of(s, e))?;
        Ok(Feed { from, s, left: s.m.len(), told: Box::new(|n| self.did(n, &s.name)), fail: None })
    }
}
fn of(s: &Source, e: io::Error) -> Fail {
    Fail::Say(format!("{}: {}", s.path.display(), Fail::from(e).why()))
}
/// A file on its way into an archive: as long as it was when it was found, and no error of it gets lost on the way.
struct Feed<'w> {
    from: File,
    s: &'w Source,
    left: u64,
    told: Box<dyn FnMut(u64) -> Result<(), Fail> + 'w>,
    fail: Option<Fail>,
}
impl Read for Feed<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let most = (buf.len() as u64).min(self.left) as usize;
        if most == 0 {
            return Ok(0);
        }
        let fail = match self.from.read(&mut buf[..most]) {
            Ok(0) => changed(self.s),
            Ok(n) => {
                self.left -= n as u64;
                match (self.told)(n as u64) {
                    Ok(()) => return Ok(n),
                    Err(e) => e,
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => return Err(e),
            Err(e) => of(self.s, e),
        };
        self.fail = Some(fail);
        Err(io::Error::other("stopped"))
    }
}
impl Feed<'_> {
    fn end(self, r: io::Result<()>) -> Result<(), Fail> {
        self.fail.map_or(r.map_err(Fail::from), Err)
    }
}
fn changed(s: &Source) -> Fail {
    Fail::Say(format!(
        "{}: {}",
        s.path.display(),
        t!("файл изменился во время упаковки", "the file changed while it was being packed", ja: "圧縮中にファイルが変更されました", pt: "o arquivo mudou durante a compactação", zh: "文件在压缩过程中发生了变化", es: "el archivo cambió durante la compresión", de: "die Datei wurde während des Packens geändert", fr: "le fichier a changé pendant la compression", tr: "dosya paketlenirken değişti", tw: "檔案在壓縮期間已變更", uk: "файл змінився під час пакування", pl: "plik zmienił się podczas pakowania")
    ))
}
/// All of a small file.
fn whole(s: &Source) -> Result<Vec<u8>, Fail> {
    let mut b = Vec::with_capacity(s.m.len() as usize);
    sys::open(&s.path).and_then(|f| f.take(s.m.len()).read_to_end(&mut b)).map_err(|e| of(s, e))?;
    if b.len() as u64 == s.m.len() {
        Ok(b)
    } else {
        Err(changed(s))
    }
}

// Times and words.

/// Seconds since 1970 of a time in this time zone.
fn local(y: i32, mo: i32, d: i32, h: i32, mi: i32, s: i32) -> i64 {
    glib::DateTime::from_local(y, mo, d, h, mi, s as f64).map_or(0, |t| t.to_unix())
}
/// An error while the data was read: of the drive, or of the archive.
fn broken(i: &Item, e: io::Error, password: Option<&str>) -> Fail {
    match e.raw_os_error() {
        Some(_) => Fail::Io(e),
        // With a wrong password there is only noise.
        None if i.locked => Fail::Password { wrong: password.is_some() },
        None => Fail::Part(format!("{}: {}", i.text, damaged())),
    }
}
fn damaged() -> &'static str {
    t!("Данные повреждены (не совпадает контрольная сумма или размер)", "the data is damaged (checksum or size differs)", ar: "البيانات تالفة (يختلف المجموع الاختباري أو الحجم)", zh: "数据已损坏（校验和或大小不符）", tw: "資料已損毀（總和檢查碼或大小不符）", ja: "データが破損しています（チェックサムまたはサイズが不一致）", pt: "Dados danificados (soma de verificação ou tamanho incorreto)", cs: "Poškozená data (nesouhlasí kontrolní součet nebo velikost)", es: "Datos dañados (suma de comprobación o tamaño distinto)", de: "Daten beschädigt (Prüfsumme oder Größe weicht ab)", fr: "Données endommagées (somme de contrôle ou taille incorrecte)", tr: "Veri bozuk (sağlama toplamı veya boyut farklı)", ko: "데이터 손상(체크섬 또는 크기 불일치)", uk: "Дані пошкоджено (контрольна сума або розмір не збігається)", pl: "dane są uszkodzone (inna suma kontrolna lub rozmiar)")
}
fn no_archive() -> &'static str {
    t!("Это не архив, или он повреждён", "not an archive, or a damaged one", ja: "アーカイブではないか、破損しています", pt: "Não é um arquivo compactado, ou está danificado", zh: "不是压缩包，或已损坏", es: "No es un archivo comprimido, o está dañado", de: "Kein Archiv, oder ein beschädigtes", fr: "Ce n’est pas une archive, ou elle est endommagée", tr: "Arşiv değil ya da bozuk", tw: "不是壓縮檔，或已損毀", ko: "압축 파일이 아니거나 손상되었습니다", uk: "Це не архів, або він пошкоджений", pl: "to nie jest archiwum albo jest uszkodzone")
}
fn needs(package: &str) -> Fail {
    Fail::Say(
        tf!("Для этого архива нужен пакет {}", "This archive needs the package {}", ja: "このアーカイブにはパッケージ {} が必要です", pt: "Este arquivo precisa do pacote {}", zh: "此压缩包需要软件包 {}", es: "Este archivo necesita el paquete {}", de: "Dieses Archiv braucht das Paket {}", fr: "Cette archive a besoin du paquet {}", tr: "Bu arşiv için {} paketi gerekir", tw: "此壓縮檔需要套件 {}", ko: "이 압축 파일에는 {} 패키지가 필요합니다", uk: "Для цього архіву потрібен пакет {}", pl: "To archiwum wymaga pakietu {}", package),
    )
}
