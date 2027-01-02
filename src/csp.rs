//! Content Security Policy: what a page says it may load and run, and the refusal of everything else.
//! The policies of the page being shown are kept for its thread; what they refuse is noted, to be
//! told to the page's scripts as `securitypolicyviolation` events.
use crate::sandbox::Flags;
use std::cell::RefCell;
use url::Url;

/// What a request or a piece of code is for, which decides the directive that governs it.
#[derive(Clone, Copy, PartialEq, Debug)]
#[allow(dead_code)] // Some kinds have their directives known before anything asks about them.
pub enum Kind {
    Script,
    /// An event handler written as an attribute, or a `javascript:` address.
    ScriptAttr,
    Style,
    /// A `style` attribute.
    StyleAttr,
    Img,
    Font,
    Connect,
    Media,
    Object,
    Frame,
    Worker,
    Form,
    Base,
    Manifest,
}

impl Kind {
    /// The directives that speak for this kind, the first one present deciding.
    fn directives(self) -> &'static [&'static str] {
        match self {
            Kind::Script => &["script-src-elem", "script-src", "default-src"],
            Kind::ScriptAttr => &["script-src-attr", "script-src", "default-src"],
            Kind::Style => &["style-src-elem", "style-src", "default-src"],
            Kind::StyleAttr => &["style-src-attr", "style-src", "default-src"],
            Kind::Img => &["img-src", "default-src"],
            Kind::Font => &["font-src", "default-src"],
            Kind::Connect => &["connect-src", "default-src"],
            Kind::Media => &["media-src", "default-src"],
            Kind::Object => &["object-src", "default-src"],
            Kind::Frame => &["frame-src", "child-src", "default-src"],
            Kind::Worker => &["worker-src", "child-src", "script-src", "default-src"],
            Kind::Form => &["form-action"],
            Kind::Base => &["base-uri"],
            Kind::Manifest => &["manifest-src", "default-src"],
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Policy {
    text: String,
    directives: Vec<(String, Vec<String>)>,
    /// Only tells of what it would refuse.
    report_only: bool,
}

/// Something a policy refused, or would have.
#[derive(Clone, Debug, PartialEq)]
pub struct Violation {
    /// The directive that would have had to allow it, such as `script-src-elem`.
    pub effective: String,
    /// The directive that did not, as the policy wrote it.
    pub violated: String,
    /// The address refused, or `inline` or `eval`.
    pub blocked: String,
    pub policy: String,
    pub enforced: bool,
    /// The line of the script refused, where it stood in the page.
    pub line: u32,
    /// The document held to the policy: 0 for the page, else the document of a frame.
    pub doc: usize,
}

#[derive(Default)]
struct State {
    own: Option<Url>,
    policies: Vec<Policy>,
    violations: Vec<Violation>,
    /// Policies that came with the response for the page about to be built.
    pending: Vec<Policy>,
    /// The address those go by, if it is not the page's.
    pending_own: Option<Url>,
    /// What was answered for things asked about again at every restyle, so that they are told of once.
    asked: std::collections::HashMap<u64, bool>,
    /// The line of the script about to be asked about.
    line: u32,
    /// The documents in frames that have policies of their own, with their addresses.
    docs: std::collections::HashMap<usize, (Url, Vec<Policy>)>,
    /// The document on whose behalf things are asked: 0 is the page.
    cur: usize,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn parse(text: &str, report_only: bool) -> Vec<Policy> {
    // A header may hold several policies, with commas between.
    text.split(',')
        .filter(|p| !p.trim().is_empty())
        .map(|p| {
            let mut directives: Vec<(String, Vec<String>)> = Vec::new();
            for d in p.split(';') {
                let mut words = d.split_ascii_whitespace();
                let Some(name) = words.next() else { continue };
                let name = name.to_ascii_lowercase();
                // A directive given twice counts the first time only.
                if !directives.iter().any(|(n, _)| *n == name) {
                    directives.push((name, words.map(str::to_string).collect()));
                }
            }
            Policy { text: p.trim().to_string(), directives, report_only }
        })
        .collect()
}

/// May a document that came with these headers be shown in a frame of the page at `top`? Its
/// `frame-ancestors` says, or, where there is none, the older `X-Frame-Options`.
pub fn may_be_framed(headers: &[(String, String)], url: &Url, top: &Url) -> bool {
    let named = |name: &'static str| headers.iter().filter(move |h| h.0.eq_ignore_ascii_case(name)).map(|h| h.1.as_str());
    let policies: Vec<Policy> = named("content-security-policy").flat_map(|v| parse(v, false)).collect();
    let mut said = false;
    for p in &policies {
        let Some((_, list)) = p.directives.iter().find(|d| d.0 == "frame-ancestors") else { continue };
        said = true;
        let fits = list.iter().any(|s| match s.to_ascii_lowercase().as_str() {
            "'none'" => false,
            "'self'" => top.origin() == url.origin(),
            _ => source_covers(s, top, url),
        });
        if !fits {
            return false;
        }
    }
    if said {
        return true;
    }
    // Several values, in one header or in many, must all agree to it.
    named("x-frame-options").flat_map(|v| v.split(',')).all(|v| match v.trim().to_ascii_lowercase().as_str() {
        "deny" => false,
        "sameorigin" => top.origin() == url.origin(),
        _ => true,
    })
}

fn denies<'a>(policies: impl Iterator<Item = &'a Policy>) -> Flags {
    let said = policies.filter(|p| !p.report_only).flat_map(|p| p.directives.iter().filter(|d| d.0 == "sandbox"));
    said.fold(Flags::default(), |all, d| all.and(Flags::parse(&d.1.join(" "))))
}

/// What the policies that a document came with deny it (`sandbox`).
pub fn sandbox(headers: &[(String, String)]) -> Flags {
    let policies: Vec<Policy> = headers.iter().filter(|h| h.0.eq_ignore_ascii_case("content-security-policy")).flat_map(|h| parse(&h.1, false)).collect();
    denies(policies.iter())
}

/// The policies of a document, for one that no server sent to be held to them too.
#[derive(Clone, Debug)]
pub struct Inherited(Url, Vec<Policy>);

/// What a document made by this one is held to: 0 is the page.
pub fn handed_on(doc: usize) -> Option<Inherited> {
    STATE.with(|s| {
        let s = s.borrow();
        match s.docs.get(&doc) {
            Some(d) => Some(Inherited(d.0.clone(), d.1.clone())),
            None => s.own.clone().map(|own| Inherited(own, s.policies.clone())),
        }
    })
}

/// The next page to be built was not sent by any server, and is held to what another is.
pub fn arriving_from(i: Inherited) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        (s.pending_own, s.pending) = (Some(i.0), i.1);
    });
}

