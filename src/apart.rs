//! Frames of other origins.
//!
//! A document of another origin than the page that frames it shares nothing with that page: it is
//! a page of its own, with its own tree of nodes, its own script engine and its own thread, the way
//! a tab is (`tabhost`). The page that frames it is its window: it tells it how much room it has,
//! where the pointer is and what was typed, and gets back pictures to draw in the frame's box. What
//! scripts on either side can do to the other is to send it a message, which crosses as a copy,
//! and to send it somewhere else.
//!
//! Everything here is kept by thread, as a page is: the frames a page holds, and what a page that
//! is itself in a frame knows of those around it.

use crate::css::Cursor;
use crate::dom::{Dom, NodeId};
use crate::font::Fonts;
use crate::interact::aside::Turn;
use crate::interact::Editable;
use crate::layout::{Image, Kind, LBox, Replaced};
use crate::map::HashMap;
use crate::net::{Net, Resource};
use crate::page::Page;
use crate::tabhost::{Cmd, Note, Remote};
use crate::workers::Message;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};
use url::Url;

/// How many documents may hold one another, counting the page.
const DEEPEST: usize = 6;
/// How many frames of other origins one page may hold, and all the pages of the browser together.
const MOST: usize = 24;
const MOST_ALIVE: usize = 96;
/// How long a page that is drawn once waits for the pictures of its frames.
const PATIENCE: Duration = Duration::from_secs(10);
/// How long after the user did something a frame may still send the page around it elsewhere.
const ACTING: Duration = Duration::from_secs(5);

static ALIVE: AtomicUsize = AtomicUsize::new(0);

/// What the page around a frame says to the page in it.
pub enum Down {
    /// It is in a frame: the addresses of the documents that hold it, the nearest first, and
    /// whether it may send them elsewhere.
    Framed(Vec<Url>, Away),
    /// What it is about to be sent to is fetched already: here it is.
    Holds(Url, Box<Resource>),
    /// What goes with the next request, if that is for this address: a form was sent into the frame by `from`.
    Sends { url: Url, body: (String, Vec<u8>), from: Url },
    /// How much of the window there is around it: the edges, from the corner of the frame.
    Around(crate::floats::Rect),
    /// A message for its scripts, from the origin given, for them only if theirs is `target`.
    Post { data: Message, origin: String, target: String },
    /// Something else has the keyboard now.
    Blur,
    /// Look for this in it, and have that one of the places in hand, if any.
    Find { ask: crate::find::Ask, at: Option<usize> },
}

/// May the page in a frame send the pages around it elsewhere?
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Away {
    /// If it is of their origin, or the user has just acted on it.
    Usual,
    /// Only if the user has just acted on it: `sandbox` with `allow-top-navigation-by-user-activation`.
    Acted,
    /// Whenever it likes: `sandbox` with `allow-top-navigation`.
    Free,
    /// Never: a `sandbox` that does not say that it may.
    Never,
}

/// What the page in a frame says to the page around it.
pub enum Up {
    /// A message for the scripts of the page around it, or with `top` for those of the outermost.
    /// It was `relayed` if a page between the two handed it on.
    Post { data: Message, origin: String, target: String, top: bool, relayed: bool },
    /// The page around it, or the outermost, is to go somewhere.
    Go { url: Url, top: bool, body: Option<(String, Vec<u8>)> },
    /// It has seen to a message it was sent.
    Heard,
    /// What was looked for stands at so many places in it, of which that one is in hand.
    /// Only for the find bar: the scripts of the page around it do not hear of it.
    Found { at: Option<usize>, of: usize },
}

/// What a page's scripts are told of its frames.
pub enum News {
    /// The document in the frame of this element is there.
    Load(NodeId),
    /// A message from it; with `top`, one meant for the outermost page.
    Message { el: NodeId, data: Message, origin: String, top: bool, relayed: bool },
}

/// What a page hands on to its window for a frame.
pub enum Pass {
    Wheel(f32),
    Key(String),
    Link(Option<Url>, Cursor),
    Open(Url),
    Notice(String),
    Choose(crate::files::Ask, std::sync::mpsc::Sender<Cmd>),
    Folders(Url, (f32, f32), Vec<std::path::PathBuf>, std::sync::mpsc::Sender<Cmd>),
    Dropped(Vec<std::path::PathBuf>),
    /// What is at a place in the frame of this element, for the menu that opens there.
    Spot(NodeId, crate::interact::Spot),
}

/// The page in a frame, as the page around it knows it.
struct Kid {
    remote: Remote,
    url: Url,
    /// The room it has, in CSS pixels, and how many of the screen's one covers.
    room: (f32, f32, f32),
    /// What it was last told there is of the window around it, and what of it reaches out there.
    around: Option<crate::floats::Rect>,
    floats: Vec<crate::floats::Float>,
    scroll: f32,
    height: f32,
    picture: Option<Rc<Image>>,
    caret: Option<crate::caret::Caret>,
    /// The room the picture was painted for, in pixels of the screen.
    drawn: (usize, usize),
    loaded: bool,
    /// Messages sent to it that it has not seen to yet.
    owed: usize,
    load: u64,
    link: (Option<Url>, Cursor),
    editable: Editable,
    /// It has a box in the page.
    shown: bool,
    /// Gone when its thread has ended.
    thread: Weak<()>,
}

impl Kid {
    fn view(&self) {
        self.remote.send(Cmd::View { scroll: self.scroll, vw: self.room.0, vh: self.room.1, scale: self.room.2 });
    }

    /// Scroll its document, as far as it goes. Answers whether it moved.
    fn scroll_to(&mut self, y: f32) -> bool {
        let to = y.clamp(0.0, (self.height - self.room.1).max(0.0));
        if to == self.scroll {
            return false;
        }
        self.scroll = to;
        self.view();
        true
    }
}

impl Drop for Kid {
    fn drop(&mut self) {
        ALIVE.fetch_sub(1, Ordering::Relaxed);
    }
}

struct Apart {
    kids: HashMap<NodeId, Kid>,
    news: VecDeque<News>,
    /// Said on whenever one of the frames has something to tell.
    tx: Sender<()>,
    rx: Receiver<()>,
    /// The frame that has the keyboard, the one the button went down in, and the one under the pointer.
    focus: Option<NodeId>,
    pressed: Option<NodeId>,
    /// The frame the other button went down in, and the one a menu was last asked for in.
    other: Option<NodeId>,
    asked: Option<NodeId>,
    hover: Option<NodeId>,
    /// The one files are held over.
    dragged: Option<NodeId>,
    passed: Vec<Pass>,
    /// How many places were found in which frame.
    found: Vec<(NodeId, usize)>,
    /// The pictures are others than when the page was last told.
    changed: bool,
    /// The pages in the frames keep time, as the page does.
    live: bool,
    loads: u64,
    /// The threads of frames that are gone, until they have ended.
    ending: Vec<Weak<()>>,
}

impl Apart {
    fn new() -> Apart {
        let (tx, rx) = channel();
        Apart { kids: HashMap::default(), news: VecDeque::new(), tx, rx, focus: None, pressed: None, other: None, asked: None, hover: None, dragged: None, passed: Vec::new(), found: Vec::new(), changed: false, live: false, loads: 0, ending: Vec::new() }
    }

    fn end(&mut self, el: NodeId) {
        if let Some(kid) = self.kids.remove(&el) {
            self.ending.retain(|t| t.strong_count() > 0);
            self.ending.push(kid.thread.clone());
            self.changed = true;
        }
        for held in [&mut self.focus, &mut self.pressed, &mut self.other, &mut self.asked, &mut self.hover, &mut self.dragged] {
            if *held == Some(el) {
                *held = None;
            }
        }
    }
}

thread_local! {
    static APART: RefCell<Apart> = RefCell::new(Apart::new());
    /// The documents that hold the page of this thread, if it is in a frame: the nearest first.
    static ABOVE: RefCell<Option<Rc<Vec<Url>>>> = const { RefCell::new(None) };
    static AWAY: Cell<Away> = const { Cell::new(Away::Usual) };
    /// What the page of this thread has to say to the one around it.
    static UPS: RefCell<Vec<Up>> = const { RefCell::new(Vec::new()) };
    /// What was fetched for a frame of the page's own, and is to be a page apart all the same: a PDF,
    /// whose viewer no script of the page is to reach.
    static HELD: RefCell<Option<(NodeId, Resource)>> = const { RefCell::new(None) };
    /// Wakes this thread out of waiting for its window.
    static WAKER: RefCell<Option<Arc<dyn Fn() + Send + Sync>>> = const { RefCell::new(None) };
    static VISIBLE: Cell<bool> = const { Cell::new(true) };
    /// What forms send into frames and to the page around, until it is asked for (see `send_with`).
    #[allow(clippy::type_complexity)]
    static SENDS: RefCell<Vec<(Option<NodeId>, Url, (String, Vec<u8>), Url)>> = const { RefCell::new(Vec::new()) };
    /// When the user last did something to the page of this thread.
    static ACTED: Cell<Option<Instant>> = const { Cell::new(None) };
}

// ───────────────────────────── the page in a frame ─────────────────────────────

