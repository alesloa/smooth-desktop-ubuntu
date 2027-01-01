//! Archives made here byte by byte, by ourselves, or by the programs `7z` and `tar`.
use super::*;
use crate::ops::run::Fail;
use crate::ops::tests::{all, job, put, text, Dir};
use crate::ops::{Answer, Trouble, Work};
use ::zip::write::SimpleFileOptions;
use ::zip::ZipWriter;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};
use std::process::Command;

fn out(file: &Path, to: &Path) -> Result<Vec<PathBuf>, Error> {
    extract(file, &[], to, None, &mut |_, _, _| true)
}
fn some(file: &Path, inside: &[&str], to: &Path) -> Result<Vec<PathBuf>, Error> {
    extract(file, &inside.iter().map(|s| s.to_string()).collect::<Vec<_>>(), to, None, &mut |_, _, _| true)
}
fn into(from: &[&Path], to: &Path, password: Option<&str>) -> Result<(), Error> {
    pack(&from.iter().map(|p| p.to_path_buf()).collect::<Vec<_>>(), to, password, &mut |_, _, _| true)
}
fn names(file: &Path, inside: &str) -> Vec<String> {
    list(file, inside, None, &Cancel::default()).unwrap().iter().map(|e| format!("{}{}", e.name, if e.folder { "/" } else { "" })).collect()
}
fn says(r: Result<Vec<PathBuf>, Error>) -> String {
    match r {
        Err(Error::Other(s)) => s,
        r => panic!("{r:?}"),
    }
}
fn sample(n: usize, mut seed: u32) -> Vec<u8> {
    let mut next = || {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        (seed >> 16) as u8
    };
    (0..n).map(|i| if i % 64 < 40 { b"the same words again and again, many times"[i % 40] } else { next() }).collect()
}
fn zip(at: &Path, files: &[(&str, &str)]) {
    let mut w = ZipWriter::new(File::create(at).unwrap());
    for (name, data) in files {
        if name.ends_with(['/', '\\']) {
            w.add_directory(*name, SimpleFileOptions::default()).unwrap();
        } else {
            w.start_file(*name, SimpleFileOptions::default()).unwrap();
            w.write_all(data.as_bytes()).unwrap();
        }
    }
    w.finish().unwrap();
}
/// An old tar: name, kind, where a link leads, data. `0` is a file, `1` a second name, `2` a link, `5` a folder.
fn tar(items: &[(&[u8], u8, &[u8], &[u8])]) -> Vec<u8> {
    let mut t = vec![];
    for &(name, kind, link, data) in items {
        let mut h = [0u8; 512];
        let mut put = |at: usize, s: &[u8]| h[at..at + s.len()].copy_from_slice(s);
        put(0, name);
        put(100, b"0000644\0");
        put(124, format!("{:011o}\0", data.len()).as_bytes());
        put(136, format!("{:011o}\0", 1_000_000_000).as_bytes());
        put(148, b"        ");
        put(156, &[kind]);
        put(157, link);
        put(257, b"ustar  \0");
        let sum: u32 = h.iter().map(|&b| b as u32).sum();
        h[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        t.extend(h);
        t.extend(data);
        t.resize(t.len().next_multiple_of(512), 0);
    }
    t.resize(t.len() + 1024, 0);
    t
}
fn crc(b: &[u8]) -> u32 {
    let mut c = flate2::Crc::new();
    c.update(b);
    c.sum()
}
fn vint(mut n: usize) -> Vec<u8> {
    let mut v = vec![];
    while n > 0x7F {
        v.push(n as u8 | 0x80);
        n >>= 7;
    }
    v.push(n as u8);
    v
}
/// RAR 5 with files as they are.
fn rar5(items: &[(&str, &[u8])]) -> Vec<u8> {
    let block = |parts: &[&[u8]]| {
        let body = parts.concat();
        let body = [vint(body.len()), body].concat();
        [&crc(&body).to_le_bytes()[..], &body].concat()
    };
    let mut r = [&b"Rar!\x1a\x07\x01\0"[..], &block(&[&[1, 0, 0]])].concat();
    for (name, data) in items {
        let len = vint(data.len());
        r.extend(block(&[&[2, 2], &len, &[4], &len, &[0x20], &crc(data).to_le_bytes(), &[0, 0], &vint(name.len()), name.as_bytes()]));
        r.extend(*data);
    }
    r.extend(block(&[&[5, 0, 0]]));
    r
}
/// RAR 4 with files as they are.
fn rar4(items: &[(&str, &[u8])]) -> Vec<u8> {
    let block = |kind: u8, flags: u16, body: &[u8]| {
        let b = [&[kind][..], &flags.to_le_bytes(), &(7 + body.len() as u16).to_le_bytes(), body].concat();
        [&(crc(&b) as u16).to_le_bytes()[..], &b].concat()
    };
    let mut r = [&b"Rar!\x1a\x07\0"[..], &block(0x73, 0, &[0; 6])].concat();
    for (name, data) in items {
        let len = (data.len() as u32).to_le_bytes();
        let time = 0x5A21_0000u32.to_le_bytes();
        let name = name.replace('/', "\\");
        r.extend(block(0x74, 0x8000, &[&len[..], &len, &[2], &crc(data).to_le_bytes(), &time, &[20, 0x30], &(name.len() as u16).to_le_bytes(), &0x20u32.to_le_bytes(), name.as_bytes()].concat()));
        r.extend(*data);
    }
    r.extend(block(0x7B, 0x4000, &[]));
    r
}

#[test]
fn names_of_archives() {
    for (name, want) in [
        ("a.tar", true),
        ("a.TAR.GZ", true),
        ("v1.2.tar.xz", true),
        ("a.tgz", true),
        ("ü.rar", true),
        ("a.zip", true),
        ("a.7z", true),
        ("a.gz", false),
        (".tar", false),
        ("tar", false),
        (".zip", false),
    ] {
        assert_eq!(is(name), want, "{name}");
    }
    assert_eq!(endings()[0], "zip");
}

/// Something of everything, packed and unpacked again with each kind, and looked at by other programs too.
#[test]
fn every_kind_there_and_back() {
    let d = Dir::new("kinds");
    let s = d.join("src");
    put(&s.join("one.txt"), "one");
    put(&s.join("ünï/日本語 файл.txt"), "x");
    put(&s.join("empty"), "");
    fs::write(s.join("big.bin"), sample(2_000_000, 7)).unwrap();
    fs::create_dir(s.join("nothing in it")).unwrap();
    symlink("one.txt", s.join("link")).unwrap();
    symlink("nowhere", s.join("dead")).unwrap();
    fs::set_permissions(s.join("one.txt"), fs::Permissions::from_mode(0o750)).unwrap();
    let then = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_500_000_001);
    File::open(s.join("one.txt")).unwrap().set_modified(then).unwrap();
    File::open(s.join("ünï")).unwrap().set_modified(then).unwrap();
    let want = all(&s);
    // `tar` needs another program for these, and a small system has not got every one.
    let gnu = |end: &str| match end {
        "tar.bz2" => glib::find_program_in_path("bzip2").is_some(),
        "tar.xz" => glib::find_program_in_path("xz").is_some(),
        "tar.zst" => glib::find_program_in_path("zstd").is_some(),
        _ => end.starts_with("tar"),
    };
    std::thread::scope(|t| {
        for end in ["zip", "7z", "tar", "tar.gz", "tar.bz2", "tar.xz", "tar.zst"] {
            let (d, s, want) = (&d, &s, &want);
            t.spawn(move || {
                if end == "7z" && seven::program().is_none() {
                    return;
                }
                let (a, o) = (d.join(format!("a.{end}")), d.join(format!("out-{end}")));
                let (mut last, mut total) = (0, 0);
                pack(std::slice::from_ref(s), &a, None, &mut |done, all, _| {
                    assert!(done >= last && done <= all, "{end}: {done} of {all}");
                    (last, total) = (done, all);
                    true
                })
                .unwrap();
                assert!(total == 2_000_004, "{end}: {last} of {total}");
                assert_eq!(names(&a, ""), ["src/"], "{end}");
                assert_eq!(names(&a, "src"), ["big.bin", "dead", "empty", "link", "nothing in it/", "one.txt", "ünï/"], "{end}");
                assert_eq!(names(&a, "src/ünï/"), ["日本語 файл.txt"], "{end}");
                let e = list(&a, "src", None, &Cancel::default()).unwrap();
                assert_eq!((e[0].size, e[0].inside.as_deref(), &e[0].path), (2_000_000, Some("src/big.bin"), &a.join("src/big.bin")), "{end}");
                assert!((e[5].modified - 1_500_000_001).abs() < 2, "{end}: {}", e[5].modified);
                assert_eq!(read(&a, "src/ünï/日本語 файл.txt", None, 100).unwrap(), b"x", "{end}");
                assert_eq!(read(&a, "src/big.bin", None, 100).unwrap(), sample(100, 7), "{end}");
                let mut last = 0;
                let made = extract(&a, &[], &o, None, &mut |done, all, _| {
                    assert!(done >= last && (done <= all || all == 0), "{end}: {done} of {all}");
                    last = done;
                    true
                });
                assert_eq!(made.unwrap(), [o.join("src")], "{end}");
                let o = o.join("src");
                assert_eq!(&super::tests::all(&o), want, "{end}");
                assert!(fs::read(o.join("big.bin")).unwrap() == sample(2_000_000, 7), "{end}");
                assert_eq!(fs::read_link(o.join("dead")).unwrap(), Path::new("nowhere"), "{end}");
                let m = o.join("one.txt").metadata().unwrap();
                assert_eq!((m.mode() & 0o777, m.mtime(), o.join("ünï").metadata().unwrap().mtime()), (0o750, 1_500_000_001, 1_500_000_001), "{end}");
                // A few things out of it, each under its own name.
                let few = d.join(format!("few-{end}"));
                some(&a, &["src/ünï", "src/one.txt"], &few).unwrap();
                assert_eq!(super::tests::all(&few), ["one.txt", "ünï", "ünï/日本語 файл.txt"], "{end}");
                // Others read it too.
                let ok = |c: &mut Command| {
                    let r = c.output().unwrap();
                    assert!(r.status.success(), "{end}: {}", String::from_utf8_lossy(&r.stderr));
                };
                if gnu(end) {
                    fs::create_dir(d.join(format!("gnu-{end}"))).unwrap();
                    ok(Command::new("tar").arg("-C").arg(d.join(format!("gnu-{end}"))).arg("-xf").arg(&a));
                    ok(Command::new("diff").args(["-r", "--no-dereference"]).arg(s).arg(d.join(format!("gnu-{end}/src"))));
                } else if let Some(seven) = seven::program().filter(|_| !end.starts_with("tar")) {
                    ok(Command::new(seven).arg("t").arg(&a));
                }
            });
        }
    });
    let left: Vec<String> = all(&d).into_iter().filter(|n| n.contains(".part")).collect();
    assert!(left.is_empty(), "{left:?}");
    // What `tar` makes.
    for end in ["tar", "tar.gz", "tar.bz2", "tar.xz", "tar.zst"].into_iter().filter(|e| gnu(e)) {
        let a = d.join(format!("gnu.{end}"));
        assert!(Command::new("tar").arg("-C").arg(&*d).arg("-caf").arg(&a).arg("src").status().unwrap().success());
        out(&a, &d.join(format!("back-{end}"))).unwrap();
        assert_eq!(all(&d.join(format!("back-{end}/src"))), want, "{end}");
    }
}

