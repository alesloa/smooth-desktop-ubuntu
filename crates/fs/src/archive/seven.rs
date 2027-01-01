//! 7z, rar and others through the program `7z`. It only reads and prints; what it prints is written by `unpack`, so that
//! names in an archive have no more power here than anywhere else. Passwords go through a pipe, where no other program sees them.
use super::{damaged, local, needs, no_archive, Form, Head, Item, Kind, Step, Take};
use crate::ops::run::Fail;
use crate::ops::sys;
use crate::thumbs::outside;
use smooth_kit::glib;
use std::collections::HashSet;
use std::io::{self, BufReader, Read, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::OnceLock;
use std::thread::JoinHandle;
use std::time::Duration;

pub(super) fn program() -> Option<&'static Path> {
    static AT: OnceLock<Option<PathBuf>> = OnceLock::new();
    AT.get_or_init(|| ["7z", "7zz"].iter().find_map(glib::find_program_in_path)).as_deref()
}
/// The program at work. It ends with this.
struct Running {
    child: Child,
    said: Option<JoinHandle<String>>,
}
impl Running {
    /// To look into an archive, which can come from anywhere, and has its other parts beside it.
    fn reading(args: &[&str], file: &Path, more: &[PathBuf], password: Option<&str>) -> Result<Running, Fail> {
        let Some(program) = program() else { return Err(needs("7zip")) };
        // Where it really is: a link would lead out of what it can see.
        let file = file.canonicalize()?;
        let c = outside::boxed(program.as_os_str(), file.parent().unwrap_or(&file), None).ok_or_else(|| needs("bubblewrap"))?;
        Running::start(c, args, &file, more, password)
    }
    fn packing(args: &[&str], file: &Path, more: &[PathBuf], password: Option<&str>) -> Result<Running, Fail> {
        let Some(program) = program() else { return Err(needs("7zip")) };
        Running::start(Command::new(program), args, file, more, password)
    }
    fn start(mut c: Command, args: &[&str], file: &Path, more: &[PathBuf], password: Option<&str>) -> Result<Running, Fail> {
        c.args(args).args(["-sccUTF-8", "-spd", "--"]).arg(std::path::absolute(file)?).args(more);
        // It knows only the time zone of today, and would be wrong by an hour in summer.
        c.env("LC_ALL", "C.UTF-8").env("TZ", "UTC").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        // Of its own, so that it cannot ask for a password in a terminal, and ends whole.
        unsafe {
            c.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
        let mut child = c.spawn()?;
        if let Some(mut to) = child.stdin.take() {
            // Twice: it asks again when it packs.
            let _ = to.write_all(password.map_or(String::new(), |p| format!("{p}\n{p}\n")).as_bytes());
        }
        let err = child.stderr.take();
        let said = std::thread::spawn(move || {
            let mut b = vec![];
            if let Some(mut e) = err {
                let _ = e.by_ref().take(1 << 16).read_to_end(&mut b);
                let _ = io::copy(&mut e, &mut io::sink());
            }
            String::from_utf8_lossy(&b).into_owned()
        });
        Ok(Running { child, said: Some(said) })
    }
    /// All that it writes, for as long as somebody wants it.
    fn output(&mut self, go: &dyn Fn() -> bool) -> Result<Vec<u8>, Fail> {
        let Some(mut from) = self.child.stdout.take() else { return Ok(vec![]) };
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut out = vec![];
            let _ = tx.send(from.read_to_end(&mut out).map(|_| out));
        });
        loop {
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(out) => return Ok(out?),
                Err(_) if !go() => return Err(Fail::Stop),
                Err(_) => {}
            }
        }
    }
    fn signal(&self, s: i32) {
        unsafe { libc::killpg(self.child.id() as i32, s) };
    }
    /// How it ended. `None`: well.
    fn end(&mut self, password: Option<&str>) -> Result<Option<Fail>, Fail> {
        Ok(self.said()?.map(|s| why(&s, password)))
    }
    fn said(&mut self) -> io::Result<Option<String>> {
        let ok = self.child.wait()?.success();
        let said = self.said.take().and_then(|s| s.join().ok()).unwrap_or_default();
        Ok((!ok).then_some(said))
    }
}
impl Drop for Running {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            self.signal(libc::SIGKILL);
            let _ = self.child.wait();
        }
    }
}
fn why(said: &str, password: Option<&str>) -> Fail {
    let has = |w: &[&str]| w.iter().any(|w| said.contains(w));
    match () {
        // It has not even looked at the archive.
        _ if said.starts_with("bwrap:") => Fail::Say(said.trim().into()),
        _ if has(&["Wrong password", "encrypted archive", "Enter password", "Break signaled"]) => Fail::Password { wrong: password.is_some() },
        _ if has(&["Unsupported Method", "Unsupported method"]) => needs("7zip-rar"),
        _ if has(&["No space left", "errno=28"]) => io::Error::from_raw_os_error(libc::ENOSPC).into(),
        _ if has(&["Cannot open the file as", "Can not open the file as", "Is not archive"]) => Fail::Say(no_archive().into()),
        _ => Fail::Part(damaged().into()),
    }
}

