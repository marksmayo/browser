//! Convolution: a room's answer to a single click, given to everything that is played in it
//! (https://webaudio.github.io/web-audio-api/#ConvolverNode). The answer is cut in pieces as long
//! as a block, and the work done on their frequencies.

use super::fft::Fft;
use super::graph::{Act, Bus, Cx, Proc, Sound};
use super::param::Param;
use std::sync::Arc;

/// Frequencies: the real and the imaginary parts of half of them (the rest mirrors it).
type Spectrum = (Vec<f32>, Vec<f32>);

/// An answer, made ready. That takes a while, so it is not done where sound is made.
pub struct Room {
    pieces: Vec<Vec<Spectrum>>,
    fft: Fft,
    n: usize,
    q: usize,
}

/// How loud an answer is to be made, for it to be as loud as without a room.
fn scale(s: &Sound) -> f64 {
    let sum: f64 = s.ch.iter().flatten().map(|v| *v as f64 * *v as f64).sum();
    let power = (sum / (s.ch.len() * s.len()) as f64).sqrt();
    let power = if power.is_finite() { power.max(0.000125) } else { 0.000125 };
    let all = 1.0 / power * 0.00125 * (44100.0 / s.rate);
    if s.ch.len() == 4 { all * 0.5 } else { all }
}

fn spectrum(fft: &Fft, n: usize, from: &[f32], k: f32) -> Spectrum {
    let (mut re, mut im) = (vec![0.0; n], vec![0.0; n]);
    re.iter_mut().zip(from).for_each(|(r, f)| *r = f * k);
    fft.run(&mut re, &mut im, false);
    re.truncate(n / 2 + 1);
    im.truncate(n / 2 + 1);
    (re, im)
}

impl Room {
    pub fn new(s: &Sound, even: bool, q: usize) -> Room {
        let n = (2 * q).next_power_of_two();
        let fft = Fft::new(n);
        // The way there and back makes it `n` times as loud.
        let k = (if even && s.len() > 0 { scale(s) } else { 1.0 }) as f32 / n as f32;
        Room { pieces: s.ch.iter().map(|c| c.chunks(q).map(|p| spectrum(&fft, n, p, k)).collect()).collect(), fft, n, q }
    }
    fn len(&self) -> usize {
        self.pieces.first().map_or(0, Vec::len)
    }
}

#[derive(Default)]
pub struct Convolver {
    room: Option<Arc<Room>>,
    /// What came in, in frequencies, for each channel; the newest is at `at`.
    past: [Vec<Spectrum>; 2],
    at: usize,
    /// What the last blocks still have to say.
    rest: [Vec<f32>; 2],
    still: usize,
    wide: bool,
}

