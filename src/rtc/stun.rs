//! STUN (RFC 8489): the messages that ICE checks, and questions to STUN servers, are made of.
//!
//! Everything here reads bytes that came from the network: nothing indexes past what it has
//! checked, and nothing panics on what it is given.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

pub const MAGIC: u32 = 0x2112_A442;
pub const BINDING: u16 = 0x001;
/// The largest message read: checks are small, and nothing else is expected on these sockets.
pub const LARGEST: usize = 2048;

pub const USERNAME: u16 = 0x0006;
pub const MESSAGE_INTEGRITY: u16 = 0x0008;
pub const ERROR_CODE: u16 = 0x0009;
pub const XOR_MAPPED_ADDRESS: u16 = 0x0020;
pub const PRIORITY: u16 = 0x0024;
pub const USE_CANDIDATE: u16 = 0x0025;
pub const SOFTWARE: u16 = 0x8022;
pub const FINGERPRINT: u16 = 0x8028;
pub const ICE_CONTROLLED: u16 = 0x8029;
pub const ICE_CONTROLLING: u16 = 0x802A;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Class {
    Request,
    Indication,
    Success,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub method: u16,
    pub class: Class,
    pub id: [u8; 12],
    /// The attributes in order, without their padding.
    pub attrs: Vec<(u16, Vec<u8>)>,
}

/// A message as it was read, with what is needed to check who sent it.
pub struct Read {
    pub message: Message,
    /// Where the MESSAGE-INTEGRITY attribute starts, if there is one.
    integrity: Option<usize>,
    /// Whether the FINGERPRINT, if there is one, is right.
    pub fingerprint: Option<bool>,
}

/// Does this look like STUN rather than DTLS or anything else (RFC 7983)?
pub fn looks_like(bytes: &[u8]) -> bool {
    bytes.len() >= 20 && bytes[0] < 4 && bytes[4..8] == MAGIC.to_be_bytes()
}

pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in bytes {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (!(crc & 1)).wrapping_add(1));
        }
    }
    !crc
}

fn hmac_sha1(key: &[u8], parts: &[&[u8]]) -> ring::hmac::Tag {
    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, key);
    let mut ctx = ring::hmac::Context::with_key(&key);
    parts.iter().for_each(|p| ctx.update(p));
    ctx.sign()
}

/// The head of a message as it is while something is worked out over the first `upto` bytes with
/// an attribute of `extra` bytes after them.
fn head_for(bytes: &[u8], upto: usize, extra: usize) -> [u8; 4] {
    let len = (upto + extra - 20) as u16;
    [bytes[0], bytes[1], (len >> 8) as u8, len as u8]
}

pub fn read(bytes: &[u8]) -> Option<Read> {
    if !looks_like(bytes) || bytes.len() > LARGEST {
        return None;
    }
    let kind = u16::from_be_bytes([bytes[0], bytes[1]]);
    let len = u16::from_be_bytes([bytes[2], bytes[3]]) as usize;
    if len % 4 != 0 || len + 20 != bytes.len() {
        return None;
    }
    let class = match (kind >> 7 & 2) | (kind >> 4 & 1) {
        0 => Class::Request,
        1 => Class::Indication,
        2 => Class::Success,
        _ => Class::Error,
    };
    let method = (kind & 0xf) | (kind >> 1 & 0x70) | (kind >> 2 & 0xf80);
    let mut id = [0u8; 12];
    id.copy_from_slice(&bytes[8..20]);
    let (mut attrs, mut at, mut integrity, mut fingerprint) = (Vec::new(), 20, None, None);
    while at < bytes.len() {
        let head = bytes.get(at..at + 4)?;
        let (t, n) = (u16::from_be_bytes([head[0], head[1]]), u16::from_be_bytes([head[2], head[3]]) as usize);
        let value = bytes.get(at + 4..at + 4 + n)?;
        // Nothing after the fingerprint counts, and only the fingerprint after the integrity.
        if fingerprint.is_some() || (integrity.is_some() && t != FINGERPRINT) {
            break;
        }
        match t {
            MESSAGE_INTEGRITY if n == 20 => integrity = Some(at),
            FINGERPRINT if n == 4 => {
                let want = crc32(&[&head_for(bytes, at, 8)[..], &bytes[4..at]].concat()) ^ 0x5354_554e;
                fingerprint = Some(value == want.to_be_bytes());
            }
            _ => {}
        }
        attrs.push((t, value.to_vec()));
        at += 4 + n.div_ceil(4) * 4;
    }
    Some(Read { message: Message { method, class, id, attrs }, integrity, fingerprint })
}

impl Read {
    /// Was this signed with the key (for ICE, a password)? `bytes` are those it was read from.
    pub fn signed_with(&self, bytes: &[u8], key: &[u8]) -> bool {
        let Some(at) = self.integrity else { return false };
        let (Some(body), Some(tag)) = (bytes.get(4..at), bytes.get(at + 4..at + 24)) else { return false };
        let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, key);
        let mut signed = head_for(bytes, at, 24).to_vec();
        signed.extend_from_slice(body);
        ring::hmac::verify(&key, &signed, tag).is_ok()
    }
}

