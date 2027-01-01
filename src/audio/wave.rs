//! The waves of oscillators: tables made from the strengths of their overtones, with fewer of
//! those for higher notes, so that none is above what the rate can carry.

use super::fft::Fft;
use std::sync::Arc;

/// So many tables for each octave.
const PER_OCTAVE: f64 = 3.0;
const CENTS: f64 = 1200.0 / PER_OCTAVE;

pub struct Wave {
    size: usize,
    rate: f64,
    lowest: f64,
    tables: Vec<Vec<f32>>,
}

impl Wave {
    /// `real` and `imag` are as long as each other; their first is not heard. `scaled` makes the
    /// loudest place as loud as can be.
    pub fn new(rate: f64, real: &[f32], imag: &[f32], scaled: bool) -> Wave {
        let size = if rate <= 24000.0 { 2048 } else if rate <= 88200.0 { 4096 } else { 16384 };
        let (half, fft) = (size / 2, Fft::new(size));
        let lowest = rate / 2.0 / half as f64;
        let ranges = (PER_OCTAVE * (size as f64).log2()).round() as usize;
        let mut scale = 1.0;
        let mut tables = Vec::with_capacity(ranges);
        for r in 0..ranges {
            // Of a note this much higher only the first so many overtones are low enough.
            let keep = (2f64.powf(-(r as f64) / PER_OCTAVE) * half as f64) as usize;
            let (mut re, mut im) = (vec![0.0f32; size], vec![0.0f32; size]);
            // A sound of a real strength is half of it at the frequency and half at its mirror.
            for k in 1..real.len().min(half).min(keep + 1) {
                let (x, y) = (real[k] * 0.5, -imag[k] * 0.5);
                (re[k], im[k]) = (x, y);
                (re[size - k], im[size - k]) = (x, -y);
            }
            fft.run(&mut re, &mut im, true);
            if r == 0 && scaled {
                let most = re.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                if most > 0.0 {
                    scale = 1.0 / most;
                }
            }
            re.iter_mut().for_each(|v| *v *= scale);
            tables.push(re);
        }
        Wave { size, rate, lowest, tables }
    }

    /// One of those every context has: sine, square, sawtooth, triangle.
    pub fn usual(kind: u8, rate: f64) -> Arc<Wave> {
        let n = 8193;
        let mut imag = vec![0.0f32; n];
        let pi = std::f64::consts::PI;
        for (k, v) in imag.iter_mut().enumerate().skip(1) {
            let f = k as f64;
            let odd = k % 2 == 1;
            *v = match kind {
                0 => if k == 1 { 1.0 } else { 0.0 },
                1 => if odd { 4.0 / (pi * f) } else { 0.0 },
                2 => 2.0 / (pi * f) * if odd { 1.0 } else { -1.0 },
                _ => if odd { 8.0 / (pi * pi * f * f) * if (k - 1) / 2 % 2 == 1 { -1.0 } else { 1.0 } } else { 0.0 },
            } as f32;
        }
        Arc::new(Wave::new(rate, &vec![0.0; n], &imag, true))
    }

    /// Steps through the table for each frame, for a frequency.
    pub fn step(&self, freq: f64) -> f64 {
        freq * self.size as f64 / self.rate
    }
    pub fn size(&self) -> f64 {
        self.size as f64
    }

    /// The two tables for a frequency, and how much of the second.
    pub fn pick(&self, freq: f64) -> (usize, usize, f32) {
        let f = freq.abs();
        let ratio = if f > 0.0 { f / self.lowest } else { 0.5 };
        let range = (1.0 + ratio.log2() * 1200.0 / CENTS).clamp(0.0, (self.tables.len() - 1) as f64);
        let k = range as usize;
        // The lower table has more overtones.
        (k, (k + 1).min(self.tables.len() - 1), (range - k as f64) as f32)
    }

    pub fn at(&self, (a, b, k): (usize, usize, f32), place: f64, step: f64) -> f32 {
        let mask = self.size - 1;
        let i = place as usize;
        let x = place - i as f64;
        let step = step.abs();
        let read = |t: &[f32]| -> f64 {
            let g = |d: usize| t[(i + d) & mask] as f64;
            if step >= 0.3 {
                (1.0 - x) * g(0) + x * g(1)
            } else if step >= 0.16 {
                // A curve through three points, or through five for the lowest notes.
                let (p, q, r) = (t[i.wrapping_sub(1) & mask] as f64, g(0), g(1));
                q + x * ((r - p) / 2.0 + x * ((r + p) / 2.0 - q))
            } else {
                let y: [f64; 5] = std::array::from_fn(|d| t[(i + d).wrapping_sub(2) & mask] as f64);
                (0..5).map(|j| {
                    let d = j as f64 - 2.0;
                    (0..5).filter(|m| *m != j).fold(y[j], |v, m| { let e = m as f64 - 2.0; v * (x - e) / (d - e) })
                }).sum()
            }
        };
        let low = read(&self.tables[a]);
        if k == 0.0 { low as f32 } else { ((1.0 - k as f64) * low + k as f64 * read(&self.tables[b])) as f32 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sine_is_a_sine_at_any_height() {
        let w = Wave::usual(0, 44100.0);
        for freq in [1.0, 2.5, 440.0, 15000.0] {
            let (step, pick) = (w.step(freq), w.pick(freq));
            let mut place = 0.0;
            for i in 0..500 {
                let want = (std::f64::consts::TAU * freq * i as f64 / 44100.0).sin() as f32;
                assert!((w.at(pick, place, step) - want).abs() < 2e-4, "{freq} {i}");
                place = (place + step) % w.size();
            }
        }
    }

    #[test]
    fn higher_notes_have_fewer_overtones() {
        let w = Wave::usual(2, 48000.0);
        // At a third of the rate only the sound itself is left of a sawtooth.
        let pick = w.pick(16000.0);
        let most = (0..4096).map(|i| w.at(pick, i as f64, 1.0)).fold(0.0f32, f32::max);
        assert!(most < 0.7, "{most}");
        assert!(w.pick(1e9).1 < w.tables.len() && w.pick(0.0).0 == 0);
    }
}
