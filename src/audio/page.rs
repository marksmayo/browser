//! What audio.js asks for. Part of `js.rs`: `__audio(what, ..)` does everything, and the files of
//! the platform that only pages with sound need are read by a native of their own.

use super::*;
use crate::audio::analysis::Analysis;
use crate::audio::device::{self, Open, Wanted};
use crate::audio::dynamics::Compressor;
use crate::audio::engine::{Engine, News, Remote};
use crate::audio::media::{self, Deck, Playing, Turn};
use crate::audio::graph::{Act, Bus, Cx, Graph, Make, Mode, Said, Sound};
use crate::audio::nodes::{self, *};
use crate::audio::param::{Event, Param, Told};
use crate::audio::room::{Convolver, Room};
use crate::audio::sources::{Constant, Feed, Hub, Oscillator, Player, Sink, Stream};
use crate::audio::space::{Panner, Stereo};
use crate::audio::wave::Wave;
use crate::audio::{decode, mic, owe, play};
use crate::loads::Sent;
use crate::net::Credentials;
use crate::workers::Message;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

/// A context as the page knows it.
struct Context {
    remote: Remote,
    rate: f64,
    offline: bool,
    playing: bool,
    /// It has a worklet, which may say something at any time.
    world: bool,
    /// How much it was asked for and has not answered, which counts as work.
    due: u32,
    /// How long after it is worked out sound is to be heard, in seconds.
    latency: f64,
    told: HashMap<(u32, usize), Arc<Told>>,
    analysers: HashMap<u32, Analysis>,
    reductions: HashMap<u32, Arc<AtomicU32>>,
    /// Feeds of the nodes that play what comes from elsewhere.
    feeds: HashMap<u32, Arc<Hub>>,
}

impl Drop for Context {
    fn drop(&mut self) {
        self.live(false);
        owe(-(self.due as isize));
        if self.world {
            play(-1);
        }
    }
}

