//! Requests that go on while the page does: a page thread hands them to a few workers and picks
//! up what has arrived when it has a moment. Images are decoded on the workers too.

use crate::css::Len;
use crate::dom::{Dom, NodeId};
use crate::layout::Image;
use crate::net::{Credentials, Mode, Net, Resource};
use crate::socket::{Said, Say};
use crate::workers::{Handle, Message, Order, Up};
use std::cell::RefCell;
use crate::map::{HashMap, HashSet};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use url::Url;

struct Job {
    url: Url,
    method: String,
    headers: Vec<(String, String)>,
    body: Option<Vec<u8>>,
    /// Already fetched, for an image that only has to be decoded.
    warm: Option<Resource>,
    /// The page it is for, and the outermost one if that is in a frame of another origin.
    page: Option<Url>,
    top: Option<Url>,
    opaque: bool,
    /// How much of the page's address the server is told.
    refer: crate::net::Referrer,
    /// The page as service workers know it.
    client: u64,
    how: How,
    what: What,
    /// What it is broken off with. None for what outlives the page.
    halt: Option<crate::halt::Halt>,
}

/// What else a script says of a request.
#[derive(Clone, Copy, Default)]
pub struct How {
    pub dest: &'static str,
    pub redirect: crate::net::Redirect,
    /// Ask the server even if the cache holds an answer.
    pub again: bool,
    /// It is to reach the server even if the page is left (`keepalive`).
    pub lasts: bool,
}

enum What {
    /// A script's request, by number.
    Data(u32, Mode, Credentials),
    /// An image, by its key in the cache, with its density.
    Image(String, f32, Option<Credentials>),
}

pub enum Arrival {
    Socket(u32, Said),
    Data(u32, Option<Resource>),
    Image,
    /// From a worker, or to this one, or to a port: the number, what it is, and what it says.
    Message(f64, &'static str, Message),
    /// A frame of another origin has something to tell (see `apart`).
    Frame,
}

pub enum Sent {
    Socket(u32, Said),
    Data(u32, Option<Resource>),
    Image(String, Option<Image>),
    /// Of a worker this thread made.
    Worker(u32, Note),
    /// To the worker that this thread is.
    Told(Message),
    Port(u64, Message),
    Stop,
    /// Of service workers, for a page that uses them or for one of them (see `service`).
    Service(Message),
    /// The page in a frame of another origin has something to tell.
    Frame,
    /// Of a context of Web Audio, by number.
    Audio(u32, Message),
}

/// What a worker says to the thread that made it.
pub enum Note {
    Post(Message),
    Error(String),
    /// It is done with this many messages.
    Idle(usize),
    Closed,
}

/// Jobs waiting, and how many workers there are.
/// What is to be fetched, how many threads are at it, and whether the page has given up on all of it.
type Queue = Arc<Mutex<(VecDeque<Job>, usize, bool)>>;
const WORKERS: usize = 12;

struct Loads {
    queue: Queue,
    tx: Sender<Sent>,
    rx: Receiver<Sent>,
    /// Requests sent out and not yet back.
    out: usize,
    next: u32,
    /// Answers that came while waiting for something else.
    early: VecDeque<(u32, Option<Resource>)>,
    /// Open connections, by number.
    sockets: HashMap<u32, Sender<Say>>,
    /// Of WebSockets, how much of what they said the page has not been given yet.
    owed: HashMap<u32, crate::socket::Owed>,
    /// How many of those have not been answered yet.
    opening: usize,
    /// Images by address and density; `None` while they are on their way.
    images: HashMap<String, Option<Option<Rc<Image>>>>,
    /// How many images have come in.
    came: usize,
    /// What arrived while waiting for just anything.
    stash: VecDeque<Sent>,
    /// Images that are on their way and wait for no server.
    near: HashSet<String>,
    /// The workers made here, with how many messages each has not seen to yet.
    workers: HashMap<u32, (Handle, usize)>,
    /// Set if this thread is a worker itself.
    up: Option<Up>,
    /// The blob: addresses made here, which end with the page.
    blobs: Vec<String>,
}

impl Drop for Loads {
    fn drop(&mut self) {
        self.blobs.iter().for_each(|b| crate::workers::blob_drop(b));
    }
}

thread_local! {
    static LOADS: RefCell<Loads> = RefCell::new({
        let (tx, rx) = channel();
        Loads::new(tx, rx, 0)
    });
}

fn carry_out(job: Job) -> Sent {
    let Job { url, method, headers, body, warm, page, top, opaque, refer, client, how, what, halt: _ } = job;
    let got = match warm {
        Some(r) => Some(r),
        None => {
            let mut net = Net { page: page.clone(), top, opaque, refer, client, dest: how.dest, redirect: how.redirect, again: how.again, ..Net::default() };
            match what {
                What::Data(_, mode, credentials) => net.for_script(&url, &method, &headers, body.as_deref(), mode, credentials).ok(),
                // Asked for so that scripts may look at it.
                What::Image(_, _, Some(credentials)) => net.for_script(&url, &method, &headers, None, Mode::Cors, credentials).ok(),
                What::Image(..) => net.request(&url, &method, &headers, None).ok(),
            }
        }
    };
    match what {
        What::Data(id, ..) => Sent::Data(id, got),
        What::Image(key, density, cors) => {
            let open = cors.is_some() || url.scheme() == "data" || got.as_ref().is_some_and(|r| !crate::service::aside(r, ":type").is_some_and(|t| t.starts_with("opaque")) && !opaque && page.is_some_and(|p| p.origin() == r.url.origin() && p.origin() == url.origin()));
            let refused = got.as_ref().is_some_and(|r| r.status >= 400);
            // Bytes that upset a decoder must cost the picture, not the worker.
            let img = got.and_then(|r| std::panic::catch_unwind(|| crate::page::decode_image(&r.bytes)).ok().flatten());
            Sent::Image(key, img.map(|mut i| {
                i.density *= density;
                i.open = open;
                i.refused = refused;
                i
            }))
        }
    }
}

impl Loads {
    fn new(tx: Sender<Sent>, rx: Receiver<Sent>, next: u32) -> Loads {
        Loads {
            queue: Queue::default(),
            tx,
            rx,
            out: 0,
            next,
            early: VecDeque::new(),
            sockets: HashMap::default(),
            owed: HashMap::default(),
            opening: 0,
            images: HashMap::default(),
            came: 0,
            stash: VecDeque::new(),
            near: HashSet::default(),
            workers: HashMap::default(),
            up: None,
            blobs: Vec::new(),
        }
    }

