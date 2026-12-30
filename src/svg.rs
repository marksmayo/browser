//! SVG: turns an `<svg>` element (in a page, or a file used as an image) into pixels.
//! Covers what icons, logos and simple illustrations use: paths, basic shapes, fills, strokes,
//! transforms, groups, `<use>` and a view box. Gradients paint as their first stop.

use crate::css::{parse_color, tokenize, Color, Display};
use crate::dom::{Dom, NodeId};
use crate::layout::Image;
use crate::style::StyleTree;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

type Pt = (f32, f32);

/// A 2×3 affine transform: x' = a·x + c·y + e, y' = b·x + d·y + f.
#[derive(Clone, Copy)]
struct Mat {
    a: f32,
    b: f32,
    c: f32,
    d: f32,
    e: f32,
    f: f32,
}

impl Mat {
    const ID: Mat = Mat { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 };
    fn apply(&self, p: Pt) -> Pt {
        (self.a * p.0 + self.c * p.1 + self.e, self.b * p.0 + self.d * p.1 + self.f)
    }
    /// The transform that applies `inner` first, then `self`.
    fn then(&self, inner: &Mat) -> Mat {
        Mat {
            a: self.a * inner.a + self.c * inner.b,
            b: self.b * inner.a + self.d * inner.b,
            c: self.a * inner.c + self.c * inner.d,
            d: self.b * inner.c + self.d * inner.d,
            e: self.a * inner.e + self.c * inner.f + self.e,
            f: self.b * inner.e + self.d * inner.f + self.f,
        }
    }
    fn scale(&self) -> f32 {
        (self.a * self.d - self.b * self.c).abs().sqrt()
    }
}

