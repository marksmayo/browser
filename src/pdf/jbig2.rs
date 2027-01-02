//! JBIG2 pictures (ITU-T T.88, as PDF 32000-1, 7.4.7 has them): black and white, mostly scans,
//! told as marks that come again and again, or pixel by pixel, with an arithmetic code or with
//! Huffman codes.

use super::ccitt;
use super::jbig2huff::{standard, Bits, Huffman, Line};

/// The most pixels a picture, or all the symbols of a dictionary, may have.
const MOST: usize = 1 << 27;

/// A pixel to a byte, 1 for black.
#[derive(Clone, Default)]
struct Map {
    w: usize,
    h: usize,
    px: Vec<u8>,
}

impl Map {
    fn new(w: usize, h: usize, fill: u8) -> Option<Map> {
        w.checked_mul(h).filter(|n| *n <= MOST).map(|n| Map { w, h, px: vec![fill; n] })
    }

    fn at(&self, x: i64, y: i64) -> usize {
        if x < 0 || y < 0 || x >= self.w as i64 || y >= self.h as i64 { 0 } else { self.px[y as usize * self.w + x as usize] as usize }
    }

    /// Put another on this one, by one of the ways to combine them (7.4.1.5).
    fn put(&mut self, m: &Map, x: i64, y: i64, how: u8) {
        let (from, until) = ((-x).clamp(0, m.w as i64), (self.w as i64 - x).clamp(0, m.w as i64));
        // Nothing of it may be as wide as nothing and as high as anything.
        let rows = if from < until { (-y).clamp(0, m.h as i64)..(self.h as i64 - y).clamp(0, m.h as i64) } else { 0..0 };
        for j in rows {
            let to = y + j;
            for i in from..until {
                let (s, d) = (m.px[j as usize * m.w + i as usize], &mut self.px[to as usize * self.w + (x + i) as usize]);
                *d = match how {
                    0 => *d | s,
                    1 => *d & s,
                    2 => *d ^ s,
                    3 => 1 ^ *d ^ s,
                    _ => s,
                };
            }
        }
    }

    fn cut(&self, x: usize, w: usize) -> Map {
        if w == 0 {
            return Map { w, h: self.h, px: Vec::new() };
        }
        Map { w, h: self.h, px: (0..self.h).flat_map(|y| self.px[y * self.w + x..][..w].iter().copied()).collect() }
    }
}

// ───────────────────────── the arithmetic code (Annexes A and E) ─────────────────────────

/// How likely the less likely is, and where to go after the likely one, and after the other;
/// the last says whether they change places.
const STATES: [(u32, u8, u8, bool); 47] = [
    (0x5601, 1, 1, true), (0x3401, 2, 6, false), (0x1801, 3, 9, false), (0x0AC1, 4, 12, false), (0x0521, 5, 29, false), (0x0221, 38, 33, false),
    (0x5601, 7, 6, true), (0x5401, 8, 14, false), (0x4801, 9, 14, false), (0x3801, 10, 14, false), (0x3001, 11, 17, false), (0x2401, 12, 18, false),
    (0x1C01, 13, 20, false), (0x1601, 29, 21, false), (0x5601, 15, 14, true), (0x5401, 16, 14, false), (0x5101, 17, 15, false), (0x4801, 18, 16, false),
    (0x3801, 19, 17, false), (0x3401, 20, 18, false), (0x3001, 21, 19, false), (0x2801, 22, 19, false), (0x2401, 23, 20, false), (0x2201, 24, 21, false),
    (0x1C01, 25, 22, false), (0x1801, 26, 23, false), (0x1601, 27, 24, false), (0x1401, 28, 25, false), (0x1201, 29, 26, false), (0x1101, 30, 27, false),
    (0x0AC1, 31, 28, false), (0x09C1, 32, 29, false), (0x08A1, 33, 30, false), (0x0521, 34, 31, false), (0x0441, 35, 32, false), (0x02A1, 36, 33, false),
    (0x0221, 37, 34, false), (0x0141, 38, 35, false), (0x0111, 39, 36, false), (0x0085, 40, 37, false), (0x0049, 41, 38, false), (0x0025, 42, 39, false),
    (0x0015, 43, 40, false), (0x0009, 44, 41, false), (0x0005, 45, 42, false), (0x0001, 45, 43, false), (0x5601, 46, 46, false),
];

/// What is known of one context: the state, times two, and which bit is the likely one.
type Cx = u8;

pub(super) struct Arith<'a> {
    data: &'a [u8],
    at: usize,
    c: u32,
    a: u32,
    ct: u32,
    /// How many bytes were asked for after the last.
    over: usize,
}

impl<'a> Arith<'a> {
    pub fn new(data: &'a [u8]) -> Arith<'a> {
        let mut d = Arith { data, at: 0, c: (data.first().copied().unwrap_or(0xFF) as u32) << 16, a: 0x8000, ct: 0, over: 0 };
        d.byte_in();
        d.c <<= 7;
        d.ct -= 7;
        d
    }

    fn byte_in(&mut self) {
        let byte = |i: usize| self.data.get(i).copied().unwrap_or(0xFF) as u32;
        let next = byte(self.at + 1);
        if byte(self.at) == 0xFF {
            if next > 0x8F {
                self.c = self.c.wrapping_add(0xFF00);
                self.over += 1;
                self.ct = 8;
            } else {
                self.at += 1;
                self.c = self.c.wrapping_add(next << 9);
                self.ct = 7;
            }
        } else {
            self.at += 1;
            self.c = self.c.wrapping_add(next << 8);
            self.ct = 8;
        }
    }

    #[inline]
    pub fn bit(&mut self, cx: &mut Cx) -> usize {
        let (qe, likely, other, swap) = STATES[(*cx >> 1) as usize];
        let mps = *cx & 1;
        self.a -= qe;
        let low = (self.c >> 16) < qe;
        if !low {
            self.c -= qe << 16;
            if self.a & 0x8000 != 0 {
                return mps as usize;
            }
        }
        let out = if low == (self.a < qe) {
            *cx = likely << 1 | mps;
            mps
        } else {
            *cx = other << 1 | (mps ^ swap as u8);
            1 - mps
        };
        if low {
            self.a = qe;
        }
        while self.a & 0x8000 == 0 {
            if self.ct == 0 {
                self.byte_in();
            }
            self.a <<= 1;
            self.c <<= 1;
            self.ct -= 1;
        }
        out as usize
    }

    /// Is all of it used, and then some? What is made from here on is made of nothing.
    fn spent(&self) -> bool {
        self.over > 1 << 20
    }
}

/// The contexts of one kind of number.
#[derive(Clone)]
struct Num(Vec<Cx>);

impl Num {
    fn new() -> Num {
        Num(vec![0; 512])
    }

