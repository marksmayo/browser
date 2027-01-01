//! Encrypted files (PDF 32000-1, 7.6, and ISO 32000-2 for revisions 5 and 6): the standard
//! security handler, with RC4 and AES. Very many files are enciphered only to carry permissions,
//! and open with an empty password. MD5, RC4 and AES are written out here: they are needed for
//! nothing else, and only ever to read what a file was written with.

use super::object::{Dict, Obj};
use std::sync::OnceLock;

// ───────────────────────────── MD5 (RFC 1321) ─────────────────────────────

const MD5_K: [u32; 64] = [
    0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501, 0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821,
    0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a,
    0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
    0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1, 0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
];
const MD5_S: [u32; 16] = [7, 12, 17, 22, 5, 9, 14, 20, 4, 11, 16, 23, 6, 10, 15, 21];

pub fn md5(data: &[u8]) -> [u8; 16] {
    let mut h: [u32; 4] = [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&((data.len() as u64).wrapping_mul(8)).to_le_bytes());
    for block in msg.chunks_exact(64) {
        let m: Vec<u32> = block.chunks_exact(4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]])).collect();
        let [mut a, mut b, mut c, mut d] = h;
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let f = f.wrapping_add(a).wrapping_add(MD5_K[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f.rotate_left(MD5_S[(i / 16) * 4 + i % 4]));
        }
        h = [h[0].wrapping_add(a), h[1].wrapping_add(b), h[2].wrapping_add(c), h[3].wrapping_add(d)];
    }
    let mut out = [0u8; 16];
    for (i, v) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    out
}

// ───────────────────────────── RC4 ─────────────────────────────

pub fn rc4(key: &[u8], data: &[u8]) -> Vec<u8> {
    if key.is_empty() {
        return data.to_vec();
    }
    let mut s: [u8; 256] = std::array::from_fn(|i| i as u8);
    let mut j = 0u8;
    for i in 0..256 {
        j = j.wrapping_add(s[i]).wrapping_add(key[i % key.len()]);
        s.swap(i, j as usize);
    }
    let (mut i, mut j) = (0u8, 0u8);
    data.iter()
        .map(|&b| {
            i = i.wrapping_add(1);
            j = j.wrapping_add(s[i as usize]);
            s.swap(i as usize, j as usize);
            b ^ s[s[i as usize].wrapping_add(s[j as usize]) as usize]
        })
        .collect()
}

// ───────────────────────────── AES (FIPS 197) ─────────────────────────────

/// Multiply in the field the cipher works in.
fn gmul(mut a: u8, mut b: u8) -> u8 {
    let mut p = 0;
    while b != 0 {
        if b & 1 != 0 {
            p ^= a;
        }
        let high = a & 0x80 != 0;
        a <<= 1;
        if high {
            a ^= 0x1B;
        }
        b >>= 1;
    }
    p
}

/// The substitution box and its inverse, worked out once.
fn boxes() -> &'static ([u8; 256], [u8; 256]) {
    static BOXES: OnceLock<([u8; 256], [u8; 256])> = OnceLock::new();
    BOXES.get_or_init(|| {
        let (mut s, mut inv) = ([0u8; 256], [0u8; 256]);
        for i in 0..=255u8 {
            // The inverse in the field (nought stays nought), then the affine step.
            let mut x = if i == 0 { 0 } else { (1..=255u8).find(|&c| gmul(i, c) == 1).unwrap_or(0) };
            let mut y = x;
            for _ in 0..4 {
                x = x.rotate_left(1);
                y ^= x;
            }
            s[i as usize] = y ^ 0x63;
            inv[(y ^ 0x63) as usize] = i;
        }
        (s, inv)
    })
}

pub struct Aes {
    /// Round keys, sixteen bytes each.
    keys: Vec<[u8; 16]>,
}

