//! Hints at processes worth a second look: run from a temporary folder, its file is gone, a name that imitates another one.
//! Hints for somebody who looks, no virus scanner.
use crate::data::Proc;
use crate::sys::packages;
use smooth_kit::{glib, t, tf};
use std::collections::HashMap;
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub struct Reason {
    pub text: String,
    /// 1: a little odd. 3: look at this.
    pub weight: u8,
}

/// `Low`, `Medium`, `High`: how much a reason weighs, in a word.
pub fn word(weight: u8) -> &'static str {
    match weight {
        3 => t!("Высокая", "High", ar: "عالية", ja: "高", pt: "Alta", zh: "高", es: "Alta", de: "Hoch", fr: "Élevée", tr: "Yüksek", tw: "高", uk: "Висока", pl: "Wysoki"),
        2 => t!("Средняя", "Medium", ar: "متوسط", ja: "中", pt: "Média", zh: "中", es: "Media", de: "Mittel", fr: "Moyenne", tr: "Orta", tw: "中", uk: "Середня", pl: "Średni"),
        _ => t!("Низкая", "Low", ar: "منخفضة", ja: "低", pt: "Baixa", zh: "低", es: "Baja", de: "Niedrig", fr: "Faible", tr: "Düşük", tw: "低", uk: "Низька", pl: "Niski"),
    }
}

/// What others like to be taken for. Long enough that a name one letter away is no word of its own.
const SYSTEM: [&str; 30] = [
    "systemd",
    "systemd-journald",
    "systemd-logind",
    "systemd-resolved",
    "systemd-networkd",
    "systemd-timesyncd",
    "systemd-udevd",
    "systemd-oomd",
    "dbus-daemon",
    "dbus-broker",
    "gnome-shell",
    "gnome-session",
    "gnome-keyring-daemon",
    "networkmanager",
    "wpa_supplicant",
    "polkitd",
    "pkexec",
    "sshd",
    "ssh-agent",
    "rsyslogd",
    "cupsd",
    "avahi-daemon",
    "xwayland",
    "pipewire",
    "pipewire-pulse",
    "wireplumber",
    "dockerd",
    "containerd",
    "udisksd",
    "upowerd",
];
/// Threads of the kernel. They have no file and no command line.
const KERNEL: [&str; 20] = [
    "kworker",
    "ksoftirqd",
    "kthreadd",
    "kswapd",
    "kcompactd",
    "khugepaged",
    "khungtaskd",
    "kdevtmpfs",
    "kauditd",
    "kintegrityd",
    "kblockd",
    "ksmd",
    "migration/",
    "rcu_",
    "cpuhp/",
    "idle_inject/",
    "jbd2/",
    "scsi_eh_",
    "watchdogd",
    "oom_reaper",
];

/// What is known about a process.
#[derive(Clone, Copy, Default)]
struct Facts<'a> {
    name: &'a str,
    cmd: &'a str,
    exe: Option<&'a Path>,
    /// The kernel itself, and what it has started.
    kernel: bool,
    /// Its file is gone, and no newer one is in its place.
    gone: bool,
    /// Runs in a box with files of its own, such as a Flatpak.
    boxed: bool,
    /// From a picture of a disk that a program of the user has mounted: an AppImage does that in `/tmp`.
    mounted: bool,
    /// The package it came with. `None`: nobody can say (yet).
    package: Option<Option<&'a str>>,
    home: Option<&'a Path>,
    downloads: Option<&'a Path>,
}

