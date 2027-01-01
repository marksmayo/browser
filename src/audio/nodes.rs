//! The nodes of the graph that change or measure what goes through them. Those that play are in
//! `sources`, those that place sound in space in `space`.

use super::graph::{Act, Bus, Cx, Proc, Said};
use super::param::Param;
use std::sync::{Arc, Mutex};

/// What goes in comes out: the destination, and nodes that only gather.
pub struct Pass;

impl Proc for Pass {
    fn run(&mut self, _: &mut Cx, ins: &[Bus], _: &[Param], outs: &mut [Bus]) {
        outs[0].copy(&ins[0]);
    }
}

/// Only its parameters matter.
pub struct Listener;

/// Until something else takes its place.
pub struct Quiet;

impl Proc for Quiet {
    fn run(&mut self, cx: &mut Cx, _: &[Bus], _: &[Param], outs: &mut [Bus]) {
        outs.iter_mut().for_each(|o| o.clear(1, cx.q));
    }
}

impl Proc for Listener {
    fn run(&mut self, _: &mut Cx, _: &[Bus], _: &[Param], _: &mut [Bus]) {}
    fn playing(&self) -> bool {
        true
    }
}

pub struct Gain;

impl Proc for Gain {
    fn run(&mut self, cx: &mut Cx, ins: &[Bus], params: &[Param], outs: &mut [Bus]) {
        let (from, to, gain) = (&ins[0], &mut outs[0], &params[0]);
        if !from.live {
            return to.clear(1, cx.q);
        }
        to.open(from.ch.len(), cx.q);
        for (t, f) in to.ch.iter_mut().zip(&from.ch) {
            match gain.vals() {
                [k] => t.iter_mut().zip(f).for_each(|(t, f)| *t = f * k),
                ks => t.iter_mut().zip(f).zip(ks).for_each(|((t, f), k)| *t = f * k),
            }
        }
    }
}

pub struct Splitter;

impl Proc for Splitter {
    fn run(&mut self, cx: &mut Cx, ins: &[Bus], _: &[Param], outs: &mut [Bus]) {
        for (i, o) in outs.iter_mut().enumerate() {
            match ins[0].ch.get(i).filter(|_| ins[0].live) {
                Some(c) => {
                    o.open(1, cx.q);
                    o.ch[0].copy_from_slice(c);
                }
                None => o.clear(1, cx.q),
            }
        }
    }
}

pub struct Merger;

impl Proc for Merger {
    fn run(&mut self, cx: &mut Cx, ins: &[Bus], _: &[Param], outs: &mut [Bus]) {
        if !ins.iter().any(|i| i.live) {
            return outs[0].clear(ins.len(), cx.q);
        }
        outs[0].open(ins.len(), cx.q);
        for (o, i) in outs[0].ch.iter_mut().zip(ins) {
            o.copy_from_slice(&i.ch[0]);
        }
    }
}

// ───────────────────────────── delay ─────────────────────────────

pub struct Delay {
    ring: Vec<Vec<f32>>,
    /// Where the next block goes.
    at: usize,
    most: f64,
    /// Frames since there was last something coming in.
    still: usize,
}

impl Delay {
    pub fn new(most: f64, cx: &Cx) -> Delay {
        let len = (most * cx.rate).ceil() as usize + 2 * cx.q + 2;
        Delay { ring: vec![vec![0.0; len]], at: 0, most, still: usize::MAX / 2 }
    }

    fn put(&mut self, cx: &Cx, from: &Bus) {
        let len = self.ring[0].len();
        if from.live {
            self.still = 0;
            let (was, n) = (self.ring.len(), from.ch.len());
            if n > was {
                // What was one channel is heard from both sides.
                let first = self.ring[0].clone();
                self.ring.resize_with(n, || if was == 1 && n == 2 { first.clone() } else { vec![0.0; len] });
            }
        } else {
            self.still = self.still.saturating_add(cx.q);
        }
        for (c, ring) in self.ring.iter_mut().enumerate() {
            let src = if from.live { from.ch.get(c).or(if from.ch.len() == 1 && c == 1 { from.ch.first() } else { None }) } else { None };
            for i in 0..cx.q {
                ring[(self.at + i) % len] = src.map_or(0.0, |s| s[i]);
            }
        }
    }

