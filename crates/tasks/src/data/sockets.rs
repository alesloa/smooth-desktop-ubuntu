//! What each connection has carried. The kernel tells everybody about TCP. About UDP it only says that there is something, so
//! a program that talks to others that way, as browsers do with HTTP/3, has no number at all instead of a wrong one.
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::FromRawFd;
use std::time::Instant;

pub struct Reader {
    line: Option<File>,
    was: HashMap<u64, u64>,
    at: Option<Instant>,
}
/// By the numbers of their files.
#[derive(Debug, Default)]
pub struct Traffic {
    /// Seconds since the last reading; 0 is the first.
    pub secs: f64,
    /// Bytes since then, both ways.
    pub moved: HashMap<u64, u64>,
    pub unknown: HashSet<u64>,
}
#[derive(Debug, PartialEq)]
struct One {
    file: u64,
    /// The other side is this computer.
    home: bool,
    bytes: Option<u64>,
}

const TCP: i32 = -1;

impl Reader {
    pub fn new() -> Reader {
        let fd = unsafe { libc::socket(libc::AF_NETLINK, libc::SOCK_RAW | libc::SOCK_CLOEXEC, libc::NETLINK_SOCK_DIAG) };
        let line = (fd >= 0).then(|| unsafe {
            // Nobody waits for an answer that does not come.
            let t = libc::timeval { tv_sec: 0, tv_usec: 200_000 };
            libc::setsockopt(fd, libc::SOL_SOCKET, libc::SO_RCVTIMEO, (&raw const t).cast(), size_of_val(&t) as u32);
            File::from_raw_fd(fd)
        });
        Reader { line, was: HashMap::new(), at: None }
    }
    /// `None`: the kernel does not say.
    pub fn read(&mut self, buf: &mut Vec<u8>) -> Option<Traffic> {
        let mut t = Traffic { secs: self.at.replace(Instant::now()).map_or(0.0, |t| t.elapsed().as_secs_f64()), ..Default::default() };
        let mut now = HashMap::new();
        for one in self.ask(TCP, buf)?.into_iter().filter(|o| !o.home) {
            let Some(bytes) = one.bytes else { continue };
            // One that is new has carried all of it since.
            let was = self.was.get(&one.file).copied().unwrap_or(0);
            t.moved.insert(one.file, bytes.saturating_sub(was));
            now.insert(one.file, bytes);
        }
        for family in [libc::AF_INET, libc::AF_INET6] {
            t.unknown.extend(self.ask(family, buf)?.into_iter().filter(|o| !o.home).map(|o| o.file));
        }
        self.was = now;
        Some(t)
    }
    /// All connections of TCP, or those of UDP in one family.
    fn ask(&mut self, what: i32, buf: &mut Vec<u8>) -> Option<Vec<One>> {
        let line = self.line.as_mut()?;
        // Connected, and not just waiting for somebody or done.
        let states = (1u32 << 1 | 1 << 4 | 1 << 5 | 1 << 8 | 1 << 9 | 1 << 11).to_ne_bytes();
        let mut q = vec![0u8; 76];
        if what == TCP {
            // The old question is for both families in one go: TCPDIAG_GETSOCK with the table `tcp_info`.
            q[4] = 18;
            q[19] = 2;
            q[68..72].copy_from_slice(&states);
        } else {
            // SOCK_DIAG_BY_FAMILY
            q.truncate(72);
            q[4] = 20;
            (q[16], q[17]) = (what as u8, libc::IPPROTO_UDP as u8);
            q[20..24].copy_from_slice(&states);
        }
        q[0] = q.len() as u8;
        q[6..8].copy_from_slice(&((libc::NLM_F_REQUEST | libc::NLM_F_DUMP) as u16).to_ne_bytes());
        line.write_all(&q).ok()?;
        buf.resize(buf.len().max(64 << 10), 0);
        let mut all = vec![];
        loop {
            let n = line.read(buf).ok()?;
            if messages(&buf[..n], &mut all) || n == 0 {
                return Some(all);
            }
        }
    }
}

