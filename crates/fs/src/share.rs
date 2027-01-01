//! Files handed to another program: Telegram, LocalSend, a mail, Bluetooth, and what the user has written down. Main thread,
//! except for `own`.
use crate::{open, Entry};
use smooth_kit::gio::{self, prelude::*};
use smooth_kit::{glib, store, t};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Somebody the files can be given to.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub name: String,
    pub sign: &'static str,
    /// Written down by the user.
    pub own: bool,
    command: Vec<OsString>,
    dir: PathBuf,
}
impl Target {
    pub fn send(&self) -> Result<(), String> {
        let (program, args) = self.command.split_first().ok_or("")?;
        open::spawn(Command::new(program).args(args).current_dir(&self.dir)).map_err(|e| format!("{}: {e}", self.name))
    }
}

/// A line of `share.txt`: `target = Name | program | arguments | jpg, png`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Own {
    name: String,
    program: String,
    args: String,
    /// Only for files that end like this. Empty is for all.
    endings: Vec<String>,
}
const FILE: &str = "share.txt";
const FIRST: &str = "\
# target = Name | program | arguments | jpg, png
# Arguments: {path} {paths} {dir} {name} {stem} {ext}
# The endings at the end are optional: with them the program is offered only for such files.
#
# target = Picture to PDF | img2pdf | {paths} -o {dir}/{stem}.pdf | jpg, png
";

/// What the user has written down. Reads the disk.
pub fn own() -> Vec<Own> {
    std::fs::read_to_string(store::dir().join(FILE)).map(|t| parse(&t)).unwrap_or_default()
}
/// The file for it, which is there from now on. Reads the disk.
pub fn file() -> std::io::Result<PathBuf> {
    let f = store::dir().join(FILE);
    if !f.exists() {
        std::fs::create_dir_all(store::dir())?;
        std::fs::write(&f, FIRST)?;
    }
    Ok(f)
}
fn parse(text: &str) -> Vec<Own> {
    let line = |l: &str| {
        let (key, value) = l.trim_start_matches('\u{feff}').split_once('=')?;
        let parts: Vec<&str> = value.split('|').map(str::trim).collect();
        let (name, program) = (parts.first()?, parts.get(1)?.trim_matches('"'));
        if !key.trim().eq_ignore_ascii_case("target") || name.is_empty() || program.is_empty() {
            return None;
        }
        let endings = parts.get(3).unwrap_or(&"").split([',', ';', ' ']).map(|e| e.trim().trim_start_matches('.').to_lowercase()).filter(|e| !e.is_empty()).collect();
        let args = parts.get(2).filter(|a| !a.is_empty()).unwrap_or(&"{paths}").to_string();
        Some(Own { name: name.to_string(), program: program.into(), args, endings })
    };
    text.lines().filter(|l| !l.trim_start().starts_with(['#', ';'])).filter_map(line).collect()
}
impl Own {
    fn fits(&self, files: &[&Path]) -> bool {
        let ends = |p: &&Path| p.extension().is_some_and(|e| self.endings.contains(&e.to_string_lossy().to_lowercase()));
        self.endings.is_empty() || files.iter().all(ends)
    }
    /// Each word for itself and without a shell, so that no name can become a command.
    fn command(&self, files: &[&Path]) -> Vec<OsString> {
        let words = glib::shell_parse_argv(&self.args).unwrap_or_else(|_| self.args.split_whitespace().map(Into::into).collect());
        let program = match self.program.strip_prefix("~/") {
            Some(p) => glib::home_dir().join(p).into(),
            None => self.program.clone().into(),
        };
        let mut all = vec![program];
        for w in words {
            let w = w.to_string_lossy();
            // A word with all files is there once for each of them: `--file={paths}`.
            let times = if w.contains("{paths}") { files } else { files.get(..1).unwrap_or_default() };
            all.extend(times.iter().map(|f| fill(&w, f)).map(|got| match got.as_encoded_bytes().first() {
                // A file called `-rf` must not become an option. The program starts in its folder.
                Some(b'-') if !w.starts_with('-') => [OsString::from("./"), got].into_iter().collect(),
                _ => got,
            }));
        }
        all
    }
}
/// What was put in is not looked at again: a file can be called `{dir}`.
fn fill(word: &str, file: &Path) -> OsString {
    let (mut out, mut rest) = (OsString::new(), word);
    let none = || std::ffi::OsStr::new("");
    while let Some(at) = rest.find('{') {
        out.push(&rest[..at]);
        rest = &rest[at..];
        let parts = [
            ("{paths}", file.as_os_str()),
            ("{path}", file.as_os_str()),
            ("{dir}", file.parent().map_or(none(), Path::as_os_str)),
            ("{name}", file.file_name().unwrap_or(none())),
            ("{stem}", file.file_stem().unwrap_or(none())),
            ("{ext}", file.extension().unwrap_or(none())),
        ];
        match parts.iter().find(|(p, _)| rest.starts_with(p)) {
            Some((p, with)) => {
                out.push(with);
                rest = &rest[p.len()..];
            }
            None => {
                out.push("{");
                rest = &rest[1..];
            }
        }
    }
    out.push(rest);
    out
}