    /// `behind`: the block that is being read has not been put in yet.
    fn take(&mut self, cx: &Cx, time: &Param, to: &mut Bus, behind: bool) {
        let len = self.ring[0].len();
        if self.still > len {
            self.ring.truncate(1);
            return to.clear(1, cx.q);
        }
        to.open(self.ring.len(), cx.q);
        let least = if behind { cx.q as f64 } else { 0.0 };
        for i in 0..cx.q {
            let d = (time.at(i) as f64).clamp(0.0, self.most) * cx.rate;
            let d = d.max(least);
            // The frame before the wanted moment, and how far from it that is.
            let whole = d.ceil();
            let part = (whole - d) as f32;
            let a = (self.at + i + len - whole as usize) % len;
            let b = (a + 1) % len;
            for (o, r) in to.ch.iter_mut().zip(&self.ring) {
                o[i] = if part == 0.0 { r[a] } else { r[a] + (r[b] - r[a]) * part };
            }
        }
    }
}

impl Proc for Delay {
    fn run(&mut self, cx: &mut Cx, ins: &[Bus], params: &[Param], outs: &mut [Bus]) {
        let fed = ins.first();
        if let Some(from) = fed {
            self.put(cx, from);
        }
        self.take(cx, &params[0], &mut outs[0], fed.is_none());
        if fed.is_some() {
            self.at = (self.at + cx.q) % self.ring[0].len();
        }
    }
    fn delays(&self) -> bool {
        true
    }
    fn feed(&mut self, cx: &mut Cx, ins: &[Bus]) {
        self.put(cx, &ins[0]);
        self.at = (self.at + cx.q) % self.ring[0].len();
    }
}

// ───────────────────────────── filters ─────────────────────────────

/// The five numbers of a biquad filter: b0, b1, b2, a1, a2, with a0 as one.
pub type Coefs = [f64; 5];

