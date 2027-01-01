//! Nodes that play: constant sources, oscillators, buffers, and sound that comes from elsewhere.

use super::graph::{Act, Bus, Cx, Proc, Said, Sound};
use super::param::Param;
use super::wave::Wave;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, Weak};

/// When a source is heard.
struct When {
    id: u32,
    start: f64,
    stop: f64,
    over: bool,
}

/// The part of a block in which a source is heard, and how far into its sound the first frame is.
struct Part {
    from: usize,
    to: usize,
    early: f64,
    last: bool,
}

/// The first frame at or after a time. A time that was worked out from a frame is that frame.
fn frame_at(t: f64, rate: f64) -> f64 {
    let f = t * rate;
    let near = f.round();
    if (f - near).abs() < 1e-4 { near } else { f.ceil() }
}

impl When {
    fn new(id: u32) -> When {
        When { id, start: f64::INFINITY, stop: f64::INFINITY, over: false }
    }
    fn act(&mut self, cx: &Cx, what: &Act) {
        match *what {
            Act::Start { at, .. } => self.start = at.max(cx.now()),
            Act::Stop { at } => self.stop = at.max(cx.now()),
            _ => {}
        }
    }
    fn part(&self, cx: &Cx) -> Option<Part> {
        if self.over || self.start == f64::INFINITY {
            return None;
        }
        let (a, b) = (cx.frame as f64, (cx.frame + cx.q as u64) as f64);
        let (start, stop) = (frame_at(self.start, cx.rate), frame_at(self.stop, cx.rate));
        if start >= b {
            return None;
        }
        let from = (start - a).max(0.0) as usize;
        let to = (stop - a).clamp(from as f64, cx.q as f64) as usize;
        let early = if start >= a { (start - self.start * cx.rate).max(0.0) } else { 0.0 };
        Some(Part { from, to, early: if early < 1e-4 { 0.0 } else { early }, last: stop <= b })
    }
    fn end(&mut self, cx: &mut Cx) {
        if !self.over {
            self.over = true;
            cx.said.push(Said::Ended(self.id));
        }
    }
    fn playing(&self) -> bool {
        !self.over && self.start < f64::INFINITY
    }
}

pub struct Constant(When);

impl Constant {
    pub fn new(id: u32) -> Constant {
        Constant(When::new(id))
    }
}

impl Proc for Constant {
    fn run(&mut self, cx: &mut Cx, _: &[Bus], params: &[Param], outs: &mut [Bus]) {
        outs[0].clear(1, cx.q);
        let Some(p) = self.0.part(cx) else { return };
        outs[0].live = true;
        for i in p.from..p.to {
            outs[0].ch[0][i] = params[0].at(i);
        }
        if p.last {
            self.0.end(cx);
        }
    }
    fn act(&mut self, cx: &mut Cx, what: Act) {
        self.0.act(cx, &what);
    }
    fn playing(&self) -> bool {
        self.0.playing()
    }
}

pub struct Oscillator {
    when: When,
    wave: Arc<Wave>,
    place: f64,
}

impl Oscillator {
    pub fn new(id: u32, wave: Arc<Wave>) -> Oscillator {
        Oscillator { when: When::new(id), wave, place: 0.0 }
    }
}

impl Proc for Oscillator {
    fn run(&mut self, cx: &mut Cx, _: &[Bus], params: &[Param], outs: &mut [Bus]) {
        outs[0].clear(1, cx.q);
        let Some(p) = self.when.part(cx) else { return };
        outs[0].live = true;
        let half = cx.rate / 2.0;
        let freq = |i: usize| {
            let cents = params[1].at(i) as f64;
            let f = params[0].at(i) as f64 * if cents == 0.0 { 1.0 } else { 2f64.powf(cents / 1200.0) };
            f.clamp(-half, half)
        };
        let steady = params[0].flat() && params[1].flat();
        let mut f = freq(p.from.min(cx.q - 1));
        let (mut step, mut pick) = (self.wave.step(f), self.wave.pick(f));
        let size = self.wave.size();
        self.place += p.early * step;
        for i in p.from..p.to {
            if !steady {
                f = freq(i);
                (step, pick) = (self.wave.step(f), self.wave.pick(f));
            }
            self.place = self.place.rem_euclid(size);
            outs[0].ch[0][i] = self.wave.at(pick, self.place, step);
            self.place += step;
        }
        if p.last {
            self.when.end(cx);
        }
    }
    fn act(&mut self, cx: &mut Cx, what: Act) {
        self.when.act(cx, &what);
        if let Act::Wave(w) = what {
            self.wave = w;
        }
    }
    fn playing(&self) -> bool {
        self.when.playing()
    }
}

