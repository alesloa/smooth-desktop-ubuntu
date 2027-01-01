//! Pictures that other programs make. They run apart from this one, so whatever a file does to them stays there.
use super::pic::{self, Pic};
use crate::Cancel;
use smooth_kit::gio::prelude::*;
use smooth_kit::{gio, glib};
use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// What one of them may use: seconds, and bytes of memory.
const LONGEST: Duration = Duration::from_secs(10);
const MEMORY: u64 = 4 << 30;

/// Whether a program is there.
pub fn there(program: &str) -> bool {
    glib::find_program_in_path(program).is_some()
}
/// Whether a program that reads the files of the user can work here.
pub fn able(program: &str) -> bool {
    there(program) && there("bwrap")
}
/// A file from anywhere can be made so that a program that reads it does something else. So it sees `files`, which it
/// cannot change, `own`, and the programs of the system: no other file of the user, and no network.
pub fn boxed(program: &OsStr, files: &Path, own: Option<&Path>) -> Option<Command> {
    let program = glib::find_program_in_path(program)?;
    let mut run = Command::new(glib::find_program_in_path("bwrap")?);
    run.args(["--unshare-all", "--die-with-parent", "--new-session", "--clearenv", "--ro-bind", "/usr", "/usr"]);
    for d in ["/bin", "/sbin", "/lib", "/lib64", "/etc/ld.so.cache", "/etc/alternatives", "/etc/fonts", "/var/cache/fontconfig"] {
        run.args(["--ro-bind-try", d, d]);
    }
    run.args(["--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp"]);
    let mut bind = |how: &str, p: &Path| _ = run.arg(how).args([p, p]);
    if !program.starts_with("/usr") {
        bind("--ro-bind", &program);
    }
    bind("--ro-bind", files);
    if let Some(own) = own {
        bind("--bind", own);
    }
    let temp = own.unwrap_or(Path::new("/tmp"));
    // What it puts aside is gone with the rest, and AppArmor would not let it into the usual place.
    for (k, v) in [("PATH", Path::new("/usr/bin:/bin")), ("HOME", temp), ("TMPDIR", temp), ("LC_ALL", Path::new("C.UTF-8")), ("TZ", Path::new("UTC")), ("GIO_USE_VFS", Path::new("local"))] {
        run.args(["--setenv", k]).arg(v);
    }
    run.args(["--chdir", "/", "--"]).arg(program);
    Some(run)
}
fn start(mut run: Command, args: &[OsString], out: Stdio) -> Option<Child> {
    let limit = |what, most: u64| {
        let most = libc::rlimit { rlim_cur: most, rlim_max: most };
        // SAFETY: a limit that lives until the call is over.
        unsafe { libc::setrlimit(what, &most) };
    };
    // SAFETY: system calls and nothing else, as it has to be between fork and exec. Set there, they hold for all it starts.
    unsafe {
        run.pre_exec(move || {
            limit(libc::RLIMIT_AS, MEMORY);
            limit(libc::RLIMIT_CPU, LONGEST.as_secs());
            // What the user does comes first.
            libc::setpriority(libc::PRIO_PROCESS, 0, 10);
            Ok(())
        });
    }
    run.args(args).stdin(Stdio::null()).stdout(out).stderr(Stdio::null()).process_group(0).spawn().ok()
}
fn end(child: &mut Child) {
    // SAFETY: the group of a child that has not been waited for, so the number is still its own.
    unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL) };
    let _ = child.wait();
}
/// Waits until it is done, takes too long, or nobody wants it any more.
fn wait(mut child: Child, stop: &Cancel) -> bool {
    let begin = Instant::now();
    let mut nap = Duration::from_millis(2);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if stop.is() || begin.elapsed() > LONGEST => {
                end(&mut child);
                return false;
            }
            Ok(None) => std::thread::sleep(nap),
            Err(_) => return false,
        }
        nap = (nap * 2).min(Duration::from_millis(30));
    }
}
/// What a program writes about a file, at most `most` bytes of it. The file is one of its arguments.
pub fn about(file: &Path, program: &str, args: &[&OsStr], most: u64, stop: &Cancel) -> Option<Vec<u8>> {
    read(boxed(OsStr::new(program), file, None)?, args, most, stop)
}
/// The same for one that is not given a file from anywhere.
pub fn output(program: &str, args: &[&OsStr], most: u64, stop: &Cancel) -> Option<Vec<u8>> {
    read(Command::new(program), args, most, stop)
}
fn read(run: Command, args: &[&OsStr], most: u64, stop: &Cancel) -> Option<Vec<u8>> {
    let args: Vec<OsString> = args.iter().map(|a| a.into()).collect();
    let mut child = start(run, &args, Stdio::piped())?;
    let from = child.stdout.take()?;
    let reader = std::thread::Builder::new().name("output".into()).spawn(move || {
        let mut all = vec![];
        let _ = from.take(most).read_to_end(&mut all);
        all
    });
    let Ok(reader) = reader else {
        end(&mut child);
        return None;
    };
    let good = wait(child, stop);
    let all = reader.join().ok()?;
    (good || all.len() as u64 == most).then_some(all)
}