/// Something heavy that scripts speak of by number.
enum Kept {
    Sound(Arc<Sound>),
    Wave(Arc<Wave>),
    Source(Arc<Hub>, #[allow(dead_code)] Option<Listening>),
}

/// A microphone that is on, of which there is a sign for as long as this is here.
struct Listening(#[allow(dead_code)] Open);
impl Drop for Listening {
    fn drop(&mut self) {
        mic::count(-1);
    }
}

/// Turn a microphone on for somebody the user said yes to, and tell them.
fn listen(answer: u32, id: &str) {
    let (tx, source) = (crate::loads::sender(), page(|p| {
        p.next += 1;
        p.next
    }));
    let back = tx.clone();
    let got = device::listen(id, move |_| drop(back.send(Sent::Audio(0, said("lost", source.into(), vec![])))));
    let m = match got {
        Ok((hub, open)) => {
            mic::count(1);
            page(|p| p.kept.insert(source, Kept::Source(hub, Some(Listening(open)))));
            serde_json::json!([answer, source])
        }
        Err(why) => serde_json::json!([answer, 0, "NotReadableError", why]),
    };
    drop(tx.send(Sent::Audio(0, said("heard", m, vec![]))));
}
fn refuse(answer: u32) {
    let m = serde_json::json!([answer, 0, "NotAllowedError", "the microphone was not allowed"]);
    drop(crate::loads::sender().send(Sent::Audio(0, said("heard", m, vec![]))));
}

/// The user said whether the page may listen.
pub fn answered(yes: bool) {
    for (n, id) in mic::answered(yes) {
        if yes { listen(n, &id) } else { refuse(n) }
    }
}

fn own_origin() -> String {
    host(|h| crate::sandbox::place(&h.base, origin_text(&h.base))).unwrap_or_else(|| "null".into())
}

/// The file of a media element. It is heard through a context that all of them share, or through
/// the one that took it for a node of its own.
struct Media {
    playing: Option<Arc<Playing>>,
    /// Where the file comes from, opened, until it is read.
    reader: Option<Receiver<(decode::Reader, bool)>>,
    /// It is from elsewhere, and no script is to hear what is in it.
    foreign: bool,
    out: Option<(u32, u32)>,
    going: bool,
}

impl Media {
    fn live(&mut self, on: bool) {
        if self.going != on {
            self.going = on;
            play(if on { 1 } else { -1 });
        }
    }
}
impl Drop for Media {
    fn drop(&mut self) {
        self.live(false);
        if let Some(p) = &self.playing {
            p.quit();
        }
    }
}

/// Plays it without anybody hearing.
struct Hush(Deck);
impl crate::audio::graph::Proc for Hush {
    fn run(&mut self, cx: &mut Cx, ins: &[Bus], params: &[Param], outs: &mut [Bus]) {
        self.0.run(cx, ins, params, outs);
        outs.iter_mut().for_each(|o| o.clear(1, cx.q));
    }
    fn playing(&self) -> bool {
        true
    }
}

/// Get the file of a media element, and find out what is in it. Not for the page's thread.
fn open_media(url: &Url, asker: Net, cors: Option<Credentials>, blob: Option<Vec<u8>>) -> Result<(decode::Reader, bool), &'static str> {
    let (bytes, foreign) = match blob {
        Some(b) => (b, false),
        None => {
            let mut net = Net { dest: "audio", ..asker.like() };
            let own = |u: &Url| asker.page.is_none() || asker.owns(u) || matches!(u.scheme(), "data" | "file");
            let r = match cors {
                Some(c) => net.for_script(url, "GET", &[], None, crate::net::Mode::Cors, c),
                None => net.request(url, "GET", &[], None),
            };
            let r = r.ok().filter(|r| (200..300).contains(&r.status) || r.status == 0).ok_or("network")?;
            let foreign = cors.is_none() && !(own(url) && own(&r.url));
            (r.bytes.to_vec(), foreign)
        }
    };
    decode::Reader::new(bytes).map(|r| (r, foreign)).map_err(|_| "format")
}

#[derive(Default)]
struct Page {
    media: HashMap<u32, Media>,
    /// The context that media elements are heard through.
    shared: u32,
    contexts: HashMap<u32, Context>,
    kept: HashMap<u32, Kept>,
    next: u32,
}

thread_local! {
    static PAGE: RefCell<Page> = RefCell::default();
}

/// A new page: the sound of the old one ends.
pub fn forget() {
    crate::audio::forget();
    // (What they stood for may come back here as it goes.)
    let was = PAGE.with(|p| std::mem::take(&mut *p.borrow_mut()));
    drop(was);
}

fn page<R>(f: impl FnOnce(&mut Page) -> R) -> R {
    PAGE.with(|p| f(&mut p.borrow_mut()))
}

impl Page {
    fn keep(&mut self, k: Kept) -> u32 {
        self.next += 1;
        self.kept.insert(self.next, k);
        self.next
    }
    /// The context that media elements are heard through.
    fn ear(&mut self) -> u32 {
        if !self.contexts.contains_key(&self.shared) {
            let (id, c) = open(false, 2, device::rate(), 128, Some(Wanted { sink: Some(String::new()), channels: 2, latency: 0.05 }));
            self.contexts.insert(id, c);
            self.shared = id;
        }
        self.shared
    }
    /// Have the node of a media element play its file.
    fn wire(&self, m: &Media) {
        let (Some(p), Some((c, node))) = (m.playing.clone(), m.out) else { return };
        let Some(c) = self.contexts.get(&c) else { return };
        if m.out.is_some_and(|(c, _)| c == self.shared) {
            let make = Make { inputs: 0, outputs: 1, count: 2, mode: Mode::Max, speakers: true, params: vec![] };
            c.graph(move |g| {
                g.add(node, Box::new(Deck::new(p)), make);
                g.connect(node, 0, crate::audio::graph::DESTINATION, 0, false);
            });
        } else if !m.foreign {
            c.graph(move |g| g.change(node, Box::new(Deck::new(p))));
        } else {
            // It plays, and nobody is told what.
            c.graph(move |g| g.change(node, Box::new(Hush(Deck::new(p)))));
        }
    }
    /// Keep a device open only while a media element plays.
    fn rest(&mut self) {
        let on = self.media.values().any(|m| m.going && m.out.is_some_and(|(c, _)| c == self.shared));
        if let Some(c) = self.contexts.get_mut(&self.shared).filter(|c| c.playing != on) {
            c.live(on);
            c.remote.go();
            c.send(move |e| if on { e.resume(0) } else { e.suspend(0) });
        }
    }
    fn sound(&self, n: u32) -> Option<Arc<Sound>> {
        match self.kept.get(&n) {
            Some(Kept::Sound(s)) => Some(s.clone()),
            _ => None,
        }
    }
}

/// Make a context. Its thread and its device start when they are first needed.
fn open(offline: bool, channels: usize, rate: f64, q: usize, wanted: Option<Wanted>) -> (u32, Context) {
    let latency = wanted.as_ref().map_or(0.0, |w| w.latency);
    let (id, tx) = crate::loads::number();
    let listener: Vec<Arc<Told>> = (0..9).map(|_| Arc::default()).collect();
    let told = listener.iter().enumerate().map(|(i, t)| {
        t.value.store([0.0f32, 0.0, 0.0, 0.0, 0.0, -1.0, 0.0, 1.0, 0.0][i].to_bits(), Ordering::Relaxed);
        ((2, i), t.clone())
    }).collect();
    let remote = Remote::new(rate, q, channels, wanted, listener, news(id, tx));
    let c = Context { remote, rate, offline, playing: false, world: false, due: 0, latency, told, analysers: HashMap::default(), reductions: HashMap::default(), feeds: HashMap::default() };
    (id, c)
}

fn floats(b: &[u8]) -> Vec<f32> {
    b.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect()
}
fn bytes(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|f| f.to_le_bytes()).collect()
}
fn f32s(a: Args, i: usize) -> Vec<f32> {
    a.get(i).to_obj().and_then(|o| o.buffer()).map(|b| floats(&b.bytes)).unwrap_or_default()
}
fn f64s(a: Args, i: usize) -> Vec<f64> {
    a.get(i).to_obj().and_then(|o| o.buffer()).map(|b| b.bytes.as_chunks::<8>().0.iter().map(|c| f64::from_le_bytes(*c)).collect()).unwrap_or_default()
}
fn channels(a: Args, from: usize) -> Vec<Vec<f32>> {
    (from..a.n).map(|i| f32s(a, i)).collect()
}