    /// A number (A.2); none for the mark that says there are no more.
    fn read(&mut self, d: &mut Arith) -> Option<i64> {
        let mut prev = 1usize;
        let mut bits = |n: u32| {
            (0..n).fold(0i64, |v, _| {
                let b = d.bit(&mut self.0[prev]);
                prev = if prev < 256 { prev << 1 | b } else { ((prev << 1 | b) & 511) | 256 };
                v << 1 | b as i64
            })
        };
        let minus = bits(1) == 1;
        let (n, from) = if bits(1) == 0 {
            (2, 0)
        } else if bits(1) == 0 {
            (4, 4)
        } else if bits(1) == 0 {
            (6, 20)
        } else if bits(1) == 0 {
            (8, 84)
        } else if bits(1) == 0 {
            (12, 340)
        } else {
            (32, 4436)
        };
        let v = bits(n) + from;
        match (minus, v) {
            (true, 0) => None,
            (true, v) => Some(-v),
            _ => Some(v),
        }
    }
}

/// Which symbol (A.3), from its number of bits.
fn read_id(cx: &mut [Cx], bits: u32, d: &mut Arith) -> usize {
    let prev = (0..bits).fold(1usize, |p, _| p << 1 | d.bit(&mut cx[p]));
    prev - (1 << bits)
}

fn bits_for(n: usize) -> u32 {
    n.max(1).next_power_of_two().trailing_zeros()
}

// ───────────────────────── pixels one by one (6.2 and 6.3) ─────────────────────────

/// The pixels near one that tell how it is likely to be: those of the row two up, the row above and its own.
const NEAR: [&[(i64, i64)]; 4] = [
    &[(-2, -2), (-1, -2), (0, -2), (1, -2), (2, -2), (-3, -1), (-2, -1), (-1, -1), (0, -1), (1, -1), (2, -1), (3, -1), (-4, 0), (-3, 0), (-2, 0), (-1, 0)],
    &[(-1, -2), (0, -2), (1, -2), (2, -2), (-2, -1), (-1, -1), (0, -1), (1, -1), (2, -1), (3, -1), (-3, 0), (-2, 0), (-1, 0)],
    &[(-1, -2), (0, -2), (1, -2), (-2, -1), (-1, -1), (0, -1), (1, -1), (2, -1), (-2, 0), (-1, 0)],
    &[(-3, -1), (-2, -1), (-1, -1), (0, -1), (1, -1), (2, -1), (-4, 0), (-3, 0), (-2, 0), (-1, 0)],
];
/// Which of them can be moved elsewhere.
const MOVED: [&[usize]; 4] = [&[11, 5, 4, 0], &[9], &[7], &[5]];
/// The context that tells whether a row is the same as the one above.
const SAME: [usize; 4] = [0x9B25, 0x0795, 0x00E5, 0x0195];

fn contexts(template: usize) -> Vec<Cx> {
    vec![0; 1 << NEAR[template].len()]
}

/// How a generic region is told.
struct Generic<'a> {
    template: usize,
    typical: bool,
    moved: &'a [(i64, i64)],
    skip: Option<&'a Map>,
}

fn generic(d: &mut Arith, cx: &mut [Cx], w: usize, h: usize, how: &Generic) -> Option<Map> {
    let mut near = NEAR[how.template].to_vec();
    for (&i, &to) in MOVED[how.template].iter().zip(how.moved) {
        near[i] = to;
    }
    // Only what comes before a pixel can tell of it.
    if near.iter().any(|&(x, y)| y > 0 || (y == 0 && x >= 0)) {
        return None;
    }
    let mut m = Map::new(w, h, 0)?;
    if w == 0 {
        return Some(m);
    }
    // Where the near ones stand side by side, the context of a pixel is that of the last one moved on
    // by one, with a new pixel at the right of each row; those that stand alone are looked up.
    let ends: Vec<(usize, i64, i64)> = near.iter().enumerate().filter(|(i, p)| near.get(i + 1).is_none_or(|n| *n != (p.0 + 1, p.1))).map(|(i, p)| (near.len() - 1 - i, p.0, p.1)).collect();
    let mask = (1usize << near.len()) - 1;
    // The bits that come from the row before by such a move are not of this row.
    let fresh = ends.iter().fold(0usize, |v, e| v | 1 << e.0);
    let mut same = false;
    for y in 0..h as i64 {
        if d.spent() {
            break;
        }
        if how.typical {
            same ^= d.bit(&mut cx[SAME[how.template]]) == 1;
            if same {
                if y > 0 {
                    m.px.copy_within((y as usize - 1) * w..y as usize * w, y as usize * w);
                }
                continue;
            }
        }
        let mut context = near.iter().fold(0usize, |v, p| v << 1 | m.at(p.0 - 1, y + p.1));
        for x in 0..w as i64 {
            context = (context << 1) & mask & !fresh;
            for &(bit, dx, dy) in &ends {
                context |= m.at(x + dx, y + dy) << bit;
            }
            if how.skip.is_some_and(|s| s.at(x, y) == 1) {
                continue;
            }
            m.px[y as usize * w + x as usize] = d.bit(&mut cx[context]) as u8;
        }
    }
    Some(m)
}

/// A picture told by how it differs from another, moved by (dx, dy).
#[allow(clippy::too_many_arguments)]
fn refined(d: &mut Arith, cx: &mut [Cx], w: usize, h: usize, from: &Map, (dx, dy): (i64, i64), template: usize, typical: bool, moved: &[(i64, i64)]) -> Option<Map> {
    let (own, theirs): (Vec<(i64, i64)>, Vec<(i64, i64)>) = if template == 0 {
        let (a, b) = (moved.first().copied().unwrap_or((-1, -1)), moved.get(1).copied().unwrap_or((-1, -1)));
        (vec![(0, -1), (1, -1), (-1, 0), a], vec![(0, -1), (1, -1), (-1, 0), (0, 0), (1, 0), (-1, 1), (0, 1), (1, 1), b])
    } else {
        (vec![(-1, -1), (0, -1), (1, -1), (-1, 0)], vec![(0, -1), (-1, 0), (0, 0), (1, 0), (0, 1), (1, 1)])
    };
    if own.iter().any(|&(x, y)| y > 0 || (y == 0 && x >= 0)) {
        return None;
    }
    let mut m = Map::new(w, h, 0)?;
    if w == 0 {
        return Some(m);
    }
    let mut same = false;
    for y in 0..h as i64 {
        if d.spent() {
            break;
        }
        if typical {
            same ^= d.bit(&mut cx[if template == 0 { 0x20 } else { 0x08 }]) == 1;
        }
        for x in 0..w as i64 {
            let (rx, ry) = (x - dx, y - dy);
            if same {
                let around = (0..9).map(|i| from.at(rx + i % 3 - 1, ry + i / 3 - 1)).sum::<usize>();
                if around == 0 || around == 9 {
                    m.px[y as usize * w + x as usize] = (around / 9) as u8;
                    continue;
                }
            }
            let c = own.iter().fold(0, |v, p| v << 1 | m.at(x + p.0, y + p.1));
            let c = theirs.iter().fold(c, |v, p| v << 1 | from.at(rx + p.0, ry + p.1));
            m.px[y as usize * w + x as usize] = d.bit(&mut cx[c]) as u8;
        }
    }
    Some(m)
}

/// Rows packed as a fax packs them, and how many bytes they took.
fn fax(data: &[u8], w: usize, h: usize) -> Option<(Map, usize)> {
    let mut m = Map::new(w, h, 0)?;
    let (rows, took) = ccitt::decode_part(data, -1, w, h, true, false, MOST);
    let wide = w.div_ceil(8);
    for (i, p) in m.px.iter_mut().enumerate() {
        *p = rows.get(i / w * wide + i % w / 8).map_or(0, |b| b >> (7 - i % w % 8) & 1);
    }
    Some((m, took))
}

// ───────────────────────── symbols, and text made of them (6.4 and 6.5) ─────────────────────────

/// The contexts of all the numbers a text region is told with.
struct Text {
    dt: Num,
    fs: Num,
    ds: Num,
    it: Num,
    ri: Num,
    /// Of a refined symbol: how much wider and higher, and how far moved.
    r: [Num; 4],
    id: Vec<Cx>,
    id_bits: u32,
}

impl Text {
    fn new(symbols: usize) -> Text {
        let id_bits = bits_for(symbols);
        Text { dt: Num::new(), fs: Num::new(), ds: Num::new(), it: Num::new(), ri: Num::new(), r: std::array::from_fn(|_| Num::new()), id: vec![0; 2 << id_bits], id_bits }
    }
}

/// How a text region is laid out.
struct Layout<'a> {
    w: usize,
    h: usize,
    count: usize,
    refine: bool,
    strips: i64,
    corner: u8,
    turned: bool,
    how: u8,
    fill: u8,
    gap: i64,
    template: usize,
    moved: &'a [(i64, i64)],
}

/// The Huffman codes a text region is told with.
struct Codes<'t> {
    first: &'t Huffman,
    step: &'t Huffman,
    strip: &'t Huffman,
    /// Of a refined symbol: how much wider and higher, how far moved, and how many bytes it takes.
    by: [&'t Huffman; 4],
    size: &'t Huffman,
    id: &'t Huffman,
}

