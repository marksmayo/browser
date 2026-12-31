//! Filter effects: what `<filter>` and its primitives make of a picture (Filter Effects 1).
//!
//! The element is drawn apart first; the filter then works on the pixels of its region, in
//! premultiplied colour, and what comes out takes the element's place. A primitive reckons in
//! linear light unless `color-interpolation-filters` says sRGB, as the specification has it.
//! The CSS filter functions (`blur()`, `drop-shadow()` and the rest) on a shape go the same way.

use crate::css::Color;
use crate::dom::{Element, NodeId};
use crate::effects::Filter;
use crate::map::HashMap;
use crate::style::Style;
use crate::svg::{href, is_svg, length, standing, style, Cx, Rect};
use crate::vector::{numbers, Mat, Op, Raster, Source, Tile};
use std::rc::Rc;

/// The filter an element is drawn through: a `<filter>` element, or a list of CSS functions.
pub(crate) struct Wanted {
    node: Option<NodeId>,
    css: Vec<Filter<f32>>,
}

pub(crate) fn wanted(cx: &mut Cx, st: &Style) -> Option<Wanted> {
    let node = st.svg_own.filter.clone().and_then(|id| cx.resource(&id, "filter"));
    (node.is_some() || !st.fx.filter.is_empty()).then(|| Wanted { node, css: st.fx.filter.clone() })
}

/// A picture as filters see it: premultiplied red, green, blue and alpha from 0 to 1.
#[derive(Clone)]
struct Pic {
    px: Vec<f32>,
    /// In linear light, not sRGB.
    linear: bool,
    /// The part of the region it fills: left, top, right, bottom.
    part: [usize; 4],
}

