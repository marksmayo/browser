//! The developer tools as the window shows them: a panel docked under the page, with a console,
//! the document as a tree, the requests of the page, its sources and what it keeps.
//!
//! What is shown comes from the tab's page thread (see `crate::devtools`), asked for with
//! `Cmd::Dev` and told with `Note::Dev`. A tab whose tools were never opened has no panel.

use super::*;
use crate::devtools::{Ask, Detail, Kept, Level, Message, Pane, Part, Request, Row, Target, Tell, Timings, Tint};
use crate::map::{HashMap, HashSet};
use crate::dom::NodeId;
use std::sync::Arc;

mod console;
mod device;
mod elements;
mod field;
mod network;
mod sources;
mod storage;
mod timings;

/// What is being typed into, when it is not the console's line.
#[derive(Clone, PartialEq, Debug)]
enum What {
    /// A place of the tree: an attribute, text, markup.
    Tree(Target),
    /// The name of a declaration of a rule; of one the rule does not have yet, if `decl` is none.
    DeclName { rule: usize, decl: Option<usize> },
    DeclValue { rule: usize, decl: Option<usize>, name: String },
    /// The selector of a rule to make.
    NewRule,
    /// The console's filter, and that of the requests.
    Filter,
    NetFilter,
    /// What to look for in the sources, and the line to go to.
    Seek,
    GoLine,
    /// The name or the value of something the page keeps; something new for it to keep, and where.
    Kept { at: Kept, name: bool },
    NewKept(&'static str),
    /// The size of the window the page is to take itself to be in.
    Room,
    /// What to look for in the tree.
    Search,
}

/// A field in use: what it is for, its text, and where in it the typing stands (in characters).
#[derive(Clone, PartialEq, Debug)]
struct Edit {
    what: What,
    text: String,
    caret: usize,
}

// Metrics, in logical pixels.
const BAR: f32 = 30.0;
const LINE: f32 = 19.0;
const SIZE: f32 = 12.0;
const INPUT: f32 = 28.0;
const GUTTER: f32 = 26.0;

const RED: Color = Color { r: 190, g: 30, b: 45, a: 255 };
const RED_BG: Color = Color { r: 255, g: 240, b: 238, a: 255 };
const AMBER: Color = Color { r: 128, g: 92, b: 0, a: 255 };
const AMBER_BG: Color = Color { r: 255, g: 250, b: 224, a: 255 };
const BLUE: Color = Color { r: 30, g: 95, b: 200, a: 255 };
const PURPLE: Color = Color { r: 136, g: 18, b: 128, a: 255 };
const BROWN: Color = Color { r: 153, g: 69, b: 0, a: 255 };
const GREEN: Color = Color { r: 30, g: 120, b: 60, a: 255 };

pub(super) struct Panel {
    pane: Pane,
    /// How tall it is, in logical pixels.
    height: f32,
    /// Keys go to it.
    focus: bool,
    /// Its top edge is being dragged.
    dragging: bool,
    /// The next press on the page picks an element.
    picking: bool,
    /// The page thread has answered everything asked so far (for pictures without a window).
    synced: bool,
    mono: usize,

    messages: Vec<Message>,
    pub(super) input: String,
    /// Where in the input typing goes, in characters.
    caret: usize,
    history: Vec<String>,
    recall: Option<usize>,
    /// How many lines the console is scrolled back from its end.
    back: usize,
    /// How many times running each message was said.
    counts: Vec<u32>,
    /// What is inside the held values that were looked into, and which of them are open.
    props: HashMap<u32, Vec<Part>>,
    opened: HashSet<u32>,
    /// Only messages that hold this are shown; and of errors, warnings, what is said and what is said under the breath, those switched on.
    filter: String,
    levels: [bool; 4],
    /// The size the page is to take its window to have, in its own pixels.
    room: Option<(f32, f32)>,
    /// What was said and asked for stays when the page goes elsewhere.
    preserve: bool,
    /// The page went elsewhere and the log is kept: the console and the requests are each still to be told so.
    kept_over: (bool, bool),
    hints: Option<console::Hints>,
    /// A field of the tools that is being typed into.
    edit: Option<Edit>,
    /// What `copy()` last put on the clipboard.
    copied: Option<String>,
    /// What is looked for in the tree (the line for it shows), where it was found, and which of those is in hand.
    search: Option<String>,
    found: Vec<NodeId>,
    found_at: usize,
    /// A place in the sources to go to once they are there: which source if known, its name, the line.
    goto: Option<(Option<usize>, String, u32)>,
    /// The line of the source on show that was gone to.
    mark: Option<u32>,

    rows: Vec<Row>,
    tree_top: usize,
    selected: Option<NodeId>,
    /// The selected row is to be brought into view.
    reveal: bool,
    detail: Option<Box<Detail>>,
    /// The side shows the computed style rather than the rules.
    computed: bool,
    side_top: usize,
    last_click: Option<(std::time::Instant, usize)>,

    requests: Vec<Arc<Request>>,
    net_top: usize,
    request: Option<usize>,
    head_top: usize,
    net_filter: String,
    net_kind: usize,
    net_tab: network::NetTab,
    /// What is shown of a request, cut into lines, and the picture it brought.
    net_lines: Option<((u64, network::NetTab, usize), Vec<network::Line>)>,
    net_picture: Option<(u64, Option<crate::layout::Image>)>,

    sources: Vec<String>,
    source: Option<usize>,
    text: Vec<String>,
    text_top: usize,
    shown: sources::Shown,

    kept: Vec<Kept>,
    kept_top: usize,
    kept_place: usize,
    kept_at: Option<usize>,

    timings: Option<Box<Timings>>,
    range: usize,
    time_top: usize,
}

impl Panel {
    fn new(mono: usize) -> Panel {
        Panel {
            pane: Pane::Console, height: 300.0, focus: false, dragging: false, picking: false, synced: false, mono,
            messages: Vec::new(), input: String::new(), caret: 0, history: Vec::new(), recall: None, back: 0,
            counts: Vec::new(), props: HashMap::default(), opened: HashSet::default(), filter: String::new(), levels: [true; 4], room: None, preserve: false, kept_over: (false, false), hints: None, edit: None, copied: None,
            search: None, found: Vec::new(), found_at: 0, goto: None, mark: None,
            rows: Vec::new(), tree_top: 0, selected: None, reveal: false, detail: None, computed: false, side_top: 0, last_click: None,
            requests: Vec::new(), net_top: 0, request: None, head_top: 0, net_filter: String::new(), net_kind: 0, net_tab: network::NetTab::Headers, net_lines: None, net_picture: None,
            sources: Vec::new(), source: None, text: Vec::new(), text_top: 0, shown: Default::default(),
            kept: Vec::new(), kept_top: 0, kept_place: 0, kept_at: None,
            timings: None, range: 0, time_top: 0,
        }
    }

    /// Which of the sources the place to go to is in.
    fn goto_source(&self) -> Option<usize> {
        let (source, file, _) = self.goto.as_ref()?;
        let named = |n: &str| self.sources.iter().position(|s| s == n);
        source.filter(|i| *i < self.sources.len()).or_else(|| named(file)).or_else(|| self.sources.iter().position(|s| file == "inline script" && s.starts_with("(inline script")))
    }

    /// Put text where it can be pasted from.
    fn copy(&mut self, text: String) {
        #[cfg(not(test))]
        let _ = arboard::Clipboard::new().and_then(|mut c| c.set_text(text.clone()));
        self.copied = Some(text);
    }

    fn row_of_selected(&self) -> Option<usize> {
        let n = self.selected?;
        self.rows.iter().position(|r| r.node == n && !r.closing)
    }
}

/// Where the panel is in the window, in pixels.
#[derive(Clone, Copy)]
struct Geom {
    s: f32,
    w: f32,
    top: f32,
    /// Where the bar of panes ends and what a pane shows begins.
    body: f32,
    bottom: f32,
    line: f32,
    /// How many lines fit under the bar.
    rows: usize,
}

impl Geom {
    /// Where the tree ends and what is known of the element begins.
    fn side(&self) -> f32 {
        (self.w * if self.w > 760.0 * self.s { 0.6 } else { 0.5 }).round()
    }
    /// Where the list of requests ends when one of them is looked into.
    fn head(&self) -> f32 {
        (self.w * 0.4).round()
    }
    /// Where the list of sources ends.
    fn list(&self) -> f32 {
        (210.0 * self.s).min(self.w * 0.4).round()
    }
    fn row_at(&self, y: f32, from: f32) -> Option<usize> {
        (y >= from).then(|| ((y - from) / self.line) as usize)
    }
    /// The close, pick and clear buttons: their centres.
    fn buttons(&self) -> [(f32, f32); 3] {
        let cy = self.top + BAR * self.s / 2.0;
        [(self.w - 18.0 * self.s, cy), (self.w - 46.0 * self.s, cy), (self.w - 74.0 * self.s, cy)]
    }
}

/// Text cut into lines of at most `cols` characters, at most `most` of them.
fn wrap(text: &str, cols: usize, most: usize, out: &mut Vec<String>) {
    let cols = cols.max(8);
    let before = out.len();
    for l in text.split('\n') {
        let l = l.trim_end_matches('\r').replace('\t', "  ");
        if l.is_empty() {
            out.push(String::new());
        }
        let chars: Vec<char> = l.chars().collect();
        for piece in chars.chunks(cols) {
            if out.len() - before >= most {
                out.push("…".to_string());
                return;
            }
            out.push(piece.iter().collect());
        }
    }
}

/// What draws the panel: the canvas, the fonts, and the sizes everything is drawn at.
struct Pen<'a> {
    c: &'a mut Canvas,
    fonts: &'a mut Fonts,
    ui: usize,
    bold: usize,
    mono: usize,
    s: f32,
    /// The width of a character of the fixed-width font.
    cw: f32,
}

