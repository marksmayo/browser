//! Type 1 fonts (Adobe Type 1 Font Format, 1990): a PostScript program whose second part is
//! enciphered, holding each glyph as a small enciphered program of its own. The PostScript is
//! not run; the few things wanted are found by their names.

use super::font::Seg;
use super::names::STANDARD;
use crate::map::HashMap;

pub struct Type1 {
    pub matrix: [f32; 6],
    /// The glyph name of each code, if the font has an encoding of its own (else the standard one).
    pub encoding: Option<Vec<String>>,
    /// The names of its glyphs, as they come.
    pub order: Vec<String>,
    chars: HashMap<String, Vec<u8>>,
    subrs: Vec<Vec<u8>>,
}

/// Undo the cipher of chapter 7: each byte with a key that the bytes before it have turned.
fn decipher(data: &[u8], mut r: u16, skip: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    for &c in data {
        out.push(c ^ (r >> 8) as u8);
        r = (c as u16).wrapping_add(r).wrapping_mul(52845).wrapping_add(22719);
    }
    out.drain(..skip.min(out.len()));
    out
}

fn space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\r' | b'\n' | 0 | 12)
}

/// The next word at or after `at`: where it starts and ends. Brackets and braces are words of one.
fn word(d: &[u8], mut at: usize) -> Option<(usize, usize)> {
    while at < d.len() && space(d[at]) {
        at += 1;
    }
    if at >= d.len() {
        return None;
    }
    let start = at;
    if matches!(d[at], b'[' | b']' | b'{' | b'}') {
        return Some((start, at + 1));
    }
    at += 1;
    while at < d.len() && !space(d[at]) && !matches!(d[at], b'[' | b']' | b'{' | b'}' | b'/') {
        at += 1;
    }
    Some((start, at))
}

fn number(d: &[u8], w: (usize, usize)) -> Option<f32> {
    std::str::from_utf8(&d[w.0..w.1]).ok()?.parse().ok()
}