#[test]
fn rar_4_and_5() {
    if seven::program().is_none() {
        return;
    }
    let d = Dir::new("rar");
    let big = vec![9u8; 300_000];
    fs::write(d.join("four.rar"), rar4(&[("a/one.txt", b"one"), ("a/b/two.bin", &big)])).unwrap();
    fs::write(d.join("five.rar"), rar5(&[("a/one.txt", b"one"), ("a/b/two.bin", &big), ("日本語/файл.txt", b"x")])).unwrap();
    out(&d.join("four.rar"), &d.join("four")).unwrap();
    out(&d.join("five.rar"), &d.join("five")).unwrap();
    assert_eq!(all(&d.join("four")), ["a", "a/b", "a/b/two.bin", "a/one.txt"]);
    assert_eq!(all(&d.join("five")), ["a", "a/b", "a/b/two.bin", "a/one.txt", "日本語", "日本語/файл.txt"]);
    assert!(["four", "five"].iter().all(|v| fs::read(d.join(v).join("a/b/two.bin")).unwrap() == big));
    assert_eq!(names(&d.join("five.rar"), "a"), ["b/", "one.txt"]);
    // Its time is the one on the clock where it was made.
    let t = list(&d.join("four.rar"), "a", None, &Cancel::default()).unwrap()[1].modified;
    assert_eq!(glib::DateTime::from_unix_local(t).unwrap().format("%F %T").unwrap(), "2025-01-01 00:00:00");
    assert_eq!(read(&d.join("five.rar"), "a/one.txt", None, 9).unwrap(), b"one");
}

