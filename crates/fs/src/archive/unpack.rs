//! Writes what an archive gives into an empty folder of our own. Names in archives are made by strangers: nothing of it
//! lands outside, links are made last, and nothing is written through one.
use super::{broken, damaged, each, head, pick, Form, Head, Item, Kind, Step};
use crate::ops::run::{not_enough, Fail};
use crate::ops::sys;
use smooth_kit::{t, tf};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// `to` is empty and only for this. What was good before an error is in it, and complete.
pub(crate) fn unpack(file: &Path, inside: &[String], to: &Path, password: Option<&str>, step: Step) -> Result<(), Fail> {
    let form = Form::of(file)?;
    let going = Cell::new(true);
    let (size, read) = (file.metadata()?.len(), Cell::new(0));
    // A tar says what is in it only when all of it was read. That is done twice only if it has to be.
    let whole = matches!(form, Form::Tar(_)) && inside.is_empty();
    let head = if whole {
        std::sync::Arc::new(Head { form, items: vec![], secret: false })
    } else {
        if !step(0, 0, "") {
            return Err(Fail::Stop);
        }
        head(file, password, &|| going.get())?
    };
    let names = if inside.is_empty() { None } else { Some(pick(&head.items, inside)) };
    let want = |i: &Item| names.as_ref().is_none_or(|n| n.contains_key(&i.at));
    let all = if matches!(head.form, Form::Tar(_)) { None } else { Some(head.items.iter().filter(|i| want(i)).fold(0u64, |n, i| n.saturating_add(i.size))) };
    if password.is_none() && head.items.iter().any(|i| i.locked && want(i)) {
        return Err(Fail::Password { wrong: false });
    }
    let free = sys::space(to);
    if let Some((all, free)) = all.zip(free).filter(|(all, free)| all > free) {
        return Err(not_enough(all, free));
    }
    let mut out = Out {
        to: to.into(),
        folders: vec![],
        known: HashSet::new(),
        links: vec![],
        first: HashMap::new(),
        done: 0,
        looked: 0,
        keep: free.map_or(0, |f| (f / 20).min(256 << 20)),
        opened: false,
        plain: sys::plain_names(to),
    };
    let r = each(file, &head, password, &read, &want, &mut |i, data| {
        let name = names.as_ref().and_then(|n| n.get(&i.at)).unwrap_or(&i.name);
        out.add(i, name, data, password, &mut |done| match all {
            Some(all) => step(done, all, &i.text),
            None => step(read.get(), size, &i.text),
        })
    });
    match r {
        Ok(()) | Err(Fail::Part(_)) => r.and(out.finish()),
        // No room, a drive that is gone, a wrong password: half of it is of no use, and takes what little room there is.
        r => {
            for e in std::fs::read_dir(to)?.flatten() {
                let at = e.path();
                let _ = if e.file_type().is_ok_and(|t| t.is_dir()) { std::fs::remove_dir_all(at) } else { std::fs::remove_file(at) };
            }
            r
        }
    }
}

