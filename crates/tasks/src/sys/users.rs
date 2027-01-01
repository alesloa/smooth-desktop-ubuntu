//! Who is here.
use super::bus::{self, At};
use super::Result;
use smooth_kit::gio::DBusConnection;
use smooth_kit::glib::variant::{ObjectPath, ToVariant};
use std::ffi::{CStr, CString};
use std::path::PathBuf;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Session {
    pub id: String,
    pub uid: u32,
    pub user: String,
    pub real_name: String,
    /// A picture of them.
    pub face: Option<PathBuf>,
    pub active: bool,
    pub remote: bool,
    pub since: i64,
    /// This one.
    pub own: bool,
}

const LOGIN: &str = "org.freedesktop.login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";
const SESSION: &str = "org.freedesktop.login1.Session";
fn manager(bus: &DBusConnection) -> At<'_> {
    At { bus, name: LOGIN, path: "/org/freedesktop/login1" }
}

pub fn all() -> Vec<Session> {
    read().unwrap_or_default()
}
fn read() -> Result<Vec<Session>> {
    let bus = bus::get(false)?;
    let list: Vec<(String, u32, String, String, ObjectPath)> = manager(&bus).ask(MANAGER, "ListSessions", None)?.child_value(0).get().unwrap_or_default();
    let own = own(&bus);
    let mut out = vec![];
    for (id, uid, user, _, path) in list {
        let p = At { bus: &bus, name: LOGIN, path: path.as_str() }.props(SESSION)?;
        // Others belong to the login screen, or to the services that go with a session.
        if !matches!(p.lookup::<String>("Class").ok().flatten().as_deref(), Some("user" | "user-early" | "user-light" | "user-early-light")) {
            continue;
        }
        let of = |k: &str| p.lookup::<bool>(k).ok().flatten().unwrap_or(false);
        out.push(Session {
            own: own.as_deref() == Some(&id),
            real_name: real_name(&user),
            face: face(&bus, uid, &user),
            active: of("Active"),
            remote: of("Remote"),
            since: p.lookup::<u64>("Timestamp").ok().flatten().map_or(0, |t| (t / 1_000_000) as i64),
            id,
            uid,
            user,
        });
    }
    out.sort_by(|a, b| b.own.cmp(&a.own).then_with(|| a.since.cmp(&b.since)));
    Ok(out)
}
/// An app of GNOME runs beside the session, not in it. It belongs to the one on the screen.
fn own(bus: &DBusConnection) -> Option<String> {
    let uid = unsafe { libc::getuid() };
    let path = manager(bus).ask(MANAGER, "GetUser", Some(&(uid,).to_variant())).ok()?.child_value(0).get::<ObjectPath>()?;
    let (id, _) = At { path: path.as_str(), ..manager(bus) }.prop::<(String, ObjectPath)>("org.freedesktop.login1.User", "Display")?;
    Some(id).filter(|i| !i.is_empty()).or_else(|| std::env::var("XDG_SESSION_ID").ok())
}
fn passwd(user: &str) -> Option<(String, PathBuf)> {
    let name = CString::new(user).ok()?;
    let (mut p, mut buf): (libc::passwd, _) = (unsafe { std::mem::zeroed() }, vec![0; 16384]);
    let mut found = std::ptr::null_mut();
    let r = unsafe { libc::getpwnam_r(name.as_ptr(), &mut p, buf.as_mut_ptr(), buf.len(), &mut found) };
    if r != 0 || found.is_null() {
        return None;
    }
    let text = |s: *const libc::c_char| if s.is_null() { String::new() } else { unsafe { CStr::from_ptr(s) }.to_string_lossy().into_owned() };
    Some((text(p.pw_gecos), text(p.pw_dir).into()))
}
fn real_name(user: &str) -> String {
    // Room, phone and the like follow.
    passwd(user).and_then(|p| p.0.split(',').next().map(|n| n.trim().to_string())).filter(|n| !n.is_empty()).unwrap_or_else(|| user.into())
}
fn face(bus: &DBusConnection, uid: u32, user: &str) -> Option<PathBuf> {
    let path = format!("/org/freedesktop/Accounts/User{uid}");
    let set = At { bus, name: "org.freedesktop.Accounts", path: &path }.prop::<String>("org.freedesktop.Accounts.User", "IconFile");
    let own = passwd(user).map(|p| p.1.join(".face"));
    // One that may not be read is no picture.
    [set.map(PathBuf::from), own].into_iter().flatten().find(|f| std::fs::File::open(f).and_then(|f| f.metadata()).is_ok_and(|m| m.is_file() && m.len() > 0))
}

pub fn lock(id: &str) -> Result<()> {
    manager(&bus::get(false)?).act(MANAGER, "LockSession", Some(&(id,).to_variant())).map(|_| ())
}
/// Ends everything they have open. The window asks before.
pub fn sign_out(id: &str) -> Result<()> {
    let system = bus::get(false)?;
    if own(&system).as_deref() == Some(id) {
        // GNOME lets the apps save their work first. 1: it does not ask once more.
        let session = bus::get(true)?;
        let gnome = At { bus: &session, name: "org.gnome.SessionManager", path: "/org/gnome/SessionManager" };
        if gnome.act("org.gnome.SessionManager", "Logout", Some(&(1u32,).to_variant())).is_ok() {
            return Ok(());
        }
    }
    manager(&system).act(MANAGER, "TerminateSession", Some(&(id,).to_variant())).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_come_from_the_list_of_users() {
        assert_eq!(passwd("root").unwrap().1, PathBuf::from("/root"));
        assert_eq!((real_name("root").as_str(), real_name("nobody-here").as_str()), ("root", "nobody-here"));
        assert!(passwd("a\0b").is_none());
    }
    #[test]
    fn the_own_session_is_one_of_them() {
        let all = all();
        assert!(all.iter().filter(|s| s.own).count() <= 1);
        assert!(all.iter().all(|s| !s.id.is_empty() && !s.real_name.is_empty() && s.since > 0), "{all:?}");
    }
}