fn assess(f: &Facts) -> Vec<Reason> {
    let mut out = vec![];
    let mut add = |weight: u8, text: String| out.push(Reason { weight, text });
    let first = f.cmd.split(' ').next().unwrap_or_default();
    let of_kernel = |n: &str| KERNEL.iter().any(|k| n.trim_start_matches('[').starts_with(k));
    if !f.kernel && (f.exe.is_some() || !f.cmd.is_empty()) && (of_kernel(f.name) || of_kernel(first)) {
        add(
            3,
            tf!("Имя как у потока ядра, но это обычная программа: {}", "It has the name of a part of the kernel, but it is an ordinary program: {}", de: "Der Name gehört zu einem Teil des Kernels, aber es ist ein gewöhnliches Programm: {}", es: "Tiene el nombre de una parte del kernel, pero es un programa corriente: {}", fr: "Il porte le nom d’une partie du noyau, mais c’est un programme ordinaire : {}", pl: "Ma nazwę części jądra, ale to zwykły program: {}", ja: "カーネルの一部の名前ですが、通常のプログラムです: {}", zh: "名称像内核的一部分，但它是普通程序：{}", f.exe.map_or(f.cmd.into(), |e| short(e, f.home))),
        );
    }
    let Some(exe) = f.exe else { return out };
    if exe.starts_with("/memfd:") || exe.to_string_lossy().starts_with("/memfd:") {
        add(3, t!("Программы нет ни в одном файле: она есть только в памяти", "There is no file of this program: it is only in memory", de: "Dieses Programm hat keine Datei: es ist nur im Arbeitsspeicher", es: "Este programa no tiene archivo: solo está en la memoria", fr: "Ce programme n’a pas de fichier : il n’existe qu’en mémoire", pl: "Ten program nie ma pliku: jest tylko w pamięci", ja: "このプログラムにはファイルがなく、メモリ上にのみ存在します", zh: "此程序没有文件：它只存在于内存中").into());
        return out;
    }
    if f.boxed || f.mounted {
        return out;
    }
    if f.gone {
        add(3, t!("Файла процесса нет на диске — его удалили после запуска (так ведёт себя вредоносный код, а иногда и установщики)", "The process file is gone from disk - it was deleted after launch (malware does this, and sometimes installers)", ar: "اختفى ملف العملية من القرص - حُذف بعد التشغيل (تفعل البرامج الضارة ذلك، وأحيانًا برامج التثبيت)", ja: "プロセスのファイルがディスクから消えています - 起動後に削除されました (マルウェアが行う手口で、インストーラーでも起こることがあります)", pt: "O arquivo do processo sumiu do disco - foi excluído após a execução (malware faz isso, e às vezes instaladores também)", zh: "该进程文件已从磁盘上消失——它在启动后被删除了（恶意软件常这样做，安装程序有时也会）", es: "El archivo del proceso ya no está en el disco: se eliminó después de iniciarse (lo hace el malware y, a veces, los instaladores)", de: "Die Prozessdatei ist nicht mehr auf dem Datenträger - sie wurde nach dem Start gelöscht (Schadsoftware tut das, manchmal auch Installationsprogramme)", fr: "Le fichier du processus a disparu du disque : il a été supprimé après le lancement (c’est le cas de certains logiciels malveillants et parfois des installeurs)", tr: "İşlem dosyası diskten kaybolmuş; açıldıktan sonra silinmiş (zararlı yazılımlar ve bazen kurucular bunu yapar)", tw: "該處理程序檔案已從磁碟消失——它在啟動後遭到刪除（惡意軟體常這樣做，安裝程式有時也會）", uk: "Файла процесу немає на диску — його видалили після запуску (так поводиться шкідливий код, а інколи й інсталятори)", pl: "Pliku procesu nie ma już na dysku – usunięto go po uruchomieniu (tak robi złośliwe oprogramowanie, a czasem instalatory)").into());
    }
    if let Some((weight, what)) = place(exe, f) {
        add(
            weight,
            tf!("Запущен из {what}: {} — постоянные программы обычно стоят в /usr, /opt или ~/.local", "Started from {what}: {} - permanent programs usually live in /usr, /opt or ~/.local", ar: "بدأ من {what}: {} - تعيش البرامج الدائمة عادةً في /usr أو /opt أو ~/.local", ja: "{what}から起動されました: {} - 常駐するプログラムは通常 /usr、/opt または ~/.local にあります", pt: "Iniciado de {what}: {} - programas permanentes costumam ficar em /usr, /opt ou ~/.local", zh: "从{what}启动：{}——常驻程序通常位于 /usr、/opt 或 ~/.local", es: "Iniciado desde {what}: {}; los programas permanentes suelen estar en /usr, /opt o ~/.local", de: "Gestartet aus {what}: {} - dauerhaft installierte Programme liegen meist in /usr, /opt oder ~/.local", fr: "Lancé depuis {what} : {} — les programmes installés se trouvent généralement dans /usr, /opt ou ~/.local", tr: "{what} konumundan başladı: {} - kalıcı programlar genellikle /usr, /opt veya ~/.local altında bulunur", tw: "從{what}啟動：{}——常駐程式通常位於 /usr、/opt 或 ~/.local", uk: "Запущено з {what}: {} — постійні програми зазвичай містяться в /usr, /opt або ~/.local", pl: "Uruchomiono z {what}: {} – stałe programy zwykle znajdują się w /usr, /opt lub ~/.local", short(exe, f.home)),
        );
    }
    if hidden(exe, f) {
        add(
            2,
            tf!("Файл или его папка скрыты: {}", "The file or its folder is hidden: {}", de: "Die Datei oder ihr Ordner ist versteckt: {}", es: "El archivo o su carpeta están ocultos: {}", fr: "Le fichier ou son dossier est masqué : {}", pl: "Plik lub jego folder jest ukryty: {}", ja: "ファイルまたはそのフォルダーが隠されています: {}", zh: "该文件或其文件夹已隐藏：{}", short(exe, f.home)),
        );
    }
    // One that came with a package is what it says it is, and for one that is gone nobody can say.
    if f.package != Some(None) || f.gone {
        return out;
    }
    let file = exe.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    match SYSTEM.iter().find_map(|s| Some((s, like(&file, s)?))) {
        Some((s, Like::Same)) if !of_system(exe) && !exe.starts_with("/usr/local") && !exe.starts_with("/opt") => {
            add(
                3,
                tf!("Имя совпадает с системным процессом «{}», но файл лежит не в папке системы: {}", "The name matches the system process '{}' but the file is not in a system folder: {}", ar: "يطابق الاسم عملية النظام «{}» لكن الملف ليس في مجلد النظام: {}", ja: "名前がシステム プロセス '{}' と一致しますが、ファイルがシステム フォルダーにありません: {}", pt: "O nome coincide com o do processo do sistema '{}', mas o arquivo não está em uma pasta do sistema: {}", zh: "名称与系统进程「{}」相同，但文件不在系统文件夹中：{}", es: "El nombre coincide con el proceso del sistema «{}», pero el archivo no está en una carpeta del sistema: {}", de: "Der Name entspricht dem Systemprozess „{}“, aber die Datei liegt nicht in einem Systemordner: {}", fr: "Le nom correspond au processus système '{}', mais le fichier ne se trouve pas dans un dossier système : {}", tr: "Adı '{}' sistem işlemiyle aynı ama dosya sistem klasöründe değil: {}", tw: "名稱與系統處理程序「{}」相同，但檔案不在系統資料夾中：{}", uk: "Ім'я збігається із системним процесом «{}», але файл лежить не в теці системи: {}", pl: "Nazwa jest taka jak procesu systemowego „{}”, ale plik nie znajduje się w folderze systemu: {}", s, short(exe, f.home)),
            );
        }
        Some((s, Like::Near)) => {
            add(
                3,
                tf!("Имя «{}» легко спутать с «{}»", "The name '{}' is easily taken for '{}'", de: "Der Name „{}“ ist leicht mit „{}“ zu verwechseln", es: "El nombre «{}» se confunde fácilmente con «{}»", fr: "Le nom « {} » se confond facilement avec « {} »", pl: "Nazwę „{}” łatwo pomylić z „{}”", ja: "名前 '{}' は '{}' と間違えやすいです", zh: "名称「{}」容易与「{}」混淆", file, s),
            );
        }
        _ if of_system(exe) => {
            add(
                1,
                tf!("Лежит среди файлов системы, но не входит ни в один пакет: {}", "It lies among the files of the system but came with no package: {}", de: "Liegt zwischen den Dateien des Systems, gehört aber zu keinem Paket: {}", es: "Está entre los archivos del sistema, pero no pertenece a ningún paquete: {}", fr: "Il se trouve parmi les fichiers du système, mais ne vient d’aucun paquet : {}", pl: "Leży wśród plików systemu, ale nie należy do żadnego pakietu: {}", ja: "システムのファイルの中にありますが、どのパッケージにも属していません: {}", zh: "它位于系统文件之中，但不属于任何软件包：{}", short(exe, f.home)),
            );
        }
        _ => {}
    }
    out
}
/// Where only packages put files. `/usr/local` and `/opt` are for everybody else.
fn of_system(exe: &Path) -> bool {
    ["/usr", "/bin", "/sbin", "/lib", "/lib64"].iter().any(|d| exe.starts_with(d)) && !exe.starts_with("/usr/local")
}
/// Folders from which programs do not run for long.
fn place(exe: &Path, f: &Facts) -> Option<(u8, &'static str)> {
    let temporary = || t!("временной папки", "a temporary folder", ar: "مجلد مؤقت", ja: "一時フォルダー", pt: "uma pasta temporária", zh: "临时文件夹", es: "una carpeta temporal", de: "einem temporären Ordner", fr: "un dossier temporaire", tr: "geçici klasör", tw: "暫存資料夾", uk: "тимчасової теки", pl: "folderu tymczasowego");
    if exe.starts_with("/dev") {
        return Some((3, temporary()));
    }
    // `go run` builds there and starts it.
    if ["/tmp", "/var/tmp", "/run"].iter().any(|d| exe.starts_with(d)) && !exe.to_string_lossy().starts_with("/tmp/go-build") {
        return Some((2, temporary()));
    }
    if exe.components().any(|c| c.as_os_str() == "Trash" || c.as_os_str().to_string_lossy().starts_with(".Trash")) {
        return Some((
            2,
            t!("корзины", "the trash", ar: "سلة المهملات", ja: "ごみ箱", pt: "a Lixeira", zh: "回收站", es: "la papelera", de: "dem Papierkorb", fr: "la Corbeille", tr: "Çöp Kutusu", tw: "資源回收筒", uk: "Кошика", pl: "Kosza"),
        ));
    }
    f.downloads.filter(|d| Some(*d) != f.home && exe.starts_with(d)).map(|_| (1, t!("папки «Загрузки»", "the Downloads folder", ar: "مجلد التنزيلات", ja: "ダウンロード フォルダー", pt: "a pasta Downloads", zh: "下载文件夹", es: "la carpeta Descargas", de: "dem Ordner „Downloads“", fr: "le dossier Téléchargements", tr: "İndirilenler klasörü", tw: "下載資料夾", uk: "теки «Завантаження»", pl: "folderu Pobrane")))
}
/// Names that are made not to be seen. In a home folder `~/.local` and `~/.cargo` are where programs live, so only what is
/// odd even there counts.
fn hidden(exe: &Path, f: &Facts) -> bool {
    let name = |c: std::path::Component| c.as_os_str().to_string_lossy().into_owned();
    if exe.components().skip(1).map(name).any(|n| n.trim_matches(['.', ' ']).is_empty()) {
        return true;
    }
    if exe.file_name().is_some_and(|n| n.as_bytes().starts_with(b".")) {
        return true;
    }
    let system = ["/usr", "/etc", "/var", "/opt", "/lib", "/boot", "/srv", "/run", "/tmp", "/dev"].iter().any(|d| exe.starts_with(d));
    system && !matches!(f.package, Some(Some(_))) && exe.components().map(name).any(|n| n.starts_with('.'))
}
#[derive(PartialEq, Debug)]
enum Like {
    Same,
    /// A letter or two away, or the same at a glance.
    Near,
}
fn like(name: &str, system: &str) -> Option<Like> {
    if name == system {
        return Some(Like::Same);
    }
    let glance = |s: &str| s.replace("rn", "m").replace("vv", "w").replace(['1', '|'], "l").replace('0', "o").replace('_', "-");
    if glance(name) == glance(system) {
        return Some(Like::Near);
    }
    // `systemd-foo` and `pipewire2` are others that say what they belong to. Short names are close to each other by chance.
    // Without the `d` for a service, and with another letter there, it is mostly a word: `system`, `containers`, `docker`.
    if system.len() < 7 || name.starts_with(system.strip_suffix('d').unwrap_or(system)) {
        return None;
    }
    (away(name, system) <= if system.len() >= 12 { 2 } else { 1 }).then_some(Like::Near)
}
/// How many letters have to be put in, taken out, changed or swapped.
fn away(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len().abs_diff(b.len()) > 2 {
        return usize::MAX;
    }
    // The first row and column: all letters put in, or all taken out.
    let mut d: Vec<Vec<usize>> = (0..=a.len()).map(|i| (0..=b.len()).map(|j| i + j).collect()).collect();
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let same = (a[i - 1] != b[j - 1]) as usize;
            d[i][j] = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + same);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d[i][j] = d[i][j].min(d[i - 2][j - 2] + 1);
            }
        }
    }
    d[a.len()][b.len()]
}
fn short(p: &Path, home: Option<&Path>) -> String {
    let s = home.and_then(|h| p.strip_prefix(h).ok()).map_or_else(|| p.display().to_string(), |r| format!("~/{}", r.display()));
    let n = s.chars().count();
    if n <= 70 {
        s
    } else {
        format!("…{}", s.chars().skip(n - 68).collect::<String>())
    }
}

