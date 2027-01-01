//! Shadings made of triangles and of curved patches (PDF 32000-1, 8.7.4.5.5 to 8.7.4.5.8).

use super::file::File;
use super::object::Dict;
use crate::layout::Image;
use crate::vector::{Mat, Pt, Source, Tile};
use std::rc::Rc;

/// The most corners one shading may have.
const MOST: usize = 2_000_000;
/// Into how many steps each way a patch is cut.
const CUTS: usize = 10;

/// A corner: where it is, and its colour, or the one number a function makes a colour of.
type Corner = (Pt, [f32; 3]);

pub(super) struct Mesh {
    triangles: Vec<[Corner; 3]>,
    /// Colours for the numbers from the first to the second, where corners have numbers.
    table: Option<(f32, f32, Vec<[f32; 3]>)>,
}

/// Numbers of any width up to 32 bits, one after another.
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn take(&mut self, n: usize) -> Option<u64> {
        if self.at + n > self.data.len() * 8 {
            return None;
        }
        let v = (self.at..self.at + n).fold(0u64, |v, i| v << 1 | (self.data[i / 8] >> (7 - i % 8) & 1) as u64);
        self.at += n;
        Some(v)
    }
}

/// How the corners of a mesh are written.
struct Form {
    coord: usize,
    comp: usize,
    flag: usize,
    /// How many numbers a colour is, and the range of each: x, y, then those.
    n: usize,
    decode: Vec<f32>,
}

impl Form {
    fn number(&self, bits: &mut Bits, width: usize, i: usize) -> Option<f32> {
        let top = ((1u64 << width) - 1) as f64;
        let (lo, hi) = (self.decode[i * 2] as f64, self.decode[i * 2 + 1] as f64);
        Some((lo + bits.take(width)? as f64 / top * (hi - lo)) as f32)
    }

    fn point(&self, bits: &mut Bits) -> Option<Pt> {
        Some((self.number(bits, self.coord, 0)?, self.number(bits, self.coord, 1)?))
    }

    fn colour(&self, bits: &mut Bits, rgb: &dyn Fn(&[f32]) -> [f32; 3]) -> Option<[f32; 3]> {
        let c = (0..self.n).map(|i| self.number(bits, self.comp, i + 2)).collect::<Option<Vec<f32>>>()?;
        Some(rgb(&c))
    }
}

impl Mesh {
    /// Read a mesh of a kind (4 to 7). `n` is how many numbers a colour is in the file, `rgb` makes a
    /// colour of them, and with a `table` there is one number, kept as it is.
    pub fn load(file: &File, d: &Dict, data: &[u8], kind: i64, n: usize, rgb: &dyn Fn(&[f32]) -> [f32; 3], table: Option<(f32, f32, Vec<[f32; 3]>)>) -> Option<Mesh> {
        let int = |key: &str| file.at(d, key).int().and_then(|v| usize::try_from(v).ok());
        let form = Form { coord: int("BitsPerCoordinate")?, comp: int("BitsPerComponent")?, flag: int("BitsPerFlag").unwrap_or(0), n, decode: file.at(d, "Decode").nums() };
        if !(1..=32).contains(&form.coord) || !(1..=16).contains(&form.comp) || form.flag > 8 || form.decode.len() < 4 + n * 2 || (kind != 5 && form.flag == 0) {
            return None;
        }
        let mut bits = Bits { data, at: 0 };
        let mut triangles: Vec<[Corner; 3]> = Vec::new();
        let corner = |bits: &mut Bits| -> Option<Corner> {
            let c = (form.point(bits)?, form.colour(bits, rgb)?);
            bits.at = bits.at.next_multiple_of(8);
            Some(c)
        };
        match kind {
            4 => {
                let flagged = |bits: &mut Bits| Some((bits.take(form.flag)? & 3, corner(bits)?));
                while let Some((flag, c)) = flagged(&mut bits).filter(|_| triangles.len() < MOST / 3) {
                    let next = match (flag, triangles.last()) {
                        (1, Some(&[_, b, last])) => [b, last, c],
                        (2, Some(&[a, _, last])) => [a, last, c],
                        _ => {
                            let (Some(b), Some(last)) = (flagged(&mut bits), flagged(&mut bits)) else { break };
                            [c, b.1, last.1]
                        }
                    };
                    triangles.push(next);
                }
            }
            5 => {
                let row = int("VerticesPerRow").filter(|r| (2..MOST).contains(r))?;
                let mut all = Vec::new();
                while let Some(c) = corner(&mut bits).filter(|_| all.len() < MOST / 6) {
                    all.push(c);
                }
                grid(&all, row, &mut triangles);
            }
            _ => {
                let mut last: Option<([[Pt; 4]; 4], [[f32; 3]; 4])> = None;
                while triangles.len() < MOST / 3 {
                    let Some(patch) = patch(&form, &mut bits, kind == 7, &last, rgb) else { break };
                    cut(&patch, &mut triangles);
                    last = Some(patch);
                }
            }
        }
        triangles.retain(|t| t.iter().all(|c| c.0 .0.is_finite() && c.0 .1.is_finite()));
        Some(Mesh { triangles, table })
    }