    /// Do workers have something to do still?
    fn owed(&self) -> bool {
        self.workers.values().any(|w| w.1 > 0)
    }

    fn give(&mut self, job: Job) {
        self.out += 1;
        // Only the network, and big pictures, are worth a trip to another thread. (Files of an
        // extension can only be read on this one.)
        if !matches!(job.url.scheme(), "http" | "https") {
            let _ = self.tx.send(carry_out(job));
            return;
        }
        let mut q = self.queue.lock().unwrap();
        q.0.push_back(job);
        if q.1 < WORKERS {
            q.1 += 1;
            let (queue, tx) = (self.queue.clone(), self.tx.clone());
            std::thread::spawn(move || loop {
                let job = {
                    let mut q = queue.lock().unwrap();
                    match q.0.pop_front() {
                        Some(j) => j,
                        None => {
                            q.1 -= 1;
                            return;
                        }
                    }
                };
                let halt = job.halt.clone();
                let lasts = halt.is_none();
                let got = crate::halt::under(halt, || carry_out(job));
                // An answer nobody counts on any longer would be taken for one that is still to come.
                let q = queue.lock().unwrap();
                if (q.2 || tx.send(got).is_err()) && !lasts {
                    return;
                }
            });
        }
    }

    fn receive(&mut self, wait: Duration) -> Option<Sent> {
        let got = match self.stash.pop_front() {
            Some(s) => s,
            None if wait.is_zero() || (self.out == 0 && self.sockets.is_empty() && !self.owed() && !crate::audio::owed() && !crate::audio::playing() && !crate::apart::busy() && !crate::service::busy()) => self.rx.try_recv().ok()?,
            None => match self.rx.recv_timeout(wait) {
                Ok(s) => s,
                Err(_) => {
                    // Whoever has not answered by now is not going to.
                    self.workers.values_mut().for_each(|w| w.1 = 0);
                    return None;
                }
            },
        };
        match &got {
            Sent::Socket(id, said) => {
                if matches!(said, Said::Open(..) | Said::Closed(1006, ..)) {
                    self.opening = self.opening.saturating_sub(1);
                }
                if matches!(said, Said::Closed(..)) {
                    self.sockets.remove(id);
                }
            }
            Sent::Data(..) | Sent::Image(..) => self.out = self.out.saturating_sub(1),
            Sent::Worker(id, Note::Idle(n)) => {
                if let Some(w) = self.workers.get_mut(id) {
                    w.1 = w.1.saturating_sub(*n);
                }
            }
            Sent::Worker(id, Note::Closed) => drop(self.workers.remove(id)),
            Sent::Told(_) | Sent::Port(..) => {
                if let Some(u) = &mut self.up {
                    u.taken += 1;
                }
            }
            Sent::Audio(id, m) => crate::js::audiopage::came(*id, m),
            Sent::Worker(..) | Sent::Stop | Sent::Frame | Sent::Service(_) => {}
        }
        Some(got)
    }

