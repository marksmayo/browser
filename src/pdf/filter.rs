//! Stream filters (PDF 32000-1, 7.4): the packings a stream's bytes may be in, one over another.
//! Nothing here trusts a length it is told: every unpacking stops at a size given by the caller.

use super::file::File;
use super::object::{Dict, Obj};

/// A packing that makes a picture, which is undone where pictures are made.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Codec {
    Dct,
    Jpx,
    Jbig2,
}

pub struct Decoded {
    pub data: Vec<u8>,
    /// The filter still to undo, with its parameters.
    pub image: Option<(Codec, Dict)>,
    /// A filter was met that is not known here: the bytes are not what the stream stands for.
    pub unknown: bool,
}

/// Undo the filters a stream's dictionary names, in order. No step makes more than `most` bytes.
pub fn decode(file: &File, dict: &Dict, mut data: Vec<u8>, most: usize) -> Decoded {
    let names = file.at2(dict, "Filter", "F");
    let names: Vec<Obj> = match &names {
        Obj::Name(_) => vec![names.clone()],
        Obj::Array(a) => a.iter().map(|o| file.resolve(o)).collect(),
        _ => Vec::new(),
    };
    let parms = file.at2(dict, "DecodeParms", "DP");
    for (i, name) in names.iter().enumerate().take(16) {
        let p = match &parms {
            Obj::Array(a) => a.get(i).map(|o| file.resolve(o)).unwrap_or(Obj::Null),
            other if i == 0 || names.len() == 1 => other.clone(),
            _ => Obj::Null,
        };
        let none = Dict::default();
        let p = p.dict().unwrap_or(&none);
        let int = |k: &str, or: i64| file.at(p, k).int().unwrap_or(or);
        match name.name().unwrap_or("") {
            "FlateDecode" | "Fl" => data = predict(flate(&data, most), int("Predictor", 1), int("Colors", 1), int("BitsPerComponent", 8), int("Columns", 1)),
            "LZWDecode" | "LZW" => data = predict(lzw(&data, int("EarlyChange", 1) != 0, most), int("Predictor", 1), int("Colors", 1), int("BitsPerComponent", 8), int("Columns", 1)),
            "BrotliDecode" | "Br" => data = predict(brotli(&data, most), int("Predictor", 1), int("Colors", 1), int("BitsPerComponent", 8), int("Columns", 1)),
            "ASCIIHexDecode" | "AHx" => data = ascii_hex(&data),
            "ASCII85Decode" | "A85" => data = ascii85(&data),
            "RunLengthDecode" | "RL" => data = run_length(&data, most),
            "CCITTFaxDecode" | "CCF" => {
                let (cols, rows) = (int("Columns", 1728).clamp(1, 1 << 16) as usize, int("Rows", 0).clamp(0, 1 << 16) as usize);
                let rows = if rows == 0 { file.at2(dict, "Height", "H").int().unwrap_or(0).clamp(0, 1 << 16) as usize } else { rows };
                let black_is_1 = file.at(p, "BlackIs1").bool().unwrap_or(false);
                let aligned = file.at(p, "EncodedByteAlign").bool().unwrap_or(false);
                data = super::ccitt::decode(&data, int("K", 0), cols, rows, black_is_1, aligned, most);
            }
            "DCTDecode" | "DCT" => return Decoded { data, image: Some((Codec::Dct, p.clone())), unknown: false },
            "JPXDecode" => return Decoded { data, image: Some((Codec::Jpx, p.clone())), unknown: false },
            "JBIG2Decode" => return Decoded { data, image: Some((Codec::Jbig2, p.clone())), unknown: false },
            // Deciphering is done before the filters; the filter that names it changes nothing.
            "Crypt" => {}
            _ => return Decoded { data: Vec::new(), image: None, unknown: true },
        }
    }
    Decoded { data, image: None, unknown: false }
}

