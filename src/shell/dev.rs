//! The developer tools as the window shows them: a panel docked under the page, with a console,
//! the document as a tree, the requests of the page, its sources and what it keeps.
//!
//! What is shown comes from the tab's page thread (see `crate::devtools`), asked for with
//! `Cmd::Dev` and told with `Note::Dev`. A tab whose tools were never opened has no panel.

use super::*;
use crate::devtools::{Ask, Detail, Kept, Level, Message, Pane, Request, Row, Tell, Tint};
use crate::dom::NodeId;
use std::sync::Arc;

mod field;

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
    input: String,
    /// Where in the input typing goes, in characters.
    caret: usize,
    history: Vec<String>,
    recall: Option<usize>,
    /// How many lines the console is scrolled back from its end.
    back: usize,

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

    sources: Vec<String>,
    source: Option<usize>,
    text: Vec<String>,
    text_top: usize,

    kept: Vec<Kept>,
    kept_top: usize,
}

impl Panel {
    fn new(mono: usize) -> Panel {
        Panel {
            pane: Pane::Console, height: 300.0, focus: false, dragging: false, picking: false, synced: false, mono,
            messages: Vec::new(), input: String::new(), caret: 0, history: Vec::new(), recall: None, back: 0,
            rows: Vec::new(), tree_top: 0, selected: None, reveal: false, detail: None, computed: false, side_top: 0, last_click: None,
            requests: Vec::new(), net_top: 0, request: None, head_top: 0,
            sources: Vec::new(), source: None, text: Vec::new(), text_top: 0,
            kept: Vec::new(), kept_top: 0,
        }
    }

    fn byte_at(&self, chars: usize) -> usize {
        self.input.char_indices().nth(chars).map_or(self.input.len(), |c| c.0)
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

/// The console as lines: which message each is of, and whether it is that message's first.
fn console_lines(messages: &[Message], cols: usize) -> Vec<(usize, String, bool)> {
    let mut out = Vec::new();
    let mut lines = Vec::new();
    for (i, m) in messages.iter().enumerate() {
        lines.clear();
        wrap(&m.text, cols, 300, &mut lines);
        out.extend(lines.drain(..).enumerate().map(|(k, l)| (i, l, k == 0)));
    }
    out
}

/// What is known of a request, as lines: a heading, or a name and a value.
fn request_lines(r: &Request, cols: usize) -> Vec<(bool, String, String)> {
    let mut out = Vec::new();
    let head = |out: &mut Vec<(bool, String, String)>, t: &str| out.push((true, t.to_string(), String::new()));
    let pair = |out: &mut Vec<(bool, String, String)>, k: &str, v: &str| {
        let mut lines = Vec::new();
        wrap(v, cols.saturating_sub(k.chars().count() + 2), 40, &mut lines);
        for (i, l) in lines.into_iter().enumerate() {
            out.push((false, if i == 0 { k.to_string() } else { String::new() }, l));
        }
    };
    head(&mut out, "General");
    pair(&mut out, "address", &r.url);
    pair(&mut out, "method", &r.method);
    pair(&mut out, "status", &format!("{}{}", r.status_text(), if r.cached { " (from the cache)" } else { "" }));
    if let Some(e) = &r.error {
        pair(&mut out, "error", e);
    }
    pair(&mut out, "type", if r.content_type.is_empty() { "-" } else { &r.content_type });
    pair(&mut out, "size", &crate::devtools::size_text(r.size));
    pair(&mut out, "time", &crate::devtools::time_text(r.ms));
    if let Some(p) = &r.page {
        pair(&mut out, "asked by", p);
    }
    head(&mut out, "Response headers");
    if r.got.is_empty() {
        pair(&mut out, "", "(none)");
    }
    for (k, v) in &r.got {
        pair(&mut out, k, v);
    }
    head(&mut out, "Request headers");
    if r.sent.is_empty() {
        pair(&mut out, "", if r.cached { "(not sent: the cache had the answer)" } else { "(none)" });
    }
    for (k, v) in &r.sent {
        pair(&mut out, &k.to_ascii_lowercase(), v);
    }
    out
}

/// What the side of the elements pane says, as lines.
enum Side {
    Head(String, String),
    Decl(String, String, bool),
    Plain(String),
    Gap,
}

fn side_lines(d: &Detail, computed: bool) -> Vec<Side> {
    let mut out = Vec::new();
    if computed {
        out.extend(d.computed.iter().map(|(k, v)| Side::Decl(k.clone(), v.clone(), false)));
        if d.computed.is_empty() {
            out.push(Side::Plain("Only elements have a style.".into()));
        }
        return out;
    }
    for r in &d.rules {
        out.push(Side::Head(format!("{} {{", r.selector), r.from.clone()));
        out.extend(r.decls.iter().map(|d| Side::Decl(d.name.clone(), d.value.clone(), d.over)));
        out.push(Side::Plain("}".into()));
        out.push(Side::Gap);
    }
    if d.rules.is_empty() {
        out.push(Side::Plain("No rule of the page speaks of this.".into()));
    }
    out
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
                if reset {
                    p.messages.clear();
                }
                p.messages.extend(more);
                if p.messages.len() > 2000 {
                    let over = p.messages.len() - 2000;
                    p.messages.drain(..over);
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
                if reset {
                    p.requests.clear();
                    (p.request, p.net_top, p.head_top) = (None, 0, 0);
                }
                p.requests.extend(more);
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
                (p.source, p.text_top) = (None, 0);
                p.text.clear();
                if !p.sources.is_empty() {
                    self.tabs[i].remote.send(Cmd::Dev(Ask::Source(0)));
                }
            }
            Tell::Source(at, text) => {
                (p.source, p.text_top) = (Some(at), 0);
                p.text = text.split('\n').map(|l| l.trim_end_matches('\r').to_string()).collect();
            }
            Tell::Storage(kept) => p.kept = kept,
            Tell::Picked => p.picking = false,
            Tell::Synced => p.synced = true,
            _ => {}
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
            Pane::Sources if x < g.list() => {}
            Pane::Sources => by(&mut p.text_top),
            Pane::Storage => by(&mut p.kept_top),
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
            if near(close) {
                self.toggle_devtools();
            } else if near(pick) {
                self.dev_pick();
            } else if near(clear) && self.tabs[self.active].dev.as_ref().is_some_and(|p| p.pane == Pane::Console) {
                self.dev_ask(Ask::ClearConsole);
            } else if let Some((pane, ..)) = self.dev_panes(&g).into_iter().find(|t| x >= t.1 && x < t.2) {
                self.dev_open(pane);
            }
            return;
        }
        let remote_ask = |app: &App, ask: Ask| app.dev_ask(ask);
        let Some(p) = &mut self.tabs[self.active].dev else { return };
        p.focus = true;
        let row = g.row_at(y, g.body).unwrap_or(0);
        let mut asks = Vec::new();
        match p.pane {
            Pane::Console => {}
            Pane::Elements if x < g.side() => {
                let at = p.tree_top + row;
                if let Some(r) = p.rows.get(at) {
                    let arrow = 6.0 * s + r.depth as f32 * 12.0 * s;
                    let now = std::time::Instant::now();
                    let twice = p.last_click.is_some_and(|(t, i)| i == at && now - t < std::time::Duration::from_millis(450));
                    p.last_click = Some((now, at));
                    if r.open.is_some() && (twice || (x >= arrow - 4.0 * s && x < arrow + 14.0 * s)) {
                        asks.push(if self.mods.alt_key() { Ask::ToggleAll(r.node) } else { Ask::Toggle(r.node) });
                    }
                    if !r.closing || r.node != crate::dom::Dom::ROOT {
                        p.selected = Some(r.node);
                        asks.push(Ask::Select(r.node));
                    }
                }
            }
            Pane::Elements => {
                // The two words over the side: the rules, or what they come to.
                if row == 1 {
                    p.computed = x >= g.side() + 76.0 * s;
                    p.side_top = 0;
                }
            }
            Pane::Network => {
                if p.request.is_some() && x >= g.head() {
                    // The cross at the corner of what is known of the request.
                    if row == 0 && x >= g.w - 28.0 * s {
                        p.request = None;
                    }
                } else if row >= 1 && row < g.rows.saturating_sub(1) {
                    let at = p.net_top + row - 1;
                    p.request = if at < p.requests.len() && p.request != Some(at) { Some(at) } else { None };
                    p.head_top = 0;
                }
            }
            Pane::Sources => {
                if x < g.list() && row < p.sources.len() {
                    asks.push(Ask::Source(row));
                }
            }
            Pane::Storage => {}
        }
        for a in asks {
            remote_ask(self, a);
        }
    }