fn to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn to_srgb(c: f32) -> f32 {
    if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

thread_local! {
    static CURVES: (Vec<f32>, Vec<f32>) = ((0..=4096).map(|i| to_linear(i as f32 / 4096.0)).collect(), (0..=4096).map(|i| to_srgb(i as f32 / 4096.0)).collect());
}

impl Pic {
    fn clear(w: usize, h: usize, linear: bool) -> Pic {
        Pic { px: vec![0.0; w * h * 4], linear, part: [0, 0, w, h] }
    }

    /// The same picture in the other kind of light, if it is not in the kind wanted.
    fn lit(self: &Rc<Pic>, linear: bool) -> Rc<Pic> {
        if self.linear == linear {
            return self.clone();
        }
        let mut out = (**self).clone();
        out.linear = linear;
        CURVES.with(|(lin, srgb)| {
            let curve = if linear { lin } else { srgb };
            for p in out.px.chunks_exact_mut(4) {
                let a = p[3];
                if a <= 0.0 {
                    continue;
                }
                for v in &mut p[..3] {
                    let x = (*v / a).clamp(0.0, 1.0) * 4096.0;
                    let i = x as usize;
                    let f = x - i as f32;
                    *v = (curve[i] + (curve[(i + 1).min(4096)] - curve[i]) * f) * a;
                }
            }
        });
        Rc::new(out)
    }
}

/// Where the filter is at work, and how its numbers are to be read.
struct Job {
    w: usize,
    h: usize,
    /// The corner of the region on the surface.
    at: (usize, usize),
    /// From the element's units to pixels of the surface.
    m: Mat,
    /// Pixels to a unit, across and down.
    scale: (f32, f32),
    /// The element's own box, and whether the primitives' numbers are fractions of it.
    bbox: Option<Rect>,
    boxed: bool,
    view: (f32, f32),
}

impl Job {
    /// Numbers that are lengths across and down, in pixels.
    fn pair(&self, e: &Element, name: &str, or: f32) -> (f32, f32) {
        let v = numbers(e.attr(name).unwrap_or(""));
        let (x, y) = (v.first().copied().unwrap_or(or), v.get(1).or(v.first()).copied().unwrap_or(or));
        self.sized(x, y)
    }

    fn sized(&self, x: f32, y: f32) -> (f32, f32) {
        match (self.boxed, self.bbox) {
            (true, Some(b)) => (x * b.2 * self.scale.0, y * b.3 * self.scale.1),
            _ => (x * self.scale.0, y * self.scale.1),
        }
    }

    /// The part of the region a primitive fills, if it says: its `x`, `y`, `width` and `height`.
    fn part(&self, e: &Element, em: f32) -> [usize; 4] {
        let whole = [0, 0, self.w, self.h];
        if !["x", "y", "width", "height"].iter().any(|n| e.attr(n).is_some()) {
            return whole;
        }
        // What is not said is the region's: found by taking it back into the element's units.
        let Some(back) = self.m.inverse() else { return whole };
        let c0 = back.apply((self.at.0 as f32, self.at.1 as f32));
        let c1 = back.apply(((self.at.0 + self.w) as f32, (self.at.1 + self.h) as f32));
        let (rx, ry, rw, rh) = (c0.0.min(c1.0), c0.1.min(c1.1), (c1.0 - c0.0).abs(), (c1.1 - c0.1).abs());
        let b = self.bbox.filter(|_| self.boxed);
        let one = |name: &str, lo: f32, size: f32, view: f32, or: f32, offset: bool| match (e.attr(name), b) {
            (None, _) => or,
            (Some(v), Some(_)) => if v.trim().ends_with('%') { length(Some(v), size, em).unwrap_or(0.0) + if offset { lo } else { 0.0 } } else { length(Some(v), 1.0, em).unwrap_or(0.0) * size + if offset { lo } else { 0.0 } },
            (Some(v), None) => length(Some(v), view, em).unwrap_or(or),
        };
        let (bx, by, bw, bh) = b.unwrap_or((0.0, 0.0, 1.0, 1.0));
        let (x, y) = (one("x", bx, bw, self.view.0, rx, true), one("y", by, bh, self.view.1, ry, true));
        let (w, h) = (one("width", bx, bw, self.view.0, rx + rw - x, false), one("height", by, bh, self.view.1, ry + rh - y, false));
        let (p, q) = (self.m.apply((x, y)), self.m.apply((x + w, y + h)));
        let fit = |v: f32, lo: usize, size: usize| (v.round() - lo as f32).clamp(0.0, size as f32) as usize;
        [fit(p.0.min(q.0), self.at.0, self.w), fit(p.1.min(q.1), self.at.1, self.h), fit(p.0.max(q.0), self.at.0, self.w), fit(p.1.max(q.1), self.at.1, self.h)]
    }
}

// ───────────────────────────── the primitives ─────────────────────────────

/// Blur one way: `step` is how far apart the pixels of a line are, `n` how many there are in it.
fn blur_lines(px: &mut [f32], lines: usize, n: usize, line: usize, step: usize, sigma: f32) {
    if sigma <= 0.0 || n == 0 {
        return;
    }
    let mut tmp = vec![0.0f32; n];
    if sigma < 2.0 {
        // Too narrow for boxes to pass for a bell: the bell itself.
        let r = (sigma * 3.0).ceil() as usize;
        let kernel: Vec<f32> = (0..=2 * r).map(|i| (-((i as f32 - r as f32).powi(2)) / (2.0 * sigma * sigma)).exp()).collect();
        let sum: f32 = kernel.iter().sum();
        for l in 0..lines {
            for ch in 0..4 {
                let base = l * line + ch;
                for (i, t) in tmp.iter_mut().enumerate() {
                    let mut acc = 0.0;
                    for (k, kv) in kernel.iter().enumerate() {
                        let j = i as isize + k as isize - r as isize;
                        if j >= 0 && (j as usize) < n {
                            acc += px[base + j as usize * step] * kv;
                        }
                    }
                    *t = acc / sum;
                }
                for (i, t) in tmp.iter().enumerate() {
                    px[base + i * step] = *t;
                }
            }
        }
        return;
    }
    // Three boxes in a row come close to a bell (Filter Effects 1, 15.17).
    let d = (sigma * 3.0 * (2.0 * std::f32::consts::PI).sqrt() / 4.0 + 0.5).floor().max(1.0) as isize;
    let passes: [(isize, isize); 3] = if d % 2 == 1 { [(d / 2, d / 2); 3] } else { [(d / 2, d / 2 - 1), (d / 2 - 1, d / 2), (d / 2, d / 2)] };
    for l in 0..lines {
        for ch in 0..4 {
            let base = l * line + ch;
            for (before, after) in passes {
                let size = (before + after + 1) as f32;
                let mut acc = 0.0f32;
                for j in 0..=after.min(n as isize - 1) {
                    acc += px[base + j as usize * step];
                }
                for (i, t) in tmp.iter_mut().enumerate() {
                    *t = acc / size;
                    let (gone, come) = (i as isize - before, i as isize + after + 1);
                    if gone >= 0 {
                        acc -= px[base + gone as usize * step];
                    }
                    if come < n as isize {
                        acc += px[base + come as usize * step];
                    }
                }
                for (i, t) in tmp.iter().enumerate() {
                    px[base + i * step] = *t;
                }
            }
        }
    }
}

fn blur(p: &Pic, w: usize, h: usize, sx: f32, sy: f32) -> Pic {
    let mut out = p.clone();
    blur_lines(&mut out.px, h, w, w * 4, 4, sx);
    blur_lines(&mut out.px, w, h, 4, w * 4, sy);
    out.part = [0, 0, w, h];
    out
}

fn offset(p: &Pic, w: usize, h: usize, dx: f32, dy: f32) -> Pic {
    let (dx, dy) = (dx.round() as isize, dy.round() as isize);
    let mut out = Pic::clear(w, h, p.linear);
    for y in 0..h as isize {
        let sy = y - dy;
        if sy < 0 || sy >= h as isize {
            continue;
        }
        for x in 0..w as isize {
            let sx = x - dx;
            if sx >= 0 && sx < w as isize {
                let (i, j) = ((y as usize * w + x as usize) * 4, (sy as usize * w + sx as usize) * 4);
                out.px[i..i + 4].copy_from_slice(&p.px[j..j + 4]);
            }
        }
    }
    out
}

fn flood(w: usize, h: usize, c: Color, opacity: f32, linear: bool) -> Pic {
    let a = c.a as f32 / 255.0 * opacity;
    let ch = |v: u8| if linear { to_linear(v as f32 / 255.0) } else { v as f32 / 255.0 } * a;
    let one = [ch(c.r), ch(c.g), ch(c.b), a];
    let mut out = Pic::clear(w, h, linear);
    out.px.chunks_exact_mut(4).for_each(|p| p.copy_from_slice(&one));
    out
}

fn composite(a: &Pic, b: &Pic, op: &str, k: [f32; 4]) -> Pic {
    let mut out = a.clone();
    for (o, (s, d)) in out.px.chunks_exact_mut(4).zip(a.px.chunks_exact(4).zip(b.px.chunks_exact(4))) {
        let (sa, da) = (s[3], d[3]);
        for i in 0..4 {
            o[i] = match op {
                "in" => s[i] * da,
                "out" => s[i] * (1.0 - da),
                "atop" => s[i] * da + d[i] * (1.0 - sa),
                "xor" => s[i] * (1.0 - da) + d[i] * (1.0 - sa),
                "lighter" => (s[i] + d[i]).min(1.0),
                "arithmetic" => (k[0] * s[i] * d[i] + k[1] * s[i] + k[2] * d[i] + k[3]).clamp(0.0, 1.0),
                _ => s[i] + d[i] * (1.0 - sa),
            };
        }
        if op == "arithmetic" {
            // Colour cannot be more than there is of it.
            let a = o[3];
            o[..3].iter_mut().for_each(|v| *v = v.min(a));
        }
    }
    out
}

fn blend(top: &Pic, under: &Pic, mode: &str) -> Pic {
    let mut out = top.clone();
    let mix = |b: f32, s: f32| -> f32 {
        let hard = |b: f32, s: f32| if s <= 0.5 { 2.0 * b * s } else { 1.0 - 2.0 * (1.0 - b) * (1.0 - s) };
        match mode {
            "multiply" => b * s,
            "screen" => b + s - b * s,
            "darken" => b.min(s),
            "lighten" => b.max(s),
            "overlay" => hard(s, b),
            "hard-light" => hard(b, s),
            "color-dodge" => if b <= 0.0 { 0.0 } else if s >= 1.0 { 1.0 } else { (b / (1.0 - s)).min(1.0) },
            "color-burn" => if b >= 1.0 { 1.0 } else if s <= 0.0 { 0.0 } else { 1.0 - ((1.0 - b) / s).min(1.0) },
            "soft-light" => if s <= 0.5 { b - (1.0 - 2.0 * s) * b * (1.0 - b) } else { b + (2.0 * s - 1.0) * (if b <= 0.25 { ((16.0 * b - 12.0) * b + 4.0) * b } else { b.sqrt() } - b) },
            "difference" => (b - s).abs(),
            "exclusion" => b + s - 2.0 * b * s,
            _ => s,
        }
    };
    for (o, (s, d)) in out.px.chunks_exact_mut(4).zip(top.px.chunks_exact(4).zip(under.px.chunks_exact(4))) {
        let (sa, da) = (s[3], d[3]);
        for i in 0..3 {
            let (cs, cb) = (if sa > 0.0 { s[i] / sa } else { 0.0 }, if da > 0.0 { d[i] / da } else { 0.0 });
            o[i] = (1.0 - da) * s[i] + (1.0 - sa) * d[i] + sa * da * mix(cb, cs);
        }
        o[3] = sa + da - sa * da;
    }
    out
}

/// Change each pixel's own colour (not premultiplied) by `f`.
fn recolour(p: &Pic, f: impl Fn([f32; 4]) -> [f32; 4]) -> Pic {
    let mut out = p.clone();
    for o in out.px.chunks_exact_mut(4) {
        let a = o[3];
        let c = if a > 0.0 { [o[0] / a, o[1] / a, o[2] / a, a] } else { [0.0; 4] };
        let r = f(c).map(|v| v.clamp(0.0, 1.0));
        o.copy_from_slice(&[r[0] * r[3], r[1] * r[3], r[2] * r[3], r[3]]);
    }
    out
}

fn color_matrix(p: &Pic, e: &Element) -> Pic {
    let v = numbers(e.attr("values").unwrap_or(""));
    let m: [f32; 20] = match e.attr("type").unwrap_or("matrix") {
        "saturate" => {
            let s = v.first().copied().unwrap_or(1.0);
            [0.213 + 0.787 * s, 0.715 - 0.715 * s, 0.072 - 0.072 * s, 0.0, 0.0, 0.213 - 0.213 * s, 0.715 + 0.285 * s, 0.072 - 0.072 * s, 0.0, 0.0, 0.213 - 0.213 * s, 0.715 - 0.715 * s, 0.072 + 0.928 * s, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0]
        }
        "hueRotate" => {
            let (s, c) = v.first().copied().unwrap_or(0.0).to_radians().sin_cos();
            [
                0.213 + c * 0.787 - s * 0.213, 0.715 - c * 0.715 - s * 0.715, 0.072 - c * 0.072 + s * 0.928, 0.0, 0.0,
                0.213 - c * 0.213 + s * 0.143, 0.715 + c * 0.285 + s * 0.140, 0.072 - c * 0.072 - s * 0.283, 0.0, 0.0,
                0.213 - c * 0.213 - s * 0.787, 0.715 - c * 0.715 + s * 0.715, 0.072 + c * 0.928 + s * 0.072, 0.0, 0.0,
                0.0, 0.0, 0.0, 1.0, 0.0,
            ]
        }
        "luminanceToAlpha" => [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.2125, 0.7154, 0.0721, 0.0, 0.0],
        _ if v.len() == 20 => v[..20].try_into().unwrap_or([0.0; 20]),
        _ => return p.clone(),
    };
    recolour(p, |c| [0, 1, 2, 3].map(|r| m[r * 5] * c[0] + m[r * 5 + 1] * c[1] + m[r * 5 + 2] * c[2] + m[r * 5 + 3] * c[3] + m[r * 5 + 4]))
}

fn component_transfer(cx: &Cx, p: &Pic, node: NodeId) -> Pic {
    let dom = cx.dom;
    // For each channel, the last function given for it.
    let mut funcs: [Option<&Element>; 4] = [None; 4];
    for &c in &dom.nodes[node].children {
        if let Some(e) = dom.element(c) {
            if let Some(i) = ["feFuncR", "feFuncG", "feFuncB", "feFuncA"].iter().position(|t| *t == e.tag) {
                funcs[i] = Some(e);
            }
        }
    }
    let tables: Vec<Vec<f32>> = funcs.iter().map(|f| f.map_or(Vec::new(), |e| numbers(e.attr("tableValues").unwrap_or("")))).collect();
    let num = |e: &Element, name: &str, or: f32| e.attr(name).and_then(|v| v.trim().parse::<f32>().ok()).unwrap_or(or);
    recolour(p, |c| {
        [0, 1, 2, 3].map(|i| {
            let (Some(e), v) = (funcs[i], c[i]) else { return c[i] };
            let t = &tables[i];
            match e.attr("type").unwrap_or("identity") {
                "table" if !t.is_empty() => {
                    let n = t.len() - 1;
                    let k = ((v * n as f32) as usize).min(n.saturating_sub(1));
                    if n == 0 { t[0] } else { t[k] + (v - k as f32 / n as f32) * n as f32 * (t[k + 1] - t[k]) }
                }
                "discrete" if !t.is_empty() => t[((v * t.len() as f32) as usize).min(t.len() - 1)],
                "linear" => num(e, "slope", 1.0) * v + num(e, "intercept", 0.0),
                "gamma" => num(e, "amplitude", 1.0) * v.powf(num(e, "exponent", 1.0)) + num(e, "offset", 0.0),
                _ => v,
            }
        })
    })
}

/// The least or the greatest of the pixels around each one.
fn morphology(p: &Pic, w: usize, h: usize, erode: bool, rx: usize, ry: usize) -> Pic {
    let pick = |a: f32, b: f32| if erode { a.min(b) } else { a.max(b) };
    let outside = if erode { 0.0 } else { f32::MIN };
    let mut mid = p.clone();
    for y in 0..h {
        for x in 0..w {
            let mut best = [if erode { f32::MAX } else { f32::MIN }; 4];
            for j in x as isize - rx as isize..=(x + rx) as isize {
                for (c, b) in best.iter_mut().enumerate() {
                    *b = pick(*b, if j < 0 || j >= w as isize { outside } else { p.px[(y * w + j as usize) * 4 + c] });
                }
            }
            mid.px[(y * w + x) * 4..(y * w + x) * 4 + 4].copy_from_slice(&best.map(|v| v.max(0.0)));
        }
    }
    let mut out = mid.clone();
    for y in 0..h {
        for x in 0..w {
            let mut best = [if erode { f32::MAX } else { f32::MIN }; 4];
            for j in y as isize - ry as isize..=(y + ry) as isize {
                for (c, b) in best.iter_mut().enumerate() {
                    *b = pick(*b, if j < 0 || j >= h as isize { outside } else { mid.px[(j as usize * w + x) * 4 + c] });
                }
            }
            out.px[(y * w + x) * 4..(y * w + x) * 4 + 4].copy_from_slice(&best.map(|v| v.max(0.0)));
        }
    }
    out
}

/// The noise of Filter Effects 1, 15.29, number for number.
struct Noise {
    lattice: Vec<usize>,
    gradient: Vec<[[f32; 2]; 4]>,
}

impl Noise {
    fn new(seed: f32) -> Noise {
        const SIZE: usize = 256;
        let random = |s: i64| -> i64 {
            let r = 16807 * (s % 127773) - 2836 * (s / 127773);
            if r <= 0 { r + 2147483647 } else { r }
        };
        let mut s = seed.round() as i64;
        if s <= 0 {
            s = -(s % 2147483646) + 1;
        }
        s = s.min(2147483646);
        let mut lattice = vec![0usize; SIZE * 2 + 2];
        let mut gradient = vec![[[0.0f32; 2]; 4]; SIZE * 2 + 2];
        for k in 0..4 {
            for (i, g) in gradient.iter_mut().enumerate().take(SIZE) {
                lattice[i] = i;
                for j in 0..2 {
                    s = random(s);
                    g[k][j] = ((s % (SIZE as i64 * 2)) - SIZE as i64) as f32 / SIZE as f32;
                }
                let len = (g[k][0] * g[k][0] + g[k][1] * g[k][1]).sqrt().max(1e-9);
                g[k] = [g[k][0] / len, g[k][1] / len];
            }
        }
        for i in (1..SIZE).rev() {
            s = random(s);
            lattice.swap(i, (s % SIZE as i64) as usize);
        }
        for i in 0..SIZE + 2 {
            lattice[SIZE + i] = lattice[i];
            gradient[SIZE + i] = gradient[i];
        }
        Noise { lattice, gradient }
    }

    fn at(&self, ch: usize, x: f32, y: f32) -> f32 {
        let (tx, ty) = (x + 4096.0, y + 4096.0);
        let (bx0, by0) = ((tx as i64 & 255) as usize, (ty as i64 & 255) as usize);
        let (bx1, by1) = ((bx0 + 1) & 255, (by0 + 1) & 255);
        let (rx0, ry0) = (tx - tx.floor(), ty - ty.floor());
        let (rx1, ry1) = (rx0 - 1.0, ry0 - 1.0);
        let (i, j) = (self.lattice[bx0], self.lattice[bx1]);
        let (b00, b10, b01, b11) = (self.lattice[i + by0], self.lattice[j + by0], self.lattice[i + by1], self.lattice[j + by1]);
        let curve = |t: f32| t * t * (3.0 - 2.0 * t);
        let (sx, sy) = (curve(rx0), curve(ry0));
        let dot = |b: usize, rx: f32, ry: f32| rx * self.gradient[b][ch][0] + ry * self.gradient[b][ch][1];
        let lerp = |t: f32, a: f32, b: f32| a + t * (b - a);
        let a = lerp(sx, dot(b00, rx0, ry0), dot(b10, rx1, ry0));
        let b = lerp(sx, dot(b01, rx0, ry1), dot(b11, rx1, ry1));
        lerp(sy, a, b)
    }
}

fn turbulence(job: &Job, e: &Element, linear: bool) -> Pic {
    let f = numbers(e.attr("baseFrequency").unwrap_or("0"));
    let (fx, fy) = (f.first().copied().unwrap_or(0.0), f.get(1).or(f.first()).copied().unwrap_or(0.0));
    let octaves = e.attr("numOctaves").and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(1).min(12);
    let fractal = e.attr("type") == Some("fractalNoise");
    let noise = Noise::new(e.attr("seed").and_then(|v| v.trim().parse::<f32>().ok()).unwrap_or(0.0));
    let mut out = Pic::clear(job.w, job.h, linear);
    let Some(back) = job.m.inverse() else { return out };
    for y in 0..job.h {
        for x in 0..job.w {
            // The noise lies in the element's own units.
            let p = back.apply(((job.at.0 + x) as f32 + 0.5, (job.at.1 + y) as f32 + 0.5));
            let mut c = [0.0f32; 4];
            for (ch, v) in c.iter_mut().enumerate() {
                let (mut vx, mut vy, mut ratio, mut sum) = (p.0 * fx, p.1 * fy, 1.0f32, 0.0f32);
                for _ in 0..octaves {
                    let n = noise.at(ch, vx, vy);
                    sum += if fractal { n } else { n.abs() } / ratio;
                    (vx, vy, ratio) = (vx * 2.0, vy * 2.0, ratio * 2.0);
                }
                *v = if fractal { (sum + 1.0) / 2.0 } else { sum }.clamp(0.0, 1.0);
            }
            let i = (y * job.w + x) * 4;
            out.px[i..i + 4].copy_from_slice(&[c[0] * c[3], c[1] * c[3], c[2] * c[3], c[3]]);
        }
    }
    out
}

fn displace(p: &Pic, map: &Pic, w: usize, h: usize, scale: (f32, f32), xc: usize, yc: usize) -> Pic {
    let mut out = Pic::clear(w, h, p.linear);
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) * 4;
            let a = map.px[i + 3];
            let ch = |c: usize| if c == 3 { a } else if a > 0.0 { map.px[i + c] / a } else { 0.0 };
            let (sx, sy) = ((x as f32 + scale.0 * (ch(xc) - 0.5)).round(), (y as f32 + scale.1 * (ch(yc) - 0.5)).round());
            if sx >= 0.0 && sy >= 0.0 && (sx as usize) < w && (sy as usize) < h {
                let j = (sy as usize * w + sx as usize) * 4;
                out.px[i..i + 4].copy_from_slice(&p.px[j..j + 4]);
            }
        }
    }
    out
}

