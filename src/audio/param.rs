//! An AudioParam as the thread that makes the sound knows it: what has been scheduled, and the
//! values that come of it (https://webaudio.github.io/web-audio-api/#AudioParam).

use super::graph::{Bus, Wire};
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

/// What scripts read: the value, and up to which of their own settings it takes account.
#[derive(Default)]
pub struct Told {
    pub value: AtomicU32,
    pub seen: AtomicU32,
}

#[derive(Clone, Debug)]
pub enum Event {
    Set { v: f64, t: f64 },
    Line { v: f64, t: f64 },
    Exp { v: f64, t: f64 },
    Target { v: f64, t: f64, tau: f64 },
    /// `cut` is where cancelAndHoldAtTime() stopped it.
    Curve { of: Arc<[f32]>, t: f64, d: f64, cut: Option<f64> },
    /// From here on, what it happened to be here.
    Stay { t: f64 },
}

impl Event {
    pub fn time(&self) -> f64 {
        match *self {
            Event::Set { t, .. } | Event::Line { t, .. } | Event::Exp { t, .. } | Event::Target { t, .. } | Event::Curve { t, .. } | Event::Stay { t } => t,
        }
    }
    fn ramp(&self) -> bool {
        matches!(self, Event::Line { .. } | Event::Exp { .. })
    }
}

/// What is in force: an event whose time has come, and the value there was before it.
#[derive(Clone)]
struct Now {
    event: Event,
    before: f64,
}

impl Now {
    /// The value at `t`, leaving aside what comes next.
    fn at(&self, t: f64) -> f64 {
        match &self.event {
            Event::Set { v, .. } | Event::Line { v, .. } | Event::Exp { v, .. } => *v,
            Event::Stay { .. } => self.before,
            Event::Target { v, t: t0, tau } => {
                if *tau <= 0.0 { *v } else { v + (self.before - v) * (-(t - t0).max(0.0) / tau).exp() }
            }
            Event::Curve { of, t: t0, d, cut } => {
                let t = cut.map_or(t, |c| t.min(c));
                let last = of.len() - 1;
                if t >= t0 + d {
                    return of[last] as f64;
                }
                let x = last as f64 / d * (t - t0).max(0.0);
                let k = (x as usize).min(last);
                let (a, b) = (of[k] as f64, of[(k + 1).min(last)] as f64);
                a + (b - a) * (x - k as f64)
            }
        }
    }
    /// From when on its value stays as it is, and a ramp that follows starts.
    fn done(&self) -> f64 {
        match &self.event {
            Event::Curve { t, d, cut, .. } => cut.unwrap_or(t + d),
            e => e.time(),
        }
    }
    fn steady(&self, t: f64) -> bool {
        match &self.event {
            Event::Target { .. } => false,
            Event::Curve { .. } => t >= self.done(),
            _ => true,
        }
    }
    fn ramped(&self, next: &Event, t: f64) -> f64 {
        let t0 = self.done();
        let v0 = self.at(t0);
        match *next {
            Event::Line { v, t: t1 } => if t1 <= t0 { v } else { v0 + (v - v0) * ((t - t0) / (t1 - t0)) },
            Event::Exp { v, t: t1 } => if t1 <= t0 { v } else if v0 * v <= 0.0 { v0 } else { v0 * (v / v0).powf((t - t0) / (t1 - t0)) },
            _ => v0,
        }
    }
    fn value(&self, next: Option<&Event>, t: f64) -> f64 {
        match next {
            Some(n) if n.ramp() && t >= self.done() => self.ramped(n, t),
            _ => self.at(t),
        }
    }
}

pub struct Param {
    pub wires: Vec<Wire>,
    /// One value for each block.
    pub slow: bool,
    min: f32,
    max: f32,
    default: f32,
    now: Now,
    /// `now` is something that was scheduled, and not just what the value was set to.
    planned: bool,
    next: VecDeque<Event>,
    vals: Vec<f32>,
    flat: bool,
    told: Arc<Told>,
}

impl Param {
    pub fn new(value: f32, default: f32, min: f32, max: f32, slow: bool, told: Arc<Told>) -> Param {
        Param { wires: Vec::new(), slow, min, max, default, now: Now { event: Event::Set { v: value as f64, t: 0.0 }, before: value as f64 }, planned: false, next: VecDeque::new(), vals: vec![value.clamp(min, max); 1], flat: true, told }
    }

