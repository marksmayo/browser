//! Service workers (https://w3c.github.io/ServiceWorker/): scripts a site leaves with the browser,
//! which answer for the network when its pages ask for something, so that they work without one.
//!
//! What is registered is kept here, for all pages of the browser: by origin, and by scope within
//! it. Each worker runs on a thread of its own, started when there is something for it to do and
//! ended when there has been nothing for a while. Pages and workers hear of what happens through
//! the channels of `loads`; the objects scripts see are in `service.js`.
//!
//! Nothing here may keep a page from loading: a worker that hangs is ended, and what it was asked
//! for is asked of the network instead.

use crate::js::Js;
use crate::loads::{self, Sent};
use crate::map::HashMap;
use crate::net::{Credentials, Mode, Net, Redirect, Resource};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use url::Url;

/// How long a worker may take to look at an event, before it counts as hung.
const HANG: Duration = Duration::from_secs(10);
/// How long the promise for a response may be out.
const PROMISE: Duration = Duration::from_secs(60);
/// How long installing and activating may take.
const LONGEST: Duration = Duration::from_secs(300);
/// How long a worker with nothing to do stays.
const IDLE: Duration = Duration::from_secs(30);

// ───────────────────────────── where it is kept ─────────────────────────────

/// A folder for a test to keep things in, and the origin that is kept there.
#[cfg(test)]
pub static TEST_HOME: Mutex<Vec<(String, PathBuf)>> = Mutex::new(Vec::new());

/// The folder for what sites leave here. None in a private session.
pub fn home() -> Option<PathBuf> {
    if cfg!(test) { None } else { crate::ext::data_dir() }
}

/// The folder for what is kept under this key.
pub fn home_of(_key: &str) -> Option<PathBuf> {
    #[cfg(test)]
    return TEST_HOME.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|h| h.0 == _key).map(|h| h.1.clone());
    #[cfg(not(test))]
    home()
}

/// Is this an address that came safely, or from the machine itself?
pub fn secure(url: &Url) -> bool {
    url.scheme() == "https"
        || url.scheme() == "http"
            && match url.host() {
                Some(url::Host::Domain(d)) => d == "localhost" || d.ends_with(".localhost"),
                Some(url::Host::Ipv4(a)) => a.is_loopback(),
                Some(url::Host::Ipv6(a)) => a.is_loopback(),
                None => false,
            }
}

/// What a page's registrations and caches are kept under: its origin, and in a frame of another
/// site's page also that site, so that nobody is recognized from site to site by them.
pub fn key(url: &Url, top: Option<&Url>) -> Option<String> {
    // Where scripts are not to run, neither are those a site has left here.
    if !secure(url) || !crate::settings::on("scripts") {
        return None;
    }
    let origin = url.origin().ascii_serialization();
    match top.filter(|t| !crate::cookies::same_site(t, url)) {
        Some(t) => Some(format!("{origin} in {}", crate::cookies::site(t))),
        None => Some(origin),
    }
}

// ───────────────────────────── what there is ─────────────────────────────

#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    Parsed,
    Installing,
    Installed,
    Activating,
    Activated,
    Redundant,
}

impl State {
    fn name(self) -> &'static str {
        match self {
            State::Parsed => "parsed",
            State::Installing => "installing",
            State::Installed => "installed",
            State::Activating => "activating",
            State::Activated => "activated",
            State::Redundant => "redundant",
        }
    }
}

/// A script as it was fetched: its type and its bytes.
/// The type of a script, with each policy that came with it on a line of its own after that; and its bytes.
type Script = (String, Arc<[u8]>);

/// The scripts of a worker, by address. They are fetched while it installs, and are the same ever after.
pub struct Scripts {
    known: Mutex<BTreeMap<String, Script>>,
    /// More may be fetched.
    open: AtomicBool,
}

impl Scripts {
    fn new(known: BTreeMap<String, Script>, open: bool) -> Arc<Scripts> {
        Arc::new(Scripts { known: Mutex::new(known), open: AtomicBool::new(open) })
    }

    /// The script at an address, for `importScripts` and modules.
    pub fn get(&self, net: &mut Net, url: &Url) -> Result<Resource, String> {
        let known = self.known.lock().unwrap_or_else(|e| e.into_inner()).get(url.as_str()).cloned();
        if let Some((kind, bytes)) = known {
            return Ok(Resource { bytes: bytes.to_vec(), content_type: kind.lines().next().unwrap_or("").into(), url: url.clone(), status: 200, headers: policies(&kind) });
        }
        if !self.open.load(Ordering::Relaxed) {
            return Err("a service worker's scripts are all fetched while it is installed".into());
        }
        let r = fetch_import(net, url)?;
        self.known.lock().unwrap_or_else(|e| e.into_inner()).insert(url.to_string(), (r.content_type.clone(), r.bytes.as_slice().into()));
        Ok(r)
    }

    fn size(&self) -> u64 {
        self.known.lock().unwrap_or_else(|e| e.into_inner()).values().map(|s| s.1.len() as u64).sum()
    }
}

/// The policies that were kept with a script, as headers.
fn policies(kind: &str) -> Vec<(String, String)> {
    kind.lines().skip(1).filter_map(|l| l.split_once(": ")).map(|(n, v)| (n.into(), v.into())).collect()
}

fn is_script(content_type: &str) -> bool {
    let kind = content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    matches!(
        kind.as_str(),
        "text/javascript" | "application/javascript" | "application/x-javascript" | "application/ecmascript" | "application/x-ecmascript" | "text/ecmascript" | "text/x-ecmascript" | "text/x-javascript" | "text/jscript" | "text/livescript" | "text/javascript1.0" | "text/javascript1.1" | "text/javascript1.2" | "text/javascript1.3" | "text/javascript1.4" | "text/javascript1.5"
    )
}

fn fetch_import(net: &mut Net, url: &Url) -> Result<Resource, String> {
    // Around `Net::for_script`, which would come back here.
    let mut own = Net { page: net.page.clone(), top: net.top.clone(), refer: net.refer, again: net.again, ..Net::default() };
    let r = own.for_script(url, "GET", &[], None, Mode::Script, Credentials::Include)?;
    if !(200..300).contains(&r.status) {
        return Err(format!("the server answered with {}", r.status));
    }
    if url.scheme() != "data" && !is_script(&r.content_type) {
        return Err(format!("it is no script but {}", r.content_type));
    }
    Ok(r)
}

struct Running {
    tx: Sender<Sent>,
    stop: Arc<AtomicBool>,
    /// Which run of the worker this is.
    turn: u64,
}

struct Worker {
    key: String,
    reg: u64,
    url: Url,
    module: bool,
    state: State,
    scripts: Arc<Scripts>,
    /// It listens for `fetch`; if not, nothing is asked of it.
    fetches: bool,
    skip: bool,
    run: Option<Running>,
    /// Where its scripts are kept, once they are.
    dir: Option<String>,
    top: Option<Url>,
}

#[derive(Clone, Copy, PartialEq)]
enum Via {
    Imports,
    All,
    None,
}

impl Via {
    fn parse(t: &str) -> Via {
        match t {
            "all" => Via::All,
            "none" => Via::None,
            _ => Via::Imports,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Via::Imports => "imports",
            Via::All => "all",
            Via::None => "none",
        }
    }
}

struct Reg {
    key: String,
    scope: Url,
    via: Via,
    installing: Option<u64>,
    waiting: Option<u64>,
    active: Option<u64>,
    /// Navigation preload: whether it is on, and what its header says.
    preload: (bool, String),
    /// Unregistered, and only there still for the pages that use it.
    gone: bool,
    /// When its script was last asked for, in seconds.
    checked: i64,
}

impl Reg {
    fn newest(&self) -> Option<u64> {
        self.installing.or(self.waiting).or(self.active)
    }
}

/// A page, the document of a frame or a worker, as service workers know it.
struct Client {
    uuid: String,
    key: String,
    url: String,
    /// "window" or "worker", and "top-level", "nested" or "none".
    kind: &'static str,
    frame: &'static str,
    controller: Option<u64>,
    /// The thread it is on; 0 while it is still being fetched.
    ear: u64,
    /// Its worker hung: it does without for as long as it lasts.
    without: bool,
    made: Instant,
}

/// A thread that hears of what happens to the service workers of an origin.
struct Ear {
    key: String,
    tx: Sender<Sent>,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
    visible: bool,
}

/// What is told of an event to who waits for it.
enum Told {
    /// It has been looked at; with true, there will be a response.
    Seen(bool),
    Response(Box<Resource>),
    Failed(String),
    Done(bool),
}

struct Event {
    worker: u64,
    turn: u64,
    tx: Option<Sender<Told>>,
}

#[derive(Clone)]
enum What {
    Register { script: Url, module: bool, via: Via },
    Update,
    /// As every now and then by itself: nobody waits for it.
    Look,
    Unregister,
}

#[derive(Clone)]
struct Job {
    what: What,
    key: String,
    scope: Url,
    /// Who asked, and under which number: the thread hears of what comes of it.
    asker: Option<(u64, u64)>,
    /// The page that asks.
    page: Option<Url>,
    top: Option<Url>,
}

