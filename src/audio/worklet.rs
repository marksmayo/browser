//! Where the processors of an AudioWorklet run: on the thread of the sound, which has a JavaScript
//! engine of its own once a context has loaded a module for it. audio-world.js is the world they
//! see; this calls it for each block. Part of `js.rs`.

use super::*;
use crate::audio::engine::{Engine, News, Stage};
use crate::audio::graph::{Bus, Cx, Proc, Said};
use crate::audio::param::Param;
use crate::net::{Credentials, Mode};
use std::any::Any;

struct World {
    js: Js,
    dom: Dom,
    net: Net,
    fonts: crate::font::Fonts,
    base: Url,
}

thread_local! {
    static WORLD: RefCell<Option<World>> = const { RefCell::new(None) };
    /// What the page is told, the frame of the block at hand, the rate, and the length of a block.
    static HERE: RefCell<Option<Rc<dyn Fn(News)>>> = const { RefCell::new(None) };
    /// What audio-world.js handed over.
    static OWN: Cell<u32> = const { Cell::new(0) };
    /// The world's end of AudioWorklet.port, while there is no world.
    static PORT: Cell<Option<crate::workers::Message>> = const { Cell::new(None) };
    static NOW: Cell<[f64; 3]> = const { Cell::new([0.0; 3]) };
}

fn inside<R>(f: impl FnOnce(&mut Js) -> R) -> Option<R> {
    WORLD.with(|w| {
        let mut w = w.borrow_mut();
        let World { js, dom, net, fonts, base } = w.as_mut()?;
        Some(js.enter(dom, net, fonts, &base.clone(), (0.0, 0.0), f).0)
    })
}

struct Here;
impl Stage for Here {
    fn pump(&mut self, frame: u64) {
        let [_, rate, q] = NOW.get();
        NOW.set([frame as f64, rate, q]);
        inside(|js| js.pump());
    }
    fn any(&mut self) -> &mut dyn Any {
        self
    }
}
impl Drop for Here {
    fn drop(&mut self) {
        // (Not while the thread's own variables go: the two may need each other.)
        let _ = WORLD.try_with(|w| w.borrow_mut().take());
    }
}

/// What the world says to the page.
pub fn tell(m: crate::workers::Message) {
    if let Some(t) = HERE.with(|h| h.borrow().clone()) {
        t(News::World(m.0, m.1));
    }
}
pub fn here(i: usize) -> f64 {
    NOW.get().get(i).copied().unwrap_or(0.0)
}

/// Fetch a module. Not for the thread of the sound, which has no time for that.
pub fn fetch(url: &Url, asker: &Net, credentials: Credentials) -> Option<(Url, String)> {
    let mut net = Net { dest: "audioworklet", ..asker.like() };
    let r = net.for_script(url, "GET", &[], None, Mode::Cors, credentials).ok().filter(|r| (200..300).contains(&r.status) || r.status == 0)?;
    let kind = r.content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    if !(kind.ends_with("javascript") || kind.ends_with("ecmascript")) {
        return None;
    }
    Some((r.url.clone(), decode_text(&r.bytes, &r.content_type)))
}