    /// Take in the images that are here but for being unpacked; there are no others.
    fn give_up(&mut self) {
        let waiting: Vec<Job> = self.queue.lock().unwrap().0.drain(..).collect();
        for job in waiting.into_iter().filter(|j| j.warm.is_some()) {
            if let Sent::Image(key, img) = carry_out(job) {
                self.keep(key, img);
            }
        }
        while !self.near.is_empty() {
            match self.rx.recv_timeout(Duration::from_secs(10)) {
                Ok(Sent::Image(key, img)) => self.keep(key, img),
                Ok(other) => self.stash.push_back(other),
                Err(_) => break,
            }
        }
        for i in self.images.values_mut().filter(|i| i.is_none()) {
            *i = Some(None);
        }
    }

    fn keep(&mut self, key: String, img: Option<Image>) {
        self.came += 1;
        self.near.remove(&key);
        self.images.insert(key, Some(img.map(Rc::new)));
    }
}

/// Open a WebSocket; what comes of it arrives under the number returned.
pub fn connect(net: &Net, url: Url, protocols: String) -> u32 {
    let asker = net.like();
    LOADS.with(|l| {
        let mut l = l.borrow_mut();
        l.next += 1;
        let (id, tx) = (l.next, l.tx.clone());
        let (say, orders) = channel();
        l.sockets.insert(id, say);
        l.opening += 1;
        let owed = crate::socket::Owed::default();
        l.owed.insert(id, owed.clone());
        std::thread::spawn(move || {
            crate::socket::run(url, asker, protocols, orders, owed, |s| drop(tx.send(Sent::Socket(id, s))));
        });
        id
    })
}

/// Ask for a stream of events; what comes of it arrives under the number returned, as from a WebSocket.
pub fn listen(net: &Net, url: Url, last: String, credentials: bool) -> u32 {
    let asker = net.like();
    LOADS.with(|l| {
        let mut l = l.borrow_mut();
        l.next += 1;
        let (id, tx) = (l.next, l.tx.clone());
        let (say, orders) = channel();
        l.sockets.insert(id, say);
        l.opening += 1;
        std::thread::spawn(crate::halt::carried(false, move || {
            crate::events::run(url, asker, last, credentials, orders, |s| drop(tx.send(Sent::Socket(id, s))));
        }));
        id
    })
}

/// Start the network side of a peer connection (see `rtc::peer`), as the page's scripts describe
/// it; what it says arrives under the number returned, as from a WebSocket, and it is given orders
/// with `say`. Zero if there is to be none. `secure` says the page is one that may be told (the
/// name of) this machine's address.
pub fn peer(spec: &str, secure: bool) -> u32 {
    use crate::rtc::peer::{run, Input};
    use std::sync::atomic::{AtomicUsize, Ordering};
    /// How many there may be at a time, in all.
    const MOST: usize = 64;
    static OPEN: AtomicUsize = AtomicUsize::new(0);
    // With a go-between set for the browser, datagrams would go around it: none are sent. Nor
    // are any when the page's own policy says it is to have no such connections.
    let udp = crate::net::proxy().is_none() && !crate::csp::blocks_webrtc();
    let Some((setup, udp, servers)) = crate::rtc::api::setup(spec, secure, udp) else { return 0 };
    if OPEN.fetch_add(1, Ordering::SeqCst) >= MOST {
        OPEN.fetch_sub(1, Ordering::SeqCst);
        return 0;
    }
    LOADS.with(|l| {
        let mut l = l.borrow_mut();
        l.next += 1;
        let (id, tx) = (l.next, l.tx.clone());
        let (say, orders) = channel::<Say>();
        l.sockets.insert(id, say);
        let (more, inputs) = channel();
        let pass = more.clone();
        // The page's orders, in the shape the thread takes them; when the page is gone, so is this.
        std::thread::spawn(move || {
            loop {
                let next = match orders.recv() {
                    Ok(Say::Text(t)) => Input::Order(t),
                    Ok(Say::Bytes(b)) => Input::Message(b),
                    Ok(Say::Close(..)) | Err(_) => Input::Gone,
                };
                let gone = matches!(next, Input::Gone);
                if pass.send(next).is_err() || gone {
                    break;
                }
            }
        });
        std::thread::spawn(move || {
            run(setup, udp, servers, more, inputs, |s| {
                let said = match s {
                    crate::rtc::peer::Said::Text(t) => Said::Text(t),
                    crate::rtc::peer::Said::Bytes(b) => Said::Bytes(b),
                };
                drop(tx.send(Sent::Socket(id, said)));
            });
            OPEN.fetch_sub(1, Ordering::SeqCst);
            drop(tx.send(Sent::Socket(id, Said::Closed(1000, String::new(), true))));
        });
        id
    })
}

/// Send on a WebSocket, or close it.
pub fn say(id: u32, what: Say) {
    LOADS.with(|l| {
        if let Some(s) = l.borrow().sockets.get(&id) {
            let _ = s.send(what);
        }
    });
}

/// This thread is to be a worker, which hears on `rx`.
pub fn become_worker(up: Up, tx: Sender<Sent>, rx: Receiver<Sent>) {
    LOADS.with(|l| {
        let mut new = Loads::new(tx, rx, 0);
        new.up = Some(up);
        *l.borrow_mut() = new;
    });
}

/// This thread is to be a service worker, which hears on `rx`.
pub fn become_service(tx: Sender<Sent>, rx: Receiver<Sent>) {
    LOADS.with(|l| *l.borrow_mut() = Loads::new(tx, rx, 0));
}

/// The way to this thread.
pub fn sender() -> Sender<Sent> {
    LOADS.with(|l| l.borrow().tx.clone())
}

/// A number that nothing else here has, and the way to this thread.
pub fn number() -> (u32, Sender<Sent>) {
    LOADS.with(|l| {
        let mut l = l.borrow_mut();
        l.next += 1;
        (l.next, l.tx.clone())
    })
}

/// The way to the thread that made this worker, if this is one.
pub fn up<R>(f: impl FnOnce(&mut Up) -> R) -> Option<R> {
    LOADS.with(|l| l.borrow_mut().up.as_mut().map(f))
}

/// Start a worker; what it says arrives under the number returned.
pub fn worker(order: Order) -> u32 {
    LOADS.with(|l| {
        let mut l = l.borrow_mut();
        l.next += 1;
        let id = l.next;
        let (tx, rx) = channel();
        // Its script counts as the first thing it is asked to do.
        let up = Up { id, key: crate::workers::number(), tx: l.tx.clone(), taken: 1, closing: false };
        l.workers.insert(id, (crate::workers::start(order, up, tx, rx), 1));
        id
    })
}

pub fn tell_worker(id: u32, m: Message) {
    LOADS.with(|l| {
        let mut l = l.borrow_mut();
        if let Some(w) = l.workers.get_mut(&id).filter(|w| w.0.tx.send(Sent::Told(m)).is_ok()) {
            w.1 += 1;
        }
    });
}

pub fn end_worker(id: u32) {
    LOADS.with(|l| l.borrow_mut().workers.remove(&id));
}

/// Say something to a port, wherever it is.
pub fn port_say(id: u64, m: Message) {
    let to = crate::workers::port_say(id, m);
    LOADS.with(|l| {
        let mut l = l.borrow_mut();
        if let Some(w) = to.and_then(|(key, id)| l.workers.get_mut(&id).filter(|w| w.0.key == key)) {
            w.1 += 1;
        }
    });
}

pub fn port_here(id: u64) {
    LOADS.with(|l| {
        let l = l.borrow();
        crate::workers::port_here(id, l.tx.clone(), l.up.as_ref().map(|u| (u.key, u.id)));
    });
}

pub fn blob_put(url: &str, kind: String, bytes: Vec<u8>) {
    crate::workers::blob_put(url, kind, bytes);
    LOADS.with(|l| l.borrow_mut().blobs.push(url.to_string()));
}

/// A way for the thread of a frame of another origin to say that it has something to tell: what
/// waits here for the network then stops waiting.
pub fn waker() -> impl Fn() + Send + 'static {
    let tx = LOADS.with(|l| l.borrow().tx.clone());
    move || drop(tx.send(Sent::Frame))
}

