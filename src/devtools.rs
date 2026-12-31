//! Developer tools: what a tab's page thread can tell the window about its page.
//!
//! The console's messages, the document as a tree, what the style rules say of an element and
//! where its box is, the requests the page made, its scripts and what it keeps. The window draws
//! all of this (see `shell::dev`) and asks for it with `Cmd::Dev`; the same answers can be had
//! from the command line (`--dump-dom`, `--dump-network`, `--inspect`).
//!
//! A page nobody looks into pays next to nothing: its last few console messages are kept, and
//! requests are written down only once the tools have been opened or asked for.

use crate::css::{self, Color, Tok};
use crate::dom::{Dom, NodeData, NodeId};
use crate::font::Fonts;
use crate::map::{HashMap, HashSet};
use crate::net::{Net, Resource};
use crate::page::Page;
use crate::paint::Canvas;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use url::Url;

/// Somebody is looking: requests are written down, and console messages say where they are from.
static WATCHING: AtomicBool = AtomicBool::new(false);

/// `--devtools[=PANE[:ROW]]`: the window opens with the tools showing, on that pane.
pub static SHOW: Mutex<Option<String>> = Mutex::new(None);
/// `--inspect=SELECTOR`: the element the tools start on.
pub static INSPECT: Mutex<Option<String>> = Mutex::new(None);

pub fn watch_all() {
    WATCHING.store(true, Ordering::Relaxed);
}

pub fn watching() -> bool {
    WATCHING.load(Ordering::Relaxed)
}

/// The panes of the tools.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pane {
    Console,
    Elements,
    Network,
    Sources,
    Storage,
}

impl Pane {
    pub const ALL: [Pane; 5] = [Pane::Console, Pane::Elements, Pane::Network, Pane::Sources, Pane::Storage];
    pub fn name(self) -> &'static str {
        match self {
            Pane::Console => "Console",
            Pane::Elements => "Elements",
            Pane::Network => "Network",
            Pane::Sources => "Sources",
            Pane::Storage => "Storage",
        }
    }
    pub fn named(name: &str) -> Pane {
        Pane::ALL.into_iter().find(|p| p.name().eq_ignore_ascii_case(name.trim())).unwrap_or(Pane::Console)
    }
}

// ------------------------------------------------------------------ what the window asks and is told

/// What the window asks of a page thread.
pub enum Ask {
    /// The tools are showing, on this pane: say what there is, and go on saying what changes.
    Open(Pane),
    Close,
    /// Work out an expression in the page; the console tells what it came to.
    Eval(String),
    ClearConsole,
    /// Open an element of the tree, or close it.
    Toggle(NodeId),
    /// Open or close it and everything inside it.
    ToggleAll(NodeId),
    Select(NodeId),
    /// Select the first element a selector matches.
    Find(String),
    /// What is at this point of the document is the one to look at; with `done`, picking ends there.
    Pick { x: f32, y: f32, done: bool },
    /// The text of one of the sources.
    Source(usize),
    /// Answer `Tell::Synced` once everything asked before has been answered.
    Sync,
}

/// What a page thread tells the window.
pub enum Tell {
    /// More console messages; `reset` if they replace those there were.
    Console { reset: bool, more: Vec<Message> },
    Tree(Vec<Row>),
    /// The element in hand, and what is known of it.
    Node(Option<Box<Detail>>),
    Requests { reset: bool, more: Vec<Arc<Request>> },
    Sources(Vec<String>),
    Source(usize, String),
    Storage(Vec<Kept>),
    /// Picking an element out of the page has ended.
    Picked,
    Synced,
}

// ------------------------------------------------------------------ console

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Level {
    Log,
    Info,
    Warn,
    Error,
    Debug,
    /// What was typed into the console, and what it came to.
    Asked,
    Answer,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Message {
    pub level: Level,
    pub text: String,
    /// The script and line it is from, where that is known.
    pub source: String,
}

struct State {
    messages: VecDeque<Message>,
    /// How many messages there have been, and how many of them the window was told of.
    logged: usize,
    told: usize,
    open: bool,
    pane: Pane,
    /// The window has nothing yet of the page as it is.
    fresh: bool,
    expanded: HashSet<NodeId>,
    selected: Option<NodeId>,
    /// What the window last heard of the tree and of the element in hand.
    tree: u64,
    detail: Option<Option<Box<Detail>>>,
    /// When the element in hand was last looked into, and whether it has changed since.
    looked: Option<std::time::Instant>,
    owed: bool,
    kept: u64,
    /// The requests before this one were made for another page.
    net_from: u64,
    net_told: u64,
    /// The address the page was asked for under.
    asked: Option<String>,
    /// Linked stylesheets as tokens, by address.
    sheets: HashMap<String, Rc<Vec<Tok>>>,
    sync: bool,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State {
        messages: VecDeque::new(), logged: 0, told: 0, open: false, pane: Pane::Console, fresh: false, expanded: HashSet::default(), selected: None,
        tree: 0, detail: None, looked: None, owed: false, kept: 0, net_from: 0, net_told: 0, asked: None, sheets: HashMap::default(), sync: false,
    });
    /// The tools of this thread's page are showing.
    static OPEN: Cell<bool> = const { Cell::new(false) };
    /// Requests the tools make themselves are not written down.
    static QUIET: Cell<bool> = const { Cell::new(false) };
}

fn state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

/// The scripts of the platform itself: a message is not from them but from who called them.
const OURS: [&str; 4] = ["dom.js", "streams.js", "workers.js", "idb.js"];

/// The first place in a stack trace that is in a script of the page: its file and line.
pub fn place_of(trace: &str) -> String {
    for line in trace.lines() {
        let Some(at) = line.trim_start().strip_prefix("at ") else { continue };
        let at = at.trim_end();
        let at = match (at.rfind('('), at.ends_with(')')) {
            (Some(i), true) => &at[i + 1..at.len() - 1],
            _ => at,
        };
        // file:line:column
        let mut it = at.rsplitn(3, ':');
        let (Some(_), Some(line), Some(file)) = (it.next(), it.next(), it.next()) else { continue };
        if OURS.contains(&file) || file.is_empty() || line.parse::<u32>().is_err() {
            continue;
        }
        let short = if file.contains("://") { file.trim_end_matches('/').rsplit('/').next().unwrap_or(file).split(['?', '#']).next().unwrap_or(file) } else { file };
        return format!("{}:{line}", if short.is_empty() { file } else { short });
    }
    String::new()
}

fn clip(mut text: String, most: usize) -> String {
    if text.len() > most {
        let mut end = most;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text.push('…');
    }
    text
}

/// A console message of the page running on this thread. `place` is asked where the script
/// stands only if somebody is looking.
pub fn log(level: &str, text: String, place: impl FnOnce() -> String) {
    let level = match level {
        "info" => Level::Info,
        "warn" => Level::Warn,
        "error" => Level::Error,
        "debug" => Level::Debug,
        _ => Level::Log,
    };
    let looking = watching();
    // What went wrong says where in its own text.
    let mut source = if level == Level::Error { place_of(&text) } else { String::new() };
    if source.is_empty() && looking {
        source = place_of(&place());
    }
    let (most, long) = if looking { (1000, 20000) } else { (50, 600) };
    let message = Message { level, text: clip(text, long), source };
    // A script the console itself runs may log: the state is then in hand, and takes it after.
    let _ = STATE.try_with(|s| {
        if let Ok(mut s) = s.try_borrow_mut() {
            s.messages.push_back(message);
            while s.messages.len() > most {
                s.messages.pop_front();
            }
            s.logged += 1;
        }
    });
}

/// The console messages of this thread's page, oldest first.
#[cfg(test)]
pub fn messages() -> Vec<Message> {
    state(|s| s.messages.iter().cloned().collect())
}

/// This thread goes to another page: what was known of the last one is of no more use.
pub fn new_page(url: &Url) {
    state(|s| {
        s.messages.clear();
        s.told = s.logged;
        s.fresh = true;
        s.expanded.clear();
        s.selected = None;
        s.sheets.clear();
        s.net_from = SEQ.load(Ordering::Relaxed);
        s.net_told = s.net_from;
        s.asked = Some(url.to_string());
    });
}

// ------------------------------------------------------------------ network

