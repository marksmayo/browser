//! Resource loading: file:, data:, about: and http(s): URLs.

use std::io::Read;
use std::time::Duration;
use url::Url;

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
    fn local(bytes: Vec<u8>, content_type: String, url: &Url) -> Resource {
        Resource { bytes, content_type, url: url.clone(), status: 200, headers: Vec::new() }
    }
}

#[derive(Default)]
pub struct Net {
    /// The page the requests are made for. `None` while fetching a page itself.
    pub page: Option<Url>,
    /// Ask servers again even for what the cache holds: the user reloaded.
    pub again: bool,
    /// The page that sent a form, while going to where it leads.
    pub sender: Option<Url>,
    /// The next fetch is a page asked for by sending a form: its content type and body.
    pub post: Option<(String, Vec<u8>)>,
    /// How long a request may take, when shorter than usual.
    pub patience: Option<Duration>,
    /// Responses fetched ahead of time (see `prefetch`), each handed out once.
    pub warm: crate::map::HashMap<String, Resource>,
}

/// Fetch a page and the stylesheets, scripts and images its markup names, several at a time.
/// Runs on a worker thread so a window stays responsive; the result goes into `Net::warm`.
pub fn prefetch(url: &Url, again: bool) -> crate::map::HashMap<String, Resource> {
    let mut out = crate::map::HashMap::default();
    let Ok(main) = crate::js::meanwhile(|| Net { again, ..Net::default() }.fetch(url)) else { return out };
    let mut wanted: Vec<Url> = Vec::new();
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
            if matches!(u.scheme(), "http" | "https") && !wanted.contains(&u) && wanted.len() < 160 {
                wanted.push(u);
            }
        }
    }
    let page = main.url.clone();
    out.insert(url.to_string(), main);
    let queue = std::sync::Mutex::new(wanted.into_iter());
    let done = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..12 {
            scope.spawn(|| {
                let mut net = Net { page: Some(page.clone()), again, ..Net::default() };
                loop {
                    let Some(u) = queue.lock().unwrap().next() else { break };
                    if let Ok(r) = net.fetch(&u) {
                        done.lock().unwrap().push((u.to_string(), r));
                    }
                }
            });
        }
    });
    out.extend(done.into_inner().unwrap());
    out
}

/// The connections every page and worker shares. Made on first network use, so local pages pay no
/// TLS set-up cost.
fn agent() -> &'static ureq::Agent {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .max_idle_connections(64)
            .max_idle_connections_per_host(12)
            .user_agent(USER_AGENT)
            .redirects(0)
            .build()
    })
}

const MAX_BODY: u64 = 64 * 1024 * 1024;

fn guess_type(path: &str) -> &'static str {
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "html" | "htm" | "xhtml" => "text/html",
        "css" => "text/css",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "js" => "text/javascript",
        "txt" => "text/plain",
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
}