impl Pen<'_> {
    /// Fixed-width text on the line that starts at `y`.
    fn code(&mut self, x: f32, y: f32, text: &str, col: Color) -> f32 {
        let size = SIZE * self.s;
        self.c.text(self.fonts, self.mono, size, x, y + LINE * self.s * 0.72, text, col, 0.0);
        self.fonts.measure(self.mono, size, text)
    }
    fn label(&mut self, x: f32, y: f32, text: &str, col: Color, bold: bool) -> f32 {
        let (size, font) = (11.5 * self.s, if bold { self.bold } else { self.ui });
        self.c.text(self.fonts, font, size, x, y + LINE * self.s * 0.72, text, col, 0.0);
        self.fonts.measure(font, size, text)
    }
    fn label_width(&mut self, text: &str) -> f32 {
        self.fonts.measure(self.ui, 11.5 * self.s, text)
    }
    /// A box, ticked if what it says is so.
    fn tick(&mut self, x: f32, y: f32, name: &str, on: bool) {
        let s = self.s;
        let by = y + (LINE * s - 9.0 * s) / 2.0;
        rrect(self.c, x, by, x + 9.0 * s, by + 9.0 * s, 2.0 * s, if on { EMBER } else { FAINT });
        if !on {
            rrect(self.c, x + s, by + s, x + 8.0 * s, by + 8.0 * s, 1.5 * s, PAPER);
        }
        self.label(x + 13.0 * s, y - 1.0, name, if on { TEXT } else { MUTED }, false);
    }
    /// How far down a list is scrolled, shown at its right edge.
    fn thumb(&mut self, x1: f32, y0: f32, y1: f32, top: usize, shown: usize, total: usize) {
        if total > shown && y1 > y0 {
            let h = ((y1 - y0) * shown as f32 / total as f32).max(18.0 * self.s);
            let y = y0 + (y1 - y0 - h) * top as f32 / (total - shown) as f32;
            rrect(self.c, x1 - 7.0 * self.s, y + 2.0 * self.s, x1 - 3.0 * self.s, y + h - 2.0 * self.s, 2.0 * self.s, FAINT);
        }
    }
}

/// No more requests than this are listed, as no more are remembered (`devtools::MOST_REQUESTS`).
const MOST_REQUESTS: usize = 4000;

impl App {
    /// How much of the window's height the tools of the tab on show take, in pixels.
    pub(super) fn dev_h(&self) -> f32 {
        let Some(p) = &self.tabs[self.active].dev else { return 0.0 };
        let room = (self.canvas.h as f32 - self.chrome()).max(0.0);
        (p.height * self.scale).min(room - 60.0 * self.scale).max(100.0 * self.scale).min(room).round()
    }

    fn dev_geom(&self) -> Option<Geom> {
        let h = self.dev_h();
        if h <= 0.0 {
            return None;
        }
        let (s, bottom) = (self.scale, self.canvas.h as f32);
        let (top, line) = (bottom - h, (LINE * s).round().max(1.0));
        let body = top + (BAR * s).round();
        Some(Geom { s, w: self.canvas.w as f32, top, body, bottom, line, rows: (((bottom - body) / line) as usize).max(1) })
    }

    fn dev_ask(&self, ask: Ask) {
        self.tabs[self.active].remote.send(Cmd::Dev(ask));
    }

    /// Show the tools of the tab on show, on a pane.
    pub(super) fn dev_open(&mut self, pane: Pane) {
        crate::devtools::watch_all();
        if self.tabs[self.active].dev.is_none() {
            let mono = self.fonts.resolve(&["Consolas", "Menlo", "DejaVu Sans Mono", "monospace"].map(str::to_string), 400, false);
            self.tabs[self.active].dev = Some(Box::new(Panel::new(mono)));
        }
        if let Some(p) = &mut self.tabs[self.active].dev {
            p.pane = pane;
            p.focus = true;
        }
        // The page has less room: it hears of that first, so that what it paints next fits.
        self.send_view(self.active);
        self.dev_ask(Ask::Open(pane));
        self.redraw();
    }

    /// Show the developer tools, or put them away: what F12 does, and what a menu may call.
    pub(super) fn toggle_devtools(&mut self) {
        if self.tabs[self.active].dev.take().is_some() {
            self.dev_ask(Ask::Close);
            self.send_view(self.active);
            if let Some(w) = &self.window {
                w.set_cursor(CursorIcon::Default);
            }
            self.redraw();
        } else {
            self.dev_open(Pane::Console);
        }
    }

    /// Show what is at a point of the document in the tree.
    pub(super) fn dev_at(&mut self, at: (f32, f32)) {
        self.dev_open(Pane::Elements);
        self.dev_ask(Ask::Pick { x: at.0, y: at.1, done: true });
    }

    /// Start or stop picking an element out of the page with the pointer.
    pub(super) fn dev_pick(&mut self) {
        if self.tabs[self.active].dev.as_ref().is_none_or(|p| p.pane != Pane::Elements) {
            self.dev_open(Pane::Elements);
        }
        if let Some(p) = &mut self.tabs[self.active].dev {
            p.picking = !p.picking;
        }
        self.redraw();
    }

    /// Open the tools as the command line asked (`--devtools`, `--inspect`). With `wait`, for a
    /// picture without a window, until the page thread has said all there is to show.
    pub(super) fn dev_begin(&mut self, wait: bool) {
        let Some(show) = crate::devtools::SHOW.lock().unwrap().clone() else { return };
        let (name, more) = show.split_once(':').map_or((show.as_str(), ""), |(n, r)| (n, r.trim()));
        let (pane, row) = (Pane::named(name), more.parse::<usize>().ok());
        self.dev_open(pane);
        if let Some(sel) = crate::devtools::INSPECT.lock().unwrap().clone() {
            self.dev_ask(Ask::Find(sel));
        }
        // On the console, something to ask the page.
        if pane == Pane::Console && !more.is_empty() {
            self.dev_ask(Ask::Eval(more.to_string()));
        }
        if !wait {
            return;
        }
        self.dev_wait();
        if pane == Pane::Sources {
            // The first of the sources was asked for when their names came.
            self.dev_wait();
        }
        // A row to look into, counted from one.
        if let Some(at) = row.and_then(|r| r.checked_sub(1)) {
            let Some(p) = self.tabs[self.active].dev.as_mut() else { return };
            match pane {
                Pane::Network => p.request = Some(at).filter(|&i| i < p.requests.len()),
                Pane::Sources if at < p.sources.len() => {
                    self.dev_ask(Ask::Source(at));
                    self.dev_wait();
                }
                Pane::Elements => p.computed = true,
                _ => {}
            }
        }
        if let Some(p) = self.tabs[self.active].dev.as_mut() {
            p.focus = false;
        }
    }

    /// Wait until the page thread has answered everything asked of it.
    fn dev_wait(&mut self) {
        let i = self.active;
        if let Some(p) = self.tabs[i].dev.as_mut() {
            p.synced = false;
        }
        self.dev_ask(Ask::Sync);
        while self.tabs[i].dev.as_ref().is_some_and(|p| !p.synced) {
            let Ok(note) = self.tabs[i].remote.rx.recv() else { break };
            self.note(i, note);
        }
    }

    /// Take in what a page thread says to the tools of its tab.
    pub(super) fn dev_note(&mut self, i: usize, tell: Tell) {
        let Some(p) = self.tabs[i].dev.as_mut() else { return };
        match tell {
            Tell::Console { reset, more } => {
                // With the log kept, a page gone elsewhere leaves what was said where it is.
                if reset && !std::mem::take(&mut p.kept_over.0) {
                    p.messages.clear();
                    p.counts.clear();
                    p.props.clear();
                    p.opened.clear();
                }
                more.into_iter().for_each(|m| p.hear(m));
                if p.messages.len() > 2000 {
                    let over = p.messages.len() - 2000;
                    p.messages.drain(..over);
                    p.counts.drain(..over);
                }
            }
            Tell::Props(h, list) => drop(p.props.insert(h, list)),
            Tell::Got(h, part) => {
                if let Some(at) = p.props.get_mut(&h).and_then(|l| l.iter_mut().find(|x| x.name == part.name && x.kind == crate::devtools::Kind::Getter)) {
                    *at = part;
                }
            }
            Tell::Completions(text, at, list) => {
                let before: String = p.input.chars().take(p.caret).collect();
                p.hints = (p.pane == Pane::Console && before == text && !list.is_empty()).then(|| console::Hints { at, list, chosen: 0, moved: false });
            }
            Tell::Begin(target, text) => p.edit = Some(Edit { what: What::Tree(target), caret: text.chars().count(), text }),
            Tell::Found(q, nodes) => {
                if p.search.as_deref() == Some(q.as_str()) {
                    (p.found, p.found_at) = (nodes, 0);
                    if let Some(&n) = p.found.first() {
                        (p.selected, p.reveal) = (Some(n), true);
                        self.tabs[i].remote.send(Cmd::Dev(Ask::Select(n)));
                    }
                }
            }
            Tell::Navigated(url) => {
                if p.preserve {
                    p.kept_over = (true, true);
                    p.hear(Message::new(Level::Info, format!("Navigated to {url}")));
                }
            }
            Tell::Copy(text) => p.copy(text),
            Tell::Reveal => {
                (p.pane, p.reveal) = (Pane::Elements, true);
                if i == self.active {
                    self.dev_open(Pane::Elements);
                }
            }
            Tell::Tree(rows) => p.rows = rows,
            Tell::Node(d) => {
                let now = d.as_ref().map(|d| d.node);
                if now != p.selected {
                    (p.selected, p.side_top, p.reveal) = (now, 0, true);
                }
                p.detail = d;
            }
            Tell::Requests { reset, more } => {
                if reset && !std::mem::take(&mut p.kept_over.1) {
                    p.requests.clear();
                    (p.request, p.net_top, p.head_top) = (None, 0, 0);
                }
                more.into_iter().for_each(|r| p.net_hear(r));
                // A page that keeps asking is not to fill the memory while the tools are open: the oldest go.
                if p.requests.len() > MOST_REQUESTS {
                    let over = p.requests.len() - MOST_REQUESTS;
                    p.requests.drain(..over);
                    p.request = p.request.and_then(|at| at.checked_sub(over));
                    p.net_top = p.net_top.saturating_sub(over);
                }
            }
            Tell::Sources(list) => {
                p.sources = list;
                (p.source, p.text_top, p.mark, p.shown.hits, p.shown.list_top) = (None, 0, None, None, 0);
                p.source_text("");
                // The first of them is shown, unless somewhere in them was to be gone to.
                if !p.sources.is_empty() {
                    let at = p.goto_source().unwrap_or(0);
                    self.tabs[i].remote.send(Cmd::Dev(Ask::Source(at)));
                }
            }
            Tell::Source(at, text) => {
                (p.source, p.text_top, p.mark) = (Some(at), 0, None);
                p.source_text(&text);
                if let Some((.., line)) = p.goto.take().filter(|g| g.2 > 0) {
                    (p.shown.to_line, p.mark) = (Some(line as usize - 1), Some(line));
                }
            }
            Tell::Sought(q, hits) => {
                if p.shown.all && p.shown.seek.as_ref() == Some(&q) {
                    p.text_top = 0;
                    p.shown.hits = Some((q, hits.into_iter().map(|(source, line, text)| sources::Hit { source, line, text }).collect()));
                }
            }
            Tell::Timings(t) => p.timings = Some(t),
            Tell::Storage(kept) => p.kept = kept,
            Tell::Picked => p.picking = false,
            Tell::Synced => p.synced = true,
        }
    }