    /// A key went down (which types `text`) or came up. Answers whether the tools took it.
    pub(super) fn dev_keys(&mut self, key: &Key, text: Option<&str>, pressed: bool) -> bool {
        // A key that went down in the tools does not come up in the page.
        let ours = !self.editing && self.tabs[self.active].dev.as_ref().is_some_and(|p| p.focus);
        if pressed { self.dev_key(key, text) } else { ours }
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
        let mut asks = Vec::new();
        let typed: String = text.map(|t| t.chars().filter(|c| !c.is_control()).collect()).unwrap_or_default();
        let page = g.rows.saturating_sub(2).max(1);
        let took = match (p.pane, key) {
            (_, Key::Named(NamedKey::Escape)) => {
                if p.pane == Pane::Network && p.request.is_some() {
                    p.request = None;
                } else {
                    p.focus = false;
                }
                true
            }
            (Pane::Console, Key::Character(c)) if ctrl && c.eq_ignore_ascii_case("v") => {
                if let Ok(t) = arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
                    let t: String = t.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
                    let at = p.byte_at(p.caret);
                    p.input.insert_str(at, &t);
                    p.caret += t.chars().count();
                }
                true
            }
            (_, _) if ctrl => false,
            (Pane::Console, Key::Named(named)) if !matches!(named, NamedKey::Space) => match named {
                NamedKey::Enter => {
                    let code = std::mem::take(&mut p.input);
                    (p.caret, p.recall, p.back) = (0, None, 0);
                    if !code.trim().is_empty() {
                        if p.history.last() != Some(&code) {
                            p.history.push(code.clone());
                        }
                        asks.push(Ask::Eval(code));
                    }
                    true
                }
                NamedKey::Backspace => {
                    if p.caret > 0 {
                        let at = p.byte_at(p.caret - 1);
                        p.input.remove(at);
                        p.caret -= 1;
                    }
                    true
                }
                NamedKey::Delete => {
                    let at = p.byte_at(p.caret);
                    if at < p.input.len() {
                        p.input.remove(at);
                    }
                    true
                }
                NamedKey::ArrowLeft => {
                    p.caret = p.caret.saturating_sub(1);
                    true
                }
                NamedKey::ArrowRight => {
                    p.caret = (p.caret + 1).min(p.input.chars().count());
                    true
                }
                NamedKey::Home => {
                    p.caret = 0;
                    true
                }
                NamedKey::End => {
                    p.caret = p.input.chars().count();
                    true
                }
                // What was asked before comes back, the latest first.
                NamedKey::ArrowUp | NamedKey::ArrowDown => {
                    let up = matches!(named, NamedKey::ArrowUp);
                    p.recall = match (p.recall, up) {
                        (None, true) => p.history.len().checked_sub(1),
                        (Some(i), true) => Some(i.saturating_sub(1)),
                        (Some(i), false) if i + 1 < p.history.len() => Some(i + 1),
                        _ => None,
                    };
                    p.input = p.recall.map(|i| p.history[i].clone()).unwrap_or_default();
                    p.caret = p.input.chars().count();
                    true
                }
                NamedKey::PageUp => {
                    p.back += page;
                    true
                }
                NamedKey::PageDown => {
                    p.back = p.back.saturating_sub(page);
                    true
                }
                _ => false,
            },
            (Pane::Console, _) if !typed.is_empty() => {
                let at = p.byte_at(p.caret);
                p.input.insert_str(at, &typed);
                p.caret += typed.chars().count();
                (p.recall, p.back) = (None, 0);
                true
            }
            (Pane::Elements, Key::Named(named)) => {
                let at = p.row_of_selected();
                let step = |from: Option<usize>, down: bool, rows: &[Row]| -> Option<usize> {
                    let mut i = from.map_or(Some(0), |i| if down { Some(i + 1) } else { i.checked_sub(1) })?;
                    while rows.get(i)?.closing {
                        i = if down { i + 1 } else { i.checked_sub(1)? };
                    }
                    Some(i)
                };
                let mut go = None;
                let took = match named {
                    NamedKey::ArrowDown => {
                        go = step(at, true, &p.rows);
                        true
                    }
                    NamedKey::ArrowUp => {
                        go = step(at, false, &p.rows);
                        true
                    }
                    NamedKey::ArrowRight => {
                        match at.map(|i| &p.rows[i]) {
                            Some(r) if r.open == Some(false) => asks.push(Ask::Toggle(r.node)),
                            Some(_) => go = step(at, true, &p.rows),
                            None => {}
                        }
                        true
                    }
                    NamedKey::ArrowLeft => {
                        match at.map(|i| (i, &p.rows[i])) {
                            Some((_, r)) if r.open == Some(true) => asks.push(Ask::Toggle(r.node)),
                            // On to what it is in.
                            Some((i, r)) => go = p.rows[..i].iter().rposition(|o| o.depth < r.depth && !o.closing),
                            None => {}
                        }
                        true
                    }
                    NamedKey::PageDown => {
                        p.tree_top += page;
                        true
                    }
                    NamedKey::PageUp => {
                        p.tree_top = p.tree_top.saturating_sub(page);
                        true
                    }
                    _ => false,
                };
                if let Some(r) = go.and_then(|i| p.rows.get(i)) {
                    (p.selected, p.reveal) = (Some(r.node), true);
                    asks.push(Ask::Select(r.node));
                }
                took
            }
            (Pane::Network, Key::Named(NamedKey::ArrowDown | NamedKey::ArrowUp)) => {
                let down = matches!(key, Key::Named(NamedKey::ArrowDown));
                let n = p.requests.len();
                p.request = match p.request {
                    _ if n == 0 => None,
                    None => Some(0),
                    Some(i) => Some(if down { (i + 1).min(n - 1) } else { i.saturating_sub(1) }),
                };
                if let Some(i) = p.request {
                    let shown = g.rows.saturating_sub(2).max(1);
                    p.net_top = p.net_top.min(i).max((i + 1).saturating_sub(shown));
                    p.head_top = 0;
                }
                true
            }
            (Pane::Sources, Key::Named(NamedKey::ArrowDown | NamedKey::ArrowUp)) => {
                let down = matches!(key, Key::Named(NamedKey::ArrowDown));
                let next = match p.source {
                    None => 0,
                    Some(i) if down => i + 1,
                    Some(i) => i.saturating_sub(1),
                };
                if next < p.sources.len() && Some(next) != p.source {
                    asks.push(Ask::Source(next));
                }
                true
            }
            (Pane::Sources, Key::Named(NamedKey::PageDown)) => {
                p.text_top += page;
                true
            }
            (Pane::Sources, Key::Named(NamedKey::PageUp)) => {
                p.text_top = p.text_top.saturating_sub(page);
                true
            }
            // Typing while the tools have the keys does not go to the page behind them.
            _ => !typed.is_empty(),
        };
        for a in asks {
            self.dev_ask(a);
        }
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
        if p.pane == Pane::Console {
            arc(pen.c, clear.0, clear.1, 5.6 * s, 0.0, 360.0, 1.4 * s, MUTED);
            line(pen.c, (clear.0 - 3.8 * s, clear.1 + 3.8 * s), (clear.0 + 3.8 * s, clear.1 - 3.8 * s), 1.4 * s, MUTED);
        }

