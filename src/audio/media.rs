//! What an `<audio>` element plays: a file, read piece by piece on a thread of its own (`read`)
//! and heard through a node of a graph (`Deck`). media.js has the element's side.

use super::decode::Reader;
use super::graph::{Bus, Cx, Proc};
use super::param::Param;
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

/// How much is read ahead, in seconds.
const AHEAD: f64 = 1.0;

/// What becomes of it, for the element to hear.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Turn {
    Ended,
    /// It went on from the start again.
    Again,
    Seeked,
}

struct Piece {
    /// When it is in the file.
    at: f64,
    rate: f64,
    ch: Vec<Vec<f32>>,
}

pub struct State {
    pieces: VecDeque<Piece>,
    /// Where in the first piece it is, in frames.
    pos: f64,
    /// Where it is while there are no pieces.
    at: f64,
    seek: Option<f64>,
    /// The file has been read to its end.
    over: bool,
    quit: bool,
    pub playing: bool,
    pub looped: bool,
    pub volume: f32,
    pub speed: f64,
    /// At another speed it is to sound as high as before.
    pub pitch: bool,
    /// Counts the seeks.
    turn: u32,
}

impl State {
    fn time(&self) -> f64 {
        self.seek.unwrap_or_else(|| self.pieces.front().map_or(self.at, |p| p.at + self.pos / p.rate))
    }
    fn ahead(&self) -> f64 {
        self.pieces.iter().map(|p| p.ch[0].len() as f64 / p.rate).sum::<f64>()
    }
    /// Go on by so many frames of the file. Answers whether that led from its end to its start.
    fn advance(&mut self, by: f64) -> bool {
        let mut again = false;
        self.pos += by;
        while let Some(p) = self.pieces.front().filter(|p| self.pos >= p.ch[0].len() as f64) {
            let (n, was, rate) = (p.ch[0].len() as f64, p.at, p.rate);
            self.pos -= n;
            self.at = was + n / rate;
            self.pieces.pop_front();
            again |= self.pieces.front().is_some_and(|p| p.at < was);
            if self.pieces.is_empty() {
                self.pos = 0.0;
            }
        }
        again
    }
    /// The next frames from here on; past the end of the file there is silence. `None` if they are still to be read.
    fn look(&self, n: usize) -> Option<Vec<Vec<f32>>> {
        let first = self.pieces.front()?;
        let mut out = vec![Vec::with_capacity(n); first.ch.len()];
        let mut skip = self.pos as usize;
        for p in &self.pieces {
            for (c, o) in out.iter_mut().enumerate() {
                let one = &p.ch[c.min(p.ch.len() - 1)];
                let room = n - o.len();
                o.extend(one.iter().skip(skip).take(room));
            }
            skip = 0;
        }
        if out[0].len() < n && !self.over {
            return None;
        }
        out.iter_mut().for_each(|o| o.resize(n, 0.0));
        Some(out)
    }
}

/// One file being played, shared by the page, the thread that reads and the one that plays.
pub struct Playing {
    state: Mutex<State>,
    wake: Condvar,
    tell: Box<dyn Fn(Turn) + Send + Sync>,
}

impl Playing {
    pub fn new(tell: impl Fn(Turn) + Send + Sync + 'static) -> Arc<Playing> {
        let state = State { pieces: VecDeque::new(), pos: 0.0, at: 0.0, seek: None, over: false, quit: false, playing: false, looped: false, volume: 1.0, speed: 1.0, pitch: false, turn: 0 };
        Arc::new(Playing { state: Mutex::new(state), wake: Condvar::new(), tell: Box::new(tell) })
    }
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn change(&self, f: impl FnOnce(&mut State)) {
        f(&mut self.lock());
        self.wake.notify_all();
    }
    pub fn time(&self) -> f64 {
        self.lock().time()
    }
    pub fn seek(&self, to: f64) {
        self.change(|s| {
            s.seek = Some(to);
            s.turn += 1;
            s.pieces.clear();
            s.pos = 0.0;
        });
    }
    pub fn quit(&self) {
        self.change(|s| s.quit = true);
    }
}

/// Keep enough read ahead until the element is done with it.
pub fn read(p: &Playing, mut from: Reader) {
    let mut at = 0.0;
    loop {
        let mut s = p.lock();
        while !s.quit && s.seek.is_none() && (s.over || s.ahead() >= AHEAD * s.speed.max(1.0)) {
            s = p.wake.wait_timeout(s, Duration::from_secs(60)).unwrap_or_else(|e| e.into_inner()).0;
        }
        if s.quit {
            return;
        }
        let to = s.seek;
        let looped = s.looped;
        drop(s);
        if let Some(to) = to {
            let went = from.seek(to);
            let mut s = p.lock();
            // Somewhere else again, in the meantime?
            if s.seek == Some(to) {
                (s.seek, s.at, s.over) = (None, to, !went);
                at = to;
                drop(s);
                (p.tell)(Turn::Seeked);
            }
            continue;
        }
        match from.next() {
            Some((when, ch)) => {
                let n = ch.first().map_or(0, Vec::len);
                if n == 0 {
                    continue;
                }
                let t = when.unwrap_or(at);
                at = t + n as f64 / from.rate;
                let mut s = p.lock();
                if s.seek.is_none() {
                    s.pieces.push_back(Piece { at: t, rate: from.rate, ch });
                }
            }
            None if looped && at > 0.0 && from.seek(0.0) => at = 0.0,
            None => p.lock().over = true,
        }
    }
}