impl Message {
    pub fn new(method: u16, class: Class, id: [u8; 12]) -> Message {
        Message { method, class, id, attrs: Vec::new() }
    }

    pub fn get(&self, kind: u16) -> Option<&[u8]> {
        self.attrs.iter().find(|a| a.0 == kind).map(|a| &a.1[..])
    }

    pub fn put(&mut self, kind: u16, value: &[u8]) -> &mut Message {
        self.attrs.push((kind, value.to_vec()));
        self
    }

    /// The bytes to send: signed with `key` if there is one, and with a fingerprint if asked.
    pub fn write(&self, key: Option<&[u8]>, fingerprint: bool) -> Vec<u8> {
        let class = match self.class {
            Class::Request => 0u16,
            Class::Indication => 1,
            Class::Success => 2,
            Class::Error => 3,
        };
        let m = self.method;
        let kind = (m & 0xf) | (m & 0x70) << 1 | (m & 0xf80) << 2 | (class & 1) << 4 | (class & 2) << 7;
        let mut out = Vec::with_capacity(128);
        out.extend_from_slice(&kind.to_be_bytes());
        out.extend_from_slice(&[0, 0]);
        out.extend_from_slice(&MAGIC.to_be_bytes());
        out.extend_from_slice(&self.id);
        for (t, v) in self.attrs.iter().filter(|a| a.0 != MESSAGE_INTEGRITY && a.0 != FINGERPRINT && a.1.len() < 1024) {
            out.extend_from_slice(&t.to_be_bytes());
            out.extend_from_slice(&(v.len() as u16).to_be_bytes());
            out.extend_from_slice(v);
            out.resize(out.len().div_ceil(4) * 4, 0);
        }
        if let Some(key) = key {
            let head = head_for(&out, out.len(), 24);
            let tag = hmac_sha1(key, &[&head, &out[4..]]);
            out.extend_from_slice(&MESSAGE_INTEGRITY.to_be_bytes());
            out.extend_from_slice(&[0, 20]);
            out.extend_from_slice(tag.as_ref());
        }
        if fingerprint {
            let head = head_for(&out, out.len(), 8);
            let crc = crc32(&[&head[..], &out[4..]].concat()) ^ 0x5354_554e;
            out.extend_from_slice(&FINGERPRINT.to_be_bytes());
            out.extend_from_slice(&[0, 4]);
            out.extend_from_slice(&crc.to_be_bytes());
        }
        let len = (out.len() - 20) as u16;
        out[2..4].copy_from_slice(&len.to_be_bytes());
        out
    }

    /// The address in an XOR-MAPPED-ADDRESS (or another attribute of the same shape).
    pub fn address(&self, kind: u16) -> Option<SocketAddr> {
        let v = self.get(kind)?;
        let port = u16::from_be_bytes([*v.get(2)?, *v.get(3)?]) ^ (MAGIC >> 16) as u16;
        let mask: Vec<u8> = MAGIC.to_be_bytes().iter().chain(self.id.iter()).copied().collect();
        match (*v.get(1)?, v.len()) {
            (1, 8) => {
                let a: Vec<u8> = v[4..8].iter().zip(&mask).map(|(a, b)| a ^ b).collect();
                Some(SocketAddr::new(IpAddr::V4(Ipv4Addr::new(a[0], a[1], a[2], a[3])), port))
            }
            (2, 20) => {
                let mut a = [0u8; 16];
                a.iter_mut().zip(v[4..20].iter().zip(&mask)).for_each(|(o, (a, b))| *o = a ^ b);
                Some(SocketAddr::new(IpAddr::V6(Ipv6Addr::from(a)), port))
            }
            _ => None,
        }
    }

    pub fn put_address(&mut self, kind: u16, addr: SocketAddr) -> &mut Message {
        let mask: Vec<u8> = MAGIC.to_be_bytes().iter().chain(self.id.iter()).copied().collect();
        let mut v = vec![0, if addr.is_ipv4() { 1 } else { 2 }];
        v.extend_from_slice(&(addr.port() ^ (MAGIC >> 16) as u16).to_be_bytes());
        match addr.ip() {
            IpAddr::V4(a) => v.extend(a.octets().iter().zip(&mask).map(|(a, b)| a ^ b)),
            IpAddr::V6(a) => v.extend(a.octets().iter().zip(&mask).map(|(a, b)| a ^ b)),
        }
        self.put(kind, &v)
    }

    /// The number of an error answer, such as 487.
    pub fn error(&self) -> Option<u16> {
        let v = self.get(ERROR_CODE)?;
        Some((*v.get(2)? as u16 & 7) * 100 + *v.get(3)? as u16)
    }