        match p.pane {
            Pane::Console => draw_console(&mut pen, &g, &mut p),
            Pane::Elements => draw_elements(&mut pen, &g, &mut p),
            Pane::Network => draw_network(&mut pen, &g, &mut p),
            Pane::Sources => draw_sources(&mut pen, &g, &mut p),
            Pane::Storage => draw_storage(&mut pen, &g, &mut p),
        }
        pen.c.restore_clip(old);
        self.tabs[self.active].dev = Some(p);
    }
}

fn draw_console(pen: &mut Pen, g: &Geom, p: &mut Panel) {
    let s = g.s;
    let foot = g.bottom - (INPUT * s).round();
    let rows = (((foot - g.body) / g.line) as usize).max(1);
    let cols = (((g.w - (GUTTER + 14.0) * s) / pen.cw) as usize).max(20);
    let lines = console_lines(&p.messages, cols);
    p.back = p.back.min(lines.len().saturating_sub(rows));
    let end = lines.len() - p.back;
    let start = end.saturating_sub(rows);
    let old = pen.c.set_clip(0.0, g.body, g.w, foot);
    for (i, (at, text, first)) in lines[start..end].iter().enumerate() {
        let m = &p.messages[*at];
        let y = g.body + i as f32 * g.line;
        let (ink, ground, mark) = match m.level {
            Level::Error => (RED, Some(RED_BG), "×"),
            Level::Warn => (AMBER, Some(AMBER_BG), "!"),
            Level::Info => (TEXT, None, "i"),
            Level::Debug => (MUTED, None, ""),
            Level::Asked => (BLUE, None, ">"),
            Level::Answer => (TEXT, None, "<"),
            Level::Log => (TEXT, None, ""),
        };
        if let Some(bg) = ground {
            pen.c.fill_rect(0.0, y, g.w, y + g.line, bg);
        }
        if *first {
            if i > 0 {
                pen.c.fill_rect(0.0, y, g.w, y + 1.0, Color { r: 240, g: 238, b: 232, a: 255 });
            }
            pen.code(9.0 * s, y, mark, if m.level == Level::Answer { FAINT } else if m.level == Level::Info { BLUE } else { ink });
        }
        pen.code(GUTTER * s, y, text, ink);
        if *first && !m.source.is_empty() {
            let w = pen.label_width(&m.source);
            pen.c.fill_rect(g.w - w - 26.0 * s, y + 1.0, g.w, y + g.line, ground.unwrap_or(Color::WHITE));
            pen.label(g.w - w - 16.0 * s, y, &m.source, MUTED, false);
        }
    }
    pen.c.restore_clip(old);
    pen.thumb(g.w, g.body, foot, start, rows, lines.len());
    if p.messages.is_empty() {
        pen.label(GUTTER * s, g.body + 4.0 * s, "What the page says with console.log, and what goes wrong in its scripts, shows here.", MUTED, false);
    }

    // The line to ask the page on.
    pen.c.fill_rect(0.0, foot, g.w, foot + 1.0, RULE);
    let y = foot + ((INPUT * s).round() - g.line) / 2.0;
    pen.code(9.0 * s, y, ">", if p.focus { EMBER } else { BLUE });
    let x = GUTTER * s;
    let old = pen.c.set_clip(x, foot, g.w - 8.0 * s, g.bottom);
    if p.input.is_empty() && !p.focus {
        pen.label(x, y, "Ask the page: an expression in JavaScript, then Enter", FAINT, false);
    }
    // A long line shows its end, where the typing is.
    let skip = p.caret.saturating_sub(cols.saturating_sub(2));
    let shown: String = p.input.chars().skip(skip).take(cols + 1).collect();
    pen.code(x, y, &shown, TEXT);
    if p.focus {
        let before: String = p.input.chars().skip(skip).take(p.caret - skip).collect();
        let cx = x + pen.fonts.measure(pen.mono, SIZE * s, &before);
        pen.c.fill_rect(cx, y + 2.0 * s, cx + (1.5 * s).max(1.0), y + g.line - 2.0 * s, EMBER);
    }
    pen.c.restore_clip(old);
}

