//! Which programs are using the microphone or the camera right now.
//!
//! The sound server knows about the microphone. A camera is a file, `/dev/video0`, and Linux tells when somebody opens
//! or closes it. Some programs get the picture through PipeWire, which then has the file open for them.
use crate::audio::{Ears, Who};
use crate::Post;
use serde_json::Value;
use std::ffi::CString;
use std::fs::{read_dir, read_link};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct InUse {
    /// App ids or program paths.
    pub microphone: Vec<String>,
    pub camera: Vec<String>,
}

const DEVICES: &str = "/dev";
/// A program that only looks which cameras there are has closed them again by then.
const GLANCE: Duration = Duration::from_millis(300);
/// How often to look where Linux does not tell.
const LOOK: Duration = Duration::from_secs(3);
/// The desktop's own parts, and whatever listens only to show how loud it is.
const HARMLESS: [&str; 5] = ["gnome-shell", "gnome-control-center", "org.gnome.Settings.desktop", "pavucontrol", "org.pulseaudio.pavucontrol.desktop"];

fn harmless(app: &str) -> bool {
    HARMLESS.contains(&app.rsplit('/').next().unwrap_or(app))
}
fn cameras(dev: &str) -> Vec<PathBuf> {
    let number = |p: &Path| p.file_name().and_then(|n| n.to_str()?.strip_prefix("video")).is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    read_dir(dev).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| number(p)).collect()
}
/// Our programs that have one of these files open. Those of other users are none of our business.
fn holders(files: &[PathBuf]) -> Vec<u32> {
    if files.is_empty() {
        return vec![];
    }
    let open = |pid: u32| read_dir(format!("/proc/{pid}/fd")).into_iter().flatten().flatten().any(|f| read_link(f.path()).is_ok_and(|to| files.contains(&to)));
    read_dir("/proc").into_iter().flatten().flatten().filter_map(|e| e.file_name().to_str()?.parse().ok()).filter(|p| open(*p)).collect()
}
/// Who gets the picture of a camera from PipeWire, by the list of everything in it.
fn viewers(all: &Value) -> Vec<Who> {
    let all: Vec<&Value> = all.as_array().into_iter().flatten().collect();
    let of = |id: &Value| all.iter().find(|o| o["id"] == *id).map(|o| &o["info"]["props"]);
    let camera = |id: &Value| of(id).is_some_and(|p| p["media.class"] == "Video/Source" && (p["media.role"] == "Camera" || p["device.api"] == "v4l2" || p["device.api"] == "libcamera"));
    let to = all.iter().filter(|o| o["type"] == "PipeWire:Interface:Link" && camera(&o["info"]["output-node-id"])).map(|o| &o["info"]["input-node-id"]);
    to.filter_map(of)
        .map(|node| {
            // Where the stream says nothing, its program may.
            let client = of(&node["client.id"]).unwrap_or(&Value::Null);
            let either = |k: &str| [node, client].into_iter().map(|p| &p[k]).find(|v| !v.is_null());
            let text = |k: &str| either(k).and_then(|v| v.as_str()).unwrap_or_default().to_string();
            let number = |k: &str| either(k).and_then(|v| v.as_u64().or_else(|| v.as_str()?.parse().ok()));
            Who {
                sandbox: text("pipewire.access.portal.app_id"),
                id: text("application.id"),
                program: text("application.process.binary"),
                icon: text("application.icon_name"),
                pid: number("application.process.id").or_else(|| number("pipewire.sec.pid")).unwrap_or(0) as u32,
            }
        })
        .collect()
}
/// Who has a camera, and whether PipeWire has one open for others.
fn watching() -> (Vec<String>, bool) {
    let mut out = vec![];
    let mut shared = false;
    for pid in holders(&cameras(DEVICES)) {
        match crate::util::process_path(pid) {
            Some(p) if ["pipewire", "wireplumber"].contains(&crate::util::file_stem(&p).as_str()) => shared = true,
            _ => out.push(Who { pid, ..Default::default() }.app()),
        }
    }
    if shared {
        // It waits for ever for a PipeWire that hangs, and does not hear when it is told to end.
        let all = std::process::Command::new("timeout").args(["-s", "KILL", "5", "pw-dump"]).output().ok().and_then(|o| serde_json::from_slice(&o.stdout).ok());
        out.extend(all.iter().flat_map(viewers).map(|w| w.app()));
    }
    (out, shared)
}