fn u32_at(b: &[u8], at: usize) -> usize {
    b.get(at..at + 4).map_or(0, |b| u32::from_ne_bytes([b[0], b[1], b[2], b[3]]) as usize)
}
fn u16_at(b: &[u8], at: usize) -> usize {
    b.get(at..at + 2).map_or(0, |b| u16::from_ne_bytes([b[0], b[1]]) as usize)
}
/// True at the end of the list.
fn messages(mut b: &[u8], all: &mut Vec<One>) -> bool {
    while b.len() >= 16 {
        let len = u32_at(b, 0);
        if len < 16 || len > b.len() || matches!(u16_at(b, 4) as i32, libc::NLMSG_DONE | libc::NLMSG_ERROR) {
            return true;
        }
        all.extend(one(&b[16..len]));
        b = &b[len.next_multiple_of(4).min(b.len())..];
    }
    false
}
/// `struct inet_diag_msg`, and after it the tables that were asked for.
fn one(m: &[u8]) -> Option<One> {
    if m.len() < 72 {
        return None;
    }
    let (from, to) = (&m[8..24], &m[24..40]);
    let home = match m[0] as i32 {
        libc::AF_INET => to[0] == 127,
        _ => to[..15] == [0; 15] && to[15] == 1 || to[..13] == [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 255, 255, 127],
    } || from == to;
    let mut o = One { file: u32_at(m, 68) as u64, home, bytes: None };
    let mut rest = &m[72..];
    while rest.len() >= 4 {
        let len = u16_at(rest, 0);
        if len < 4 || len > rest.len() {
            break;
        }
        // `struct tcp_info`: what the other side has confirmed, and what came from it.
        if let (2, Some(i)) = (u16_at(rest, 2), rest[4..len].get(120..136)) {
            let n = |at: usize| u64::from_ne_bytes(i[at..at + 8].try_into().unwrap_or_default());
            o.bytes = Some(n(0).saturating_add(n(8)));
        }
        rest = &rest[len.next_multiple_of(4).min(rest.len())..];
    }
    // Those without a file have been let go of already.
    (o.file != 0).then_some(o)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(to: [u8; 4], file: u32, sent: u64, got: u64) -> Vec<u8> {
        let mut m = vec![0u8; 16 + 72 + 4 + 136];
        let len = m.len() as u32;
        m[..4].copy_from_slice(&len.to_ne_bytes());
        m[4] = 20;
        m[16] = libc::AF_INET as u8;
        m[24..28].copy_from_slice(&[10, 0, 0, 2]);
        m[40..44].copy_from_slice(&to);
        m[84..88].copy_from_slice(&file.to_ne_bytes());
        m[88..90].copy_from_slice(&140u16.to_ne_bytes());
        m[90] = 2;
        m[212..220].copy_from_slice(&sent.to_ne_bytes());
        m[220..228].copy_from_slice(&got.to_ne_bytes());
        m
    }
    #[test]
    fn lists_of_connections() {
        let mut b = message([192, 0, 2, 7], 41, 1000, 500);
        b.extend(message([127, 0, 0, 1], 42, 9, 9));
        b.extend(message([192, 0, 2, 7], 0, 9, 9));
        let mut all = vec![];
        assert!(!messages(&b, &mut all), "more may come");
        assert_eq!(all, [One { file: 41, home: false, bytes: Some(1500) }, One { file: 42, home: true, bytes: Some(18) }]);
        let mut end = vec![20, 0, 0, 0, 3, 0, 2, 0];
        end.resize(20, 0);
        assert!(messages(&end, &mut all) && messages(&[255; 40], &mut all), "the end, and nonsense");
    }
    #[test]
    fn the_kernel_answers() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut a = std::net::TcpStream::connect(server.local_addr().unwrap()).unwrap();
        let (mut b, _) = server.accept().unwrap();
        a.write_all(&[7; 5000]).unwrap();
        b.read_exact(&mut [0; 5000]).unwrap();
        let file = std::fs::read_link(format!("/proc/self/fd/{}", std::os::fd::AsRawFd::as_raw_fd(&b))).unwrap();
        let file: u64 = file.to_str().unwrap().trim_matches(|c: char| !c.is_ascii_digit()).parse().unwrap();
        let all = Reader::new().ask(TCP, &mut vec![]).unwrap();
        let one = all.iter().find(|o| o.file == file).unwrap();
        assert!(one.home && one.bytes.is_some_and(|b| (5000..5010).contains(&b)), "{one:?}");
    }
}