/// What a text region is told with.
enum Told<'a, 't> {
    Arith(&'t mut Arith<'a>, &'t mut Text),
    Huffman(&'t mut Bits<'a>, Codes<'t>),
}

impl Told<'_, '_> {
    fn strip(&mut self) -> Option<i64> {
        match self {
            Told::Arith(d, n) => n.dt.read(d),
            Told::Huffman(b, c) => c.strip.read(b),
        }
    }

    fn first(&mut self) -> Option<i64> {
        match self {
            Told::Arith(d, n) => n.fs.read(d),
            Told::Huffman(b, c) => c.first.read(b),
        }
    }

    /// None at the end of a strip.
    fn step(&mut self) -> Option<i64> {
        match self {
            Told::Arith(d, n) => n.ds.read(d),
            Told::Huffman(b, c) => c.step.read(b),
        }
    }

    fn within(&mut self, strips: i64) -> Option<i64> {
        match self {
            _ if strips == 1 => Some(0),
            Told::Arith(d, n) => n.it.read(d),
            Told::Huffman(b, _) => b.read(strips.trailing_zeros()),
        }
    }

    fn id(&mut self) -> Option<usize> {
        match self {
            Told::Arith(d, n) => Some(read_id(&mut n.id, n.id_bits, d)),
            Told::Huffman(b, c) => usize::try_from(c.id.read(b)?).ok(),
        }
    }

    fn changed(&mut self) -> Option<bool> {
        match self {
            Told::Arith(d, n) => Some(n.ri.read(d)? != 0),
            Told::Huffman(b, _) => Some(b.read(1)? != 0),
        }
    }

    fn by(&mut self, k: usize) -> Option<i64> {
        match self {
            Told::Arith(d, n) => n.r[k].read(d),
            Told::Huffman(b, c) => c.by[k].read(b),
        }
    }

    /// A symbol told by how it differs from another. Among Huffman codes it is a piece of
    /// arithmetic code by itself, which goes on with what the ones before it taught.
    fn refined(&mut self, gr: &mut [Cx], w: usize, h: usize, from: &Map, moved: (i64, i64), l: &Layout) -> Option<Map> {
        match self {
            Told::Arith(d, _) => refined(d, gr, w, h, from, moved, l.template, false, l.moved),
            Told::Huffman(b, c) => {
                let size = c.size.read(b)?;
                refined(&mut Arith::new(b.take(size)?), gr, w, h, from, moved, l.template, false, l.moved)
            }
        }
    }

    fn spent(&self) -> bool {
        matches!(self, Told::Arith(d, _) if d.spent())
    }
}

fn text(d: &mut Told, gr: &mut [Cx], symbols: &[&Map], l: &Layout) -> Option<Map> {
    let mut m = Map::new(l.w, l.h, l.fill)?;
    let mut t = -(d.strip()?.checked_mul(l.strips)?);
    let (mut first, mut done) = (0i64, 0usize);
    let sane = |v: i64| (v.abs() < 1 << 32).then_some(v);
    // The work of putting symbols down is bounded too.
    let mut painted = 0usize;
    while done < l.count && !d.spent() {
        t = sane(t + d.strip()? * l.strips)?;
        first = sane(first + d.first()?)?;
        let mut s = first;
        loop {
            let at = t + d.within(l.strips)?;
            let id = d.id()?;
            let changed = l.refine && d.changed()?;
            let symbol: &Map = symbols.get(id)?;
            let made;
            let symbol = if changed {
                let mut by = [0i64; 4];
                for (k, v) in by.iter_mut().enumerate() {
                    *v = sane(d.by(k)?)?;
                }
                let (w, h) = (usize::try_from(symbol.w as i64 + by[0]).ok()?, usize::try_from(symbol.h as i64 + by[1]).ok()?);
                made = d.refined(gr, w, h, symbol, ((by[0] >> 1) + by[2], (by[1] >> 1) + by[3]), l)?;
                &made
            } else {
                symbol
            };
            let (w, h) = (symbol.w as i64, symbol.h as i64);
            painted += symbol.px.len();
            if painted > MOST * 4 {
                return None;
            }
            // Corners: bottom left, top left, bottom right, top right.
            let (right, bottom) = (l.corner >= 2, l.corner % 2 == 0);
            let long = if l.turned { h - 1 } else { w - 1 };
            let before = if l.turned { bottom } else { right };
            if before {
                s += long;
            }
            let (x, y) = if l.turned { (at, s) } else { (s, at) };
            m.put(symbol, if right { x - w + 1 } else { x }, if bottom { y - h + 1 } else { y }, l.how);
            if !before {
                s += long;
            }
            done += 1;
            if d.spent() {
                break;
            }
            match d.step() {
                Some(step) if done < l.count => s = sane(s + step + l.gap)?,
                _ => break,
            }
        }
    }
    Some(m)
}

#[derive(Default)]
struct Symbols {
    all: Vec<Map>,
    /// The contexts it ended with, for a dictionary that goes on with them.
    kept: Option<(Vec<Cx>, Vec<Cx>)>,
}

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn number(&mut self, bytes: usize) -> Option<u32> {
        let v = self.data.get(self.at..self.at + bytes)?.iter().fold(0, |v, b| v << 8 | *b as u32);
        self.at += bytes;
        Some(v)
    }

    /// Where pixels that can be moved are.
    fn places(&mut self, n: usize) -> Option<Vec<(i64, i64)>> {
        (0..n).map(|_| Some((self.number(1)? as u8 as i8 as i64, self.number(1)? as u8 as i8 as i64))).collect()
    }

    fn rest(&self) -> &'a [u8] {
        &self.data[self.at.min(self.data.len())..]
    }
}

/// The Huffman table a region asks for: one of the standard's, by a number, or, for 3, the next
/// of those the file brings for it.
fn chosen<'t>(which: u32, of: &[usize], own: &mut std::slice::Iter<&'t Huffman>) -> Option<&'t Huffman> {
    match which {
        3 => own.next().copied(),
        _ => of.get(which as usize).map(|t| standard(*t)),
    }
}

