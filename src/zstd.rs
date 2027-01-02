//! Unpacking what servers send as `Content-Encoding: zstd` (RFC 8878, 9659), with `ruzstd` for the frames
//! themselves. What is here is what that leaves to its user: several frames in a row, those to be skipped,
//! and how much memory a stranger may have us use.

use ruzstd::decoding::errors::{FrameDecoderError, ReadFrameHeaderError};
use ruzstd::decoding::{BlockDecodingStrategy, FrameDecoder};
use std::io::{Error, ErrorKind, Read, Result};

/// How far back a frame may refer, which is what has to be kept in memory: as RFC 9659 has it for the web.
const WINDOW: u64 = 8 << 20;

pub struct Unpack<R: Read> {
    from: R,
    frame: FrameDecoder,
    /// A frame has begun, and there is more to have of it.
    inside: bool,
}

impl<R: Read> Unpack<R> {
    pub fn new(from: R) -> Unpack<R> {
        let mut frame = FrameDecoder::new();
        frame.set_max_window_size(WINDOW);
        Unpack { from, frame, inside: false }
    }

    /// Go on to the next frame. False if nothing more comes.
    fn next(&mut self) -> Result<bool> {
        let mut head = Vec::new();
        self.from.by_ref().take(4).read_to_end(&mut head)?;
        if head.is_empty() {
            return Ok(false);
        }
        match self.frame.init(head.chain(&mut self.from)) {
            Ok(()) => self.inside = true,
            // Something for programs that know of it, and not for us.
            Err(FrameDecoderError::ReadFrameHeaderError(ReadFrameHeaderError::SkipFrame { length, .. })) => {
                let gone = std::io::copy(&mut self.from.by_ref().take(length as u64), &mut std::io::sink())?;
                if gone < length as u64 {
                    return Err(ErrorKind::UnexpectedEof.into());
                }
            }
            Err(e) => return Err(Error::other(e)),
        }
        Ok(true)
    }

    /// What was unpacked but not handed out when the rest did not come: a frame keeps back what later parts
    /// of it may refer to.
    pub fn rest(&mut self) -> Vec<u8> {
        if !std::mem::take(&mut self.inside) {
            return Vec::new();
        }
        // An empty last block ends the frame (with four bytes for its checksum, if it has one), and lets go of it.
        let _ = self.frame.decode_blocks(&[1u8, 0, 0, 0, 0, 0, 0][..], BlockDecodingStrategy::UptoBlocks(1));
        self.frame.collect().unwrap_or_default()
    }
}

