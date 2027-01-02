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
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use url::Url;

mod overlay;
mod rules;
mod styles;
pub use overlay::overlay;
pub use styles::{Change, Decl, Key, Owner, Rule};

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
    Timings,
}

impl Pane {
    pub const ALL: [Pane; 6] = [Pane::Console, Pane::Elements, Pane::Network, Pane::Sources, Pane::Storage, Pane::Timings];
    pub fn name(self) -> &'static str {
        match self {
            Pane::Console => "Console",
            Pane::Elements => "Elements",
            Pane::Network => "Network",
            Pane::Sources => "Sources",
            Pane::Storage => "Storage",
            Pane::Timings => "Timings",
        }
    }
    pub fn named(name: &str) -> Pane {
        Pane::ALL.into_iter().find(|p| p.name().eq_ignore_ascii_case(name.trim())).unwrap_or(Pane::Console)
    }
}

// ------------------------------------------------------------------ what the window asks and is told

/// A place in the tree where the tools write something.
#[derive(Clone, PartialEq, Debug)]
pub enum Target {
    /// An attribute of an element, by its name.
    Attr(NodeId, String),
    /// Attributes to be added to an element.
    NewAttr(NodeId),
    /// The text of a text node, or of an element that holds nothing but text.
    Text(NodeId),
    /// A node as markup, with all that is in it.
    Html(NodeId),
}

/// The states an element can be taken to be in, whatever the pointer and the keys do.
pub const HOVER: u8 = 1;
pub const ACTIVE: u8 = 2;
pub const FOCUS: u8 = 4;

/// What the window asks of a page thread.
pub enum Ask {
    /// The tools are showing, on this pane: say what there is, and go on saying what changes.
    Open(Pane),
    Close,
    /// Work out an expression in the page; the console tells what it came to.
    Eval(String),
    ClearConsole,
    /// What is inside a value the console was shown.
    Props(u32),
    /// Call a getter of such a value, by its name.
    Getter(u32, String),
    /// What could come next where the typing stands.
    Complete(String),
    /// Open an element of the tree, or close it.
    Toggle(NodeId),
    /// Open or close it and everything inside it.
    ToggleAll(NodeId),
    Select(NodeId),
    /// Select the first element a selector matches.
    Find(String),
    /// The nodes a selector matches, and those that hold this text.
    Search(String),
    /// What is at this point of the document is the one to look at; with `done`, picking ends there.
    Pick { x: f32, y: f32, done: bool },
    /// The text there is at a place of the tree, to be changed.
    Begin(Target),
    /// Write what was typed there.
    Commit(Target, String),
    /// Take a node out of the document.
    Remove(NodeId),
    /// Change the styles of an element as they were last told.
    Style(NodeId, Change),
    /// Take an element to be in a state (`HOVER`, `ACTIVE`, `FOCUS`), or no longer.
    Force(NodeId, u8),
    /// Bring an element into view in the page.
    Show(NodeId),
    /// Mark the lines of a flex or grid container on the page even when it is not in hand, or no longer.
    Outline(NodeId),
    /// The text of one of the sources.
    Source(usize),
    /// The lines of all the sources that hold this.
    Seek(String),
    /// Have the page keep something: where, for a cookie of which domain and path, and what it was called before.
    Keep { place: &'static str, at: String, old: Option<String>, name: String, value: String },
    /// Take away something it keeps; without a name, all that is kept there.
    Unkeep { place: &'static str, at: String, name: Option<String> },
    /// Answer `Tell::Synced` once everything asked before has been answered.
    Sync,
}

/// What a page thread tells the window.
pub enum Tell {
    /// More console messages; `reset` if they replace those there were.
    Console { reset: bool, more: Vec<Message> },
    /// What is inside a value the console holds.
    Props(u32, Vec<Part>),
    /// What a getter of such a value came to.
    Got(u32, Part),
    /// What could come next after the text asked about: how much of its end they begin with, and the names.
    Completions(String, usize, Vec<String>),
    Tree(Vec<Row>),
    /// The element in hand, and what is known of it.
    Node(Option<Box<Detail>>),
    /// The text at a place of the tree, for changing.
    Begin(Target, String),
    /// What was searched for in the tree, and where it is.
    Found(String, Vec<NodeId>),
    Requests { reset: bool, more: Vec<Arc<Request>> },
    Sources(Vec<String>),
    Source(usize, String),
    /// What was looked for in the sources, and the lines it is on: the source, the line from one, and its text.
    Sought(String, Vec<(usize, u32, String)>),
    Timings(Box<Timings>),
    Storage(Vec<Kept>),
    /// Picking an element out of the page has ended.
    Picked,
    /// The page went to another address.
    Navigated(String),
    /// Text for the clipboard (`copy()` in the console).
    Copy(String),
    /// The element in hand is to be shown in the tree (`inspect()` in the console).
    Reveal,
    Synced,
}

// ------------------------------------------------------------------ console

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Level {
    #[default]
    Log,
    Info,
    Warn,
    Error,
    Debug,
    /// What was typed into the console, and what it came to.
    Asked,
    Answer,
}

/// What kind of thing a piece of a message is, for its colour and for whether it opens.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Kind {
    /// Words as they were said.
    #[default]
    Text,
    String,
    Number,
    /// true, false, null, undefined, a symbol.
    Word,
    Object,
    Array,
    Function,
    Node,
    Error,
    /// A getter not yet called.
    Getter,
    Note,
}

impl Kind {
    fn named(k: &str) -> Kind {
        match k {
            "string" => Kind::String,
            "number" | "bigint" => Kind::Number,
            "boolean" | "null" | "undefined" | "symbol" => Kind::Word,
            "object" => Kind::Object,
            "array" => Kind::Array,
            "function" => Kind::Function,
            "node" => Kind::Node,
            "error" => Kind::Error,
            "getter" => Kind::Getter,
            "note" => Kind::Note,
            _ => Kind::Text,
        }
    }
}

/// A piece of a console message: a value as the page had it, in words, and how to look into it.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Part {
    pub text: String,
    pub kind: Kind,
    /// What the page holds it under, if it can be opened; else 0.
    pub handle: u32,
    /// The node it is, if it is one.
    pub node: Option<NodeId>,
    /// As a property of something opened: its name.
    pub name: String,
    /// A property that does not count among those of its object.
    pub dim: bool,
}

impl Part {
    fn of(v: &serde_json::Value) -> Part {
        Part {
            text: v["s"].as_str().unwrap_or("").to_string(),
            kind: Kind::named(v["k"].as_str().unwrap_or("")),
            handle: v["h"].as_u64().unwrap_or(0) as u32,
            node: v["n"].as_i64().filter(|n| *n >= 0).map(|n| n as NodeId),
            name: v["n2"].as_str().unwrap_or("").to_string(),
            dim: v["e"].as_i64() == Some(1),
        }
    }
    fn list(json: &str) -> Vec<Part> {
        serde_json::from_str::<serde_json::Value>(json).ok().and_then(|v| v.as_array().map(|a| a.iter().map(Part::of).collect())).unwrap_or_default()
    }
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Message {
    pub level: Level,
    pub text: String,
    /// The script and line it is from, where that is known.
    pub source: String,
    /// What was said piece by piece, where the page handed that over; else the text is all there is.
    pub parts: Vec<Part>,
    /// How many groups (`console.group`) it is inside of.
    pub depth: u8,
}

impl Message {
    pub fn new(level: Level, text: impl Into<String>) -> Message {
        Message { level, text: text.into(), ..Message::default() }
    }
}

/// The tools' end in the page (see `dev.js`), handed to it once somebody is looking.
pub fn script() -> &'static str {
    if watching() { include_str!("devtools/dev.js") } else { "" }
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
    /// Containers whose lines are marked on the page whatever is in hand.
    outlined: Vec<NodeId>,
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
    /// The page's sheets as read, and what the tools changed in them.
    known: styles::Known,
    /// The page went to this address, and the window has not heard of it.
    went: Option<String>,
    sync: bool,
}

