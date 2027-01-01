//! What the bits of a JPEG 2000 picture stand for: the planes of bits of a block (ITU-T T.800,
//! Annex D) and the wavelet that puts a size of the picture together from two halves (Annex F).

use super::jbig2::Arith;
use super::jpx::Block;

/// Bits one by one; after a byte of ones comes one of seven bits.
pub(super) struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    left: u32,
    /// More was asked for than there is.
    pub over: bool,
}

impl<'a> Bits<'a> {
    pub fn new(data: &'a [u8]) -> Bits<'a> {
        Bits { data, at: 0, left: 0, over: false }
    }

    pub fn one(&mut self) -> bool {
        if self.left == 0 {
            self.left = if self.at > 0 && self.data.get(self.at - 1) == Some(&0xFF) { 7 } else { 8 };
            self.at += 1;
        }
        self.left -= 1;
        match self.data.get(self.at - 1) {
            Some(b) => b >> self.left & 1 == 1,
            None => {
                // Ones, so that whatever is being counted comes to an end.
                self.over = true;
                true
            }
        }
    }

    pub fn take(&mut self, n: u32) -> usize {
        (0..n).fold(0, |v, _| v << 1 | self.one() as usize)
    }

    /// Where the bytes after these start: a byte of ones at the end has another after it.
    pub fn end(&self) -> usize {
        self.at + (self.at > 0 && self.data.get(self.at - 1) == Some(&0xFF)) as usize
    }
}

/// How a run of passes is told: with the arithmetic code, or, for some, as it is.
enum Told<'a> {
    Coded(Arith<'a>),
    Plain(Bits<'a>),
}

/// Of each coefficient: it is not nought; it is below nought; it was dealt with in this plane; it
/// was made finer before.
const KNOWN: u8 = 1;
const MINUS: u8 = 2;
const DEALT: u8 = 4;
const FINER: u8 = 8;

struct Planes {
    w: usize,
    h: usize,
    /// With a border of one all around, so this wide.
    wide: usize,
    flags: Vec<u8>,
    size: Vec<u32>,
    cx: [u8; 19],
    kind: usize,
    causal: bool,
}

/// D.7: where the contexts start; each is a state, times two.
fn first_contexts() -> [u8; 19] {
    let mut cx = [0; 19];
    (cx[0], cx[17], cx[18]) = (4 << 1, 3 << 1, 46 << 1);
    cx
}

impl Planes {
    fn place(&self, x: usize, y: usize) -> usize {
        (y + 1) * self.wide + x + 1
    }

    /// How many of its neighbours are known not to be nought: beside it, above and below, at the corners.
    fn near(&self, i: usize, last: bool) -> (usize, usize, usize) {
        let w = self.wide;
        let f = |i: usize| (self.flags[i] & KNOWN) as usize;
        // Where each four rows are to be read without the next four, those below count for nothing.
        let below = |i: usize| if last && self.causal { 0 } else { f(i) };
        (f(i - 1) + f(i + 1), f(i - w) + below(i + w), f(i - w - 1) + f(i - w + 1) + below(i + w - 1) + below(i + w + 1))
    }

    /// Table D.1.
    fn context(&self, near: (usize, usize, usize)) -> usize {
        let (h, v, d) = if self.kind == 1 { (near.1, near.0, near.2) } else { near };
        if self.kind == 3 {
            return match d {
                0 => (h + v).min(2),
                1 => 3 + (h + v).min(2),
                2 => 6 + (h + v).min(1),
                _ => 8,
            };
        }
        match (h, v, d) {
            (2, ..) => 8,
            (1, 1.., _) => 7,
            (1, 0, 1..) => 6,
            (1, 0, 0) => 5,
            (_, 2, _) => 4,
            (_, 1, _) => 3,
            _ => d.min(2),
        }
    }

    /// It is not nought: from this plane on it has a size, and a sign that its neighbours tell of (D.3.2).
    fn rise(&mut self, x: usize, y: usize, plane: u32, d: &mut Arith) {
        let (i, w) = (self.place(x, y), self.wide);
        let one = |i: usize| match self.flags[i] & (KNOWN | MINUS) {
            KNOWN => 1i32,
            0 => 0,
            _ => -1,
        };
        let below = if y % 4 == 3 && self.causal { 0 } else { one(i + w) };
        let (h, v) = ((one(i - 1) + one(i + 1)).clamp(-1, 1), (one(i - w) + below).clamp(-1, 1));
        // Table D.3: a context, and whether the bit is turned about.
        let (cx, turned) = match (h, v) {
            (1, v) => (12 + v, false),
            (0, 1) => (10, false),
            (0, 0) => (9, false),
            (0, _) => (10, true),
            (_, v) => (12 - v, true),
        };
        let minus = (d.bit(&mut self.cx[cx as usize]) == 1) != turned;
        self.known(x, y, plane, minus);
    }

    fn known(&mut self, x: usize, y: usize, plane: u32, minus: bool) {
        let i = self.place(x, y);
        // What is not known yet stands at the middle of what it can be.
        self.size[y * self.w + x] = 3 << plane >> 1;
        self.flags[i] |= KNOWN | if minus { MINUS } else { 0 };
    }

    fn places(&self) -> impl Iterator<Item = (usize, usize)> + use<> {
        let (w, h) = (self.w, self.h);
        (0..h).step_by(4).flat_map(move |s| (0..w).flat_map(move |x| (s..(s + 4).min(h)).map(move |y| (x, y))))
    }

    /// Those likely to come up now, by their neighbours (D.3.1).
    fn spread(&mut self, plane: u32, told: &mut Told) {
        for (x, y) in self.places() {
            let i = self.place(x, y);
            if self.flags[i] & KNOWN != 0 {
                continue;
            }
            let near = self.near(i, y % 4 == 3);
            if near == (0, 0, 0) {
                continue;
            }
            let c = self.context(near);
            match told {
                Told::Coded(d) => {
                    if d.bit(&mut self.cx[c]) == 1 {
                        self.rise(x, y, plane, d);
                    }
                }
                Told::Plain(b) => {
                    if b.one() {
                        self.known(x, y, plane, b.one());
                    }
                }
            }
            self.flags[i] |= DEALT;
        }
    }

    /// One more bit of those that are known already (D.3.3).
    fn finer(&mut self, plane: u32, told: &mut Told) {
        for (x, y) in self.places() {
            let i = self.place(x, y);
            if self.flags[i] & (KNOWN | DEALT) != KNOWN {
                continue;
            }
            let c = if self.flags[i] & FINER != 0 { 16 } else { 14 + (self.near(i, y % 4 == 3) != (0, 0, 0)) as usize };
            let bit = match told {
                Told::Plain(b) => b.one() as u32,
                Told::Coded(d) => d.bit(&mut self.cx[c]) as u32,
            };
            // The half that stood for what was not known gives way to the bit, and to a smaller half.
            let s = &mut self.size[y * self.w + x];
            *s = (*s >> (plane + 1) << (plane + 1)) | (bit << plane) | (1 << plane >> 1);
            self.flags[i] |= FINER;
        }
    }

    /// All the others, four at once where nothing is near (D.3.4).
    fn others(&mut self, plane: u32, d: &mut Arith) {
        let (w, h) = (self.w, self.h);
        for (s, x) in (0..h).step_by(4).flat_map(|s| (0..w).map(move |x| (s, x))) {
            let mut y = s;
            let mut risen = None;
            let quiet = |p: &Planes, y: usize| {
                let i = p.place(x, y);
                p.flags[i] & (KNOWN | DEALT) == 0 && p.near(i, y % 4 == 3) == (0, 0, 0)
            };
            if s + 4 <= h && (s..s + 4).all(|y| quiet(self, y)) {
                if d.bit(&mut self.cx[17]) == 0 {
                    continue;
                }
                y = s + (d.bit(&mut self.cx[18]) << 1);
                y += d.bit(&mut self.cx[18]);
                risen = Some(y);
            }
            while y < (s + 4).min(h) {
                let i = self.place(x, y);
                if self.flags[i] & (KNOWN | DEALT) == 0 {
                    let c = self.context(self.near(i, y % 4 == 3));
                    if risen == Some(y) || d.bit(&mut self.cx[c]) == 1 {
                        self.rise(x, y, plane, d);
                    }
                }
                y += 1;
            }
        }
        self.flags.iter_mut().for_each(|f| *f &= !DEALT);
    }
}

/// Put the numbers of a block of a band where they belong: `out` starts there, in rows `wide` apart.
pub(super) fn block(b: &Block, kind: usize, planes: u32, style: u8, step: f32, out: &mut [f32], wide: usize) {
    let Some(mut plane) = planes.checked_sub(b.blank + 1).filter(|p| *p < 31) else { return };
    let (w, h) = (b.w, b.h);
    let mut p = Planes { w, h, wide: w + 2, flags: vec![0; (w + 2) * (h + 2)], size: vec![0; w * h], cx: first_contexts(), kind, causal: style & 8 != 0 };
    let mut pass = 0usize;
    'runs: for run in &b.runs {
        let plain = style & 1 != 0 && pass >= 10 && (pass - 10) % 3 != 2;
        let mut told = if plain { Told::Plain(Bits::new(&run.bytes)) } else { Told::Coded(Arith::new(&run.bytes)) };
        for _ in 0..run.passes {
            // The first pass is of the third kind.
            match (pass + 2) % 3 {
                0 => p.spread(plane, &mut told),
                1 => p.finer(plane, &mut told),
                _ => {
                    if let Told::Coded(d) = &mut told {
                        p.others(plane, d);
                        if style & 32 != 0 {
                            // Four bits that show whether all is well so far: not looked at.
                            for _ in 0..4 {
                                d.bit(&mut p.cx[18]);
                            }
                        }
                    }
                    if plane == 0 {
                        break 'runs;
                    }
                    plane -= 1;
                }
            }
            if style & 2 != 0 {
                p.cx = first_contexts();
            }
            pass += 1;
        }
    }
    for y in 0..h {
        for x in 0..w {
            let v = p.size[y * w + x] as f32 * step;
            out[y * wide + x] = if p.flags[p.place(x, y)] & MINUS != 0 { -v } else { v };
        }
    }
}

/// Put a row together from its low and high halves, which are laid in turn, the low from `low` (0 or
/// 1) on (F.3). `whole`: with whole numbers, so that nothing is lost.
pub(super) fn join(x: &mut [f32], low: usize, whole: bool) {
    let n = x.len();
    if n == 1 {
        if low == 1 {
            x[0] /= 2.0;
        }
        return;
    }
    // Each is changed by the two beside it; past the ends it is as in a mirror.
    let step = |x: &mut [f32], from: usize, f: &dyn Fn(f32, f32) -> f32| {
        for i in (from..n).step_by(2) {
            let sum = x[if i == 0 { 1 } else { i - 1 }] + x[if i + 1 == n { n - 2 } else { i + 1 }];
            x[i] = f(x[i], sum);
        }
    };
    let high = 1 - low;
    if whole {
        step(x, low, &|v, s| v - ((s + 2.0) / 4.0).floor());
        step(x, high, &|v, s| v + (s / 2.0).floor());
    } else {
        const K: f32 = 1.230_174_1;
        x.iter_mut().enumerate().for_each(|(i, v)| *v *= if i % 2 == low { K } else { 1.0 / K });
        step(x, low, &|v, s| v - 0.443_506_85 * s);
        step(x, high, &|v, s| v - 0.882_911_1 * s);
        step(x, low, &|v, s| v + 0.052_980_12 * s);
        step(x, high, &|v, s| v + 1.586_134_3 * s);
    }
}
