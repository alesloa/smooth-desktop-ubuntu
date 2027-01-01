//! Fetching documents, and new versions of the program.
use crate::{Error, Result};
use gio::prelude::*;
use std::io::Read;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use ureq::tls::{parse_pem, Certificate, PemItem, RootCerts, TlsConfig};

const LIMIT: usize = 8 << 20;

pub fn get(url: &str) -> Result<String> {
    fetch(url, LIMIT, |_| {}).map(|b| String::from_utf8_lossy(&b).into_owned())
}
/// The server has answered that there is no such thing.
pub fn missing(e: &Error) -> bool {
    *e == status(404)
}
fn status(code: u16) -> Error {
    Error(format!("HTTP {code}"))
}

/// Those the computer trusts, which may be more than the usual ones, as in a company.
fn trusted() -> RootCerts {
    static ALL: OnceLock<Arc<Vec<Certificate<'static>>>> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        let text = std::fs::read("/etc/ssl/certs/ca-certificates.crt").unwrap_or_default();
        let one = |i| if let Ok(PemItem::Certificate(c)) = i { Some(c) } else { None };
        Arc::new(parse_pem(&text).filter_map(one).collect())
    });
    if all.is_empty() {
        RootCerts::WebPki
    } else {
        RootCerts::Specific(all.clone())
    }
}
/// The way out that the settings of the desktop name for an address, if it is not the direct one.
fn proxy(url: &str) -> Option<ureq::Proxy> {
    let all = gio::ProxyResolver::default().lookup(url, gio::Cancellable::NONE).ok()?;
    all.first().filter(|p| *p != "direct://").and_then(|p| ureq::Proxy::new(p).ok())
}

/// Not more than about `limit` bytes. `so_far` hears how many there are.
pub fn fetch(url: &str, limit: usize, mut so_far: impl FnMut(usize)) -> Result<Vec<u8>> {
    let wrong = |e: ureq::Error| if let ureq::Error::StatusCode(c) = e { status(c) } else { Error(e.to_string()) };
    let secs = |n| Some(Duration::from_secs(n));
    let agent = ureq::Agent::config_builder()
        // Nothing the shell fetches has a reason to travel unencrypted.
        .https_only(true)
        .user_agent(concat!("Smooth/", env!("CARGO_PKG_VERSION")))
        .proxy(if url.starts_with("https://") { proxy(url) } else { None })
        .tls_config(TlsConfig::builder().root_certs(trusted()).build())
        .timeout_resolve(secs(5))
        .timeout_connect(secs(5))
        .timeout_send_request(secs(5))
        .timeout_recv_response(secs(10))
        // For each piece, not for all of them: a new version takes as long as it takes.
        .timeout_per_read(secs(10))
        .build()
        .new_agent();
    let r = agent.get(url).call().map_err(wrong)?;
    if r.status() != 200 {
        return Err(status(r.status().as_u16()));
    }
    // One piece more than allowed may come, so the reader itself must not stop earlier.
    let mut from = r.into_body().into_with_config().limit(u64::MAX).reader();
    let mut out = vec![];
    let mut b = [0u8; 16384];
    loop {
        let n = from.read(&mut b)?;
        if n == 0 || out.len() > limit {
            break;
        }
        out.extend_from_slice(&b[..n]);
        so_far(out.len());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_missing_path_is_the_root() {
        let path = |s: &str| s.parse::<ureq::http::Uri>().unwrap().path_and_query().map(|p| p.to_string());
        assert_eq!(path("https://a.example?ics=1").as_deref(), Some("/?ics=1"));
        assert_eq!(path("https://a.example:8443/a/b?x=1#frag").as_deref(), Some("/a/b?x=1"), "what follows # is never sent");
    }
    #[test]
    fn only_https_is_fetched() {
        assert!(fetch("http://example.com/a", 10, |_| {}).is_err());
        assert!(fetch("", 10, |_| {}).is_err());
    }
    #[test]
    fn knows_when_there_is_no_such_thing() {
        assert!(missing(&status(404)) && !missing(&status(500)) && !missing(&Error::new("no network")));
    }
}