/// 7.4.2 and 6.5: a dictionary of symbols, given those of the dictionaries it refers to, and the tables.
fn symbol_dict(data: &[u8], before: &[&Symbols], own: &[&Huffman]) -> Option<Symbols> {
    let mut r = Reader { data, at: 0 };
    let flags = r.number(2)?;
    let (huffman, refine, template, r_template) = (flags & 1 != 0, flags & 2 != 0, (flags >> 10 & 3) as usize, (flags >> 12 & 1) as usize);
    let moved = r.places(if huffman { 0 } else if template == 0 { 4 } else { 1 })?;
    let r_moved = r.places(if refine && r_template == 0 { 2 } else { 0 })?;
    let (out, new) = (r.number(4)? as usize, r.number(4)? as usize);
    let old: Vec<&Map> = before.iter().flat_map(|s| &s.all).collect();
    if new > 1 << 20 || out > old.len() + new {
        return None;
    }
    let (mut gb, mut gr) = match before.last().and_then(|s| s.kept.clone()).filter(|k| flags & 0x100 != 0 && (huffman || k.0.len() == contexts(template).len())) {
        Some(kept) => kept,
        None => (contexts(template), vec![0; 1 << 13]),
    };
    // Of the two readers only one is used.
    let (mut d, mut b) = (Arith::new(r.rest()), Bits::new(r.rest()));
    let mut own = own.iter();
    // Heights, widths, the sizes of pictures of all symbols of a height, and of how many a symbol is made.
    let tables = match huffman {
        true => Some((chosen(flags >> 2 & 3, &[4, 5], &mut own)?, chosen(flags >> 4 & 3, &[2, 3], &mut own)?, chosen((flags >> 6 & 1) * 3, &[1], &mut own)?, chosen((flags >> 7 & 1) * 3, &[1], &mut own)?)),
        false => None,
    };
    let (mut dh, mut dw, mut ex, mut ai) = (Num::new(), Num::new(), Num::new(), Num::new());
    let mut words = Text::new(old.len() + new);
    // By Huffman codes, the symbols of a symbol are told by numbers of one length.
    let ids = if huffman && refine { Huffman::even(old.len() + new, words.id_bits.max(1))? } else { Huffman::even(0, 1)? };
    let codes = || Codes { first: standard(6), step: standard(8), strip: standard(11), by: [standard(15); 4], size: standard(1), id: &ids };
    let mut made: Vec<Map> = Vec::with_capacity(new.min(4096));
    let (mut high, mut pixels) = (0i64, 0usize);
    while made.len() < new {
        high += tables.map_or_else(|| dh.read(&mut d), |t| t.0.read(&mut b))?;
        let h = usize::try_from(high).ok()?;
        let mut wide = 0i64;
        // Symbols whose pixels come after the widths of all of this height.
        let mut widths: Vec<usize> = Vec::new();
        while let Some(more) = tables.map_or_else(|| dw.read(&mut d), |t| t.1.read(&mut b)) {
            if made.len() + widths.len() >= new || d.spent() {
                return None;
            }
            wide += more;
            let w = usize::try_from(wide).ok()?;
            pixels = pixels.checked_add(w.checked_mul(h)?).filter(|p| *p <= MOST)?;
            let map = if !refine {
                if huffman {
                    widths.push(w);
                    continue;
                }
                generic(&mut d, &mut gb, w, h, &Generic { template, typical: false, moved: &moved, skip: None })?
            } else {
                let count = tables.map_or_else(|| ai.read(&mut d), |t| t.3.read(&mut b))?;
                let known: Vec<&Map> = old.iter().copied().chain(&made).collect();
                let mut told = if huffman { Told::Huffman(&mut b, codes()) } else { Told::Arith(&mut d, &mut words) };
                let l = Layout { w, h, count: usize::try_from(count).ok()?, refine: true, strips: 1, corner: 1, turned: false, how: 0, fill: 0, gap: 0, template: r_template, moved: &r_moved };
                if count == 1 {
                    let id = told.id()?;
                    let by = (told.by(2)?, told.by(3)?);
                    told.refined(&mut gr, w, h, known.get(id)?, by, &l)?
                } else {
                    text(&mut told, &mut gr, &known, &l)?
                }
            };
            made.push(map);
        }
        if d.spent() {
            return None;
        }
        if let Some(t) = tables.filter(|_| !refine) {
            // 6.5.9: all of a height side by side, as a fax packs them, or as they are.
            let size = t.2.read(&mut b)?;
            let all: usize = widths.iter().sum();
            let side_by_side = if size == 0 {
                let long = all.div_ceil(8);
                let rows = b.take(long.checked_mul(h)? as i64)?;
                let mut m = Map::new(all, h, 0)?;
                m.px.iter_mut().enumerate().for_each(|(i, p)| *p = rows.get(i / all * long + i % all / 8).map_or(0, |b| b >> (7 - i % all % 8) & 1));
                m
            } else {
                fax(b.take(size)?, all, h)?.0
            };
            let mut x = 0;
            for w in widths {
                made.push(side_by_side.cut(x, w));
                x += w;
            }
        }
    }
    // Which of them all are handed on: runs of those that are not, and those that are.
    let (mut i, mut on, mut runs) = (0usize, false, 0);
    let mut all = Vec::with_capacity(out);
    while i < old.len() + new {
        let run = usize::try_from(if huffman { standard(1).read(&mut b) } else { ex.read(&mut d) }?).ok()?;
        let until = i.checked_add(run).filter(|u| *u <= old.len() + new)?;
        if on {
            all.extend((i..until).map(|k| if k < old.len() { old[k].clone() } else { made[k - old.len()].clone() }));
        }
        runs += 1;
        if runs > 2 * (old.len() + new) + 4 {
            return None;
        }
        (i, on) = (until, !on);
    }
    Some(Symbols { all, kept: (flags & 0x200 != 0).then_some((gb, gr)) })
}

/// 7.4.3.1.7: the codes of the symbols of a text region, told by how long each is.
fn symbol_codes(b: &mut Bits, symbols: usize) -> Option<Huffman> {
    let lengths: Vec<(u32, Line)> = (0..35).map(|i| Some((b.read(4)? as u32, Line::Up(0, i)))).collect::<Option<_>>()?;
    let runs = Huffman::new(&lengths)?;
    let mut all: Vec<(u32, Line)> = Vec::with_capacity(symbols);
    while all.len() < symbols {
        let (len, times) = match runs.read(b)? {
            32 => (all.last()?.0, b.read(2)? + 3),
            33 => (0, b.read(3)? + 3),
            34 => (0, b.read(7)? + 11),
            len => (len as u32, 1),
        };
        for _ in 0..times {
            all.push((len, Line::Up(0, all.len() as i64)));
        }
    }
    all.truncate(symbols);
    b.align();
    Huffman::new(&all)
}

/// 7.4.3: a text region, after what it says of its place.
fn text_region(data: &[u8], w: usize, h: usize, symbols: &[&Map], own: &[&Huffman]) -> Option<Map> {
    let mut r = Reader { data, at: 0 };
    let flags = r.number(2)?;
    let huffman = flags & 1 != 0;
    let which = if huffman { r.number(2)? } else { 0 };
    let (refine, template) = (flags & 2 != 0, (flags >> 15 & 1) as usize);
    let moved = r.places(if refine && template == 0 { 2 } else { 0 })?;
    let gap = (flags >> 10 & 31) as i64;
    let l = Layout {
        w,
        h,
        count: r.number(4)? as usize,
        refine,
        strips: 1 << (flags >> 2 & 3),
        corner: (flags >> 4 & 3) as u8,
        turned: flags & 64 != 0,
        how: (flags >> 7 & 3) as u8,
        fill: (flags >> 9 & 1) as u8,
        gap: if gap > 15 { gap - 32 } else { gap },
        template,
        moved: &moved,
    };
    let mut gr = vec![0; 1 << 13];
    if !huffman {
        return text(&mut Told::Arith(&mut Arith::new(r.rest()), &mut Text::new(symbols.len())), &mut gr, symbols, &l);
    }
    // In this order those the file brings are taken.
    let mut own = own.iter();
    let mut next = |shift: u32, of: &[usize]| chosen(which >> shift & 3, of, &mut own);
    let (first, step, strip) = (next(0, &[6, 7])?, next(2, &[8, 9, 10])?, next(4, &[11, 12, 13])?);
    let by = [next(6, &[14, 15])?, next(8, &[14, 15])?, next(10, &[14, 15])?, next(12, &[14, 15])?];
    let size = chosen((which >> 14 & 1) * 3, &[1], &mut own)?;
    let mut b = Bits::new(r.rest());
    let id = symbol_codes(&mut b, symbols.len())?;
    text(&mut Told::Huffman(&mut b, Codes { first, step, strip, by, size, id: &id }), &mut gr, symbols, &l)
}

// ───────────────────────── greys made of patterns (6.6 and 6.7) ─────────────────────────

fn pattern_dict(data: &[u8]) -> Option<Vec<Map>> {
    let mut r = Reader { data, at: 0 };
    let flags = r.number(1)?;
    let (w, h, count) = (r.number(1)? as usize, r.number(1)? as usize, r.number(4)? as usize + 1);
    if w == 0 || h == 0 || count > 1 << 16 {
        return None;
    }
    let all = if flags & 1 != 0 {
        fax(r.rest(), w * count, h)?.0
    } else {
        let template = (flags >> 1 & 3) as usize;
        let moved = [(-(w as i64), 0), (-3, -1), (2, -2), (-2, -2)];
        generic(&mut Arith::new(r.rest()), &mut contexts(template), w * count, h, &Generic { template, typical: false, moved: &moved, skip: None })?
    };
    Some((0..count).map(|i| all.cut(i * w, w)).collect())
}