fn draw_elements(pen: &mut Pen, g: &Geom, p: &mut Panel) {
    let s = g.s;
    let side = g.side();
    // The tree.
    p.tree_top = p.tree_top.min(p.rows.len().saturating_sub(g.rows.min(p.rows.len()).max(1)));
    let chosen = p.row_of_selected();
    if let (true, Some(i)) = (std::mem::take(&mut p.reveal), chosen) {
        if i < p.tree_top || i >= p.tree_top + g.rows {
            p.tree_top = i.saturating_sub(g.rows / 3);
        }
    }
    let old = pen.c.set_clip(0.0, g.body, side, g.bottom);
    for (i, r) in p.rows.iter().enumerate().skip(p.tree_top).take(g.rows + 1) {
        let y = g.body + (i - p.tree_top) as f32 * g.line;
        if Some(i) == chosen {
            pen.c.fill_rect(0.0, y, side, y + g.line, EMBER_TINT);
        }
        let ax = 12.0 * s + r.depth as f32 * 12.0 * s;
        let mid = y + g.line / 2.0;
        match r.open {
            Some(true) => pen.c.fill_poly(&[(ax - 4.0 * s, mid - 2.5 * s), (ax + 4.0 * s, mid - 2.5 * s), (ax, mid + 3.0 * s)], MUTED),
            Some(false) => pen.c.fill_poly(&[(ax - 2.5 * s, mid - 4.0 * s), (ax + 3.0 * s, mid), (ax - 2.5 * s, mid + 4.0 * s)], MUTED),
            None => {}
        }
        let mut x = ax + 9.0 * s;
        for (tint, text) in &r.parts {
            let ink = match tint {
                Tint::Mark => MUTED,
                Tint::Tag => PURPLE,
                Tint::Name => BROWN,
                Tint::Value => BLUE,
                Tint::Text => TEXT,
                Tint::Note => GREEN,
            };
            x += pen.code(x, y, text, ink);
            if x > side {
                break;
            }
        }
    }
    if p.rows.is_empty() {
        pen.label(12.0 * s, g.body + 4.0 * s, "There is no document to show yet.", MUTED, false);
    }
    pen.c.restore_clip(old);
    pen.thumb(side, g.body, g.bottom, p.tree_top, g.rows, p.rows.len());
    pen.c.fill_rect(side, g.body, side + 1.0, g.bottom, RULE);

    // The side: where the element is, and what its style is.
    let x0 = side + 12.0 * s;
    let old = pen.c.set_clip(side + 1.0, g.body, g.w, g.bottom);
    let Some(d) = p.detail.as_deref() else {
        pen.label(x0, g.body + 4.0 * s, "Choose an element of the tree to see its box and its styles.", MUTED, false);
        pen.label(x0, g.body + 4.0 * s + g.line, "Ctrl+Shift+C, or the ring above, picks one out of the page.", MUTED, false);
        pen.c.restore_clip(old);
        return;
    };
    // The way down to it; of a long one, the end.
    let room = ((g.w - x0 - 12.0 * s) / (pen.label_width("abcdefghij") / 10.0)).max(8.0) as usize;
    let n = d.path.chars().count();
    let path: String = if n > room { format!("…{}", d.path.chars().skip(n + 1 - room).collect::<String>()) } else { d.path.clone() };
    pen.label(x0, g.body + 2.0 * s, &path, TEXT, true);
    let y = g.body + g.line + 2.0 * s;
    for (i, name) in ["Styles", "Computed"].into_iter().enumerate() {
        let x = x0 + i as f32 * 64.0 * s;
        let on = (i == 1) == p.computed;
        let w = pen.label(x, y, name, if on { TEXT } else { MUTED }, on);
        if on {
            pen.c.fill_rect(x, y + g.line - 2.0 * s, x + w, y + g.line - 0.5 * s, EMBER);
        }
    }
    let mut y = y + g.line + 4.0 * s;
    pen.c.fill_rect(side + 1.0, y - 2.0 * s, g.w, y - 2.0 * s + 1.0, RULE);

    // The box: margin, border, padding and content, each inside the one before.
    if d.rect.is_some() && g.bottom - y > 210.0 * s {
        let (bw, bh) = ((g.w - side - 24.0 * s).min(320.0 * s), 124.0 * s);
        let bx = side + ((g.w - side) - bw) / 2.0;
        // Each is this much inside the one before: more to the sides, where the numbers need room.
        let (ring, wide) = (17.0 * s, (bw / 9.0).min(38.0 * s));
        let num = |v: f32| if v == 0.0 { "-".to_string() } else { ((v * 10.0).round() / 10.0).to_string() };
        let layers = [("margin", d.margin, Color { r: 249, g: 204, b: 157, a: 255 }), ("border", d.border, Color { r: 253, g: 221, b: 155, a: 255 }), ("padding", d.padding, Color { r: 195, g: 222, b: 183, a: 255 })];
        let small = 10.0 * s;
        for (k, (name, sides, col)) in layers.iter().enumerate() {
            let (inset, across) = (k as f32 * ring, k as f32 * wide);
            let (l, t, r, b) = (bx + across, y + inset, bx + bw - across, y + bh - inset);
            pen.c.fill_rect(l, t, r, b, *col);
            pen.c.text(pen.fonts, pen.ui, small, l + 4.0 * s, t + small * 1.15, name, MUTED, 0.0);
            let centred = |pen: &mut Pen, cx: f32, base: f32, text: String| {
                let w = pen.fonts.measure(pen.ui, small, &text);
                pen.c.text(pen.fonts, pen.ui, small, cx - w / 2.0, base, &text, TEXT, 0.0);
            };
            let cx = (l + r) / 2.0;
            centred(pen, cx, t + small * 1.15, num(sides[0]));
            centred(pen, cx, b - small * 0.45, num(sides[2]));
            centred(pen, l + wide / 2.0, (t + b) / 2.0 + small * 0.36, num(sides[3]));
            centred(pen, r - wide / 2.0, (t + b) / 2.0 + small * 0.36, num(sides[1]));
        }
        let (l, t, r, b) = (bx + 3.0 * wide, y + 3.0 * ring, bx + bw - 3.0 * wide, y + bh - 3.0 * ring);
        pen.c.fill_rect(l, t, r, b, Color { r: 160, g: 197, b: 232, a: 255 });
        let size = format!("{} × {}", num(d.content.0), num(d.content.1));
        let w = pen.fonts.measure(pen.ui, small, &size);
        pen.c.text(pen.fonts, pen.ui, small, (l + r - w) / 2.0, (t + b) / 2.0 + small * 0.36, &size, TEXT, 0.0);
        y += bh + 8.0 * s;
    } else if let Some(r) = d.rect {
        let f = |v: f32| ((v * 10.0).round() / 10.0).to_string();
        pen.label(x0, y, &format!("box {} × {} at {}, {}", f(r.2 - r.0), f(r.3 - r.1), f(r.0), f(r.1)), MUTED, false);
        y += g.line;
    } else if !d.computed.is_empty() {
        pen.label(x0, y, "It has no box: it is not shown.", MUTED, false);
        y += g.line;
    }

    let lines = side_lines(d, p.computed);
    let shown = (((g.bottom - y) / g.line) as usize).max(1);
    p.side_top = p.side_top.min(lines.len().saturating_sub(shown));
    let clip = pen.c.set_clip(side + 1.0, y, g.w, g.bottom);
    for (i, l) in lines.iter().skip(p.side_top).take(shown + 1).enumerate() {
        let ly = y + i as f32 * g.line;
        match l {
            Side::Head(sel, from) => {
                pen.code(x0, ly, sel, PURPLE);
                let w = pen.label_width(from);
                pen.label(g.w - w - 14.0 * s, ly, from, MUTED, false);
            }
            Side::Decl(k, v, over) => {
                let x = x0 + if p.computed { 0.0 } else { 14.0 * s };
                let mut end = x + pen.code(x, ly, k, if *over { FAINT } else { RED });
                end += pen.code(end, ly, ": ", MUTED);
                end += pen.code(end, ly, v, if *over { FAINT } else { TEXT });
                if !p.computed {
                    end += pen.code(end, ly, ";", MUTED);
                }
                if *over {
                    pen.c.fill_rect(x, ly + g.line * 0.52, end, ly + g.line * 0.52 + s.max(1.0), FAINT);
                }
            }
            Side::Plain(t) => drop(pen.code(x0, ly, t, if t == "}" { PURPLE } else { MUTED })),
            Side::Gap => {}
        }
    }
    pen.c.restore_clip(clip);
    pen.thumb(g.w, y, g.bottom, p.side_top, shown, lines.len());
    pen.c.restore_clip(old);
}