    /// Show a place of the page's sources (`file:line`); which of them it is in, if that is known.
    fn dev_goto(&mut self, source: Option<usize>, place: &str) {
        let (file, line) = place.rsplit_once(':').map_or((place, 0), |(f, l)| (f, l.parse().unwrap_or(0)));
        let Some(p) = &mut self.tabs[self.active].dev else { return };
        p.goto = Some((source, file.to_string(), line));
        if p.pane == Pane::Sources && !p.sources.is_empty() {
            if let Some(at) = p.goto_source() {
                self.dev_ask(Ask::Source(at));
            }
        } else {
            // Its sources are told when the pane shows, and the place is gone to then.
            self.dev_open(Pane::Sources);
        }
    }

    /// A key went down while something is being typed into a field of the tools. Answers whether it was the field's.
    fn edit_key(&mut self, key: &Key, typed: &str, ctrl: bool) -> bool {
        let shift = self.mods.shift_key();
        let Some(p) = self.tabs[self.active].dev.as_mut() else { return false };
        let Some(e) = p.edit.as_mut() else { return false };
        let markup = matches!(e.what, What::Tree(Target::Html(_)));
        let mut asks = Vec::new();
        let took = match key {
            Key::Named(NamedKey::Escape) => {
                match p.edit.take().map(|e| e.what) {
                    Some(What::Search) => {
                        p.search = None;
                        p.found.clear();
                    }
                    Some(What::Seek) => {
                        (p.shown.seek, p.shown.hits) = (None, None);
                        p.source_seek();
                    }
                    _ => {}
                }
                true
            }
            // Markup takes more lines than one: Ctrl+Enter writes it.
            Key::Named(NamedKey::Enter) if markup && !ctrl => {
                e.text.insert(field::byte_at(&e.text, e.caret), '\n');
                e.caret += 1;
                true
            }
            Key::Named(NamedKey::Enter | NamedKey::Tab) => {
                match e.what {
                    What::Filter | What::NetFilter => p.edit = None,
                    What::Seek if p.shown.all => asks.extend(p.shown.seek.clone().filter(|q| !q.is_empty()).map(Ask::Seek)),
                    What::Seek => p.source_step(shift),
                    What::GoLine => {
                        let line = e.text.trim().parse::<u32>().ok().filter(|l| *l > 0);
                        p.edit = None;
                        if let Some(l) = line {
                            (p.shown.to_line, p.mark) = (Some(l as usize - 1), Some(l));
                        }
                    }
                    // On to the next place it was found, or back to the one before.
                    What::Search => {
                        if !p.found.is_empty() {
                            let n = p.found.len();
                            p.found_at = if shift { (p.found_at + n - 1) % n } else { (p.found_at + 1) % n };
                            (p.selected, p.reveal) = (Some(p.found[p.found_at]), true);
                            asks.push(Ask::Select(p.found[p.found_at]));
                        }
                    }
                    _ => {
                        let e = p.edit.take().unwrap();
                        self.edit_done(e, matches!(key, Key::Named(NamedKey::Tab)));
                    }
                }
                true
            }
            Key::Named(NamedKey::ArrowUp | NamedKey::ArrowDown) if e.what == What::Room => {
                device::step(e, matches!(key, Key::Named(NamedKey::ArrowDown)));
                true
            }
            _ => match field::type_key(&mut e.text, &mut e.caret, key, typed, ctrl, markup) {
                field::Typed::Changed => {
                    // Filters and searches follow the typing.
                    match e.what {
                        What::Filter => p.filter = e.text.clone(),
                        What::NetFilter => (p.net_filter, p.net_top) = (e.text.clone(), 0),
                        What::Seek => {
                            (p.shown.seek, p.shown.hits) = (Some(e.text.clone()), None);
                            p.source_seek();
                        }
                        What::Search => {
                            p.search = Some(e.text.clone());
                            p.found.clear();
                            asks.push(Ask::Search(e.text.clone()));
                        }
                        _ => {}
                    }
                    true
                }
                field::Typed::Moved => true,
                field::Typed::No => false,
            },
        };
        for a in asks {
            self.dev_ask(a);
        }
        took
    }

    /// What was typed into a field is done with: write it where it belongs, and go `on` to the next if that is asked.
    fn edit_done(&mut self, e: Edit, on: bool) {
        match e.what {
            What::Kept { .. } | What::NewKept(_) => self.storage_commit(e),
            What::Room => self.device_commit(&e.text),
            _ => self.elements_commit(e, on),
        }
    }

    /// Where the panes are named in the bar: each with where its name begins and ends.
    fn dev_panes(&mut self, g: &Geom) -> Vec<(Pane, f32, f32)> {
        let mut x = 12.0 * g.s;
        Pane::ALL
            .into_iter()
            .map(|p| {
                let w = self.fonts.measure(self.ui_font, 12.5 * g.s, p.name());
                let at = (p, x - 8.0 * g.s, x + w + 8.0 * g.s);
                x += w + 22.0 * g.s;
                at
            })
            .collect()
    }

    // ------------------------------------------------------------ input