fn convolve(p: &Pic, w: usize, h: usize, e: &Element) -> Pic {
    let order = numbers(e.attr("order").unwrap_or("3"));
    let (ox, oy) = (order.first().copied().unwrap_or(3.0) as usize, order.get(1).or(order.first()).copied().unwrap_or(3.0) as usize);
    let kernel = numbers(e.attr("kernelMatrix").unwrap_or(""));
    if ox == 0 || oy == 0 || ox > 25 || oy > 25 || kernel.len() != ox * oy {
        return Pic::clear(w, h, p.linear);
    }
    let num = |name: &str| e.attr(name).and_then(|v| v.trim().parse::<f32>().ok());
    let sum: f32 = kernel.iter().sum();
    let divisor = num("divisor").filter(|d| *d != 0.0).unwrap_or(if sum == 0.0 { 1.0 } else { sum });
    let bias = num("bias").unwrap_or(0.0);
    let (tx, ty) = (num("targetX").map_or(ox / 2, |v| v as usize).min(ox - 1), num("targetY").map_or(oy / 2, |v| v as usize).min(oy - 1));
    let keep_alpha = e.attr("preserveAlpha") == Some("true");
    let edge = e.attr("edgeMode").unwrap_or("duplicate");
    let pick = |v: isize, n: usize| -> Option<usize> {
        if v >= 0 && (v as usize) < n {
            return Some(v as usize);
        }
        match edge {
            "none" => None,
            "wrap" => Some(v.rem_euclid(n as isize) as usize),
            _ => Some(v.clamp(0, n as isize - 1) as usize),
        }
    };
    let mut out = Pic::clear(w, h, p.linear);
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0.0f32; 4];
            for j in 0..oy {
                for i in 0..ox {
                    let (Some(sx), Some(sy)) = (pick(x as isize - tx as isize + i as isize, w), pick(y as isize - ty as isize + j as isize, h)) else { continue };
                    let k = kernel[(oy - 1 - j) * ox + (ox - 1 - i)];
                    let s = (sy * w + sx) * 4;
                    let a = p.px[s + 3];
                    for (c, v) in acc.iter_mut().enumerate() {
                        // With the alpha kept, colours are convolved as they are, not premultiplied.
                        *v += k * if keep_alpha && c < 3 { if a > 0.0 { p.px[s + c] / a } else { 0.0 } } else { p.px[s + c] };
                    }
                }
            }
            let o = (y * w + x) * 4;
            let a = if keep_alpha { p.px[o + 3] } else { (acc[3] / divisor + bias).clamp(0.0, 1.0) };
            for c in 0..3 {
                let v = acc[c] / divisor + bias * if keep_alpha { 1.0 } else { a };
                out.px[o + c] = if keep_alpha { v.clamp(0.0, 1.0) * a } else { v.clamp(0.0, a) };
            }
            out.px[o + 3] = a;
        }
    }
    out
}

