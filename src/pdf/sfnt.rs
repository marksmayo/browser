//! TrueType and OpenType font files as PDFs embed them: often cut down to the glyphs used, and
//! often without the tables a font needs anywhere else (names, a character map). So they are read
//! here table by table, asking for no more than the outlines need.

use super::font::Seg;
use super::names;

fn u16_at(d: &[u8], o: usize) -> u16 {
    d.get(o..o + 2).map_or(0, |b| u16::from_be_bytes([b[0], b[1]]))
}

fn i16_at(d: &[u8], o: usize) -> i16 {
    u16_at(d, o) as i16
}

fn u32_at(d: &[u8], o: usize) -> u32 {
    d.get(o..o + 4).map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

pub struct Sfnt {
    data: Vec<u8>,
    tables: Vec<([u8; 4], usize, usize)>,
    /// Units to the em.
    pub upm: f32,
    long_loca: bool,
    pub glyphs: usize,
    /// How many glyphs have a width of their own in `hmtx`.
    metrics: usize,
}

impl Sfnt {
    pub fn parse(data: Vec<u8>) -> Option<Sfnt> {
        // A collection: its first font.
        let start = if data.starts_with(b"ttcf") { u32_at(&data, 12) as usize } else { 0 };
        let n = u16_at(&data, start + 4) as usize;
        let mut tables = Vec::new();
        for i in 0..n.min(256) {
            let rec = start + 12 + i * 16;
            let tag = data.get(rec..rec + 4)?;
            let (off, len) = (u32_at(&data, rec + 8) as usize, u32_at(&data, rec + 12) as usize);
            if off <= data.len() {
                tables.push(([tag[0], tag[1], tag[2], tag[3]], off, len.min(data.len() - off)));
            }
        }
        if tables.is_empty() {
            return None;
        }
        let mut f = Sfnt { data, tables, upm: 1000.0, long_loca: false, glyphs: 0, metrics: 0 };
        if let Some((upm, long)) = f.table(b"head").map(|head| (u16_at(head, 18), i16_at(head, 50) != 0)) {
            f.upm = if (16..=16384).contains(&upm) { upm as f32 } else { 1000.0 };
            f.long_loca = long;
        }
        f.glyphs = f.table(b"maxp").map_or(0, |t| u16_at(t, 4) as usize);
        f.metrics = f.table(b"hhea").map_or(0, |t| u16_at(t, 34) as usize);
        if f.glyphs == 0 {
            // Without the table that says how many, as many as have a place.
            f.glyphs = f.table(b"loca").map_or(0, |t| (t.len() / if f.long_loca { 4 } else { 2 }).saturating_sub(1)).min(65535);
        }
        Some(f)
    }

    pub fn table(&self, tag: &[u8; 4]) -> Option<&[u8]> {
        self.tables.iter().find(|t| &t.0 == tag).map(|t| &self.data[t.1..t.1 + t.2])
    }

    /// The outlines are TrueType's own (not CFF in an OpenType wrapper).
    pub fn has_glyf(&self) -> bool {
        self.table(b"glyf").is_some() && self.table(b"loca").is_some()
    }

    /// How far a glyph moves the pen, in units of the font.
    pub fn advance(&self, gid: u32) -> Option<f32> {
        let hmtx = self.table(b"hmtx")?;
        if self.metrics == 0 {
            return None;
        }
        let i = (gid as usize).min(self.metrics - 1);
        (i * 4 + 2 <= hmtx.len()).then(|| u16_at(hmtx, i * 4) as f32)
    }

    fn glyph_data(&self, gid: u32) -> Option<&[u8]> {
        let (loca, glyf) = (self.table(b"loca")?, self.table(b"glyf")?);
        let g = gid as usize;
        let (a, b) = if self.long_loca {
            if g * 4 + 8 > loca.len() {
                return None;
            }
            (u32_at(loca, g * 4) as usize, u32_at(loca, g * 4 + 4) as usize)
        } else {
            if g * 2 + 4 > loca.len() {
                return None;
            }
            (u16_at(loca, g * 2) as usize * 2, u16_at(loca, g * 2 + 2) as usize * 2)
        };
        // One that ends before it starts is of a table put together wrongly: it says itself how long it is.
        let b = if b < a { glyf.len() } else { b.min(glyf.len()) };
        glyf.get(a..b).filter(|d| d.len() >= 10)
    }

    /// A glyph's outline in units of the font, added to `out`.
    pub fn outline(&self, gid: u32, out: &mut Vec<Seg>) {
        let mut budget = 64;
        self.outline_at(gid, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], out, 0, &mut budget);
    }

    fn outline_at(&self, gid: u32, m: [f32; 6], out: &mut Vec<Seg>, depth: usize, budget: &mut usize) {
        let Some(d) = self.glyph_data(gid) else { return };
        if *budget == 0 || out.len() > 100_000 {
            return;
        }
        *budget -= 1;
        let to = |x: f32, y: f32| (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]);
        let contours = i16_at(d, 0);
        if contours < 0 {
            // Made of other glyphs, each moved and maybe scaled.
            if depth > 6 {
                return;
            }
            let mut p = 10;
            loop {
                let (flags, part) = (u16_at(d, p), u16_at(d, p + 2));
                p += 4;
                let (dx, dy);
                if flags & 1 != 0 {
                    (dx, dy) = (i16_at(d, p) as f32, i16_at(d, p + 2) as f32);
                    p += 4;
                } else {
                    (dx, dy) = (d.get(p).map_or(0, |&b| b as i8) as f32, d.get(p + 1).map_or(0, |&b| b as i8) as f32);
                    p += 2;
                }
                // Offsets that are not distances but numbers of points to bring together are rare, and taken for no offset.
                let (dx, dy) = if flags & 2 != 0 { (dx, dy) } else { (0.0, 0.0) };
                let f = |o: usize| i16_at(d, o) as f32 / 16384.0;
                let mut t = [1.0, 0.0, 0.0, 1.0];
                if flags & 8 != 0 {
                    t = [f(p), 0.0, 0.0, f(p)];
                    p += 2;
                } else if flags & 0x40 != 0 {
                    t = [f(p), 0.0, 0.0, f(p + 2)];
                    p += 4;
                } else if flags & 0x80 != 0 {
                    t = [f(p), f(p + 2), f(p + 4), f(p + 6)];
                    p += 8;
                }
                let inner = [m[0] * t[0] + m[2] * t[1], m[1] * t[0] + m[3] * t[1], m[0] * t[2] + m[2] * t[3], m[1] * t[2] + m[3] * t[3], m[0] * dx + m[2] * dy + m[4], m[1] * dx + m[3] * dy + m[5]];
                self.outline_at(part as u32, inner, out, depth + 1, budget);
                if flags & 0x20 == 0 || p + 4 > d.len() {
                    break;
                }
            }
            return;
        }
        let n = contours as usize;
        let ends: Vec<usize> = (0..n).map(|i| u16_at(d, 10 + i * 2) as usize).collect();
        let points = ends.last().map_or(0, |e| e + 1);
        let mut p = 10 + n * 2;
        p += 2 + u16_at(d, p) as usize;
        if points == 0 || points > 20_000 || p > d.len() {
            return;
        }
        let mut flags = Vec::with_capacity(points);
        while flags.len() < points {
            let Some(&f) = d.get(p) else { return };
            p += 1;
            flags.push(f);
            if f & 8 != 0 {
                let Some(&again) = d.get(p) else { return };
                p += 1;
                for _ in 0..again {
                    flags.push(f);
                }
            }
        }
        flags.truncate(points);
        let mut coords = |short: u8, same: u8| -> Option<Vec<f32>> {
            let mut v = 0i32;
            let mut out = Vec::with_capacity(points);
            for &f in &flags {
                if f & short != 0 {
                    let b = *d.get(p)? as i32;
                    p += 1;
                    v += if f & same != 0 { b } else { -b };
                } else if f & same == 0 {
                    if p + 2 > d.len() {
                        return None;
                    }
                    v += i16_at(d, p) as i32;
                    p += 2;
                }
                out.push(v as f32);
            }
            Some(out)
        };
        let Some(xs) = coords(2, 16) else { return };
        let Some(ys) = coords(4, 32) else { return };
        let mut first = 0;
        for &end in &ends {
            if end < first || end >= points {
                break;
            }
            let k = end - first + 1;
            let at = |i: usize| {
                let j = first + i % k;
                (to(xs[j], ys[j]), flags[j] & 1 != 0)
            };
            let mid = |a: (f32, f32), b: (f32, f32)| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
            // Start on a point that is on the curve, or between two that are not.
            let from = (0..k).find(|&i| at(i).1);
            let (start, begin) = match from {
                Some(i) => (at(i).0, i + 1),
                None => (mid(at(0).0, at(1).0), 1),
            };
            out.push(Seg::Move(start));
            let mut ctrl: Option<(f32, f32)> = None;
            for i in 0..k {
                let (pt, on) = at(begin + i);
                match (ctrl, on) {
                    (None, true) => out.push(Seg::Line(pt)),
                    (None, false) => ctrl = Some(pt),
                    (Some(c), true) => {
                        out.push(Seg::Quad(c, pt));
                        ctrl = None;
                    }
                    (Some(c), false) => {
                        out.push(Seg::Quad(c, mid(c, pt)));
                        ctrl = Some(pt);
                    }
                }
            }
            if let Some(c) = ctrl {
                out.push(Seg::Quad(c, start));
            }
            out.push(Seg::Close);
            first = end + 1;
        }
    }

    /// The character maps the font has: platform, encoding, and where each lies in the table.
    pub fn cmaps(&self) -> Vec<(u16, u16, usize)> {
        let Some(t) = self.table(b"cmap") else { return Vec::new() };
        (0..u16_at(t, 2) as usize).take(64).map(|i| (u16_at(t, 4 + i * 8), u16_at(t, 6 + i * 8), u32_at(t, 8 + i * 8) as usize)).filter(|c| c.2 < t.len()).collect()
    }

    pub fn cmap(&self, platform: u16, encoding: u16) -> Option<usize> {
        self.cmaps().into_iter().find(|c| c.0 == platform && c.1 == encoding).map(|c| c.2)
    }

    /// The glyph of this name, by the table of names (`post`). `guess`: without one, the glyphs
    /// are taken to come in the order most fonts have them.
    pub fn by_name(&self, name: &str, guess: bool) -> Option<u32> {
        let post = self.table(b"post").unwrap_or(&[]);
        // The order every Macintosh font had: ASCII from the fourth on, then the rest of its character set.
        let usual = names::MAC_ROMAN.iter().position(|n| *n == name).and_then(|code| match code {
            0x20..=0x7E => Some(code - 29),
            0x80..=0xFF => Some(code - 30),
            _ => None,
        });
        if u32_at(post, 0) != 0x0002_0000 {
            return usual.filter(|&g| (guess || u32_at(post, 0) == 0x0001_0000) && g < self.glyphs).map(|g| g as u32);
        }
        // Of each glyph a number: below 258 one of the usual names, else one of those written after.
        let count = u16_at(post, 32) as usize;
        let (mut at, mut own) = (34 + count * 2, None);
        for i in 0..count {
            let Some(&long) = post.get(at) else { break };
            if post.get(at + 1..at + 1 + long as usize) == Some(name.as_bytes()) {
                own = Some(i + 258);
                break;
            }
            at += 1 + long as usize;
        }
        (0..count).find(|g| Some(u16_at(post, 34 + g * 2) as usize) == own.or(usual)).map(|g| g as u32)
    }

    /// The glyph a character map (at `sub` in the table) has for a code; 0 for none.
    pub fn lookup(&self, sub: usize, code: u32) -> u32 {
        let Some(t) = self.table(b"cmap").and_then(|t| t.get(sub..)) else { return 0 };
        match u16_at(t, 0) {
            0 => t.get(6 + code as usize).filter(|_| code < 256).map_or(0, |&g| g as u32),
            4 => {
                let segs = u16_at(t, 6) as usize / 2;
                let (ends, starts, deltas, offsets) = (14, 16 + segs * 2, 16 + segs * 4, 16 + segs * 6);
                if code > 0xFFFF {
                    return 0;
                }
                // The first part that ends at or after the code.
                let (mut lo, mut hi) = (0, segs);
                while lo < hi {
                    let mid = (lo + hi) / 2;
                    if (u16_at(t, ends + mid * 2) as u32) < code {
                        lo = mid + 1;
                    } else {
                        hi = mid;
                    }
                }
                if lo >= segs || u16_at(t, starts + lo * 2) as u32 > code {
                    return 0;
                }
                let (start, delta, off) = (u16_at(t, starts + lo * 2), u16_at(t, deltas + lo * 2), u16_at(t, offsets + lo * 2));
                if off == 0 {
                    return (code as u16).wrapping_add(delta) as u32;
                }
                let g = u16_at(t, offsets + lo * 2 + off as usize + (code as usize - start as usize) * 2);
                if g == 0 { 0 } else { g.wrapping_add(delta) as u32 }
            }
            6 => {
                let (first, count) = (u16_at(t, 6) as u32, u16_at(t, 8) as u32);
                if code >= first && code - first < count { u16_at(t, 10 + (code - first) as usize * 2) as u32 } else { 0 }
            }
            12 | 13 => {
                let groups = u32_at(t, 12) as usize;
                let (mut lo, mut hi) = (0, groups.min(t.len() / 12));
                while lo < hi {
                    let mid = (lo + hi) / 2;
                    let g = 16 + mid * 12;
                    let (a, b, first) = (u32_at(t, g), u32_at(t, g + 4), u32_at(t, g + 8));
                    if code < a {
                        hi = mid;
                    } else if code > b {
                        lo = mid + 1;
                    } else {
                        return if u16_at(t, 0) == 12 { first.wrapping_add(code - a) } else { first };
                    }
                }
                0
            }
            _ => 0,
        }
    }

    /// Every code a character map has a glyph for, with the glyph: to read a map backwards.
    /// Only the first sixty-five thousand codes are tried.
    pub fn pairs(&self, sub: usize) -> Vec<(u32, u32)> {
        (0..=0xFFFFu32).filter_map(|c| Some((c, self.lookup(sub, c))).filter(|p| p.1 != 0)).collect()
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A font file of two glyphs: nothing, and a triangle with a curved side; the letter A is the
    /// second, in a Windows character map and a Macintosh one.
    pub fn tiny() -> Vec<u8> {
        let be16 = |v: i32| (v as u16).to_be_bytes().to_vec();
        let be32 = |v: u32| v.to_be_bytes().to_vec();
        let mut head = vec![0u8; 54];
        head[18..20].copy_from_slice(&be16(1000));
        let mut maxp = vec![0u8; 6];
        maxp[4..6].copy_from_slice(&be16(2));
        let mut hhea = vec![0u8; 36];
        hhea[34..36].copy_from_slice(&be16(2));
        let hmtx = [be16(500), be16(0), be16(700), be16(0)].concat();
        // One contour of four points: (100,0) (600,0) on the curve, (600,700) off it, (100,700) on.
        let glyph = [
            be16(1), be16(100), be16(0), be16(600), be16(700),
            be16(3), be16(0),
            vec![1, 1, 0, 1],
            [be16(100), be16(500), be16(0), be16(-500)].concat(),
            [be16(0), be16(0), be16(700), be16(0)].concat(),
        ]
        .concat();
        let loca = [be16(0), be16(0), be16((glyph.len() / 2) as i32)].concat();
        let sub4 = [be16(4), be16(32), be16(0), be16(4), be16(4), be16(1), be16(0), be16(65), be16(0xFFFF), be16(0), be16(65), be16(0xFFFF), be16(1 - 65), be16(1), be16(0), be16(0)].concat();
        let mut sub0 = [be16(0), be16(262), be16(0)].concat();
        sub0.extend((0..256).map(|c| (c == 65) as u8));
        let cmap = [be16(0), be16(2), be16(3), be16(1), be32(20), be16(1), be16(0), be32(20 + sub4.len() as u32), sub4, sub0].concat();
        let tables: Vec<(&[u8; 4], Vec<u8>)> = vec![(b"cmap", cmap), (b"glyf", glyph), (b"head", head), (b"hhea", hhea), (b"hmtx", hmtx), (b"loca", loca), (b"maxp", maxp)];
        let mut out = [be32(0x0001_0000), be16(tables.len() as i32), be16(0), be16(0), be16(0)].concat();
        let mut at = 12 + tables.len() * 16;
        let mut body = Vec::new();
        for (tag, data) in &tables {
            out.extend_from_slice(*tag);
            out.extend(be32(0));
            out.extend(be32(at as u32));
            out.extend(be32(data.len() as u32));
            body.extend_from_slice(data);
            let pad = (4 - data.len() % 4) % 4;
            body.extend(std::iter::repeat_n(0u8, pad));
            at += data.len() + pad;
        }
        out.extend(body);
        out
    }

    #[test]
    fn a_small_font_gives_its_outlines_widths_and_characters() {
        let f = Sfnt::parse(tiny()).unwrap();
        assert_eq!((f.upm, f.glyphs, f.advance(0), f.advance(1), f.advance(9)), (1000.0, 2, Some(500.0), Some(700.0), Some(700.0)));
        assert!(f.has_glyf());
        let (win, mac) = (f.cmap(3, 1).unwrap(), f.cmap(1, 0).unwrap());
        assert_eq!((f.lookup(win, 65), f.lookup(win, 66), f.lookup(mac, 65), f.lookup(mac, 64), f.lookup(win, 0x1F600)), (1, 0, 1, 0, 0));
        assert_eq!(f.pairs(win), [(65, 1)]);
        let mut out = Vec::new();
        f.outline(1, &mut out);
        assert_eq!(out, [Seg::Move((100.0, 0.0)), Seg::Line((600.0, 0.0)), Seg::Quad((600.0, 700.0), (100.0, 700.0)), Seg::Line((100.0, 0.0)), Seg::Close]);
        // The empty glyph, and glyphs there are none of, draw nothing.
        let mut none = Vec::new();
        f.outline(0, &mut none);
        f.outline(7, &mut none);
        assert!(none.is_empty());
    }

    #[test]
    fn glyphs_are_found_by_name() {
        // OpenType, `post`: version 2 has a number for each glyph, and names of its own after them.
        let post = |start: u32, rest: &[u8]| Sfnt { data: [&start.to_be_bytes()[..], &[0; 28], rest].concat(), tables: vec![(*b"post", 0, 32 + rest.len())], upm: 1000.0, long_loca: false, glyphs: 200, metrics: 0 };
        let two = post(0x0002_0000, &[0, 4, 0, 0, 1, 3, 0, 36, 1, 2, 2, b'a', b'b', 3, b'f', b'_', b'i']);
        assert_eq!(["f_i", "A", "ab", "B", "gone"].map(|n| two.by_name(n, true)), [Some(1), Some(2), Some(3), None, None]);
        // Version 1 is the usual order, and so is what is guessed for a font that says nothing.
        assert_eq!(["A", "Adieresis", "gone"].map(|n| post(0x0001_0000, &[]).by_name(n, false)), [Some(36), Some(98), None]);
        assert_eq!([true, false].map(|guess| post(0x0003_0000, &[]).by_name("M", guess)), [Some(48), None]);
    }

    #[test]
    fn font_files_cut_anywhere_do_no_harm() {
        let whole = tiny();
        for cut in 0..whole.len() {
            if let Some(f) = Sfnt::parse(whole[..cut].to_vec()) {
                let mut out = Vec::new();
                f.outline(1, &mut out);
                f.advance(1);
                if let Some(c) = f.cmap(3, 1) {
                    f.lookup(c, 65);
                }
            }
        }
        // Every byte in turn made as large as it can be: lengths, counts and offsets that lie.
        for i in 0..whole.len() {
            let mut bad = whole.clone();
            bad[i] = 0xFF;
            if let Some(f) = Sfnt::parse(bad) {
                let mut out = Vec::new();
                f.outline(1, &mut out);
                f.outline(0, &mut out);
                for c in f.cmaps() {
                    f.lookup(c.2, 65);
                }
            }
        }
    }
}