/// The page of this thread is in a frame, held by documents at these addresses.
pub fn set_above(list: Vec<Url>, away: Away) {
    AWAY.with(|a| a.set(away));
    ABOVE.with(|a| *a.borrow_mut() = Some(Rc::new(list)));
}

/// The documents that hold the page of this thread, the nearest first, if it is in a frame.
pub fn above() -> Option<Rc<Vec<Url>>> {
    ABOVE.with(|a| a.borrow().clone())
}

pub fn framed() -> bool {
    ABOVE.with(|a| a.borrow().is_some())
}

/// May a document that came with these headers be shown where the page of this thread is? In a
/// frame, each of the documents around it has to be one that it lets hold it.
pub fn may_show(headers: &[(String, String)], url: &Url) -> bool {
    above().is_none_or(|list| list.iter().all(|holder| crate::csp::may_be_framed(headers, url, holder)))
}

/// This thread is woken so, when one of its frames has something to tell.
pub fn set_waker(wake: impl Fn() + Send + Sync + 'static) {
    WAKER.with(|w| *w.borrow_mut() = Some(Arc::new(wake)));
}

/// The way to wake this thread, if it waits for its window.
pub fn woken() -> Option<Arc<dyn Fn() + Send + Sync>> {
    WAKER.with(|w| w.borrow().clone())
}

pub fn is_visible() -> bool {
    VISIBLE.with(|v| v.get())
}

/// The user pressed a button or a key on the page of this thread.
pub fn acted() {
    ACTED.with(|a| a.set(Some(Instant::now())));
}

/// Has the user done something on the page of this thread, a moment ago?
pub fn lately() -> bool {
    ACTED.with(|a| a.get()).is_some_and(|t| t.elapsed() < ACTING)
}

/// What the user did has been answered, and allows no more.
pub fn spend() {
    ACTED.with(|a| a.set(None));
}

/// As if nobody had touched the page for a while.
#[cfg(test)]
pub fn unacted() {
    ACTED.with(|a| a.set(None));
}

/// A script of the page of this thread sends a message to the page around it, or to the outermost.
pub fn say_up(data: Message, origin: String, target: String, top: bool) {
    if framed() {
        UPS.with(|u| u.borrow_mut().push(Up::Post { data, origin, target, top, relayed: false }));
    }
}

/// A script of the page of this thread, or a link in it, sends the page around it somewhere, or the
/// outermost. That is for a page of the same origin to do, or for one the user has just acted on.
pub fn go_up(url: Url, top: bool, from: &Url) -> bool {
    let Some(list) = above() else { return false };
    let holder = if top { list.last() } else { list.first() };
    let own = holder.is_some_and(|h| h.origin() == from.origin());
    let lately = lately();
    let may = match AWAY.with(|a| a.get()) {
        Away::Usual => own || lately,
        Away::Acted => lately,
        Away::Free => true,
        Away::Never => false,
    };
    if !may || !matches!(url.scheme(), "http" | "https") {
        return false;
    }
    let body = sent_with(None, &url);
    UPS.with(|u| u.borrow_mut().push(Up::Go { url, top, body }));
    true
}

/// A form is sent into the frame of an element, or (with `None`) to the page around this one: this goes
/// with the request for the address, which follows.
pub fn send_with(to: Option<NodeId>, url: &Url, body: Option<(String, Vec<u8>)>, from: &Url) {
    SENDS.with(|s| {
        s.borrow_mut().retain(|k| k.0 != to);
        if let Some(body) = body {
            s.borrow_mut().push((to, url.clone(), body, from.clone()));
        }
    });
}

/// What was to go with the request for an address, which is now made.
pub fn sent_with(to: Option<NodeId>, url: &Url) -> Option<(String, Vec<u8>)> {
    sending(to, url).map(|s| s.0)
}

fn sending(to: Option<NodeId>, url: &Url) -> Option<((String, Vec<u8>), Url)> {
    SENDS.with(|s| {
        let mut s = s.borrow_mut();
        let i = s.iter().position(|k| k.0 == to)?;
        let k = s.swap_remove(i);
        (k.1 == *url).then_some((k.2, k.3))
    })
}

/// What the page of this thread has said to the one around it since this was last asked.
pub fn take_ups() -> Vec<Up> {
    UPS.with(|u| std::mem::take(&mut *u.borrow_mut()))
}

// ───────────────────────────── the frames of a page ─────────────────────────────

/// A new page on this thread: the frames of the old one end.
pub fn new_page(live: bool) {
    APART.with(|a| {
        let mut a = a.borrow_mut();
        let ending: Vec<Weak<()>> = a.ending.iter().cloned().chain(a.kids.values().map(|k| k.thread.clone())).filter(|t| t.strong_count() > 0).collect();
        let loads = a.loads;
        *a = Apart { live, loads, ending, ..Apart::new() };
    });
    UPS.with(|u| u.borrow_mut().clear());
}

/// Whether the page of this thread is on show: its frames paint only then.
pub fn visible(on: bool) {
    VISIBLE.with(|v| v.set(on));
    crate::service::visible(on);
    APART.with(|a| a.borrow().kids.values().filter(|k| k.shown).for_each(|k| k.remote.send(Cmd::Visible(on))));
}

/// How many frames of other origins the page of this thread holds.
pub fn count() -> usize {
    APART.with(|a| a.borrow().kids.len())
}

/// How many threads of frames that are gone have not ended yet.
#[cfg(test)]
pub fn ending() -> usize {
    APART.with(|a| a.borrow().ending.iter().filter(|t| t.strong_count() > 0).count())
}

/// Keep what was fetched for the frame of an element until a page is started for it.
pub fn hold(el: NodeId, r: Resource) {
    HELD.with(|h| *h.borrow_mut() = Some((el, r)));
}

/// Is there something kept for the frame of an element?
pub fn holds(el: NodeId) -> bool {
    HELD.with(|h| h.borrow().as_ref().is_some_and(|h| h.0 == el))
}

/// Start a page for the frame of an element, at an address of another origin than the page's, or
/// with what is held for it.
/// `above` are the documents that will hold it, the nearest first, and `room` what it will
/// probably have. Answers false if there are too many already.
pub fn open(el: NodeId, url: Url, mut above: Vec<Url>, room: (f32, f32), away: Away) -> bool {
    if let Some(more) = self::above() {
        above.extend(more.iter().cloned());
    }
    let held = HELD.with(|h| h.borrow_mut().take()).filter(|h| h.0 == el);
    APART.with(|a| {
        let mut a = a.borrow_mut();
        a.end(el);
        if above.len() >= DEEPEST || a.kids.len() >= MOST || ALIVE.load(Ordering::Relaxed) >= MOST_ALIVE {
            return false;
        }
        ALIVE.fetch_add(1, Ordering::Relaxed);
        let (heard, loads, waker) = (a.tx.clone(), crate::loads::waker(), WAKER.with(|w| w.borrow().clone()));
        let alive = Arc::new(());
        let thread = Arc::downgrade(&alive);
        let remote = crate::tabhost::spawn(move || {
            let _ = &alive;
            let _ = heard.send(());
            loads();
            if let Some(w) = &waker {
                w();
            }
        });
        a.loads += 1;
        let scale = crate::css::device_scale();
        let kid = Kid { remote, url: url.clone(), room: (room.0.max(1.0), room.1.max(1.0), scale), scroll: 0.0, height: 0.0, picture: None, caret: None, drawn: (0, 0), floats: Vec::new(), around: None, loaded: false, owed: 0, load: a.loads, link: (None, Cursor::Auto), editable: Editable::default(), shown: true, thread };
        kid.remote.send(Cmd::Far(Down::Framed(above, away)));
        kid.remote.send(Cmd::Visible(VISIBLE.with(|v| v.get())));
        kid.view();
        if let Some((_, r)) = held {
            kid.remote.send(Cmd::Far(Down::Holds(url.clone(), Box::new(r))));
        }
        if let Some((body, from)) = sending(Some(el), &url) {
            kid.remote.send(Cmd::Far(Down::Sends { url: url.clone(), body, from }));
        }
        kid.remote.send(Cmd::Load { id: kid.load, url, push: false, start_page: None, live: a.live });
        a.kids.insert(el, kid);
        true
    })
}

/// The frame of an element is gone, or is to show something that is the page's own.
pub fn close(el: NodeId) {
    APART.with(|a| a.borrow_mut().end(el));
}

/// Send the page in a frame somewhere else. Answers whether there is one.
pub fn go(el: NodeId, url: Url) -> bool {
    APART.with(|a| {
        let mut a = a.borrow_mut();
        a.loads += 1;
        let (id, live) = (a.loads, a.live);
        let Some(kid) = a.kids.get_mut(&el) else { return false };
        (kid.load, kid.loaded) = (id, false);
        if let Some((body, from)) = sending(Some(el), &url) {
            kid.remote.send(Cmd::Far(Down::Sends { url: url.clone(), body, from }));
        }
        kid.remote.send(Cmd::Load { id, url, push: true, start_page: None, live });
        true
    })
}

/// A script sends a message to the page in a frame.
pub fn post(el: NodeId, data: Message, origin: String, target: String) {
    APART.with(|a| {
        if let Some(kid) = a.borrow_mut().kids.get_mut(&el) {
            kid.owed += 1;
            kid.remote.send(Cmd::Far(Down::Post { data, origin, target }));
        }
    });
}

