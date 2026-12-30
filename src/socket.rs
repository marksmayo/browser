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
        let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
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

fn connect(url: &Url, origin: &str, protocols: &str, cross: bool) -> Result<(Box<dyn Wire>, String, Vec<u8>), String> {
    let host = url.host_str().ok_or("no host")?;
    let secure = url.scheme() == "wss";
    let mut wire = dial(url, secure)?;
    // Cookies are kept by the addresses of pages.
    let mut page = url.clone();
    let _ = page.set_scheme(if secure { "https" } else { "http" });
    let key = base64(&random::<16>());
    let target = format!("{}{}", url.path(), url.query().map(|q| format!("?{q}")).unwrap_or_default());
    let place = url.port().map_or(host.to_string(), |p| format!("{host}:{p}"));
    let mut ask = format!("GET {target} HTTP/1.1\r\nHost: {place}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\nOrigin: {origin}\r\nUser-Agent: {}\r\n", crate::net::USER_AGENT);
    if !protocols.is_empty() {
        ask += &format!("Sec-WebSocket-Protocol: {protocols}\r\n");
    }
    let cookies = crate::cookies::header(&page, cross, false);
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
            "set-cookie" => crate::cookies::set(&page, v.trim(), cross),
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
pub fn run(url: Url, origin: String, protocols: String, cross: bool, orders: Receiver<Say>, tell: impl Fn(Said)) {
    let (mut wire, protocol, mut buf) = match connect(&url, &origin, &protocols, cross) {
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