impl Type1 {
    pub fn parse(data: &[u8]) -> Option<Type1> {
        // As a file on a disk has it, in marked parts: take the marks away.
        let mut plain = Vec::new();
        let data = if data.first() == Some(&0x80) {
            let mut at = 0;
            while at + 6 <= data.len() && data[at] == 0x80 && data[at + 1] != 3 {
                let len = u32::from_le_bytes([data[at + 2], data[at + 3], data[at + 4], data[at + 5]]) as usize;
                plain.extend_from_slice(data.get(at + 6..(at + 6).saturating_add(len).min(data.len()))?);
                at = (at + 6).saturating_add(len);
            }
            &plain[..]
        } else {
            data
        };
        let eexec = super::file::find(data, b"eexec")?;
        let clear = &data[..eexec];
        let mut at = eexec + 5;
        // One line end or space after the word; then the cipher, as bytes or as hexadecimal.
        if data.get(at) == Some(&b'\r') && data.get(at + 1) == Some(&b'\n') {
            at += 2;
        } else if data.get(at).is_some_and(|&b| space(b)) {
            at += 1;
        }
        let body = data.get(at..)?;
        let hex = body.len() >= 4 && body[..4].iter().all(|b| b.is_ascii_hexdigit() || space(*b));
        let private = if hex {
            let digits: Vec<u8> = body.iter().filter_map(|&b| (b as char).to_digit(16).map(|d| d as u8)).collect();
            decipher(&digits.chunks_exact(2).map(|p| p[0] << 4 | p[1]).collect::<Vec<u8>>(), 55665, 4)
        } else {
            decipher(body, 55665, 4)
        };
        let p = &private[..];
        let after = |hay: &[u8], key: &[u8]| super::file::find(hay, key).map(|i| i + key.len());
        let len_iv = after(p, b"/lenIV").and_then(|i| word(p, i)).and_then(|w| number(p, w)).map_or(4, |v| v.clamp(0.0, 16.0) as usize);
        let mut font = Type1 { matrix: [0.001, 0.0, 0.0, 0.001, 0.0, 0.0], encoding: None, order: Vec::new(), chars: HashMap::default(), subrs: Vec::new() };
        // `/Subrs 5 array` then `dup 0 15 RD` and fifteen bytes, for each.
        let chars_at = super::file::find(p, b"/CharStrings");
        if let Some(mut i) = after(p, b"/Subrs").filter(|&i| chars_at.is_none_or(|c| i < c)) {
            let end = chars_at.unwrap_or(p.len());
            while let Some(w) = word(p, i) {
                if w.0 >= end || font.subrs.len() > 65536 {
                    break;
                }
                i = w.1;
                if &p[w.0..w.1] != b"dup" {
                    continue;
                }
                let (Some(n), Some(len)) = (word(p, i), word(p, i).and_then(|n| word(p, n.1))) else { break };
                let (Some(index), Some(size), Some(rd)) = (number(p, n), number(p, len), word(p, len.1)) else { continue };
                let (index, size) = (index.max(0.0) as usize, size.max(0.0) as usize);
                let Some(code) = p.get(rd.1 + 1..(rd.1 + 1).saturating_add(size)) else { break };
                if index <= 65536 {
                    if font.subrs.len() <= index {
                        font.subrs.resize(index + 1, Vec::new());
                    }
                    font.subrs[index] = decipher(code, 4330, len_iv);
                }
                i = rd.1 + 1 + size;
            }
        }
        // `/CharStrings 3 dict dup begin` then `/A 20 RD` and twenty bytes, for each, then `end`.
        let mut i = chars_at? + 12;
        while let Some(w) = word(p, i) {
            i = w.1;
            if &p[w.0..w.1] == b"end" || font.chars.len() > 65536 {
                break;
            }
            if p[w.0] != b'/' {
                continue;
            }
            let Some(len) = word(p, i) else { break };
            let (Some(size), Some(rd)) = (number(p, len), word(p, len.1)) else { continue };
            let size = size.max(0.0) as usize;
            let Some(code) = p.get(rd.1 + 1..(rd.1 + 1).saturating_add(size)) else { break };
            let name = String::from_utf8_lossy(&p[w.0 + 1..w.1]).into_owned();
            font.order.push(name.clone());
            font.chars.insert(name, decipher(code, 4330, len_iv));
            i = rd.1 + 1 + size;
        }
        if font.chars.is_empty() {
            return None;
        }
        // The part in clear: the matrix, and the encoding as `dup 65 /A put` for each code.
        if let Some(i) = after(clear, b"/FontMatrix") {
            let mut nums = Vec::new();
            let mut j = i;
            while let Some(w) = word(clear, j).filter(|_| nums.len() < 6) {
                j = w.1;
                match number(clear, w) {
                    Some(v) => nums.push(v),
                    None if nums.is_empty() => {}
                    None => break,
                }
            }
            if nums.len() == 6 && nums[0] != 0.0 {
                font.matrix = [nums[0], nums[1], nums[2], nums[3], nums[4], nums[5]];
            }
        }
        if let Some(mut i) = after(clear, b"/Encoding") {
            let mut names = vec![String::new(); 256];
            let mut own = false;
            let mut last: Vec<(usize, usize)> = Vec::new();
            while let Some(w) = word(clear, i) {
                i = w.1;
                let t = &clear[w.0..w.1];
                if t == b"def" || t == b"StandardEncoding" {
                    break;
                }
                if t == b"put" && last.len() >= 3 {
                    let (d, n, name) = (last[last.len() - 3], last[last.len() - 2], last[last.len() - 1]);
                    if &clear[d.0..d.1] == b"dup" && clear[name.0] == b'/' {
                        if let Some(code) = number(clear, n).filter(|c| (0.0..256.0).contains(c)) {
                            names[code as usize] = String::from_utf8_lossy(&clear[name.0 + 1..name.1]).into_owned();
                            own = true;
                        }
                    }
                }
                last.push(w);
                if last.len() > 3 {
                    last.remove(0);
                }
            }
            if own {
                font.encoding = Some(names);
            }
        }
        Some(font)
    }

