//! The dynamics compressor (https://webaudio.github.io/web-audio-api/#DynamicsCompressorNode), with
//! the constants the browsers have in common, so that it sounds as it does there.

use super::graph::{Bus, Cx, Proc};
use super::param::Param;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

/// So much of the past the detector looks ahead by.
const AHEAD: f32 = 0.006;
const RING: usize = 2048;

fn db(x: f32) -> f32 {
    if x <= 0.0 { -1000.0 } else { 20.0 * x.log10() }
}
fn linear(db: f32) -> f32 {
    10f32.powf(0.05 * db)
}
/// What is not a number is taken for `or`.
fn sound(x: f32, or: f32) -> f32 {
    if x.is_finite() { x } else { or }
}

/// How loud things come out by how loud they go in: as they are up to the threshold, then bending
/// over through the knee, then at a constant ratio.
#[derive(Clone, Copy)]
struct Curve {
    asked: [f32; 3],
    threshold: f32,
    k: f32,
    slope: f32,
    /// Where the knee ends: as it is, and in decibels what goes in and what comes out.
    end: f32,
    end_db: f32,
    end_y: f32,
}

impl Curve {
    fn new(asked: [f32; 3]) -> Curve {
        let [threshold_db, knee, ratio] = asked;
        let mut c = Curve { asked, threshold: linear(threshold_db), k: 5.0, slope: 1.0 / ratio, end: linear(threshold_db + knee), end_db: threshold_db + knee, end_y: 0.0 };
        // How sharp the knee has to bend to end at the ratio's slope.
        let (mut low, mut high) = (0.1f32, 10000.0f32);
        for _ in 0..15 {
            if c.bend(c.end) < c.slope { high = c.k } else { low = c.k }
            c.k = (low * high).sqrt();
        }
        c.end_y = db(c.knee(c.end));
        c
    }
    fn knee(&self, x: f32) -> f32 {
        if x < self.threshold { x } else { self.threshold + (1.0 - (-self.k * (x - self.threshold)).exp()) / self.k }
    }
    fn bend(&self, x: f32) -> f32 {
        if x < self.threshold {
            return 1.0;
        }
        let y = x * 1.001;
        (db(self.knee(y)) - db(self.knee(x))) / (db(y) - db(x))
    }
    fn at(&self, x: f32) -> f32 {
        if x < self.end { self.knee(x) } else { linear(self.end_y + self.slope * (db(x) - self.end_db)) }
    }
}

pub struct Compressor {
    curve: Option<Curve>,
    detector: f32,
    gain: f32,
    /// The largest difference since the attack began, in decibels.
    most: f32,
    meter: f32,
    ring: Vec<Vec<f32>>,
    write: usize,
    still: usize,
    /// What scripts read as `reduction`.
    told: Arc<AtomicU32>,
}

impl Compressor {
    pub fn new(told: Arc<AtomicU32>) -> Compressor {
        Compressor { curve: None, detector: 0.0, gain: 1.0, most: -1.0, meter: 0.0, ring: Vec::new(), write: 0, still: usize::MAX, told }
    }
}