/// Is a frame still loading, or seeing to a message, or is there news of one for scripts?
pub fn busy() -> bool {
    APART.with(|a| {
        let a = a.borrow();
        // A page whose thread is no more is not going to say anything.
        !a.news.is_empty() || a.kids.values().any(|k| (!k.loaded || k.owed > 0) && k.thread.strong_count() > 0)
    })
}

/// The next thing to tell scripts of the frames.
pub fn next_news() -> Option<News> {
    APART.with(|a| a.borrow_mut().news.pop_front())
}

/// What the frames want of the window, since this was last asked.
pub fn passed() -> Vec<Pass> {
    APART.with(|a| std::mem::take(&mut a.borrow_mut().passed))
}

/// The caret in that picture.
pub fn caret(el: NodeId) -> Option<crate::caret::Caret> {
    APART.with(|a| a.borrow().kids.get(&el).and_then(|k| k.caret.clone()))
}

/// The picture to draw in the frame of an element.
pub fn picture(el: NodeId) -> Option<Rc<Image>> {
    APART.with(|a| a.borrow().kids.get(&el).and_then(|k| k.picture.clone()))
}

/// The frames of a page that are drawn, and have a page in them to look through.
pub fn shown() -> Vec<NodeId> {
    APART.with(|a| a.borrow().kids.iter().filter(|(_, k)| k.shown && k.loaded).map(|(&el, _)| el).collect())
}

/// Look for something in the page of a frame.
pub fn find(el: NodeId, ask: &crate::find::Ask, at: Option<usize>) {
    APART.with(|a| {
        if let Some(kid) = a.borrow().kids.get(&el) {
            kid.remote.send(Cmd::Far(Down::Find { ask: ask.clone(), at }));
        }
    });
}

/// The bar for finding was closed.
pub fn find_done() {
    APART.with(|a| a.borrow().kids.values().for_each(|k| k.remote.send(Cmd::FindDone)));
}

/// What the frames have found since this was last asked.
pub fn found() -> Vec<(NodeId, usize)> {
    APART.with(|a| std::mem::take(&mut a.borrow_mut().found))
}

/// Cut, copy or paste in the frame that has the keyboard, if one has.
pub fn edit(what: crate::interact::Edit) -> bool {
    APART.with(|a| {
        let a = a.borrow();
        let kid = a.focus.and_then(|el| a.kids.get(&el));
        kid.inspect(|k| k.remote.send(Cmd::Edit(what))).is_some()
    })
}

/// What the frame that has the keyboard has for the Edit menu to act on, if one has it.
pub fn editable() -> Option<Editable> {
    APART.with(|a| {
        let a = a.borrow();
        a.focus.and_then(|el| a.kids.get(&el)).map(|k| k.editable)
    })
}

/// Something to be done about what a menu was last opened at: if that was in a frame, the page in it
/// is told, and there is nothing left to do here.
pub fn hand_on(cmd: Cmd) -> Option<Cmd> {
    APART.with(|a| {
        let a = a.borrow();
        let Some(kid) = a.asked.and_then(|el| a.kids.get(&el)) else { return Some(cmd) };
        kid.remote.send(cmd);
        None
    })
}

/// The pointer left the page.
pub fn left() {
    APART.with(|a| {
        let mut a = a.borrow_mut();
        if let Some(kid) = a.hover.take().and_then(|el| a.kids.get(&el)) {
            kid.remote.send(Cmd::Leave);
        }
    });
}

/// Something of the page itself takes the keyboard.
pub fn unfocus() {
    APART.with(|a| {
        let mut a = a.borrow_mut();
        if let Some(kid) = a.focus.take().and_then(|el| a.kids.get(&el)) {
            kid.remote.send(Cmd::Far(Down::Blur));
        }
    });
}

/// Is the element in the page, or in a document that a frame of the page shows?
fn held(dom: &Dom, el: NodeId) -> bool {
    if el >= dom.nodes.len() {
        return false;
    }
    let mut top = dom.top(el);
    for _ in 0..64 {
        if top == Dom::ROOT {
            return true;
        }
        match dom.frames.get(&top) {
            Some(&frame) => top = dom.top(frame),
            None => return false,
        }
    }
    false
}

/// A page as its thread painted it, as a picture for the page around it to draw.
fn pictured(frame: &crate::tabhost::Frame) -> Image {
    let mut rgba = Vec::with_capacity(frame.px.len() * 4);
    for p in &frame.px {
        rgba.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]);
    }
    let mut img = Image::new(frame.w as u32, frame.h as u32, rgba);
    // Scripts of the page around it never see these pixels.
    img.open = false;
    img
}

fn boxes<'a>(b: &'a LBox, f: &mut dyn FnMut(&'a LBox)) {
    f(b);
    for a in b.lines.iter().flat_map(|l| &l.frags) {
        if let crate::layout::FragKind::Atomic(a) = &a.kind {
            boxes(a, f);
        }
    }
    b.children.iter().for_each(|c| boxes(c, f));
}

/// Take in what the pages in the frames have sent: pictures to draw, news for the page's scripts,
/// and what they ask of their window, which the page is. `dom` is the page's and `at` its address.
/// Answers where a frame sends the page itself, if one does.
pub fn gather(dom: &Dom, at: &Url) -> Option<crate::forms::Request> {
    if count() == 0 {
        return None;
    }
    let mine = crate::js::origin_text(at);
    let embedded = framed();
    let (mut goes, mut away) = (Vec::new(), None);
    APART.with(|a| {
        let mut a = a.borrow_mut();
        let a = &mut *a;
        while a.rx.try_recv().is_ok() {}
        // A frame whose element has left the page ends.
        let gone: Vec<NodeId> = a.kids.keys().copied().filter(|&el| !held(dom, el)).collect();
        a.changed |= !gone.is_empty();
        gone.into_iter().for_each(|el| a.end(el));
        for (&el, kid) in a.kids.iter_mut() {
            let notes: Vec<Note> = kid.remote.rx.try_iter().collect();
            for note in notes {
                match note {
                    Note::Loaded { id, url, .. } if id == kid.load => {
                        (kid.loaded, kid.url, kid.scroll) = (true, url, 0.0);
                        a.news.push_back(News::Load(el));
                    }
                    Note::Stayed { id } if id == kid.load => {
                        kid.loaded = true;
                        a.news.push_back(News::Load(el));
                    }
                    Note::Frame(frame) => {
                        (kid.height, kid.scroll, kid.editable, kid.drawn) = (frame.height, frame.scroll, frame.editable, (frame.w, frame.h));
                        kid.picture = Some(Rc::new(pictured(&frame)));
                        kid.caret = frame.caret;
                        a.changed = true;
                    }
                    Note::Link(link, cursor) => {
                        kid.link = (link.clone(), cursor);
                        if a.hover == Some(el) {
                            a.passed.push(Pass::Link(link, cursor));
                        }
                    }
                    // The page in the frame goes elsewhere by itself: a link in it, or a script.
                    Note::Navigate(url) => goes.push((el, url)),
                    Note::UrlChanged(url) => kid.url = url,
                    Note::ScrollTo(y, height) => {
                        kid.height = height;
                        kid.scroll_to(y);
                    }
                    Note::WheelUnhandled(dy) => {
                        if !kid.scroll_to(kid.scroll + dy) {
                            a.passed.push(Pass::Wheel(dy));
                        }
                    }
                    Note::KeyUnhandled(name) => {
                        let page = kid.room.1 * 0.9;
                        let by = match name.as_str() {
                            "ArrowDown" => 40.0,
                            "ArrowUp" => -40.0,
                            "PageDown" | " " => page,
                            "PageUp" => -page,
                            "Home" => -f32::MAX,
                            "End" => f32::MAX,
                            _ => 0.0,
                        };
                        if by == 0.0 || !kid.scroll_to(kid.scroll + by) {
                            a.passed.push(Pass::Key(name));
                        }
                    }
                    Note::OpenTab(url) => a.passed.push(Pass::Open(url)),
                    Note::Notice(text) => a.passed.push(Pass::Notice(text)),
                    Note::Choose(ask, to) => a.passed.push(Pass::Choose(ask, to)),
                    Note::Folders(from, at, paths, to) => a.passed.push(Pass::Folders(from, at, paths, to)),
                    Note::Floats(all) => {
                        kid.floats = all;
                        a.changed = true;
                    }
                    Note::Dropped(files) => a.passed.push(Pass::Dropped(files)),
                    Note::Spot(spot) => a.passed.push(Pass::Spot(el, spot)),
                    Note::Up(Up::Found { of, .. }) => a.found.push((el, of)),
                    Note::Up(Up::Heard) => kid.owed = kid.owed.saturating_sub(1),
                    // What is meant for the outermost page goes on up, if this is not it.
                    Note::Up(Up::Post { data, origin, target, top: true, .. }) if embedded => {
                        UPS.with(|u| u.borrow_mut().push(Up::Post { data, origin, target, top: true, relayed: true }));
                    }
                    Note::Up(Up::Post { data, origin, target, top, relayed }) => {
                        // Only the origin it was meant for gets to see it.
                        if (target == "*" || target == mine) && a.news.len() < 4096 {
                            a.news.push_back(News::Message { el, data, origin, top, relayed });
                        }
                    }
                    Note::Up(Up::Go { url, top: true, body }) if embedded => UPS.with(|u| u.borrow_mut().push(Up::Go { url, top: true, body })),
                    Note::Up(Up::Go { url, body, .. }) => away = Some((url, body)),
                    _ => {}
                }
            }
        }
    });
    for (el, url) in goes {
        // The page's policy has a say in where its frames go, too; and no page takes itself to a file of the user's.
        if matches!(url.scheme(), "http" | "https" | "about" | "data" | "blob") && crate::csp::within(dom.top(el), || crate::csp::frame(&url)) {
            go(el, url);
        }
    }
    away
}