    /// Its value in the block at hand.
    #[inline]
    pub fn at(&self, i: usize) -> f32 {
        if self.flat { self.vals[0] } else { self.vals[i] }
    }
    pub fn flat(&self) -> bool {
        self.flat
    }
    pub fn vals(&self) -> &[f32] {
        if self.flat { &self.vals[..1] } else { &self.vals }
    }

    /// The value the schedule gives for a time that is not past.
    fn peek(&self, t: f64) -> f64 {
        let mut now = self.now.clone();
        for e in &self.next {
            if e.time() > t {
                return now.value(Some(e), t);
            }
            let before = now.value(Some(e), e.time());
            now = Now { event: e.clone(), before };
        }
        now.at(t)
    }

    /// `assigned` counts the times scripts set something; `t` is when they did.
    pub fn assign(&mut self, v: f64, t: f64, assigned: u32) {
        if self.next.is_empty() && self.now.steady(t) {
            self.now = Now { event: Event::Set { v, t: if self.planned { t } else { self.now.event.time().min(t) } }, before: v };
        } else {
            self.add(Event::Set { v, t }, t);
        }
        self.told.value.store((v as f32).clamp(self.min, self.max).to_bits(), Ordering::Relaxed);
        self.told.seen.store(assigned, Ordering::Release);
    }

    pub fn add(&mut self, e: Event, now: f64) {
        let t = e.time();
        let mut at = self.next.iter().position(|o| o.time() > t).unwrap_or(self.next.len());
        if e.ramp() {
            if at == 0 {
                // It starts from what there is as it is asked for, unless something was scheduled.
                if matches!(self.now.event, Event::Target { .. }) {
                    self.next.push_front(Event::Stay { t: now.max(self.now.event.time()) });
                    at += 1;
                }
            } else if let Event::Target { t: from, .. } = self.next[at - 1] {
                if from > now {
                    self.next[at - 1] = Event::Stay { t: from };
                } else {
                    self.next.insert(at, Event::Stay { t: now });
                    at += 1;
                }
            }
        }
        self.next.insert(at, e);
    }

    /// The first ramp with nothing scheduled before it starts from here.
    pub fn begin(&mut self, now: f64) {
        if !self.planned && self.next.is_empty() && self.now.steady(now) && self.now.done() < now {
            let v = self.now.at(now);
            self.now = Now { event: Event::Set { v, t: now }, before: v };
        }
    }

    pub fn cancel(&mut self, from: f64) {
        let gone = |e: &Event| match *e {
            Event::Curve { t, d, .. } => from <= t + d,
            _ => e.time() >= from,
        };
        let at = self.next.iter().position(gone).unwrap_or(self.next.len());
        self.next.truncate(at);
        if matches!(self.now.event, Event::Curve { .. }) && gone(&self.now.event) || self.now.event.time() > from {
            let v = self.now.before;
            self.now = Now { event: Event::Set { v, t: from.min(self.now.event.time()) }, before: v };
        }
    }

    pub fn hold(&mut self, t: f64) {
        // A curve that would only start here does not.
        let after = |e: &Event| e.time() > t || matches!(e, Event::Curve { .. }) && e.time() >= t;
        if let Some(k) = self.next.iter().position(after).filter(|k| !self.next[*k].ramp()) {
            self.next.truncate(k);
        }
        // (As scripts would give it back.)
        let v = self.peek(t) as f32 as f64;
        let at = self.next.iter().position(|e| e.time() > t).unwrap_or(self.next.len());
        let ramp = self.next.get(at).cloned().filter(Event::ramp);
        self.next.truncate(at);
        match ramp {
            Some(Event::Line { .. }) => self.next.push_back(Event::Line { v, t }),
            Some(_) => self.next.push_back(Event::Exp { v, t }),
            None => {
                let last = self.next.back_mut().unwrap_or(&mut self.now.event);
                match last {
                    Event::Target { .. } => self.next.push_back(Event::Set { v, t }),
                    Event::Curve { t: t0, d, cut, .. } if t < *t0 + *d => *cut = Some(cut.map_or(t, |c| c.min(t))),
                    _ => {}
                }
            }
        }
    }

