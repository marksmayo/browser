//! The graph of a context: its nodes, what is connected to what, and the working out of one block
//! after the other (https://webaudio.github.io/web-audio-api/#rendering-loop).

use super::param::{Event, Param};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

pub type Id = u32;
/// Nodes every context has.
pub const DESTINATION: Id = 1;
pub const LISTENER: Id = 2;
pub const MOST_CHANNELS: usize = 32;

/// An output of a node, as an input elsewhere knows it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Wire {
    pub node: Id,
    pub out: usize,
}

/// One block of sound.
#[derive(Clone, Default)]
pub struct Bus {
    pub ch: Vec<Vec<f32>>,
    /// Something is making it. What is not live is one channel of silence.
    pub live: bool,
}

impl Bus {
    pub fn sized(n: usize, q: usize) -> Bus {
        Bus { ch: vec![vec![0.0; q]; n], live: false }
    }
    /// So many channels of silence.
    pub fn clear(&mut self, n: usize, q: usize) {
        self.ch.truncate(n);
        for c in &mut self.ch {
            c.clear();
            c.resize(q, 0.0);
        }
        self.ch.resize_with(n, || vec![0.0; q]);
        self.live = false;
    }
    /// So many channels, to be written over.
    pub fn open(&mut self, n: usize, q: usize) {
        self.ch.truncate(n);
        for c in &mut self.ch {
            c.resize(q, 0.0);
        }
        self.ch.resize_with(n, || vec![0.0; q]);
        self.live = true;
    }
    pub fn copy(&mut self, from: &Bus) {
        self.live = from.live;
        self.ch.truncate(from.ch.len());
        for (i, c) in from.ch.iter().enumerate() {
            match self.ch.get_mut(i) {
                Some(to) => to.clone_from(c),
                None => self.ch.push(c.clone()),
            }
        }
    }