impl Page {
    /// Take in what the pages in the frames have sent; the page is drawn again if their pictures changed.
    pub(crate) fn far_news(&mut self) {
        if let Some(to) = gather(&self.dom, &self.url) {
            self.pending_nav = Some(to);
        }
        self.repaint |= APART.with(|a| std::mem::take(&mut a.borrow_mut().changed));
    }

    /// Tell the pages in the frames how much room they have, now that the page is laid out.
    pub(crate) fn far_rooms(&mut self) {
        if count() == 0 {
            return;
        }
        let mut found: HashMap<NodeId, (f32, f32)> = HashMap::default();
        let roots = self.root.iter().chain(self.frames.values().map(|f| &*f.root));
        APART.with(|a| {
            let mut a = a.borrow_mut();
            for root in roots {
                boxes(root, &mut |b| {
                    if let (Kind::Replaced(Replaced::Empty), Some(el)) = (&b.kind, b.node) {
                        if a.kids.contains_key(&el) {
                            found.insert(el, (b.w, b.h));
                        }
                    }
                });
            }
            let (scale, visible) = (crate::css::device_scale(), VISIBLE.with(|v| v.get()));
            for (el, kid) in a.kids.iter_mut() {
                let room = found.get(el).filter(|r| r.0 >= 1.0 && r.1 >= 1.0);
                // What has no box is not drawn, and need not be painted.
                if kid.shown != room.is_some() {
                    kid.shown = room.is_some();
                    kid.remote.send(Cmd::Visible(visible && kid.shown));
                }
                if let Some(&(w, h)) = room.filter(|r| (r.0, r.1, scale) != kid.room) {
                    kid.room = (w, h, scale);
                    kid.scroll = kid.scroll.min((kid.height - h).max(0.0));
                    kid.view();
                }
            }
        });
    }

    /// Wait for the frames to be there and painted for the room they have: for a page that is
    /// drawn once and for all. Not for ever.
    pub(crate) fn far_settle(&mut self) {
        let until = Instant::now() + PATIENCE;
        loop {
            self.far_news();
            let ready = APART.with(|a| {
                let a = a.borrow();
                a.kids.values().filter(|k| k.shown).all(|k| {
                    let px = |v: f32| ((v * k.room.2).round().max(1.0)) as usize;
                    k.thread.strong_count() == 0 || (k.loaded && k.picture.is_some() && k.drawn == (px(k.room.0), px(k.room.1)))
                })
            });
            let left = until.saturating_duration_since(Instant::now());
            if ready || left.is_zero() {
                break;
            }
            APART.with(|a| {
                let _ = a.borrow().rx.recv_timeout(left.min(Duration::from_millis(100)));
            });
        }
    }

    /// Where the corner of a frame of another origin is in the page.
    fn far_corner(&self, el: NodeId) -> Option<(f32, f32)> {
        if el >= self.dom.nodes.len() {
            return None;
        }
        let doc = self.dom.top(el);
        let (corner, place) = (self.corner(doc)?, crate::frames::place(self.laid(doc)?.0, el)?);
        Some((corner.0 + place.0, corner.1 + place.1))
    }

    /// Tell the page in a frame how much of the window there is around it, for its lists and the like.
    fn far_around(&self, el: NodeId) {
        let Some(at) = self.far_corner(el) else { return };
        let r = self.room_around();
        let r = (r.0 - at.0, r.1 - at.1, r.2 - at.0, r.3 - at.1);
        APART.with(|a| {
            if let Some(kid) = a.borrow_mut().kids.get_mut(&el).filter(|k| k.around != Some(r)) {
                kid.around = Some(r);
                kid.remote.send(Cmd::Far(Down::Around(r)));
            }
        });
    }

    /// What reaches out of the frames of other origins, and where the corner of its frame is.
    pub(crate) fn far_floats(&self) -> Vec<(NodeId, (f32, f32), Vec<crate::floats::Float>)> {
        let all: Vec<_> = APART.with(|a| a.borrow().kids.iter().filter(|k| k.1.shown && !k.1.floats.is_empty()).map(|(&el, k)| (el, k.floats.clone())).collect());
        all.into_iter().filter_map(|(el, f)| Some((el, self.far_corner(el)?, f))).collect()
    }

    fn far_float(&self, x: f32, y: f32) -> Option<(NodeId, (f32, f32))> {
        let (el, at, _) = self.far_floats().into_iter().find(|(_, at, all)| all.iter().any(|f| f.holds(x - at.0, y - at.1)))?;
        let scroll = APART.with(|a| a.borrow().kids.get(&el).map(|k| k.scroll))?;
        Some((el, (x - at.0, y - at.1 + scroll)))
    }

    /// The frame of another origin at a point of the page, and the point in the document it shows.
    fn far_under(&self, x: f32, y: f32) -> Option<(NodeId, (f32, f32))> {
        if count() == 0 {
            return None;
        }
        if let Some(at) = self.far_float(x, y) {
            return Some(at);
        }
        let (el, at) = self.find_in_box(x, y)?;
        let scroll = APART.with(|a| a.borrow().kids.get(&el).map(|k| k.scroll))?;
        Some((el, (at.0, at.1 + scroll)))
    }

    /// The button went down: in a frame of another origin? Then it is that page's to see to, and it
    /// has the keyboard from now on.
    pub(crate) fn far_press(&mut self, net: &mut Net, fonts: &mut Fonts, x: f32, y: f32, clicks: u32) -> bool {
        if count() == 0 {
            return false;
        }
        let under = self.far_hold(net, fonts, x, y);
        APART.with(|a| a.borrow_mut().pressed = under.map(|u| u.0));
        let Some((el, at)) = under else { return false };
        self.far_around(el);
        APART.with(|a| {
            let a = a.borrow();
            if let Some(kid) = a.kids.get(&el) {
                kid.remote.send(Cmd::Press { x: at.0, y: at.1, clicks });
            }
        });
        true
    }

    /// A button went down: a frame of another origin there has the keyboard from now on, and no other has.
    fn far_hold(&mut self, net: &mut Net, fonts: &mut Fonts, x: f32, y: f32) -> Option<(NodeId, (f32, f32))> {
        let under = self.far_under(x, y);
        let el = under.map(|u| u.0);
        if el.is_none() || APART.with(|a| a.borrow().focus) != el {
            unfocus();
        }
        if el.is_some() {
            if self.dom.ui.focus.is_some() {
                self.focus(net, fonts, None, false);
            }
            APART.with(|a| a.borrow_mut().focus = el);
        }
        under
    }

    /// The other button went down or up: in a frame of another origin? Then the page in it sees to it.
    pub(crate) fn far_other(&mut self, net: &mut Net, fonts: &mut Fonts, t: &Turn) -> bool {
        if count() == 0 {
            return false;
        }
        let (el, at) = if t.down {
            let under = self.far_hold(net, fonts, t.x, t.y);
            APART.with(|a| {
                let mut a = a.borrow_mut();
                (a.other, a.asked) = (under.map(|u| u.0), under.map(|u| u.0));
            });
            let Some(under) = under else { return false };
            under
        } else {
            let Some(el) = APART.with(|a| a.borrow_mut().other.take()) else { return false };
            (el, self.far_under(t.x, t.y).filter(|u| u.0 == el).map_or((-1.0, -1.0), |u| u.1))
        };
        APART.with(|a| {
            if let Some(kid) = a.borrow().kids.get(&el) {
                // Let go of outside the frame, it opens no menu.
                kid.remote.send(Cmd::Other(Turn { x: at.0, y: at.1, ask: t.ask.filter(|_| at.0 >= 0.0), ..*t }));
            }
        });
        true
    }

    /// The key for the menu, while a frame of another origin has the keyboard.
    pub(crate) fn far_menu_key(&mut self, name: &str, mods: u32, down: bool, id: u64) -> bool {
        APART.with(|a| {
            let mut a = a.borrow_mut();
            a.asked = a.focus.filter(|el| a.kids.contains_key(el));
            let Some(kid) = a.asked.and_then(|el| a.kids.get(&el)) else { return false };
            kid.remote.send(Cmd::MenuKey { name: name.to_string(), mods, down, id });
            true
        })
    }