/// AppArmor lets the thumbnailer of documents write into folders of this name, and hardly anywhere else.
const SCRATCH: &str = "evince-thumbnailer-smooth-";
/// What is left from one that ended without a goodbye.
fn clean(temp: &Path) {
    for d in std::fs::read_dir(temp).into_iter().flatten().flatten() {
        let name = d.file_name();
        let owner = name.to_str().and_then(|n| n.strip_prefix(SCRATCH)?.split('-').next()?.parse::<u32>().ok());
        if owner.is_some_and(|p| !Path::new("/proc").join(p.to_string()).exists()) {
            let _ = std::fs::remove_dir_all(d.path());
        }
    }
}
/// A folder that is gone again when this is.
pub struct Scratch(PathBuf);
impl Scratch {
    pub fn new() -> Option<Scratch> {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| clean(&std::env::temp_dir()));
        let dir = std::env::temp_dir().join(format!("{SCRATCH}{}-{}", std::process::id(), COUNT.fetch_add(1, Relaxed)));
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().mode(0o700).create(&dir).ok()?;
        Some(Scratch(dir))
    }
    pub fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
/// Runs a program that makes a picture of `file`, and writes it into the one `out` makes an argument of.
pub fn picture(file: &Path, program: &str, args: impl Fn(&Path) -> Vec<OsString>, px: u32, stop: &Cancel) -> Option<Pic> {
    let scratch = Scratch::new()?;
    let out = scratch.file("out.png");
    wait(start(boxed(OsStr::new(program), file, Some(&scratch.0))?, &args(&out), Stdio::null())?, stop).then(|| pic::open(&out, px)).flatten().map(|p| p.0)
}

