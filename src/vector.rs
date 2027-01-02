//! Vector graphics, shared by SVG and the canvas element: transforms, paths, strokes, gradients,
//! and putting shapes on pixels.

use crate::css::Color;
use crate::layout::Image;
use std::rc::Rc;

pub type Pt = (f32, f32);

/// A 2×3 affine transform: x' = a·x + c·y + e, y' = b·x + d·y + f.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mat {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub e: f32,
    pub f: f32,
}

impl Mat {
    pub const ID: Mat = Mat { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 };
    pub fn apply(&self, p: Pt) -> Pt {
        (self.a * p.0 + self.c * p.1 + self.e, self.b * p.0 + self.d * p.1 + self.f)
    }
    /// The transform that applies `inner` first, then `self`.
    pub fn then(&self, inner: &Mat) -> Mat {
        Mat {
            a: self.a * inner.a + self.c * inner.b,
            b: self.b * inner.a + self.d * inner.b,
            c: self.a * inner.c + self.c * inner.d,
            d: self.b * inner.c + self.d * inner.d,
            e: self.a * inner.e + self.c * inner.f + self.e,
            f: self.b * inner.e + self.d * inner.f + self.f,
        }
    }
    pub fn scale(&self) -> f32 {
        (self.a * self.d - self.b * self.c).abs().sqrt()
    }
    pub fn shift(x: f32, y: f32) -> Mat {
        Mat { e: x, f: y, ..Mat::ID }
    }
    pub fn stretch(x: f32, y: f32) -> Mat {
        Mat { a: x, d: y, ..Mat::ID }
    }
    /// The way back, unless everything ends up on a line.
    pub fn inverse(&self) -> Option<Mat> {
        let det = self.a * self.d - self.b * self.c;
        if det.abs() < 1e-12 || !det.is_finite() {
            return None;
        }
        let (a, b, c, d) = (self.d / det, -self.b / det, -self.c / det, self.a / det);
        Some(Mat { a, b, c, d, e: -(a * self.e + c * self.f), f: -(b * self.e + d * self.f) })
    }
}

/// The numbers in an attribute value: "1,2 3-4" is [1, 2, 3, -4].
pub fn numbers(s: &str) -> Vec<f32> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let start = i;
        if b[i] == b'-' || b[i] == b'+' {
            i += 1;
        }
        let mut digits = false;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
            digits = true;
        }
        if i < b.len() && b[i] == b'.' {
            i += 1;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
                digits = true;
            }
        }
        if !digits {
            i = start + 1;
            continue;
        }
        if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
            let mut j = i + 1;
            if j < b.len() && (b[j] == b'-' || b[j] == b'+') {
                j += 1;
            }
            if j < b.len() && b[j].is_ascii_digit() {
                while j < b.len() && b[j].is_ascii_digit() {
                    j += 1;
                }
                i = j;
            }
        }
        if let Ok(v) = s[start..i].parse::<f32>() {
            out.push(v);
        }
    }
    out
}

// ───────────────────────────── paths ─────────────────────────────

/// Lines that together follow a path. Curves are cut up finely enough for the size they are drawn at.
pub struct PathBuilder {
    pub contours: Vec<(Vec<Pt>, bool)>,
    pub cur: Vec<Pt>,
    /// Pixels to a unit.
    pub scale: f32,
}

impl PathBuilder {
    pub fn new(scale: f32) -> PathBuilder {
        PathBuilder { contours: Vec::new(), cur: Vec::new(), scale }
    }
    pub fn finish(&mut self, closed: bool) {
        if self.cur.len() > 1 {
            self.contours.push((std::mem::take(&mut self.cur), closed));
        } else {
            self.cur.clear();
        }
    }
    pub fn move_to(&mut self, p: Pt) {
        self.finish(false);
        self.cur.push(p);
    }
    pub fn line_to(&mut self, p: Pt) {
        self.cur.push(p);
    }
    pub fn last(&self) -> Pt {
        self.cur.last().copied().unwrap_or((0.0, 0.0))
    }
    pub fn cubic(&mut self, c1: Pt, c2: Pt, p: Pt) {
        let p0 = self.last();
        let rough = dist(p0, c1) + dist(c1, c2) + dist(c2, p);
        let n = ((rough * self.scale * 0.4).sqrt().ceil() as usize * 2).clamp(4, 48);
        for i in 1..=n {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            self.cur.push((a * p0.0 + b * c1.0 + c * c2.0 + d * p.0, a * p0.1 + b * c1.1 + c * c2.1 + d * p.1));
        }
    }
    pub fn quad(&mut self, c: Pt, p: Pt) {
        let p0 = self.last();
        let c1 = (p0.0 + (c.0 - p0.0) * 2.0 / 3.0, p0.1 + (c.1 - p0.1) * 2.0 / 3.0);
        let c2 = (p.0 + (c.0 - p.0) * 2.0 / 3.0, p.1 + (c.1 - p.1) * 2.0 / 3.0);
        self.cubic(c1, c2, p);
    }
    /// An elliptical arc from the current point, in the endpoint form paths use.
    pub fn arc(&mut self, rx: f32, ry: f32, rot: f32, large: bool, sweep: bool, p: Pt) {
        let p0 = self.last();
        let (mut rx, mut ry) = (rx.abs(), ry.abs());
        if rx < 1e-6 || ry < 1e-6 || dist(p0, p) < 1e-6 {
            self.cur.push(p);
            return;
        }
        let (sin, cos) = rot.to_radians().sin_cos();
        let (dx, dy) = ((p0.0 - p.0) / 2.0, (p0.1 - p.1) / 2.0);
        let (x1, y1) = (cos * dx + sin * dy, -sin * dx + cos * dy);
        let lambda = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
        if lambda > 1.0 {
            rx *= lambda.sqrt();
            ry *= lambda.sqrt();
        }
        let num = rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1;
        let den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
        let mut k = if den.abs() < 1e-12 { 0.0 } else { (num / den).max(0.0).sqrt() };
        if large == sweep {
            k = -k;
        }
        let (cxp, cyp) = (k * rx * y1 / ry, -k * ry * x1 / rx);
        let (cx, cy) = (cos * cxp - sin * cyp + (p0.0 + p.0) / 2.0, sin * cxp + cos * cyp + (p0.1 + p.1) / 2.0);
        let angle = |ux: f32, uy: f32| uy.atan2(ux);
        let a0 = angle((x1 - cxp) / rx, (y1 - cyp) / ry);
        let mut da = angle((-x1 - cxp) / rx, (-y1 - cyp) / ry) - a0;
        if sweep && da < 0.0 {
            da += std::f32::consts::TAU;
        } else if !sweep && da > 0.0 {
            da -= std::f32::consts::TAU;
        }
        let n = steps(rx.max(ry) * self.scale, da);
        for i in 1..=n {
            let a = a0 + da * i as f32 / n as f32;
            let (s, c) = a.sin_cos();
            self.cur.push((cx + cos * rx * c - sin * ry * s, cy + sin * rx * c + cos * ry * s));
        }
    }
}