/// Wait for something to arrive, and leave it for `arrived`.
pub fn wait(most: Duration) {
    LOADS.with(|l| {
        let mut l = l.borrow_mut();
        if l.stash.is_empty() && l.early.is_empty() {
            if let Ok(s) = l.rx.recv_timeout(most) {
                l.stash.push_back(s);
            }
        }
    });
}

/// Start a request for a script; the answer comes from `arrived` under the number returned.
#[allow(clippy::too_many_arguments)]
pub fn send(net: &mut Net, url: Url, method: &str, headers: Vec<(String, String)>, body: Option<Vec<u8>>, mode: Mode, credentials: Credentials, how: How) -> u32 {
    // What was fetched ahead was fetched for the page's markup, so it is only good for its own origin.
    let own = net.owns(&url);
    let warm = if method == "GET" && (own || mode == Mode::NoCors) && headers.is_empty() && how.redirect == crate::net::Redirect::Follow && !how.again { net.warm.remove(url.as_str()) } else { None };
    let client = crate::service::here();
    LOADS.with(|l| {
        let mut l = l.borrow_mut();
        l.next += 1;
        let id = l.next;
        match warm {
            Some(r) => l.early.push_back((id, Some(r))),
            None => l.give(Job { url, method: method.to_string(), headers, body, warm: None, page: net.page.clone(), top: net.top.clone(), opaque: net.opaque, refer: net.refer, client, how, what: What::Data(id, mode, credentials), halt: crate::halt::mine().filter(|_| !how.lasts) }),
        }
        id
    })
}