impl Proc for Compressor {
    fn run(&mut self, cx: &mut Cx, ins: &[Bus], params: &[Param], outs: &mut [Bus]) {
        let from = &ins[0];
        let rate = cx.rate as f32;
        let ahead = ((AHEAD * rate) as usize).min(RING - 1);
        self.still = if from.live { 0 } else { self.still.saturating_add(cx.q) };
        if self.still > ahead + cx.q {
            self.told.store(0f32.to_bits(), Ordering::Relaxed);
            return outs[0].clear(1, cx.q);
        }
        let n = if from.live { from.ch.len() } else { self.ring.len().max(1) };
        self.ring.resize(n, vec![0.0; RING]);
        outs[0].open(n, cx.q);
        let [threshold, knee, ratio, attack, release] = std::array::from_fn(|k| params[k].at(0));
        let curve = match self.curve {
            Some(c) if c.asked == [threshold, knee, ratio] => c,
            _ => *self.curve.insert(Curve::new([threshold, knee, ratio])),
        };
        let makeup = (1.0 / curve.at(1.0)).powf(0.6);
        let attack = attack.max(0.001) * rate;
        let release = release * rate;
        let easing = 0.0025 * rate;
        // How many frames letting go takes, by how much was held: a curve through four points.
        let y = [0.09, 0.16, 0.42, 0.98].map(|z: f32| z * release);
        let poly = |k: [f32; 4]| (0..4).map(|i| k[i] * y[i]).sum::<f32>();
        let a = poly([0.9999999999999998, 1.8432219684323923e-16, -1.9373394351676423e-16, 8.824516011816245e-18]);
        let b = poly([-1.5788320352845888, 2.3305837032074286, -0.9141194204840429, 0.1623677525612032]);
        let c = poly([0.5334142869106424, -1.272736789213631, 0.9258856042207512, -0.18656310191776226]);
        let d = poly([0.08783463138207234, -0.1694162967925622, 0.08588057951595272, -0.00429891410546283]);
        let e = poly([-0.042416883008123074, 0.1115693827987602, -0.09764676325265872, 0.028494263462021576]);
        let quarter = std::f32::consts::FRAC_PI_2;
        let metering = 1.0 - (-1.0 / (rate * 0.325)).exp();
        for start in (0..cx.q).step_by(32) {
            self.detector = sound(self.detector, 1.0);
            let wanted = self.detector.min(1.0).asin() / quarter;
            let mut apart = db(self.gain / wanted);
            let pace = if wanted > self.gain {
                self.most = -1.0;
                apart = sound(apart, -1.0);
                let x = 0.25 * (apart.clamp(-12.0, 0.0) + 12.0);
                linear(5.0 / (a + x * (b + x * (c + x * (d + x * e)))))
            } else {
                apart = sound(apart, 1.0);
                if self.most == -1.0 || self.most < apart {
                    self.most = apart;
                }
                1.0 - (0.25 / self.most.max(0.5)).powf(1.0 / attack)
            };
            for i in start..(start + 32).min(cx.q) {
                let mut loud = 0.0f32;
                for (k, r) in self.ring.iter_mut().enumerate() {
                    let x = if from.live { from.ch[k][i] } else { 0.0 };
                    r[self.write] = x;
                    loud = loud.max(x.abs());
                }
                let held = if loud <= 0.0001 { 1.0 } else { curve.at(loud) / loud };
                let ease = linear((-db(held)).max(2.0) / easing) - 1.0;
                self.detector += (held - self.detector) * if held > self.detector { ease } else { 1.0 };
                self.detector = sound(self.detector.min(1.0), 1.0);
                if pace < 1.0 {
                    self.gain += (wanted - self.gain) * pace;
                } else {
                    self.gain = (self.gain * pace).min(1.0);
                }
                let warped = (quarter * self.gain).sin();
                let real = db(warped);
                if real < self.meter { self.meter = real } else { self.meter += (real - self.meter) * metering }
                let read = (self.write + RING - ahead) % RING;
                for (o, r) in outs[0].ch.iter_mut().zip(&self.ring) {
                    o[i] = r[read] * makeup * warped;
                }
                self.write = (self.write + 1) % RING;
            }
        }
        self.told.store(self.meter.to_bits(), Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_curve_is_as_it_is_below_the_threshold_and_flatter_above() {
        let c = Curve::new([-24.0, 30.0, 12.0]);
        assert_eq!(c.at(0.01), 0.01);
        assert!(c.at(1.0) < 0.5 && c.at(1.0) > c.at(0.5) && c.at(0.5) > c.at(0.1));
        // In the knee and beyond it nothing jumps.
        let mut last = 0.0;
        for i in 1..4000 {
            let y = c.at(i as f32 / 1000.0);
            assert!(y > last && y - last < 0.00101, "{i}");
            last = y;
        }
    }
}