#[derive(Default)]
struct All {
    /// The origins whose registrations have been read.
    read: crate::map::HashSet<String>,
    regs: BTreeMap<u64, Reg>,
    workers: BTreeMap<u64, Worker>,
    clients: BTreeMap<u64, Client>,
    ears: BTreeMap<u64, Ear>,
    events: BTreeMap<u64, Event>,
    jobs: HashMap<(String, String), VecDeque<Job>>,
    /// Who wants to know of a client that is not there yet: its name, the thread, the number.
    awaited: Vec<(String, u64, u64)>,
}

static ALL: LazyLock<Mutex<All>> = LazyLock::new(Mutex::default);
/// Something changed that a request may be waiting for.
static CHANGED: Condvar = Condvar::new();
static LAST: AtomicU64 = AtomicU64::new(1);
/// There may be registrations. As long as there are none, nothing is looked for.
static ANY: AtomicBool = AtomicBool::new(false);

fn all() -> MutexGuard<'static, All> {
    ALL.lock().unwrap_or_else(|e| e.into_inner())
}

fn number() -> u64 {
    LAST.fetch_add(1, Ordering::Relaxed)
}

/// Is there anything registered at all, by any site?
fn any() -> bool {
    static LOOKED: std::sync::Once = std::sync::Once::new();
    LOOKED.call_once(|| {
        if cfg!(test) || home().is_some_and(|h| h.join("service").is_dir()) {
            ANY.store(true, Ordering::Relaxed);
        }
    });
    ANY.load(Ordering::Relaxed)
}