/// What the policies of the page about to be built deny it.
pub fn arriving_sandbox() -> Flags {
    STATE.with(|s| denies(s.borrow().pending.iter()))
}

/// The response for the next page to be built came with these headers.
pub fn arriving(headers: &[(String, String)]) {
    let mut found = Vec::new();
    for (name, value) in headers {
        match name.to_ascii_lowercase().as_str() {
            "content-security-policy" => found.extend(parse(value, false)),
            "content-security-policy-report-only" => found.extend(parse(value, true)),
            _ => {}
        }
    }
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        (s.pending, s.pending_own) = (found, None);
    });
}

/// A page is being built at this address: its policies are those its response came with.
pub fn new_page(url: &Url) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.policies = std::mem::take(&mut s.pending);
        s.own = Some(s.pending_own.take().unwrap_or_else(|| url.clone()));
        s.violations.clear();
        s.asked.clear();
        s.docs.clear();
        s.cur = 0;
    });
}

/// A `<meta http-equiv="Content-Security-Policy">` in a document adds a policy. It may not ask only for reports.
fn add_meta(doc: usize, content: &str) {
    let mut more = parse(content, false);
    for p in &mut more {
        p.directives.retain(|(n, _)| !matches!(n.as_str(), "report-uri" | "frame-ancestors" | "sandbox"));
    }
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        match s.docs.get_mut(&doc) {
            _ if doc == 0 => s.policies.extend(more),
            Some(d) => d.1.extend(more),
            None => {}
        }
    });
}

/// The document of a frame came from this address with these headers: it has policies of its own.
pub fn frame_doc(doc: usize, url: &Url, headers: &[(String, String)]) {
    let mut found = Vec::new();
    for (name, value) in headers {
        match name.to_ascii_lowercase().as_str() {
            "content-security-policy" => found.extend(parse(value, false)),
            "content-security-policy-report-only" => found.extend(parse(value, true)),
            _ => {}
        }
    }
    STATE.with(|s| s.borrow_mut().docs.insert(doc, (url.clone(), found)));
}

/// The document of a frame was not sent by any server: it is held to the policies of the document
/// that holds the frame, as they are now, and to any it goes on to state itself.
pub fn frame_doc_from(doc: usize, holder: usize) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let held = match s.docs.get(&holder) {
            Some(held) => Some(held.clone()),
            None => s.own.clone().map(|own| (own, s.policies.clone())),
        };
        if let Some(held) = held {
            s.docs.insert(doc, held);
        }
    });
}

/// Ask on behalf of a document: the page (0, or any document that is not in a frame) or the document of a frame.
pub fn within<R>(doc: usize, f: impl FnOnce() -> R) -> R {
    let was = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let doc = if s.docs.contains_key(&doc) { doc } else { 0 };
        std::mem::replace(&mut s.cur, doc)
    });
    let out = f();
    STATE.with(|s| s.borrow_mut().cur = was);
    out
}

/// Asking on behalf of a document for as long as this is held.
pub struct Held(usize);

impl Drop for Held {
    fn drop(&mut self) {
        STATE.with(|s| s.borrow_mut().cur = self.0);
    }
}

/// Ask on behalf of a document until what is given back is dropped.
pub fn hold(doc: usize) -> Held {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let doc = if s.docs.contains_key(&doc) { doc } else { 0 };
        Held(std::mem::replace(&mut s.cur, doc))
    })
}

/// The document on whose behalf things are asked now: 0 is the page.
pub fn current() -> usize {
    STATE.with(|s| s.borrow().cur)
}

/// Is any policy in force? Pages without one pay nothing more.
pub fn any() -> bool {
    STATE.with(|s| {
        let s = s.borrow();
        !s.policies.is_empty() || s.docs.values().any(|d| !d.1.is_empty())
    })
}

pub fn take_violations() -> Vec<Violation> {
    STATE.with(|s| std::mem::take(&mut s.borrow_mut().violations))
}

/// The violations noted since the last asking, for the page's scripts to be told of.
pub fn take_json() -> Option<String> {
    let found = take_violations();
    if found.is_empty() {
        return None;
    }
    let list: Vec<_> = found.iter().map(|v| serde_json::json!({"effective": v.effective, "violated": v.violated, "blocked": v.blocked, "policy": v.policy, "enforced": v.enforced, "line": v.line, "doc": v.doc})).collect();
    Some(serde_json::Value::Array(list).to_string())
}