impl Aes {
    /// With a key of 16 or 32 bytes.
    pub fn new(key: &[u8]) -> Option<Aes> {
        let nk = key.len() / 4;
        if !(key.len() == 16 || key.len() == 24 || key.len() == 32) {
            return None;
        }
        let s = &boxes().0;
        let rounds = nk + 6;
        let mut w: Vec<[u8; 4]> = key.chunks_exact(4).map(|c| [c[0], c[1], c[2], c[3]]).collect();
        let mut rcon = 1u8;
        for i in nk..4 * (rounds + 1) {
            let mut t = w[i - 1];
            if i % nk == 0 {
                t = [s[t[1] as usize] ^ rcon, s[t[2] as usize], s[t[3] as usize], s[t[0] as usize]];
                rcon = gmul(rcon, 2);
            } else if nk > 6 && i % nk == 4 {
                t = t.map(|b| s[b as usize]);
            }
            let p = w[i - nk];
            w.push([p[0] ^ t[0], p[1] ^ t[1], p[2] ^ t[2], p[3] ^ t[3]]);
        }
        let keys = w.chunks_exact(4).map(|c| std::array::from_fn(|i| c[i / 4][i % 4])).collect();
        Some(Aes { keys })
    }

    fn add(b: &mut [u8; 16], k: &[u8; 16]) {
        for i in 0..16 {
            b[i] ^= k[i];
        }
    }

    pub fn encrypt_block(&self, b: &mut [u8; 16]) {
        let s = &boxes().0;
        let last = self.keys.len() - 1;
        Aes::add(b, &self.keys[0]);
        for r in 1..=last {
            let t = *b;
            // Substitute, and shift row r of the state r places to the left.
            for c in 0..4 {
                for row in 0..4 {
                    b[c * 4 + row] = s[t[((c + row) % 4) * 4 + row] as usize];
                }
            }
            if r != last {
                for c in 0..4 {
                    let col = [b[c * 4], b[c * 4 + 1], b[c * 4 + 2], b[c * 4 + 3]];
                    for row in 0..4 {
                        b[c * 4 + row] = gmul(col[row], 2) ^ gmul(col[(row + 1) % 4], 3) ^ col[(row + 2) % 4] ^ col[(row + 3) % 4];
                    }
                }
            }
            Aes::add(b, &self.keys[r]);
        }
    }

    pub fn decrypt_block(&self, b: &mut [u8; 16]) {
        let inv = &boxes().1;
        let last = self.keys.len() - 1;
        Aes::add(b, &self.keys[last]);
        for r in (0..last).rev() {
            let t = *b;
            for c in 0..4 {
                for row in 0..4 {
                    b[((c + row) % 4) * 4 + row] = inv[t[c * 4 + row] as usize];
                }
            }
            Aes::add(b, &self.keys[r]);
            if r != 0 {
                for c in 0..4 {
                    let col = [b[c * 4], b[c * 4 + 1], b[c * 4 + 2], b[c * 4 + 3]];
                    for row in 0..4 {
                        b[c * 4 + row] = gmul(col[row], 14) ^ gmul(col[(row + 1) % 4], 11) ^ gmul(col[(row + 2) % 4], 13) ^ gmul(col[(row + 3) % 4], 9);
                    }
                }
            }
        }
    }

    /// Cipher block chaining, without padding: whole blocks only.
    pub fn cbc_decrypt(&self, iv: &[u8], data: &[u8]) -> Vec<u8> {
        let mut prev: [u8; 16] = std::array::from_fn(|i| iv.get(i).copied().unwrap_or(0));
        let mut out = Vec::with_capacity(data.len());
        for block in data.chunks_exact(16) {
            let mut b: [u8; 16] = std::array::from_fn(|i| block[i]);
            self.decrypt_block(&mut b);
            Aes::add(&mut b, &prev);
            prev.copy_from_slice(block);
            out.extend_from_slice(&b);
        }
        out
    }

