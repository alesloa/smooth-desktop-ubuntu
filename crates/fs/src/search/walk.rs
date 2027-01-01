//! Goes through folders on some threads, the upper ones first, so that what is near is found first.
use crate::Cancel;
use std::collections::{HashSet, VecDeque};
use std::ffi::OsStr;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, LazyLock, Mutex};

/// File systems that are no files of anybody, show what is somewhere else already, or are far away.
const NONE: [&str; 24] = [
    "proc",
    "sysfs",
    "devtmpfs",
    "devpts",
    "cgroup",
    "cgroup2",
    "securityfs",
    "debugfs",
    "tracefs",
    "configfs",
    "fusectl",
    "pstore",
    "bpf",
    "mqueue",
    "hugetlbfs",
    "efivarfs",
    "binfmt_misc",
    "autofs",
    "nsfs",
    "ramfs",
    "squashfs",
    "rpc_pipefs",
    "selinuxfs",
    "fuse.portal",
];
const FAR: [&str; 7] = ["fuse.gvfsd-fuse", "nfs", "nfs4", "cifs", "smb3", "fuse.sshfs", "fuse.rclone"];

/// Folders where something else is mounted. `far`: also what is on other computers.
fn mounts(far: bool) -> HashSet<PathBuf> {
    parse(&table(), far)
}
/// Every folder where something is mounted.
pub(crate) fn all_mounts() -> HashSet<PathBuf> {
    read(&table(), |_| true)
}
fn table() -> Vec<u8> {
    std::fs::read("/proc/self/mountinfo").unwrap_or_default()
}
fn parse(table: &[u8], far: bool) -> HashSet<PathBuf> {
    read(table, |kind| NONE.iter().chain(if far { &FAR[..] } else { &[] }).any(|k| k.as_bytes() == kind))
}
fn read(table: &[u8], want: impl Fn(&[u8]) -> bool) -> HashSet<PathBuf> {
    table
        .split(|c| *c == b'\n')
        .filter_map(|line| {
            let words: Vec<&[u8]> = line.split(|c| *c == b' ').collect();
            let dash = words.iter().position(|w| *w == b"-")?;
            let at = PathBuf::from(std::ffi::OsString::from_vec(unescape(words.get(4)?)));
            want(words.get(dash + 1)?).then_some(at)
        })
        .collect()
}
/// A space is `\040` there.
fn unescape(s: &[u8]) -> Vec<u8> {
    let (mut out, mut i) = (vec![], 0);
    while i < s.len() {
        let code = s.get(i + 1..i + 4).filter(|d| s[i] == b'\\' && d.iter().all(|c| (b'0'..=b'7').contains(c)));
        match code {
            Some(d) => {
                out.push(d.iter().fold(0u32, |a, c| a * 8 + (c - b'0') as u32) as u8);
                i += 4;
            }
            None => {
                out.push(s[i]);
                i += 1;
            }
        }
    }
    out
}

pub struct Walk {
    pub roots: Vec<PathBuf>,
    /// Files and folders that begin with a dot or end with `~` too.
    pub hidden: bool,
    /// These and what is in them are left out.
    pub skip: HashSet<PathBuf>,
    /// The whole computer: also without other computers.
    pub everywhere: bool,
}
struct Todo {
    dirs: VecDeque<PathBuf>,
    busy: usize,
}
impl Walk {
    /// Calls `see` on many threads with each folder, and what is in it with its name.
    pub fn run(mut self, stop: &Cancel, see: &(dyn Fn(&Path, &std::fs::DirEntry, &OsStr, bool) + Sync)) {
        static TRASH: LazyLock<PathBuf> = LazyLock::new(|| smooth_kit::glib::user_data_dir().join("Trash"));
        self.skip.extend(mounts(self.everywhere));
        if self.everywhere {
            // Notes of running programs, but also the place of sticks and discs.
            self.skip.extend(std::fs::read_dir("/run").into_iter().flatten().flatten().map(|e| e.path()).filter(|p| !p.ends_with("media")));
        }
        // What is thrown away is not found, except by those who look there.
        if !self.roots.iter().any(|r| r.starts_with(&*TRASH)) {
            self.skip.insert(TRASH.clone());
        }
        let own_trash = format!(".Trash-{}", own_id());
        let todo = Mutex::new(Todo { dirs: self.roots.iter().cloned().collect(), busy: 0 });
        let more = Condvar::new();
        let n = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(2, 12);
        let one = || {
            let mut now = todo.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if stop.is() {
                    more.notify_all();
                    return;
                }
                let Some(dir) = now.dirs.pop_front() else {
                    if now.busy == 0 {
                        more.notify_all();
                        return;
                    }
                    now = more.wait(now).unwrap_or_else(|e| e.into_inner());
                    continue;
                };
                now.busy += 1;
                drop(now);
                let mut below = vec![];
                for (i, e) in std::fs::read_dir(&dir).into_iter().flatten().flatten().enumerate() {
                    if i % 64 == 0 && stop.is() {
                        break;
                    }
                    let name = e.file_name();
                    let b = name.as_bytes();
                    if !self.hidden && (b.starts_with(b".") || b.ends_with(b"~")) {
                        continue;
                    }
                    // Links are seen, but not followed: they may lead in circles.
                    let folder = e.file_type().is_ok_and(|t| t.is_dir());
                    if folder {
                        let path = e.path();
                        if self.skip.contains(&path) || name == *own_trash || (b == b"lost+found") {
                            continue;
                        }
                        below.push(path);
                    }
                    see(&dir, &e, &name, folder);
                }
                now = todo.lock().unwrap_or_else(|e| e.into_inner());
                now.busy -= 1;
                match below.len() {
                    0 if now.busy == 0 => more.notify_all(),
                    0 => {}
                    1 => more.notify_one(),
                    _ => more.notify_all(),
                }
                now.dirs.extend(below);
            }
        };
        std::thread::scope(|s| {
            for _ in 1..n {
                let _ = std::thread::Builder::new().name("search".into()).spawn_scoped(s, one);
            }
            one();
        });
    }
}
pub(super) fn own_id() -> u32 {
    // SAFETY: asks only who this is.
    unsafe { libc::getuid() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mounts_are_read() {
        let table = b"22 1 8:2 / / rw - ext4 /dev/sda2 rw\n23 22 0:21 / /proc rw,nosuid shared:5 - proc proc rw\n\
            24 22 7:1 / /snap/a\\040b/1 ro - squashfs /dev/loop1 ro\n25 22 0:50 / /run/user/1000/gvfs rw - fuse.gvfsd-fuse gvfsd-fuse rw\n26 22 8:3 / /data rw - ext4 /dev/sda3 rw\n";
        let all = |far| {
            let mut v: Vec<PathBuf> = parse(table, far).into_iter().collect();
            v.sort();
            v
        };
        assert_eq!(all(false), [Path::new("/proc"), Path::new("/snap/a b/1")]);
        assert_eq!(all(true).len(), 3);
    }
}