fn said(kind: &str, what: serde_json::Value, ch: Vec<Vec<f32>>) -> Message {
    (serde_json::json!([kind, what]).to_string(), ch.iter().map(|c| bytes(c)).collect())
}

/// What the page hears of it, as it is sent there.
fn news(id: u32, tx: Sender<Sent>) -> impl Fn(News) + Send + 'static {
    move |n| {
        let m = match n {
            News::Graph(Said::Ended(n)) => said("ended", n.into(), vec![]),
            News::Graph(Said::Script(n, when, ch)) => said("script", serde_json::json!([n, when]), ch),
            News::Graph(Said::Broke(n, why)) => said("broke", serde_json::json!([n, why]), vec![]),
            News::Done(n) => said("done", n.into(), vec![]),
            News::Paused(at) => said("paused", at.into(), vec![]),
            News::Rendered(ch) => said("rendered", 0.into(), ch),
            News::Failed(why) => said("failed", why.into(), vec![]),
            News::World(text, b) => (serde_json::json!(["world", text]).to_string(), b),
        };
        drop(tx.send(Sent::Audio(id, m)));
    }
}

/// Something has come for a context, which counts as work done if it was waited for.
pub fn came(id: u32, m: &Message) {
    let is = |all: &[&str]| all.iter().any(|k| m.0.starts_with(k));
    if is(&["[\"rendered\"", "[\"paused\"", "[\"done\""]) && m.0 != "[\"done\",0]" {
        // (Unless it was closed in the meantime.)
        if page(|p| p.contexts.get_mut(&id).is_some_and(|c| c.due > 0 && { c.due -= 1; true })) {
            owe(-1);
        }
    } else if is(&["[\"decoded\"", "[\"heard\"", "[\"opened\""]) {
        owe(-1);
    }
}

fn mode(n: f64) -> Mode {
    match n as u8 { 0 => Mode::Max, 1 => Mode::Clamped, _ => Mode::Explicit }
}

impl Context {
    fn send(&self, f: impl FnOnce(&mut Engine) + Send + 'static) {
        self.remote.send(f);
    }
    fn graph(&self, f: impl FnOnce(&mut Graph) + Send + 'static) {
        self.remote.send(move |e| f(&mut e.graph));
    }
    fn live(&mut self, on: bool) {
        if self.playing != on {
            self.playing = on;
            play(if on { 1 } else { -1 });
        }
    }

    /// Something was asked for that will be answered.
    fn owes(&mut self) {
        self.due += 1;
        owe(1);
    }

    fn add(&mut self, a: Args, ctx: &mut Vm) -> Res<()> {
        let (id, kind) = (number(a, 2, ctx)? as u32, str_arg(a, 3, ctx)?);
        let (shape, flat) = (f64s(a, 4), f64s(a, 5));
        let more = |i: usize| shape.get(5 + i).copied().unwrap_or(0.0);
        let mut params = Vec::new();
        for (i, p) in flat.chunks_exact(5).enumerate() {
            let told = Arc::new(Told::default());
            told.value.store((p[0] as f32).to_bits(), Ordering::Relaxed);
            self.told.insert((id, i), told.clone());
            params.push(Param::new(p[0] as f32, p[1] as f32, p[2] as f32, p[3] as f32, p[4] != 0.0, told));
        }
        let make = Make { inputs: shape[0] as usize, outputs: shape[1] as usize, count: shape[2] as usize, mode: mode(shape[3]), speakers: shape[4] != 0.0, params };
        let rate = self.rate;
        macro_rules! put {
            ($proc:expr) => {{
                let p = $proc;
                self.graph(move |g| g.add(id, Box::new(p), make))
            }};
        }
        match kind.as_str() {
            "gain" => put!(Gain),
            "delay" => {
                let most = more(0);
                self.graph(move |g| {
                    let d = Delay::new(most, &g.cx);
                    g.add(id, Box::new(d), make)
                })
            }
            "biquad" => put!(Biquad::new(more(0) as u8)),
            "iir" => put!(Iir::new(f64s(a, 6), f64s(a, 7))),
            "shaper" => put!(Shaper::new()),
            "convolver" => put!(Convolver::default()),
            "compressor" => {
                let told = Arc::new(AtomicU32::new(0));
                self.reductions.insert(id, told.clone());
                put!(Compressor::new(told))
            }
            "stereo" => put!(Stereo),
            "panner" => put!(Panner::new()),
            "splitter" => put!(Splitter),
            "merger" => put!(Merger),
            "analyser" => {
                let an = Analysis::new();
                let heard = an.heard.clone();
                self.analysers.insert(id, an);
                put!(Analyser(heard))
            }
            "player" => put!(Player::new(id)),
            "constant" => put!(Constant::new(id)),
            "oscillator" => put!(Oscillator::new(id, Wave::usual(0, rate))),
            "script" => put!(Script::new(id, more(0) as usize, more(1) as usize)),
            "stream" => put!(Stream::new(Feed::new(rate, 0.0), 0)),
            "sink" => {
                let hub = Arc::new(Hub::new(rate));
                self.feeds.insert(id, hub.clone());
                put!(Sink(hub))
            }
            _ => put!(Quiet),
        }
        Ok(())
    }