impl Proc for Convolver {
    fn run(&mut self, cx: &mut Cx, ins: &[Bus], _: &[Param], outs: &mut [Bus]) {
        let from = &ins[0];
        let out = &mut outs[0];
        let Some(room) = self.room.clone().filter(|r| r.len() > 0) else { return out.clear(1, cx.q) };
        let len = room.len();
        self.still = if from.live { 0 } else { self.still.saturating_add(1) };
        if self.still > len + 1 {
            self.wide = false;
            return out.clear(1, cx.q);
        }
        if from.live && from.ch.len() > 1 && !self.wide {
            self.wide = true;
            self.past[1] = self.past[0].clone();
        }
        self.at = (self.at + 1) % len;
        for c in 0..1 + self.wide as usize {
            let blank = || (vec![0.0; room.n / 2 + 1], vec![0.0; room.n / 2 + 1]);
            self.past[c].resize_with(len, blank);
            self.past[c][self.at] = if from.live { spectrum(&room.fft, room.n, from.ch.get(c).unwrap_or(&from.ch[0]), 1.0) } else { blank() };
        }
        let side = self.wide as usize;
        // For each side, which input goes through which part of the answer.
        let ways: [&[(usize, usize)]; 2] = match room.pieces.len() {
            1 => if self.wide { [&[(0, 0)], &[(1, 0)]] } else { [&[(0, 0)], &[]] },
            2 => if self.wide { [&[(0, 0)], &[(1, 1)]] } else { [&[(0, 0)], &[(0, 1)]] },
            _ => if self.wide { [&[(0, 0), (1, 2)], &[(0, 1), (1, 3)]] } else { [&[(0, 0), (side, 2)], &[(0, 1), (side, 3)]] },
        };
        out.open(if ways[1].is_empty() { 1 } else { 2 }, cx.q);
        let half = room.n / 2 + 1;
        for (side, o) in out.ch.iter_mut().enumerate() {
            let (mut re, mut im) = (vec![0.0f32; room.n], vec![0.0f32; room.n]);
            for &(input, part) in ways[side] {
                for (k, (br, bi)) in room.pieces[part].iter().enumerate() {
                    let (ar, ai) = &self.past[input][(self.at + len - k) % len];
                    let sums = re[..half].iter_mut().zip(&mut im[..half]);
                    for ((((r, i), ar), ai), (br, bi)) in sums.zip(ar).zip(ai).zip(br.iter().zip(bi)) {
                        *r += ar * br - ai * bi;
                        *i += ar * bi + ai * br;
                    }
                }
            }
            for k in 1..half - 1 {
                (re[room.n - k], im[room.n - k]) = (re[k], -im[k]);
            }
            room.fft.run(&mut re, &mut im, true);
            let rest = &mut self.rest[side];
            rest.resize(room.n, 0.0);
            rest.iter_mut().zip(&re).for_each(|(a, b)| *a += b);
            o.copy_from_slice(&rest[..room.q]);
            rest.drain(..room.q);
        }
    }
    fn act(&mut self, _: &mut Cx, what: Act) {
        if let Act::Room(r) = what {
            *self = Convolver { room: r, still: usize::MAX, ..Convolver::default() };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::graph::{DESTINATION, Graph, Make, Mode};
    use crate::audio::sources::Player;
    use crate::audio::tests::{fixed, graph};

    /// What comes of playing one sound in the room of another, worked out the long way and by the node.
    fn both(q: usize, sound: Vec<Vec<f32>>, answer: Vec<Vec<f32>>, ways: &[&[(usize, usize)]]) {
        let n = 1024;
        let mut g: Graph = graph(ways.len(), q);
        let (sound, answer) = (Sound { rate: 8000.0, ch: sound }, Sound { rate: 8000.0, ch: answer });
        let want: Vec<Vec<f32>> = ways.iter().map(|w| (0..n).map(|i| w.iter().map(|&(a, b)| (0..=i).map(|k| sound.ch[a].get(k).unwrap_or(&0.0) * answer.ch[b].get(i - k).unwrap_or(&0.0)).sum::<f32>()).sum()).collect()).collect();
        g.add(5, Box::new(Player::new(5)), Make { inputs: 0, outputs: 1, count: 2, mode: Mode::Max, speakers: true, params: vec![fixed(1.0), fixed(0.0)] });
        g.add(6, Box::new(Convolver::default()), Make { inputs: 1, outputs: 1, count: 2, mode: Mode::Clamped, speakers: true, params: Vec::new() });
        g.act(6, Act::Room(Some(Arc::new(Room::new(&answer, false, q)))));
        g.act(5, Act::Sound(Some(Arc::new(sound))));
        g.act(5, Act::Start { at: 0.0, offset: 0.0, length: None });
        g.connect(5, 0, 6, 0, false);
        g.connect(6, 0, DESTINATION, 0, false);
        let mut got = vec![Vec::new(); ways.len()];
        while got[0].len() < n {
            let b = g.block();
            got.iter_mut().zip(&b.ch).for_each(|(g, c)| g.extend_from_slice(c));
        }
        for (w, g) in want.iter().zip(&got) {
            for (i, (w, g)) in w.iter().zip(g).enumerate() {
                assert!((w - g).abs() < 1e-4, "{i}: {g} is not {w}");
            }
        }
    }

    #[test]
    fn a_room_answers_as_it_does_when_worked_out_the_long_way() {
        let noise = |seed: u32, n: usize| { let mut s = seed; (0..n).map(|_| { s = s.wrapping_mul(1664525).wrapping_add(1013904223); (s >> 16) as f32 / 65536.0 - 0.5 }).collect::<Vec<_>>() };
        both(128, vec![noise(1, 300)], vec![noise(2, 500)], &[&[(0, 0)]]);
        both(100, vec![noise(1, 300), noise(3, 300)], vec![noise(2, 150), noise(4, 150)], &[&[(0, 0)], &[(1, 1)]]);
        both(128, vec![noise(1, 200), noise(3, 200)], vec![noise(2, 150), noise(4, 150), noise(5, 150), noise(6, 150)], &[&[(0, 0), (1, 2)], &[(0, 1), (1, 3)]]);
    }
}
