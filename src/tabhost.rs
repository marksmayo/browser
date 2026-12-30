//! A tab's page lives on a thread of its own.
//!
//! Fetching, parsing, running scripts, layout and painting all happen there, so the window keeps
//! answering the mouse and keyboard however long a page takes. The window sends commands (go
//! here, the view moved, a click) and gets back notes: finished frames to show, and what the
//! page asked of the window.

use crate::font::Fonts;
use crate::net::Net;
use crate::page::Page;
use crate::paint::Canvas;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::Duration;
use url::Url;

pub enum Cmd {
    /// Go to an address. `id` and `push` are handed back with `Note::Loaded`. A `live` page
    /// keeps its scripts running; otherwise they run until they have nothing more to do.
    Load { id: u64, url: Url, push: bool, start_page: Option<&'static str>, live: bool },
    /// Where the window is looking: scroll offset and viewport size.
    View { scroll: f32, vw: f32, vh: f32 },
    /// Whether the tab is the one on show. A hidden tab paints nothing and checks its timers rarely.
    Visible(bool),
    /// A click at a point of the document.
    Click(f32, f32),
    Key { name: String, down: bool },
    /// The pointer rests at a point of the document: which link is there?
    Hover(f32, f32),
}

pub enum Note {
    /// What the load in progress is doing, for the status line.
    Stage(&'static str),
    /// The page is built. Its first frame follows.
    Loaded { id: u64, url: Url, push: bool },
    Frame(Frame),
    Link(Option<Url>),
    /// The page wants to go somewhere: a link was followed, or a script said so.
    Navigate(Url),
    History(i32),
    ScrollTo(f32),
    /// history.pushState: the same document under a new address.
    UrlChanged(Url),
    /// The page left a key alone; the window may act on it.
    KeyUnhandled(String),
}

/// The page as painted for one view of it.
pub struct Frame {
    pub px: Vec<u32>,
    pub w: usize,
    pub h: usize,
    /// The scroll offset the frame was painted at.
    pub scroll: f32,
    /// The height of the whole document.
    pub height: f32,
    pub title: String,
    pub url: Url,
}

/// The window's end of a tab's page thread. Dropping it ends the thread.
pub struct Remote {
    tx: Sender<Cmd>,
    pub rx: Receiver<Note>,
}

impl Remote {
    pub fn send(&self, cmd: Cmd) {
        let _ = self.tx.send(cmd);
    }
}

/// Start a page thread. `wake` is called whenever there are notes to read.
pub fn spawn(wake: impl Fn() + Send + 'static) -> Remote {
    let (tx, cmds) = std::sync::mpsc::channel();
    let (notes, rx) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new().name("page".into()).stack_size(64 << 20).spawn(move || run(cmds, notes, wake));
    if let Err(e) = spawned {
        eprintln!("error: could not start a page thread: {e}");
    }
    Remote { tx, rx }
}

struct Host<W: Fn()> {
    notes: Sender<Note>,
    wake: W,
    net: Net,
    fonts: Fonts,
    page: Option<Page>,
    view: (f32, f32, f32),
    visible: bool,
    /// The page changed since it was last painted.
    stale: bool,
}

impl<W: Fn()> Host<W> {
    fn tell(&self, note: Note) {
        let _ = self.notes.send(note);
        (self.wake)();
    }

    /// Pass on what the page's scripts asked of the window.
    fn requests(&mut self) {
        let Some(page) = &mut self.page else { return };
        let mut out = Vec::new();
        if let Some(y) = page.pending_scroll.take() {
            out.push(Note::ScrollTo(y));
        }
        if page.url_changed {
            page.url_changed = false;
            out.push(Note::UrlChanged(page.url.clone()));
        }
        if let Some(d) = page.pending_history.take() {
            out.push(Note::History(d));
        } else if let Some(u) = page.pending_nav.take() {
            out.push(Note::Navigate(u));
        }
        for n in out {
            self.tell(n);
        }
    }

    fn input(&mut self, kind: &str, at: Option<(f32, f32)>, detail: &str) -> bool {
        let (_, vw, vh) = self.view;
        let Some(page) = self.page.as_mut().filter(|p| p.is_live()) else { return true };
        let (go, dirty) = page.input(&mut self.net, &mut self.fonts, kind, at, detail, vw, vh);
        if dirty {
            // The next event must find boxes where they now are.
            page.layout(&mut self.net, &mut self.fonts, vw, vh);
            self.stale = true;
        }
        go
    }