/// The lines of `.thumbnailer` files that can work here, for each type.
fn all() -> &'static HashMap<String, Vec<Vec<OsString>>> {
    static ALL: OnceLock<HashMap<String, Vec<Vec<OsString>>>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut all: HashMap<String, Vec<Vec<OsString>>> = HashMap::new();
        let dirs = std::iter::once(glib::user_data_dir()).chain(glib::system_data_dirs());
        let mut seen = std::collections::HashSet::new();
        for dir in dirs {
            let mut files: Vec<PathBuf> = std::fs::read_dir(dir.join("thumbnailers")).into_iter().flatten().flatten().map(|f| f.path()).collect();
            files.sort();
            for file in files.into_iter().filter(|f| f.extension().is_some_and(|e| e == "thumbnailer")) {
                // One in the folder of the user stands for that of the system.
                if !seen.insert(file.file_name().map(OsStr::to_owned)) {
                    continue;
                }
                let Some((types, line)) = thumbnailer(&file) else { continue };
                for t in types {
                    all.entry(t).or_default().push(line.clone());
                }
            }
        }
        all
    })
}
fn thumbnailer(file: &Path) -> Option<(Vec<String>, Vec<OsString>)> {
    let keys = glib::KeyFile::new();
    keys.load_from_file(file, glib::KeyFileFlags::NONE).ok()?;
    let get = |k| keys.string("Thumbnailer Entry", k).ok().map(|s| s.to_string());
    if get("TryExec").is_some_and(|p| !there(&p)) {
        return None;
    }
    let line = glib::shell_parse_argv(get("Exec")?).ok()?;
    able(line.first()?.to_str()?).then_some(())?;
    Some((get("MimeType")?.split(';').filter(|t| !t.is_empty()).map(Into::into).collect(), line))
}
/// Fills in what stands for the file, the picture and its size.
fn filled(line: &[OsString], path: &Path, out: &Path, px: u32) -> Vec<OsString> {
    line.iter()
        .map(|a| {
            let Some(text) = a.to_str().filter(|t| t.contains('%')) else { return a.clone() };
            let mut to = OsString::new();
            let mut rest = text.split('%');
            to.push(rest.next().unwrap_or_default());
            while let Some(part) = rest.next() {
                let mut signs = part.chars();
                match signs.next() {
                    Some('u') => to.push(gio::File::for_path(path).uri()),
                    Some('i') => to.push(path),
                    Some('o') => to.push(out),
                    Some('s') => to.push(px.to_string()),
                    // `%%` is the sign itself, and what follows belongs to the text.
                    None => {
                        to.push("%");
                        to.push(rest.next().unwrap_or_default());
                    }
                    Some(_) => {}
                }
                to.push(signs.as_str());
            }
            to
        })
        .collect()
}
pub fn can(mime: &str) -> bool {
    all().contains_key(mime)
}
/// Asks those that say they know this type, one after the other.
pub fn make(path: &Path, mime: &str, px: u32, stop: &Cancel) -> Option<Pic> {
    all().get(mime)?.iter().find_map(|line| {
        if stop.is() {
            return None;
        }
        let program = line.first()?.to_str()?;
        picture(path, program, |out| filled(&line[1..], path, out, px), px, stop)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leftovers_go_and_the_rest_stays() {
        let temp = Scratch::new().unwrap();
        let own = format!("{SCRATCH}{}-7", std::process::id());
        // No process has a number this high.
        for n in [&own, "evince-thumbnailer-smooth-4999999-1", "evince-thumbnailer-smooth-x", "evince-thumbnailer-4999999-1"] {
            std::fs::create_dir(temp.file(n)).unwrap();
        }
        clean(&temp.0);
        let mut left: Vec<String> = std::fs::read_dir(&temp.0).unwrap().map(|d| d.unwrap().file_name().into_string().unwrap()).collect();
        left.sort();
        let mut all = vec!["evince-thumbnailer-4999999-1".to_string(), "evince-thumbnailer-smooth-x".into(), own];
        all.sort();
        assert_eq!(left, all);
    }
    #[test]
    fn lines_are_filled_in() {
        let line: Vec<OsString> = ["-s", "%s", "%u", "--to=%o", "%i", "100%%", "%x"].map(Into::into).into();
        let got = filled(&line, Path::new("/a b.pdf"), Path::new("/o.png"), 256);
        assert_eq!(got, ["-s", "256", "file:///a%20b.pdf", "--to=/o.png", "/a b.pdf", "100%", ""]);
    }
    #[test]
    fn a_program_sees_its_file_and_nothing_else() {
        if !there("bwrap") {
            return;
        }
        let d = crate::entry::scratch("boxed");
        for n in ["a file", "secret"] {
            std::fs::write(d.join(n), n).unwrap();
        }
        let (file, secret, stop) = (d.join("a file"), d.join("secret"), Cancel::default());
        let sh = |line: &str| about(&file, "sh", &[OsStr::new("-c"), OsStr::new(line), OsStr::new("sh"), file.as_os_str(), secret.as_os_str()], 9999, &stop).map(|o| String::from_utf8(o).unwrap());
        assert_eq!(sh("cat \"$1\"").unwrap(), "a file");
        assert_eq!(sh("cat \"$2\" || ls \"$HOME\" /home /run /root"), None);
        assert_eq!(sh("echo changed > \"$1\""), None);
        assert_eq!(sh("env | grep -c -e SESSION -e CARGO; true").unwrap(), "0\n");
        // The network has nothing but a way to itself.
        assert_eq!(sh("tail -n +3 /proc/net/dev | grep -vc lo:; true").unwrap(), "0\n");
        assert_eq!(sh("ulimit -v; ulimit -t").unwrap(), format!("{}\n{}\n", MEMORY / 1024, LONGEST.as_secs()));
        assert_eq!(std::fs::read(&file).unwrap(), b"a file");
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn programs_that_hang_or_talk_too_much_are_ended() {
        let stop = Cancel::default();
        let begin = Instant::now();
        assert_eq!(output("yes", &[], 1000, &stop).map(|o| o.len()), Some(1000));
        let other = stop.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            other.cancel();
        });
        assert_eq!(output("sleep", &[OsStr::new("30")], 1000, &stop), None);
        assert!(begin.elapsed() < Duration::from_secs(9));
    }
}