    fn act(&mut self, a: Args, p: &Page, ctx: &mut Vm) -> Res<()> {
        let (id, what) = (number(a, 2, ctx)? as u32, str_arg(a, 3, ctx)?);
        let n = |i: usize, ctx: &mut Vm| or_zero(a, 4 + i, ctx);
        let act = match what.as_str() {
            "start" => {
                let length = n(2, ctx)?;
                Act::Start { at: n(0, ctx)?, offset: n(1, ctx)?, length: (length >= 0.0).then_some(length) }
            }
            "stop" => Act::Stop { at: n(0, ctx)? },
            "sound" => Act::Sound(p.sound(n(0, ctx)? as u32)),
            "loop" => Act::Loop { on: ctx.truthy(a.get(4)), from: n(1, ctx)?, to: n(2, ctx)? },
            "wave" => match p.kept.get(&(n(0, ctx)? as u32)) {
                Some(Kept::Wave(w)) => Act::Wave(w.clone()),
                _ => return Ok(()),
            },
            "tone" => Act::Wave(Wave::usual(n(0, ctx)? as u8, self.rate)),
            "kind" => Act::Kind(n(0, ctx)? as u8),
            "curve" => Act::Curve((!a.get(4).is_nullish()).then(|| f32s(a, 4).into())),
            "over" => Act::Oversample(n(0, ctx)? as u8),
            "place" => Act::Place { model: n(0, ctx)? as u8, near: n(1, ctx)?, far: n(2, ctx)?, fall: n(3, ctx)?, inner: n(4, ctx)?, outer: n(5, ctx)?, gain: n(6, ctx)? },
            "made" => {
                let made = channels(a, 4);
                let offline = self.offline;
                self.send(move |e| {
                    e.graph.act(id, Act::Made(made));
                    if offline {
                        e.waits = e.waits.saturating_sub(1);
                    }
                });
                return Ok(());
            }
            "room" => {
                let (sound, even) = (p.sound(n(0, ctx)? as u32), ctx.truthy(a.get(5)));
                self.graph(move |g| {
                    let q = g.cx.q;
                    g.act(id, Act::Room(sound.map(|s| Arc::new(Room::new(&s, even, q)))))
                });
                return Ok(());
            }
            "mute" => Act::Mute(ctx.truthy(a.get(4))),
            _ => return Ok(()),
        };
        self.graph(move |g| g.act(id, act));
        Ok(())
    }

    fn plan(&mut self, a: Args, ctx: &mut Vm) -> Res<()> {
        let (node, i, kind) = (number(a, 2, ctx)? as u32, number(a, 3, ctx)? as usize, str_arg(a, 4, ctx)?);
        let (t, d, now) = (number(a, 6, ctx)?, number(a, 7, ctx)?, number(a, 8, ctx)?);
        let v = if kind == "curve" { 0.0 } else { number(a, 5, ctx)? };
        let e = match kind.as_str() {
            "set" => Event::Set { v, t },
            "line" => Event::Line { v, t },
            "exp" => Event::Exp { v, t },
            "target" => Event::Target { v, t, tau: d },
            _ => Event::Curve { of: f32s(a, 5).into(), t, d, cut: None },
        };
        self.graph(move |g| g.schedule(node, i, e, now));
        Ok(())
    }
}

/// A frequency as a filter or a wave answers to it.
fn response(kind: f64, rate: f64, hz: &[f32], x: &[f64], y: &[f64]) -> (Vec<f32>, Vec<f32>) {
    let (b, a) = if kind < 0.0 { (x.to_vec(), y.to_vec()) } else {
        let freq = x[0] * (x[1] / 1200.0).exp2() / (rate / 2.0);
        let [b0, b1, b2, a1, a2] = nodes::biquad(kind as u8, freq, x[2], x[3]);
        (vec![b0, b1, b2], vec![1.0, a1, a2])
    };
    hz.iter().map(|f| nodes::response(&b, &a, *f as f64 / (rate / 2.0))).unzip()
}