/// https://webaudio.github.io/web-audio-api/#playback-AudioBufferSourceNode. Places are in frames
/// of the buffer.
pub struct Player {
    when: When,
    sound: Option<Arc<Sound>>,
    repeat: (bool, f64, f64),
    offset: f64,
    length: Option<f64>,
    place: f64,
    begun: bool,
    inside: bool,
    played: f64,
}

impl Player {
    pub fn new(id: u32) -> Player {
        Player { when: When::new(id), sound: None, repeat: (false, 0.0, 0.0), offset: 0.0, length: None, place: 0.0, begun: false, inside: false, played: 0.0 }
    }
}

impl Proc for Player {
    fn run(&mut self, cx: &mut Cx, _: &[Bus], params: &[Param], outs: &mut [Bus]) {
        let out = &mut outs[0];
        // Started with nothing to play, it is over there and then.
        if self.sound.is_none() && self.when.playing() {
            self.when.end(cx);
        }
        let Some(p) = self.when.part(cx) else { return out.clear(1, cx.q) };
        let Some(sound) = self.sound.clone().filter(|s| s.len() > 0) else {
            out.clear(1, cx.q);
            return self.when.end(cx);
        };
        out.clear(sound.ch.len(), cx.q);
        out.live = true;
        let len = sound.len();
        let end = len as f64;
        let speed = params[0].at(0) as f64 * if params[1].at(0) == 0.0 { 1.0 } else { 2f64.powf(params[1].at(0) as f64 / 1200.0) };
        let step = if speed.is_finite() { speed * sound.rate / cx.rate } else { 0.0 };
        let (on, l0, l1) = self.repeat;
        let (l0, l1) = if l1 > 0.0 && l0 < l1 { ((l0.max(0.0) * sound.rate).min(end), (l1 * sound.rate).min(end)) } else { (0.0, end) };
        let (l0, l1) = if l1 > l0 { (l0, l1) } else { (0.0, end) };
        let most = self.length.map_or(f64::INFINITY, |l| l * sound.rate);
        if !self.begun && p.from < p.to {
            self.begun = true;
            self.place = (self.offset * sound.rate).min(end);
            if on && step >= 0.0 && self.place >= l1 {
                self.place = l0;
            }
            if on && step < 0.0 && self.place < l0 {
                self.place = l0;
            }
            self.place += p.early * step;
            self.played = p.early * step.abs();
            // Times become frames and back, and lose a little on the way.
            if (self.place - self.place.round()).abs() < 1e-4 {
                self.place = self.place.round();
            }
        }
        let mut done = p.last;
        for i in p.from..p.to {
            if self.played >= most - 1e-4 || (!on && (step >= 0.0 && self.place >= end || step < 0.0 && self.place < 0.0)) {
                done = true;
                break;
            }
            if on {
                if !self.inside {
                    self.inside = if step >= 0.0 { self.place >= l0 } else { self.place < l1 };
                }
                if self.inside {
                    let span = l1 - l0;
                    if self.place >= l1 {
                        self.place = l0 + (self.place - l0) % span;
                    } else if self.place < l0 {
                        self.place = l1 - (l0 - self.place) % span;
                        if self.place >= l1 {
                            self.place = l0;
                        }
                    }
                }
            }
            if self.place >= 0.0 && self.place < end {
                let k = self.place as usize;
                let x = self.place - k as f64;
                for (o, c) in out.ch.iter_mut().zip(&sound.ch) {
                    o[i] = if x < 1e-9 { c[k] } else {
                        // What follows the last frame is the start of the loop, or goes on as it went.
                        let next = if on && self.inside && (k + 1) as f64 >= l1 { c[l0 as usize] } else if k + 1 < len { c[k + 1] } else if step == 1.0 || len < 2 { 0.0 } else { 2.0 * c[k] - c[k - 1] };
                        (c[k] as f64 + (next as f64 - c[k] as f64) * x) as f32
                    };
                }
            }
            self.place += step;
            self.played += step.abs();
        }
        // It may be over just as the block is.
        if !done && self.begun {
            done = self.played >= most - 1e-4 || (!on && (step > 0.0 && self.place >= end || step < 0.0 && self.place < 0.0));
        }
        if done {
            self.when.end(cx);
        }
    }
    fn act(&mut self, cx: &mut Cx, what: Act) {
        self.when.act(cx, &what);
        match what {
            Act::Start { offset, length, .. } => (self.offset, self.length) = (offset, length),
            Act::Sound(s) => {
                if let Some(s) = &s {
                    self.offset = self.offset.min(s.len() as f64 / s.rate);
                }
                self.sound = s;
            }
            Act::Loop { on, from, to } => self.repeat = (on, from, to),
            _ => {}
        }
    }
    fn playing(&self) -> bool {
        self.when.playing()
    }
}

// ───────────────────────────── sound from elsewhere ─────────────────────────────

