//! The certificates of peer connections: self-signed, ECDSA on P-256, made here and thrown away.
//! Nobody vouches for them; each side tells the other the fingerprint of its own in the session
//! description, and that is what the DTLS handshake is held to (RFC 8122).

use ring::rand::SystemRandom;
use ring::signature::{self, EcdsaKeyPair, KeyPair};

pub struct Certificate {
    pub der: Vec<u8>,
    pkcs8: Vec<u8>,
    /// When it stops being good, in milliseconds since 1970.
    pub expires: u64,
}

const ECDSA_SHA256: &[u8] = &[0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x04, 0x03, 0x02];
const EC_KEY: &[u8] = &[0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x02, 0x01];
const P256: &[u8] = &[0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x03, 0x01, 0x07];
const P384: &[u8] = &[0x2B, 0x81, 0x04, 0x00, 0x22];
const RSA_KEY: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x01];

/// One piece of DER: its tag, its length, what is in it.
fn der(tag: u8, parts: &[&[u8]]) -> Vec<u8> {
    let n: usize = parts.iter().map(|p| p.len()).sum();
    let mut out = vec![tag];
    match n {
        0..=127 => out.push(n as u8),
        128..=255 => out.extend_from_slice(&[0x81, n as u8]),
        _ => out.extend_from_slice(&[0x82, (n >> 8) as u8, n as u8]),
    }
    parts.iter().for_each(|p| out.extend_from_slice(p));
    out
}

/// The first piece of DER in `input`: its tag, what is in it, and what comes after it.
fn take(input: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, rest) = input.split_first()?;
    let (&first, rest) = rest.split_first()?;
    let (len, rest) = if first < 0x80 {
        (first as usize, rest)
    } else {
        let n = (first & 0x7f) as usize;
        if n == 0 || n > 3 {
            return None;
        }
        let (bytes, rest) = rest.split_at_checked(n)?;
        (bytes.iter().fold(0usize, |a, &b| a << 8 | b as usize), rest)
    };
    let (content, rest) = rest.split_at_checked(len)?;
    Some((tag, content, rest))
}

/// The date of a day counted from 1970 (after Howard Hinnant's `civil_from_days`).
fn date(days: u64) -> (u64, u64, u64) {
    let z = days + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    (yoe + era * 400 + (m <= 2) as u64, m, d)
}

fn time(secs: u64) -> Vec<u8> {
    let (y, m, d) = date(secs / 86_400);
    let rest = format!("{m:02}{d:02}{:02}{:02}{:02}Z", secs / 3600 % 24, secs / 60 % 60, secs % 60);
    if (1950..2050).contains(&y) { der(0x17, &[format!("{:02}", y % 100).as_bytes(), rest.as_bytes()]) } else { der(0x18, &[format!("{y:04}").as_bytes(), rest.as_bytes()]) }
}

impl Certificate {
    /// A new key and its certificate, good from a day before `now` (seconds since 1970) for `days`.
    pub fn generate(now: u64, days: u64) -> Option<Certificate> {
        let rng = SystemRandom::new();
        let alg = &signature::ECDSA_P256_SHA256_ASN1_SIGNING;
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(alg, &rng).ok()?.as_ref().to_vec();
        let key = EcdsaKeyPair::from_pkcs8(alg, &pkcs8, &rng).ok()?;
        let mut serial = [0u8; 9];
        ring::rand::SecureRandom::fill(&rng, &mut serial).ok()?;
        serial[0] = serial[0] & 0x7f | 0x40;
        let name = der(0x30, &[&der(0x31, &[&der(0x30, &[&der(0x06, &[&[0x55, 0x04, 0x03]]), &der(0x0C, &[b"WebRTC"])])])]);
        let algorithm = der(0x30, &[&der(0x06, &[ECDSA_SHA256])]);
        let expires = now + days * 86_400;
        let tbs = der(0x30, &[
            &der(0xA0, &[&der(0x02, &[&[2]])]),
            &der(0x02, &[&serial]),
            &algorithm,
            &name,
            &der(0x30, &[&time(now.saturating_sub(86_400)), &time(expires)]),
            &name,
            &der(0x30, &[&der(0x30, &[&der(0x06, &[EC_KEY]), &der(0x06, &[P256])]), &der(0x03, &[&[0], key.public_key().as_ref()])]),
        ]);
        let signed = key.sign(&rng, &tbs).ok()?;
        let der = der(0x30, &[&tbs, &algorithm, &der(0x03, &[&[0], signed.as_ref()])]);
        Some(Certificate { der, pkcs8, expires: expires * 1000 })
    }

    /// Sign with the certificate's key (ECDSA, P-256, SHA-256, as ASN.1).
    pub fn sign(&self, message: &[u8]) -> Option<Vec<u8>> {
        let rng = SystemRandom::new();
        let key = EcdsaKeyPair::from_pkcs8(&signature::ECDSA_P256_SHA256_ASN1_SIGNING, &self.pkcs8, &rng).ok()?;
        Some(key.sign(&rng, message).ok()?.as_ref().to_vec())
    }

    /// As session descriptions show it: `AB:CD:...` of the SHA-256.
    pub fn fingerprint(&self) -> String {
        show(&fingerprint("sha-256", &self.der).unwrap_or_default())
    }
}

/// Are the two the same? Told in a time that does not hang on where they differ.
pub fn same(a: &[u8], b: &[u8]) -> bool {
    #[allow(deprecated)]
    ring::constant_time::verify_slices_are_equal(a, b).is_ok()
}

pub fn show(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":")
}