fn uuid() -> String {
    let mut b = [0u8; 16];
    let _ = ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut b);
    b[6] = b[6] & 15 | 0x40;
    b[8] = b[8] & 63 | 0x80;
    let h: String = b.iter().map(|b| format!("{b:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

impl All {
    /// Read what an origin has registered, unless that has been done.
    fn know(&mut self, key: &str) {
        // Where there was nothing yet, what comes later is known as it comes, and not read as well.
        if !self.read.insert(key.to_string()) || !any() {
            return;
        }
        let Some(dir) = home_of(key).map(|h| h.join("service").join(crate::hoard::digest(key))) else { return };
        let Some(v) = std::fs::read(dir.join("registrations.json")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { return };
        if v["key"] != key {
            return;
        }
        for r in v["registrations"].as_array().into_iter().flatten() {
            let id = number();
            let mut one = |v: &Value, state: State| -> Option<u64> {
                let (url, name) = (Url::parse(v["url"].as_str()?).ok()?, v["dir"].as_str().filter(|n| n.bytes().all(|b| b.is_ascii_hexdigit()))?);
                let mut known = BTreeMap::new();
                for (i, s) in v["scripts"].as_array()?.iter().enumerate() {
                    known.insert(s[0].as_str()?.to_string(), (s[1].as_str()?.to_string(), std::fs::read(dir.join(name).join(i.to_string())).ok()?.into()));
                }
                let n = number();
                self.workers.insert(n, Worker { key: key.into(), reg: id, url, module: v["module"] == true, state, scripts: Scripts::new(known, false), fetches: v["fetches"] == true, skip: false, run: None, dir: Some(name.to_string()), top: v["top"].as_str().and_then(|t| Url::parse(t).ok()) });
                Some(n)
            };
            let (active, waiting) = (one(&r["active"], State::Activated), one(&r["waiting"], State::Installed));
            let Some(scope) = r["scope"].as_str().and_then(|s| Url::parse(s).ok()).filter(|_| active.or(waiting).is_some()) else { continue };
            let preload = (r["preload"][0] == true, r["preload"][1].as_str().unwrap_or("true").to_string());
            self.regs.insert(id, Reg { key: key.into(), scope, via: Via::parse(r["via"].as_str().unwrap_or("")), installing: None, waiting, active, preload, gone: false, checked: r["checked"].as_i64().unwrap_or(0) });
        }
        // What was waiting when the browser closed waits for nobody now.
        for id in self.of(key).into_iter().filter(|r| self.regs[r].waiting.is_some()).collect::<Vec<_>>() {
            try_activate(self, id);
        }
    }

    /// The registrations of an origin, in the order they were made.
    fn of(&self, key: &str) -> Vec<u64> {
        self.regs.iter().filter(|r| r.1.key == key && !r.1.gone).map(|r| *r.0).collect()
    }

    /// Write down what an origin has registered.
    fn keep(&mut self, key: &str) {
        let Some(dir) = home_of(key).map(|h| h.join("service").join(crate::hoard::digest(key))) else { return };
        let mut list = Vec::new();
        let mut dirs = Vec::new();
        for id in self.of(key) {
            let r = &self.regs[&id];
            let mut row = json!({ "scope": r.scope.as_str(), "via": r.via.name(), "preload": [r.preload.0, r.preload.1], "checked": r.checked });
            for (name, w) in [("active", r.active), ("waiting", r.waiting)] {
                let Some(w) = w.and_then(|w| self.workers.get_mut(&w)) else { continue };
                let known = w.scripts.known.lock().unwrap_or_else(|e| e.into_inner());
                if w.dir.is_none() {
                    let to = crate::hoard::random_name();
                    let ok = known.values().enumerate().all(|(i, s)| crate::hoard::write_whole(&dir.join(&to).join(i.to_string()), &[&s.1]).is_ok());
                    if !ok {
                        continue;
                    }
                    w.dir = Some(to);
                }
                let scripts: Vec<Value> = known.iter().map(|(u, s)| json!([u, s.0])).collect();
                row[name] = json!({ "url": w.url.as_str(), "module": w.module, "fetches": w.fetches, "dir": w.dir, "scripts": scripts, "top": w.top.as_ref().map(Url::as_str) });
                dirs.extend(w.dir.clone());
            }
            if row["active"].is_object() || row["waiting"].is_object() {
                list.push(row);
            }
        }
        if list.is_empty() {
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        let text = json!({ "key": key, "registrations": list }).to_string();
        if let Err(e) = crate::hoard::write_whole(&dir.join("registrations.json"), &[text.as_bytes()]) {
            eprintln!("error: a service worker could not be kept: {e}");
        }
        for f in std::fs::read_dir(&dir).into_iter().flatten().flatten().filter(|f| f.path().is_dir()) {
            if !f.file_name().to_str().is_some_and(|n| dirs.iter().any(|d| d == n)) {
                let _ = std::fs::remove_dir_all(f.path());
            }
        }
    }

    /// The registration whose scope an address is in: of several, the one with the longest.
    fn matched(&mut self, key: &str, url: &Url) -> Option<u64> {
        self.know(key);
        let mut url = url.clone();
        url.set_fragment(None);
        self.regs.iter().filter(|(_, r)| !r.gone && r.key == key && url.as_str().starts_with(r.scope.as_str())).max_by_key(|(_, r)| r.scope.as_str().len()).map(|r| *r.0)
    }

    fn worker_json(&self, id: Option<u64>) -> Value {
        id.and_then(|id| self.workers.get(&id).map(|w| json!([id, w.url.as_str(), w.state.name()]))).unwrap_or(Value::Null)
    }

    fn reg_json(&self, id: u64) -> Value {
        let Some(r) = self.regs.get(&id) else { return Value::Null };
        json!({ "id": id, "scope": r.scope.as_str(), "via": r.via.name(), "installing": self.worker_json(r.installing), "waiting": self.worker_json(r.waiting), "active": self.worker_json(r.active) })
    }

    fn tell(&self, ear: u64, what: Value, buffers: Vec<Vec<u8>>) {
        if let Some(e) = self.ears.get(&ear) {
            let _ = e.tx.send(Sent::Service((what.to_string(), buffers)));
            if let Some(w) = &e.wake {
                w();
            }
        }
    }

    /// Tell every page and worker of an origin.
    fn spread(&self, key: &str, what: &Value) {
        for (id, _) in self.ears.iter().filter(|e| e.1.key == key) {
            self.tell(*id, what.clone(), Vec::new());
        }
    }

    fn answer(&self, asker: Option<(u64, u64)>, out: Result<Value, (&str, String)>) {
        if let Some((ear, n)) = asker {
            self.tell(ear, match out {
                Ok(v) => json!({ "k": "ans", "n": n, "v": v }),
                Err((name, why)) => json!({ "k": "ans", "n": n, "e": [name, why] }),
            }, Vec::new());
        }
    }

    /// The registration has other workers than before.
    fn moved(&self, reg: u64) {
        if let Some(r) = self.regs.get(&reg) {
            self.spread(&r.key, &json!({ "k": "reg", "r": self.reg_json(reg) }));
        }
    }

    fn turn(&mut self, worker: u64, state: State) {
        let Some(w) = self.workers.get_mut(&worker) else { return };
        if w.state == state {
            return;
        }
        w.state = state;
        let key = w.key.clone();
        self.spread(&key, &json!({ "k": "state", "w": worker, "s": state.name() }));
        CHANGED.notify_all();
        if state == State::Redundant {
            // Its events are over, unless it is only being replaced and has some left to see to.
            if !self.events.values().any(|e| e.worker == worker) {
                self.end(worker);
            }
        }
    }

    /// End the thread of a worker. Whoever waits for something of it waits no more.
    fn end(&mut self, worker: u64) {
        if let Some(r) = self.workers.get_mut(&worker).and_then(|w| w.run.take()) {
            r.stop.store(true, Ordering::Relaxed);
            let _ = r.tx.send(Sent::Stop);
            self.events.retain(|_, e| !(e.worker == worker && e.turn == r.turn));
        }
        // One that nothing leads to any more is forgotten.
        let used = self.regs.values().any(|r| [r.installing, r.waiting, r.active].contains(&Some(worker))) || self.clients.values().any(|c| c.controller == Some(worker));
        if !used && self.workers.get(&worker).is_some_and(|w| w.state == State::Redundant) {
            self.workers.remove(&worker);
        }
    }

    fn users(&self, reg: u64) -> bool {
        self.clients.values().any(|c| c.controller.is_some_and(|w| self.workers.get(&w).is_some_and(|w| w.reg == reg)))
    }

    fn settled(&self, key: &str) -> bool {
        !self.events.values().any(|e| self.workers.get(&e.worker).is_some_and(|w| w.key == key)) && !self.jobs.iter().any(|(k, q)| k.0 == key && q.iter().any(|j| j.asker.is_some()))
    }

    /// Whoever waited for things to come to rest is told that they have.
    fn rest(&self, key: &str) {
        if self.settled(key) {
            self.spread(key, &json!({ "k": "rest" }));
        }
    }
}

/// The scripts of an origin's service workers, in bytes.
pub fn scripts_size(key: &str) -> u64 {
    let mut a = all();
    a.know(key);
    a.workers.values().filter(|w| w.key == key).map(|w| w.scripts.size()).sum()
}

// ───────────────────────────── a worker at work ─────────────────────────────

/// Send an event to a worker, starting it if it does not run. What comes of it goes to `tx`.
fn send_event(a: &mut All, worker: u64, mut what: Value, buffers: Vec<Vec<u8>>, tx: Option<Sender<Told>>) -> Option<u64> {
    if !a.workers.contains_key(&worker) {
        return None;
    }
    if a.workers[&worker].run.is_none() {
        start(a, worker, None);
    }
    let run = a.workers[&worker].run.as_ref()?;
    let id = number();
    what["k"] = "ev".into();
    what["id"] = id.into();
    run.tx.send(Sent::Service((what.to_string(), buffers))).ok()?;
    let turn = run.turn;
    a.events.insert(id, Event { worker, turn, tx });
    Some(id)
}

/// Start the thread of a worker. When its script has run, `first` hears whether it listens for
/// `fetch`, or what went wrong.
fn start(a: &mut All, id: u64, first: Option<Sender<Result<bool, String>>>) {
    let Some(w) = a.workers.get_mut(&id) else { return };
    let (tx, rx) = channel();
    let (stop, turn) = (Arc::new(AtomicBool::new(false)), number());
    w.run = Some(Running { tx: tx.clone(), stop: stop.clone(), turn });
    let (key, url, module, scripts, top) = (w.key.clone(), w.url.clone(), w.module, w.scripts.clone(), w.top.clone());
    let run = move || {
        // However it ends, those who wait for it are told.
        struct Ends(u64, u64);
        impl Drop for Ends {
            fn drop(&mut self) {
                let mut a = all();
                let of = a.workers.get_mut(&self.0).map(|w| {
                    if w.run.as_ref().is_some_and(|r| r.turn == self.1) {
                        w.run = None;
                    }
                    (w.key.clone(), w.reg)
                });
                a.events.retain(|_, e| !(e.worker == self.0 && e.turn == self.1));
                a.ears.remove(&self.1);
                if let Some((key, reg)) = of {
                    // What its events held up may go ahead.
                    try_activate(&mut a, reg);
                    clear_if_unused(&mut a, reg);
                    a.rest(&key);
                }
            }
        }
        let _ends = Ends(id, turn);
        all().ears.insert(turn, Ear { key, tx: tx.clone(), wake: None, visible: false });
        loads::become_service(tx, rx);
        AT.with(|w| *w.borrow_mut() = Some(At { worker: id, turn, first }));
        work(id, url, module, scripts, top, stop);
    };
    if let Err(e) = std::thread::Builder::new().name("service worker".into()).stack_size(64 << 20).spawn(run) {
        eprintln!("error: no thread for a service worker: {e}");
        w.run = None;
    }
}

/// The worker that this thread is.
struct At {
    worker: u64,
    turn: u64,
    first: Option<Sender<Result<bool, String>>>,
}

thread_local! {
    static AT: RefCell<Option<At>> = const { RefCell::new(None) };
}

fn work(id: u64, url: Url, module: bool, scripts: Arc<Scripts>, top: Option<Url>, stop: Arc<AtomicBool>) {
    let mut net = Net { page: Some(url.clone()), top, scripts: Some(scripts.clone()), ..Net::default() };
    let Ok(main) = scripts.get(&mut net, &url) else { return };
    // It is held to the policy it came with, and not to that of any page.
    crate::csp::arriving(&main.headers);
    crate::csp::new_page(&url);
    let code = crate::net::decode_text(&main.bytes, "text/javascript; charset=utf-8");
    let (mut dom, mut fonts) = (crate::dom::Dom::new(), crate::font::Fonts::new());
    let mut js = Js::next();
    js.stop_when(stop.clone());
    js.enter(&mut dom, &mut net, &mut fonts, &url, (0.0, 0.0), |js| js.be_service(url.as_str(), &code, module));
    let mut last = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        let (next, _) = js.enter(&mut dom, &mut net, &mut fonts, &url, (0.0, 0.0), |js| js.pump());
        {
            let mut a = all();
            if a.events.values().any(|e| e.worker == id) || loads::busy() == 2 {
                last = Instant::now();
            } else if last.elapsed() >= IDLE {
                // Nobody can send it anything between this and its being noted as ended.
                if let Some(w) = a.workers.get_mut(&id) {
                    w.run = None;
                }
                return;
            }
        }
        let most = IDLE.saturating_sub(last.elapsed()).max(Duration::from_millis(10));
        loads::wait(next.map_or(most, |ms| Duration::from_secs_f64(ms / 1000.0).min(most)));
    }
}

/// An event is over: its promises are settled.
fn event_done(a: &mut All, id: u64, ok: bool) {
    let Some(e) = a.events.remove(&id) else { return };
    if let Some(tx) = e.tx {
        let _ = tx.send(Told::Done(ok));
    }
    let Some(w) = a.workers.get(&e.worker) else { return };
    let (key, reg, state) = (w.key.clone(), w.reg, w.state);
    if state == State::Redundant && !a.events.values().any(|x| x.worker == e.worker) {
        a.end(e.worker);
    }
    try_activate(a, reg);
    a.rest(&key);
}

// ───────────────────────────── registering, updating, installing, activating ─────────────────────────────

fn schedule(a: &mut All, job: Job) {
    let k = (job.key.clone(), job.scope.to_string());
    let q = a.jobs.entry(k.clone()).or_default();
    q.push_back(job);
    if q.len() > 1 {
        return;
    }
    std::thread::spawn(move || loop {
        let Some(job) = all().jobs.get(&k).and_then(|q| q.front().cloned()) else { return };
        // Whatever happens, the next one gets its turn.
        let _ = std::panic::catch_unwind(|| perform(&job));
        let mut a = all();
        let over = a.jobs.get_mut(&k).is_none_or(|q| {
            q.pop_front();
            q.is_empty()
        });
        if over {
            a.jobs.remove(&k);
        }
        a.rest(&k.0);
        if over {
            return;
        }
    });
}

fn perform(job: &Job) {
    let done = |out: Result<u64, (&str, String)>| {
        let a = all();
        let out = out.map(|r| a.reg_json(r));
        a.answer(job.asker, out);
    };
    let found = {
        let mut a = all();
        a.know(&job.key);
        a.regs.iter().find(|(_, r)| !r.gone && r.key == job.key && r.scope == job.scope).map(|r| *r.0)
    };
    match &job.what {
        What::Unregister => {
            let mut a = all();
            if let Some(id) = found {
                if let Some(r) = a.regs.get_mut(&id) {
                    r.gone = true;
                }
                a.keep(&job.key);
                a.answer(job.asker, Ok(true.into()));
                clear_if_unused(&mut a, id);
            } else {
                a.answer(job.asker, Ok(false.into()));
            }
        }
        What::Register { script, module, via } => {
            if let Some(id) = found {
                let mut a = all();
                let same = a.regs[&id].newest().and_then(|w| a.workers.get(&w)).is_some_and(|w| w.url == *script && w.module == *module);
                if same && a.regs[&id].via == *via {
                    let v = a.reg_json(id);
                    a.answer(job.asker, Ok(v));
                    return;
                }
                if let Some(r) = a.regs.get_mut(&id) {
                    r.via = *via;
                }
            }
            match update(job, found, script, *module, *via, true) {
                Ok(None) => done(Err(("AbortError", "The registration is gone".into()))),
                Ok(Some(r)) => done(Ok(r)),
                Err(e) if e.0.is_empty() => {}
                Err(e) => done(Err(e)),
            }
        }
        What::Update | What::Look => {
            let newest = found.and_then(|id| {
                let a = all();
                let w = a.workers.get(&a.regs[&id].newest()?)?;
                Some((w.url.clone(), w.module, a.regs[&id].via))
            });
            let Some((script, module, via)) = newest else { return done(Err(("TypeError", "There is nothing registered to update".into()))) };
            match update(job, found, &script, module, via, false) {
                Ok(Some(r)) => done(Ok(r)),
                Ok(None) => done(Err(("TypeError", "The registration is gone".into()))),
                Err(e) if e.0.is_empty() => {}
                Err(e) => done(Err(e)),
            }
        }
    }
}

type Wrong = (&'static str, String);

fn fetch_main(job: &Job, script: &Url, module: bool, via: Via, register: bool) -> Result<Script, Wrong> {
    let stale = {
        let a = all();
        // What was last looked at more than a day ago is asked for past every cache.
        a.regs.values().find(|r| !r.gone && r.key == job.key && r.scope == job.scope).is_some_and(|r| crate::cookies::now() - r.checked > 86400)
    };
    let mut net = Net { page: Some(job.page.clone().filter(|_| register).unwrap_or_else(|| script.clone())), top: job.top.clone(), again: via != Via::All || stale, redirect: Redirect::Error, ..Net::default() };
    let _ = module;
    let headers = [("Service-Worker".to_string(), "script".to_string())];
    let r = net.for_script(script, "GET", &headers, None, Mode::SameOrigin, Credentials::SameOrigin).map_err(|e| (if register && e.contains("elsewhere") { "SecurityError" } else { "TypeError" }, format!("The script could not be fetched: {e}")))?;
    if !(200..300).contains(&r.status) {
        return Err(("TypeError", format!("The script could not be fetched: the server answered with {}", r.status)));
    }
    if !is_script(&r.content_type) {
        return Err(("SecurityError", format!("What is there is no script but '{}'", r.content_type)));
    }
    // How far up its scope may reach: to its own folder, unless its server says otherwise.
    let most = match r.headers.iter().find(|h| h.0 == "service-worker-allowed") {
        Some(h) => script.join(h.1.trim()).ok().filter(|u| u.origin() == script.origin()),
        None => script.join("./").ok(),
    };
    if !most.is_some_and(|m| job.scope.path().starts_with(m.path())) {
        return Err(("SecurityError", format!("The scope {} is not under the folder of the script, and its server does not allow it", job.scope.path())));
    }
    let mut kind = r.content_type.lines().next().unwrap_or("").to_string();
    for (n, v) in r.headers.iter().filter(|h| h.0.starts_with("content-security-policy")) {
        kind = format!("{kind}\n{n}: {}", v.replace(['\r', '\n'], " "));
    }
    Ok((kind, r.bytes.into()))
}

/// Fetch the script of a worker, and install it if it is not the one there is already.
fn update(job: &Job, found: Option<u64>, script: &Url, module: bool, via: Via, register: bool) -> Result<Option<u64>, Wrong> {
    let main = fetch_main(job, script, module, via, register)?;
    let old = found.and_then(|id| {
        let mut a = all();
        a.regs.get_mut(&id)?.checked = crate::cookies::now();
        let w = a.workers.get(&a.regs[&id].newest()?)?;
        (w.url == *script && w.module == module).then(|| w.scripts.known.lock().unwrap_or_else(|e| e.into_inner()).clone())
    });
    let mut known = BTreeMap::from([(script.to_string(), main.clone())]);
    if let Some(old) = old {
        let mut same = old.get(script.as_str()).is_some_and(|o| o.1 == main.1);
        if same {
            // The scripts it brings in may be others than they were.
            let mut net = Net { page: Some(script.clone()), top: job.top.clone(), again: via != Via::All && via != Via::Imports, ..Net::default() };
            for (u, was) in old.iter().filter(|o| o.0 != script.as_str()) {
                let now = Url::parse(u).map_err(|e| e.to_string()).and_then(|u| fetch_import(&mut net, &u));
                match now {
                    Ok(r) => {
                        same &= *r.bytes == *was.1;
                        known.insert(u.clone(), (r.content_type, r.bytes.into()));
                    }
                    // Without it the worker is as it was, unless its script asks for it again.
                    Err(_) => {}
                }
            }
        }
        if same {
            if let Some(id) = found {
                all().keep(&job.key);
                return Ok(Some(id));
            }
        }
    }
    // Its script is run before anything is said of it.
    let (id, reg, ran) = {
        let mut a = all();
        if found.is_some_and(|r| a.regs.get(&r).is_none_or(|r| r.gone)) {
            return Ok(None);
        }
        let id = number();
        // The script can look at its registration from the start; others see it once it has run.
        let reg = found.unwrap_or_else(|| {
            let r = number();
            a.regs.insert(r, Reg { key: job.key.clone(), scope: job.scope.clone(), via, installing: None, waiting: None, active: None, preload: (false, "true".into()), gone: true, checked: crate::cookies::now() });
            r
        });
        a.workers.insert(id, Worker { key: job.key.clone(), reg, url: script.clone(), module, state: State::Parsed, scripts: Scripts::new(known, true), fetches: false, skip: false, run: None, dir: None, top: job.top.clone() });
        let (tx, rx) = channel();
        start(&mut a, id, Some(tx));
        (id, reg, rx)
    };
    let fetches = match ran.recv_timeout(PROMISE).unwrap_or_else(|_| Err("it ran for too long, or could not be run".into())) {
        Ok(f) => f,
        Err(e) => {
            let mut a = all();
            a.end(id);
            a.workers.remove(&id);
            if found.is_none() {
                a.regs.remove(&reg);
            }
            return Err(("TypeError", format!("The script of the service worker went wrong: {e}")));
        }
    };
    let wait = {
        let mut a = all();
        ANY.store(true, Ordering::Relaxed);
        if found.is_some() && a.regs.get(&reg).is_none_or(|r| r.gone) {
            a.end(id);
            a.workers.remove(&id);
            return Ok(None);
        }
        if let Some(w) = a.workers.get_mut(&id) {
            w.fetches = fetches;
        }
        if let Some(r) = a.regs.get_mut(&reg) {
            (r.installing, r.gone) = (Some(id), false);
        }
        a.turn(id, State::Installing);
        a.moved(reg);
        let v = a.reg_json(reg);
        a.answer(job.asker, Ok(v));
        a.spread(&job.key, &json!({ "k": "found", "r": reg }));
        let (tx, rx) = channel();
        send_event(&mut a, id, json!({ "type": "install" }), Vec::new(), Some(tx));
        rx
    };
    let ok = finished(&wait);
    let mut a = all();
    if let Some(w) = a.workers.get(&id) {
        w.scripts.open.store(false, Ordering::Relaxed);
    }
    if let Some(r) = a.regs.get_mut(&reg) {
        r.installing = None;
    }
    if !ok {
        a.moved(reg);
        a.turn(id, State::Redundant);
        a.end(id);
        if a.regs.get(&reg).is_some_and(|r| r.newest().is_none()) {
            a.regs.remove(&reg);
        }
        // Whoever asked has had an answer.
        return Err(("", String::new()));
    }
    let before = a.regs.get_mut(&reg).and_then(|r| r.waiting.replace(id));
    a.moved(reg);
    if let Some(b) = before {
        a.turn(b, State::Redundant);
    }
    a.turn(id, State::Installed);
    if a.regs.get(&reg).is_some_and(|r| r.gone) {
        clear_if_unused(&mut a, reg);
    } else {
        a.keep(&job.key);
        try_activate(&mut a, reg);
    }
    Err(("", String::new()))
}

/// Wait until an event is over. Answers whether it went well.
fn finished(rx: &Receiver<Told>) -> bool {
    let until = Instant::now() + LONGEST;
    loop {
        match rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(Told::Done(ok)) => return ok,
            Ok(_) => {}
            Err(_) => return false,
        }
    }
}

/// Let the waiting worker take over, if nothing uses the one before it, or it does not care.
fn try_activate(a: &mut All, reg: u64) {
    let Some(r) = a.regs.get(&reg) else { return };
    let (Some(new), old) = (r.waiting, r.active) else { return };
    if a.workers.get(&new).is_none_or(|w| w.state != State::Installed) {
        return;
    }
    if let Some(o) = old {
        let skip = a.workers.get(&new).is_some_and(|w| w.skip);
        if a.workers.get(&o).is_some_and(|w| w.state == State::Activating) || (a.users(reg) && !skip) || a.events.values().any(|e| e.worker == o) {
            return;
        }
    }
    let key = r.key.clone();
    if let Some(r) = a.regs.get_mut(&reg) {
        (r.active, r.waiting) = (Some(new), None);
    }
    a.moved(reg);
    let using: Vec<u64> = a.clients.iter().filter(|c| old.is_some() && c.1.controller == old).map(|c| *c.0).collect();
    if let Some(o) = old {
        a.turn(o, State::Redundant);
    }
    a.turn(new, State::Activating);
    for c in using {
        control(a, c, Some(new));
    }
    let (tx, rx) = channel();
    send_event(a, new, json!({ "type": "activate" }), Vec::new(), Some(tx));
    std::thread::spawn(move || {
        finished(&rx);
        let mut a = all();
        a.turn(new, State::Activated);
        a.keep(&key);
        try_activate(&mut a, reg);
        a.rest(&key);
    });
}

/// Give a client another worker, and tell it.
fn control(a: &mut All, client: u64, worker: Option<u64>) {
    let Some(c) = a.clients.get_mut(&client) else { return };
    let was = std::mem::replace(&mut c.controller, worker);
    let (ear, id) = (c.ear, c.uuid.clone());
    a.tell(ear, json!({ "k": "ctl", "c": id, "w": a.worker_json(worker) }), Vec::new());
    if let Some(w) = was {
        if a.workers.get(&w).is_some_and(|w| w.state == State::Redundant) && !a.events.values().any(|e| e.worker == w) {
            a.end(w);
        }
    }
}

/// A registration that was given up goes when nobody uses it any more.
fn clear_if_unused(a: &mut All, reg: u64) {
    let Some(r) = a.regs.get(&reg) else { return };
    if !r.gone || a.users(reg) {
        return;
    }
    let workers: Vec<u64> = [r.installing, r.waiting, r.active].into_iter().flatten().collect();
    if workers.iter().any(|w| a.events.values().any(|e| e.worker == *w)) {
        // Its events may still end by themselves: see `event_done`, which comes back here.
        return;
    }
    if let Some(r) = a.regs.get_mut(&reg) {
        (r.installing, r.waiting, r.active) = (None, None, None);
    }
    a.moved(reg);
    for w in workers {
        a.turn(w, State::Redundant);
    }
    a.regs.remove(&reg);
}

// ───────────────────────────── clients ─────────────────────────────

/// What this thread is to service workers.
#[derive(Default)]
struct Here {
    ear: u64,
    /// The thread is woken when there is something to hear, and need not look by itself.
    woken: bool,
    key: String,
    /// The clients on it, by the document they are: 0 for the page.
    clients: HashMap<usize, u64>,
}

impl Drop for Here {
    fn drop(&mut self) {
        if self.ear == 0 {
            return;
        }
        let mut a = all();
        for c in std::mem::take(&mut self.clients).into_values() {
            leave(&mut a, c);
        }
        a.ears.remove(&self.ear);
    }
}

fn leave(a: &mut All, client: u64) {
    let Some(w) = a.clients.remove(&client).and_then(|c| c.controller) else { return };
    let Some(reg) = a.workers.get(&w).map(|w| w.reg) else { return };
    if a.workers.get(&w).is_some_and(|w| w.state == State::Redundant) {
        a.end(w);
    }
    clear_if_unused(a, reg);
    try_activate(a, reg);
}

thread_local! {
    static TALKS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static HERE: RefCell<Here> = RefCell::default();
    /// The client that the page being loaded was given when a worker answered for it.
    static ARRIVING: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// What is known of a response beside its headers goes along under names that no header can have.
pub fn aside<'a>(r: &'a Resource, name: &str) -> Option<&'a str> {
    debug_assert!(name.starts_with(':'));
    r.headers.iter().find(|h| h.0 == name).map(|h| h.1.as_str())
}

/// A page is about to be made of this response.
pub fn arriving(r: Option<&Resource>) {
    ARRIVING.with(|a| *a.borrow_mut() = r.and_then(|r| aside(r, ":client")).map(str::to_string));
}

/// A new page on this thread, at this address: what it is to service workers.
pub fn new_page(url: &Url, top: Option<&Url>) {
    let old = HERE.with(|h| std::mem::take(&mut *h.borrow_mut()));
    drop(old);
    forget_hidden();
    TALKS.with(|t| t.set(false));
    let given = ARRIVING.with(|a| a.borrow_mut().take());
    let Some(key) = key(url, top).filter(|_| !crate::sandbox::opaque()) else { return };
    let ear = number();
    let wake = crate::apart::woken();
    let woken = wake.is_some();
    {
        let mut a = all();
        a.ears.insert(ear, Ear { key: key.clone(), tx: loads::sender(), wake, visible: crate::apart::is_visible() });
    }
    HERE.with(|h| *h.borrow_mut() = Here { ear, woken, key, clients: HashMap::default() });
    enter(0, url, given, "window", if crate::apart::framed() { "nested" } else { "top-level" }, None);
}

/// This thread is a worker, whose script came from there: a client of its own.
pub fn new_worker(url: &Url, page: Option<&Url>, holder: u64) {
    let from = match url.scheme() {
        "http" | "https" => url,
        "blob" => page.unwrap_or(url),
        // What came out of the address itself is of no origin, and keeps nothing.
        _ => return,
    };
    // It keeps things where whoever made it does.
    let held = all().clients.get(&holder).map(|c| c.key.clone());
    let Some(key) = held.or_else(|| key(from, crate::sandbox::standing().top.as_ref())).filter(|_| !crate::sandbox::opaque()) else { return };
    let ear = number();
    let given = ARRIVING.with(|a| a.borrow_mut().take());
    all().ears.insert(ear, Ear { key: key.clone(), tx: loads::sender(), wake: None, visible: false });
    HERE.with(|h| *h.borrow_mut() = Here { ear, woken: false, key, clients: HashMap::default() });
    // A script without an address of its own has the service worker of who made it.
    let inherits = (from != url).then_some(holder);
    enter(0, url, given, "worker", "none", inherits);
}

/// A document is there: it becomes a client, the one that was made when a worker answered for it if there is one.
fn enter(doc: usize, url: &Url, given: Option<String>, kind: &'static str, frame: &'static str, inherits: Option<u64>) {
    HERE.with(|h| {
        let mut h = h.borrow_mut();
        if h.ear == 0 {
            return;
        }
        let mut a = all();
        let known = given.and_then(|g| a.clients.iter().find(|c| c.1.uuid == g && c.1.key == h.key && c.1.ear == 0).map(|c| *c.0));
        let id = known.unwrap_or_else(number);
        let controller = match inherits {
            Some(from) => a.clients.get(&from).and_then(|c| c.controller),
            None if known.is_some() => a.clients.get(&id).and_then(|c| c.controller),
            None if any() => a.matched(&h.key, url).and_then(|r| a.regs[&r].active),
            None => None,
        };
        let (uuid, without) = a.clients.get(&id).map_or_else(|| (uuid(), false), |c| (c.uuid.clone(), c.without));
        a.clients.insert(id, Client { uuid: uuid.clone(), key: h.key.clone(), url: url.to_string(), kind, frame, controller, ear: h.ear, without, made: Instant::now() });
        let waiting: Vec<(String, u64, u64)> = a.awaited.extract_if(.., |w| w.0 == uuid).collect();
        for (_, ear, n) in waiting {
            let v = client_json(&a, id);
            a.answer(Some((ear, n)), Ok(v));
        }
        // Pages that never became one: they could not be shown, or were not wanted any more.
        a.clients.retain(|_, c| c.ear != 0 || c.made.elapsed() < Duration::from_secs(120));
        if let Some(old) = h.clients.insert(doc, id) {
            leave(&mut a, old);
        }
        // Now that it is used, its script is looked at again, a little later.
        if let (Some(w), "window", None) = (controller, kind, inherits) {
            let reg = a.workers.get(&w).map(|w| w.reg);
            if let Some(r) = reg.and_then(|r| a.regs.get(&r)).filter(|r| !r.gone) {
                let job = Job { what: What::Look, key: r.key.clone(), scope: r.scope.clone(), asker: None, page: None, top: a.workers[&w].top.clone() };
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_secs(1));
                    schedule(&mut all(), job);
                });
            }
        }
    });
}