/// zlib (7.4.4). What a damaged stream gave before it went wrong is kept: half a page is better than none.
pub fn flate(data: &[u8], most: usize) -> Vec<u8> {
    let (out, whole) = inflate(data, true, most);
    if whole || !out.is_empty() {
        return out;
    }
    // Some writers leave the zlib header out.
    inflate(data, false, most).0
}

/// Brotli (RFC 7932), which newer files may be packed with.
fn brotli(data: &[u8], most: usize) -> Vec<u8> {
    use std::io::Read;
    let mut out = Vec::new();
    let _ = brotli_decompressor::Decompressor::new(data, 16384).take(most as u64).read_to_end(&mut out);
    out
}

/// Unpack until the end, the limit, or the first thing wrong: what came out, and whether it was the whole.
fn inflate(data: &[u8], header: bool, most: usize) -> (Vec<u8>, bool) {
    use miniz_oxide::inflate::core::{decompress, inflate_flags, DecompressorOxide};
    use miniz_oxide::inflate::TINFLStatus;
    let flags = inflate_flags::TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF | if header { inflate_flags::TINFL_FLAG_PARSE_ZLIB_HEADER } else { 0 };
    let mut out = vec![0u8; data.len().saturating_mul(2).max(1024).min(most)];
    let mut state = Box::<DecompressorOxide>::default();
    let (mut input, mut at) = (data, 0);
    loop {
        let (status, used, made) = decompress(&mut state, input, &mut out, at, flags);
        at += made;
        match status {
            TINFLStatus::Done => {
                out.truncate(at);
                return (out, true);
            }
            TINFLStatus::HasMoreOutput if out.len() < most && used <= input.len() => {
                input = &input[used..];
                let longer = out.len().saturating_mul(2).max(1024).min(most);
                out.resize(longer, 0);
            }
            _ => {
                out.truncate(at);
                return (out, false);
            }
        }
    }
}

/// Predictors (7.4.4.4): each sample was stored as its difference from its neighbours.
pub fn predict(mut data: Vec<u8>, predictor: i64, colors: i64, bpc: i64, columns: i64) -> Vec<u8> {
    if predictor <= 1 {
        return data;
    }
    let (colors, bpc, columns) = (colors.clamp(1, 32) as usize, bpc.clamp(1, 16) as usize, columns.clamp(1, 1 << 24) as usize);
    // Bytes to a pixel (at least one), and to a row.
    let bpp = (colors * bpc).div_ceil(8);
    let row = (colors * bpc * columns).div_ceil(8);
    if predictor == 2 {
        // TIFF: each sample is the difference from the one to its left.
        for line in data.chunks_mut(row) {
            match bpc {
                8 => {
                    for i in colors..line.len() {
                        line[i] = line[i].wrapping_add(line[i - colors]);
                    }
                }
                16 => {
                    for i in (colors * 2..line.len().saturating_sub(1)).step_by(2) {
                        let v = u16::from_be_bytes([line[i], line[i + 1]]).wrapping_add(u16::from_be_bytes([line[i - colors * 2], line[i - colors * 2 + 1]]));
                        line[i..i + 2].copy_from_slice(&v.to_be_bytes());
                    }
                }
                _ => {
                    // Samples smaller than a byte, taken out and put back bit by bit.
                    let mask = (1u32 << bpc) - 1;
                    let mut left = vec![0u32; colors];
                    let n = line.len() * 8 / bpc;
                    for s in 0..n {
                        let bit = s * bpc;
                        let (byte, shift) = (bit / 8, 8 - bpc - bit % 8);
                        let v = ((line[byte] as u32 >> shift) + left[s % colors]) & mask;
                        left[s % colors] = v;
                        line[byte] = (line[byte] & !((mask as u8) << shift)) | ((v as u8) << shift);
                    }
                }
            }
        }
        return data;
    }
    // PNG: every row starts with a byte that says how it was predicted.
    let mut out = Vec::with_capacity(data.len() / (row + 1) * row);
    let mut prev = vec![0u8; row.min(data.len())];
    for line in data.chunks(row + 1) {
        let kind = line[0];
        let mut cur = line[1..].to_vec();
        for i in 0..cur.len() {
            let a = if i >= bpp { cur[i - bpp] } else { 0 };
            let (b, c) = (prev.get(i).copied().unwrap_or(0), if i >= bpp { prev.get(i - bpp).copied().unwrap_or(0) } else { 0 });
            cur[i] = cur[i].wrapping_add(match kind {
                1 => a,
                2 => b,
                3 => ((a as u16 + b as u16) / 2) as u8,
                4 => {
                    let p = a as i32 + b as i32 - c as i32;
                    let (pa, pb, pc) = ((p - a as i32).abs(), (p - b as i32).abs(), (p - c as i32).abs());
                    if pa <= pb && pa <= pc {
                        a
                    } else if pb <= pc {
                        b
                    } else {
                        c
                    }
                }
                _ => 0,
            });
        }
        out.extend_from_slice(&cur);
        prev = cur;
    }
    data.clear();
    out
}