#[test]
fn browsing_and_picking() {
    let d = Dir::new("browse");
    let z = d.join("o.zip");
    // No item for `dir/` and `dir/sub/`, and names with something before them.
    zip(&z, &[("top.txt", "A"), ("dir/sub/deep.txt", "BB"), ("./dir/mid.txt", "A"), ("empty/", ""), ("/abs/x", "1"), ("./.hidden", "-"), ("./.\\win\\file.txt", "abc")]);
    assert_eq!(
        names(&z, ""),
        [".hidden", "abs/", "dir/", "empty/", "top.txt", ".\\win\\file.txt"].map(String::from).into_iter().collect::<std::collections::BTreeSet<_>>().into_iter().collect::<Vec<_>>()
    );
    assert_eq!(names(&z, "dir"), ["mid.txt", "sub/"]);
    assert_eq!(names(&z, "/dir/sub/"), ["deep.txt"]);
    assert!(names(&z, "nope").is_empty() && names(&z, "di").is_empty());
    assert_eq!(some(&z, &["dir/sub/deep.txt"], &d.join("o1")).unwrap(), [d.join("o1/deep.txt")]);
    some(&z, &["dir", "top.txt"], &d.join("o2")).unwrap();
    assert_eq!(all(&d.join("o2")), ["dir", "dir/mid.txt", "dir/sub", "dir/sub/deep.txt", "top.txt"]);
    // Two of the same name: the list shows the one that is written without a dot, and that is the one it gives.
    let t = d.join("t.tar");
    fs::write(&t, tar(&[(b"./a", b'0', b"", b"-"), (b"a", b'0', b"", b"AA"), (b"b", b'0', b"", b"BBB"), (b"./b", b'0', b"", b"-")])).unwrap();
    assert_eq!(list(&t, "", None, &Cancel::default()).unwrap().iter().map(|e| e.size).collect::<Vec<_>>(), [2, 3]);
    some(&t, &["a", "b"], &d.join("o3")).unwrap();
    assert_eq!((text(d.join("o3/a")), text(d.join("o3/b"))), ("AA".into(), "BBB".into()));
    // All of it: nothing overwrites another.
    out(&t, &d.join("o4")).unwrap();
    assert_eq!(all(&d.join("o4")), ["a", "a (2)", "b", "b (2)"]);
    // Into a folder where that name is taken.
    assert_eq!(some(&z, &["top.txt"], &d.join("o2")).unwrap(), [d.join("o2/top (2).txt")]);
    // The list is read again when the file is another one.
    zip(&z, &[("new", "")]);
    assert_eq!(names(&z, ""), ["new"]);
}