/// What comes of something the page's scripts said to the tools, to be seen to when the page is next in hand.
enum Later {
    Tell(Tell),
    /// `inspect(node)` in the console.
    Inspect(NodeId),
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State {
        messages: VecDeque::new(), logged: 0, told: 0, open: false, pane: Pane::Console, fresh: false, expanded: HashSet::default(), selected: None, outlined: Vec::new(),
        tree: 0, detail: None, looked: None, owed: false, kept: 0, net_from: 0, net_told: 0, asked: None, known: styles::Known::default(), went: None, sync: false,
    });
    /// The tools of this thread's page are showing.
    static OPEN: Cell<bool> = const { Cell::new(false) };
    /// Requests the tools make themselves are not written down.
    static QUIET: Cell<bool> = const { Cell::new(false) };
    static LATER: RefCell<Vec<Later>> = const { RefCell::new(Vec::new()) };
    /// The elements taken to be in a state, each with the states; and whether there are any.
    static FORCED: RefCell<Vec<(NodeId, u8)>> = const { RefCell::new(Vec::new()) };
    static ANY_FORCED: Cell<bool> = const { Cell::new(false) };
    /// When the page was asked for, and what its thread was busy with since.
    static SPANS: RefCell<(std::time::Instant, VecDeque<Span>)> = RefCell::new((std::time::Instant::now(), VecDeque::new()));
}

/// Whether the tools take an element to be in a state (`HOVER`, `ACTIVE`, `FOCUS`): asked by the style engine.
pub fn forced(n: NodeId, state: u8) -> bool {
    ANY_FORCED.with(|a| a.get()) && FORCED.with(|f| f.borrow().iter().any(|f| f.0 == n && f.1 & state != 0))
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
    said(level, text, None, place)
}

/// A console message, with what was said piece by piece if the page handed that over (see `dev.js`).
/// The page's end of the tools speaks to them this way too, at levels of their own.
pub fn said(level: &str, text: String, more: Option<String>, place: impl FnOnce() -> String) {
    // Nobody hears it while the tools are away.
    let later = |l: Later| {
        if OPEN.with(|o| o.get()) {
            LATER.with(|q| q.borrow_mut().push(l));
        }
    };
    let mut parts = Vec::new();
    let mut depth = 0;
    let (mut level, mut text) = (level, text);
    match level {
        "dev:copy" => return later(Later::Tell(Tell::Copy(text))),
        "dev:inspect" => return text.parse().ok().map(|n| later(Later::Inspect(n))).unwrap_or(()),
        "dev:clear" => {
            let _ = STATE.try_with(|s| {
                if let Ok(mut s) = s.try_borrow_mut() {
                    s.messages.clear();
                    s.told = s.logged;
                }
            });
            return later(Later::Tell(Tell::Console { reset: true, more: Vec::new() }));
        }
        // What something typed into the console came to, once it was there.
        "dev:answer" => {
            parts = answered(&text);
            text = parts.iter().map(|p| p.text.as_str()).collect();
            level = "answer";
        }
        _ => {}
    }
    let level = match level {
        "info" => Level::Info,
        "warn" => Level::Warn,
        "error" => Level::Error,
        "debug" => Level::Debug,
        "answer" => Level::Answer,
        _ => Level::Log,
    };
    if let Some(v) = more.and_then(|m| serde_json::from_str::<serde_json::Value>(&m).ok()) {
        depth = v["g"].as_u64().unwrap_or(0).min(40) as u8;
        parts = v["p"].as_array().map(|a| a.iter().map(Part::of).collect()).unwrap_or_default();
        // Without anything to open, the words are all there is to it.
        if parts.iter().all(|p| p.kind == Kind::Text) {
            parts.clear();
        }
        text = text.split_off((depth as usize * 2).min(text.len()));
    }
    let looking = watching();
    // What went wrong says where in its own text.
    let mut source = if level == Level::Error { place_of(&text) } else { String::new() };
    if source.is_empty() && looking && level != Level::Answer {
        source = place_of(&place());
    }
    let (most, long) = if looking { (1000, 20000) } else { (50, 600) };
    let message = Message { level, text: clip(text, long), source, parts, depth };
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

/// The pieces of what something typed came to, as the page's end of the tools wrote them down.
fn answered(payload: &str) -> Vec<Part> {
    let v: serde_json::Value = serde_json::from_str(payload.trim_start_matches('\u{1}')).unwrap_or_default();
    v["p"].as_array().map(|a| a.iter().map(Part::of).collect()).unwrap_or_default()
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
        s.outlined.clear();
        s.known = styles::Known::default();
        s.net_from = SEQ.load(Ordering::Relaxed);
        s.net_told = s.net_from;
        s.asked = Some(url.to_string());
        s.went = Some(address(url.as_str()));
    });
    FORCED.with(|f| f.borrow_mut().clear());
    ANY_FORCED.with(|a| a.set(false));
    LATER.with(|q| q.borrow_mut().clear());
    SPANS.with(|s| *s.borrow_mut() = (std::time::Instant::now(), VecDeque::new()));
}

/// The load that `new_page` told of came to nothing: the page at this address is still there.
pub fn stay(url: &Url) {
    state(|s| (s.asked, s.went) = (Some(url.to_string()), Some(address(url.as_str()))));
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
    /// When it was made, in milliseconds by a clock all requests share, and how long until the answer began.
    pub at: f64,
    pub wait: f64,
    pub sent: Vec<(String, String)>,
    pub got: Vec<(String, String)>,
    /// What was sent with it.
    pub body: Option<Arc<[u8]>>,
    pub error: Option<String>,
    /// It was answered from the cache, without asking the server.
    pub cached: bool,
    /// The server was asked, and said that what the cache has is still good.
    pub still_good: bool,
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

/// What came with the last requests, by their numbers, as long as it is not too much.
static BODIES: Mutex<VecDeque<(u64, Arc<[u8]>)>> = Mutex::new(VecDeque::new());
const MOST_BODY: usize = 8 << 20;
const MOST_BODIES: usize = 48 << 20;

/// What came with a request, if it is still held.
pub fn body_of(seq: u64) -> Option<Arc<[u8]>> {
    BODIES.lock().unwrap().iter().find(|b| b.0 == seq).map(|b| b.1.clone())
}

fn keep_body(seq: u64, bytes: &[u8]) {
    if bytes.len() > MOST_BODY {
        return;
    }
    let mut all = BODIES.lock().unwrap();
    all.push_back((seq, bytes.into()));
    let mut held: usize = all.iter().map(|b| b.1.len()).sum();
    while held > MOST_BODIES || all.len() > MOST_REQUESTS {
        held -= all.pop_front().map_or(0, |b| b.1.len());
    }
}

/// A request under way that is being written down.
pub struct Watch {
    page: Option<String>,
    url: String,
    method: String,
    began: std::time::Instant,
    wait: Option<f64>,
    sent: Vec<(String, String)>,
    /// Headers of the answer that are not handed on with it.
    more: Vec<(String, String)>,
    body: Option<Arc<[u8]>>,
    pub cached: bool,
    pub still_good: bool,
}

/// The clock all requests share.
fn clock(at: std::time::Instant) -> f64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    at.saturating_duration_since(*START.get_or_init(|| at)).as_secs_f64() * 1000.0
}

