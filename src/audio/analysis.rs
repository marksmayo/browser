//! What an AnalyserNode tells of the frequencies in what it heard
//! (https://webaudio.github.io/web-audio-api/#fft-windowing-and-smoothing-over-time).

use super::fft::Fft;
use super::nodes::Heard;
use std::f64::consts::TAU;
use std::sync::{Arc, Mutex};

pub struct Analysis {
    pub heard: Arc<Mutex<Heard>>,
    fft: Option<(usize, Fft)>,
    smooth: Vec<f32>,
    /// The frame this was last worked out at: within a block it stays as it is.
    at: Option<u64>,
}

impl Analysis {
    pub fn new() -> Analysis {
        Analysis { heard: Heard::new(), fft: None, smooth: Vec::new(), at: None }
    }
    pub fn last(&self, n: usize) -> Vec<f32> {
        self.heard.lock().unwrap_or_else(|e| e.into_inner()).last(n)
    }
    /// How strong each of `n / 2` frequencies is, in decibels.
    pub fn spectrum(&mut self, n: usize, keep: f64, frame: u64) -> Vec<f32> {
        if self.at != Some(frame) || self.smooth.len() != n / 2 {
            self.at = Some(frame);
            if self.smooth.len() != n / 2 {
                self.smooth = vec![0.0; n / 2];
            }
            let mut re = self.last(n);
            for (i, v) in re.iter_mut().enumerate() {
                let x = i as f64 / n as f64 * TAU;
                *v *= (0.42 - 0.5 * x.cos() + 0.08 * (2.0 * x).cos()) as f32;
            }
            let mut im = vec![0.0; n];
            if self.fft.as_ref().is_none_or(|f| f.0 != n) {
                self.fft = Some((n, Fft::new(n)));
            }
            self.fft.as_ref().unwrap().1.run(&mut re, &mut im, false);
            for (i, s) in self.smooth.iter_mut().enumerate() {
                let size = (re[i] as f64).hypot(im[i] as f64) / n as f64;
                let v = keep * *s as f64 + (1.0 - keep) * size;
                *s = if v.is_finite() { v as f32 } else { 0.0 };
            }
        }
        self.smooth.iter().map(|v| 20.0 * v.log10()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::graph::{Bus, Cx, Proc};
    use super::*;

    #[test]
    fn a_tone_stands_out_and_fades() {
        let mut a = Analysis::new();
        let mut node = super::super::nodes::Analyser(a.heard.clone());
        let mut cx = Cx { rate: 8000.0, q: 256, frame: 0, said: Vec::new(), listener: Default::default(), offline: true };
        let tone = (0..256).map(|i| (TAU * i as f64 / 8.0).sin() as f32).collect();
        node.run(&mut cx, &[Bus { ch: vec![tone], live: true }], &[], &mut [Bus::default()]);
        let s = a.spectrum(256, 0.0, 1);
        // Half as strong, as the other half is where nobody looks, and 0.42 of that for the window.
        assert!((s[32] - 20.0 * 0.21f32.log10()).abs() < 0.01 && s[40] < -100.0, "{} {}", s[32], s[40]);
        node.run(&mut cx, &[Bus::sized(1, 256)], &[], &mut [Bus::default()]);
        assert_eq!(a.spectrum(256, 0.5, 1)[32], s[32], "the same block");
        assert!((a.spectrum(256, 0.5, 2)[32] - s[32] + 6.02).abs() < 0.01);
    }
}
