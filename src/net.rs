//! Resource loading: file:, data:, about: and http(s): URLs.

use std::io::Read;
use std::time::Duration;
use url::Url;

#[derive(Clone)]
pub struct Resource {
    pub bytes: Vec<u8>,
    pub content_type: String,
    pub url: Url,
    /// HTTP status; 200 for local resources.
    pub status: u16,
    /// Response headers, names in lower case; empty for local resources.
    pub headers: Vec<(String, String)>,
}

impl Resource {
    pub(crate) fn local(bytes: Vec<u8>, content_type: String, url: &Url) -> Resource {
        Resource { bytes, content_type, url: url.clone(), status: 200, headers: Vec::new() }
    }
}

/// How much of where a request comes from its server is told (Referrer Policy).
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Referrer {
    No,
    NoWhenDowngrade,
    Origin,
    OriginWhenCross,
    SameOrigin,
    StrictOrigin,
    /// What holds where nothing else is said.
    #[default]
    StrictOriginWhenCross,
    Unsafe,
}

impl Referrer {
    /// The policy a header, a `<meta name=referrer>` or a `referrerpolicy` attribute names: the
    /// last of a list that is known, as newer names are put after older ones.
    pub fn parse(text: &str) -> Option<Referrer> {
        text.split(',').rev().find_map(|word| {
            Some(match word.trim().to_ascii_lowercase().as_str() {
                "no-referrer" => Referrer::No,
                "no-referrer-when-downgrade" => Referrer::NoWhenDowngrade,
                "origin" => Referrer::Origin,
                "origin-when-cross-origin" => Referrer::OriginWhenCross,
                "same-origin" => Referrer::SameOrigin,
                "strict-origin" => Referrer::StrictOrigin,
                "strict-origin-when-cross-origin" => Referrer::StrictOriginWhenCross,
                "unsafe-url" => Referrer::Unsafe,
                _ => return None,
            })
        })
    }

    /// What a server at `to` is told of a request that comes from the page at `from`.
    pub fn told(self, from: &Url, to: &Url) -> Option<String> {
        if !matches!(from.scheme(), "http" | "https") {
            return None;
        }
        // The whole address, without what is only for the page itself or says who the user is.
        let whole = || {
            let mut from = from.clone();
            from.set_fragment(None);
            let _ = from.set_username("");
            let _ = from.set_password(None);
            from.to_string()
        };
        let origin = || format!("{}/", from.origin().ascii_serialization());
        let same = from.origin() == to.origin();
        // From a page that was fetched safely to something that is not.
        let down = from.scheme() == "https" && to.scheme() != "https";
        match self {
            Referrer::No => None,
            Referrer::NoWhenDowngrade => (!down).then(whole),
            Referrer::Origin => Some(origin()),
            Referrer::OriginWhenCross => Some(if same { whole() } else { origin() }),
            Referrer::SameOrigin => same.then(whole),
            Referrer::StrictOrigin => (!down).then(origin),
            Referrer::StrictOriginWhenCross => if same { Some(whole()) } else { (!down).then(origin) },
            Referrer::Unsafe => Some(whole()),
        }
    }
}

#[derive(Default)]
pub struct Net {
    /// The page the requests are made for. `None` while fetching a page itself.
    pub page: Option<Url>,
    /// The outermost page, if the requests are made for a page in a frame of another origin.
    pub top: Option<Url>,
    /// The page is of an origin like no other (see `sandbox`): nobody is told whose it is, and it has no cookies.
    pub opaque: bool,
    /// How much of the page's address the servers asked are told.
    pub refer: Referrer,
    /// Ask servers again even for what the cache holds: the user reloaded.
    pub again: bool,
    /// The page whose link, form or script has the document that is fetched asked for. None if that is the
    /// user's own doing: an address typed, or a bookmark.
    pub sender: Option<Url>,
    /// The next fetch is a page asked for by sending a form: its content type and body.
    pub post: Option<(String, Vec<u8>)>,
    /// How long a request may take, when shorter than usual.
    pub patience: Option<Duration>,
    /// Responses fetched ahead of time (see `prefetch`), each handed out once.
    pub warm: crate::map::HashMap<String, Resource>,
    /// What the next fetch is for, as a service worker is told: "script", "style", "image" and so
    /// on; "iframe" is a page of its own.
    pub dest: &'static str,
    /// What is done when a server sends the asker elsewhere.
    pub redirect: Redirect,
    /// The page or worker, as service workers know it, that this thread asks for (see `service`);
    /// 0 for whichever this thread has itself.
    pub client: u64,
    /// No service worker is asked.
    pub bypass: bool,
    /// The next fetch is the document of a frame.
    pub framed: bool,
    /// How often a service worker has led on from one address to another.
    pub hops: u8,
    /// Who takes the answer of the next fetch as it comes, if it is a file to keep (see `downloads`).
    pub into: Option<crate::downloads::Taker>,
    /// The scripts of the service worker that this thread is.
    pub scripts: Option<std::sync::Arc<crate::service::Scripts>>,
}

/// What to do when a server sends the asker elsewhere (`redirect` of `fetch`).
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Redirect {
    #[default]
    Follow,
    Error,
    Manual,
}

impl Redirect {
    pub fn name(self) -> &'static str {
        match self {
            Redirect::Follow => "follow",
            Redirect::Error => "error",
            Redirect::Manual => "manual",
        }
    }
}

/// Fetch a page and the stylesheets, scripts and images its markup names, several at a time.
/// Runs on a worker thread so a window stays responsive; the result goes into `Net::warm`.
pub fn prefetch(url: &Url, again: bool, sender: Option<Url>, into: Option<crate::downloads::Taker>) -> crate::map::HashMap<String, Resource> {
    let mut out = crate::map::HashMap::default();
    let Ok(main) = crate::js::meanwhile(|| Net { again, sender, into, ..Net::default() }.fetch(url)) else { return out };
    let mut wanted: Vec<(Url, &'static str)> = Vec::new();
    if main.content_type.is_empty() || main.content_type.contains("html") {
        let dom = crate::html::parse(&decode_text(&main.bytes, &main.content_type));
        let base = crate::loads::base(&dom, &main.url);
        for (at, node) in dom.nodes.iter().enumerate() {
            let crate::dom::NodeData::Element(e) = &node.data else { continue };
            let link = match e.tag.as_str() {
                "link" if e.attr("rel").is_some_and(|r| r.to_ascii_lowercase().split_ascii_whitespace().any(|t| t == "stylesheet")) => e.attr("href"),
                "link" if e.attr("rel").is_some_and(|r| r.eq_ignore_ascii_case("modulepreload")) => e.attr("href"),
                "script" => e.attr("src"),
                _ => None,
            };
            let image = if link.is_none() { crate::loads::image_source(&dom, at).map(|s| s.0) } else { None };
            let Some(u) = link.or(image.as_deref()).and_then(|l| base.join(l.trim()).ok()) else { continue };
            if matches!(u.scheme(), "http" | "https") && !wanted.iter().any(|w| w.0 == u) && wanted.len() < 160 {
                wanted.push((u, match e.tag.as_str() { "link" if e.attr("rel").is_some_and(|r| r.eq_ignore_ascii_case("modulepreload")) => "script", "link" => "style", "script" => "script", _ => "image" }));
            }
        }
    }
    let page = main.url.clone();
    // The page has a service worker, perhaps, which then answers for these too.
    let client = crate::service::aside(&main, ":client").map_or(0, crate::service::client_of);
    out.insert(url.to_string(), main);
    let most = wanted.len().min(12);
    let queue = std::sync::Arc::new(std::sync::Mutex::new(wanted.into_iter()));
    let (tx, rx) = std::sync::mpsc::channel();
    for _ in 0..most {
        let (queue, tx, page) = (queue.clone(), tx.clone(), page.clone());
        std::thread::spawn(crate::halt::carried(false, move || {
            let mut net = Net { page: Some(page), again, client, ..Net::default() };
            loop {
                let Some((u, dest)) = queue.lock().unwrap().next() else { break };
                if let Ok(r) = net.fetch_for(dest, &u) {
                    let _ = tx.send(Ok((u.to_string(), r)));
                }
            }
            let _ = tx.send(Err(1));
        }));
    }
    // Whoever is still looking for a server when the load is stopped is not waited for.
    let halt = crate::halt::mine().unwrap_or_default();
    let _held = halt.hold(move || drop(tx.send(Err(most))));
    let mut left = most;
    while left > 0 {
        match rx.recv() {
            Ok(Ok((u, r))) => drop(out.insert(u, r)),
            Ok(Err(n)) => left = left.saturating_sub(n),
            Err(_) => break,
        }
    }
    out
}

/// A go-between to reach the network through, given with `--proxy` before anything is fetched.
pub static PROXY: std::sync::OnceLock<String> = std::sync::OnceLock::new();
/// A file of certificates to trust besides the usual ones, given with `--ca-file`.
pub static CA_FILE: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// The go-between to use: what the command line named, what the user has set, or the environment as other programs read it.
pub fn proxy() -> Option<String> {
    crate::settings::proxy().or_else(|| surroundings().map(|p| p.0)).map(|p| p.trim().to_string())
}

/// The go-between that the environment names for every program, and the variable that does.
pub fn surroundings() -> Option<(String, &'static str)> {
    ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"].into_iter().find_map(|k| std::env::var(k).ok().filter(|p| !p.trim().is_empty()).map(|p| (p, k)))
}

/// The certificates in a PEM file, each as the bytes between its BEGIN and END lines stand for.
pub fn pem_certificates(text: &str) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut body: Option<String> = None;
    for line in text.lines().map(str::trim) {
        match (&mut body, line) {
            (None, "-----BEGIN CERTIFICATE-----") => body = Some(String::new()),
            (Some(b), "-----END CERTIFICATE-----") => {
                out.extend(unbase64(b));
                body = None;
            }
            (Some(b), l) => b.push_str(l),
            _ => {}
        }
    }
    out
}