    fn load(&mut self, id: u64, url: Url, push: bool, start_page: Option<&'static str>, live: bool) {
        let (_, vw, vh) = self.view;
        let page = match start_page {
            Some(html) => Page::from_html(&url, html, &mut self.net, &mut self.fonts, vw, vh),
            None => {
                if matches!(url.scheme(), "http" | "https") {
                    self.tell(Note::Stage("Fetching"));
                    self.net.warm = crate::net::prefetch(&url);
                }
                self.tell(Note::Stage("Building"));
                let page = if live { Page::load_live(&url, &mut self.net, &mut self.fonts, vw, vh) } else { Page::load(&url, &mut self.net, &mut self.fonts, vw, vh) };
                self.net.warm.clear();
                page
            }
        };
        self.view.0 = 0.0;
        self.tell(Note::Loaded { id, url: page.url.clone(), push });
        self.page = Some(page);
        self.stale = true;
    }

    fn paint(&mut self) {
        let (scroll, vw, vh) = self.view;
        let Some(page) = &mut self.page else { return };
        page.layout(&mut self.net, &mut self.fonts, vw, vh);
        let scroll = scroll.clamp(0.0, (page.height - vh).max(0.0));
        let mut canvas = Canvas::new(vw.max(1.0) as usize, vh.max(1.0) as usize);
        page.paint(&mut canvas, &mut self.fonts, 0.0, scroll);
        self.stale = false;
        let frame = Frame { w: canvas.w, h: canvas.h, px: canvas.px, scroll, height: page.height, title: page.title.clone(), url: page.url.clone() };
        self.tell(Note::Frame(frame));
    }
}

fn run(cmds: Receiver<Cmd>, notes: Sender<Note>, wake: impl Fn()) {
    let mut host = Host { notes, wake, net: Net::default(), fonts: Fonts::new(), page: None, view: (0.0, 1024.0, 768.0), visible: true, stale: false };
    // How long until the page's next timer is due.
    let mut wait: Option<Duration> = None;
    loop {
        let first = match wait {
            Some(d) => match cmds.recv_timeout(d) {
                Ok(c) => Some(c),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            },
            None => match cmds.recv() {
                Ok(c) => Some(c),
                Err(_) => return,
            },
        };
        let mut batch: Vec<Cmd> = first.into_iter().chain(cmds.try_iter()).collect();
        // Of several addresses asked for while the thread was busy, only the last matters, and
        // what came before it was meant for a page that is going away.
        if let Some(i) = batch.iter().rposition(|c| matches!(c, Cmd::Load { .. })) {
            let keep: Vec<Cmd> = batch.drain(..i).filter(|c| matches!(c, Cmd::View { .. } | Cmd::Visible(_))).collect();
            batch.splice(0..0, keep);
        }
        let mut hover = None;
        for cmd in batch {
            match cmd {
                Cmd::Load { id, url, push, start_page, live } => host.load(id, url, push, start_page, live),
                Cmd::View { scroll, vw, vh } => {
                    if host.view != (scroll, vw, vh) {
                        host.view = (scroll, vw, vh);
                        host.stale = true;
                    }
                }
                Cmd::Visible(v) => host.visible = v,
                Cmd::Click(x, y) => {
                    host.input("mousedown", Some((x, y)), "");
                    host.input("mouseup", Some((x, y)), "");
                    let go = host.input("click", Some((x, y)), "");
                    match host.page.as_ref().and_then(|p| p.link_at(x, y)) {
                        Some(u) if go => host.tell(Note::Navigate(u)),
                        _ => host.requests(),
                    }
                }
                Cmd::Key { name, down } => {
                    let go = host.input(if down { "keydown" } else { "keyup" }, None, &name);
                    host.requests();
                    if down && go {
                        host.tell(Note::KeyUnhandled(name));
                    }
                }
                Cmd::Hover(x, y) => hover = Some((x, y)),
            }
        }
        // Timers that have come due, and news of scrolling and resizing.
        wait = None;
        let (scroll, vw, vh) = host.view;
        if let Some(page) = host.page.as_mut().filter(|p| p.is_live()) {
            let (dirty, next) = page.pump(&mut host.net, &mut host.fonts, scroll, vw, vh);
            host.stale |= dirty;
            let floor = Duration::from_millis(if host.visible { 1 } else { 1000 });
            wait = next.map(|d| d.max(floor));
            host.requests();
        }
        if host.stale && host.visible {
            host.paint();
        }
        if let Some((x, y)) = hover {
            let link = host.page.as_ref().and_then(|p| p.link_at(x, y));
            host.tell(Note::Link(link));
        }
    }
}