/// https://webaudio.github.io/web-audio-api/#filters-characteristics. `freq` is a part of half the rate.
pub fn biquad(kind: u8, freq: f64, q: f64, gain: f64) -> Coefs {
    let f = freq.clamp(0.0, 1.0);
    let norm = |b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64| [b0 / a0, b1 / a0, b2 / a0, a1 / a0, a2 / a0];
    const ONE: Coefs = [1.0, 0.0, 0.0, 0.0, 0.0];
    const NONE: Coefs = [0.0; 5];
    let w = std::f64::consts::PI * f;
    let (s, c) = w.sin_cos();
    let a = 10f64.powf(gain / 40.0);
    let all = [a * a, 0.0, 0.0, 0.0, 0.0];
    let inner = f > 0.0 && f < 1.0;
    match kind {
        // Low pass, high pass.
        0 | 1 => {
            if !inner {
                return if (f == 1.0) == (kind == 0) { ONE } else { NONE };
            }
            let alpha = s / (2.0 * 10f64.powf(q / 20.0));
            if kind == 0 { norm((1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0, 1.0 + alpha, -2.0 * c, 1.0 - alpha) } else { norm((1.0 + c) / 2.0, -1.0 - c, (1.0 + c) / 2.0, 1.0 + alpha, -2.0 * c, 1.0 - alpha) }
        }
        2 => {
            if !inner {
                return NONE;
            }
            if q <= 0.0 {
                return ONE;
            }
            let alpha = s / (2.0 * q);
            norm(alpha, 0.0, -alpha, 1.0 + alpha, -2.0 * c, 1.0 - alpha)
        }
        // Low shelf, high shelf.
        3 | 4 => {
            if !inner {
                return if (f == 1.0) == (kind == 3) { all } else { ONE };
            }
            let k = s * std::f64::consts::SQRT_2 * a.sqrt();
            let (p, m) = (a + 1.0, a - 1.0);
            if kind == 3 {
                norm(a * (p - m * c + k), 2.0 * a * (m - p * c), a * (p - m * c - k), p + m * c + k, -2.0 * (m + p * c), p + m * c - k)
            } else {
                norm(a * (p + m * c + k), -2.0 * a * (m + p * c), a * (p + m * c - k), p - m * c + k, 2.0 * (m - p * c), p - m * c - k)
            }
        }
        // Peaking.
        5 => {
            if !inner {
                return ONE;
            }
            if q <= 0.0 {
                return all;
            }
            let alpha = s / (2.0 * q);
            norm(1.0 + alpha * a, -2.0 * c, 1.0 - alpha * a, 1.0 + alpha / a, -2.0 * c, 1.0 - alpha / a)
        }
        // Notch.
        6 => {
            if !inner {
                return ONE;
            }
            if q <= 0.0 {
                return NONE;
            }
            let alpha = s / (2.0 * q);
            norm(1.0, -2.0 * c, 1.0, 1.0 + alpha, -2.0 * c, 1.0 - alpha)
        }
        _ => {
            if !inner {
                return ONE;
            }
            if q <= 0.0 {
                return [-1.0, 0.0, 0.0, 0.0, 0.0];
            }
            let alpha = s / (2.0 * q);
            norm(1.0 - alpha, -2.0 * c, 1.0 + alpha, 1.0 + alpha, -2.0 * c, 1.0 - alpha)
        }
    }
}

/// The loudness and the phase that a filter gives a frequency, which is a part of half the rate.
/// `NaN` outside of what there can be.
pub fn response(b: &[f64], a: &[f64], f: f64) -> (f32, f32) {
    if !(0.0..=1.0).contains(&f) {
        return (f32::NAN, f32::NAN);
    }
    let w = -std::f64::consts::PI * f;
    let sum = |c: &[f64]| c.iter().enumerate().fold((0.0, 0.0), |(x, y), (k, c)| (x + c * (w * k as f64).cos(), y + c * (w * k as f64).sin()));
    let ((nx, ny), (dx, dy)) = (sum(b), sum(a));
    let d = dx * dx + dy * dy;
    let (x, y) = ((nx * dx + ny * dy) / d, (ny * dx - nx * dy) / d);
    (x.hypot(y) as f32, y.atan2(x) as f32)
}

/// What is so quiet that nobody will ever hear it.
const NOTHING: f64 = 1e-15;

#[derive(Default)]
pub struct Biquad {
    kind: u8,
    /// x1, x2, y1, y2 of each channel.
    past: Vec<[f64; 4]>,
    known: Option<([f32; 4], Coefs)>,
}

impl Biquad {
    pub fn new(kind: u8) -> Biquad {
        Biquad { kind, ..Biquad::default() }
    }
}

impl Proc for Biquad {
    fn run(&mut self, cx: &mut Cx, ins: &[Bus], params: &[Param], outs: &mut [Bus]) {
        let from = &ins[0];
        if !from.live && self.past.iter().flatten().all(|v| v.abs() < NOTHING) {
            self.past.clear();
            return outs[0].clear(1, cx.q);
        }
        // What rings on does so in as many channels as it did.
        let n = if from.live { from.ch.len() } else { self.past.len() };
        self.past.resize(n, [0.0; 4]);
        outs[0].open(n, cx.q);
        let (kind, half) = (self.kind, cx.rate / 2.0);
        let mut at = |p: [f32; 4]| match self.known {
            Some((k, c)) if k == p => c,
            _ => {
                let c = biquad(kind, p[0] as f64 * 2f64.powf(p[1] as f64 / 1200.0) / half, p[2] as f64, p[3] as f64);
                self.known = Some((p, c));
                c
            }
        };
        let moves = params.iter().any(|p| !p.flat());
        let first = at(std::array::from_fn(|k| params[k].at(0)));
        let each: Vec<Coefs> = if moves { (0..cx.q).map(|i| at(std::array::from_fn(|k| params[k].at(i)))).collect() } else { Vec::new() };
        for (c, (o, past)) in outs[0].ch.iter_mut().zip(&mut self.past).enumerate() {
            let [mut x1, mut x2, mut y1, mut y2] = *past;
            for (i, o) in o.iter_mut().enumerate() {
                let [b0, b1, b2, a1, a2] = if moves { each[i] } else { first };
                let x = if from.live { from.ch[c][i] as f64 } else { 0.0 };
                let y = b0 * x + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2;
                (x2, x1, y2, y1) = (x1, x, y1, y);
                *o = y as f32;
            }
            *past = [x1, x2, y1, y2].map(|v| if v.is_finite() { v } else { 0.0 });
        }
    }
    fn act(&mut self, _: &mut Cx, what: Act) {
        if let Act::Kind(k) = what {
            self.kind = k;
            self.known = None;
        }
    }
}

pub struct Iir {
    b: Vec<f64>,
    a: Vec<f64>,
    past: Vec<Vec<f64>>,
}

impl Iir {
    /// The first of `a` is not zero.
    pub fn new(mut b: Vec<f64>, mut a: Vec<f64>) -> Iir {
        let k = a[0];
        let n = a.len().max(b.len());
        a.resize(n, 0.0);
        b.resize(n, 0.0);
        a.iter_mut().chain(&mut b).for_each(|v| *v /= k);
        Iir { b, a, past: Vec::new() }
    }
}

impl Proc for Iir {
    fn run(&mut self, cx: &mut Cx, ins: &[Bus], _: &[Param], outs: &mut [Bus]) {
        let from = &ins[0];
        if !from.live && self.past.iter().flatten().all(|v| v.abs() < NOTHING) {
            self.past.clear();
            return outs[0].clear(1, cx.q);
        }
        let n = if from.live { from.ch.len() } else { self.past.len() };
        let len = self.a.len();
        self.past.resize(n, vec![0.0; len]);
        outs[0].open(n, cx.q);
        for (c, (o, s)) in outs[0].ch.iter_mut().zip(&mut self.past).enumerate() {
            for (i, o) in o.iter_mut().enumerate() {
                let x = if from.live { from.ch[c][i] as f64 } else { 0.0 };
                // The transposed second form: `s` holds what is still to come of the past.
                let y = self.b[0] * x + s[0];
                for k in 1..len {
                    s[k - 1] = self.b[k] * x - self.a[k] * y + if k + 1 < len { s[k] } else { 0.0 };
                }
                *o = y as f32;
            }
            s.iter_mut().filter(|v| !v.is_finite()).for_each(|v| *v = 0.0);
        }
    }
}

// ───────────────────────────── wave shaper ─────────────────────────────

/// Twice the rate and back, by filters that take away what does not belong.
struct Double {
    up: Vec<Vec<f32>>,
    down: Vec<Vec<f32>>,
}

/// Every second number of the filters (the others are nought, or one in the middle).
struct Kernels {
    up: Vec<f32>,
    down: Vec<f32>,
}

fn kernels() -> &'static Kernels {
    static K: std::sync::OnceLock<Kernels> = std::sync::OnceLock::new();
    K.get_or_init(|| {
        let window = |x: f64| 0.42 - 0.5 * (std::f64::consts::TAU * x).cos() + 0.08 * (2.0 * std::f64::consts::TAU * x).cos();
        let sinc = |s: f64| if s == 0.0 { 1.0 } else { s.sin() / s };
        let pi = std::f64::consts::PI;
        Kernels {
            up: (0..128).map(|i| (sinc(pi * (i as f64 - 64.0 + 0.5)) * window(i as f64 / 128.0)) as f32).collect(),
            down: (0..256).skip(1).step_by(2).map(|i| (0.5 * sinc(0.5 * pi * (i as f64 - 128.0)) * window(i as f64 / 256.0)) as f32).collect(),
        }
    })
}