/// The fingerprint of a certificate by a named hash, if it is one that can be trusted.
pub fn fingerprint(hash: &str, cert: &[u8]) -> Option<Vec<u8>> {
    let alg = match hash.to_ascii_lowercase().as_str() {
        "sha-256" => &ring::digest::SHA256,
        "sha-384" => &ring::digest::SHA384,
        "sha-512" => &ring::digest::SHA512,
        _ => return None,
    };
    Some(ring::digest::digest(alg, cert).as_ref().to_vec())
}

/// The public key in a certificate.
#[derive(Debug, PartialEq, Eq, Clone)]
pub enum Key {
    P256(Vec<u8>),
    P384(Vec<u8>),
    Rsa(Vec<u8>),
}

pub fn key_of(cert: &[u8]) -> Option<Key> {
    let (0x30, whole, _) = take(cert)? else { return None };
    let (0x30, mut tbs, _) = take(whole)? else { return None };
    // The version is there or not; then the serial number, the algorithm, the issuer, the dates
    // and the subject; then the key.
    if tbs.first() == Some(&0xA0) {
        tbs = take(tbs)?.2;
    }
    for _ in 0..5 {
        tbs = take(tbs)?.2;
    }
    let (0x30, info, _) = take(tbs)? else { return None };
    let (0x30, alg, rest) = take(info)? else { return None };
    let (0x03, bits, _) = take(rest)? else { return None };
    let (&0, key) = bits.split_first()? else { return None };
    let (0x06, kind, params) = take(alg)? else { return None };
    if kind == RSA_KEY {
        return Some(Key::Rsa(key.to_vec()));
    }
    let (0x06, curve, _) = take(params)? else { return None };
    match (kind == EC_KEY, curve) {
        (true, c) if c == P256 && key.len() == 65 => Some(Key::P256(key.to_vec())),
        (true, c) if c == P384 && key.len() == 97 => Some(Key::P384(key.to_vec())),
        _ => None,
    }
}

/// The ways of signing a handshake that are taken, in the order they are asked for (TLS's numbers).
pub const SCHEMES: [u16; 6] = [0x0403, 0x0503, 0x0804, 0x0805, 0x0401, 0x0501];

/// Did the holder of `key` sign `message`, in the way `scheme` names?
pub fn verify(key: &Key, scheme: u16, message: &[u8], sig: &[u8]) -> bool {
    use signature::*;
    let alg: &dyn VerificationAlgorithm = match (key, scheme) {
        (Key::P256(_), 0x0403) => &ECDSA_P256_SHA256_ASN1,
        (Key::P256(_), 0x0503) => &ECDSA_P256_SHA384_ASN1,
        (Key::P384(_), 0x0503) => &ECDSA_P384_SHA384_ASN1,
        (Key::P384(_), 0x0403) => &ECDSA_P384_SHA256_ASN1,
        (Key::Rsa(_), 0x0401) => &RSA_PKCS1_2048_8192_SHA256,
        (Key::Rsa(_), 0x0501) => &RSA_PKCS1_2048_8192_SHA384,
        (Key::Rsa(_), 0x0804) => &RSA_PSS_2048_8192_SHA256,
        (Key::Rsa(_), 0x0805) => &RSA_PSS_2048_8192_SHA384,
        _ => return false,
    };
    let (Key::P256(k) | Key::P384(k) | Key::Rsa(k)) = key;
    UnparsedPublicKey::new(alg, k).verify(message, sig).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_certificate_is_made_and_its_key_signs() {
        // 2026-12-31 00:00:00 UTC.
        let now = 1_798_675_200;
        let c = Certificate::generate(now, 30).unwrap();
        assert_eq!(c.expires, (now + 30 * 86_400) * 1000);
        let key = key_of(&c.der).unwrap();
        assert!(matches!(&key, Key::P256(k) if k.len() == 65 && k[0] == 4));
        let sig = c.sign(b"what was said").unwrap();
        assert!(verify(&key, 0x0403, b"what was said", &sig));
        assert!(!verify(&key, 0x0403, b"what was not said", &sig));
        assert!(!verify(&key, 0x0401, b"what was said", &sig));
        // It is its own issuer: the signature on it is by its own key.
        let (_, whole, _) = take(&c.der).unwrap();
        let (_, tbs, rest) = take(whole).unwrap();
        let (_, _, rest) = take(rest).unwrap();
        let (_, bits, end) = take(rest).unwrap();
        assert!(end.is_empty());
        assert!(verify(&key, 0x0403, &der(0x30, &[tbs]), &bits[1..]));
        assert_eq!(c.fingerprint().len(), 32 * 3 - 1);
        // The dates are those asked for.
        let text = String::from_utf8_lossy(&c.der).to_string();
        assert!(text.contains("261230000000Z") && text.contains("270130000000Z"), "{text}");
        assert_eq!(date(0), (1970, 1, 1));
        assert_eq!(date(19_782), (2024, 2, 29));
        assert_eq!(time(2_524_608_000)[..6], [0x18, 15, b'2', b'0', b'5', b'0']);
    }

    #[test]
    fn broken_certificates_have_no_key_and_never_panic() {
        let c = Certificate::generate(1_798_675_200, 30).unwrap();
        for n in 0..c.der.len() {
            assert!(key_of(&c.der[..n]).is_none(), "cut at {n}");
        }
        for i in 0..c.der.len() {
            let mut bad = c.der.clone();
            bad[i] ^= 0xff;
            let _ = key_of(&bad);
            bad[i] = 0x84;
            let _ = key_of(&bad);
        }
        assert!(key_of(&[0x30, 0x84, 0xff, 0xff, 0xff, 0xff]).is_none());
        assert!(fingerprint("md5", &c.der).is_none() && fingerprint("sha-1", &c.der).is_none());
        assert_eq!(fingerprint("SHA-256", &c.der).unwrap().len(), 32);
    }
}