/// Sound made longer or shorter that stays as high as it was: short pieces of it are laid over one
/// another, each where it goes on best from the one before (WSOLA).
#[derive(Default)]
struct Stretch {
    /// What goes on from the last piece, to fade out under the next.
    tail: Vec<Vec<f32>>,
    made: Vec<VecDeque<f32>>,
    part: f64,
    turn: u32,
}

impl Stretch {
    /// One piece more, if what it needs has been read.
    fn step(&mut self, s: &mut State, again: &mut bool) -> bool {
        let Some(rate) = s.pieces.front().map(|p| p.rate) else { return false };
        let (hop, reach) = ((rate * 0.012) as usize, (rate * 0.01) as usize);
        let Some(from) = s.look(2 * hop + reach) else { return false };
        if self.tail.len() != from.len() || self.tail[0].len() != hop {
            self.tail = from.iter().map(|c| c[..hop].to_vec()).collect();
            self.made.resize(from.len(), VecDeque::new());
        }
        let like = |at: usize| {
            let (mut both, mut own) = (0.0f32, 1e-9f32);
            for (a, b) in self.tail[0].iter().zip(&from[0][at..]).step_by(2) {
                (both, own) = (both + a * b, own + b * b);
            }
            both / own.sqrt()
        };
        let best = (0..reach).step_by(2).map(|at| (at, like(at))).fold((0, f32::MIN), |m, x| if x.1 > m.1 { x } else { m }).0;
        for ((made, tail), c) in self.made.iter_mut().zip(&mut self.tail).zip(&from) {
            made.extend((0..hop).map(|i| {
                let k = i as f32 / hop as f32;
                tail[i] * (1.0 - k) + c[best + i] * k
            }));
            tail.copy_from_slice(&c[best + hop..best + 2 * hop]);
        }
        *again |= s.advance(hop as f64 * s.speed);
        true
    }

    fn run(&mut self, s: &mut State, out: &mut Bus, rate: f64, q: usize) -> bool {
        let mut again = false;
        if self.turn != s.turn {
            *self = Stretch { turn: s.turn, ..Stretch::default() };
        }
        let Some(step) = s.pieces.front().map(|p| p.rate / rate) else { return false };
        let need = (self.part + step * q as f64).ceil() as usize + 1;
        while self.made.first().map_or(0, VecDeque::len) < need && self.step(s, &mut again) {}
        out.open(self.made.len().max(1), q);
        for (o, m) in out.ch.iter_mut().zip(&self.made) {
            for (i, o) in o.iter_mut().enumerate() {
                let at = self.part + step * i as f64;
                let get = |k: usize| m.get(k).copied().unwrap_or(0.0);
                let a = get(at as usize);
                *o = (a + (get(at as usize + 1) - a) * at.fract() as f32) * s.volume;
            }
        }
        let to = self.part + step * q as f64;
        self.part = to.fract();
        self.made.iter_mut().for_each(|m| drop(m.drain(..(to as usize).min(m.len()))));
        again
    }
}

/// The node that plays it.
pub struct Deck {
    of: Arc<Playing>,
    stretch: Stretch,
}

impl Deck {
    pub fn new(of: Arc<Playing>) -> Deck {
        Deck { of, stretch: Stretch::default() }
    }
}