/// An answer that is given once and remembered: styles and pictures are asked about at every restyle.
fn once(key: (u8, &str, Option<&str>), ask: impl FnOnce() -> bool) -> bool {
    if !any() {
        return true;
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    std::hash::Hash::hash(&(key, STATE.with(|s| s.borrow().cur)), &mut h);
    let k = std::hash::Hasher::finish(&h);
    if let Some(known) = STATE.with(|s| s.borrow().asked.get(&k).copied()) {
        return known;
    }
    let ok = ask();
    STATE.with(|s| s.borrow_mut().asked.insert(k, ok));
    ok
}

/// May the text of a `<style>` element be used?
pub fn style_inline(text: &str, nonce: Option<&str>) -> bool {
    once((0, text, nonce), || allows_inline(Kind::Style, text, nonce, false))
}

/// May a style sheet be fetched from this address?
pub fn style_link(url: &Url, nonce: Option<&str>) -> bool {
    once((1, url.as_str(), nonce), || allows_element(Kind::Style, url, nonce, false))
}

/// May a picture be fetched from this address?
pub fn image(url: &Url) -> bool {
    once((2, url.as_str(), None), || allows(Kind::Img, url))
}

/// May a font be fetched from this address?
pub fn font(url: &Url) -> bool {
    once((3, url.as_str(), None), || allows(Kind::Font, url))
}

/// May the manifest of the page be fetched from this address?
pub fn manifest(url: &Url) -> bool {
    allows(Kind::Manifest, url)
}

/// May a document from this address be shown in a frame?
pub fn frame(url: &Url) -> bool {
    once((4, url.as_str(), None), || allows(Kind::Frame, url))
}

/// May a `<base>` element make this the address that relative ones are taken against?
pub fn base(url: &Url) -> bool {
    once((5, url.as_str(), None), || allows(Kind::Base, url))
}

/// The policies that `<meta>` elements of a document state: the page's (root 0) or a frame's.
pub fn read_metas(dom: &crate::dom::Dom, root: usize) {
    for n in dom.descendants(root) {
        let Some(e) = dom.element(n) else { continue };
        if e.tag == "body" {
            break;
        }
        if e.tag == "meta" && e.attr("http-equiv").is_some_and(|v| v.trim().eq_ignore_ascii_case("content-security-policy")) {
            add_meta(root, e.attr("content").unwrap_or(""));
        }
    }
}

fn default_port(scheme: &str) -> Option<u16> {
    match scheme {
        "http" | "ws" => Some(80),
        "https" | "wss" => Some(443),
        "ftp" => Some(21),
        _ => None,
    }
}

/// Does a scheme named in a policy cover the scheme of an address? The secure form of one is covered by it.
fn scheme_covers(named: &str, has: &str) -> bool {
    named == has || matches!((named, has), ("http", "https") | ("ws", "wss" | "http" | "https") | ("wss", "https"))
}

/// Does one source expression (not a keyword) cover an address?
fn source_covers(source: &str, url: &Url, own: &Url) -> bool {
    let lower = source.to_ascii_lowercase();
    if lower == "*" {
        return matches!(url.scheme(), "http" | "https" | "ws" | "wss") || url.scheme() == own.scheme();
    }
    // A scheme alone: "https:", "data:".
    if let Some(scheme) = lower.strip_suffix(':').filter(|s| !s.contains('/') && !s.contains('.')) {
        return scheme_covers(scheme, url.scheme());
    }
    let (scheme, rest) = match lower.split_once("://") {
        Some((s, r)) => (Some(s), r),
        None => (None, lower.as_str()),
    };
    match scheme {
        Some(s) if !scheme_covers(s, url.scheme()) => return false,
        // Without a scheme, the address must be reached as the page was, or more securely.
        None if !scheme_covers(own.scheme(), url.scheme()) && !matches!(url.scheme(), "http" | "https" | "ws" | "wss") => return false,
        None if own.scheme() == "https" && matches!(url.scheme(), "http" | "ws") => return false,
        _ => {}
    }
    let (host_port, path) = match rest.find('/') {
        Some(i) => (&rest[..i], Some(&source[source.len() - (rest.len() - i)..])),
        None => (rest, None),
    };
    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) if p == "*" || p.bytes().all(|b| b.is_ascii_digit()) => (h, Some(p)),
        _ => (host_port, None),
    };
    let Some(has) = url.host_str().map(|h| h.to_ascii_lowercase()) else { return false };
    let host_fits = match host.strip_prefix('*') {
        Some("") => true,
        Some(under) => under.starts_with('.') && has.ends_with(under) && has.len() > under.len(),
        None => host == has,
    };
    if !host_fits {
        return false;
    }
    let url_port = url.port_or_known_default();
    let port_fits = match port {
        Some("*") => true,
        Some(p) => p.parse().ok() == url_port || (p == "80" && url_port == Some(443)),
        None => url_port == default_port(url.scheme()),
    };
    if !port_fits {
        return false;
    }
    match path {
        None | Some("/") => true,
        // A path that ends in a slash covers what is under it; another covers only itself.
        Some(p) if p.ends_with('/') => url.path().starts_with(p),
        Some(p) => url.path() == p,
    }
}

fn same_origin_or_safer(url: &Url, own: &Url) -> bool {
    if url.origin() == own.origin() {
        return true;
    }
    let same_host = url.host_str() == own.host_str();
    let ports = (own.port_or_known_default(), url.port_or_known_default());
    let upgraded = scheme_covers(own.scheme(), url.scheme()) || matches!((own.scheme(), url.scheme()), ("http", "ws" | "wss") | ("https", "wss"));
    same_host && upgraded && (ports.0 == ports.1 || (default_port(own.scheme()) == ports.0 && default_port(url.scheme()) == ports.1))
}

fn keyword(list: &[String], word: &str) -> bool {
    list.iter().any(|s| s.eq_ignore_ascii_case(word))
}