    pub fn cbc_encrypt(&self, iv: &[u8], data: &[u8]) -> Vec<u8> {
        let mut prev: [u8; 16] = std::array::from_fn(|i| iv.get(i).copied().unwrap_or(0));
        let mut out = Vec::with_capacity(data.len());
        for block in data.chunks_exact(16) {
            let mut b: [u8; 16] = std::array::from_fn(|i| block[i]);
            Aes::add(&mut b, &prev);
            self.encrypt_block(&mut b);
            prev = b;
            out.extend_from_slice(&b);
        }
        out
    }
}

/// What a stream or a string of an enciphered file is: the first block is the start of the chain,
/// and the last says how much of itself is padding.
fn aes_data(key: &[u8], data: &[u8]) -> Vec<u8> {
    let Some(aes) = Aes::new(key) else { return data.to_vec() };
    if data.len() < 32 {
        return Vec::new();
    }
    let mut out = aes.cbc_decrypt(&data[..16], &data[16..]);
    match out.last().copied() {
        Some(n @ 1..=16) if out.len() >= n as usize => out.truncate(out.len() - n as usize),
        _ => {}
    }
    out
}

// ───────────────────────────── the standard security handler ─────────────────────────────

const PAD: [u8; 32] = [
    0x28, 0xBF, 0x4E, 0x5E, 0x4E, 0x75, 0x8A, 0x41, 0x64, 0x00, 0x4E, 0x56, 0xFF, 0xFA, 0x01, 0x08, 0x2E, 0x2E, 0x00, 0xB6, 0xD0, 0x68, 0x3E, 0x80, 0x2F, 0x0C, 0xA9, 0xFE, 0x64, 0x53, 0x69, 0x7A,
];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Method {
    None,
    Rc4,
    Aes,
}

pub struct Crypt {
    key: Vec<u8>,
    /// The key is used as it is, not mixed with the number of the object (version 5).
    whole: bool,
    pub streams: Method,
    pub strings: Method,
    /// Is the document's metadata stream enciphered with the rest?
    pub metadata: bool,
    /// What whoever opened it may do with it (7.6.3.2): every bit for its owner.
    pub allowed: i64,
}

/// What the handler says of the file: its dictionary, as far as it is needed.
struct Said {
    r: i64,
    bits: usize,
    o: Vec<u8>,
    u: Vec<u8>,
    oe: Vec<u8>,
    ue: Vec<u8>,
    p: i64,
    metadata: bool,
}

fn padded(password: &[u8]) -> Vec<u8> {
    password.iter().chain(PAD.iter()).copied().take(32).collect()
}

fn sha(kind: usize, data: &[u8]) -> Vec<u8> {
    use ring::digest::{digest, SHA256, SHA384, SHA512};
    digest([&SHA256, &SHA384, &SHA512][kind], data).as_ref().to_vec()
}

/// The hash of revision 6 (ISO 32000-2, algorithm 2.B); revision 5 is a plain SHA-256.
fn hash(r: i64, password: &[u8], salt: &[u8], udata: &[u8]) -> Vec<u8> {
    let mut k = sha(0, &[password, salt, udata].concat());
    if r < 6 {
        return k;
    }
    let mut round = 0usize;
    loop {
        let one = [password, &k[..], udata].concat();
        let k1: Vec<u8> = one.iter().copied().cycle().take(one.len() * 64).collect();
        let Some(aes) = Aes::new(&k[..16]) else { break };
        let e = aes.cbc_encrypt(&k[16..32], &k1);
        let kind = e.iter().take(16).map(|&b| b as usize).sum::<usize>() % 3;
        k = sha(kind, &e);
        round += 1;
        if round >= 64 && (e.last().copied().unwrap_or(0) as usize) + 32 <= round {
            break;
        }
        // It ends by itself soon after 64 rounds; never let a file make it go on for ever.
        if round > 2048 {
            break;
        }
    }
    k.truncate(32);
    k
}