/// Light on the surface whose height is the picture's alpha.
fn lighting(cx: &Cx, job: &Job, p: &Pic, node: NodeId, e: &Element, color: Color, linear: bool) -> Pic {
    let dom = cx.dom;
    let (w, h) = (job.w, job.h);
    let num = |e: &Element, name: &str, or: f32| e.attr(name).and_then(|v| v.trim().parse::<f32>().ok()).unwrap_or(or);
    let specular = e.tag == "feSpecularLighting";
    let surface = num(e, "surfaceScale", 1.0);
    let constant = num(e, if specular { "specularConstant" } else { "diffuseConstant" }, 1.0);
    let shine = num(e, "specularExponent", 1.0);
    let ch = |v: u8| if linear { to_linear(v as f32 / 255.0) } else { v as f32 / 255.0 };
    let lit = [ch(color.r), ch(color.g), ch(color.b)];
    let light = dom.nodes[node].children.iter().filter_map(|&c| dom.element(c)).find(|l| matches!(l.tag.as_str(), "feDistantLight" | "fePointLight" | "feSpotLight"));
    let mut out = Pic::clear(w, h, linear);
    let Some(light) = light else { return out };
    // Where the light is and what it points at, in pixels of the region; heights go by the mean scale.
    let z = (job.scale.0 + job.scale.1) / 2.0;
    let place = |x: &str, y: &str, zn: &str| {
        let q = job.m.apply((num(light, x, 0.0), num(light, y, 0.0)));
        [q.0 - job.at.0 as f32, q.1 - job.at.1 as f32, num(light, zn, 0.0) * z]
    };
    let (from, to) = (place("x", "y", "z"), place("pointsAtX", "pointsAtY", "pointsAtZ"));
    let unit = |v: [f32; 3]| {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-9);
        [v[0] / l, v[1] / l, v[2] / l]
    };
    let far = {
        let (az, el) = (num(light, "azimuth", 0.0).to_radians(), num(light, "elevation", 0.0).to_radians());
        [az.cos() * el.cos(), az.sin() * el.cos(), el.sin()]
    };
    let cone = light.attr("limitingConeAngle").and_then(|v| v.trim().parse::<f32>().ok()).map(|a| a.abs().to_radians().cos());
    let focus = num(light, "specularExponent", 1.0);
    let alpha = |x: isize, y: isize| p.px[(y.clamp(0, h as isize - 1) as usize * w + x.clamp(0, w as isize - 1) as usize) * 4 + 3];
    for y in 0..h as isize {
        for x in 0..w as isize {
            let nx = -surface / 4.0 * ((alpha(x + 1, y - 1) + 2.0 * alpha(x + 1, y) + alpha(x + 1, y + 1)) - (alpha(x - 1, y - 1) + 2.0 * alpha(x - 1, y) + alpha(x - 1, y + 1)));
            let ny = -surface / 4.0 * ((alpha(x - 1, y + 1) + 2.0 * alpha(x, y + 1) + alpha(x + 1, y + 1)) - (alpha(x - 1, y - 1) + 2.0 * alpha(x, y - 1) + alpha(x + 1, y - 1)));
            let n = unit([nx * z, ny * z, 1.0]);
            let here = [x as f32 + 0.5, y as f32 + 0.5, surface * alpha(x, y) * z];
            let (l, mut colour) = match light.tag.as_str() {
                "feDistantLight" => (far, lit),
                _ => (unit([from[0] - here[0], from[1] - here[1], from[2] - here[2]]), lit),
            };
            if light.tag == "feSpotLight" {
                let s = unit([to[0] - from[0], to[1] - from[1], to[2] - from[2]]);
                let along = -(l[0] * s[0] + l[1] * s[1] + l[2] * s[2]);
                let k = if along <= 0.0 || cone.is_some_and(|c| along < c) { 0.0 } else { along.powf(focus) };
                colour = colour.map(|v| v * k);
            }
            let i = (y as usize * w + x as usize) * 4;
            if specular {
                let hv = unit([l[0], l[1], l[2] + 1.0]);
                let k = constant * (n[0] * hv[0] + n[1] * hv[1] + n[2] * hv[2]).max(0.0).powf(shine);
                let c = colour.map(|v| (v * k).clamp(0.0, 1.0));
                let a = c[0].max(c[1]).max(c[2]);
                out.px[i..i + 4].copy_from_slice(&[c[0], c[1], c[2], a]);
            } else {
                let k = constant * (n[0] * l[0] + n[1] * l[1] + n[2] * l[2]).max(0.0);
                let c = colour.map(|v| (v * k).clamp(0.0, 1.0));
                out.px[i..i + 4].copy_from_slice(&[c[0], c[1], c[2], 1.0]);
            }
        }
    }
    out
}

