//! From one rate to another, by filters that take away what the new rate cannot carry.

/// Zero crossings of the filter to each side.
const WIDE: usize = 16;
/// Places between two frames for which the filter is worked out beforehand.
const FINE: usize = 512;

pub fn resample(from: &[f32], rate: f64, to: f64) -> Vec<f32> {
    if rate == to || from.is_empty() {
        return from.to_vec();
    }
    let step = rate / to;
    let len = (from.len() as f64 / step).ceil() as usize;
    // Going down, the filter is as much longer.
    let cut = (1.0 / step).min(1.0) * 0.97;
    let reach = (WIDE as f64 / cut).ceil() as usize;
    let size = 2 * reach;
    let table: Vec<f32> = (0..=FINE).flat_map(|f| {
        let mut row: Vec<f64> = (0..size).map(|k| {
            let d = k as f64 - reach as f64 + 1.0 - f as f64 / FINE as f64;
            let x = d / reach as f64;
            if x.abs() >= 1.0 {
                return 0.0;
            }
            let s = std::f64::consts::PI * d * cut;
            let window = 0.42 + 0.5 * (std::f64::consts::PI * x).cos() + 0.08 * (2.0 * std::f64::consts::PI * x).cos();
            window * if s == 0.0 { 1.0 } else { s.sin() / s }
        }).collect();
        let sum: f64 = row.iter().sum();
        row.iter_mut().for_each(|v| *v /= sum);
        row.into_iter().map(|v| v as f32)
    }).collect();
    (0..len).map(|i| {
        let at = i as f64 * step;
        let (k, x) = (at as usize, at.fract() * FINE as f64);
        let (row, f) = (x as usize, x.fract() as f32);
        let (a, b) = (&table[row * size..][..size], &table[(row + 1) * size..][..size]);
        let sum = |t: &[f32]| -> f32 {
            let skip = (reach - 1).saturating_sub(k);
            let start = (k + 1 + skip) - reach;
            t[skip..].iter().zip(from.get(start..).unwrap_or(&[])).map(|(t, v)| t * v).sum()
        };
        let first = sum(a);
        if f == 0.0 { first } else { first + (sum(b) - first) * f }
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_stays_the_tone_it_was() {
        for (rate, to) in [(44100.0, 48000.0), (48000.0, 44100.0), (48000.0, 16000.0), (8000.0, 44100.0)] {
            let tone = |rate: f64, n: usize| (0..n).map(|i| (std::f64::consts::TAU * 440.0 * i as f64 / rate).sin() as f32).collect::<Vec<_>>();
            let got = resample(&tone(rate, rate as usize / 2), rate, to);
            assert_eq!(got.len(), to as usize / 2);
            for (i, (a, b)) in got.iter().zip(tone(to, got.len())).enumerate().skip(200).take(got.len() - 400) {
                assert!((a - b).abs() < 2e-3, "{rate} {to} {i}: {a} {b}");
            }
        }
    }

    #[test]
    fn what_is_too_high_is_gone() {
        let high: Vec<f32> = (0..48000).map(|i| (std::f64::consts::TAU * 15000.0 * i as f64 / 48000.0).sin() as f32).collect();
        assert!(resample(&high, 48000.0, 16000.0)[200..15000].iter().all(|v| v.abs() < 1e-3));
    }
}