/// A table's columns: each with its name and where it begins; the last runs to `x1`.
fn columns(pen: &mut Pen, g: &Geom, x1: f32, cols: &[(&str, f32)]) {
    pen.c.fill_rect(0.0, g.body, x1, g.body + g.line, PAPER);
    pen.c.fill_rect(0.0, g.body + g.line - 1.0, x1, g.body + g.line, RULE);
    for (name, x) in cols {
        pen.label(*x, g.body, name, MUTED, false);
    }
}

fn draw_network(pen: &mut Pen, g: &Geom, p: &mut Panel) {
    let s = g.s;
    p.request = p.request.filter(|&i| i < p.requests.len());
    let x1 = if p.request.is_some() { g.head() } else { g.w };
    // Name takes the room the others leave.
    let widths: &[(&str, f32)] = if p.request.is_some() { &[("Status", 58.0)] } else { &[("Method", 64.0), ("Status", 62.0), ("Type", 96.0), ("Size", 84.0), ("Time", 78.0)] };
    let mut cols = vec![("Name", 12.0 * s)];
    let mut x = x1 - widths.iter().map(|w| w.1).sum::<f32>() * s - 8.0 * s;
    let name_end = x;
    for (name, w) in widths {
        cols.push((*name, x));
        x += w * s;
    }
    columns(pen, g, x1, &cols);
    let shown = g.rows.saturating_sub(2).max(1);
    p.net_top = p.net_top.min(p.requests.len().saturating_sub(shown));
    let top = g.body + g.line;
    let foot = g.bottom - g.line;
    let old = pen.c.set_clip(0.0, top, x1, foot);
    for (i, r) in p.requests.iter().enumerate().skip(p.net_top).take(shown + 1) {
        let y = top + (i - p.net_top) as f32 * g.line;
        if Some(i) == p.request {
            pen.c.fill_rect(0.0, y, x1, y + g.line, EMBER_TINT);
        } else if i % 2 == 1 {
            pen.c.fill_rect(0.0, y, x1, y + g.line, Color { r: 250, g: 249, b: 246, a: 255 });
        }
        let bad = r.error.is_some() || r.status >= 400;
        let ink = if bad { RED } else { TEXT };
        let clip = pen.c.set_clip(0.0, y, name_end - 8.0 * s, y + g.line);
        pen.code(12.0 * s, y, &r.name(), ink);
        pen.c.restore_clip(clip);
        let cells: Vec<String> = if p.request.is_some() {
            vec![r.status_text()]
        } else {
            vec![r.method.clone(), r.status_text(), r.kind().to_string(), if r.cached { "(cache)".into() } else { crate::devtools::size_text(r.size) }, crate::devtools::time_text(r.ms)]
        };
        for (cell, (_, x)) in cells.iter().zip(&cols[1..]) {
            pen.code(*x, y, cell, if bad { RED } else { MUTED });
        }
    }
    pen.c.restore_clip(old);
    pen.thumb(x1, top, foot, p.net_top, shown, p.requests.len());
    if p.requests.is_empty() {
        pen.label(12.0 * s, top + 4.0 * s, "Requests are written down from now on. Load the page again (F5) to see all of its requests.", MUTED, false);
    }
    // The foot: how many, and how much.
    pen.c.fill_rect(0.0, foot, x1, g.bottom, PAPER);
    pen.c.fill_rect(0.0, foot, x1, foot + 1.0, RULE);
    let (bytes, failed) = (p.requests.iter().map(|r| r.size).sum::<usize>(), p.requests.iter().filter(|r| r.error.is_some() || r.status >= 400).count());
    let sum = format!("{} requests   {} in all{}", p.requests.len(), crate::devtools::size_text(bytes), if failed > 0 { format!("   {failed} failed") } else { String::new() });
    pen.label(12.0 * s, foot, &sum, MUTED, false);

    // One request, looked into.
    let Some(r) = p.request.map(|i| p.requests[i].clone()) else { return };
    pen.c.fill_rect(x1, g.body, x1 + 1.0, g.bottom, RULE);
    let x0 = x1 + 12.0 * s;
    let cols = (((g.w - x0 - 16.0 * s) / pen.cw) as usize).max(24);
    let lines = request_lines(&r, cols);
    p.head_top = p.head_top.min(lines.len().saturating_sub(g.rows));
    let old = pen.c.set_clip(x1 + 1.0, g.body, g.w, g.bottom);
    for (i, (head, k, v)) in lines.iter().skip(p.head_top).take(g.rows + 1).enumerate() {
        let y = g.body + i as f32 * g.line;
        if *head {
            pen.c.fill_rect(x1 + 1.0, y, g.w, y + g.line, PAPER);
            pen.label(x0, y, k, TEXT, true);
        } else {
            let mut x = x0;
            if !k.is_empty() {
                x += pen.code(x, y, k, BROWN);
                x += pen.code(x, y, ": ", MUTED);
            } else {
                x += 2.0 * pen.cw;
            }
            pen.code(x, y, v, TEXT);
        }
    }
    if p.head_top == 0 {
        cross(pen.c, g.w - 16.0 * s, g.body + g.line / 2.0, 3.2 * s, 1.4 * s, MUTED);
    }
    pen.c.restore_clip(old);
    pen.thumb(g.w, g.body, g.bottom, p.head_top, g.rows, lines.len());
}

