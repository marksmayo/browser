//! Colour profiles (ICC.1:2010), and the calibrated spaces of PDF (PDF 32000-1, 8.6.5), which say
//! the same in fewer words: from the numbers of a device to what the eye sees (XYZ under the light
//! D50), and from there to the red, green and blue of a screen (sRGB).
//!
//! Profiles are read as far as colours are turned *from* them: a curve for grey, curves with a
//! matrix for RGB, and tables of every older and newer kind (`mft1`, `mft2`, `mAB `). What is
//! asked for is how pictures are meant to look (the perceptual intent), with the darkest the
//! profile can give made black: that is what LittleCMS, and so Chrome, does.

use std::cell::OnceCell;

/// A profile longer than this is not read.
pub const LARGEST: usize = 16 << 20;
/// White under the light D50, which everything between two devices is told in.
const D50: [f32; 3] = [0.9642, 1.0, 0.8249];
/// From there to the light of red, green and blue on a screen.
const TO_SCREEN: [[f32; 3]; 3] = [[3.133_856, -1.616_866_7, -0.490_614_6], [-0.978_768_4, 1.916_141_5, 0.033_454], [0.071_945_3, -0.228_991_4, 1.405_242_7]];

fn times(m: &[[f32; 3]; 3], v: [f32; 3]) -> [f32; 3] {
    m.map(|r| r[0] * v[0] + r[1] * v[1] + r[2] * v[2])
}

/// How bright a light is, as the number a screen is given for it.
fn encoded(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.003_130_8 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

/// XYZ under D50 as red, green and blue from 0 to 1.
pub fn screen(xyz: [f32; 3]) -> [f32; 3] {
    times(&TO_SCREEN, xyz).map(encoded)
}

/// L*, a* and b* as XYZ under D50.
pub fn from_lab(l: f32, a: f32, b: f32) -> [f32; 3] {
    let fy = (l + 16.0) / 116.0;
    let g = |t: f32| if t > 6.0 / 29.0 { t * t * t } else { 3.0 * (6.0f32 / 29.0).powi(2) * (t - 4.0 / 29.0) };
    [g(fy + a / 500.0) * D50[0], g(fy), g(fy - b / 200.0) * D50[2]]
}

/// A curve from 0..1 to 0..1 (10.5 and 10.15).
enum Curve {
    Same,
    Table(Vec<u16>),
    /// Which formula, and its numbers: g a b c d e f.
    Formula(u16, [f32; 7]),
}

impl Curve {
    /// Read one, and how many bytes it takes.
    fn read(d: &[u8]) -> Option<(Curve, usize)> {
        match d.get(..4)? {
            b"curv" => {
                let n = long(d, 8)? as usize;
                let end = n.checked_mul(2)?.checked_add(12)?;
                let all = d.get(12..end)?;
                let curve = match n {
                    0 => Curve::Same,
                    // A power, in 256ths.
                    1 => Curve::power(short(all, 0)? as f32 / 256.0),
                    _ => Curve::Table(all.chunks_exact(2).map(|b| u16::from_be_bytes([b[0], b[1]])).collect()),
                };
                Some((curve, end))
            }
            b"para" => {
                let kind = short(d, 8)?;
                let n = *[1, 3, 4, 5, 7].get(kind as usize)?;
                let mut p = [0.0; 7];
                for (i, v) in p[..n].iter_mut().enumerate() {
                    *v = fixed(d, 12 + i * 4)?;
                }
                Some((Curve::Formula(kind, p), 12 + n * 4))
            }
            _ => None,
        }
    }

    fn power(g: f32) -> Curve {
        if g == 1.0 { Curve::Same } else { Curve::Formula(0, [g, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0]) }
    }

    fn at(&self, x: f32) -> f32 {
        let x = x.clamp(0.0, 1.0);
        let v = match self {
            Curve::Same => x,
            Curve::Table(t) => {
                let p = x * (t.len() - 1) as f32;
                let i = (p as usize).min(t.len() - 1);
                let (a, b) = (t[i] as f32, t[(i + 1).min(t.len() - 1)] as f32);
                (a + (b - a) * (p - i as f32)) / 65535.0
            }
            Curve::Formula(kind, [g, a, b, c, d, e, f]) => {
                let bent = (a * x + b).max(0.0).powf(*g);
                match kind {
                    0 => x.powf(*g),
                    1 => if a * x + b >= 0.0 { bent } else { 0.0 },
                    2 => if a * x + b >= 0.0 { bent + c } else { *c },
                    3 => if x >= *d { bent } else { c * x },
                    _ => if x >= *d { bent + e } else { c * x + f },
                }
            }
        };
        if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 }
    }
}