fn has_nonce_or_hash(list: &[String]) -> bool {
    list.iter().any(|s| {
        let s = s.to_ascii_lowercase();
        s.starts_with("'nonce-") || s.starts_with("'sha256-") || s.starts_with("'sha384-") || s.starts_with("'sha512-")
    })
}

fn nonce_fits(list: &[String], nonce: Option<&str>) -> bool {
    let Some(nonce) = nonce.filter(|n| !n.is_empty()) else { return false };
    // By bytes: a policy may hold any text, and a cut through a character of it is not to end the page.
    list.iter().any(|s| s.len() > 8 && s.as_bytes()[..7].eq_ignore_ascii_case(b"'nonce-") && s.ends_with('\'') && &s.as_bytes()[7..s.len() - 1] == nonce.as_bytes())
}

fn hash_fits(list: &[String], text: &str) -> bool {
    list.iter().any(|s| {
        let Some(inner) = s.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) else { return false };
        let Some((kind, digest)) = inner.split_once('-') else { return false };
        let kind = kind.to_ascii_lowercase();
        matches!(kind.as_str(), "sha256" | "sha384" | "sha512") && crate::net::intact(&format!("{kind}-{}", digest.replace('-', "+").replace('_', "/")), text.as_bytes())
    })
}

/// What is being asked of the policies.
enum Ask<'a> {
    /// Something from an address; a script or style element may carry a nonce, and a script may have been added by another script.
    Load { url: &'a Url, nonce: Option<&'a str>, by_script: bool },
    /// Code or style written in the page itself.
    Inline { text: &'a str, nonce: Option<&'a str>, by_script: bool },
    /// A module that a script which is running imports.
    Import { url: &'a Url },
    Eval,
}

fn list_allows(kind: Kind, list: &[String], ask: &Ask, own: &Url) -> bool {
    let script = matches!(kind, Kind::Script | Kind::ScriptAttr);
    let strict = script && keyword(list, "'strict-dynamic'");
    match ask {
        Ask::Eval => keyword(list, "'unsafe-eval'"),
        Ask::Load { url, nonce, by_script } => {
            if matches!(kind, Kind::Script | Kind::Style) && nonce_fits(list, *nonce) {
                return true;
            }
            if strict {
                return *by_script;
            }
            list.iter().any(|s| match s.to_ascii_lowercase().as_str() {
                "'none'" => false,
                "'self'" => same_origin_or_safer(url, own),
                k if k.starts_with('\'') => false,
                _ => source_covers(s, url, own),
            })
        }
        // The script that imports was let run, and what it imports goes by the nonce it had: which one
        // that was is not known here, so a list that names a nonce at all is taken to have been met.
        Ask::Import { url } => {
            strict
                || list.iter().any(|s| match s.to_ascii_lowercase().as_str() {
                    "'none'" => false,
                    "'self'" => same_origin_or_safer(url, own),
                    k if k.starts_with("'nonce-") => true,
                    k if k.starts_with('\'') => false,
                    _ => source_covers(s, url, own),
                })
        }
        Ask::Inline { text, nonce, by_script } => {
            let attr = matches!(kind, Kind::ScriptAttr | Kind::StyleAttr);
            if !attr && (nonce_fits(list, *nonce) || hash_fits(list, text)) {
                return true;
            }
            if attr && keyword(list, "'unsafe-hashes'") && hash_fits(list, text) {
                return true;
            }
            if strict {
                return !attr && *by_script;
            }
            // Naming a nonce or a hash takes back the leave that 'unsafe-inline' gives.
            keyword(list, "'unsafe-inline'") && !has_nonce_or_hash(list)
        }
    }
}

fn check(kind: Kind, ask: Ask) -> bool {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let doc = s.cur;
        let (own, policies) = match s.docs.get(&doc) {
            Some((own, policies)) => (Some(own.clone()), policies),
            None => (s.own.clone(), &s.policies),
        };
        if policies.is_empty() {
            return true;
        }
        let Some(own) = own else { return true };
        let line = if matches!(ask, Ask::Inline { .. }) { s.line } else { 0 };
        let mut allowed = true;
        let mut found = Vec::new();
        for p in policies {
            let Some((name, list)) = kind.directives().iter().find_map(|d| p.directives.iter().find(|(n, _)| n == d)) else { continue };
            if list_allows(kind, list, &ask, &own) {
                continue;
            }
            let blocked = match &ask {
                Ask::Load { url, .. } | Ask::Import { url } if matches!(url.scheme(), "http" | "https" | "ws" | "wss") => {
                    let mut u = (*url).clone();
                    u.set_fragment(None);
                    u.to_string()
                }
                Ask::Load { url, .. } | Ask::Import { url } => url.scheme().to_string(),
                Ask::Inline { .. } => "inline".to_string(),
                Ask::Eval => "eval".to_string(),
            };
            let effective = if matches!(ask, Ask::Eval) { "script-src" } else { kind.directives()[0] };
            found.push(Violation { effective: effective.to_string(), violated: name.clone(), blocked, policy: p.text.clone(), enforced: !p.report_only, line, doc });
            allowed &= p.report_only;
        }
        s.line = 0;
        s.violations.extend(found);
        allowed
    })
}

/// The script asked about next stands on this line of the page.
pub fn at_line(line: u32) {
    STATE.with(|s| s.borrow_mut().line = line);
}

/// May the page load this address for this purpose?
pub fn allows(kind: Kind, url: &Url) -> bool {
    check(kind, Ask::Load { url, nonce: None, by_script: false })
}