/// LZW (7.4.4.2): codes of nine to twelve bits, the most significant bit first.
pub fn lzw(data: &[u8], early: bool, most: usize) -> Vec<u8> {
    let mut out = Vec::new();
    // Each entry is the entry it adds a byte to, that byte, and how long it is.
    let mut table: Vec<(u16, u8, u16)> = Vec::with_capacity(4096);
    let reset = |t: &mut Vec<(u16, u8, u16)>| {
        t.clear();
        t.extend((0..258u16).map(|i| (u16::MAX, i as u8, 1)));
    };
    reset(&mut table);
    let (mut bits, mut have, mut width) = (0u32, 0u32, 9u32);
    let mut prev: Option<u16> = None;
    for &b in data {
        bits = bits << 8 | b as u32;
        have += 8;
        while have >= width {
            let code = ((bits >> (have - width)) & ((1 << width) - 1)) as u16;
            have -= width;
            if code == 256 {
                reset(&mut table);
                width = 9;
                prev = None;
                continue;
            }
            if code == 257 || out.len() >= most {
                return out;
            }
            let start = out.len();
            let known = (code as usize) < table.len();
            // A code not yet in the table is the last string with its own first byte added.
            let mut c = if known { code } else { prev.unwrap_or(0) };
            if !known && (prev.is_none() || code as usize != table.len()) {
                return out;
            }
            let len = table[c as usize].2 as usize + (!known) as usize;
            out.resize(start + len, 0);
            let mut at = start + table[c as usize].2 as usize;
            while c != u16::MAX && at > start {
                at -= 1;
                out[at] = table[c as usize].1;
                c = table[c as usize].0;
            }
            if !known {
                out[start + len - 1] = out[start];
            }
            if let Some(p) = prev {
                if table.len() < 4096 {
                    table.push((p, out[start], table[p as usize].2 + 1));
                }
            }
            prev = Some(code);
            let next = table.len() + early as usize;
            width = match next {
                0..=511 => 9,
                512..=1023 => 10,
                1024..=2047 => 11,
                _ => 12,
            };
        }
    }
    out
}

pub fn ascii_hex(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() / 2);
    let mut half = None;
    for &b in data {
        if b == b'>' {
            break;
        }
        if let Some(v) = (b as char).to_digit(16) {
            match half.take() {
                Some(h) => out.push((h * 16 + v) as u8),
                None => half = Some(v),
            }
        }
    }
    if let Some(h) = half {
        out.push((h * 16) as u8);
    }
    out
}