impl Said {
    /// Algorithm 2: the key that a user password gives.
    fn key(&self, password: &[u8], id: &[u8]) -> Vec<u8> {
        let mut input = padded(password);
        input.extend_from_slice(&self.o[..self.o.len().min(32)]);
        input.extend_from_slice(&(self.p as u32).to_le_bytes());
        input.extend_from_slice(id);
        if self.r >= 4 && !self.metadata {
            input.extend_from_slice(&[0xFF; 4]);
        }
        let n = if self.r == 2 { 5 } else { (self.bits / 8).clamp(5, 16) };
        let mut d = md5(&input).to_vec();
        if self.r >= 3 {
            for _ in 0..50 {
                d = md5(&d[..n]).to_vec();
            }
        }
        d.truncate(n);
        d
    }

    /// Algorithms 4 to 6: is this the user password? Then the key.
    fn user(&self, password: &[u8], id: &[u8]) -> Option<Vec<u8>> {
        let key = self.key(password, id);
        let ok = if self.r == 2 {
            rc4(&key, &PAD)[..] == self.u[..self.u.len().min(32)]
        } else {
            let mut d = rc4(&key, &md5(&[&PAD[..], id].concat()));
            for i in 1..=19u8 {
                let k: Vec<u8> = key.iter().map(|b| b ^ i).collect();
                d = rc4(&k, &d);
            }
            self.u.len() >= 16 && d[..16] == self.u[..16]
        };
        ok.then_some(key)
    }

    /// Algorithm 7: the user password that the owner's deciphers, and through it the key.
    fn owner(&self, password: &[u8], id: &[u8]) -> Option<Vec<u8>> {
        let n = if self.r == 2 { 5 } else { (self.bits / 8).clamp(5, 16) };
        let mut d = md5(&padded(password)).to_vec();
        if self.r >= 3 {
            for _ in 0..50 {
                d = md5(&d).to_vec();
            }
        }
        d.truncate(n);
        let mut user = self.o[..self.o.len().min(32)].to_vec();
        if self.r == 2 {
            user = rc4(&d, &user);
        } else {
            for i in (0..=19u8).rev() {
                let k: Vec<u8> = d.iter().map(|b| b ^ i).collect();
                user = rc4(&k, &user);
            }
        }
        self.user(&user, id)
    }

    /// Revisions 5 and 6 (ISO 32000-2, algorithm 2.A): the file's key lies enciphered in the
    /// dictionary, once under each password.
    fn modern(&self, password: &[u8], owner: bool) -> Option<Vec<u8>> {
        let pw = &password[..password.len().min(127)];
        if self.u.len() < 48 || self.o.len() < 48 {
            return None;
        }
        let none = [0u8; 16];
        if !owner && hash(self.r, pw, &self.u[32..40], &[]) == self.u[..32] && self.ue.len() >= 32 {
            let k = hash(self.r, pw, &self.u[40..48], &[]);
            return Some(Aes::new(&k)?.cbc_decrypt(&none, &self.ue[..32]));
        }
        if owner && hash(self.r, pw, &self.o[32..40], &self.u[..48]) == self.o[..32] && self.oe.len() >= 32 {
            let k = hash(self.r, pw, &self.o[40..48], &self.u[..48]);
            return Some(Aes::new(&k)?.cbc_decrypt(&none, &self.oe[..32]));
        }
        None
    }
}