/// Is anything on its way? 2 if so, 1 if there are only open connections, 3 if there are only open
/// databases, of which others may want something now and then, 0 if there is nothing.
pub fn busy() -> u8 {
    LOADS.with(|l| {
        let l = l.borrow();
        if l.out > 0 || l.opening > 0 || !l.early.is_empty() || !l.stash.is_empty() || l.owed() || crate::audio::owed() || crate::service::busy() { 2 } else { if !(l.sockets.is_empty() && l.workers.is_empty()) || crate::service::talks() { 1 } else if crate::audio::playing() { 4 } else { crate::idb::in_use() as u8 * 3 } }
    })
}

/// The next thing to have arrived, waiting for it at most this long.
pub fn arrived(wait: Duration) -> Option<Arrival> {
    LOADS.with(|l| {
        let mut l = l.borrow_mut();
        if let Some((id, r)) = l.early.pop_front() {
            return Some(Arrival::Data(id, r));
        }
        match l.receive(wait)? {
            Sent::Data(id, r) => Some(Arrival::Data(id, r)),
            Sent::Socket(id, s) => {
                if let Some(o) = l.owed.get(&id) {
                    o.fetch_sub(crate::socket::weight(&s), std::sync::atomic::Ordering::SeqCst);
                }
                if matches!(s, Said::Closed(..)) {
                    l.owed.remove(&id);
                }
                Some(Arrival::Socket(id, s))
            }
            Sent::Image(key, img) => {
                l.keep(key, img);
                Some(Arrival::Image)
            }
            Sent::Told(m) => Some(Arrival::Message(0.0, "told", m)),
            Sent::Port(id, m) => Some(Arrival::Message(id as f64, "port", m)),
            Sent::Worker(id, note) => {
                let (kind, m) = match note {
                    Note::Post(m) => ("post", m),
                    Note::Error(text) => ("error", (text, Vec::new())),
                    Note::Idle(_) => ("idle", Message::default()),
                    Note::Closed => ("closed", Message::default()),
                };
                Some(Arrival::Message(id as f64, kind, m))
            }
            Sent::Stop => Some(Arrival::Message(0.0, "stop", Message::default())),
            Sent::Service(m) => Some(Arrival::Message(0.0, "service", m)),
            Sent::Audio(id, m) => Some(Arrival::Message(id as f64, "audio", m)),
            Sent::Frame => Some(Arrival::Frame),
        }
    })
}