fn halftone(data: &[u8], w: usize, h: usize, patterns: &[Map]) -> Option<Map> {
    let mut r = Reader { data, at: 0 };
    let flags = r.number(1)?;
    let (gw, gh) = (r.number(4)? as usize, r.number(4)? as usize);
    let (gx, gy) = (r.number(4)? as i32 as i64, r.number(4)? as i32 as i64);
    let (rx, ry) = (r.number(2)? as i64, r.number(2)? as i64);
    let one = patterns.first()?;
    let bits = bits_for(patterns.len());
    gw.checked_mul(gh).filter(|n| *n <= MOST / 8)?;
    let mut m = Map::new(w, h, (flags >> 7 & 1) as u8)?;
    let place = |i: usize, j: usize| ((gx + j as i64 * ry + i as i64 * rx) >> 8, (gy + j as i64 * rx - i as i64 * ry) >> 8);
    let mut skip = None;
    if flags & 8 != 0 {
        let mut s = Map::new(gw, gh, 0)?;
        for (k, p) in s.px.iter_mut().enumerate() {
            let (x, y) = place(k % gw, k / gw);
            *p = (x + one.w as i64 <= 0 || x >= w as i64 || y + one.h as i64 <= 0 || y >= h as i64) as u8;
        }
        skip = Some(s);
    }
    // The greys, a bit of each at a time from the highest, each told by how it differs from the last.
    let template = (flags >> 1 & 3) as usize;
    let moved = [(if template <= 1 { 3 } else { 2 }, -1), (-3, -1), (2, -2), (-2, -2)];
    let (mut d, mut cx, mut rest) = (Arith::new(r.rest()), contexts(template), r.rest());
    let (mut grey, mut last) = (vec![0usize; gw * gh], vec![0u8; gw * gh]);
    for _ in 0..bits {
        let plane = if flags & 1 != 0 {
            let (plane, took) = fax(rest, gw, gh)?;
            rest = &rest[took..];
            plane
        } else {
            generic(&mut d, &mut cx, gw, gh, &Generic { template, typical: false, moved: &moved, skip: skip.as_ref() })?
        };
        for ((g, l), p) in grey.iter_mut().zip(&mut last).zip(&plane.px) {
            *l ^= p;
            *g = *g << 1 | *l as usize;
        }
    }
    let mut painted = 0usize;
    for (k, g) in grey.iter().enumerate() {
        let (x, y) = place(k % gw, k / gw);
        painted += one.px.len();
        if painted > MOST * 4 {
            return None;
        }
        m.put(patterns.get(*g).unwrap_or(one), x, y, (flags >> 4 & 7) as u8);
    }
    Some(m)
}

// ───────────────────────── the pieces of a file (7.2) ─────────────────────────

enum Kept {
    Symbols(Symbols),
    Patterns(Vec<Map>),
    Table(Huffman),
    Region(Map),
}

/// Unpack to rows of bits, a nought for black. `shared` is what the pictures of a document have in
/// common. What cannot be read is left out; nothing at all gives none.
pub fn decode(data: &[u8], shared: &[u8], w: usize, h: usize) -> Option<Vec<u8>> {
    let mut page = Map::new(w, h, 0)?;
    let mut kept: Vec<(u32, Kept)> = Vec::new();
    let mut any = false;
    for part in [shared, data] {
        let mut r = Reader { data: part, at: 0 };
        while let Some((number, kind, refers, long)) = header(&mut r) {
            let body = r.rest();
            let body = &body[..body.len().min(long as usize)];
            r.at += body.len();
            any |= segment(number, kind, &refers, body, &mut page, &mut kept).is_some();
            if kind == 51 {
                break;
            }
        }
    }
    any.then(|| {
        let mut out = vec![0u8; w.div_ceil(8) * h];
        for (row, line) in out.chunks_mut(w.div_ceil(8)).zip(page.px.chunks(w)) {
            line.iter().enumerate().for_each(|(x, p)| row[x / 8] |= (1 - p) << (7 - x % 8));
        }
        out
    })
}

/// A segment's number, its kind, those it refers to, and how long it is.
fn header(r: &mut Reader) -> Option<(u32, u8, Vec<u32>, u32)> {
    let number = r.number(4)?;
    let flags = r.number(1)?;
    let mut count = r.number(1)? >> 5;
    if count == 7 {
        r.at -= 1;
        count = r.number(4)? & 0x1FFF_FFFF;
        r.at += (count as usize + 1).div_ceil(8);
    }
    let size = if number <= 256 { 1 } else if number <= 65536 { 2 } else { 4 };
    if count as usize * size > r.rest().len() {
        return None;
    }
    let refers = (0..count).map(|_| r.number(size)).collect::<Option<Vec<u32>>>()?;
    r.number(if flags & 64 != 0 { 4 } else { 1 })?;
    Some((number, flags as u8 & 63, refers, r.number(4)?))
}

/// The Huffman tables among what a segment refers to, in that order.
fn tables<'k>(kept: &'k [(u32, Kept)], refers: &[u32]) -> Vec<&'k Huffman> {
    refers.iter().filter_map(|n| kept.iter().find(|k| k.0 == *n)).filter_map(|k| if let Kept::Table(t) = &k.1 { Some(t) } else { None }).collect()
}