impl Crypt {
    /// Open a file's lock with a password. `Err` if it is of a kind not known here, `Ok(None)` if
    /// the password is not the one.
    pub fn open(enc: &Dict, get: &dyn Fn(&Obj) -> Obj, id: &[u8], password: &[u8]) -> Result<Option<Crypt>, String> {
        let at = |d: &Dict, k: &str| d.get(k).map(get).unwrap_or(Obj::Null);
        let filter = at(enc, "Filter");
        if filter.name().is_some_and(|f| f != "Standard") {
            return Err(format!("it is locked in a way ({}) that is not known here", filter.name().unwrap_or("")));
        }
        let v = at(enc, "V").int().unwrap_or(0);
        let r = at(enc, "R").int().unwrap_or(2);
        if !(1..=5).contains(&v) || v == 3 || !(2..=6).contains(&r) {
            return Err(format!("it is locked in a way (version {v}, revision {r}) that is not known here"));
        }
        let bytes = |k: &str| at(enc, k).bytes().map(|b| b.to_vec()).unwrap_or_default();
        let metadata = at(enc, "EncryptMetadata").bool().unwrap_or(true);
        let mut bits = at(enc, "Length").int().unwrap_or(40).clamp(40, 256) as usize;
        // Which cipher is for streams and which for strings: by name, among the filters the file defines.
        let (mut streams, mut strings) = (Method::Rc4, Method::Rc4);
        if v >= 4 {
            let cf = at(enc, "CF");
            let method = |which: &str| {
                let name = at(enc, which);
                let name = name.name().unwrap_or("Identity");
                if name == "Identity" {
                    return (Method::None, None);
                }
                let f = cf.dict().map(|d| at(d, name)).unwrap_or(Obj::Null);
                let Some(f) = f.dict() else { return (Method::None, None) };
                let len = at(f, "Length").int().map(|l| if l <= 40 { l as usize * 8 } else { l as usize });
                match at(f, "CFM").name() {
                    Some("V2") => (Method::Rc4, len),
                    Some("AESV2") => (Method::Aes, Some(128)),
                    Some("AESV3") => (Method::Aes, Some(256)),
                    _ => (Method::None, None),
                }
            };
            let (a, la) = method("StmF");
            let (b, lb) = method("StrF");
            (streams, strings) = (a, b);
            if v == 4 {
                bits = la.or(lb).unwrap_or(128).clamp(40, 128);
            }
        }
        let said = Said { r, bits, o: bytes("O"), u: bytes("U"), oe: bytes("OE"), ue: bytes("UE"), p: at(enc, "P").int().unwrap_or(0), metadata };
        let owner = || if v == 5 { said.modern(password, true) } else { said.owner(password, id) };
        let user = || if v == 5 { said.modern(password, false) } else { said.user(password, id) };
        // No password at all opens it for anybody, whoever's it is.
        let (key, allowed) = match if password.is_empty() { None } else { owner() } {
            Some(key) => (Some(key), -1),
            None => (user().or_else(owner), said.p),
        };
        Ok(key.map(|key| Crypt { key, whole: v == 5, streams, strings, metadata, allowed }))
    }

    /// Decipher the bytes of a stream or string of the object numbered so (algorithm 1).
    pub fn bytes(&self, method: Method, data: &[u8], num: u32, generation: u16) -> Vec<u8> {
        if method == Method::None {
            return data.to_vec();
        }
        let key = self.key_of(method, num, generation);
        match method {
            Method::Aes => aes_data(&key, data),
            _ => rc4(&key, data),
        }
    }