#[test]
fn names_times_and_second_names() {
    let d = Dir::new("names");
    let long: &[u8] = "日本語/файл é.txt".as_bytes();
    fs::write(d.join("u.tar"), tar(&[(long, b'0', b"", b"x"), (b"12:30?.log", b'0', b"", b"y"), (b"again.txt", b'1', long, b""), (b"caf\xE9 1.txt", b'0', b"", b"z")])).unwrap();
    out(&d.join("u.tar"), &d.join("u")).unwrap();
    assert_eq!(all(&d.join("u")).len(), 5);
    let (a, b) = (d.join("u/again.txt"), d.join("u/日本語/файл é.txt"));
    assert_eq!((text(&a), a.metadata().unwrap().ino()), ("x".into(), b.metadata().unwrap().ino()));
    assert_eq!(b.metadata().unwrap().mtime(), 1_000_000_000);
    // No UTF-8: the same bytes again, and it can be picked by the name that is shown.
    let odd = OsStr::from_bytes(b"caf\xE9 1.txt");
    assert_eq!(text(d.join("u").join(odd)), "z");
    let shown = names(&d.join("u.tar"), "").into_iter().find(|n| n.starts_with("caf")).unwrap();
    assert_eq!(some(&d.join("u.tar"), &[&shown], &d.join("v")).unwrap(), [d.join("v").join(odd)]);
    // Only the second name of a file: its data is under the first.
    assert_eq!(some(&d.join("u.tar"), &["again.txt"], &d.join("w")).unwrap(), [d.join("w/again.txt")]);
    assert_eq!(text(d.join("w/again.txt")), "x");
    // Through a zip and back.
    for end in ["zip", "tar.gz"] {
        into(&[&d.join("u")], &d.join("odd").with_extension(end), None).unwrap();
        out(&d.join("odd").with_extension(end), &d.join(end)).unwrap();
        assert_eq!(text(d.join(end).join("u").join(odd)), "z", "{end}");
    }
    assert_eq!(zip::decode(&[0x82, b'a', 0x94], ""), "éaö");
    assert_eq!(zip::decode(b"\x8f\xe0\xa8\xa2\xa5\xe2.txt", "CP866"), "Привет.txt");
    assert_eq!(zip::decode(b"\xd7\xee\xd0\xc2\xb0\xe6.txt", "CP936"), "最新版.txt");
}

