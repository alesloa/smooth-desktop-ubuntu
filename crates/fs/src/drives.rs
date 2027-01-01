//! Drives, sticks, phones and places in the network. Nothing in here waits for a drive: what is known is given at once, and
//! `on_change` tells when there is more.
use smooth_kit::gio::{self, prelude::*};
use smooth_kit::{glib, gtk, t, task};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drive {
    pub id: String,
    pub name: String,
    pub sign: &'static str,
    /// `None` until it is mounted.
    pub root: Option<PathBuf>,
    /// 0 when it is not known.
    pub total: u64,
    pub free: u64,
    /// `ext4`
    pub kind: String,
    pub removable: bool,
    pub network: bool,
    pub can_eject: bool,
    pub can_unmount: bool,
}

/// What a drive said about itself, and when.
#[derive(Clone, Default, PartialEq)]
struct Told {
    total: u64,
    free: u64,
    kind: String,
}
type Listener = Rc<dyn Fn()>;
struct State {
    monitor: gio::VolumeMonitor,
    told: RefCell<HashMap<PathBuf, (Instant, Told)>>,
    asked: RefCell<HashSet<PathBuf>>,
    listeners: RefCell<Vec<Listener>>,
    soon: Cell<bool>,
}
thread_local!(static STATE: Rc<State> = State::new());
/// Sizes that are younger than this are not asked for again.
const FRESH: Duration = Duration::from_secs(5);

impl State {
    fn new() -> Rc<State> {
        let s = Rc::new(State { monitor: gio::VolumeMonitor::get(), told: RefCell::default(), asked: RefCell::default(), listeners: RefCell::default(), soon: Cell::new(false) });
        // Plugging in one stick is a drive, a volume and a mount, one after another.
        for signal in ["drive-connected", "drive-disconnected", "drive-changed", "volume-added", "volume-removed", "volume-changed", "mount-added", "mount-removed", "mount-changed"] {
            let weak = Rc::downgrade(&s);
            s.monitor.connect_local(signal, false, move |_| {
                if let Some(s) = weak.upgrade() {
                    s.tell()
                }
                None
            });
        }
        s
    }
    fn tell(self: &Rc<Self>) {
        if self.soon.replace(true) {
            return;
        }
        let me = self.clone();
        glib::timeout_add_local_once(Duration::from_millis(100), move || {
            me.soon.set(false);
            let all = me.listeners.borrow().clone();
            all.iter().for_each(|f| f());
        });
    }
    /// Asks a drive how full it is, on a thread of its own: one that sleeps or is gone holds up nobody else.
    fn ask(self: &Rc<Self>, root: &Path) {
        if self.told.borrow().get(root).is_some_and(|(at, _)| at.elapsed() < FRESH) || !self.asked.borrow_mut().insert(root.into()) {
            return;
        }
        let (tx, rx) = smooth_kit::async_channel::bounded(1);
        let dir = root.to_path_buf();
        std::thread::spawn(move || _ = tx.send_blocking(measure(&dir)));
        let (me, root) = (self.clone(), root.to_path_buf());
        task::spawn(async move {
            let told = rx.recv().await.ok().flatten();
            me.asked.borrow_mut().remove(&root);
            let Some(told) = told else { return };
            let old = me.told.borrow_mut().insert(root, (Instant::now(), told.clone()));
            // A few bytes more or less do not change what is shown.
            let same = old.is_some_and(|(_, o)| o.kind == told.kind && o.total == told.total && o.free.abs_diff(told.free) < told.total / 1000);
            if !same {
                me.tell();
            }
        });
    }
}
fn measure(root: &Path) -> Option<Told> {
    if root.starts_with("/run/user") {
        // The network, as GIO shows it in a folder: only GIO itself knows how full it is.
        let i = gio::File::for_path(root).query_filesystem_info("filesystem::size,filesystem::free", gio::Cancellable::NONE).ok()?;
        return Some(Told { total: i.attribute_uint64("filesystem::size"), free: i.attribute_uint64("filesystem::free"), kind: String::new() });
    }
    let path = std::ffi::CString::new(root.as_os_str().as_bytes()).ok()?;
    // SAFETY: `s` is as the call wants it, and only read if that worked.
    let s = unsafe {
        let mut s: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(path.as_ptr(), &mut s) != 0 {
            return None;
        }
        s
    };
    let kind = mounts().into_iter().rev().find(|m| root.starts_with(&m.at)).map(|m| m.kind).unwrap_or_default();
    Some(Told { total: s.f_blocks * s.f_frsize, free: s.f_bavail * s.f_frsize, kind: kind_name(&kind).into() })
}
fn kind_name(kind: &str) -> &str {
    match kind {
        "vfat" | "msdos" => "FAT32",
        "exfat" => "exFAT",
        "ntfs" | "ntfs3" => "NTFS",
        "fuseblk" => "NTFS",
        "iso9660" => "ISO 9660",
        "fuse.gvfsd-fuse" => "",
        k => k.strip_prefix("fuse.").unwrap_or(k),
    }
}