/// The numbers in an attribute value: "1,2 3-4" is [1, 2, 3, -4].
fn numbers(s: &str) -> Vec<f32> {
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

/// A length attribute: a number, with an optional unit; percentages are of `whole`.
fn length(s: Option<&str>, whole: f32) -> Option<f32> {
    let s = s?.trim();
    let n = *numbers(s).first()?;
    Some(if s.ends_with('%') {
        n * whole / 100.0
    } else if s.ends_with("em") {
        n * 16.0
    } else if s.ends_with("pt") {
        n * 4.0 / 3.0
    } else {
        n
    })
}

fn transform(s: &str) -> Mat {
    let mut m = Mat::ID;
    let mut rest = s;
    while let Some(open) = rest.find('(') {
        let name = rest[..open].trim().trim_start_matches(',').trim();
        let Some(close) = rest[open..].find(')') else { break };
        let v = numbers(&rest[open + 1..open + close]);
        let g = |i: usize, d: f32| v.get(i).copied().unwrap_or(d);
        let t = match name {
            "translate" => Mat { e: g(0, 0.0), f: g(1, 0.0), ..Mat::ID },
            "scale" => Mat { a: g(0, 1.0), d: g(1, g(0, 1.0)), ..Mat::ID },
            "rotate" => {
                let (sin, cos) = g(0, 0.0).to_radians().sin_cos();
                let r = Mat { a: cos, b: sin, c: -sin, d: cos, e: 0.0, f: 0.0 };
                let (cx, cy) = (g(1, 0.0), g(2, 0.0));
                Mat { e: cx, f: cy, ..Mat::ID }.then(&r).then(&Mat { e: -cx, f: -cy, ..Mat::ID })
            }
            "matrix" if v.len() >= 6 => Mat { a: v[0], b: v[1], c: v[2], d: v[3], e: v[4], f: v[5] },
            "skewX" => Mat { c: g(0, 0.0).to_radians().tan(), ..Mat::ID },
            "skewY" => Mat { b: g(0, 0.0).to_radians().tan(), ..Mat::ID },
            _ => Mat::ID,
        };
        m = m.then(&t);
        rest = &rest[open + close + 1..];
    }
    m
}

// ───────────────────────────── paths ─────────────────────────────

struct PathBuilder {
    contours: Vec<(Vec<Pt>, bool)>,
    cur: Vec<Pt>,
}

impl PathBuilder {
    fn new() -> PathBuilder {
        PathBuilder { contours: Vec::new(), cur: Vec::new() }
    }
    fn finish(&mut self, closed: bool) {
        if self.cur.len() > 1 {
            self.contours.push((std::mem::take(&mut self.cur), closed));
        } else {
            self.cur.clear();
        }
    }
    fn move_to(&mut self, p: Pt) {
        self.finish(false);
        self.cur.push(p);
    }
    fn line_to(&mut self, p: Pt) {
        self.cur.push(p);
    }
    fn last(&self) -> Pt {
        self.cur.last().copied().unwrap_or((0.0, 0.0))
    }
    fn cubic(&mut self, c1: Pt, c2: Pt, p: Pt) {
        let p0 = self.last();
        let rough = dist(p0, c1) + dist(c1, c2) + dist(c2, p);
        let n = ((rough * 0.4).sqrt().ceil() as usize * 2).clamp(4, 48);
        for i in 1..=n {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            self.cur.push((a * p0.0 + b * c1.0 + c * c2.0 + d * p.0, a * p0.1 + b * c1.1 + c * c2.1 + d * p.1));
        }
    }
    fn quad(&mut self, c: Pt, p: Pt) {
        let p0 = self.last();
        let c1 = (p0.0 + (c.0 - p0.0) * 2.0 / 3.0, p0.1 + (c.1 - p0.1) * 2.0 / 3.0);
        let c2 = (p.0 + (c.0 - p.0) * 2.0 / 3.0, p.1 + (c.1 - p.1) * 2.0 / 3.0);
        self.cubic(c1, c2, p);
    }
    /// An elliptical arc from the current point, in the endpoint form paths use.
    fn arc(&mut self, rx: f32, ry: f32, rot: f32, large: bool, sweep: bool, p: Pt) {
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
        let n = ((da.abs() / 0.2).ceil() as usize).clamp(2, 64);
        for i in 1..=n {
            let a = a0 + da * i as f32 / n as f32;
            let (s, c) = a.sin_cos();
            self.cur.push((cx + cos * rx * c - sin * ry * s, cy + sin * rx * c + cos * ry * s));
        }
    }
}

fn dist(a: Pt, b: Pt) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// The contours of a path's `d` attribute, each with whether it is closed.
fn path(d: &str) -> Vec<(Vec<Pt>, bool)> {
    let b = d.as_bytes();
    let mut pb = PathBuilder::new();
    let mut i = 0;
    let mut cmd = b' ';
    let mut start = (0.0f32, 0.0f32);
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
                if !pb.cur.is_empty() {
                    pb.cur.push(start);
                    pb.finish(true);
                    pb.cur.push(start);
                }
                ctrl = None;
                continue;
            }
        } else if cmd == b' ' || cmd == b'Z' || cmd == b'z' {
            break;
        }
        let rel = cmd.is_ascii_lowercase();
        let cur = pb.last();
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
                pb.move_to(p);
                start = p;
                // Further pairs are implicit line-tos.
                cmd = if rel { b'l' } else { b'L' };
                ctrl = None;
            }
            b'L' => {
                let p = (base.0 + n!(), base.1 + n!());
                pb.line_to(p);
                ctrl = None;
            }
            b'H' => {
                let x = n!();
                pb.line_to((if rel { cur.0 + x } else { x }, cur.1));
                ctrl = None;
            }
            b'V' => {
                let y = n!();
                pb.line_to((cur.0, if rel { cur.1 + y } else { y }));
                ctrl = None;
            }
            b'C' => {
                let c1 = (base.0 + n!(), base.1 + n!());
                let c2 = (base.0 + n!(), base.1 + n!());
                let p = (base.0 + n!(), base.1 + n!());
                pb.cubic(c1, c2, p);
                ctrl = Some((c2, true));
            }
            b'S' => {
                let c1 = match ctrl {
                    Some((c, true)) => (2.0 * cur.0 - c.0, 2.0 * cur.1 - c.1),
                    _ => cur,
                };
                let c2 = (base.0 + n!(), base.1 + n!());
                let p = (base.0 + n!(), base.1 + n!());
                pb.cubic(c1, c2, p);
                ctrl = Some((c2, true));
            }
            b'Q' => {
                let c = (base.0 + n!(), base.1 + n!());
                let p = (base.0 + n!(), base.1 + n!());
                pb.quad(c, p);
                ctrl = Some((c, false));
            }
            b'T' => {
                let c = match ctrl {
                    Some((c, false)) => (2.0 * cur.0 - c.0, 2.0 * cur.1 - c.1),
                    _ => cur,
                };
                let p = (base.0 + n!(), base.1 + n!());
                pb.quad(c, p);
                ctrl = Some((c, false));
            }
            b'A' => {
                let (rx, ry, rot) = (n!(), n!(), n!());
                let (Some(large), Some(sweep)) = (num(b, &mut i, true), num(b, &mut i, true)) else { break };
                let p = (base.0 + n!(), base.1 + n!());
                pb.arc(rx, ry, rot, large != 0.0, sweep != 0.0, p);
                ctrl = None;
            }
            _ => break,
        }
    }
    pb.finish(false);
    pb.contours
}