/// The bytes that base64 text stands for, or nothing if it is not base64.
fn unbase64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for c in text.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=') {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        acc = acc << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// The authorities whose word on a server is taken: the usual ones, and whatever `--ca-file` or
/// `SWISH_CA_FILE` adds, for networks that put a certificate of their own in between.
pub fn roots() -> rustls::RootCertStore {
    let mut roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
    if let Some(file) = crate::settings::certificates() {
        match std::fs::read_to_string(&file) {
            Ok(text) => {
                let certs = pem_certificates(&text);
                let (added, _) = roots.add_parsable_certificates(certs.into_iter().map(rustls::pki_types::CertificateDer::from));
                if added == 0 {
                    eprintln!("{file}: no certificate in it could be read");
                }
            }
            Err(e) => eprintln!("{file}: {e}"),
        }
    }
    roots
}

/// Is this address on the machine itself? Nothing goes between a machine and itself.
fn local(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(d)) => d.eq_ignore_ascii_case("localhost") || d.to_ascii_lowercase().ends_with(".localhost"),
        Some(url::Host::Ipv4(a)) => a.is_loopback(),
        Some(url::Host::Ipv6(a)) => a.is_loopback(),
        None => true,
    }
}

/// How long a request and its answer may take, and how long those of a file to keep: systems do not
/// take just any number for it.
const PATIENCE: Duration = Duration::from_secs(30);
const FOR_FILES: Duration = Duration::from_secs(7 * 24 * 3600);

fn build_agent(proxy: Option<String>, plain: bool) -> ureq::Agent {
    let mut b = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout(PATIENCE)
        .max_idle_connections(64)
        .max_idle_connections_per_host(12)
        .user_agent(USER_AGENT)
        .redirects(0);
    if let Some(p) = proxy {
        match ureq::Proxy::new(&p) {
            Ok(p) => b = b.proxy(p),
            Err(e) => eprintln!("--proxy: {p}: {e}"),
        }
    }
    if plain {
        return b.tls_connector(std::sync::Arc::new(crate::halt::Plain)).build();
    }
    // Marked as old for its lack of post-quantum key exchange; the other provider needs a C compiler and NASM.
    #[allow(deprecated)]
    let config = rustls::ClientConfig::builder_with_provider(std::sync::Arc::new(rustls::crypto::ring::default_provider())).with_safe_default_protocol_versions().map(|c| c.with_root_certificates(roots()).with_no_client_auth());
    match config {
        Ok(c) => b = b.tls_connector(std::sync::Arc::new(crate::halt::Secure(std::sync::Arc::new(c)))),
        Err(e) => eprintln!("--ca-file: {e}"),
    }
    b.build()
}

/// The connections that are secured, and the go-between and the file of certificates they were made with.
#[derive(Default)]
struct Secured {
    with: (Option<String>, Option<String>),
    through: Option<ureq::Agent>,
    direct: Option<ureq::Agent>,
}

/// The secured connections to use, through the go-between or not. When the user has set another
/// one, or other certificates, they are made afresh.
fn secured(between: Option<String>, direct: bool) -> ureq::Agent {
    static MADE: std::sync::Mutex<Option<Secured>> = std::sync::Mutex::new(None);
    let with = (between, crate::settings::certificates());
    let mut made = MADE.lock().unwrap_or_else(|e| e.into_inner());
    let made = made.get_or_insert_default();
    if made.with != with {
        *made = Secured { with: with.clone(), ..Secured::default() };
    }
    let (place, through) = if direct { (&mut made.direct, None) } else { (&mut made.through, with.0) };
    place.get_or_insert_with(|| build_agent(through, false)).clone()
}

/// The beginning of a request, over the connections every page and worker shares. These are made on
/// first network use, so local pages pay no TLS set-up cost. Those to the machine itself never pass
/// through a go-between.
fn begin(url: &Url, method: &str) -> ureq::Request {
    static PLAIN: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    let set = proxy();
    let direct = set.is_none() || local(url);
    // A connection that is not secured is made as if it were, by a connector that secures nothing:
    // only so does it pass through our hands, to be broken off (see `halt`). A go-between has to
    // know which it is.
    if let (true, "http", Some(host)) = (direct, url.scheme(), url.host_str()) {
        let port = url.port_or_known_default().unwrap_or(80);
        let mut like = url.clone();
        if like.set_scheme("https").and_then(|_| like.set_port(Some(port)).map_err(drop)).is_ok() {
            let named = url.port().map_or(host.to_string(), |p| format!("{host}:{p}"));
            return PLAIN.get_or_init(|| build_agent(None, true)).request(method, like.as_str()).set("Host", &named);
        }
    }
    secured(set, direct).request(method, url.as_str())
}

/// What is said of a request that was broken off.
const STOPPED: &str = "the load was stopped";
/// Stands among the headers of a page of which only the beginning is there. No header is called that.
pub const CUT: &str = ":cut";

/// What went wrong, without the disguise that plain connections go in.
fn plainly(e: String, url: &Url) -> String {
    let mut like = url.clone();
    if url.scheme() != "http" || like.set_scheme("https").is_err() || like.set_port(Some(url.port_or_known_default().unwrap_or(80))).is_err() {
        return e;
    }
    e.replace(like.as_str(), url.as_str())
}

/// An answer as it came over the network.
struct Answer {
    at: std::time::Instant,
    status: u16,
    /// Every header that came, by name, in small letters.
    headers: Vec<(String, Vec<String>)>,
    bytes: Vec<u8>,
    /// What went wrong before the body was whole, if anything did.
    short: Option<std::io::Error>,
}

impl Answer {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|h| h.0 == name).and_then(|h| h.1.first()).map(String::as_str)
    }

    /// As much of it as says what it is.
    fn outline(&self, url: &Url) -> Resource {
        let headers = self.headers.iter().filter(|h| h.0 != "set-cookie").map(|(n, v)| (n.clone(), v.join(", "))).collect();
        Resource { bytes: Vec::new(), content_type: self.header("content-type").unwrap_or("").to_ascii_lowercase(), url: url.clone(), status: self.status, headers }
    }

    /// Unpack the body. Of one that was cut short there is as much as can be made out.
    fn unpacked(&mut self) -> Result<Vec<u8>, String> {
        let encoding = self.header("content-encoding").unwrap_or("").to_string();
        let mut bytes = std::mem::take(&mut self.bytes);
        if !bytes.is_empty() {
            for e in encoding.rsplit(',') {
                bytes = decompress(bytes, e, self.short.is_some())?;
            }
        }
        Ok(bytes)
    }
}

/// Send a request and wait for all of the answer. That of a file to be kept goes to `into` as it
/// comes, whatever becomes of the page.
fn carry(req: ureq::Request, body: Option<&[u8]>, url: &Url, into: Option<crate::downloads::Taker>, progress: &crate::halt::Progress) -> Result<Answer, String> {
    let get = req.method() == "GET";
    let sent = match body {
        Some(b) => req.send_bytes(b),
        None => req.call(),
    };
    let resp = match sent {
        Ok(r) => r,
        Err(ureq::Error::Status(_, r)) => r,
        Err(e) => return Err(e.to_string()),
    };
    let mut a = Answer { at: std::time::Instant::now(), status: resp.status(), headers: Vec::new(), bytes: Vec::new(), short: None };
    for n in resp.headers_names() {
        let n = n.to_ascii_lowercase();
        if !a.headers.iter().any(|h| h.0 == n) {
            a.headers.push((n.clone(), resp.all(&n).into_iter().map(str::to_string).collect()));
        }
    }
    progress.begun.store(true, std::sync::atomic::Ordering::SeqCst);
    let outline = a.outline(url);
    if let Some(into) = into.filter(|i| i.wants(&outline)) {
        let id = into.take(outline, resp.into_reader(), get);
        a.headers.push((crate::downloads::COMING.into(), vec![id]));
        return Ok(a);
    }
    let Answer { bytes, short, .. } = &mut a;
    *short = resp.into_reader().take(MAX_BODY).read_to_end(bytes).err();
    Ok(a)
}

const MAX_BODY: u64 = 64 * 1024 * 1024;

fn guess_type(path: &str) -> &'static str {
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "html" | "htm" => "text/html",
        "xhtml" | "xht" => "application/xhtml+xml",
        "xml" | "xsl" => "application/xml",
        "mml" => "application/mathml+xml",
        "css" => "text/css",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "js" => "text/javascript",
        "txt" => "text/plain",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

/// Is this what an `integrity` attribute says it must be? Of the digests it names, those of the
/// strongest kind count, and one of them must be the digest of the bytes. Naming none we know asks nothing.
pub fn intact(wanted: &str, bytes: &[u8]) -> bool {
    use ring::digest::{digest, SHA256, SHA384, SHA512};
    let mut best = 0;
    let mut digests: Vec<Vec<u8>> = Vec::new();
    for token in wanted.split_ascii_whitespace() {
        let Some((kind, rest)) = token.split_once('-') else { continue };
        let rank = match kind.to_ascii_lowercase().as_str() {
            "sha256" => 1,
            "sha384" => 2,
            "sha512" => 3,
            _ => continue,
        };
        if rank > best {
            best = rank;
            digests.clear();
        }
        if rank == best {
            digests.push(base64_decode(rest.split('?').next().unwrap_or("")));
        }
    }
    let found = match best {
        0 => return true,
        1 => digest(&SHA256, bytes),
        2 => digest(&SHA384, bytes),
        _ => digest(&SHA512, bytes),
    };
    digests.iter().any(|d| d == found.as_ref())
}

pub fn base64_decode(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => continue,
        };
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}

fn percent_decode(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            if let Some(v) = s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

/// The particulars of an HTTP request.
struct Ask<'a> {
    headers: &'a [(String, String)],
    body: Option<&'a [u8]>,
    /// It is for a page to go to, rather than for something in one.
    document: bool,
    /// Neither send cookies nor take any.
    bare: bool,
    /// Do so once sent on to another origin than this address has.
    home: Option<&'a Url>,
    /// The origin to name as the one asking.
    origin: Option<&'a str>,
    /// What it is for, and how: see `told`.
    dest: &'static str,
    mode: &'static str,
    /// How far from whoever asks the servers were that had it until now: the farthest counts.
    far: std::cell::Cell<usize>,
}

/// How far an address is from the page that has it asked for.
const SITES: [&str; 3] = ["same-origin", "same-site", "cross-site"];

impl Ask<'_> {
    fn get() -> Ask<'static> {
        Ask { headers: &[], body: None, document: false, bare: false, home: None, origin: None, dest: "empty", mode: "no-cors", far: Default::default() }
    }
}