    pub fn put_error(&mut self, code: u16, why: &str) -> &mut Message {
        let mut v = vec![0, 0, (code / 100) as u8, (code % 100) as u8];
        v.extend_from_slice(why.as_bytes());
        self.put(ERROR_CODE, &v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        let d: Vec<u8> = s.bytes().filter(|b| b.is_ascii_hexdigit()).map(|b| (b as char).to_digit(16).unwrap() as u8).collect();
        d.chunks(2).map(|p| p[0] << 4 | p[1]).collect()
    }

    const PASSWORD: &[u8] = b"VOkJxbRl1RmTxUk/WvJxBt";
    // RFC 5769, 2.1 to 2.3.
    const REQUEST: &str = "00010058 2112a442 b7e7a701 bc34d686 fa87dfae 80220010 5354554e 20746573 7420636c 69656e74 00240004 6e0001ff 80290008 932ff9b1 51263b36 00060009 6576746a 3a683676 59202020 00080014 9aeaa70c bfd8cb56 781ef2b5 b2d3f249 c1b571a2 80280004 e57a3bcf";
    const ANSWER4: &str = "0101003c 2112a442 b7e7a701 bc34d686 fa87dfae 8022000b 74657374 20766563 746f7220 00200008 0001a147 e112a643 00080014 2b91f599 fd9e90c3 8c7489f9 2af9ba53 f06be7d7 80280004 c07d4c96";
    const ANSWER6: &str = "01010048 2112a442 b7e7a701 bc34d686 fa87dfae 8022000b 74657374 20766563 746f7220 00200014 0002a147 0113a9fa a5d3f179 bc25f4b5 bed2b9d9 00080014 a382954e 4be67bf1 1784c97c 8292c275 bfe3ed41 80280004 c8fb0b4c";

    #[test]
    fn the_vectors_of_rfc_5769_are_read_and_checked() {
        let bytes = hex(REQUEST);
        let r = read(&bytes).unwrap();
        assert_eq!((r.message.method, r.message.class), (BINDING, Class::Request));
        assert_eq!(r.message.get(USERNAME), Some(&b"evtj:h6vY"[..]));
        assert_eq!(r.message.get(PRIORITY), Some(&[0x6e, 0, 1, 0xff][..]));
        assert_eq!(r.fingerprint, Some(true));
        assert!(r.signed_with(&bytes, PASSWORD));
        assert!(!r.signed_with(&bytes, b"another password"));
        let bytes = hex(ANSWER4);
        let r = read(&bytes).unwrap();
        assert_eq!(r.message.class, Class::Success);
        assert_eq!(r.message.address(XOR_MAPPED_ADDRESS), Some("192.0.2.1:32853".parse().unwrap()));
        assert!(r.signed_with(&bytes, PASSWORD) && r.fingerprint == Some(true));
        let bytes = hex(ANSWER6);
        let r = read(&bytes).unwrap();
        assert_eq!(r.message.address(XOR_MAPPED_ADDRESS), Some("[2001:db8:1234:5678:11:2233:4455:6677]:32853".parse().unwrap()));
        assert!(r.signed_with(&bytes, PASSWORD) && r.fingerprint == Some(true));
    }

    #[test]
    fn what_is_written_is_what_the_rfc_shows() {
        // The answers have no padding bytes other than zeroes... but the request pads with spaces, so
        // only the answer for IPv4 can be made byte for byte.
        let mut m = Message::new(BINDING, Class::Success, hex("b7e7a701bc34d686fa87dfae").try_into().unwrap());
        m.put(SOFTWARE, b"test vector");
        m.put_address(XOR_MAPPED_ADDRESS, "192.0.2.1:32853".parse().unwrap());
        // The RFC pads the name with a space.
        let mut ours = m.write(Some(PASSWORD), true);
        let theirs = hex(ANSWER4);
        assert_eq!(ours.len(), theirs.len());
        assert_eq!(ours[..35], theirs[..35]);
        ours[35] = 0x20;
        assert_eq!(ours[..48], theirs[..48]);
        // And what is written reads back.
        let bytes = m.write(Some(b"key"), true);
        let r = read(&bytes).unwrap();
        assert_eq!(r.message.attrs[..2], m.attrs[..]);
        assert!(r.signed_with(&bytes, b"key") && r.fingerprint == Some(true));
        let mut e = Message::new(BINDING, Class::Error, [7; 12]);
        e.put_error(487, "Role Conflict");
        assert_eq!(read(&e.write(None, false)).unwrap().message.error(), Some(487));
    }

    #[test]
    fn broken_messages_are_refused_and_never_panic() {
        let good = hex(REQUEST);
        for n in 0..good.len() {
            assert!(read(&good[..n]).is_none(), "cut at {n}");
        }
        // Every byte changed in turn: read or not, but no panic, and never signed.
        for i in 0..good.len() {
            let mut bad = good.clone();
            bad[i] ^= 0x5a;
            if let Some(r) = read(&bad) {
                assert!(!(r.signed_with(&bad, PASSWORD) && r.fingerprint == Some(true)), "byte {i}");
            }
        }
        // A length that lies about an attribute.
        let mut lie = good.clone();
        lie[22] = 0xff;
        assert!(read(&lie).is_none());
        assert!(read(&vec![0u8; LARGEST + 4]).is_none());
        assert!(!looks_like(&[22, 254, 253, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }
}