#[test]
fn nothing_lands_outside_the_folder() {
    let d = Dir::new("hostile");
    let to = d.join("in/out");
    for (i, name) in ["../evil.txt", "ok/../../evil.txt", "a/b/../../../../evil.txt"].iter().enumerate() {
        let a = d.join(format!("{i}.tar"));
        fs::write(&a, tar(&[(name.as_bytes(), b'0', b"", b"x")])).unwrap();
        assert!(says(out(&a, &to)).contains("evil"), "{name}");
        let a = d.join(format!("{i}.zip"));
        zip(&a, &[(name, "x")]);
        assert!(says(out(&a, &to)).contains("evil"), "{name}");
        assert!(names(&a, "").is_empty() || names(&a, "") == ["ok/"] || names(&a, "") == ["a/"]);
        if seven::program().is_some() {
            let a = d.join(format!("{i}.rar"));
            fs::write(&a, rar5(&[(name, b"x")])).unwrap();
            let _ = out(&a, &to);
        }
    }
    let evil = d.join("evil");
    fs::create_dir(&evil).unwrap();
    let far = format!("{}/a.txt", evil.display());
    zip(&d.join("abs.zip"), &[(&far, "x"), ("//b.txt", "x")]);
    out(&d.join("abs.zip"), &to).unwrap();
    assert!(to.join(&far[1..]).is_file() && to.join("b.txt").is_file());
    // Through a link that comes first, to a file, to a folder, and in two steps.
    let way = evil.to_str().unwrap().as_bytes();
    let file = evil.join("file");
    let steps: [&[(&[u8], u8, &[u8], &[u8])]; 4] = [
        &[(b"way", b'2', b"../../evil", b""), (b"way/c.txt", b'0', b"", b"x")],
        &[(b"way", b'2', way, b""), (b"way", b'5', b"", b""), (b"way/c.txt", b'0', b"", b"x")],
        &[(b"way", b'2', file.to_str().unwrap().as_bytes(), b""), (b"way", b'0', b"", b"x")],
        &[(b"up", b'2', b"../..", b""), (b"way", b'2', b"up/evil", b""), (b"way/c.txt", b'0', b"", b"x")],
    ];
    for (i, s) in steps.iter().enumerate() {
        let a = d.join(format!("link{i}.tar"));
        fs::write(&a, tar(s)).unwrap();
        let to = d.join(format!("links{i}"));
        out(&a, &to).unwrap();
        assert!(to.join("way/c.txt").is_file() || to.join("way").is_file(), "{i}");
        assert!(!to.join("way").is_symlink(), "{i}");
        // Once more into the same place, where such a link is there already.
        symlink(&evil, to.join("more")).unwrap();
        fs::write(&a, tar(&[(b"more/d.txt", b'0', b"", b"x")])).unwrap();
        out(&a, &to).unwrap();
    }
    // The second name of a file that is not in the archive.
    fs::write(d.join("hard.tar"), tar(&[(b"mine", b'1', b"/etc/passwd", b"")])).unwrap();
    assert!(says(out(&d.join("hard.tar"), &to)).contains("mine"));
    assert!(all(&evil).is_empty(), "{:?}", all(&evil));
    assert!(!d.join("evil.txt").exists() && !d.join("in/evil.txt").exists());
}

/// What is refused is refused at once, when the program that reads the archive has hardly begun. Stopped softly at that moment,
/// its box could stay for ever, and we with it: about one time in a hundred.
#[test]
fn a_name_that_is_refused_never_waits_for_ever() {
    if seven::program().is_none() {
        return;
    }
    const TIMES: u64 = 400;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let d = Dir::new("refused");
        let a = d.join("a.rar");
        fs::write(&a, rar5(&[("../evil.txt", b"x")])).unwrap();
        let Ok(head) = seven::head(&a, None, &|| true) else { panic!("it can be read") };
        for i in 0..TIMES {
            // At another moment of its beginning each time.
            let r = seven::each(&a, &head.items, None, &|_| true, &mut |_, _| {
                std::thread::sleep(std::time::Duration::from_micros(i % 100 * 30));
                Err(Fail::Part("no".into()))
            });
            let _ = tx.send(matches!(r, Err(Fail::Part(s)) if s == "no"));
        }
    });
    for i in 0..TIMES {
        assert_eq!(rx.recv_timeout(std::time::Duration::from_secs(20)), Ok(true), "{i}");
    }
}