/// A request as a command for `curl`, quoted for a POSIX shell.
pub fn curl(r: &Request) -> String {
    let quoted = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
    let mut out = format!("curl {}", quoted(&r.url));
    // With a body `curl` posts of its own accord.
    if r.method != if r.body.is_some() { "POST" } else { "GET" } {
        out.push_str(&if r.method == "HEAD" { " --head".to_string() } else { format!(" -X {}", quoted(&r.method)) });
    }
    for (k, v) in r.sent.iter().filter(|h| !h.0.eq_ignore_ascii_case("accept-encoding") && !h.0.eq_ignore_ascii_case("content-length")) {
        out.push_str(&format!(" \\\n  -H {}", quoted(&format!("{k}: {v}"))));
    }
    if let Some(b) = &r.body {
        let text = match std::str::from_utf8(b) {
            Ok(t) if !t.contains('\0') => quoted(t),
            // Bytes that are no text are written out one by one.
            _ => format!("$'{}'", b.iter().map(|b| if b.is_ascii_alphanumeric() { (*b as char).to_string() } else { format!("\\x{b:02x}") }).collect::<String>()),
        };
        out.push_str(&format!(" \\\n  --data-raw {text}"));
    }
    out + " \\\n  --compressed"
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
    Some(Watch { page: page.map(|p| address(p.as_str())), url: address(url.as_str()), method: method.to_string(), began: std::time::Instant::now(), wait: None, sent: Vec::new(), more: Vec::new(), body: None, cached: false, still_good: false })
}

