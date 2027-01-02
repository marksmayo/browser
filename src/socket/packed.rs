//! Messages of a WebSocket that are packed for the journey: `permessage-deflate`, as RFC 7692 has it.

use flate2::{Compress, Compression, Decompress, FlushCompress, FlushDecompress, Status};

/// What is offered to a server: that, and that it may say how far back what is sent to it may point.
pub const OFFER: &str = "permessage-deflate; client_max_window_bits";

/// What a packed message ends with, which is not sent.
const TAIL: [u8; 4] = [0, 0, 0xff, 0xff];

/// The most streams that end within one message. Nobody sends more than one or two, and each takes time.
const ENDS: usize = 4096;

/// Packs what is sent and unpacks what comes, as was agreed with the server.
pub struct Packer {
    /// Each message that comes stands by itself, and each that is sent.
    fresh_in: bool,
    fresh_out: bool,
    /// What is sent may point back this many bytes, as a power of two.
    bits: u8,
    from: Decompress,
    /// Made when the first message is sent: many pages only listen.
    to: Option<Compress>,
}

impl Packer {
    /// What a server answered to the offer, in its `Sec-WebSocket-Extensions` headers. Anything that was not
    /// offered, or that makes no sense, is an error, and the connection is not to be used: as in Chrome.
    pub fn agreed(answers: &[&str]) -> Result<Option<Packer>, String> {
        let wrong = || Err("the server agreed to an extension that was not offered".to_string());
        let answer = match answers {
            [] => return Ok(None),
            [one] => one,
            _ => return wrong(),
        };
        let mut parts = answer.split(';').map(|p| p.trim_matches([' ', '\t']));
        if parts.next() != Some("permessage-deflate") {
            return wrong();
        }
        let mut p = Packer { fresh_in: false, fresh_out: false, bits: 15, from: Decompress::new(false), to: None };
        let mut seen: Vec<&str> = Vec::new();
        for part in parts {
            let (name, value) = part.split_once('=').map_or((part, None), |(n, v)| (n.trim_end_matches([' ', '\t']), Some(v.trim_start_matches([' ', '\t']))));
            if seen.contains(&name) {
                return wrong();
            }
            seen.push(name);
            // A number may stand in quotes.
            let value = value.map(|v| v.strip_prefix('"').and_then(|v| v.strip_suffix('"')).unwrap_or(v));
            let bits = value.and_then(|v| (8..=15u8).find(|b| b.to_string() == v));
            match (name, value, bits) {
                ("server_no_context_takeover", None, _) => p.fresh_in = true,
                ("client_no_context_takeover", None, _) => p.fresh_out = true,
                // (However far back the server points, there is room for the most it may.)
                ("server_max_window_bits", _, Some(_)) => {}
                ("client_max_window_bits", _, Some(b)) => p.bits = b,
                _ => return wrong(),
            }
        }
        Ok(Some(p))
    }

    /// A message that came, unpacked. An error is the code to end the connection with: it is no such thing, or
    /// becomes more than `most` bytes.
    pub fn unpack(&mut self, mut data: Vec<u8>, most: usize) -> Result<Vec<u8>, u16> {
        let sent = data.len();
        if sent == 0 {
            return Ok(data);
        }
        data.extend(TAIL);
        let (mut out, mut at, mut ends) = (Vec::new(), 0, 0);
        loop {
            if out.len() == out.capacity() {
                if out.len() > most {
                    return Err(1009);
                }
                // By one more than there may be, to find that there is more.
                out.reserve_exact(out.len().max(4 * data.len()).clamp(1024, 16 << 20).min(most + 1 - out.len()));
            }
            let (was, had) = (self.from.total_in(), out.len());
            let status = self.from.decompress_vec(&data[at..], &mut out, FlushDecompress::Sync).map_err(|_| 1002u16)?;
            let took = (self.from.total_in() - was) as usize;
            at += took;
            if matches!(status, Status::StreamEnd) {
                // One that ends is followed by at least the byte that the tail belongs to (7.2.3.5).
                ends += 1;
                if at >= sent || ends > ENDS {
                    return Err(1002);
                }
                self.from.reset(false);
            } else if out.len() < out.capacity() {
                if at == data.len() {
                    break;
                }
                if took == 0 && out.len() == had {
                    return Err(1002);
                }
            }
        }
        if out.len() > most {
            return Err(1009);
        }
        if self.fresh_in {
            self.from.reset(false);
        }
        Ok(out)
    }