/// Colours at the crossings of a grid with an axis to each number, three numbers to a crossing.
struct Grid {
    sides: Vec<usize>,
    v: Vec<u16>,
}

impl Grid {
    /// The colour at a place from 0 to 1 along each axis. Along the last three the corners of the
    /// small cube around it are gone along in the order of how far the place is down each (a
    /// tetrahedron); along one before them, straight from one side to the other.
    fn at(&self, x: &[f32]) -> [f32; 3] {
        self.within(x, 0, 0)
    }

    fn within(&self, x: &[f32], axis: usize, base: usize) -> [f32; 3] {
        let n = self.sides.len();
        let place = |k: usize| {
            let p = x[k].clamp(0.0, 1.0) * (self.sides[k] - 1) as f32;
            let i = (p as usize).min(self.sides[k] - 1);
            (i, p - i as f32)
        };
        if n - axis > 3 {
            let step: usize = self.sides[axis + 1..].iter().product();
            let (i, f) = place(axis);
            let a = self.within(x, axis + 1, base + i * step);
            if f <= 0.0 {
                return a;
            }
            let b = self.within(x, axis + 1, base + (i + 1) * step);
            return [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * f);
        }
        let mut down = [(0.0f32, 0usize); 3];
        let (mut at, mut step) = (base, 1);
        for k in (axis..n).rev() {
            let (i, f) = place(k);
            at += i * step;
            // At the last crossing there is no next one, and nothing is left to go.
            down[k - axis] = (f, if f > 0.0 { step } else { 0 });
            step *= self.sides[k];
        }
        down.sort_by(|a, b| b.0.total_cmp(&a.0));
        let get = |i: usize| [0, 1, 2].map(|k| self.v[i * 3 + k] as f32 / 65535.0);
        let mut before = get(at);
        let mut out = before;
        for (f, step) in down.into_iter().take_while(|d| d.1 > 0) {
            at += step;
            let next = get(at);
            (0..3).for_each(|k| out[k] += f * (next[k] - before[k]));
            before = next;
        }
        out
    }
}

enum Stage {
    Curves(Vec<Curve>),
    /// Three rows, then what is added to each.
    Matrix([f32; 12]),
    Grid(Grid),
}

/// What the numbers that come out of a table are.
#[derive(Clone, Copy, PartialEq)]
enum Out {
    Xyz,
    Lab,
    /// Lab as it was written in sixteen bits before version 4.
    OldLab,
}

enum Kind {
    /// The light of a grey; or, if so said, how light it looks.
    Grey(Curve, bool),
    Matrix([Curve; 3], [[f32; 3]; 3]),
    Table(Vec<Stage>, Out),
}

/// What is worked out once for a picture of many pixels.
enum Quick {
    /// The light of every byte there is, the matrix to the screen, and the number for each light.
    Matrix(Box<[[f32; 256]; 3]>, [[f32; 3]; 3], Vec<u8>),
    Grid(Grid),
}

pub struct Profile {
    pub n: usize,
    kind: Kind,
    /// How bright the darkest is, which is to be black.
    black: f32,
    quick: OnceCell<Quick>,
}