    /// What is at a place in a frame, as the page around it has it.
    pub(crate) fn far_spot(&self, el: NodeId, mut spot: crate::interact::Spot) -> Option<crate::interact::Spot> {
        let (url, scroll) = APART.with(|a| a.borrow().kids.get(&el).map(|k| (k.url.clone(), k.scroll)))?;
        if !spot.framed {
            (spot.framed, spot.frame) = (true, crate::interact::aside::openable(&url));
        }
        if let Some(at) = &mut spot.at {
            let doc = self.dom.top(el);
            let (corner, place) = (self.corner(doc)?, crate::frames::place(self.laid(doc)?.0, el)?);
            *at = (at.0 + place.0 + corner.0, at.1 - scroll + place.1 + corner.1);
        }
        Some(spot)
    }

    /// The button came up: the frame it went down in hears of it, wherever the pointer is now.
    pub(crate) fn far_release(&mut self, x: f32, y: f32, clicks: u32) -> bool {
        let Some(el) = APART.with(|a| a.borrow_mut().pressed.take()) else { return false };
        let at = self.far_under(x, y).filter(|u| u.0 == el).map_or((-1.0, -1.0), |u| u.1);
        APART.with(|a| {
            if let Some(kid) = a.borrow().kids.get(&el) {
                kid.remote.send(Cmd::Release { x: at.0, y: at.1, clicks });
            }
        });
        true
    }

    /// The pointer moved: over a frame of another origin? Then the link under it and its shape
    /// are those the page in the frame last told of.
    pub(crate) fn far_hover(&mut self, x: f32, y: f32) -> Option<(Option<Url>, Cursor)> {
        if count() == 0 {
            return None;
        }
        let under = self.far_under(x, y);
        let out = APART.with(|a| {
            let mut a = a.borrow_mut();
            let was = a.hover;
            a.hover = under.map(|u| u.0);
            if let Some(kid) = was.filter(|w| a.hover != Some(*w)).and_then(|w| a.kids.get(&w)) {
                kid.remote.send(Cmd::Leave);
            }
            let (el, at) = under?;
            let kid = a.kids.get(&el)?;
            kid.remote.send(Cmd::Hover(at.0, at.1));
            Some((kid.link.clone(), was != Some(el)))
        });
        let (link, entered) = out?;
        if entered {
            self.pointer_left();
        }
        Some(link)
    }

    /// Files are held over the page, or were dropped on it, in a frame of another origin: the page in it is told.
    pub(crate) fn far_files(&mut self, at: Option<(f32, f32)>, dropped: Option<&[std::path::PathBuf]>) -> bool {
        if count() == 0 {
            return false;
        }
        let under = at.and_then(|p| self.far_under(p.0, p.1));
        APART.with(|a| {
            let mut a = a.borrow_mut();
            let was = std::mem::replace(&mut a.dragged, under.map(|u| u.0).filter(|_| dropped.is_none()));
            if let Some(kid) = was.filter(|w| under.map(|u| u.0) != Some(*w)).and_then(|w| a.kids.get(&w)) {
                kid.remote.send(Cmd::Drag(None));
            }
            let Some((kid, at)) = under.and_then(|u| Some((a.kids.get(&u.0)?, u.1))) else { return false };
            kid.remote.send(match dropped {
                Some(paths) => Cmd::Drop(at, paths.to_vec()),
                None => Cmd::Drag(Some(at)),
            });
            true
        })
    }

    /// The wheel turned over a frame of another origin: the page in it scrolls, if it can.
    pub(crate) fn far_wheel(&mut self, x: f32, y: f32, dy: f32) -> bool {
        let Some((el, at)) = self.far_under(x, y) else { return false };
        APART.with(|a| {
            if let Some(kid) = a.borrow().kids.get(&el) {
                kid.remote.send(Cmd::Wheel(at.0, at.1, dy));
            }
        });
        true
    }

    /// A key went down or up while a frame of another origin has the keyboard.
    pub(crate) fn far_key(&mut self, name: &str, text: &str, mods: u32, down: bool) -> bool {
        if count() == 0 {
            return false;
        }
        if let Some(el) = APART.with(|a| a.borrow().focus) {
            self.far_around(el);
        }
        APART.with(|a| {
            let a = a.borrow();
            let Some(kid) = a.focus.and_then(|el| a.kids.get(&el)) else { return false };
            kid.remote.send(Cmd::Key { name: name.to_string(), text: text.to_string(), mods, down });
            true
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paint::Canvas;
    use std::sync::Mutex;

    /// A little web server that answers by looking at the whole request.
    fn serve(answer: impl Fn(&str, &str) -> String + Send + Sync + 'static) -> Url {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let answer = Arc::new(answer);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let answer = answer.clone();
                std::thread::spawn(move || {
                    // All of the request is read before it is answered, or the answer may be lost.
                    let (mut all, mut buf) = (Vec::new(), [0u8; 8192]);
                    loop {
                        let n = stream.read(&mut buf).unwrap_or(0);
                        all.extend_from_slice(&buf[..n]);
                        let text = String::from_utf8_lossy(&all);
                        let whole = text.split_once("\r\n\r\n").is_some_and(|(head, body)| {
                            let length = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length: ").and_then(|v| v.trim().parse::<usize>().ok()));
                            body.len() >= length.unwrap_or(0)
                        });
                        if whole || n == 0 {
                            break;
                        }
                    }
                    let head = String::from_utf8_lossy(&all).to_string();
                    let path = head.split(' ').nth(1).unwrap_or("/").to_string();
                    let _ = stream.write_all(answer(&head, &path).as_bytes());
                });
            }
        });
        Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap()
    }

    fn html(headers: &str, body: &str) -> String {
        format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
    }

    struct Shown {
        net: Net,
        fonts: Fonts,
        page: Page,
    }

    impl Shown {
        fn once(url: &Url) -> Shown {
            let (mut net, mut fonts) = (Net::default(), Fonts::new());
            let page = Page::load(url, &mut net, &mut fonts, 800.0, 600.0);
            Shown { net, fonts, page }
        }
        fn live(url: &Url) -> Shown {
            let (mut net, mut fonts) = (Net::default(), Fonts::new());
            let page = Page::load_live(url, &mut net, &mut fonts, 800.0, 600.0);
            Shown { net, fonts, page }
        }
        fn title(&self) -> String {
            self.page.dom.find_tag("title").map(|t| self.page.dom.text_content(t)).unwrap_or_default()
        }
        /// The colour at a point of the page as it is painted now.
        fn pixel(&mut self, x: usize, y: usize) -> u32 {
            self.page.layout(&mut self.net, &mut self.fonts, 800.0, 600.0);
            let mut canvas = Canvas::new(800, 600);
            self.page.paint(&mut canvas, &mut self.fonts, 0.0, 0.0);
            canvas.px[y * 800 + x] & 0xFF_FFFF
        }
        /// Let time pass until something holds, for a few seconds at most.
        fn until(&mut self, mut holds: impl FnMut(&mut Shown) -> bool) -> bool {
            for _ in 0..1500 {
                self.page.pump(&mut self.net, &mut self.fonts, 0.0, 800.0, 600.0);
                if holds(self) {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(4));
            }
            false
        }
    }

    const BLUE: &str = "<!DOCTYPE html><body style='margin:0;background:#0000ff'>";
    const RED: &str = "<!DOCTYPE html><body style='margin:0;background:#ff0000'>";

    /// A page that holds, in a frame of 200 by 100 at its corner, what another origin has at `path`.
    fn around(other: &Url, path: &str, script: &'static str) -> Url {
        around_as(other, path, "", script)
    }

    /// The same, with more said on the frame's element.
    fn around_as(other: &Url, path: &str, more: &'static str, script: &'static str) -> Url {
        let frame = other.join(path).unwrap();
        serve(move |_, _| html("", &format!("<!DOCTYPE html><title>-</title><body style='margin:0'><script>var log=[];const say=x=>{{log.push(x);document.title=log.join('|')}}</script><iframe id=f name=f src='{frame}' {more} width=200 height=100 style='border:0;display:block'></iframe><script>const f=document.getElementById('f');{script}</script>")))
    }

    #[test]
    fn a_frame_of_another_origin_is_a_page_of_its_own() {
        let other = serve(|_, _| html("", BLUE));
        let url = around(&other, "/", "f.addEventListener('load',()=>say('load'));say(String(f.contentDocument));for(const read of [()=>f.contentWindow.document,()=>f.contentWindow.location.href,()=>f.contentWindow.eval,()=>{f.contentWindow.x=1}]){try{read();say('read')}catch(e){say(e.name)}}say([f.contentWindow.closed,f.contentWindow.length,f.contentWindow.frames===f.contentWindow,f.contentWindow.top===window,f.contentWindow.parent===window,typeof f.contentWindow.postMessage].join())");
        let mut p = Shown::once(&url);
        assert_eq!(p.title(), "null|SecurityError|SecurityError|SecurityError|SecurityError|false,0,true,true,true,function|load");
        assert_eq!(count(), 1);
        // Its picture is in the frame's box, and nowhere else.
        assert_eq!(p.pixel(100, 50), 0x0000FF);
        assert_eq!(p.pixel(199, 99), 0x0000FF);
        assert_eq!(p.pixel(210, 50), 0xFFFFFF);
        assert_eq!(p.pixel(100, 110), 0xFFFFFF);
        // Nothing of its document is in the page's own tree.
        assert!(p.page.dom.frames.is_empty());
    }