/// A request and what came of it.
#[derive(Debug)]
pub struct Request {
    pub seq: u64,
    /// The page it was made for; none for a page itself.
    pub page: Option<String>,
    pub url: String,
    pub method: String,
    /// 0 if there was no answer.
    pub status: u16,
    pub content_type: String,
    /// The size of the body, unpacked.
    pub size: usize,
    pub ms: f64,
    pub sent: Vec<(String, String)>,
    pub got: Vec<(String, String)>,
    pub error: Option<String>,
    /// It was answered from the cache, without asking the server.
    pub cached: bool,
}

impl Request {
    /// What kind of thing came, in a word.
    pub fn kind(&self) -> &str {
        let t = self.content_type.split(';').next().unwrap_or("").trim();
        if self.error.is_some() {
            ""
        } else if t.contains("javascript") || t.contains("ecmascript") {
            "script"
        } else if t == "text/css" {
            "stylesheet"
        } else if t.starts_with("image/") {
            "image"
        } else if t.starts_with("font/") || t.contains("woff") || t.contains("opentype") || t.contains("truetype") {
            "font"
        } else if t.contains("json") {
            "json"
        } else if t.contains("html") {
            "document"
        } else if t.starts_with("text/") {
            "text"
        } else if t.contains("xml") {
            "xml"
        } else if t.starts_with("audio/") || t.starts_with("video/") {
            "media"
        } else if t.is_empty() {
            if self.page.is_none() { "document" } else { "" }
        } else {
            t.rsplit('/').next().unwrap_or(t)
        }
    }

    /// The last part of the address, as a name for it.
    pub fn name(&self) -> String {
        if self.url.starts_with("data:") {
            return self.url.chars().take(40).collect();
        }
        let bare = self.url.split('#').next().unwrap_or("");
        let (path, query) = bare.split_once('?').map_or((bare, ""), |(p, q)| (p, q));
        let last = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
        let host = path.split("://").nth(1).unwrap_or(path).trim_end_matches('/');
        let name = if path.ends_with('/') || last.is_empty() || last == host { host.to_string() } else { last.to_string() };
        if query.is_empty() { name } else { format!("{name}?{query}") }
    }

    pub fn status_text(&self) -> String {
        match (&self.error, self.status) {
            (Some(_), _) => "failed".to_string(),
            (None, 0) => "-".to_string(),
            (None, s) => s.to_string(),
        }
    }
}

static SEQ: AtomicU64 = AtomicU64::new(0);
static REQUESTS: Mutex<VecDeque<Arc<Request>>> = Mutex::new(VecDeque::new());
/// No more requests than this are remembered.
const MOST_REQUESTS: usize = 4000;

/// A request under way that is being written down.
pub struct Watch {
    page: Option<String>,
    url: String,
    method: String,
    began: std::time::Instant,
    sent: Vec<(String, String)>,
    pub cached: bool,
}

/// An address as it is written down: one that carries its own content is cut short.
fn address(url: &str) -> String {
    if url.starts_with("data:") { clip(url.to_string(), 120) } else { url.to_string() }
}

/// Begin writing a request down, if anybody is looking.
pub fn watch(page: Option<&Url>, url: &Url, method: &str) -> Option<Watch> {
    if !watching() || QUIET.with(|q| q.get()) {
        return None;
    }
    Some(Watch { page: page.map(|p| address(p.as_str())), url: address(url.as_str()), method: method.to_string(), began: std::time::Instant::now(), sent: Vec::new(), cached: false })
}

impl Watch {
    /// The headers it goes out with.
    pub fn sends(&mut self, req: &ureq::Request) {
        for name in req.header_names() {
            if let Some(v) = req.header(&name) {
                self.sent.push((name, v.to_string()));
            }
        }
    }
}

/// What came of a request that was being written down.
pub fn seen(watch: Option<Watch>, out: &Result<Resource, String>) {
    let Some(w) = watch else { return };
    let ms = w.began.elapsed().as_secs_f64() * 1000.0;
    let (status, content_type, size, got, error) = match out {
        Ok(r) => (r.status, r.content_type.clone(), r.bytes.len(), r.headers.clone(), None),
        Err(e) => (0, String::new(), 0, Vec::new(), Some(e.clone())),
    };
    let mut all = REQUESTS.lock().unwrap();
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    all.push_back(Arc::new(Request { seq, page: w.page, url: w.url, method: w.method, status, content_type, size, ms, sent: w.sent, got, error, cached: w.cached }));
    while all.len() > MOST_REQUESTS {
        all.pop_front();
    }
}

/// Do something without its requests being written down.
fn quietly<R>(f: impl FnOnce() -> R) -> R {
    let was = QUIET.with(|q| q.replace(true));
    let out = f();
    QUIET.with(|q| q.set(was));
    out
}

/// An address without what does not matter in telling two requests apart.
fn bare(url: &str) -> &str {
    let u = url.split('#').next().unwrap_or(url);
    u.strip_prefix("https://").or_else(|| u.strip_prefix("http://")).unwrap_or(u)
}

/// The requests from number `from` on that were made for a page, and those that fetched the page
/// itself: it was asked for under `asked`, and may have been sent on from there.
pub fn requests(from: u64, page: Option<&Url>, asked: Option<&str>) -> Vec<Arc<Request>> {
    let all = REQUESTS.lock().unwrap();
    let page = page.map(|p| address(p.as_str()));
    let page = page.as_deref();
    let mut next: Option<String> = asked.map(|a| bare(&address(a)).to_string());
    let mut out = Vec::new();
    for r in all.iter().filter(|r| r.seq >= from) {
        let own = match (&r.page, page) {
            (Some(p), Some(page)) => p == page,
            (None, page) => {
                let hit = next.as_deref() == Some(bare(&r.url)) || page.is_some_and(|p| bare(p) == bare(&r.url));
                if hit && matches!(r.status, 301 | 302 | 303 | 307 | 308) {
                    let to = r.got.iter().find(|h| h.0 == "location").and_then(|h| Url::parse(&r.url).ok()?.join(&h.1).ok());
                    next = to.map(|u| bare(u.as_str()).to_string());
                }
                hit
            }
            _ => false,
        };
        if own {
            out.push(r.clone());
        }
    }
    out
}

pub fn size_text(n: usize) -> String {
    if n < 1000 {
        format!("{n} B")
    } else if n < 1_000_000 {
        format!("{:.1} kB", n as f64 / 1000.0)
    } else {
        format!("{:.1} MB", n as f64 / 1e6)
    }
}

pub fn time_text(ms: f64) -> String {
    if ms < 1000.0 { format!("{ms:.0} ms") } else { format!("{:.2} s", ms / 1000.0) }
}

/// Every request written down, a line each: for `--dump-network`.
pub fn dump_network() -> String {
    let all = REQUESTS.lock().unwrap();
    let mut out = String::new();
    for r in all.iter() {
        out.push_str(&format!("{}\t{}\t{}\t{}\t{}\t{}{}\n", r.method, r.status_text(), r.kind(), size_text(r.size), time_text(r.ms), r.url, if r.cached { "\t(cache)" } else { "" }));
    }
    out
}

// ------------------------------------------------------------------ the document as a tree

/// What a piece of a row of the tree is, for its colour.
#[derive(Clone, Copy, PartialEq, Debug, Hash)]
pub enum Tint {
    Mark,
    Tag,
    Name,
    Value,
    Text,
    Note,
}

/// A row of the tree as shown: a node, or the end tag of an open element.
#[derive(Clone, PartialEq, Debug, Hash)]
pub struct Row {
    pub node: NodeId,
    pub depth: u16,
    /// Whether it is open, if there is anything inside it to show.
    pub open: Option<bool>,
    pub closing: bool,
    pub parts: Vec<(Tint, String)>,
}

impl Row {
    pub fn text(&self) -> String {
        self.parts.iter().map(|p| p.1.as_str()).collect()
    }
}

const VOID: [&str; 14] = ["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr"];

/// Text on one line, no longer than `most` characters.
fn excerpt(text: &str, most: usize) -> String {
    let mut out = String::new();
    let mut n = 0;
    for word in text.split_whitespace() {
        if n > 0 {
            out.push(' ');
            n += 1;
        }
        for c in word.chars() {
            if n >= most {
                out.push('…');
                return out;
            }
            out.push(c);
            n += 1;
        }
    }
    out
}

struct Walk<'a> {
    dom: &'a Dom,
    open: &'a dyn Fn(NodeId) -> bool,
    /// The documents in frames, by the element that shows each.
    framed: HashMap<NodeId, NodeId>,
    most: usize,
    out: Vec<Row>,
}