    /// A message to send, packed. None if it is to go as it is.
    pub fn pack(&mut self, data: &[u8]) -> Option<Vec<u8>> {
        // With so little to point back into it is not worth the work.
        if self.bits < 12 {
            return None;
        }
        if data.is_empty() {
            return Some(vec![0]);
        }
        let to = self.to.get_or_insert_with(|| Compress::new(Compression::default(), false));
        let mut out = Vec::with_capacity(data.len() / 2 + 64);
        // What packs here always looks back as far as it can. Where it may not, it is given no more than that at
        // a time, and forgets it after.
        let (piece, forget) = if self.bits < 15 { (1 << self.bits, true) } else { (data.len(), self.fresh_out) };
        for part in data.chunks(piece) {
            let start = to.total_in();
            loop {
                if out.len() == out.capacity() {
                    out.reserve(out.len().max(64));
                }
                let at = (to.total_in() - start) as usize;
                to.compress_vec(&part[at..], &mut out, FlushCompress::Sync).ok()?;
                if (to.total_in() - start) as usize == part.len() && out.len() < out.capacity() {
                    break;
                }
            }
            if forget {
                to.reset();
            }
        }
        out.ends_with(&TAIL).then(|| out.truncate(out.len() - TAIL.len()))?;
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agreed(answer: &str) -> Packer {
        Packer::agreed(&[answer]).unwrap().unwrap()
    }

    /// Bytes with no pattern in them.
    fn noise(n: usize) -> Vec<u8> {
        let mut x = 1u32;
        (0..n).map(|_| { x ^= x << 13; x ^= x >> 17; x ^= x << 5; x as u8 }).collect()
    }

    #[test]
    fn only_what_was_offered_is_agreed_to() {
        assert!(Packer::agreed(&[]).unwrap().is_none());
        for (answer, want) in [
            ("permessage-deflate", (false, false, 15)),
            ("permessage-deflate; server_no_context_takeover", (true, false, 15)),
            ("permessage-deflate;client_no_context_takeover ; server_max_window_bits=8", (false, true, 15)),
            ("permessage-deflate; client_max_window_bits=\"10\"", (false, false, 10)),
            ("permessage-deflate; client_max_window_bits = 15; server_max_window_bits=15", (false, false, 15)),
        ] {
            let p = agreed(answer);
            assert_eq!((p.fresh_in, p.fresh_out, p.bits), want, "{answer}");
        }
        for answer in [
            "", ";", "x-webkit-deflate-frame", "Permessage-Deflate", "permessage-deflate;", "permessage-deflate, permessage-deflate", "permessage-deflate; what",
            "permessage-deflate; client_max_window_bits", "permessage-deflate; server_max_window_bits", "permessage-deflate; client_max_window_bits=7", "permessage-deflate; client_max_window_bits=16",
            "permessage-deflate; client_max_window_bits=010", "permessage-deflate; client_max_window_bits=+9", "permessage-deflate; client_max_window_bits=", "permessage-deflate; client_max_window_bits=\"9",
            "permessage-deflate; server_no_context_takeover=1", "permessage-deflate; client_no_context_takeover=\"\"", "permessage-deflate; server_no_context_takeover; server_no_context_takeover",
            "permessage-deflate; server_max_window_bits=9; server_max_window_bits=9",
        ] {
            assert!(Packer::agreed(&[answer]).is_err(), "{answer}");
        }
        assert!(Packer::agreed(&["permessage-deflate", "permessage-deflate"]).is_err());
    }

    #[test]
    fn the_examples_of_the_rfc_are_unpacked() {
        let mut p = agreed("permessage-deflate");
        let mut is = |bytes: &[u8], want: &str| assert_eq!(p.unpack(bytes.to_vec(), 99).as_deref(), Ok(want.as_bytes()), "{bytes:x?}");
        is(&[0xf2, 0x48, 0xcd, 0xc9, 0xc9, 0x07, 0x00], "Hello");
        // The same again, which points back into the one before.
        is(&[0xf2, 0x00, 0x11, 0x00, 0x00], "Hello");
        // Not packed at all, one that ends, and one in two blocks.
        is(&[0x00, 0x05, 0x00, 0xfa, 0xff, 0x48, 0x65, 0x6c, 0x6c, 0x6f, 0x00], "Hello");
        is(&[0xf3, 0x48, 0xcd, 0xc9, 0xc9, 0x07, 0x00, 0x00], "Hello");
        is(&[0xf2, 0x48, 0x05, 0x00, 0x00, 0x00, 0xff, 0xff, 0xca, 0xc9, 0xc9, 0x07, 0x00], "Hello");
        is(&[0x00], "");
        is(&[], "");
        // One that ends, without the byte after; and what is nothing of the kind.
        assert_eq!(p.unpack(vec![0xf3, 0x48, 0xcd, 0xc9, 0xc9, 0x07, 0x00], 99), Err(1002));
        assert_eq!(agreed("permessage-deflate").unpack(vec![0xff; 9], 99), Err(1002));
        // Where each stands by itself there is nothing to point back into.
        let mut p = agreed("permessage-deflate; server_no_context_takeover");
        for _ in 0..2 {
            assert_eq!(p.unpack(vec![0xf2, 0x48, 0xcd, 0xc9, 0xc9, 0x07, 0x00], 99).as_deref(), Ok(&b"Hello"[..]));
        }
        assert_ne!(p.unpack(vec![0xf2, 0x00, 0x11, 0x00, 0x00], 99).as_deref(), Ok(&b"Hello"[..]));
    }

    #[test]
    fn what_is_packed_is_unpacked_the_same() {
        let text = "one and two and three and ".repeat(4000).into_bytes();
        let messages = [b"Hello".to_vec(), b"Hello".to_vec(), Vec::new(), vec![7], text, noise(100_000), b"Hello".to_vec()];
        for terms in ["", "; client_no_context_takeover", "; client_max_window_bits=12", "; client_max_window_bits=14; client_no_context_takeover"] {
            let mut p = agreed(&format!("permessage-deflate{terms}"));
            // The other side unpacks each by itself, if that is what was agreed.
            let mut other = agreed(if terms.contains("context") { "permessage-deflate; server_no_context_takeover" } else { "permessage-deflate" });
            let sizes: Vec<usize> = messages.iter().map(|m| {
                let sent = p.pack(m).unwrap();
                assert!(other.unpack(sent.clone(), 1 << 20).as_ref() == Ok(m), "{terms} {}", m.len());
                sent.len()
            }).collect();
            assert!(sizes[4] < 10_000 && sizes[5] < 101_000, "{sizes:?}");
            // The second time the same is a word only, if it may point back to the first.
            assert_eq!(sizes[1] < sizes[0], terms.is_empty(), "{sizes:?}");
        }
        assert!(agreed("permessage-deflate; client_max_window_bits=8").pack(b"Hello").is_none());
    }

    #[test]
    fn nothing_points_back_further_than_the_server_allows() {
        let twice = noise(4096).repeat(2);
        assert!(agreed("permessage-deflate").pack(&twice).unwrap().len() < 5000);
        assert!(agreed("permessage-deflate; client_max_window_bits=13").pack(&twice).unwrap().len() < 5000);
        assert!(agreed("permessage-deflate; client_max_window_bits=12").pack(&twice).unwrap().len() > 8192);
    }

    #[test]
    fn a_little_that_is_packed_does_not_become_too_much() {
        let mut p = agreed("permessage-deflate");
        let sent = p.pack(&vec![0; 1 << 20]).unwrap();
        assert!(sent.len() < 3000);
        assert_eq!(agreed("permessage-deflate").unpack(sent.clone(), (1 << 20) - 1), Err(1009));
        assert_eq!(agreed("permessage-deflate").unpack(sent, 1 << 20).map(|m| m.len()), Ok(1 << 20));
        // Nor does it take long: streams that end over and over.
        assert_eq!(agreed("permessage-deflate").unpack([0x03, 0x00].repeat(100_000), 99), Err(1002));
    }

    #[test]
    fn nothing_that_is_sent_breaks_it() {
        let good = agreed("permessage-deflate").pack(&"some words, some more words ".repeat(50).into_bytes()).unwrap();
        for (i, x) in noise(4000).into_iter().enumerate() {
            let mut bad = good.clone();
            let n = bad.len();
            bad[i % n] ^= x;
            let mut p = agreed("permessage-deflate");
            let _ = p.unpack(bad, 10_000).map(|m| assert!(m.len() <= 10_000));
            let _ = p.unpack(noise(i % 300).into_iter().map(|b| b ^ x).collect(), 10_000);
        }
    }
}