    #[test]
    fn messages_cross_as_copies_with_their_origin() {
        // The page in the frame says what it sees of the page around it, then answers what it is sent.
        let other = serve(|_, _| {
            html("", "<!DOCTYPE html><script>let seen;try{parent.document;seen='read'}catch(e){seen=e.name}\
                parent.postMessage({hello:[window.top!==window,window.parent===window.top,frameElement,location.ancestorOrigins.length,seen]},'*');\
                parent.postMessage('lost','http://127.0.0.1:1');\
                addEventListener('message',e=>e.source.postMessage({got:e.data,from:e.origin,same:e.source===parent,when:e.data.when instanceof Date},e.origin))</script>")
        });
        let url = around(
            &other,
            "/",
            "const o=new URL(f.src).origin;addEventListener('message',e=>{say(JSON.stringify(e.data)+' from '+(e.origin===o)+' by '+(e.source===f.contentWindow));\
            if(e.data.hello){f.contentWindow.postMessage('lost','http://127.0.0.1:1');f.contentWindow.postMessage({n:1,when:new Date(5)},o);f.contentWindow.postMessage('all','*')}})",
        );
        let p = Shown::once(&url);
        let me = crate::js::origin_text(&url);
        assert_eq!(
            p.title(),
            format!(
                "{{\"hello\":[true,true,null,1,\"SecurityError\"]}} from true by true|{{\"got\":{{\"n\":1,\"when\":\"1970-01-01T00:00:00.005Z\"}},\"from\":\"{me}\",\"same\":true,\"when\":true}} from true by true|{{\"got\":\"all\",\"from\":\"{me}\",\"same\":true,\"when\":false}} from true by true"
            )
        );
    }

    #[test]
    fn a_click_in_the_frame_is_for_the_page_in_it() {
        let other = serve(|_, path| match path {
            "/next" => html("", RED),
            _ => html("", "<!DOCTYPE html><body style='margin:0;background:#0000ff'><a href=/next style='display:block;width:200px;height:100px'>on</a>"),
        });
        let url = around(&other, "/", "f.addEventListener('load',()=>say('load'));document.body.addEventListener('mousedown',()=>say('down'))");
        let mut p = Shown::live(&url);
        assert!(p.until(|p| p.title() == "load" && p.pixel(100, 50) == 0x0000FF), "{}", p.title());
        p.page.pointer_down(&mut p.net, &mut p.fonts, 100.0, 50.0, 1);
        p.page.pointer_up(&mut p.net, &mut p.fonts, 100.0, 50.0, 1);
        // The link there was followed, in the frame; the page around it saw nothing of the press.
        assert!(p.until(|p| p.pixel(100, 50) == 0xFF0000));
        assert!(p.until(|p| p.title() == "load|load"), "{}", p.title());
        assert!(p.page.pending_nav.is_none());
    }

    #[test]
    fn the_other_button_is_for_the_page_in_the_frame_too() {
        let asked = Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        let other = serve(move |_, path| match path {
            "/file" => html("", "kept"),
            _ => {
                count.fetch_add(1, Ordering::Relaxed);
                html("", "<!DOCTYPE html><body style='margin:0'><a id=a href=/file style='display:block;height:50px'>on</a><p style='margin:0;height:50px' oncontextmenu=\"parent.postMessage([event.clientX,event.clientY].join(),'*');return false\">own</p>")
            }
        });
        let url = around(&other, "/", "f.style.marginTop='30px';f.addEventListener('load',()=>say('load'));addEventListener('message',e=>say(e.data));addEventListener('contextmenu',()=>say('menu'))");
        let mut p = Shown::live(&url);
        assert!(p.until(|p| p.title() == "load" && !shown().is_empty()), "{}", p.title());
        let press = |p: &mut Shown, x: f32, y: f32| {
            for down in [true, false] {
                let turn = Turn { x, y, down, mods: 0, ask: Some(5).filter(|_| !down) };
                assert!(p.page.other_button(&mut p.net, &mut p.fonts, &turn).is_none());
            }
        };
        let told = |p: &mut Shown| {
            let mut spot = None;
            p.until(|p| {
                p.page.far_news();
                spot = passed().into_iter().find_map(|n| if let Pass::Spot(el, s) = n { p.page.far_spot(el, s) } else { None });
                spot.is_some()
            });
            spot.expect("the page in the frame said nothing")
        };
        // Its page has the event, with places counted from its corner, and may keep the menu away.
        press(&mut p, 20.0, 90.0);
        assert!(p.until(|p| p.title() == "load|20,60"), "{}", p.title());
        press(&mut p, 20.0, 40.0);
        let spot = told(&mut p);
        assert_eq!((spot.id, spot.link, spot.framed, spot.frame.as_ref()), (5, other.join("/file").ok(), true, Some(&other)));
        // With the keys, the place is told as one of the page.
        assert!(p.page.menu_key(&mut p.net, &mut p.fonts, "F10", crate::interact::SHIFT, true, 6).is_none());
        let spot = told(&mut p);
        assert_eq!((spot.id, spot.at), (6, Some((100.0, 55.0))));
        // What is done about the place is done by the page there.
        let (tx, rx) = channel();
        let save = Cmd::Save(crate::interact::aside::Want::Link, Box::new(move |got| tx.send(got.map(|g| g.bytes)).unwrap()));
        assert!(hand_on(save).is_none());
        assert_eq!(rx.recv_timeout(Duration::from_secs(20)).unwrap().unwrap(), b"kept");
        let before = asked.load(Ordering::Relaxed);
        assert!(hand_on(Cmd::ReloadFrame).is_none());
        assert!(p.until(|p| p.title() == "load|20,60|load"), "{}", p.title());
        assert_eq!(asked.load(Ordering::Relaxed), before + 1);
        // A press in the page itself is the page's again.
        press_out(&mut p);
        assert!(hand_on(Cmd::CopyPicture).is_some());
        assert!(p.title().ends_with("|menu"), "{}", p.title());
    }

    fn press_out(p: &mut Shown) {
        let turn = Turn { x: 400.0, y: 300.0, down: true, mods: 0, ask: Some(8) };
        assert!(p.page.other_button(&mut p.net, &mut p.fonts, &turn).is_some());
    }

    #[test]
    fn what_is_looked_for_is_found_in_frames_too() {
        let other = serve(|_, _| html("", "<!DOCTYPE html><body style='margin:0'><p>needle</p><p>needle</p>"));
        let url = around(&other, "/", "f.addEventListener('load',()=>say('load'));for(const k of ['message','selectionchange'])addEventListener(k,()=>say(k));document.body.append('one needle')");
        let mut p = Shown::live(&url);
        assert!(p.until(|p| p.title() == "load" && p.pixel(190, 95) == 0xFFFFFF), "{}", p.title());
        assert!(p.until(|_| !shown().is_empty()));
        p.page.hunt(&mut p.net, &mut p.fonts, "needle".into(), 0);
        assert!(p.until(|p| {
            p.page.far_news();
            p.page.far_found(&mut p.net, &mut p.fonts, found());
            p.page.found() == (Some(0), 3)
        }));
        // On from the page's own into the frame's, and round again; back from the first is the last.
        for (step, at) in [(1, 1), (1, 2), (1, 0), (-1, 2)] {
            p.page.hunt(&mut p.net, &mut p.fonts, "needle".into(), step);
            assert_eq!(p.page.found(), (Some(at), 3));
        }
        p.page.found_done(&mut p.net, &mut p.fonts);
        for _ in 0..50 {
            p.until(|_| true);
        }
        assert_eq!(p.title(), "load", "the page hears nothing of it");
    }

    #[test]
    fn a_document_may_refuse_to_be_framed() {
        let other = serve(|_, path| match path {
            "/deny" => html("X-Frame-Options: DENY\r\n", RED),
            "/none" => html("Content-Security-Policy: frame-ancestors 'none'\r\n", RED),
            "/self" => html("X-Frame-Options: SAMEORIGIN\r\n", RED),
            _ => html("Content-Security-Policy: frame-ancestors *\r\n", RED),
        });
        for (path, shown) in [("/deny", false), ("/none", false), ("/self", false), ("/any", true)] {
            let url = around(&other, path, "f.addEventListener('load',()=>say('load'))");
            let mut p = Shown::once(&url);
            // It is told that the frame has loaded all the same, as it is told of any other.
            assert_eq!(p.title(), "load", "{path}");
            assert_eq!(p.pixel(100, 50), if shown { 0xFF0000 } else { 0xFFFFFF }, "{path}");
        }
    }

    #[test]
    fn what_the_frame_asks_for_is_asked_in_its_own_name() {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let kept = asked.clone();
        let other = serve(move |head, path| {
            let line = |n: &str| head.lines().find_map(|l| l.split_once(": ").filter(|h| h.0.eq_ignore_ascii_case(n))).map_or("-", |h| h.1).to_string();
            if path != "/" {
                kept.lock().unwrap().push(format!("{path} {} {}", line("origin"), line("referer")));
            }
            match path {
                "/" => html("", "<!DOCTYPE html><script src=/s.js></script><script>fetch('/f',{method:'POST',body:'x'}).then(()=>parent.postMessage('done','*'))</script>"),
                _ => html("", ""),
            }
        });
        let url = around(&other, "/", "addEventListener('message',e=>say(e.data))");
        let p = Shown::once(&url);
        assert_eq!(p.title(), "done");
        let mine = crate::js::origin_text(&other);
        let mut asked = asked.lock().unwrap().clone();
        asked.sort();
        assert_eq!(asked, [format!("/f {mine} {mine}/"), format!("/s.js - {mine}/")]);
    }