/// A new page: nothing of the old one is needed any more.
pub fn new_page() {
    crate::js::audiopage::forget();
    LOADS.with(|l| *l.borrow_mut() = {
        let (tx, rx) = channel();
        Loads::new(tx, rx, l.borrow().next)
    });
    wake_when_over();
}

/// Whoever waits here for something to come does not wait on once all is over.
fn wake_when_over() {
    if let Some(h) = crate::halt::mine() {
        let tx = sender();
        h.when(move || drop(tx.send(Sent::Frame)));
    }
}

/// What the page has asked for and not been given is broken off: nothing more comes of it. (What
/// scripts asked for, they tell of themselves.)
pub fn stop() {
    LOADS.with(|l| {
        let mut l = l.borrow_mut();
        l.give_up();
        // From here on those at work on it keep what they have to themselves.
        std::mem::take(&mut l.queue).lock().unwrap().2 = true;
        l.early.clear();
        while let Ok(s) = l.rx.try_recv() {
            l.stash.push_back(s);
        }
        let came = std::mem::take(&mut l.stash);
        for s in came {
            match s {
                Sent::Data(..) => {}
                Sent::Image(key, img) => l.keep(key, img),
                other => l.stash.push_back(other),
            }
        }
        l.out = 0;
    });
}

/// What was stopped has been seen to, and the page may ask for more.
pub fn afresh() {
    crate::halt::afresh();
    wake_when_over();
}

/// What an image is kept under.
fn image_key(url: &Url, density: f32, cors: Option<Credentials>, refer: crate::net::Referrer) -> String {
    let mut key = if density == 1.0 { url.to_string() } else { format!("{url} {density}") };
    if let Some(c) = cors {
        key += if c == Credentials::Include { " with" } else { " cors" };
    }
    // An image asked for under another policy is asked for again: its server is told something else.
    if refer != crate::net::Referrer::default() {
        key += &format!(" told {refer:?}");
    }
    key
}

/// The image at this address if it is here already. Nothing is asked for.
pub fn image_here(url: &Url, density: f32, cors: Option<Credentials>, refer: crate::net::Referrer) -> Option<Rc<Image>> {
    let key = image_key(url, density, cors, refer);
    LOADS.with(|l| l.borrow().images.get(&key).cloned().flatten().flatten())
}

/// How many images have come in so far.
pub fn images_came() -> usize {
    LOADS.with(|l| l.borrow().came)
}

/// The image at this address, asking for it if nobody has yet: `None` while it is on its way,
/// `Some(None)` if there is no such image.
pub fn image(net: &mut Net, url: &Url, density: f32, cors: Option<Credentials>) -> Option<Option<Rc<Image>>> {
    let key = image_key(url, density, cors, net.refer);
    LOADS.with(|l| {
        let mut l = l.borrow_mut();
        if let Some(known) = l.images.get(&key) {
            return known.clone();
        }
        if matches!(url.scheme(), "http" | "https" | "data" | "blob") && !crate::csp::image(url) {
            l.images.insert(key, Some(None));
            return Some(None);
        }
        l.images.insert(key.clone(), None);
        let warm = if cors.is_none() { net.warm.remove(url.as_str()) } else { None };
        if warm.is_some() {
            l.near.insert(key.clone());
        }
        l.give(Job { url: url.clone(), method: "GET".into(), headers: Vec::new(), body: None, warm, page: net.page.clone(), top: net.top.clone(), opaque: net.opaque, refer: net.refer, client: crate::service::here(), how: How { dest: "image", ..How::default() }, what: What::Image(key.clone(), density, cors), halt: crate::halt::mine() });
        if !matches!(url.scheme(), "http" | "https") {
            // It is there already.
            drop(l);
            settle_images();
            return LOADS.with(|l| l.borrow().images[&key].clone());
        }
        None
    })
}