/// How a script's request treats other origins (`mode` and `credentials` of `fetch`).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    /// For a script to run, which it may be from anywhere: not one of `fetch`'s.
    Script,
    Cors,
    NoCors,
    SameOrigin,
}
impl Mode {
    fn name(self) -> &'static str {
        match self {
            Mode::SameOrigin => "same-origin",
            Mode::Cors => "cors",
            Mode::Script | Mode::NoCors => "no-cors",
        }
    }
}

/// What a request is for, as servers hear it: nothing in particular has a name, too.
fn purpose(dest: &'static str) -> &'static str {
    if dest.is_empty() { "empty" } else { dest }
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Credentials {
    Omit,
    SameOrigin,
    Include,
}

/// What a page may be, for the servers asked for one.
const PAGES: &str = "text/html,application/xhtml+xml,application/xml;q=0.9,image/webp,*/*;q=0.8";

/// Does a response send the asker elsewhere?
fn leads_on(r: &Resource) -> bool {
    matches!(r.status, 301 | 302 | 303 | 307 | 308) && get_header(r, "location").is_some()
}

fn get_header<'a>(r: &'a Resource, name: &str) -> Option<&'a str> {
    r.headers.iter().find(|h| h.0 == name).map(|h| h.1.trim())
}

/// Headers that scripts may not set.
fn forbidden(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.starts_with("sec-")
        || n.starts_with("proxy-")
        || matches!(
            n.as_str(),
            "accept-charset" | "accept-encoding" | "access-control-request-headers" | "access-control-request-method" | "connection" | "content-length" | "cookie" | "cookie2" | "date" | "dnt" | "expect" | "host" | "keep-alive" | "origin" | "referer" | "set-cookie" | "te" | "trailer" | "transfer-encoding" | "upgrade" | "via"
        )
}

/// Headers that scripts may send anywhere without asking first.
fn harmless((name, value): &(String, String)) -> bool {
    match name.to_ascii_lowercase().as_str() {
        "accept" | "accept-language" | "content-language" => value.len() <= 128,
        "content-type" => matches!(value.split(';').next().unwrap_or("").trim().to_ascii_lowercase().as_str(), "application/x-www-form-urlencoded" | "multipart/form-data" | "text/plain"),
        "range" => value.starts_with("bytes="),
        _ => false,
    }
}

/// How a server may pack what it answers. What is between browsers and servers that are not reached securely
/// does not always know the newer ways, so that there, as Chrome has it, they are not offered.
fn encodings(url: &Url) -> &'static str {
    if url.scheme() == "https" || local(url) { "gzip, deflate, br, zstd" } else { "gzip, deflate" }
}

/// Unpack a body. Of one that is `short`, its end missing, what there is before that will do.
fn decompress(bytes: Vec<u8>, encoding: &str, short: bool) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let end = |r: std::io::Result<usize>| r.map(drop).or_else(|e| if short { Ok(()) } else { Err(e.to_string()) });
    match encoding.trim().to_ascii_lowercase().as_str() {
        "zstd" => {
            let mut from = crate::zstd::Unpack::new(&bytes[..]);
            let got = from.by_ref().take(MAX_BODY).read_to_end(&mut out);
            if got.is_err() && short {
                out.extend(from.rest());
                out.truncate(MAX_BODY as usize);
            }
            end(got)?;
        }
        "br" => end(brotli_decompressor::Decompressor::new(&bytes[..], 16384).take(MAX_BODY).read_to_end(&mut out))?,
        "gzip" | "x-gzip" => end(flate2::read::MultiGzDecoder::new(&bytes[..]).take(MAX_BODY).read_to_end(&mut out))?,
        "deflate" if short => {
            use miniz_oxide::inflate::{decompress_to_vec_with_limit as bare, decompress_to_vec_zlib_with_limit as wrapped};
            let some = |r: Result<Vec<u8>, miniz_oxide::inflate::DecompressError>| r.unwrap_or_else(|e| e.output);
            out = some(wrapped(&bytes, MAX_BODY as usize));
            if out.is_empty() {
                out = some(bare(&bytes, MAX_BODY as usize));
            }
        }
        "deflate" => {
            // With a zlib wrapper, or, from some servers, without.
            let limit = MAX_BODY as usize;
            out = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&bytes, limit).or_else(|_| miniz_oxide::inflate::decompress_to_vec_with_limit(&bytes, limit)).map_err(|e| e.to_string())?;
        }
        _ => return Ok(bytes),
    }
    Ok(out)
}

/// What other origins have allowed when asked, until when.
static ALLOWED: std::sync::Mutex<Vec<(String, i64)>> = std::sync::Mutex::new(Vec::new());

impl Net {
    /// One that asks in the name of the same page.
    pub fn like(&self) -> Net {
        Net { page: self.page.clone(), top: self.top.clone(), opaque: self.opaque, refer: self.refer, client: self.client, ..Net::default() }
    }

    /// The origin of the page the requests are made for.
    pub fn origin(&self) -> String {
        self.page.as_ref().filter(|_| !self.opaque).map_or("null".to_string(), |p| p.origin().ascii_serialization())
    }

    /// Is an address of that page's own origin?
    pub fn owns(&self, url: &Url) -> bool {
        !self.opaque && self.page.as_ref().is_some_and(|p| p.origin() == url.origin())
    }

    /// Is a request one that another site's page makes, or has the user make? In a frame of another site's
    /// page, each is. Where the servers asked on the way lead from and to does not count, as in Chrome.
    pub fn crosses(&self, url: &Url) -> bool {
        self.opaque
            || self.page.as_ref().is_some_and(|p| matches!(p.scheme(), "http" | "https") && !crate::cookies::same_site(p, url))
            // (In one of the browser's own pages, the history say, it is the user who goes somewhere.)
            || self.sender.as_ref().is_some_and(|p| p.scheme() != "about" && !crate::cookies::same_site(p, url))
            || self.top.as_ref().is_some_and(|t| !crate::cookies::same_site(t, url))
    }

    /// The site among whose pages a request is made by another or to another: its cookies are kept for
    /// there alone. None for what a site asks of itself, and for the pages a user goes to.
    pub fn among(&self, url: &Url) -> Option<String> {
        let web = |u: &&Url| u.scheme().starts_with("http");
        let top = self.top.as_ref().or(self.page.as_ref().filter(web))?;
        let strange = |u: &Url| !crate::cookies::same_site(u, top);
        (strange(url) || self.page.as_ref().filter(web).is_some_and(strange)).then(|| crate::cookies::site(top))
    }

    /// What a server hears of where a request comes from and what for (Fetch Metadata Request Headers), if
    /// nobody on the way can read it. It can then refuse what other sites have no business asking for, and
    /// some refuse whoever goes by Chrome's name without saying this.
    fn told(&self, url: &Url, ask: &Ask) -> Vec<(&'static str, &'static str)> {
        let going = ask.mode == "navigate";
        let page = self.page.as_ref();
        let from = if going { self.sender.as_ref().or(page).or(self.top.as_ref()) } else { page }.filter(|p| p.scheme() != "about");
        let site = from.map_or("none", |p| {
            let here = if self.opaque || !p.scheme().starts_with("http") {
                2
            } else if p.origin() == url.origin() {
                0
            } else {
                2 - crate::cookies::same_site(p, url) as usize
            };
            ask.far.set(ask.far.get().max(here));
            SITES[ask.far.get()]
        });
        if url.scheme() != "https" && !local(url) {
            return Vec::new();
        }
        let mut out = vec![("Sec-Fetch-Site", site), ("Sec-Fetch-Mode", ask.mode), ("Sec-Fetch-Dest", ask.dest)];
        if going && from.is_none() {
            out.push(("Sec-Fetch-User", "?1"));
        }
        out
    }

