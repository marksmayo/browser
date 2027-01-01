//! Compact Font Format fonts (Adobe Technical Note 5176) and the Type 2 charstrings their glyphs
//! are written in (Technical Note 5177). PDFs embed them bare (`/FontFile3` of subtype `Type1C`
//! or `CIDFontType0C`) or inside an OpenType file.

use super::font::Seg;
use super::names::{CFF_EXPERT, CFF_EXPERT_SUBSET, CFF_STRINGS, STANDARD};
use crate::map::HashMap;

/// A list of things of any length, as CFF keeps them: where its offsets are, and how wide.
#[derive(Clone, Copy, Default)]
struct Index {
    count: usize,
    off_size: usize,
    /// Where the offsets start, and where the list ends.
    at: usize,
    end: usize,
}

impl Index {
    fn read(d: &[u8], at: usize) -> Option<Index> {
        let count = u16::from_be_bytes([*d.get(at)?, *d.get(at + 1)?]) as usize;
        if count == 0 {
            return Some(Index { count: 0, off_size: 1, at: at + 2, end: at + 2 });
        }
        let off_size = *d.get(at + 2)? as usize;
        if !(1..=4).contains(&off_size) {
            return None;
        }
        let mut ix = Index { count, off_size, at: at + 3, end: 0 };
        ix.end = ix.base().checked_add(ix.offset(d, count)?)?;
        (ix.end <= d.len()).then_some(ix)
    }

    /// One before the first byte of the data: offsets count from one.
    fn base(&self) -> usize {
        self.at + (self.count + 1) * self.off_size - 1
    }

    fn offset(&self, d: &[u8], i: usize) -> Option<usize> {
        let p = self.at + i * self.off_size;
        Some(d.get(p..p + self.off_size)?.iter().fold(0usize, |v, &b| v << 8 | b as usize))
    }

    fn get<'a>(&self, d: &'a [u8], i: usize) -> Option<&'a [u8]> {
        if i >= self.count {
            return None;
        }
        let (a, b) = (self.base() + self.offset(d, i)?, self.base() + self.offset(d, i + 1)?);
        d.get(a..b)
    }
}

/// What a dictionary says: each operator (two-byte ones have 12 above) with its numbers.
fn dict(d: &[u8]) -> Vec<(u16, Vec<f64>)> {
    let mut out = Vec::new();
    let mut nums = Vec::new();
    let mut i = 0;
    while i < d.len() {
        let b = d[i];
        i += 1;
        match b {
            0..=21 => {
                let op = if b == 12 {
                    i += 1;
                    0x0C00 | d.get(i - 1).copied().unwrap_or(0) as u16
                } else {
                    b as u16
                };
                out.push((op, std::mem::take(&mut nums)));
            }
            28 => {
                nums.push(i16::from_be_bytes([d.get(i).copied().unwrap_or(0), d.get(i + 1).copied().unwrap_or(0)]) as f64);
                i += 2;
            }
            29 => {
                nums.push(i32::from_be_bytes(std::array::from_fn(|k| d.get(i + k).copied().unwrap_or(0))) as f64);
                i += 4;
            }
            30 => {
                // A real number, a digit or a sign to each half byte.
                let mut s = String::new();
                'real: while i < d.len() {
                    let byte = d[i];
                    i += 1;
                    for nib in [byte >> 4, byte & 15] {
                        match nib {
                            0..=9 => s.push((b'0' + nib) as char),
                            10 => s.push('.'),
                            11 => s.push('E'),
                            12 => s.push_str("E-"),
                            14 => s.push('-'),
                            15 => break 'real,
                            _ => {}
                        }
                    }
                }
                nums.push(s.parse().unwrap_or(0.0));
            }
            32..=246 => nums.push(b as f64 - 139.0),
            247..=250 => {
                nums.push((b as f64 - 247.0) * 256.0 + d.get(i).copied().unwrap_or(0) as f64 + 108.0);
                i += 1;
            }
            251..=254 => {
                nums.push(-(b as f64 - 251.0) * 256.0 - d.get(i).copied().unwrap_or(0) as f64 - 108.0);
                i += 1;
            }
            _ => {}
        }
        if nums.len() > 64 {
            nums.clear();
        }
    }
    out
}

#[derive(Clone, Copy, Default)]
struct Private {
    subrs: Option<Index>,
    default_width: f32,
    nominal_width: f32,
}

pub struct Cff {
    data: Vec<u8>,
    chars: Index,
    global: Index,
    strings: Index,
    /// One for a plain font; one for each font dictionary of a CID-keyed one.
    privates: Vec<Private>,
    /// Which of them each glyph belongs to.
    select: Vec<u8>,
    /// The name (as a string number) or, in a CID-keyed font, the CID of each glyph.
    charset: Vec<u16>,
    pub cid_keyed: bool,
    pub matrix: [f32; 6],
    /// The glyph of each code in the font's own encoding.
    pub encoding: Box<[u16; 256]>,
    by_name: HashMap<String, u32>,
    by_cid: HashMap<u16, u32>,
}

fn find<'a>(d: &'a [(u16, Vec<f64>)], op: u16) -> Option<&'a [f64]> {
    d.iter().find(|e| e.0 == op).map(|e| &e.1[..])
}