    /// Add this to `to`, which has channels of its own number
    /// (https://webaudio.github.io/web-audio-api/#channel-up-mixing-and-down-mixing).
    pub fn mix(&self, to: &mut Bus, speakers: bool) {
        fn add(to: &mut [f32], from: &[f32], k: f32) {
            if k == 1.0 { to.iter_mut().zip(from).for_each(|(t, f)| *t += f) } else { to.iter_mut().zip(from).for_each(|(t, f)| *t += f * k) }
        }
        const H: f32 = std::f32::consts::FRAC_1_SQRT_2;
        let (n, m) = (self.ch.len(), to.ch.len());
        // (to, from, how much)
        let how: &[(usize, usize, f32)] = match (n, m) {
            _ if !speakers || n == m => &[],
            (1, 2 | 4) => &[(0, 0, 1.0), (1, 0, 1.0)],
            (1, 6) => &[(2, 0, 1.0)],
            (2, 4 | 6) => &[(0, 0, 1.0), (1, 1, 1.0)],
            (4, 6) => &[(0, 0, 1.0), (1, 1, 1.0), (4, 2, 1.0), (5, 3, 1.0)],
            (2, 1) => &[(0, 0, 0.5), (0, 1, 0.5)],
            (4, 1) => &[(0, 0, 0.25), (0, 1, 0.25), (0, 2, 0.25), (0, 3, 0.25)],
            (6, 1) => &[(0, 0, H), (0, 1, H), (0, 2, 1.0), (0, 4, 0.5), (0, 5, 0.5)],
            (4, 2) => &[(0, 0, 0.5), (0, 2, 0.5), (1, 1, 0.5), (1, 3, 0.5)],
            (6, 2) => &[(0, 0, 1.0), (0, 2, H), (0, 4, H), (1, 1, 1.0), (1, 2, H), (1, 5, H)],
            (6, 4) => &[(0, 0, 1.0), (0, 2, H), (1, 1, 1.0), (1, 2, H), (2, 4, 1.0), (3, 5, 1.0)],
            _ => &[],
        };
        if how.is_empty() {
            for (t, f) in to.ch.iter_mut().zip(&self.ch) {
                add(t, f, 1.0);
            }
        }
        for &(t, f, k) in how {
            add(&mut to.ch[t], &self.ch[f], k);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    Max,
    Clamped,
    Explicit,
}

/// What a page tells a node.
#[derive(Clone)]
pub enum Act {
    Start { at: f64, offset: f64, length: Option<f64> },
    Stop { at: f64 },
    /// Of a buffer source: what to play. `None` takes it away.
    Sound(Option<Arc<Sound>>),
    /// Of a convolver.
    Room(Option<Arc<super::room::Room>>),
    Loop { on: bool, from: f64, to: f64 },
    Wave(Arc<super::wave::Wave>),
    Curve(Option<Arc<[f32]>>),
    Oversample(u8),
    /// Of a filter, which one; of a panner, which model.
    Kind(u8),
    /// Of a panner: the distance model, and the numbers that go with it.
    Place { model: u8, near: f64, far: f64, fall: f64, inner: f64, outer: f64, gain: f64 },
    /// Of a script processor: what it made.
    Made(Vec<Vec<f32>>),
    /// Of what plays sound from elsewhere.
    Mute(bool),
}

/// Sound in memory.
pub struct Sound {
    pub rate: f64,
    pub ch: Vec<Vec<f32>>,
}

impl Sound {
    pub fn len(&self) -> usize {
        self.ch.first().map_or(0, Vec::len)
    }
}

/// What the graph says to the page.
#[derive(Debug, PartialEq)]
pub enum Said {
    Ended(Id),
    /// A script processor has a block for the page to work on: its time, and the sound.
    Script(Id, f64, Vec<Vec<f32>>),
    /// The script of a processor threw.
    Broke(Id, String),
}

/// What nodes see of everything around them.
pub struct Cx {
    pub rate: f64,
    pub q: usize,
    /// The first frame of the block at hand.
    pub frame: u64,
    pub said: Vec<Said>,
    /// The nine numbers of the listener, for each frame or for all.
    pub listener: [Vec<f32>; 9],
    /// The graph is worked out as fast as it goes, not as it is heard.
    pub offline: bool,
}

impl Cx {
    pub fn now(&self) -> f64 {
        self.frame as f64 / self.rate
    }
}

pub trait Proc {
    /// Work out one block. `outs` hold the block before; whoever leaves one as it was clears it.
    fn run(&mut self, cx: &mut Cx, ins: &[Bus], params: &[Param], outs: &mut [Bus]);
    fn act(&mut self, _cx: &mut Cx, _what: Act) {}
    /// A delay can be read before it is fed, which lets sound go round.
    fn delays(&self) -> bool {
        false
    }
    fn feed(&mut self, _cx: &mut Cx, _ins: &[Bus]) {}
    /// It makes sound, or will, with nothing connected to it.
    fn playing(&self) -> bool {
        false
    }
}

pub struct Node {
    pub proc: Box<dyn Proc>,
    pub params: Vec<Param>,
    wires: Vec<Vec<Wire>>,
    ins: Vec<Bus>,
    pub outs: Vec<Bus>,
    count: usize,
    mode: Mode,
    speakers: bool,
    /// Scripts can still reach it.
    pub held: bool,
    /// Part of a ring without a delay, which makes no sound.
    mute: bool,
}

#[derive(Clone, Copy)]
enum Step {
    Run(Id),
    /// A delay in a ring: first what comes out, later what goes in.
    Read(Id),
    Feed(Id),
}

pub struct Graph {
    pub cx: Cx,
    nodes: HashMap<Id, Node>,
    order: Vec<Step>,
    stale: bool,
    /// Blocks until those that are done with are looked for.
    sweep: u32,
}

/// What a node is made with.
pub struct Make {
    pub inputs: usize,
    pub outputs: usize,
    pub count: usize,
    pub mode: Mode,
    pub speakers: bool,
    pub params: Vec<Param>,
}

impl Graph {
    pub fn new(rate: f64, q: usize, channels: usize, offline: bool, listener: Vec<Param>) -> Graph {
        let cx = Cx { rate, q, frame: 0, said: Vec::new(), listener: std::array::from_fn(|_| vec![0.0]), offline };
        let mut g = Graph { cx, nodes: HashMap::new(), order: Vec::new(), stale: true, sweep: 0 };
        g.add(DESTINATION, Box::new(super::nodes::Pass), Make { inputs: 1, outputs: 1, count: channels, mode: Mode::Explicit, speakers: true, params: Vec::new() });
        g.add(LISTENER, Box::new(super::nodes::Listener), Make { inputs: 0, outputs: 0, count: 1, mode: Mode::Max, speakers: true, params: listener });
        g
    }

    pub fn add(&mut self, id: Id, proc: Box<dyn Proc>, m: Make) {
        let q = self.cx.q;
        self.nodes.insert(id, Node { proc, params: m.params, wires: vec![Vec::new(); m.inputs], ins: vec![Bus::sized(1, q); m.inputs], outs: vec![Bus::sized(1, q); m.outputs], count: m.count, mode: m.mode, speakers: m.speakers, held: true, mute: false });
        self.stale = true;
    }

    /// A node goes at once, and its wires with it.
    pub fn remove(&mut self, id: Id) {
        self.nodes.remove(&id);
        for n in self.nodes.values_mut() {
            n.wires.iter_mut().chain(n.params.iter_mut().map(|p| &mut p.wires)).for_each(|w| w.retain(|w| w.node != id));
        }
        self.stale = true;
    }

    /// Something else does the work of a node, whose connections stay.
    pub fn change(&mut self, id: Id, proc: Box<dyn Proc>) {
        if let Some(n) = self.nodes.get_mut(&id) {
            n.proc = proc;
            self.stale = true;
        }
    }

    pub fn node(&mut self, id: Id) -> Option<&mut Node> {
        self.nodes.get_mut(&id)
    }
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn act(&mut self, id: Id, what: Act) {
        if let Some(n) = self.nodes.get_mut(&id) {
            n.proc.act(&mut self.cx, what);
        }
    }

    pub fn shape(&mut self, id: Id, count: usize, mode: Mode, speakers: bool) {
        if let Some(n) = self.nodes.get_mut(&id) {
            (n.count, n.mode, n.speakers) = (count.clamp(1, MOST_CHANNELS), mode, speakers);
        }
    }

    /// The wires that end at an input of a node, or at one of its parameters.
    fn end(&mut self, to: Id, at: usize, param: bool) -> Option<&mut Vec<Wire>> {
        let n = self.nodes.get_mut(&to)?;
        if param { n.params.get_mut(at).map(|p| &mut p.wires) } else { n.wires.get_mut(at) }
    }

    pub fn connect(&mut self, from: Id, out: usize, to: Id, at: usize, param: bool) {
        if self.nodes.get(&from).is_none_or(|n| n.outs.len() <= out) {
            return;
        }
        let wire = Wire { node: from, out };
        if let Some(w) = self.end(to, at, param).filter(|w| !w.contains(&wire)) {
            w.push(wire);
            self.stale = true;
        }
    }

    pub fn disconnect(&mut self, from: Id, out: usize, to: Id, at: usize, param: bool) {
        if let Some(w) = self.end(to, at, param) {
            w.retain(|w| *w != Wire { node: from, out });
            self.stale = true;
        }
    }

    pub fn param(&mut self, node: Id, i: usize) -> Option<&mut Param> {
        self.nodes.get_mut(&node)?.params.get_mut(i)
    }

    pub fn schedule(&mut self, node: Id, i: usize, e: Event, now: f64) {
        if let Some(p) = self.param(node, i) {
            if matches!(e, Event::Line { .. } | Event::Exp { .. }) {
                p.begin(now);
            }
            p.add(e, now);
        }
    }

    /// Put the nodes in the order they are worked out in: each after what feeds it. Rings are
    /// opened at a delay; those that have none are silent.
    fn arrange(&mut self) {
        self.stale = false;
        let mut ids: Vec<Id> = self.nodes.keys().copied().collect();
        ids.sort_unstable();
        let at: HashMap<Id, usize> = ids.iter().enumerate().map(|(i, id)| (*id, i)).collect();
        // For each node those it waits for; the inputs of a delay last and marked.
        let waits = |n: &Node, audio: bool| -> Vec<usize> {
            let wires = n.wires.iter().flatten().filter(|_| audio).chain(n.params.iter().flat_map(|p| &p.wires));
            wires.filter_map(|w| at.get(&w.node).copied()).collect()
        };
        let all: Vec<Vec<usize>> = ids.iter().map(|id| {
            let mut w = waits(&self.nodes[id], true);
            if *id != LISTENER {
                w.push(at[&LISTENER]);
            }
            w
        }).collect();
        let (_, ring) = components(&all);
        let split: Vec<bool> = ids.iter().enumerate().map(|(i, id)| ring[i] && self.nodes[id].proc.delays()).collect();
        let less: Vec<Vec<usize>> = all.iter().enumerate().map(|(i, w)| if split[i] { waits(&self.nodes[&ids[i]], false) } else { w.clone() }).collect();
        let (order, ring) = components(&less);
        self.order.clear();
        for &i in &order {
            let n = self.nodes.get_mut(&ids[i]).unwrap();
            n.mute = ring[i];
            self.order.push(if split[i] { Step::Read(ids[i]) } else { Step::Run(ids[i]) });
        }
        self.order.extend((0..ids.len()).filter(|&i| split[i]).map(|i| Step::Feed(ids[i])));
    }

    /// Gather what comes into the inputs of a node that has been taken out of the table.
    fn gather(nodes: &HashMap<Id, Node>, n: &mut Node, me: Id, q: usize) {
        for (wires, into) in n.wires.iter().zip(&mut n.ins) {
            let from = wires.iter().filter(|w| w.node != me).filter_map(|w| nodes.get(&w.node)?.outs.get(w.out)).chain(wires.iter().filter(|w| w.node == me).filter_map(|w| n.outs.get(w.out)));
            let widest = from.clone().map(|b| b.ch.len()).max().unwrap_or(1);
            let count = match n.mode {
                Mode::Max => widest,
                Mode::Clamped => widest.min(n.count),
                Mode::Explicit => n.count,
            };
            into.clear(count.max(1), q);
            for b in from.filter(|b| b.live) {
                b.mix(into, n.speakers);
                into.live = true;
            }
        }
    }

    /// Work out the next block. What comes of it is in the destination.
    pub fn block(&mut self) -> &Bus {
        if self.stale {
            self.arrange();
        }
        let (q, rate, frame) = (self.cx.q, self.cx.rate, self.cx.frame);
        for s in 0..self.order.len() {
            let (id, read, feed) = match self.order[s] {
                Step::Run(id) => (id, true, true),
                Step::Read(id) => (id, true, false),
                Step::Feed(id) => (id, false, true),
            };
            // Out of the table, so that it can be worked on while the others are looked at.
            let Some(mut n) = self.nodes.remove(&id) else { continue };
            if n.mute {
                n.outs.iter_mut().for_each(|o| o.clear(1, q));
                self.nodes.insert(id, n);
                continue;
            }
            if read {
                let Node { params, outs, .. } = &mut n;
                for p in params.iter_mut() {
                    let mixed = p.mix(p.wires.iter().filter_map(|w| if w.node == id { outs.get(w.out) } else { self.nodes.get(&w.node)?.outs.get(w.out) }), q);
                    p.compute(frame, rate, q, mixed.as_deref());
                }
            }
            if feed {
                Graph::gather(&self.nodes, &mut n, id, q);
            }
            if read && feed {
                n.proc.run(&mut self.cx, &n.ins, &n.params, &mut n.outs);
            } else if read {
                n.proc.run(&mut self.cx, &[], &n.params, &mut n.outs);
            } else {
                n.proc.feed(&mut self.cx, &n.ins);
            }
            if id == LISTENER {
                for (to, p) in self.cx.listener.iter_mut().zip(&n.params) {
                    to.clear();
                    to.extend_from_slice(p.vals());
                }
            }
            self.nodes.insert(id, n);
        }
        self.cx.frame += q as u64;
        self.sweep += 1;
        if self.sweep >= 64 {
            self.sweep = 0;
            self.forget();
        }
        &self.nodes[&DESTINATION].outs[0]
    }

    /// Nodes that scripts cannot reach any more, and that nothing feeds, go once they are silent.
    fn forget(&mut self) {
        let mut due: VecDeque<Id> = self.nodes.iter().filter(|(_, n)| !n.held).map(|(id, _)| *id).collect();
        let mut gone = false;
        loop {
            let over = |n: &Node| !n.held && n.wires.iter().all(Vec::is_empty) && !n.proc.playing() && n.outs.iter().all(|o| !o.live);
            let dead: Vec<Id> = due.iter().copied().filter(|id| self.nodes.get(id).is_some_and(over)).collect();
            if dead.is_empty() {
                break;
            }
            gone = true;
            due.retain(|id| !dead.contains(id));
            dead.iter().for_each(|id| drop(self.nodes.remove(id)));
            for n in self.nodes.values_mut() {
                n.wires.iter_mut().chain(n.params.iter_mut().map(|p| &mut p.wires)).for_each(|w| w.retain(|w| !dead.contains(&w.node)));
            }
        }
        self.stale |= gone;
    }

    pub fn clear(&mut self) {
        self.nodes.clear();
        self.order.clear();
        self.stale = true;
    }
}

/// Strongly connected parts (Tarjan's way, without calling itself): an order in which each comes
/// after what it waits for, and which of them are in a ring.
fn components(waits: &[Vec<usize>]) -> (Vec<usize>, Vec<bool>) {
    const NEW: usize = usize::MAX;
    let n = waits.len();
    let (mut index, mut low, mut on) = (vec![NEW; n], vec![0; n], vec![false; n]);
    let (mut stack, mut order, mut ring) = (Vec::new(), Vec::with_capacity(n), vec![false; n]);
    let mut next = 0;
    for root in 0..n {
        if index[root] != NEW {
            continue;
        }
        let mut calls = vec![(root, 0)];
        while let Some(&mut (v, ref mut k)) = calls.last_mut() {
            if *k == 0 {
                (index[v], low[v], on[v]) = (next, next, true);
                next += 1;
                stack.push(v);
            }
            if let Some(&w) = waits[v].get(*k) {
                *k += 1;
                if index[w] == NEW {
                    calls.push((w, 0));
                } else if on[w] {
                    low[v] = low[v].min(index[w]);
                    ring[v] |= w == v;
                }
                continue;
            }
            // One with nothing to wait for would be begun again.
            calls.pop();
            if let Some(&(up, _)) = calls.last() {
                low[up] = low[up].min(low[v]);
            }
            if low[v] == index[v] {
                let from = stack.iter().rposition(|&w| w == v).unwrap();
                let many = stack.len() - from > 1;
                for w in stack.drain(from..) {
                    on[w] = false;
                    ring[w] |= many;
                    order.push(w);
                }
            }
        }
    }
    (order, ring)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rings_are_found_and_the_rest_is_put_in_order() {
        let (order, ring) = components(&[vec![1], vec![2], vec![], vec![4], vec![5], vec![3], vec![6], vec![0, 3]]);
        let at = |x| order.iter().position(|&o| o == x).unwrap();
        assert!(order.len() == 8 && at(2) < at(1) && at(1) < at(0) && at(0) < at(7) && at(3) < at(7));
        assert_eq!(ring, [false, false, false, true, true, true, true, false]);
    }

    #[test]
    fn channels_are_mixed_as_loudspeakers_or_one_by_one() {
        let mix = |from: &[f32], n: usize, speakers: bool| {
            let bus = Bus { ch: from.iter().map(|v| vec![*v]).collect(), live: true };
            let mut to = Bus::sized(n, 1);
            bus.mix(&mut to, speakers);
            to.ch.iter().map(|c| c[0]).collect::<Vec<_>>()
        };
        assert_eq!(mix(&[3.0], 2, true), [3.0, 3.0]);
        assert_eq!(mix(&[3.0], 6, true), [0.0, 0.0, 3.0, 0.0, 0.0, 0.0]);
        assert_eq!(mix(&[3.0], 2, false), [3.0, 0.0]);
        assert_eq!(mix(&[1.0, 3.0], 1, true), [2.0]);
        assert_eq!(mix(&[1.0, 2.0, 3.0, 4.0], 2, true), [2.0, 3.0]);
        assert_eq!(mix(&[1.0, 2.0, 3.0, 4.0], 1, true), [2.5]);
        assert_eq!(mix(&[1.0, 2.0, 3.0, 4.0], 6, true), [1.0, 2.0, 0.0, 0.0, 3.0, 4.0]);
        assert_eq!(mix(&[1.0, 2.0, 0.0, 9.0, 1.0, 1.0], 4, true), [1.0, 2.0, 1.0, 1.0]);
        assert_eq!(mix(&[1.0, 2.0, 3.0], 2, true), [1.0, 2.0]);
    }
}
