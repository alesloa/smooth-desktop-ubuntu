//! One thing in a folder, with what the list shows of it.
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    /// Where it is. In an archive: the archive and the path inside, which is no file on the disk. In the trash: the file there.
    pub path: PathBuf,
    /// As it is shown, also if the name is no valid text.
    pub name: String,
    /// Opens as a folder. Links to folders do.
    pub folder: bool,
    /// Where a link leads.
    pub link: Option<PathBuf>,
    pub broken: bool,
    /// Of a folder: 0 here, see `info::measure`.
    pub size: u64,
    /// Seconds since 1970, 0 if nobody knows.
    pub modified: i64,
    pub created: i64,
    pub accessed: i64,
    pub mode: u32,
    pub uid: u32,
    pub gid: u32,
    pub hidden: bool,
    /// `inode/directory` for folders.
    pub mime: Arc<str>,
    /// In the trash: where it was, and when it went.
    pub origin: Option<PathBuf>,
    pub deleted: i64,
    /// In an archive: the path inside.
    pub inside: Option<String>,
}

impl Entry {
    /// Asks the disk.
    pub fn read(path: &Path) -> std::io::Result<Entry> {
        let own = std::fs::symlink_metadata(path)?;
        let link = own.is_symlink().then(|| std::fs::read_link(path).unwrap_or_default());
        let target = if link.is_some() { std::fs::metadata(path).ok() } else { None };
        let broken = link.is_some() && target.is_none();
        let m = target.unwrap_or(own);
        let name = path.file_name().map_or_else(|| "/".into(), |n| n.to_string_lossy().into_owned());
        let time = |t: std::io::Result<std::time::SystemTime>| t.ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64);
        Ok(Entry {
            folder: m.is_dir(),
            size: if m.is_dir() { 0 } else { m.len() },
            modified: m.mtime(),
            created: time(m.created()),
            accessed: m.atime(),
            mode: m.mode(),
            uid: m.uid(),
            gid: m.gid(),
            hidden: name.starts_with('.') || name.ends_with('~'),
            mime: mime(&name, m.is_dir()),
            path: path.into(),
            name,
            link,
            broken,
            ..Entry::default()
        })
    }
    /// `jpg`, in small letters. Empty for folders and names without one.
    pub fn ending(&self) -> String {
        if self.folder { String::new() } else { Path::new(&self.name).extension().map_or(String::new(), |e| e.to_string_lossy().to_lowercase()) }
    }
}

/// The type of a file by its name alone, which needs no disk.
pub fn mime(name: &str, folder: bool) -> Arc<str> {
    if folder {
        return "inode/directory".into();
    }
    smooth_kit::gio::content_type_guess(Some(name), None::<&[u8]>).0.as_str().into()
}
