//! The line between Smooth and its extension inside GNOME Shell.
//!
//! GNOME gives other programs neither the windows, nor the keys, nor a place above everything else. The
//! extension has all of that. It listens on a socket; this is our end of it. See `docs/PROTOCOL.md`.
//!
//! Without a connection every call fails at once and nothing blocks, so whatever does not need the
//! extension (tests, `--render`) works without it.
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::Duration;

const LATE: &str = "no answer to ";
/// Whatever went wrong, in words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error(pub String);
pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn new(text: impl Into<String>) -> Error {
        Error(text.into())
    }
    /// There was no answer in time. The question has arrived, so what was asked for may still happen.
    pub fn late(&self) -> bool {
        self.0.starts_with(LATE)
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Error {
        Error(e.to_string())
    }
}
impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Error {
        Error(e.to_string())
    }
}

/// A frame is its length (of what follows it), its kind, and the body. Numbers are little-endian.
const TEXT: u8 = 0;
const PIXELS: u8 = 1;
/// More than any screen has; a length above it means that the line is broken.
const MOST: usize = 512 << 20;
/// How long an answer may take. The extension answers from memory, so a longer wait means that it hangs.
const PATIENCE: Duration = Duration::from_secs(2);

type Handler = Arc<dyn Fn(&str, &Value) + Send + Sync>;

struct Line {
    out: Mutex<UnixStream>,
    waiting: Mutex<HashMap<u64, SyncSender<Result<Value>>>>,
    next: AtomicU64,
    open: AtomicBool,
}

static LINE: RwLock<Option<Arc<Line>>> = RwLock::new(None);

/// The line, as long as it is open.
fn line() -> Option<Arc<Line>> {
    LINE.read().unwrap().clone().filter(|l| l.open.load(SeqCst))
}

fn handlers() -> &'static RwLock<Vec<(String, Handler)>> {
    static ALL: OnceLock<RwLock<Vec<(String, Handler)>>> = OnceLock::new();
    ALL.get_or_init(Default::default)
}

/// Where the extension listens: `SMOOTH_SOCKET`, or `smooth/host.sock` in the runtime folder.
pub fn socket() -> PathBuf {
    place(|k| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from))
}
/// Without a runtime folder GLib, and so the extension, takes the one for caches. It is never one that others can write
/// to: whoever sits on the socket sees what is copied and can press every button.
fn place(get: impl Fn(&str) -> Option<PathBuf>) -> PathBuf {
    let home = || get("HOME").unwrap_or_else(|| "/".into()).join(".cache");
    get("SMOOTH_SOCKET").unwrap_or_else(|| get("XDG_RUNTIME_DIR").or_else(|| get("XDG_CACHE_HOME")).unwrap_or_else(home).join("smooth/host.sock"))
}

/// Connect, unless we are already. `who` goes along with the greeting: `{"home": …, "trial": …}`.
/// Returns what the extension says about itself.
pub fn connect(who: Value) -> Result<Value> {
    if !connected() {
        let s = UnixStream::connect(socket()).map_err(|e| Error(format!("the GNOME extension of Smooth does not answer ({e})")))?;
        let input = s.try_clone()?;
        let line = Arc::new(Line { out: Mutex::new(s), waiting: Default::default(), next: AtomicU64::new(1), open: AtomicBool::new(true) });
        *LINE.write().unwrap() = Some(line.clone());
        std::thread::Builder::new().name("bridge".into()).spawn(move || listen(input, &line))?;
    }
    call("hello", who)
}
pub fn connected() -> bool {
    line().is_some()
}

/// Hear about events whose name is `prefix` or begins with `prefix.`; an empty one hears all. Runs on the thread
/// of the bridge: write down what happened and return. A `call` from there would wait for itself.
/// The end of the line is the event `bridge.closed`.
pub fn on(prefix: &str, f: impl Fn(&str, &Value) + Send + Sync + 'static) {
    handlers().write().unwrap().push((prefix.to_string(), Arc::new(f)));
}

/// Ask and wait for the answer.
pub fn call(method: &str, params: Value) -> Result<Value> {
    let line = line().ok_or_else(|| Error::new("not connected to the GNOME extension"))?;
    let id = line.next.fetch_add(1, SeqCst);
    let (tx, rx) = sync_channel(1);
    line.waiting.lock().unwrap().insert(id, tx);
    if let Err(e) = send(&line, TEXT, &[&serde_json::to_vec(&json!({ "id": id, "m": method, "p": params }))?]) {
        line.waiting.lock().unwrap().remove(&id);
        return Err(e);
    }
    let r = rx.recv_timeout(PATIENCE);
    line.waiting.lock().unwrap().remove(&id);
    r.unwrap_or_else(|_| Err(Error(format!("{LATE}{method}"))))
}
/// Tell without waiting. What goes wrong there is in the log of GNOME Shell.
pub fn tell(method: &str, params: Value) {
    let Some(line) = line() else { return };
    if let Ok(b) = serde_json::to_vec(&json!({ "m": method, "p": params })) {
        let _ = send(&line, TEXT, &[&b]);
    }
}
/// Hand over the pixels of a surface: premultiplied BGRA without gaps between the lines.
pub fn pixels(surface: u32, w: u32, h: u32, bgra: &[u8]) {
    debug_assert_eq!(bgra.len(), w as usize * h as usize * 4);
    let Some(line) = line() else { return };
    let mut head = [0u8; 12];
    for (to, v) in head.as_chunks_mut::<4>().0.iter_mut().zip([surface, w, h]) {
        *to = v.to_le_bytes();
    }
    let _ = send(&line, PIXELS, &[&head, bgra]);
}