/// Wait until every image asked for is here (or known not to be).
pub fn settle_images() {
    LOADS.with(|l| {
        let mut l = l.borrow_mut();
        let mut later = Vec::new();
        while l.images.values().any(|i| i.is_none()) {
            if crate::halt::over() {
                l.give_up();
                break;
            }
            match l.receive(Duration::from_secs(40)) {
                Some(Sent::Image(key, img)) => l.keep(key, img),
                Some(Sent::Data(id, r)) => l.early.push_back((id, r)),
                // Said again when its turn comes.
                Some(s) => {
                    later.push(s);
                }
                None => {
                    for i in l.images.values_mut().filter(|i| i.is_none()) {
                        *i = Some(None);
                    }
                }
            }
        }
        for s in later {
            // It counts again when it is taken again.
            match &s {
                Sent::Told(_) | Sent::Port(..) => l.up.iter_mut().for_each(|u| u.taken -= 1),
                Sent::Worker(id, Note::Idle(n)) => l.workers.get_mut(id).into_iter().for_each(|w| w.1 += n),
                _ => {}
            }
            l.stash.push_back(s);
        }
    });
}

// ───────────────────────────── which image ─────────────────────────────

/// A length of a `sizes` attribute in pixels.
fn px(l: Len, vw: f32, vh: f32) -> f32 {
    match l {
        Len::Px(v) => v,
        Len::Em(v) | Len::Rem(v) => v * 16.0,
        Len::Vw(v) | Len::Pct(v) => v * vw / 100.0,
        Len::Vh(v) => v * vh / 100.0,
        Len::Calc(i) => {
            let c = crate::cssx::calc_get(i);
            c.come_to(&|c| c.px + (c.em + c.rem) * 16.0 + (c.vw + c.pct) * vw / 100.0 + c.vh * vh / 100.0)
        }
        Len::Auto | Len::Min | Len::Max | Len::Fit | Len::Content => vw,
    }
}

/// How wide a `sizes` attribute says the image will be.
fn sizes(attr: &str, vw: f32, vh: f32) -> f32 {
    use crate::css::{len_pct, tokenize, Tok};
    let toks = tokenize(attr);
    for part in toks.split(|t| matches!(t, Tok::Comma)) {
        let Some(last) = part.iter().rposition(|t| !matches!(t, Tok::Ws)) else { continue };
        let simple = crate::cssx::simplify(&part[last..=last]);
        let Some(l) = len_pct(simple.as_ref().and_then(|s| s.first()).unwrap_or(&part[last])) else { continue };
        if part[..last].iter().all(|t| matches!(t, Tok::Ws)) || crate::css::media_matches(&part[..last]) {
            return px(l, vw, vh);
        }
    }
    vw
}

/// Choose from a `srcset`: the address and the image pixels per CSS pixel it is shown at.
fn choose(srcset: &str, sizes_attr: Option<&str>, src: Option<&str>, vw: f32, vh: f32, scale: f32) -> Option<(String, f32)> {
    let mut found: Vec<(String, f32)> = Vec::new();
    let mut width = None;
    let mut rest = srcset;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ',');
        if rest.is_empty() {
            break;
        }
        let end = rest.find(|c: char| c.is_ascii_whitespace()).unwrap_or(rest.len());
        let (url, more) = rest.split_at(end);
        let (url, descriptor) = if url.ends_with(',') {
            rest = more;
            (url.trim_end_matches(','), "")
        } else {
            let end = more.find(',').unwrap_or(more.len());
            rest = &more[end..];
            (url, more[..end].trim())
        };
        let mut density = 1.0;
        for d in descriptor.split_ascii_whitespace() {
            if let Some(w) = d.strip_suffix('w').and_then(|n| n.parse::<f32>().ok()) {
                let shown = *width.get_or_insert_with(|| sizes(sizes_attr.unwrap_or(""), vw, vh).max(1.0));
                density = w / shown;
            } else if let Some(x) = d.strip_suffix('x').and_then(|n| n.parse::<f32>().ok()) {
                density = x;
            }
        }
        if density > 0.0 {
            found.push((url.to_string(), density));
        }
    }
    if let (Some(s), None) = (src.filter(|s| !s.trim().is_empty()), width) {
        if !found.iter().any(|f| f.1 == 1.0) {
            found.push((s.to_string(), 1.0));
        }
    }
    // The least that is sharp enough, or else the sharpest there is.
    let enough = found.iter().filter(|f| f.1 >= scale * 0.99).min_by(|a, b| a.1.total_cmp(&b.1));
    enough.or_else(|| found.iter().max_by(|a, b| a.1.total_cmp(&b.1))).cloned()
}