/// Tells when a camera is opened or closed, and when one is plugged in. Ends with whoever listens.
fn watch_files(dev: &str, changed: Sender<()>) {
    let watch = |fd: i32, p: &Path, what: u32| {
        if let Ok(p) = CString::new(p.as_os_str().as_bytes()) {
            unsafe { libc::inotify_add_watch(fd, p.as_ptr(), what) };
        }
    };
    let mut fd = -1;
    let mut news = [0u8; 4096];
    loop {
        if fd < 0 {
            fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
            // A new one belongs to nobody for a moment. That it is ours now is a change too.
            watch(fd, Path::new(dev), libc::IN_CREATE | libc::IN_DELETE | libc::IN_ATTRIB);
        }
        // Those that are watched already stay as they are.
        cameras(dev).iter().for_each(|c| watch(fd, c, libc::IN_OPEN | libc::IN_CLOSE));
        if changed.send(()).is_err() {
            break;
        }
        if fd < 0 {
            // Linux lets a user watch only so much at a time, and others have it all. Looking does it until one is free.
            std::thread::sleep(LOOK);
        } else if unsafe { libc::read(fd, news.as_mut_ptr().cast(), news.len()) } <= 0 {
            break;
        }
    }
    if fd >= 0 {
        unsafe { libc::close(fd) };
    }
}

/// Reports now and on every change - sleeps in between.
pub fn watch(post: Post<InUse>) {
    crate::util::thread("privacy", move || {
        let (tx, rx) = channel();
        let heard = tx.clone();
        let mut ears = Ears::new(move || {
            let _ = heard.send(());
        })
        .ok();
        crate::util::thread("cameras", move || watch_files(DEVICES, tx));
        let (mut last, mut shared) = (InUse::default(), false);
        // Whoever joins a camera that PipeWire has open already opens no file.
        while if shared { rx.recv_timeout(LOOK) != Err(RecvTimeoutError::Disconnected) } else { rx.recv().is_ok() } {
            std::thread::sleep(GLANCE);
            while rx.try_recv().is_ok() {}
            let camera;
            (camera, shared) = watching();
            let mut now = InUse { microphone: ears.as_mut().map(|e| e.recording()).unwrap_or_default(), camera };
            for v in [&mut now.microphone, &mut now.camera] {
                v.retain(|p| !harmless(p));
                v.sort();
                v.dedup();
            }
            if now != last {
                last = now.clone();
                post(now);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sees_who_opens_a_camera_and_when() {
        let dir = std::env::temp_dir().join(format!("smooth-cameras-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("video0");
        std::fs::write(&file, "").unwrap();
        std::fs::write(dir.join("video"), "").unwrap();
        let dev = dir.to_str().unwrap().to_string();
        assert_eq!(cameras(&dev), std::slice::from_ref(&file));
        let (tx, rx) = channel();
        let of = dev.clone();
        std::thread::spawn(move || watch_files(&of, tx));
        let soon = || rx.recv_timeout(Duration::from_secs(5)).is_ok();
        assert!(soon(), "the first look");
        // Another program, as ours never opens one.
        let mut other = std::process::Command::new("sleep").arg("30").stdin(std::fs::File::open(&file).unwrap()).spawn().unwrap();
        assert!(soon(), "it was opened");
        assert!(holders(&cameras(&dev)).contains(&other.id()));
        std::thread::sleep(Duration::from_millis(100));
        while rx.try_recv().is_ok() {}
        other.kill().unwrap();
        other.wait().unwrap();
        assert!(soon(), "it was closed");
        assert!(!holders(&cameras(&dev)).contains(&other.id()));
        std::fs::write(dir.join("video1"), "").unwrap();
        assert!(soon(), "one was plugged in");
        std::fs::remove_dir_all(&dir).unwrap();
    }
    #[test]
    fn the_desktop_itself_is_not_worth_an_alert() {
        assert!(harmless("/usr/bin/gnome-shell") && harmless("org.gnome.Settings.desktop"));
        assert!(!harmless("/usr/bin/gnome-shell-extra") && !harmless("org.gnome.Snapshot.desktop"));
    }
    #[test]
    fn a_shared_screen_is_no_camera() {
        let node = |id: u32, props: Value| json!({ "id": id, "type": "PipeWire:Interface:Node", "info": { "props": props } });
        let link = |id: u32, from: u32, to: u32| json!({ "id": id, "type": "PipeWire:Interface:Link", "info": { "output-node-id": from, "input-node-id": to } });
        let all = json!([
            node(1, json!({ "media.class": "Video/Source", "media.role": "Camera", "device.api": "v4l2" })),
            node(2, json!({ "media.class": "Video/Source", "node.name": "gnome-shell" })),
            node(3, json!({ "media.class": "Stream/Input/Video", "client.id": 5 })),
            node(4, json!({ "media.class": "Stream/Input/Video", "client.id": 6 })),
            { "id": 5, "type": "PipeWire:Interface:Client", "info": { "props": { "application.process.binary": "cheese", "pipewire.sec.pid": 77 } } },
            { "id": 6, "type": "PipeWire:Interface:Client", "info": { "props": { "application.process.binary": "obs" } } },
            link(7, 1, 3),
            link(8, 2, 4),
        ]);
        assert_eq!(viewers(&all), [Who { program: "cheese".into(), pid: 77, ..Default::default() }]);
        assert!(viewers(&json!([])).is_empty() && viewers(&Value::Null).is_empty());
    }
}
