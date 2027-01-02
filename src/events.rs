//! Server-sent events: an answer that stays open and is read as it comes. Each stream has a
//! thread of its own, like a WebSocket, and tells the page what it hears in the same way.

use crate::socket::{dial, Said, Say, Wire};
use std::io::{ErrorKind, Read, Write};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;
use url::Url;

/// Why there is no stream: the server's refusal is final, a failure to reach it is not.
enum Refused {
    Final(String),
    ForNow(String),
}

/// The body of the answer as it arrives, perhaps in chunks.
struct Body {
    raw: Vec<u8>,
    chunked: bool,
    /// How much of the chunk at hand is still to come, and whether the line break after it is.
    left: usize,
    after: bool,
    /// How much is still to come when the server said how long the body is.
    length: Option<usize>,
    done: bool,
}

impl Body {
    /// What has arrived of the body since the last time.
    fn take(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        if !self.chunked {
            let n = self.length.map_or(self.raw.len(), |l| l.min(self.raw.len()));
            out.extend(self.raw.drain(..n));
            if let Some(l) = &mut self.length {
                *l -= n;
                self.done = *l == 0;
            }
            return out;
        }
        loop {
            if self.left > 0 {
                let n = self.left.min(self.raw.len());
                if n == 0 {
                    break;
                }
                out.extend(self.raw.drain(..n));
                self.left -= n;
                self.after = self.left == 0;
                continue;
            }
            if self.after {
                if self.raw.len() < 2 {
                    break;
                }
                self.raw.drain(..2);
                self.after = false;
            }
            let Some(i) = self.raw.windows(2).position(|w| w == b"\r\n") else { break };
            let size = usize::from_str_radix(String::from_utf8_lossy(&self.raw[..i]).split(';').next().unwrap_or("").trim(), 16);
            self.raw.drain(..i + 2);
            match size {
                Ok(n) if n > 0 => self.left = n,
                _ => {
                    self.done = true;
                    break;
                }
            }
        }
        out
    }
}

/// Ask for the stream, following the server to where it is, and read the head of the answer.
fn open(mut url: Url, asker: &crate::net::Net, last: &str, credentials: bool) -> Result<(Box<dyn Wire>, Body, Url), Refused> {
    let (mut same, origin) = (true, asker.origin());
    for _ in 0..20 {
        let secure = url.scheme() == "https";
        if !secure && url.scheme() != "http" {
            return Err(Refused::Final("not an address of the web".into()));
        }
        let host = url.host_str().ok_or_else(|| Refused::Final("no host".into()))?.to_string();
        same &= asker.owns(&url);
        let (cross, part) = (asker.crosses(&url), asker.among(&url));
        let mut wire = dial(&url, secure).map_err(Refused::ForNow)?;
        let target = format!("{}{}", url.path(), url.query().map(|q| format!("?{q}")).unwrap_or_default());
        let place = url.port().map_or(host.clone(), |p| format!("{host}:{p}"));
        let mut ask = format!("GET {target} HTTP/1.1\r\nHost: {place}\r\nAccept: text/event-stream\r\nCache-Control: no-cache\r\nUser-Agent: {}\r\n", crate::net::USER_AGENT);
        if !same {
            ask += &format!("Origin: {origin}\r\n");
        }
        if !last.is_empty() {
            ask += &format!("Last-Event-ID: {last}\r\n");
        }
        let with_cookies = same || (credentials && !asker.opaque);
        let cookies = if with_cookies { crate::cookies::header_in(&url, cross, false, part.as_deref()) } else { String::new() };
        if !cookies.is_empty() {
            ask += &format!("Cookie: {cookies}\r\n");
        }
        ask += "\r\n";
        // (The socket is asked for by itself: what is read from holds it.)
        let tcp = wire.tcp().try_clone().ok();
        wire.write_all(ask.as_bytes()).and_then(|_| wire.flush()).map_err(|e| Refused::ForNow(e.to_string()))?;
        let mut got = Vec::new();
        let mut buf = [0u8; 2048];
        let end = loop {
            if let Some(i) = got.windows(4).position(|w| w == b"\r\n\r\n") {
                break i;
            }
            let n = crate::halt::waiting(tcp.as_ref(), || wire.read(&mut buf)).map_err(|e| Refused::ForNow(e.to_string()))?;
            if n == 0 || got.len() > 65536 {
                return Err(Refused::ForNow("the server did not answer".into()));
            }
            got.extend_from_slice(&buf[..n]);
        };
        let head = String::from_utf8_lossy(&got[..end]).to_string();
        let mut lines = head.split("\r\n");
        let status: u16 = lines.next().and_then(|l| l.split(' ').nth(1)).and_then(|s| s.parse().ok()).unwrap_or(0);
        let (mut kind, mut location, mut allowed, mut allows_credentials) = (String::new(), None, String::new(), false);
        let mut body = Body { raw: got[end + 4..].to_vec(), chunked: false, left: 0, after: false, length: None, done: false };
        for (k, v) in lines.filter_map(|l| l.split_once(':')) {
            let v = v.trim();
            match k.trim().to_ascii_lowercase().as_str() {
                "content-type" => kind = v.to_ascii_lowercase(),
                "location" => location = Some(v.to_string()),
                "transfer-encoding" => body.chunked = v.to_ascii_lowercase().contains("chunked"),
                "content-length" => body.length = v.parse().ok(),
                "access-control-allow-origin" => allowed = v.to_string(),
                "access-control-allow-credentials" => allows_credentials = v == "true",
                "set-cookie" if with_cookies => crate::cookies::set_in(&url, v, cross, part.as_deref()),
                _ => {}
            }
        }
        match status {
            301 | 302 | 303 | 307 | 308 => {
                url = location.and_then(|l| url.join(&l).ok()).ok_or_else(|| Refused::Final("sent on to nowhere".into()))?;
                continue;
            }
            200 => {}
            // The server may be back later, but not with another answer to this.
            _ => return Err(Refused::Final(format!("the server answered {status}"))),
        }
        if kind.split(';').next().map(str::trim) != Some("text/event-stream") {
            return Err(Refused::Final("not a stream of events".into()));
        }
        if !same && !(if credentials { allowed == origin && allows_credentials } else { allowed == "*" || allowed == origin }) {
            return Err(Refused::Final("another origin, which does not allow it".into()));
        }
        return Ok((wire, body, url));
    }
    Err(Refused::Final("sent on too many times".into()))
}