fn segment(number: u32, kind: u8, refers: &[u32], body: &[u8], page: &mut Map, kept: &mut Vec<(u32, Kept)>) -> Option<()> {
    let named = |kept: &Vec<(u32, Kept)>| -> Vec<usize> { refers.iter().filter_map(|n| kept.iter().position(|k| k.0 == *n)).collect() };
    let made = match kind {
        0 => {
            let before = named(kept);
            let before: Vec<&Symbols> = before.iter().filter_map(|&i| if let Kept::Symbols(s) = &kept[i].1 { Some(s) } else { None }).collect();
            Kept::Symbols(symbol_dict(body, &before, &tables(kept, refers))?)
        }
        16 => Kept::Patterns(pattern_dict(body)?),
        53 => Kept::Table(Huffman::segment(body)?),
        // The page itself: what it is filled with.
        48 => {
            if body.get(16)? & 4 != 0 {
                page.px.fill(1);
            }
            return Some(());
        }
        4 | 6 | 7 | 20 | 22 | 23 | 36 | 38 | 39 | 40 | 42 | 43 => {
            let mut r = Reader { data: body, at: 0 };
            let (w, h) = (r.number(4)? as usize, r.number(4)? as usize);
            let (x, y, how) = (r.number(4)? as i32 as i64, r.number(4)? as i32 as i64, r.number(1)? as u8 & 7);
            Map::new(w, h, 0).filter(|_| w > 0 && h > 0)?;
            let near = named(kept);
            let made = match kind {
                4..=7 => {
                    let symbols: Vec<&Map> = near.iter().filter_map(|&i| if let Kept::Symbols(s) = &kept[i].1 { Some(&s.all) } else { None }).flatten().collect();
                    text_region(r.rest(), w, h, &symbols, &tables(kept, refers))?
                }
                20..=23 => halftone(r.rest(), w, h, near.iter().find_map(|&i| if let Kept::Patterns(p) = &kept[i].1 { Some(p) } else { None })?)?,
                36..=39 => {
                    let flags = r.number(1)?;
                    if flags & 1 != 0 {
                        fax(r.rest(), w, h)?.0
                    } else {
                        let template = (flags >> 1 & 3) as usize;
                        let moved = r.places(if template == 0 { 4 } else { 1 })?;
                        generic(&mut Arith::new(r.rest()), &mut contexts(template), w, h, &Generic { template, typical: flags & 8 != 0, moved: &moved, skip: None })?
                    }
                }
                _ => {
                    let flags = r.number(1)?;
                    let template = (flags & 1) as usize;
                    let moved = r.places(if template == 0 { 2 } else { 0 })?;
                    // From a region made for it, or from what is on the page already.
                    let from = near.iter().find_map(|&i| if let Kept::Region(m) = &kept[i].1 { Some((m, (0, 0))) } else { None }).unwrap_or((&*page, (-x, -y)));
                    refined(&mut Arith::new(r.rest()), &mut vec![0; 1 << 13], w, h, from.0, from.1, template, flags & 2 != 0, &moved)?
                }
            };
            // Those for others to use are not put on the page.
            if matches!(kind, 4 | 20 | 36 | 40) {
                Kept::Region(made)
            } else {
                page.put(&made, x, y, how);
                return Some(());
            }
        }
        _ => return None,
    };
    kept.push((number, made));
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 61;
    const H: usize = 33;
    /// The sum of the picture that most of these hold: a disc with lines over it.
    const SAME: u64 = 0x702de5c32dcddd43;
    /// Pictures of 61 by 33 written by encoders made for this, what they have in common, and the
    /// sums (FNV) of the rows that MuPDF makes of them. (Of "refined 1 1" it makes something else: it
    /// starts from another context than the standard has it.)
    #[rustfmt::skip]
    const PICTURES: &[(&str, &str, &str, u64)] = &[
        ("generic 0 0", "00000001300001000000130000003d000000210000000000000000000000000000022600010000005c0000003d000000210000000000000000000003fffdff02fefefed24b90748194a882920351e5ccf586868d584610807e5e85d9511d61cdb655767fde8a876d852e07a85ceedcb5514e0388dfbc2f6ec586c01b9a86d08b0a807bffac", "", SAME),
        ("generic 0 1", "00000001300001000000130000003d000000210000000000000000000000000000022600010000005c0000003d000000210000000000000000000803fffdff02fefefe514a10748507b63e1d5a1172e68b93b0e5f2a289b7a7bc0b688843438a87f7adea097647174683f6585f0cff0395f2546b696f7cc857dc8d92c97d351f2fc31bffac", "", SAME),
        ("generic 1 0", "00000001300001000000130000003d000000210000000000000000000000000000022600010000004f0000003d000000210000000000000000000203ffcd9581502e829c36096ccb1a755b28bd3da4dd939094c6bb6250938f25b6c7d2aa80177ea75fe3d09f98e1e26402b3e0f8006dae25c8114d6fffac", "", SAME),
        ("generic 1 1", "00000001300001000000130000003d000000210000000000000000000000000000022600010000004f0000003d000000210000000000000000000a03ff4c9401503143ae7b0bb302c679efe9abeed6d29402375147d4c1e35df2266f49b22d626c8a6ebd96ec1b2edb871fd4d72b9f05ed316e16f6bfffac", "", SAME),
        ("generic 2 0", "00000001300001000000130000003d000000210000000000000000000000000000022600010000004c0000003d000000210000000000000000000402ffc42a4222a9fa8717c560f16979931c61e972d6602700d2470eea40b28ecc1ebc25cd9492e2836016c681eab729ad7bf70036687ca52affac", "", SAME),
        ("generic 2 1", "00000001300001000000130000003d000000210000000000000000000000000000022600010000004c0000003d000000210000000000000000000c02ff4328c222ddfb89e25bcc1e13a802afe0a66fcbe736fa97609019754e297bccaf6e073dbded3d812b7a670af4e5c5d48fd358a80af8efffac", "", SAME),
        ("generic 3 0", "00000001300001000000130000003d00000021000000000000000000000000000002260001000000500000003d000000210000000000000000000602ffd24b9074819da9373dd15d17e2e8efb14ce9058f690f6aadf3646b297662fa218148c3e6e57aea813ebe0e7b9fed834c89eaf1d0cc10b6aea97fffac", "", SAME),
        ("generic 3 1", "00000001300001000000130000003d00000021000000000000000000000000000002260001000000500000003d000000210000000000000000000e02ff514a1074853cb73db6645750af7c397caa3afb9b254870a2dfadd7f858cf09e05b7070870ab23e11038b5c8c642a46c2d77e1b7416d04545f67fffac", "", SAME),
        ("generic moved", "00000001300001000000130000003d00000021000000000000000000000000000002260001000000630000003d0000002100000000000000000000fbff04fe02fefefdd24b907480ce2bd7b17130af640b5bdb7093bbaf4c7fb2a241e11d809a84bd380fcae3a0b79830dcf68d2187e9d1bf091d1dbf6e981eeaef1e472af0657b26a463732e29c8ef27ffac", "", SAME),
        ("fax", "00000001300001000000130000003d00000021000000000000000000000000000002260001000000be0000003d000000210000000000000000000126a8d48d48d4a210421042104308210821082193505af388d40b91d1a94208422876104308210826c20862104298410c208708218410a610430821c2086104362128410a8410c208708218410e104308215082188453c20861042d0410c208708218410e1042a1042e2104c208682086104341043082108a841043108216820861042184104308210608208610428aa82184108410841084a104210421042104308210821082108218008008", "", SAME),
        ("refined 0 0", "00000001300001000000130000003d000000210000000000000000000000000000022600010000008c0000003d000000210000000000000000000003fffdff02fefefe8d8d16c5e1d60c3f3fd3694da4a5fbeeb09569423a4ee82fc3b9a04b579ee8678b609b845742ef27608b9cbef9c50f32cebb816f889f16fc6437a3376d73402a48f4c292977802a98d261a5929426e54ba6b74e20798617f70fcd1ff59f4611a6c14f27959d86c5a0145e75b89a442afffac000000032a00010000004d0000003d0000002100000000000000000400ffffffffb15a6160175073d89f9284c13349a9f5fd6963d0764daf0435ef5075be8f8e7d86a68eba90331d6cf7f6e05a2722c4882ff5bd4057ffac", "", SAME),
        ("refined 0 1", "00000001300001000000130000003d000000210000000000000000000000000000022600010000008c0000003d000000210000000000000000000003fffdff02fefefe8d8d16c5e1d60c3f3fd3694da4a5fbeeb09569423a4ee82fc3b9a04b579ee8678b609b845742ef27608b9cbef9c50f32cebb816f889f16fc6437a3376d73402a48f4c292977802a98d261a5929426e54ba6b74e20798617f70fcd1ff59f4611a6c14f27959d86c5a0145e75b89a442afffac000000032a0001000000500000003d0000002100000000000000000402ffffffff3057bb435175c0c13ea85cbada4394e03f576990b407650122c317b7a07239341596e5d1ab8052ae48a09eea5ace2d3efb77ed0b78047d7fffac", "", SAME),
        ("refined 1 0", "00000001300001000000130000003d000000210000000000000000000000000000022600010000008c0000003d000000210000000000000000000003fffdff02fefefe8d8d16c5e1d60c3f3fd3694da4a5fbeeb09569423a4ee82fc3b9a04b579ee8678b609b845742ef27608b9cbef9c50f32cebb816f889f16fc6437a3376d73402a48f4c292977802a98d261a5929426e54ba6b74e20798617f70fcd1ff59f4611a6c14f27959d86c5a0145e75b89a442afffac000000032a0001000000400000003d0000002100000000000000000401b15a614026008634e17206b8be03897ce6722a796f1b9b4ae914ad5414f9b48c6c21b7ce623d8409d7bb443fffac", "", SAME),
        ("refined 1 1", "00000001300001000000130000003d000000210000000000000000000000000000022600010000008c0000003d000000210000000000000000000003fffdff02fefefe8d8d16c5e1d60c3f3fd3694da4a5fbeeb09569423a4ee82fc3b9a04b579ee8678b609b845742ef27608b9cbef9c50f32cebb816f889f16fc6437a3376d73402a48f4c292977802a98d261a5929426e54ba6b74e20798617f70fcd1ff59f4611a6c14f27959d86c5a0145e75b89a442afffac000000032a0001000000440000003d00000021000000000000000004033057bb2a5e4ec0c06efb0a316b2603758900abe162e4a744d0a71ecc592659377ee0fdf9988144ed5723adb0c364f557ffac", "", SAME),
        ("text 0 0", "00000001300001000000130000003d0000002100000000000000000000000000000306200201000000230000003d000000210000000000000000000c0800000006a29bf37fec90837e157fffac", "0000000200000100000024000003fffdff02fefefe0000000300000003554793223fc2e6daf54ef007d625237fffac", 0xe3c53e2e28942f74),
        ("text 0 1", "00000001300001000000130000003d0000002100000000000000000000000000000306200201000000230000003d000000210000000000000000000c4800000006a29bddbee0afff1edfbfffac", "0000000200000100000024000003fffdff02fefefe0000000300000003554793223fc2e6daf54ef007d625237fffac", 0x478af9cbfcd78f78),
        ("text 1 0", "00000001300001000000130000003d0000002100000000000000000000000000000306200201000000230000003d00000021000000000000000000781800000006a29bca38dfc4782196ddffac", "000000020000010000001e040003ff0000000300000003554799a26586db7de69dd8ab18a5237fffac", 0x95b3328963072920),
        ("text 1 1", "00000001300001000000130000003d0000002100000000000000000000000000000306200201000000230000003d00000021000000000000000000785800000006a29bc787821942510658ffac", "000000020000010000001e040003ff0000000300000003554799a26586db7de69dd8ab18a5237fffac", 0x478af9cbfcd78f78),
        ("text 2 0", "00000001300001000000130000003d0000002100000000000000000000000000000306200201000000230000003d00000021000000000000000000782800000006a29bca38dfc4782196ddffac", "000000020000010000001d080002ff00000003000000035547a86b3b4baa98b84ad8b8c512bfffac", 0xe3c53e2e28942f74),
        ("text 2 1", "00000001300001000000130000003d0000002100000000000000000000000000000306200201000000230000003d00000021000000000000000000786800000006a29bc787821942510658ffac", "000000020000010000001d080002ff00000003000000035547a86b3b4baa98b84ad8b8c512bfffac", 0x9b6085375ad943fc),
        ("text 3 0", "00000001300001000000130000003d0000002100000000000000000000000000000306200201000000230000003d00000021000000000000000000793800000006a29bca38dfc4782196ddffac", "000000020000010000001d0c0002ff000000030000000355479321e6bff37890ab4b712a67f7ffac", 0x55e77088c4826ce0),
        ("text 3 1", "00000001300001000000130000003d0000002100000000000000000000000000000306200201000000230000003d00000021000000000000000000797800000006a29bc787821942510658ffac", "000000020000010000001d0c0002ff000000030000000355479321e6bff37890ab4b712a67f7ffac", 0x2dcc560305ead25c),
        ("text refined 0", "00000001300001000000130000003d0000002100000000000000000000000000000306200201000000280000003d000000210000000000000000000012ffffffff00000002a00285ef6249d070d4daafffac", "0000000200000100000024000003fffdff02fefefe0000000300000003554793223fc2e6daf54ef007d625237fffac", 0xd65bca70c34ac5b6),
        ("text refined 1", "00000001300001000000130000003d0000002100000000000000000000000000000306200201000000240000003d00000021000000000000000000801200000002a00285ef6249d070d822c7ffac", "0000000200000100000024000003fffdff02fefefe0000000300000003554793223fc2e6daf54ef007d625237fffac", 0xd65bca70c34ac5b6),
        ("symbols of symbols", "00000001300001000000130000003d000000210000000000000000000000000000030020020100000028000203fffdff02fefefeffffffff00000005000000024fe9c259c90cb8771a547396abbb4513ffac00000004062003010000001e0000003d000000210000000000000000000010000000039fae1ea09dffac", "0000000200000100000024000003fffdff02fefefe0000000300000003554793223fc2e6daf54ef007d625237fffac", 0x2611ff58dec6b209),
        ("greys 0", "00000001300001000000130000003d0000002100000000000000000000000000000210000100000019000404000000085728fcdcb2809f6f340d3528afaa174fffac0000000316200201000000450000003d00000021000000000000000000000000000c00000007000002000000010004000080754a5cf13fd13c6ae516151d7e6233c4bf8cc2d0b7da9db12389c8c28bffac", "", 0xfe3e352f87bc0aa6),
        ("greys 2", "00000001300001000000130000003d0000002100000000000000000000000000000210000100000019040404000000085556d4186cc57a7a042c057f716b7dcfffac00000003162002010000003e0000003d00000021000000000000000000040000000c00000007000002000000010004000080755c73a164b4e8875b9d322da55efed3c6b2e984ac9fffac", "", 0xfe3e352f87bc0aa6),
        // By Huffman codes. PDFium makes the same of every one of these, and MuPDF of those with neither
        // refined symbols nor tables of their own: the others it does not read.
        ("huffman fax", "00000000300001000000130000003d0000002100000000000000000000000000000306200201000000390000003d00000021000000000000000000001115400000000800110000000000000000000000000000000180401109d50b3e17ff04ef3c0114", "000000020000000000005900010000000500000005ebcb5fc16026a6616547365f4e77fe111d24dc6b7f2a34ffc4591f4bcf98f1e3dcf8ff0c002e8c22e8ba5c52492e924942237492d249250c124925d24925c52492e9249749249714924b8422c00140", 0x2bba912a6bb48c73),
        ("huffman plain 0 0", "00000000300001000000130000003d00000021000000000000000000000000000003062002010000003b0000003d0000002100000000000000000000091555000000080202000000000000000000000000000020018065897563b7ab8cafdfa48ea9591800", "000000020000000000004700150000000500000005ebcb5f00f880008887e089c660894c30fb6c308a2c308ff6608c17e0fc1000dcf8fc00224920922124fe49fc9221242249209221242249209223ff0140", 0x8795d8ce0255c58d),
        ("huffman plain 0 1", "00000000300001000000130000003d0000002100000000000000000000000000000306200201000000390000003d0000002100000000000000000001491569000000070202000000000000000000000000000020018065856dccd6e580d97dcaf97e72", "000000020000000000004700150000000500000005ebcb5f00f880008887e089c660894c30fb6c308a2c308ff6608c17e0fc1000dcf8fc00224920922124fe49fc9221242249209221242249209223ff0140", 0x123b8b61ea81358),
        ("huffman plain 1 0", "00000000300001000000130000003d00000021000000000000000000000000000003062002010000003a0000003d000000210000000000000000000019155500000008020200000000000000000000000000002001802c4bab1dbd5c657efd24754ac8c0", "000000020000000000004700150000000500000005ebcb5f00f880008887e089c660894c30fb6c308a2c308ff6608c17e0fc1000dcf8fc00224920922124fe49fc9221242249209221242249209223ff0140", 0x2bba912a6bb48c73),
        ("huffman plain 1 1", "00000000300001000000130000003d0000002100000000000000000000000000000306200201000000390000003d0000002100000000000000000001591569000000070202000000000000000000000000000020018065856dccd6e580d97dcaf97e72", "000000020000000000004700150000000500000005ebcb5f00f880008887e089c660894c30fb6c308a2c308ff6608c17e0fc1000dcf8fc00224920922124fe49fc9221242249209221242249209223ff0140", 0x123b8b61ea81358),
        ("huffman plain 2 0", "00000000300001000000130000003d00000021000000000000000000000000000003062002010000003b0000003d0000002100000000000000000000291555000000080202000000000000000000000000000020018065897563b7ab8cafdfa48ea9591800", "000000020000000000004700150000000500000005ebcb5f00f880008887e089c660894c30fb6c308a2c308ff6608c17e0fc1000dcf8fc00224920922124fe49fc9221242249209221242249209223ff0140", 0x8795d8ce0255c58d),
        ("huffman plain 2 1", "00000000300001000000130000003d0000002100000000000000000000000000000306200201000000390000003d0000002100000000000000000001691569000000070202000000000000000000000000000020018065856dccd6e580d97dcaf97e72", "000000020000000000004700150000000500000005ebcb5f00f880008887e089c660894c30fb6c308a2c308ff6608c17e0fc1000dcf8fc00224920922124fe49fc9221242249209221242249209223ff0140", 0x879d6bf36ead8c60),
        ("huffman plain 3 0", "00000000300001000000130000003d00000021000000000000000000000000000003062002010000003a0000003d000000210000000000000000000039155500000008020200000000000000000000000000002001802c4bab1dbd5c657efd24754ac8c0", "000000020000000000004700150000000500000005ebcb5f00f880008887e089c660894c30fb6c308a2c308ff6608c17e0fc1000dcf8fc00224920922124fe49fc9221242249209221242249209223ff0140", 0x2bba912a6bb48c73),
        ("huffman plain 3 1", "00000000300001000000130000003d0000002100000000000000000000000000000306200201000000390000003d0000002100000000000000000001791569000000070202000000000000000000000000000020018065856dccd6e580d97dcaf97e72", "000000020000000000004700150000000500000005ebcb5f00f880008887e089c660894c30fb6c308a2c308ff6608c17e0fc1000dcf8fc00224920922124fe49fc9221242249209221242249209223ff0140", 0x879d6bf36ead8c60),
        ("huffman own tables", "00000000300001000000130000003d00000021000000000000000000000000000009068008070504010000003b0000003d000000210000000000000000007711157f000000080011000000000000000000000000000000018028ca2ad476b8f40f00000000b4605c", "000000043500000000000e37000000000000000e2122230330000000053500000000000e37fffffff8000000183313344430000000063500000000000c360000000000000040152533000000073500000000000c36ffffffff000000431226330000000800600405060000000056007d00000005000000059a90e6c026a6616547365f4e77fe111d24dc6b7f2a34ffc4591f4bcf98f1e3564d202e8c22e8ba5c52492e924942237492d249250c124925d24925c52492e9249749249714924b8422c00140", 0x5cde2d04bdf92114),
        ("huffman text refined 0", "00000000300001000000130000003d0000002100000000000000000000000000000306200201000000610000003d0000002100000000000000000000130000ffffffff0000000800110000000000000000000000000000000180401084f6d940b5641619c0df7642ffac32163e17ff050094d34efbf61bb87fffac823bd9440000865ff3da7fffac780224", "000000020000000000006400010000000500000005ebcbf48026a72a3ff1ca8ffc6074fd6030bd3c205ade9e85cacf8b75fd4091cb3be937feda58e3c073fd002ebf840f0c17ffff77fe1226a8ba2e9452492a492549249452492a492549249452492a4925492494524928422f0140", 0x779eecb973266cff),
        ("huffman text refined 1", "00000000300001000000130000003d00000021000000000000000000000000000003062002010000005c0000003d00000021000000000000000000801315400000000800110000000000000000000000000000000180401084edb540b81a1d93bbc00cc3ffac32163e17ff05008a80a1132729cf7fffac823bdc81c00da46bd127ffac780224", "000000020000000000006400010000000500000005ebcbf48026a72a3ff1ca8ffc6074fd6030bd3c205ade9e85cacf8b75fd4091cb3be937feda58e3c073fd002ebf840f0c17ffff77fe1226a8ba2e9452492a492549249452492a492549249452492a4925492494524928422f0140", 0x779eecb973266cff),
        ("huffman refined own tables", "00000000300001000000130000003d00000021000000000000000000000000000009068008050506010000004b0000003d00000021000000000000000000001375c0ffffffff0000000800110000000000000000000000000000000180401084b5449ca0fd3dbf5ffeaef9fbffac838f85ffa08ef1e00890", "000000043500000000000e37000000000000000e2122230330000000053500000000000e37fffffff8000000183313344430000000063500000000000c360000000000000040152533000000073500000000000c36ffffffff00000043122633000000080000000000006400010000000500000005ebcbf48026a72a3ff1ca8ffc6074fd6030bd3c205ade9e85cacf8b75fd4091cb3be937feda58e3c073fd002ebf840f0c17ffff77fe1226a8ba2e9452492a492549249452492a492549249452492a4925492494524928422f0140", 0xe808a219a29e6c36),
        ("huffman symbols of symbols 0", "00000000300001000000130000003d00000021000000000000000000000000000004002002010000003a0003ffffffff0000000400000003edd42294fde413e34b9a577fffacea20001d1d5a901162bc7db52f7fffac7f760d0c44faa4cfffacfc2118c00000000506200401000000350000003d0000002100000000000000000000111540000000060010000000000000000000000000000010044009d30642bdf3f5e84a", "000000020000000000006400010000000500000005ebcbf48026a72a3ff1ca8ffc6074fd6030bd3c205ade9e85cacf8b75fd4091cb3be937feda58e3c073fd002ebf840f0c17ffff77fe1226a8ba2e9452492a492549249452492a492549249452492a4925492494524928422f0140", 0xd27325227488dbb6),
        ("huffman symbols of symbols 1", "00000000300001000000130000003d00000021000000000000000000000000000004002002010000003310030000000400000003edd42292f5852843c9b807ffacea20001d1d5a8025cd165d3d87ffac7f760d0a55daafffacfc2118c00000000506200401000000350000003d0000002100000000000000000000111540000000060010000000000000000000000000000010044009d30642bdf3f5e84a", "000000020000000000006400010000000500000005ebcbf48026a72a3ff1ca8ffc6074fd6030bd3c205ade9e85cacf8b75fd4091cb3be937feda58e3c073fd002ebf840f0c17ffff77fe1226a8ba2e9452492a492549249452492a492549249452492a4925492494524928422f0140", 0xd27325227488dbb6),
    ];

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len() / 2).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap()).collect()
    }

    fn sum(rows: &[u8]) -> u64 {
        rows.iter().fold(0xcbf2_9ce4_8422_2325, |v, b| (v ^ *b as u64).wrapping_mul(0x100_0000_01b3))
    }

    #[test]
    fn pictures_told_in_every_way_are_read() {
        // T.88: 6.2 (pixels, by each template), 6.3 (refined), 6.4 and 6.5 (symbols), 6.6 and 6.7 (greys).
        let mut rows = vec![0u8; W.div_ceil(8) * H];
        for (y, x) in (0..H).flat_map(|y| (0..W).map(move |x| (y, x))) {
            let black = (x as i32 - 30).pow(2) + (y as i32 - 16).pow(2) < 150 || (x + 2 * y) % 17 == 0 || (3..6).contains(&y);
            rows[y * W.div_ceil(8) + x / 8] |= (!black as u8) << (7 - x % 8);
        }
        assert_eq!(sum(&rows), SAME);
        for (name, data, shared, want) in PICTURES {
            let got = decode(&unhex(data), &unhex(shared), W, H).unwrap_or_else(|| panic!("{name} is not read"));
            assert_eq!(sum(&got), *want, "{name}");
        }
    }

    #[test]
    fn damaged_pictures_end() {
        for (_, data, shared, _) in PICTURES {
            let (data, shared) = (unhex(data), unhex(shared));
            for i in (0..data.len()).step_by(3) {
                decode(&data[..i], &shared, W, H);
                let mut bad = data.clone();
                bad[i] ^= 0xA5;
                decode(&bad, &shared, W, H);
            }
            for i in (0..shared.len()).step_by(3) {
                let mut bad = shared.clone();
                bad[i] ^= 0xFF;
                decode(&data, &bad, W, H);
            }
        }
        // Five symbols that are nothing wide and two thousand million high, put down again and again.
        let tall = unhex("000000020000000000005900010000000500000005ffcb5fc160ffa6616547365f4e77fe111d24dc6b7f2a34ffc4591f4bcf98f1e3dcf8ff0c002e8c22e8ba5c52492e924942237492d249250c124925d24925c52492e9249749249714924b8422c00140");
        let started = std::time::Instant::now();
        decode(&unhex("00000000300001000000130000003d0000002100000000000000000000000000000306200201000000390000003d00000021000000000000000000001115400000000800110000000000000000000000000000000180401109d50b3e17ff04ef3c0114"), &tall, W, H);
        assert!(started.elapsed().as_secs() < 20);
        assert!(decode(b"nothing of the kind", b"", W, H).is_none());
    }
}
