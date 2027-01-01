//! The way out to the loudspeakers, and in from a microphone. A device is opened when a page
//! plays, and only where there is a window; anywhere else sound goes nowhere at the pace it would
//! have been heard at. `SWISH_SOUND` is for tests: `null`, or `record:` and a file to write.

use super::sources::Hub;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(windows)]
#[path = "windows.rs"]
mod system;
#[cfg(target_os = "macos")]
#[path = "mac.rs"]
mod system;
#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod system;
#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
mod system {
    use super::*;
    pub fn devices(_: bool) -> Vec<Device> { Vec::new() }
    pub fn rate() -> Option<f64> { None }
    pub fn play(_: &str, _: Arc<Ring>, _: impl Fn() + Send + 'static) -> Result<Open, String> { Err("there is no sound on this system".into()) }
    pub fn listen(_: &str, _: Arc<Hub>, _: impl Fn(String) + Send + 'static) -> Result<Open, String> { Err("there is no sound on this system".into()) }
}

/// Set once there is a window: without one nothing is ever opened.
pub static WINDOW: AtomicBool = AtomicBool::new(false);

pub struct Device {
    pub id: String,
    pub name: String,
}

/// A device in use. Dropping it lets it go.
pub struct Open {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Open {
    /// `f` runs on a thread of its own until what it is given says to stop. It says first whether
    /// it got anywhere.
    fn start(f: impl FnOnce(&AtomicBool, &dyn Fn(Result<(), String>)) + Send + 'static) -> Result<Open, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel();
        let seen = stop.clone();
        let thread = std::thread::Builder::new().name("sound device".into()).spawn(move || f(&seen, &|r| drop(tx.send(r)))).map_err(|e| e.to_string())?;
        let open = Open { stop, thread: Some(thread) };
        match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(r) => r.map(|_| open),
            Err(_) => {
                // It hangs in the system's hands, and is left there.
                let mut open = open;
                open.thread = None;
                Err("the sound device does not answer".into())
            }
        }
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// What is to be played next, one channel after the other for each frame.
pub struct Ring {
    pub rate: f64,
    pub channels: usize,
    /// Frames asked for ahead of what is heard.
    pub ahead: usize,
    data: Mutex<(VecDeque<f32>, u32, u64)>,
}

impl Ring {
    pub fn new(rate: f64, channels: usize, ahead: usize) -> Ring {
        Ring { rate, channels, ahead, data: Mutex::default() }
    }
    /// Fill `to` from what is waiting, and the rest with silence.
    pub fn take(&self, to: &mut [f32]) {
        let mut d = self.data.lock().unwrap_or_else(|e| e.into_inner());
        let n = d.0.len().min(to.len());
        for (t, v) in to.iter_mut().zip(d.0.drain(..n)) {
            *t = v;
        }
        to[n..].fill(0.0);
        if n < to.len() {
            d.1 += 1;
            d.2 += ((to.len() - n) / self.channels) as u64;
        }
    }
    fn frames(&self) -> usize {
        self.data.lock().unwrap_or_else(|e| e.into_inner()).0.len() / self.channels
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Wanted {
    /// Which device: empty for the usual one, `None` for none at all.
    pub sink: Option<String>,
    pub channels: usize,
    /// Seconds between making and hearing, about.
    pub latency: f64,
}

enum To {
    Device(Arc<Ring>, #[allow(dead_code)] Open),
    Nowhere,
    File(PathBuf, Vec<f32>),
}

pub struct Line {
    to: To,
    rate: f64,
    q: usize,
    channels: usize,
    since: Instant,
    frames: u64,
}

fn switch() -> Option<String> {
    std::env::var("SWISH_SOUND").ok().filter(|s| !s.is_empty())
}
/// May a real device be used?
fn real() -> bool {
    WINDOW.load(Ordering::Relaxed) && switch().is_none() && !cfg!(test)
}

impl Line {
    pub fn open(w: &Wanted, rate: f64, q: usize, wake: impl Fn() + Send + 'static) -> Result<Line, String> {
        let mut line = Line::nowhere(rate, q);
        line.channels = w.channels;
        if let Some(path) = switch().as_deref().and_then(|s| s.strip_prefix("record:")) {
            line.to = To::File(path.into(), Vec::new());
        } else if let (Some(id), true) = (&w.sink, real()) {
            let ahead = ((w.latency * rate) as usize).max(2 * q);
            let ring = Arc::new(Ring::new(rate, w.channels, ahead));
            line.to = To::Device(ring.clone(), system::play(id, ring, wake)?);
        }
        Ok(line)
    }
    pub fn nowhere(rate: f64, q: usize) -> Line {
        Line { to: To::Nowhere, rate, q, channels: 2, since: Instant::now(), frames: 0 }
    }
    /// So many frames are due by the clock, and a little more.
    fn due(&self) -> u64 {
        (self.since.elapsed().as_secs_f64() * self.rate) as u64 + self.q as u64
    }
    pub fn room(&self) -> bool {
        match &self.to {
            To::Device(r, _) => r.frames() < r.ahead,
            _ => self.frames < self.due(),
        }
    }
    pub fn push(&mut self, ch: &[Vec<f32>]) {
        self.frames += self.q as u64;
        let n = self.channels;
        let each = (0..self.q).flat_map(|i| (0..n).map(move |c| ch.get(c).map_or(0.0, |c| c[i])));
        match &mut self.to {
            To::Device(r, _) => r.data.lock().unwrap_or_else(|e| e.into_inner()).0.extend(each.map(|v| if v.is_finite() { v.clamp(-1.0, 1.0) } else { 0.0 })),
            To::File(_, all) => if all.len() < 48000 * 600 { all.extend(each) },
            To::Nowhere => {
                // Time that was lost, to a machine that slept say, is not made up for.
                if self.due() > self.frames + self.rate as u64 {
                    self.since = Instant::now();
                    self.frames = 0;
                }
            }
        }
    }
    pub fn behind(&self) -> usize {
        match &self.to {
            To::Device(r, _) => r.frames(),
            _ => self.q,
        }
    }
    pub fn gaps(&self) -> (u32, u64) {
        match &self.to {
            To::Device(r, _) => { let d = r.data.lock().unwrap_or_else(|e| e.into_inner()); (d.1, d.2) }
            _ => (0, 0),
        }
    }
    /// How long to wait for there to be room, if nobody wakes this up first.
    pub fn until(&self) -> Duration {
        match &self.to {
            To::Device(r, _) => Duration::from_secs_f64((r.ahead as f64 / self.rate).clamp(0.005, 0.25)),
            _ => Duration::from_secs_f64((self.frames.saturating_sub(self.due() - self.q as u64) as f64 / self.rate).clamp(0.001, 0.05)),
        }
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        if let To::File(path, all) = &self.to {
            if let Err(e) = std::fs::write(path, super::decode::wav(all, self.channels, self.rate as u32)) {
                eprintln!("error: {}: {e}", path.display());
            }
        }
    }
}

/// The rate the loudspeakers run at.
pub fn rate() -> f64 {
    let asked = if real() { system::rate() } else { None };
    asked.filter(|r| (8000.0..=192000.0).contains(r)).unwrap_or(48000.0)
}

pub fn devices(inputs: bool) -> Vec<Device> {
    if inputs && made_up() {
        return vec![Device { id: "made-up".into(), name: "Made-up microphone".into() }];
    }
    if real() { system::devices(inputs) } else { Vec::new() }
}

#[cfg(test)]
thread_local! {
    pub static PRETEND: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A microphone that hums, for tests: never the real one.
pub fn made_up() -> bool {
    #[cfg(test)]
    return PRETEND.get();
    #[cfg(not(test))]
    std::env::var("SWISH_MICROPHONE").is_ok_and(|v| v == "made-up")
}

/// Listen to a microphone. `lost` is called if it goes away.
pub fn listen(id: &str, lost: impl Fn(String) + Send + 'static) -> Result<(Arc<Hub>, Open), String> {
    let feed = Arc::new(Hub::new(48000.0));
    if made_up() {
        let to = feed.clone();
        let open = Open::start(move |stop, ready| {
            ready(Ok(()));
            let (since, mut n) = (Instant::now(), 0u64);
            while !stop.load(Ordering::Relaxed) {
                while n < (since.elapsed().as_secs_f64() * 48000.0) as u64 {
                    let hum = (n..n + 480).map(|i| 0.25 * (std::f64::consts::TAU * 440.0 * i as f64 / 48000.0).sin() as f32).collect();
                    to.push(&[hum]);
                    n += 480;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        })?;
        return Ok((feed, open));
    }
    if !real() {
        return Err("there is no microphone".into());
    }
    let open = system::listen(id, feed.clone(), lost)?;
    Ok((feed, open))
}