fn send(line: &Line, kind: u8, parts: &[&[u8]]) -> Result<()> {
    let n = 1 + parts.iter().map(|p| p.len()).sum::<usize>();
    let mut head = [0u8; 5];
    head[..4].copy_from_slice(&(n as u32).to_le_bytes());
    head[4] = kind;
    let mut out = line.out.lock().unwrap();
    out.write_all(&head)?;
    parts.iter().try_for_each(|p| out.write_all(p))?;
    Ok(())
}

fn listen(mut s: UnixStream, line: &Line) {
    while let Ok(Some(v)) = read(&mut s) {
        hear(line, v);
    }
    // After nonsense the other end is still there, and would go on talking to nobody.
    let _ = s.shutdown(std::net::Shutdown::Both);
    line.open.store(false, SeqCst);
    for (_, tx) in line.waiting.lock().unwrap().drain() {
        let _ = tx.try_send(Err(Error::new("the GNOME extension is gone")));
    }
    spread("bridge.closed", &Value::Null);
}
/// The next text; `None` when there is no more. One that cannot be read is nothing (`null`): JavaScript can write half
/// of a letter, and a single title of that kind must not end the line.
fn read(s: &mut impl Read) -> Result<Option<Value>> {
    let mut head = [0u8; 5];
    if s.read_exact(&mut head).is_err() {
        return Ok(None);
    }
    let n = u32::from_le_bytes([head[0], head[1], head[2], head[3]]) as usize;
    if n == 0 || n > MOST {
        return Err(Error::new("a frame of an impossible size"));
    }
    let mut body = vec![0; n - 1];
    s.read_exact(&mut body)?;
    Ok(Some(serde_json::from_slice(&body).unwrap_or(Value::Null)))
}
fn hear(line: &Line, v: Value) {
    if let Some(id) = v["id"].as_u64() {
        let Some(tx) = line.waiting.lock().unwrap().remove(&id) else { return };
        let _ = tx.try_send(match v.get("err") {
            Some(e) => Err(Error(e.as_str().unwrap_or("unknown").to_string())),
            None => Ok(v.get("ok").cloned().unwrap_or(Value::Null)),
        });
    } else if let Some(name) = v["ev"].as_str() {
        spread(name, &v["p"]);
    }
}
fn spread(name: &str, p: &Value) {
    let who: Vec<Handler> = handlers().read().unwrap().iter().filter(|(k, _)| matches(k, name)).map(|h| h.1.clone()).collect();
    // Whoever falls over does so alone: this thread is the ear of the whole program.
    who.iter().for_each(|h| drop(catch_unwind(AssertUnwindSafe(|| h(name, p)))));
}
fn matches(prefix: &str, name: &str) -> bool {
    prefix.is_empty() || name.strip_prefix(prefix).is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prefixes_end_at_a_dot() {
        assert!(matches("wins", "wins.changed") && matches("wins", "wins") && matches("", "keys.win"));
        assert!(!matches("win", "wins.changed") && !matches("wins.changed", "wins"));
    }
    #[test]
    fn reads_frames_and_refuses_nonsense() {
        let body = br#"{"ev":"a.b","p":1}"#;
        let mut b = (body.len() as u32 + 1).to_le_bytes().to_vec();
        b.push(TEXT);
        b.extend_from_slice(body);
        assert_eq!(read(&mut &b[..]).unwrap().unwrap()["ev"], "a.b");
        assert!(read(&mut &b[..3]).unwrap().is_none());
        assert!(read(&mut &[0u8; 5][..]).is_err());
        assert!(read(&mut &[255u8; 9][..]).is_err());
    }
    #[test]
    fn the_socket_is_where_nobody_else_can_put_one() {
        let with = |all: &'static [(&str, &str)]| place(|k| all.iter().find(|a| a.0 == k).map(|a| a.1.into()));
        assert_eq!(with(&[("SMOOTH_SOCKET", "/a/b"), ("XDG_RUNTIME_DIR", "/run/user/1")]), PathBuf::from("/a/b"));
        assert_eq!(with(&[("XDG_RUNTIME_DIR", "/run/user/1"), ("HOME", "/home/me")]), PathBuf::from("/run/user/1/smooth/host.sock"));
        assert_eq!(with(&[("HOME", "/home/me")]), PathBuf::from("/home/me/.cache/smooth/host.sock"));
    }
    #[test]
    fn without_a_line_nothing_blocks() {
        assert!(!connected());
        assert!(call("hello", Value::Null).is_err());
        tell("scene", Value::Null);
        pixels(1, 1, 1, &[0; 4]);
    }
}