/// The document of a frame of the same origin.
pub fn frame_doc(doc: usize, url: Option<&Url>, given: Option<String>, holder: usize) {
    match url.filter(|u| matches!(u.scheme(), "http" | "https")) {
        Some(u) => enter(doc, u, given, "window", "nested", None),
        None => {
            let from = of_doc(holder);
            if let Ok(u) = Url::parse("about:blank") {
                enter(doc, &u, None, "window", "nested", Some(from));
            }
        }
    }
}

/// Is a frame held apart from its origin, by itself or by one that it is in?
pub fn apart(dom: &crate::dom::Dom, frame: usize) -> bool {
    let holder = HERE.with(|h| h.borrow().clients.get(&dom.top(frame)).copied());
    crate::apart::denied(dom, frame).has(crate::sandbox::Flags::ORIGIN) || holder.is_some_and(|c| all().clients.get(&c).is_some_and(|c| c.key.is_empty()))
}

/// The document of a frame that is held apart: no service worker has to do with it.
pub fn apart_doc(doc: usize) {
    let Ok(nowhere) = Url::parse("about:blank") else { return };
    enter(doc, &nowhere, None, "window", "nested", None);
    let mut a = all();
    if let Some(c) = HERE.with(|h| h.borrow().clients.get(&doc).copied()).and_then(|c| a.clients.get_mut(&c)) {
        (c.key, c.controller, c.without) = (String::new(), None, true);
    }
}