impl Walk<'_> {
    /// What of a node's inside is shown: its children but for blank text, its shadow tree and its document.
    fn inside(&self, n: NodeId) -> Vec<NodeId> {
        let dom = self.dom;
        let mut kids: Vec<NodeId> = Vec::new();
        if let Some((root, _)) = dom.shadow_of(n) {
            kids.push(root);
        }
        kids.extend(dom.nodes[n].children.iter().copied().filter(|&c| !matches!(&dom.nodes[c].data, NodeData::Text(t) if t.trim().is_empty())));
        if let Some(&doc) = self.framed.get(&n) {
            kids.push(doc);
        }
        kids
    }

    fn row(&mut self, node: NodeId, depth: usize, open: Option<bool>, closing: bool, parts: Vec<(Tint, String)>) {
        if self.out.len() < self.most {
            self.out.push(Row { node, depth: depth.min(u16::MAX as usize) as u16, open, closing, parts });
        }
    }

    fn node(&mut self, n: NodeId, depth: usize) {
        if self.out.len() >= self.most {
            return;
        }
        let dom = self.dom;
        let s = |t: &str| t.to_string();
        match &dom.nodes[n].data {
            NodeData::Document if n == Dom::ROOT => {
                for c in self.inside(n) {
                    self.node(c, depth);
                }
            }
            NodeData::Document => {
                let name = if dom.host_of(n).is_some() { "#shadow-root" } else { "#document" };
                let kids = self.inside(n);
                let open = (!kids.is_empty()).then(|| (self.open)(n));
                self.row(n, depth, open, false, vec![(Tint::Note, s(name))]);
                if open == Some(true) {
                    for c in kids {
                        self.node(c, depth + 1);
                    }
                }
            }
            NodeData::Doctype(name) => self.row(n, depth, None, false, vec![(Tint::Note, format!("<!DOCTYPE {name}>"))]),
            NodeData::Comment(t) => self.row(n, depth, None, false, vec![(Tint::Note, format!("<!-- {} -->", excerpt(t, 100)))]),
            NodeData::Pi(t, d) => self.row(n, depth, None, false, vec![(Tint::Note, format!("<?{t} {}?>", excerpt(d, 100)))]),
            NodeData::Text(t) => self.row(n, depth, None, false, vec![(Tint::Mark, s("\"")), (Tint::Text, excerpt(t, 160)), (Tint::Mark, s("\""))]),
            NodeData::Element(e) => {
                let mut parts = vec![(Tint::Mark, s("<")), (Tint::Tag, e.qname().into_owned())];
                for (k, v) in &e.attrs {
                    parts.push((Tint::Name, format!(" {k}")));
                    if !v.is_empty() {
                        parts.push((Tint::Mark, s("=\"")));
                        parts.push((Tint::Value, excerpt(v, 100)));
                        parts.push((Tint::Mark, s("\"")));
                    }
                }
                parts.push((Tint::Mark, s(">")));
                let end = || vec![(Tint::Mark, s("</")), (Tint::Tag, e.tag.clone()), (Tint::Mark, s(">"))];
                let kids = self.inside(n);
                // A little text and nothing else goes on the element's own row.
                let only_text = match kids[..] {
                    [k] => match &dom.nodes[k].data {
                        NodeData::Text(t) if t.trim().chars().count() <= 80 && !t.trim().contains('\n') => Some(t.trim().to_string()),
                        _ => None,
                    },
                    _ => None,
                };
                if kids.is_empty() {
                    if !VOID.contains(&e.tag.as_str()) {
                        parts.extend(end());
                    }
                    self.row(n, depth, None, false, parts);
                } else if let Some(text) = only_text {
                    parts.push((Tint::Text, text));
                    parts.extend(end());
                    self.row(n, depth, None, false, parts);
                } else if (self.open)(n) {
                    self.row(n, depth, Some(true), false, parts);
                    for c in kids {
                        self.node(c, depth + 1);
                    }
                    self.row(n, depth, None, true, end());
                } else {
                    parts.push((Tint::Note, s("…")));
                    parts.extend(end());
                    self.row(n, depth, Some(false), false, parts);
                }
            }
        }
    }
}

/// The document as rows, top to bottom, looking only into what `open` says is open.
pub fn tree(dom: &Dom, open: &dyn Fn(NodeId) -> bool, most: usize) -> Vec<Row> {
    let framed = dom.frames.iter().map(|(&doc, &el)| (el, doc)).collect();
    let mut w = Walk { dom, open, framed, most, out: Vec::new() };
    w.node(Dom::ROOT, 0);
    if w.out.len() >= most {
        w.out.push(Row { node: Dom::ROOT, depth: 0, open: None, closing: true, parts: vec![(Tint::Note, "… and more".to_string())] });
    }
    w.out
}

/// The whole document, indented: for `--dump-dom`.
pub fn dump_dom(dom: &Dom) -> String {
    let mut out = String::new();
    for r in tree(dom, &|_| true, usize::MAX - 1) {
        out.push_str(&"  ".repeat(r.depth as usize));
        out.push_str(&r.text());
        out.push('\n');
    }
    out
}

/// The node a node is inside of, be that across the edge of a shadow tree or of a frame.
fn above(dom: &Dom, n: NodeId) -> Option<NodeId> {
    dom.up(n).or_else(|| dom.frames.get(&n).copied())
}

/// How an element is told from others: its tag, id and classes.
fn label(dom: &Dom, n: NodeId) -> String {
    match &dom.nodes[n].data {
        NodeData::Element(e) => {
            let mut s = e.tag.clone();
            if let Some(id) = e.id.as_ref().filter(|i| !i.is_empty()) {
                s.push('#');
                s.push_str(id);
            }
            for c in e.classes.iter().take(3) {
                s.push('.');
                s.push_str(c);
            }
            s
        }
        NodeData::Text(_) => "#text".into(),
        NodeData::Comment(_) => "#comment".into(),
        NodeData::Pi(t, _) => format!("?{t}"),
        NodeData::Doctype(_) => "#doctype".into(),
        NodeData::Document => if dom.host_of(n).is_some() { "#shadow-root".into() } else { "#document".into() },
    }
}

// ------------------------------------------------------------------ an element in hand

/// The margins of a box as its style gives them; where that leaves them open, as the layout made them.
fn margins(b: &crate::layout::LBox) -> [f32; 4] {
    std::array::from_fn(|i| match b.style.margin[i] {
        crate::style::Size::Px(v) => v,
        _ => b.m[i],
    })
}

/// A style rule that speaks of the element.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Rule {
    pub selector: String,
    /// The sheet it is in.
    pub from: String,
    /// Property, value, and whether another rule has the last word on it.
    pub decls: Vec<(String, String, bool)>,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Detail {
    pub node: NodeId,
    /// The way down to it from the root.
    pub path: String,
    /// The border box: left, top, right, bottom, in the document.
    pub rect: Option<(f32, f32, f32, f32)>,
    /// The width and height of the content box.
    pub content: (f32, f32),
    /// Top, right, bottom, left.
    pub margin: [f32; 4],
    pub border: [f32; 4],
    pub padding: [f32; 4],
    pub rules: Vec<Rule>,
    pub computed: Vec<(String, String)>,
}

/// The properties the computed style is shown for, where they have a value.
const PROPS: &[&str] = &[
    "display", "position", "top", "right", "bottom", "left", "float", "clear", "z-index", "box-sizing", "width", "height", "min-width", "max-width", "min-height", "max-height",
    "margin-top", "margin-right", "margin-bottom", "margin-left", "padding-top", "padding-right", "padding-bottom", "padding-left",
    "border-top-width", "border-right-width", "border-bottom-width", "border-left-width", "border-top-style", "border-top-color", "border-radius",
    "color", "background-color", "background-image", "opacity", "visibility", "overflow", "font-family", "font-size", "font-weight", "font-style", "line-height", "letter-spacing",
    "text-align", "text-decoration", "text-transform", "white-space", "vertical-align", "list-style-type", "cursor",
    "flex-direction", "flex-wrap", "justify-content", "align-items", "flex-grow", "flex-shrink", "flex-basis", "gap", "grid-template-columns", "grid-template-rows",
    "transform", "transition", "animation-name", "box-shadow",
];

fn trim(toks: &[Tok]) -> &[Tok] {
    let from = toks.iter().position(|t| !matches!(t, Tok::Ws)).unwrap_or(toks.len());
    let to = toks.iter().rposition(|t| !matches!(t, Tok::Ws)).map_or(from, |i| i + 1);
    &toks[from..to]
}