    /// The other way round: encipher what is written into the object numbered so.
    pub fn seal(&self, method: Method, data: &[u8], num: u32, generation: u16) -> Vec<u8> {
        let key = self.key_of(method, num, generation);
        match method {
            Method::None => data.to_vec(),
            Method::Rc4 => rc4(&key, data),
            Method::Aes => {
                let mut out = vec![0u8; 16];
                let _ = ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut out);
                let pad = 16 - data.len() % 16;
                let padded = [data, &vec![pad as u8; pad]].concat();
                let sealed = Aes::new(&key).map(|aes| aes.cbc_encrypt(&out, &padded)).unwrap_or_default();
                out.extend(sealed);
                out
            }
        }
    }

    /// The key for one object (algorithm 1).
    fn key_of(&self, method: Method, num: u32, generation: u16) -> Vec<u8> {
        if self.whole {
            self.key.clone()
        } else {
            let mut k = self.key.clone();
            k.extend_from_slice(&num.to_le_bytes()[..3]);
            k.extend_from_slice(&generation.to_le_bytes());
            if method == Method::Aes {
                k.extend_from_slice(b"sAlT");
            }
            let mut d = md5(&k).to_vec();
            d.truncate((self.key.len() + 5).min(16));
            d
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    fn hex(b: &[u8]) -> String {
        b.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len() / 2).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap()).collect()
    }

    #[test]
    fn the_ciphers_give_what_their_standards_say() {
        // RFC 1321, A.5.
        assert_eq!(hex(&md5(b"")), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(hex(&md5(b"abc")), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(hex(&md5(b"12345678901234567890123456789012345678901234567890123456789012345678901234567890")), "57edf4a22be3c955ac49da2e2107b67a");
        // RC4, the vectors everybody uses.
        assert_eq!(hex(&rc4(b"Key", b"Plaintext")), "bbf316e8d940af0ad3");
        assert_eq!(hex(&rc4(b"Wiki", b"pedia")), "1021bf0420");
        // FIPS 197, appendix C: 128 and 256 bits, there and back.
        let plain = unhex("00112233445566778899aabbccddeeff");
        for (key, want) in [("000102030405060708090a0b0c0d0e0f", "69c4e0d86a7b0430d8cdb78070b4c55a"), ("000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f", "8ea2b7ca516745bfeafc49904b496089")] {
            let aes = Aes::new(&unhex(key)).unwrap();
            let mut b: [u8; 16] = plain.clone().try_into().unwrap();
            aes.encrypt_block(&mut b);
            assert_eq!(hex(&b), want);
            aes.decrypt_block(&mut b);
            assert_eq!(b.to_vec(), plain);
        }
        // Chained, and with the padding that says how long the last block is.
        let aes = Aes::new(&[7; 16]).unwrap();
        let iv = [9u8; 16];
        let padded = [b"sixteen byte msg".to_vec(), b"and more".to_vec(), vec![8; 8]].concat();
        let sealed = aes.cbc_encrypt(&iv, &padded);
        assert_eq!(aes_data(&[7; 16], &[iv.to_vec(), sealed].concat()), b"sixteen byte msgand more");
        assert!(aes_data(&[7; 16], &[1, 2, 3]).is_empty() && Aes::new(&[1; 5]).is_none());
    }

    /// Lock a file the way a writer does, so that reading can be tried: the dictionary to put in
    /// the trailer and the key. `r` is 2 to 6; the user password is empty.
    pub fn lock(r: i64, id: &[u8], aes: bool) -> (String, Crypt) {
        let h = |b: &[u8]| b.iter().map(|b| format!("{b:02X}")).collect::<String>();
        if r >= 5 {
            let key = [0x5Au8; 32];
            let (vs, ks) = ([1u8; 8], [2u8; 8]);
            let mut u = hash(r, b"", &vs, &[]);
            u.extend_from_slice(&vs);
            u.extend_from_slice(&ks);
            let ue = Aes::new(&hash(r, b"", &ks, &[])).unwrap().cbc_encrypt(&[0; 16], &key);
            let (ovs, oks) = ([3u8; 8], [4u8; 8]);
            let mut o = hash(r, b"owner", &ovs, &u);
            o.extend_from_slice(&ovs);
            o.extend_from_slice(&oks);
            let oe = Aes::new(&hash(r, b"owner", &oks, &u)).unwrap().cbc_encrypt(&[0; 16], &key);
            let dict = format!("<< /Filter /Standard /V 5 /R {r} /Length 256 /P -4 /O <{}> /U <{}> /OE <{}> /UE <{}> /CF << /StdCF << /CFM /AESV3 /Length 32 >> >> /StmF /StdCF /StrF /StdCF >>", h(&o), h(&u), h(&oe), h(&ue));
            return (dict, Crypt { key: key.to_vec(), whole: true, streams: Method::Aes, strings: Method::Aes, metadata: true, allowed: -4 });
        }
        let bits = if r == 2 { 40 } else { 128 };
        let mut said = Said { r, bits, o: vec![0x33; 32], u: Vec::new(), oe: Vec::new(), ue: Vec::new(), p: -4, metadata: true };
        // The owner's entry: the padded user password under the owner's key.
        let n = bits / 8;
        let mut d = md5(&padded(b"owner")).to_vec();
        if r >= 3 {
            for _ in 0..50 {
                d = md5(&d).to_vec();
            }
        }
        d.truncate(n);
        let mut o = padded(b"");
        if r == 2 {
            o = rc4(&d, &o);
        } else {
            for i in 0..=19u8 {
                o = rc4(&d.iter().map(|b| b ^ i).collect::<Vec<u8>>(), &o);
            }
        }
        said.o = o;
        let key = said.key(b"", id);
        let u = if r == 2 {
            rc4(&key, &PAD)
        } else {
            let mut d = rc4(&key, &md5(&[&PAD[..], id].concat()));
            for i in 1..=19u8 {
                d = rc4(&key.iter().map(|b| b ^ i).collect::<Vec<u8>>(), &d);
            }
            d.extend_from_slice(&[0; 16]);
            d
        };
        let (v, cf, m) = match (r, aes) {
            (2, _) => (1, String::new(), Method::Rc4),
            (3, _) => (2, String::new(), Method::Rc4),
            (_, false) => (4, "/CF << /StdCF << /CFM /V2 /Length 16 >> >> /StmF /StdCF /StrF /StdCF".to_string(), Method::Rc4),
            (_, true) => (4, "/CF << /StdCF << /CFM /AESV2 /Length 16 >> >> /StmF /StdCF /StrF /StdCF".to_string(), Method::Aes),
        };
        let dict = format!("<< /Filter /Standard /V {v} /R {r} /Length {bits} /P -4 /O <{}> /U <{}> {cf} >>", h(&said.o), h(&u));
        (dict, Crypt { key, whole: false, streams: m, strings: m, metadata: true, allowed: -4 })
    }

    #[test]
    fn an_empty_password_opens_what_is_locked_only_for_permissions() {
        // 7.6.3 and 7.6.4 (revisions 2 to 4), ISO 32000-2 7.6.4.3 (revisions 5 and 6).
        let id = b"0123456789abcdef";
        for (r, aes) in [(2, false), (3, false), (4, false), (4, true), (5, true), (6, true)] {
            let (dict, sealer) = lock(r, id, aes);
            let enc = crate::pdf::object::Lexer::new(dict.as_bytes(), 0, true).object().unwrap();
            let get = |o: &Obj| o.clone();
            let opened = Crypt::open(enc.dict().unwrap(), &get, id, b"").unwrap().unwrap_or_else(|| panic!("revision {r} did not open"));
            let sealed = sealer.seal(sealer.streams, b"what the file says", 7, 0);
            assert_eq!(opened.bytes(opened.streams, &sealed, 7, 0), b"what the file says", "revision {r}");
            // The owner's password opens it as well; another does not.
            assert!(Crypt::open(enc.dict().unwrap(), &get, id, b"owner").unwrap().is_some(), "revision {r} by its owner");
            assert!(Crypt::open(enc.dict().unwrap(), &get, id, b"wrong").unwrap().is_none(), "revision {r} by anybody");
        }
        // A lock of another maker's is said to be one, not tried.
        let other = crate::pdf::object::Lexer::new(b"<< /Filter /Adobe.PubSec /V 4 >>", 0, true).object().unwrap();
        assert!(Crypt::open(other.dict().unwrap(), &|o: &Obj| o.clone(), b"", b"").is_err());
    }
}