pub fn drop_frame(doc: usize) {
    HERE.with(|h| {
        if let Some(c) = h.borrow_mut().clients.remove(&doc) {
            leave(&mut all(), c);
        }
    });
}

/// The client that a document of this thread is.
pub fn of_doc(doc: usize) -> u64 {
    HERE.with(|h| {
        let h = h.borrow();
        h.clients.get(&doc).or_else(|| h.clients.get(&0)).copied().unwrap_or(0)
    })
}

/// The client that is asking for something, while the document it is for is being worked on.
pub fn here() -> u64 {
    if !any() { 0 } else { of_doc(crate::csp::current()) }
}

/// The client that is making a worker.
pub fn holder() -> u64 {
    of_doc(crate::csp::current())
}

/// What the caches of the page, or worker, on this thread are kept under.
pub fn my_key() -> Option<String> {
    let at = AT.with(|w| w.borrow().as_ref().map(|w| w.worker));
    match at {
        Some(w) => all().workers.get(&w).map(|w| w.key.clone()),
        None => Some(HERE.with(|h| h.borrow().key.clone())).filter(|k| !k.is_empty()),
    }
}

/// Have ports gone between the page on this thread and a service worker? What they say comes by itself.
pub fn talks() -> bool {
    TALKS.with(|t| t.get())
}

