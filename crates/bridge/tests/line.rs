//! The line against an extension that behaves badly. One test, because a program has one line.
use smooth_bridge::{call, connect, connected, on, tell};
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::time::{Duration, Instant};

static HEARD: AtomicUsize = AtomicUsize::new(0);
static CLOSED: AtomicUsize = AtomicUsize::new(0);

fn say(s: &mut UnixStream, body: &str) {
    s.write_all(&(body.len() as u32 + 1).to_le_bytes()).unwrap();
    s.write_all(&[0]).unwrap();
    s.write_all(body.as_bytes()).unwrap();
}
fn hear(s: &mut UnixStream) -> Option<serde_json::Value> {
    let mut head = [0; 5];
    s.read_exact(&mut head).ok()?;
    let mut body = vec![0; u32::from_le_bytes(head[..4].try_into().unwrap()) as usize - 1];
    s.read_exact(&mut body).ok()?;
    serde_json::from_slice(&body).ok()
}
/// Greets, then does what the method asked for says, until the other end is gone.
fn extension(mut s: UnixStream) {
    while let Some(v) = hear(&mut s) {
        match v["m"].as_str().unwrap() {
            // Half of a letter that needs two: JavaScript writes it, and our reader refuses it.
            "half" => say(&mut s, r#"{"ev":"test.half","p":"\ud83d"}"#),
            "event" => say(&mut s, r#"{"ev":"test.event","p":1}"#),
            "leave" => return,
            "sleep" => {}
            "nonsense" => s.write_all(&[255; 9]).unwrap(),
            _ => say(&mut s, &format!(r#"{{"id":{},"ok":"yes"}}"#, v["id"])),
        }
    }
}
fn soon(what: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while !what() && start.elapsed() < Duration::from_secs(1) {
        std::thread::sleep(Duration::from_millis(5));
    }
    what()
}

#[test]
fn the_line_outlives_what_is_wrong_and_says_when_it_ends() {
    let path = std::env::temp_dir().join(format!("smooth-line-{}.sock", std::process::id()));
    // Before any thread of ours is there to read it.
    unsafe { std::env::set_var("SMOOTH_SOCKET", &path) };
    let listener = UnixListener::bind(&path).unwrap();
    let served = std::thread::spawn(move || (0..2).for_each(|_| extension(listener.accept().unwrap().0)));
    on("test.event", |_, _| {
        if HEARD.fetch_add(1, SeqCst) == 0 {
            panic!("the first one who hears it falls over");
        }
    });
    on("bridge.closed", |_, _| {
        CLOSED.fetch_add(1, SeqCst);
    });
    connect(serde_json::Value::Null).unwrap();

    tell("half", ().into());
    assert_eq!(call("ping", ().into()).unwrap(), "yes", "a text nobody can read ends the line");
    tell("event", ().into());
    assert!(soon(|| HEARD.load(SeqCst) == 1));
    assert_eq!(call("ping", ().into()).unwrap(), "yes", "one who falls over ends the line for all");
    tell("event", ().into());
    assert!(soon(|| HEARD.load(SeqCst) == 2));

    // One that says no has not done it; one that says nothing may do it yet.
    assert!(call("sleep", ().into()).unwrap_err().late());
    // Gone in the middle of a question: the answer is an error, at once.
    let start = Instant::now();
    assert!(!call("leave", ().into()).unwrap_err().late());
    assert!(start.elapsed() < Duration::from_secs(1), "waits for one who is gone");
    assert!(soon(|| CLOSED.load(SeqCst) == 1) && !connected());

    // After nonsense we hang up, so the other end knows it too.
    connect(serde_json::Value::Null).unwrap();
    tell("nonsense", ().into());
    assert!(soon(|| CLOSED.load(SeqCst) == 2) && !connected());
    assert!(soon(|| served.is_finished()), "the extension still believes that we listen");
    std::fs::remove_file(&path).unwrap();
}