impl Double {
    fn new() -> Double {
        Double { up: Vec::new(), down: Vec::new() }
    }
    /// `past` keeps as much of what came before as the filter is long.
    fn joined(past: &mut Vec<Vec<f32>>, c: usize, len: usize, from: &[f32]) -> Vec<f32> {
        if past.len() <= c {
            past.resize_with(c + 1, || vec![0.0; len]);
        }
        let mut all = std::mem::take(&mut past[c]);
        all.extend_from_slice(from);
        past[c] = all[all.len() - len..].to_vec();
        all
    }
    fn up(&mut self, c: usize, from: &[f32]) -> Vec<f32> {
        let k = &kernels().up;
        let all = Double::joined(&mut self.up, c, 128, from);
        let mut out = Vec::with_capacity(from.len() * 2);
        for i in 0..from.len() {
            let here = i + 128;
            out.push(all[here - 64]);
            out.push((0..128).map(|j| k[j] * all[here - j]).sum());
        }
        out
    }
    fn down(&mut self, c: usize, from: &[f32]) -> Vec<f32> {
        let k = &kernels().down;
        let all = Double::joined(&mut self.down, c, 256, from);
        (0..from.len() / 2).map(|i| {
            let here = 2 * i + 256;
            0.5 * all[here - 128] + (0..128).map(|j| k[j] * all[here - 2 * j - 1]).sum::<f32>()
        }).collect()
    }
}