impl Ask<'_> {
    fn get() -> Ask<'static> {
        Ask { headers: &[], body: None, document: false, bare: false, home: None, origin: None }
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
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Credentials {
    Omit,
    SameOrigin,
    Include,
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

fn decompress(bytes: Vec<u8>, encoding: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    match encoding.trim().to_ascii_lowercase().as_str() {
        "br" => drop(brotli_decompressor::Decompressor::new(&bytes[..], 16384).take(MAX_BODY).read_to_end(&mut out).map_err(|e| e.to_string())?),
        "gzip" | "x-gzip" => drop(flate2::read::MultiGzDecoder::new(&bytes[..]).take(MAX_BODY).read_to_end(&mut out).map_err(|e| e.to_string())?),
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
    /// Carry out an HTTP request, following redirects.
    fn exchange(&mut self, url: &Url, method: &str, ask: &Ask) -> Result<Resource, String> {
        let (mut url, mut method, mut body) = (url.clone(), method.to_string(), ask.body);
        for _ in 0..20 {
            // What a secure page brings in comes securely too, and some sites insist on it.
            if url.scheme() == "http" && !matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")) && (self.page.as_ref().is_some_and(|p| p.scheme() == "https") || crate::cookies::https_only(&url)) {
                let _ = url.set_scheme("https");
            }
            if !ask.document && crate::trackers::refused(self.page.as_ref(), &url) {
                return Err(format!("{} follows people from site to site, and is not asked", url.host_str().unwrap_or("")));
            }
            let r = self.once(&url, &method, body, ask)?;
            let next = match r.status {
                301 | 302 | 303 | 307 | 308 => get_header(&r, "location").and_then(|l| url.join(l).ok()),
                _ => None,
            };
            let Some(mut next) = next else { return Ok(r) };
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
        let bare = ask.bare || ask.home.is_some_and(|h| h.origin() != url.origin());
        let cross = self.page.as_ref().or(self.sender.as_ref()).is_some_and(|p| matches!(p.scheme(), "http" | "https") && !crate::cookies::same_site(p, url));
        let cacheable = method == "GET" && body.is_none() && !ask.headers.iter().any(|h| !harmless(h) || h.0.eq_ignore_ascii_case("range"));
        let key = format!("{} {} {}", self.page.as_ref().map(crate::cookies::site).unwrap_or_default(), if bare { "-" } else { "" }.to_string() + ask.origin.unwrap_or(""), url);
        let mut known = if cacheable { crate::cache::get(&key) } else { None };
        if let Some(e) = known.take_if(|e| !self.again && e.fresh()) {
            watch.iter_mut().for_each(|w| w.cached = true);
            return Ok(Resource { bytes: e.bytes, content_type: e.content_type, url: e.url, status: 200, headers: e.headers });
        }
        let mut req = agent().request(method, url.as_str());
        if let Some(t) = self.patience {
            req = req.timeout(t);
        }
        let given = |n: &str| ask.headers.iter().any(|h| h.0.eq_ignore_ascii_case(n));
        for (k, v) in ask.headers {
            if k.eq_ignore_ascii_case("authorization") && ask.home.is_some_and(|h| h.origin() != url.origin()) {
                continue;
            }
            req = if body.is_none() && k.eq_ignore_ascii_case("content-type") { req } else { req.set(k, v) };
        }
        if !given("accept") {
            req = req.set("Accept", if ask.document { "text/html,application/xhtml+xml,application/xml;q=0.9,image/webp,*/*;q=0.8" } else { "*/*" });
        }
        if !given("accept-language") {
            req = req.set("Accept-Language", "en-US,en;q=0.9");
        }
        req = req.set("Accept-Encoding", "gzip, deflate, br");
        if let Some(o) = ask.origin {
            req = req.set("Origin", o);
        }
        if let Some(p) = self.page.as_ref().filter(|p| matches!(p.scheme(), "http" | "https") && (p.scheme() == "http" || url.scheme() == "https")) {
            // The whole address to its own origin, and to others only where it is from.
            let mut from = p.clone();
            from.set_fragment(None);
            let _ = from.set_username("");
            let _ = from.set_password(None);
            req = req.set("Referer", &if p.origin() == url.origin() { from.to_string() } else { format!("{}/", p.origin().ascii_serialization()) });
        }
        if !bare {
            let cookies = crate::cookies::header(url, cross, ask.document && method == "GET");
            if !cookies.is_empty() {
                req = req.set("Cookie", &cookies);
            }
        }
        for (k, v) in known.iter().flat_map(|e| e.questions()) {
            req = req.set(k, v);
        }
        watch.iter_mut().for_each(|w| w.sends(&req));
        let sent = match body {
            Some(b) => req.send_bytes(b),
            None => req.call(),
        };
        let resp = match sent {
            Ok(r) => r,
            Err(ureq::Error::Status(_, r)) => r,
            Err(e) => return Err(e.to_string()),
        };
        let content_type = resp.header("content-type").unwrap_or("").to_ascii_lowercase();
        let length_known = resp.header("content-length").is_some();
        let encoding = resp.header("content-encoding").unwrap_or("").to_string();
        let status = resp.status();
        let mut headers: Vec<(String, String)> = Vec::new();
        for n in resp.headers_names() {
            let n = n.to_ascii_lowercase();
            if n == "set-cookie" {
                if !bare {
                    resp.all(&n).iter().for_each(|v| crate::cookies::set(url, v, cross));
                }
            } else if !headers.iter().any(|h| h.0 == n) {
                headers.push((n.clone(), resp.all(&n).join(", ")));
            }
        }
        if let Some(h) = headers.iter().find(|h| h.0 == "strict-transport-security") {
            crate::cookies::insist_on_https(url, &h.1);
        }
        if let (304, Some(mut e)) = (status, known) {
            e.renew(&key, &headers);
            return Ok(Resource { bytes: e.bytes, content_type: e.content_type, url: e.url, status: 200, headers: e.headers });
        }
        let mut bytes = Vec::new();
        if let Err(e) = resp.into_reader().take(MAX_BODY).read_to_end(&mut bytes) {
            // A body with no declared length ends when the server closes the connection, and
            // many servers do that without a TLS close_notify: keep what arrived.
            if length_known || e.kind() != std::io::ErrorKind::UnexpectedEof {
                return Err(e.to_string());
            }
        }
        if !bytes.is_empty() {
            for e in encoding.rsplit(',') {
                bytes = decompress(bytes, e)?;
            }
        }
        let r = Resource { bytes, content_type, url: url.clone(), status, headers };
        if cacheable {
            crate::cache::put(&key, &r);
        }
        Ok(r)
    }

    /// A request made by a script, within what other origins allow it.
    pub fn for_script(&mut self, url: &Url, method: &str, headers: &[(String, String)], body: Option<&[u8]>, mode: Mode, credentials: Credentials) -> Result<Resource, String> {
        let Some(page) = self.page.clone().filter(|_| matches!(url.scheme(), "http" | "https") && mode != Mode::Script) else { return self.request(url, method, headers, body) };
        let headers: Vec<(String, String)> = headers.iter().filter(|h| !forbidden(&h.0)).cloned().collect();
        let origin = page.origin().ascii_serialization();
        let own = page.origin() == url.origin();
        let bare = credentials == Credentials::Omit || (credentials == Credentials::SameOrigin && !own);
        let mut ask = Ask { headers: &headers, body, bare, home: (credentials == Credentials::SameOrigin).then_some(&page), origin: (!own || !matches!(method, "GET" | "HEAD")).then_some(&origin), ..Ask::get() };
        if own {
            let r = self.exchange(url, method, &ask)?;
            // Sent on to another origin, it is that one's to say whether it may be read.
            return if r.url.origin() == page.origin() || mode == Mode::NoCors { Ok(r) } else { allow(r, &origin, credentials == Credentials::Include) };
        }
        match mode {
            Mode::SameOrigin => return Err("not the same origin".into()),
            Mode::NoCors => {
                let plain: Vec<(String, String)> = headers.iter().filter(|h| harmless(h)).cloned().collect();
                ask.headers = &plain;
                let r = self.exchange(url, method, &ask)?;
                // It was made, and that is all the script gets to know.
                return Ok(Resource { bytes: Vec::new(), content_type: String::new(), url: r.url, status: 0, headers: Vec::new() });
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
                let r = self.once(url, "OPTIONS", None, &Ask { headers: &q, bare: true, origin: Some(&origin), ..Ask::get() })?;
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
        allow(r, &origin, !bare)
    }
    pub fn fetch(&mut self, url: &Url) -> Result<Resource, String> {
        if let Some((kind, body)) = self.post.take() {
            let headers = [("Content-Type".into(), kind)];
            let ask = Ask { headers: &headers, body: Some(&body), document: true, ..Ask::get() };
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
                let known = crate::workers::blob(url.as_str()).filter(|_| method == "GET" && self.page.as_ref().is_none_or(|p| crate::workers::own_blob(url, p)));
                let (kind, bytes) = known.ok_or("no such blob")?;
                Ok(Resource::local(bytes.to_vec(), kind, url))
            }
            "http" | "https" => self.exchange(url, method, &Ask { headers, body, document: self.page.is_none(), ..Ask::get() }),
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

/// Decode bytes to text, honouring a BOM or declared legacy single-byte charset.
pub fn decode_text(bytes: &[u8], content_type: &str) -> String {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(&bytes[3..]).into_owned();
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]).to_ascii_lowercase();
    let declared_latin = |s: &str| s.contains("iso-8859-1") || s.contains("windows-1252") || s.contains("latin1") || s.contains("us-ascii");
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) if declared_latin(content_type) || declared_latin(&head) || !content_type.contains("utf-8") => {
            bytes.iter().map(|&b| b as char).collect()
        }
        Err(_) => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// How the browser introduces itself: the system it runs on, the engine and the browser.
pub const USER_AGENT: &str = if cfg!(windows) {
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Gliss/0.1 Swish/0.1"
} else if cfg!(target_os = "macos") {
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) Gliss/0.1 Swish/0.1"
} else {
    "Mozilla/5.0 (X11; Linux x86_64) Gliss/0.1 Swish/0.1"
};