    /// See whether something the window heard of is for the tools. Answers whether it was.
    pub(super) fn dev_event(&mut self, event: &WindowEvent) -> bool {
        // An open menu lies over the tools and has the keys: nothing is theirs until it has closed.
        if self.menu.is_some() {
            return false;
        }
        if let WindowEvent::KeyboardInput { event, .. } = event {
            return self.dev_keys(&event.logical_key, event.text.as_deref(), event.state == ElementState::Pressed);
        }
        let Some(g) = self.dev_geom() else { return false };
        let s = g.s;
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                let (x, y) = (position.x as f32, position.y as f32);
                let (dragging, picking) = self.tabs[self.active].dev.as_ref().map_or((false, false), |p| (p.dragging, p.picking));
                if dragging {
                    self.cursor = (x, y);
                    let room = (self.canvas.h as f32 - self.chrome()) / s;
                    if let Some(p) = &mut self.tabs[self.active].dev {
                        p.height = ((self.canvas.h as f32 - y) / s).clamp(100.0, (room - 60.0).max(100.0));
                    }
                    self.send_view(self.active);
                    self.redraw();
                    return true;
                }
                let over = y >= g.top - 3.0 * s;
                if !over && !(picking && y >= self.chrome()) {
                    return false;
                }
                self.cursor = (x, y);
                if self.hover == Hit::Page && over {
                    self.tabs[self.active].remote.send(Cmd::Leave);
                }
                if over {
                    (self.hover, self.status) = (Hit::None, None);
                    self.tabs[self.active].link = None;
                } else {
                    // Picking: what is under the pointer is the element in hand.
                    self.hover = Hit::Page;
                    let at = self.on_page();
                    self.dev_ask(Ask::Pick { x: at.0, y: at.1, done: false });
                }
                if let Some(w) = &self.window {
                    w.set_cursor(if !over { CursorIcon::Crosshair } else if (y - g.top).abs() <= 3.0 * s { CursorIcon::NsResize } else { CursorIcon::Default });
                }
                self.redraw();
                true
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } => {
                let (x, y) = self.cursor;
                if y >= g.top - 3.0 * s {
                    if self.editing {
                        self.sync_address();
                    }
                    self.dev_press(g, x, y);
                    self.redraw();
                    return true;
                }
                let below = y >= self.chrome();
                let Some(p) = &mut self.tabs[self.active].dev else { return false };
                p.focus = false;
                if p.picking && below {
                    p.picking = false;
                    let at = self.on_page();
                    self.dev_ask(Ask::Pick { x: at.0, y: at.1, done: true });
                    if let Some(w) = &self.window {
                        w.set_cursor(CursorIcon::Default);
                    }
                    self.redraw();
                    return true;
                }
                false
            }
            WindowEvent::MouseInput { state: ElementState::Released, button: MouseButton::Left, .. } => {
                let Some(p) = &mut self.tabs[self.active].dev else { return false };
                std::mem::take(&mut p.dragging)
            }
            WindowEvent::MouseWheel { delta, .. } if self.cursor.1 >= g.top && !self.mods.control_key() => {
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => -y * 3.0,
                    MouseScrollDelta::PixelDelta(p) => -p.y as f32 / g.line,
                };
                self.dev_scroll(g, self.cursor.0, lines.round() as i64);
                self.redraw();
                true
            }
            _ => false,
        }
    }

    /// Scroll what is under `x` by so many lines.
    fn dev_scroll(&mut self, g: Geom, x: f32, lines: i64) {
        let Some(p) = &mut self.tabs[self.active].dev else { return };
        let by = |v: &mut usize| *v = (*v as i64 + lines).max(0) as usize;
        match p.pane {
            // The console counts from its end.
            Pane::Console => p.back = (p.back as i64 - lines).max(0) as usize,
            Pane::Elements if x < g.side() => by(&mut p.tree_top),
            Pane::Elements => by(&mut p.side_top),
            Pane::Network if p.request.is_some() && x >= g.head() => by(&mut p.head_top),
            Pane::Network => by(&mut p.net_top),
            Pane::Sources if x < g.list() => by(&mut p.shown.list_top),
            Pane::Sources => by(&mut p.text_top),
            Pane::Storage => by(&mut p.kept_top),
            Pane::Timings => by(&mut p.time_top),
        }
    }

    /// The main button went down on the panel.
    fn dev_press(&mut self, g: Geom, x: f32, y: f32) {
        let s = g.s;
        if (y - g.top).abs() <= 3.0 * s {
            if let Some(p) = &mut self.tabs[self.active].dev {
                p.dragging = true;
            }
            return;
        }
        if y < g.body {
            let near = |c: (f32, f32)| (x - c.0).abs() <= 12.0 * s && (y - c.1).abs() <= 12.0 * s;
            let [close, pick, clear] = g.buttons();
            let pane = self.tabs[self.active].dev.as_ref().map(|p| p.pane);
            if near(close) {
                self.toggle_devtools();
            } else if near(pick) {
                self.dev_pick();
            } else if near(clear) && pane == Some(Pane::Console) {
                self.dev_ask(Ask::ClearConsole);
            } else if near(clear) && pane == Some(Pane::Network) {
                if let Some(p) = &mut self.tabs[self.active].dev {
                    p.requests.clear();
                    (p.request, p.net_top) = (None, 0);
                }
            } else if self.device_press(&g, x) {
            } else if let Some((pane, ..)) = self.dev_panes(&g).into_iter().find(|t| x >= t.1 && x < t.2) {
                self.dev_open(pane);
            }
            return;
        }
        // A press elsewhere ends what was being typed into a field, and writes it.
        if let Some(e) = self.tabs[self.active].dev.as_mut().and_then(|p| p.edit.take()) {
            self.edit_done(e, false);
        }
        let Some(p) = &mut self.tabs[self.active].dev else { return };
        p.focus = true;
        match p.pane {
            Pane::Console => self.console_press(g, x, y),
            Pane::Elements => self.elements_press(g, x, y),
            Pane::Network => self.network_press(g, x, y),
            Pane::Sources => self.sources_press(g, x, y),
            Pane::Storage => self.storage_press(g, x, y),
            Pane::Timings => self.timings_press(g, x, y),
        }
    }

    /// The tools have the keyboard.
    pub(super) fn dev_focused(&self) -> bool {
        self.tabs[self.active].dev.as_ref().is_some_and(|p| p.focus)
    }

    /// They are to have it no longer.
    pub(super) fn dev_leave(&mut self, i: usize) {
        if let Some(p) = &mut self.tabs[i].dev {
            p.focus = false;
        }
    }

    /// A key went down (which types `text`) or came up. Answers whether the tools took it.
    pub(super) fn dev_keys(&mut self, key: &Key, text: Option<&str>, pressed: bool) -> bool {
        // A key that went down in the tools does not come up in the page.
        let ours = !self.editing && self.tabs[self.active].dev.as_ref().is_some_and(|p| p.focus);
        if pressed { self.dev_key(key, text) } else { ours }
    }

    /// Whether the tools have the keys, and if so whether there is something to type into.
    pub(super) fn dev_typing(&self) -> Option<bool> {
        let tab = &self.tabs[self.active];
        let p = tab.dev.as_ref().filter(|p| p.focus && !self.editing && tab.find.is_none())?;
        Some(p.edit.is_some() || p.pane == Pane::Console)
    }

    /// A key went down, which types `text`. Answers whether the tools took it.
    fn dev_key(&mut self, key: &Key, text: Option<&str>) -> bool {
        let ctrl = self.mods.control_key() || self.mods.super_key();
        let (shift, alt) = (self.mods.shift_key(), self.mods.alt_key());
        // What works wherever the keys go.
        match key {
            Key::Named(NamedKey::F12) => {
                self.toggle_devtools();
                return true;
            }
            Key::Character(c) if ctrl && shift && c.eq_ignore_ascii_case("i") => {
                self.toggle_devtools();
                return true;
            }
            Key::Character(c) if ctrl && shift && c.eq_ignore_ascii_case("j") => {
                self.dev_open(Pane::Console);
                return true;
            }
            Key::Character(c) if ctrl && shift && c.eq_ignore_ascii_case("c") => {
                self.dev_pick();
                return true;
            }
            _ => {}
        }
        let finding = !self.editing && self.tabs[self.active].find.is_some();
        let Some(g) = self.dev_geom() else { return false };
        let Some(p) = self.tabs[self.active].dev.as_mut() else { return false };
        if p.picking && matches!(key, Key::Named(NamedKey::Escape)) {
            p.picking = false;
            self.redraw();
            return true;
        }
        if !p.focus || self.editing || finding || alt {
            return false;
        }
        let typed: String = text.map(|t| t.chars().filter(|c| !c.is_control()).collect()).unwrap_or_default();
        // Something is being typed into a field of the tools: the keys are its.
        let escape = matches!(key, Key::Named(NamedKey::Escape));
        let (pane, field, hints) = (p.pane, p.edit.is_some(), p.hints.is_some());
        let theirs = if field {
            Some(self.edit_key(key, &typed, ctrl))
        } else if pane == Pane::Console && escape && hints {
            p.hints = None;
            Some(true)
        } else if pane == Pane::Console && !escape {
            Some(self.console_key(&g, key, &typed, ctrl, shift))
        } else if pane == Pane::Elements && !escape {
            Some(self.elements_key(&g, key, &typed, ctrl))
        } else if pane == Pane::Sources && !escape {
            Some(self.sources_key(&g, key, &typed, ctrl, shift))
        } else if pane == Pane::Storage && !escape && !ctrl {
            Some(self.storage_key(&g, key, &typed))
        } else {
            None
        };
        if let Some(took) = theirs {
            if took {
                self.redraw();
            }
            return took;
        }
        let Some(p) = self.tabs[self.active].dev.as_mut() else { return false };
        let took = match (p.pane, key) {
            (_, Key::Named(NamedKey::Escape)) => {
                if p.pane == Pane::Network && p.request.is_some() {
                    p.request = None;
                } else if p.pane == Pane::Elements && p.search.take().is_some() {
                    p.found.clear();
                } else if p.pane == Pane::Sources && p.shown.seek.take().is_some() {
                    p.shown.hits = None;
                    p.source_seek();
                } else {
                    p.focus = false;
                }
                true
            }
            (_, _) if ctrl => false,
            (Pane::Network, Key::Named(NamedKey::ArrowDown | NamedKey::ArrowUp)) => {
                p.net_step(&g, matches!(key, Key::Named(NamedKey::ArrowDown)));
                true
            }
            // Typing while the tools have the keys does not go to the page behind them.
            _ => !typed.is_empty(),
        };
        if took {
            self.redraw();
        }
        took
    }

    // ------------------------------------------------------------ drawing

    /// Draw the panel over the foot of the window.
    pub(super) fn dev_draw(&mut self) {
        let Some(g) = self.dev_geom() else { return };
        let panes = self.dev_panes(&g);
        let Some(mut p) = self.tabs[self.active].dev.take() else { return };
        // What an input method is putting together is in the text only to be drawn.
        let kept = (p.edit.as_ref().map(|e| (e.text.clone(), e.caret)), (p.input.clone(), p.caret));
        match &mut p.edit {
            Some(e) => self.ime_tools(&mut e.text, &mut e.caret),
            None => self.ime_tools(&mut p.input, &mut p.caret),
        }
        let s = g.s;
        let cw = self.fonts.measure(p.mono, SIZE * s, "0").max(1.0);
        let mut pen = Pen { c: &mut self.canvas, fonts: &mut self.fonts, ui: self.ui_font, bold: self.ui_bold, mono: p.mono, s, cw };
        let old = pen.c.set_clip(0.0, g.top, g.w, g.bottom);
        pen.c.fill_rect(0.0, g.top, g.w, g.bottom, Color::WHITE);

        // The bar: the panes by name, and at its end what picks, clears and closes.
        pen.c.fill_rect(0.0, g.top, g.w, g.body, PAPER);
        pen.c.fill_rect(0.0, g.top, g.w, g.top + 1.0, RULE);
        pen.c.fill_rect(0.0, g.body - 1.0, g.w, g.body, RULE);
        for (pane, x0, x1) in panes {
            let on = pane == p.pane;
            let size = 12.5 * s;
            pen.c.text(pen.fonts, if on { pen.bold } else { pen.ui }, size, x0 + 8.0 * s, (g.top + g.body) / 2.0 + size * 0.36, pane.name(), if on { TEXT } else { MUTED }, 0.0);
            if on {
                rrect(pen.c, x0 + 6.0 * s, g.body - 3.0 * s, x1 - 6.0 * s, g.body - 0.5 * s, 1.25 * s, EMBER);
            }
        }
        let [close, pick, clear] = g.buttons();
        cross(pen.c, close.0, close.1, 3.6 * s, 1.5 * s, MUTED);
        // A ring with a dot in it: point at the page to pick an element.
        if p.picking {
            pen.c.fill_circle(pick.0, pick.1, 10.0 * s, EMBER_TINT);
        }
        let ink = if p.picking { EMBER } else { MUTED };
        arc(pen.c, pick.0, pick.1, 5.6 * s, 0.0, 360.0, 1.4 * s, ink);
        pen.c.fill_circle(pick.0, pick.1, 1.9 * s, ink);
        device::draw_device(&mut pen, &g, &p);
        if matches!(p.pane, Pane::Console | Pane::Network) {
            arc(pen.c, clear.0, clear.1, 5.6 * s, 0.0, 360.0, 1.4 * s, MUTED);
            line(pen.c, (clear.0 - 3.8 * s, clear.1 + 3.8 * s), (clear.0 + 3.8 * s, clear.1 - 3.8 * s), 1.4 * s, MUTED);
        }

        match p.pane {
            Pane::Console => console::draw_console(&mut pen, &g, &mut p),
            Pane::Elements => elements::draw_elements(&mut pen, &g, &mut p),
            Pane::Network => network::draw_network(&mut pen, &g, &mut p),
            Pane::Sources => sources::draw_sources(&mut pen, &g, &mut p),
            Pane::Storage => storage::draw_storage(&mut pen, &g, &mut p),
            Pane::Timings => timings::draw_timings(&mut pen, &g, &mut p),
        }
        pen.c.restore_clip(old);
        self.ime_tools_line(cw);
        (p.input, p.caret) = kept.1;
        if let (Some(e), Some(was)) = (&mut p.edit, kept.0) {
            (e.text, e.caret) = was;
        }
        self.tabs[self.active].dev = Some(p);
    }
}