pub struct Shaper {
    curve: Option<Arc<[f32]>>,
    over: u8,
    doubles: [Double; 2],
    /// Blocks since there was something, while the filters empty.
    still: usize,
    wide: usize,
}

impl Shaper {
    pub fn new() -> Shaper {
        Shaper { curve: None, over: 0, doubles: [Double::new(), Double::new()], still: usize::MAX, wide: 1 }
    }
}

fn shape(curve: &[f32], x: f32) -> f32 {
    let last = curve.len() - 1;
    let v = last as f64 / 2.0 * (x as f64 + 1.0);
    if v.is_nan() || v <= 0.0 {
        curve[0]
    } else if v >= last as f64 {
        curve[last]
    } else {
        let k = v as usize;
        let f = (v - k as f64) as f32;
        (1.0 - f) * curve[k] + f * curve[k + 1]
    }
}

impl Proc for Shaper {
    fn run(&mut self, cx: &mut Cx, ins: &[Bus], _: &[Param], outs: &mut [Bus]) {
        let from = &ins[0];
        let Some(curve) = self.curve.clone().filter(|c| !c.is_empty()) else { return outs[0].copy(from) };
        // A curve may make something of nothing.
        let hums = shape(&curve, 0.0) != 0.0;
        if from.live {
            (self.still, self.wide) = (0, from.ch.len());
        } else {
            self.still = self.still.saturating_add(cx.q);
            if !hums && (self.over == 0 || self.still > 512) {
                return outs[0].clear(1, cx.q);
            }
        }
        let n = if from.live || self.still <= 512 { self.wide } else { 1 };
        outs[0].open(n, cx.q);
        let none = vec![0.0; cx.q];
        for (c, o) in outs[0].ch.iter_mut().enumerate() {
            let src = if from.live { &from.ch[c] } else { &none };
            let [a, b] = &mut self.doubles;
            match self.over {
                0 => o.iter_mut().zip(src).for_each(|(o, x)| *o = shape(&curve, *x)),
                1 => {
                    let mut t = a.up(c, src);
                    t.iter_mut().for_each(|x| *x = shape(&curve, *x));
                    o.copy_from_slice(&a.down(c, &t));
                }
                _ => {
                    let mut t = b.up(c, &a.up(c, src));
                    t.iter_mut().for_each(|x| *x = shape(&curve, *x));
                    o.copy_from_slice(&a.down(c, &b.down(c, &t)));
                }
            }
        }
    }
    fn act(&mut self, _: &mut Cx, what: Act) {
        match what {
            Act::Curve(c) => self.curve = c,
            Act::Oversample(n) => {
                self.over = n;
                self.doubles = [Double::new(), Double::new()];
            }
            _ => {}
        }
    }
}

// ───────────────────────────── analyser ─────────────────────────────

/// The last of what an analyser heard, which scripts look at while it goes on.
pub struct Heard {
    ring: Vec<f32>,
    at: usize,
}

pub const LONGEST: usize = 32768;

impl Heard {
    pub fn new() -> Arc<Mutex<Heard>> {
        Arc::new(Mutex::new(Heard { ring: vec![0.0; 2048], at: 0 }))
    }
    /// The last frames, oldest first.
    pub fn last(&mut self, n: usize) -> Vec<f32> {
        let len = self.ring.len();
        if n > len {
            // Only those who look far back have much kept for them.
            let mut all = vec![0.0; n - len];
            all.extend((0..len).map(|i| self.ring[(self.at + i) % len]));
            (self.ring, self.at) = (all, 0);
            return self.ring.clone();
        }
        (0..n).map(|i| self.ring[(self.at + len - n + i) % len]).collect()
    }
}

pub struct Analyser(pub Arc<Mutex<Heard>>);