/// One line of the list of mounts. Reading it asks no drive.
#[derive(Debug, PartialEq)]
struct Mounted {
    from: String,
    at: PathBuf,
    kind: String,
}
fn mounts() -> Vec<Mounted> {
    std::fs::read("/proc/self/mounts").map(|t| parse_mounts(&t)).unwrap_or_default()
}
fn parse_mounts(text: &[u8]) -> Vec<Mounted> {
    let word = |w: &[u8]| {
        let (mut v, mut i) = (vec![], 0);
        while i < w.len() {
            // `\040` is a space.
            let oct = (w[i] == b'\\').then(|| w.get(i + 1..i + 4)).flatten().and_then(|o| u8::from_str_radix(std::str::from_utf8(o).ok()?, 8).ok());
            v.push(oct.unwrap_or(w[i]));
            i += if oct.is_some() { 4 } else { 1 };
        }
        v
    };
    let line = |l: &[u8]| {
        let mut w = l.split(|b| *b == b' ');
        let (from, at, kind) = (w.next()?, w.next()?, w.next()?);
        Some(Mounted { from: String::from_utf8_lossy(&word(from)).into(), at: OsString::from_vec(word(at)).into(), kind: String::from_utf8_lossy(kind).into() })
    };
    text.split(|b| *b == b'\n').filter_map(line).collect()
}
fn far_kind(kind: &str) -> bool {
    matches!(kind, "cifs" | "smb3" | "smbfs" | "ncpfs" | "9p" | "afs" | "ceph" | "davfs" | "fuse.sshfs" | "fuse.rclone" | "fuse.gvfsd-fuse" | "fuse.davfs2" | "fuse.glusterfs")
        || kind.starts_with("nfs")
}
/// Whether a folder is in the network, so that each file in it takes a while to ask for.
pub fn is_far(dir: &Path) -> bool {
    mounts().into_iter().rev().filter(|m| dir.starts_with(&m.at)).max_by_key(|m| m.at.as_os_str().len()).is_some_and(|m| far_kind(&m.kind))
}
/// Whether asking for a folder can take long: it is in the network, or on a drive that may sleep because neither the system
/// nor the home folder is on it.
pub(crate) fn may_be_slow(dir: &Path) -> bool {
    let all = mounts();
    let on = |p: &Path| all.iter().rev().filter(|m| p.starts_with(&m.at)).max_by_key(|m| m.at.as_os_str().len());
    slow(on(dir), on(&glib::home_dir()))
}
fn slow(on: Option<&Mounted>, home: Option<&Mounted>) -> bool {
    on.is_some_and(|m| far_kind(&m.kind) || (m.at != Path::new(ROOT) && home.is_none_or(|h| h.at != m.at)))
}
/// The top folders of drives where somebody can have files, and so a trash.
pub(crate) fn tops() -> Vec<PathBuf> {
    let real = |m: &Mounted| (m.from.starts_with("/dev/") || far_kind(&m.kind)) && !matches!(m.kind.as_str(), "squashfs" | "iso9660" | "fuse.gvfsd-fuse") && !system(&m.at);
    let mut all: Vec<PathBuf> = mounts().into_iter().filter(real).map(|m| m.at).collect();
    all.sort();
    all.dedup();
    all
}
/// Parts of the system nobody opens as a drive.
fn system(at: &Path) -> bool {
    ["/boot", "/efi", "/snap", "/var/snap", "/var/lib", "/proc", "/sys", "/dev", "/run/snapd", "/run/credentials", "/run/lock", "/usr", "/etc"].iter().any(|p| at.starts_with(p))
}