/// A picture given by address, fitted into its part of the region.
fn image(job: &Job, e: &Element, part: [usize; 4]) -> Pic {
    let mut out = Pic::clear(job.w, job.h, false);
    let src = href(e).trim();
    let img = src.starts_with("data:").then(|| url::Url::parse(src).ok()).flatten().and_then(|u| crate::net::Net::default().fetch(&u).ok()).and_then(|r| crate::page::decode_image(&r.bytes));
    let Some(img) = img else { return out };
    let (iw, ih) = img.natural();
    let (pw, ph) = ((part[2] - part[0]) as f32, (part[3] - part[1]) as f32);
    if !(iw > 0.0 && ih > 0.0 && pw > 0.0 && ph > 0.0) {
        return out;
    }
    let fit = crate::svg::fitted(e.attr("preserveAspectRatio").unwrap_or(""), (0.0, 0.0, iw, ih), pw, ph);
    let at = Mat::shift(part[0] as f32, part[1] as f32).then(&fit).then(&Mat::stretch(iw / img.w as f32, ih / img.h as f32));
    let (w, h) = (img.w as f32, img.h as f32);
    let mut r = Raster::new(job.w, job.h);
    if let Some(t) = Tile::new(Rc::new(img), at, (false, false), true) {
        r.fill(&[[(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)].map(|p| at.apply(p)).to_vec()], false, &Source::Tile(t), 1.0, None, Op::SourceOver);
    }
    for (o, s) in out.px.chunks_exact_mut(4).zip(r.px.chunks_exact(4)) {
        let a = s[3] as f32 / 255.0;
        o.copy_from_slice(&[s[0] as f32 / 255.0 * a, s[1] as f32 / 255.0 * a, s[2] as f32 / 255.0 * a, a]);
    }
    out
}