impl Proc for Analyser {
    fn run(&mut self, cx: &mut Cx, ins: &[Bus], _: &[Param], outs: &mut [Bus]) {
        outs[0].copy(&ins[0]);
        let mut one = Bus::sized(1, cx.q);
        if ins[0].live {
            ins[0].mix(&mut one, true);
        }
        let Ok(mut h) = self.0.lock() else { return };
        let (len, at) = (h.ring.len(), h.at);
        for (i, v) in one.ch[0].iter().enumerate() {
            h.ring[(at + i) % len] = *v;
        }
        h.at = (at + cx.q) % len;
    }
}

// ───────────────────────────── script processor ─────────────────────────────

/// Gathers blocks for a script of the page to work on, and plays what it makes of them.
pub struct Script {
    pub id: u32,
    size: usize,
    got: Vec<Vec<f32>>,
    /// What the page made, and how far that has been played.
    made: std::collections::VecDeque<Vec<Vec<f32>>>,
    playing: Vec<Vec<f32>>,
    at: usize,
    outs: usize,
}

impl Script {
    pub fn new(id: u32, size: usize, outs: usize) -> Script {
        Script { id, size, got: Vec::new(), made: Default::default(), playing: Vec::new(), at: 0, outs }
    }
}

impl Proc for Script {
    fn run(&mut self, cx: &mut Cx, ins: &[Bus], _: &[Param], outs: &mut [Bus]) {
        let from = &ins[0];
        self.got.resize(from.ch.len(), vec![0.0; self.at]);
        for (g, c) in self.got.iter_mut().zip(&from.ch) {
            g.extend_from_slice(c);
        }
        let n = self.outs;
        if n > 0 {
            outs[0].open(n, cx.q);
            for (k, o) in outs[0].ch.iter_mut().enumerate() {
                match self.playing.get(k).and_then(|p| p.get(self.at..self.at + cx.q)) {
                    Some(p) => o.copy_from_slice(p),
                    None => o.fill(0.0),
                }
            }
        }
        self.at += cx.q;
        if self.at >= self.size {
            self.at = 0;
            self.playing = self.made.pop_front().unwrap_or_default();
            let when = (cx.frame as f64 + (cx.q + self.size) as f64) / cx.rate;
            cx.said.push(Said::Script(self.id, when, std::mem::take(&mut self.got)));
        }
    }
    fn act(&mut self, _: &mut Cx, what: Act) {
        if let Act::Made(m) = what {
            // It is heard once the block that is being gathered is full. A page that falls behind loses some.
            self.made.truncate(1);
            self.made.push_back(m);
        }
    }
    fn playing(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_answer_as_their_kinds_say() {
        let at = |kind, f: f64| {
            let [b0, b1, b2, a1, a2] = biquad(kind, 0.25, 1.0, 6.0);
            response(&[b0, b1, b2], &[1.0, a1, a2], f).0
        };
        let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-3, "{a} is not {b}");
        near(at(0, 0.0), 1.0);
        near(at(0, 1.0), 0.0);
        near(at(1, 1.0), 1.0);
        near(at(2, 0.25), 1.0);
        near(at(3, 0.0), 1.9953);
        near(at(4, 1.0), 1.9953);
        near(at(5, 0.25), 1.9953);
        near(at(6, 0.25), 0.0);
        near(at(7, 0.6), 1.0);
        assert!(response(&[1.0], &[1.0], 1.5).0.is_nan());
        for kind in 0..8 {
            for f in [0.0, 1.0] {
                assert!(biquad(kind, f, 0.0, 3.0).iter().all(|v| v.is_finite()));
            }
        }
    }

    #[test]
    fn twice_the_rate_and_back_is_the_same_but_later() {
        let mut d = Double::new();
        let wave: Vec<f32> = (0..1024).map(|i| (i as f32 * 0.1).sin()).collect();
        let out: Vec<f32> = wave.chunks(128).flat_map(|c| { let t = d.up(0, c); d.down(0, &t) }).collect();
        for i in 400..1024 {
            assert!((out[i] - wave[i - 128]).abs() < 1e-3, "{i}: {} {}", out[i], wave[i - 128]);
        }
    }

    #[test]
    fn a_curve_ends_where_it_ends() {
        let c = [-1.0, 0.0, 0.5];
        assert_eq!([-9.0, -1.0, -0.5, 0.0, 0.5, 1.0, 9.0, f32::NAN].map(|x| shape(&c, x)), [-1.0, -1.0, -0.5, 0.0, 0.25, 0.5, 0.5, -1.0]);
    }
}
