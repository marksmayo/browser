//! The thread behind a context: it does what the page asks of the graph between blocks, and works
//! the blocks out, as fast as they are heard or, for an offline context, as fast as it can.

use super::device::{Line, Wanted};
use super::graph::{Graph, Said};
use super::param::{Param, Told};
use std::any::Any;
use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

/// What the page hears of.
pub enum News {
    Graph(Said),
    /// What was asked for under this number is done: running, suspended or closed.
    Done(u32),
    /// An offline context stopped where it was asked to, at this frame.
    Paused(u64),
    /// Rendered: the channels, and their number of frames.
    Rendered(Vec<Vec<f32>>),
    /// There is no way to be heard.
    Failed(String),
    /// Of a worklet: as it put it, with buffers.
    World(String, Vec<Vec<u8>>),
}

/// What the page reads without asking.
#[derive(Default)]
pub struct Clock {
    pub frame: AtomicU64,
    /// Frames between what is worked out and what is heard.
    pub behind: AtomicU32,
    /// The page is gone: nothing is to go on.
    pub stop: Arc<AtomicBool>,
    /// Times that there was nothing to play, and the frames this cost.
    pub gaps: AtomicU32,
    pub lost: AtomicU64,
}

/// Something to be done on the thread of the sound.
pub type Order = Box<dyn FnOnce(&mut Engine) + Send>;

/// Where the processors of an AudioWorklet live.
pub trait Stage {
    /// Hear what was sent to it, at this frame.
    fn pump(&mut self, frame: u64);
    fn any(&mut self) -> &mut dyn Any;
}

pub struct Engine {
    pub graph: Graph,
    pub stage: Option<Box<dyn Stage>>,
    /// Blocks are to be worked out.
    pub running: bool,
    /// How many blocks of script processors an offline graph waits for.
    pub waits: usize,
    /// Frames at which an offline context stops.
    pub stops: BTreeSet<u64>,
    /// Frames an offline context has to make.
    length: u64,
    /// Where the piece at hand starts.
    from: u64,
    made: Vec<Vec<f32>>,
    line: Option<Line>,
    wanted: Option<Wanted>,
    /// Numbers to answer with once it is so.
    answers: Vec<u32>,
    closed: bool,
    clock: Arc<Clock>,
    tell: Rc<dyn Fn(News)>,
}

/// The page's end. Dropping it ends the thread.
pub struct Remote {
    tx: Sender<Order>,
    waiting: Option<Box<dyn FnOnce() + Send>>,
    pub clock: Arc<Clock>,
}

impl Drop for Remote {
    fn drop(&mut self) {
        self.clock.stop.store(true, Ordering::Relaxed);
        self.send(|_| {});
    }
}

impl Remote {
    /// `tell` is called on the thread of the sound. The thread starts with `go`.
    pub fn new(rate: f64, q: usize, channels: usize, wanted: Option<Wanted>, listener: Vec<Arc<Told>>, tell: impl Fn(News) + Send + 'static) -> Remote {
        let (tx, rx) = channel();
        let clock = Arc::new(Clock::default());
        let (inner, own) = (clock.clone(), tx.clone());
        let start = move || {
            let offline = wanted.is_none();
            let params = listener.into_iter().enumerate().map(|(i, t)| {
                let v = if i == 5 { -1.0 } else if i == 7 { 1.0 } else { 0.0 };
                Param::new(v, v, f32::MIN, f32::MAX, false, t)
            }).collect();
            let graph = Graph::new(rate, q, channels, offline, params);
            let e = Engine { graph, stage: None, running: false, waits: 0, stops: BTreeSet::new(), length: 0, from: 0, made: Vec::new(), line: None, wanted, answers: Vec::new(), closed: false, clock: inner, tell: Rc::new(tell) };
            // Only a device holds on to a way back in here, to wake it; the page going ends the thread.
            let weak = if offline { drop(own); None } else { Some(own) };
            e.run(rx, weak);
        };
        Remote { tx, waiting: Some(Box::new(start)), clock }
    }
    pub fn send(&self, f: impl FnOnce(&mut Engine) + Send + 'static) {
        let _ = self.tx.send(Box::new(f));
    }
    /// A way to send from another thread.
    pub fn sender(&self) -> Sender<Order> {
        self.tx.clone()
    }
    /// Start the thread, if it has not been.
    pub fn go(&mut self) -> bool {
        match self.waiting.take() {
            Some(f) => std::thread::Builder::new().name("sound".into()).stack_size(64 << 20).spawn(f).is_ok(),
            None => true,
        }
    }
}

impl Engine {
    pub fn tell(&self, n: News) {
        (self.tell)(n);
    }
    pub fn teller(&self) -> Rc<dyn Fn(News)> {
        self.tell.clone()
    }
    pub fn stop_flag(&self) -> Arc<AtomicBool> {
        self.clock.stop.clone()
    }