pub fn dist(a: Pt, b: Pt) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// One step of a path, with its points where they are and not relative to the one before.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seg {
    Move(Pt),
    Line(Pt),
    Cubic(Pt, Pt, Pt),
    Quad(Pt, Pt),
    /// Radii, turn in degrees, the long way round?, clockwise?, and where it ends.
    Arc(f32, f32, f32, bool, bool, Pt),
    Close,
}

/// The steps of a path's `d` attribute, up to the first mistake in it.
pub fn segments(d: &str) -> Vec<Seg> {
    let b = d.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let mut cmd = b' ';
    let mut start = (0.0f32, 0.0f32);
    let mut cur = (0.0f32, 0.0f32);
    // Whether a contour is under way, as far as closing it goes.
    let mut open = false;
    // The last control point, for the smooth curve commands.
    let mut ctrl: Option<(Pt, bool)> = None;
    let mut guard = 0usize;
    // Read one number; arc flags are single digits that may run together.
    fn num(b: &[u8], i: &mut usize, flag: bool) -> Option<f32> {
        while *i < b.len() && (b[*i].is_ascii_whitespace() || b[*i] == b',') {
            *i += 1;
        }
        if flag {
            let c = *b.get(*i)?;
            if c == b'0' || c == b'1' {
                *i += 1;
                return Some((c - b'0') as f32);
            }
            return None;
        }
        let s = *i;
        if *i < b.len() && (b[*i] == b'-' || b[*i] == b'+') {
            *i += 1;
        }
        let mut digits = false;
        while *i < b.len() && b[*i].is_ascii_digit() {
            *i += 1;
            digits = true;
        }
        if *i < b.len() && b[*i] == b'.' {
            *i += 1;
            while *i < b.len() && b[*i].is_ascii_digit() {
                *i += 1;
                digits = true;
            }
        }
        if !digits {
            *i = s;
            return None;
        }
        if *i < b.len() && (b[*i] == b'e' || b[*i] == b'E') {
            let mut j = *i + 1;
            if j < b.len() && (b[j] == b'-' || b[j] == b'+') {
                j += 1;
            }
            if j < b.len() && b[j].is_ascii_digit() {
                while j < b.len() && b[j].is_ascii_digit() {
                    j += 1;
                }
                *i = j;
            }
        }
        std::str::from_utf8(&b[s..*i]).ok()?.parse().ok()
    }
    loop {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b',') {
            i += 1;
        }
        if i >= b.len() {
            break;
        }
        guard += 1;
        if guard > 200_000 {
            break;
        }
        if b[i].is_ascii_alphabetic() {
            cmd = b[i];
            i += 1;
            if cmd == b'Z' || cmd == b'z' {
                if open {
                    out.push(Seg::Close);
                    cur = start;
                }
                ctrl = None;
                continue;
            }
        } else if cmd == b' ' || cmd == b'Z' || cmd == b'z' {
            break;
        }
        let rel = cmd.is_ascii_lowercase();
        let base = if rel { cur } else { (0.0, 0.0) };
        macro_rules! n {
            () => {
                match num(b, &mut i, false) {
                    Some(v) => v,
                    None => break,
                }
            };
        }
        match cmd.to_ascii_uppercase() {
            b'M' => {
                let p = (base.0 + n!(), base.1 + n!());
                out.push(Seg::Move(p));
                (start, cur) = (p, p);
                // Further pairs are implicit line-tos.
                cmd = if rel { b'l' } else { b'L' };
                ctrl = None;
            }
            b'L' => {
                let p = (base.0 + n!(), base.1 + n!());
                out.push(Seg::Line(p));
                cur = p;
                ctrl = None;
            }
            b'H' => {
                let x = n!();
                cur = (if rel { cur.0 + x } else { x }, cur.1);
                out.push(Seg::Line(cur));
                ctrl = None;
            }
            b'V' => {
                let y = n!();
                cur = (cur.0, if rel { cur.1 + y } else { y });
                out.push(Seg::Line(cur));
                ctrl = None;
            }
            b'C' => {
                let c1 = (base.0 + n!(), base.1 + n!());
                let c2 = (base.0 + n!(), base.1 + n!());
                let p = (base.0 + n!(), base.1 + n!());
                out.push(Seg::Cubic(c1, c2, p));
                cur = p;
                ctrl = Some((c2, true));
            }
            b'S' => {
                let c1 = match ctrl {
                    Some((c, true)) => (2.0 * cur.0 - c.0, 2.0 * cur.1 - c.1),
                    _ => cur,
                };
                let c2 = (base.0 + n!(), base.1 + n!());
                let p = (base.0 + n!(), base.1 + n!());
                out.push(Seg::Cubic(c1, c2, p));
                cur = p;
                ctrl = Some((c2, true));
            }
            b'Q' => {
                let c = (base.0 + n!(), base.1 + n!());
                let p = (base.0 + n!(), base.1 + n!());
                out.push(Seg::Quad(c, p));
                cur = p;
                ctrl = Some((c, false));
            }
            b'T' => {
                let c = match ctrl {
                    Some((c, false)) => (2.0 * cur.0 - c.0, 2.0 * cur.1 - c.1),
                    _ => cur,
                };
                let p = (base.0 + n!(), base.1 + n!());
                out.push(Seg::Quad(c, p));
                cur = p;
                ctrl = Some((c, false));
            }
            b'A' => {
                let (rx, ry, rot) = (n!(), n!(), n!());
                let (Some(large), Some(sweep)) = (num(b, &mut i, true), num(b, &mut i, true)) else { break };
                let p = (base.0 + n!(), base.1 + n!());
                out.push(Seg::Arc(rx, ry, rot, large != 0.0, sweep != 0.0, p));
                cur = p;
                ctrl = None;
            }
            _ => break,
        }
        open = true;
    }
    out
}