    pub fn has(&self, name: &str) -> bool {
        self.chars.contains_key(name)
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.chars.keys().map(|k| &k[..])
    }

    /// A glyph's outline in the units of its charstring, and its width.
    pub fn outline(&self, name: &str, out: &mut Vec<Seg>) -> Option<f32> {
        let code = self.chars.get(name)?;
        let mut run = Run { font: self, stack: Vec::new(), ps: Vec::new(), at: (0.0, 0.0), shift: (0.0, 0.0), out, open: false, width: None, side: 0.0, flex: None, steps: 0, done: false };
        run.exec(code, 0);
        run.close();
        Some(run.width.unwrap_or(0.0))
    }
}

struct Run<'a> {
    font: &'a Type1,
    stack: Vec<f32>,
    /// What the PostScript side hands back to `pop`.
    ps: Vec<f32>,
    at: (f32, f32),
    shift: (f32, f32),
    out: &'a mut Vec<Seg>,
    open: bool,
    width: Option<f32>,
    /// How far in from the origin the glyph starts.
    side: f32,
    /// The moves of a flex, kept until it ends.
    flex: Option<Vec<f32>>,
    steps: usize,
    done: bool,
}

impl Run<'_> {
    fn pt(&self) -> (f32, f32) {
        (self.at.0 + self.shift.0, self.at.1 + self.shift.1)
    }

    fn close(&mut self) {
        if self.open {
            self.out.push(Seg::Close);
            self.open = false;
        }
    }

    fn begin(&mut self) {
        if !self.open {
            self.out.push(Seg::Move(self.pt()));
            self.open = true;
        }
    }

    fn move_by(&mut self, dx: f32, dy: f32) {
        if let Some(flex) = &mut self.flex {
            flex.extend([dx, dy]);
            return;
        }
        self.close();
        self.at = (self.at.0 + dx, self.at.1 + dy);
    }

    fn line_by(&mut self, dx: f32, dy: f32) {
        self.begin();
        self.at = (self.at.0 + dx, self.at.1 + dy);
        self.out.push(Seg::Line(self.pt()));
    }

    fn curve_by(&mut self, d: [f32; 6]) {
        self.begin();
        let s = self.shift;
        let c1 = (self.at.0 + d[0], self.at.1 + d[1]);
        let c2 = (c1.0 + d[2], c1.1 + d[3]);
        self.at = (c2.0 + d[4], c2.1 + d[5]);
        self.out.push(Seg::Cubic((c1.0 + s.0, c1.1 + s.1), (c2.0 + s.0, c2.1 + s.1), self.pt()));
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
            let n = self.stack.len();
            let s = |k: usize| self.stack.get(k).copied().unwrap_or(0.0);
            match b {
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
                    self.stack.push(i32::from_be_bytes(std::array::from_fn(|k| code.get(i + k).copied().unwrap_or(0))) as f32);
                    i += 4;
                }
                13 => {
                    (self.side, self.width, self.at) = (s(0), Some(s(1)), (s(0), 0.0));
                    self.stack.clear();
                }
                21 => {
                    self.move_by(s(0), s(1));
                    self.stack.clear();
                }
                22 => {
                    self.move_by(s(0), 0.0);
                    self.stack.clear();
                }
                4 => {
                    self.move_by(0.0, s(0));
                    self.stack.clear();
                }
                5 => {
                    self.line_by(s(0), s(1));
                    self.stack.clear();
                }
                6 => {
                    self.line_by(s(0), 0.0);
                    self.stack.clear();
                }
                7 => {
                    self.line_by(0.0, s(0));
                    self.stack.clear();
                }
                8 => {
                    self.curve_by([s(0), s(1), s(2), s(3), s(4), s(5)]);
                    self.stack.clear();
                }
                30 => {
                    self.curve_by([0.0, s(0), s(1), s(2), s(3), 0.0]);
                    self.stack.clear();
                }
                31 => {
                    self.curve_by([s(0), 0.0, s(1), s(2), 0.0, s(3)]);
                    self.stack.clear();
                }
                9 => {
                    self.close();
                    self.stack.clear();
                }
                10 => {
                    let k = self.stack.pop().unwrap_or(-1.0);
                    let font = self.font;
                    if let (Some(sub), true) = (font.subrs.get(k as usize).filter(|_| k >= 0.0), depth < 10) {
                        self.exec(sub, depth + 1);
                    }
                }
                11 => return,
                14 => {
                    self.close();
                    self.done = true;
                }
                12 => {
                    let op = code.get(i).copied().unwrap_or(0);
                    i += 1;
                    match op {
                        7 => {
                            (self.side, self.width, self.at) = (s(0), Some(s(2)), (s(0), s(1)));
                            self.stack.clear();
                        }
                        12 if n >= 2 => {
                            let (b, a) = (self.stack.pop().unwrap_or(1.0), self.stack.pop().unwrap_or(0.0));
                            self.stack.push(if b == 0.0 { 0.0 } else { a / b });
                        }
                        16 if n >= 2 => {
                            let which = self.stack.pop().unwrap_or(0.0) as i32;
                            let count = (self.stack.pop().unwrap_or(0.0).max(0.0) as usize).min(self.stack.len());
                            let args = self.stack.split_off(self.stack.len() - count);
                            match which {
                                // A flex ends: its seven moves make two curves; where it ends is handed back.
                                0 => {
                                    if let Some(f) = self.flex.take().filter(|f| f.len() >= 14) {
                                        self.curve_by([f[0] + f[2], f[1] + f[3], f[4], f[5], f[6], f[7]]);
                                        self.curve_by([f[8], f[9], f[10], f[11], f[12], f[13]]);
                                    }
                                    self.ps.extend([self.at.1, self.at.0]);
                                }
                                1 => self.flex = Some(Vec::new()),
                                2 => {}
                                _ => self.ps.extend(args.iter().rev()),
                            }
                        }
                        17 => self.stack.push(self.ps.pop().unwrap_or(0.0)),
                        33 => {
                            self.at = (s(0), s(1));
                            self.stack.clear();
                        }
                        // A letter and its accent, each a glyph of its own, named by their codes in the standard encoding.
                        6 if n >= 5 && depth < 4 => {
                            let (asb, adx, ady, base, accent) = (s(n - 5), s(n - 4), s(n - 3), s(n - 2) as usize, s(n - 1) as usize);
                            self.stack.clear();
                            self.close();
                            let font = self.font;
                            let glyph = |code: usize| STANDARD.get(code).and_then(|name| font.chars.get(*name));
                            let (width, side) = (self.width, self.side);
                            for (part, shift) in [(glyph(base), (0.0, 0.0)), (glyph(accent), (side - asb + adx, ady))] {
                                let Some(part) = part else { continue };
                                (self.at, self.shift, self.flex, self.done) = ((0.0, 0.0), shift, None, false);
                                self.stack.clear();
                                self.exec(part, depth + 1);
                                self.close();
                            }
                            (self.width, self.done) = (width, true);
                        }
                        _ => self.stack.clear(),
                    }
                }
                // Hints.
                _ => self.stack.clear(),
            }
            if self.stack.len() > 64 {
                self.stack.clear();
            }
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    fn encipher(data: &[u8], mut r: u16, lead: usize) -> Vec<u8> {
        let mut out = Vec::new();
        for &p in std::iter::repeat_n(&b'x', lead).chain(data) {
            let c = p ^ (r >> 8) as u8;
            r = (c as u16).wrapping_add(r).wrapping_mul(52845).wrapping_add(22719);
            out.push(c);
        }
        out
    }

    pub fn num(v: i32) -> Vec<u8> {
        match v {
            -107..=107 => vec![(v + 139) as u8],
            108..=1131 => vec![((v - 108) / 256 + 247) as u8, ((v - 108) % 256) as u8],
            -1131..=-108 => vec![((-v - 108) / 256 + 251) as u8, ((-v - 108) % 256) as u8],
            _ => [vec![255], v.to_be_bytes().to_vec()].concat(),
        }
    }

    pub fn op(nums: &[i32], op: &[u8]) -> Vec<u8> {
        let mut out: Vec<u8> = nums.iter().flat_map(|&n| num(n)).collect();
        out.extend(op);
        out
    }

    /// A font of the glyphs given, with the subroutines given; codes 65 and up are the glyphs in turn.
    pub fn font(glyphs: &[(&str, Vec<u8>)], subrs: &[Vec<u8>], hex: bool) -> Vec<u8> {
        let mut clear = b"%!PS-AdobeFont-1.0: Tiny\n/FontMatrix [0.001 0 0 0.001 0 0] readonly def\n/Encoding 256 array\n0 1 255 {1 index exch /.notdef put} for\n".to_vec();
        for (i, g) in glyphs.iter().enumerate() {
            clear.extend(format!("dup {} /{} put\n", 65 + i, g.0).bytes());
        }
        clear.extend(b"readonly def\ncurrentfile eexec\n");
        let mut private = format!("dup /Private 8 dict dup begin\n/lenIV 4 def\n/Subrs {} array\n", subrs.len()).into_bytes();
        for (i, s) in subrs.iter().enumerate() {
            let code = encipher(s, 4330, 4);
            private.extend(format!("dup {} {} RD ", i, code.len()).bytes());
            private.extend(code);
            private.extend(b" NP\n");
        }
        private.extend(format!("ND\n2 index /CharStrings {} dict dup begin\n", glyphs.len()).bytes());
        for g in glyphs {
            let code = encipher(&g.1, 4330, 4);
            private.extend(format!("/{} {} RD ", g.0, code.len()).bytes());
            private.extend(code);
            private.extend(b" ND\n");
        }
        private.extend(b"end\nend\nreadonly put\n");
        let cipher = encipher(&private, 55665, 4);
        if hex {
            clear.extend(cipher.iter().flat_map(|b| format!("{b:02X}").into_bytes()));
        } else {
            clear.extend(cipher);
        }
        clear.extend(b"\n0000000000000000\ncleartomark\n");
        clear
    }

    #[test]
    fn a_type_1_font_gives_up_its_glyphs() {
        use Seg::*;
        // Chapter 6: hsbw, the moves, lines and curves, closepath, a subroutine, division.
        let a = [op(&[50, 600], &[13]), op(&[0, 0], &[21]), op(&[400], &[6]), op(&[300], &[7]), op(&[0], &[10]), op(&[], &[9]), op(&[10, 20], &[21]), op(&[30, 0, 20, 20, 0, 30], &[8]), op(&[10, 20, 30, 40], &[30]), op(&[10, 20, 30, 40], &[31]), op(&[], &[9]), op(&[], &[14])].concat();
        let sub = [op(&[-800, 2], &[12, 12]), op(&[0], &[5]), vec![11]].concat();
        for hex in [false, true] {
            let f = Type1::parse(&font(&[("A", a.clone())], &[sub.clone()], hex)).unwrap();
            assert_eq!(f.encoding.as_ref().map(|e| (&e[65][..], &e[66][..])), Some(("A", "")));
            assert!(f.has("A") && !f.has("B"));
            let mut out = Vec::new();
            assert_eq!(f.outline("A", &mut out), Some(600.0));
            assert_eq!(
                out,
                [
                    Move((50.0, 0.0)),
                    Line((450.0, 0.0)),
                    Line((450.0, 300.0)),
                    Line((50.0, 300.0)),
                    Close,
                    Move((60.0, 320.0)),
                    Cubic((90.0, 320.0), (110.0, 340.0), (110.0, 370.0)),
                    Cubic((110.0, 380.0), (130.0, 410.0), (170.0, 410.0)),
                    Cubic((180.0, 410.0), (200.0, 440.0), (200.0, 480.0)),
                    Close
                ]
            );
        }
    }

    #[test]
    fn accents_are_put_on_their_letters_and_flexes_drawn() {
        use Seg::*;
        // 6.2: seac. The letter is `A` (code 65 of the standard encoding), the accent `grave` (code 193).
        let a = [op(&[20, 500], &[13]), op(&[0, 0], &[21]), op(&[100], &[6]), op(&[], &[9, 14])].concat();
        let grave = [op(&[30, 200], &[13]), op(&[0, 0], &[21]), op(&[50], &[7]), op(&[], &[9, 14])].concat();
        let both = [op(&[40, 500], &[13]), op(&[30, 100, 600, 65, 193], &[12, 6])].concat();
        // 8.3: a flex, as fonts write it: subroutine 1 starts it, 2 marks each point, 0 ends it.
        let flex = [
            op(&[0, 500], &[13]),
            op(&[100, 100], &[21]),
            op(&[1], &[10]),
            [op(&[50, 0], &[21]), op(&[2], &[10])].concat(),
            [op(&[-40, 5], &[21]), op(&[2], &[10])].concat(),
            [op(&[20, 0], &[21]), op(&[2], &[10])].concat(),
            [op(&[20, -5], &[21]), op(&[2], &[10])].concat(),
            [op(&[20, -5], &[21]), op(&[2], &[10])].concat(),
            [op(&[20, 0], &[21]), op(&[2], &[10])].concat(),
            [op(&[10, 5], &[21]), op(&[2], &[10])].concat(),
            op(&[50, 200, 100, 0], &[10]),
            op(&[50], &[7]),
            op(&[], &[9, 14]),
        ]
        .concat();
        let subs = [
            [op(&[3, 0], &[12, 16]), vec![12, 17, 12, 17, 12, 33, 11]].concat(),
            [op(&[0, 1], &[12, 16]), vec![11]].concat(),
            [op(&[0, 2], &[12, 16]), vec![11]].concat(),
        ];
        let f = Type1::parse(&font(&[("A", a), ("grave", grave), ("Agrave", both), ("flex", flex)], &subs, false)).unwrap();
        let mut out = Vec::new();
        assert_eq!(f.outline("Agrave", &mut out), Some(500.0));
        // The accent's own start (30 in) is put at 40 - 30 + 100 along and 600 up.
        assert_eq!(out, [Move((20.0, 0.0)), Line((120.0, 0.0)), Close, Move((140.0, 600.0)), Line((140.0, 650.0)), Close]);
        out.clear();
        f.outline("flex", &mut out);
        assert_eq!(out, [Move((100.0, 100.0)), Cubic((110.0, 105.0), (130.0, 105.0), (150.0, 100.0)), Cubic((170.0, 95.0), (190.0, 95.0), (200.0, 100.0)), Line((200.0, 150.0)), Close]);
    }

    #[test]
    fn a_damaged_type_1_font_does_no_harm() {
        let whole = font(&[("A", [op(&[50, 600], &[13]), op(&[0], &[10]), op(&[], &[14])].concat())], &[op(&[0], &[10])], false);
        // A subroutine that calls itself.
        Type1::parse(&whole).unwrap().outline("A", &mut Vec::new());
        for cut in (0..whole.len()).step_by(3) {
            if let Some(f) = Type1::parse(&whole[..cut]) {
                f.outline("A", &mut Vec::new());
            }
        }
        for i in 0..whole.len() {
            let mut bad = whole.clone();
            bad[i] ^= 0x55;
            if let Some(f) = Type1::parse(&bad) {
                let names: Vec<String> = f.names().map(String::from).collect();
                for n in &names {
                    f.outline(n, &mut Vec::new());
                }
            }
        }
    }
}
