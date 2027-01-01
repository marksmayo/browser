//! WebSocket connections. Each has a thread of its own that talks to the server and passes on
//! what it says.

use ring::rand::SecureRandom;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};
use url::Url;

pub enum Said {
    /// Connected; the protocol the server chose.
    Open(String),
    Text(String),
    Bytes(Vec<u8>),
    /// Over: the code, the reason, and whether both sides agreed on it.
    Closed(u16, String, bool),
}

pub enum Say {
    Text(String),
    Bytes(Vec<u8>),
    Close(u16, String),
}

pub(crate) trait Wire: Read + Write + Send {
    fn tcp(&self) -> &TcpStream;
}
impl Wire for TcpStream {
    fn tcp(&self) -> &TcpStream {
        self
    }
}
impl Wire for rustls::StreamOwned<rustls::ClientConnection, TcpStream> {
    fn tcp(&self) -> &TcpStream {
        &self.sock
    }
}

const LARGEST: usize = 64 * 1024 * 1024;

fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    let _ = ring::rand::SystemRandom::new().fill(&mut b);
    b
}

pub fn base64(bytes: &[u8]) -> String {
    const SET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            out.push(if i <= c.len() { SET[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
    out
}

/// Reach the server of an address, over TLS if `secure`.
pub(crate) fn dial(url: &Url, secure: bool) -> Result<Box<dyn Wire>, String> {
    let host = url.host_str().ok_or("no host")?;
    let port = url.port().unwrap_or(if secure { 443 } else { 80 });
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    let mut tcp = Err("no address".to_string());
    for a in (bare, port).to_socket_addrs().map_err(|e| e.to_string())? {
        tcp = TcpStream::connect_timeout(&a, Duration::from_secs(10)).map_err(|e| e.to_string());
        if tcp.is_ok() {
            break;
        }
    }
    let tcp = tcp?;
    let _ = tcp.set_nodelay(true);
    let _ = tcp.set_read_timeout(Some(Duration::from_secs(15)));
    let _ = tcp.set_write_timeout(Some(Duration::from_secs(15)));
    Ok(if secure {
        let roots = crate::net::roots();
        // Marked as old for its lack of post-quantum key exchange; the other provider needs a C compiler and NASM.
        #[allow(deprecated)]
        let config = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()
            .map_err(|e| e.to_string())?
            .with_root_certificates(roots)
            .with_no_client_auth();
        let name = rustls::pki_types::ServerName::try_from(bare.to_string()).map_err(|e| e.to_string())?;
        Box::new(rustls::StreamOwned::new(rustls::ClientConnection::new(Arc::new(config), name).map_err(|e| e.to_string())?, tcp))
    } else {
        Box::new(tcp)
    })
}

fn connect(url: &Url, asker: &crate::net::Net, protocols: &str) -> Result<(Box<dyn Wire>, String, Vec<u8>), String> {
    let host = url.host_str().ok_or("no host")?;
    let secure = url.scheme() == "wss";
    let mut wire = dial(url, secure)?;
    // Cookies are kept by the addresses of pages.
    let mut page = url.clone();
    let _ = page.set_scheme(if secure { "https" } else { "http" });
    let (origin, cross, part) = (asker.origin(), asker.crosses(&page), asker.among(&page));
    let key = base64(&random::<16>());
    let target = format!("{}{}", url.path(), url.query().map(|q| format!("?{q}")).unwrap_or_default());
    let place = url.port().map_or(host.to_string(), |p| format!("{host}:{p}"));
    let mut ask = format!("GET {target} HTTP/1.1\r\nHost: {place}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\nOrigin: {origin}\r\nUser-Agent: {}\r\n", crate::net::USER_AGENT);
    if !protocols.is_empty() {
        ask += &format!("Sec-WebSocket-Protocol: {protocols}\r\n");
    }
    let cookies = if asker.opaque { String::new() } else { crate::cookies::header_in(&page, cross, false, part.as_deref()) };
    if !cookies.is_empty() {
        ask += &format!("Cookie: {cookies}\r\n");
    }
    ask += "\r\n";
    wire.write_all(ask.as_bytes()).and_then(|_| wire.flush()).map_err(|e| e.to_string())?;
    let mut got = Vec::new();
    let mut buf = [0u8; 2048];
    let end = loop {
        if let Some(i) = got.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        let n = wire.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 || got.len() > 65536 {
            return Err("the server did not answer the handshake".into());
        }
        got.extend_from_slice(&buf[..n]);
    };
    let head = String::from_utf8_lossy(&got[..end]).to_string();
    let mut lines = head.split("\r\n");
    if lines.next().and_then(|l| l.split(' ').nth(1)) != Some("101") {
        return Err("the server refused the connection".into());
    }
    let (mut accept, mut protocol) = (String::new(), String::new());
    for (k, v) in lines.filter_map(|l| l.split_once(':')) {
        match k.trim().to_ascii_lowercase().as_str() {
            "sec-websocket-accept" => accept = v.trim().to_string(),
            "sec-websocket-protocol" => protocol = v.trim().to_string(),
            "set-cookie" if !asker.opaque => crate::cookies::set_in(&page, v.trim(), cross, part.as_deref()),
            _ => {}
        }
    }
    let want = ring::digest::digest(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes());
    if accept != base64(want.as_ref()) || (!protocol.is_empty() && !protocols.split(',').any(|p| p.trim() == protocol)) {
        return Err("the server's handshake is wrong".into());
    }
    Ok((wire, protocol, got[end + 4..].to_vec()))
}

fn send(wire: &mut dyn Wire, op: u8, data: &[u8]) -> std::io::Result<()> {
    let mut f = vec![0x80 | op];
    match data.len() {
        n @ 0..=125 => f.push(0x80 | n as u8),
        n @ 126..=65535 => {
            f.push(0x80 | 126);
            f.extend((n as u16).to_be_bytes());
        }
        n => {
            f.push(0x80 | 127);
            f.extend((n as u64).to_be_bytes());
        }
    }
    let mask = random::<4>();
    f.extend(mask);
    f.extend(data.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
    wire.write_all(&f)?;
    wire.flush()
}

/// The first whole frame in `buf`, taken out of it: whether it ends a message, what it is, and its data.
fn frame(buf: &mut Vec<u8>) -> Result<Option<(bool, u8, Vec<u8>)>, u16> {
    if buf.len() < 2 {
        return Ok(None);
    }
    let (a, b) = (buf[0], buf[1]);
    // Extensions were not agreed on, and servers do not mask.
    if a & 0x70 != 0 || b & 0x80 != 0 {
        return Err(1002);
    }
    let (len, at) = match b & 0x7f {
        126 if buf.len() < 4 => return Ok(None),
        126 => (u16::from_be_bytes([buf[2], buf[3]]) as u64, 4),
        127 if buf.len() < 10 => return Ok(None),
        127 => (u64::from_be_bytes(buf[2..10].try_into().unwrap()), 10),
        n => (n as u64, 2),
    };
    if len > LARGEST as u64 {
        return Err(1009);
    }
    let end = at + len as usize;
    if buf.len() < end {
        return Ok(None);
    }
    let data = buf[at..end].to_vec();
    buf.drain(..end);
    Ok(Some((a & 0x80 != 0, a & 0x0f, data)))
}

/// Hold a connection until either side is done with it.
pub fn run(url: Url, asker: crate::net::Net, protocols: String, orders: Receiver<Say>, tell: impl Fn(Said)) {
    let (mut wire, protocol, mut buf) = match connect(&url, &asker, &protocols) {
        Ok(c) => c,
        Err(e) => return tell(Said::Closed(1006, e, false)),
    };
    // Between looking for something to send, wait this long for something to arrive.
    let _ = wire.tcp().set_read_timeout(Some(Duration::from_millis(15)));
    tell(Said::Open(protocol));
    let mut message: Option<(u8, Vec<u8>)> = None;
    let mut closing: Option<Instant> = None;
    let mut chunk = vec![0u8; 16384];
    let mut heard = false;
    loop {
        loop {
            let sent = match orders.try_recv() {
                Ok(Say::Text(t)) if closing.is_none() => send(&mut *wire, 1, t.as_bytes()),
                Ok(Say::Bytes(b)) if closing.is_none() => send(&mut *wire, 2, &b),
                Ok(Say::Close(code, why)) if closing.is_none() => {
                    closing = Some(Instant::now());
                    let mut data = Vec::new();
                    if code != 1005 {
                        data.extend(code.to_be_bytes());
                        data.extend(why.as_bytes());
                    }
                    send(&mut *wire, 8, &data)
                }
                Ok(_) => Ok(()),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    // The page is gone.
                    let _ = send(&mut *wire, 8, &1001u16.to_be_bytes());
                    return;
                }
            };
            if sent.is_err() {
                return tell(Said::Closed(1006, String::new(), false));
            }
        }
        if closing.is_some_and(|t| t.elapsed() > Duration::from_secs(5)) {
            return tell(Said::Closed(1006, String::new(), false));
        }
        // The answer to the handshake may have brought the first frames along.
        if heard || buf.is_empty() {
            match wire.read(&mut chunk) {
                Ok(0) => return tell(Said::Closed(1006, String::new(), false)),
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => continue,
                Err(_) => return tell(Said::Closed(1006, String::new(), false)),
            }
        }
        heard = true;
        let fault = loop {
            let (last, op, data) = match frame(&mut buf) {
                Ok(Some(f)) => f,
                Ok(None) => break None,
                Err(code) => break Some(code),
            };
            match op {
                0..=2 => {
                    match (&mut message, op) {
                        (Some((_, m)), 0) => m.extend_from_slice(&data),
                        (None, 1 | 2) => message = Some((op, data)),
                        _ => break Some(1002),
                    }
                    if message.as_ref().is_some_and(|m| m.1.len() > LARGEST) {
                        break Some(1009);
                    }
                    if !last {
                        continue;
                    }
                    match message.take() {
                        Some((1, m)) => match String::from_utf8(m) {
                            Ok(t) => tell(Said::Text(t)),
                            Err(_) => break Some(1007),
                        },
                        Some((_, m)) => tell(Said::Bytes(m)),
                        None => {}
                    }
                }
                8 => {
                    let code = if data.len() >= 2 { u16::from_be_bytes([data[0], data[1]]) } else { 1005 };
                    let why = String::from_utf8_lossy(data.get(2..).unwrap_or(&[])).to_string();
                    if closing.is_none() {
                        let _ = send(&mut *wire, 8, &data[..data.len().min(2)]);
                    }
                    return tell(Said::Closed(code, why, true));
                }
                9 => {
                    if send(&mut *wire, 10, &data).is_err() {
                        break Some(1006);
                    }
                }
                10 => {}
                _ => break Some(1002),
            }
        };
        if let Some(code) = fault {
            let _ = send(&mut *wire, 8, &code.to_be_bytes());
            return tell(Said::Closed(1006, String::new(), false));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_as_the_rfc_has_it() {
        for (plain, coded) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg=="), ("fooba", "Zm9vYmE="), ("foobar", "Zm9vYmFy")] {
            assert_eq!(base64(plain.as_bytes()), coded);
        }
        assert_eq!(base64(&[0xfb, 0xff, 0xbf]), "+/+/");
        assert_eq!(base64(&[0, 0, 0, 255]), "AAAA/w==");
        // The handshake's worked example from RFC 6455: the key, the fixed text, SHA-1, base64.
        let digest = ring::digest::digest(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, b"dGhlIHNhbXBsZSBub25jZQ==258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
        assert_eq!(base64(digest.as_ref()), "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
        // And it is what the reader in `net` reads back.
        let bytes: Vec<u8> = (0..=255).collect();
        assert_eq!(crate::net::base64_decode(&base64(&bytes)), bytes);
    }

    #[test]
    fn frames_are_taken_from_what_has_arrived() {
        // The examples of RFC 6455, 5.7: "Hello" whole, and in two parts.
        let mut buf = vec![0x81, 0x05, b'H', b'e', b'l', b'l', b'o'];
        assert_eq!(frame(&mut buf), Ok(Some((true, 1, b"Hello".to_vec()))));
        assert!(buf.is_empty());
        let mut buf = vec![0x01, 0x03, b'H', b'e', b'l', 0x80, 0x02, b'l', b'o', 0x89];
        assert_eq!(frame(&mut buf), Ok(Some((false, 1, b"Hel".to_vec()))));
        assert_eq!(frame(&mut buf), Ok(Some((true, 0, b"lo".to_vec()))));
        // What is left is the start of the next, which has not all come yet.
        assert_eq!(buf, [0x89]);
        assert_eq!(frame(&mut buf), Ok(None));
        buf.push(0x00);
        assert_eq!(frame(&mut buf), Ok(Some((true, 9, Vec::new()))));
        assert_eq!(frame(&mut Vec::new()), Ok(None));
        // A frame is not taken until all of it is there.
        let mut buf = vec![0x82, 0x04, 1, 2, 3];
        assert_eq!(frame(&mut buf), Ok(None));
        assert_eq!(buf.len(), 5);
        buf.push(4);
        assert_eq!(frame(&mut buf), Ok(Some((true, 2, vec![1, 2, 3, 4]))));
    }

    #[test]
    fn longer_frames_say_their_length_in_more_bytes() {
        let mut buf = vec![0x82, 125];
        buf.extend(vec![7u8; 125]);
        assert_eq!(frame(&mut buf).unwrap().unwrap().2.len(), 125);
        // 126 means the next two bytes are the length, 127 the next eight.
        let mut buf = vec![0x82, 126, 0x01];
        assert_eq!(frame(&mut buf), Ok(None));
        buf.extend([0x00]);
        buf.extend(vec![7u8; 255]);
        assert_eq!(frame(&mut buf), Ok(None));
        buf.push(8);
        let (fin, op, data) = frame(&mut buf).unwrap().unwrap();
        assert_eq!((fin, op, data.len(), data[255]), (true, 2, 256, 8));
        let mut buf = vec![0x82, 127, 0, 0, 0, 0, 0, 1, 0];
        assert_eq!(frame(&mut buf), Ok(None));
        buf.push(0);
        buf.extend(vec![9u8; 65536]);
        assert_eq!(frame(&mut buf).unwrap().unwrap().2.len(), 65536);
        assert!(buf.is_empty());
    }

    #[test]
    fn frames_that_break_the_rules_end_the_connection() {
        // A server does not mask, and no extension was agreed to that could set the reserved bits.
        assert_eq!(frame(&mut vec![0x81, 0x85, 1, 2, 3, 4, 5, 6, 7, 8, 9]), Err(1002));
        for reserved in [0x40, 0x20, 0x10] {
            assert_eq!(frame(&mut vec![0x81 | reserved, 0x00]), Err(1002));
        }
        // Too big to take, said before any of it is read.
        let mut huge = vec![0x82, 127];
        huge.extend((LARGEST as u64 + 1).to_be_bytes());
        assert_eq!(frame(&mut huge), Err(1009));
        let mut huge = vec![0x82, 127];
        huge.extend(u64::MAX.to_be_bytes());
        assert_eq!(frame(&mut huge), Err(1009));
    }

    /// What `send` writes, kept.
    struct Kept(Vec<u8>, TcpStream);
    impl std::io::Read for Kept {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Ok(0)
        }
    }
    impl std::io::Write for Kept {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    impl Wire for Kept {
        fn tcp(&self) -> &TcpStream {
            &self.1
        }
    }

    #[test]
    fn what_is_sent_is_masked_and_reads_back() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut wire = Kept(Vec::new(), TcpStream::connect(listener.local_addr().unwrap()).unwrap());
        for len in [0usize, 5, 125, 126, 65535, 65536] {
            let data: Vec<u8> = (0..len).map(|i| (i * 7) as u8).collect();
            wire.0.clear();
            send(&mut wire, 2, &data).unwrap();
            let sent = &wire.0;
            // A client's frame is whole, of the kind asked, and always masked.
            assert_eq!(sent[0], 0x82);
            assert_eq!(sent[1] & 0x80, 0x80);
            let (said, at) = match sent[1] & 0x7f {
                126 => (u16::from_be_bytes([sent[2], sent[3]]) as usize, 4),
                127 => (u64::from_be_bytes(sent[2..10].try_into().unwrap()) as usize, 10),
                n => (n as usize, 2),
            };
            assert_eq!(said, len);
            // The shortest way of saying the length is the one used.
            assert_eq!(at, if len <= 125 { 2 } else if len <= 65535 { 4 } else { 10 });
            let mask = &sent[at..at + 4];
            let back: Vec<u8> = sent[at + 4..].iter().enumerate().map(|(i, b)| b ^ mask[i % 4]).collect();
            assert_eq!(back, data);
        }
    }
}