    /// What is due by now is in force.
    fn pass(&mut self, t: f64) {
        while let Some(e) = self.next.pop_front_if(|e| e.time() <= t) {
            let before = self.now.value(Some(&e), e.time());
            self.now = Now { event: e, before };
            self.planned = true;
        }
    }

    /// Work out the values of the block that starts at `frame`. `mixed` is what other nodes add.
    pub fn compute(&mut self, frame: u64, rate: f64, q: usize, mixed: Option<&[f32]>) {
        let start = frame as f64 / rate;
        let end = (frame + q as u64) as f64 / rate;
        self.pass(start);
        let quiet = self.now.steady(start) && self.next.front().is_none_or(|e| !e.ramp() && e.time() >= end);
        let n = if self.slow { 1 } else { q };
        let last;
        if quiet {
            let v = self.now.at(start);
            last = v;
            self.vals.clear();
            self.vals.push(v as f32);
            self.flat = true;
        } else {
            self.vals.resize(n, 0.0);
            self.flat = self.slow;
            let mut i = 0;
            let mut v = 0.0;
            while i < n {
                let t = (frame + i as u64) as f64 / rate;
                self.pass(t);
                let next = self.next.front();
                v = self.now.value(next, t);
                self.vals[i] = v as f32;
                i += 1;
                if self.now.steady(t) && next.is_none_or(|e| !e.ramp()) {
                    // The same until something else is due.
                    while i < n && next.is_none_or(|e| e.time() > (frame + i as u64) as f64 / rate) {
                        self.vals[i] = v as f32;
                        i += 1;
                    }
                }
            }
            last = v;
            if self.slow {
                // What falls due later in the block is still passed in order.
                self.vals.truncate(1);
            }
        }
        self.told.value.store((last as f32).clamp(self.min, self.max).to_bits(), Ordering::Release);
        if let Some(m) = mixed {
            if self.slow {
                self.vals[0] += m[0];
            } else {
                if self.flat {
                    let v = self.vals[0];
                    self.vals.resize(q, v);
                    self.flat = false;
                }
                self.vals.iter_mut().zip(m).for_each(|(v, m)| *v += m);
            }
        }
        for v in &mut self.vals {
            *v = if v.is_nan() { self.default } else { v.clamp(self.min, self.max) };
        }
    }