const TELEGRAM: [&str; 4] = ["org.telegram.desktop.desktop", "telegram-desktop_telegram-desktop.desktop", "telegram-desktop.desktop", "telegramdesktop.desktop"];
const LOCALSEND: [&str; 4] = ["org.localsend.localsend_app.desktop", "localsend_app.desktop", "localsend.desktop", "localsend_localsend.desktop"];

/// Whom these files can be given to: what is installed, and then what the user has written down.
pub fn targets(files: &[Entry], own: &[Own]) -> Vec<Target> {
    // What lies in an archive or on a server has no path another program could use.
    if files.is_empty() || files.iter().any(|e| !e.path.is_absolute() || e.inside.is_some() || e.broken) {
        return vec![];
    }
    let paths: Vec<&Path> = files.iter().map(|e| e.path.as_path()).collect();
    let dir = paths[0].parent().unwrap_or(Path::new("/")).to_path_buf();
    let target = |name: &str, sign, command| Target { name: name.into(), sign, own: false, command, dir: dir.clone() };
    let only_files = files.iter().all(|e| !e.folder);
    let all = gio::AppInfo::all();
    let app = |ids: &[&str]| all.iter().find(|a| a.id().is_some_and(|i| ids.contains(&i.as_str()))).and_then(|a| a.commandline());
    let mut out = vec![];
    if let Some(line) = app(&TELEGRAM).filter(|_| only_files) {
        out.push(target("Telegram", "send", started(&line.to_string_lossy(), Some("-sendpath"), &paths)));
    }
    if let Some(line) = app(&LOCALSEND) {
        out.push(target("LocalSend", "wifi_1", started(&line.to_string_lossy(), None, &paths)));
    }
    if let Some(p) = glib::find_program_in_path("xdg-email").filter(|_| only_files) {
        let each = paths.iter().flat_map(|p| [OsString::from("--attach"), p.into()]);
        let name = t!("Письмо", "E-mail", de: "E-Mail", es: "Correo", fr: "E-mail", pt: "E-mail", it: "E-mail", uk: "Лист", pl: "E-mail", ja: "メール", zh: "电子邮件", tw: "電子郵件", ko: "이메일", tr: "E-posta", ar: "بريد إلكتروني");
        out.push(target(name, "mail", [p.into()].into_iter().chain(each).collect()));
    }
    // Without a radio there is nobody to send to.
    let radio = || std::fs::read_dir("/sys/class/bluetooth").is_ok_and(|mut d| d.next().is_some());
    if let Some(p) = glib::find_program_in_path("bluetooth-sendto").filter(|_| only_files && radio()) {
        out.push(target("Bluetooth", "bluetooth", [p.into()].into_iter().chain(paths.iter().map(Into::into)).collect()));
    }
    out.extend(own.iter().filter(|o| o.fits(&paths)).map(|o| Target { name: o.name.clone(), sign: "open", own: true, command: o.command(&paths), dir: dir.clone() }));
    out
}
/// The line that starts an app, with an option and the files in the place of its own ones. Flatpak lets the app see only
/// files that stand between `@@`.
fn started(line: &str, option: Option<&str>, files: &[&Path]) -> Vec<OsString> {
    let words = glib::shell_parse_argv(line).unwrap_or_default();
    let boxed = words.iter().any(|w| w.to_string_lossy().ends_with("flatpak"));
    let own = |w: &OsString| {
        let w = w.to_string_lossy();
        w == "--" || w.starts_with("@@") || (w.starts_with('%') && w.len() == 2)
    };
    let mut all: Vec<OsString> = words.into_iter().filter(|w| !own(w)).collect();
    if boxed && !all.iter().any(|w| w == "--file-forwarding") {
        let run = all.iter().position(|w| w == "run").map_or(all.len(), |i| i + 1);
        all.insert(run, "--file-forwarding".into());
    }
    all.extend(option.map(Into::into));
    let mark = || boxed.then(|| OsString::from("@@"));
    all.extend(mark());
    all.extend(files.iter().map(Into::into));
    all.extend(mark());
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(p: &str) -> Entry {
        Entry { path: p.into(), name: p.rsplit('/').next().unwrap_or(p).into(), ..Entry::default() }
    }
    fn texts(all: &[OsString]) -> Vec<&str> {
        all.iter().filter_map(|w| w.to_str()).collect()
    }
    #[test]
    fn own_targets_are_read_and_only_offered_for_their_files() {
        let all = parse("# target = no | no\ntarget = To the web | upload | --file {paths}\nTARGET = Smaller | ~/bin/opt | {path} | png, .JPG\ntarget = | x\nother = a | b\ntarget = Plain | p\n");
        assert_eq!(all.iter().map(|o| &*o.name).collect::<Vec<_>>(), ["To the web", "Smaller", "Plain"]);
        assert_eq!((&*all[1].endings, &*all[2].args), (&["png".to_string(), "jpg".into()][..], "{paths}"));
        let own = |files: &[Entry]| targets(files, &all).into_iter().filter(|t| t.own).map(|t| t.name).collect::<Vec<_>>();
        assert_eq!(own(&[file("/a/b.JPG")]), ["To the web", "Smaller", "Plain"]);
        assert_eq!(own(&[file("/a/b.jpg"), file("/a/c.pdf")]), ["To the web", "Plain"]);
        assert!(parse(FIRST).is_empty(), "the first text only explains");
        assert!(targets(&[Entry { inside: Some("b".into()), ..file("/a/b.zip/b") }], &all).is_empty(), "it has to be taken out first");
        assert!(targets(&[file("smb://nas/b")], &all).is_empty());
    }
    #[test]
    fn names_stay_one_word_and_are_put_in_once() {
        let own = |args: &str| Own { name: "x".into(), program: "p".into(), args: args.into(), endings: vec![] };
        let files = [Path::new("/my docs/hello world.pdf"), Path::new("/my docs/$(b).txt")];
        assert_eq!(texts(&own("--send {paths} --to 'a b'").command(&files)), ["p", "--send", "/my docs/hello world.pdf", "/my docs/$(b).txt", "--to", "a b"]);
        assert_eq!(texts(&own("--file={paths} {dir}/{stem}.{ext} {x}").command(&files)), ["p", "--file=/my docs/hello world.pdf", "--file=/my docs/$(b).txt", "/my docs/hello world.pdf", "{x}"]);
        assert_eq!(texts(&own("{path} {name}").command(&[Path::new("/{dir}/{name}")])), ["p", "/{dir}/{name}", "{name}"]);
        assert_eq!(texts(&own("-o {stem}.pdf -{name} {name}").command(&[Path::new("/a/-rf.txt")])), ["p", "-o", "./-rf.pdf", "--rf.txt", "./-rf.txt"], "no option");
    }
    #[test]
    fn each_kind_of_package_gets_the_files() {
        let f = [Path::new("/a/b c")];
        assert_eq!(texts(&started("env X=1 /snap/bin/telegram-desktop -- %u", Some("-sendpath"), &f)), ["env", "X=1", "/snap/bin/telegram-desktop", "-sendpath", "/a/b c"]);
        let line = "/usr/bin/flatpak run --branch=stable --command=app --file-forwarding org.x.App -- @@u %u @@";
        assert_eq!(texts(&started(line, Some("-sendpath"), &f))[1..], ["run", "--branch=stable", "--command=app", "--file-forwarding", "org.x.App", "-sendpath", "@@", "/a/b c", "@@"]);
        assert_eq!(texts(&started("flatpak run org.x.App", None, &f)), ["flatpak", "run", "--file-forwarding", "org.x.App", "@@", "/a/b c", "@@"]);
    }
    #[test]
    fn a_target_starts_in_the_folder_of_the_file() {
        let d = crate::entry::scratch("share");
        let own = parse("target = Mark | touch | {stem}.sent");
        let t = targets(&[file(&d.join("a b.txt").to_string_lossy())], &own).into_iter().find(|t| t.own).unwrap();
        t.send().unwrap();
        let now = std::time::Instant::now();
        while !d.join("a b.sent").exists() && now.elapsed().as_secs() < 3 {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(d.join("a b.sent").exists());
        std::fs::remove_dir_all(d).unwrap();
    }
}