impl Watch {
    /// The answer has begun; a header of it that is not handed on.
    pub fn answered(&mut self, at: std::time::Instant) {
        self.wait = Some(at.saturating_duration_since(self.began).as_secs_f64() * 1000.0);
    }
    pub fn hears(&mut self, name: &str, value: &str) {
        self.more.push((name.to_string(), value.to_string()));
    }
    /// The headers it goes out with, and the body.
    pub fn sends(&mut self, req: &ureq::Request, body: Option<&[u8]>) {
        self.body = body.filter(|b| b.len() <= MOST_BODY).map(|b| b.into());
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
    took("Fetching", &w.url, w.began);
    let ms = w.began.elapsed().as_secs_f64() * 1000.0;
    let (status, content_type, size, mut got, error) = match out {
        Ok(r) => (r.status, r.content_type.clone(), r.bytes.len(), r.headers.clone(), None),
        Err(e) => (0, String::new(), 0, Vec::new(), Some(e.clone())),
    };
    got.retain(|h| h.0 != crate::net::CUT);
    got.extend(w.more);
    let mut all = REQUESTS.lock().unwrap();
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    if let Ok(r) = out {
        keep_body(seq, &r.bytes);
    }
    let (at, wait) = (clock(w.began), w.wait.unwrap_or(if w.cached { 0.0 } else { ms }));
    all.push_back(Arc::new(Request { seq, page: w.page, url: w.url, method: w.method, status, content_type, size, ms, at, wait, sent: w.sent, got, body: w.body, error, cached: w.cached, still_good: w.still_good }));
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

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Detail {
    pub node: NodeId,
    /// The way down to it from the root.
    pub path: String,
    /// The same as nodes: each element it is in, outermost first, and last itself.
    pub crumbs: Vec<(NodeId, String)>,
    /// The border box: left, top, right, bottom, in the document.
    pub rect: Option<(f32, f32, f32, f32)>,
    /// The width and height of the content box.
    pub content: (f32, f32),
    /// Top, right, bottom, left.
    pub margin: [f32; 4],
    pub border: [f32; 4],
    pub padding: [f32; 4],
    /// The rules that speak of it, of its pseudo-elements, and of the elements it takes after.
    pub rules: Vec<Rule>,
    pub computed: Vec<(String, String)>,
    /// For the properties of the computed style that a rule settled: the rule, and where it is written.
    pub won: Vec<(String, String)>,
    /// The states the tools take it to be in (`HOVER`, `ACTIVE`, `FOCUS`).
    pub forced: u8,
    /// "flex" or "grid", if it lays out what is in it that way, and whether its lines are marked whatever is in hand.
    pub container: &'static str,
    pub outlined: bool,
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

/// What is known of an element: where its box is, which rules speak of it, and what its style comes to.
/// The page must have been laid out.
pub fn inspect(page: &Page, net: &mut Net, n: NodeId) -> Detail {
    let mut known = state(|s| std::mem::take(&mut s.known));
    let out = inspect_with(page, net, n, &mut known);
    state(|s| s.known = known);
    out
}

fn inspect_with(page: &Page, net: &mut Net, n: NodeId, known: &mut styles::Known) -> Detail {
    let dom = &page.dom;
    let mut d = Detail { node: n, ..Detail::default() };
    d.crumbs = vec![(n, label(dom, n))];
    let mut cur = above(dom, n);
    while let Some(p) = cur.filter(|&p| p != Dom::ROOT) {
        d.crumbs.push((p, label(dom, p)));
        cur = above(dom, p);
    }
    d.crumbs.reverse();
    d.path = d.crumbs.iter().map(|c| c.1.as_str()).collect::<Vec<_>>().join(" > ");
    if dom.element(n).is_none() {
        return d;
    }
    d.forced = FORCED.with(|f| f.borrow().iter().find(|f| f.0 == n).map_or(0, |f| f.1));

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
    d.container = laid.map_or("", overlay::container);
    d.outlined = state(|s| s.outlined.contains(&n));
    d.rules = styles::rules_of(page, net, n, known);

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
    d.won = styles::winners(&d.rules, &d.computed);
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
    let mut group = "";
    for r in d.rules.iter().filter(|r| !r.decls.is_empty()) {
        if r.group != group {
            group = &r.group;
            out.push_str(&format!("\n-- {group} --\n"));
        }
        let place = r.place();
        out.push_str(&format!("\n{}{} {{{}\n", if r.media.is_empty() { String::new() } else { format!("{} ", r.media) }, r.selector, if place.is_empty() { String::new() } else { format!("  /* {place} */") }));
        for decl in r.decls.iter().filter(|decl| !decl.dim) {
            out.push_str(&format!("  {}: {}{};{}\n", decl.name, decl.value, if decl.important { " !important" } else { "" }, if decl.off { "  /* off */" } else if decl.over { "  /* overridden */" } else { "" }));
        }
        out.push_str("}\n");
    }
    out.push_str("\ncomputed:\n");
    for (k, v) in &d.computed {
        match d.won.iter().find(|w| w.0 == *k) {
            Some(w) => out.push_str(&format!("  {k}: {v}  /* {} */\n", w.1)),
            None => out.push_str(&format!("  {k}: {v}\n")),
        }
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
fn sources(page: &Page) -> Vec<(String, Result<Url, NodeId>, NodeId)> {
    let dom = &page.dom;
    let base = crate::loads::base(dom, &page.url);
    let mut out = Vec::new();
    let (mut scripts, mut styles) = (0, 0);
    let name = |u: &Url| u.path().rsplit('/').next().filter(|s| !s.is_empty()).unwrap_or(u.as_str()).to_string();
    for n in dom.descendants(Dom::ROOT) {
        let Some(e) = dom.element(n) else { continue };
        match e.tag.as_str() {
            "script" => match e.attr("src").map(|s| base.join(s.trim())) {
                Some(Ok(u)) => out.push((name(&u), Ok(u), n)),
                Some(Err(_)) => {}
                None if dom.text_content(n).trim().is_empty() => {}
                None => {
                    scripts += 1;
                    out.push((format!("(inline script {scripts})"), Err(n), n));
                }
            },
            "style" => {
                styles += 1;
                out.push((format!("(inline style {styles})"), Err(n), n));
            }
            "link" if e.attr("rel").is_some_and(|r| r.to_ascii_lowercase().split_ascii_whitespace().any(|t| t == "stylesheet")) => {
                if let Some(Ok(u)) = e.attr("href").map(|h| base.join(h.trim())) {
                    out.push((name(&u), Ok(u), n));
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

impl Kept {
    /// Of a cookie, the domain and path that tell it from others of its name.
    pub fn key(&self) -> &str {
        if self.place == "Cookie" { self.more.split("; ").next().unwrap_or("") } else { "" }
    }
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

// ------------------------------------------------------------------ what takes time

/// The kinds of work that are timed. One may be done in the middle of another: a script that asks where something is has the page laid out.
pub const WORK: [&str; 6] = ["Fetching", "Parsing", "Scripts", "Styles", "Layout", "Painting"];

/// A piece of work of a page's thread: when it began, in milliseconds since the page was asked for, and how long it took.
#[derive(Clone, PartialEq, Debug)]
pub struct Span {
    pub kind: &'static str,
    /// What it was about: the script that ran.
    pub what: String,
    pub at: f64,
    pub ms: f64,
}

/// What the timings pane shows.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Timings {
    pub spans: Vec<Span>,
    /// What the page is made of, in figures.
    pub facts: Vec<(String, String)>,
}

/// Write down that work begun at `since` is done, if anybody is looking.
pub fn took(kind: &'static str, what: &str, since: std::time::Instant) {
    let ms = since.elapsed().as_secs_f64() * 1000.0;
    // What takes next to no time is not worth a line of its own.
    if !watching() || ms < 0.05 {
        return;
    }
    let _ = SPANS.try_with(|s| {
        if let Ok(mut s) = s.try_borrow_mut() {
            let at = since.saturating_duration_since(s.0).as_secs_f64() * 1000.0;
            s.1.push_back(Span { kind, what: clip(what.to_string(), 200), at, ms });
            if s.1.len() > 5000 {
                s.1.pop_front();
            }
        }
    });
}

/// Work that is timed until this is let go of.
pub struct Timed(Option<(&'static str, String, std::time::Instant)>);

impl Timed {
    pub fn new(kind: &'static str, what: &str) -> Timed {
        Timed(watching().then(|| (kind, what.to_string(), std::time::Instant::now())))
    }
}

impl Drop for Timed {
    fn drop(&mut self) {
        if let Some((kind, what, since)) = self.0.take() {
            took(kind, &what, since);
        }
    }
}

fn timings(page: &Page) -> Timings {
    let spans: Vec<Span> = SPANS.with(|s| s.borrow().1.iter().cloned().collect());
    fn boxes(b: &crate::layout::LBox) -> usize {
        1 + b.children.iter().map(boxes).sum::<usize>()
    }
    let first = spans.iter().find(|x| x.kind == "Painting").map(|x| time_text(x.at + x.ms));
    let nodes = page.dom.descendants(Dom::ROOT);
    let mut facts = vec![("first picture", first.unwrap_or("-".into())), ("nodes", nodes.len().to_string()), ("elements", nodes.iter().filter(|&&n| page.dom.element(n).is_some()).count().to_string())];
    facts.push(("boxes", page.root.as_ref().map_or(0, boxes).to_string()));
    facts.push(("height", format!("{:.0} px", page.height)));
    facts.push(("sheets", page.sheets.len().to_string()));
    facts.push(("rules", page.sheets.iter().map(|s| s.rules.len()).sum::<usize>().to_string()));
    Timings { spans, facts: facts.into_iter().map(|(k, v)| (k.to_string(), v)).collect() }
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
            eval(page, net, fonts, &code);
            true
        }
        Ask::Props(h) => {
            if let Some(Ok(json)) = page.map(|p| call(p, net, fonts, "props", &[h.into()])) {
                out.push(Tell::Props(h, Part::list(&json)));
            }
            false
        }
        Ask::Getter(h, name) => {
            let got = page.and_then(|p| call(p, net, fonts, "getter", &[h.into(), name.into()]).ok()).and_then(|j| serde_json::from_str::<serde_json::Value>(&j).ok());
            if let Some(v) = got {
                out.push(Tell::Got(h, Part::of(&v)));
            }
            false
        }
        Ask::Complete(text) => {
            let got = page.and_then(|p| call(p, net, fonts, "complete", &[text.as_str().into()]).ok()).and_then(|j| serde_json::from_str::<serde_json::Value>(&j).ok());
            let (at, list) = got.map(|v| (v["at"].as_u64().unwrap_or(0) as usize, v["list"].as_array().map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_string)).collect()).unwrap_or_default())).unwrap_or_default();
            out.push(Tell::Completions(text, at, list));
            false
        }
        Ask::Search(q) => {
            let Some(page) = page else { return false };
            let found = search(&page.dom, &q);
            out.push(Tell::Found(q, found));
            false
        }
        Ask::Begin(target) => {
            let Some(page) = page else { return false };
            let text = match &target {
                Target::Attr(n, name) => call(page, net, fonts, "attrText", &[(*n).into(), name.as_str().into()]),
                Target::NewAttr(_) => Ok(String::new()),
                Target::Text(n) => call(page, net, fonts, "text", &[(*n).into()]),
                Target::Html(n) => call(page, net, fonts, "html", &[(*n).into()]),
            };
            match text {
                Ok(t) => out.push(Tell::Begin(target, t)),
                Err(e) => complain(e),
            }
            false
        }
        Ask::Commit(target, text) => {
            let Some(page) = page else { return false };
            let done = match &target {
                Target::Attr(n, name) => call(page, net, fonts, "setAttrs", &[(*n).into(), name.as_str().into(), text.into()]),
                Target::NewAttr(n) => call(page, net, fonts, "setAttrs", &[(*n).into(), serde_json::Value::Null, text.into()]),
                Target::Text(n) => call(page, net, fonts, "setText", &[(*n).into(), text.into()]),
                Target::Html(n) => call(page, net, fonts, "setHtml", &[(*n).into(), text.into()]),
            };
            changed(done)
        }
        Ask::Remove(n) => {
            let Some(page) = page else { return false };
            changed(call(page, net, fonts, "remove", &[n.into()]))
        }
        Ask::Style(n, change) => {
            let Some(page) = page else { return false };
            let Some(shown) = state(|s| s.detail.clone().flatten().filter(|d| d.node == n)) else { return false };
            let mut known = state(|s| std::mem::take(&mut s.known));
            let new = styles::change(page, net, &mut known, &shown.rules, &change);
            state(|s| s.known = known);
            // The page takes the new text in as it would from a script: through its style attribute, or the CSSOM.
            let done = new.and_then(|(owner, text)| match owner {
                Owner::Inline(n) => call(page, net, fonts, "style", &[n.into(), text.into()]),
                Owner::Sheet(n) => call(page, net, fonts, "sheet", &[n.into(), text.into()]),
                Owner::Own => call(page, net, fonts, "own", &[text.into()]).inspect(|now| state(|s| s.known.own = now.clone())),
            });
            changed(done)
        }
        Ask::Force(n, bit) => {
            let Some(page) = page.filter(|p| n < p.dom.nodes.len()) else { return false };
            FORCED.with(|f| {
                let mut f = f.borrow_mut();
                match f.iter().position(|e| e.0 == n) {
                    Some(i) => {
                        f[i].1 ^= bit;
                        if f[i].1 == 0 {
                            f.remove(i);
                        }
                    }
                    None => f.push((n, bit)),
                }
                ANY_FORCED.with(|a| a.set(!f.is_empty()));
            });
            page.restyle_states(&[n]);
            state(|s| (s.detail, s.looked) = (None, None));
            true
        }
        Ask::Show(n) => {
            let Some(page) = page.filter(|p| n < p.dom.nodes.len()) else { return false };
            page.sync(net, fonts);
            // What has no box of its own is where the element it is in is.
            let mut at = Some(n);
            while let Some(k) = at {
                if let Some([r, _]) = page.root.as_ref().and_then(|root| crate::layout::rect_of(root, &page.dom, k)) {
                    page.pending_scroll = Some((r.1 - 40.0).max(0.0));
                    break;
                }
                at = above(&page.dom, k);
            }
            false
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
        Ask::Seek(q) => {
            let Some(page) = page else { return false };
            let low = q.to_lowercase();
            let mut found = Vec::new();
            for at in 0..sources(page).len() {
                for (n, l) in source_text(page, net, at).lines().enumerate() {
                    // Of a long line, what stands around it.
                    let Some(i) = Some(l.to_lowercase()).and_then(|l| l.find(&low)).filter(|_| !low.is_empty()) else { continue };
                    let from = (0..=i.saturating_sub(40).min(l.len())).rev().find(|&k| l.is_char_boundary(k)).unwrap_or(0);
                    found.push((at, n as u32 + 1, clip(l[from..].trim().to_string(), 300)));
                    if found.len() >= 2000 {
                        break;
                    }
                }
            }
            found.truncate(2000);
            out.push(Tell::Sought(q, found));
            false
        }
        Ask::Keep { place, at, old, name, value } => {
            let Some(page) = page else { return false };
            let done = if place == "Cookie" {
                crate::cookies::write(&page.url, &at, old.as_deref(), Some((&name, &value)))
            } else {
                let session: serde_json::Value = (place == "Session storage").into();
                let gone = old.filter(|o| *o != name).map_or(Ok(String::new()), |o| call(page, net, fonts, "unkeep", &[session.clone(), o.into()]));
                gone.and_then(|_| call(page, net, fonts, "keep", &[session, name.into(), value.into()])).map(drop)
            };
            done.unwrap_or_else(complain);
            state(|s| s.kept = 0);
            false
        }
        Ask::Unkeep { place, at, name } => {
            let Some(page) = page else { return false };
            let done = match (place, name) {
                ("Cookie", Some(n)) => crate::cookies::write(&page.url, &at, Some(&n), None),
                ("Cookie", None) => storage(&page.url).iter().filter(|k| k.place == "Cookie").try_for_each(|k| crate::cookies::write(&page.url, k.key(), Some(&k.name), None)),
                (_, n) => call(page, net, fonts, "unkeep", &[(place == "Session storage").into(), n.into()]).map(drop),
            };
            done.unwrap_or_else(complain);
            state(|s| s.kept = 0);
            false
        }
        Ask::Outline(n) => {
            state(|s| match s.outlined.iter().position(|o| *o == n) {
                Some(i) => drop(s.outlined.remove(i)),
                None => s.outlined.push(n),
            });
            state(|s| s.detail = None);
            true
        }
        Ask::Sync => {
            state(|s| s.sync = true);
            false
        }
    }
}

/// Ask the tools' end in the page (`dev.js`) to do something, and take its answer.
fn call(page: &mut Page, net: &mut Net, fonts: &mut Fonts, name: &str, args: &[serde_json::Value]) -> Result<String, String> {
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    let out = page.ask_tools(net, fonts, &format!("(end) => end().{name}({})", args.join(",")))?;
    Ok(serde_json::from_str::<String>(&out).unwrap_or(out))
}

/// Something the tools were to do could not be done: the console says why.
fn complain(why: String) {
    state(|s| {
        s.messages.push_back(Message::new(Level::Error, clip(why, 2000)));
        s.logged += 1;
    });
}

/// The tools changed the document, or tried to: it is looked at afresh.
fn changed(done: Result<String, String>) -> bool {
    if let Err(e) = done {
        complain(e);
    }
    state(|s| (s.tree, s.detail, s.looked) = (0, None, None));
    true
}

/// Work out what was typed into the console, in the page: what was asked and what it came to are messages.
fn eval(page: Option<&mut Page>, net: &mut Net, fonts: &mut Fonts, code: &str) {
    let tell = |level, text: String, parts: Vec<Part>| {
        state(|s| {
            s.messages.push_back(Message { level, text: clip(text, 20000), parts, ..Message::default() });
            s.logged += 1;
        })
    };
    tell(Level::Asked, code.to_string(), Vec::new());
    let Some(page) = page else { return tell(Level::Error, "There is no page to ask".into(), Vec::new()) };
    // `$0` is the element in hand; the answer comes back in pieces that can be opened.
    let chosen = state(|s| s.selected).map_or(-1, |n| n as i64);
    let _ = call(page, net, fonts, "pre", &[chosen.into(), false.into()]);
    let mut got = page.evaluate(net, fonts, code);
    if code.contains("await") && got.as_ref().is_err_and(|e| e.contains("SyntaxError")) {
        // An `await` outside of any function: the whole is the inside of an async one, and its answer is waited for.
        for wrapped in [format!("(async () => (\n{code}\n))()"), format!("(async () => {{\n{code}\n}})()")] {
            let _ = call(page, net, fonts, "pre", &[chosen.into(), true.into()]);
            match page.evaluate(net, fonts, &wrapped) {
                Err(e) if e.contains("SyntaxError") => continue,
                r => {
                    got = r;
                    break;
                }
            }
        }
    }
    let _ = call(page, net, fonts, "post", &[]);
    match got {
        Ok(v) if v.starts_with('\u{1}') => {
            let parts = answered(&v);
            if !parts.is_empty() {
                tell(Level::Answer, parts.iter().map(|p| p.text.as_str()).collect(), parts);
            }
        }
        Ok(v) => tell(Level::Answer, v, Vec::new()),
        Err(e) => tell(Level::Error, e, Vec::new()),
    }
}

/// The nodes a selector matches and those that hold some text, in the order of the document. Text is found by the element it is in.
fn search(dom: &Dom, q: &str) -> Vec<NodeId> {
    let q = q.trim();
    if q.is_empty() {
        return Vec::new();
    }
    let low = q.to_lowercase();
    let sels = css::parse_selector_list(trim(&css::tokenize(q)));
    let mut out: Vec<NodeId> = Vec::new();
    for n in dom.descendants(Dom::ROOT) {
        let hit = match &dom.nodes[n].data {
            NodeData::Element(e) => {
                let named = sels.as_ref().is_some_and(|s| s.iter().any(|s| !s.compounds.is_empty() && crate::style::matches(dom, n, s, s.compounds.len() - 1)));
                (named || e.tag.contains(&low) || e.attrs.iter().any(|(k, v)| k.to_lowercase().contains(&low) || v.to_lowercase().contains(&low))).then_some(n)
            }
            NodeData::Text(t) if !t.trim().is_empty() && t.to_lowercase().contains(&low) => dom.up(n).filter(|&p| p != Dom::ROOT).or(Some(n)),
            NodeData::Comment(t) if t.to_lowercase().contains(&low) => Some(n),
            _ => None,
        };
        if let Some(n) = hit.filter(|n| !out.contains(n) || out.len() > 400) {
            out.push(n);
            if out.len() >= 2000 {
                break;
            }
        }
    }
    out.dedup();
    out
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
    if let Some(url) = state(|s| s.went.take()) {
        out.push(Tell::Navigated(url));
    }
    // What the page's scripts said to the tools themselves (`copy()`, `inspect()`, `console.clear()`).
    for later in LATER.with(|q| std::mem::take(&mut *q.borrow_mut())) {
        match (later, page.as_deref()) {
            (Later::Tell(t), _) => out.push(t),
            (Later::Inspect(n), Some(page)) if n < page.dom.nodes.len() => {
                state(|s| {
                    s.selected = Some(n);
                    reveal(s, &page.dom, n);
                    (s.tree, s.detail, s.pane) = (0, None, Pane::Elements);
                });
                out.push(Tell::Reveal);
            }
            _ => {}
        }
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
            Pane::Timings if changed || fresh || state(|s| s.kept == 0) => {
                state(|s| s.kept = 1);
                out.push(Tell::Timings(Box::new(timings(page))));
            }
            Pane::Storage if changed || fresh || state(|s| s.kept == 0) => {
                let mut kept = storage(&page.url);
                if page.js.is_some() {
                    let session: Vec<(String, String)> = call(page, net, fonts, "kept", &[]).ok().and_then(|j| serde_json::from_str::<serde_json::Value>(&j).ok()).and_then(|v| Some(v.as_array()?.iter().filter_map(|e| Some((e[0].as_str()?.to_string(), e[1].as_str()?.to_string()))).collect())).unwrap_or_default();
                    kept.extend(session.into_iter().map(|(name, value)| Kept { place: "Session storage", name, value, more: String::new() }));
                }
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
        assert_eq!(d.rules.iter().filter(|r| !r.agent && r.selector != "element.style").map(|r| (r.selector.as_str(), r.place())).collect::<Vec<_>>(), [("p", "s.css:1".to_string())]);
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
        let own: Vec<&Rule> = d.rules.iter().filter(|r| r.group.is_empty() && !r.agent).collect();
        let rules: Vec<(&str, String)> = own.iter().map(|r| (r.selector.as_str(), r.place())).collect();
        assert_eq!(rules, [("element.style", String::new()), ("#a", "<style>:1".into()), ("#a", "<style>:1".into()), (".x", "<style>:1".into()), ("div", "<style>:1".into())]);
        let said = |r: &Rule| r.decls.iter().map(|d| (d.name.clone(), d.value.clone(), d.over)).collect::<Vec<_>>();
        assert_eq!(said(own[0]), [("height".to_string(), "50px".to_string(), false), ("top".to_string(), "0".to_string(), false)]);
        // The later of the two `#a` rules comes first; the important colour wins over the heavier selector.
        assert_eq!((said(own[1]), own[1].media.as_str()), (vec![("display".to_string(), "block".to_string(), false)], "@media (min-width:10px)"));
        let colour = |i: usize| own[i].decls.iter().find(|d| d.name == "color").map(|d| (d.value.as_str(), d.important, d.over));
        assert_eq!((colour(2), colour(3), colour(4)), (Some(("blue", false, true)), Some(("green", true, false)), Some(("red", false, true))));
        assert_eq!(said(own[2])[4], ("height".to_string(), "40px".to_string(), true));
        // A shorthand further up has the last word on its longhands too.
        assert!(own[2].decls.iter().any(|d| d.name == "margin" && !d.over));
        // The browser's own sheet comes after the page's, and is not to be changed.
        let agent: Vec<&Rule> = d.rules.iter().filter(|r| r.agent && r.group.is_empty()).collect();
        assert!(agent.iter().any(|r| r.selector.contains("div") && r.key.is_none() && r.decls.iter().any(|d| d.name == "display" && d.over)), "{agent:?}");
        assert!(d.rules.iter().position(|r| r.agent).unwrap() > d.rules.iter().position(|r| r.selector == "div" && !r.agent).unwrap());
        // What a rule settled is said with the computed style.
        let won = |p: &str| d.won.iter().find(|w| w.0 == p).map(|w| w.1.as_str());
        assert_eq!((won("color"), won("display"), won("height"), won("margin-left"), won("float")), (Some(".x  <style>:1"), Some("#a  <style>:1"), Some("element.style"), Some("#a  <style>:1"), None));
        let computed = |p: &str| d.computed.iter().find(|c| c.0 == p).map(|c| c.1.as_str());
        assert_eq!((computed("color"), computed("display"), computed("height"), computed("margin-left")), (Some("rgb(0, 128, 0)"), Some("block"), Some("50px"), Some("20px")));
        let said = describe(&d);
        assert!(said.contains("box: 114 x 64 at (20, 10)") && said.contains("  color: blue;  /* overridden */") && said.contains("  display: block  /* #a  <style>:1 */\n"), "{said}");
        assert_eq!(query(&page.dom, "div.x"), Some(id(&page, "a")));
        assert_eq!(query(&page.dom, "table"), None);
    }

    /// Ask as the window would, and take what it is told.
    fn ask(a: Ask, page: &mut Page, net: &mut Net, fonts: &mut Fonts) -> Vec<Tell> {
        let mut out = Vec::new();
        let again = answer(a, Some(page), net, fonts, &mut out);
        news(Some(page), net, fonts, again, &mut out);
        out
    }

    fn detail(tells: &[Tell]) -> Box<Detail> {
        tells.iter().rev().find_map(|t| if let Tell::Node(Some(d)) = t { Some(d.clone()) } else { None }).expect("the element in hand was told")
    }

    #[test]
    fn the_tools_change_the_document() {
        watch_all();
        let (mut page, mut net, mut fonts) = live("<!DOCTYPE html><body><div id=d class=a title='t \"q\"'><p id=p>old</p><span id=s>gone</span></div><!--note-->");
        let (d, p, sp) = (id(&page, "d"), id(&page, "p"), id(&page, "s"));
        ask(Ask::Open(Pane::Elements), &mut page, &mut net, &mut fonts);
        let begun = |tells: Vec<Tell>| tells.into_iter().find_map(|t| if let Tell::Begin(_, text) = t { Some(text) } else { None }).unwrap();
        // An attribute is shown as it would be written, and what is typed in its place is read as markup.
        assert_eq!(begun(ask(Ask::Begin(Target::Attr(d, "title".into())), &mut page, &mut net, &mut fonts)), "title=\"t &quot;q&quot;\"");
        let tells = ask(Ask::Commit(Target::Attr(d, "title".into()), "lang=en data-x=\"1 2\"".into()), &mut page, &mut net, &mut fonts);
        let e = page.dom.element(d).unwrap();
        assert_eq!((e.attr("title"), e.attr("lang"), e.attr("data-x"), e.attr("class")), (None, Some("en"), Some("1 2"), Some("a")));
        assert!(tells.iter().any(|t| matches!(t, Tell::Tree(rows) if rows.iter().any(|r| r.text().starts_with("<div id=\"d\" class=\"a\" lang=\"en\" data-x=\"1 2\">")))), "the tree shows it at once");
        ask(Ask::Commit(Target::Attr(d, "class".into()), "class=\"b c\"".into()), &mut page, &mut net, &mut fonts);
        ask(Ask::Commit(Target::NewAttr(d), "hidden".into()), &mut page, &mut net, &mut fonts);
        ask(Ask::Commit(Target::Attr(d, "lang".into()), String::new()), &mut page, &mut net, &mut fonts);
        let e = page.dom.element(d).unwrap();
        assert_eq!((e.attr("class"), e.attr("hidden"), e.attr("lang")), (Some("b c"), Some(""), None));
        // Text.
        assert_eq!(begun(ask(Ask::Begin(Target::Text(p)), &mut page, &mut net, &mut fonts)), "old");
        ask(Ask::Commit(Target::Text(p), "new <b>".into()), &mut page, &mut net, &mut fonts);
        assert_eq!(page.dom.text_content(p), "new <b>");
        // A node as markup: what is typed takes its place.
        assert_eq!(begun(ask(Ask::Begin(Target::Html(p)), &mut page, &mut net, &mut fonts)), "<p id=\"p\">new &lt;b&gt;</p>");
        ask(Ask::Commit(Target::Html(p), "<h2 id=h>Head</h2><em id=e>and</em>".into()), &mut page, &mut net, &mut fonts);
        assert_eq!(query(&page.dom, "#p"), None);
        assert_eq!(page.dom.text_content(d), "Headandgone");
        assert_eq!(page.dom.up(id(&page, "e")), Some(d));
        // Taken out.
        ask(Ask::Remove(sp), &mut page, &mut net, &mut fonts);
        assert_eq!((query(&page.dom, "#s"), page.dom.text_content(d).as_str()), (None, "Headand"));
        // What cannot be done is said in the console, and nothing breaks.
        ask(Ask::Commit(Target::Html(id(&page, "h")), "<p>fine</p>".into()), &mut page, &mut net, &mut fonts);
        let n = messages().len();
        ask(Ask::Begin(Target::Attr(1 << 40, "x".into())), &mut page, &mut net, &mut fonts);
        assert_eq!((messages().len(), messages().last().unwrap().level), (n + 1, Level::Error));
        // Searching the tree: by selector, by what an attribute says, by text.
        let found = |q: &str, page: &mut Page, net: &mut Net, fonts: &mut Fonts| ask(Ask::Search(q.into()), page, net, fonts).into_iter().find_map(|t| if let Tell::Found(_, n) = t { Some(n) } else { None }).unwrap();
        assert_eq!(found("div.b", &mut page, &mut net, &mut fonts), [d]);
        assert_eq!(found("FINE", &mut page, &mut net, &mut fonts).len(), 1);
        assert_eq!(found("note", &mut page, &mut net, &mut fonts).len(), 1);
        assert!(found("nothing like it", &mut page, &mut net, &mut fonts).is_empty());
        // Bringing an element into view asks the window to scroll to it.
        ask(Ask::Show(id(&page, "e")), &mut page, &mut net, &mut fonts);
        assert!(page.pending_scroll.is_some());
    }

    #[test]
    fn the_tools_change_styles_where_they_are_written() {
        watch_all();
        let (mut page, mut net, mut fonts) = live(
            "<!DOCTYPE html><style>/* c */ p { color: red; top: 0 }\n@media (min-width: 10px) { .k { color: blue } }\np::before { content: 'b'; color: gray }\na:hover { color: lime }</style>\
             <body><div id=o style='font-size: 20px; width: 300px'><p id=p class=k style='left: 0'>x</p><a id=a>link</a></div>",
        );
        let p = id(&page, "p");
        ask(Ask::Open(Pane::Elements), &mut page, &mut net, &mut fonts);
        let mut d = detail(&ask(Ask::Select(p), &mut page, &mut net, &mut fonts));
        let rule = |d: &Detail, sel: &str| d.rules.iter().position(|r| r.selector == sel && !r.agent && r.group.is_empty()).unwrap_or_else(|| panic!("no rule {sel}"));
        let decl = |d: &Detail, r: usize, name: &str| d.rules[r].decls.iter().position(|x| x.name == name).unwrap();
        let computed = |d: &Detail, name: &str| d.computed.iter().find(|c| c.0 == name).map(|c| c.1.clone()).unwrap_or_default();
        macro_rules! change {
            ($c:expr) => {
                d = detail(&ask(Ask::Style(p, $c), &mut page, &mut net, &mut fonts));
                let _ = &d;
            };
        }
        assert_eq!(computed(&d, "color"), "rgb(0, 0, 255)");
        // What is handed down, and what is said of the pseudo-element, stand in groups of their own.
        let groups: Vec<(&str, &str)> = d.rules.iter().filter(|r| !r.agent && !r.group.is_empty()).map(|r| (r.group.as_str(), r.selector.as_str())).collect();
        assert_eq!(groups, [("Pseudo ::before", "p::before"), ("Inherited from div#o", "element.style")]);
        let handed = d.rules.iter().find(|r| r.group.starts_with("Inherited") && !r.agent).unwrap();
        assert_eq!(handed.decls.iter().map(|x| (x.name.as_str(), x.dim, x.over)).collect::<Vec<_>>(), [("font-size", false, false), ("width", true, false)]);
        // A declaration is turned off: the sheet no longer has it, the page is styled without it, and the tools still show it.
        let (k, c) = (rule(&d, ".k"), decl(&d, rule(&d, ".k"), "color"));
        change!(Change::Toggle { rule: k, decl: c });
        assert_eq!(computed(&d, "color"), "rgb(255, 0, 0)");
        assert!(d.rules[k].decls[c].off && d.rules[k].media == "@media (min-width: 10px)");
        assert_eq!(page.evaluate(&mut net, &mut fonts, "getComputedStyle(document.getElementById('p')).color"), Ok("\"rgb(255, 0, 0)\"".to_string()), "the page's scripts see it too");
        // What is off can be rewritten, and comes back as rewritten.
        change!(Change::Set { rule: k, decl: c, name: "color".into(), value: "navy".into() });
        assert_eq!(computed(&d, "color"), "rgb(255, 0, 0)");
        change!(Change::Toggle { rule: k, decl: c });
        assert_eq!((computed(&d, "color"), d.rules[k].decls[c].off), ("rgb(0, 0, 128)".to_string(), false));
        // A value written anew, with its importance; a name written anew; a declaration added and one taken away.
        let (r, c) = (rule(&d, "p"), decl(&d, rule(&d, "p"), "color"));
        change!(Change::Set { rule: r, decl: c, name: "color".into(), value: "green !important".into() });
        assert_eq!(computed(&d, "color"), "rgb(0, 128, 0)");
        assert!(d.rules[r].decls[c].important && d.rules[rule(&d, ".k")].decls[0].over);
        change!(Change::Set { rule: r, decl: decl(&d, r, "top"), name: "margin-left".into(), value: "7px".into() });
        change!(Change::Add { rule: r, name: "padding-left".into(), value: "3px;".into() });
        assert_eq!((computed(&d, "margin-left"), computed(&d, "padding-left")), ("7px".to_string(), "3px".to_string()));
        assert_eq!(d.rules[r].decls.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["color", "margin-left", "padding-left"]);
        change!(Change::Set { rule: r, decl: 1, name: String::new(), value: String::new() });
        assert_eq!((computed(&d, "margin-left"), d.rules[r].decls.len()), ("0px".to_string(), 2));
        // The element's own style is its attribute.
        let own = rule(&d, "element.style");
        change!(Change::Set { rule: own, decl: 0, name: "left".into(), value: "5px".into() });
        change!(Change::Add { rule: own, name: "position".into(), value: "relative".into() });
        assert_eq!(page.dom.element(p).unwrap().attr("style"), Some("left: 5px; position: relative;"));
        assert_eq!(computed(&d, "left"), "5px");
        change!(Change::Toggle { rule: own, decl: 0 });
        assert_eq!(page.dom.element(p).unwrap().attr("style"), Some("position: relative;"));
        assert!(d.rules[own].decls[0].off && d.rules[own].decls[0].name == "left");
        change!(Change::Toggle { rule: own, decl: 0 });
        assert_eq!(page.dom.element(p).unwrap().attr("style"), Some("left: 5px; position: relative;"));
        // A rule of the tools' own making, in a sheet of theirs.
        change!(Change::NewRule("#p".into()));
        let mine = rule(&d, "#p");
        assert_eq!((d.rules[mine].from.as_str(), d.rules[mine].decls.len()), ("inspector-stylesheet", 0));
        change!(Change::Add { rule: mine, name: "color".into(), value: "purple !important".into() });
        assert_eq!(computed(&d, "color"), "rgb(128, 0, 128)");
        assert_eq!(d.won.iter().find(|w| w.0 == "color").map(|w| w.1.as_str()), Some("#p  inspector-stylesheet:1"));
        let n = messages().len();
        change!(Change::NewRule("p >".into()));
        assert_eq!(messages().len(), n + 1, "a selector that is none is refused, and the console says so");
        // The browser's own rules are not changed.
        let ua = d.rules.iter().position(|r| r.agent).unwrap();
        change!(Change::Add { rule: ua, name: "color".into(), value: "red".into() });
        assert!(messages().last().unwrap().text.contains("browser's own") && d.rules[ua].agent);

        // An element is taken to be pointed at: its `:hover` rules hold until that is taken back.
        let a = id(&page, "a");
        let d = detail(&ask(Ask::Select(a), &mut page, &mut net, &mut fonts));
        assert!(!d.rules.iter().any(|r| r.selector == "a:hover") && d.forced == 0);
        let d = detail(&ask(Ask::Force(a, HOVER), &mut page, &mut net, &mut fonts));
        assert_eq!((computed(&d, "color"), d.forced), ("rgb(0, 255, 0)".to_string(), HOVER));
        assert!(d.rules.iter().any(|r| r.selector == "a:hover"));
        let d = detail(&ask(Ask::Force(a, HOVER), &mut page, &mut net, &mut fonts));
        assert_eq!((computed(&d, "color") == "rgb(0, 255, 0)", d.forced), (false, 0));
    }

    #[test]
    fn the_console_holds_what_was_said_to_be_opened() {
        watch_all();
        let (mut page, mut net, mut fonts) = live(
            "<!DOCTYPE html><p id=p class=c>x</p><script>var o = {a: 1, b: [1, 2, {c: 3}], get g() { return 'got' }};\nconsole.log('obj', o, 5);\nconsole.group('G'); console.count(); console.count(); console.groupEnd();\n\
             console.table([{a: 1, b: 'x'}, {a: 22}]);\nconsole.assert(1 === 2, 'no');\nconsole.time('t'); console.timeEnd('t');\nfunction f() { console.trace('here') }\nf();\nconsole.dir(document.getElementById('p'));\n\
             console.log(new Map([['k', 1]]), new Set([1]), new Uint8Array(2), null, undefined, 1.5, 'str', function add(a, b) {});</script>",
        );
        let all = messages();
        let texts: Vec<&str> = all.iter().map(|m| m.text.as_str()).collect();
        let first = &all[0];
        assert_eq!(first.parts.iter().map(|p| (p.kind, p.text.as_str(), p.handle > 0)).collect::<Vec<_>>(), [(Kind::Text, "obj", false), (Kind::Object, "{a: 1, b: (3) [\u{2026}], g: (\u{2026})}", true), (Kind::Number, "5", false)]);
        assert_eq!((texts[1], all[1].depth, texts[2], all[2].depth, texts[3], all[3].depth), ("G", 0, "default: 1", 1, "default: 2", 1));
        assert_eq!(texts[4], "(index) | a  | b\n--------+----+--\n0       | 1  | x\n1       | 22 |  ");
        assert_eq!((all[5].level, texts[5]), (Level::Error, "Assertion failed: no"));
        assert!(texts[6].starts_with("t: ") && texts[6].ends_with(" ms"), "{}", texts[6]);
        assert!(texts[7].starts_with("here \n    at f (inline script:7:") && texts[7].lines().count() == 3, "{}", texts[7]);
        assert_eq!((all[8].parts[0].kind, all[8].parts[0].node, all[8].parts[0].text.as_str()), (Kind::Node, Some(id(&page, "p")), "<p id=\"p\" class=\"c\">"));
        assert_eq!(
            all[9].parts.iter().map(|p| (p.kind, p.text.as_str())).collect::<Vec<_>>(),
            [(Kind::Object, "Map(1) {\"k\" => 1}"), (Kind::Object, "Set(1) {1}"), (Kind::Array, "Uint8Array(2) [0, 0]"), (Kind::Word, "null"), (Kind::Word, "undefined"), (Kind::Number, "1.5"), (Kind::Text, "str"), (Kind::Function, "\u{192} add(a, b)")]
        );
        // What is held is opened: its properties, each to be opened in turn; a getter is called when asked.
        ask(Ask::Open(Pane::Console), &mut page, &mut net, &mut fonts);
        let props = |h: u32, page: &mut Page, net: &mut Net, fonts: &mut Fonts| ask(Ask::Props(h), page, net, fonts).into_iter().find_map(|t| if let Tell::Props(_, p) = t { Some(p) } else { None }).unwrap();
        let inside = props(first.parts[1].handle, &mut page, &mut net, &mut fonts);
        assert_eq!(inside.iter().map(|p| (p.name.as_str(), p.text.as_str(), p.kind)).collect::<Vec<_>>(), [("a", "1", Kind::Number), ("b", "(3) [1, 2, {\u{2026}}]", Kind::Array), ("g", "(\u{2026})", Kind::Getter), ("[[Prototype]]", "Object", Kind::Object)]);
        let deeper = props(inside[1].handle, &mut page, &mut net, &mut fonts);
        assert_eq!(deeper.iter().map(|p| (p.name.as_str(), p.text.as_str())).collect::<Vec<_>>()[..4], [("0", "1"), ("1", "2"), ("2", "{c: 3}"), ("length", "3")]);
        let got = ask(Ask::Getter(inside[2].handle, "g".into()), &mut page, &mut net, &mut fonts).into_iter().find_map(|t| if let Tell::Got(_, p) = t { Some(p) } else { None }).unwrap();
        assert_eq!((got.name.as_str(), got.text.as_str(), got.kind), ("g", "\"got\"", Kind::String));
        let map = props(all[9].parts[0].handle, &mut page, &mut net, &mut fonts);
        assert_eq!((map[0].name.as_str(), map[0].text.as_str()), ("\"k\" =>", "1"));

        // The console's own line: the element in hand, the last answer, the page's elements, an answer waited for.
        ask(Ask::Select(id(&page, "p")), &mut page, &mut net, &mut fonts);
        let mut say = |code: &str| {
            let tells = ask(Ask::Eval(code.into()), &mut page, &mut net, &mut fonts);
            let last = messages().last().cloned().unwrap();
            (last.level, last.text, tells)
        };
        assert_eq!(say("$0.id").1, "\"p\"");
        assert_eq!(say("$_ + '!'").1, "\"p!\"");
        // The tools leave nothing in the page that lets it reach the engine.
        assert_eq!(say("Object.getOwnPropertyNames(globalThis).filter((k) => k.startsWith('__')).length").1, "0");
        assert_eq!(say("$$('p').length + ($('#p') === $0 ? 1 : 0)").1, "2");
        assert_eq!(say("o").1, "{a: 1, b: (3) [\u{2026}], g: (\u{2026})}");
        assert_eq!(say("await Promise.resolve(6).then((v) => v + 1)").1, "7");
        assert_eq!(say("const w = await Promise.resolve('late'); w").0, Level::Answer);
        assert_eq!(say("nothing.here").0, Level::Error);
        let (.., tells) = say("copy({a: [1]})");
        assert!(tells.iter().any(|t| matches!(t, Tell::Copy(text) if text == "{\n  \"a\": [\n    1\n  ]\n}")));
        let (.., tells) = say("inspect(document.body)");
        assert!(tells.iter().any(|t| matches!(t, Tell::Reveal)) && tells.iter().any(|t| matches!(t, Tell::Node(Some(d)) if d.path == "html > body")));
        let (.., tells) = say("clear()");
        assert!(tells.iter().any(|t| matches!(t, Tell::Console { reset: true, .. })));
        assert!(messages().len() <= 2, "{:?}", messages());
        // What could come next where the typing stands.
        let mut next = |text: &str| ask(Ask::Complete(text.into()), &mut page, &mut net, &mut fonts).into_iter().find_map(|t| if let Tell::Completions(_, at, list) = t { Some((at, list)) } else { None }).unwrap();
        let (at, list) = next("1 + document.getElementsBy");
        assert_eq!((at, list.iter().map(String::as_str).collect::<Vec<_>>()), (13, vec!["getElementsByName", "getElementsByTagName", "getElementsByClassName", "getElementsByTagNameNS"]));
        assert_eq!(next("o.").1[..3], ["a", "b", "g"]);
        assert!(next("conso").1.contains(&"console".to_string()) && next("docu").1.contains(&"document".to_string()));
        assert!(next("fun").1.contains(&"function".to_string()) && next("nothing.here.").1.is_empty() && next("f().").1.is_empty() && next("1 +").1.is_empty());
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
        assert!(matches!(out.first(), Some(Tell::Navigated(_))), "the page it is at comes first");
        let Some(Tell::Console { reset: true, more }) = out.get(1) else { panic!("then the console") };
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
        overlay(&mut canvas, &mut fonts, &page, 0.0);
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
        overlay(&mut canvas, &mut fonts, &page, 0.0);
        assert_eq!(canvas.px[5 * 800 + 400], plain);
    }
}