fn local_name() -> String {
    t!("Локальный диск", "Local disk", ar: "قرص محلي", ja: "ローカル ディスク", pt: "Disco local", zh: "本地磁盘", es: "Disco local", de: "Lokaler Datenträger", fr: "Disque local", tr: "Yerel disk", tw: "本機磁碟", uk: "Локальний диск", pl: "Dysk lokalny").into()
}
const ROOT: &str = "/";

fn volume_id(v: &gio::Volume) -> String {
    let dev = v.identifier("unix-device").or_else(|| v.uuid()).map(|s| s.to_string());
    format!("volume:{}", dev.unwrap_or_else(|| v.name().into()))
}
fn mount_id(m: &gio::Mount) -> String {
    format!("mount:{}", m.root().uri())
}
fn sign(icon: &gio::Icon, network: bool, removable: bool) -> &'static str {
    let names = icon.to_string().unwrap_or_default();
    let has = |s: &str| names.contains(s);
    match () {
        _ if has("phone") => "phone",
        _ if has("camera") => "camera",
        _ if has("multimedia-player") => "music_note_2",
        _ if network || has("network") || has("remote") => "server",
        _ if has("optical") => "circle",
        _ if has("usb") || has("flash") || has("media-removable") => "usb_stick",
        _ if removable && !has("harddisk") => "usb_stick",
        _ => "hard_drive",
    }
}