fn draw_sources(pen: &mut Pen, g: &Geom, p: &mut Panel) {
    let s = g.s;
    let list = g.list();
    let old = pen.c.set_clip(0.0, g.body, list, g.bottom);
    pen.c.fill_rect(0.0, g.body, list, g.bottom, Color { r: 250, g: 249, b: 246, a: 255 });
    for (i, name) in p.sources.iter().enumerate().take(g.rows + 1) {
        let y = g.body + i as f32 * g.line;
        if Some(i) == p.source {
            pen.c.fill_rect(0.0, y, list, y + g.line, EMBER_TINT);
        }
        pen.code(12.0 * s, y, name, TEXT);
    }
    pen.c.restore_clip(old);
    pen.c.fill_rect(list, g.body, list + 1.0, g.bottom, RULE);
    if p.sources.is_empty() {
        pen.label(list + 12.0 * s, g.body + 4.0 * s, "The page has no scripts and no stylesheets.", MUTED, false);
        return;
    }
    // The text, with its lines numbered; a long line goes on under its number.
    let gutter = 6.0 * pen.cw;
    let x0 = list + gutter + 14.0 * s;
    let cols = (((g.w - x0 - 14.0 * s) / pen.cw) as usize).max(20);
    let mut lines: Vec<(Option<usize>, String)> = Vec::new();
    let mut pieces = Vec::new();
    // Only what is on show is cut into lines, and a little before it to know where it begins.
    let mut count = 0;
    for (n, l) in p.text.iter().enumerate() {
        let rows = (l.chars().count().max(1)).div_ceil(cols);
        if count + rows > p.text_top && lines.len() <= g.rows {
            pieces.clear();
            wrap(l, cols, usize::MAX, &mut pieces);
            for (k, piece) in pieces.drain(..).enumerate() {
                if count + k >= p.text_top && lines.len() <= g.rows {
                    lines.push(((k == 0).then_some(n + 1), piece));
                }
            }
        }
        count += rows;
    }
    if p.text_top + g.rows > count {
        // Scrolled past the end: back to where the end is at the foot.
        let top = count.saturating_sub(g.rows);
        if top != p.text_top {
            p.text_top = top;
            return draw_sources(pen, g, p);
        }
    }
    let old = pen.c.set_clip(list + 1.0, g.body, g.w, g.bottom);
    for (i, (n, text)) in lines.iter().enumerate() {
        let y = g.body + i as f32 * g.line;
        if let Some(n) = n {
            let label = n.to_string();
            pen.code(list + gutter + 4.0 * s - label.len() as f32 * pen.cw, y, &label, FAINT);
        }
        pen.code(x0, y, text, TEXT);
    }
    pen.c.restore_clip(old);
    pen.thumb(g.w, g.body, g.bottom, p.text_top, g.rows, count);
}