impl Cff {
    pub fn parse(data: Vec<u8>) -> Option<Cff> {
        let d = &data[..];
        let header = *d.get(2)? as usize;
        let names = Index::read(d, header)?;
        let tops = Index::read(d, names.end)?;
        let strings = Index::read(d, tops.end)?;
        let global = Index::read(d, strings.end)?;
        let top = dict(tops.get(d, 0)?);
        let num = |op: u16| find(&top, op).and_then(|v| v.first()).map(|&v| v.max(0.0) as usize);
        let chars = Index::read(d, num(17)?)?;
        let n = chars.count;
        let private = |dd: &[(u16, Vec<f64>)]| -> Private {
            let Some(&[size, at]) = find(dd, 18) else { return Private::default() };
            let (size, at) = (size.max(0.0) as usize, at.max(0.0) as usize);
            let Some(bytes) = d.get(at..at.saturating_add(size)) else { return Private::default() };
            let p = dict(bytes);
            let one = |op: u16| find(&p, op).and_then(|v| v.first()).copied();
            Private { subrs: one(19).and_then(|o| Index::read(d, at + o.max(0.0) as usize)), default_width: one(20).unwrap_or(0.0) as f32, nominal_width: one(21).unwrap_or(0.0) as f32 }
        };
        let cid_keyed = find(&top, 0x0C1E).is_some();
        let (mut privates, mut select) = (Vec::new(), Vec::new());
        let square = |dd: &[(u16, Vec<f64>)]| find(dd, 0x0C07).and_then(|m| <[f64; 6]>::try_from(m).ok());
        let mut part_matrix = None;
        if cid_keyed {
            let fonts = Index::read(d, num(0x0C24)?)?;
            for i in 0..fonts.count.min(256) {
                let part = dict(fonts.get(d, i)?);
                privates.push(private(&part));
                part_matrix = part_matrix.or(square(&part));
            }
            // Which font dictionary each glyph is of: one by one, or in runs.
            let at = num(0x0C25)?;
            select = vec![0u8; n];
            match *d.get(at)? {
                0 => select.iter_mut().enumerate().for_each(|(g, s)| *s = d.get(at + 1 + g).copied().unwrap_or(0)),
                3 => {
                    let ranges = u16::from_be_bytes([*d.get(at + 1)?, *d.get(at + 2)?]) as usize;
                    let first = |r: usize| d.get(at + 3 + r * 3..at + 5 + r * 3).map_or(n, |b| u16::from_be_bytes([b[0], b[1]]) as usize);
                    for r in 0..ranges {
                        let fd = d.get(at + 5 + r * 3).copied().unwrap_or(0);
                        let (a, b) = (first(r).min(n), first(r + 1).min(n));
                        if a < b {
                            select[a..b].fill(fd);
                        }
                    }
                }
                _ => {}
            }
        }
        if privates.is_empty() {
            privates.push(private(&top));
        }
        // The character set: what each glyph after the first is called.
        let mut charset: Vec<u16> = vec![0];
        match num(15).unwrap_or(0) {
            0 => charset.extend(1..n.min(229) as u16),
            1 => charset.extend(CFF_EXPERT.iter().skip(1).take(n.saturating_sub(1))),
            2 => charset.extend(CFF_EXPERT_SUBSET.iter().skip(1).take(n.saturating_sub(1))),
            at => {
                let be = |o: usize| d.get(o..o + 2).map(|b| u16::from_be_bytes([b[0], b[1]]));
                let mut p = at + 1;
                match d.get(at).copied() {
                    Some(0) => {
                        while charset.len() < n {
                            let Some(sid) = be(p) else { break };
                            charset.push(sid);
                            p += 2;
                        }
                    }
                    Some(format @ (1 | 2)) => {
                        while charset.len() < n {
                            let Some(first) = be(p) else { break };
                            let left = if format == 1 { d.get(p + 2).map(|&b| b as usize) } else { be(p + 2).map(|v| v as usize) };
                            let Some(left) = left else { break };
                            p += if format == 1 { 3 } else { 4 };
                            for k in 0..=left {
                                if charset.len() >= n {
                                    break;
                                }
                                charset.push(first.wrapping_add(k as u16));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        charset.resize(n.max(1), 0);
        // The size may be said for the whole font, for its parts (taken to be alike), or for both, one within the other.
        let matrix = match (square(&top), part_matrix) {
            (Some(a), Some(b)) => [b[0] * a[0] + b[1] * a[2], b[0] * a[1] + b[1] * a[3], b[2] * a[0] + b[3] * a[2], b[2] * a[1] + b[3] * a[3], b[4] * a[0] + b[5] * a[2] + a[4], b[4] * a[1] + b[5] * a[3] + a[5]],
            (Some(m), None) | (None, Some(m)) => m,
            (None, None) => [0.001, 0.0, 0.0, 0.001, 0.0, 0.0],
        }
        .map(|v| v as f32);
        let mut f = Cff { data, chars, global, strings, privates, select, charset, cid_keyed, matrix, encoding: Box::new([0; 256]), by_name: HashMap::default(), by_cid: HashMap::default() };
        if cid_keyed {
            f.by_cid = f.charset.iter().enumerate().map(|(g, &c)| (c, g as u32)).collect();
        } else {
            for g in (0..f.charset.len()).rev() {
                let name = f.name(g as u32).to_string();
                f.by_name.insert(name, g as u32);
            }
            f.read_encoding(num(16).unwrap_or(0));
        }
        Some(f)
    }

    /// The encoding the font brings: the standard one, or a list of its own.
    fn read_encoding(&mut self, at: usize) {
        if at == 0 {
            for (code, name) in STANDARD.iter().enumerate().filter(|e| !e.1.is_empty()) {
                self.encoding[code] = self.by_name.get(*name).copied().unwrap_or(0) as u16;
            }
            return;
        }
        let d = &self.data[..];
        let Some(&format) = d.get(at) else { return };
        let mut p = at + 2;
        let count = d.get(at + 1).copied().unwrap_or(0) as usize;
        match format & 0x7F {
            0 => {
                for g in 1..=count {
                    if let Some(&code) = d.get(p) {
                        self.encoding[code as usize] = g as u16;
                    }
                    p += 1;
                }
            }
            1 => {
                let mut g = 1u16;
                for _ in 0..count {
                    let (Some(&first), Some(&left)) = (d.get(p), d.get(p + 1)) else { break };
                    p += 2;
                    for k in 0..=left as usize {
                        if first as usize + k < 256 {
                            self.encoding[first as usize + k] = g;
                        }
                        g = g.wrapping_add(1);
                    }
                }
            }
            _ => return,
        }
        // Codes for glyphs that already have one, each named by its string number.
        if format & 0x80 != 0 {
            let more = d.get(p).copied().unwrap_or(0) as usize;
            for k in 0..more {
                let Some(e) = d.get(p + 1 + k * 3..p + 4 + k * 3) else { break };
                let sid = u16::from_be_bytes([e[1], e[2]]);
                if let Some(g) = self.charset.iter().position(|&s| s == sid) {
                    self.encoding[e[0] as usize] = g as u16;
                }
            }
        }
    }

    pub fn glyphs(&self) -> usize {
        self.chars.count
    }

    fn string(&self, sid: u16) -> &str {
        match CFF_STRINGS.get(sid as usize) {
            Some(s) => s,
            None => self.strings.get(&self.data, sid as usize - CFF_STRINGS.len()).and_then(|b| std::str::from_utf8(b).ok()).unwrap_or(""),
        }
    }

    /// What a glyph is called; nothing in a CID-keyed font.
    pub fn name(&self, gid: u32) -> &str {
        if self.cid_keyed {
            return "";
        }
        self.charset.get(gid as usize).map_or("", |&sid| self.string(sid))
    }

    pub fn by_name(&self, name: &str) -> Option<u32> {
        self.by_name.get(name).copied()
    }

    /// The glyph of a CID; in a font that is not keyed by them, the glyph of that number.
    pub fn by_cid(&self, cid: u32) -> u32 {
        if !self.cid_keyed {
            return cid;
        }
        u16::try_from(cid).ok().and_then(|c| self.by_cid.get(&c)).copied().unwrap_or(0)
    }

    /// A glyph's outline, in the units of its charstring, and its width.
    pub fn outline(&self, gid: u32, out: &mut Vec<Seg>) -> Option<f32> {
        let code = self.chars.get(&self.data, gid as usize)?;
        let fd = (self.select.get(gid as usize).copied().unwrap_or(0) as usize).min(self.privates.len() - 1);
        let mut run = Run { cff: self, private: self.privates[fd], stack: Vec::with_capacity(48), at: (0.0, 0.0), out, open: false, stems: 0, width: None, started: false, steps: 0, done: false, shift: (0.0, 0.0), store: [0.0; 32] };
        run.exec(code, 0);
        run.close();
        Some(run.width.map_or(run.private.default_width, |w| w + run.private.nominal_width))
    }
}

struct Run<'a> {
    cff: &'a Cff,
    private: Private,
    stack: Vec<f32>,
    at: (f32, f32),
    out: &'a mut Vec<Seg>,
    open: bool,
    stems: usize,
    width: Option<f32>,
    /// The first operator that could carry the width has been seen.
    started: bool,
    steps: usize,
    done: bool,
    /// Where an accent's own outline is moved to.
    shift: (f32, f32),
    store: [f32; 32],
}

fn bias(count: usize) -> i32 {
    match count {
        0..=1239 => 107,
        1240..=33899 => 1131,
        _ => 32768,
    }
}

impl Run<'_> {
    fn close(&mut self) {
        if self.open {
            self.out.push(Seg::Close);
            self.open = false;
        }
    }

    fn pt(&self, p: (f32, f32)) -> (f32, f32) {
        (p.0 + self.shift.0, p.1 + self.shift.1)
    }

    fn move_by(&mut self, dx: f32, dy: f32) {
        self.close();
        self.at = (self.at.0 + dx, self.at.1 + dy);
        self.out.push(Seg::Move(self.pt(self.at)));
        self.open = true;
    }

    fn line_by(&mut self, dx: f32, dy: f32) {
        self.at = (self.at.0 + dx, self.at.1 + dy);
        self.out.push(Seg::Line(self.pt(self.at)));
    }

    fn curve_by(&mut self, d: [f32; 6]) {
        let c1 = (self.at.0 + d[0], self.at.1 + d[1]);
        let c2 = (c1.0 + d[2], c1.1 + d[3]);
        self.at = (c2.0 + d[4], c2.1 + d[5]);
        self.out.push(Seg::Cubic(self.pt(c1), self.pt(c2), self.pt(self.at)));
    }

    /// The width, if this first operator has one number more than it needs.
    fn take_width(&mut self, extra: bool) {
        if !self.started {
            self.started = true;
            if extra && !self.stack.is_empty() {
                self.width = Some(self.stack.remove(0));
            }
        }
    }

    fn exec(&mut self, code: &[u8], depth: usize) {
        let mut i = 0;
        while i < code.len() && !self.done {
            self.steps += 1;
            if self.steps > 200_000 || self.out.len() > 100_000 {
                self.done = true;
                return;
            }
            let b = code[i];
            i += 1;
            match b {
                28 => {
                    self.stack.push(i16::from_be_bytes([code.get(i).copied().unwrap_or(0), code.get(i + 1).copied().unwrap_or(0)]) as f32);
                    i += 2;
                }
                32..=246 => self.stack.push(b as f32 - 139.0),
                247..=250 => {
                    self.stack.push((b as f32 - 247.0) * 256.0 + code.get(i).copied().unwrap_or(0) as f32 + 108.0);
                    i += 1;
                }
                251..=254 => {
                    self.stack.push(-(b as f32 - 251.0) * 256.0 - code.get(i).copied().unwrap_or(0) as f32 - 108.0);
                    i += 1;
                }
                255 => {
                    self.stack.push(i32::from_be_bytes(std::array::from_fn(|k| code.get(i + k).copied().unwrap_or(0))) as f32 / 65536.0);
                    i += 4;
                }
                // Hints: only how many there are matters, for the masks that follow.
                1 | 3 | 18 | 23 => {
                    self.take_width(self.stack.len() % 2 == 1);
                    self.stems += self.stack.len() / 2;
                    self.stack.clear();
                }
                19 | 20 => {
                    self.take_width(self.stack.len() % 2 == 1);
                    self.stems += self.stack.len() / 2;
                    self.stack.clear();
                    i += self.stems.div_ceil(8);
                }
                21 => {
                    self.take_width(self.stack.len() > 2);
                    let n = self.stack.len();
                    if n >= 2 {
                        self.move_by(self.stack[n - 2], self.stack[n - 1]);
                    }
                    self.stack.clear();
                }
                22 | 4 => {
                    self.take_width(self.stack.len() > 1);
                    let v = self.stack.last().copied().unwrap_or(0.0);
                    if b == 22 { self.move_by(v, 0.0) } else { self.move_by(0.0, v) }
                    self.stack.clear();
                }
                5 => {
                    let s = std::mem::take(&mut self.stack);
                    s.chunks_exact(2).for_each(|p| self.line_by(p[0], p[1]));
                }
                6 | 7 => {
                    let s = std::mem::take(&mut self.stack);
                    for (k, &v) in s.iter().enumerate() {
                        if (k % 2 == 0) == (b == 6) { self.line_by(v, 0.0) } else { self.line_by(0.0, v) }
                    }
                }
                8 => {
                    let s = std::mem::take(&mut self.stack);
                    s.chunks_exact(6).for_each(|c| self.curve_by([c[0], c[1], c[2], c[3], c[4], c[5]]));
                }
                24 => {
                    let s = std::mem::take(&mut self.stack);
                    let curves = s.len().saturating_sub(2) / 6;
                    s[..curves * 6].chunks_exact(6).for_each(|c| self.curve_by([c[0], c[1], c[2], c[3], c[4], c[5]]));
                    if let [x, y] = s[curves * 6..] {
                        self.line_by(x, y);
                    }
                }
                25 => {
                    let s = std::mem::take(&mut self.stack);
                    let lines = s.len().saturating_sub(6) / 2;
                    s[..lines * 2].chunks_exact(2).for_each(|p| self.line_by(p[0], p[1]));
                    if let [a, b, c, d, e, f] = s[lines * 2..] {
                        self.curve_by([a, b, c, d, e, f]);
                    }
                }
                26 | 27 => {
                    // Curves that begin and end going straight up (26) or straight along (27).
                    let s = std::mem::take(&mut self.stack);
                    let (mut k, mut side) = (0, 0.0);
                    if s.len() % 4 == 1 {
                        side = s[0];
                        k = 1;
                    }
                    while k + 4 <= s.len() {
                        if b == 26 {
                            self.curve_by([side, s[k], s[k + 1], s[k + 2], 0.0, s[k + 3]]);
                        } else {
                            self.curve_by([s[k], side, s[k + 1], s[k + 2], s[k + 3], 0.0]);
                        }
                        side = 0.0;
                        k += 4;
                    }
                }
                30 | 31 => {
                    // Curves that start along and end up, then start up and end along, turn about.
                    let s = std::mem::take(&mut self.stack);
                    let (mut k, mut along) = (0, b == 31);
                    while k + 4 <= s.len() {
                        let last = if s.len() - k == 5 { s[k + 4] } else { 0.0 };
                        if along {
                            self.curve_by([s[k], 0.0, s[k + 1], s[k + 2], last, s[k + 3]]);
                        } else {
                            self.curve_by([0.0, s[k], s[k + 1], s[k + 2], s[k + 3], last]);
                        }
                        along = !along;
                        k += 4;
                    }
                }
                10 | 29 => {
                    let Some(n) = self.stack.pop() else { continue };
                    let list = if b == 10 { self.private.subrs } else { Some(self.cff.global) };
                    let Some(list) = list else { continue };
                    let sub = usize::try_from(n as i32 + bias(list.count)).ok().and_then(|k| list.get(&self.cff.data, k));
                    if let (Some(sub), true) = (sub, depth < 10) {
                        self.exec(sub, depth + 1);
                    }
                }
                11 => return,
                14 => {
                    self.take_width(self.stack.len() == 1 || self.stack.len() == 5);
                    // Four numbers left: a letter and its accent, each a glyph of its own (as
                    // `seac` in Type 1), named by their codes in the standard encoding.
                    if self.stack.len() >= 4 && depth < 10 {
                        let n = self.stack.len();
                        let (adx, ady, base, accent) = (self.stack[n - 4], self.stack[n - 3], self.stack[n - 2] as usize, self.stack[n - 1] as usize);
                        self.stack.clear();
                        self.close();
                        let glyph = |code: usize| STANDARD.get(code).and_then(|name| self.cff.by_name(name)).and_then(|g| self.cff.chars.get(&self.cff.data, g as usize));
                        let (base, accent) = (glyph(base), glyph(accent));
                        let width = self.width;
                        for (part, shift) in [(base, (0.0, 0.0)), (accent, (adx, ady))] {
                            let Some(part) = part else { continue };
                            (self.at, self.shift, self.stems, self.started, self.done) = ((0.0, 0.0), shift, 0, true, false);
                            self.exec(part, depth + 1);
                            self.close();
                        }
                        self.width = width;
                    }
                    self.close();
                    self.done = true;
                }
                12 => {
                    let op = code.get(i).copied().unwrap_or(0);
                    i += 1;
                    self.escape(op);
                }
                _ => self.stack.clear(),
            }
            if self.stack.len() > 96 {
                self.stack.clear();
            }
        }
    }

    fn escape(&mut self, op: u8) {
        let s = std::mem::take(&mut self.stack);
        let (x0, y0) = self.at;
        let mut keep: Vec<f32> = Vec::new();
        match op {
            // The four kinds of flex: two curves that are nearly a straight line.
            35 if s.len() >= 12 => {
                self.curve_by([s[0], s[1], s[2], s[3], s[4], s[5]]);
                self.curve_by([s[6], s[7], s[8], s[9], s[10], s[11]]);
            }
            34 if s.len() >= 7 => {
                self.curve_by([s[0], 0.0, s[1], s[2], s[3], 0.0]);
                self.curve_by([s[4], 0.0, s[5], y0 - self.at.1, s[6], 0.0]);
            }
            36 if s.len() >= 9 => {
                self.curve_by([s[0], s[1], s[2], s[3], s[4], 0.0]);
                self.curve_by([s[5], 0.0, s[6], s[7], s[8], 0.0]);
                let back = y0 - self.at.1;
                self.nudge(0.0, back);
            }
            37 if s.len() >= 11 => {
                let (dx, dy) = (s[0] + s[2] + s[4] + s[6] + s[8], s[1] + s[3] + s[5] + s[7] + s[9]);
                self.curve_by([s[0], s[1], s[2], s[3], s[4], s[5]]);
                if dx.abs() > dy.abs() {
                    self.curve_by([s[6], s[7], s[8], s[9], s[10], 0.0]);
                    let back = y0 - self.at.1;
                    self.nudge(0.0, back);
                } else {
                    self.curve_by([s[6], s[7], s[8], s[9], 0.0, s[10]]);
                    let back = x0 - self.at.0;
                    self.nudge(back, 0.0);
                }
            }
            // Sums, for the few fonts that do them.
            _ => {
                keep = s;
                let n = keep.len();
                let two = |f: fn(f32, f32) -> f32, k: &mut Vec<f32>| {
                    if let (Some(b), Some(a)) = (k.pop(), k.pop()) {
                        k.push(f(a, b));
                    }
                };
                match op {
                    9 if n >= 1 => keep[n - 1] = keep[n - 1].abs(),
                    14 if n >= 1 => keep[n - 1] = -keep[n - 1],
                    26 if n >= 1 => keep[n - 1] = keep[n - 1].max(0.0).sqrt(),
                    5 if n >= 1 => keep[n - 1] = (keep[n - 1] == 0.0) as u8 as f32,
                    10 => two(|a, b| a + b, &mut keep),
                    11 => two(|a, b| a - b, &mut keep),
                    12 => two(|a, b| if b == 0.0 { 0.0 } else { a / b }, &mut keep),
                    24 => two(|a, b| a * b, &mut keep),
                    3 => two(|a, b| (a != 0.0 && b != 0.0) as u8 as f32, &mut keep),
                    4 => two(|a, b| (a != 0.0 || b != 0.0) as u8 as f32, &mut keep),
                    15 => two(|a, b| (a == b) as u8 as f32, &mut keep),
                    18 => {
                        keep.pop();
                    }
                    23 => keep.push(0.5),
                    27 if n >= 1 => keep.push(keep[n - 1]),
                    28 if n >= 2 => keep.swap(n - 1, n - 2),
                    29 if n >= 1 => {
                        let k = keep.pop().unwrap_or(0.0).max(0.0) as usize;
                        let v = keep.len().checked_sub(k + 1).map_or(0.0, |j| keep[j]);
                        keep.push(v);
                    }
                    30 if n >= 2 => {
                        let (j, k) = (keep.pop().unwrap_or(0.0) as i64, keep.pop().unwrap_or(0.0).max(0.0) as usize);
                        if k > 0 && k <= keep.len() {
                            let from = keep.len() - k;
                            keep[from..].rotate_right(j.rem_euclid(k as i64) as usize);
                        }
                    }
                    20 if n >= 2 => {
                        let (at, v) = (keep.pop().unwrap_or(0.0), keep.pop().unwrap_or(0.0));
                        if let Some(slot) = self.store.get_mut(at.max(0.0) as usize) {
                            *slot = v;
                        }
                    }
                    21 if n >= 1 => {
                        let at = keep.pop().unwrap_or(0.0);
                        keep.push(self.store.get(at.max(0.0) as usize).copied().unwrap_or(0.0));
                    }
                    22 if n >= 4 => {
                        let (v2, v1, s2, s1) = (keep[n - 1], keep[n - 2], keep[n - 3], keep[n - 4]);
                        keep.truncate(n - 4);
                        keep.push(if v1 <= v2 { s1 } else { s2 });
                    }
                    _ => keep.clear(),
                }
            }
        }
        self.stack = keep;
    }

    /// Put the end of the last curve where a flex says it ends: back on the line it left.
    fn nudge(&mut self, dx: f32, dy: f32) {
        self.at = (self.at.0 + dx, self.at.1 + dy);
        let at = self.pt(self.at);
        if let Some(Seg::Cubic(_, _, p)) = self.out.last_mut() {
            *p = at;
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A number as a charstring or a dictionary writes it.
    pub fn num(v: i32) -> Vec<u8> {
        match v {
            -107..=107 => vec![(v + 139) as u8],
            108..=1131 => vec![((v - 108) / 256 + 247) as u8, ((v - 108) % 256) as u8],
            -1131..=-108 => vec![((-v - 108) / 256 + 251) as u8, ((-v - 108) % 256) as u8],
            _ => [vec![28], (v as i16).to_be_bytes().to_vec()].concat(),
        }
    }

    pub fn index(items: &[Vec<u8>]) -> Vec<u8> {
        if items.is_empty() {
            return vec![0, 0];
        }
        let mut out = (items.len() as u16).to_be_bytes().to_vec();
        out.push(2);
        let mut at = 1u16;
        out.extend(at.to_be_bytes());
        for i in items {
            at += i.len() as u16;
            out.extend(at.to_be_bytes());
        }
        items.iter().for_each(|i| out.extend(i));
        out
    }

    /// Numbers and an operator, as a charstring has them.
    pub fn op(nums: &[i32], op: &[u8]) -> Vec<u8> {
        let mut out: Vec<u8> = nums.iter().flat_map(|&n| num(n)).collect();
        out.extend(op);
        out
    }

    /// A font of the glyphs given (after `.notdef`), named by string numbers, with one local
    /// subroutine. Offsets in its top dictionary are written at a fixed width so that they can be
    /// known before the things they point at are laid down.
    pub fn font(glyphs: &[(u16, Vec<u8>)], subr: Vec<u8>, extra_names: &[&str]) -> Vec<u8> {
        let fixed = |v: usize| [vec![29], (v as u32).to_be_bytes().to_vec()].concat();
        let header = vec![1u8, 0, 4, 2];
        let names = index(&[b"Tiny".to_vec()]);
        let strings = index(&extra_names.iter().map(|n| n.as_bytes().to_vec()).collect::<Vec<_>>());
        let global = index(&[]);
        let mut chars = vec![op(&[], &[14])];
        chars.extend(glyphs.iter().map(|g| g.1.clone()));
        let chars = index(&chars);
        let charset = [vec![0u8], glyphs.iter().flat_map(|g| g.0.to_be_bytes()).collect()].concat();
        // The private dictionary: default width 500, nominal width 600, subroutines right after it.
        let private_len = op(&[500], &[20]).len() + op(&[600], &[21]).len() + 2;
        let private = [op(&[500], &[20]), op(&[600], &[21]), op(&[private_len as i32], &[19])].concat();
        assert_eq!(private.len(), private_len);
        let subrs = index(&[subr]);
        let top_len = 4 * 5 + 3;
        let top_index_len = 2 + 1 + 4 + top_len;
        let after = header.len() + names.len() + top_index_len + strings.len() + global.len();
        let (charset_at, chars_at) = (after, after + charset.len());
        let private_at = chars_at + chars.len();
        let top = [fixed(charset_at), vec![15], fixed(chars_at), vec![17], fixed(private.len()), fixed(private_at), vec![18]].concat();
        assert_eq!(top.len(), top_len);
        [header, names, index(&[top]), strings, global, charset, chars, private, subrs].concat()
    }

    #[test]
    fn charstrings_draw_their_outlines() {
        // Technical Note 5177, 4: every way of drawing a line or a curve; the width that may come first.
        let square = [op(&[-100, 100, 0], &[21]), op(&[400], &[6]), op(&[0, 300], &[5]), op(&[-400], &[6]), op(&[], &[14])].concat();
        // hvcurveto, vhcurveto, rrcurveto, a subroutine (number -107 is the first), then hhcurveto and vvcurveto.
        let curves = [op(&[50], &[22]), op(&[10, 20, 30, 40], &[31]), op(&[10, 20, 30, 40], &[30]), op(&[1, 2, 3, 4, 5, 6], &[8]), op(&[-107], &[10]), op(&[5, 10, 20, 30], &[27]), op(&[5, 10, 20, 30], &[26]), op(&[], &[14])].concat();
        let sub = [op(&[7, 7], &[5]), vec![11]].concat();
        let flex = [op(&[0, 0], &[21]), op(&[10, 20, 30, 40, 50, 60, 70], &[12, 34]), op(&[], &[14])].concat();
        let f = Cff::parse(font(&[(34, square), (391, curves), (35, flex)], sub, &["odd"])).unwrap();
        assert_eq!((f.glyphs(), f.name(1), f.name(2), f.by_name("B"), f.by_name("odd"), f.cid_keyed), (4, "A", "odd", Some(3), Some(2), false));
        assert_eq!(f.encoding[65], 1, "the standard encoding has A at 65");
        let mut out = Vec::new();
        assert_eq!(f.outline(1, &mut out), Some(500.0), "600 and the -100 written before the first move");
        assert_eq!(out, [Seg::Move((100.0, 0.0)), Seg::Line((500.0, 0.0)), Seg::Line((500.0, 300.0)), Seg::Line((100.0, 300.0)), Seg::Close]);
        out.clear();
        assert_eq!(f.outline(2, &mut out), Some(500.0), "no width written: the default");
        use Seg::*;
        assert_eq!(
            out,
            [
                Move((50.0, 0.0)),
                Cubic((60.0, 0.0), (80.0, 30.0), (80.0, 70.0)),
                Cubic((80.0, 80.0), (100.0, 110.0), (140.0, 110.0)),
                Cubic((141.0, 112.0), (144.0, 116.0), (149.0, 122.0)),
                Line((156.0, 129.0)),
                Cubic((161.0, 129.0), (171.0, 149.0), (201.0, 149.0)),
                Cubic((201.0, 154.0), (211.0, 174.0), (211.0, 204.0)),
                Close
            ]
        );
        out.clear();
        f.outline(3, &mut out);
        assert_eq!(out, [Move((0.0, 0.0)), Cubic((10.0, 0.0), (30.0, 30.0), (70.0, 30.0)), Cubic((120.0, 30.0), (180.0, 0.0), (250.0, 0.0)), Close]);
    }

    /// A font put together from its parts, where the top dictionary has the place of each part
    /// after the operators given; `head` is written before those.
    fn assembled(head: Vec<u8>, parts: &[(&[u8], Vec<u8>)]) -> Vec<u8> {
        let front = [vec![1u8, 0, 4, 2], index(&[b"Parts".to_vec()])].concat();
        let (strings, global) = (index(&[b"odd".to_vec()]), index(&[[op(&[3, 4], &[5]), vec![11]].concat()]));
        let top_len = head.len() + parts.iter().map(|p| 5 + p.0.len()).sum::<usize>();
        let mut at = front.len() + 2 + 1 + 4 + top_len + strings.len() + global.len();
        let mut top = head;
        for (what, part) in parts {
            top.push(29);
            top.extend((at as u32).to_be_bytes());
            top.extend(*what);
            at += part.len();
        }
        let body: Vec<u8> = parts.iter().flat_map(|p| p.1.clone()).collect();
        [front, index(&[top]), strings, global, body].concat()
    }

    /// A glyph that moves to the origin and then does as it is told.
    fn glyph(steps: &[Vec<u8>]) -> Vec<u8> {
        [op(&[0, 0], &[21]), steps.concat(), vec![14]].concat()
    }

    fn drawn(f: &Cff, g: u32) -> Vec<Seg> {
        let mut out = Vec::new();
        f.outline(g, &mut out);
        out
    }

    #[test]
    fn a_font_of_many_parts_finds_each_glyphs_own() {
        // 0.5 and 0.002 as reals: a digit to half a byte, 10 for the point, 15 at the end; and with an exponent.
        let (half, small, tenth) = (vec![30, 0x0A, 0x5F], vec![30, 0x2C, 0x3F], vec![30, 0xE1, 0xC1, 0xFF]);
        let matrix = |k: &Vec<u8>| [k.clone(), num(0), num(0), k.clone(), num(0), num(0), vec![12, 7]].concat();
        let chars = index(&[vec![14], glyph(&[op(&[10], &[6])]), glyph(&[op(&[20], &[6])]), glyph(&[op(&[-107], &[29])])]);
        for (select, wide) in [(vec![0, 0, 0, 1, 1], [0, 0, 1, 1]), (vec![3, 0, 2, 0, 0, 0, 0, 2, 1, 0, 4], [0, 0, 1, 1]), (vec![9], [0; 4])] {
            // Two parts, whose glyphs are 300 and 700 wide where they do not say; their private dictionaries come first.
            let (one, two) = (op(&[300], &[20]), op(&[700], &[20]));
            let head = [op(&[1, 1, 0], &[12, 30]), matrix(&half)].concat();
            let build = |at: i32| {
                let part = |size: &Vec<u8>, at: i32| [matrix(&small), num(size.len() as i32), vec![28], (at as i16).to_be_bytes().to_vec(), vec![18]].concat();
                // The characters of the glyphs: 500 and the one after, then 9, as ranges of two kinds.
                let sets = [vec![2u8, 1, 244, 0, 1, 0, 9, 0, 9], vec![1u8, 1, 244, 1, 0, 9, 9]];
                let set = sets[(select[0] == 3) as usize].clone();
                assembled(head.clone(), &[(&[12, 99], [one.clone(), two.clone()].concat()), (&[15], set), (&[17], chars.clone()), (&[12, 36], index(&[part(&one, at), part(&two, at + one.len() as i32)])), (&[12, 37], select.clone())])
            };
            // (Where they come to lie does not hang on the number written for it.)
            let whole = build(1000);
            let at = whole.windows(one.len() + two.len()).position(|w| w == [one.clone(), two.clone()].concat()).unwrap();
            let f = Cff::parse(build(at as i32)).unwrap();
            assert!(f.cid_keyed && f.name(1).is_empty() && f.by_name("A").is_none());
            assert_eq!([500, 501, 9, 7, 1 << 20].map(|c| f.by_cid(c)), [1, 2, 3, 0, 0]);
            assert!((f.matrix[0] - 0.001).abs() < 1e-9 && f.matrix[1] == 0.0, "half of two thousandths: {:?}", f.matrix);
            assert_eq!([0, 1, 2, 3].map(|g| f.outline(g, &mut Vec::new()).unwrap()), wide.map(|w| [300.0, 700.0][w]));
            assert_eq!(drawn(&f, 3), [Seg::Move((0.0, 0.0)), Seg::Line((3.0, 4.0)), Seg::Close], "a subroutine of the whole font");
        }
        assert_eq!(dict(&[tenth, vec![1], op(&[-1000, 3000], &[2])].concat()), [(1, vec![-0.1]), (2, vec![-1000.0, 3000.0])]);
    }

    #[test]
    fn a_font_brings_its_own_encoding() {
        let chars = index(&[vec![14], vec![14], vec![14], vec![14]]);
        let set = vec![0u8, 0, 34, 0, 35, 0, 36];
        let codes = |encoding: Vec<u8>| {
            let f = Cff::parse(assembled(Vec::new(), &[(&[15], set.clone()), (&[17], chars.clone()), (&[16], encoding)])).unwrap();
            [10, 11, 12, 20, 200].map(|c| f.encoding[c])
        };
        assert_eq!(codes(vec![0, 3, 10, 12, 20]), [1, 0, 2, 3, 0]);
        assert_eq!(codes(vec![1, 2, 10, 1, 200, 0]), [1, 2, 0, 0, 3]);
        // And codes besides, by the name of the glyph: B, and one that is not there.
        assert_eq!(codes(vec![0x80, 1, 10, 2, 200, 0, 35, 12, 0, 99]), [1, 0, 0, 0, 2]);
        assert_eq!(codes(vec![7, 3, 10, 11, 12]), [0; 5]);
        // The sets that all readers know are only named.
        for (which, name) in [(1, "exclamsmall"), (2, "dollaroldstyle")] {
            let f = Cff::parse(assembled(op(&[which], &[15]), &[(&[17], chars.clone())])).unwrap();
            assert!(f.by_name(name).is_some(), "{which}: {:?}", [1, 2, 3].map(|g| f.name(g)));
        }
    }

    #[test]
    fn every_operator_of_a_charstring_does_its_work() {
        use Seg::*;
        // What numbers a sum leaves, seen as how far a line goes along and up.
        let sums: [(&[(&[i32], &[u8])], (f32, f32)); 18] = [
            (&[(&[-5], &[12, 9]), (&[7], &[12, 14])], (5.0, -7.0)),
            (&[(&[16], &[12, 26]), (&[0], &[12, 5])], (4.0, 1.0)),
            (&[(&[2, 3], &[12, 10]), (&[2, 3], &[12, 11])], (5.0, -1.0)),
            (&[(&[9, 2], &[12, 12]), (&[9, 2], &[12, 24])], (4.5, 18.0)),
            (&[(&[1, 2], &[12, 3]), (&[1, 0], &[12, 3])], (1.0, 0.0)),
            (&[(&[0, 2], &[12, 4]), (&[0, 0], &[12, 4])], (1.0, 0.0)),
            (&[(&[2, 2], &[12, 15]), (&[2, 1], &[12, 15])], (1.0, 0.0)),
            (&[(&[2, 3, 4], &[12, 18])], (2.0, 3.0)),
            (&[(&[2], &[12, 23])], (2.0, 0.5)),
            (&[(&[6], &[12, 27])], (6.0, 6.0)),
            (&[(&[6, 8], &[12, 28])], (8.0, 6.0)),
            (&[(&[6, 1], &[12, 29])], (6.0, 0.0)),
            (&[(&[6, 0], &[12, 29])], (6.0, 6.0)),
            (&[(&[1, 2, 3, 3, 1], &[12, 30]), (&[], &[12, 18])], (3.0, 1.0)),
            (&[(&[8, 3], &[12, 20]), (&[1, 3], &[12, 21])], (1.0, 8.0)),
            (&[(&[1, 99], &[12, 21])], (1.0, 0.0)),
            (&[(&[5, 6, 1, 2], &[12, 22]), (&[5, 6, 2, 1], &[12, 22])], (5.0, 6.0)),
            (&[(&[9, 0], &[12, 12]), (&[1000, -1000], &[12, 10])], (0.0, 0.0)),
        ];
        for (steps, (x, y)) in sums {
            let code = glyph(&[steps.iter().flat_map(|s| op(s.0, s.1)).collect(), vec![5]]);
            let f = Cff::parse(font(&[(34, code)], vec![11], &[])).unwrap();
            assert_eq!(drawn(&f, 1), [Move((0.0, 0.0)), Line((x, y)), Close], "{steps:?}");
        }
        // Hints and the masks made of them draw nothing: four stems are one byte of mask, whatever is in it.
        let hints = [op(&[-50, 1, 2], &[1]), op(&[1, 2], &[3]), op(&[1, 2], &[18]), op(&[1, 2], &[23]), op(&[], &[19, 21]), op(&[], &[20, 21]), op(&[5, 5], &[21]), op(&[1, 1], &[5]), vec![14]].concat();
        let mixed = glyph(&[op(&[1, 1, 1, 1, 1, 1, 2, 3], &[24]), op(&[2, 3, 1, 1, 1, 1, 1, 1], &[25])]);
        let bends = glyph(&[op(&[1, 0, 1, 1, 1, 0, 1, 0, 1, -1, 1, 0, 50], &[12, 35]), op(&[1, 1, 1, 1, 1, 1, 1, 1, 1], &[12, 36])]);
        let turns = glyph(&[op(&[9, 1, 9, 1, 9, 1, 9, 1, 9, 1, 9], &[12, 37]), op(&[1, 9, 1, 9, 1, 9, 1, 9, 1, 9, 9], &[12, 37])]);
        // A, with the accent at 193 of the standard encoding (grave) 10 along and 20 up.
        let (letter, grave) = (glyph(&[op(&[4], &[6])]), glyph(&[op(&[5], &[7])]));
        let both = op(&[10, 20, 65, 193], &[14]);
        let f = Cff::parse(font(&[(35, hints), (36, mixed), (37, bends), (38, turns), (34, letter), (124, grave), (39, both), (40, vec![12, 99, 255, 0, 1, 128, 0, 22, 14])], vec![11], &[])).unwrap();
        assert_eq!((f.outline(1, &mut Vec::new()), drawn(&f, 1)), (Some(550.0), vec![Move((5.0, 5.0)), Line((6.0, 6.0)), Close]));
        assert_eq!(drawn(&f, 2), [Move((0.0, 0.0)), Cubic((1.0, 1.0), (2.0, 2.0), (3.0, 3.0)), Line((5.0, 6.0)), Line((7.0, 9.0)), Cubic((8.0, 10.0), (9.0, 11.0), (10.0, 12.0)), Close]);
        assert_eq!(drawn(&f, 3), [Move((0.0, 0.0)), Cubic((1.0, 0.0), (2.0, 1.0), (3.0, 1.0)), Cubic((4.0, 1.0), (5.0, 0.0), (6.0, 0.0)), Cubic((7.0, 1.0), (8.0, 2.0), (9.0, 2.0)), Cubic((10.0, 2.0), (11.0, 3.0), (12.0, 0.0)), Close]);
        let ends = |g: u32| drawn(&f, g).iter().filter_map(|s| if let Cubic(_, _, p) = s { Some(*p) } else { None }).collect::<Vec<_>>();
        assert_eq!(ends(4), [(27.0, 3.0), (54.0, 0.0), (57.0, 27.0), (54.0, 54.0)], "the last comes back to the height, or the side, it began at");
        assert_eq!(drawn(&f, 7), [Move((0.0, 0.0)), Line((4.0, 0.0)), Close, Move((10.0, 20.0)), Line((10.0, 25.0)), Close]);
        assert_eq!(drawn(&f, 8), [Move((1.5, 0.0)), Close], "what is not known is passed over, and a number may have a fraction");
    }

    #[test]
    fn a_damaged_font_is_refused_or_draws_what_it_can() {
        let whole = font(&[(34, [op(&[0, 0], &[21]), op(&[400], &[6]), op(&[-107], &[10]), op(&[], &[14])].concat())], [op(&[-107], &[10]), vec![11]].concat(), &[]);
        // A subroutine that calls itself comes to an end.
        let f = Cff::parse(whole.clone()).unwrap();
        let mut out = Vec::new();
        f.outline(1, &mut out);
        assert!(out.len() <= 4);
        for cut in 0..whole.len() {
            if let Some(f) = Cff::parse(whole[..cut].to_vec()) {
                f.outline(1, &mut Vec::new());
            }
        }
        for i in 0..whole.len() {
            for v in [0xFFu8, 0, 0x80] {
                let mut bad = whole.clone();
                bad[i] = v;
                if let Some(f) = Cff::parse(bad) {
                    for g in 0..3 {
                        f.outline(g, &mut Vec::new());
                    }
                    f.name(1);
                }
            }
        }
    }
}
