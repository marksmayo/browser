//! Sound in space: from left to right, and around a listener
//! (https://webaudio.github.io/web-audio-api/#Spatialization).

use super::fft::Fft;
use super::graph::{Act, Bus, Cx, Proc};
use super::param::Param;
use std::collections::HashMap;
use std::f64::consts::PI;
use std::sync::{Arc, LazyLock, Mutex};

/// What the two sides of one or two channels become, for a place from 0 (left) to 1 (right) as
/// one channel takes it, and from -1 to 1 as two do.
fn pan(from: &Bus, i: usize, side: f64) -> (f32, f32) {
    let l = from.ch[0][i];
    if let Some(r) = from.ch.get(1).map(|r| r[i]) {
        let x = if side <= 0.0 { side + 1.0 } else { side };
        let (b, a) = (x * PI / 2.0).sin_cos();
        let (a, b) = (a as f32, b as f32);
        if side <= 0.0 { (l + r * a, r * b) } else { (l * a, r + l * b) }
    } else {
        let (b, a) = ((side + 1.0) / 2.0 * PI / 2.0).sin_cos();
        (l * a as f32, l * b as f32)
    }
}

pub struct Stereo;

impl Proc for Stereo {
    fn run(&mut self, cx: &mut Cx, ins: &[Bus], params: &[Param], outs: &mut [Bus]) {
        let (from, out) = (&ins[0], &mut outs[0]);
        if !from.live {
            return out.clear(1, cx.q);
        }
        out.open(2, cx.q);
        let [left, right] = &mut out.ch[..] else { return };
        for i in 0..cx.q {
            (left[i], right[i]) = pan(from, i, params[0].at(i).clamp(-1.0, 1.0) as f64);
        }
    }
}