pub fn visible(on: bool) {
    HERE.with(|h| {
        let ear = h.borrow().ear;
        if ear != 0 {
            if let Some(e) = all().ears.get_mut(&ear) {
                e.visible = on;
            }
        }
    });
}

/// Is something going on that the page on this thread may hear of?
pub fn busy() -> bool {
    HERE.with(|h| {
        let h = h.borrow();
        h.ear != 0 && !h.woken && any_or_jobs() && !all().settled(&h.key)
    })
}

fn any_or_jobs() -> bool {
    ANY.load(Ordering::Relaxed) || ASKED.load(Ordering::Relaxed)
}
/// Somebody has asked for something to be registered.
static ASKED: AtomicBool = AtomicBool::new(false);

fn client_json(a: &All, id: u64) -> Value {
    a.clients.get(&id).map_or(Value::Null, |c| {
        let shown = c.kind == "window" && a.ears.get(&c.ear).is_some_and(|e| e.visible);
        json!({ "id": c.uuid, "url": c.url, "type": c.kind, "frame": c.frame, "visible": shown, "focused": shown && c.frame == "top-level" })
    })
}

// ───────────────────────────── answering for the network ─────────────────────────────

/// A request, as a service worker is told of it.
pub struct Ask<'a> {
    pub url: &'a Url,
    pub method: &'a str,
    pub headers: &'a [(String, String)],
    pub body: Option<&'a [u8]>,
    pub mode: &'a str,
    pub credentials: &'a str,
    /// What it is for: "document", "script", "image" and so on, or nothing.
    pub dest: &'a str,
    pub redirect: Redirect,
    pub referrer: String,
    pub reload: bool,
}

/// What came of asking a service worker.
pub enum Got {
    /// It has nothing to do with it: the network is asked.
    Pass,
    Response(Resource),
    Failed(String),
}

/// Would a service worker be asked for the page at this address?
pub fn answers(url: &Url, top: Option<&Url>) -> bool {
    any() && key(url, top).is_some_and(|k| {
        let mut a = all();
        a.matched(&k, url).is_some_and(|r| a.regs[&r].active.is_some())
    })
}

/// A page, or a worker, is asked for: the service worker in whose scope it is may answer.
/// Answers also which client the page is to become.
pub fn navigate(net: &Net, ask: &Ask) -> (Got, Option<String>) {
    if !any() {
        return (Got::Pass, None);
    }
    let Some(key) = key(ask.url, net.top.as_ref()) else { return (Got::Pass, None) };
    let (worker, uuid, preload) = {
        let mut a = all();
        let Some(reg) = a.matched(&key, ask.url) else { return (Got::Pass, None) };
        let Some(w) = a.regs[&reg].active else { return (Got::Pass, None) };
        let uuid = uuid();
        let (kind, frame) = if ask.dest == "worker" { ("worker", "none") } else { ("window", if net.top.is_some() { "nested" } else { "top-level" }) };
        a.clients.insert(number(), Client { uuid: uuid.clone(), key: key.clone(), url: ask.url.to_string(), kind, frame, controller: Some(w), ear: 0, without: false, made: Instant::now() });
        let preload = a.regs[&reg].preload.clone();
        (w, uuid, (preload.0 && ask.method == "GET" && ask.dest != "worker").then_some(preload.1))
    };
    let got = match ask_worker(worker, if net.client != 0 { net.client } else { here() }, Some(&uuid), ask, preload, net) {
        // The page is where it was asked for, whatever the worker answered with.
        Got::Response(mut r) => {
            // Where it leads is said from where it came, all the same.
            let from = std::mem::replace(&mut r.url, ask.url.clone());
            if let Some(h) = r.headers.iter_mut().find(|h| h.0 == "location") {
                h.1 = from.join(&h.1).map_or_else(|_| h.1.clone(), Url::into);
            }
            Got::Response(r)
        }
        other => other,
    };
    (got, Some(uuid))
}

/// The number of a client by its name.
pub fn client_of(uuid: &str) -> u64 {
    all().clients.iter().find(|c| c.1.uuid == uuid).map_or(0, |c| *c.0)
}

/// No page comes of the client that was made for one.
pub fn not_wanted(uuid: &str) {
    let mut a = all();
    let id = a.clients.iter().find(|c| c.1.uuid == uuid && c.1.ear == 0).map(|c| *c.0);
    id.into_iter().for_each(|c| leave(&mut a, c));
}

/// A client asks for something: its service worker may answer.
pub fn intercept(client: u64, ask: &Ask) -> Got {
    if client == 0 {
        return Got::Pass;
    }
    let worker = all().clients.get(&client).filter(|c| !c.without).and_then(|c| c.controller);
    match worker {
        Some(w) => ask_worker(w, client, None, ask, None, &Net::default()),
        None => Got::Pass,
    }
}

/// What a worker says next, unless whoever waits for it is stopped.
fn hear(rx: &Receiver<Told>, most: Duration) -> Result<Told, RecvTimeoutError> {
    let until = Instant::now() + most;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left.min(Duration::from_millis(50))) {
            Err(RecvTimeoutError::Timeout) if crate::halt::over() => return Ok(Told::Failed("the load was stopped".into())),
            Err(RecvTimeoutError::Timeout) if !left.is_zero() => {}
            got => return got,
        }
    }
}

fn ask_worker(worker: u64, client: u64, resulting: Option<&str>, ask: &Ask, preload: Option<String>, net: &Net) -> Got {
    let page = resulting.is_some();
    let (tx, rx) = channel();
    let event = {
        let mut a = all();
        // What it has to do to take over comes first.
        let until = Instant::now() + LONGEST.min(PROMISE);
        while a.workers.get(&worker).is_some_and(|w| w.state == State::Activating) {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Got::Pass;
            }
            if crate::halt::over() {
                return Got::Failed("the load was stopped".into());
            }
            a = CHANGED.wait_timeout(a, left.min(Duration::from_millis(50))).unwrap_or_else(|e| e.into_inner()).0;
        }
        if !a.workers.get(&worker).is_some_and(|w| w.fetches && matches!(w.state, State::Activated | State::Redundant)) {
            return Got::Pass;
        }
        let from = a.clients.get(&client).filter(|c| c.key == a.workers[&worker].key).map_or("", |c| c.uuid.as_str()).to_string();
        let mut url = ask.url.clone();
        url.set_fragment(None);
        let what = json!({
            "type": "fetch", "url": url.as_str(), "hash": ask.url.fragment(), "method": ask.method, "headers": ask.headers, "mode": ask.mode, "credentials": ask.credentials, "dest": ask.dest,
            "redirect": ask.redirect.name(), "referrer": ask.referrer, "client": if page && ask.dest != "worker" { String::new() } else { from }, "resulting": resulting.unwrap_or(""), "reload": ask.reload, "body": ask.body.is_some(), "preload": preload.is_some(),
        });
        let Some(id) = send_event(&mut a, worker, what, ask.body.map(<[u8]>::to_vec).into_iter().collect(), Some(tx)) else { return Got::Pass };
        id
    };
    if let Some(says) = preload {
        fetch_ahead(worker, event, says, ask, net);
    }
    // First it has to look at the event at all.
    let will = loop {
        match hear(&rx, HANG) {
            Ok(Told::Seen(will)) => break will,
            Ok(Told::Done(_)) => break false,
            Ok(Told::Response(r)) => return Got::Response(*r),
            Ok(Told::Failed(e)) => return Got::Failed(e),
            // It has ended: what it was asked is asked of the network.
            Err(RecvTimeoutError::Disconnected) => return Got::Pass,
            Err(RecvTimeoutError::Timeout) => {
                eprintln!("a service worker does not answer, and is ended: {}", ask.url);
                let mut a = all();
                a.end(worker);
                if let Some(c) = a.clients.get_mut(&client) {
                    c.without = true;
                }
                if let Some(c) = a.clients.values_mut().find(|c| Some(c.uuid.as_str()) == resulting) {
                    c.without = true;
                }
                return Got::Pass;
            }
        }
    };
    if !will {
        return Got::Pass;
    }
    let until = Instant::now() + PROMISE;
    loop {
        match hear(&rx, until.saturating_duration_since(Instant::now())) {
            Ok(Told::Response(r)) => return vet(*r, ask),
            Ok(Told::Failed(e)) => return Got::Failed(e),
            Ok(_) => {}
            // A page is shown whatever its worker does.
            Err(_) if page => return Got::Pass,
            Err(_) => return Got::Failed("the service worker did not answer".into()),
        }
    }
}