/// The contours that follow some steps, each with whether it is closed.
pub fn flatten(segs: &[Seg], scale: f32) -> Vec<(Vec<Pt>, bool)> {
    let mut pb = PathBuilder::new(scale);
    let mut start = (0.0f32, 0.0f32);
    for s in segs {
        if pb.cur.len() > 4_000_000 {
            break;
        }
        match *s {
            Seg::Move(p) => {
                pb.move_to(p);
                start = p;
            }
            Seg::Line(p) => pb.line_to(p),
            Seg::Cubic(c1, c2, p) => pb.cubic(c1, c2, p),
            Seg::Quad(c, p) => pb.quad(c, p),
            Seg::Arc(rx, ry, rot, large, sweep, p) => pb.arc(rx, ry, rot, large, sweep, p),
            Seg::Close => {
                if !pb.cur.is_empty() {
                    pb.cur.push(start);
                    pb.finish(true);
                    pb.cur.push(start);
                }
            }
        }
    }
    pb.finish(false);
    pb.contours
}

/// The contours of a path's `d` attribute, each with whether it is closed.
pub fn path(d: &str, scale: f32) -> Vec<(Vec<Pt>, bool)> {
    flatten(&segments(d), scale)
}

/// A point where the steps of a path meet, with the ways (in radians) the path comes into it and leaves it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Corner {
    pub at: Pt,
    pub into: Option<f32>,
    pub out: Option<f32>,
}

impl Corner {
    /// The way a marker here points: between the way in and the way out.
    pub fn angle(&self) -> f32 {
        match (self.into, self.out) {
            (Some(a), Some(b)) => (a.sin() + b.sin()).atan2(a.cos() + b.cos()),
            (Some(a), None) | (None, Some(a)) => a,
            (None, None) => 0.0,
        }
    }
}

/// The corners of a path: where it starts, where each step ends, and where a closed part comes back to.
pub fn corners(segs: &[Seg]) -> Vec<Corner> {
    let mut out: Vec<Corner> = Vec::new();
    let (mut cur, mut first) = ((0.0f32, 0.0f32), 0usize);
    let way = |a: Pt, b: Pt| (dist(a, b) > 1e-6).then(|| (b.1 - a.1).atan2(b.0 - a.0));
    for s in segs {
        // The step as lines, for the ways it starts and ends.
        let mut pb = PathBuilder::new(1.0);
        pb.cur.push(cur);
        let end = match *s {
            Seg::Move(p) => {
                first = out.len();
                out.push(Corner { at: p, into: None, out: None });
                cur = p;
                continue;
            }
            Seg::Line(p) => {
                pb.line_to(p);
                p
            }
            Seg::Cubic(c1, c2, p) => {
                pb.cubic(c1, c2, p);
                p
            }
            Seg::Quad(c, p) => {
                pb.quad(c, p);
                p
            }
            Seg::Arc(rx, ry, rot, large, sweep, p) => {
                pb.arc(rx, ry, rot, large, sweep, p);
                p
            }
            Seg::Close => {
                let Some(start) = out.get(first).map(|c| c.at) else { continue };
                pb.line_to(start);
                start
            }
        };
        let pts = &pb.cur;
        let leaving = pts.windows(2).find_map(|w| way(w[0], w[1]));
        let arriving = pts.windows(2).rev().find_map(|w| way(w[0], w[1]));
        if out.is_empty() {
            out.push(Corner { at: cur, into: None, out: None });
        }
        if let Some(last) = out.last_mut() {
            last.out = leaving.or(last.out);
        }
        if *s == Seg::Close {
            // Where a closed part begins and ends, the path both arrives and leaves.
            let into = arriving.or(out.last().and_then(|c| c.into));
            let leaves = out[first].out;
            out[first].into = into;
            out.push(Corner { at: end, into, out: leaves });
        } else {
            out.push(Corner { at: end, into: arriving, out: None });
        }
        cur = end;
    }
    out
}

/// How long some lines are, all told.
pub fn length(contours: &[(Vec<Pt>, bool)]) -> f32 {
    contours.iter().flat_map(|c| c.0.windows(2)).map(|w| dist(w[0], w[1])).sum()
}

/// The point this far along some lines, and the way they run there. Past either end, the end itself.
pub fn point_at(contours: &[(Vec<Pt>, bool)], far: f32) -> Option<(Pt, f32)> {
    let mut left = far.max(0.0);
    let mut last = None;
    for w in contours.iter().flat_map(|c| c.0.windows(2)) {
        let len = dist(w[0], w[1]);
        if len <= 0.0 {
            continue;
        }
        let angle = (w[1].1 - w[0].1).atan2(w[1].0 - w[0].0);
        if left <= len {
            let t = left / len;
            return Some(((w[0].0 + (w[1].0 - w[0].0) * t, w[0].1 + (w[1].1 - w[0].1) * t), angle));
        }
        left -= len;
        last = Some((w[1], angle));
    }
    last.or_else(|| contours.iter().find_map(|c| c.0.first().map(|p| (*p, 0.0))))
}

/// How many lines a turn by `angle` on a circle of this many pixels takes.
pub fn steps(radius: f32, angle: f32) -> usize {
    ((angle.abs() / (0.35 / radius.max(0.5)).sqrt().clamp(0.02, 0.4)).ceil() as usize).clamp(2, 400)
}

pub fn ellipse(cx: f32, cy: f32, rx: f32, ry: f32, scale: f32) -> Vec<Pt> {
    let n = steps(rx.max(ry) * scale, std::f32::consts::TAU);
    (0..=n)
        .map(|i| {
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            (cx + rx * a.cos(), cy + ry * a.sin())
        })
        .collect()
}

