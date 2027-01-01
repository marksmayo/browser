//! The fast Fourier transform, for lengths that are powers of two.

pub struct Fft {
    n: usize,
    cos: Vec<f32>,
    sin: Vec<f32>,
    back: Vec<u32>,
}

impl Fft {
    pub fn new(n: usize) -> Fft {
        assert!(n.is_power_of_two() && n >= 2);
        let bits = n.trailing_zeros();
        let turn = |k: usize| std::f64::consts::TAU * k as f64 / n as f64;
        Fft { n, cos: (0..n / 2).map(|k| turn(k).cos() as f32).collect(), sin: (0..n / 2).map(|k| turn(k).sin() as f32).collect(), back: (0..n as u32).map(|i| i.reverse_bits() >> (32 - bits)).collect() }
    }

    /// In place: to frequencies, or back from them (and then `n` times too large).
    pub fn run(&self, re: &mut [f32], im: &mut [f32], inverse: bool) {
        let n = self.n;
        let (re, im) = (&mut re[..n], &mut im[..n]);
        for (i, &j) in self.back.iter().enumerate() {
            let j = j as usize;
            if i < j {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let sign = if inverse { 1.0 } else { -1.0 };
        let mut half = 1;
        while half < n {
            let step = n / (2 * half);
            for start in (0..n).step_by(2 * half) {
                let (ra, rb) = re[start..start + 2 * half].split_at_mut(half);
                let (ia, ib) = im[start..start + 2 * half].split_at_mut(half);
                for k in 0..half {
                    let (c, s) = (self.cos[k * step], sign * self.sin[k * step]);
                    let (x, y) = (rb[k] * c - ib[k] * s, rb[k] * s + ib[k] * c);
                    (rb[k], ib[k]) = (ra[k] - x, ia[k] - y);
                    (ra[k], ia[k]) = (ra[k] + x, ia[k] + y);
                }
            }
            half *= 2;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        let n = 256;
        let f = Fft::new(n);
        let wave: Vec<f32> = (0..n).map(|i| (std::f32::consts::TAU * 5.0 * i as f32 / n as f32).cos() + 0.25).collect();
        let (mut re, mut im) = (wave.clone(), vec![0.0; n]);
        f.run(&mut re, &mut im, false);
        assert!((re[5] - 128.0).abs() < 1e-3 && (re[0] - 64.0).abs() < 1e-3 && re[7].abs() < 1e-3);
        f.run(&mut re, &mut im, true);
        assert!(wave.iter().zip(&re).all(|(a, b)| (a - b / n as f32).abs() < 1e-5));
    }
}