fn readable(kind: &str) -> bool {
    let kind = kind.trim().to_ascii_lowercase();
    kind.is_empty() || matches!(kind.split(';').next().unwrap_or("").trim(), "image/png" | "image/jpeg" | "image/jpg" | "image/gif" | "image/webp" | "image/svg+xml" | "image/apng")
}

/// How a picture is asked for if scripts are to see its pixels, as its `crossorigin` attribute says.
pub fn image_cors(dom: &Dom, node: NodeId) -> Option<Credentials> {
    let v = dom.element(node)?.attr("crossorigin")?;
    Some(if v.eq_ignore_ascii_case("use-credentials") { Credentials::Include } else { Credentials::SameOrigin })
}

/// The address an element's image comes from, and its density: `<picture>` sources that apply come
/// first, then `srcset`, then `src`.
pub fn image_source(dom: &Dom, node: NodeId) -> Option<(String, f32)> {
    let e = dom.element(node)?;
    let plain = |v: Option<&str>| v.filter(|s| !s.trim().is_empty()).map(|s| (s.trim().to_string(), 1.0));
    match e.tag.as_str() {
        "img" => {}
        "input" if e.attr("type").is_some_and(|t| t.eq_ignore_ascii_case("image")) => return plain(e.attr("src")),
        "object" => return plain(e.attr("data")),
        "video" => return plain(e.attr("poster")),
        _ => return None,
    }
    let (vw, vh) = crate::css::media_viewport();
    let scale = crate::css::device_scale();
    if let Some(p) = dom.nodes[node].parent.filter(|&p| dom.element(p).is_some_and(|e| e.tag == "picture")) {
        for &c in dom.nodes[p].children.iter().take_while(|&&c| c != node) {
            let Some(s) = dom.element(c).filter(|s| s.tag == "source") else { continue };
            if !readable(s.attr("type").unwrap_or("")) || !crate::css::media_attr_matches(s.attr("media").unwrap_or("")) {
                continue;
            }
            if let Some(found) = s.attr("srcset").and_then(|set| choose(set, s.attr("sizes"), None, vw, vh, scale)) {
                return Some(found);
            }
        }
    }
    match e.attr("srcset") {
        Some(set) if !set.trim().is_empty() => choose(set, e.attr("sizes"), e.attr("src"), vw, vh, scale),
        _ => plain(e.attr("src")),
    }
}

/// The address relative ones in the document are taken against.
/// The address that relative ones in the document of `n` are taken against, in a page at `page`.
pub fn base_of(dom: &Dom, n: crate::dom::NodeId, page: &Url) -> Url {
    let root = dom.top(n);
    let Some(&frame) = dom.frames.get(&root).filter(|_| root != Dom::ROOT) else { return base(dom, page) };
    // A document written by a script is where the page holding the frame is.
    let own = dom.addresses.get(&root).cloned().unwrap_or_else(|| base_of(dom, frame, page));
    let tag = dom.descendants(root).into_iter().find(|&k| dom.tag(k) == "base");
    let named = tag.and_then(|k| dom.element(k)?.attr("href").and_then(|h| own.join(h).ok()));
    // Not where the policy of the frame's document says its addresses may not be taken from.
    named.filter(|u| crate::csp::within(root, || crate::csp::base(u))).unwrap_or(own)
}

pub fn base(dom: &Dom, url: &Url) -> Url {
    // What no server sent is where the page is that wrote it.
    let around = crate::sandbox::base(url);
    let own = around.as_ref().unwrap_or(url);
    let href = dom.find_tag("base").and_then(|n| dom.element(n)).and_then(|e| e.attr("href"));
    // Not where the page's policy says its addresses may not be taken from (`base-uri`).
    href.and_then(|h| own.join(h).ok()).filter(crate::csp::base).unwrap_or_else(|| own.clone())
}