    /// The same as for `Ask::get`, for a page to go to or the document of a frame.
    fn going(&self) -> Ask<'static> {
        Ask { document: self.page.is_none(), mode: "navigate", dest: if self.framed || self.top.is_some() { "iframe" } else { "document" }, ..Ask::get() }
    }

    /// Carry out an HTTP request, following redirects.
    fn exchange(&mut self, url: &Url, method: &str, ask: &Ask) -> Result<Resource, String> {
        let (mut url, mut method, mut body) = (url.clone(), method.to_string(), ask.body);
        // A page, or the document of a frame: whoever has the address in its scope may answer.
        let framed = std::mem::take(&mut self.framed);
        let page = (ask.document || framed) && !self.bypass;
        let mut client = None;
        for _ in 0..20 {
            // What a secure page brings in comes securely too, and some sites insist on it.
            if url.scheme() == "http" && !matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")) && (self.page.as_ref().or(self.top.as_ref()).is_some_and(|p| p.scheme().starts_with("https")) || crate::cookies::https_only(&url)) {
                let _ = url.set_scheme("https");
            }
            if !ask.document && crate::trackers::refused(self.page.as_ref(), &url) {
                return Err(format!("{} follows people from site to site, and is not asked", url.host_str().unwrap_or("")));
            }
            let served = if page {
                let mut headers = ask.headers.to_vec();
                headers.push(("Accept".into(), PAGES.into()));
                let q = crate::service::Ask { url: &url, method: &method, headers: &headers, body, mode: "navigate", credentials: "include", dest: if framed || self.top.is_some() { "iframe" } else { "document" }, redirect: Redirect::Manual, referrer: self.page.as_ref().and_then(|p| self.refer.told(p, &url)).unwrap_or_default(), reload: self.again };
                let (got, who) = crate::service::navigate(self, &q);
                std::mem::replace(&mut client, who).iter().for_each(|c| crate::service::not_wanted(c));
                got
            } else {
                crate::service::Got::Pass
            };
            let mut r = match served {
                crate::service::Got::Response(r) => r,
                crate::service::Got::Failed(e) => return Err(e),
                crate::service::Got::Pass => self.once(&url, &method, body, ask)?,
            };
            let next = match r.status {
                301 | 302 | 303 | 307 | 308 => get_header(&r, "location").and_then(|l| url.join(l).ok()),
                _ => None,
            };
            let Some(mut next) = next.filter(|_| self.redirect != Redirect::Manual) else {
                r.headers.extend(client.map(|c| (":client".to_string(), c)));
                return Ok(r);
            };
            if self.redirect == Redirect::Error {
                return Err("the server sends the asker elsewhere".into());
            }
            if !matches!(next.scheme(), "http" | "https") {
                return Err(format!("redirected to {next}"));
            }
            if next.fragment().is_none() {
                next.set_fragment(url.fragment());
            }
            if (r.status == 303 && method != "HEAD") || (matches!(r.status, 301 | 302) && method == "POST") {
                method = "GET".into();
                body = None;
            }
            url = next;
        }
        Err("too many redirects".into())
    }

    /// One request and its response, written down for the developer tools if they are looking.
    fn once(&mut self, url: &Url, method: &str, body: Option<&[u8]>, ask: &Ask) -> Result<Resource, String> {
        let mut watch = crate::devtools::watch(self.page.as_ref(), url, method);
        let out = self.once_unseen(url, method, body, ask, &mut watch);
        crate::devtools::seen(watch, &out);
        out
    }

    /// One request and its response, from the cache if that will do.
    fn once_unseen(&mut self, url: &Url, method: &str, body: Option<&[u8]>, ask: &Ask, watch: &mut Option<crate::devtools::Watch>) -> Result<Resource, String> {
        let bare = ask.bare || (self.opaque && !ask.document) || ask.home.is_some_and(|h| h.origin() != url.origin());
        let (cross, part) = (self.crosses(url), self.among(url));
        // The user is taken there, and sees in the address whose page it is.
        let gone = ask.document && self.top.is_none();
        let cacheable = method == "GET" && body.is_none() && !ask.headers.iter().any(|h| !harmless(h) || h.0.eq_ignore_ascii_case("range"));
        let key = format!("{}{} {} {}", self.top.as_ref().map(|t| crate::cookies::site(t) + " / ").unwrap_or_default(), self.page.as_ref().map(crate::cookies::site).unwrap_or_default(), if bare { "-" } else { "" }.to_string() + ask.origin.unwrap_or(""), url);
        let mut known = if cacheable { crate::cache::get(&key) } else { None };
        if let Some(e) = known.take_if(|e| !self.again && e.fresh()) {
            watch.iter_mut().for_each(|w| w.cached = true);
            return Ok(Resource { bytes: e.bytes, content_type: e.content_type, url: e.url, status: 200, headers: e.headers });
        }
        let mut req = begin(url, method);
        // A file may take longer than anything else: how long is then up to us, where the connection
        // passes through our hands.
        let long = self.into.is_some() && (url.scheme() == "https" || proxy().is_none() || local(url));
        let patience = self.patience.unwrap_or(PATIENCE);
        if long || self.patience.is_some() {
            req = req.timeout(if long { FOR_FILES } else { patience });
        }
        let given = |n: &str| ask.headers.iter().any(|h| h.0.eq_ignore_ascii_case(n));
        for (k, v) in ask.headers {
            if k.eq_ignore_ascii_case("authorization") && ask.home.is_some_and(|h| h.origin() != url.origin()) {
                continue;
            }
            req = if body.is_none() && k.eq_ignore_ascii_case("content-type") { req } else { req.set(k, v) };
        }
        if !given("accept") {
            req = req.set("Accept", if ask.document { PAGES } else { "*/*" });
        }
        if !given("accept-language") {
            req = req.set("Accept-Language", "en-US,en;q=0.9");
        }
        if !given("accept-encoding") {
            req = req.set("Accept-Encoding", encodings(url));
        }
        for (k, v) in hints(url) {
            req = req.set(k, &v);
        }
        for (k, v) in self.told(url, ask) {
            req = req.set(k, v);
        }
        if let Some(o) = ask.origin {
            req = req.set("Origin", o);
        }
        // Unless the page says otherwise: the whole address to its own origin, and to others only where it is from.
        // The document of a frame may have been asked for by another page than the one around it.
        if let Some(from) = self.page.as_ref().and_then(|p| self.refer.told(self.sender.as_ref().unwrap_or(p), url)) {
            req = req.set("Referer", &from);
        }
        if !bare {
            let cookies = crate::cookies::header_in(url, cross, gone && matches!(method, "GET" | "HEAD"), part.as_deref());
            if !cookies.is_empty() {
                req = req.set("Cookie", &cookies);
            }
        }
        for (k, v) in known.iter().flat_map(|e| e.questions()) {
            req = req.set(k, v);
        }
        watch.iter_mut().for_each(|w| w.sends(&req, body));
        let (own, to, into) = (body.map(<[u8]>::to_vec), url.clone(), self.into.clone());
        let most = if long { crate::halt::Patience::Until(std::time::Instant::now() + patience) } else { crate::halt::Patience::Any };
        let got = crate::halt::aside(move |p| crate::halt::patient(most, || carry(req, own.as_deref(), &to, into, p)), drop);
        let mut a = got.unwrap_or_else(|| Err(STOPPED.into())).map_err(|e| plainly(e, url))?;
        watch.iter_mut().for_each(|w| w.answered(a.at));
        let length_known = a.header("content-length").is_some();
        let (content_type, status) = (a.header("content-type").unwrap_or("").to_ascii_lowercase(), a.status);
        let mut headers: Vec<(String, String)> = Vec::new();
        for (n, all) in &a.headers {
            if n == "set-cookie" {
                watch.iter_mut().for_each(|w| all.iter().for_each(|v| w.hears(n, v)));
                if !bare {
                    all.iter().for_each(|v| crate::cookies::set_in(url, v, cross && !gone, part.as_deref()));
                }
            } else {
                headers.push((n.clone(), all.join(", ")));
            }
        }
        if let Some(h) = headers.iter().find(|h| h.0 == "strict-transport-security") {
            crate::cookies::insist_on_https(url, &h.1);
        }
        if let (304, Some(mut e)) = (status, known) {
            watch.iter_mut().for_each(|w| w.still_good = true);
            e.renew(&key, &headers);
            return Ok(Resource { bytes: e.bytes, content_type: e.content_type, url: e.url, status: 200, headers: e.headers });
        }
        // Of a page that is stopped what has come is shown; nothing else is of use in part.
        let cut = a.short.is_some() && crate::halt::over();
        if cut && !ask.document {
            return Err(STOPPED.into());
        }
        if let Some(e) = a.short.as_ref().filter(|_| !cut) {
            // A body with no declared length ends when the server closes the connection, and
            // many servers do that without a TLS close_notify: keep what arrived.
            if length_known || e.kind() != std::io::ErrorKind::UnexpectedEof {
                return Err(e.to_string());
            }
        }
        if !cut {
            a.short = None;
        }
        let bytes = a.unpacked()?;
        if cut {
            headers.push((CUT.into(), String::new()));
            return Ok(Resource { bytes, content_type, url: url.clone(), status, headers });
        }
        let r = Resource { bytes, content_type, url: url.clone(), status, headers };
        if cacheable && !r.headers.iter().any(|h| h.0 == crate::downloads::COMING) {
            crate::cache::put(&key, &r);
        }
        Ok(r)
    }

    /// A request made by a script, within what other origins allow it.
    pub fn for_script(&mut self, url: &Url, method: &str, headers: &[(String, String)], body: Option<&[u8]>, mode: Mode, credentials: Credentials) -> Result<Resource, String> {
        if let Some(s) = self.scripts.clone().filter(|_| mode == Mode::Script) {
            return s.get(self, url);
        }
        let dest = purpose(self.dest);
        let Some(page) = self.page.clone().filter(|_| matches!(url.scheme(), "http" | "https") && mode != Mode::Script) else { return self.request(url, method, headers, body) };
        if let Some(done) = self.served(url, method, headers, body, mode, credentials) {
            return done.map(|r| match crate::service::aside(&r, ":type") {
                Some("opaqueredirect") => crate::service::hide(r, "opaqueredirect"),
                Some(t) if t.starts_with("opaque") => crate::service::hide(r, "opaque"),
                _ => r,
            });
        }
        let headers: Vec<(String, String)> = headers.iter().filter(|h| !forbidden(&h.0)).cloned().collect();
        let (origin, own) = (self.origin(), self.owns(url));
        let bare = credentials == Credentials::Omit || (credentials == Credentials::SameOrigin && !own);
        let mut ask = Ask { headers: &headers, body, bare, home: (credentials == Credentials::SameOrigin).then_some(&page), origin: (!own || !matches!(method, "GET" | "HEAD")).then_some(&origin), dest, mode: mode.name(), ..Ask::get() };
        if own {
            let r = self.exchange(url, method, &ask)?;
            if self.redirect == Redirect::Manual && leads_on(&r) {
                return Ok(crate::service::hide(r, "opaqueredirect"));
            }
            // Sent on to another origin, it is that one's to say whether it may be read.
            if r.url.origin() != page.origin() && mode == Mode::NoCors {
                return Ok(crate::service::hide(r, "opaque"));
            }
            return if r.url.origin() == page.origin() { Ok(r) } else { allow(r, &origin, credentials == Credentials::Include) };
        }
        match mode {
            Mode::SameOrigin => return Err("not the same origin".into()),
            Mode::NoCors => {
                let plain: Vec<(String, String)> = headers.iter().filter(|h| harmless(h)).cloned().collect();
                ask.headers = &plain;
                let r = self.exchange(url, method, &ask)?;
                // It was made, and that is all the script gets to know. What came back is kept out of
                // its sight, for a cache or a page to have.
                return Ok(crate::service::hide(r, "opaque"));
            }
            Mode::Cors | Mode::Script => {}
        }
        let mut odd: Vec<String> = headers.iter().filter(|h| !harmless(h)).map(|h| h.0.to_ascii_lowercase()).collect();
        odd.sort();
        odd.dedup();
        if !odd.is_empty() || !matches!(method, "GET" | "HEAD" | "POST") {
            let key = format!("{origin} {url} {method} {odd:?} {bare}");
            let now = crate::cookies::now();
            let known = {
                let mut a = ALLOWED.lock().unwrap();
                a.retain(|a| a.1 > now);
                a.iter().any(|a| a.0 == key)
            };
            if !known {
                let mut q = vec![("Access-Control-Request-Method".to_string(), method.to_string())];
                if !odd.is_empty() {
                    q.push(("Access-Control-Request-Headers".to_string(), odd.join(",")));
                }
                let r = self.once(url, "OPTIONS", None, &Ask { headers: &q, bare: true, origin: Some(&origin), mode: "cors", ..Ask::get() })?;
                let list = |n: &str| get_header(&r, n).unwrap_or("").split(',').map(|s| s.trim().to_ascii_lowercase()).collect::<Vec<_>>();
                let (methods, names) = (list("access-control-allow-methods"), list("access-control-allow-headers"));
                let any = |l: &[String]| bare && l.iter().any(|m| m == "*");
                let fine = (200..300).contains(&r.status)
                    && (matches!(method, "GET" | "HEAD" | "POST") || any(&methods) || methods.contains(&method.to_ascii_lowercase()))
                    && odd.iter().all(|h| names.contains(h) || (any(&names) && h != "authorization"));
                let age = get_header(&r, "access-control-max-age").and_then(|a| a.parse::<i64>().ok()).unwrap_or(5).min(7200);
                allow(r, &origin, !bare)?;
                if !fine {
                    return Err("the other origin does not allow this request".into());
                }
                ALLOWED.lock().unwrap().push((key, now + age));
            }
        }
        let r = self.exchange(url, method, &ask)?;
        if self.redirect == Redirect::Manual && leads_on(&r) {
            return Ok(crate::service::hide(r, "opaqueredirect"));
        }
        allow(r, &origin, !bare)
    }

    /// Have the service worker of the page answer, if it has one and that wants to.
    fn served(&mut self, url: &Url, method: &str, headers: &[(String, String)], body: Option<&[u8]>, mode: Mode, credentials: Credentials) -> Option<Result<Resource, String>> {
        let dest = std::mem::take(&mut self.dest);
        if self.bypass {
            return None;
        }
        let client = if self.client != 0 { self.client } else { crate::service::here() };
        if client == 0 {
            return None;
        }
        let mut given = headers.to_vec();
        if !given.iter().any(|h| h.0.eq_ignore_ascii_case("accept")) {
            given.push(("accept".into(), "*/*".into()));
        }
        let ask = crate::service::Ask {
            url,
            method,
            headers: &given,
            body,
            mode: mode.name(),
            credentials: match credentials {
                Credentials::Include => "include",
                Credentials::SameOrigin => "same-origin",
                Credentials::Omit => "omit",
            },
            dest,
            redirect: self.redirect,
            referrer: self.page.as_ref().and_then(|p| self.refer.told(p, url)).unwrap_or_default(),
            reload: self.again,
        };
        // The script of a worker is asked of whoever has its address in its scope.
        let (got, made) = if dest == "worker" { crate::service::navigate(self, &ask) } else { (crate::service::intercept(client, &ask), None) };
        let r = match got {
            crate::service::Got::Pass => {
                made.iter().for_each(|c| crate::service::not_wanted(c));
                return None;
            }
            crate::service::Got::Failed(e) => return Some(Err(e)),
            crate::service::Got::Response(mut r) => {
                r.headers.extend(made.map(|c| (":client".to_string(), c)));
                r
            }
        };
        // What it answered may lead elsewhere, which is then asked for as any other thing is.
        if self.redirect == Redirect::Follow && leads_on(&r) {
            self.hops += 1;
            let next = get_header(&r, "location").and_then(|l| url.join(l).ok()).filter(|u| self.hops < 20 && matches!(u.scheme(), "http" | "https"));
            let out = match next {
                Some(u) => self.for_script(&u, method, headers, body, mode, credentials),
                None => Err("the service worker leads nowhere".into()),
            };
            self.hops -= 1;
            return Some(out);
        }
        Some(Ok(r))
    }

    /// Fetch something for a page, saying what it is for.
    pub fn fetch_for(&mut self, dest: &'static str, url: &Url) -> Result<Resource, String> {
        self.dest = dest;
        let out = self.fetch(url);
        self.dest = "";
        out
    }

    /// Fetch the document of a frame of this page's own origin.
    pub fn fetch_frame(&mut self, url: &Url) -> Result<Resource, String> {
        self.framed = matches!(url.scheme(), "http" | "https");
        let out = self.fetch(url);
        self.framed = false;
        out
    }

    pub fn fetch(&mut self, url: &Url) -> Result<Resource, String> {
        if let Some((kind, body)) = self.post.take() {
            let headers = [("Content-Type".into(), kind)];
            let ask = Ask { headers: &headers, body: Some(&body), document: true, ..self.going() };
            return self.exchange(url, "POST", &ask);
        }
        self.request(url, "GET", &[], None)
    }

    /// Load a URL with the given HTTP method, request headers and body (which only http(s) uses).
    pub fn request(&mut self, url: &Url, method: &str, headers: &[(String, String)], body: Option<&[u8]>) -> Result<Resource, String> {
        if method == "GET" && !self.warm.is_empty() {
            if let Some(r) = self.warm.remove(url.as_str()) {
                return Ok(r);
            }
        }
        // What comes from the disk or out of the address itself is a request too, to the developer tools.
        if !matches!(url.scheme(), "http" | "https" | "about") {
            if let Some(watch) = crate::devtools::watch(self.page.as_ref(), url, method) {
                let out = self.local(url, method, headers, body);
                crate::devtools::seen(Some(watch), &out);
                return out;
            }
        }
        self.local(url, method, headers, body)
    }

    fn local(&mut self, url: &Url, method: &str, headers: &[(String, String)], body: Option<&[u8]>) -> Result<Resource, String> {
        let dest = purpose(self.dest);
        match url.scheme() {
            "about" => Ok(Resource::local(Vec::new(), "text/html".into(), url)),
            // Only a page from the disk may look at the disk.
            "file" if self.page.as_ref().is_some_and(|p| p.scheme() != "file") => Err("a web page may not read local files".into()),
            "file" => {
                let path = url.to_file_path().map_err(|_| format!("bad file URL {url}"))?;
                let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                Ok(Resource::local(bytes, guess_type(url.path()).into(), url))
            }
            "data" => {
                let s = url.as_str();
                let rest = &s[5..];
                let comma = rest.find(',').ok_or("malformed data URL")?;
                let (meta, payload) = (&rest[..comma], &rest[comma + 1..]);
                let is_b64 = meta.to_ascii_lowercase().ends_with(";base64");
                let mime = meta.split(';').next().unwrap_or("");
                let bytes = if is_b64 { base64_decode(&String::from_utf8_lossy(&percent_decode(payload))) } else { percent_decode(payload) };
                Ok(Resource::local(bytes, if mime.is_empty() { "text/plain".into() } else { mime.to_ascii_lowercase() }, url))
            }
            "blob" => {
                let known = crate::workers::blob(url.as_str()).filter(|_| method == "GET" && self.page.as_ref().is_none_or(|p| crate::workers::own_blob(url, if self.opaque { "null".into() } else { crate::js::origin_text(p) })));
                let (kind, bytes) = known.ok_or("no such blob")?;
                Ok(Resource::local(bytes.to_vec(), kind, url))
            }
            "http" | "https" if self.page.is_some() && !self.framed => match self.served(url, method, headers, body, Mode::NoCors, Credentials::Include) {
                Some(done) => done,
                // Fonts are for the page to read, and so only for those whom their server lets.
                None => self.exchange(url, method, &Ask { headers, body, dest, mode: if dest == "font" { "cors" } else { "no-cors" }, ..Ask::get() }),
            },
            "http" | "https" => {
                let ask = Ask { headers, body, ..self.going() };
                self.exchange(url, method, &ask)
            }
            "chrome-extension" | "moz-extension" => match crate::ext::resource(url) {
                Some(bytes) => Ok(Resource::local(bytes, guess_type(url.path()).into(), url)),
                None => Err(format!("no such extension file: {url}")),
            },
            other => Err(format!("unsupported URL scheme: {other}")),
        }
    }
}