fn short(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(d.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

fn long(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(d.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

/// A number in 65536ths.
fn fixed(d: &[u8], at: usize) -> Option<f32> {
    long(d, at).map(|v| v as i32 as f32 / 65536.0)
}

fn xyz(d: &[u8]) -> Option<[f32; 3]> {
    (d.get(..4)? == b"XYZ ").then_some(())?;
    Some([fixed(d, 8)?, fixed(d, 12)?, fixed(d, 16)?])
}

/// The grid of a table, whose sides are `sides` long: `wide` bytes to a number.
fn grid(d: &[u8], sides: Vec<usize>, wide: usize) -> Option<(Grid, usize)> {
    if sides.iter().any(|s| *s == 0) {
        return None;
    }
    let numbers = sides.iter().try_fold(3usize, |n, s| n.checked_mul(*s))?;
    let bytes = numbers.checked_mul(wide)?;
    let all = d.get(..bytes)?;
    let v = if wide == 1 { all.iter().map(|b| *b as u16 * 257).collect() } else { all.chunks_exact(2).map(|b| u16::from_be_bytes([b[0], b[1]])).collect() };
    Some((Grid { sides, v }, bytes))
}

/// A table from the device to XYZ or Lab: its steps, in the order they are taken.
fn table(d: &[u8], n: usize, lab: bool) -> Option<(Vec<Stage>, Out)> {
    if *d.get(8)? as usize != n || *d.get(9)? != 3 {
        return None;
    }
    let mut steps = Vec::new();
    let kind = d.get(..4)?;
    match kind {
        // 10.10 and 10.11: a matrix, a curve to each number, the grid, and a curve to each that comes out.
        b"mft1" | b"mft2" => {
            let wide = if kind == b"mft1" { 1 } else { 2 };
            if n == 3 {
                let mut m = [0.0; 12];
                for (i, v) in m[..9].iter_mut().enumerate() {
                    *v = fixed(d, 12 + i * 4)?;
                }
                if m[..9] != [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0] {
                    steps.push(Stage::Matrix(m));
                }
            }
            let (long_in, long_out, mut at) = if wide == 1 { (256, 256, 48) } else { (short(d, 48)? as usize, short(d, 50)? as usize, 52) };
            if long_in < 2 || long_out < 2 {
                return None;
            }
            let curves = |count: usize, long: usize, at: &mut usize| -> Option<Stage> {
                let all = d.get(*at..*at + count * long * wide)?;
                *at += all.len();
                Some(Stage::Curves(all.chunks_exact(long * wide).map(|c| Curve::Table(if wide == 1 { c.iter().map(|b| *b as u16 * 257).collect() } else { c.chunks_exact(2).map(|b| u16::from_be_bytes([b[0], b[1]])).collect() })).collect()))
            };
            steps.push(curves(n, long_in, &mut at)?);
            let (g, took) = grid(d.get(at..)?, vec![d[10] as usize; n], wide)?;
            steps.push(Stage::Grid(g));
            at += took;
            steps.push(curves(3, long_out, &mut at)?);
            Some((steps, if !lab { Out::Xyz } else if wide == 2 { Out::OldLab } else { Out::Lab }))
        }
        // 10.12: curves, a grid, curves, a matrix, curves; each but the last may be missing.
        b"mAB " => {
            let part = |i: usize| -> Option<Option<&[u8]>> {
                match long(d, 12 + i * 4)? as usize {
                    0 => Some(None),
                    at => Some(Some(d.get(at..)?)),
                }
            };
            let curves = |mut d: &[u8], count: usize| -> Option<Stage> {
                let mut all = Vec::with_capacity(count);
                for _ in 0..count {
                    let (c, took) = Curve::read(d)?;
                    d = d.get(took.next_multiple_of(4)..).unwrap_or(&[]);
                    all.push(c);
                }
                Some(Stage::Curves(all))
            };
            if let Some(a) = part(4)? {
                steps.push(curves(a, n)?);
            }
            match part(3)? {
                Some(g) => {
                    let sides = g.get(..n)?.iter().map(|s| *s as usize).collect();
                    let wide = *g.get(16)? as usize;
                    if !(1..=2).contains(&wide) {
                        return None;
                    }
                    steps.push(Stage::Grid(grid(g.get(20..)?, sides, wide)?.0));
                }
                None if n != 3 => return None,
                None => {}
            }
            if let Some(m) = part(2)? {
                steps.push(curves(m, 3)?);
            }
            if let Some(m) = part(1)? {
                let mut v = [0.0; 12];
                for (i, v) in v.iter_mut().enumerate() {
                    *v = fixed(m, i * 4)?;
                }
                steps.push(Stage::Matrix(v));
            }
            if let Some(b) = part(0)? {
                steps.push(curves(b, 3)?);
            }
            Some((steps, if lab { Out::Lab } else { Out::Xyz }))
        }
        _ => None,
    }
}

impl Profile {
    /// Read a profile for colours of `n` numbers. None if it is broken, or is for something else.
    pub fn read(d: &[u8], n: usize) -> Option<Profile> {
        if d.get(36..40)? != b"acsp" || matches!(&d[12..16], b"link" | b"abst" | b"nmcl") {
            return None;
        }
        let right = match &d[16..20] {
            b"GRAY" => 1,
            b"RGB " => 3,
            b"CMYK" => 4,
            _ => 0,
        };
        let lab = match &d[20..24] {
            b"Lab " => true,
            b"XYZ " => false,
            _ => return None,
        };
        if right != n {
            return None;
        }
        let count = long(d, 128)?.min(256) as usize;
        let tag = |name: &[u8; 4]| {
            let e = (0..count).map(|i| 132 + i * 12).find(|&e| d.get(e..e + 4) == Some(&name[..]))?;
            let (at, size) = (long(d, e + 4)? as usize, long(d, e + 8)? as usize);
            d.get(at..at.checked_add(size)?.min(d.len()))
        };
        let curve = |name| Curve::read(tag(name)?).map(|c| c.0);
        let matrix = || {
            let (r, g, b) = (xyz(tag(b"rXYZ")?)?, xyz(tag(b"gXYZ")?)?, xyz(tag(b"bXYZ")?)?);
            Some(Kind::Matrix([curve(b"rTRC")?, curve(b"gTRC")?, curve(b"bTRC")?], [0, 1, 2].map(|i| [r[i], g[i], b[i]])))
        };
        let plain = match n {
            1 => curve(b"kTRC").map(|c| Kind::Grey(c, lab)),
            3 => matrix(),
            _ => None,
        };
        let simple = plain.is_some();
        // The table for how pictures are meant to look comes first; any other is better than none.
        let kind = [b"A2B0", b"A2B1", b"A2B2"].into_iter().find_map(|name| table(tag(name)?, n, lab)).map(|(steps, out)| Kind::Table(steps, out)).or(plain)?;
        let mut p = Profile { n, kind, black: 0.0, quick: OnceCell::new() };
        // Newer profiles agree on how dark the darkest of a picture is. In others it is that of no
        // light, or of all the ink, if that is not lighter than the middle.
        p.black = if d[8] >= 4 && !simple { 0.003_473_1 } else { p.seen(&[if n == 4 { 1.0 } else { 0.0 }; 4][..n])[1].clamp(0.0, 0.184_2) };
        p.seen(&[0.5; 4][..n]).iter().all(|v| v.is_finite()).then_some(p)
    }

    /// `CalGray` (8.6.5.2) and `CalRGB` (8.6.5.3): powers, and what the whole of each number
    /// is in XYZ under a white of their own.
    pub fn calibrated(white: [f32; 3], powers: &[f32], colours: &[f32]) -> Option<Profile> {
        let good = |v: &f32| v.is_finite() && *v > 1e-3 && *v < 100.0;
        if !white.iter().chain(powers).all(good) || !colours.iter().all(|v| v.is_finite() && v.abs() < 100.0) {
            return None;
        }
        let kind = match (powers, colours) {
            (&[g], _) => Kind::Grey(Curve::power(g), false),
            (&[r, g, b], c) if c.len() == 9 => {
                // From its own white to D50, by way of what the cones of the eye get of each (Bradford).
                const CONES: [[f32; 3]; 3] = [[0.8951, 0.2664, -0.1614], [-0.7502, 1.7135, 0.0367], [0.0389, -0.0685, 1.0296]];
                const BACK: [[f32; 3]; 3] = [[0.986_992_9, -0.147_054_3, 0.159_962_7], [0.432_305_3, 0.518_360_3, 0.049_291_2], [-0.008_528_7, 0.040_042_8, 0.968_486_7]];
                let (from, to) = (times(&CONES, white), times(&CONES, D50));
                if from.iter().any(|v| *v < 1e-3) {
                    return None;
                }
                let moved = |v: [f32; 3]| {
                    let c = times(&CONES, v);
                    times(&BACK, [0, 1, 2].map(|i| c[i] * to[i] / from[i]))
                };
                let (x, y, z) = (moved([c[0], c[1], c[2]]), moved([c[3], c[4], c[5]]), moved([c[6], c[7], c[8]]));
                Kind::Matrix([r, g, b].map(Curve::power), [0, 1, 2].map(|i| [x[i], y[i], z[i]]))
            }
            _ => return None,
        };
        Some(Profile { n: powers.len(), kind, black: 0.0, quick: OnceCell::new() })
    }

    /// What a colour is to the eye: XYZ under D50.
    fn seen(&self, c: &[f32]) -> [f32; 3] {
        match &self.kind {
            Kind::Grey(curve, true) => from_lab(curve.at(c[0]) * 100.0, 0.0, 0.0),
            Kind::Grey(curve, false) => D50.map(|v| v * curve.at(c[0])),
            Kind::Matrix(curves, m) => times(m, [0, 1, 2].map(|i| curves[i].at(c[i]))),
            Kind::Table(steps, out) => {
                let mut v = [0.0f32; 4];
                v[..self.n].copy_from_slice(&c[..self.n]);
                for s in steps {
                    match s {
                        Stage::Curves(all) => v.iter_mut().zip(all).for_each(|(v, c)| *v = c.at(*v)),
                        Stage::Matrix(m) => {
                            let w = [0, 1, 2].map(|r| m[r * 3] * v[0] + m[r * 3 + 1] * v[1] + m[r * 3 + 2] * v[2] + m[9 + r]);
                            v[..3].copy_from_slice(&w);
                        }
                        Stage::Grid(g) => {
                            let w = g.at(&v[..self.n]);
                            v[..3].copy_from_slice(&w);
                        }
                    }
                }
                match out {
                    Out::Xyz => [v[0], v[1], v[2]].map(|v| v * (1.0 + 32767.0 / 32768.0)),
                    Out::Lab => from_lab(v[0] * 100.0, v[1] * 255.0 - 128.0, v[2] * 255.0 - 128.0),
                    Out::OldLab => from_lab(v[0] * 65535.0 / 652.8, v[1] * 65535.0 / 256.0 - 128.0, v[2] * 65535.0 / 256.0 - 128.0),
                }
            }
        }
    }

    /// A colour (each number from 0 to 1) as red, green and blue.
    pub fn rgb(&self, c: &[f32]) -> [f32; 3] {
        let mut all = [0.0; 4];
        all.iter_mut().zip(c).for_each(|(a, v)| *a = if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 });
        let v = self.seen(&all[..self.n]);
        screen([0, 1, 2].map(|i| (v[i] - D50[i] * self.black) / (1.0 - self.black)))
    }

    /// Does it say of every colour what a screen makes of it anyway, near enough that no eye sees it?
    pub fn as_the_screen(&self) -> bool {
        let near = |c: &[f32], want: [f32; 3]| self.rgb(c).iter().zip(want).all(|(a, b)| (a - b).abs() < 0.006);
        let at = |i: usize| (i % 5) as f32 / 4.0;
        match self.n {
            1 => (0..=16).map(|i| i as f32 / 16.0).all(|v| near(&[v], [v; 3])),
            3 => (0..125).map(|i| [at(i), at(i / 5), at(i / 25)]).all(|c| near(&c, c)),
            _ => false,
        }
    }

    /// Get ready for a picture of so many pixels, where that is less work than each by itself.
    pub fn prepare(&self, pixels: usize) -> bool {
        if self.n == 1 {
            return false;
        }
        if self.quick.get().is_some() {
            return true;
        }
        let made = match &self.kind {
            Kind::Matrix(curves, m) if pixels > 1000 => {
                let mut light = Box::new([[0.0; 256]; 3]);
                for (row, c) in light.iter_mut().zip(curves) {
                    row.iter_mut().enumerate().for_each(|(i, v)| *v = c.at(i as f32 / 255.0));
                }
                let mut all = [[0.0; 3]; 3];
                for (r, c) in (0..9).map(|i| (i / 3, i % 3)) {
                    all[r][c] = (0..3).map(|k| TO_SCREEN[r][k] * m[k][c]).sum::<f32>() / (1.0 - self.black);
                }
                Quick::Matrix(light, all, (0..=LIGHTS).map(|i| (encoded(i as f32 / LIGHTS as f32) * 255.0 + 0.5) as u8).collect())
            }
            Kind::Table(..) if pixels > 60_000 => {
                let side = if self.n == 3 { 33 } else { 17usize };
                let all = side.pow(self.n as u32);
                let mut v = Vec::with_capacity(all * 3);
                let mut c = [0.0f32; 4];
                for i in 0..all {
                    let mut rest = i;
                    for k in (0..self.n).rev() {
                        c[k] = (rest % side) as f32 / (side - 1) as f32;
                        rest /= side;
                    }
                    v.extend(self.rgb(&c[..self.n]).map(|v| (v * 65535.0 + 0.5) as u16));
                }
                Quick::Grid(Grid { sides: vec![side; self.n], v })
            }
            _ => return false,
        };
        self.quick.set(made).is_ok()
    }

    /// The colour of a pixel, with what was prepared.
    pub fn quick(&self, c: &[u8]) -> [u8; 3] {
        match self.quick.get() {
            Some(Quick::Matrix(light, m, codes)) => times(m, [light[0][c[0] as usize], light[1][c[1] as usize], light[2][c[2] as usize]]).map(|v| codes[((v - self.black / (1.0 - self.black)).clamp(0.0, 1.0) * LIGHTS as f32 + 0.5) as usize]),
            Some(Quick::Grid(g)) => {
                let mut x = [0.0; 4];
                x.iter_mut().zip(c).for_each(|(x, c)| *x = *c as f32 / 255.0);
                g.at(&x[..self.n]).map(|v| (v * 255.0 + 0.5) as u8)
            }
            None => [0; 3],
        }
    }
}

/// How finely light is told apart when it is looked up.
const LIGHTS: usize = 8192;

#[cfg(test)]
mod tests {
    use super::*;

    /// Profiles made for this, how many numbers they take, and what PDFium (which has LittleCMS do
    /// it) makes of some colours: grey by a power and by how light it looks; a matrix with each kind of
    /// curve; tables of 16 and of 8 bits; and the newer tables, with curves, a matrix and steps of each size.
    #[allow(clippy::type_complexity)]
    #[rustfmt::skip]
    const PROFILES: &[(&[u8], usize, &[(&[u8], [u8; 3])])] = &[
        (include_bytes!("../../tests/pdf/grey.icc"), 1, &[
            (&[0], [0, 0, 0]),
            (&[20], [26, 26, 26]),
            (&[64], [81, 81, 81]),
            (&[128], [146, 146, 146]),
            (&[200], [210, 210, 210]),
            (&[255], [255, 255, 255]),
        ]),
        (include_bytes!("../../tests/pdf/grey-lab.icc"), 1, &[
            (&[0], [0, 0, 0]),
            (&[20], [21, 21, 21]),
            (&[64], [51, 51, 51]),
            (&[128], [117, 117, 117]),
            (&[200], [199, 199, 199]),
            (&[255], [255, 255, 255]),
        ]),
        (include_bytes!("../../tests/pdf/rgb.icc"), 3, &[
            (&[0, 0, 0], [0, 0, 0]),
            (&[255, 255, 255], [255, 255, 255]),
            (&[255, 0, 0], [255, 0, 0]),
            (&[0, 255, 0], [0, 255, 0]),
            (&[0, 0, 255], [0, 0, 255]),
            (&[200, 120, 40], [224, 120, 57]),
            (&[30, 60, 90], [0, 60, 96]),
            (&[128, 128, 128], [129, 128, 131]),
            (&[10, 200, 180], [0, 200, 173]),
        ]),
        (include_bytes!("../../tests/pdf/rgb-table.icc"), 3, &[
            (&[0, 0, 0], [0, 0, 0]),
            (&[255, 255, 255], [255, 255, 255]),
            (&[255, 0, 0], [179, 0, 25]),
            (&[0, 255, 0], [0, 176, 33]),
            (&[0, 0, 255], [0, 42, 167]),
            (&[200, 120, 40], [167, 93, 55]),
            (&[30, 60, 90], [19, 50, 64]),
            (&[128, 128, 128], [100, 100, 100]),
            (&[10, 200, 180], [0, 152, 155]),
        ]),
        (include_bytes!("../../tests/pdf/cmyk.icc"), 4, &[
            (&[0, 0, 0, 0], [255, 255, 255]),
            (&[255, 255, 255, 255], [0, 0, 0]),
            (&[0, 0, 0, 255], [24, 24, 27]),
            (&[255, 0, 0, 0], [0, 186, 233]),
            (&[0, 255, 0, 0], [203, 11, 149]),
            (&[0, 0, 255, 0], [255, 231, 36]),
            (&[100, 40, 200, 30], [127, 155, 78]),
            (&[20, 20, 20, 128], [101, 108, 111]),
            (&[200, 180, 10, 60], [0, 69, 116]),
            (&[60, 50, 40, 0], [182, 192, 196]),
        ]),
        (include_bytes!("../../tests/pdf/cmyk-8.icc"), 4, &[
            (&[0, 0, 0, 0], [255, 255, 255]),
            (&[255, 255, 255, 255], [0, 0, 0]),
            (&[0, 0, 0, 255], [24, 24, 28]),
            (&[255, 0, 0, 0], [0, 186, 233]),
            (&[0, 255, 0, 0], [204, 11, 149]),
            (&[0, 0, 255, 0], [255, 231, 33]),
            (&[100, 40, 200, 30], [171, 187, 100]),
            (&[20, 20, 20, 128], [143, 143, 145]),
            (&[200, 180, 10, 60], [0, 92, 143]),
            (&[60, 50, 40, 0], [209, 216, 220]),
        ]),
        (include_bytes!("../../tests/pdf/cmyk-v4.icc"), 4, &[
            (&[0, 0, 0, 0], [153, 225, 238]),
            (&[255, 255, 255, 255], [0, 12, 20]),
            (&[0, 0, 0, 255], [0, 14, 25]),
            (&[255, 0, 0, 0], [0, 88, 149]),
            (&[0, 255, 0, 0], [88, 0, 81]),
            (&[0, 0, 255, 0], [162, 183, 0]),
            (&[100, 40, 200, 30], [42, 118, 46]),
            (&[20, 20, 20, 128], [0, 74, 86]),
            (&[200, 180, 10, 60], [0, 36, 88]),
            (&[60, 50, 40, 0], [78, 164, 179]),
        ]),
        (include_bytes!("../../tests/pdf/rgb-v4.icc"), 3, &[
            (&[0, 0, 0], [0, 11, 19]),
            (&[255, 255, 255], [153, 225, 238]),
            (&[255, 0, 0], [84, 0, 0]),
            (&[0, 255, 0], [0, 72, 0]),
            (&[0, 0, 255], [0, 26, 139]),
            (&[200, 120, 40], [47, 25, 0]),
            (&[30, 60, 90], [0, 20, 40]),
            (&[128, 128, 128], [0, 33, 44]),
            (&[10, 200, 180], [0, 55, 80]),
        ]),
    ];

    #[test]
    fn profiles_say_what_colours_look_like() {
        for (k, (data, n, colours)) in PROFILES.iter().enumerate() {
            let p = Profile::read(data, *n).unwrap_or_else(|| panic!("profile {k} is not read"));
            assert!(!p.as_the_screen());
            for (c, want) in *colours {
                let c: Vec<f32> = c.iter().map(|v| *v as f32 / 255.0).collect();
                let got = p.rgb(&c).map(|v| (v * 255.0 + 0.5) as u8);
                assert!((0..3).all(|i| got[i].abs_diff(want[i]) <= 2), "profile {k}, {c:?}: {got:?}, not {want:?}");
            }
            // What is worked out beforehand for large pictures says nearly the same.
            assert_eq!(p.prepare(1 << 20), *n > 1);
            for (c, _) in colours.iter().filter(|_| *n > 1) {
                let (quick, slow) = (p.quick(c), p.rgb(&c.iter().map(|v| *v as f32 / 255.0).collect::<Vec<_>>()));
                assert!((0..3).all(|i| (quick[i] as f32 - slow[i] * 255.0).abs() <= 8.0), "profile {k}, {c:?}: {quick:?}, not {slow:?}");
            }
            // For another number of components it is no use, nor cut short; spoiled, it does no harm.
            assert!((0..6).filter(|m| m != n).all(|m| Profile::read(data, m).is_none()));
            for i in (0..data.len()).step_by(7) {
                Profile::read(&data[..i], *n);
                let mut bad = data.to_vec();
                bad[i] ^= 0xFF;
                if let Some(p) = Profile::read(&bad, *n) {
                    assert!(p.rgb(&vec![0.7; *n]).iter().all(|v| (0.0..=1.0).contains(v)));
                }
            }
        }
    }

    #[test]
    fn calibrated_spaces_are_shown_under_the_light_of_the_screen() {
        // 8.6.5.3: the primaries of sRGB under its own white, D65, with a power: nearly the screen's own.
        let d65 = [0.9505, 1.0, 1.089];
        let p = Profile::calibrated(d65, &[2.2; 3], &[0.4124, 0.2126, 0.0193, 0.3576, 0.7152, 0.1192, 0.1805, 0.0722, 0.9505]).unwrap();
        for c in [[1.0, 1.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.2, 0.5, 0.8]] {
            assert!(p.rgb(&c).iter().zip(c).all(|(a, b)| (a - b).abs() < 0.02), "{c:?}: {:?}", p.rgb(&c));
        }
        // 8.6.5.2: a grey of half the light is lighter than half to the eye; whites are white.
        let p = Profile::calibrated(d65, &[1.0], &[]).unwrap();
        assert!((p.rgb(&[0.5])[1] - 0.735).abs() < 0.005 && p.rgb(&[1.0]).iter().all(|v| *v > 0.99));
        assert!(Profile::calibrated([0.0; 3], &[1.0], &[]).is_none() && Profile::calibrated(d65, &[f32::NAN], &[]).is_none());
    }
}