    /// The mesh drawn on a picture as large as the surface.
    pub fn source(&self, m: &Mat, w: usize, h: usize) -> Option<Source> {
        let mut rgba = vec![0u8; w.checked_mul(h)?.checked_mul(4)?];
        let mut work = 0usize;
        for t in &self.triangles {
            let p = t.map(|c| m.apply(c.0));
            let ends = |v: [f32; 3], most: usize| {
                let (lo, hi) = (v[0].min(v[1]).min(v[2]), v[0].max(v[1]).max(v[2]));
                // Pixels whose middles are within, and a little over, so that there are no seams.
                (((lo - 0.51).ceil().max(0.0) as usize).min(most), ((hi - 0.49).floor() + 1.0).max(0.0).min(most as f32) as usize)
            };
            let ((x0, x1), (y0, y1)) = (ends(p.map(|p| p.0), w), ends(p.map(|p| p.1), h));
            let area = (p[1].0 - p[0].0) * (p[2].1 - p[0].1) - (p[2].0 - p[0].0) * (p[1].1 - p[0].1);
            if area.abs() < 1e-6 || !area.is_finite() {
                continue;
            }
            work += x1.saturating_sub(x0) * y1.saturating_sub(y0);
            // Triangles over triangles without end are not worth it.
            if work > 1 << 30 {
                break;
            }
            for y in y0..y1 {
                for x in x0..x1 {
                    let q = (x as f32 + 0.5, y as f32 + 0.5);
                    let side = |a: Pt, b: Pt| ((b.0 - a.0) * (q.1 - a.1) - (q.0 - a.0) * (b.1 - a.1)) / area;
                    let k = [side(p[1], p[2]), side(p[2], p[0]), side(p[0], p[1])];
                    if k.iter().any(|k| *k < -1e-3) {
                        continue;
                    }
                    let mix = |i: usize| t[0].1[i] * k[0] + t[1].1[i] * k[1] + t[2].1[i] * k[2];
                    let c = match &self.table {
                        Some((lo, hi, table)) => table[(((mix(0) - lo) / (hi - lo) * (table.len() - 1) as f32 + 0.5).max(0.0) as usize).min(table.len() - 1)],
                        None => [mix(0), mix(1), mix(2)],
                    };
                    let c = c.map(|v| (v * 255.0 + 0.5) as u8);
                    rgba[(y * w + x) * 4..][..4].copy_from_slice(&[c[0], c[1], c[2], 255]);
                }
            }
        }
        Tile::new(Rc::new(Image::new(w as u32, h as u32, rgba)), Mat::ID, (false, false), false).map(Source::Tile)
    }
}

