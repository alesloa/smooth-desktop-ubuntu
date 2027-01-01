//! One step with the rights of an administrator. The own program is started once more through `pkexec`, which asks for
//! the password, does what the job file says and nothing else, and ends.
use super::ctl::Ctl;
use super::run::{why, Fail, Run};
use super::{remove, run, sys, tree, Answer, Event};
use serde::{Deserialize, Serialize};
use smooth_kit::t;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) enum Over {
    /// Nothing may be there.
    Ask,
    Replace,
    Merge,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) enum Step {
    Copy {
        #[serde(with = "raw")]
        from: PathBuf,
        #[serde(with = "raw")]
        to: PathBuf,
        over: Over,
    },
    Move {
        #[serde(with = "raw")]
        from: PathBuf,
        #[serde(with = "raw")]
        to: PathBuf,
        over: Over,
    },
    Delete {
        #[serde(with = "raw")]
        at: PathBuf,
    },
    /// To the first, at the second.
    Link {
        #[serde(with = "raw")]
        to: PathBuf,
        #[serde(with = "raw")]
        at: PathBuf,
    },
    Rename {
        #[serde(with = "raw")]
        from: PathBuf,
        #[serde(with = "raw")]
        to: PathBuf,
    },
    Folder {
        #[serde(with = "raw")]
        at: PathBuf,
    },
    File {
        #[serde(with = "raw")]
        at: PathBuf,
        #[serde(with = "raw_maybe")]
        like: Option<PathBuf>,
    },
}
/// Names need not be text.
mod raw {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::{
        ffi::OsString,
        os::unix::ffi::{OsStrExt, OsStringExt},
        path::{Path, PathBuf},
    };
    pub fn serialize<S: Serializer>(p: &Path, s: S) -> Result<S::Ok, S::Error> {
        p.as_os_str().as_bytes().serialize(s)
    }
    pub fn deserialize<'d, D: Deserializer<'d>>(d: D) -> Result<PathBuf, D::Error> {
        Ok(OsString::from_vec(Vec::deserialize(d)?).into())
    }
}
mod raw_maybe {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::{
        ffi::OsString,
        os::unix::ffi::{OsStrExt, OsStringExt},
        path::PathBuf,
    };
    pub fn serialize<S: Serializer>(p: &Option<PathBuf>, s: S) -> Result<S::Ok, S::Error> {
        p.as_ref().map(|p| p.as_os_str().as_bytes()).serialize(s)
    }
    pub fn deserialize<'d, D: Deserializer<'d>>(d: D) -> Result<Option<PathBuf>, D::Error> {
        Ok(Option::<Vec<u8>>::deserialize(d)?.map(|b| OsString::from_vec(b).into()))
    }
}
impl Step {
    pub fn item(&self) -> &Path {
        match self {
            Step::Copy { from, .. } | Step::Move { from, .. } | Step::Rename { from, .. } => from,
            Step::Delete { at } | Step::Link { at, .. } | Step::Folder { at } | Step::File { at, .. } => at,
        }
    }
    pub fn makes(&self) -> Option<&Path> {
        match self {
            Step::Copy { to, .. } | Step::Move { to, .. } | Step::Rename { to, .. } => Some(to),
            Step::Link { at, .. } | Step::Folder { at } | Step::File { at, .. } => Some(at),
            Step::Delete { .. } => None,
        }
    }
    /// As it is when the user is asked: with the folders where they really are. The helper goes through no link, so that
    /// nobody can put one in the way afterwards.
    fn real(&self) -> Step {
        let mut s = self.clone();
        let all: Vec<&mut PathBuf> = match &mut s {
            Step::Copy { from, to, .. } | Step::Move { from, to, .. } | Step::Rename { from, to } => vec![from, to],
            Step::Delete { at } | Step::Link { at, .. } | Step::Folder { at } => vec![at],
            Step::File { at, like } => std::iter::once(at).chain(like).collect(),
        };
        for p in all {
            if let Some((dir, name)) = p.parent().and_then(|d| d.canonicalize().ok()).zip(p.file_name()) {
                *p = dir.join(name);
            }
        }
        s
    }
    /// Every path, and whether what is there now may be gone afterwards.
    fn paths(&self) -> Vec<(&Path, bool)> {
        match self {
            Step::Copy { from, to, over } => vec![(from, false), (to, *over == Over::Replace)],
            Step::Move { from, to, over } => vec![(from, true), (to, *over == Over::Replace)],
            Step::Rename { from, to } => vec![(from, true), (to, false)],
            Step::Delete { at } => vec![(at, true)],
            Step::Link { at, .. } | Step::Folder { at } => vec![(at, false)],
            Step::File { at, like } => [Some((at.as_path(), false)), like.as_deref().map(|l| (l, false))].into_iter().flatten().collect(),
        }
    }
}