// ───────────────────────────── shapes to pixels ─────────────────────────────

/// How much of each pixel in a rectangle a shape covers.
pub struct Mask {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
    pub cov: Vec<u8>,
}

/// Closed contours (in pixels) on a surface of `w` by `h`. Each edge adds its signed coverage to
/// an accumulation buffer; a running sum along each row then gives the winding at every pixel.
pub fn cover(contours: &[Vec<Pt>], w: usize, h: usize, evenodd: bool) -> Option<Mask> {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in contours.iter().flatten() {
        if !p.0.is_finite() || !p.1.is_finite() {
            return None;
        }
        x0 = x0.min(p.0);
        y0 = y0.min(p.1);
        x1 = x1.max(p.0);
        y1 = y1.max(p.1);
    }
    let bx0 = (x0.floor().max(0.0)) as usize;
    let by0 = (y0.floor().max(0.0)) as usize;
    let bx1 = (x1.ceil().min(w as f32).max(0.0)) as usize;
    let by1 = (y1.ceil().min(h as f32).max(0.0)) as usize;
    if bx1 <= bx0 || by1 <= by0 {
        return None;
    }
    let (bw, bh) = (bx1 - bx0, by1 - by0);
    let stride = bw + 2;
    let mut acc = vec![0.0f32; stride * bh + 2];
    let (ox, oy) = (bx0 as f32, by0 as f32);
    for c in contours {
        for i in 0..c.len() {
            let (p, q) = (c[i], c[(i + 1) % c.len()]);
            fold(&mut acc, stride, bw as f32, bh, (p.0 - ox, p.1 - oy), (q.0 - ox, q.1 - oy));
        }
    }
    let mut cov = vec![0u8; bw * bh];
    for y in 0..bh {
        let mut sum = 0.0f32;
        for (x, out) in cov[y * bw..(y + 1) * bw].iter_mut().enumerate() {
            sum += acc[y * stride + x];
            let c = if evenodd {
                let m = sum.abs() % 2.0;
                if m > 1.0 { 2.0 - m } else { m }
            } else {
                sum.abs().min(1.0)
            };
            *out = (c * 255.0 + 0.5) as u8;
        }
    }
    Some(Mask { x: bx0, y: by0, w: bw, h: bh, cov })
}

/// An edge whose parts beyond the sides are moved onto them, so that the winding inside stays right.
fn fold(acc: &mut [f32], stride: usize, w: f32, h: usize, p: Pt, q: Pt) {
    if p.0.min(q.0) >= 0.0 && p.0.max(q.0) <= w {
        return edge(acc, stride, h, p, q);
    }
    // Cut where the edge crosses a side.
    let mut cuts = [0.0f32, 1.0, 1.0, 1.0];
    let mut n = 1;
    for side in [0.0, w] {
        let t = (side - p.0) / (q.0 - p.0);
        if t > 0.0 && t < 1.0 {
            cuts[n] = t;
            n += 1;
        }
    }
    cuts[1..n].sort_by(f32::total_cmp);
    cuts[n] = 1.0;
    let at = |t: f32| ((p.0 + (q.0 - p.0) * t).clamp(0.0, w), if t == 1.0 { q.1 } else { p.1 + (q.1 - p.1) * t });
    for i in 0..n {
        edge(acc, stride, h, at(cuts[i]), at(cuts[i + 1]));
    }
}

fn edge(acc: &mut [f32], stride: usize, h: usize, p0: Pt, p1: Pt) {
    if (p0.1 - p1.1).abs() < 1e-9 {
        return;
    }
    let (dir, p0, p1) = if p0.1 < p1.1 { (1.0f32, p0, p1) } else { (-1.0f32, p1, p0) };
    let dxdy = (p1.0 - p0.0) / (p1.1 - p0.1);
    let mut x = p0.0;
    if p0.1 < 0.0 {
        x -= p0.1 * dxdy;
    }
    let y_start = p0.1.max(0.0) as usize;
    let y_end = (p1.1.ceil().max(0.0) as usize).min(h);
    for y in y_start..y_end {
        let line = y * stride;
        let dy = ((y + 1) as f32).min(p1.1) - (y as f32).max(p0.1);
        if dy <= 0.0 {
            continue;
        }
        let xnext = x + dxdy * dy;
        let d = dy * dir;
        let (xa, xb) = if x < xnext { (x, xnext) } else { (xnext, x) };
        let xa_floor = xa.floor();
        let xai = xa_floor as usize;
        let xb_ceil = xb.ceil();
        let xbi = xb_ceil as usize;
        if xbi <= xai + 1 {
            let xmf = 0.5 * (x + xnext) - xa_floor;
            acc[line + xai] += d - d * xmf;
            acc[line + xai + 1] += d * xmf;
        } else {
            let s = 1.0 / (xb - xa);
            let xaf = xa - xa_floor;
            let a0 = 0.5 * s * (1.0 - xaf) * (1.0 - xaf);
            let xbf = xb - xb_ceil + 1.0;
            let am = 0.5 * s * xbf * xbf;
            acc[line + xai] += d * a0;
            if xbi == xai + 2 {
                acc[line + xai + 1] += d * (1.0 - a0 - am);
            } else {
                let a1 = s * (1.5 - xaf);
                acc[line + xai + 1] += d * (a1 - a0);
                for xi in xai + 2..xbi - 1 {
                    acc[line + xi] += d * s;
                }
                let a2 = a1 + (xbi - xai - 3) as f32 * s;
                acc[line + xbi - 1] += d * (1.0 - a2 - am);
            }
            acc[line + xbi] += d * am;
        }
        x = xnext;
    }
}