/// The declarations of a block, as written.
fn decls(body: &[Tok]) -> Vec<(String, String, bool)> {
    let mut out = Vec::new();
    for d in body.split(|t| matches!(t, Tok::Semi)) {
        let Some(colon) = d.iter().position(|t| matches!(t, Tok::Colon)) else { continue };
        // A rule nested in the block is not a declaration.
        if d.iter().any(|t| matches!(t, Tok::Curly(_))) {
            continue;
        }
        let name = crate::computed::text(trim(&d[..colon]));
        let value = crate::computed::text(trim(&d[colon + 1..]));
        if !name.is_empty() && !name.contains(' ') && !value.is_empty() {
            out.push((if name.starts_with("--") { name } else { name.to_ascii_lowercase() }, value, false));
        }
    }
    out
}

/// The rules of a sheet that speak of an element, each with how much its selector weighs.
fn matched(dom: &Dom, n: NodeId, toks: &[Tok], from: &str, out: &mut Vec<(u32, Rule)>) {
    let mut i = 0;
    while i < toks.len() {
        // A statement runs to its block, or to a semicolon.
        let mut j = i;
        while j < toks.len() && !matches!(toks[j], Tok::Curly(_) | Tok::Semi) {
            j += 1;
        }
        let prelude = trim(&toks[i..j]);
        match (prelude.first(), toks.get(j)) {
            (Some(Tok::At(name)), Some(Tok::Curly(body))) => match name.as_str() {
                "media" => {
                    if css::media_matches(&prelude[1..]) {
                        matched(dom, n, body, from, out);
                    }
                }
                // Whether these hold is not asked: their rules are shown as if they did.
                "supports" | "layer" | "container" => matched(dom, n, body, from, out),
                _ => {}
            },
            (Some(Tok::At(_)), _) | (None, _) => {}
            (Some(_), Some(Tok::Curly(body))) => {
                if let Some(sels) = css::parse_selector_list(prelude) {
                    let weight = sels.iter().filter(|s| s.pseudo_el == css::PseudoEl::None && !s.compounds.is_empty() && crate::style::matches(dom, n, s, s.compounds.len() - 1)).map(|s| s.specificity).max();
                    if let Some(w) = weight {
                        out.push((w, Rule { selector: crate::computed::text(prelude), from: from.to_string(), decls: decls(body) }));
                    }
                }
            }
            _ => {}
        }
        i = j + 1;
    }
}

/// The stylesheets of the page as written, in the order of the document: where each is from, and its tokens.
fn sheets(page: &Page, net: &mut Net, known: &mut HashMap<String, Rc<Vec<Tok>>>) -> Vec<(String, Rc<Vec<Tok>>)> {
    let dom = &page.dom;
    let base = crate::loads::base(dom, &page.url);
    let mut out = Vec::new();
    for n in dom.descendants(Dom::ROOT) {
        let Some(e) = dom.element(n) else { continue };
        if e.tag == "style" {
            out.push(("<style>".to_string(), Rc::new(css::tokenize(&dom.sheet_text(n)))));
        } else if e.tag == "link" && e.attr("rel").is_some_and(|r| r.to_ascii_lowercase().split_ascii_whitespace().any(|t| t == "stylesheet")) {
            let Some(u) = e.attr("href").and_then(|h| base.join(h.trim()).ok()) else { continue };
            let name = u.path().rsplit('/').next().filter(|s| !s.is_empty()).unwrap_or(u.as_str()).to_string();
            if let Some(css) = dom.sheet_override(n) {
                out.push((name, Rc::new(css::tokenize(css))));
                continue;
            }
            let toks = match known.get(u.as_str()) {
                Some(t) => t.clone(),
                None => {
                    let text = quietly(|| net.fetch(&u)).ok().filter(|r| !r.content_type.starts_with("text/html")).map(|r| crate::net::decode_text(&r.bytes, &r.content_type)).unwrap_or_default();
                    let t = Rc::new(css::tokenize(&text));
                    known.insert(u.to_string(), t.clone());
                    t
                }
            };
            out.push((name, toks));
        }
    }
    out
}

/// What is known of an element: where its box is, which rules speak of it, and what its style comes to.
/// The page must have been laid out.
pub fn inspect(page: &Page, net: &mut Net, n: NodeId) -> Detail {
    let mut known = state(|s| std::mem::take(&mut s.sheets));
    let out = inspect_with(page, net, n, &mut known);
    state(|s| s.sheets = known);
    out
}

fn inspect_with(page: &Page, net: &mut Net, n: NodeId, known: &mut HashMap<String, Rc<Vec<Tok>>>) -> Detail {
    let dom = &page.dom;
    let mut d = Detail { node: n, ..Detail::default() };
    let mut names = vec![label(dom, n)];
    let mut cur = above(dom, n);
    while let Some(p) = cur.filter(|&p| p != Dom::ROOT) {
        names.push(label(dom, p));
        cur = above(dom, p);
    }
    names.reverse();
    d.path = names.join(" > ");
    let Some(e) = dom.element(n) else { return d };

    // Its box, where it has one in the page's own document.
    let root = page.root.as_ref();
    let laid = root.and_then(|r| crate::layout::box_of(r, n));
    if let Some([border, padding]) = root.and_then(|r| crate::layout::rect_of(r, dom, n)) {
        d.rect = Some(border);
        d.content = (padding.2 - padding.0, padding.3 - padding.1);
    }
    if let Some(b) = laid {
        (d.margin, d.border, d.padding, d.content) = (margins(b), b.b, b.p, (b.w, b.h));
    }

    // The rules: what the element says of itself first, then the heaviest selector, the later of two equals before the other.
    let mut found: Vec<(u32, Rule)> = Vec::new();
    for (from, toks) in sheets(page, net, known) {
        matched(dom, n, &toks, &from, &mut found);
    }
    let mut order: Vec<usize> = (0..found.len()).collect();
    order.sort_by(|&a, &b| found[b].0.cmp(&found[a].0).then(b.cmp(&a)));
    let mut rules: Vec<Rule> = Vec::new();
    if let Some(own) = e.attr("style").filter(|s| !s.trim().is_empty()) {
        rules.push(Rule { selector: "element.style".into(), from: String::new(), decls: decls(&css::tokenize(own)) });
    }
    let mut found: Vec<Option<Rule>> = found.into_iter().map(|f| Some(f.1)).collect();
    rules.extend(order.into_iter().filter_map(|i| found[i].take()));
    // Of the declarations of one property, an important one wins, else the first.
    let mut winner: HashMap<String, (usize, usize)> = HashMap::default();
    let important = |v: &str| v.to_ascii_lowercase().replace(' ', "").ends_with("!important");
    for (ri, r) in rules.iter().enumerate() {
        // Within a rule the last one counts.
        for (di, (name, value, _)) in r.decls.iter().enumerate().rev() {
            match winner.get(name) {
                None => drop(winner.insert(name.clone(), (ri, di))),
                Some(&(wr, wd)) if important(value) && !important(&rules[wr].decls[wd].1) => drop(winner.insert(name.clone(), (ri, di))),
                _ => {}
            }
        }
    }
    for (ri, r) in rules.iter_mut().enumerate() {
        for (di, d) in r.decls.iter_mut().enumerate() {
            d.2 = winner.get(&d.0) != Some(&(ri, di));
        }
    }
    d.rules = rules;

    if let Some(st) = page.styles.as_ref().and_then(|s| s.styles.get(n).cloned().flatten()) {
        let mut used = || {
            let (root, b) = (root?, laid?);
            let r = b.border_box();
            Some(crate::computed::Used { size: crate::layout::used_size(root, n), outer: (r.2 - r.0, r.3 - r.1), margin: b.m, padding: b.p, tracks: b.tracks.as_deref().cloned() })
        };
        for p in PROPS {
            if let Some(v) = crate::computed::value(&st, p, &mut used).filter(|v| !v.is_empty()) {
                d.computed.push((p.to_string(), v));
            }
        }
    }
    d
}

fn sides(v: [f32; 4]) -> String {
    let f = |x: f32| ((x * 100.0).round() / 100.0).to_string();
    if v.iter().all(|x| *x == v[0]) { f(v[0]) } else { v.map(f).join(" ") }
}