/// An answer that is kept, and what it was the answer to.
struct Kept {
    started: i64,
    name: String,
    exe: Option<PathBuf>,
    at: Instant,
    /// The packages were known.
    sure: bool,
    /// Since when its file is missing: while a program is replaced there is none for a moment.
    missing: Option<Instant>,
    reasons: Vec<Reason>,
}
const AGAIN: Duration = Duration::from_secs(30);
const MISSING: Duration = Duration::from_secs(5);

/// Cheap enough for each reading: what has to be read from a disk is kept.
pub fn reasons(p: &Proc) -> Vec<Reason> {
    static KEPT: Mutex<Option<HashMap<u32, Kept>>> = Mutex::new(None);
    if p.pid == std::process::id() || p.pid <= 2 || p.ppid == 2 {
        return vec![];
    }
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    let kept = kept.get_or_insert_default();
    let packages = packages::soon();
    let old = kept.get(&p.pid).filter(|k| k.started == p.started && k.name == p.name && k.exe == p.exe);
    let due = |k: &Kept| k.at.elapsed() > if k.missing.is_some() && k.reasons.is_empty() { MISSING } else { AGAIN };
    if let Some(k) = old.filter(|k| !due(k) && (k.sure || packages.is_none())) {
        return k.reasons.clone();
    }
    let missing = missing(p).then(|| old.and_then(|k| k.missing).unwrap_or_else(Instant::now));
    let reasons = look(p, missing.is_some_and(|m| m.elapsed() >= MISSING), packages.as_deref());
    // Those of processes that ended long ago.
    if kept.len() > 2048 {
        kept.retain(|_, k| k.at.elapsed() < AGAIN * 4);
    }
    kept.insert(p.pid, Kept { started: p.started, name: p.name.clone(), exe: p.exe.clone(), at: Instant::now(), sure: packages.is_some(), missing, reasons: reasons.clone() });
    reasons
}
/// What the kernel adds to the name of a file that has been deleted.
const DELETED: &str = " (deleted)";
fn path(p: &Proc) -> Option<PathBuf> {
    let exe = p.exe.as_ref()?;
    Some(exe.to_str().and_then(|e| e.strip_suffix(DELETED)).map_or_else(|| exe.clone(), PathBuf::from))
}
/// Its file is gone, and there is none in its place, as after an update.
fn missing(p: &Proc) -> bool {
    let (Some(path), Ok(now)) = (path(p), std::fs::read_link(format!("/proc/{}/exe", p.pid))) else { return false };
    if !now.to_string_lossy().ends_with(DELETED) {
        return false;
    }
    // As the process sees it: it can have a disk of its own.
    let seen = Path::new("/proc").join(p.pid.to_string()).join("root").join(path.strip_prefix("/").unwrap_or(&path));
    let none = |f: &Path| matches!(std::fs::symlink_metadata(f), Err(e) if e.kind() == std::io::ErrorKind::NotFound);
    none(&seen) && none(&path) && !updated(&path, p.started)
}
/// Updates leave the old program running and take its file away: the next one has another name.
fn updated(path: &Path, started: i64) -> bool {
    if of_system(path) || path.starts_with("/opt") || path.starts_with("/snap") {
        // Only an administrator can have done it, mostly with a package. Packages write down when they came.
        let since = std::fs::metadata("/var/lib/dpkg/status").and_then(|m| m.modified()).ok().and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok());
        return path.starts_with("/snap") || since.is_some_and(|s| s.as_secs() as i64 >= started);
    }
    // `~/.local/share/app/versions/1.2.3`, with `1.2.4` beside it.
    let version = |n: &str| {
        let n = n.trim_start_matches(|c: char| !c.is_ascii_digit());
        n.split(['.', '-', '_']).filter(|p| p.starts_with(|c: char| c.is_ascii_digit())).count() >= 2
    };
    path.ancestors().any(|a| {
        let named = a.file_name().is_some_and(|n| version(&n.to_string_lossy()));
        named && !a.exists() && a.parent().is_some_and(|d| std::fs::read_dir(d).into_iter().flatten().flatten().any(|e| version(&e.file_name().to_string_lossy())))
    })
}
fn look(p: &Proc, gone: bool, packages: Option<&packages::Packages>) -> Vec<Reason> {
    let exe = path(p);
    // Others bring their programs along in a place of their own.
    let others = |e: &Path| ["/nix/store", "/gnu/store", "/home/linuxbrew", "/snap", "/app"].iter().any(|d| e.starts_with(d));
    assess(&Facts {
        name: &p.name,
        cmd: &p.cmd,
        exe: exe.as_deref(),
        kernel: false,
        gone,
        boxed: p.boxed.is_some() || exe.as_deref().is_some_and(others) || !same_disks(p.pid),
        mounted: mounted(p.pid),
        package: packages.filter(|k| k.any()).and_then(|k| Some(k.owner(exe.as_deref()?))),
        home: Some(&glib::home_dir()),
        downloads: glib::user_special_dir(glib::UserDirectory::Downloads).as_deref(),
    })
}
/// Whether it sees the same folders as we do. A browser shuts parts of itself in, and there `/usr` can be another one.
fn same_disks(pid: u32) -> bool {
    let of = |p: &str| std::fs::read_link(format!("/proc/{p}/ns/mnt")).ok();
    of(&pid.to_string()).is_none_or(|n| Some(n) == of("self"))
}
fn mounted(pid: u32) -> bool {
    const FUSE: i64 = 0x6573_5546;
    let file = CString::new(format!("/proc/{pid}/exe")).expect("no zero in it");
    let mut s: libc::statfs = unsafe { std::mem::zeroed() };
    unsafe { libc::statfs(file.as_ptr(), &mut s) == 0 && s.f_type as i64 == FUSE }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts<'a>(name: &'a str, exe: &'a str, package: Option<&'a str>) -> Facts<'a> {
        Facts { name, cmd: exe, exe: Some(Path::new(exe)), package: Some(package), home: Some(Path::new("/home/user")), downloads: Some(Path::new("/home/user/Downloads")), ..Default::default() }
    }
    fn weight(f: Facts) -> u8 {
        assess(&f).iter().map(|r| r.weight).max().unwrap_or(0)
    }

    #[test]
    fn ordinary_programs_are_not_listed() {
        for (exe, package) in [
            ("/usr/lib/firefox/firefox", Some("firefox")),
            ("/usr/lib/systemd/systemd", Some("systemd")),
            ("/opt/google/chrome/chrome", Some("google-chrome-stable")),
            ("/usr/local/bin/tool", None),
            ("/opt/app/app", None),
            ("/home/user/.local/bin/tool", None),
            ("/home/user/.cargo/bin/cargo", None),
            ("/home/user/code/app/node_modules/.pnpm/esbuild@1/bin/esbuild", None),
            ("/home/user/code/app/.venv/bin/python3.14", None),
            ("/home/user/code/target/debug/pipewire-helper", None),
            ("/tmp/go-build123/b001/exe/main", None),
        ] {
            let name = exe.rsplit('/').next().unwrap();
            assert_eq!(assess(&facts(name, exe, package)), [], "{exe}");
        }
        // Before the packages are read nobody knows that it has none.
        assert_eq!(weight(Facts { package: None, ..facts("x", "/usr/bin/x", None) }), 0);
        // In a box and from a picture of a disk, folders mean something else.
        assert_eq!(weight(Facts { boxed: true, ..facts("sshd", "/tmp/sshd", None) }), 0);
        assert_eq!(weight(Facts { mounted: true, ..facts("app", "/tmp/.mount_App1/app", None) }), 0);
    }
    #[test]
    fn folders_from_which_nothing_should_run() {
        assert_eq!(weight(facts("x", "/tmp/x", None)), 2);
        assert_eq!(weight(facts("x", "/dev/shm/x", None)), 3);
        assert_eq!(weight(facts("x", "/home/user/Downloads/x", None)), 1);
        assert_eq!(weight(facts("x", "/home/user/.local/share/Trash/files/x", None)), 2);
        assert_eq!(weight(facts(".x", "/home/user/.cache/.x", None)), 2);
        assert_eq!(weight(facts("x", "/var/lib/.cache/x", None)), 2);
        assert_eq!(weight(facts("x", "/home/user/.../x", None)), 2);
        assert_eq!(weight(facts("x", "/usr/bin/x", None)), 1);
        assert_eq!(assess(&facts("x", "/tmp/x", None))[0].text, "Started from a temporary folder: /tmp/x - permanent programs usually live in /usr, /opt or ~/.local");
        // Nobody has set one.
        assert_eq!(weight(Facts { downloads: Some(Path::new("/home/user")), ..facts("x", "/home/user/bin/x", None) }), 0);
    }
    #[test]
    fn a_file_that_is_gone_and_one_that_never_was() {
        assert_eq!(weight(Facts { gone: true, ..facts("x", "/home/user/x", None) }), 3);
        assert_eq!(weight(facts("x", "/memfd:x", None)), 3);
        assert_eq!(assess(&Facts { gone: true, ..facts("x", "/tmp/x", None) }).len(), 2);
    }
    #[test]
    fn names_that_imitate_others() {
        for name in ["systemd", "systernd", "sytsemd", "systemd-journa1d", "dbus-deamon", "gnome-shel", "networkmanger", "pipewlre", "sshd"] {
            assert_eq!(weight(facts(name, &format!("/home/user/{name}"), None)), 3, "{name}");
        }
        for name in ["system", "systems", "containers", "systemctl", "pipewire-jack", "dbus-monitor", "ssh", "sshfs", "docker", "gnome-calls", "cupsctl", "steam"] {
            assert_eq!(weight(facts(name, &format!("/home/user/{name}"), None)), 0, "{name}");
        }
        // With a package, or where an administrator puts their own, a name is only a name.
        assert_eq!(weight(facts("sshd", "/usr/sbin/sshd", Some("openssh-server"))), 0);
        assert_eq!(weight(facts("sshd", "/usr/local/sbin/sshd", None)), 0);
        assert_eq!((away("abcd", "abdc"), away("abc", "abcd"), away("abc", "xyz")), (1, 1, 3));
    }
    #[test]
    fn a_program_that_calls_itself_part_of_the_kernel() {
        assert_eq!(weight(facts("kworker/0:1", "/home/user/a", None)), 3);
        assert_eq!(weight(Facts { cmd: "[kworker/u8:2]", ..facts("a", "/home/user/a", None) }), 3);
        // Of another user: the file cannot be seen, but a command line is enough.
        assert_eq!(weight(Facts { name: "kswapd0", cmd: "kswapd0", ..Default::default() }), 3);
        assert_eq!(weight(Facts { name: "kswapd0", ..Default::default() }), 0);
        assert_eq!(weight(Facts { name: "kwin_wayland", cmd: "kwin_wayland", ..Default::default() }), 0);
    }
    #[test]
    fn a_deleted_program_is_noticed_and_an_update_is_not() {
        let dir = std::env::temp_dir().join(format!("sdu-suspect-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("1.2.3")).unwrap();
        let start = |f: &Path| {
            // By its own name: it can be one program for many commands.
            std::fs::copy("/bin/sleep", f).unwrap();
            // Another test that forks at this moment can have the new file open for a blink.
            let child = (0..50).find_map(|_| {
                std::thread::sleep(Duration::from_millis(10));
                std::process::Command::new(f).arg("60").spawn().ok()
            });
            let child = child.unwrap();
            std::thread::sleep(Duration::from_millis(50));
            let p = Proc { pid: child.id(), exe: Some(f.into()), started: i64::MAX, ..Default::default() };
            (child, p)
        };
        let (mut a, p) = start(&dir.join("sleep"));
        assert!(!missing(&p));
        std::fs::remove_file(dir.join("sleep")).unwrap();
        assert!(missing(&p));
        std::fs::write(dir.join("sleep"), "newer").unwrap();
        assert!(!missing(&p), "there is a newer one");
        let (mut b, p) = start(&dir.join("1.2.3/sleep"));
        std::fs::remove_dir_all(dir.join("1.2.3")).unwrap();
        assert!(missing(&p));
        std::fs::create_dir(dir.join("1.2.4")).unwrap();
        assert!(!missing(&p), "the next version is there");
        for c in [&mut a, &mut b] {
            c.kill().unwrap();
            c.wait().unwrap();
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