type V = [f64; 3];
fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V, b: V) -> V {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn times(a: V, k: f64) -> V {
    a.map(|v| v * k)
}
fn unit(a: V) -> V {
    let l = dot(a, a).sqrt();
    if l > 0.0 { times(a, 1.0 / l) } else { [0.0; 3] }
}

/// Where a source is, as seen from the listener, in degrees: to the right, and up.
fn direction(source: V, at: V, forward: V, up: V) -> (f64, f64) {
    let to = unit(sub(source, at));
    let right = unit(cross(forward, up));
    if to == [0.0; 3] || right == [0.0; 3] {
        return (0.0, 0.0);
    }
    let ahead = unit(forward);
    let up = cross(right, ahead);
    let high = dot(to, up);
    let flat = unit(sub(to, times(up, high)));
    let degrees = |c: f64| c.clamp(-1.0, 1.0).acos() * 180.0 / PI;
    let mut az = degrees(dot(flat, right));
    if dot(flat, ahead) < 0.0 {
        az = 360.0 - az;
    }
    az = if az <= 270.0 { 90.0 - az } else { 450.0 - az };
    (az, 90.0 - degrees(high))
}

#[derive(Clone, Copy)]
struct Place {
    model: u8,
    near: f64,
    far: f64,
    fall: f64,
    inner: f64,
    outer: f64,
    gain: f64,
}

impl Place {
    fn distance(&self, d: f64) -> f64 {
        match self.model {
            0 => {
                let (near, far, fall) = (self.near.min(self.far), self.far.max(self.near), self.fall.clamp(0.0, 1.0));
                if near == far { 1.0 - fall } else { 1.0 - fall * (d.clamp(near, far) - near) / (far - near) }
            }
            1 => if self.near == 0.0 { 0.0 } else { self.near / (self.near + self.fall * (d.max(self.near) - self.near)) },
            _ => if self.near == 0.0 { 0.0 } else { (d.max(self.near) / self.near).powf(-self.fall) },
        }
    }
    fn cone(&self, source: V, facing: V, at: V) -> f64 {
        if facing == [0.0; 3] || (self.inner == 360.0 && self.outer == 360.0) {
            return 1.0;
        }
        let angle = (dot(unit(sub(at, source)), unit(facing)).clamp(-1.0, 1.0).acos() * 180.0 / PI).abs();
        let (inner, outer) = (self.inner.abs() / 2.0, self.outer.abs() / 2.0);
        if angle <= inner {
            1.0
        } else if angle >= outer {
            self.gain
        } else {
            let x = (angle - inner) / (outer - inner);
            1.0 - x + self.gain * x
        }
    }
}

pub struct Panner {
    place: Place,
    head: Option<Head>,
}

impl Panner {
    pub fn new() -> Panner {
        Panner { place: Place { model: 1, near: 1.0, far: 10000.0, fall: 1.0, inner: 360.0, outer: 360.0, gain: 0.0 }, head: None }
    }
}

impl Proc for Panner {
    fn run(&mut self, cx: &mut Cx, ins: &[Bus], params: &[Param], outs: &mut [Bus]) {
        let (from, out) = (&ins[0], &mut outs[0]);
        if !from.live && self.head.as_ref().is_none_or(|h| h.still) {
            return out.clear(1, cx.q);
        }
        let hear = |k: usize, i: usize| *cx.listener[k].get(i).unwrap_or(&cx.listener[k][0]) as f64;
        let at = |i: usize| {
            let p = |k: usize| -> V { std::array::from_fn(|d| params[k + d].at(i) as f64) };
            let l = |k: usize| -> V { std::array::from_fn(|d| hear(k + d, i)) };
            let (source, ear) = (p(0), l(0));
            let d = sub(source, ear);
            let gain = self.place.distance(dot(d, d).sqrt()) * self.place.cone(source, p(3), ear);
            (direction(source, ear, l(3), l(6)), gain as f32)
        };
        let steady = params.iter().all(Param::flat) && cx.listener.iter().all(|v| v.len() == 1);
        let first = at(0);
        out.open(2, cx.q);
        let [left, right] = &mut out.ch[..] else { return };
        if let Some(head) = &mut self.head {
            head.hear(cx.q, from, first.0, left, right);
            for i in 0..cx.q {
                let gain = if steady { first.1 } else { at(i).1 };
                left[i] *= gain;
                right[i] *= gain;
            }
            return;
        }
        for i in 0..cx.q {
            let ((az, _), gain) = if steady { first } else { at(i) };
            let az = if az < -90.0 { -180.0 - az } else if az > 90.0 { 180.0 - az } else { az };
            let (l, r) = pan(from, i, az / 90.0);
            (left[i], right[i]) = (l * gain, r * gain);
        }
    }
    fn act(&mut self, cx: &mut Cx, what: Act) {
        match what {
            Act::Kind(k) => self.head = if k == 1 { Some(self.head.take().unwrap_or_else(|| Head::new(cx.rate))) } else { None },
            Act::Place { model, near, far, fall, inner, outer, gain } => self.place = Place { model, near, far, fall, inner, outer, gain },
            _ => {}
        }
    }
}

// ───────────────────────────── two ears ─────────────────────────────

/// How a head lets sound through to an ear, by the angle between the two, worked out for a hard
/// ball as large as a head (Duda and Martens, "Range dependence of the response of a spherical
/// head model", 1998), for a source far away. What the outer ear adds, by which up is told from
/// down and before from behind, is a few echoes (Brown and Duda, "A structural model for binaural
/// sound synthesis", 1998). Nobody's own ears were measured for this.
struct Ball {
    /// What a click becomes, for each `STEP` degrees.
    clicks: Vec<Vec<f32>>,
    rate: f64,
}

const STEP: f64 = 2.5;
const RADIUS: f64 = 0.0875;
const SOUND: f64 = 343.0;
/// Echoes in the outer ear: how strong, and the numbers from which their delays come.
const ECHOES: [(f32, f64, f64, f64); 5] = [(0.5, 1.0, 2.0, 1.0), (-1.0, 5.0, 4.0, 0.5), (0.5, 5.0, 7.0, 0.5), (-0.25, 5.0, 11.0, 0.5), (0.25, 5.0, 13.0, 0.5)];

/// How strong one frequency is at the ear, and its phase: `mu` is how often its wave goes round.
fn on_ball(mu: f64, cos: f64) -> (f64, f64) {
    if mu < 1e-6 {
        return (1.0, 0.0);
    }
    let c = -cos;
    let (sin_mu, cos_mu) = mu.sin_cos();
    // The spherical Hankel functions of the order before and of this one: real and imaginary parts.
    let (mut before, mut h) = ((cos_mu / mu, sin_mu / mu), (sin_mu / mu, -cos_mu / mu));
    let (mut p0, mut p1) = (1.0, c);
    let (mut re, mut im) = (0.0, 0.0);
    for m in 0..(mu * 1.5 + 20.0) as usize {
        let k = (m + 1) as f64 / mu;
        let d = (before.0 - k * h.0, before.1 - k * h.1);
        let size = d.0 * d.0 + d.1 * d.1;
        if !size.is_finite() {
            break;
        }
        let w = (2 * m + 1) as f64 * p0 / size;
        let (x, y) = (d.0 * w, -d.1 * w);
        // Times i to the power of m.
        let (x, y) = match m % 4 { 0 => (x, y), 1 => (-y, x), 2 => (-x, -y), _ => (y, -x) };
        re += x;
        im += y;
        let next = (2 * m + 1) as f64 / mu;
        (before, h) = (h, (next * h.0 - before.0, next * h.1 - before.1));
        let p2 = ((2 * m + 3) as f64 * c * p1 - (m + 1) as f64 * p0) / (m + 2) as f64;
        (p0, p1) = (p1, p2);
    }
    // Times i / mu², and mirrored, as later is to be less here.
    (-im / (mu * mu), -re / (mu * mu))
}

impl Ball {
    fn new(rate: f64) -> Ball {
        let len = ((rate * 0.0029) as usize).next_power_of_two().clamp(32, 1024);
        let (n, fft) = (len * 2, Fft::new(len * 2));
        // So much later, for the nearer ear not to hear it before it is made.
        let wait = RADIUS / SOUND + 6.0 / rate;
        let clicks = (0..=(180.0 / STEP) as usize).map(|k| {
            let cos = (k as f64 * STEP * PI / 180.0).cos();
            let (mut re, mut im) = (vec![0.0f32; n], vec![0.0f32; n]);
            for b in 0..=n / 2 {
                let w = 2.0 * PI * b as f64 * rate / n as f64;
                let (x, y) = on_ball(w * RADIUS / SOUND, cos);
                let (s, c) = (-w * wait).sin_cos();
                // The highest ones fade, or the click would ring.
                let fade = if b * 4 > n + n / 2 { (0.5 + 0.5 * (PI * (b as f64 / n as f64 * 8.0 - 3.0)).cos()) / n as f64 } else { 1.0 / n as f64 };
                let (x, y) = ((x * c - y * s) * fade, (x * s + y * c) * fade);
                re[b] = x as f32;
                im[b] = if b == 0 || b == n / 2 { 0.0 } else { y as f32 };
                if b > 0 && b < n / 2 {
                    (re[n - b], im[n - b]) = (re[b], -im[b]);
                }
            }
            fft.run(&mut re, &mut im, true);
            re.truncate(len);
            let tail = len / 4;
            for (i, v) in re[len - tail..].iter_mut().enumerate() {
                *v *= 1.0 - i as f32 / tail as f32;
            }
            re
        }).collect();
        Ball { clicks, rate }
    }

    fn of(rate: f64) -> Arc<Ball> {
        static MADE: LazyLock<Mutex<HashMap<u64, Arc<Ball>>>> = LazyLock::new(Mutex::default);
        let mut made = MADE.lock().unwrap_or_else(|e| e.into_inner());
        made.entry(rate.to_bits()).or_insert_with(|| Arc::new(Ball::new(rate))).clone()
    }

    /// What a click from a direction becomes in the left ear (-1) or the right (1).
    fn ear(&self, az: f64, up: f64, side: f64) -> Vec<f32> {
        let (a, e) = (az * PI / 180.0, up * PI / 180.0);
        let x = (a.sin() * e.cos() * side).clamp(-1.0, 1.0).acos() * 180.0 / PI / STEP;
        let k = (x as usize).min(self.clicks.len() - 2);
        let f = (x - k as f64) as f32;
        let len = self.clicks[0].len();
        let ball: Vec<f32> = self.clicks[k].iter().zip(&self.clicks[k + 1]).map(|(p, q)| p + (q - p) * f).collect();
        let mut out = ball.clone();
        // Counted over the head and down behind, as these echoes were.
        let over = if a.cos() < 0.0 { 180.0 - up } else { up };
        for (strength, a_k, b_k, d_k) in ECHOES {
            let late = (a_k * (a.sin().abs().asin() / 2.0).cos() * (d_k * (90.0 - over) * PI / 180.0).sin() + b_k).max(0.0) * self.rate / 44100.0;
            let (whole, part) = (late as usize, late.fract() as f32);
            for i in whole + 1..len {
                out[i] += strength * 0.5 * ((1.0 - part) * ball[i - whole] + part * ball[i - whole - 1]);
            }
        }
        out
    }
}

/// What a panner keeps of what it heard.
struct Head {
    ball: Arc<Ball>,
    past: [Vec<f32>; 2],
    now: Option<((f64, f64), [Vec<f32>; 2])>,
    still: bool,
}

impl Head {
    fn new(rate: f64) -> Head {
        let ball = Ball::of(rate);
        let len = ball.clicks[0].len();
        Head { ball, past: [vec![0.0; len], vec![0.0; len]], now: None, still: true }
    }

    fn hear(&mut self, q: usize, from: &Bus, to: (f64, f64), left: &mut [f32], right: &mut [f32]) {
        let len = self.ball.clicks[0].len();
        let none = vec![0.0; q];
        for (c, p) in self.past.iter_mut().enumerate() {
            p.drain(..p.len() - len);
            p.extend_from_slice(if from.live { from.ch.get(c).unwrap_or(&from.ch[0]) } else { &none });
        }
        self.still = !from.live && self.past.iter().flatten().all(|v| *v == 0.0);
        let was = self.now.take();
        let same = was.as_ref().is_some_and(|w| (w.0.0 - to.0).abs() < 0.05 && (w.0.1 - to.1).abs() < 0.05);
        let ears = if same { None } else { Some([self.ball.ear(to.0, to.1, -1.0), self.ball.ear(to.0, to.1, 1.0)]) };
        let through = |k: &[f32], past: &[f32], i: usize| k.iter().zip(past[..=len + i].iter().rev()).map(|(a, b)| a * b).sum::<f32>();
        for (c, out) in [left, right].into_iter().enumerate() {
            let past = &self.past[c];
            for (i, o) in out.iter_mut().enumerate() {
                let old = was.as_ref().map(|w| through(&w.1[c], past, i));
                *o = match (&ears, old) {
                    (None, Some(v)) => v,
                    (Some(e), None) => through(&e[c], past, i),
                    // From one place to the next, within a block.
                    (Some(e), Some(v)) => v + (through(&e[c], past, i) - v) * (i as f32 / q as f32),
                    (None, None) => 0.0,
                };
            }
        }
        self.now = match ears {
            Some(e) => Some((to, e)),
            None => was,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directions_are_told_from_the_listener() {
        let at = |x: f64, y: f64, z: f64| direction([x, y, z], [0.0; 3], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]);
        let near = |a: (f64, f64), b: (f64, f64)| assert!((a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6, "{a:?} {b:?}");
        near(at(0.0, 0.0, -2.0), (0.0, 0.0));
        near(at(3.0, 0.0, 0.0), (90.0, 0.0));
        near(at(-3.0, 0.0, 0.0), (-90.0, 0.0));
        near((at(0.0, 0.0, 2.0).0.abs(), 0.0), (180.0, 0.0));
        near(at(1.0, 2f64.sqrt(), -1.0), (45.0, 45.0));
        near(at(0.0, 0.0, 0.0), (0.0, 0.0));
    }

    #[test]
    fn the_nearer_ear_hears_it_first_and_louder() {
        let b = Ball::of(44100.0);
        let click = |az, up, side| {
            let e = b.ear(az, up, side);
            let peak = (0..e.len()).max_by(|i, j| e[*i].abs().total_cmp(&e[*j].abs())).unwrap();
            (peak, e.iter().map(|v| v * v).sum::<f32>())
        };
        let (right, left) = (click(90.0, 0.0, 1.0), click(90.0, 0.0, -1.0));
        // The way round the head takes some two thirds of a millisecond.
        assert!((20..40).contains(&(left.0 - right.0)), "{left:?} {right:?}");
        assert!(right.1 > 2.0 * left.1, "{left:?} {right:?}");
        assert_eq!(click(0.0, 0.0, 1.0), click(0.0, 0.0, -1.0));
        let apart = |a: Vec<f32>, b: Vec<f32>| a.iter().zip(&b).map(|(a, b)| (a - b).abs()).sum::<f32>();
        assert!(apart(b.ear(0.0, 0.0, 1.0), b.ear(180.0, 0.0, 1.0)) > 0.1, "before is not as behind");
        assert!(apart(b.ear(0.0, 0.0, 1.0), b.ear(0.0, 60.0, 1.0)) > 0.1, "up is not as level");
    }

    #[test]
    fn low_sounds_go_round_a_ball_as_if_it_were_not_there() {
        let (re, im) = on_ball(0.01, 0.5);
        assert!((re - 1.0).abs() < 1e-3 && (im - 0.0075).abs() < 1e-4, "{re} {im}");
    }

    #[test]
    fn farther_is_softer() {
        let p = |model| Place { model, near: 1.0, far: 10.0, fall: 1.0, inner: 90.0, outer: 180.0, gain: 0.25 };
        assert_eq!([p(0).distance(5.5), p(1).distance(4.0), p(2).distance(4.0), p(1).distance(0.1)], [0.5, 0.25, 0.25, 1.0]);
        let cone = |x: f64, z: f64| p(1).cone([0.0; 3], [1.0, 0.0, 0.0], [x, 0.0, z]);
        assert_eq!([cone(2.0, 0.0), cone(-2.0, 0.0)], [1.0, 0.25]);
        assert!((cone(1.0, 1.0) - 1.0).abs() < 1e-6 && cone(0.5, 1.0) < 0.9);
    }
}