/// An element in words: for `--inspect`.
pub fn describe(d: &Detail) -> String {
    let mut out = format!("{}\n", d.path);
    match d.rect {
        Some(r) => out.push_str(&format!("box: {} x {} at ({}, {})\n", sides([r.2 - r.0; 4]), sides([r.3 - r.1; 4]), sides([r.0; 4]), sides([r.1; 4]))),
        None => out.push_str("box: none\n"),
    }
    out.push_str(&format!("content: {} x {}\nmargin: {}\nborder: {}\npadding: {}\n", sides([d.content.0; 4]), sides([d.content.1; 4]), sides(d.margin), sides(d.border), sides(d.padding)));
    for r in &d.rules {
        out.push_str(&format!("\n{} {{{}\n", r.selector, if r.from.is_empty() { String::new() } else { format!("  /* {} */", r.from) }));
        for (k, v, over) in &r.decls {
            out.push_str(&format!("  {k}: {v};{}\n", if *over { "  /* overridden */" } else { "" }));
        }
        out.push_str("}\n");
    }
    out.push_str("\ncomputed:\n");
    for (k, v) in &d.computed {
        out.push_str(&format!("  {k}: {v}\n"));
    }
    out
}

/// The first element a selector matches.
pub fn query(dom: &Dom, selector: &str) -> Option<NodeId> {
    let sels = css::parse_selector_list(trim(&css::tokenize(selector)))?;
    dom.descendants(Dom::ROOT).into_iter().find(|&n| dom.element(n).is_some() && sels.iter().any(|s| !s.compounds.is_empty() && crate::style::matches(dom, n, s, s.compounds.len() - 1)))
}

// ------------------------------------------------------------------ sources and storage

/// The scripts and stylesheets of the page: a name for each, and where its text is.
fn sources(page: &Page) -> Vec<(String, Result<Url, NodeId>)> {
    let dom = &page.dom;
    let base = crate::loads::base(dom, &page.url);
    let mut out = Vec::new();
    let (mut scripts, mut styles) = (0, 0);
    let name = |u: &Url| u.path().rsplit('/').next().filter(|s| !s.is_empty()).unwrap_or(u.as_str()).to_string();
    for n in dom.descendants(Dom::ROOT) {
        let Some(e) = dom.element(n) else { continue };
        match e.tag.as_str() {
            "script" => match e.attr("src").map(|s| base.join(s.trim())) {
                Some(Ok(u)) => out.push((name(&u), Ok(u))),
                Some(Err(_)) => {}
                None if dom.text_content(n).trim().is_empty() => {}
                None => {
                    scripts += 1;
                    out.push((format!("(inline script {scripts})"), Err(n)));
                }
            },
            "style" => {
                styles += 1;
                out.push((format!("(inline style {styles})"), Err(n)));
            }
            "link" if e.attr("rel").is_some_and(|r| r.to_ascii_lowercase().split_ascii_whitespace().any(|t| t == "stylesheet")) => {
                if let Some(Ok(u)) = e.attr("href").map(|h| base.join(h.trim())) {
                    out.push((name(&u), Ok(u)));
                }
            }
            _ => {}
        }
    }
    out
}

fn source_text(page: &Page, net: &mut Net, at: usize) -> String {
    match sources(page).into_iter().nth(at).map(|s| s.1) {
        Some(Err(n)) if n < page.dom.nodes.len() => page.dom.text_content(n),
        Some(Ok(u)) => match quietly(|| net.fetch(&u)) {
            Ok(r) => crate::net::decode_text(&r.bytes, &r.content_type),
            Err(e) => format!("(could not be fetched: {e})"),
        },
        _ => String::new(),
    }
}

/// Something a page keeps: where (a cookie, local storage), its name, its value and what else is known of it.
#[derive(Clone, PartialEq, Debug, Hash)]
pub struct Kept {
    pub place: &'static str,
    pub name: String,
    pub value: String,
    pub more: String,
}

/// What the page's address keeps: its cookies and its local storage.
pub fn storage(url: &Url) -> Vec<Kept> {
    let mut out: Vec<Kept> = crate::cookies::shown(url).into_iter().map(|(name, value, more)| Kept { place: "Cookie", name, value, more }).collect();
    if let Ok(serde_json::Value::Object(map)) = serde_json::from_str(&crate::js::stored(url)) {
        for (k, v) in map {
            let value = v.as_str().map_or_else(|| v.to_string(), str::to_string);
            out.push(Kept { place: "Local storage", name: k, value, more: String::new() });
        }
    }
    out
}

// ------------------------------------------------------------------ the page thread's end

fn hash_of<T: Hash>(v: &T) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

/// Open everything from a node up to the root, so that it shows in the tree.
fn reveal(s: &mut State, dom: &Dom, n: NodeId) {
    let mut cur = above(dom, n);
    while let Some(p) = cur {
        s.expanded.insert(p);
        cur = above(dom, p);
    }
}

/// Do what the window asked. Answers whether the page has to be painted again.
pub fn answer(ask: Ask, page: Option<&mut Page>, net: &mut Net, fonts: &mut Fonts, out: &mut Vec<Tell>) -> bool {
    match ask {
        Ask::Open(pane) => {
            watch_all();
            OPEN.with(|o| o.set(true));
            state(|s| {
                // Showing for the first time, or again after being closed, the window has nothing.
                s.fresh |= !s.open;
                s.open = true;
                if s.pane != pane {
                    s.pane = pane;
                    (s.tree, s.detail, s.kept) = (0, None, 0);
                    if pane == Pane::Sources {
                        s.fresh = true;
                    }
                }
            });
            true
        }
        Ask::Close => {
            OPEN.with(|o| o.set(false));
            state(|s| s.open = false);
            true
        }
        Ask::Eval(code) => {
            let said = |level, text: String| state(|s| {
                s.messages.push_back(Message { level, text: clip(text, 20000), source: String::new() });
                s.logged += 1;
            });
            said(Level::Asked, code.clone());
            match page.map(|p| p.evaluate(net, fonts, &code)) {
                Some(Ok(v)) => said(Level::Answer, v),
                Some(Err(e)) => said(Level::Error, e),
                None => said(Level::Error, "There is no page to ask".into()),
            }
            true
        }
        Ask::ClearConsole => {
            state(|s| {
                s.messages.clear();
                s.told = s.logged;
            });
            out.push(Tell::Console { reset: true, more: Vec::new() });
            false
        }
        Ask::Toggle(n) => {
            state(|s| {
                if !s.expanded.remove(&n) {
                    s.expanded.insert(n);
                }
                s.tree = 0;
            });
            false
        }
        Ask::ToggleAll(n) => {
            let Some(page) = page.filter(|p| n < p.dom.nodes.len()) else { return false };
            let dom = &page.dom;
            state(|s| {
                let open = !s.expanded.contains(&n);
                let mut stack = vec![n];
                while let Some(k) = stack.pop() {
                    if open { s.expanded.insert(k) } else { s.expanded.remove(&k) };
                    stack.extend(dom.nodes[k].children.iter().copied().filter(|&c| !dom.nodes[c].children.is_empty()));
                    stack.extend(dom.shadow_of(k).map(|r| r.0));
                }
                s.tree = 0;
            });
            false
        }
        Ask::Select(n) => {
            let Some(page) = page.filter(|p| n < p.dom.nodes.len()) else { return false };
            state(|s| {
                s.selected = Some(n);
                reveal(s, &page.dom, n);
                (s.tree, s.detail) = (0, None);
            });
            true
        }
        Ask::Find(selector) => {
            let Some(page) = page else { return false };
            let Some(n) = query(&page.dom, &selector) else { return false };
            state(|s| {
                s.selected = Some(n);
                reveal(s, &page.dom, n);
                (s.tree, s.detail) = (0, None);
            });
            true
        }
        Ask::Pick { x, y, done } => {
            if done {
                out.push(Tell::Picked);
            }
            let Some(page) = page else { return false };
            page.sync(net, fonts);
            let Some((mut n, _)) = page.find(x, y) else { return false };
            // Text is picked by the element it is in.
            while page.dom.element(n).is_none() {
                let Some(p) = above(&page.dom, n) else { break };
                n = p;
            }
            state(|s| {
                let moved = s.selected != Some(n);
                s.selected = Some(n);
                reveal(s, &page.dom, n);
                if moved {
                    (s.tree, s.detail) = (0, None);
                }
                moved
            })
        }
        Ask::Source(at) => {
            if let Some(page) = page {
                out.push(Tell::Source(at, source_text(page, net, at)));
            }
            false
        }
        Ask::Sync => {
            state(|s| s.sync = true);
            false
        }
    }
}