/// Main thread, as is everything here.
pub fn all() -> Vec<Drive> {
    let s = STATE.with(Rc::clone);
    let mut all = vec![Drive { id: ROOT.into(), name: local_name(), sign: "hard_drive", root: Some(ROOT.into()), ..Drive::default() }];
    let describe = |id: String, name: String, icon: gio::Icon, drive: Option<gio::Drive>, mount: Option<gio::Mount>, class: Option<glib::GString>| {
        let at = mount.as_ref().map(|m| m.root());
        let root = at.as_ref().and_then(|f| f.path());
        let network = class.as_deref() == Some("network") || at.as_ref().is_some_and(|f| !near(f));
        let removable = drive.as_ref().is_some_and(|d| d.is_removable() || d.is_media_removable() || d.can_eject());
        Drive {
            sign: sign(&icon, network, removable),
            can_eject: drive.as_ref().is_some_and(|d| d.can_eject() || d.can_stop()) || mount.as_ref().is_some_and(|m| m.can_eject()),
            can_unmount: mount.as_ref().is_some_and(|m| m.can_unmount()),
            id,
            name,
            root,
            removable,
            network,
            ..Drive::default()
        }
    };
    for v in s.monitor.volumes() {
        let mount = v.get_mount();
        if mount.as_ref().and_then(|m| m.root().path()).is_some_and(|p| p == Path::new(ROOT) || system(&p)) {
            continue;
        }
        all.push(describe(volume_id(&v), v.name().into(), v.icon(), v.drive(), mount, v.identifier("class")));
    }
    for m in s.monitor.mounts() {
        let hidden = m.root().path().is_some_and(|p| p == Path::new(ROOT) || system(&p));
        if m.volume().is_some() || m.is_shadowed() || hidden {
            continue;
        }
        all.push(describe(mount_id(&m), m.name().into(), m.icon(), m.drive(), Some(m.clone()), None));
    }
    // Drives that are always there, such as `/mnt/data`: GIO keeps quiet about them.
    let mut seen: HashSet<String> = HashSet::new();
    for m in mounts() {
        let first = seen.insert(m.from.clone());
        let shown = all.iter().any(|d| d.root.as_ref() == Some(&m.at));
        let odd = system(&m.at) || m.at.starts_with("/home") || m.at.starts_with("/tmp") || matches!(m.kind.as_str(), "squashfs" | "fuse.gvfsd-fuse");
        let network = far_kind(&m.kind);
        if first && !shown && !odd && (m.from.starts_with("/dev/") || network) {
            let name = m.at.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            all.push(Drive { id: format!("mount:{}", m.at.display()), name, sign: if network { "server" } else { "hard_drive" }, root: Some(m.at), network, ..Drive::default() });
        }
    }
    for d in &mut all {
        let Some(root) = &d.root else { continue };
        if let Some((_, t)) = s.told.borrow().get(root) {
            (d.total, d.free, d.kind) = (t.total, t.free, t.kind.clone());
        }
        s.ask(root);
    }
    all
}
/// Phones, cameras, music discs and opened archives have addresses too, and are not in the network.
fn near(f: &gio::File) -> bool {
    matches!(f.uri_scheme().as_deref(), Some("file" | "mtp" | "gphoto2" | "afc" | "cdda" | "archive"))
}
pub fn on_change(f: impl Fn() + 'static) {
    STATE.with(|s| s.listeners.borrow_mut().push(Rc::new(f)));
}

fn operation(parent: Option<&gtk::Window>) -> gio::MountOperation {
    gtk::MountOperation::new(parent).upcast()
}
fn why(e: glib::Error) -> String {
    e.message().into()
}
/// The question was answered with "Cancel", or GIO has shown by itself what went wrong: nothing more to say.
fn quiet(e: &glib::Error) -> bool {
    e.matches(gio::IOErrorEnum::FailedHandled) || e.matches(gio::IOErrorEnum::Cancelled)
}
fn volume(id: &str) -> Option<gio::Volume> {
    STATE.with(|s| s.monitor.volumes()).into_iter().find(|v| volume_id(v) == id)
}
fn mounted(id: &str) -> Option<gio::Mount> {
    volume(id).map_or_else(|| STATE.with(|s| s.monitor.mounts()).into_iter().find(|m| mount_id(m) == id), |v| v.get_mount())
}
fn gone() -> String {
    t!("Этого диска больше нет.", "This drive is no longer there.", de: "Dieses Laufwerk ist nicht mehr da.", es: "Esta unidad ya no está.", fr: "Ce lecteur n’est plus là.", pl: "Tego dysku już nie ma.").into()
}

