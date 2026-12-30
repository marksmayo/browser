//! Requests that go on while the page does: a page thread hands them to a few workers and picks
//! up what has arrived when it has a moment. Images are decoded on the workers too.

use crate::css::Len;
use crate::dom::{Dom, NodeId};
use crate::layout::Image;
use crate::net::{Net, Resource};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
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
    what: What,
}

enum What {
    /// A script's request, by number.
    Data(u32),
    /// An image, by its key in the cache, with its density.
    Image(String, f32),
}

pub enum Arrival {
    Data(u32, Option<Resource>),
    Image,
}

enum Sent {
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
    /// Images by address and density; `None` while they are on their way.
    images: HashMap<String, Option<Option<Rc<Image>>>>,
}

thread_local! {
    static LOADS: RefCell<Loads> = RefCell::new({
        let (tx, rx) = channel();
        Loads { queue: Queue::default(), tx, rx, out: 0, next: 0, early: VecDeque::new(), images: HashMap::new() }
    });
}

fn carry_out(job: Job) -> Sent {
    let Job { url, method, headers, body, warm, what } = job;
    let got = match warm {
        Some(r) => Some(r),
        None => Net::default().request(&url, &method, &headers, body.as_deref()).ok(),
    };
    match what {
        What::Data(id) => Sent::Data(id, got),
        What::Image(key, density) => {
            // Bytes that upset a decoder must cost the picture, not the worker.
            let img = got.and_then(|r| std::panic::catch_unwind(|| crate::page::decode_image(&r.bytes)).ok().flatten());
            Sent::Image(key, img.map(|mut i| {
                i.density *= density;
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
        if self.out == 0 {
            return None;
        }
        let got = if wait.is_zero() { self.rx.try_recv().ok() } else { self.rx.recv_timeout(wait).ok() }?;
        self.out -= 1;
        Some(got)
    }

    fn keep(&mut self, key: String, img: Option<Image>) {
        self.images.insert(key, Some(img.map(Rc::new)));
    }
}

/// Start a request for a script; the answer comes from `arrived` under the number returned.
pub fn send(net: &mut Net, url: Url, method: &str, headers: Vec<(String, String)>, body: Option<Vec<u8>>) -> u32 {
    let warm = if method == "GET" { net.warm.remove(url.as_str()) } else { None };
    LOADS.with(|l| {
        let mut l = l.borrow_mut();
        l.next += 1;
        let id = l.next;
        match warm {
            Some(r) => l.early.push_back((id, Some(r))),
            None => l.give(Job { url, method: method.to_string(), headers, body, warm: None, what: What::Data(id) }),
        }
        id
    })
}

/// Is anything on its way?
pub fn busy() -> bool {
    LOADS.with(|l| {
        let l = l.borrow();
        l.out > 0 || !l.early.is_empty()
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
        Loads { queue: Queue::default(), tx, rx, out: 0, next, early: VecDeque::new(), images: HashMap::new() }
    });
}

/// The image at this address, asking for it if nobody has yet: `None` while it is on its way,
/// `Some(None)` if there is no such image.
pub fn image(net: &mut Net, url: &Url, density: f32) -> Option<Option<Rc<Image>>> {
    let key = if density == 1.0 { url.to_string() } else { format!("{url} {density}") };
    LOADS.with(|l| {
        let mut l = l.borrow_mut();
        if let Some(known) = l.images.get(&key) {
            return known.clone();
        }
        l.images.insert(key.clone(), None);
        let warm = net.warm.remove(url.as_str());
        l.give(Job { url: url.clone(), method: "GET".into(), headers: Vec::new(), body: None, warm, what: What::Image(key.clone(), density) });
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
        while l.images.values().any(|i| i.is_none()) {
            match l.receive(Duration::from_secs(40)) {
                Some(Sent::Image(key, img)) => l.keep(key, img),
                Some(Sent::Data(id, r)) => l.early.push_back((id, r)),
                None => {
                    for i in l.images.values_mut().filter(|i| i.is_none()) {
                        *i = Some(None);
                    }
                }
            }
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
pub fn base(dom: &Dom, url: &Url) -> Url {
    let href = dom.find_tag("base").and_then(|n| dom.element(n)).and_then(|e| e.attr("href"));
    href.and_then(|h| url.join(h).ok()).unwrap_or_else(|| url.clone())
}