/// Say what the window does not know yet, if the tools are showing. `changed` if the page may
/// look different from when this was last asked.
pub fn news(mut page: Option<&mut Page>, net: &mut Net, fonts: &mut Fonts, changed: bool, out: &mut Vec<Tell>) {
    if !OPEN.with(|o| o.get()) {
        // The window waits for an answer even so.
        if state(|s| std::mem::take(&mut s.sync)) {
            out.push(Tell::Synced);
        }
        return;
    }
    let (fresh, pane) = state(|s| (std::mem::take(&mut s.fresh), s.pane));
    if fresh {
        state(|s| {
            s.told = s.logged - s.messages.len().min(s.logged);
            s.net_told = s.net_from;
            (s.tree, s.detail, s.kept) = (0, None, 0);
        });
    }
    // The console.
    let more: Vec<Message> = state(|s| {
        let new = (s.logged - s.told).min(s.messages.len());
        s.told = s.logged;
        s.messages.iter().skip(s.messages.len() - new).cloned().collect()
    });
    if fresh || !more.is_empty() {
        out.push(Tell::Console { reset: fresh, more });
    }
    // The requests.
    let (from, asked) = state(|s| (s.net_told, s.asked.clone()));
    let all = requests(state(|s| s.net_from), net.page.as_ref(), asked.as_deref());
    let more: Vec<Arc<Request>> = all.into_iter().filter(|r| r.seq >= from).collect();
    if let Some(last) = more.last() {
        state(|s| s.net_told = last.seq + 1);
    }
    if fresh || !more.is_empty() {
        out.push(Tell::Requests { reset: fresh, more });
    }
    if let Some(page) = page.as_deref_mut() {
        match pane {
            Pane::Elements if changed || fresh || state(|s| s.tree == 0 || s.detail.is_none() || s.owed) => {
                // Nodes that are gone are no longer in hand; a new page opens down to its body.
                state(|s| {
                    s.selected = s.selected.filter(|&n| n < page.dom.nodes.len() && (n == Dom::ROOT || above(&page.dom, n).is_some()));
                    if s.expanded.is_empty() {
                        s.expanded.extend(page.dom.find_tag("html"));
                        s.expanded.extend(page.dom.find_tag("body"));
                    }
                });
                let rows = state(|s| tree(&page.dom, &|n| s.expanded.contains(&n), 5000));
                let sum = hash_of(&rows) | 1;
                if state(|s| std::mem::replace(&mut s.tree, sum)) != sum {
                    out.push(Tell::Tree(rows));
                }
                // A page that changes all the time has its element looked into a few times a second, not at every change.
                if state(|s| s.detail.is_some() && s.looked.is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(200))) {
                    state(|s| s.owed = true);
                } else {
                    let detail = state(|s| s.selected).map(|n| {
                        page.sync(net, fonts);
                        Box::new(inspect(page, net, n))
                    });
                    state(|s| (s.looked, s.owed) = (Some(std::time::Instant::now()), false));
                    if state(|s| s.detail.as_ref() != Some(&detail)) {
                        state(|s| s.detail = Some(detail.clone()));
                        out.push(Tell::Node(detail));
                    }
                }
            }
            Pane::Sources if fresh => out.push(Tell::Sources(sources(page).into_iter().map(|s| s.0).collect())),
            Pane::Storage if changed || fresh || state(|s| s.kept == 0) => {
                let kept = storage(&page.url);
                let sum = hash_of(&kept) | 1;
                if state(|s| std::mem::replace(&mut s.kept, sum)) != sum {
                    out.push(Tell::Storage(kept));
                }
            }
            _ => {}
        }
    }
    if state(|s| std::mem::take(&mut s.sync)) {
        out.push(Tell::Synced);
    }
}