impl Proc for Deck {
    fn run(&mut self, cx: &mut Cx, _: &[Bus], _: &[Param], outs: &mut [Bus]) {
        let out = &mut outs[0];
        let mut guard = self.of.lock();
        let s = &mut *guard;
        let Some(first) = s.pieces.front().filter(|_| s.playing && s.speed > 0.0) else {
            out.clear(1, cx.q);
            let done = s.playing && s.over && s.seek.is_none() && s.pieces.is_empty();
            if done {
                s.playing = false;
                drop(guard);
                (self.of.tell)(Turn::Ended);
            }
            return;
        };
        let mut again = false;
        if s.pitch && s.speed != 1.0 {
            again = self.stretch.run(s, out, cx.rate, cx.q);
        } else {
            self.stretch.tail.clear();
            out.open(first.ch.len(), cx.q);
            out.ch.iter_mut().for_each(|c| c.fill(0.0));
            for i in 0..cx.q {
                let Some(p) = s.pieces.front() else { break };
                let (k, x) = (s.pos as usize, s.pos.fract() as f32);
                for (c, o) in out.ch.iter_mut().enumerate() {
                    // (Files whose pieces differ in channels are rare, and heard as well as may be.)
                    let one = &p.ch[c.min(p.ch.len() - 1)];
                    let next = one.get(k + 1).or_else(|| s.pieces.get(1).and_then(|n| n.ch.get(c)?.first())).unwrap_or(&one[k]);
                    o[i] = (one[k] + (next - one[k]) * x) * s.volume;
                }
                let by = s.speed * p.rate / cx.rate;
                again |= s.advance(by);
            }
        }
        drop(guard);
        self.of.wake.notify_all();
        if again {
            (self.of.tell)(Turn::Again);
        }
    }
    fn playing(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::decode::wav;
    use super::*;
    use crate::audio::graph::{DESTINATION, Graph, Make, Mode};
    use std::sync::mpsc::{Receiver, channel};

    /// A file that rises from 0 to 1 over so many seconds, on its way to an ear that runs at twice its rate.
    fn deck(seconds: f64) -> (Arc<Playing>, Graph, Receiver<Turn>) {
        let n = (seconds * 8000.0) as usize;
        let file = wav(&(0..n).map(|i| i as f32 / n as f32).collect::<Vec<_>>(), 1, 8000);
        let (tx, rx) = channel();
        let p = Playing::new(move |t| { let _ = tx.send(t); });
        let (reader, own) = (Reader::new(file).unwrap(), p.clone());
        std::thread::spawn(move || read(&own, reader));
        let mut g = Graph::new(16000.0, 128, 1, true, vec![]);
        g.add(9, Box::new(Deck::new(p.clone())), Make { inputs: 0, outputs: 1, count: 1, mode: Mode::Max, speakers: true, params: vec![] });
        g.connect(9, 0, DESTINATION, 0, false);
        (p, g, rx)
    }
    fn hear(p: &Playing, g: &mut Graph, seconds: f64) -> Vec<f32> {
        let mut all = Vec::new();
        for _ in 0..(seconds * 16000.0 / 128.0) as usize {
            // What is not read yet is waited for, so that it does not matter how fast this runs.
            while { let s = p.lock(); s.playing && s.pieces.len() < 2 && !s.over } {
                std::thread::yield_now();
            }
            all.extend_from_slice(&g.block().ch[0]);
        }
        all
    }

    #[test]
    fn a_file_is_played_to_its_end_from_where_one_likes() {
        let (p, mut g, turns) = deck(2.0);
        assert!(hear(&p, &mut g, 0.1).iter().all(|v| *v == 0.0) && p.time() == 0.0, "it waits to be played");
        p.change(|s| (s.playing, s.volume) = (true, 0.5));
        let got = hear(&p, &mut g, 0.8);
        assert!((got[8000] - 0.125).abs() < 1e-3 && (p.time() - 0.8).abs() < 0.01, "{} {}", got[8000], p.time());
        p.seek(1.5);
        assert_eq!(p.time(), 1.5);
        assert_eq!(turns.recv().unwrap(), Turn::Seeked);
        p.change(|s| (s.speed, s.volume) = (2.0, 1.0));
        let got = hear(&p, &mut g, 0.5);
        assert!((got[1600] - 0.85).abs() < 0.01, "{}", got[1600]);
        assert_eq!(turns.recv().unwrap(), Turn::Ended);
        assert!((p.time() - 2.0).abs() < 0.01 && !p.lock().playing);
        p.quit();
    }

    #[test]
    fn faster_is_not_higher() {
        let (rate, hz) = (8000.0, 400.0);
        let file = wav(&(0..16000).map(|i| (std::f64::consts::TAU * hz * i as f64 / rate).sin() as f32).collect::<Vec<_>>(), 1, 8000);
        for (speed, pitch, want) in [(1.5, true, hz), (0.75, true, hz), (1.5, false, hz * 1.5)] {
            let p = Playing::new(|_| {});
            let (reader, own) = (Reader::new(file.clone()).unwrap(), p.clone());
            std::thread::spawn(move || read(&own, reader));
            p.change(|s| (s.playing, s.speed, s.pitch) = (true, speed, pitch));
            while p.lock().ahead() < 1.0 {
                std::thread::yield_now();
            }
            let mut g = Graph::new(16000.0, 128, 1, true, vec![]);
            g.add(9, Box::new(Deck::new(p.clone())), Make { inputs: 0, outputs: 1, count: 1, mode: Mode::Max, speakers: true, params: vec![] });
            g.connect(9, 0, DESTINATION, 0, false);
            let got: Vec<f32> = (0..50).flat_map(|_| g.block().ch[0].clone()).collect();
            let ups = got[640..].windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count() as f64;
            let heard = ups / ((got.len() - 640) as f64 / 16000.0);
            assert!((heard - want).abs() < 12.0, "{speed} {pitch}: {heard}");
            assert!((p.time() - 0.4 * speed).abs() < 0.05, "{speed}: {}", p.time());
            p.quit();
        }
    }

    #[test]
    fn it_goes_round_if_it_is_to() {
        let (p, mut g, turns) = deck(0.2);
        p.change(|s| (s.playing, s.looped) = (true, true));
        let got = hear(&p, &mut g, 0.5);
        assert!((got[16000 * 3 / 10] - 0.5).abs() < 0.05, "{}", got[4800]);
        assert_eq!(turns.recv().unwrap(), Turn::Again);
        p.quit();
    }
}
