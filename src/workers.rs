//! Web Workers: scripts on threads of their own, each with an engine of its own. What they and
//! the page tell each other goes through the channels of `loads`; `workers.js` has the objects.

use crate::js::Js;
use crate::loads::{self, Note, Sent};
use crate::map::HashMap;
use crate::net::{Credentials, Mode, Net, decode_text};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;
use url::Url;

/// A value as text, and the buffers it holds.
pub type Message = (String, Vec<Vec<u8>>);

/// A worker as the thread that made it knows it. It ends when this is dropped.
pub struct Handle {
    pub tx: Sender<Sent>,
    pub key: u64,
    stop: Arc<AtomicBool>,
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.tx.send(Sent::Stop);
    }
}

/// The way from a worker to the thread that made it.
pub struct Up {
    /// Its number there, and one that no other worker has.
    pub id: u32,
    pub key: u64,
    pub tx: Sender<Sent>,
    /// Messages taken since the last word that all were seen to.
    pub taken: usize,
    pub closing: bool,
}

/// What a worker is started with.
pub struct Order {
    pub url: Url,
    pub module: bool,
    pub name: String,
    /// The page or worker that asks for it.
    pub page: Option<Url>,
    /// The page or worker as service workers know it.
    pub holder: u64,
    /// What it is held to, which the worker is too.
    pub standing: crate::sandbox::Standing,
}

/// May a page start a worker from this address?
pub fn allowed(url: &Url, page: Option<&Url>) -> bool {
    url.scheme() == "data" || page.is_some_and(|p| crate::sandbox::own(p, url) || (p.scheme() == "file" && url.scheme() == "file") || own_blob(url, crate::sandbox::origin(p)))
}

pub fn start(order: Order, up: Up, tx: Sender<Sent>, rx: Receiver<Sent>) -> Handle {
    let stop = Arc::new(AtomicBool::new(false));
    let (stopped, own) = (stop.clone(), tx.clone());
    let (id, key, back) = (up.id, up.key, up.tx.clone());
    let run = move || {
        // However it ends, those who wait for it are told.
        struct Ends(u32, Sender<Sent>);
        impl Drop for Ends {
            fn drop(&mut self) {
                let _ = self.1.send(Sent::Worker(self.0, Note::Closed));
            }
        }
        let _ends = Ends(id, back);
        loads::become_worker(up, own, rx);
        run(order, stopped);
    };
    if let Err(e) = std::thread::Builder::new().name("worker".into()).stack_size(64 << 20).spawn(run) {
        eprintln!("error: no thread for a worker: {e}");
    }
    Handle { tx, key, stop }
}

fn run(order: Order, stop: Arc<AtomicBool>) {
    let Order { url, module, name, page, holder, standing } = order;
    crate::sandbox::stand(standing.clone());
    let mut net = Net { page, top: standing.top, opaque: standing.opaque, client: holder, dest: "worker", ..Net::default() };
    let far = matches!(url.scheme(), "http" | "https");
    let mut ask = || net.for_script(&url, "GET", &[], None, Mode::SameOrigin, Credentials::SameOrigin);
    let got = if far { crate::js::meanwhile(ask) } else { ask() }.ok().filter(|r| r.status < 400);
    let Some(got) = got else {
        loads::up(|u| Note::Error(serde_json::json!({ "message": format!("The script of the worker could not be loaded: {url}") }).to_string()).to(u));
        return;
    };
    let code = decode_text(&got.bytes, &got.content_type);
    net.client = 0;
    // Its own requests are those of its script, unless that has no address of its own.
    if matches!(got.url.scheme(), "http" | "https") {
        net.page = Some(got.url.clone());
    }
    crate::service::arriving(Some(&got));
    let base = got.url;
    crate::service::new_worker(&base, net.page.as_ref(), holder);
    let (mut dom, mut fonts) = (crate::dom::Dom::new(), crate::font::Fonts::new());
    let mut js = Js::next();
    js.stop_when(stop.clone());
    js.enter(&mut dom, &mut net, &mut fonts, &base, (0.0, 0.0), |js| js.be_worker(&name, base.as_str(), &code, module));
    while !stop.load(Ordering::Relaxed) && !loads::up(|u| u.closing).unwrap_or(true) {
        let (next, _) = js.enter(&mut dom, &mut net, &mut fonts, &base, (0.0, 0.0), |js| js.pump());
        // Everything asked of it is done, or as good as.
        if loads::busy() != 2 && next.is_none_or(|ms| ms > 250.0) {
            loads::up(|u| Note::Idle(std::mem::take(&mut u.taken)).to(u));
        }
        loads::wait(next.map_or(Duration::from_secs(3600), |ms| Duration::from_secs_f64(ms / 1000.0)));
    }
}

impl Note {
    pub fn to(self, up: &Up) {
        let _ = up.tx.send(Sent::Worker(up.id, self));
    }
}

// ───────────────────────────── ports ─────────────────────────────

/// Where a port is.
enum Place {
    /// With a thread, and the key and number of the worker that this is, if it is one.
    At(Sender<Sent>, Option<(u64, u32)>),
    /// On its way to another thread, with what has been said to it since.
    Between(Vec<Message>),
}

static PORTS: LazyLock<Mutex<HashMap<u64, Place>>> = LazyLock::new(Mutex::default);
static NEXT: AtomicU64 = AtomicU64::new(1);

pub fn number() -> u64 {
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Two ports that lead to each other, by number.
pub fn port_pair() -> (u64, u64) {
    let a = NEXT.fetch_add(2, Ordering::Relaxed);
    let mut p = PORTS.lock().unwrap();
    p.insert(a, Place::Between(Vec::new()));
    p.insert(a + 1, Place::Between(Vec::new()));
    (a, a + 1)
}

pub fn port_here(id: u64, tx: Sender<Sent>, who: Option<(u64, u32)>) {
    if let Some(Place::Between(said)) = PORTS.lock().unwrap().insert(id, Place::At(tx.clone(), who)) {
        for m in said {
            let _ = tx.send(Sent::Port(id, m));
        }
    }
}

pub fn port_leaves(id: u64, closed: bool) {
    let mut p = PORTS.lock().unwrap();
    if closed {
        p.remove(&id);
    } else {
        p.insert(id, Place::Between(Vec::new()));
    }
}

/// Answers which worker it went to, if it was one.
pub fn port_say(id: u64, m: Message) -> Option<(u64, u32)> {
    match PORTS.lock().unwrap().get_mut(&id)? {
        Place::At(tx, who) => tx.send(Sent::Port(id, m)).ok().and(*who),
        Place::Between(said) => {
            said.push(m);
            None
        }
    }
}

// ───────────────────────────── blob: addresses ─────────────────────────────

type Held = (String, Arc<[u8]>);
static BLOBS: LazyLock<Mutex<HashMap<String, Held>>> = LazyLock::new(Mutex::default);

fn bare(url: &str) -> &str {
    url.split('#').next().unwrap_or(url)
}

pub fn blob_put(url: &str, kind: String, bytes: Vec<u8>) {
    BLOBS.lock().unwrap().insert(url.to_string(), (kind, bytes.into()));
}

pub fn blob_drop(url: &str) {
    BLOBS.lock().unwrap().remove(bare(url));
}

pub fn blob(url: &str) -> Option<Held> {
    BLOBS.lock().unwrap().get(bare(url)).cloned()
}

/// Was the blob: address made by a page of this origin?
pub fn own_blob(url: &Url, origin: String) -> bool {
    url.scheme() == "blob" && url.path().rsplit_once('/').is_some_and(|p| p.0 == origin)
}