/// May the page load a script or style sheet from this address? `by_script` says a script added the element.
pub fn allows_element(kind: Kind, url: &Url, nonce: Option<&str>, by_script: bool) -> bool {
    check(kind, Ask::Load { url, nonce, by_script })
}

/// May a script that is running import a module from this address?
pub fn allows_import(url: &Url) -> bool {
    check(Kind::Script, Ask::Import { url })
}

/// May code or style written in the page itself be used?
pub fn allows_inline(kind: Kind, text: &str, nonce: Option<&str>, by_script: bool) -> bool {
    check(kind, Ask::Inline { text, nonce, by_script })
}

/// May text be turned into code (`eval`, `new Function`, a timer given text)?
pub fn allows_eval() -> bool {
    check(Kind::Script, Ask::Eval)
}

/// Does the page's policy say that it is to have no WebRTC connections (`webrtc 'block'`)?
pub fn blocks_webrtc() -> bool {
    STATE.with(|s| {
        let s = s.borrow();
        let policies = s.docs.get(&s.cur).map_or(&s.policies, |d| &d.1);
        policies.iter().filter(|p| !p.report_only).any(|p| p.directives.iter().find(|(n, _)| n == "webrtc").is_some_and(|(_, list)| !keyword(list, "'allow'")))
    })
}

/// Would `eval` be refused? Asked without noting a violation, to decide whether to stand guard over it at all.
/// A policy that only reports does not count: standing guard makes every `eval` an indirect one, which
/// no longer sees the variables around it, and a page is not to be broken for the sake of a report.
pub fn guards_eval() -> bool {
    STATE.with(|s| {
        let s = s.borrow();
        let policies = s.docs.get(&s.cur).map_or(&s.policies, |d| &d.1);
        policies.iter().filter(|p| !p.report_only).any(|p| Kind::Script.directives()[1..].iter().find_map(|d| p.directives.iter().find(|(n, _)| n == d)).is_some_and(|(_, list)| !keyword(list, "'unsafe-eval'")))
    })
}