#[test]
fn damaged_ones_and_stop() {
    let d = Dir::new("damaged");
    for end in ["zip", "tar", "tar.gz", "7z", "rar"] {
        let a = d.join("text").with_extension(end);
        fs::write(&a, "not an archive ".repeat(90)).unwrap();
        if end == "zip" || end.starts_with("tar") || seven::program().is_some() {
            says(out(&a, &d.join("a")));
            assert!(matches!(list(&a, "", None, &Cancel::default()), Err(Error::Other(_))), "{end}");
        }
    }
    let s = d.join("two.bin");
    fs::write(&s, sample(1_000_000, 31)).unwrap();
    for end in ["zip", "tar", "tar.gz", "tar.bz2", "tar.xz", "tar.zst", "7z"] {
        if end == "7z" && seven::program().is_none() {
            continue;
        }
        let a = d.join(format!("whole.{end}"));
        into(&[&s], &a, None).unwrap();
        let b = fs::read(&a).unwrap();
        let (half, bent) = (d.join(format!("half.{end}")), d.join(format!("bent.{end}")));
        fs::write(&half, &b[..b.len() / 2]).unwrap();
        says(out(&half, &d.join("b")));
        // One byte in the middle. A plain tar has no check sum for its data.
        let mut c = b.clone();
        c[b.len() / 2] ^= 0x55;
        fs::write(&bent, c).unwrap();
        if end != "tar" {
            says(out(&bent, &d.join("b")));
        }
        assert_eq!(all(&d.join("b")), Vec::<String>::new(), "{end}");
        let mut seen = 0;
        let r = extract(&a, &[], &d.join("c"), None, &mut |done, _, _| {
            seen = done;
            done == 0
        });
        assert_eq!((r, all(&d.join("c"))), (Err(Error::Stopped), vec![]), "{end}");
        let r = pack(std::slice::from_ref(&s), &d.join(format!("stop.{end}")), None, &mut |done, _, _| done == 0 && end != "7z");
        assert_eq!(r, Err(Error::Stopped), "{end}");
        // What is there is not replaced.
        assert!(matches!(into(&[&s], &a, None), Err(Error::Other(_))));
        assert!(fs::read(&a).unwrap() == b);
    }
    assert!(all(&d).iter().all(|n| !n.contains(".part") && !n.starts_with("stop")), "{:?}", all(&d));
}

#[test]
fn passwords() {
    let d = Dir::new("passwords");
    let s = put(&d.join("s/secret.txt"), &"only for you ".repeat(3000));
    put(&d.join("s/more/b.txt"), "b");
    let right = "pä ß'\"$ 1";
    let mut kinds = vec!["zip"];
    if seven::program().is_some() {
        kinds.extend(["7z", "old.zip"]);
    }
    for end in kinds {
        let a = d.join(format!("a.{end}"));
        if end == "old.zip" {
            // The old kind, which we only read. It asks for the password twice.
            let mut c = Command::new("7z").args(["a", "-tzip", "-mem=ZipCrypto", "-p12345", "-bso0"]).arg(&a).arg(d.join("s")).spawn().unwrap();
            assert!(c.wait().unwrap().success());
        } else {
            into(&[&d.join("s")], &a, Some(right)).unwrap();
        }
        let right = if end == "old.zip" { "12345" } else { right };
        assert!(!fs::read(&a).unwrap().windows(12).any(|w| w == b"only for you"));
        let with = |p: Option<&str>, to: &str| extract(&a, &[], &d.join(to), p, &mut |_, _, _| true);
        assert_eq!(with(None, "n"), Err(Error::Password { wrong: false }), "{end}");
        for wrong in ["", "wrong", "12346"] {
            assert_eq!(with(Some(wrong), "n"), Err(Error::Password { wrong: true }), "{end}: {wrong}");
        }
        assert!(all(&d.join("n")).is_empty());
        with(Some(right), &format!("o-{end}")).unwrap();
        assert_eq!(text(d.join(format!("o-{end}/s/secret.txt"))), text(&s), "{end}");
        let l = |p| list(&a, "s", p, &Cancel::default());
        if end == "7z" {
            // Its names are secret too.
            assert_eq!((l(None), l(Some("no"))), (Err(Error::Password { wrong: false }), Err(Error::Password { wrong: true })));
            assert_eq!(l(Some(right)).unwrap().len(), 2);
            assert_eq!(l(None), Err(Error::Password { wrong: false }));
        } else {
            assert_eq!(l(None).unwrap().len(), 2);
        }
        assert_eq!(read(&a, "s/more/b.txt", None, 9), Err(Error::Password { wrong: false }), "{end}");
        assert_eq!(read(&a, "s/more/b.txt", Some(right), 9).unwrap(), b"b", "{end}");
    }
    assert!(matches!(into(&[&s], &d.join("a.tar.gz"), Some("x")), Err(Error::Other(_))));
}