/// Mark the element in hand on the page as painted: its margin, border, padding and content.
pub fn overlay(canvas: &mut Canvas, page: &Page, scroll: f32) {
    if !OPEN.with(|o| o.get()) {
        return;
    }
    let Some(n) = state(|s| s.selected.filter(|_| s.pane == Pane::Elements)) else { return };
    let Some(root) = page.root.as_ref().filter(|_| n < page.dom.nodes.len()) else { return };
    let Some([border, padding]) = crate::layout::rect_of(root, &page.dom, n) else { return };
    let b = crate::layout::box_of(root, n);
    let grow = |r: (f32, f32, f32, f32), by: [f32; 4]| (r.0 - by[3].max(0.0), r.1 - by[0].max(0.0), r.2 + by[1].max(0.0), r.3 + by[2].max(0.0));
    let shrink = |r: (f32, f32, f32, f32), by: [f32; 4]| (r.0 + by[3], r.1 + by[0], (r.2 - by[1]).max(r.0 + by[3]), (r.3 - by[2]).max(r.1 + by[0]));
    let margin = b.map_or(border, |b| grow(border, margins(b)));
    let content = b.map_or(padding, |b| shrink(padding, b.p));
    // The part of `outer` that is not in `inner`.
    let mut ring = |outer: (f32, f32, f32, f32), inner: (f32, f32, f32, f32), c: Color| {
        for (x0, y0, x1, y1) in [(outer.0, outer.1, outer.2, inner.1), (outer.0, inner.3, outer.2, outer.3), (outer.0, inner.1, inner.0, inner.3), (inner.2, inner.1, outer.2, inner.3)] {
            canvas.fill_rect(x0, y0 - scroll, x1, y1 - scroll, c);
        }
    };
    ring(margin, border, Color { r: 246, g: 178, b: 107, a: 130 });
    ring(border, padding, Color { r: 255, g: 217, b: 102, a: 150 });
    ring(padding, content, Color { r: 147, g: 196, b: 125, a: 140 });
    canvas.fill_rect(content.0, content.1 - scroll, content.2, content.3 - scroll, Color { r: 111, g: 168, b: 220, a: 130 });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page that stays alive, as in a window.
    fn live(html: &str) -> (Page, Net, Fonts) {
        let (mut net, mut fonts) = (Net::default(), Fonts::new());
        let url = Url::parse("http://site.example/dir/page").unwrap();
        new_page(&url);
        let page = Page::build(&url, html, &mut net, &mut fonts, 800.0, 600.0, true);
        (page, net, fonts)
    }

    fn id(page: &Page, id: &str) -> NodeId {
        query(&page.dom, &format!("#{id}")).unwrap()
    }

    /// A little web server: answers each path with its text.
    fn serve(files: &'static [(&'static str, &'static str, &'static str)]) -> Url {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                std::thread::spawn(move || {
                    let mut buf = [0u8; 4096];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let head = String::from_utf8_lossy(&buf[..n]).to_string();
                    let path = head.split(' ').nth(1).unwrap_or("/").to_string();
                    let (status, kind, body) = files.iter().find(|f| f.0 == path).map_or(("404 Not Found", "text/plain", "none"), |f| ("200 OK", f.1, f.2));
                    let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nX-Served: yes\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                });
            }
        });
        Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap()
    }

    #[test]
    fn requests_are_written_down_for_those_who_look() {
        watch_all();
        let base = serve(&[
            ("/", "text/html", "<!DOCTYPE html><link rel=stylesheet href=/s.css><script src=/a.js></script><script src=/none.js></script><p id=p>x</p>"),
            ("/s.css", "text/css", "p{color:red}"),
            ("/a.js", "text/javascript", "fetch('/d.json').then(r => r.json()).then(d => console.log('got ' + d.x))"),
            ("/d.json", "application/json", "{\"x\":7}"),
        ]);
        new_page(&base);
        let (mut net, mut fonts) = (Net::default(), Fonts::new());
        let mut page = Page::load_live(&base, &mut net, &mut fonts, 800.0, 600.0);
        for _ in 0..400 {
            page.pump(&mut net, &mut fonts, 0.0, 800.0, 600.0);
            if messages().iter().any(|m| m.text == "got 7") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(messages().iter().any(|m| m.text == "got 7" && m.source == "a.js:1"), "{:?}", messages());
        assert!(messages().iter().any(|m| m.level == Level::Error && m.text.contains("none.js")), "a script that is not there is an error: {:?}", messages());
        let all = requests(0, net.page.as_ref(), Some(base.as_str()));
        let of = |name: &str| all.iter().find(|r| r.name() == name).unwrap_or_else(|| panic!("{name} is not among {:?}", all.iter().map(|r| r.name()).collect::<Vec<_>>()));
        let doc = of(&format!("127.0.0.1:{}", base.port().unwrap()));
        assert_eq!((doc.page.as_deref(), doc.method.as_str(), doc.status, doc.kind()), (None, "GET", 200, "document"));
        let css = of("s.css");
        assert_eq!((css.page.as_deref(), css.status, css.kind(), css.size, css.status_text().as_str()), (Some(base.as_str()), 200, "stylesheet", 12, "200"));
        assert!(css.got.contains(&("x-served".to_string(), "yes".to_string())) && css.got.iter().any(|h| h.0 == "content-type"), "{:?}", css.got);
        assert!(css.sent.iter().any(|h| h.0.eq_ignore_ascii_case("accept")) && css.sent.iter().any(|h| h.0.eq_ignore_ascii_case("referer") && h.1 == base.as_str()), "{:?}", css.sent);
        assert_eq!((of("a.js").kind(), of("d.json").kind(), of("none.js").status), ("script", "json", 404));
        assert_eq!(all.len(), 5, "{:?}", all.iter().map(|r| r.name()).collect::<Vec<_>>());
        // They are this page's: another has none of them, and one that comes after starts anew.
        assert!(requests(0, Some(&Url::parse("http://other.example/").unwrap()), None).is_empty());
        assert!(requests(all.last().unwrap().seq + 1, net.page.as_ref(), Some(base.as_str())).is_empty());
        let line = format!("GET\t200\tstylesheet\t12 B\t");
        assert!(dump_network().lines().any(|l| l.starts_with(&line) && l.ends_with("/s.css")), "{}", dump_network());
        // The window is told of them, once.
        let mut out = Vec::new();
        answer(Ask::Open(Pane::Network), Some(&mut page), &mut net, &mut fonts, &mut out);
        news(Some(&mut page), &mut net, &mut fonts, false, &mut out);
        assert!(out.iter().any(|t| matches!(t, Tell::Requests { reset: true, more } if more.len() == 5)));
        out.clear();
        news(Some(&mut page), &mut net, &mut fonts, false, &mut out);
        assert!(out.is_empty());
        // Looking at an element reads the linked sheet, and that is not written down as a request of the page.
        page.sync(&mut net, &mut fonts);
        let d = inspect(&page, &mut net, id(&page, "p"));
        assert_eq!(d.rules.iter().map(|r| (r.selector.as_str(), r.from.as_str())).collect::<Vec<_>>(), [("p", "s.css")]);
        assert_eq!(requests(0, net.page.as_ref(), Some(base.as_str())).len(), 5);
        // The sources are the scripts and sheets, and each can be read.
        assert_eq!(sources(&page).into_iter().map(|s| s.0).collect::<Vec<_>>(), ["s.css", "a.js", "none.js"]);
        assert_eq!(source_text(&page, &mut net, 0), "p{color:red}");
        assert!(source_text(&page, &mut net, 1).starts_with("fetch('/d.json')"));
    }

    #[test]
    fn what_a_page_keeps_is_listed() {
        let url = Url::parse("http://kept.example/shop/").unwrap();
        crate::cookies::set(&url, "basket=3; Path=/shop; HttpOnly", false);
        crate::cookies::set(&url, "theme=dark; Max-Age=86400; SameSite=Strict", false);
        let kept = storage(&url);
        let cookie = |n: &str| kept.iter().find(|k| k.place == "Cookie" && k.name == n).map(|k| (k.value.as_str(), k.more.as_str()));
        assert_eq!(cookie("basket"), Some(("3", "kept.example/shop; session; HttpOnly; SameSite=Lax")));
        assert_eq!(cookie("theme"), Some(("dark", "kept.example/shop; 1 days; SameSite=Strict")));
        assert!(storage(&Url::parse("http://elsewhere.example/").unwrap()).iter().all(|k| k.place != "Cookie"));
    }

    #[test]
    fn the_console_keeps_what_the_page_says() {
        let (_page, ..) = live("<!DOCTYPE html><script>console.log('one', 2, {a: [1, 'x']}); console.warn('careful'); console.error('bad'); console.info('fyi')</script><script>null.f()</script><script>Promise.reject(new Error('lost'))</script>");
        let all = messages();
        let shown: Vec<(Level, &str)> = all.iter().map(|m| (m.level, m.text.lines().next().unwrap_or(""))).collect();
        assert_eq!(&shown[..4], &[(Level::Log, "one 2 {a: [1, \"x\"]}"), (Level::Warn, "careful"), (Level::Error, "bad"), (Level::Info, "fyi")]);
        assert_eq!(all[4].level, Level::Error);
        assert!(all[4].text.starts_with("Uncaught TypeError"), "{}", all[4].text);
        assert_eq!(all[4].source, "inline script:1", "an error says where it was thrown");
        assert!(all[5].text.starts_with("Uncaught (in promise) Error: lost"), "{}", all[5].text);
        // Another page begins with an empty console.
        new_page(&Url::parse("about:blank").unwrap());
        assert!(messages().is_empty());
    }

    #[test]
    fn messages_say_where_they_are_from_once_somebody_looks() {
        watch_all();
        let (_page, ..) = live("<!DOCTYPE html><script>\nfunction f() { console.log('here') }\nf()</script>");
        let all = messages();
        assert_eq!((all[0].text.as_str(), all[0].source.as_str()), ("here", "inline script:2"));
        assert_eq!(place_of("Error: x\n    at f (https://a.example/js/app.js?v=2:10:3)\n    at dom.js:5:1"), "app.js:10");
        assert_eq!(place_of("\n    at dom.js:2758:60\n    at inline script:3:9"), "inline script:3");
    }

    #[test]
    fn the_console_works_things_out_in_the_page() {
        let (mut page, mut net, mut fonts) = live("<!DOCTYPE html><p id=p>old</p><script>var n = 20</script>");
        assert_eq!(page.evaluate(&mut net, &mut fonts, "n + 1"), Ok("21".to_string()));
        assert_eq!(page.evaluate(&mut net, &mut fonts, "'a' + 'b'"), Ok("\"ab\"".to_string()));
        assert_eq!(page.evaluate(&mut net, &mut fonts, "({a: 1, b: [2, 3]})"), Ok("{a: 1, b: [2, 3]}".to_string()));
        assert_eq!(page.evaluate(&mut net, &mut fonts, "document.querySelector('#p')"), Ok("<p>".to_string()));
        assert!(page.evaluate(&mut net, &mut fonts, "nothing.here").unwrap_err().contains("ReferenceError"));
        assert!(page.evaluate(&mut net, &mut fonts, "let let").is_err());
        // What it changes shows in the page.
        page.evaluate(&mut net, &mut fonts, "document.getElementById('p').textContent = 'new'").unwrap();
        assert_eq!(page.dom.text_content(id(&page, "p")), "new");
        // The window's way in: what was asked and what it came to are console messages.
        let mut out = Vec::new();
        answer(Ask::Eval("n * 2".into()), Some(&mut page), &mut net, &mut fonts, &mut out);
        let all = messages();
        let last: Vec<(Level, &str)> = all[all.len() - 2..].iter().map(|m| (m.level, m.text.as_str())).collect();
        assert_eq!(last, [(Level::Asked, "n * 2"), (Level::Answer, "40")]);
    }

    #[test]
    fn a_page_without_scripts_can_be_asked_too() {
        let (mut page, mut net, mut fonts) = live("<!DOCTYPE html><title>T</title><p id=p>text</p>");
        assert!(page.js.is_none());
        assert_eq!(page.evaluate(&mut net, &mut fonts, "document.title + document.getElementById('p').textContent"), Ok("\"Ttext\"".to_string()));
        assert_eq!(page.evaluate(&mut net, &mut fonts, "var kept = 5; kept"), Ok("5".to_string()));
        assert_eq!(page.evaluate(&mut net, &mut fonts, "kept + 1"), Ok("6".to_string()));
    }

    #[test]
    fn the_document_shows_as_a_tree() {
        let (page, ..) = live("<!DOCTYPE html><html><head><title>T</title></head><body><!-- note --><div id=a class='x y'><p>one</p><p>two <b>bold</b></p></div><br><input disabled></body></html>");
        let all = dump_dom(&page.dom);
        assert_eq!(
            all,
            "<!DOCTYPE html>\n<html>\n  <head>\n    <title>T</title>\n  </head>\n  <body>\n    <!-- note -->\n    <div id=\"a\" class=\"x y\">\n      <p>one</p>\n      <p>\n        \"two\"\n        <b>bold</b>\n      </p>\n    </div>\n    <br>\n    <input disabled>\n  </body>\n</html>\n"
        );
        // Closed elements show on one row, and say that there is more inside.
        let (html, body) = (page.dom.find_tag("html").unwrap(), page.dom.find_tag("body").unwrap());
        let rows = tree(&page.dom, &|n| n == html || n == body, 100);
        let lines: Vec<String> = rows.iter().map(|r| format!("{}{}{}", r.depth, match r.open { Some(true) => "v", Some(false) => ">", None => " " }, r.text())).collect();
        assert_eq!(lines, ["0 <!DOCTYPE html>", "0v<html>", "1><head>…</head>", "1v<body>", "2 <!-- note -->", "2><div id=\"a\" class=\"x y\">…</div>", "2 <br>", "2 <input disabled>", "1 </body>", "0 </html>"]);
        assert!(rows[8].closing && rows[8].node == body);
        assert_eq!(rows[5].parts[1], (Tint::Tag, "div".to_string()));
        // No more rows are made than asked for.
        assert_eq!(tree(&page.dom, &|_| true, 4).len(), 5);
    }

    #[test]
    fn an_element_tells_its_box_and_its_styles() {
        let (page, mut net, _) = live(
            "<!DOCTYPE html><style>body{margin:0} div{color:red;padding:5px} #a{color:blue;margin:10px 20px;border:2px solid black;width:100px;height:40px} .x{color:green !important}\
             @media (min-width:5000px){#a{color:pink}} @media (min-width:10px){#a{display:block}} p::before{content:'x'} span{color:red}</style><div id=a class=x style='height:50px; top: 0'>text</div>",
        );
        let d = inspect(&page, &mut net, id(&page, "a"));
        assert_eq!(d.path, "html > body > div#a.x");
        assert_eq!(d.rect, Some((20.0, 10.0, 134.0, 74.0)));
        assert_eq!((d.content, d.margin, d.border, d.padding), ((100.0, 50.0), [10.0, 20.0, 10.0, 20.0], [2.0; 4], [5.0; 4]));
        let rules: Vec<(&str, &str)> = d.rules.iter().map(|r| (r.selector.as_str(), r.from.as_str())).collect();
        assert_eq!(rules, [("element.style", ""), ("#a", "<style>"), ("#a", "<style>"), (".x", "<style>"), ("div", "<style>")]);
        assert_eq!(d.rules[0].decls, [("height".to_string(), "50px".to_string(), false), ("top".to_string(), "0".to_string(), false)]);
        // The later of the two `#a` rules comes first; the important colour wins over the heavier selector.
        assert_eq!(d.rules[1].decls, [("display".to_string(), "block".to_string(), false)]);
        let colour = |i: usize| d.rules[i].decls.iter().find(|d| d.0 == "color").map(|d| (d.1.as_str(), d.2));
        assert_eq!((colour(2), colour(3), colour(4)), (Some(("blue", true)), Some(("green !important", false)), Some(("red", true))));
        assert_eq!(d.rules[2].decls[4], ("height".to_string(), "40px".to_string(), true));
        let computed = |p: &str| d.computed.iter().find(|c| c.0 == p).map(|c| c.1.as_str());
        assert_eq!((computed("color"), computed("display"), computed("height"), computed("margin-left")), (Some("rgb(0, 128, 0)"), Some("block"), Some("50px"), Some("20px")));
        let said = describe(&d);
        assert!(said.contains("box: 114 x 64 at (20, 10)") && said.contains("  color: blue;  /* overridden */") && said.contains("  display: block\n"), "{said}");
        assert_eq!(query(&page.dom, "div.x"), Some(id(&page, "a")));
        assert_eq!(query(&page.dom, "table"), None);
    }

    #[test]
    fn the_window_is_told_what_it_asks_for() {
        let (mut page, mut net, mut fonts) = live("<!DOCTYPE html><body style='margin:0'><div id=a style='height:30px'><p id=p style='margin:0;height:20px'>one</p></div><script>console.log('hello')</script>");
        let mut out = Vec::new();
        fn ask_of(a: Ask, page: &mut Page, net: &mut Net, fonts: &mut Fonts, out: &mut Vec<Tell>) {
            out.clear();
            let again = answer(a, Some(page), net, fonts, out);
            news(Some(page), net, fonts, again, out);
        }
        macro_rules! ask {
            ($a:expr, $page:expr, $out:expr) => {
                ask_of($a, $page, &mut net, &mut fonts, $out)
            };
        }
        // Closed, nothing is said.
        ask!(Ask::Sync, &mut page, &mut out);
        assert!(matches!(out[..], [Tell::Synced]));
        // Opened on the elements: the console so far, the requests, the tree, and no element in hand.
        ask!(Ask::Open(Pane::Elements), &mut page, &mut out);
        let Some(Tell::Console { reset: true, more }) = out.first() else { panic!("the console comes first") };
        assert_eq!(more.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), ["hello"]);
        let rows = out.iter().find_map(|t| if let Tell::Tree(r) = t { Some(r.clone()) } else { None }).unwrap();
        let (a, p) = (id(&page, "a"), id(&page, "p"));
        assert!(rows.iter().any(|r| r.node == a && r.open == Some(false)) && !rows.iter().any(|r| r.node == p));
        assert!(out.iter().any(|t| matches!(t, Tell::Node(None))));
        // Nothing new, nothing said.
        ask!(Ask::Sync, &mut page, &mut out);
        assert!(matches!(out[..], [Tell::Synced]));
        // Opening an element shows what is inside it.
        ask!(Ask::Toggle(a), &mut page, &mut out);
        let [Tell::Tree(rows)] = &out[..] else { panic!("only the tree changed") };
        assert!(rows.iter().any(|r| r.node == p));
        // Pointing into the page picks what is there, and it is marked when the page is painted.
        ask!(Ask::Toggle(a), &mut page, &mut out);
        ask!(Ask::Pick { x: 10.0, y: 10.0, done: true }, &mut page, &mut out);
        assert!(matches!(out[0], Tell::Picked));
        assert!(out.iter().any(|t| matches!(t, Tell::Tree(rows) if rows.iter().any(|r| r.node == p))), "what is picked shows in the tree");
        let d = out.iter().find_map(|t| if let Tell::Node(Some(d)) = t { Some(d.clone()) } else { None }).unwrap();
        assert_eq!((d.node, d.rect), (p, Some((0.0, 0.0, 800.0, 20.0))));
        let mut canvas = Canvas::new(800, 600);
        page.paint(&mut canvas, &mut fonts, 0.0, 0.0);
        let plain = canvas.px[5 * 800 + 400];
        overlay(&mut canvas, &page, 0.0);
        assert_ne!(canvas.px[5 * 800 + 400], plain, "the element in hand is tinted");
        assert_eq!(canvas.px[25 * 800 + 400], 0xFFFF_FFFF, "and nothing else is");
        // What the console is asked goes into the console, and what it changed into the tree.
        ask!(Ask::Select(a), &mut page, &mut out);
        ask!(Ask::Eval("document.getElementById('p').textContent = 'two'; 7".into()), &mut page, &mut out);
        let Some(Tell::Console { reset: false, more }) = out.first() else { panic!("the console comes first") };
        assert_eq!(more.iter().map(|m| (m.level, m.text.as_str())).collect::<Vec<_>>(), [(Level::Asked, "document.getElementById('p').textContent = 'two'; 7"), (Level::Answer, "7")]);
        assert!(out.iter().any(|t| matches!(t, Tell::Tree(rows) if rows.iter().any(|r| r.text() == "<p id=\"p\" style=\"margin:0;height:20px\">two</p>"))));
        ask!(Ask::ClearConsole, &mut page, &mut out);
        assert!(matches!(&out[..], [Tell::Console { reset: true, more }] if more.is_empty()));
        // Closed again, the page is no longer marked.
        ask!(Ask::Close, &mut page, &mut out);
        let mut canvas = Canvas::new(800, 600);
        page.paint(&mut canvas, &mut fonts, 0.0, 0.0);
        let plain = canvas.px[5 * 800 + 400];
        overlay(&mut canvas, &page, 0.0);
        assert_eq!(canvas.px[5 * 800 + 400], plain);
    }
}