/// Run a module in the world of this context, which is made for the first one.
pub fn load(e: &mut Engine, answer: f64, got: Option<(Url, String)>, (page, standing): (Option<Url>, crate::sandbox::Standing), port: Option<crate::workers::Message>) {
    let port = port.or_else(|| PORT.take());
    let Some((url, code)) = got else {
        PORT.set(port);
        return e.tell(News::World(serde_json::json!(["failed", answer, ""]).to_string(), Vec::new()));
    };
    NOW.set([e.graph.cx.frame as f64, e.graph.cx.rate, e.graph.cx.q as f64]);
    if e.stage.is_none() {
        HERE.with(|h| *h.borrow_mut() = Some(e.teller()));
        let (tx, rx) = std::sync::mpsc::channel();
        crate::loads::become_service(tx, rx);
        let mut js = Js::next();
        js.stop_when(e.stop_flag());
        let net = Net { page: page.clone(), top: standing.top.clone(), opaque: standing.opaque, dest: "script", ..Net::default() };
        crate::sandbox::stand(standing);
        let base = page.unwrap_or_else(|| url.clone());
        WORLD.with(|w| *w.borrow_mut() = Some(World { js, dom: Dom::new(), net, fonts: crate::font::Fonts::new(), base }));
        inside(|js| {
            js.boot();
            let own = js.function("__beWorklet").map_or(Ok(UNDEFINED), |f| js.ctx.call(f, UNDEFINED, &[]));
            match own {
                Ok(own) => OWN.set(js.ctx.keep(own)),
                Err(e) => js.uncaught("the worklet", e),
            }
            js.call("__goLive", &[]);
        });
        e.stage = Some(Box::new(Here));
    }
    inside(|js| {
        if let Some(m) = port {
            let bufs: Vec<Value> = m.1.into_iter().map(|b| buffer(b, &mut js.ctx)).collect();
            let (bufs, text) = (array(bufs, &mut js.ctx), js.s(&m.0));
            js.globally("port", &[text, bufs]);
        }
        let (code, at) = (js.s(&code), js.s(url.as_str()));
        js.globally("load", &[Value::from(answer), code, at]);
        js.jobs();
    });
}

impl Js {
    /// Something audio-world.js left for this file.
    fn own(&mut self, name: &str) -> Option<Value> {
        let own = self.ctx.kept(OWN.get()).to_obj()?;
        self.ctx.get_name(own, name).ok().filter(|f| f.is_callable())
    }
    fn globally(&mut self, name: &str, args: &[Value]) -> Value {
        let Some(f) = self.own(name) else { return UNDEFINED };
        self.ctx.call(f, UNDEFINED, args).unwrap_or_else(|e| {
            self.uncaught(name, e);
            UNDEFINED
        })
    }
}

/// One processor, as a node of the graph.
pub struct Processor {
    id: u32,
    /// How many channels each output is to have, if that was said.
    counts: Vec<usize>,
    shape: Vec<usize>,
    /// The memory scripts see: of the inputs, the outputs and the parameters.
    lists: Vec<u32>,
    process: Option<u32>,
    going: bool,
    broken: bool,
}

impl Processor {
    pub fn new(id: u32, name: &str, params: Vec<String>, counts: Vec<usize>, m: crate::workers::Message, cx: &mut Cx) -> Processor {
        NOW.set([cx.frame as f64, cx.rate, cx.q as f64]);
        let made = inside(|js| {
            let list = params.iter().map(|p| js.s(p)).collect::<Vec<_>>();
            let list = array(list, &mut js.ctx);
            let bufs: Vec<Value> = m.1.into_iter().map(|b| buffer(b, &mut js.ctx)).collect();
            let (bufs, name, text) = (array(bufs, &mut js.ctx), js.s(name), js.s(&m.0));
            let out = js.globally("processor", &[Value::from(id), name, list, text, bufs]);
            let why = if out.is_nullish() { None } else { js.ctx.to_text(out).ok() };
            js.jobs();
            let process = js.own("process").map(|f| js.ctx.keep(f));
            (why, process)
        });
        let (why, process) = made.unwrap_or((Some("there is no world for it".into()), None));
        let broken = why.is_some();
        if let Some(w) = why {
            cx.said.push(Said::Broke(id, w));
        }
        Processor { id, counts, shape: Vec::new(), lists: Vec::new(), process, going: true, broken }
    }
}

impl Drop for Processor {
    fn drop(&mut self) {
        let (id, lists) = (self.id, std::mem::take(&mut self.lists));
        // The world may be gone already, or be what lets go of this.
        let _ = WORLD.try_with(|w| {
            if let Some(w) = w.try_borrow_mut().ok().as_mut().and_then(|w| w.as_mut()) {
                lists.into_iter().chain(self.process).for_each(|l| w.js.ctx.release(l));
                w.js.globally("gone", &[Value::from(id)]);
            }
        });
    }
}