/// A table's columns: each with its name and where it begins; the last runs to `x1`.
fn columns(pen: &mut Pen, y: f32, h: f32, x1: f32, cols: &[(&str, f32)]) {
    pen.c.fill_rect(0.0, y, x1, y + h, PAPER);
    pen.c.fill_rect(0.0, y + h - 1.0, x1, y + h, RULE);
    for (name, x) in cols {
        pen.label(*x, y, name, MUTED, false);
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A window that is not on any screen, with a page in its one tab.
    pub(super) fn window(html: &str) -> App {
        window_of(html, false)
    }

    /// One whose page goes on living, as in a window that is on a screen. The requests a page is shown are those
    /// made for its address, of which no more than its beginning is kept when it is the page itself: so each
    /// test has a page with a title of its own.
    pub(super) fn living(html: &str) -> App {
        window_of(html, true)
    }

    fn window_of(html: &str, live: bool) -> App {
        let text: String = url::form_urlencoded::byte_serialize(html.as_bytes()).collect();
        window_at(Url::parse(&format!("data:text/html,{}", text.replace('+', "%20"))).unwrap(), live)
    }

    /// One at an address, as of a page that is served: such a page keeps things, and its requests are a server's.
    pub(super) fn living_at(url: Url) -> App {
        window_at(url, true)
    }

    /// A little web server (by a name whose cookies no other test looks at) with one page, which answers whatever else it is asked with what was sent to it.
    pub(in crate::shell) fn served(html: &'static str) -> Url {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("localhost:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                std::thread::spawn(move || {
                    let (mut all, mut buf) = (Vec::new(), [0u8; 4096]);
                    let (path, body) = loop {
                        let n = stream.read(&mut buf).unwrap_or(0);
                        all.extend_from_slice(&buf[..n]);
                        let text = String::from_utf8_lossy(&all).to_string();
                        let Some((head, body)) = text.split_once("\r\n\r\n").filter(|_| n > 0) else { return };
                        let long = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse().ok())).unwrap_or(0);
                        if body.len() >= long {
                            break (head.split(' ').nth(1).unwrap_or("/").to_string(), body.to_string());
                        }
                    };
                    let (kind, body) = if path == "/" { ("text/html", html.to_string()) } else { ("application/json\r\nSet-Cookie: seen=1; Max-Age=0", if body.is_empty() { "{}".into() } else { body }) };
                    let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                });
            }
        });
        Url::parse(&format!("http://localhost:{port}/")).unwrap()
    }

    fn window_at(url: Url, live: bool) -> App {
        let mut app = new_app(url.clone(), (900, 618), std::sync::Arc::new(|| {}), live);
        app.canvas = Canvas::new(900, 700);
        app.load(url, true);
        while app.tabs[0].loading.is_some() || app.tabs[0].frame.is_none() {
            let note = app.tabs[0].remote.rx.recv().unwrap();
            app.note(0, note);
        }
        app
    }

    pub(super) fn named(app: &mut App, key: NamedKey) -> bool {
        app.dev_key(&Key::Named(key), None)
    }

    pub(super) fn typed(app: &mut App, text: &str) {
        for c in text.chars() {
            let c = c.to_string();
            assert!(app.dev_key(&Key::Character(c.as_str().into()), Some(&c)), "the console takes what is typed");
        }
    }

    /// Press the main button at a place in the window, as the pointer would.
    pub(super) fn press(app: &mut App, x: f32, y: f32) {
        app.cursor = (x, y);
        let g = app.dev_geom().unwrap();
        assert!(y >= g.top);
        app.dev_press(g, x, y);
    }

    pub(super) fn panel(app: &App) -> &Panel {
        app.tabs[0].dev.as_ref().unwrap()
    }

    #[test]
    fn the_tools_open_under_the_page_and_answer_the_keys_and_the_pointer() {
        crate::devtools::watch_all();
        let mut app = window("<!DOCTYPE html><title>T</title><style>p{color:red}</style><body><div id=d><p id=x>text</p></div><script>console.log('hello')</script>");
        let whole = app.viewport().1;
        assert!(!named(&mut app, NamedKey::Enter), "keys are not the tools' while they are away");
        // F12 shows them: the page has less room, and the console has what the page said.
        assert!(named(&mut app, NamedKey::F12));
        app.dev_wait();
        assert_eq!(app.viewport().1, whole - 300.0);
        assert_eq!(app.tabs[0].frame.as_ref().unwrap().h as f32, whole - 300.0, "the page is painted for the room it has left");
        assert_eq!(panel(&app).messages.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), ["hello"]);
        // What is typed is worked out in the page, and comes back with the arrow.
        typed(&mut app, "docment.title");
        for _ in 0..10 {
            named(&mut app, NamedKey::ArrowLeft);
        }
        typed(&mut app, "u");
        assert_eq!((panel(&app).input.as_str(), panel(&app).caret), ("document.title", 4));
        assert!(named(&mut app, NamedKey::Enter));
        app.dev_wait();
        let said: Vec<(Level, &str)> = panel(&app).messages.iter().skip(1).map(|m| (m.level, m.text.as_str())).collect();
        assert_eq!(said, [(Level::Asked, "document.title"), (Level::Answer, "\"T\"")]);
        assert_eq!(panel(&app).input, "");
        named(&mut app, NamedKey::ArrowUp);
        assert_eq!(panel(&app).input, "document.title");
        named(&mut app, NamedKey::ArrowDown);
        named(&mut app, NamedKey::Backspace);
        assert_eq!(panel(&app).input, "");
        app.render(900, 700);

        // A press on a name in the bar shows that pane.
        let g = app.dev_geom().unwrap();
        let at = |app: &mut App, pane: Pane| app.dev_panes(&g).into_iter().find(|p| p.0 == pane).map(|p| (p.1 + p.2) / 2.0).unwrap();
        let x = at(&mut app, Pane::Elements);
        press(&mut app, x, g.top + 12.0);
        app.dev_wait();
        assert_eq!(panel(&app).pane, Pane::Elements);
        let lines: Vec<String> = panel(&app).rows.iter().map(|r| r.text()).collect();
        assert_eq!(lines, ["<!DOCTYPE html>", "<html>", "<head>…</head>", "<body>", "<div id=\"d\">…</div>", "<script>console.log('hello')</script>", "</body>", "</html>"]);
        // A press on the arrow of a row opens it; one on a row chooses it, and its styles come.
        let row = |app: &App, text: &str| panel(app).rows.iter().position(|r| r.text().starts_with(text)).unwrap();
        let (i, depth) = (row(&app, "<div"), 2.0);
        press(&mut app, 12.0 + depth * 12.0, g.body + (i as f32 + 0.5) * g.line);
        app.dev_wait();
        let i = row(&app, "<p");
        press(&mut app, 300.0, g.body + (i as f32 + 0.5) * g.line);
        app.dev_wait();
        let d = panel(&app).detail.as_ref().unwrap();
        assert_eq!((d.path.as_str(), d.rules.iter().filter(|r| !r.agent).map(|r| r.selector.as_str()).collect::<Vec<_>>()), ("html > body > div#d > p#x", vec!["element.style", "p"]));
        assert!(d.computed.contains(&("color".to_string(), "rgb(255, 0, 0)".to_string())));
        // The arrows move through the tree: up to the element it is in, which Left then closes.
        assert!(named(&mut app, NamedKey::ArrowUp));
        app.dev_wait();
        assert_eq!(panel(&app).detail.as_ref().unwrap().path, "html > body > div#d");
        let lies = panel(&app).detail.as_ref().unwrap().rect.unwrap();
        named(&mut app, NamedKey::ArrowLeft);
        app.dev_wait();
        assert!(!panel(&app).rows.iter().any(|r| r.text().starts_with("<p")));
        // The words over the side choose between the rules and what they come to.
        press(&mut app, g.side() + 90.0, g.body + 1.5 * g.line);
        assert!(panel(&app).computed);
        app.render(900, 700);
        // The page as painted has the chosen element marked.
        let f = app.tabs[0].frame.as_ref().unwrap();
        assert_ne!(f.px[((lies.1 + lies.3) / 2.0) as usize * f.w + 400], 0xFFFF_FFFF, "the div is tinted where it lies");
        assert_eq!(f.px[(lies.3 as usize + 40) * f.w + 400], 0xFFFF_FFFF, "and the page is not where it does not");

        // The requests: the page itself is one, and a press on it shows what is known of it.
        let x = at(&mut app, Pane::Network);
        press(&mut app, x, g.top + 12.0);
        app.dev_wait();
        assert_eq!(panel(&app).requests.len(), 1);
        press(&mut app, 100.0, g.body + 2.5 * g.line);
        assert_eq!(panel(&app).request, Some(0));
        app.render(900, 700);
        assert!(named(&mut app, NamedKey::Escape) && panel(&app).request.is_none());
        // Sources and storage show too.
        for pane in [Pane::Sources, Pane::Storage, Pane::Console] {
            let x = at(&mut app, pane);
            press(&mut app, x, g.top + 12.0);
            app.dev_wait();
            app.render(900, 700);
        }
        assert_eq!(panel(&app).sources, ["(inline style 1)", "(inline script 1)"]);
        assert_eq!(panel(&app).text, ["p{color:red}"]);
        // The cross clears nothing but closes: the page has its room back.
        let [close, ..] = g.buttons();
        press(&mut app, close.0, close.1);
        assert!(app.tabs[0].dev.is_none());
        assert_eq!(app.viewport().1, whole);
    }
    #[test]
    fn an_open_menu_is_answered_before_the_tools_under_it() {
        use winit::event::DeviceId;
        let mut app = window("<!DOCTYPE html><body><p>text</p>");
        assert!(named(&mut app, NamedKey::F12));
        app.dev_wait();
        let g = app.dev_geom().unwrap();
        let moved = |x: f32, y: f32| WindowEvent::CursorMoved { device_id: DeviceId::dummy(), position: (x as f64, y as f64).into() };
        let pressed = WindowEvent::MouseInput { device_id: DeviceId::dummy(), state: ElementState::Pressed, button: MouseButton::Left };
        // Over the tools with no menu open, the pointer is theirs.
        assert!(app.dev_event(&moved(100.0, g.top + 40.0)));
        // A menu opened low on the page hangs down over the tools: its entries there are the menu's.
        let rows = crate::menu::context(&app.state(), false);
        app.open_at(rows, (100.0, g.top - 20.0), true);
        let p = app.panel().unwrap();
        let reload = app.menu.as_ref().unwrap().rows.iter().position(|r| *r == Some(crate::menu::Act::Reload)).unwrap();
        let (x, y) = ((p.x0 + p.x1) / 2.0, (p.rows[reload].0 + p.rows[reload].1) / 2.0);
        assert!(y > g.top, "the entry lies over the tools");
        assert!(!app.dev_event(&moved(x, y)), "the tools took the pointer from an open menu");
        app.cursor = (x, y);
        assert!(!app.dev_event(&pressed), "the tools took a press on a menu entry");
        assert_eq!(app.menu_press(MouseButton::Left), Some(crate::menu::Act::Reload));
        assert!(app.menu.is_none() && app.tabs[0].dev.is_some());
        // With the menu gone they have the pointer again.
        assert!(app.dev_event(&moved(100.0, g.top + 40.0)));
    }
    #[test]
    fn the_list_of_requests_does_not_grow_without_end() {
        let mut app = window("<!DOCTYPE html><body><p>text</p>");
        assert!(named(&mut app, NamedKey::F12));
        app.dev_wait();
        let request = |seq: u64| {
            let r = crate::devtools::Request { seq, page: None, url: format!("https://example.com/poll?{seq}"), method: "GET".into(), status: 200, content_type: String::new(), size: 0, ms: 1.0, at: seq as f64, wait: 0.5, sent: Vec::new(), got: Vec::new(), body: None, error: None, cached: false, still_good: false };
            std::sync::Arc::new(r)
        };
        // A page that asks for something every second, left open with its tools for a day.
        app.dev_note(0, Tell::Requests { reset: true, more: (0..3000).map(request).collect() });
        app.tabs[0].dev.as_mut().unwrap().request = Some(2990);
        app.dev_note(0, Tell::Requests { reset: false, more: (3000..9000).map(request).collect() });
        let p = panel(&app);
        assert_eq!((p.requests.len(), p.requests[0].seq, p.requests.last().unwrap().seq), (4000, 5000, 8999));
        assert_eq!(p.request, None, "the request in hand went with the oldest");
        app.tabs[0].dev.as_mut().unwrap().request = Some(3999);
        app.dev_note(0, Tell::Requests { reset: false, more: vec![request(9000)] });
        assert_eq!(panel(&app).request, Some(3998), "the request in hand is still the same one");
    }

    /// Ask the page something, as the console's line would, and answer with what it said.
    pub(super) fn asked(app: &mut App, code: &str) -> String {
        app.dev_ask(Ask::Eval(code.into()));
        app.dev_wait();
        panel(app).messages.last().unwrap().text.clone()
    }

    /// A key with Ctrl held.
    pub(super) fn with_ctrl(app: &mut App, key: Key) -> bool {
        app.mods = ModifiersState::CONTROL;
        let took = app.dev_key(&key, None);
        app.mods = ModifiersState::empty();
        took
    }

    /// Go to another page, and wait until it is there.
    pub(super) fn go(app: &mut App, html: &str) {
        let text: String = url::form_urlencoded::byte_serialize(html.as_bytes()).collect();
        let url = Url::parse(&format!("data:text/html,{}", text.replace('+', "%20"))).unwrap();
        app.load(url, true);
        while app.tabs[0].loading.is_some() {
            let note = app.tabs[0].remote.rx.recv().unwrap();
            app.note(0, note);
        }
        app.dev_wait();
    }

    pub(super) fn moved(app: &mut App, x: f32, y: f32) -> bool {
        app.dev_event(&WindowEvent::CursorMoved { device_id: winit::event::DeviceId::dummy(), position: winit::dpi::PhysicalPosition::new(x as f64, y as f64) })
    }

    pub(super) fn button(app: &mut App, state: ElementState) -> bool {
        app.dev_event(&WindowEvent::MouseInput { device_id: winit::event::DeviceId::dummy(), state, button: MouseButton::Left })
    }

    pub(super) fn wheel(app: &mut App, delta: MouseScrollDelta) -> bool {
        app.dev_event(&WindowEvent::MouseWheel { device_id: winit::event::DeviceId::dummy(), delta, phase: winit::event::TouchPhase::Moved })
    }

    /// Press a letter with Ctrl and Shift held.
    pub(super) fn chord(app: &mut App, letter: &str) -> bool {
        app.mods = ModifiersState::CONTROL | ModifiersState::SHIFT;
        let took = app.dev_keys(&Key::Character(letter.into()), None, true);
        app.mods = ModifiersState::empty();
        took
    }

    pub(super) fn show(app: &mut App, pane: Pane) -> Geom {
        let g = app.dev_geom().unwrap();
        let x = app.dev_panes(&g).into_iter().find(|p| p.0 == pane).map(|p| (p.1 + p.2) / 2.0).unwrap();
        press(app, x, g.top + 12.0);
        app.dev_wait();
        assert_eq!(panel(app).pane, pane);
        g
    }

    pub(super) const PAGE: &str = "<!DOCTYPE html><title>T</title><style>p{color:red}</style><body style='margin:0'><div id=d><p id=x style='margin:0'>text</p><span id=s>more <b>bold</b></span></div>\
        <script>console.log('one'); console.warn('two')</script><script>var a = 1;\nvar b = 2;\nvar c = 3;</script>";

    #[test]
    fn keys_call_the_tools_and_the_pointer_picks_an_element_from_the_page() {
        crate::devtools::watch_all();
        let mut app = living(&PAGE.replace("<title>T<", "<title>Pick<"));
        let letter = |app: &mut App, down: bool| app.dev_keys(&Key::Character("a".into()), Some("a"), down);
        assert!(!letter(&mut app, true) && !letter(&mut app, false), "the page's own");
        // Ctrl+Shift+J shows the console, and the keys are its.
        assert!(chord(&mut app, "J"));
        app.dev_wait();
        assert_eq!((panel(&app).pane, panel(&app).focus), (Pane::Console, true));
        assert_eq!(panel(&app).messages.iter().map(|m| (m.level, m.text.as_str())).collect::<Vec<_>>(), [(Level::Log, "one"), (Level::Warn, "two")]);
        assert!(letter(&mut app, true) && letter(&mut app, false), "a key that went down in the tools does not come up in the page");
        assert_eq!(panel(&app).input, "a");
        // While the address is being typed the keys are the address field's.
        app.editing = true;
        assert!(!letter(&mut app, true) && !letter(&mut app, false));
        app.editing = false;
        // With Alt held they are the menus'; with Ctrl, the window's.
        app.mods = ModifiersState::ALT;
        assert!(!letter(&mut app, true));
        app.mods = ModifiersState::CONTROL;
        assert!(!letter(&mut app, true));
        app.mods = ModifiersState::empty();
        assert_eq!(panel(&app).input, "a");
        // Ctrl+Shift+I puts them away, and shows them again.
        assert!(chord(&mut app, "i"));
        assert!(app.tabs[0].dev.is_none());
        assert!(chord(&mut app, "I"));
        assert_eq!(panel(&app).pane, Pane::Console);
        assert_eq!(panel(&app).input, "", "what was half typed went with them");

        // Ctrl+Shift+C is for picking an element: the pointer over the page chooses, a press settles it.
        assert!(chord(&mut app, "c"));
        assert_eq!((panel(&app).pane, panel(&app).picking), (Pane::Elements, true));
        let top = app.chrome();
        assert!(moved(&mut app, 10.0, top + 8.0));
        assert_eq!(app.hover, Hit::Page);
        app.dev_wait();
        assert_eq!(panel(&app).detail.as_ref().unwrap().path, "html > body > div#d > p#x");
        assert!(panel(&app).picking, "still choosing");
        assert!(moved(&mut app, 60.0, top + 28.0));
        app.dev_wait();
        assert_eq!(panel(&app).detail.as_ref().unwrap().path, "html > body > div#d > span#s > b");
        assert!(button(&mut app, ElementState::Pressed), "the press is not the page's: nothing is clicked");
        assert!(!button(&mut app, ElementState::Released));
        app.dev_wait();
        assert!(!panel(&app).picking);
        assert_eq!(panel(&app).detail.as_ref().unwrap().path, "html > body > div#d > span#s > b");
        // The tree has opened as far as what was picked.
        let lines: Vec<String> = panel(&app).rows.iter().map(|r| r.text()).collect();
        assert!(lines.contains(&"<b>bold</b>".to_string()), "{lines:?}");
        // Now that nothing is being picked the pointer over the page is the page's again, and so is a press there.
        assert!(!moved(&mut app, 10.0, top + 8.0));
        assert!(!button(&mut app, ElementState::Pressed));
        assert!(!panel(&app).focus, "and the keys go where the press went");
        assert!(!letter(&mut app, true));
        // Escape gives up picking, and after that leaves the tools.
        chord(&mut app, "C");
        assert!(panel(&app).picking);
        assert!(named(&mut app, NamedKey::Escape));
        assert!(!panel(&app).picking);
        assert!(!named(&mut app, NamedKey::Escape), "the keys are still the page's");
        let g = app.dev_geom().unwrap();
        press(&mut app, 100.0, g.body + 100.0);
        assert!(panel(&app).focus);
        assert!(named(&mut app, NamedKey::Escape));
        assert!(!panel(&app).focus);
        assert!(!named(&mut app, NamedKey::Escape));
        // The button in the bar picks too.
        let g = app.dev_geom().unwrap();
        let [_, pick, _] = g.buttons();
        press(&mut app, pick.0, pick.1);
        assert!(panel(&app).picking);
        press(&mut app, pick.0, pick.1);
        assert!(!panel(&app).picking);
    }

    #[test]
    fn the_tools_are_made_taller_and_shorter_and_scrolled_with_the_pointer() {
        crate::devtools::watch_all();
        let mut app = living(&PAGE.replace("<title>T<", "<title>Size<"));
        let whole = app.viewport().1;
        assert!(!moved(&mut app, 400.0, 650.0) && !wheel(&mut app, MouseScrollDelta::LineDelta(0.0, -1.0)), "nothing there yet");
        named(&mut app, NamedKey::F12);
        app.dev_wait();
        let g = app.dev_geom().unwrap();
        assert_eq!((g.top, g.bottom, g.rows), (400.0, 700.0, ((300.0 - BAR) / LINE) as usize));
        // The edge between the page and the tools is taken hold of and moved.
        assert!(moved(&mut app, 400.0, g.top + 1.0));
        assert!(button(&mut app, ElementState::Pressed));
        assert!(panel(&app).dragging);
        assert!(moved(&mut app, 400.0, 300.0));
        assert_eq!((app.dev_h(), app.viewport().1), (400.0, whole - 400.0));
        assert!(moved(&mut app, 400.0, 0.0));
        assert_eq!(app.viewport().1, 60.0, "the page keeps a little room");
        assert!(moved(&mut app, 400.0, 690.0));
        assert_eq!(app.dev_h(), 100.0, "and so do the tools");
        assert!(moved(&mut app, 400.0, 450.0));
        assert!(button(&mut app, ElementState::Released));
        assert!(!panel(&app).dragging);
        assert!(!button(&mut app, ElementState::Released), "a button let go that the tools did not have");
        assert!(!moved(&mut app, 400.0, 300.0), "the pointer over the page is the page's");
        assert_eq!(app.dev_h(), 250.0);
        let g = app.dev_geom().unwrap();
        assert_eq!(g.top, 450.0);

        // The wheel moves what the pointer is over. The console counts back from its last line.
        let line = |lines: f32| MouseScrollDelta::LineDelta(0.0, lines);
        assert!(moved(&mut app, 100.0, 600.0));
        assert!(wheel(&mut app, line(1.0)));
        assert_eq!(panel(&app).back, 3);
        assert!(wheel(&mut app, MouseScrollDelta::PixelDelta(winit::dpi::PhysicalPosition::new(0.0, (g.line * 2.0) as f64))));
        assert_eq!(panel(&app).back, 5);
        wheel(&mut app, line(-4.0));
        assert_eq!(panel(&app).back, 0);
        // With Ctrl held the wheel is for the size of the page.
        app.mods = ModifiersState::CONTROL;
        assert!(!wheel(&mut app, line(1.0)));
        app.mods = ModifiersState::empty();
        // Over the page it is the page's.
        app.cursor = (100.0, 300.0);
        assert!(!wheel(&mut app, line(1.0)));

        let g = show(&mut app, Pane::Elements);
        app.cursor = (g.side() - 10.0, 600.0);
        wheel(&mut app, line(-1.0));
        assert_eq!((panel(&app).tree_top, panel(&app).side_top), (3, 0));
        app.cursor = (g.side() + 10.0, 600.0);
        wheel(&mut app, line(-2.0));
        wheel(&mut app, line(1.0));
        assert_eq!((panel(&app).tree_top, panel(&app).side_top), (3, 3));
        // Choosing between the rules and what they come to starts the side from its top.
        press(&mut app, g.side() + 20.0, g.body + 1.5 * g.line);
        assert_eq!((panel(&app).side_top, panel(&app).computed), (0, false));
        // Drawn, nothing is scrolled further than there is something to show.
        app.render(900, 700);
        assert_eq!(panel(&app).tree_top, 0);

        show(&mut app, Pane::Network);
        app.cursor = (g.w - 10.0, 600.0);
        wheel(&mut app, line(-1.0));
        assert_eq!((panel(&app).net_top, panel(&app).head_top), (3, 0), "one list, as wide as the window");
        press(&mut app, 100.0, g.body + 2.5 * g.line);
        assert_eq!(panel(&app).request, None, "a press under the last request chooses none");
        wheel(&mut app, line(1.0));
        press(&mut app, 100.0, g.body + 2.5 * g.line);
        assert_eq!(panel(&app).request, Some(0));
        app.cursor = (g.w - 10.0, 600.0);
        wheel(&mut app, line(-1.0));
        assert_eq!((panel(&app).net_top, panel(&app).head_top), (0, 3), "beside the list, what is known of the request");
        app.cursor = (g.head() - 10.0, 600.0);
        wheel(&mut app, line(-1.0));
        assert_eq!((panel(&app).net_top, panel(&app).head_top), (3, 3));
        wheel(&mut app, line(1.0));
        app.render(900, 700);
        // The cross at its corner puts it away; so does a second press on the request.
        press(&mut app, g.w - 14.0, g.body + 1.5 * g.line);
        assert_eq!(panel(&app).request, None);
        press(&mut app, 100.0, g.body + 2.5 * g.line);
        assert_eq!(panel(&app).request, Some(0));
        press(&mut app, 100.0, g.body + 2.5 * g.line);
        assert_eq!(panel(&app).request, None);

        show(&mut app, Pane::Sources);
        app.cursor = (g.list() - 10.0, 600.0);
        wheel(&mut app, line(-1.0));
        assert_eq!(panel(&app).text_top, 0, "the list of sources stays");
        app.cursor = (g.list() + 10.0, 600.0);
        wheel(&mut app, line(-1.0));
        assert_eq!(panel(&app).text_top, 3);
        app.render(900, 700);
        show(&mut app, Pane::Storage);
        wheel(&mut app, line(-1.0));
        assert_eq!(panel(&app).kept_top, 3);
        app.render(900, 700);
    }

    #[test]
    fn the_console_is_typed_in_and_remembers_what_was_asked() {
        crate::devtools::watch_all();
        let mut app = living(&PAGE.replace("<title>T<", "<title>Say<"));
        chord(&mut app, "j");
        app.dev_wait();
        let line = |app: &App| (panel(app).input.clone(), panel(app).caret);
        typed(&mut app, "bcd");
        named(&mut app, NamedKey::Home);
        typed(&mut app, "a");
        assert_eq!(line(&app), ("abcd".into(), 1));
        named(&mut app, NamedKey::Delete);
        assert_eq!(line(&app), ("acd".into(), 1));
        named(&mut app, NamedKey::End);
        named(&mut app, NamedKey::Delete);
        named(&mut app, NamedKey::ArrowRight);
        assert_eq!(line(&app), ("acd".into(), 3));
        // Letters of more than one byte are one place each.
        typed(&mut app, "\u{e9}\u{4e2d}");
        named(&mut app, NamedKey::ArrowLeft);
        named(&mut app, NamedKey::Backspace);
        assert_eq!(line(&app), ("acd\u{4e2d}".into(), 3));
        named(&mut app, NamedKey::Home);
        named(&mut app, NamedKey::Backspace);
        named(&mut app, NamedKey::ArrowLeft);
        assert_eq!(line(&app), ("acd\u{4e2d}".into(), 0));
        // The space bar types a space; keys that type nothing are not taken.
        assert!(app.dev_key(&Key::Named(NamedKey::Space), Some(" ")));
        assert_eq!(line(&app), (" acd\u{4e2d}".into(), 1));
        assert!(!named(&mut app, NamedKey::F5) && !named(&mut app, NamedKey::Tab));
        while !panel(&app).input.is_empty() {
            named(&mut app, NamedKey::Delete);
            named(&mut app, NamedKey::Backspace);
        }

        // Looking back through what was said, and returning to its end by typing.
        let page = app.dev_geom().unwrap().rows - 2;
        named(&mut app, NamedKey::PageUp);
        named(&mut app, NamedKey::PageUp);
        assert_eq!(panel(&app).back, 2 * page);
        named(&mut app, NamedKey::PageDown);
        assert_eq!(panel(&app).back, page);
        typed(&mut app, " ");
        assert_eq!(panel(&app).back, 0);
        // Nothing but spaces asks nothing.
        named(&mut app, NamedKey::Enter);
        app.dev_wait();
        assert_eq!((panel(&app).messages.len(), panel(&app).history.len(), line(&app)), (2, 0, (String::new(), 0)));

        for code in ["a + b", "a + b", "nothing.at.all", "c"] {
            typed(&mut app, code);
            named(&mut app, NamedKey::Enter);
        }
        app.dev_wait();
        let said: Vec<(Level, String)> = panel(&app).messages.iter().skip(2).map(|m| (m.level, m.text.clone())).collect();
        assert_eq!(said[..4], [(Level::Asked, "a + b".into()), (Level::Answer, "3".into()), (Level::Asked, "a + b".into()), (Level::Answer, "3".into())]);
        assert_eq!((said[4].clone(), said[5].0), ((Level::Asked, "nothing.at.all".into()), Level::Error));
        assert!(said[5].1.contains("nothing"), "{}", said[5].1);
        assert_eq!(said[6..], [(Level::Asked, "c".into()), (Level::Answer, "3".into())]);
        assert_eq!(panel(&app).history, ["a + b", "nothing.at.all", "c"], "the same thing asked twice running is remembered once");
        let recall = |app: &mut App, key: NamedKey| {
            named(app, key);
            line(app).0
        };
        assert_eq!(recall(&mut app, NamedKey::ArrowDown), "");
        assert_eq!(recall(&mut app, NamedKey::ArrowUp), "c");
        assert_eq!(recall(&mut app, NamedKey::ArrowUp), "nothing.at.all");
        assert_eq!(line(&app).1, 14, "ready to be added to");
        assert_eq!(recall(&mut app, NamedKey::ArrowUp), "a + b");
        assert_eq!(recall(&mut app, NamedKey::ArrowUp), "a + b");
        assert_eq!(recall(&mut app, NamedKey::ArrowDown), "nothing.at.all");
        assert_eq!(recall(&mut app, NamedKey::ArrowDown), "c");
        assert_eq!(recall(&mut app, NamedKey::ArrowDown), "");
        app.render(900, 700);

        // The button in the bar clears what was said, in the window and in the page's own record.
        let g = app.dev_geom().unwrap();
        let [_, _, clear] = g.buttons();
        press(&mut app, clear.0, clear.1);
        app.dev_wait();
        assert!(panel(&app).messages.is_empty());
        typed(&mut app, "1");
        named(&mut app, NamedKey::Enter);
        app.dev_wait();
        assert_eq!(panel(&app).messages.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), ["1", "1"]);
        // Only the last two thousand things said are kept.
        let more: Vec<Message> = (0..2500).map(|i| Message::new(Level::Log, i.to_string())).collect();
        app.dev_note(0, Tell::Console { reset: false, more });
        assert_eq!((panel(&app).messages.len(), panel(&app).messages[0].text.as_str(), panel(&app).messages[1999].text.as_str()), (2000, "500", "2499"));
        app.render(900, 700);
        app.dev_note(0, Tell::Console { reset: true, more: Vec::new() });
        assert!(panel(&app).messages.is_empty());
    }

    #[test]
    fn the_arrows_walk_the_tree_the_requests_and_the_sources() {
        crate::devtools::watch_all();
        let mut app = living(PAGE);
        named(&mut app, NamedKey::F12);
        let g = show(&mut app, Pane::Elements);
        let chosen = |app: &App| panel(app).row_of_selected().map(|i| panel(app).rows[i].text());
        let go = |app: &mut App, key: NamedKey| {
            assert!(named(app, key));
            app.dev_wait();
            chosen(app)
        };
        assert_eq!(chosen(&app), None);
        assert_eq!(go(&mut app, NamedKey::ArrowLeft), None);
        assert_eq!(go(&mut app, NamedKey::ArrowRight), None);
        assert_eq!(go(&mut app, NamedKey::ArrowDown).as_deref(), Some("<!DOCTYPE html>"));
        assert_eq!(go(&mut app, NamedKey::ArrowUp).as_deref(), Some("<!DOCTYPE html>"), "nothing is above the first");
        assert_eq!(go(&mut app, NamedKey::ArrowDown).as_deref(), Some("<html>"));
        assert_eq!(go(&mut app, NamedKey::ArrowDown).as_deref(), Some("<head>\u{2026}</head>"));
        // Right opens what is closed, and then goes in; Left goes out, and then closes.
        assert_eq!(go(&mut app, NamedKey::ArrowRight).as_deref(), Some("<head>"));
        assert_eq!(go(&mut app, NamedKey::ArrowRight).as_deref(), Some("<title>T</title>"));
        assert_eq!(go(&mut app, NamedKey::ArrowRight).as_deref(), Some("<style>p{color:red}</style>"));
        // Down from the last thing in an element passes the line that closes it.
        assert_eq!(go(&mut app, NamedKey::ArrowDown).as_deref(), Some("<body style=\"margin:0\">"));
        assert_eq!(go(&mut app, NamedKey::ArrowUp).as_deref(), Some("<style>p{color:red}</style>"));
        assert_eq!(go(&mut app, NamedKey::ArrowLeft).as_deref(), Some("<head>"));
        assert_eq!(go(&mut app, NamedKey::ArrowLeft).as_deref(), Some("<head>\u{2026}</head>"));
        assert_eq!(go(&mut app, NamedKey::ArrowLeft).as_deref(), Some("<html>"));
        assert!(!named(&mut app, NamedKey::Home));
        // Under the tree is a line for the way down to the element in hand.
        let page = g.rows - 3;
        named(&mut app, NamedKey::PageDown);
        named(&mut app, NamedKey::PageDown);
        named(&mut app, NamedKey::PageUp);
        assert_eq!(panel(&app).tree_top, page);
        named(&mut app, NamedKey::PageUp);
        named(&mut app, NamedKey::PageUp);
        assert_eq!(panel(&app).tree_top, 0);

        // Two presses on a row, one soon after the other, open it; with Alt, a press on its arrow opens all that is in it.
        let row = |app: &App, text: &str| panel(app).rows.iter().position(|r| r.text().starts_with(text)).unwrap();
        let i = row(&app, "<div");
        for _ in 0..2 {
            press(&mut app, 400.0, g.body + (i as f32 + 0.5) * g.line);
        }
        app.dev_wait();
        assert_eq!(chosen(&app).as_deref(), Some("<div id=\"d\">"));
        assert_eq!(panel(&app).rows[row(&app, "<span")].text(), "<span id=\"s\">\u{2026}</span>");
        // And one more closes it again.
        press(&mut app, 400.0, g.body + (i as f32 + 0.5) * g.line);
        app.dev_wait();
        assert_eq!(panel(&app).rows[row(&app, "<div")].text(), "<div id=\"d\">\u{2026}</div>");
        app.mods = ModifiersState::ALT;
        press(&mut app, 12.0 + 2.0 * 12.0, g.body + (i as f32 + 0.5) * g.line);
        app.mods = ModifiersState::empty();
        app.dev_wait();
        let lines: Vec<String> = panel(&app).rows.iter().map(|r| r.text()).collect();
        let from = row(&app, "<div");
        assert_eq!(lines[from..from + 7], ["<div id=\"d\">", "<p id=\"x\" style=\"margin:0\">text</p>", "<span id=\"s\">", "\"more\"", "<b>bold</b>", "</span>", "</div>"]);
        // A press on the line that closes an element chooses the element.
        press(&mut app, 400.0, g.body + (from as f32 + 5.5) * g.line);
        app.dev_wait();
        assert_eq!(chosen(&app).as_deref(), Some("<span id=\"s\">"));
        app.render(900, 700);

        // The requests: the arrows choose among them, and Escape lets go.
        show(&mut app, Pane::Network);
        assert_eq!(panel(&app).requests.len(), 1);
        for (key, at) in [(NamedKey::ArrowDown, 0), (NamedKey::ArrowDown, 0), (NamedKey::ArrowUp, 0)] {
            assert!(named(&mut app, key));
            assert_eq!(panel(&app).request, Some(at));
        }
        assert!(named(&mut app, NamedKey::Escape));
        assert_eq!((panel(&app).request, panel(&app).focus), (None, true));
        assert!(named(&mut app, NamedKey::ArrowUp));
        assert_eq!(panel(&app).request, Some(0));
        // A letter is not typed into the page while the tools have the keys.
        assert!(app.dev_key(&Key::Character("x".into()), Some("x")));
        assert!(!named(&mut app, NamedKey::PageDown));

        // The sources: the first is shown, and the arrows and the pointer show the others.
        show(&mut app, Pane::Sources);
        assert_eq!(panel(&app).sources, ["(inline style 1)", "(inline script 1)", "(inline script 2)"]);
        // The window asks for the first once it has the list.
        app.dev_wait();
        assert_eq!((panel(&app).source, panel(&app).text.clone()), (Some(0), vec!["p{color:red}".to_string()]));
        assert!(named(&mut app, NamedKey::ArrowUp));
        assert!(named(&mut app, NamedKey::ArrowDown));
        app.dev_wait();
        assert_eq!((panel(&app).source, panel(&app).text.clone()), (Some(1), vec!["console.log('one'); console.warn('two')".to_string()]));
        press(&mut app, 20.0, g.body + 2.5 * g.line);
        app.dev_wait();
        assert_eq!((panel(&app).source, panel(&app).text.clone()), (Some(2), ["var a = 1;", "var b = 2;", "var c = 3;"].map(str::to_string).to_vec()));
        assert!(named(&mut app, NamedKey::ArrowDown));
        app.dev_wait();
        assert_eq!(panel(&app).source, Some(2), "there is none after the last");
        press(&mut app, 20.0, g.body + 5.5 * g.line);
        named(&mut app, NamedKey::PageDown);
        assert_eq!(panel(&app).text_top, page + 1, "there is only one line over the text");
        named(&mut app, NamedKey::PageUp);
        named(&mut app, NamedKey::PageUp);
        assert_eq!(panel(&app).text_top, 0);
        named(&mut app, NamedKey::ArrowUp);
        app.dev_wait();
        assert_eq!(panel(&app).source, Some(1));
        app.render(900, 700);
        // Storage has nothing for the keys, but a letter still does not reach the page.
        show(&mut app, Pane::Storage);
        assert!(!named(&mut app, NamedKey::ArrowDown));
        assert!(app.dev_key(&Key::Character("x".into()), Some("x")));
    }
}