/// Let a script of `origin` have a response from elsewhere, if that says it may.
fn allow(mut r: Resource, origin: &str, credentials: bool) -> Result<Resource, String> {
    let who = get_header(&r, "access-control-allow-origin").unwrap_or("");
    if !(who == origin || (who == "*" && !credentials)) || (credentials && get_header(&r, "access-control-allow-credentials") != Some("true")) {
        return Err("the other origin does not allow this page to read it".into());
    }
    let shown: Vec<String> = get_header(&r, "access-control-expose-headers").unwrap_or("").split(',').map(|s| s.trim().to_ascii_lowercase()).collect();
    let all = !credentials && shown.iter().any(|s| s == "*");
    r.headers.retain(|h| all || shown.contains(&h.0) || matches!(h.0.as_str(), "cache-control" | "content-language" | "content-length" | "content-type" | "expires" | "last-modified" | "pragma"));
    Ok(r)
}

/// A byte of windows-1252, which is what pages mean by "iso-8859-1" too: Latin-1 but for 0x80 to
/// 0x9F, where it has punctuation and letters instead of controls.
fn windows_1252(b: u8) -> char {
    match b {
        0x80..=0x9F => crate::html::WIN1252[(b - 0x80) as usize],
        _ => b as char,
    }
}

/// Decode bytes to text, honouring a BOM or declared legacy single-byte charset.
pub fn decode_text(bytes: &[u8], content_type: &str) -> String {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(&bytes[3..]).into_owned();
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]).to_ascii_lowercase();
    let declared_latin = |s: &str| s.contains("iso-8859-1") || s.contains("windows-1252") || s.contains("latin1") || s.contains("us-ascii");
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) if declared_latin(content_type) || declared_latin(&head) || !content_type.contains("utf-8") => bytes.iter().map(|&b| windows_1252(b)).collect(),
        Err(_) => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// The release of Chrome whose names the browser goes by: sites give other names less, or nothing.
macro_rules! chrome {
    () => {
        "159"
    };
}
macro_rules! agent {
    ($system:literal) => {
        concat!("Mozilla/5.0 (", $system, ") AppleWebKit/537.36 (KHTML, like Gecko) Chrome/", chrome!(), ".0.0.0 Safari/537.36 Swish/0.1")
    };
}

/// How the browser introduces itself: as Chrome does, with its own name at the end, like Edge and Opera.
/// The system is one of three that never change, as in Chrome, so that it tells little of whose it is.
pub const USER_AGENT: &str = if cfg!(windows) {
    agent!("Windows NT 10.0; Win64; x64")
} else if cfg!(target_os = "macos") {
    agent!("Macintosh; Intel Mac OS X 10_15_7")
} else {
    agent!("X11; Linux x86_64")
};