    #[test]
    fn frames_end_with_their_elements_and_their_page() {
        let other = serve(|_, _| html("", BLUE));
        let url = around(&other, "/", "f.addEventListener('load',()=>say('load'))");
        let mut p = Shown::live(&url);
        assert!(p.until(|p| p.title() == "load"));
        assert_eq!((count(), ending()), (1, 0));
        p.page.js_eval("f.remove()", &mut p.net, &mut p.fonts);
        assert_eq!(count(), 0);
        assert!(p.until(|_| ending() == 0));
        // Put back, it loads again; and it ends when the page goes.
        p.page.js_eval("document.body.append(f)", &mut p.net, &mut p.fonts);
        assert!(p.until(|p| p.title() == "load|load"), "{}", p.title());
        assert_eq!(count(), 1);
        p.page = Page::from_html(&url, "<p>gone", &mut p.net, &mut p.fonts, 800.0, 600.0);
        assert_eq!(count(), 0);
        for _ in 0..1000 {
            if ending() == 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(ending(), 0);
    }

    #[test]
    fn what_the_pages_own_origin_sends_on_to_another_is_not_the_pages() {
        let other = serve(|_, _| html("", BLUE));
        let there = other.clone();
        let url = serve(move |_, path| match path {
            "/on" => format!("HTTP/1.1 302 Found\r\nLocation: {there}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
            _ => html("", "<!DOCTYPE html><title>-</title><body style='margin:0'><iframe id=f src=/on width=200 height=100 style='border:0;display:block'></iframe><script>const f=document.getElementById('f');f.addEventListener('load',()=>{let seen;try{seen=f.contentWindow.document.body.outerHTML}catch(e){seen=e.name}document.title=String(f.contentDocument)+' '+seen})</script>"),
        });
        let mut p = Shown::once(&url);
        assert_eq!(p.title(), "null SecurityError");
        assert_eq!(count(), 1);
        assert_eq!(p.pixel(100, 50), 0x0000FF);
    }

    #[test]
    fn only_a_frame_the_user_acted_on_sends_the_page_elsewhere() {
        let other = serve(|_, path| match path {
            "/busting" => html("", "<!DOCTYPE html><script>top.location='http://127.0.0.1:1/taken';parent.postMessage('tried','*')</script>"),
            _ => html("", "<!DOCTYPE html><body style='margin:0'><a target=_top href='http://127.0.0.1:1/asked' style='display:block;width:200px;height:100px'>on</a><script>parent.postMessage('there','*')</script>"),
        });
        let url = around(&other, "/busting", "addEventListener('message',e=>say(e.data))");
        let mut p = Shown::live(&url);
        assert!(p.until(|p| p.title() == "tried"), "{}", p.title());
        for _ in 0..50 {
            p.page.pump(&mut p.net, &mut p.fonts, 0.0, 800.0, 600.0);
            std::thread::sleep(Duration::from_millis(4));
        }
        assert!(p.page.pending_nav.is_none());
        let url = around(&other, "/link", "addEventListener('message',e=>say(e.data))");
        let mut p = Shown::live(&url);
        assert!(p.until(|p| p.title() == "there" && p.pixel(100, 50) == 0xFFFFFF && picture(p.page.dom.find_tag("iframe").unwrap()).is_some()), "{}", p.title());
        p.page.pointer_down(&mut p.net, &mut p.fonts, 100.0, 50.0, 1);
        p.page.pointer_up(&mut p.net, &mut p.fonts, 100.0, 50.0, 1);
        assert!(p.until(|p| p.page.pending_nav.is_some()));
        assert_eq!(p.page.pending_nav.as_ref().unwrap().0.as_str(), "http://127.0.0.1:1/asked");
        // A frame in a sandbox that does not say it may, may not even then.
        let url = around_as(&other, "/link", "sandbox='allow-scripts allow-same-origin'", "addEventListener('message',e=>say(e.data))");
        let mut p = Shown::live(&url);
        assert!(p.until(|p| p.title() == "there" && picture(p.page.dom.find_tag("iframe").unwrap()).is_some()), "{}", p.title());
        p.page.pointer_down(&mut p.net, &mut p.fonts, 100.0, 50.0, 1);
        p.page.pointer_up(&mut p.net, &mut p.fonts, 100.0, 50.0, 1);
        for _ in 0..50 {
            p.page.pump(&mut p.net, &mut p.fonts, 0.0, 800.0, 600.0);
            std::thread::sleep(Duration::from_millis(4));
        }
        assert!(p.page.pending_nav.is_none());
    }

    #[test]
    fn the_wheel_and_the_keys_go_to_the_page_in_the_frame() {
        let other = serve(|_, _| html("", "<!DOCTYPE html><body style='margin:0'><div style='height:300px;background:#0000ff'></div><div style='height:300px;background:#ff0000'><input id=i style='margin:20px'></div><script>i.addEventListener('input',()=>parent.postMessage(i.value,'*'))</script>"));
        let url = around(&other, "/", "addEventListener('message',e=>say(e.data))");
        let mut p = Shown::live(&url);
        assert!(p.until(|p| p.pixel(100, 50) == 0x0000FF));
        // The document in the frame scrolls by itself: the page around it stays where it is.
        assert!(p.page.wheel(&mut p.net, &mut p.fonts, 100.0, 50.0, 300.0));
        assert!(p.until(|p| p.pixel(190, 90) == 0xFF0000));
        // A press on its field gives the frame the keyboard.
        p.page.pointer_down(&mut p.net, &mut p.fonts, 40.0, 32.0, 1);
        p.page.pointer_up(&mut p.net, &mut p.fonts, 40.0, 32.0, 1);
        for key in ["h", "i"] {
            assert!(p.page.key(&mut p.net, &mut p.fonts, key, key, 0, true));
            assert!(p.page.key(&mut p.net, &mut p.fonts, key, key, 0, false));
        }
        assert!(p.until(|p| p.title() == "h|hi"), "{}", p.title());
    }

    #[test]
    fn frames_in_frames_reach_the_outermost_page_through_those_between() {
        let inner = serve(|_, _| html("", "<!DOCTYPE html><script>top.postMessage('deep'+location.ancestorOrigins.length,'*');parent.postMessage('near','*')</script>"));
        let middle = serve(move |_, _| html("", &format!("<!DOCTYPE html><iframe id=f src='{inner}'></iframe><script>addEventListener('message',e=>parent.postMessage('between saw '+e.data+' '+(e.source===f.contentWindow),'*'))</script>")));
        let url = around(&middle, "/", "addEventListener('message',e=>say(e.data+' '+(e.source===f.contentWindow)+' '+(e.source===null)))");
        let p = Shown::once(&url);
        let mut said: Vec<String> = p.title().split('|').map(String::from).collect();
        said.sort();
        // What was meant for the outermost page comes to it, but with nobody there to answer: the frame it came through is another's.
        assert_eq!(said, ["between saw near true true false", "deep2 false true"]);
    }

    #[test]
    fn a_tab_draws_its_frames_as_their_pictures_come() {
        let other = serve(|_, path| match path {
            "/next" => html("", RED),
            _ => html("", "<!DOCTYPE html><body style='margin:0;background:#0000ff'><a href=/next style='display:block;width:200px;height:100px'>on</a>"),
        });
        let url = around(&other, "/", "");
        // The page around the frame on a thread of its own, as in a window, which waits to be woken.
        let tab = crate::tabhost::spawn(|| {});
        tab.send(Cmd::View { scroll: 0.0, vw: 800.0, vh: 600.0, scale: 1.0 });
        tab.send(Cmd::Load { id: 1, url, push: false, start_page: None, live: true });
        let shows = |colour: u32| loop {
            match tab.rx.recv_timeout(Duration::from_secs(20)) {
                Ok(Note::Frame(f)) if f.px[50 * f.w + 100] & 0xFF_FFFF == colour => break true,
                Ok(_) => {}
                Err(_) => break false,
            }
        };
        assert!(shows(0x0000FF));
        tab.send(Cmd::Press { x: 100.0, y: 50.0, clicks: 1 });
        tab.send(Cmd::Release { x: 100.0, y: 50.0, clicks: 1 });
        assert!(shows(0xFF0000));
    }

    #[test]
    fn a_form_is_sent_into_the_frame_that_its_target_names() {
        let other = serve(|request, path| html("", if path == "/in" && request.starts_with("POST") && request.ends_with("a=1&b=two+words") { BLUE } else { RED }));
        let to = other.join("/in").unwrap();
        let here = serve(move |request, path| match path {
            "/own" => html("", &format!("<!DOCTYPE html><title>{}</title>", request.lines().next().unwrap().split(' ').next().unwrap().to_string() + " " + request.lines().last().unwrap_or(""))),
            "/up" => html("", "<!DOCTYPE html><form id=k method=post action=/own target=_parent><input name=z value=9></form><form id=s method=post action=/own><input name=s value=self></form>"),
            _ => html("", &format!("<!DOCTYPE html><title>-</title><body style='margin:0'><iframe name=far id=far src='{to}' width=200 height=100 style='border:0;display:block'></iframe><iframe name=own id=inner src=/up></iframe>\
                <form id=x method=post action='{to}' target=far><input name=a value=1><input name=b value='two words'></form><form id=y method=post action=/own><input name=c value=3><button id=go formtarget=own>go</button></form><form id=g action=/own target=own><input name=q value=5></form>")),
        });
        let mut p = Shown::live(&here);
        assert!(p.until(|p| p.pixel(100, 50) == 0xFF0000));
        let run = |p: &mut Shown, code: &str| {
            let code = serde_json::to_string(code).unwrap();
            p.page.js_eval(&format!("document.documentElement.setAttribute('data-out', String((0, eval)({code})))"), &mut p.net, &mut p.fonts);
            let html = p.page.dom.find_tag("html").unwrap();
            p.page.dom.element(html).unwrap().attr("data-out").unwrap_or("").to_string()
        };
        run(&mut p, "x.submit()");
        assert!(p.until(|p| p.pixel(100, 50) == 0x0000FF), "what was sent came to the frame");
        let inside = |p: &mut Shown| run(p, "inner.contentDocument.title");
        run(&mut p, "inner.contentDocument.getElementById('s').submit()");
        assert!(p.until(|p| inside(p) == "POST s=self"), "a form in a frame goes there");
        run(&mut p, "y.requestSubmit(go)");
        assert!(p.until(|p| inside(p) == "POST c=3"), "{}", inside(&mut p));
        run(&mut p, "g.submit()");
        assert!(p.until(|p| inside(p) == "GET "), "{}", inside(&mut p));
        assert!(p.page.pending_nav.is_none());
        // From a frame to the page around it, which is this one.
        run(&mut p, "inner.src = '/up?2'");
        assert!(p.until(|p| run(p, "String(!!inner.contentDocument.getElementById('k'))") == "true"));
        run(&mut p, "inner.contentDocument.getElementById('k').submit()");
        let (url, body) = p.page.pending_nav.take().unwrap();
        assert_eq!((url.path(), body.unwrap().1), ("/own", b"z=9".to_vec()));
    }

    #[test]
    fn a_form_in_a_frame_of_another_origin_may_send_the_page_around_it() {
        let other = serve(|_, _| html("", "<!DOCTYPE html><body style='margin:0;background:#00f'><form method=post action='http://127.0.0.1:1/done' target=_parent><input type=hidden name=paid value=yes><button style='width:200px;height:100px'>go</button></form>"));
        let url = around(&other, "/", "f.addEventListener('load',()=>say('load'))");
        let mut p = Shown::live(&url);
        assert!(p.until(|p| p.title() == "load" && p.pixel(100, 30) != 0xFFFFFF));
        p.page.pointer_down(&mut p.net, &mut p.fonts, 100.0, 50.0, 1);
        p.page.pointer_up(&mut p.net, &mut p.fonts, 100.0, 50.0, 1);
        assert!(p.until(|p| p.page.pending_nav.is_some()));
        let (url, body) = p.page.pending_nav.take().unwrap();
        assert_eq!((url.as_str(), body.unwrap().1), ("http://127.0.0.1:1/done", b"paid=yes".to_vec()));
    }

    #[test]
    fn a_list_reaches_out_of_a_small_frame() {
        let other = serve(|_, _| html("", "<!DOCTYPE html><body style='margin:0;background:#00f'><select id=s style='display:block;width:150px;height:30px;margin-top:60px'><option>one<option>two<option>three<option>four<option>five<option>six</select><script>s.onchange = () => document.body.style.background = s.value === 'five' ? '#0f0' : '#f00'</script>"));
        let url = around(&other, "/", "document.body.addEventListener('mousedown',()=>say('down'))");
        let mut p = Shown::live(&url);
        assert!(p.until(|p| p.pixel(190, 50) == 0x0000FF));
        assert_eq!(p.pixel(140, 190), 0xFFFFFF);
        p.page.pointer_down(&mut p.net, &mut p.fonts, 50.0, 75.0, 1);
        p.page.pointer_up(&mut p.net, &mut p.fonts, 50.0, 75.0, 1);
        // The fifth row is a hundred pixels below the end of the frame's box; the pointer over it has it marked.
        let (x, y) = (140.0, 92.0 + 4.5 * 24.0);
        assert!(p.until(|p| !p.page.far_floats().is_empty()));
        assert!(p.until(|p| {
            p.page.pointer_move(&mut p.net, &mut p.fonts, x, y);
            p.pixel(x as usize, y as usize) == 0x1A73E8
        }));
        p.page.pointer_down(&mut p.net, &mut p.fonts, x, y, 1);
        p.page.pointer_up(&mut p.net, &mut p.fonts, x, y, 1);
        assert!(p.until(|p| p.pixel(190, 50) == 0x00FF00), "the one pressed was chosen");
        assert!(p.until(|p| p.page.far_floats().is_empty()));
        assert_eq!((p.pixel(x as usize, y as usize), p.title().as_str()), (0xFFFFFF, "-"), "the page around saw nothing of it");
        // A press anywhere else in the page closes it.
        p.page.pointer_down(&mut p.net, &mut p.fonts, 50.0, 75.0, 1);
        p.page.pointer_up(&mut p.net, &mut p.fonts, 50.0, 75.0, 1);
        assert!(p.until(|p| !p.page.far_floats().is_empty()));
        p.page.pointer_down(&mut p.net, &mut p.fonts, 500.0, 50.0, 1);
        assert!(p.until(|p| p.page.far_floats().is_empty()));
    }

    #[test]
    fn files_and_the_caret_go_through_a_frame() {
        let other = serve(|_, _| html("", "<!DOCTYPE html><body style='margin:0;background:#fff'><input type=file id=i style='display:block;height:30px;width:200px'><input autofocus id=t style='display:block;height:30px;width:200px;box-sizing:border-box'><div style='height:40px' id=d></div><script>i.onchange = () => d.style.background = i.files[0].name === 'apart.rs' ? '#0000ff' : '#ff0000'</script>"));
        let url = around(&other, "/", "");
        let tab = crate::tabhost::spawn(|| {});
        tab.send(Cmd::View { scroll: 0.0, vw: 800.0, vh: 600.0, scale: 1.0 });
        tab.send(Cmd::Load { id: 1, url, push: false, start_page: None, live: true });
        let until = |wanted: &dyn Fn(&Note) -> bool| loop {
            match tab.rx.recv_timeout(Duration::from_secs(20)) {
                Ok(n) if wanted(&n) => break true,
                Ok(_) => {}
                Err(_) => break false,
            }
        };
        let here = std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/src/apart.rs"));
        let blue = |n: &Note| matches!(n, Note::Frame(f) if f.px[80 * f.w + 100] & 0xFF_FFFF == 0xFF);
        // The caret is where the frame has it, in the picture of the page around.
        assert!(until(&|n| matches!(n, Note::Frame(f) if f.px[3 * f.w + 3] & 0xFF_FFFF != 0xFF_FFFF)));
        tab.send(Cmd::Press { x: 100.0, y: 45.0, clicks: 1 });
        tab.send(Cmd::Release { x: 100.0, y: 45.0, clicks: 1 });
        assert!(until(&|n| matches!(n, Note::Frame(f) if f.caret.as_ref().is_some_and(|c| c.y >= 30 && c.y < 60))));
        // What the frame asks of the user goes up to the window, and the answer straight back.
        tab.send(Cmd::Press { x: 30.0, y: 15.0, clicks: 1 });
        tab.send(Cmd::Release { x: 30.0, y: 15.0, clicks: 1 });
        assert!(until(&|n| match n {
            Note::Choose(_, to) => to.send(Cmd::Chosen(vec![(here.clone(), String::new())])).is_ok(),
            _ => false,
        }));
        assert!(until(&blue));
        // Files dropped in it are the frame's too; those it has no use for come back.
        tab.send(Cmd::Drag(Some((100.0, 80.0))));
        tab.send(Cmd::Drop((100.0, 80.0), vec![here.clone()]));
        assert!(until(&|n| matches!(n, Note::Dropped(f) if *f == [here.clone()])));
        tab.send(Cmd::Drag(Some((100.0, 15.0))));
        tab.send(Cmd::Drag(Some((500.0, 15.0))));
        tab.send(Cmd::Drop((500.0, 15.0), vec![here.clone()]));
        assert!(until(&|n| matches!(n, Note::Dropped(_))));
    }

    #[test]
    fn a_sandbox_without_scripts_of_its_origin_stays_empty() {
        let other = serve(|_, _| html("", RED));
        for (said, shown) in [("sandbox", false), ("sandbox=allow-scripts", false), ("sandbox='allow-same-origin allow-scripts allow-forms'", true)] {
            let url = around_as(&other, "/", said, "f.addEventListener('load',()=>say('load'))");
            let mut p = Shown::once(&url);
            assert_eq!((p.title().as_str(), count()), ("load", shown as usize), "{said}");
            assert_eq!(p.pixel(100, 50), if shown { 0xFF0000 } else { 0xFFFFFF }, "{said}");
        }
    }
}
