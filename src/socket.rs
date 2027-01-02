//! WebSocket connections. Each has a thread of its own that talks to the server and passes on
//! what it says.

use ring::rand::SecureRandom;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};
use url::Url;

mod packed;

pub enum Said {
    /// Connected; the protocol the server chose, and the extensions it agreed to.
    Open(String, String),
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

/// How much of what a server said has not reached the page yet, in bytes. While that is more than one message
/// may be, no more is read: a few bytes of what is packed may become a thousand times as many.
pub type Owed = Arc<AtomicUsize>;

/// What a message counts for in that. (Very short ones take room too.)
pub fn weight(said: &Said) -> usize {
    64 + match said {
        Said::Text(t) => t.len(),
        Said::Bytes(b) => b.len(),
        _ => 0,
    }
}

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

/// A connection that a server agreed to.
struct Line {
    wire: Box<dyn Wire>,
    protocol: String,
    /// The extensions in use, in the server's words.
    extensions: String,
    packer: Option<packed::Packer>,
    /// What came with the answer.
    rest: Vec<u8>,
}

fn connect(url: &Url, asker: &crate::net::Net, protocols: &str) -> Result<Line, String> {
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
    let mut ask = format!("GET {target} HTTP/1.1\r\nHost: {place}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Extensions: {}\r\nOrigin: {origin}\r\nUser-Agent: {}\r\n", packed::OFFER, crate::net::USER_AGENT);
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
    let (mut accept, mut protocol, mut agreed) = (String::new(), String::new(), Vec::new());
    for (k, v) in lines.filter_map(|l| l.split_once(':')) {
        match k.trim().to_ascii_lowercase().as_str() {
            "sec-websocket-accept" => accept = v.trim().to_string(),
            "sec-websocket-protocol" => protocol = v.trim().to_string(),
            "sec-websocket-extensions" => agreed.push(v.trim()),
            "set-cookie" if !asker.opaque => crate::cookies::set_in(&page, v.trim(), cross, part.as_deref()),
            _ => {}
        }
    }
    let want = ring::digest::digest(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes());
    if accept != base64(want.as_ref()) || (!protocol.is_empty() && !protocols.split(',').any(|p| p.trim() == protocol)) {
        return Err("the server's handshake is wrong".into());
    }
    let packer = packed::Packer::agreed(&agreed)?;
    Ok(Line { wire, protocol, extensions: agreed.concat(), packer, rest: got[end + 4..].to_vec() })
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

/// The bit beside the kind of a frame that says that the message it begins is packed.
const PACKED: u8 = 0x40;

/// The first whole frame in `buf`, taken out of it: whether it ends a message, what it is, and its data.
/// `packs` if it was agreed that messages may be packed.
fn frame(buf: &mut Vec<u8>, packs: bool) -> Result<Option<(bool, u8, Vec<u8>)>, u16> {
    if buf.len() < 2 {
        return Ok(None);
    }
    let (a, b) = (buf[0], buf[1]);
    // No other extension was agreed on, only the first frame of a message says that it is packed, and servers do
    // not mask. What is said about the connection itself is short, and in one piece.
    if a & 0x30 != 0 || (a & PACKED != 0 && !(packs && matches!(a & 0x0f, 1 | 2))) || b & 0x80 != 0 || (a & 0x08 != 0 && (a & 0x80 == 0 || b & 0x7f > 125)) {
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
    Ok(Some((a & 0x80 != 0, a & (PACKED | 0x0f), data)))
}

/// Send a message, packed if that was agreed.
fn send_message(wire: &mut dyn Wire, packer: &mut Option<packed::Packer>, op: u8, data: &[u8]) -> std::io::Result<()> {
    match packer.as_mut().and_then(|p| p.pack(data)) {
        Some(less) => send(wire, op | PACKED, &less),
        None => send(wire, op, data),
    }
}

/// Hold a connection until either side is done with it. What is told is added to `owed`.
pub fn run(url: Url, asker: crate::net::Net, protocols: String, orders: Receiver<Say>, owed: Owed, tell: impl Fn(Said)) {
    let tell = |said: Said| {
        owed.fetch_add(weight(&said), Ordering::SeqCst);
        tell(said);
    };
    let Line { mut wire, protocol, extensions, mut packer, rest: mut buf } = match connect(&url, &asker, &protocols) {
        Ok(c) => c,
        Err(e) => return tell(Said::Closed(1006, e, false)),
    };
    // Between looking for something to send, wait this long for something to arrive.
    let _ = wire.tcp().set_read_timeout(Some(Duration::from_millis(15)));
    tell(Said::Open(protocol, extensions));
    let mut message: Option<(u8, Vec<u8>)> = None;
    let mut closing: Option<Instant> = None;
    let mut chunk = vec![0u8; 16384];
    let mut heard = false;
    loop {
        loop {
            let sent = match orders.try_recv() {
                Ok(Say::Text(t)) if closing.is_none() => send_message(&mut *wire, &mut packer, 1, t.as_bytes()),
                Ok(Say::Bytes(b)) if closing.is_none() => send_message(&mut *wire, &mut packer, 2, &b),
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
        if owed.load(Ordering::SeqCst) > LARGEST {
            std::thread::sleep(Duration::from_millis(15));
            continue;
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
            let (last, op, data) = match frame(&mut buf, packer.is_some()) {
                Ok(Some(f)) => f,
                Ok(None) => break None,
                Err(code) => break Some(code),
            };
            match op & !PACKED {
                0..=2 => {
                    match (&mut message, op) {
                        (Some((_, m)), 0) => m.extend_from_slice(&data),
                        (None, 1..) => message = Some((op, data)),
                        _ => break Some(1002),
                    }
                    if message.as_ref().is_some_and(|m| m.1.len() > LARGEST) {
                        break Some(1009);
                    }
                    if !last {
                        continue;
                    }
                    let whole = match (message.take(), &mut packer) {
                        (Some((op, m)), Some(p)) if op & PACKED != 0 => match p.unpack(m, LARGEST) {
                            Ok(m) => Some((op & !PACKED, m)),
                            Err(code) => break Some(code),
                        },
                        (m, _) => m,
                    };
                    match whole {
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
        assert_eq!(frame(&mut buf, false), Ok(Some((true, 1, b"Hello".to_vec()))));
        assert!(buf.is_empty());
        let mut buf = vec![0x01, 0x03, b'H', b'e', b'l', 0x80, 0x02, b'l', b'o', 0x89];
        assert_eq!(frame(&mut buf, false), Ok(Some((false, 1, b"Hel".to_vec()))));
        assert_eq!(frame(&mut buf, false), Ok(Some((true, 0, b"lo".to_vec()))));
        // What is left is the start of the next, which has not all come yet.
        assert_eq!(buf, [0x89]);
        assert_eq!(frame(&mut buf, false), Ok(None));
        buf.push(0x00);
        assert_eq!(frame(&mut buf, false), Ok(Some((true, 9, Vec::new()))));
        assert_eq!(frame(&mut Vec::new(), false), Ok(None));
        // A frame is not taken until all of it is there.
        let mut buf = vec![0x82, 0x04, 1, 2, 3];
        assert_eq!(frame(&mut buf, false), Ok(None));
        assert_eq!(buf.len(), 5);
        buf.push(4);
        assert_eq!(frame(&mut buf, false), Ok(Some((true, 2, vec![1, 2, 3, 4]))));
    }

    #[test]
    fn longer_frames_say_their_length_in_more_bytes() {
        let mut buf = vec![0x82, 125];
        buf.extend(vec![7u8; 125]);
        assert_eq!(frame(&mut buf, false).unwrap().unwrap().2.len(), 125);
        // 126 means the next two bytes are the length, 127 the next eight.
        let mut buf = vec![0x82, 126, 0x01];
        assert_eq!(frame(&mut buf, false), Ok(None));
        buf.extend([0x00]);
        buf.extend(vec![7u8; 255]);
        assert_eq!(frame(&mut buf, false), Ok(None));
        buf.push(8);
        let (fin, op, data) = frame(&mut buf, false).unwrap().unwrap();
        assert_eq!((fin, op, data.len(), data[255]), (true, 2, 256, 8));
        let mut buf = vec![0x82, 127, 0, 0, 0, 0, 0, 1, 0];
        assert_eq!(frame(&mut buf, false), Ok(None));
        buf.push(0);
        buf.extend(vec![9u8; 65536]);
        assert_eq!(frame(&mut buf, false).unwrap().unwrap().2.len(), 65536);
        assert!(buf.is_empty());
    }

    #[test]
    fn frames_that_break_the_rules_end_the_connection() {
        // A server does not mask, and no extension was agreed to that could set the reserved bits.
        assert_eq!(frame(&mut vec![0x81, 0x85, 1, 2, 3, 4, 5, 6, 7, 8, 9], false), Err(1002));
        for reserved in [0x40, 0x20, 0x10] {
            assert_eq!(frame(&mut vec![0x81 | reserved, 0x00], false), Err(1002));
        }
        // Where messages may be packed, the first frame of one says so, and no other.
        assert_eq!(frame(&mut vec![0xc1, 0x00], true), Ok(Some((true, 0x41, Vec::new()))));
        for bad in [0xc0, 0xc8, 0xc9, 0xca, 0xe1, 0xd1] {
            assert_eq!(frame(&mut vec![bad, 0x00], true), Err(1002), "{bad:x}");
        }
        // A ping is whole, and short.
        assert_eq!(frame(&mut vec![0x09, 0x00], false), Err(1002));
        assert_eq!(frame(&mut vec![0x89, 126, 0, 126], false), Err(1002));
        // Too big to take, said before any of it is read.
        let mut huge = vec![0x82, 127];
        huge.extend((LARGEST as u64 + 1).to_be_bytes());
        assert_eq!(frame(&mut huge, false), Err(1009));
        let mut huge = vec![0x82, 127];
        huge.extend(u64::MAX.to_be_bytes());
        assert_eq!(frame(&mut huge, false), Err(1009));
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

    /// A server that agrees to what `extensions` has, those lines of its answer, and then does as `play` says.
    /// What the page is told comes out at the receiver; what it is given to say goes in at the sender.
    fn with_server(extensions: &str, play: impl FnOnce(&mut TcpStream) + Send + 'static) -> (std::sync::mpsc::Sender<Say>, Receiver<Said>, Owed) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = Url::parse(&format!("ws://{}/", listener.local_addr().unwrap())).unwrap();
        let extensions = extensions.to_string();
        std::thread::spawn(move || {
            let mut stream = listener.accept().unwrap().0;
            let (mut head, mut b) = (Vec::new(), [0u8; 1]);
            while !head.ends_with(b"\r\n\r\n") && stream.read(&mut b).is_ok_and(|n| n == 1) {
                head.push(b[0]);
            }
            let head = String::from_utf8(head).unwrap();
            assert!(head.contains("\r\nSec-WebSocket-Extensions: permessage-deflate; client_max_window_bits\r\n"), "{head}");
            let key = head.lines().find_map(|l| l.strip_prefix("Sec-WebSocket-Key: ")).unwrap();
            let accept = base64(ring::digest::digest(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes()).as_ref());
            stream.write_all(format!("HTTP/1.1 101 Switching\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n{extensions}\r\n").as_bytes()).unwrap();
            play(&mut stream);
            // Until the browser closes it.
            while matches!(stream.read(&mut b), Ok(1)) {}
        });
        let (say, orders) = std::sync::mpsc::channel();
        let (tell, told) = std::sync::mpsc::channel();
        let owed = Owed::default();
        let theirs = owed.clone();
        std::thread::spawn(move || run(url, crate::net::Net::default(), String::new(), orders, theirs, move |s| drop(tell.send(s))));
        (say, told, owed)
    }

    /// What comes next, in short.
    fn next(told: &Receiver<Said>) -> String {
        match told.recv_timeout(Duration::from_secs(180)) {
            Ok(Said::Open(_, e)) => format!("open {e}"),
            Ok(Said::Text(t)) => format!("text {t}"),
            Ok(Said::Bytes(b)) => format!("bytes {}", b.len()),
            Ok(Said::Closed(code, _, clean)) => format!("closed {code} {clean}"),
            Err(e) => e.to_string(),
        }
    }

    /// A frame that a browser sent: its first byte, and its data.
    fn sent(stream: &mut TcpStream) -> (u8, Vec<u8>) {
        let mut h = [0u8; 6];
        stream.read_exact(&mut h).unwrap();
        assert!((0x80..0x80 + 126).contains(&h[1]));
        let mut data = vec![0; h[1] as usize & 0x7f];
        stream.read_exact(&mut data).unwrap();
        data.iter_mut().enumerate().for_each(|(i, b)| *b ^= h[2 + i % 4]);
        (h[0], data)
    }

    const AGREED: &str = "Sec-WebSocket-Extensions: permessage-deflate\r\n";

    #[test]
    fn messages_go_packed_both_ways() {
        let (say, told, _) = with_server(AGREED, |stream| {
            // In two frames with a ping between them; then one that points back into it; then one that is not packed.
            stream.write_all(&[0x41, 3, 0xf2, 0x48, 0xcd, 0x89, 0, 0x80, 4, 0xc9, 0xc9, 0x07, 0x00]).unwrap();
            stream.write_all(&[0xc2, 5, 0xf2, 0x00, 0x11, 0x00, 0x00, 0x81, 2, b'o', b'k']).unwrap();
            assert_eq!(sent(stream), (0x8a, Vec::new()));
            // What the page says comes the same way, and is said again more shortly.
            let (first, second) = (sent(stream), sent(stream));
            assert_eq!((first.0, second.0), (0xc1, 0xc2));
            assert!(second.1.len() < first.1.len());
            let mut other = packed::Packer::agreed(&["permessage-deflate"]).unwrap().unwrap();
            for data in [first.1, second.1] {
                assert_eq!(other.unpack(data, 99).as_deref(), Ok(&b"Hello, hello"[..]));
            }
            assert_eq!(sent(stream), (0x88, 1000u16.to_be_bytes().to_vec()));
            stream.write_all(&[0x88, 2, 3, 0xe8]).unwrap();
        });
        assert_eq!([next(&told), next(&told), next(&told), next(&told)], ["open permessage-deflate", "text Hello", "bytes 5", "text ok"]);
        say.send(Say::Text("Hello, hello".into())).unwrap();
        say.send(Say::Bytes(b"Hello, hello".to_vec())).unwrap();
        say.send(Say::Close(1000, String::new())).unwrap();
        assert_eq!(next(&told), "closed 1000 true");
    }

    #[test]
    fn a_server_that_agrees_to_something_else_is_not_talked_to() {
        for answer in ["Sec-WebSocket-Extensions: what\r\n", "Sec-WebSocket-Extensions:\r\n", "Sec-WebSocket-Extensions: permessage-deflate; client_max_window_bits=7\r\n", &AGREED.repeat(2)] {
            assert_eq!(next(&with_server(answer, |_| {}).1), "closed 1006 false", "{answer}");
        }
        assert_eq!(next(&with_server("", |_| {}).1), "open ");
        // Nor is one that sends what is not as agreed.
        for (answer, bytes) in [("", &[0xc1, 1, 0][..]), (AGREED, &[0x41, 1, 0, 0xc0, 1, 0]), (AGREED, &[0xc9, 0]), (AGREED, &[0xc1, 4, 0xff, 0xff, 0xff, 0xff])] {
            let (_say, told, _) = with_server(answer, move |stream| stream.write_all(bytes).unwrap());
            assert!(next(&told).starts_with("open"));
            assert_eq!(next(&told), "closed 1006 false", "{bytes:x?}");
        }
    }

    #[test]
    fn no_more_is_read_than_the_page_takes() {
        // A hundred messages of 8 MB in less than a megabyte.
        let (_say, told, owed) = with_server(AGREED, |stream| {
            let mut p = packed::Packer::agreed(&["permessage-deflate; client_no_context_takeover"]).unwrap().unwrap();
            let data = p.pack(&vec![0; 8 << 20]).unwrap();
            assert!(data.len() < 65536);
            for _ in 0..100 {
                let mut f = vec![0xc2, 126];
                f.extend((data.len() as u16).to_be_bytes());
                f.extend(&data);
                if stream.write_all(&f).is_err() {
                    return;
                }
            }
        });
        assert!(next(&told).starts_with("open"));
        let start = Instant::now();
        while owed.load(Ordering::SeqCst) <= LARGEST && start.elapsed() < Duration::from_secs(180) {
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(300));
        let most = owed.load(Ordering::SeqCst);
        assert!(most > LARGEST && most < LARGEST + (40 << 20), "{most}");
        // It goes on as the page takes them.
        for _ in 0..100 {
            let said = told.recv_timeout(Duration::from_secs(180)).unwrap();
            assert!(matches!(&said, Said::Bytes(b) if b.len() == 8 << 20));
            owed.fetch_sub(weight(&said), Ordering::SeqCst);
        }
    }
}