/// Two triangles for each four corners that stand together in rows.
fn grid(all: &[Corner], row: usize, out: &mut Vec<[Corner; 3]>) {
    for (a, b) in all.chunks_exact(row).zip(all.chunks_exact(row).skip(1)) {
        for i in 0..row - 1 {
            out.push([a[i], a[i + 1], b[i]]);
            out.push([a[i + 1], b[i], b[i + 1]]);
        }
    }
}

type Patch = ([[Pt; 4]; 4], [[f32; 3]; 4]);

/// The next patch: sixteen points, and the colours of its corners going round from the first.
fn patch(form: &Form, bits: &mut Bits, tensor: bool, last: &Option<Patch>, rgb: &dyn Fn(&[f32]) -> [f32; 3]) -> Option<Patch> {
    // Round the edge from the first corner, then inside.
    const ROUND: [(usize, usize); 16] = [(0, 0), (0, 1), (0, 2), (0, 3), (1, 3), (2, 3), (3, 3), (3, 2), (3, 1), (3, 0), (2, 0), (1, 0), (1, 1), (1, 2), (2, 2), (2, 1)];
    let flag = bits.take(form.flag)? as usize & 3;
    let (mut p, mut c) = ([[(0.0, 0.0); 4]; 4], [[0.0; 3]; 4]);
    // One that goes on from the last has an edge of it, and the two colours at its ends.
    let had = match last {
        Some((q, d)) if flag > 0 => {
            for k in 0..4 {
                let from = ROUND[(flag * 3 + k) % 12];
                p[0][k] = q[from.0][from.1];
            }
            (c[0], c[1]) = (d[flag], d[(flag + 1) % 4]);
            true
        }
        _ => false,
    };
    for &(i, j) in &ROUND[if had { 4 } else { 0 }..if tensor { 16 } else { 12 }] {
        p[i][j] = form.point(bits)?;
    }
    for c in &mut c[if had { 2 } else { 0 }..] {
        *c = form.colour(bits, rgb)?;
    }
    bits.at = bits.at.next_multiple_of(8);
    if !tensor {
        // The points inside follow from those of the edge.
        let sum = |parts: [(f32, Pt); 8]| parts.iter().fold((0.0, 0.0), |s, (k, p)| (s.0 + k * p.0 / 9.0, s.1 + k * p.1 / 9.0));
        // Each from the corner nearest it, seen from which the others are alike.
        for (i, j) in [(1, 1), (1, 2), (2, 1), (2, 2)] {
            let (r, s) = (if i == 1 { 0 } else { 3 }, if j == 1 { 0 } else { 3 });
            p[i][j] = sum([(-4.0, p[r][s]), (6.0, p[r][j]), (6.0, p[i][s]), (-2.0, p[r][3 - s]), (-2.0, p[3 - r][s]), (3.0, p[3 - r][j]), (3.0, p[i][3 - s]), (-1.0, p[3 - r][3 - s])]);
        }
    }
    Some((p, c))
}

/// Cut a patch into triangles.
fn cut((p, c): &Patch, out: &mut Vec<[Corner; 3]>) {
    let weights = |t: f32| {
        let s = 1.0 - t;
        [s * s * s, 3.0 * t * s * s, 3.0 * t * t * s, t * t * t]
    };
    let mut all = Vec::with_capacity((CUTS + 1) * (CUTS + 1));
    for i in 0..=CUTS {
        let u = i as f32 / CUTS as f32;
        for j in 0..=CUTS {
            let v = j as f32 / CUTS as f32;
            let (a, b) = (weights(u), weights(v));
            let mut at = (0.0, 0.0);
            for (row, a) in p.iter().zip(a) {
                for (q, b) in row.iter().zip(b) {
                    at = (at.0 + q.0 * a * b, at.1 + q.1 * a * b);
                }
            }
            // The corners go round: (0, 0), (0, 1), (1, 1), (1, 0).
            let colour = std::array::from_fn(|k| (c[0][k] * (1.0 - v) + c[1][k] * v) * (1.0 - u) + (c[3][k] * (1.0 - v) + c[2][k] * v) * u);
            all.push((at, colour));
        }
    }
    grid(&all, CUTS + 1, out);
}