#[cfg(test)]
pub fn set_for_test(url: &str, policy: &str) {
    arriving(&[("Content-Security-Policy".to_string(), policy.to_string())]);
    new_page(&Url::parse(url).unwrap());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn a_document_says_who_may_frame_it() {
        let may = |headers: &[(&str, &str)], top: &str| may_be_framed(&headers.iter().map(|h| (h.0.to_string(), h.1.to_string())).collect::<Vec<_>>(), &u("https://site.example/framed"), &u(top));
        let (own, other) = ("https://site.example/page", "https://other.example/page");
        assert!(may(&[], own) && may(&[], other));
        // X-Frame-Options (HTML, 7.4.6).
        assert!(!may(&[("x-frame-options", "DENY")], own));
        assert!(may(&[("X-Frame-Options", "sameorigin")], own) && !may(&[("X-Frame-Options", "sameorigin")], other));
        assert!(!may(&[("x-frame-options", "SAMEORIGIN, DENY")], own) && !may(&[("x-frame-options", "SAMEORIGIN"), ("x-frame-options", "deny")], own));
        assert!(may(&[("x-frame-options", "allow-from https://x.example")], other));
        // frame-ancestors (CSP 3, 6.4.2) is heard first, and then the other is not.
        assert!(!may(&[("content-security-policy", "frame-ancestors 'none'")], own));
        assert!(may(&[("content-security-policy", "frame-ancestors 'self'")], own) && !may(&[("content-security-policy", "frame-ancestors 'self'")], other));
        assert!(may(&[("content-security-policy", "frame-ancestors https:")], other) && !may(&[("content-security-policy", "frame-ancestors https://third.example")], other));
        assert!(may(&[("content-security-policy", "default-src 'none'; frame-ancestors https://other.example"), ("x-frame-options", "DENY")], other));
        // Every policy that speaks of it must allow it; default-src does not speak of it.
        assert!(!may(&[("content-security-policy", "frame-ancestors 'self', frame-ancestors 'none'")], own));
        assert!(may(&[("content-security-policy", "default-src 'none'")], other));
    }

    #[test]
    fn sources_cover_what_they_name() {
        let own = u("https://example.com/page");
        for (source, url, wanted) in [
            ("*", "https://other.test/a.js", true),
            ("*", "data:text/plain,x", false),
            ("https:", "https://other.test/a.js", true),
            ("https:", "http://other.test/a.js", false),
            ("data:", "data:image/png;base64,AAAA", true),
            ("other.test", "https://other.test/a.js", true),
            ("other.test", "http://other.test/a.js", false),
            ("other.test", "https://sub.other.test/a.js", false),
            ("*.other.test", "https://sub.other.test/a.js", true),
            ("*.other.test", "https://other.test/a.js", false),
            ("http://other.test", "https://other.test/a.js", true),
            ("https://other.test:8443", "https://other.test/a.js", false),
            ("https://other.test:*", "https://other.test:8443/a.js", true),
            ("https://other.test/js/", "https://other.test/js/a.js", true),
            ("https://other.test/js/", "https://other.test/css/a.js", false),
            ("https://other.test/js/a.js", "https://other.test/js/a.js", true),
            ("https://other.test/js/a.js", "https://other.test/js/b.js", false),
        ] {
            assert_eq!(source_covers(source, &u(url), &own), wanted, "{source} for {url}");
        }
    }

    #[test]
    fn a_policy_refuses_what_it_does_not_name() {
        set_for_test("https://example.com/", "default-src 'self'; script-src 'nonce-abc' https://cdn.test; img-src *; style-src 'unsafe-inline'");
        assert!(any());
        // Scripts: the nonce, or the named host; not the page's own origin, which script-src leaves out.
        assert!(allows_inline(Kind::Script, "x()", Some("abc"), false));
        assert!(!allows_inline(Kind::Script, "x()", Some("xyz"), false));
        assert!(!allows_inline(Kind::Script, "x()", None, false));
        assert!(allows_element(Kind::Script, &u("https://cdn.test/a.js"), None, false));
        assert!(!allows_element(Kind::Script, &u("https://example.com/a.js"), None, false));
        assert!(allows_element(Kind::Script, &u("https://example.com/a.js"), Some("abc"), false));
        assert!(!allows_inline(Kind::ScriptAttr, "x()", None, false));
        assert!(!allows_eval());
        assert!(guards_eval());
        // The rest fall back on default-src, where they have no directive of their own.
        assert!(allows(Kind::Img, &u("https://anywhere.test/p.png")));
        assert!(allows_inline(Kind::Style, "p{}", None, false));
        assert!(allows(Kind::Connect, &u("https://example.com/api")));
        assert!(!allows(Kind::Connect, &u("https://other.test/api")));
        let found = take_violations();
        assert_eq!(found.len(), 6);
        assert_eq!((found[0].effective.as_str(), found[0].violated.as_str(), found[0].blocked.as_str()), ("script-src-elem", "script-src", "inline"));
        assert_eq!(found[2].blocked, "https://example.com/a.js");
        assert_eq!((found[4].effective.as_str(), found[4].blocked.as_str()), ("script-src", "eval"));
        assert_eq!((found[5].effective.as_str(), found[5].violated.as_str()), ("connect-src", "default-src"));
        assert!(found.iter().all(|v| v.enforced));
    }

    #[test]
    fn hashes_strict_dynamic_and_reports() {
        // sha256 of "alert(1)".
        set_for_test("https://example.com/", "script-src 'sha256-bhHHL3z2vDgxUt0W3dWQOrprscmda2Y5pLsLg4GF+pI=' 'unsafe-inline'");
        assert!(allows_inline(Kind::Script, "alert(1)", None, false));
        // Naming a hash takes back what 'unsafe-inline' gives.
        assert!(!allows_inline(Kind::Script, "alert(2)", None, false));
        set_for_test("https://example.com/", "script-src 'nonce-abc' 'strict-dynamic' https://cdn.test");
        // Only what a trusted script adds is trusted; the named host counts for nothing.
        assert!(!allows_element(Kind::Script, &u("https://cdn.test/a.js"), None, false));
        assert!(allows_element(Kind::Script, &u("https://anywhere.test/a.js"), None, true));
        take_violations();
        // A policy that only reports refuses nothing, and two policies must both allow.
        arriving(&[("content-security-policy-report-only".into(), "img-src 'none'".into()), ("content-security-policy".into(), "img-src 'self', img-src https:".into())]);
        new_page(&u("http://example.com/"));
        assert!(!allows(Kind::Img, &u("http://example.com/p.png")));
        assert!(!allows(Kind::Img, &u("https://other.test/p.png")));
        assert!(allows(Kind::Img, &u("https://example.com/p.png")));
        let found = take_violations();
        assert_eq!(found.iter().filter(|v| !v.enforced).count(), 3);
        assert_eq!(found.iter().filter(|v| v.enforced).count(), 2);
        // A page without a policy is asked nothing.
        new_page(&u("http://example.com/"));
        assert!(!any() && allows_eval() && take_violations().is_empty());
    }

    #[test]
    fn a_policy_in_other_letters_is_read_without_harm() {
        // A source that is not ASCII, of a length that had the nonce looked for in the middle of a character.
        set_for_test("https://example.com/", "script-src 'nonc\u{20ac}x' 'abcde\u{e9}' 'nonce-\u{e9}t\u{e9}'");
        assert!(!allows_inline(Kind::Script, "x()", Some("abc"), false));
        assert!(allows_inline(Kind::Script, "x()", Some("\u{e9}t\u{e9}"), false));
        take_violations();
        new_page(&u("about:blank"));
    }

    #[test]
    fn a_page_is_held_to_its_policy() {
        let html = "<!DOCTYPE html>\n<meta http-equiv=\"Content-Security-Policy\" content=\"script-src 'nonce-abc'\">\n<body>\n<script nonce=abc>document.body.setAttribute('a', 'ran')</script>\n<script>document.body.setAttribute('b', 'ran')</script>\n<script <script nonce=abc>document.body.setAttribute('c', 'ran')</script>\n<script nonce=abc>try { eval('1') } catch (e) { document.body.setAttribute('d', e.name) }</script>";
        let mut fonts = crate::font::Fonts::new();
        let mut net = crate::net::Net::default();
        let page = crate::page::Page::from_html(&u("about:blank"), html, &mut net, &mut fonts, 800.0, 600.0);
        let body = page.dom.find_tag("body").unwrap();
        let got = |name: &str| page.dom.element(body).unwrap().attr(name).map(str::to_string);
        assert_eq!(got("a").as_deref(), Some("ran"));
        assert_eq!(got("b"), None, "a script without the nonce ran");
        assert_eq!(got("c"), None, "a nonce in a tag that markup was slipped into was believed");
        assert_eq!(got("d").as_deref(), Some("EvalError"));
        assert_eq!(page.dom.scripts.values().map(|s| s.0).max(), Some(7));
        new_page(&u("about:blank"));
    }
    /// Build a page from markup and give back what its scripts noted on its body.
    fn noted(html: &str) -> impl Fn(&str) -> Option<String> + use<> {
        let mut fonts = crate::font::Fonts::new();
        let mut net = crate::net::Net::default();
        let page = crate::page::Page::from_html(&u("about:blank"), html, &mut net, &mut fonts, 800.0, 600.0);
        new_page(&u("about:blank"));
        move |name: &str| page.dom.element(page.dom.find_tag("body").unwrap()).unwrap().attr(name).map(str::to_string)
    }

    #[test]
    fn code_in_an_address_or_on_the_body_is_held_to_the_policy() {
        let page = |policy: &str| {
            format!(
                "<!DOCTYPE html>\n<meta http-equiv=\"Content-Security-Policy\" content=\"{policy}\">\n<body onload=\"document.body.setAttribute('loaded', 'ran')\">\n\
                 <a id=l href=\"javascript:document.body.setAttribute('link', 'ran')\">x</a>\n\
                 <script nonce=abc>\nlocation.href = \"javascript:document.body.setAttribute('place', 'ran')\";\ndocument.getElementById('l').click();\n</script>"
            )
        };
        let got = noted(&page("script-src 'nonce-abc'"));
        assert_eq!(got("place"), None, "a javascript: address given to location ran");
        assert_eq!(got("link"), None, "a javascript: link ran");
        assert_eq!(got("loaded"), None, "the body's onload attribute ran");
        // Where code written in the page is allowed, all three run as they did.
        let got = noted(&page("script-src 'unsafe-inline'"));
        assert_eq!((got("place").as_deref(), got("link").as_deref(), got("loaded").as_deref()), (Some("ran"), Some("ran"), Some("ran")));
    }

    #[test]
    fn no_maker_of_functions_turns_text_into_code() {
        let html = "<!DOCTYPE html>\n<meta http-equiv=\"Content-Security-Policy\" content=\"script-src 'nonce-abc'\">\n<body>\n<script nonce=abc>\n\
            const b = document.body, makers = { plain: function () {}, async: async function () {}, gen: function* () {}, asyncgen: async function* () {} };\n\
            for (const k in makers) { try { makers[k].constructor(\"document.body.setAttribute('ran-\" + k + \"', '1')\")(); b.setAttribute(k, 'made'); } catch (e) { b.setAttribute(k, e.name); } }\n\
            b.setAttribute('still', String((async function () {}) instanceof makers.async.constructor && typeof makers.gen().next === 'function'));\n</script>";
        let got = noted(html);
        for k in ["plain", "async", "gen", "asyncgen"] {
            assert_eq!(got(k).as_deref(), Some("EvalError"), "{k}");
            assert_eq!(got(&format!("ran-{k}")), None, "{k}");
        }
        assert_eq!(got("still").as_deref(), Some("true"));
    }
    #[test]
    fn what_a_script_imports_is_held_to_the_policy() {
        set_for_test("https://example.com/", "script-src 'self' https://cdn.test");
        assert!(allows_import(&u("https://example.com/m.js")) && allows_import(&u("https://cdn.test/m.js")));
        assert!(!allows_import(&u("https://other.test/m.js")) && !allows_import(&u("data:text/javascript,1")));
        assert_eq!(take_violations().iter().map(|v| v.blocked.clone()).collect::<Vec<_>>(), ["https://other.test/m.js", "data"]);
        // A script let in by its nonce hands the nonce on; so does one trusted to load others.
        set_for_test("https://example.com/", "script-src 'nonce-abc'");
        assert!(allows_import(&u("https://other.test/m.js")));
        set_for_test("https://example.com/", "script-src 'sha256-bhHHL3z2vDgxUt0W3dWQOrprscmda2Y5pLsLg4GF+pI=' 'strict-dynamic'");
        assert!(allows_import(&u("https://other.test/m.js")));
        set_for_test("https://example.com/", "script-src 'none'");
        assert!(!allows_import(&u("https://example.com/m.js")));
        // In the page: a module from an address the policy does not name is not fetched.
        let page = |policy: &str| {
            format!(
                "<!DOCTYPE html>\n<meta http-equiv=\"Content-Security-Policy\" content=\"{policy}\">\n<body>\n<script>\n\
                 import('data:text/javascript,document.body.setAttribute(\"module\", \"ran\")').then(() => document.body.setAttribute('import', 'done'), () => document.body.setAttribute('import', 'refused'));\n</script>"
            )
        };
        let got = noted(&page("script-src 'unsafe-inline'"));
        assert_eq!((got("module"), got("import").as_deref()), (None, Some("refused")));
        let got = noted(&page("script-src 'unsafe-inline' data:"));
        assert_eq!((got("module").as_deref(), got("import").as_deref()), (Some("ran"), Some("done")));
    }

    #[test]
    fn every_way_of_connecting_is_held_to_the_policy() {
        let page = |policy: &str, sockets: bool| {
            format!(
                "<!DOCTYPE html>\n<meta http-equiv=\"Content-Security-Policy\" content=\"{policy}\">\n<body>\n<script>\n\
                 const b = document.body, refused = [], sockets = {sockets};\n\
                 document.addEventListener('securitypolicyviolation', (e) => {{ refused.push(e.effectiveDirective + ' ' + e.blockedURI); b.setAttribute('refused', refused.join(', ')); }});\n\
                 try {{ const x = new XMLHttpRequest(); x.open('GET', 'data:text/plain,hello', false); x.send(); b.setAttribute('waited', x.responseText); }} catch (e) {{ b.setAttribute('waited', e.name); }}\n\
                 if (sockets) {{ const w = new WebSocket('ws://127.0.0.1:9/'); w.onerror = () => b.setAttribute('socket', 'failed'); }}\n\
                 if (sockets) {{ const s = new EventSource('http://127.0.0.1:9/'); s.onerror = () => b.setAttribute('stream', 'failed'); }}\n</script>"
            )
        };
        let got = noted(&page("connect-src 'none'", true));
        assert_eq!(got("waited").as_deref(), Some("NetworkError"));
        assert_eq!((got("socket").as_deref(), got("stream").as_deref()), (Some("failed"), Some("failed")));
        assert_eq!(got("refused").as_deref(), Some("connect-src data, connect-src ws://127.0.0.1:9/, connect-src http://127.0.0.1:9/"));
        // A policy that lets them is not in their way.
        let got = noted(&page("connect-src data:", false));
        assert_eq!((got("waited").as_deref(), got("refused")), (Some("hello"), None));
    }

    #[test]
    fn a_policy_that_only_reports_leaves_eval_its_view_of_the_variables() {
        let only_reports = [("Content-Security-Policy-Report-Only".to_string(), "script-src 'unsafe-inline'".to_string())];
        arriving(&only_reports);
        new_page(&u("about:blank"));
        assert!(!guards_eval() && allows_eval());
        assert_eq!(take_violations().len(), 1);
        arriving(&only_reports);
        let got = noted("<!DOCTYPE html><body><script>function f() { var near = 'seen'; try { return eval('near'); } catch (e) { return e.name; } }\ndocument.body.setAttribute('eval', f());</script>");
        assert_eq!(got("eval").as_deref(), Some("seen"));
    }
    #[test]
    fn a_base_element_is_held_to_base_uri() {
        let page = |policy: &str| {
            let html = format!("<!DOCTYPE html>\n<meta http-equiv=\"Content-Security-Policy\" content=\"{policy}\">\n<base href=\"https://elsewhere.test/dir/\">\n<body><a id=l href=\"next\">x</a>");
            let mut fonts = crate::font::Fonts::new();
            let mut net = crate::net::Net::default();
            let page = crate::page::Page::from_html(&u("https://example.com/at/page"), &html, &mut net, &mut fonts, 800.0, 600.0);
            let base = crate::loads::base(&page.dom, &page.url);
            let refused = take_violations();
            new_page(&u("about:blank"));
            (base.to_string(), refused)
        };
        // A script with a nonce and a relative address is not to be fetched from wherever a planted <base> points.
        let (base, refused) = page("script-src 'nonce-abc'; base-uri 'none'");
        assert_eq!(base, "https://example.com/at/page");
        assert_eq!(refused.iter().map(|v| (v.effective.as_str(), v.blocked.as_str())).collect::<Vec<_>>(), [("base-uri", "https://elsewhere.test/dir/")]);
        assert_eq!(page("base-uri 'self'").0, "https://example.com/at/page");
        assert_eq!(page("base-uri https://elsewhere.test").0, "https://elsewhere.test/dir/");
        // Nothing else speaks for it: without the directive a <base> is free.
        assert_eq!(page("default-src 'none'"), ("https://elsewhere.test/dir/".to_string(), Vec::new()));
    }
    #[test]
    fn what_a_trusted_script_writes_into_the_page_is_not_trusted_for_it() {
        // 'strict-dynamic' trusts the scripts a trusted script makes, not markup it writes: that is read as the page's own is.
        let html = "<!DOCTYPE html>\n<meta http-equiv=\"Content-Security-Policy\" content=\"script-src 'nonce-abc' 'strict-dynamic'\">\n<body>\n<script nonce=abc>\n\
            document.write(\"<script>document.body.setAttribute('written', 'ran')<\\/script>\");\n\
            document.write(\"<script nonce=abc>document.body.setAttribute('written-with-nonce', 'ran')<\\/script>\");\n\
            const s = document.createElement('script'); s.textContent = \"document.body.setAttribute('made', 'ran')\"; document.body.appendChild(s);\n</script>";
        let got = noted(html);
        assert_eq!(got("written"), None, "markup written by a trusted script ran without a nonce");
        assert_eq!((got("written-with-nonce").as_deref(), got("made").as_deref()), (Some("ran"), Some("ran")));
    }
    #[test]
    fn a_document_no_server_sent_is_held_to_the_policy_of_the_one_that_holds_it() {
        // In the page: a frame whose document is carried in its address does not run what the page may not.
        let page = |policy: &str| {
            format!(
                "<!DOCTYPE html>\n<meta http-equiv=\"Content-Security-Policy\" content=\"{policy}\">\n<body>\n\
                 <script nonce=abc>addEventListener('message', (e) => document.body.setAttribute(e.data, 'ran'))</script>\n\
                 <iframe src=\"data:text/html,<script>parent.postMessage('frame', '*')</script>\"></iframe>\n\
                 <object data=\"data:text/html,<script>parent.postMessage('object', '*')</script>\"></object>"
            )
        };
        let got = noted(&page("script-src 'nonce-abc'"));
        assert_eq!((got("frame"), got("object")), (None, None), "a data: document in a frame ran a script the page's policy forbids");
        let got = noted(&page("script-src 'unsafe-inline'"));
        assert_eq!((got("frame").as_deref(), got("object").as_deref()), (Some("ran"), Some("ran")));
        // In a frame: the document of a frame within it takes the frame's policies, not the page's.
        set_for_test("https://example.com/", "img-src 'none'");
        frame_doc(5, &u("https://example.com/framed"), &[("content-security-policy".to_string(), "script-src 'none'".to_string())]);
        frame_doc_from(6, 5);
        frame_doc_from(7, 0);
        assert!(!within(6, || allows_inline(Kind::Script, "x()", None, false)));
        assert!(within(6, || allows(Kind::Img, &u("https://example.com/p.png"))));
        assert!(within(7, || allows_inline(Kind::Script, "x()", None, false)));
        assert!(!within(7, || allows(Kind::Img, &u("https://example.com/p.png"))));
        take_violations();
        new_page(&u("about:blank"));
    }
}