/// Asks for a password by itself where one is needed, in a window above `parent`. Gives back where it is now. The error is
/// empty if somebody has changed their mind.
pub async fn mount(id: &str, parent: Option<&gtk::Window>) -> Result<PathBuf, String> {
    if id == ROOT {
        return Ok(ROOT.into());
    }
    if let Some(p) = mounted(id).and_then(|m| m.root().path()) {
        return Ok(p);
    }
    let v = volume(id).ok_or_else(gone)?;
    match v.mount_future(gio::MountMountFlags::NONE, Some(&operation(parent))).await {
        Err(e) if quiet(&e) => return Err(String::new()),
        Err(e) if !e.matches(gio::IOErrorEnum::AlreadyMounted) => return Err(why(e)),
        _ => {}
    }
    v.get_mount().and_then(|m| m.root().path()).ok_or_else(gone)
}
/// The same for an address such as `smb://nas/photos`.
/// Without the folder that GIO shows such places in there is no path: `Location::Uri` still shows what is there.
pub async fn mount_uri(uri: &str, parent: Option<&gtk::Window>) -> Result<PathBuf, String> {
    let at = gio::File::for_uri(uri);
    match at.mount_enclosing_volume_future(gio::MountMountFlags::NONE, Some(&operation(parent))).await {
        Err(e) if quiet(&e) => return Err(String::new()),
        Err(e) if !e.matches(gio::IOErrorEnum::AlreadyMounted) => return Err(why(e)),
        _ => {}
    }
    at.path().ok_or_else(|| t!("Это место нельзя открыть как папку.", "This place cannot be opened as a folder.", de: "Dieser Ort lässt sich nicht als Ordner öffnen.", es: "Este lugar no se puede abrir como carpeta.", fr: "Cet emplacement ne peut pas s’ouvrir comme un dossier.", pl: "Tego miejsca nie można otworzyć jako folderu.").into())
}
/// Takes it away safely: unmounts, and ejects what can be ejected.
pub async fn eject(id: &str, parent: Option<&gtk::Window>) -> Result<(), String> {
    let (op, flags) = (operation(parent), gio::MountUnmountFlags::NONE);
    let (mount, drive) = (mounted(id), volume(id).and_then(|v| v.drive()));
    let drive = drive.or_else(|| mount.as_ref().and_then(|m| m.drive()));
    let done = match (mount, drive) {
        (_, Some(d)) if d.can_eject() => d.eject_with_operation_future(flags, Some(&op)).await,
        // A hard disk in a case of its own: it stops turning.
        (_, Some(d)) if d.can_stop() => d.stop_future(flags, Some(&op)).await,
        (Some(m), _) if m.can_eject() => m.eject_with_operation_future(flags, Some(&op)).await,
        (Some(m), _) => m.unmount_with_operation_future(flags, Some(&op)).await,
        _ => return Err(gone()),
    };
    match done {
        Err(e) if quiet(&e) => Err(String::new()),
        r => r.map_err(why),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mounts_are_read_with_odd_names() {
        let m = parse_mounts(b"/dev/sda1 /media/user/My\\040stick vfat rw 0 0\nnas:/a /net/a nfs4 rw 0 0\n\nbroken\n");
        assert_eq!(m.len(), 2);
        assert_eq!((m[0].at.as_path(), m[0].kind.as_str()), (Path::new("/media/user/My stick"), "vfat"));
        assert!(far_kind(&m[1].kind) && !far_kind("ext4") && far_kind("fuse.sshfs"));
    }
    #[test]
    fn only_drives_that_are_awake_are_asked() {
        let m = parse_mounts(b"/dev/a1 / ext4 rw 0 0\n/dev/a2 /home ext4 rw 0 0\n/dev/b1 /mnt/data ext4 rw 0 0\nnas:/a /home/user/nas nfs4 rw 0 0\n");
        assert_eq!([0, 1, 2, 3].map(|i| slow(Some(&m[i]), Some(&m[1]))), [false, false, true, true]);
    }
    #[test]
    fn parts_of_the_system_stay_out() {
        for p in ["/boot/efi", "/snap/core24/1", "/var/lib/docker/overlay2"] {
            assert!(system(Path::new(p)), "{p}");
        }
        for p in ["/", "/media/user/stick", "/mnt/data", "/home", "/run/media/user/x", "/snapshots"] {
            assert!(!system(Path::new(p)), "{p}");
        }
        assert!(tops().iter().all(|t| !system(t)));
        assert!(!is_far(Path::new("/")));
    }
    #[test]
    fn sizes() {
        let t = measure(Path::new("/")).unwrap();
        assert!(t.total > 0 && t.free <= t.total && !t.kind.is_empty());
        assert_eq!(measure(Path::new("/no such place")).map(|t| t.total), None);
    }
}