/// Hold a stream until either side is done with it. Before it opens, an end with the code 1006
/// says there is none, for good if not `clean`; after, any end may be followed by another try.
pub fn run(url: Url, asker: crate::net::Net, last: String, credentials: bool, orders: Receiver<Say>, tell: impl Fn(Said)) {
    let (mut wire, mut body, url) = match open(url, &asker, &last, credentials) {
        Ok(o) => o,
        Err(Refused::Final(why)) => return tell(Said::Closed(1006, why, false)),
        Err(Refused::ForNow(why)) => return tell(Said::Closed(1006, why, true)),
    };
    // Between looking for the order to stop, wait this long for something to arrive.
    let _ = wire.tcp().set_read_timeout(Some(Duration::from_millis(15)));
    tell(Said::Open(url.to_string(), String::new()));
    let mut text: Vec<u8> = Vec::new();
    let mut chunk = vec![0u8; 16384];
    loop {
        match orders.try_recv() {
            Ok(_) => return tell(Said::Closed(1000, String::new(), true)),
            // The page is gone.
            Err(TryRecvError::Disconnected) => return,
            Err(TryRecvError::Empty) => {}
        }
        text.extend(body.take());
        // A character may arrive in pieces: what is not whole yet waits for the rest.
        loop {
            let whole = match std::str::from_utf8(&text) {
                Ok(_) => text.len(),
                Err(e) => e.valid_up_to() + e.error_len().unwrap_or(0),
            };
            if whole == 0 {
                break;
            }
            tell(Said::Text(String::from_utf8_lossy(&text[..whole]).into_owned()));
            text.drain(..whole);
        }
        if body.done {
            return tell(Said::Closed(1001, String::new(), true));
        }
        match wire.read(&mut chunk) {
            Ok(0) => return tell(Said::Closed(1001, String::new(), true)),
            Ok(n) => body.raw.extend_from_slice(&chunk[..n]),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => {}
            Err(_) => return tell(Said::Closed(1001, String::new(), true)),
        }
    }
}