struct Out {
    to: PathBuf,
    /// Their time and rights come at the end: what is written into them changes the one and needs the other.
    folders: Vec<(PathBuf, Option<u32>, i64)>,
    known: HashSet<PathBuf>,
    links: Vec<(PathBuf, Vec<u8>, i64)>,
    /// Where the files are that others are the same as.
    first: HashMap<Vec<u8>, PathBuf>,
    done: u64,
    looked: u64,
    /// So much of the drive stays free, whatever comes out.
    keep: u64,
    /// The password was right.
    opened: bool,
    /// The drive knows only the names of Windows.
    plain: bool,
}
impl Out {
    fn place(&self, name: &[u8]) -> Result<Option<PathBuf>, Fail> {
        let mut at = self.to.clone();
        for part in name.split(|b| *b == b'/').filter(|p| !p.is_empty() && *p != b".") {
            let shown = || String::from_utf8_lossy(name);
            if part == b".." {
                return Err(Fail::Part(format!(
                    "{}: {}",
                    shown(),
                    t!("Имя ведёт за пределы папки", "the name leads out of the folder", ar: "يؤدي الاسم إلى خارج المجلد", zh: "路径超出目标文件夹", tw: "路徑超出目的資料夾", ja: "パスが展開先の外を指しています", pt: "Caminho fora da pasta de destino", cs: "Cesta vede mimo cílovou složku", es: "La ruta sale de la carpeta de destino", de: "Pfad außerhalb des Zielordners", fr: "Chemin hors du dossier cible", tr: "Yol hedef klasörün dışında", ko: "대상 폴더를 벗어난 경로", uk: "Шлях виходить за межі теки", pl: "nazwa prowadzi poza folder")
                )));
            }
            if part.contains(&0) {
                return Err(Fail::Part(format!(
                    "{}: {}",
                    shown(),
                    t!("Неверное имя", "bad name", ar: "اسم غير صالح", zh: "文件名无效", tw: "檔名無效", ja: "ファイル名が無効です", pt: "Nome inválido", cs: "Neplatný název", es: "Nombre no válido", de: "Ungültiger Name", fr: "Nom invalide", tr: "Geçersiz ad", ko: "잘못된 이름", uk: "Хибне ім’я", pl: "nieprawidłowa nazwa")
                )));
            }
            if self.plain {
                at.push(plain(part))
            } else {
                at.push(OsStr::from_bytes(part))
            }
        }
        Ok((at != self.to).then_some(at))
    }
    /// A folder and all above it. There is no link yet that it could go through.
    fn folder(&mut self, at: &Path) -> io::Result<()> {
        if at != self.to && !self.known.contains(at) {
            std::fs::create_dir_all(at)?;
            self.known.insert(at.into());
        }
        Ok(())
    }
    fn add(&mut self, i: &Item, name: &[u8], data: &mut dyn Read, password: Option<&str>, step: &mut dyn FnMut(u64) -> bool) -> Result<(), Fail> {
        let Some(at) = self.place(name)? else { return Ok(()) };
        if !step(self.done) {
            return Err(Fail::Stop);
        }
        let named = |e: io::Error| match sys::code(&e) {
            libc::ENOSPC | libc::EDQUOT | libc::EIO => Fail::Io(e),
            _ => Fail::Say(format!("{}: {}", i.text, Fail::from(e).why())),
        };
        let up = at.parent().unwrap_or(&self.to).to_path_buf();
        match &i.kind {
            Kind::Folder => {
                self.folder(&at).map_err(named)?;
                self.folders.push((at, i.mode, i.time));
                return Ok(());
            }
            Kind::Other => return Ok(()),
            _ => self.folder(&up).map_err(named)?,
        }
        match &i.kind {
            Kind::Link(Some(to)) => {
                self.links.push((at, to.clone(), i.time));
                return Ok(());
            }
            Kind::Link(None) => {
                let mut to = vec![];
                data.take(4097).read_to_end(&mut to).map_err(|e| broken(i, e, password.filter(|_| !self.opened)))?;
                if to.len() as u64 != i.size || to.is_empty() || to.len() > 4096 || to.contains(&0) || i.crc.is_some_and(|c| c != crc(&to)) {
                    return Err(self.bad(i, password));
                }
                self.done += i.size;
                self.links.push((at, to, i.time));
                return Ok(());
            }
            Kind::Same(of) => {
                let Some(first) = self.first.get(of) else { return Err(Fail::Part(format!("{}: {}", i.text, damaged()))) };
                let at = self.free(&at);
                // Where there are no second names it is a copy.
                return std::fs::hard_link(first, &at).or_else(|_| std::fs::copy(first, &at).map(drop)).map_err(named);
            }
            _ => {}
        }
        sys::fits(&up, i.size).map_err(named)?;
        self.fits(i.size)?;
        let (at, mut f) = loop {
            let at = self.free(&at);
            match std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&at) {
                Err(e) if sys::code(&e) == libc::EEXIST => continue,
                r => break (at, r.map_err(named)?),
            }
        };
        let temp = sys::Temp(at.clone());
        let (mut got, mut sum, mut buf) = (0u64, flate2::Crc::new(), vec![0; 1 << 18]);
        loop {
            let n = match data.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) if e.raw_os_error().is_some() => return Err(e.into()),
                Err(_) => return Err(self.bad(i, password)),
            };
            got += n as u64;
            if got > i.size {
                return Err(self.bad(i, password)); // More than it says: nobody knows how much more.
            }
            sum.update(&buf[..n]);
            f.write_all(&buf[..n]).map_err(named)?;
            self.done += n as u64;
            if !step(self.done) {
                return Err(Fail::Stop);
            }
            if self.done - self.looked > 64 << 20 {
                self.looked = self.done;
                self.fits(0)?;
            }
        }
        if got != i.size || i.crc.is_some_and(|c| c != sum.sum()) {
            return Err(self.bad(i, password));
        }
        self.opened |= i.locked;
        sys::close(f).map_err(named)?;
        // It starts what it says with a double click when it may be run, and looks like whatever it wants.
        let shortcut = at.extension().is_some_and(|e| e.eq_ignore_ascii_case("desktop"));
        open_up(&at, i.mode.map(|m| if shortcut { m & !0o111 } else { m }), i.time).map_err(named)?;
        temp.done();
        self.first.insert(i.name.clone(), at);
        Ok(())
    }
    /// With a wrong password there is only noise, but after a right one it is the archive.
    fn bad(&self, i: &Item, password: Option<&str>) -> Fail {
        broken(&Item { locked: i.locked && !self.opened, ..i.clone() }, io::Error::other(""), password)
    }
    fn fits(&self, more: u64) -> Result<(), Fail> {
        match sys::space(&self.to) {
            Some(free) if more > free => Err(not_enough(more, free)),
            Some(free) if free < self.keep => Err(io::Error::from_raw_os_error(libc::ENOSPC).into()),
            _ => Ok(()),
        }
    }
    /// Things of the same name must not overwrite each other, also where `A` and `a` are the same.
    fn free(&self, at: &Path) -> PathBuf {
        let (dir, name) = (at.parent().unwrap_or(at), at.file_name().unwrap_or_default());
        dir.join(sys::free(dir, name, false))
    }
    fn finish(&mut self) -> Result<(), Fail> {
        let mut left = 0;
        for (at, to, time) in std::mem::take(&mut self.links) {
            let at = self.free(&at);
            match std::os::unix::fs::symlink(OsStr::from_bytes(&to), &at) {
                Ok(()) => set_time(&at, time)?,
                Err(e) if matches!(sys::code(&e), libc::EPERM | libc::EOPNOTSUPP) => left += 1,
                Err(e) => return Err(e.into()),
            }
        }
        // The deepest first.
        self.folders.sort_by_key(|f| std::cmp::Reverse(f.0.components().count()));
        for (at, mode, time) in &self.folders {
            // A folder that is closed for its owner could not be moved to its place, or thrown away.
            open_up(at, Some(mode.unwrap_or(0o777) | 0o700), *time)?;
        }
        if left > 0 {
            return Err(Fail::Say(
                tf!("Символические ссылки не распакованы: {}. Остальное распаковано.", "Symbolic links were left out: {}. Everything else was unpacked.", ar: "تُركت الروابط الرمزية: {}. فُكّ ضغط كل شيء آخر.", ja: "シンボリック リンクは展開されませんでした: {}。それ以外は展開されました。", pt: "Links simbólicos não extraídos: {}. Todo o resto foi extraído.", zh: "未解压符号链接：{}。其余内容已解压。", cs: "Symbolické odkazy nebyly rozbaleny: {}. Vše ostatní bylo rozbaleno.", es: "Enlaces simbólicos no extraídos: {}. Todo lo demás se extrajo.", de: "Symbolische Links nicht entpackt: {}. Alles andere wurde entpackt.", fr: "Liens symboliques non extraits : {}. Tout le reste a été extrait.", tr: "Sembolik bağlantılar çıkarılmadı: {}. Geri kalan her şey çıkarıldı.", tw: "未解壓縮符號連結：{}。其餘內容已解壓縮。", ko: "기호화된 링크는 풀지 않았습니다: {}. 나머지는 모두 풀었습니다.", uk: "Символічні посилання не розпаковано: {}. Решту розпаковано.", pl: "Pominięto łącza symboliczne: {}. Wszystko inne wypakowano.", left),
            ));
        }
        Ok(())
    }
}
fn crc(b: &[u8]) -> u32 {
    let mut c = flate2::Crc::new();
    c.update(b);
    c.sum()
}
/// A name as Windows, and the drives made for it, can store it: others allow `a?.txt` and `foo.`.
fn plain(name: &[u8]) -> String {
    let mut s: String = String::from_utf8_lossy(name).chars().map(|c| if c.is_control() || "<>:\"|?*\\".contains(c) { '_' } else { c }).collect();
    if s.ends_with(['.', ' ']) {
        s.pop();
        s.push('_');
    }
    s
}
/// The rights and the time from the archive, and for everybody else what new files get here.
pub(crate) fn open_up(at: &Path, mode: Option<u32>, time: i64) -> io::Result<()> {
    static MASK: OnceLock<u32> = OnceLock::new();
    let mask = MASK.get_or_init(|| {
        let s = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        s.lines().find_map(|l| u32::from_str_radix(l.strip_prefix("Umask:")?.trim(), 8).ok()).unwrap_or(0o022)
    });
    unsafe { libc::chmod(sys::c(at)?.as_ptr(), mode.unwrap_or(0o666) & 0o777 & !mask) };
    set_time(at, time)
}
fn set_time(at: &Path, time: i64) -> io::Result<()> {
    if time > 0 {
        let t = libc::timespec { tv_sec: time, tv_nsec: 0 };
        unsafe { libc::utimensat(libc::AT_FDCWD, sys::c(at)?.as_ptr(), [t, t].as_ptr(), libc::AT_SYMLINK_NOFOLLOW) };
    }
    Ok(())
}