/// May this response be given for that request? (Fetch, HTTP fetch, step 4.)
fn vet(mut r: Resource, ask: &Ask) -> Got {
    let kind = aside(&r, ":type").unwrap_or("default").to_string();
    let wrong = match kind.as_str() {
        "error" => Some("the service worker answered with an error"),
        "cors" if ask.mode == "same-origin" => Some("the service worker answered with the response of another origin"),
        "opaque" if ask.mode != "no-cors" => Some("the service worker answered with a response that nobody may see"),
        "opaqueredirect" if ask.redirect != Redirect::Manual => Some("the service worker answered with one that leads elsewhere"),
        _ if aside(&r, ":redirected").is_some() && ask.redirect != Redirect::Follow => Some("the service worker answered with one that came from elsewhere"),
        _ => None,
    };
    if let Some(w) = wrong {
        return Got::Failed(w.into());
    }
    // One that nobody may look at keeps the address that says whose it is.
    if aside(&r, ":from").is_none() && !kind.starts_with("opaque") {
        r.url = ask.url.clone();
    }
    Got::Response(r)
}

/// Ask the network for a page while its worker starts (navigation preload).
fn fetch_ahead(worker: u64, event: u64, says: String, ask: &Ask, net: &Net) {
    let mut net = Net { top: net.top.clone(), sender: net.sender.clone(), again: net.again, redirect: Redirect::Manual, client: 0, bypass: true, ..Net::default() };
    let (url, mut headers) = (ask.url.clone(), ask.headers.to_vec());
    headers.push(("Service-Worker-Navigation-Preload".into(), says));
    std::thread::spawn(move || {
        let got = net.request(&url, "GET", &headers, None).map(|r| if matches!(r.status, 301 | 302 | 303 | 307 | 308) { hide(r, "opaqueredirect") } else { r });
        let a = all();
        let Some(w) = a.workers.get(&worker).and_then(|w| w.run.as_ref()) else { return };
        let (what, body) = match got {
            Ok(r) => (json!({ "k": "ahead", "id": event, "r": [r.status, r.content_type, null_text(), r.url.as_str(), Value::from(json!(r.headers).to_string())] }), vec![r.bytes]),
            Err(e) => (json!({ "k": "ahead", "id": event, "e": e }), Vec::new()),
        };
        let _ = w.tx.send(Sent::Service((what.to_string(), body)));
    });
}

fn null_text() -> Value {
    Value::from("")
}

// ───────────────────────────── responses that scripts may not see ─────────────────────────────

struct Hidden {
    r: Resource,
    kind: String,
    made: Instant,
    /// A page has it, and lets go of it when it goes away.
    minded: AtomicBool,
}

static HIDDEN: LazyLock<Mutex<HashMap<u64, Arc<Hidden>>>> = LazyLock::new(Mutex::default);

fn hidden() -> MutexGuard<'static, HashMap<u64, Arc<Hidden>>> {
    HIDDEN.lock().unwrap_or_else(|e| e.into_inner())
}

/// Those of this thread's page, in order: they go with it, and the oldest when there are too many.
#[derive(Default)]
struct Hides(VecDeque<(u64, usize)>, usize);

impl Drop for Hides {
    fn drop(&mut self) {
        let mut h = hidden();
        self.0.iter().for_each(|i| drop(h.remove(&i.0)));
    }
}

thread_local! {
    static HIDES: RefCell<Hides> = RefCell::default();
}

/// Put a response of another origin away, and give the script one that says nothing of it.
pub fn hide(r: Resource, kind: &str) -> Resource {
    let id = number();
    let out = Resource { bytes: Vec::new(), content_type: String::new(), url: r.url.clone(), status: 0, headers: vec![(":type".into(), kind.into()), (":hidden".into(), id.to_string())] };
    let mut h = hidden();
    // Those that never got to a page: it had gone.
    h.retain(|_, h| h.minded.load(Ordering::Relaxed) || h.made.elapsed() < Duration::from_secs(60));
    h.insert(id, Arc::new(Hidden { r, kind: kind.into(), made: Instant::now(), minded: AtomicBool::new(false) }));
    out
}

/// A response that was put away comes to the page of this thread, and goes with it.
pub fn mind(r: &Resource) {
    let Some(id) = aside(r, ":hidden").and_then(|i| i.parse::<u64>().ok()) else { return };
    let size = hidden().get(&id).map_or(0, |h| {
        h.minded.store(true, Ordering::Relaxed);
        h.r.bytes.len()
    });
    HIDES.with(|h| {
        let mut h = h.borrow_mut();
        h.0.push_back((id, size));
        h.1 += size;
        while h.0.len() > 1 && (h.1 > 128 << 20 || h.0.len() > 2000) {
            if let Some((old, n)) = h.0.pop_front() {
                h.1 -= n;
                hidden().remove(&old);
            }
        }
    });
}

/// The response that was put away under a number, and what kind it is. Only the thread that was
/// given the number can ask.
pub fn reveal(id: u64) -> Option<(Resource, String)> {
    HIDES.with(|h| h.borrow().0.iter().any(|h| h.0 == id)).then_some(())?;
    let h = hidden().get(&id).cloned()?;
    Some((Resource { bytes: h.r.bytes.clone(), content_type: h.r.content_type.clone(), url: h.r.url.clone(), status: h.r.status, headers: h.r.headers.clone() }, h.kind.clone()))
}

/// Nothing of the old page of this thread is needed any more.
pub fn forget_hidden() {
    let old = HIDES.with(|h| std::mem::take(&mut *h.borrow_mut()));
    drop(old);
}

// ───────────────────────────── what scripts ask ─────────────────────────────

/// Who a script asks as.
pub struct Who<'a> {
    pub url: &'a Url,
    pub top: Option<&'a Url>,
}

fn refused(name: &str, why: impl Into<String>) -> Option<Value> {
    Some(json!({ "e": [name, why.into()] }))
}