/// Sound on its way from one thread to another: from a microphone, a media element or another
/// context. Whoever is slow loses the oldest.
pub struct Feed {
    pub rate: f64,
    most: usize,
    ch: Vec<VecDeque<f32>>,
    /// Nothing more will come.
    pub over: bool,
}

pub type Shared = Arc<Mutex<Feed>>;

impl Feed {
    pub fn new(rate: f64, seconds: f64) -> Shared {
        Arc::new(Mutex::new(Feed { rate, most: (rate * seconds) as usize, ch: vec![VecDeque::new()], over: false }))
    }
    pub fn len(&self) -> usize {
        self.ch[0].len()
    }
    pub fn room(&self) -> usize {
        self.most.saturating_sub(self.len())
    }
    pub fn clear(&mut self) {
        self.ch.iter_mut().for_each(VecDeque::clear);
    }
    pub fn push(&mut self, ch: &[Vec<f32>]) {
        let Some(first) = ch.first() else { return };
        let was = self.len();
        if ch.len() != self.ch.len() {
            let like = self.ch[0].clone();
            self.ch.resize(ch.len(), like);
        }
        debug_assert!(self.ch.iter().all(|c| c.len() == was));
        for (to, from) in self.ch.iter_mut().zip(ch) {
            to.extend(&from[..first.len().min(from.len())]);
        }
        let spare = self.len().saturating_sub(self.most);
        self.ch.iter_mut().for_each(|c| drop(c.drain(..spare)));
    }
}

/// Plays a feed, at whatever rate the context has.
pub struct Stream {
    pub feed: Shared,
    /// How much is gathered before it starts, so that it does not run dry at once.
    ahead: usize,
    part: f64,
    flowing: bool,
    mute: bool,
}

impl Stream {
    pub fn new(feed: Shared, ahead: usize) -> Stream {
        Stream { feed, ahead, part: 0.0, flowing: false, mute: false }
    }
}

impl Proc for Stream {
    fn run(&mut self, cx: &mut Cx, _: &[Bus], _: &[Param], outs: &mut [Bus]) {
        let out = &mut outs[0];
        let Ok(mut f) = self.feed.lock() else { return out.clear(1, cx.q) };
        let step = f.rate / cx.rate;
        let need = (self.part + step * cx.q as f64).ceil() as usize + 1;
        if f.len() < need.max(if self.flowing || f.over { 0 } else { self.ahead }) {
            self.flowing = false;
            let over = f.over;
            if over {
                f.clear();
            }
            out.clear(f.ch.len(), cx.q);
            // It has only run dry, and there is silence until more comes.
            out.live = !over && !self.mute;
            return;
        }
        self.flowing = true;
        out.open(f.ch.len(), cx.q);
        for (o, c) in out.ch.iter_mut().zip(&f.ch) {
            for (i, o) in o.iter_mut().enumerate() {
                let at = self.part + step * i as f64;
                let (k, x) = (at as usize, at.fract() as f32);
                *o = if x == 0.0 { c[k] } else { c[k] + (c[k + 1] - c[k]) * x };
            }
        }
        let to = self.part + step * cx.q as f64;
        self.part = to.fract();
        f.ch.iter_mut().for_each(|c| drop(c.drain(..to as usize)));
        if self.mute {
            out.clear(1, cx.q);
        }
    }
    fn act(&mut self, _: &mut Cx, what: Act) {
        if let Act::Mute(m) = what {
            self.mute = m;
        }
    }
    fn playing(&self) -> bool {
        self.feed.lock().is_ok_and(|f| !f.over)
    }
}

/// Where sound comes from that more than one may listen to.
pub struct Hub {
    pub rate: f64,
    to: Mutex<Vec<Weak<Mutex<Feed>>>>,
}

impl Hub {
    pub fn new(rate: f64) -> Hub {
        Hub { rate, to: Mutex::default() }
    }
    /// A feed of one's own, for as long as one keeps it.
    pub fn tap(&self) -> Shared {
        let f = Feed::new(self.rate, 0.5);
        self.to.lock().unwrap_or_else(|e| e.into_inner()).push(Arc::downgrade(&f));
        f
    }
    pub fn push(&self, ch: &[Vec<f32>]) {
        self.to.lock().unwrap_or_else(|e| e.into_inner()).retain(|f| f.upgrade().is_some_and(|f| {
            f.lock().unwrap_or_else(|e| e.into_inner()).push(ch);
            true
        }));
    }
}

/// The other end: what comes in goes to those who listen.
pub struct Sink(pub Arc<Hub>);

impl Proc for Sink {
    fn run(&mut self, _: &mut Cx, ins: &[Bus], _: &[Param], _: &mut [Bus]) {
        self.0.push(&ins[0].ch);
    }
}