pub(super) fn head(file: &Path, password: Option<&str>, go: &dyn Fn() -> bool) -> Result<Head, Fail> {
    let mut start = [0; 7];
    let _ = std::fs::File::open(file).and_then(|mut f| f.read_exact(&mut start));
    // The old rar, and zip, have the time of the place where they were made.
    let here = &start == b"Rar!\x1A\x07\0" || start.starts_with(b"PK");
    let read = |password| {
        let mut r = Running::reading(&["l", "-slt", "-bd"], file, &[], password)?;
        let out = r.output(go)?;
        let items = items(&String::from_utf8_lossy(&out), here);
        match r.end(password)? {
            // Something is wrong with it, but this much can be read.
            Some(e) if items.is_empty() || matches!(e, Fail::Password { .. }) => Err(e),
            _ => Ok(items),
        }
    };
    match read(None) {
        Ok(items) => Ok(Head { form: Form::Seven, items, secret: false }),
        Err(Fail::Password { .. }) if password.is_some() => Ok(Head { form: Form::Seven, items: read(password)?, secret: true }),
        Err(e) => Err(e),
    }
}
fn items(text: &str, here: bool) -> Vec<Item> {
    let Some((_, list)) = text.split_once("\n----------\n") else { return vec![] };
    let mut all = vec![];
    for block in list.split("\n\n") {
        let value = |k: &str| block.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix(" = ")).filter(|v| !v.is_empty());
        let Some(path) = value("Path") else { continue };
        // `D drwxr-xr-x`, or only the letters of Windows.
        let attributes = value("Attributes").unwrap_or_default();
        let unix = attributes.split(' ').find(|a| a.len() >= 10 && a.starts_with(['-', 'd', 'l', 'p', 's', 'b', 'c']) && a[1..].starts_with(['r', '-']));
        let folder = value("Folder") == Some("+") || unix.map_or(attributes.split(' ').next().is_some_and(|a| a.contains('D')), |u| u.starts_with('d'));
        let kind = match unix.and_then(|u| u.chars().next()) {
            _ if folder => Kind::Folder,
            _ if value("Symbolic Link").is_some() => Kind::Link(value("Symbolic Link").map(|l| l.as_bytes().to_vec())),
            _ if value("Hard Link").is_some() => Kind::Same(value("Hard Link").unwrap_or_default().as_bytes().to_vec()),
            Some('l') => Kind::Link(None),
            Some('p' | 's' | 'b' | 'c') => Kind::Other,
            _ => Kind::File,
        };
        let mut i = Item::new(all.len(), path.as_bytes(), kind);
        i.size = value("Size").filter(|_| !folder).and_then(|s| s.parse().ok()).unwrap_or(0);
        i.time = value("Modified").map_or(0, |t| time(t, here));
        i.mode = unix.map(|u| u[1..10].bytes().fold(0, |m, c| m << 1 | (c != b'-' && c != b'S' && c != b'T') as u32));
        i.locked = value("Encrypted") == Some("+") && !folder;
        i.crc = value("CRC").and_then(|c| u32::from_str_radix(c, 16).ok());
        all.push(i);
    }
    all
}
/// `2027-01-01 10:56:23.1706100`
fn time(s: &str, here: bool) -> i64 {
    let n: Vec<i32> = s.split(['-', ' ', ':', '.']).take(6).filter_map(|p| p.parse().ok()).collect();
    let [y, mo, d, h, mi, s] = n[..] else { return 0 };
    if here {
        local(y, mo, d, h, mi, s)
    } else {
        glib::DateTime::from_utc(y, mo, d, h, mi, s as f64).map_or(0, |t| t.to_unix())
    }
}