// ───────────────────────────── strokes ─────────────────────────────

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Cap {
    Butt,
    Round,
    Square,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Join {
    Miter,
    Round,
    Bevel,
}

#[derive(Clone, Debug)]
pub struct Pen {
    pub width: f32,
    pub cap: Cap,
    pub join: Join,
    pub miter: f32,
    pub dash: Vec<f32>,
    pub dash_offset: f32,
}

impl Default for Pen {
    fn default() -> Pen {
        Pen { width: 1.0, cap: Cap::Butt, join: Join::Miter, miter: 10.0, dash: Vec::new(), dash_offset: 0.0 }
    }
}

fn signed_area(c: &[Pt]) -> f32 {
    (0..c.len()).map(|i| (c[i], c[(i + 1) % c.len()])).map(|(p, q)| p.0 * q.1 - q.0 * p.1).sum::<f32>() / 2.0
}

/// Cut a line into its dashes.
fn dashes(points: &[Pt], closed: bool, pen: &Pen, out: &mut Vec<(Vec<Pt>, bool)>) {
    let whole: f32 = pen.dash.iter().sum();
    let length: f32 = points.windows(2).map(|w| dist(w[0], w[1])).sum();
    if !(whole > 0.0 && whole.is_finite() && length.is_finite()) || length / whole > 100_000.0 {
        out.push((points.to_vec(), closed));
        return;
    }
    // An odd list is gone through twice.
    let n = pen.dash.len();
    let mut at = pen.dash_offset.rem_euclid(if n % 2 == 1 { whole * 2.0 } else { whole });
    let mut i = 0;
    while at >= pen.dash[i % n] {
        at -= pen.dash[i % n];
        i += 1;
    }
    let mut left = pen.dash[i % n] - at;
    let mut cur = if i % 2 == 0 { vec![points[0]] } else { Vec::new() };
    let first_on = i % 2 == 0;
    let begin = out.len();
    for w in points.windows(2) {
        let len = dist(w[0], w[1]);
        let mut done = 0.0;
        while len - done > left {
            done += left;
            let p = (w[0].0 + (w[1].0 - w[0].0) * done / len, w[0].1 + (w[1].1 - w[0].1) * done / len);
            if i % 2 == 0 {
                cur.push(p);
                out.push((std::mem::take(&mut cur), false));
            } else {
                cur = vec![p];
            }
            i += 1;
            left = pen.dash[i % n];
        }
        left -= len - done;
        if i % 2 == 0 {
            cur.push(w[1]);
        }
    }
    if cur.len() > 1 {
        // The last dash of a closed line runs on into the first.
        if closed && first_on && out.len() > begin {
            cur.extend_from_slice(&out[begin].0[1..]);
            out[begin].0 = cur;
        } else {
            out.push((cur, false));
        }
    }
}

/// The outlines of stroked lines, as polygons that all wind the same way.
pub fn stroke(lines: &[(Vec<Pt>, bool)], pen: &Pen, scale: f32) -> Vec<Vec<Pt>> {
    let hw = pen.width / 2.0;
    let mut out: Vec<Vec<Pt>> = Vec::new();
    if !(hw > 0.0 && hw.is_finite()) {
        return out;
    }
    let mut dashed = Vec::new();
    let lines = if pen.dash.is_empty() {
        lines
    } else {
        for (c, closed) in lines.iter().filter(|l| l.0.len() > 1) {
            dashes(c, *closed, pen, &mut dashed);
        }
        &dashed
    };
    let mut push = |mut poly: Vec<Pt>| {
        if signed_area(&poly) < 0.0 {
            poly.reverse();
        }
        out.push(poly);
    };
    let round = steps(hw * scale, std::f32::consts::TAU).max(6);
    let dot = |c: Pt| -> Vec<Pt> {
        (0..round)
            .map(|i| {
                let (s, k) = (i as f32 / round as f32 * std::f32::consts::TAU).sin_cos();
                (c.0 + hw * k, c.1 + hw * s)
            })
            .collect()
    };
    for (points, closed) in lines {
        let mut pts: Vec<Pt> = Vec::with_capacity(points.len());
        for &p in points {
            if pts.last().is_none_or(|&l| dist(l, p) > 1e-5) {
                pts.push(p);
            }
        }
        let mut closed = *closed;
        if closed && pts.len() > 1 && dist(pts[0], pts[pts.len() - 1]) <= 1e-5 {
            pts.pop();
        }
        let n = pts.len();
        if n < 2 {
            // A line of no length still has its caps.
            if let Some(&p) = pts.first() {
                match pen.cap {
                    Cap::Round => push(dot(p)),
                    Cap::Square => push(vec![(p.0 - hw, p.1 - hw), (p.0 + hw, p.1 - hw), (p.0 + hw, p.1 + hw), (p.0 - hw, p.1 + hw)]),
                    Cap::Butt => {}
                }
            }
            continue;
        }
        closed &= n > 2;
        let way = |i: usize| {
            let (p, q) = (pts[i % n], pts[(i + 1) % n]);
            let l = dist(p, q);
            ((q.0 - p.0) / l, (q.1 - p.1) / l)
        };
        let segments = if closed { n } else { n - 1 };
        for i in 0..segments {
            let (mut p, mut q, d) = (pts[i], pts[(i + 1) % n], way(i));
            if pen.cap == Cap::Square && !closed {
                if i == 0 {
                    p = (p.0 - d.0 * hw, p.1 - d.1 * hw);
                }
                if i == segments - 1 {
                    q = (q.0 + d.0 * hw, q.1 + d.1 * hw);
                }
            }
            let (nx, ny) = (-d.1 * hw, d.0 * hw);
            push(vec![(p.0 + nx, p.1 + ny), (q.0 + nx, q.1 + ny), (q.0 - nx, q.1 - ny), (p.0 - nx, p.1 - ny)]);
        }
        for i in if closed { 0..n } else { 1..n - 1 } {
            let (a, b, p) = (way((i + n - 1) % n), way(i), pts[i]);
            let (cross, along) = (a.0 * b.1 - a.1 * b.0, a.0 * b.0 + a.1 * b.1);
            if cross.abs() < 1e-4 && along > 0.0 {
                continue;
            }
            if pen.join == Join::Round && hw * scale > 0.4 && along < 0.98 {
                push(dot(p));
                continue;
            }
            // The gap is on the outside of the turn.
            let s = if cross > 0.0 { -hw } else { hw };
            let (u, v) = ((p.0 - a.1 * s, p.1 + a.0 * s), (p.0 - b.1 * s, p.1 + b.0 * s));
            // How far the tip is, in half widths: 1 / sin(half the angle between the lines).
            let k = ((1.0 + along) / 2.0).max(0.0).sqrt();
            if (pen.join == Join::Miter || along >= 0.98) && k > 1e-3 && 1.0 / k <= pen.miter.max(1.0) {
                let mid = ((u.0 + v.0) / 2.0 - p.0, (u.1 + v.1) / 2.0 - p.1);
                push(vec![p, u, (p.0 + mid.0 / (k * k), p.1 + mid.1 / (k * k)), v]);
            } else {
                push(vec![p, u, v]);
            }
        }
        if pen.cap == Cap::Round && !closed {
            push(dot(pts[0]));
            push(dot(pts[n - 1]));
        }
    }
    out
}

// ───────────────────────────── what shapes are filled with ─────────────────────────────

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Spread {
    Pad,
    Repeat,
    Reflect,
}

#[derive(Clone, Debug)]
pub enum Along {
    Line(Pt, Pt),
    /// From one circle to another.
    Circles(Pt, f32, Pt, f32),
    /// Around a point, from an angle.
    Turn(Pt, f32),
}

#[derive(Clone)]
pub struct Ramp {
    pub along: Along,
    /// Positions that do not decrease, with their colours.
    pub stops: Vec<(f32, Color)>,
    pub spread: Spread,
    /// From pixels to the gradient's own space.
    pub back: Mat,
}

/// A picture as a source of colour.
#[derive(Clone)]
pub struct Tile {
    pub img: Rc<Image>,
    /// From pixels to pixels of the picture.
    pub back: Mat,
    pub repeat: (bool, bool),
    pub smooth: bool,
    /// The part of the picture to use: colours never come from outside it.
    pub part: (f32, f32, f32, f32),
}

#[derive(Clone)]
pub enum Source {
    Color(Color),
    Ramp(Ramp),
    Tile(Tile),
}

/// Red, green and blue from 0 to 255, alpha from 0 to 1; not premultiplied.
pub type Rgba = [f32; 4];

fn rgba(c: Color) -> Rgba {
    [c.r as f32, c.g as f32, c.b as f32, c.a as f32 / 255.0]
}

impl Ramp {
    fn at(&self, x: f32, y: f32) -> Rgba {
        const NONE: Rgba = [0.0; 4];
        let p = self.back.apply((x, y));
        let t = match self.along {
            Along::Line(a, b) => {
                let d = (b.0 - a.0, b.1 - a.1);
                ((p.0 - a.0) * d.0 + (p.1 - a.1) * d.1) / (d.0 * d.0 + d.1 * d.1)
            }
            Along::Turn(c, from) => ((p.1 - c.1).atan2(p.0 - c.0) - from).rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU,
            Along::Circles(c0, r0, c1, r1) => {
                let (cd, pd, dr) = ((c1.0 - c0.0, c1.1 - c0.1), (p.0 - c0.0, p.1 - c0.1), r1 - r0);
                let a = cd.0 * cd.0 + cd.1 * cd.1 - dr * dr;
                let b = pd.0 * cd.0 + pd.1 * cd.1 + r0 * dr;
                let c = pd.0 * pd.0 + pd.1 * pd.1 - r0 * r0;
                let found = if a.abs() < 1e-6 {
                    [c / (2.0 * b), f32::NAN]
                } else {
                    let disc = b * b - a * c;
                    if disc < 0.0 {
                        return NONE;
                    }
                    let (s, t) = ((b + disc.sqrt()) / a, (b - disc.sqrt()) / a);
                    [s.max(t), s.min(t)]
                };
                // The last circle through this point that has a size.
                match found.into_iter().find(|t| t.is_finite() && r0 + t * dr >= 0.0) {
                    Some(t) => t,
                    None => return NONE,
                }
            }
        };
        if !t.is_finite() {
            return NONE;
        }
        let t = match self.spread {
            Spread::Pad => t,
            Spread::Repeat => t.rem_euclid(1.0),
            Spread::Reflect => 1.0 - (t.rem_euclid(2.0) - 1.0).abs(),
        };
        let i = self.stops.partition_point(|s| s.0 <= t);
        match (i, self.stops.len()) {
            (_, 0) => NONE,
            (0, _) => rgba(self.stops[0].1),
            (i, n) if i == n => rgba(self.stops[n - 1].1),
            _ => {
                let ((t0, a), (t1, b)) = (self.stops[i - 1], self.stops[i]);
                let (f, a, b) = ((t - t0) / (t1 - t0), rgba(a), rgba(b));
                [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f, a[2] + (b[2] - a[2]) * f, a[3] + (b[3] - a[3]) * f]
            }
        }
    }
}

impl Tile {
    /// The whole of a picture, drawn by `m` from its own pixels.
    pub fn new(img: Rc<Image>, m: Mat, repeat: (bool, bool), smooth: bool) -> Option<Tile> {
        let part = (0.0, 0.0, img.w as f32, img.h as f32);
        Some(Tile { back: m.inverse()?, img, repeat, smooth, part })
    }

    /// The picture at a size close to the one it is drawn at, with what leads from one to the other.
    fn fitting(&self) -> (&Image, f32, f32) {
        if !self.smooth {
            return (&self.img, 1.0, 1.0);
        }
        // Pixels of the picture to one on the surface.
        let k = self.back.scale().max(1e-3);
        let img = self.img.for_size(self.img.w as f32 / k, self.img.h as f32 / k);
        (img, img.w as f32 / self.img.w as f32, img.h as f32 / self.img.h as f32)
    }

    fn at(&self, img: &Image, kx: f32, ky: f32, x: f32, y: f32) -> Rgba {
        let p = self.back.apply((x, y));
        let (w, h) = (img.w as i64, img.h as i64);
        let inside = |v: f32, size: f32, again: bool| again || (v >= -0.5 && v <= size + 0.5);
        if !p.0.is_finite() || !p.1.is_finite() || !inside(p.0, self.img.w as f32, self.repeat.0) || !inside(p.1, self.img.h as f32, self.repeat.1) {
            return [0.0; 4];
        }
        let (x0, y0) = ((self.part.0 * kx) as i64, (self.part.1 * ky) as i64);
        let (x1, y1) = ((((self.part.2 * kx).ceil()) as i64).min(w).max(x0 + 1), (((self.part.3 * ky).ceil()) as i64).min(h).max(y0 + 1));
        let get = |x: i64, y: i64| {
            let x = if self.repeat.0 { x.rem_euclid(w) } else { x.clamp(x0, x1 - 1) };
            let y = if self.repeat.1 { y.rem_euclid(h) } else { y.clamp(y0, y1 - 1) };
            let i = ((y * w + x) * 4) as usize;
            &img.rgba[i..i + 4]
        };
        let (u, v) = (p.0 * kx, p.1 * ky);
        if !self.smooth {
            let c = get(u.floor() as i64, v.floor() as i64);
            return [c[0] as f32, c[1] as f32, c[2] as f32, c[3] as f32 / 255.0];
        }
        let (u, v) = (u - 0.5, v - 0.5);
        let (fu, fv) = (u - u.floor(), v - v.floor());
        let (u, v) = (u.floor() as i64, v.floor() as i64);
        if fu < 0.004 && fv < 0.004 {
            let c = get(u, v);
            return [c[0] as f32, c[1] as f32, c[2] as f32, c[3] as f32 / 255.0];
        }
        let mut sum = [0.0f32; 4];
        for (dx, dy, k) in [(0, 0, (1.0 - fu) * (1.0 - fv)), (1, 0, fu * (1.0 - fv)), (0, 1, (1.0 - fu) * fv), (1, 1, fu * fv)] {
            let c = get(u + dx, v + dy);
            let a = c[3] as f32 / 255.0 * k;
            for i in 0..3 {
                sum[i] += c[i] as f32 * a;
            }
            sum[3] += a;
        }
        if sum[3] > 0.0 {
            for i in 0..3 {
                sum[i] /= sum[3];
            }
        }
        sum
    }
}

// ───────────────────────────── putting them together ─────────────────────────────

/// How new colours meet the ones already there.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Op {
    SourceOver,
    SourceIn,
    SourceOut,
    SourceAtop,
    DestinationOver,
    DestinationIn,
    DestinationOut,
    DestinationAtop,
    Lighter,
    Copy,
    Xor,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    ColorDodge,
    ColorBurn,
    HardLight,
    SoftLight,
    Difference,
    Exclusion,
    Hue,
    Saturation,
    Color,
    Luminosity,
}