    pub fn resume(&mut self, answer: u32) {
        if self.closed {
            return;
        }
        self.running = true;
        self.answers.push(answer);
    }
    pub fn suspend(&mut self, answer: u32) {
        self.running = false;
        // Who asked for it to go on before this is answered first.
        for a in std::mem::take(&mut self.answers) {
            self.tell(News::Done(a));
        }
        // Nothing is kept open that plays nothing.
        self.line = None;
        self.tell(News::Done(answer));
    }
    pub fn close(&mut self, answer: u32) {
        self.suspend(answer);
        self.closed = true;
        self.graph.clear();
    }
    /// Another device, or none, from here on.
    pub fn reroute(&mut self, wanted: Wanted, answer: u32) {
        self.wanted = Some(wanted);
        self.line = None;
        if self.running { self.answers.push(answer) } else { self.tell(News::Done(answer)) }
    }
    /// Go on to render until there are so many frames.
    pub fn render(&mut self, length: u64) {
        self.length = length;
        self.running = true;
    }

    fn block(&mut self) {
        // Messages to processors are heard between blocks.
        if let Some(s) = &mut self.stage {
            s.pump(self.graph.cx.frame);
        }
        self.graph.block();
        self.say();
    }

    /// Pass on what the graph said.
    fn say(&mut self) {
        for s in std::mem::take(&mut self.graph.cx.said) {
            if matches!(s, Said::Script(..)) && self.graph.cx.offline {
                self.waits += 1;
            }
            self.tell(News::Graph(s));
        }
    }

    fn run(mut self, orders: Receiver<Order>, own: Option<Sender<Order>>) {
        let mut wait = None;
        loop {
            if self.clock.stop.load(Ordering::Relaxed) {
                return;
            }
            // Scripts wait to be heard even while nothing is played.
            let busy = self.running && self.waits == 0;
            let first = if busy && wait.is_none() {
                match orders.try_recv() {
                    Ok(o) => Some(o),
                    Err(TryRecvError::Empty) => None,
                    Err(TryRecvError::Disconnected) => return,
                }
            } else {
                // Nothing wakes this for what is said to a worklet.
                let most = match &self.stage {
                    Some(_) if self.running => Duration::from_millis(5),
                    Some(_) => Duration::from_millis(50),
                    None => Duration::from_secs(3600),
                };
                match orders.recv_timeout(wait.take().map_or(most, |w: Duration| w.min(most))) {
                    Ok(o) => Some(o),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            };
            for o in first.into_iter().chain(orders.try_iter()) {
                o(&mut self);
            }
            wait = None;
            self.say();
            if self.closed {
                return;
            }
            if !self.running {
                if let Some(s) = &mut self.stage {
                    s.pump(self.graph.cx.frame);
                }
                continue;
            }
            if self.waits > 0 {
                continue;
            }
            if self.graph.cx.offline {
                self.offline();
            } else {
                wait = self.online(own.as_ref());
            }
        }
    }

    fn offline(&mut self) {
        let frame = self.graph.cx.frame;
        if frame >= self.length {
            self.running = false;
            let mut made = std::mem::take(&mut self.made);
            made.iter_mut().for_each(|c| c.truncate((self.length - self.from) as usize));
            self.from = self.length;
            self.tell(News::Rendered(made));
            return;
        }
        if self.stops.remove(&frame) {
            self.running = false;
            self.tell(News::Paused(frame));
            return;
        }
        self.block();
        let room = (self.length - self.from) as usize + self.graph.cx.q;
        let b = &self.graph.node(super::graph::DESTINATION).unwrap().outs[0];
        if self.made.is_empty() {
            self.made = vec![Vec::with_capacity(room); b.ch.len()];
        }
        self.made.iter_mut().zip(&b.ch).for_each(|(m, c)| m.extend_from_slice(c));
        self.clock.frame.store(self.graph.cx.frame, Ordering::Release);
    }

    /// Work out as much as there is room for. Answers how long until there is more.
    fn online(&mut self, own: Option<&Sender<Order>>) -> Option<Duration> {
        let Some(wanted) = self.wanted.clone() else { return Some(Duration::from_millis(250)) };
        if self.line.is_none() {
            let wake = own.cloned();
            let opened = Line::open(&wanted, self.graph.cx.rate, self.graph.cx.q, move || {
                if let Some(w) = &wake {
                    let _ = w.send(Box::new(|_| {}));
                }
            });
            self.line = Some(match opened {
                Ok(l) => l,
                Err(e) => {
                    self.tell(News::Failed(e));
                    // Time goes by all the same.
                    Line::nowhere(self.graph.cx.rate, self.graph.cx.q)
                }
            });
        }
        for a in std::mem::take(&mut self.answers) {
            self.tell(News::Done(a));
        }
        let begun = Instant::now();
        loop {
            let line = self.line.as_ref().unwrap();
            if !line.room() {
                break;
            }
            self.block();
            let (line, graph) = (self.line.as_mut().unwrap(), &mut self.graph);
            line.push(&graph.node(super::graph::DESTINATION).unwrap().outs[0].ch);
            self.clock.frame.store(graph.cx.frame, Ordering::Release);
            self.clock.behind.store(line.behind() as u32, Ordering::Relaxed);
            let (gaps, lost) = line.gaps();
            self.clock.gaps.store(gaps, Ordering::Relaxed);
            self.clock.lost.store(lost, Ordering::Relaxed);
            // What the page asks is not to wait for a graph that is too much work.
            if begun.elapsed() > Duration::from_millis(20) {
                return Some(Duration::ZERO);
            }
        }
        Some(self.line.as_ref().unwrap().until())
    }
}