/// One line of what the helper says.
#[derive(Debug, Serialize, Deserialize)]
enum Said {
    At {
        bytes: u64,
        all: u64,
        item: String,
    },
    Failed {
        #[serde(with = "raw")]
        at: PathBuf,
        why: String,
    },
    Done,
}

type Bad = Vec<(PathBuf, String)>;

/// Asks for the password and does the steps. Gives back what did not work all the same.
pub(crate) fn ask(ctl: &Ctl, steps: &[Step]) -> Result<Bad, Fail> {
    let program = std::env::current_exe()?;
    let mut c = Command::new("pkexec");
    c.arg("--disable-internal-agent").arg(program).arg("--as-admin");
    through(ctl, steps, c)
}
/// Other programs of the user can write to the job file too, while the password is being typed. What `pkexec` was started
/// with they cannot change.
fn seal(text: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(text).iter().map(|b| format!("{b:02x}")).collect()
}
/// `c` gets the job file as its last argument but one, and what has to be in it as the last.
pub(crate) fn through(ctl: &Ctl, steps: &[Step], mut c: Command) -> Result<Bad, Fail> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
    let job = sys::Temp(sys::temp(&dir));
    let text = serde_json::to_vec(&steps.iter().map(Step::real).collect::<Vec<_>>()).map_err(std::io::Error::from)?;
    sys::create(&job.0)?.write_all(&text)?;
    let mut child = c.arg(&job.0).arg(seal(&text)).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
    // It stops when this end of the pipe is closed, also when we are no longer there.
    let mut hold = child.stdin.take();
    let (mut bad, mut done) = (vec![], false);
    let lines = BufReader::new(child.stdout.take().into_iter().next().ok_or_else(|| Fail::Say("pipe".into()))?);
    for line in lines.lines() {
        if ctl.stopped() {
            hold = None;
        }
        match serde_json::from_str(&line?) {
            Ok(Said::At { item, .. }) => ctl.item(&item),
            Ok(Said::Failed { at, why }) => bad.push((at, why)),
            Ok(Said::Done) => done = true,
            Err(_) => {}
        }
    }
    drop(hold);
    child.wait()?;
    if ctl.stopped() {
        return Err(Fail::Stop);
    }
    if !done {
        return Err(Fail::Say(t!("Права администратора не получены", "The rights of an administrator were not given", ja: "管理者権限が得られませんでした", pt: "Os direitos de administrador não foram concedidos", zh: "未获得管理员权限", es: "No se concedieron los permisos de administrador", de: "Die Administratorrechte wurden nicht erteilt", fr: "Les droits d’administrateur n’ont pas été accordés", tr: "Yönetici hakları verilmedi", tw: "未取得系統管理員權限", uk: "Права адміністратора не надано", pl: "Nie przyznano uprawnień administratora").into()));
    }
    Ok(bad)
}