fn draw_storage(pen: &mut Pen, g: &Geom, p: &mut Panel) {
    let s = g.s;
    let more = (g.w - 300.0 * s).max(g.w * 0.62);
    let value = (160.0 * s + (more - 160.0 * s) * 0.4).round();
    let cols = [("Kept as", 12.0 * s), ("Name", 130.0 * s), ("Value", value), ("More", more)];
    columns(pen, g, g.w, &cols);
    let shown = g.rows.saturating_sub(1).max(1);
    p.kept_top = p.kept_top.min(p.kept.len().saturating_sub(shown));
    let top = g.body + g.line;
    for (i, k) in p.kept.iter().enumerate().skip(p.kept_top).take(shown + 1) {
        let y = top + (i - p.kept_top) as f32 * g.line;
        if i % 2 == 1 {
            pen.c.fill_rect(0.0, y, g.w, y + g.line, Color { r: 250, g: 249, b: 246, a: 255 });
        }
        let cells = [(k.place, MUTED), (k.name.as_str(), BROWN), (k.value.as_str(), TEXT), (k.more.as_str(), MUTED)];
        for (j, (text, ink)) in cells.into_iter().enumerate() {
            let end = cols.get(j + 1).map_or(g.w, |c| c.1) - 10.0 * s;
            let clip = pen.c.set_clip(cols[j].1, y, end, y + g.line);
            let text: String = text.chars().take(400).collect();
            pen.code(cols[j].1, y, &text, ink);
            pen.c.restore_clip(clip);
        }
    }
    if p.kept.is_empty() {
        pen.label(12.0 * s, top + 4.0 * s, "The page keeps nothing here: no cookies, and nothing in local storage.", MUTED, false);
    }
    pen.thumb(g.w, top, g.bottom, p.kept_top, shown, p.kept.len());
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A window that is not on any screen, with a page in its one tab.
    fn window(html: &str) -> App {
        window_of(html, false)
    }

    /// One whose page goes on living, as in a window that is on a screen. The requests a page is shown are those
    /// made for its address, of which no more than its beginning is kept when it is the page itself: so each
    /// test has a page with a title of its own.
    fn living(html: &str) -> App {
        window_of(html, true)
    }

    fn window_of(html: &str, live: bool) -> App {
        let text: String = url::form_urlencoded::byte_serialize(html.as_bytes()).collect();
        let url = Url::parse(&format!("data:text/html,{}", text.replace('+', "%20"))).unwrap();
        let mut app = new_app(url.clone(), (900, 618), std::sync::Arc::new(|| {}), live);
        app.canvas = Canvas::new(900, 700);
        app.load(url, true);
        while app.tabs[0].loading.is_some() || app.tabs[0].frame.is_none() {
            let note = app.tabs[0].remote.rx.recv().unwrap();
            app.note(0, note);
        }
        app
    }

    fn named(app: &mut App, key: NamedKey) -> bool {
        app.dev_key(&Key::Named(key), None)
    }

    fn typed(app: &mut App, text: &str) {
        for c in text.chars() {
            let c = c.to_string();
            assert!(app.dev_key(&Key::Character(c.as_str().into()), Some(&c)), "the console takes what is typed");
        }
    }

    /// Press the main button at a place in the window, as the pointer would.
    fn press(app: &mut App, x: f32, y: f32) {
        app.cursor = (x, y);
        let g = app.dev_geom().unwrap();
        assert!(y >= g.top);
        app.dev_press(g, x, y);
    }

    fn panel(app: &App) -> &Panel {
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
        press(&mut app, 100.0, g.body + 1.5 * g.line);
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
            let r = crate::devtools::Request { seq, page: None, url: format!("https://example.com/poll?{seq}"), method: "GET".into(), status: 200, content_type: String::new(), size: 0, ms: 1.0, sent: Vec::new(), got: Vec::new(), error: None, cached: false };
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

    fn moved(app: &mut App, x: f32, y: f32) -> bool {
        app.dev_event(&WindowEvent::CursorMoved { device_id: winit::event::DeviceId::dummy(), position: winit::dpi::PhysicalPosition::new(x as f64, y as f64) })
    }

    fn button(app: &mut App, state: ElementState) -> bool {
        app.dev_event(&WindowEvent::MouseInput { device_id: winit::event::DeviceId::dummy(), state, button: MouseButton::Left })
    }

    fn wheel(app: &mut App, delta: MouseScrollDelta) -> bool {
        app.dev_event(&WindowEvent::MouseWheel { device_id: winit::event::DeviceId::dummy(), delta, phase: winit::event::TouchPhase::Moved })
    }

    /// Press a letter with Ctrl and Shift held.
    fn chord(app: &mut App, letter: &str) -> bool {
        app.mods = ModifiersState::CONTROL | ModifiersState::SHIFT;
        let took = app.dev_keys(&Key::Character(letter.into()), None, true);
        app.mods = ModifiersState::empty();
        took
    }

    fn show(app: &mut App, pane: Pane) -> Geom {
        let g = app.dev_geom().unwrap();
        let x = app.dev_panes(&g).into_iter().find(|p| p.0 == pane).map(|p| (p.1 + p.2) / 2.0).unwrap();
        press(app, x, g.top + 12.0);
        app.dev_wait();
        assert_eq!(panel(app).pane, pane);
        g
    }

    const PAGE: &str = "<!DOCTYPE html><title>T</title><style>p{color:red}</style><body style='margin:0'><div id=d><p id=x style='margin:0'>text</p><span id=s>more <b>bold</b></span></div>\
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
        press(&mut app, 100.0, g.body + 1.5 * g.line);
        assert_eq!(panel(&app).request, None, "a press under the last request chooses none");
        wheel(&mut app, line(1.0));
        press(&mut app, 100.0, g.body + 1.5 * g.line);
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
        press(&mut app, g.w - 14.0, g.body + 0.5 * g.line);
        assert_eq!(panel(&app).request, None);
        press(&mut app, 100.0, g.body + 1.5 * g.line);
        assert_eq!(panel(&app).request, Some(0));
        press(&mut app, 100.0, g.body + 1.5 * g.line);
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
        assert!(!named(&mut app, NamedKey::Enter) && !named(&mut app, NamedKey::Home));
        let page = g.rows - 2;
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
        assert_eq!(panel(&app).text_top, page);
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