fn ellipse(cx: f32, cy: f32, rx: f32, ry: f32) -> Vec<Pt> {
    let n = 48;
    (0..=n)
        .map(|i| {
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            (cx + rx * a.cos(), cy + ry * a.sin())
        })
        .collect()
}

// ───────────────────────────── rasteriser ─────────────────────────────

struct Raster {
    w: usize,
    h: usize,
    /// Straight (not premultiplied) RGBA.
    px: Vec<u8>,
}

fn signed_area(c: &[Pt]) -> f32 {
    let mut a = 0.0;
    for i in 0..c.len() {
        let (p, q) = (c[i], c[(i + 1) % c.len()]);
        a += p.0 * q.1 - q.0 * p.1;
    }
    a / 2.0
}

impl Raster {
    /// Fill closed contours (in pixels). Each edge adds its signed coverage to an accumulation
    /// buffer; a running sum along each row then gives the winding at every pixel.
    fn fill(&mut self, contours: &[Vec<Pt>], color: Color, evenodd: bool) {
        if color.a == 0 {
            return;
        }
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for p in contours.iter().flatten() {
            if !p.0.is_finite() || !p.1.is_finite() {
                return;
            }
            x0 = x0.min(p.0);
            y0 = y0.min(p.1);
            x1 = x1.max(p.0);
            y1 = y1.max(p.1);
        }
        let bx0 = (x0.floor().max(0.0)) as usize;
        let by0 = (y0.floor().max(0.0)) as usize;
        let bx1 = (x1.ceil().min(self.w as f32).max(0.0)) as usize;
        let by1 = (y1.ceil().min(self.h as f32).max(0.0)) as usize;
        if bx1 <= bx0 || by1 <= by0 {
            return;
        }
        let (bw, bh) = (bx1 - bx0, by1 - by0);
        let stride = bw + 2;
        let mut acc = vec![0.0f32; stride * bh + 2];
        let (ox, oy) = (bx0 as f32, by0 as f32);
        for c in contours {
            for i in 0..c.len() {
                let (p, q) = (c[i], c[(i + 1) % c.len()]);
                // Columns outside the box are folded onto its edge: the winding inside stays right.
                let p = ((p.0 - ox).clamp(0.0, bw as f32), p.1 - oy);
                let q = ((q.0 - ox).clamp(0.0, bw as f32), q.1 - oy);
                edge(&mut acc, stride, bh, p, q);
            }
        }
        for y in 0..bh {
            let mut sum = 0.0f32;
            let row = (by0 + y) * self.w;
            for x in 0..bw {
                sum += acc[y * stride + x];
                let cov = if evenodd {
                    let m = sum.abs() % 2.0;
                    if m > 1.0 { 2.0 - m } else { m }
                } else {
                    sum.abs().min(1.0)
                };
                if cov > 0.004 {
                    let i = (row + bx0 + x) * 4;
                    let sa = cov * color.a as f32 / 255.0;
                    let da = self.px[i + 3] as f32 / 255.0;
                    let oa = sa + da * (1.0 - sa);
                    if oa > 0.0 {
                        for (k, s) in [color.r, color.g, color.b].into_iter().enumerate() {
                            let d = self.px[i + k] as f32;
                            self.px[i + k] = ((s as f32 * sa + d * da * (1.0 - sa)) / oa).round().clamp(0.0, 255.0) as u8;
                        }
                        self.px[i + 3] = (oa * 255.0).round().clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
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

/// The outline of a stroked polyline, as polygons that all wind the same way.
fn stroke(points: &[Pt], closed: bool, width: f32, round_caps: bool, out: &mut Vec<Vec<Pt>>) {
    let hw = width / 2.0;
    if points.len() < 2 || hw <= 0.0 {
        return;
    }
    let mut push = |mut poly: Vec<Pt>| {
        if signed_area(&poly) < 0.0 {
            poly.reverse();
        }
        out.push(poly);
    };
    let dot = |c: Pt| -> Vec<Pt> {
        let n = ((hw * 2.5).ceil() as usize).clamp(6, 24);
        (0..n)
            .map(|i| {
                let a = i as f32 / n as f32 * std::f32::consts::TAU;
                (c.0 + hw * a.cos(), c.1 + hw * a.sin())
            })
            .collect()
    };
    let n = points.len();
    for i in 0..n - 1 {
        let (p, q) = (points[i], points[i + 1]);
        let len = dist(p, q);
        if len < 1e-6 {
            continue;
        }
        let (nx, ny) = (-(q.1 - p.1) / len * hw, (q.0 - p.0) / len * hw);
        push(vec![(p.0 + nx, p.1 + ny), (q.0 + nx, q.1 + ny), (q.0 - nx, q.1 - ny), (p.0 - nx, p.1 - ny)]);
    }
    // Joins are rounded; thin lines do not need them.
    if hw > 0.6 {
        let range = if closed { 0..n } else { 1..n - 1 };
        for i in range {
            push(dot(points[i]));
        }
        if round_caps && !closed {
            push(dot(points[0]));
            push(dot(points[n - 1]));
        }
    }
}

// ───────────────────────────── the tree ─────────────────────────────

/// What a shape inherits when no computed style is at hand (content inside a hidden sprite sheet).
#[derive(Clone, Copy)]
struct Paint {
    fill: Color,
    stroke: Color,
    stroke_width: f32,
    evenodd: bool,
    fill_opacity: f32,
    stroke_opacity: f32,
    round_caps: bool,
}

struct Cx<'a> {
    dom: &'a Dom,
    styles: Option<&'a StyleTree>,
    /// What `currentColor` means.
    color: Color,
    view: (f32, f32),
    out: Raster,
}

fn color_attr(v: &str, current: Color, dom: &Dom) -> Option<Color> {
    let v = v.trim();
    if v.eq_ignore_ascii_case("none") {
        return Some(Color::TRANSPARENT);
    }
    if v.eq_ignore_ascii_case("currentcolor") {
        return Some(current);
    }
    if let Some(rest) = v.strip_prefix("url(") {
        // A gradient or pattern: paint with the colour of its first stop.
        let id = rest.trim_end_matches(')').trim().trim_matches(|c| c == '"' || c == '\'').trim_start_matches('#');
        let target = by_id(dom, id)?;
        let stop = dom.descendants(target).into_iter().find(|&n| dom.tag(n) == "stop")?;
        let e = dom.element(stop)?;
        let from_style = e.attr("style").and_then(|s| s.split(';').find_map(|d| d.trim().strip_prefix("stop-color:").map(|c| c.trim().to_string())));
        let c = from_style.or(e.attr("stop-color").map(|s| s.to_string()))?;
        return color_attr(&c, current, dom);
    }
    let toks = tokenize(v);
    let t = toks.iter().find(|t| !matches!(t, crate::css::Tok::Ws))?;
    parse_color(t).map(|c| c.unwrap_or(current))
}

fn by_id(dom: &Dom, id: &str) -> Option<NodeId> {
    if id.is_empty() {
        return None;
    }
    (0..dom.nodes.len()).find(|&n| dom.element(n).is_some_and(|e| e.id.as_deref() == Some(id)))
}

/// A presentation attribute, or the same property in the element's `style` attribute.
fn own<'a>(e: &'a crate::dom::Element, name: &str) -> Option<&'a str> {
    if let Some(style) = e.attr("style") {
        for d in style.split(';') {
            if let Some((k, v)) = d.split_once(':') {
                if k.trim().eq_ignore_ascii_case(name) {
                    return Some(v.trim());
                }
            }
        }
    }
    e.attr(name)
}

fn walk(cx: &mut Cx, node: NodeId, m: Mat, opacity: f32, inherited: Paint, via_use: bool, depth: usize) {
    if depth > 24 {
        return;
    }
    let dom = cx.dom;
    let Some(e) = dom.element(node) else { return };
    let tag = e.tag.as_str();
    if matches!(tag, "defs" | "symbol" | "clipPath" | "clippath" | "mask" | "lineargradient" | "linearGradient" | "radialGradient" | "radialgradient" | "pattern" | "title" | "desc" | "style" | "metadata" | "script" | "filter" | "marker" | "text" | "foreignObject" | "foreignobject")
        && !(via_use && tag == "symbol")
    {
        return;
    }
    // The computed style, unless the element sits in a part of the page that is not displayed.
    let st = cx.styles.and_then(|s| s.styles.get(node).cloned().flatten()).filter(|s| s.display != Display::None);
    if st.is_none() && !via_use && cx.styles.is_some() {
        return;
    }
    if own(e, "display").is_some_and(|d| d == "none") || own(e, "visibility").is_some_and(|d| d == "hidden") {
        return;
    }
    let mut paint = inherited;
    let current = st.as_ref().map(|s| s.color).unwrap_or(cx.color);
    match &st {
        Some(s) => {
            paint.fill = s.fill;
            paint.stroke = s.stroke;
            paint.stroke_width = s.stroke_width;
            paint.evenodd = s.fill_evenodd;
        }
        None => {
            if let Some(c) = own(e, "fill").and_then(|v| color_attr(v, current, dom)) {
                paint.fill = c;
            }
            if let Some(c) = own(e, "stroke").and_then(|v| color_attr(v, current, dom)) {
                paint.stroke = c;
            }
            if let Some(w) = length(own(e, "stroke-width"), cx.view.0) {
                paint.stroke_width = w;
            }
            if let Some(r) = own(e, "fill-rule") {
                paint.evenodd = r == "evenodd";
            }
        }
    }
    // Paint servers are not part of the computed style.
    for (name, slot) in [("fill", 0), ("stroke", 1)] {
        if let Some(v) = own(e, name).filter(|v| v.trim_start().starts_with("url(")) {
            if let Some(c) = color_attr(v, current, dom) {
                if slot == 0 {
                    paint.fill = c;
                } else {
                    paint.stroke = c;
                }
            }
        }
    }
    if let Some(o) = own(e, "fill-opacity").and_then(|v| length(Some(v), 1.0)) {
        paint.fill_opacity = o.clamp(0.0, 1.0);
    }
    if let Some(o) = own(e, "stroke-opacity").and_then(|v| length(Some(v), 1.0)) {
        paint.stroke_opacity = o.clamp(0.0, 1.0);
    }
    if let Some(c) = own(e, "stroke-linecap") {
        paint.round_caps = c != "butt";
    }
    let own_opacity = match &st {
        Some(s) => s.opacity,
        None => own(e, "opacity").and_then(|v| length(Some(v), 1.0)).unwrap_or(1.0),
    };
    let opacity = opacity * own_opacity.clamp(0.0, 1.0);
    if opacity <= 0.003 {
        return;
    }
    let m = match e.attr("transform") {
        Some(t) => m.then(&transform(t)),
        None => m,
    };
    let (vw, vh) = cx.view;
    let len = |name: &str, whole: f32| length(e.attr(name), whole).unwrap_or(0.0);
    let mut contours: Vec<(Vec<Pt>, bool)> = Vec::new();
    match tag {
        "g" | "a" | "switch" | "symbol" => {
            for &c in &dom.nodes[node].children {
                walk(cx, c, m, opacity, paint, via_use, depth + 1);
            }
            return;
        }
        "svg" => {
            // A nested drawing: placed at (x, y), with its own view box.
            let inner = view_matrix(e, len("width", vw), len("height", vh));
            let m = m.then(&Mat { e: len("x", vw), f: len("y", vh), ..Mat::ID }).then(&inner);
            for &c in &dom.nodes[node].children {
                walk(cx, c, m, opacity, paint, via_use, depth + 1);
            }
            return;
        }
        "use" => {
            let href = e.attr("href").or(e.attr("xlink:href")).unwrap_or("");
            let Some(target) = by_id(dom, href.trim_start_matches('#')) else { return };
            let mut m = m.then(&Mat { e: len("x", vw), f: len("y", vh), ..Mat::ID });
            if let Some(te) = dom.element(target) {
                if te.tag == "symbol" || te.tag == "svg" {
                    // Without a size of its own, the symbol fills the drawing.
                    let w = length(e.attr("width"), vw).unwrap_or(vw);
                    let h = length(e.attr("height"), vh).unwrap_or(vh);
                    m = m.then(&view_matrix(te, w, h));
                }
            }
            // The referenced content inherits from the <use>, not from where it is defined.
            let saved = cx.color;
            cx.color = current;
            let hidden = cx.styles.is_some_and(|s| s.styles.get(target).cloned().flatten().is_none_or(|s| s.display == Display::None));
            if hidden {
                let styles = cx.styles.take();
                walk(cx, target, m, opacity, paint, true, depth + 1);
                cx.styles = styles;
            } else {
                walk(cx, target, m, opacity, paint, true, depth + 1);
            }
            cx.color = saved;
            return;
        }
        "path" => contours = path(e.attr("d").unwrap_or("")),
        "rect" => {
            let (x, y, w, h) = (len("x", vw), len("y", vh), len("width", vw), len("height", vh));
            if w > 0.0 && h > 0.0 {
                let rx = length(e.attr("rx"), vw).or(length(e.attr("ry"), vh)).unwrap_or(0.0).min(w / 2.0);
                let ry = length(e.attr("ry"), vh).or(length(e.attr("rx"), vw)).unwrap_or(0.0).min(h / 2.0);
                if rx > 0.0 && ry > 0.0 {
                    let d = format!(
                        "M{} {}H{}A{rx} {ry} 0 0 1 {} {}V{}A{rx} {ry} 0 0 1 {} {}H{}A{rx} {ry} 0 0 1 {} {}V{}A{rx} {ry} 0 0 1 {} {}Z",
                        x + rx, y, x + w - rx, x + w, y + ry, y + h - ry, x + w - rx, y + h, x + rx, x, y + h - ry, y + ry, x + rx, y
                    );
                    contours = path(&d);
                } else {
                    contours.push((vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h), (x, y)], true));
                }
            }
        }
        "circle" => {
            let r = len("r", vw);
            if r > 0.0 {
                contours.push((ellipse(len("cx", vw), len("cy", vh), r, r), true));
            }
        }
        "ellipse" => {
            let (rx, ry) = (len("rx", vw), len("ry", vh));
            if rx > 0.0 && ry > 0.0 {
                contours.push((ellipse(len("cx", vw), len("cy", vh), rx, ry), true));
            }
        }
        "line" => contours.push((vec![(len("x1", vw), len("y1", vh)), (len("x2", vw), len("y2", vh))], false)),
        "polyline" | "polygon" => {
            let v = numbers(e.attr("points").unwrap_or(""));
            let mut pts: Vec<Pt> = v.chunks_exact(2).map(|c| (c[0], c[1])).collect();
            if pts.len() > 1 {
                let closed = tag == "polygon";
                if closed {
                    pts.push(pts[0]);
                }
                contours.push((pts, closed));
            }
        }
        _ => return,
    }
    if contours.is_empty() {
        return;
    }
    for (c, _) in &mut contours {
        for p in c.iter_mut() {
            *p = m.apply(*p);
        }
    }
    let with_alpha = |c: Color, extra: f32| Color { a: (c.a as f32 * opacity * extra).round().clamp(0.0, 255.0) as u8, ..c };
    let fill = with_alpha(paint.fill, paint.fill_opacity);
    if fill.a > 0 && tag != "line" {
        let polys: Vec<Vec<Pt>> = contours.iter().map(|(c, _)| c.clone()).collect();
        cx.out.fill(&polys, fill, paint.evenodd);
    }
    let line = with_alpha(paint.stroke, paint.stroke_opacity);
    let width = paint.stroke_width * m.scale();
    if line.a > 0 && width > 0.0 {
        let mut polys = Vec::new();
        for (c, closed) in &contours {
            stroke(c, *closed, width.max(0.35), paint.round_caps, &mut polys);
        }
        // Hairlines are drawn a little wider and fainter instead of vanishing.
        let line = if width < 0.35 { Color { a: (line.a as f32 * width / 0.35) as u8, ..line } } else { line };
        cx.out.fill(&polys, line, false);
    }
}

/// The view box of an `<svg>` or `<symbol>`, if it has a usable one.
fn view_box(e: &crate::dom::Element) -> Option<[f32; 4]> {
    let v = numbers(e.attr("viewBox").or(e.attr("viewbox"))?);
    (v.len() == 4 && v[2] > 0.0 && v[3] > 0.0).then(|| [v[0], v[1], v[2], v[3]])
}

/// Maps the element's view box onto a `w` by `h` area, as `preserveAspectRatio` says.
fn view_matrix(e: &crate::dom::Element, w: f32, h: f32) -> Mat {
    let Some([x, y, vw, vh]) = view_box(e) else { return Mat::ID };
    if w <= 0.0 || h <= 0.0 {
        return Mat { e: -x, f: -y, ..Mat::ID };
    }
    let par = e.attr("preserveAspectRatio").or(e.attr("preserveaspectratio")).unwrap_or("xMidYMid meet");
    let (mut sx, mut sy) = (w / vw, h / vh);
    if !par.trim().starts_with("none") {
        let s = if par.contains("slice") { sx.max(sy) } else { sx.min(sy) };
        sx = s;
        sy = s;
    }
    let ax = if par.contains("xMin") { 0.0 } else if par.contains("xMax") { 1.0 } else { 0.5 };
    let ay = if par.contains("YMin") { 0.0 } else if par.contains("YMax") { 1.0 } else { 0.5 };
    Mat { a: sx, b: 0.0, c: 0.0, d: sy, e: (w - vw * sx) * ax - x * sx, f: (h - vh * sy) * ay - y * sy }
}

/// The size the element asks for in CSS pixels: its `width` and `height`, else its view box.
pub fn natural_size(e: &crate::dom::Element) -> (f32, f32) {
    let vb = view_box(e);
    let abs = |name: &str| e.attr(name).filter(|v| !v.trim().ends_with('%')).and_then(|v| length(Some(v), 0.0)).filter(|v| *v > 0.0);
    match (abs("width"), abs("height"), vb) {
        (Some(w), Some(h), _) => (w, h),
        (Some(w), None, Some(v)) => (w, w * v[3] / v[2]),
        (None, Some(h), Some(v)) => (h * v[2] / v[3], h),
        (None, None, Some(v)) => (v[2], v[3]),
        (Some(w), None, None) => (w, 150.0),
        (None, Some(h), None) => (300.0, h),
        (None, None, None) => (300.0, 150.0),
    }
}

fn draw(dom: &Dom, styles: Option<&StyleTree>, node: NodeId, w: f32, h: f32, density: f32, color: Color) -> Option<Image> {
    let e = dom.element(node)?;
    let (pw, ph) = ((w * density).ceil().clamp(1.0, 4096.0) as usize, (h * density).ceil().clamp(1.0, 4096.0) as usize);
    let view = view_box(e).map(|v| (v[2], v[3])).unwrap_or((w, h));
    let mut cx = Cx { dom, styles, color, view, out: Raster { w: pw, h: ph, px: vec![0; pw * ph * 4] } };
    let m = Mat { a: density, d: density, ..Mat::ID }.then(&view_matrix(e, w, h));
    let st = styles.and_then(|s| s.styles.get(node).cloned().flatten());
    let paint = Paint {
        fill: st.as_ref().map(|s| s.fill).unwrap_or(Color::BLACK),
        stroke: st.as_ref().map(|s| s.stroke).unwrap_or(Color::TRANSPARENT),
        stroke_width: st.as_ref().map(|s| s.stroke_width).unwrap_or(1.0),
        evenodd: st.as_ref().is_some_and(|s| s.fill_evenodd),
        fill_opacity: 1.0,
        stroke_opacity: 1.0,
        round_caps: false,
    };
    // The root's own presentation attributes apply when there is no computed style.
    let mut paint = paint;
    if st.is_none() {
        if let Some(c) = own(e, "fill").and_then(|v| color_attr(v, color, dom)) {
            paint.fill = c;
        }
        if let Some(c) = own(e, "stroke").and_then(|v| color_attr(v, color, dom)) {
            paint.stroke = c;
        }
        if let Some(sw) = length(own(e, "stroke-width"), view.0) {
            paint.stroke_width = sw;
        }
    }
    if let Some(c) = own(e, "stroke-linecap") {
        paint.round_caps = c != "butt";
    }
    for &c in &dom.nodes[node].children {
        walk(&mut cx, c, m, 1.0, paint, false, 0);
    }
    let mut img = Image::new(pw as u32, ph as u32, cx.out.px);
    img.density = density;
    img.inline_svg = styles.is_some();
    Some(img)
}

thread_local! {
    static CACHE: std::cell::RefCell<HashMap<u64, Rc<Image>>> = std::cell::RefCell::new(HashMap::new());
}

fn signature(dom: &Dom, styles: &StyleTree, node: NodeId, h: &mut std::collections::hash_map::DefaultHasher, budget: &mut usize) {
    if *budget == 0 {
        return;
    }
    *budget -= 1;
    let Some(e) = dom.element(node) else { return };
    e.tag.hash(h);
    e.attrs.hash(h);
    if let Some(Some(st)) = styles.styles.get(node) {
        (st.fill.r, st.fill.g, st.fill.b, st.fill.a, st.stroke.r, st.stroke.g, st.stroke.b, st.stroke.a, st.color.r, st.color.g, st.color.b).hash(h);
        (st.stroke_width.to_bits(), st.opacity.to_bits(), st.display == Display::None).hash(h);
    }
    if e.tag == "use" {
        // What it draws lives elsewhere in the document.
        if let Some(t) = by_id(dom, e.attr("href").or(e.attr("xlink:href")).unwrap_or("").trim_start_matches('#')) {
            signature(dom, styles, t, h, budget);
        }
    }
    for &c in &dom.nodes[node].children {
        signature(dom, styles, c, h, budget);
    }
}

/// Draw an `<svg>` element of a page at `w` by `h` CSS pixels. The picture is kept, and reused
/// for as long as the element and the styles of its shapes stay the same.
pub fn render_node(dom: &Dom, styles: &StyleTree, node: NodeId, w: f32, h: f32) -> Option<Rc<Image>> {
    if !(w > 0.0 && h > 0.0) {
        return None;
    }
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (w.to_bits(), h.to_bits()).hash(&mut hasher);
    let mut budget = 20_000;
    signature(dom, styles, node, &mut hasher, &mut budget);
    let key = hasher.finish();
    if let Some(img) = CACHE.with(|c| c.borrow().get(&key).cloned()) {
        return Some(img);
    }
    let color = styles.styles.get(node).cloned().flatten().map(|s| s.color).unwrap_or(Color::BLACK);
    let density = if w.max(h) <= 1024.0 { 2.0 } else { 1.0 };
    let img = Rc::new(draw(dom, Some(styles), node, w, h, density, color)?);
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > 4000 {
            c.clear();
        }
        c.insert(key, img.clone());
    });
    Some(img)
}

/// Does this file look like an SVG document?
pub fn sniff(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(2048)];
    let text = String::from_utf8_lossy(head);
    let t = text.trim_start_matches('\u{feff}').trim_start();
    (t.starts_with("<?xml") || t.starts_with("<svg") || t.starts_with("<!--") || t.starts_with("<!DOCTYPE svg")) && text.contains("<svg")
}

/// Draw an SVG file at its own size, for use as an image.
pub fn render_file(bytes: &[u8]) -> Option<Image> {
    let text = String::from_utf8_lossy(bytes);
    let start = text.find("<svg")?;
    let dom = crate::html::parse(&text[start..]);
    let node = dom.find_tag("svg")?;
    let (w, h) = natural_size(dom.element(node)?);
    let density = if w.max(h) <= 256.0 { 4.0 } else if w.max(h) <= 1024.0 { 2.0 } else { 1.0 };
    draw(&dom, None, node, w, h, density, Color::BLACK)
}