/// `smooth-files --as-admin <job file> <its SHA-256>`: what `main` runs before anything else when it is started like this. Gives back
/// the code to exit with.
pub fn as_admin(job: &Path, sum: &str) -> i32 {
    let uid = std::env::var("PKEXEC_UID").ok().and_then(|u| u.parse().ok());
    let Some(uid) = uid.filter(|_| unsafe { libc::geteuid() } == 0) else {
        eprintln!("this is started by pkexec alone");
        return 2;
    };
    match read(job, uid, sum).and_then(|s| s.iter().try_for_each(check).map(|_| s)) {
        Ok(steps) => {
            // What the program itself writes is not for everybody.
            unsafe { libc::umask(0o022) };
            perform(&steps);
            0
        }
        Err(e) => {
            eprintln!("{e}");
            2
        }
    }
}
/// The file has to be one that only the user who gave the password can have written, and as it was when it was asked for.
fn read(job: &Path, uid: u32, sum: &str) -> Result<Vec<Step>, String> {
    let f = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(job).map_err(|e| e.to_string())?;
    let m = f.metadata().map_err(|e| e.to_string())?;
    if !m.is_file() || m.uid() != uid || m.mode() & 0o077 != 0 || m.len() > 64 << 20 {
        return Err("the job file is not safe".into());
    }
    let mut text = vec![];
    f.take(64 << 20).read_to_end(&mut text).map_err(|e| e.to_string())?;
    if seal(&text) != sum {
        return Err("the job is not the one the password was given for".into());
    }
    serde_json::from_slice(&text).map_err(|e| e.to_string())
}
/// Paths have to be plain, and the folders the system is made of stay where they are.
pub(crate) fn check(s: &Step) -> Result<(), String> {
    for (p, goes) in s.paths() {
        let plain = p.is_absolute() && p.components().all(|c| matches!(c, Component::RootDir | Component::Normal(_)));
        if !plain || p.file_name().is_none() {
            return Err(format!("not a plain path: {}", p.display()));
        }
        let parent = p.parent().unwrap_or(p);
        let dir = std::fs::canonicalize(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        if dir != parent {
            return Err(format!("there is a link in the way: {}", p.display()));
        }
        let real = p;
        if ["/proc", "/sys", "/dev"].iter().any(|d| real.starts_with(d) && !real.starts_with("/dev/shm")) {
            return Err(format!("belongs to the system: {}", p.display()));
        }
        let depth = real.components().count() - 1;
        let base = ["/usr", "/boot", "/var", "/lib", "/lib64", "/bin", "/sbin", "/etc"].iter().any(|d| real.starts_with(d)) && depth <= 2 && real.is_dir();
        if goes && (depth <= 1 || base || sys::mounts().iter().any(|(m, _)| m.starts_with(real))) {
            return Err(format!("the system needs it: {}", p.display()));
        }
    }
    Ok(())
}

fn say(s: &Said) {
    let mut out = std::io::stdout().lock();
    let _ = serde_json::to_writer(&mut out, s).map_err(std::io::Error::from).and_then(|_| out.write_all(b"\n")).and_then(|_| out.flush());
}
fn perform(steps: &[Step]) {
    let (tx, rx) = smooth_kit::async_channel::unbounded();
    let ctl = Arc::new(Ctl::new(0, tx, String::new()));
    let c = ctl.clone();
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
        c.stop();
    });
    let shows = std::thread::spawn(move || {
        while let Ok(e) = rx.recv_blocking() {
            match e {
                Event::Progress(p) => say(&Said::At { bytes: p.bytes, all: p.bytes_all, item: p.item }),
                Event::Done(_) => break,
                Event::Ask(_) => {}
            }
        }
    });
    let bad = steps_done(&ctl, steps);
    ctl.end(Default::default());
    let _ = shows.join();
    for (at, why) in bad {
        say(&Said::Failed { at, why });
    }
    say(&Said::Done);
}
pub(crate) fn steps_done(ctl: &Ctl, steps: &[Step]) -> Bad {
    let mut r = Run::new(ctl);
    for s in steps {
        r.answers(match s {
            Step::Copy { over: Over::Replace, .. } | Step::Move { over: Over::Replace, .. } => Answer::Replace,
            Step::Copy { over: Over::Merge, .. } | Step::Move { over: Over::Merge, .. } => Answer::Merge,
            _ => Answer::Skip,
        });
        let before = r.out.failed.len();
        // The ones before it can have taken long.
        if let Err(e) = check(s) {
            r.failed(s.item(), e);
            continue;
        }
        if one(&mut r, s).is_err() {
            break;
        }
        // Left out without a word: there is something of that name.
        if let (Step::Copy { from, to, over } | Step::Move { from, to, over }, true) = (s, r.out.failed.len() == before) {
            if *over == Over::Ask && r.out.made.iter().all(|m| m != to) {
                r.failed(from, run::already(to).why());
            }
        }
    }
    r.out.failed
}
fn one(r: &mut Run, s: &Step) -> Result<(), super::ctl::Stopped> {
    let simple = |r: &mut Run, at: &Path, res: Result<(), Fail>| {
        match res {
            Ok(()) => owner(at),
            Err(e) => r.failed(at, e.why()),
        }
        Ok(())
    };
    match s {
        Step::Copy { from, to, .. } => {
            tree::copy_to(r, &[(from.clone(), to.clone())])?;
            own_all(r);
            Ok(())
        }
        Step::Move { from, to, .. } => tree::go(r, &[(from.clone(), to.clone())], false),
        Step::Delete { at } => remove::delete(r, std::slice::from_ref(at)),
        Step::Rename { from, to } => {
            if let Err(e) = sys::rename_new(from, to) {
                r.failed(from, why(&e));
            }
            Ok(())
        }
        Step::Link { to, at } => simple(r, at, std::os::unix::fs::symlink(to, at).map_err(Into::into)),
        Step::Folder { at } => simple(r, at, sys::mkdir(at, 0o755).map_err(Into::into)),
        Step::File { at, like } => simple(r, at, run::new_file(at, like.as_deref())),
    }
}
/// What is new belongs to whom the folder belongs to, not to the administrator.
fn owner(at: &Path) {
    if let (Some(Ok(m)), Ok(p)) = (at.parent().map(|d| d.metadata()), sys::c(at)) {
        unsafe { libc::lchown(p.as_ptr(), m.uid(), m.gid()) };
    }
}
fn own_all(r: &mut Run) {
    for a in std::mem::take(&mut r.acts) {
        let crate::undo::Act::Copied(all) = a else { continue };
        for rec in all {
            let mut next = vec![rec.at];
            while let Some(p) = next.pop() {
                owner(&p);
                if p.symlink_metadata().is_ok_and(|m| m.is_dir()) {
                    next.extend(std::fs::read_dir(&p).into_iter().flatten().flatten().map(|e| e.path()));
                }
            }
        }
    }
}