/// Something `service.js` asks for. What is not known at once is told later, under the number given.
pub fn op(what: &str, v: &Value, buffers: Vec<Vec<u8>>, who: &Who) -> Option<Value> {
    let int = |i: usize| v[i].as_u64().unwrap_or(0);
    let text = |i: usize| v[i].as_str().unwrap_or("");
    let at = AT.with(|w| w.borrow().as_ref().map(|w| (w.worker, w.turn)));
    let ear = at.map_or_else(|| HERE.with(|h| h.borrow().ear), |w| w.1);
    let key = match at {
        Some(w) => all().workers.get(&w.0)?.key.clone(),
        None => HERE.with(|h| h.borrow().key.clone()),
    };
    if key.is_empty() {
        return refused("SecurityError", "Service workers are for pages that came over a secure connection");
    }
    // A registration is only for the origin it is of.
    let own = |a: &All, id: u64| a.regs.get(&id).is_some_and(|r| r.key == key);
    match what {
        "register" => {
            let (n, script, scope) = (int(0), Url::parse(text(1)).ok()?, Url::parse(text(2)).ok()?);
            if script.origin() != who.url.origin() || scope.origin() != who.url.origin() {
                return refused("SecurityError", "A service worker's script and scope have to be of the page's origin");
            }
            if !crate::csp::allows(crate::csp::Kind::Worker, &script) {
                return refused("SecurityError", "The page's content security policy does not allow this worker");
            }
            ASKED.store(true, Ordering::Relaxed);
            let job = Job { what: What::Register { script, module: v[3] == true, via: Via::parse(text(4)) }, key, scope, asker: Some((ear, n)), page: Some(who.url.clone()), top: who.top.cloned() };
            schedule(&mut all(), job);
            None
        }
        "update" | "unregister" => {
            let mut a = all();
            let (n, id) = (int(0), int(1));
            if !own(&a, id) || (a.regs[&id].gone && what == "update") {
                a.answer(Some((ear, n)), if what == "update" { Err(("TypeError", "There is nothing registered to update".into())) } else { Ok(false.into()) });
                return None;
            }
            if let Some((w, _)) = at.filter(|_| what == "update") {
                if a.workers.get(&w).is_some_and(|w| w.state == State::Installing || w.state == State::Parsed) {
                    return refused("InvalidStateError", "It cannot be updated while it is being installed");
                }
            }
            let top = a.regs[&id].newest().and_then(|w| a.workers.get(&w)).and_then(|w| w.top.clone());
            let job = Job { what: if what == "update" { What::Update } else { What::Unregister }, key, scope: a.regs[&id].scope.clone(), asker: Some((ear, n)), page: Some(who.url.clone()), top };
            schedule(&mut a, job);
            None
        }
        "match" => {
            let url = Url::parse(text(0)).ok()?;
            if url.origin() != who.url.origin() {
                return refused("SecurityError", "That is an address of another origin");
            }
            let mut a = all();
            let id = a.matched(&key, &url)?;
            Some(a.reg_json(id))
        }
        "list" => {
            let mut a = all();
            a.know(&key);
            Some(a.of(&key).into_iter().map(|r| a.reg_json(r)).collect())
        }
        "controller" => {
            let a = all();
            let c = a.clients.get(&of_doc(int(0) as usize))?;
            Some(json!([c.uuid, a.worker_json(c.controller)]))
        }
        // [worker, document, text of the message]
        "post" => {
            if text(2).contains("[\"p\",") {
                TALKS.with(|t| t.set(true));
            }
            let mut a = all();
            let w = int(0);
            if a.workers.get(&w).is_none_or(|x| x.key != key || x.state == State::Redundant && x.run.is_none()) {
                return None;
            }
            let from = match at {
                Some(me) => json!({ "worker": a.worker_json(Some(me.0)) }),
                None => json!({ "client": client_json(&a, of_doc(int(1) as usize)) }),
            };
            send_event(&mut a, w, json!({ "type": "message", "text": text(2), "from": from, "origin": crate::js::origin_text(who.url) }), buffers, None);
            None
        }
        "preload" => {
            let mut a = all();
            let id = int(0);
            if !own(&a, id) || a.regs[&id].active.is_none() {
                return refused("InvalidStateError", "There is no active worker");
            }
            let r = a.regs.get_mut(&id)?;
            if let Some(on) = v[1].as_bool() {
                r.preload.0 = on;
            }
            if let Some(t) = v[2].as_str() {
                r.preload.1 = t.to_string();
            }
            let out = json!([r.preload.0, r.preload.1]);
            if !v[1].is_null() || !v[2].is_null() {
                a.keep(&key);
            }
            Some(out)
        }
        _ => at.and_then(|(me, _)| by_worker(what, v, buffers, me, ear, &key)),
    }
}

/// What only a service worker can ask for.
fn by_worker(what: &str, v: &Value, mut buffers: Vec<Vec<u8>>, me: u64, ear: u64, key: &str) -> Option<Value> {
    let int = |i: usize| v[i].as_u64().unwrap_or(0);
    let text = |i: usize| v[i].as_str().unwrap_or("");
    let tell = |id: u64, told: Told| {
        let a = all();
        // Only of the events it was sent itself.
        if let Some(tx) = a.events.get(&id).filter(|e| e.worker == me).and_then(|e| e.tx.as_ref()) {
            let _ = tx.send(told);
        }
    };
    match what {
        "ran" => {
            let first = AT.with(|w| w.borrow_mut().as_mut().and_then(|w| w.first.take()));
            if let Some(tx) = first {
                let _ = tx.send(if v[0] == true { Ok(v[1] == true) } else { Err(text(2).to_string()) });
            } else if v[0] != true {
                all().end(me);
            }
            None
        }
        "seen" => {
            tell(int(0), Told::Seen(v[1] == true));
            None
        }
        "failed" => {
            tell(int(0), Told::Failed(text(1).to_string()));
            None
        }
        // [event, number of one put away, status, its text, type, from, redirected, headers], body
        "respond" => {
            // Of one that was put away, what it is is known here, and not from the script.
            let (mut r, kind) = match v[1].as_u64() {
                Some(id) => reveal(id)?,
                None => {
                    let headers: Vec<(String, String)> = serde_json::from_value(v[7].clone()).unwrap_or_default();
                    let kind = headers.iter().find(|h| h.0 == "content-type").map_or(String::new(), |h| h.1.to_ascii_lowercase());
                    let url = Url::parse(text(5)).or_else(|_| Url::parse("about:blank")).ok()?;
                    (Resource { bytes: buffers.pop().unwrap_or_default(), content_type: kind, url, status: int(2) as u16, headers }, text(4).to_string())
                }
            };
            r.headers.retain(|h| !h.0.starts_with(':'));
            r.headers.push((":type".into(), kind));
            if !text(3).is_empty() {
                r.headers.push((":status-text".into(), text(3).to_string()));
            }
            if !text(5).is_empty() {
                r.headers.push((":from".into(), text(5).to_string()));
            }
            if v[6] == true {
                r.headers.push((":redirected".into(), "1".into()));
            }
            tell(int(0), Told::Response(Box::new(r)));
            None
        }
        "done" => {
            let mut a = all();
            if a.events.get(&int(0)).is_some_and(|e| e.worker == me) {
                event_done(&mut a, int(0), v[1] == true);
                let gone = a.workers.get(&me).map(|w| w.reg);
                gone.into_iter().for_each(|r| clear_if_unused(&mut a, r));
            }
            None
        }
        "me" => {
            let a = all();
            let w = a.workers.get(&me)?;
            Some(json!({ "worker": a.worker_json(Some(me)), "reg": a.reg_json(w.reg) }))
        }
        "skip" => {
            let mut a = all();
            let w = a.workers.get_mut(&me)?;
            w.skip = true;
            let reg = w.reg;
            // The worker before it may be in the middle of something; it is not asked for more.
            if let Some(o) = a.regs.get(&reg).filter(|r| r.waiting == Some(me)).and_then(|r| r.active) {
                a.events.retain(|_, e| e.worker != o || e.tx.is_some());
            }
            try_activate(&mut a, reg);
            a.answer(Some((ear, int(0))), Ok(Value::Null));
            None
        }
        "claim" => {
            let mut a = all();
            let w = a.workers.get(&me)?;
            let reg = w.reg;
            if !matches!(w.state, State::Activating | State::Activated) {
                a.answer(Some((ear, int(0))), Err(("InvalidStateError", "Only an active worker can claim clients".into())));
                return None;
            }
            for id in a.clients.iter().filter(|c| c.1.key == key && c.1.ear != 0).map(|c| *c.0).collect::<Vec<_>>() {
                let c = &a.clients[&id];
                let Some(url) = Url::parse(&c.url).ok().filter(|_| c.controller != Some(me)) else { continue };
                if a.matched(key, &url) == Some(reg) {
                    let before = a.clients[&id].controller.and_then(|w| a.workers.get(&w)).map(|w| w.reg);
                    control(&mut a, id, Some(me));
                    before.into_iter().for_each(|r| {
                        clear_if_unused(&mut a, r);
                        try_activate(&mut a, r);
                    });
                }
            }
            a.answer(Some((ear, int(0))), Ok(Value::Null));
            None
        }
        // [also those it does not control, type]
        "clients" => {
            let a = all();
            let found = a.clients.iter().filter(|(_, c)| c.key == key && c.ear != 0 && (v[0] == true || c.controller == Some(me)) && (text(1) == "all" || text(1) == c.kind));
            Some(found.map(|c| client_json(&a, *c.0)).collect())
        }
        "client" => {
            let mut a = all();
            let found = a.clients.iter().find(|(_, c)| c.key == key && c.uuid == text(1)).map(|c| (*c.0, c.1.ear));
            match found {
                Some((_, 0)) => a.awaited.push((text(1).to_string(), ear, int(0))),
                Some((id, _)) => a.answer(Some((ear, int(0))), Ok(client_json(&a, id))),
                None => a.answer(Some((ear, int(0))), Ok(Value::Null)),
            }
            None
        }
        // [client, text of the message]
        "tell" => {
            let a = all();
            let c = a.clients.values().find(|c| c.key == key && c.uuid == text(0))?;
            a.tell(c.ear, json!({ "k": "msg", "c": c.uuid, "w": a.worker_json(Some(me)), "t": text(1), "o": key.split(" in ").next() }), buffers);
            None
        }
        _ => None,
    }
}

/// Forget what is known of an origin, as when the browser is closed, but not what is on the disk.
#[cfg(test)]
pub fn forget(key: &str) {
    let mut a = all();
    let workers: Vec<u64> = a.workers.iter().filter(|w| w.1.key == key).map(|w| *w.0).collect();
    for w in workers {
        a.end(w);
        a.workers.remove(&w);
    }
    a.regs.retain(|_, r| r.key != key);
    a.read.remove(key);
}

/// Is anything of an origin on the disk?
#[cfg(test)]
pub fn kept(key: &str) -> bool {
    home_of(key).is_some_and(|h| h.join("service").join(crate::hoard::digest(key)).exists())
}
