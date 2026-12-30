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
    /// How long a request may take, when shorter than usual.
    /// The next fetch is a page asked for by sending a form: its content type and body.
    pub post: Option<(String, Vec<u8>)>,
    pub patience: Option<Duration>,
    /// Responses fetched ahead of time (see `prefetch`), each handed out once.
    pub warm: std::collections::HashMap<String, Resource>,
}

/// Fetch a page and the stylesheets, scripts and images its markup names, several at a time.
/// Runs on a worker thread so a window stays responsive; the result goes into `Net::warm`.
pub fn prefetch(url: &Url) -> std::collections::HashMap<String, Resource> {
    let mut out = std::collections::HashMap::new();
    let Ok(main) = Net::default().fetch(url) else { return out };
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
    out.insert(url.to_string(), main);
    let queue = std::sync::Mutex::new(wanted.into_iter());
    let done = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..12 {
            scope.spawn(|| {
                let mut net = Net::default();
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
            .user_agent("Mozilla/5.0 (compatible; browser/0.1)")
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

impl Net {
    pub fn fetch(&mut self, url: &Url) -> Result<Resource, String> {
        if let Some((kind, body)) = self.post.take() {
            return self.request(url, "POST", &[("Content-Type".into(), kind)], Some(&body));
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
        match url.scheme() {
            "about" => Ok(Resource::local(Vec::new(), "text/html".into(), url)),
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
            "http" | "https" => {
                let mut req = agent().request(method, url.as_str());
                if let Some(t) = self.patience {
                    req = req.timeout(t);
                }
                for (k, v) in headers {
                    req = req.set(k, v);
                }
                let sent = match body {
                    Some(b) => req.send_bytes(b),
                    None => req.call(),
                };
                let resp = match sent {
                    Ok(r) => r,
                    Err(ureq::Error::Status(_, r)) => r,
                    Err(e) => return Err(e.to_string()),
                };
                let final_url = Url::parse(resp.get_url()).unwrap_or_else(|_| url.clone());
                let content_type = resp.header("content-type").unwrap_or("").to_ascii_lowercase();
                let length_known = resp.header("content-length").is_some();
                let status = resp.status();
                let headers: Vec<(String, String)> = resp.headers_names().into_iter().filter_map(|n| resp.header(&n).map(|v| (n.to_ascii_lowercase(), v.to_string()))).collect();
                let mut bytes = Vec::new();
                if let Err(e) = resp.into_reader().take(MAX_BODY).read_to_end(&mut bytes) {
                    // A body with no declared length ends when the server closes the connection, and
                    // many servers do that without a TLS close_notify: keep what arrived.
                    if length_known || e.kind() != std::io::ErrorKind::UnexpectedEof {
                        return Err(e.to_string());
                    }
                }
                Ok(Resource { bytes, content_type, url: final_url, status, headers })
            }
            "chrome-extension" | "moz-extension" => match crate::ext::resource(url) {
                Some(bytes) => Ok(Resource::local(bytes, guess_type(url.path()).into(), url)),
                None => Err(format!("no such extension file: {url}")),
            },
            other => Err(format!("unsupported URL scheme: {other}")),
        }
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
        Err(_) if declared_latin(content_type) || declared_latin(&head) || !content_type.contains("utf-8") => {
            bytes.iter().map(|&b| b as char).collect()
        }
        Err(_) => String::from_utf8_lossy(bytes).into_owned(),
    }
}