    /// The sum of what is connected to it, as one channel; `None` if nothing is.
    pub fn mix<'a>(&self, buses: impl Iterator<Item = &'a Bus>, q: usize) -> Option<Vec<f32>> {
        if self.wires.is_empty() {
            return None;
        }
        let mut sum = Bus::sized(1, q);
        buses.filter(|b| b.live).for_each(|b| b.mix(&mut sum, true));
        sum.ch.pop()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn param(v: f32) -> Param {
        Param::new(v, 0.0, f32::MIN, f32::MAX, false, Arc::default())
    }
    /// The values at each of the first `n` frames, at eight a second.
    fn run(p: &mut Param, n: u64) -> Vec<f32> {
        (0..n / 4).flat_map(|k| { p.compute(k * 4, 8.0, 4, None); (0..4).map(|i| p.at(i)).collect::<Vec<_>>() }).collect()
    }

    #[test]
    fn what_is_scheduled_comes_when_it_is_due() {
        let mut p = param(1.0);
        p.add(Event::Set { v: 3.0, t: 0.25 }, 0.0);
        p.add(Event::Line { v: 7.0, t: 0.75 }, 0.0);
        p.add(Event::Exp { v: 28.0, t: 1.0 }, 0.0);
        assert_eq!(run(&mut p, 12), [1.0, 1.0, 3.0, 4.0, 5.0, 6.0, 7.0, 14.0, 28.0, 28.0, 28.0, 28.0]);
    }

    #[test]
    fn a_curve_is_gone_through_and_its_end_stays() {
        let mut p = param(9.0);
        p.add(Event::Curve { of: [0.0, 4.0, 0.0].into(), t: 0.0, d: 1.0, cut: None }, 0.0);
        assert_eq!(run(&mut p, 12), [0.0, 1.0, 2.0, 3.0, 4.0, 3.0, 2.0, 1.0, 0.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn holding_keeps_what_there_is_then() {
        let mut p = param(0.0);
        p.add(Event::Set { v: 0.0, t: 0.0 }, 0.0);
        p.add(Event::Line { v: 8.0, t: 1.0 }, 0.0);
        p.hold(0.5);
        assert_eq!(run(&mut p, 8), [0.0, 1.0, 2.0, 3.0, 4.0, 4.0, 4.0, 4.0]);
        let mut p = param(0.0);
        p.add(Event::Curve { of: [0.0, 8.0].into(), t: 0.0, d: 1.0, cut: None }, 0.0);
        p.hold(0.25);
        assert_eq!(run(&mut p, 8), [0.0, 1.0, 2.0, 2.0, 2.0, 2.0, 2.0, 2.0]);
        let mut p = param(1.0);
        p.add(Event::Target { v: 0.0, t: 0.0, tau: 0.5 }, 0.0);
        p.hold(0.25);
        let v = run(&mut p, 8);
        assert!((v[2] - (-0.5f32).exp()).abs() < 1e-6 && v[2..].iter().all(|x| *x == v[2]));
    }

    #[test]
    fn a_ramp_asked_for_late_starts_where_the_event_before_it_was() {
        let mut p = param(1.0);
        p.add(Event::Set { v: 1.0, t: 0.25 }, 0.0);
        assert_eq!(run(&mut p, 4), [1.0; 4]);
        p.begin(0.5);
        p.add(Event::Line { v: 3.0, t: 1.25 }, 0.5);
        p.compute(4, 8.0, 4, None);
        assert_eq!(p.vals(), [1.5, 1.75, 2.0, 2.25]);
        // With nothing before it, from when it was asked for; and what is due as a block starts leaves that steady.
        let mut p = param(1.0);
        p.begin(0.5);
        p.add(Event::Set { v: 1.0, t: 0.5 }, 0.5);
        p.add(Event::Line { v: 3.0, t: 1.5 }, 0.5);
        p.compute(4, 8.0, 4, None);
        assert_eq!(p.vals(), [1.0, 1.25, 1.5, 1.75]);
        let mut p = param(1.0);
        p.add(Event::Set { v: 2.0, t: 0.5 }, 0.0);
        p.compute(4, 8.0, 4, None);
        assert_eq!(p.vals(), [2.0]);
    }

    #[test]
    fn a_curve_held_where_it_starts_never_does() {
        let mut p = param(0.5);
        p.add(Event::Curve { of: [-1.0, 1.0].into(), t: 0.5, d: 1.0, cut: None }, 0.0);
        p.hold(0.5);
        assert_eq!(run(&mut p, 8), [0.5; 8]);
    }

    #[test]
    fn cancelling_goes_back_to_what_was() {
        let mut p = param(1.0);
        p.add(Event::Set { v: 2.0, t: 0.125 }, 0.0);
        p.add(Event::Line { v: 9.0, t: 1.0 }, 0.0);
        p.cancel(0.5);
        assert_eq!(run(&mut p, 8), [1.0, 2.0, 2.0, 2.0, 2.0, 2.0, 2.0, 2.0]);
    }

    #[test]
    fn a_ramp_goes_on_from_where_an_approach_was() {
        let mut p = param(1.0);
        p.add(Event::Target { v: 0.0, t: 0.5, tau: 1.0 }, 0.0);
        p.add(Event::Line { v: 5.0, t: 1.0 }, 0.0);
        assert_eq!(run(&mut p, 12)[..9], [1.0, 1.0, 1.0, 1.0, 1.0, 2.0, 3.0, 4.0, 5.0]);
    }

    #[test]
    fn slow_ones_have_one_value_a_block_and_none_is_out_of_range() {
        let mut p = Param::new(0.0, 0.5, 0.0, 1.0, true, Arc::default());
        p.add(Event::Line { v: 2.0, t: 1.0 }, 0.0);
        p.compute(0, 8.0, 4, None);
        assert_eq!(p.vals(), [0.0]);
        p.compute(4, 8.0, 4, Some(&[5.0; 4]));
        assert_eq!(p.vals(), [1.0]);
        p.compute(8, 8.0, 4, Some(&[f32::NAN; 4]));
        assert_eq!(p.vals(), [0.5]);
    }
}