/// A part of a picture laid side by side over the whole of it.
fn tile(p: &Pic, w: usize, h: usize) -> Pic {
    let [x0, y0, x1, y1] = p.part;
    let mut out = Pic::clear(w, h, p.linear);
    if x1 <= x0 || y1 <= y0 {
        return out;
    }
    let (tw, th) = (x1 - x0, y1 - y0);
    for y in 0..h {
        let sy = y0 + (y + th - y0 % th) % th;
        for x in 0..w {
            let sx = x0 + (x + tw - x0 % tw) % tw;
            let (i, j) = ((y * w + x) * 4, (sy * w + sx) * 4);
            out.px[i..i + 4].copy_from_slice(&p.px[j..j + 4]);
        }
    }
    out
}

// ───────────────────────────── the filter as a whole ─────────────────────────────

/// What is on the surface within a rectangle, as a picture for filters.
fn lift(r: &Raster, at: (usize, usize), w: usize, h: usize) -> Pic {
    let mut out = Pic::clear(w, h, false);
    for y in 0..h {
        for x in 0..w {
            let s = ((at.1 + y) * r.w + at.0 + x) * 4;
            let a = r.px[s + 3] as f32 / 255.0;
            if a > 0.0 {
                let o = (y * w + x) * 4;
                out.px[o..o + 4].copy_from_slice(&[r.px[s] as f32 / 255.0 * a, r.px[s + 1] as f32 / 255.0 * a, r.px[s + 2] as f32 / 255.0 * a, a]);
            }
        }
    }
    out
}