const OPS: [(&str, Op); 26] = [
    ("source-over", Op::SourceOver),
    ("source-in", Op::SourceIn),
    ("source-out", Op::SourceOut),
    ("source-atop", Op::SourceAtop),
    ("destination-over", Op::DestinationOver),
    ("destination-in", Op::DestinationIn),
    ("destination-out", Op::DestinationOut),
    ("destination-atop", Op::DestinationAtop),
    ("lighter", Op::Lighter),
    ("copy", Op::Copy),
    ("xor", Op::Xor),
    ("multiply", Op::Multiply),
    ("screen", Op::Screen),
    ("overlay", Op::Overlay),
    ("darken", Op::Darken),
    ("lighten", Op::Lighten),
    ("color-dodge", Op::ColorDodge),
    ("color-burn", Op::ColorBurn),
    ("hard-light", Op::HardLight),
    ("soft-light", Op::SoftLight),
    ("difference", Op::Difference),
    ("exclusion", Op::Exclusion),
    ("hue", Op::Hue),
    ("saturation", Op::Saturation),
    ("color", Op::Color),
    ("luminosity", Op::Luminosity),
];

fn lum(c: [f32; 3]) -> f32 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}

fn sat(c: [f32; 3]) -> f32 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}

fn with_lum(c: [f32; 3], l: f32) -> [f32; 3] {
    let d = l - lum(c);
    let mut c = c.map(|v| v + d);
    let (l, lo, hi) = (lum(c), c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
    if lo < 0.0 {
        c = c.map(|v| l + (v - l) * l / (l - lo));
    }
    if hi > 1.0 {
        c = c.map(|v| l + (v - l) * (1.0 - l) / (hi - l));
    }
    c
}

fn with_sat(c: [f32; 3], s: f32) -> [f32; 3] {
    let (lo, d) = (c[0].min(c[1]).min(c[2]), sat(c));
    if d <= 0.0 { [0.0; 3] } else { c.map(|v| (v - lo) * s / d) }
}

impl Op {
    pub fn named(s: &str) -> Option<Op> {
        OPS.iter().find(|o| o.0 == s).map(|o| o.1)
    }
    /// Does it change pixels that nothing is drawn on?
    fn everywhere(self) -> bool {
        matches!(self, Op::SourceIn | Op::SourceOut | Op::DestinationIn | Op::DestinationAtop | Op::Copy)
    }
    /// Mix a backdrop with a source, both opaque, from 0 to 1.
    pub fn mix(self, b: [f32; 3], s: [f32; 3]) -> [f32; 3] {
        fn hard(b: f32, s: f32) -> f32 {
            if s <= 0.5 { 2.0 * b * s } else { 1.0 - 2.0 * (1.0 - b) * (1.0 - s) }
        }
        let f = |g: fn(f32, f32) -> f32| [g(b[0], s[0]), g(b[1], s[1]), g(b[2], s[2])];
        match self {
            Op::Multiply => f(|b, s| b * s),
            Op::Screen => f(|b, s| b + s - b * s),
            Op::Overlay => f(|b, s| hard(s, b)),
            Op::Darken => f(f32::min),
            Op::Lighten => f(f32::max),
            Op::ColorDodge => f(|b, s| if b <= 0.0 { 0.0 } else if s >= 1.0 { 1.0 } else { (b / (1.0 - s)).min(1.0) }),
            Op::ColorBurn => f(|b, s| if b >= 1.0 { 1.0 } else if s <= 0.0 { 0.0 } else { 1.0 - ((1.0 - b) / s).min(1.0) }),
            Op::HardLight => f(hard),
            Op::SoftLight => f(|b, s| {
                if s <= 0.5 {
                    b - (1.0 - 2.0 * s) * b * (1.0 - b)
                } else {
                    let d = if b <= 0.25 { ((16.0 * b - 12.0) * b + 4.0) * b } else { b.sqrt() };
                    b + (2.0 * s - 1.0) * (d - b)
                }
            }),
            Op::Difference => f(|b, s| (b - s).abs()),
            Op::Exclusion => f(|b, s| b + s - 2.0 * b * s),
            Op::Hue => with_lum(with_sat(s, sat(b)), lum(b)),
            Op::Saturation => with_lum(with_sat(b, sat(s)), lum(b)),
            Op::Color => with_lum(s, lum(b)),
            Op::Luminosity => with_lum(b, lum(s)),
            _ => s,
        }
    }
}

/// A surface to draw on.
#[derive(Clone)]
pub struct Raster {
    pub w: usize,
    pub h: usize,
    /// Straight (not premultiplied) RGBA.
    pub px: Vec<u8>,
}

/// What a source is at each pixel of the surface.
pub fn colours(src: &Source) -> impl Fn(usize, usize) -> Rgba + '_ {
    let fitted = match src {
        Source::Tile(t) => Some((t, t.fitting())),
        _ => None,
    };
    let flat = match src {
        Source::Color(c) => Some(rgba(*c)),
        _ => None,
    };
    move |x: usize, y: usize| match (&flat, src, &fitted) {
        (Some(c), ..) => *c,
        (_, Source::Ramp(r), _) => r.at(x as f32 + 0.5, y as f32 + 0.5),
        (.., Some((t, (img, kx, ky)))) => t.at(img, *kx, *ky, x as f32 + 0.5, y as f32 + 0.5),
        _ => [0.0; 4],
    }
}