fn call(ctx: &mut Vm, a: Args) -> Res {
    let op = str_arg(a, 0, ctx)?;
    let n = |i: usize, ctx: &mut Vm| or_zero(a, i, ctx);
    let id = if matches!(op.as_str(), "keep" | "wave" | "response" | "sinks" | "allowed" | "drop" | "tell" | "here" | "owe" | "devices" | "listen" | "leave" | "media" | "mediaOpen" | "mediaSet" | "mediaWhere" | "mediaTap" | "mediaEnd") { 0 } else { n(1, ctx)? as u32 };
    // What is asked of a context that is gone is done by nobody.
    macro_rules! with {
        (|$c:ident, $p:ident| $do:expr) => {
            page(|all| match all.contexts.remove(&id) {
                #[allow(unused_mut)]
                Some(mut $c) => {
                    let $p = &mut *all;
                    let out = $do;
                    $p.contexts.insert(id, $c);
                    Some(out)
                }
                None => None,
            })
        };
    }
    Ok(match op.as_str() {
        // (offline, channels, frames, rate, frames in a block, latency, sink) -> [number, rate, most channels]
        "open" => {
            let (offline, channels, asked, q) = (ctx.truthy(a.get(1)), n(2, ctx)? as usize, n(4, ctx)?, n(5, ctx)? as usize);
            let rate = if asked > 0.0 { asked } else { device::rate() };
            let wanted = if offline { None } else {
                let sink = if a.get(7).is_nullish() { None } else { Some(mic::meant(&str_arg(a, 7, ctx)?, &own_origin(), false).unwrap_or_default()) };
                Some(Wanted { sink, channels, latency: n(6, ctx)? })
            };
            let (id, c) = open(offline, channels, rate, q, wanted);
            page(|p| p.contexts.insert(id, c));
            array([Value::from(id), Value::from(rate), Value::from(2)], ctx)
        }
        // For an element, its document has to be allowed it too.
        "allowed" => Value::from(crate::audio::allowed() && (crate::apart::lately() || (crate::js::permits(ctx, "autoplay") && crate::policy::allows(a.get(1).as_num() as usize, "autoplay")))),
        "frame" => Value::from(page(|p| p.contexts.get(&id).map_or(0, |c| c.remote.clock.frame.load(Ordering::Acquire))) as f64),
        "behind" => {
            let [b, g, l] = page(|p| p.contexts.get(&id).map_or([0.0; 3], |c| {
                let k = &c.remote.clock;
                [k.behind.load(Ordering::Relaxed) as f64, k.gaps.load(Ordering::Relaxed) as f64, k.lost.load(Ordering::Relaxed) as f64]
            }));
            array([b, g, l].map(Value::from), ctx)
        }
        "resume" => {
            let answer = n(2, ctx)? as u32;
            with!(|c, _p| {
                c.live(true);
                c.remote.go();
                c.owes();
                c.send(move |e| e.resume(answer));
            });
            UNDEFINED
        }
        "suspend" | "close" => {
            let (answer, close) = (n(2, ctx)? as u32, op == "close");
            with!(|c, _p| {
                c.live(false);
                c.remote.go();
                c.owes();
                c.send(move |e| if close { e.close(answer) } else { e.suspend(answer) });
            });
            UNDEFINED
        }
        "sink" => {
            let answer = n(2, ctx)? as u32;
            let sink = if a.get(3).is_nullish() { None } else { Some(mic::meant(&str_arg(a, 3, ctx)?, &own_origin(), false).unwrap_or_default()) };
            with!(|c, _p| {
                let wanted = Wanted { sink, channels: 2, latency: c.latency };
                c.remote.go();
                c.owes();
                c.send(move |e| e.reroute(wanted, answer));
            });
            UNDEFINED
        }
        "render" => {
            let length = n(2, ctx)? as u64;
            with!(|c, _p| if c.remote.go() {
                c.send(move |e| e.render(length));
                c.owes();
            });
            UNDEFINED
        }
        "stopAt" => {
            let at = n(2, ctx)? as u64;
            with!(|c, _p| c.send(move |e| { e.stops.insert(at); }));
            UNDEFINED
        }
        "add" => {
            with!(|c, _p| c.add(a, ctx)).transpose()?;
            UNDEFINED
        }
        "act" => {
            with!(|c, p| c.act(a, p, ctx)).transpose()?;
            UNDEFINED
        }
        "shape" => {
            let (node, count, m, speakers) = (n(2, ctx)? as u32, n(3, ctx)? as usize, mode(n(4, ctx)?), n(5, ctx)? != 0.0);
            with!(|c, _p| c.graph(move |g| g.shape(node, count, m, speakers)));
            UNDEFINED
        }
        "connect" | "disconnect" => {
            let (from, out, to, at) = (n(2, ctx)? as u32, n(3, ctx)? as usize, n(4, ctx)? as u32, n(5, ctx)? as usize);
            let (param, join) = (ctx.truthy(a.get(6)), op == "connect");
            with!(|c, _p| c.graph(move |g| if join { g.connect(from, out, to, at, param) } else { g.disconnect(from, out, to, at, param) }));
            UNDEFINED
        }
        "plan" => {
            with!(|c, _p| c.plan(a, ctx)).transpose()?;
            UNDEFINED
        }
        "set" | "cancel" | "hold" | "rate" => {
            let (node, i) = (n(2, ctx)? as u32, n(3, ctx)? as usize);
            let (x, slow) = (if op == "rate" { 0.0 } else { n(4, ctx)? }, ctx.truthy(a.get(4)));
            let (t, count) = (n(5, ctx)?, n(6, ctx)? as u32);
            with!(|c, _p| c.graph(move |g| if let Some(p) = g.param(node, i) {
                match op.as_str() {
                    "set" => p.assign(x, t, count),
                    "cancel" => p.cancel(x),
                    "hold" => p.hold(x),
                    _ => p.slow = slow,
                }
            }));
            UNDEFINED
        }
        // (.., how often it was set, what it was set to last)
        "value" => {
            let (node, i, sets, own) = (n(2, ctx)? as u32, n(3, ctx)? as usize, n(4, ctx)? as u32, n(5, ctx)?);
            let told = page(|p| p.contexts.get(&id).and_then(|c| c.told.get(&(node, i)).cloned()));
            Value::from(told.filter(|t| t.seen.load(Ordering::Acquire) >= sets).map_or(own, |t| f32::from_bits(t.value.load(Ordering::Relaxed)) as f64))
        }
        "free" => {
            let node = n(2, ctx)? as u32;
            with!(|c, _p| {
                c.told.retain(|k, _| k.0 != node);
                c.analysers.remove(&node);
                c.reductions.remove(&node);
                c.feeds.remove(&node);
                c.graph(move |g| if let Some(n) = g.node(node) { n.held = false })
            });
            UNDEFINED
        }
        "end" => {
            drop(page(|p| p.contexts.remove(&id)));
            UNDEFINED
        }
        // (the number it had, rate, channels ..) -> number
        "keep" => {
            let (was, rate) = (n(1, ctx)? as u32, n(2, ctx)?);
            let same = page(|p| p.sound(was)).is_some_and(|s| s.ch.len() == a.n - 3 && s.ch.iter().enumerate().all(|(i, c)| {
                a.get(3 + i).to_obj().and_then(|o| o.buffer()).is_some_and(|b| b.bytes.len() == c.len() * 4 && b.bytes.as_chunks::<4>().0.iter().zip(c).all(|(x, y)| *x == y.to_le_bytes()))
            }));
            if same {
                return Ok(Value::from(was));
            }
            let sound = Arc::new(Sound { rate, ch: channels(a, 3) });
            let n = page(|p| {
                p.kept.remove(&was);
                p.keep(Kept::Sound(sound))
            });
            Value::from(n)
        }
        "drop" => {
            let n = n(1, ctx)? as u32;
            drop(page(|p| p.kept.remove(&n)));
            UNDEFINED
        }
        "wave" => {
            let w = Wave::new(n(1, ctx)?, &f32s(a, 2), &f32s(a, 3), ctx.truthy(a.get(4)));
            Value::from(page(|p| p.keep(Kept::Wave(Arc::new(w)))))
        }
        "response" => {
            let (m, p) = response(n(1, ctx)?, n(2, ctx)?, &f32s(a, 3), &f64s(a, 4), &f64s(a, 5));
            let (m, p) = (buffer(bytes(&m), ctx), buffer(bytes(&p), ctx));
            array([m, p], ctx)
        }
        "spectrum" | "heard" => {
            let (node, size, smooth) = (n(2, ctx)? as u32, (n(3, ctx)? as usize).min(nodes::LONGEST), n(4, ctx)?);
            let out = page(|p| {
                let c = p.contexts.get_mut(&id)?;
                let frame = c.remote.clock.frame.load(Ordering::Acquire);
                let an = c.analysers.get_mut(&node)?;
                Some(if op == "heard" { an.last(size) } else { an.spectrum(size, smooth, frame) })
            });
            buffer(bytes(&out.unwrap_or_default()), ctx)
        }
        "reduction" => {
            let node = n(2, ctx)? as u32;
            Value::from(page(|p| Some(f32::from_bits(p.contexts.get(&id)?.reductions.get(&node)?.load(Ordering::Relaxed)) as f64)).unwrap_or(0.0))
        }
        // (context, answer, rate, ArrayBuffer)
        "decode" => {
            let (answer, rate) = (n(2, ctx)? as u32, n(3, ctx)?);
            let file = a.get(4).to_obj().and_then(|o| o.buffer()).map(|b| b.bytes.to_vec()).unwrap_or_default();
            let tx = crate::loads::sender();
            owe(1);
            let read = move || {
                let got = decode::whole(file, rate);
                let m = said("decoded", serde_json::json!([answer, got.is_ok()]), got.map(|s| s.ch).unwrap_or_default());
                drop(tx.send(Sent::Audio(id, m)));
            };
            if std::thread::Builder::new().name("decoding".into()).spawn(read).is_err() {
                owe(-1);
            }
            UNDEFINED
        }
        // (context, answer, address, credentials, a port for the world: message ..)
        "world" => {
            let (answer, credentials) = (n(2, ctx)?, match str_arg(a, 4, ctx)?.as_str() { "omit" => Credentials::Omit, "include" => Credentials::Include, _ => Credentials::SameOrigin });
            let (url, from) = (str_arg(a, 3, ctx)?, host(|h| h.net().like()));
            let standing = crate::sandbox::standing();
            let port = if a.n > 5 { Some(message(a, 5, ctx)?) } else { None };
            owe(1);
            with!(|c, _p| {
                if crate::audio::allowed() && !c.world {
                    c.world = true;
                    play(1);
                }
                c.remote.go();
                let back = c.remote.sender();
                let fetch = move || {
                    let got = Url::parse(&url).ok().and_then(|u| audioworklet::fetch(&u, &from, credentials));
                    drop(back.send(Box::new(move |e: &mut Engine| audioworklet::load(e, answer, got, (from.page, standing), port))));
                };
                drop(std::thread::Builder::new().name("fetching".into()).spawn(fetch));
            });
            UNDEFINED
        }
        // (context, node, name, channels of outputs, names of parameters, message ..)
        "processor" => {
            let (node, name, counts) = (n(2, ctx)? as u32, str_arg(a, 3, ctx)?, f64s(a, 4).into_iter().map(|n| n as usize).collect());
            let params = serde_json::from_str(&str_arg(a, 5, ctx)?).unwrap_or_default();
            let m = message(a, 6, ctx)?;
            with!(|c, _p| c.graph(move |g| {
                let p = audioworklet::Processor::new(node, &name, params, counts, m, &mut g.cx);
                g.change(node, Box::new(p));
            }));
            UNDEFINED
        }
        "tell" => {
            audioworklet::tell(message(a, 1, ctx)?);
            UNDEFINED
        }
        "here" => Value::from(audioworklet::here(n(1, ctx)? as usize)),
        "owe" => {
            owe(n(1, ctx)? as isize);
            UNDEFINED
        }
        "sinks" => {
            let origin = own_origin();
            let ids: Vec<String> = device::devices(false).into_iter().map(|d| mic::alias(&d.id, &origin)).collect();
            texts(&ids, ctx)
        }
        // -> JSON: whether a microphone may be had, and the devices, with their names only if so
        "devices" => {
            let (origin, yes) = (own_origin(), mic::leave() == mic::Leave::Yes);
            let list = |inputs: bool| -> Vec<serde_json::Value> {
                let all = device::devices(inputs).into_iter();
                if yes { all.map(|d| serde_json::json!([mic::alias(&d.id, &origin), d.name])).collect() } else { all.take(1).map(|_| serde_json::json!(["", ""])).collect() }
            };
            s(&serde_json::json!([list(true), list(false)]).to_string(), ctx)
        }
        "leave" => s(match if crate::js::permits(ctx, "microphone") { mic::leave() } else { mic::Leave::No } { mic::Leave::Yes => "granted", mic::Leave::No => "denied", _ => "prompt" }, ctx),
        // (answer, device): what comes of it is told under number 0
        "listen" => {
            let (answer, device) = (n(1, ctx)? as u32, mic::meant(&str_arg(a, 2, ctx)?, &own_origin(), true));
            let device = device.unwrap_or_default();
            owe(1);
            match if crate::js::permits(ctx, "microphone") { mic::ask((answer, device.clone())) } else { mic::Leave::No } {
                mic::Leave::Yes => listen(answer, &device),
                mic::Leave::No => refuse(answer),
                _ => {}
            }
            UNDEFINED
        }
        // (address, whose cookies go along or null if anybody may have it, bytes of a blob) -> number
        "mediaOpen" => {
            let Ok(url) = Url::parse(&str_arg(a, 1, ctx)?) else { return Ok(Value::from(0)) };
            let cors = match a.get(2).is_nullish() { true => None, _ => Some(if str_arg(a, 2, ctx)? == "include" { Credentials::Include } else { Credentials::SameOrigin }) };
            let blob = a.get(3).to_obj().and_then(|o| o.buffer()).map(|b| b.bytes.to_vec());
            let (from, tx) = (host(|h| h.net().like()), crate::loads::sender());
            let (put, reader) = channel();
            let num = page(|p| {
                p.next += 1;
                p.media.insert(p.next, Media { playing: None, reader: Some(reader), foreign: false, out: None, going: false });
                p.next
            });
            owe(1);
            let open = move || {
                let got = open_media(&url, from, cors, blob);
                let m = match &got {
                    Ok((r, foreign)) => serde_json::json!([num, "", r.duration, foreign]),
                    Err(why) => serde_json::json!([num, why]),
                };
                if let Ok(r) = got {
                    drop(put.send(r));
                }
                drop(tx.send(Sent::Audio(0, said("opened", m, vec![]))));
            };
            if std::thread::Builder::new().name("opening".into()).spawn(open).is_err() {
                owe(-1);
            }
            Value::from(num)
        }
        // (number, play, volume, speed, round and round, where to go or null, at the same pitch)
        "mediaSet" => {
            let (num, on, volume, speed, looped) = (n(1, ctx)? as u32, ctx.truthy(a.get(2)), n(3, ctx)? as f32, n(4, ctx)?, ctx.truthy(a.get(5)));
            let to = if a.get(6).is_nullish() { None } else { Some(n(6, ctx)?) };
            let pitch = ctx.truthy(a.get(7));
            page(|all| {
                let Some(mut m) = all.media.remove(&num) else { return };
                if m.playing.is_none() && let Some((r, foreign)) = m.reader.take().and_then(|r| r.try_recv().ok()) {
                    m.foreign = foreign;
                    let tx = crate::loads::sender();
                    let p = Playing::new(move |t| {
                        let what = match t { Turn::Ended => "ended", Turn::Again => "again", Turn::Seeked => "seeked" };
                        drop(tx.send(Sent::Audio(0, said("turn", serde_json::json!([num, what]), vec![]))));
                    });
                    let own = p.clone();
                    if std::thread::Builder::new().name("reading".into()).spawn(move || media::read(&own, r)).is_ok() {
                        m.playing = Some(p);
                        all.wire(&m);
                    }
                }
                if let Some(p) = &m.playing {
                    if let Some(to) = to {
                        p.seek(to);
                    }
                    p.change(|s| (s.playing, s.volume, s.speed, s.looped, s.pitch) = (on, volume, speed, looped, pitch));
                    if on && m.out.is_none() {
                        m.out = Some((all.ear(), num + 16));
                        all.wire(&m);
                    }
                }
                m.live(on);
                all.media.insert(num, m);
                all.rest();
            });
            UNDEFINED
        }
        "mediaWhere" => {
            let num = n(1, ctx)? as u32;
            Value::from(page(|p| p.media.get(&num).and_then(|m| m.playing.as_ref().map(|p| p.time()))).unwrap_or(0.0))
        }
        // (number, context, node): it is heard through that node from now on
        "mediaTap" => {
            let (num, out) = (n(1, ctx)? as u32, (n(2, ctx)? as u32, n(3, ctx)? as u32));
            page(|all| {
                let Some(mut m) = all.media.remove(&num) else { return };
                if let (Some((c, node)), true) = (m.out, m.out != Some(out)) && let Some(c) = all.contexts.get(&c) {
                    c.graph(move |g| g.remove(node));
                }
                m.out = Some(out);
                all.wire(&m);
                all.media.insert(num, m);
                all.rest();
            });
            UNDEFINED
        }
        "mediaEnd" => {
            let num = n(1, ctx)? as u32;
            page(|all| {
                if let Some(m) = all.media.remove(&num) && let Some((c, node)) = m.out {
                    let own = c == all.shared;
                    if let Some(c) = all.contexts.get(&c) {
                        c.graph(move |g| if own { g.remove(node) } else { g.change(node, Box::new(Quiet)) });
                    }
                }
                all.rest();
            });
            UNDEFINED
        }
        // Play what comes from a source (see `pipe`), or what comes out of a node made for that.
        "hear" => {
            let (node, source) = (n(2, ctx)? as u32, n(3, ctx)? as u32);
            with!(|c, p| if let Some(Kept::Source(hub, _)) = p.kept.get(&source) {
                let feed = hub.tap();
                let ahead = (hub.rate * 0.02) as usize;
                c.graph(move |g| g.change(node, Box::new(Stream::new(feed, ahead))));
            });
            UNDEFINED
        }
        "pipe" => {
            let node = n(2, ctx)? as u32;
            let hub = page(|p| p.contexts.get(&id).and_then(|c| c.feeds.get(&node).cloned()));
            Value::from(hub.map_or(0, |h| page(|p| p.keep(Kept::Source(h, None)))))
        }
        _ => UNDEFINED,
    })
}

/// One of the platform's files that few pages need: what it is worth, a function.
fn file(ctx: &mut Vm, name: &str, text: &str) -> Res {
    let how = brio::parser::Options { module: false, strict: false, outer: None, eval: false };
    let p = ctx.parse(text.encode_utf16().collect(), name, how)?;
    ctx.run_script(p)
}

pub fn natives(v: &mut Vec<(&'static str, NativeFn)>) {
    v.push(("__audio", |ctx, _, a| call(ctx, a)));
    v.push(("__audioLoad", |ctx, _, _| file(ctx, "audio.js", include_str!("../audio.js"))));
    v.push(("__mediaLoad", |ctx, _, _| file(ctx, "media.js", include_str!("../media.js"))));
    v.push(("__audioWorklet", |ctx, _, _| file(ctx, "audio-worklet.js", include_str!("../audio-worklet.js"))));
    v.push(("__audioWorld", |ctx, _, _| file(ctx, "audio-world.js", include_str!("../audio-world.js"))));
}