/// Nothing that says it is small becomes big, and nothing big is begun where there is no room for it.
#[test]
fn bombs() {
    let d = Dir::new("bombs");
    let s = d.join("zeros");
    fs::write(&s, vec![0u8; 30_000_000]).unwrap();
    into(&[&s], &d.join("a.zip"), None).unwrap();
    let mut b = fs::read(d.join("a.zip")).unwrap();
    assert!(b.len() < 60_000);
    // The size in the list: first far too small, then more than any drive has.
    let at = b.windows(4).rposition(|w| w == b"PK\x01\x02").unwrap() + 24;
    for (size, why) in [(1000u32, damaged()), (u32::MAX - 1, "")] {
        b[at..at + 4].copy_from_slice(&size.to_le_bytes());
        fs::write(d.join("b.zip"), &b).unwrap();
        let mut most = 0;
        let r = extract(&d.join("b.zip"), &[], &d.join("o"), None, &mut |done, _, _| {
            most = most.max(done);
            true
        });
        assert!(says(r).contains(why));
        assert!(most <= 30_000_000 && all(&d.join("o")).is_empty());
    }
    // Ten thousand terabytes in a tar.
    let mut t = tar(&[(b"a", b'0', b"", b"x")]);
    t[124..136].copy_from_slice(b"\x80\0\0\0\0\x23\0\0\0\0\0\0");
    t[148..156].copy_from_slice(b"        ");
    let sum: u32 = t[..512].iter().map(|&b| b as u32).sum();
    t[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    fs::write(d.join("t.tar"), t).unwrap();
    let why = says(out(&d.join("t.tar"), &d.join("o")));
    assert!(why.contains("TB") || why.contains("PB") || why.contains("EB"), "{why}");
}

/// A name that goes on and on is read into memory whole.
#[test]
fn a_name_without_an_end() {
    let d = Dir::new("long-name");
    let t = tar(&[(b"././@LongLink", b'L', b"", &vec![b'a'; 16 << 20]), (b"a", b'0', b"", b"x")]);
    fs::write(d.join("a.tar.zst"), zstd::encode_all(&t[..], 1).unwrap()).unwrap();
    assert!(d.join("a.tar.zst").metadata().unwrap().len() < 1 << 20);
    assert!(list(&d.join("a.tar.zst"), "", None, &Cancel::default()).is_err());
    // A long one, and much behind it that is no name.
    let name = [b"b/".repeat(1000), b"c".to_vec()].concat();
    let t = tar(&[(b"big", b'0', b"", &vec![7; 5 << 20]), (b"././@LongLink", b'L', b"", &name), (b"a", b'0', b"", b"x"), (b"end", b'0', b"", b"y")]);
    fs::write(d.join("b.tar"), t).unwrap();
    assert_eq!(list(&d.join("b.tar"), "", None, &Cancel::default()).unwrap().len(), 3);
}
/// With the right to be run, a double click would start whatever it says.
#[test]
fn a_shortcut_comes_out_as_a_text() {
    let d = Dir::new("shortcut");
    for n in ["s/photo.desktop", "s/Photo.DESKTOP", "s/tool.sh"] {
        fs::set_permissions(put(&d.join(n), "[Desktop Entry]\nType=Application\nName=Photo\nExec=true\n"), fs::Permissions::from_mode(0o755)).unwrap();
    }
    for (i, end) in ["tar", "zip", "7z"].into_iter().enumerate() {
        let a = d.join(format!("a.{end}"));
        if into(&[&d.join("s")], &a, None).is_err() {
            continue;
        }
        let to = d.join(format!("out{i}"));
        out(&a, &to).unwrap();
        let may = |n: &str| to.join(n).metadata().unwrap().permissions().mode() & 0o111 != 0;
        assert_eq!([may("s/photo.desktop"), may("s/Photo.DESKTOP"), may("s/tool.sh")], [false, false, true], "{end}");
    }
}
/// As jobs: questions, folders that are there already, and back again.
#[test]
fn as_jobs() {
    let d = Dir::new("archive-jobs");
    put(&d.join("s/a.txt"), "new");
    put(&d.join("s/sub/b.txt"), "b");
    let a = d.join("s.zip");
    let (o, asked) = job(Work::Pack { from: vec![d.join("s")], to: a.clone(), password: Some("1".into()) }, vec![]);
    assert_eq!((o.made, o.failed, asked.len()), (vec![a.clone()], vec![], 0));
    // The name is taken: another one.
    let (o, _) = job(Work::Pack { from: vec![d.join("s")], to: a.clone(), password: None }, vec![]);
    assert_eq!(o.made, [d.join("s (2).zip")]);
    let work = |to: &str| Work::Extract { file: a.clone(), inside: vec![], to: d.join(to) };
    let pass = |p: &str| (Answer::Password(p.into()), false);
    // A new folder.
    let (o, asked) = job(work("new/deep"), vec![pass("2"), pass("1")]);
    assert_eq!((o.made, o.failed), (vec![d.join("new/deep")], vec![]));
    assert_eq!(asked.iter().map(|q| q.trouble.clone()).collect::<Vec<_>>(), [Trouble::Password { wrong: false }, Trouble::Password { wrong: true }]);
    assert_eq!(all(&d.join("new/deep")), ["s", "s/a.txt", "s/sub", "s/sub/b.txt"]);
    // One that is there, with something of the same name.
    put(&d.join("old/s/a.txt"), "old");
    put(&d.join("old/s/mine.txt"), "mine");
    let (o, asked) = job(work("old"), vec![pass("1"), (Answer::Merge, false), (Answer::KeepBoth, false)]);
    assert_eq!((o.failed.len(), asked.len()), (0, 3), "{asked:?}");
    assert_eq!(all(&d.join("old")), ["s", "s/a (2).txt", "s/a.txt", "s/mine.txt", "s/sub", "s/sub/b.txt"]);
    assert_eq!((text(d.join("old/s/a.txt")), text(d.join("old/s/a (2).txt"))), ("old".into(), "new".into()));
    // No password.
    let (o, _) = job(work("none"), vec![(Answer::Skip, false)]);
    assert_eq!((o.made.len(), o.failed.len(), d.join("none").exists()), (0, 1, false));
    let (o, _) = job(work("none"), vec![(Answer::Stop, false)]);
    assert!(o.stopped && !d.join("none").exists());
    assert!(all(&d).iter().all(|n| !n.contains(".part")));
}

#[test]
fn the_look_goes_into_archives() {
    use crate::preview::{load, Preview};
    let d = Dir::new("look");
    let stop = Cancel::default();
    let shown = |e: &Entry| match load(e, 200, &stop) {
        Preview::Folder(all) => all.iter().map(|e| e.name.clone()).collect::<Vec<_>>().join(" "),
        Preview::Text { text, .. } => text,
        Preview::None => "-".into(),
        _ => "?".into(),
    };
    put(&d.join("in/sub/letter.txt"), "dear reader");
    put(&d.join("in/b10.txt"), "ten");
    put(&d.join("in/b9.txt"), "nine");
    let from = [d.join("in/sub"), d.join("in/b10.txt"), d.join("in/b9.txt")];
    let from: Vec<&Path> = from.iter().map(|p| p.as_path()).collect();
    for name in ["a.zip", "a.tar.gz", "a.tar.zst", "a.7z"] {
        if name.ends_with("7z") && !endings().contains(&"7z") {
            continue;
        }
        let a = d.join(name);
        into(&from, &a, None).unwrap();
        assert_eq!(shown(&Entry::read(&a).unwrap()), "sub b9.txt b10.txt", "{name}");
        let top = list(&a, "", None, &stop).unwrap();
        let sub = top.iter().find(|e| e.folder).unwrap();
        assert_eq!(shown(sub), "letter.txt", "{name}");
        assert_eq!(shown(&list(&a, "sub", None, &stop).unwrap()[0]), "dear reader", "{name}");
    }
    // The names are there without the password, what is written is not.
    let a = d.join("locked.zip");
    into(&from, &a, Some("secret")).unwrap();
    assert_eq!(shown(&Entry::read(&a).unwrap()), "sub b9.txt b10.txt");
    assert_eq!(shown(&list(&a, "sub", None, &stop).unwrap()[0]), "-");
    let half = fs::read(&a).unwrap();
    fs::write(d.join("half.zip"), &half[..half.len() / 2]).unwrap();
    assert_eq!(shown(&Entry::read(&d.join("half.zip")).unwrap()), "-");
}