impl Raster {
    pub fn new(w: usize, h: usize) -> Raster {
        Raster { w, h, px: vec![0; w * h * 4] }
    }

    pub fn fill(&mut self, contours: &[Vec<Pt>], evenodd: bool, src: &Source, alpha: f32, clip: Option<&[u8]>, op: Op) {
        match cover(contours, self.w, self.h, evenodd) {
            Some(m) => self.apply(&m, src, alpha, clip, op),
            None if op.everywhere() => self.apply(&Mask { x: 0, y: 0, w: 0, h: 0, cov: Vec::new() }, src, alpha, clip, op),
            None => {}
        }
    }

    /// Put a source on the surface through a mask, within a clip (as large as the surface).
    pub fn apply(&mut self, m: &Mask, src: &Source, alpha: f32, clip: Option<&[u8]>, op: Op) {
        let color = colours(src);
        if op == Op::SourceOver {
            for y in 0..m.h {
                let row = (m.y + y) * self.w + m.x;
                for x in 0..m.w {
                    let mut cov = m.cov[y * m.w + x] as f32 / 255.0;
                    if cov == 0.0 {
                        continue;
                    }
                    if let Some(c) = clip {
                        cov *= c[row + x] as f32 / 255.0;
                    }
                    let c = color(m.x + x, m.y + y);
                    let sa = c[3] * cov * alpha;
                    if sa <= 0.0 {
                        continue;
                    }
                    let d = &mut self.px[(row + x) * 4..(row + x) * 4 + 4];
                    if sa >= 0.999 {
                        d.copy_from_slice(&[(c[0] + 0.5) as u8, (c[1] + 0.5) as u8, (c[2] + 0.5) as u8, 255]);
                        continue;
                    }
                    let da = d[3] as f32 / 255.0 * (1.0 - sa);
                    let oa = sa + da;
                    for k in 0..3 {
                        d[k] = ((c[k] * sa + d[k] as f32 * da) / oa + 0.5) as u8;
                    }
                    d[3] = (oa * 255.0 + 0.5) as u8;
                }
            }
            return;
        }
        let (x0, y0, x1, y1) = if op.everywhere() { (0, 0, self.w, self.h) } else { (m.x, m.y, m.x + m.w, m.y + m.h) };
        for y in y0..y1 {
            for x in x0..x1 {
                let i = y * self.w + x;
                let k = clip.map_or(1.0, |c| c[i] as f32 / 255.0);
                let within = x >= m.x && x < m.x + m.w && y >= m.y && y < m.y + m.h;
                let cov = if within { m.cov[(y - m.y) * m.w + x - m.x] as f32 / 255.0 } else { 0.0 };
                if k == 0.0 || (cov == 0.0 && !op.everywhere()) {
                    continue;
                }
                let c = if cov > 0.0 { color(x, y) } else { [0.0; 4] };
                let d = &mut self.px[i * 4..i * 4 + 4];
                let (sa, da) = (c[3] * cov * alpha, d[3] as f32 / 255.0);
                let (fa, fb) = match op {
                    Op::SourceIn => (da, 0.0),
                    Op::SourceOut => (1.0 - da, 0.0),
                    Op::SourceAtop => (da, 1.0 - sa),
                    Op::DestinationOver => (1.0 - da, 1.0),
                    Op::DestinationIn => (0.0, sa),
                    Op::DestinationOut => (0.0, 1.0 - sa),
                    Op::DestinationAtop => (1.0 - da, sa),
                    Op::Lighter => (1.0, 1.0),
                    Op::Copy => (1.0, 0.0),
                    Op::Xor => (1.0 - da, 1.0 - sa),
                    _ => (1.0, 1.0 - sa),
                };
                let s = [c[0] / 255.0, c[1] / 255.0, c[2] / 255.0];
                let b = [d[0] as f32 / 255.0, d[1] as f32 / 255.0, d[2] as f32 / 255.0];
                let s = if da > 0.0 && op as u8 >= Op::Multiply as u8 {
                    let m = op.mix(b, s);
                    [0, 1, 2].map(|i| s[i] * (1.0 - da) + m[i] * da)
                } else {
                    s
                };
                // Premultiplied, and only as much of it as the clip lets through.
                let oa = (sa * fa + da * fb).min(1.0) * k + da * (1.0 - k);
                for j in 0..3 {
                    let v = (s[j] * sa * fa + b[j] * da * fb).min(1.0) * k + b[j] * da * (1.0 - k);
                    d[j] = if oa > 0.0 { (v / oa * 255.0 + 0.5).min(255.0) as u8 } else { 0 };
                }
                d[3] = (oa * 255.0 + 0.5) as u8;
            }
        }
    }
}