pub(super) fn each(file: &Path, items: &[Item], password: Option<&str>, want: &dyn Fn(&Item) -> bool, take: Take) -> Result<(), Fail> {
    let wanted: HashSet<usize> = items.iter().filter(|i| want(i)).map(|i| i.at).collect();
    let data = |i: &&Item| matches!(i.kind, Kind::File | Kind::Link(None)) && i.size > 0;
    let gets: Vec<&Item> = items.iter().filter(|i| wanted.contains(&i.at)).filter(data).collect();
    if password.is_none() && gets.iter().any(|i| i.locked) {
        return Err(Fail::Password { wrong: false });
    }
    // It prints one file after the other without a word between them. A few are asked for by name, if there is no doubt
    // which ones those are.
    let name = |i: &Item| i.text.clone();
    let mut names: HashSet<String> = HashSet::new();
    let alone = items.iter().all(|i| names.insert(name(i)));
    let some = gets.len() < items.len() && gets.len() <= 200 && alone && gets.iter().all(|i| i.direct && !i.text.contains(['_', '\u{FFFD}']));
    let (printed, more): (Vec<&Item>, Vec<PathBuf>) = if some { (gets.clone(), gets.iter().map(|i| name(i).into()).collect()) } else { (items.iter().filter(data).collect(), vec![]) };
    let mut r = if gets.is_empty() { None } else { Some(Running::reading(&["x", "-so", "-bd"], file, &more, password)?) };
    let mut out = r.as_mut().and_then(|r| r.child.stdout.take()).map(|o| BufReader::with_capacity(1 << 18, o));
    let mut printed = printed.into_iter().peekable();
    let result = items.iter().try_for_each(|i| {
        if printed.next_if(|p| p.at == i.at).is_none() {
            return if wanted.contains(&i.at) { take(i, &mut io::empty()) } else { Ok(()) };
        }
        let Some(out) = &mut out else { return Ok(()) };
        let mut part = out.take(i.size);
        if wanted.contains(&i.at) {
            take(i, &mut part)?;
        }
        io::copy(&mut part, &mut io::sink())?;
        Ok(())
    });
    let Some(mut r) = r else { return result };
    match result {
        Ok(()) => {
            // More than the list says: then the parts were not the right ones.
            let more = out.map_or(Ok(0), |mut o| io::copy(&mut o, &mut io::sink()))?;
            r.end(password)?.or((more > 0).then(|| Fail::Part(damaged().into()))).map_or(Ok(()), Err)
        }
        Err(Fail::Part(s)) => {
            // Too little came, or something else. It may know better.
            drop(out);
            // No softer signal: one that comes while its box begins leaves half of that behind, which then waits for ever.
            r.signal(libc::SIGKILL);
            match r.end(password)? {
                Some(e @ (Fail::Password { .. } | Fail::Io(_) | Fail::Say(_))) => Err(e),
                _ => Err(Fail::Part(s)),
            }
        }
        r => r,
    }
}

pub(super) fn pack(from: &[PathBuf], to: &Path, password: Option<&str>, step: Step) -> Result<(), Fail> {
    let (_, bytes) = super::sources(from, step)?;
    let mut args = vec!["a", "-t7z", "-snl", "-bsp1", "-bso0"];
    if password.is_some() {
        args.extend(["-p", "-mhe=on"]);
    }
    // It writes to this name first.
    let _half = sys::Temp(to.with_extension("part.tmp"));
    let from = from.iter().map(std::path::absolute).collect::<io::Result<Vec<_>>>()?;
    let mut r = Running::packing(&args, to, &from, password)?;
    let (out, parts) = (r.child.stdout.take(), AtomicU64::new(0));
    std::thread::scope(|t| {
        t.spawn(|| {
            // ` 42%` again and again, with steps back between them.
            let mut number = 0;
            for b in out.into_iter().flat_map(|o| BufReader::new(o).bytes()).map_while(Result::ok) {
                match b {
                    b'0'..=b'9' => number = (number * 10 + (b - b'0') as u64) % 1000,
                    b'%' => parts.store(number.min(100), Relaxed),
                    _ => number = 0,
                }
            }
        });
        while r.child.try_wait()?.is_none() {
            if !step(bytes / 100 * parts.load(Relaxed), bytes, "") {
                r.signal(libc::SIGKILL);
                return Err(Fail::Stop);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Ok::<_, Fail>(())
    })?;
    // `WARNING: errno=13 : Permission denied : /home/user/a.txt`: an archive without that file is not what was asked for.
    let Some(said) = r.said()? else { return Ok(()) };
    let errno = said.split("errno=").nth(1).and_then(|s| s.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok());
    let line = said.lines().find(|l| l.contains("errno=")).or(said.lines().rfind(|l| !l.trim().is_empty())).unwrap_or_default();
    Err(match errno {
        Some(libc::ENOSPC) => io::Error::from_raw_os_error(libc::ENOSPC).into(),
        Some(n) => Fail::Say(format!("{}: {}", line.rsplit(" : ").next().unwrap_or_default().trim(), Fail::from(io::Error::from_raw_os_error(n)).why())),
        None => Fail::Say(format!("7z: {}", line.trim())),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_archive_is_not_damaged_when_the_box_is_missing() {
        let Fail::Say(s) = why("bwrap: No permissions to create a new namespace\n", None) else { panic!() };
        assert_eq!(s, "bwrap: No permissions to create a new namespace");
        assert!(matches!(why("ERROR: Data Error", None), Fail::Part(_)));
    }
    #[test]
    fn a_program_that_hangs_ends_when_nobody_waits_for_it() {
        let child = Command::new("sleep").arg("20").process_group(0).stdout(Stdio::piped()).spawn().unwrap();
        let (pid, t) = (child.id(), std::time::Instant::now());
        let mut r = Running { child, said: None };
        assert!(matches!(r.output(&|| t.elapsed() < Duration::from_millis(100)), Err(Fail::Stop)));
        drop(r);
        assert!(t.elapsed() < Duration::from_secs(10) && !Path::new(&format!("/proc/{pid}")).exists());
    }
}
