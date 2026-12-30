//! Requests that go on while the page does: a page thread hands them to a few workers and picks
//! up what has arrived when it has a moment. Images are decoded on the workers too.

use crate::css::Len;
use crate::dom::{Dom, NodeId};
use crate::layout::Image;
use crate::net::{Credentials, Mode, Net, Resource};
use crate::socket::{Said, Say};
use std::cell::RefCell;
use crate::map::HashMap;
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
    /// The page it is for.
    page: Option<Url>,
    what: What,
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
}

enum Sent {
    Socket(u32, Said),
    Data(u32, Option<Resource>),
    Image(String, Option<Image>),
}

/// Jobs waiting, and how many workers there are.
type Queue = Arc<Mutex<(VecDeque<Job>, usize)>>;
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
    /// How many of those have not been answered yet.
    opening: usize,
    /// Images by address and density; `None` while they are on their way.
    images: HashMap<String, Option<Option<Rc<Image>>>>,
}

thread_local! {
    static LOADS: RefCell<Loads> = RefCell::new({
        let (tx, rx) = channel();
        Loads { queue: Queue::default(), tx, rx, out: 0, next: 0, early: VecDeque::new(), sockets: HashMap::default(), opening: 0, images: HashMap::default() }
    });
}

fn carry_out(job: Job) -> Sent {
    let Job { url, method, headers, body, warm, page, what } = job;
    let got = match warm {
        Some(r) => Some(r),
        None => {
            let mut net = Net { page: page.clone(), ..Net::default() };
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
            let open = cors.is_some() || url.scheme() == "data" || got.as_ref().is_some_and(|r| page.is_some_and(|p| p.origin() == r.url.origin() && p.origin() == url.origin()));
            // Bytes that upset a decoder must cost the picture, not the worker.
            let img = got.and_then(|r| std::panic::catch_unwind(|| crate::page::decode_image(&r.bytes)).ok().flatten());
            Sent::Image(key, img.map(|mut i| {
                i.density *= density;
                i.open = open;
                i
            }))
        }
    }
}

impl Loads {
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
                if tx.send(carry_out(job)).is_err() {
                    return;
                }
            });
        }
    }

    fn receive(&mut self, wait: Duration) -> Option<Sent> {
        if self.out == 0 && self.sockets.is_empty() {
            return None;
        }
        let got = if wait.is_zero() { self.rx.try_recv().ok() } else { self.rx.recv_timeout(wait).ok() }?;
        match &got {
            Sent::Socket(id, said) => {
                if matches!(said, Said::Open(_) | Said::Closed(1006, ..)) {
                    self.opening = self.opening.saturating_sub(1);
                }
                if matches!(said, Said::Closed(..)) {
                    self.sockets.remove(id);
                }
            }
            _ => self.out -= 1,
        }
        Some(got)
    }

    fn keep(&mut self, key: String, img: Option<Image>) {
        self.images.insert(key, Some(img.map(Rc::new)));
    }
}

/// Open a WebSocket; what comes of it arrives under the number returned.
pub fn connect(net: &Net, url: Url, protocols: String) -> u32 {
    let origin = net.page.as_ref().map_or("null".to_string(), |p| p.origin().ascii_serialization());
    let mut like = url.clone();
    let _ = like.set_scheme(if url.scheme() == "wss" { "https" } else { "http" });
    let cross = net.page.as_ref().is_some_and(|p| !crate::cookies::same_site(p, &like));
    LOADS.with(|l| {
        let mut l = l.borrow_mut();
        l.next += 1;
        let (id, tx) = (l.next, l.tx.clone());
        let (say, orders) = channel();
        l.sockets.insert(id, say);
        l.opening += 1;
        std::thread::spawn(move || {
            crate::socket::run(url, origin, protocols, cross, orders, |s| drop(tx.send(Sent::Socket(id, s))));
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

/// Start a request for a script; the answer comes from `arrived` under the number returned.
#[allow(clippy::too_many_arguments)]
pub fn send(net: &mut Net, url: Url, method: &str, headers: Vec<(String, String)>, body: Option<Vec<u8>>, mode: Mode, credentials: Credentials) -> u32 {
    // What was fetched ahead was fetched for the page's markup, so it is only good for its own origin.
    let own = net.page.as_ref().is_some_and(|p| p.origin() == url.origin());
    let warm = if method == "GET" && (own || mode == Mode::NoCors) && headers.is_empty() { net.warm.remove(url.as_str()) } else { None };
    LOADS.with(|l| {
        let mut l = l.borrow_mut();
        l.next += 1;
        let id = l.next;
        match warm {
            Some(r) => l.early.push_back((id, Some(r))),
            None => l.give(Job { url, method: method.to_string(), headers, body, warm: None, page: net.page.clone(), what: What::Data(id, mode, credentials) }),
        }
        id
    })
}

/// Is anything on its way? 2 if so, 1 if there are only open connections, 0 if there is nothing.
pub fn busy() -> u8 {
    LOADS.with(|l| {
        let l = l.borrow();
        if l.out > 0 || l.opening > 0 || !l.early.is_empty() { 2 } else { !l.sockets.is_empty() as u8 }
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
            Sent::Socket(id, s) => Some(Arrival::Socket(id, s)),
            Sent::Image(key, img) => {
                l.keep(key, img);
                Some(Arrival::Image)
            }
        }
    })
}

/// A new page: nothing of the old one is needed any more.
pub fn new_page() {
    LOADS.with(|l| *l.borrow_mut() = {
        let (tx, rx) = channel();
        let next = l.borrow().next;
        Loads { queue: Queue::default(), tx, rx, out: 0, next, early: VecDeque::new(), sockets: HashMap::default(), opening: 0, images: HashMap::default() }
    });
}

/// The image at this address, asking for it if nobody has yet: `None` while it is on its way,
/// `Some(None)` if there is no such image.
pub fn image(net: &mut Net, url: &Url, density: f32, cors: Option<Credentials>) -> Option<Option<Rc<Image>>> {
    let mut key = if density == 1.0 { url.to_string() } else { format!("{url} {density}") };
    if let Some(c) = cors {
        key += if c == Credentials::Include { " with" } else { " cors" };
    }
    LOADS.with(|l| {
        let mut l = l.borrow_mut();
        if let Some(known) = l.images.get(&key) {
            return known.clone();
        }
        l.images.insert(key.clone(), None);
        let warm = if cors.is_none() { net.warm.remove(url.as_str()) } else { None };
        l.give(Job { url: url.clone(), method: "GET".into(), headers: Vec::new(), body: None, warm, page: net.page.clone(), what: What::Image(key.clone(), density, cors) });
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
            match l.receive(Duration::from_secs(40)) {
                Some(Sent::Image(key, img)) => l.keep(key, img),
                Some(Sent::Data(id, r)) => l.early.push_back((id, r)),
                // Said again when its turn comes.
                Some(s @ Sent::Socket(..)) => {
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
            let _ = l.tx.send(s);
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
            c.px + (c.em + c.rem) * 16.0 + c.vw * vw / 100.0 + c.vh * vh / 100.0
        }
        Len::Auto => vw,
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
    tag.and_then(|k| dom.element(k)?.attr("href").and_then(|h| own.join(h).ok())).unwrap_or(own)
}

pub fn base(dom: &Dom, url: &Url) -> Url {
    let href = dom.find_tag("base").and_then(|n| dom.element(n)).and_then(|e| e.attr("href"));
    href.and_then(|h| url.join(h).ok()).unwrap_or_else(|| url.clone())
}