impl Proc for Processor {
    fn run(&mut self, cx: &mut Cx, ins: &[Bus], params: &[Param], outs: &mut [Bus]) {
        let q = cx.q;
        let heard = ins.iter().any(|b| b.live);
        if self.broken || !(self.going || heard) {
            return outs.iter_mut().for_each(|o| o.clear(1, q));
        }
        NOW.set([cx.frame as f64, cx.rate, q as f64]);
        // One output goes along with one input, if nothing else was said.
        let like = if (ins.len(), outs.len()) == (1, 1) { ins[0].ch.len() } else { 1 };
        let counts: Vec<usize> = (0..outs.len()).map(|i| self.counts.get(i).copied().unwrap_or(like)).collect();
        let came = ins.iter().map(|b| if b.live { b.ch.len() } else { 0 });
        let shape: Vec<usize> = came.chain(counts.iter().copied()).chain(params.iter().map(|p| p.vals().len())).collect();
        let (id, process) = (self.id, self.process);
        let out = inside(|js| {
            let whole = self.lists.iter().all(|l| js.ctx.kept(*l).to_obj().and_then(|o| o.buffer()).is_some_and(|b| !b.detached));
            if shape != self.shape || !whole {
                self.lists.drain(..).for_each(|l| js.ctx.release(l));
                let (a, rest) = shape.split_at(ins.len());
                let (b, c) = rest.split_at(outs.len());
                let parts = [a, b, c].map(|l| array(l.iter().map(|n| Value::from(*n as f64)).collect::<Vec<_>>(), &mut js.ctx));
                let made = js.globally("lists", &[Value::from(id), parts[0], parts[1], parts[2], Value::from(q as f64)]);
                let held = js.ctx.keep(made);
                let n = shape[..ins.len() + outs.len()].iter().sum::<usize>() + params.len();
                for i in 0..n {
                    let made = js.ctx.kept(held);
                    let one = made.to_obj().map_or(UNDEFINED, |o| js.ctx.get(o, Key::index(i as u32)).unwrap_or(UNDEFINED));
                    self.lists.push(js.ctx.keep(one));
                }
                js.ctx.release(held);
                self.shape = shape;
            }
            let bytes = |js: &Js, l: u32| js.ctx.kept(l).to_obj().and_then(|o| o.buffer()).map(|b| &mut b.bytes[..]);
            let mut lists = self.lists.iter().copied();
            let put = |to: Option<&mut [u8]>, from: &[f32]| if let Some(to) = to {
                to.as_chunks_mut::<4>().0.iter_mut().zip(from).for_each(|(t, f)| *t = f.to_le_bytes());
            };
            for c in ins.iter().filter(|b| b.live).flat_map(|b| &b.ch) {
                put(lists.next().and_then(|l| bytes(js, l)), c);
            }
            let made: Vec<u32> = lists.by_ref().take(counts.iter().sum()).collect();
            for l in &made {
                if let Some(b) = bytes(js, *l) {
                    b.fill(0);
                }
            }
            for p in params {
                put(lists.next().and_then(|l| bytes(js, l)), p.vals());
            }
            let f = process.map_or(UNDEFINED, |p| js.ctx.kept(p));
            let out = js.ctx.call(f, UNDEFINED, &[Value::from(id)]).unwrap_or(UNDEFINED);
            let why = if out.is_num() { self.going = out.as_num() != 0.0; None } else { Some(js.ctx.to_text(out).unwrap_or_default()) };
            let mut made = made.into_iter();
            for (o, n) in outs.iter_mut().zip(&counts) {
                o.open(*n, q);
                for c in &mut o.ch {
                    if let Some(b) = made.next().and_then(|l| bytes(js, l)).filter(|_| why.is_none()) {
                        c.iter_mut().zip(b.as_chunks::<4>().0).for_each(|(c, b)| *c = f32::from_le_bytes(*b));
                    } else {
                        c.fill(0.0);
                    }
                }
            }
            js.jobs();
            why
        });
        if let Some(why) = out.unwrap_or_else(|| Some(String::new())) {
            self.broken = true;
            cx.said.push(Said::Broke(id, why));
            outs.iter_mut().for_each(|o| o.clear(1, q));
        }
    }
    fn playing(&self) -> bool {
        self.going && !self.broken
    }
}