/// Take what is on the surface away, and put a filtered picture there.
fn put(cx: &mut Cx, p: Option<&Rc<Pic>>, at: (usize, usize), w: usize, h: usize) {
    let d = cx.dirty;
    let rw = cx.out.w;
    if d[2] > d[0] {
        for y in d[1]..d[3] {
            cx.out.px[(y * rw + d[0]) * 4..(y * rw + d[2]) * 4].fill(0);
        }
    }
    cx.dirty = [usize::MAX, usize::MAX, 0, 0];
    let Some(p) = p else { return };
    let p = p.lit(false);
    for y in 0..h {
        for x in 0..w {
            let s = (y * w + x) * 4;
            let a = p.px[s + 3].clamp(0.0, 1.0);
            if a > 0.002 {
                let o = ((at.1 + y) * rw + at.0 + x) * 4;
                let ch = |v: f32| ((v / a).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                cx.out.px[o..o + 4].copy_from_slice(&[ch(p.px[s]), ch(p.px[s + 1]), ch(p.px[s + 2]), (a * 255.0 + 0.5) as u8]);
            }
        }
    }
    cx.touch([at.0, at.1, at.0 + w, at.1 + h]);
}

/// Pass what has been drawn apart through its filter.
pub(crate) fn run(cx: &mut Cx, f: &Wanted, m: Mat, st: &Style, area: &mut dyn FnMut(&mut Cx) -> Option<Rect>, _depth: usize) {
    if let Some(node) = f.node {
        element(cx, node, m, area);
    }
    if !f.css.is_empty() {
        functions(cx, &f.css, m, st);
    }
}

/// The rectangle of pixels that holds a rectangle of the element's units.
fn pixels(cx: &Cx, r: Rect, m: &Mat) -> Option<((usize, usize), usize, usize)> {
    let pts = [(r.0, r.1), (r.0 + r.2, r.1), (r.0 + r.2, r.1 + r.3), (r.0, r.1 + r.3)].map(|p| m.apply(p));
    let (w, h) = (cx.out.w as f32, cx.out.h as f32);
    let x0 = pts.iter().map(|p| p.0).fold(f32::MAX, f32::min).floor().clamp(0.0, w) as usize;
    let y0 = pts.iter().map(|p| p.1).fold(f32::MAX, f32::min).floor().clamp(0.0, h) as usize;
    let x1 = pts.iter().map(|p| p.0).fold(f32::MIN, f32::max).ceil().clamp(0.0, w) as usize;
    let y1 = pts.iter().map(|p| p.1).fold(f32::MIN, f32::max).ceil().clamp(0.0, h) as usize;
    (x1 > x0 && y1 > y0 && (x1 - x0) * (y1 - y0) <= 3_000_000).then_some(((x0, y0), x1 - x0, y1 - y0))
}

fn element(cx: &mut Cx, node: NodeId, m: Mat, area: &mut dyn FnMut(&mut Cx) -> Option<Rect>) {
    let dom = cx.dom;
    let Some(e) = dom.element(node) else { return };
    let (fst, copied) = standing(cx, node);
    let em = fst.font_size;
    let boxed = e.attr("filterUnits") != Some("userSpaceOnUse");
    let prim_boxed = e.attr("primitiveUnits") == Some("objectBoundingBox");
    let bbox = area(cx);
    // Where the filter works: a tenth more than the box all round, unless it says.
    let region = if boxed {
        let Some(b) = bbox.filter(|b| b.2 > 0.0 && b.3 > 0.0) else { return put(cx, None, (0, 0), 0, 0) };
        let part = |name: &str, or: f32| length(e.attr(name), 1.0, em).unwrap_or(or);
        (b.0 + part("x", -0.1) * b.2, b.1 + part("y", -0.1) * b.3, part("width", 1.2) * b.2, part("height", 1.2) * b.3)
    } else {
        let (vw, vh) = cx.view;
        let part = |name: &str, whole: f32, or: f32| length(e.attr(name), whole, em).unwrap_or(or * whole);
        (part("x", vw, -0.1), part("y", vh, -0.1), part("width", vw, 1.2), part("height", vh, 1.2))
    };
    let Some((at, w, h)) = pixels(cx, region, &m) else { return put(cx, None, (0, 0), 0, 0) };
    let job = Job { w, h, at, m, scale: ((m.a * m.a + m.b * m.b).sqrt(), (m.c * m.c + m.d * m.d).sqrt()), bbox, boxed: prim_boxed, view: cx.view };
    let source = Rc::new(lift(&cx.out, at, w, h));
    let mut named: HashMap<String, Rc<Pic>> = HashMap::default();
    let mut last: Option<Rc<Pic>> = None;
    for &c in &dom.nodes[node].children {
        let Some(pe) = dom.element(c).filter(|pe| is_svg(pe) && pe.tag.starts_with("fe")) else { continue };
        let pst = style(cx, c, &fst, copied).unwrap_or_else(|| fst.clone());
        let linear = pst.svg.linear;
        let input = |name: &str| -> Rc<Pic> {
            match pe.attr(name).map(str::trim) {
                None | Some("") => last.clone().unwrap_or_else(|| source.clone()),
                Some("SourceGraphic") => source.clone(),
                Some("SourceAlpha") => {
                    let mut a = (*source).clone();
                    a.px.chunks_exact_mut(4).for_each(|p| p[..3].fill(0.0));
                    Rc::new(a)
                }
                Some("BackgroundImage" | "BackgroundAlpha" | "FillPaint" | "StrokePaint") => Rc::new(Pic::clear(w, h, linear)),
                Some(n) => named.get(n).cloned().or_else(|| last.clone()).unwrap_or_else(|| source.clone()),
            }
            .lit(linear)
        };
        let num = |name: &str, or: f32| pe.attr(name).and_then(|v| v.trim().parse::<f32>().ok()).unwrap_or(or);
        let part = job.part(pe, em);
        let mut out = match pe.tag.as_str() {
            "feGaussianBlur" => {
                let (sx, sy) = job.pair(pe, "stdDeviation", 0.0);
                blur(&input("in"), w, h, sx, sy)
            }
            "feOffset" => {
                let (dx, dy) = job.sized(num("dx", 0.0), num("dy", 0.0));
                offset(&input("in"), w, h, dx, dy)
            }
            "feFlood" => flood(w, h, pst.svg_own.flood_color, pst.svg_own.flood_opacity, linear),
            "feComposite" => composite(&input("in"), &input("in2"), pe.attr("operator").unwrap_or("over"), [num("k1", 0.0), num("k2", 0.0), num("k3", 0.0), num("k4", 0.0)]),
            "feBlend" => blend(&input("in"), &input("in2"), pe.attr("mode").unwrap_or("normal")),
            "feMerge" => {
                let mut acc = Pic::clear(w, h, linear);
                for &k in &dom.nodes[c].children {
                    let Some(ke) = dom.element(k).filter(|ke| ke.tag == "feMergeNode") else { continue };
                    let top = match ke.attr("in").map(str::trim) {
                        None | Some("") => last.clone().unwrap_or_else(|| source.clone()),
                        Some("SourceGraphic") => source.clone(),
                        Some("SourceAlpha") => {
                            let mut a = (*source).clone();
                            a.px.chunks_exact_mut(4).for_each(|p| p[..3].fill(0.0));
                            Rc::new(a)
                        }
                        Some(n) => named.get(n).cloned().unwrap_or_else(|| Rc::new(Pic::clear(w, h, linear))),
                    }
                    .lit(linear);
                    acc = composite(&top, &acc, "over", [0.0; 4]);
                }
                acc
            }
            "feColorMatrix" => color_matrix(&input("in"), pe),
            "feComponentTransfer" => component_transfer(cx, &input("in"), c),
            "feDropShadow" => {
                let src = input("in");
                let (sx, sy) = job.pair(pe, "stdDeviation", 2.0);
                let (dx, dy) = job.sized(num("dx", 2.0), num("dy", 2.0));
                let shade = composite(&flood(w, h, pst.svg_own.flood_color, pst.svg_own.flood_opacity, linear), &blur(&offset(&src, w, h, dx, dy), w, h, sx, sy), "in", [0.0; 4]);
                composite(&src, &shade, "over", [0.0; 4])
            }
            "feMorphology" => {
                let (rx, ry) = job.pair(pe, "radius", 0.0);
                if rx < 0.0 || ry < 0.0 || (rx < 0.5 && ry < 0.5) { (*input("in")).clone() } else { morphology(&input("in"), w, h, pe.attr("operator") != Some("dilate"), (rx.round() as usize).min(200), (ry.round() as usize).min(200)) }
            }
            "feTile" => tile(&input("in"), w, h),
            "feImage" => (*Rc::new(image(&job, pe, part)).lit(linear)).clone(),
            "feTurbulence" => turbulence(&job, pe, linear),
            "feDisplacementMap" => {
                let pick = |name: &str| ["R", "G", "B", "A"].iter().position(|k| pe.attr(name) == Some(k)).unwrap_or(3);
                let by = num("scale", 0.0);
                displace(&input("in"), &input("in2"), w, h, job.sized(by, by), pick("xChannelSelector"), pick("yChannelSelector"))
            }
            "feConvolveMatrix" => convolve(&input("in"), w, h, pe),
            "feDiffuseLighting" | "feSpecularLighting" => lighting(cx, &job, &input("in"), c, pe, pst.svg_own.lighting_color, linear),
            _ => continue,
        };
        // Nothing of it shows outside its own part of the region.
        if part != [0, 0, w, h] {
            for y in 0..h {
                for x in 0..w {
                    if x < part[0] || x >= part[2] || y < part[1] || y >= part[3] {
                        out.px[(y * w + x) * 4..(y * w + x) * 4 + 4].fill(0.0);
                    }
                }
            }
        }
        out.part = part;
        let out = Rc::new(out);
        if let Some(name) = pe.attr("result") {
            named.insert(name.trim().to_string(), out.clone());
        }
        last = Some(out);
    }
    put(cx, last.as_ref(), at, w, h);
}

/// The filter functions of CSS, one after another, on what has been drawn.
fn functions(cx: &mut Cx, list: &[Filter<f32>], m: Mat, st: &Style) {
    let k = m.scale();
    // Blurs and shadows reach beyond what was drawn.
    let mut reach = 0.0f32;
    for f in list {
        reach += match f {
            Filter::Blur(r) => r * k * 3.0 + 1.0,
            Filter::Shadow(x, y, b, _) => x.abs().max(y.abs()) * k + b * k * 3.0 + 1.0,
            _ => 0.0,
        };
    }
    let d = cx.dirty;
    if d[2] <= d[0] || d[3] <= d[1] {
        return;
    }
    let reach = reach.ceil() as usize;
    let at = (d[0].saturating_sub(reach), d[1].saturating_sub(reach));
    let (w, h) = ((d[2] + reach).min(cx.out.w) - at.0, (d[3] + reach).min(cx.out.h) - at.1);
    if w * h > 3_000_000 {
        return;
    }
    let mut p = lift(&cx.out, at, w, h);
    for f in list {
        p = match *f {
            Filter::Blur(r) => blur(&p, w, h, r * k, r * k),
            Filter::Colors(rows) => recolour(&p, |c| [0, 1, 2, 3].map(|i| if i == 3 { c[3] } else { rows[i][0] * c[0] + rows[i][1] * c[1] + rows[i][2] * c[2] + rows[i][3] })),
            Filter::Opacity(o) => {
                let mut q = p;
                q.px.iter_mut().for_each(|v| *v *= o);
                q
            }
            Filter::Shadow(x, y, b, c) => {
                let shade = composite(&flood(w, h, c.unwrap_or(st.color), 1.0, false), &blur(&offset(&p, w, h, x * k, y * k), w, h, b * k / 2.0, b * k / 2.0), "in", [0.0; 4]);
                composite(&p, &shade, "over", [0.0; 4])
            }
        };
    }
    put(cx, Some(&Rc::new(p)), at, w, h);
}