/// The names and releases behind it (User-Agent Client Hints, 3): the engine pages are to take it for,
/// the browser itself, and one that is nobody's, so that sites do not count on a fixed list.
pub const BRANDS: [(&str, &str); 3] = [("Chromium", chrome!()), ("Swish", "0"), ("Not?A_Brand", "24")];

/// The system by the name that client hints have for it.
pub const SYSTEM: &str = if cfg!(windows) {
    "Windows"
} else if cfg!(target_os = "macos") {
    "macOS"
} else {
    "Linux"
};

/// What servers are told without asking for it, if nobody on the way can read it.
fn hints(url: &Url) -> Vec<(&'static str, String)> {
    if url.scheme() != "https" && !local(url) {
        return Vec::new();
    }
    let brands: Vec<String> = BRANDS.iter().map(|(n, v)| format!("\"{n}\";v=\"{v}\"")).collect();
    vec![("Sec-CH-UA", brands.join(", ")), ("Sec-CH-UA-Mobile", "?0".into()), ("Sec-CH-UA-Platform", format!("\"{SYSTEM}\""))]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn a_page_says_how_much_of_its_address_is_told() {
        // Referrer Policy, 3: the policies, and 8.3: what each one tells.
        let from = Url::parse("https://user:secret@site.example/dir/page?q=1#part").unwrap();
        let (same, cross, down) = (Url::parse("https://site.example/x").unwrap(), Url::parse("https://other.example/x").unwrap(), Url::parse("http://other.example/x").unwrap());
        let told = |p: &str| {
            let p = Referrer::parse(p).unwrap();
            let short = |u: &Url| p.told(&from, u).map(|t| if t == "https://site.example/dir/page?q=1" { "whole" } else if t == "https://site.example/" { "origin" } else { "?" }).unwrap_or("-");
            format!("{} {} {}", short(&same), short(&cross), short(&down))
        };
        assert_eq!(told("no-referrer"), "- - -");
        assert_eq!(told("no-referrer-when-downgrade"), "whole whole -");
        assert_eq!(told("origin"), "origin origin origin");
        assert_eq!(told("origin-when-cross-origin"), "whole origin origin");
        assert_eq!(told("same-origin"), "whole - -");
        assert_eq!(told("strict-origin"), "origin origin -");
        assert_eq!(told("strict-origin-when-cross-origin"), "whole origin -");
        assert_eq!(told("unsafe-url"), "whole whole whole");
        // The last name that is known counts; nothing known is no policy.
        assert_eq!(Referrer::parse("no-referrer, something-new"), Some(Referrer::No));
        assert_eq!(Referrer::parse("origin, Unsafe-URL "), Some(Referrer::Unsafe));
        assert_eq!((Referrer::parse(""), Referrer::parse("never")), (None, None));
        assert_eq!(Referrer::default(), Referrer::StrictOriginWhenCross);
        // A page that was not fetched over the network tells nothing.
        assert_eq!(Referrer::Unsafe.told(&Url::parse("file:///C:/a.html").unwrap(), &same), None);
    }

    #[test]
    fn certificates_are_read_from_pem_and_local_addresses_go_direct() {
        // Two certificates among other things; what is not base64 is passed over.
        let pem = "junk\n-----BEGIN CERTIFICATE-----\nAQID\nBA==\n-----END CERTIFICATE-----\n-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----\n -----BEGIN CERTIFICATE----- \n/+8=\n-----END CERTIFICATE-----\n-----BEGIN CERTIFICATE-----\n!!\n-----END CERTIFICATE-----\n";
        assert_eq!(pem_certificates(pem), vec![vec![1, 2, 3, 4], vec![0xff, 0xef]]);
        assert_eq!((unbase64("TWFu"), unbase64("TWE="), unbase64("TQ=="), unbase64("*")), (Some(b"Man".to_vec()), Some(b"Ma".to_vec()), Some(b"M".to_vec()), None));
        // The usual authorities are always there.
        assert!(roots().len() > 50);
        let is_local = |u: &str| local(&Url::parse(u).unwrap());
        assert!(is_local("http://localhost:8080/") && is_local("http://127.0.0.1/") && is_local("http://[::1]/") && is_local("http://app.localhost/"));
        assert!(!is_local("https://example.com/") && !is_local("http://10.0.0.1/") && !is_local("http://localhost.example.com/"));
    }

    /// A server that answers each request, given whole as text, with the bytes of a response.
    fn serve(answer: fn(&str) -> Vec<u8>) -> Url {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                std::thread::spawn(move || {
                    let (mut all, mut buf) = (Vec::new(), [0u8; 4096]);
                    loop {
                        let text = String::from_utf8_lossy(&all).to_string();
                        if let Some(end) = text.find("\r\n\r\n") {
                            let length = text.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length: ").and_then(|n| n.trim().parse::<usize>().ok())).unwrap_or(0);
                            if all.len() >= end + 4 + length {
                                break;
                            }
                        }
                        match stream.read(&mut buf) {
                            Ok(n) if n > 0 => all.extend_from_slice(&buf[..n]),
                            _ => return,
                        }
                    }
                    let _ = stream.write_all(&answer(&String::from_utf8_lossy(&all)));
                });
            }
        });
        Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap()
    }

    fn reply(status: &str, headers: &str, body: &[u8]) -> Vec<u8> {
        let mut out = format!("HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n", body.len()).into_bytes();
        out.extend_from_slice(body);
        out
    }

    fn path(request: &str) -> &str {
        request.split(' ').nth(1).unwrap_or("/")
    }

    fn sent<'a>(request: &'a str, name: &str) -> &'a str {
        request.split("\r\n\r\n").next().unwrap().lines().skip(1).find_map(|l| l.split_once(": ").filter(|h| h.0.eq_ignore_ascii_case(name))).map_or("-", |h| h.1)
    }

    fn text(r: &Resource) -> String {
        String::from_utf8_lossy(&r.bytes).to_string()
    }

    fn redirecting(request: &str) -> Vec<u8> {
        let to = |status: &str, to: &str| reply(status, &format!("Location: {to}\r\n"), b"");
        match path(request) {
            "/301" => to("301 Moved Permanently", "/echo"),
            "/302" => to("302 Found", "echo"),
            "/303" => to("303 See Other", "/echo"),
            "/307" => to("307 Temporary Redirect", "/echo"),
            "/308" => to("308 Permanent Redirect", "/echo"),
            "/own" => to("302 Found", "/echo#own"),
            "/round" => to("302 Found", "/round"),
            "/away" => to("302 Found", "data:text/html,away"),
            "/nowhere" => reply("302 Found", "", b"stay"),
            "/300" => reply("300 Multiple Choices", "Location: /echo\r\n", b"choose"),
            _ => reply("200 OK", "Content-Type: text/plain\r\n", format!("{} {} [{}]", request.split(' ').next().unwrap(), sent(request, "content-type"), request.split("\r\n\r\n").nth(1).unwrap_or("")).as_bytes()),
        }
    }

    #[test]
    fn redirects_are_followed_as_the_status_says() {
        let at = serve(redirecting);
        let mut net = Net::default();
        let mut post = |p: &str| {
            net.post = Some(("text/x-test".into(), b"a=1".to_vec()));
            let r = net.fetch(&at.join(p).unwrap()).unwrap();
            assert_eq!(r.url.path(), "/echo");
            text(&r)
        };
        // What was posted is asked for with GET after 301, 302 and 303, and posted again after 307 and 308.
        assert_eq!(post("/301"), "GET - []");
        assert_eq!(post("/302"), "GET - []");
        assert_eq!(post("/303"), "GET - []");
        assert_eq!(post("/307"), "POST text/x-test [a=1]");
        assert_eq!(post("/308"), "POST text/x-test [a=1]");
        assert_eq!(post("/echo"), "POST text/x-test [a=1]");
        // The form is sent once: the next fetch is an ordinary one.
        assert_eq!(text(&net.fetch(&at.join("/echo").unwrap()).unwrap()), "GET - []");
        // Other methods stay as they are but for 303.
        let mut with = |m: &str, p: &str| text(&net.request(&at.join(p).unwrap(), m, &[("Content-Type".to_string(), "text/x-test".to_string())], Some(b"b")).unwrap());
        assert_eq!(with("PUT", "/301"), "PUT text/x-test [b]");
        assert_eq!(with("PUT", "/302"), "PUT text/x-test [b]");
        assert_eq!(with("PUT", "/303"), "GET - []");
        assert_eq!(with("DELETE", "/307"), "DELETE text/x-test [b]");
    }

    #[test]
    fn redirects_keep_the_fragment_and_come_to_an_end() {
        let at = serve(redirecting);
        let mut net = Net::default();
        let mut go = |p: &str| net.fetch(&at.join(p).unwrap());
        assert_eq!(go("/302#part").unwrap().url.as_str(), at.join("/echo#part").unwrap().as_str());
        assert_eq!(go("/own#part").unwrap().url.as_str(), at.join("/echo#own").unwrap().as_str());
        assert_eq!(go("/round").err().unwrap(), "too many redirects");
        assert!(go("/away").err().unwrap().starts_with("redirected to data:"));
        // Without anywhere to go, or without a status that sends on, the response is the answer.
        let r = go("/nowhere").unwrap();
        assert_eq!((r.status, text(&r).as_str()), (302, "stay"));
        let r = go("/300").unwrap();
        assert_eq!((r.status, text(&r).as_str(), r.url.path()), (300, "choose", "/300"));
    }

    fn packed(request: &str) -> Vec<u8> {
        let plain = b"plain text, plain text, plain text";
        let gzip = |b: &[u8]| {
            let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
            e.write_all(b).unwrap();
            e.finish().unwrap()
        };
        let zstd = |b: &[u8]| ruzstd::encoding::compress_to_vec(b, ruzstd::encoding::CompressionLevel::Fastest);
        let coded = |how: &str, b: &[u8]| reply("200 OK", &format!("Content-Encoding: {how}\r\n"), b);
        match path(request) {
            "/gzip" => coded("gzip", &gzip(plain)),
            "/x-gzip" => coded("X-GZip", &gzip(plain)),
            "/zlib" => coded("deflate", &miniz_oxide::deflate::compress_to_vec_zlib(plain, 6)),
            "/raw" => coded("deflate", &miniz_oxide::deflate::compress_to_vec(plain, 6)),
            "/twice" => coded("deflate, gzip", &gzip(&miniz_oxide::deflate::compress_to_vec_zlib(plain, 6))),
            "/zstd" => coded("zstd", &zstd(plain)),
            "/zstds" => coded("ZSTD", &[zstd(&plain[..10]), zstd(&plain[10..])].concat()),
            "/layers" => coded("zstd, gzip", &gzip(&zstd(plain))),
            "/identity" => coded("identity", plain),
            "/torn" => coded("zstd", &zstd(plain)[..12]),
            "/broken" => coded("gzip", plain),
            "/empty" => coded("gzip", b""),
            "/asked" => reply("200 OK", "", sent(request, "accept-encoding").as_bytes()),
            _ => reply("404 Not Found", "Content-Type: Text/Plain; Charset=UTF-8\r\nX-Twice: a\r\nx-twice: b\r\n", b"none"),
        }
    }

    #[test]
    fn packed_bodies_are_unpacked() {
        let at = serve(packed);
        let mut net = Net::default();
        let mut go = |p: &str| net.fetch(&at.join(p).unwrap());
        for p in ["/gzip", "/x-gzip", "/zlib", "/raw", "/twice", "/zstd", "/zstds", "/layers", "/identity"] {
            assert_eq!(text(&go(p).unwrap()), "plain text, plain text, plain text", "{p}");
        }
        assert!(go("/broken").is_err() && go("/torn").is_err());
        assert_eq!(text(&go("/empty").unwrap()), "");
        assert_eq!(text(&go("/asked").unwrap()), "gzip, deflate, br, zstd");
        for (at, offered) in [("https://a.test/", "gzip, deflate, br, zstd"), ("http://localhost:1/", "gzip, deflate, br, zstd"), ("http://a.test/", "gzip, deflate")] {
            assert_eq!(encodings(&Url::parse(at).unwrap()), offered);
        }
        // A status that says no is still an answer, with its headers under lower-case names.
        let r = go("/missing").unwrap();
        assert_eq!((r.status, text(&r).as_str(), r.content_type.as_str()), (404, "none", "text/plain; charset=utf-8"));
        assert_eq!(get_header(&r, "x-twice"), Some("a, b"));
    }

    #[test]
    fn a_little_that_is_packed_does_not_become_too_much() {
        use ruzstd::encoding::{CompressionLevel, compress};
        let mut bomb = Vec::new();
        compress(std::io::repeat(0).take(MAX_BODY + (1 << 20)), &mut bomb, CompressionLevel::Fastest);
        assert!(bomb.len() < 1 << 20);
        assert_eq!(decompress(bomb, "zstd", false).unwrap().len(), MAX_BODY as usize);
        // Of a page that was stopped there is what came, also of what its frame kept back.
        let mut page = Vec::new();
        compress(&(0..50_000).map(|i| format!("line {i}\n")).collect::<String>().into_bytes()[..], &mut page, CompressionLevel::Fastest);
        let half = page[..page.len() / 2].to_vec();
        assert!(decompress(half.clone(), "zstd", false).is_err());
        let text = String::from_utf8(decompress(half, "zstd", true).unwrap()).unwrap();
        assert!(text.starts_with("line 0\nline 1\n") && text.len() > 100_000, "{}", text.len());
    }

    fn telling(request: &str) -> Vec<u8> {
        reply("200 OK", "", format!("{}|{}|{}", sent(request, "referer").replace(|c: char| c.is_ascii_digit(), ""), sent(request, "accept"), sent(request, "accept-language")).as_bytes())
    }

    #[test]
    fn requests_say_where_they_come_from() {
        let (at, other) = (serve(telling), serve(telling));
        let mut net = Net::default();
        // A page asked for by the user comes from nowhere.
        assert_eq!(text(&net.fetch(&at).unwrap()), "-|text/html,application/xhtml+xml,application/xml;q=0.9,image/webp,*/*;q=0.8|en-US,en;q=0.9");
        // What a page brings in from its own origin hears the page's address, without fragment or password.
        let mut page = at.join("/dir/page?q=1#part").unwrap();
        page.set_username("me").unwrap();
        page.set_password(Some("secret")).unwrap();
        net.page = Some(page);
        assert_eq!(text(&net.fetch(&at.join("/x").unwrap()).unwrap()), "http://...:/dir/page?q=|*/*|en-US,en;q=0.9");
        // Another origin hears only the origin.
        assert_eq!(text(&net.fetch(&other).unwrap()), "http://...:/|*/*|en-US,en;q=0.9");
        // And what a secure page brings in over plain HTTP hears nothing.
        net.page = Some(Url::parse("https://localhost/secret").unwrap());
        assert_eq!(text(&net.fetch(&at).unwrap()), "-|*/*|en-US,en;q=0.9");
        // Headers given replace the usual ones.
        net.page = None;
        let own = [("accept".to_string(), "text/x-test".to_string()), ("Accept-Language".to_string(), "mi".to_string())];
        assert_eq!(text(&net.request(&at, "GET", &own, None).unwrap()), "-|text/x-test|mi");
    }

    #[test]
    fn the_browser_goes_by_the_names_of_chrome_and_its_own() {
        fn names(request: &str) -> Vec<u8> {
            let all = ["user-agent", "sec-ch-ua", "sec-ch-ua-mobile", "sec-ch-ua-platform"];
            reply("200 OK", "", all.map(|n| sent(request, n)).join("|").as_bytes())
        }
        let said = text(&Net::default().fetch(&serve(names)).unwrap());
        let said: Vec<&str> = said.split('|').collect();
        assert!(said[0].starts_with("Mozilla/5.0 (") && said[0].ends_with(") AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36 Swish/0.1"), "{}", said[0]);
        assert_eq!(said[1], r#""Chromium";v="159", "Swish";v="0", "Not?A_Brand";v="24""#);
        assert_eq!(said[2..], ["?0", &format!("\"{SYSTEM}\"")]);
        // Over plain HTTP anybody on the way could read them.
        assert!(hints(&Url::parse("http://site.example/").unwrap()).is_empty());
        assert_eq!(hints(&Url::parse("https://site.example/").unwrap()).len(), 3);
    }

    #[test]
    fn servers_hear_where_a_request_comes_from_and_what_for() {
        fn heard(request: &str) -> Vec<u8> {
            if let Some(to) = path(request).strip_prefix("/to?") {
                return reply("302 Found", &format!("Location: {to}\r\n"), b"");
            }
            let all = ["site", "mode", "dest", "user"].map(|n| sent(request, &format!("sec-fetch-{n}")));
            reply("200 OK", "Access-Control-Allow-Origin: *\r\n", all.join(" ").as_bytes())
        }
        let (at, other) = (serve(heard), serve(heard));
        // Typed, and come to from a page of the same site or of another.
        let mut net = Net::default();
        assert_eq!(text(&net.fetch(&at).unwrap()), "none navigate document ?1");
        net.sender = Some(other.clone());
        assert_eq!(text(&net.fetch(&at).unwrap()), "same-site navigate document -");
        net.sender = Some(Url::parse("https://elsewhere.example/").unwrap());
        assert_eq!(text(&net.fetch(&at).unwrap()), "cross-site navigate document -");
        net.top = net.sender.clone();
        assert_eq!(text(&net.fetch(&at).unwrap()), "cross-site navigate iframe -");
        // What a page brings in.
        let mut net = Net { page: Some(at.clone()), ..Net::default() };
        assert_eq!(text(&net.fetch_for("image", &at.join("/i").unwrap()).unwrap()), "same-origin no-cors image -");
        assert_eq!(text(&net.fetch_for("font", &at.join("/f").unwrap()).unwrap()), "same-origin cors font -");
        assert_eq!(text(&net.fetch_frame(&at.join("/d").unwrap()).unwrap()), "same-origin navigate iframe -");
        let cors = |net: &mut Net, u: &Url| text(&net.for_script(u, "GET", &[], None, Mode::Cors, Credentials::Omit).unwrap());
        assert_eq!(cors(&mut net, &at.join("/s").unwrap()), "same-origin cors empty -");
        assert_eq!(cors(&mut net, &other), "same-site cors empty -");
        // Sent there and back again, it has been elsewhere.
        let back = other.join(&format!("/to?{}", at.join("/b").unwrap())).unwrap();
        assert_eq!(text(&net.fetch_for("style", &back).unwrap()), "same-site no-cors style -");
        // Over plain HTTP anybody on the way could read them.
        assert!(net.told(&Url::parse("http://site.example/").unwrap(), &Ask::get()).is_empty());
    }

    #[test]
    fn addresses_that_are_not_on_the_web() {
        let mut net = Net::default();
        let mut get = |u: &str| net.fetch(&Url::parse(u).unwrap());
        let r = get("about:blank").unwrap();
        assert_eq!((r.status, r.bytes.len(), r.content_type.as_str()), (200, 0, "text/html"));
        let data = |u: &str| {
            let r = Net::default().fetch(&Url::parse(u).unwrap()).unwrap();
            (r.content_type.clone(), text(&r))
        };
        assert_eq!(data("data:,a%20b%2Cc"), ("text/plain".to_string(), "a b,c".to_string()));
        assert_eq!(data("data:TEXT/HTML;charset=utf-8,<p>%C3%A9</p>"), ("text/html".to_string(), "<p>\u{e9}</p>".to_string()));
        assert_eq!(data("data:text/plain;base64,aGVsbG8sIHdvcmxk"), ("text/plain".to_string(), "hello, world".to_string()));
        assert_eq!(data("data:;BASE64,aGk%3D"), ("text/plain".to_string(), "hi".to_string()));
        // A percent sign that starts no escape stands for itself.
        assert_eq!(data("data:text/plain,100%,%zz,%4"), ("text/plain".to_string(), "100%,%zz,%4".to_string()));
        assert!(get("data:text/plain").is_err());
        assert!(get("gopher://example.test/").err().unwrap().contains("gopher"));
        assert!(get("blob:http://example.test/none").is_err());
        assert!(get("file:///no/such/file/anywhere.html").is_err());
    }

    #[test]
    fn files_are_for_pages_from_the_disk() {
        let dir = std::env::temp_dir().join(format!("swish-net-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a page.HTM"), "<p>hi").unwrap();
        let url = Url::from_file_path(dir.join("a page.HTM")).unwrap();
        let mut net = Net::default();
        let r = net.fetch(&url).unwrap();
        assert_eq!((text(&r).as_str(), r.content_type.as_str(), r.status), ("<p>hi", "text/html", 200));
        net.page = Some(url.clone());
        assert!(net.fetch(&url).is_ok());
        net.page = Some(Url::parse("http://example.test/").unwrap());
        assert!(net.fetch(&url).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn what_was_fetched_ahead_is_handed_out_once() {
        let mut net = Net::default();
        let url = Url::parse("data:text/plain,real").unwrap();
        net.warm.insert(url.to_string(), Resource::local(b"warm".to_vec(), "text/plain".into(), &url));
        // Not to a request that is not a GET.
        assert_eq!(text(&net.request(&url, "POST", &[], None).unwrap()), "real");
        assert_eq!(text(&net.fetch(&url).unwrap()), "warm");
        assert_eq!(text(&net.fetch(&url).unwrap()), "real");
    }

    #[test]
    fn file_names_say_what_files_are() {
        assert_eq!(guess_type("/a/index.html"), "text/html");
        assert_eq!(guess_type("/a/INDEX.HTM"), "text/html");
        assert_eq!(guess_type("/a.b/style.css"), "text/css");
        assert_eq!(guess_type("photo.JPEG"), "image/jpeg");
        assert_eq!(guess_type("a.svg"), "image/svg+xml");
        assert_eq!(guess_type("a.js"), "text/javascript");
        assert_eq!(guess_type("/README"), "application/octet-stream");
        assert_eq!(guess_type("archive.tar.gz"), "application/octet-stream");
    }

    #[test]
    fn base64_and_percent_escapes_are_decoded() {
        assert_eq!(base64_decode(""), b"");
        assert_eq!(base64_decode("Zg=="), b"f");
        assert_eq!(base64_decode("Zm8="), b"fo");
        assert_eq!(base64_decode("Zm9v"), b"foo");
        assert_eq!(base64_decode("Zm9vYmFy"), b"foobar");
        // Without padding, with white space, and in the alphabet for addresses.
        assert_eq!(base64_decode("Zm9vYg"), b"foob");
        assert_eq!(base64_decode("Zm9v\r\n YmFy"), b"foobar");
        assert_eq!(base64_decode("+/+/"), [0xfb, 0xff, 0xbf]);
        assert_eq!(base64_decode("-_-_"), [0xfb, 0xff, 0xbf]);
        assert_eq!(percent_decode("a%20b%2fc%2Fd"), b"a b/c/d");
        assert_eq!(percent_decode("%"), b"%");
        assert_eq!(percent_decode("%4"), b"%4");
        assert_eq!(percent_decode("%GG%41"), b"%GGA");
        assert_eq!(percent_decode("%ff%00"), [0xff, 0]);
        // An escape is not looked for inside a letter of several bytes.
        assert_eq!(percent_decode("%\u{e9}x"), "%\u{e9}x".as_bytes());
    }

    #[test]
    fn integrity_is_checked_by_the_strongest_digest_named() {
        // The digests of nothing at all.
        let s256 = "sha256-47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=";
        let s384 = "sha384-OLBgp1GsljhM2TJ+sbHjaiH9txEUvgdDTAzHv2P24donTt6/529l+9Ua0vFImLlb";
        let s512 = "sha512-z4PhNX7vuL3xVChQ1m2AB9Yg5AULVxXcg/SpIdNs6c5H0NE8XYXysP+DGNKHfuwvY7kxvUdBeoGlODJ6+SfaPg==";
        for good in [s256, s384, s512] {
            assert!(intact(good, b""), "{good}");
            assert!(!intact(good, b"x"), "{good}");
        }
        assert!(intact(&s256.to_uppercase().replace("SHA256-47DEQPJ8HBSA+/TIMW+5JCEUQERKM5NMPJWZG3HSUFU=", s256), b""));
        assert!(intact("SHA256-47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=?opt=1", b""));
        // Any one of several of the same kind will do.
        assert!(intact(&format!("sha256-AAAA {s256}"), b""));
        // A weaker digest that fits does not make up for a stronger one that does not.
        assert!(!intact(&format!("{s256} sha512-AAAA"), b""));
        assert!(intact(&format!("sha256-AAAA {s512}"), b""));
        // What names no digest we know asks for nothing.
        assert!(intact("", b"x"));
        assert!(intact("md5-AAAA nonsense", b"x"));
        assert!(!intact("md5-AAAA sha256-AAAA", b"x"));
    }

    #[test]
    fn scripts_may_send_only_some_headers() {
        for name in ["Cookie", "HOST", "Sec-Fetch-Site", "proxy-authorization", "Origin", "Referer", "Content-Length", "Transfer-Encoding", "Accept-Encoding", "Connection", "Date", "Via", "Upgrade", "TE", "DNT", "Set-Cookie", "Keep-Alive", "Expect", "Trailer", "Access-Control-Request-Method"] {
            assert!(forbidden(name), "{name}");
        }
        for name in ["Accept", "Content-Type", "Authorization", "X-Requested-With", "Security", "Cache-Control", "User-Agent-X"] {
            assert!(!forbidden(name), "{name}");
        }
        let h = |n: &str, v: &str| harmless(&(n.to_string(), v.to_string()));
        assert!(h("Accept", "text/html") && h("accept-language", "en") && h("Content-Language", "en"));
        assert!(!h("Accept", &"x".repeat(129)));
        assert!(h("Content-Type", "text/plain") && h("content-type", "Text/Plain; charset=utf-8") && h("Content-Type", "multipart/form-data; boundary=x") && h("Content-Type", "application/x-www-form-urlencoded"));
        assert!(!h("Content-Type", "application/json") && !h("Content-Type", "text/html"));
        assert!(h("Range", "bytes=0-5") && !h("Range", "lines=1-2"));
        assert!(!h("X-Custom", "1") && !h("Authorization", "Basic x"));
    }

    #[test]
    fn other_origins_say_what_a_script_may_read() {
        let from = |headers: &[(&str, &str)]| Resource { bytes: Vec::new(), content_type: String::new(), url: Url::parse("http://other.test/").unwrap(), status: 200, headers: headers.iter().map(|h| (h.0.to_string(), h.1.to_string())).collect() };
        let me = "http://page.test";
        let names = |r: Resource| r.headers.iter().map(|h| h.0.clone()).collect::<Vec<_>>().join(" ");
        assert!(allow(from(&[]), me, false).is_err());
        assert!(allow(from(&[("access-control-allow-origin", "http://elsewhere.test")]), me, false).is_err());
        assert!(allow(from(&[("access-control-allow-origin", "http://page.test/")]), me, false).is_err());
        assert!(allow(from(&[("access-control-allow-origin", "*")]), me, false).is_ok());
        assert!(allow(from(&[("access-control-allow-origin", " http://page.test ")]), me, false).is_ok());
        // With cookies sent, the origin must be named and the cookies agreed to.
        assert!(allow(from(&[("access-control-allow-origin", "*"), ("access-control-allow-credentials", "true")]), me, true).is_err());
        assert!(allow(from(&[("access-control-allow-origin", me)]), me, true).is_err());
        assert!(allow(from(&[("access-control-allow-origin", me), ("access-control-allow-credentials", "True")]), me, true).is_err());
        assert!(allow(from(&[("access-control-allow-origin", me), ("access-control-allow-credentials", "true")]), me, true).is_ok());
        // Only the plainest headers are shown unless more are offered.
        let all = [("access-control-allow-origin", "*"), ("content-type", "a"), ("cache-control", "a"), ("x-one", "1"), ("x-two", "2"), ("etag", "e"), ("last-modified", "l")];
        assert_eq!(names(allow(from(&all), me, false).unwrap()), "content-type cache-control last-modified");
        let some = [all.as_slice(), &[("access-control-expose-headers", "X-One, ETag")]].concat();
        assert_eq!(names(allow(from(&some), me, false).unwrap()), "content-type cache-control x-one etag last-modified");
        let every = [all.as_slice(), &[("access-control-expose-headers", "*")]].concat();
        assert_eq!(names(allow(from(&every), me, false).unwrap()).split(' ').count(), 8);
        // A star names no headers when cookies were sent.
        let with = [("access-control-allow-origin", me), ("access-control-allow-credentials", "true"), ("access-control-expose-headers", "*"), ("x-one", "1"), ("content-type", "a")];
        assert_eq!(names(allow(from(&with), me, true).unwrap()), "content-type");
    }

    #[test]
    fn text_is_decoded_as_it_says_it_is_written() {
        assert_eq!(decode_text(b"plain", ""), "plain");
        assert_eq!(decode_text("caf\u{e9} \u{2603}".as_bytes(), ""), "caf\u{e9} \u{2603}");
        // A byte order mark is not part of the text.
        assert_eq!(decode_text(b"\xEF\xBB\xBFa", "text/html; charset=iso-8859-1"), "a");
        // Bytes that are not UTF-8 are one letter each where an older encoding is declared, or none is.
        assert_eq!(decode_text(b"caf\xE9", "text/html; charset=iso-8859-1"), "caf\u{e9}");
        assert_eq!(decode_text(b"caf\xE9", "text/html"), "caf\u{e9}");
        assert_eq!(decode_text(b"<meta charset=windows-1252>caf\xE9", "text/html"), "<meta charset=windows-1252>caf\u{e9}");
        // Declared UTF-8 with a bad byte: the bad byte alone is lost.
        assert_eq!(decode_text(b"caf\xE9 ok", "text/html; charset=utf-8"), "caf\u{fffd} ok");
    }

    #[test]
    fn windows_1252_has_its_own_punctuation() {
        // The Encoding standard reads "iso-8859-1" and "windows-1252" alike as windows-1252, where
        // 0x80 to 0x9F are punctuation and letters, not controls.
        assert_eq!(decode_text(b"\x93quoted\x94 \x96 it\x92s \x80 5 \x85", "text/html; charset=windows-1252"), "\u{201c}quoted\u{201d} \u{2013} it\u{2019}s \u{20ac} 5 \u{2026}");
        assert_eq!(decode_text(b"\x99\x8c\x9c\x9f\x81", "text/html; charset=iso-8859-1"), "\u{2122}\u{152}\u{153}\u{178}\u{81}");
    }
}