impl<R: Read> Read for Unpack<R> {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            if !self.inside && !self.next()? {
                return Ok(0);
            }
            if !self.inside {
                continue;
            }
            let n = self.frame.read(buf)?;
            if n > 0 {
                return Ok(n);
            }
            if self.frame.is_finished() {
                self.inside = false;
                continue;
            }
            self.frame.decode_blocks(&mut self.from, BlockDecodingStrategy::UptoBlocks(1)).map_err(Error::other)?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made by Facebook's own library (`zlib.zstdCompressSync` of Node): "hello" 300 times over, with a number
    /// after each, at level 19 and with a checksum.
    const REAL: &str = "28b52ffd64f20745080006152b0fe0190e20a8c2f4524a99524a8dc3012700250025005c4cd1c85d2ea468e42e172f1ab9cb858b46ee72d1a291bb5cb068e42eb7a291bb5c0c820004012377b970d1c85d2e5a3472970b168ddce562452377b98858d1c85d2eaa68e42e17543472375cb068e42e172b1ab9cb45b068e42e17553472970b2a1ab9cbc5148ddce5428a46ee72f1a2452377b9a8a291bb5c50d1c85d2ea668e42e17523472978b178ddce5c2452377b968d1c8dd812ba811909f35f12b6b1154583f27dd6cfcb565cd6ae3d79675968d5fdbaca30c814ed297564d35495fba2ad524fdd2aa74fdc5422420c784fd31c2fe98b03f26dc1f13f6c784fd63c2fe1830a9806d0b008030031340ad029c02b36c";

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect()
    }

    fn whole(bytes: &[u8]) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        Unpack::new(bytes).read_to_end(&mut out).map(|_| out)
    }

    fn pack(plain: &[u8]) -> Vec<u8> {
        ruzstd::encoding::compress_to_vec(plain, ruzstd::encoding::CompressionLevel::Fastest)
    }

    fn lines() -> Vec<u8> {
        (0..300).map(|i| format!("hello{i}")).collect::<String>().into_bytes()
    }

    #[test]
    fn frames_are_unpacked_one_after_another() {
        assert_eq!(whole(b"").unwrap(), b"");
        assert_eq!(whole(&hex(REAL)).unwrap(), lines());
        let (a, b) = (pack(b"hello"), pack(b" world"));
        assert_eq!(whole(&a).unwrap(), b"hello");
        assert_eq!(whole(&[a.clone(), b.clone()].concat()).unwrap(), b"hello world");
        // One to be skipped may stand anywhere.
        let skip = [0x50, 0x2a, 0x4d, 0x18, 3, 0, 0, 0, 1, 2, 3];
        assert_eq!(whole(&[&skip[..], &a, &skip, &b, &skip].concat()).unwrap(), b"hello world");
        // In whatever pieces it is asked for.
        let (packed, mut out) = (hex(REAL), Vec::new());
        let mut u = Unpack::new(&packed[..]);
        let mut buf = [0u8; 7];
        loop {
            match u.read(&mut buf).unwrap() {
                0 => break,
                n => out.extend_from_slice(&buf[..n]),
            }
        }
        assert_eq!(out, lines());
    }

    #[test]
    fn what_is_no_frame_is_an_error() {
        let a = pack(b"hello");
        for bad in [&b"hello"[..], b"he", &[&a[..], b"junk"].concat(), &[&a[..], b"j"].concat(), &a[..a.len() - 1], &a[..5], &[0x50, 0x2a, 0x4d, 0x18, 3, 0, 0, 0, 1]] {
            assert!(whole(bad).is_err(), "{bad:?}");
        }
        // A dictionary that nobody has: its number follows the descriptor.
        assert!(whole(&[0x28, 0xb5, 0x2f, 0xfd, 0x21, 7, 1, 9, 0, 0, b'x']).is_err());
    }

    #[test]
    fn a_frame_may_not_ask_for_more_memory_than_browsers_give() {
        // A window of 8 MB (2 to the 10 + 13), and the next larger; each with one block of a byte a hundred times over.
        let frame = |window: u8| [&[0x28, 0xb5, 0x2f, 0xfd, 0, window][..], &[(100u32 << 3 | 1 << 1 | 1) as u8, (100u32 << 3 >> 8) as u8, 0, b'x']].concat();
        assert_eq!(whole(&frame(13 << 3)).unwrap(), [b'x'; 100]);
        assert!(whole(&frame(13 << 3 | 1)).is_err());
        assert!(whole(&frame(0xff)).is_err());
        // One that is to be unpacked in a single piece, and says it is of a million million bytes.
        assert!(whole(&[0x28, 0xb5, 0x2f, 0xfd, 0xe0, 0, 0, 0, 0, 0, 1, 0, 0, 1, 0, 0]).is_err());
    }

    #[test]
    fn of_one_cut_short_there_is_what_came() {
        let packed = hex(REAL);
        let mut u = Unpack::new(&packed[..packed.len() - 4]);
        let mut out = Vec::new();
        assert!(u.read_to_end(&mut out).is_err());
        out.extend(u.rest());
        assert_eq!(out, lines());
        assert!(u.rest().is_empty());
        // Nothing is made out of a beginning that holds no whole block, nor of none.
        let mut u = Unpack::new(&packed[..20]);
        assert!(u.read_to_end(&mut Vec::new()).is_err() && u.rest().is_empty());
        assert!(Unpack::new(&b""[..]).rest().is_empty());
    }

    #[test]
    fn nothing_that_is_sent_breaks_it() {
        // Every byte of a frame made another, one at a time, and every end cut off: what comes of it is of no
        // interest, as long as something does.
        let packed = hex(REAL);
        for i in 0..packed.len() {
            let _ = whole(&packed[..i]);
            for v in [0, 1, 0x7f, 0x80, 0xff, packed[i] ^ 1, packed[i] ^ 0x10, packed[i].wrapping_add(1)] {
                let mut p = packed.clone();
                p[i] = v;
                let mut u = Unpack::new(&p[..]);
                let _ = u.by_ref().take(1 << 20).read_to_end(&mut Vec::new());
                let _ = u.rest();
            }
        }
    }
}