pub fn ascii85(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() * 4 / 5);
    let data = data.strip_prefix(b"<~").unwrap_or(data);
    let (mut group, mut n) = (0u32, 0);
    for &b in data {
        match b {
            b'~' => break,
            b'z' if n == 0 => out.extend_from_slice(&[0; 4]),
            b'!'..=b'u' => {
                group = group.wrapping_mul(85).wrapping_add((b - b'!') as u32);
                n += 1;
                if n == 5 {
                    out.extend_from_slice(&group.to_be_bytes());
                    (group, n) = (0, 0);
                }
            }
            _ => {}
        }
    }
    // A last group of fewer than five stands for one byte fewer than it has characters.
    if n > 1 {
        for _ in n..5 {
            group = group.wrapping_mul(85).wrapping_add(84);
        }
        out.extend_from_slice(&group.to_be_bytes()[..n - 1]);
    }
    out
}

pub fn run_length(data: &[u8], most: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < data.len() && out.len() < most {
        let n = data[i] as usize;
        i += 1;
        match n {
            0..=127 => {
                let end = (i + n + 1).min(data.len());
                out.extend_from_slice(&data[i..end]);
                i = end;
            }
            128 => break,
            _ => {
                let Some(&b) = data.get(i) else { break };
                out.extend(std::iter::repeat_n(b, 257 - n));
                i += 1;
            }
        }
    }
    out
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Pack bytes as LZW with early change, as a writer does: enough to try the reader.
    pub fn lzw_pack(data: &[u8]) -> Vec<u8> {
        let mut table: crate::map::HashMap<Vec<u8>, u16> = (0..256u16).map(|i| (vec![i as u8], i)).collect();
        let (mut out, mut bits, mut have, mut width, mut next) = (Vec::new(), 0u32, 0u32, 9u32, 258u16);
        let put = |code: u16, width: u32, bits: &mut u32, have: &mut u32, out: &mut Vec<u8>| {
            *bits = *bits << width | code as u32;
            *have += width;
            while *have >= 8 {
                out.push((*bits >> (*have - 8)) as u8);
                *have -= 8;
            }
        };
        put(256, width, &mut bits, &mut have, &mut out);
        let mut cur: Vec<u8> = Vec::new();
        for &b in data {
            let mut longer = cur.clone();
            longer.push(b);
            if table.contains_key(&longer) {
                cur = longer;
                continue;
            }
            put(table[&cur], width, &mut bits, &mut have, &mut out);
            table.insert(longer, next);
            next += 1;
            width = match next as usize {
                0..=511 => 9,
                512..=1023 => 10,
                1024..=2047 => 11,
                _ => 12,
            };
            if next >= 4094 {
                put(256, width, &mut bits, &mut have, &mut out);
                table = (0..256u16).map(|i| (vec![i as u8], i)).collect();
                (next, width) = (258, 9);
            }
            cur = vec![b];
        }
        if !cur.is_empty() {
            put(table[&cur], width, &mut bits, &mut have, &mut out);
            // The reader has one more entry by now than when this code's width was reckoned.
            width = match next as usize + 1 {
                0..=511 => 9,
                512..=1023 => 10,
                1024..=2047 => 11,
                _ => 12,
            };
        }
        put(257, width, &mut bits, &mut have, &mut out);
        if have > 0 {
            out.push((bits << (8 - have)) as u8);
        }
        out
    }

    pub fn zlib(data: &[u8]) -> Vec<u8> {
        miniz_oxide::deflate::compress_to_vec_zlib(data, 6)
    }

    #[test]
    fn each_packing_is_undone() {
        // 7.4.2, ASCIIHexDecode; 7.4.3, ASCII85Decode.
        assert_eq!(ascii_hex(b"48 65 6c\n6C 6f 2>garbage"), b"Hello ");
        assert_eq!(ascii85(b"<~87cURD]i,\"Ebo80~>"), b"Hello World!");
        assert_eq!(ascii85(b"z!!!!!\n~>"), [0u8; 8]);
        assert_eq!(ascii85(b"87cURDZ~>"), b"Hello");
        // 7.4.5, RunLengthDecode: copy a run, repeat a byte, stop at 128.
        assert_eq!(run_length(&[2, b'a', b'b', b'c', 254, b'x', 0, b'!', 128, 9, 9], 100), b"abcxxx!");
        assert_eq!(run_length(&[129, b'x'], 10).len(), 128, "a run is allowed to end past the limit, but nothing is begun after it");
        // 7.4.4, Flate: whole, cut short (what came out is kept), and without its header.
        let text: Vec<u8> = b"the quick brown fox ".iter().copied().cycle().take(5000).collect();
        let packed = zlib(&text);
        assert_eq!(flate(&packed, 1 << 20), text);
        let cut = flate(&packed[..packed.len() / 2], 1 << 20);
        assert!(!cut.is_empty() && cut.len() < text.len() && text.starts_with(&cut));
        assert_eq!(flate(&miniz_oxide::deflate::compress_to_vec(&text, 6), 1 << 20), text);
        assert!(flate(b"not zlib at all", 1 << 20).is_empty());
        // 7.4.4.2, LZW, through enough codes that they grow to twelve bits and the table is cleared.
        let long: Vec<u8> = (0..60_000u32).map(|i| (i * i / 7 % 251) as u8).collect();
        assert_eq!(lzw(&lzw_pack(&long), true, 1 << 20), long);
        assert_eq!(lzw(&[0x80, 0x0B, 0x60, 0x50, 0x22, 0x0C, 0x0C, 0x85, 0x01], true, 100), [45, 45, 45, 45, 45, 65, 45, 45, 45, 66]);
    }

    #[test]
    fn a_stream_that_unpacks_to_far_more_than_it_is_stops_at_the_limit() {
        // A megabyte of noughts packs to a thousand bytes; packed again and again it is a bomb.
        let big = zlib(&vec![0u8; 8 << 20]);
        assert!(big.len() < 16_000);
        let out = flate(&big, 1 << 20);
        assert!(out.len() <= 1 << 20, "{}", out.len());
        assert!(lzw(&lzw_pack(&vec![7u8; 1 << 20]), true, 1000).len() < 6000);
        assert!(run_length(&[255, 0].repeat(100_000), 5000).len() < 5200);
    }

    #[test]
    fn predictors_put_back_what_was_taken_away() {
        // 7.4.4.4. PNG, each kind of row: none, sub, up, average, Paeth; three bytes to a pixel.
        let rows: [&[u8]; 5] = [&[0, 10, 20, 30, 40, 50, 60], &[1, 10, 20, 30, 1, 1, 1], &[2, 1, 1, 1, 1, 1, 1], &[3, 4, 4, 4, 4, 4, 4], &[4, 1, 2, 3, 4, 5, 6]];
        let out = predict(rows.concat(), 15, 3, 8, 2);
        assert_eq!(&out[..12], &[10, 20, 30, 40, 50, 60, 10, 20, 30, 11, 21, 31]);
        assert_eq!(&out[12..18], &[11, 21, 31, 12, 22, 32]);
        assert_eq!(&out[18..24], &[9, 14, 19, 14, 22, 29]);
        assert_eq!(&out[24..30], &[10, 16, 22, 18, 27, 35]);
        // TIFF, eight bits and one.
        assert_eq!(predict(vec![1, 1, 1, 1, 5, 0, 0, 0], 2, 1, 8, 4), [1, 2, 3, 4, 5, 5, 5, 5]);
        assert_eq!(predict(vec![0b1000_0001], 2, 1, 1, 8), [0b1111_1110]);
        assert_eq!(predict(vec![0, 1, 0, 2, 0, 3], 2, 1, 16, 3), [0, 1, 0, 3, 0, 6]);
        // A predictor of one changes nothing, and absurd parameters do not upset anything.
        assert_eq!(predict(vec![1, 2, 3], 1, 1, 8, 1), [1, 2, 3]);
        assert!(predict(vec![1, 2, 3], 12, i64::MAX, i64::MAX, i64::MAX).len() <= 1 << 26);
    }
}
