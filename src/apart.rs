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

pub mod ways;

use self::ways::{Tree, Way};
use crate::css::Cursor;
use crate::dom::{Dom, NodeId};
use crate::font::Fonts;
use crate::interact::aside::Turn;
use crate::interact::Editable;
use crate::layout::{Image, Kind, LBox, Replaced};
use crate::map::HashMap;
use crate::net::{Net, Resource};
use crate::page::Page;
use crate::sandbox::Flags;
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

/// What a form sends along, with its type, if it is one that sends a window somewhere; and the page that does.
pub type Along = (Option<(String, Vec<u8>)>, Url);

/// What the page around a frame says to the page in it.
pub enum Down {
    /// It is in a frame, and the page it is to load next is held to this.
    Framed(Box<Framed>),
    /// The user has done something in the page around it, for what that hands on (`allow="autoplay"`).
    Acted,
    /// To the place that is so many back or on, at that address and with that state.
    Place(i32, String, String),
    /// To another part of the document it shows.
    Part(Url),
    /// What it is about to be sent to is fetched already: here it is.
    Holds(Url, Box<Resource>),
    /// It is sent there by that page, and this is to go along.
    Sends(Url, Along),
    /// A message from the origin given, for the scripts of one of its windows, and for them only if theirs is `target`.
    Post { data: Message, origin: String, target: String, to: Vec<NodeId>, from: Way },
    /// That frame further in is to go somewhere.
    Go(Url, Vec<NodeId>, Option<Along>),
    /// The frames in the documents around it, and how many places there are to go back and on among.
    Around(Vec<Tree>, usize),
    /// It has the keyboard now, or something else has.
    Focus,
    /// How much of the window there is around it: the edges, from the corner of the frame.
    Window(crate::floats::Rect),
    Blur,
    /// The Tab key came to it: to its first stop or, going `back`, to its last.
    Tab(bool),
    /// Look for this in it, and have that one of the places in hand, if any.
    Find { ask: crate::find::Ask, at: Option<usize> },
}

/// What a page in a frame is told of its place.
#[derive(Clone)]
pub struct Framed {
    /// The addresses of the documents that hold it, the nearest first.
    pub above: Vec<Url>,
    pub away: Away,
    pub flags: Flags,
    /// What relative addresses are taken against if the page has no address of its own.
    pub base: Url,
    /// What a page that no server sends is held to: what the one that made it is, which is the page
    /// around it, or if that did not send it there, the page in the frame itself.
    pub from: Option<crate::csp::Inherited>,
    pub refer: crate::net::Referrer,
    pub grants: crate::policy::Grants,
    /// The frames around it, and how many places there are to go back and on among.
    pub around: (Vec<Tree>, usize),
    /// The elements of the frames it is in, from the outermost page down.
    pub path: Vec<NodeId>,
    pub name: String,
    pub acted: bool,
    /// There is a made-up microphone.
    #[cfg(test)]
    pub pretend: bool,
}

impl Framed {
    /// What the frame of an element would tell a page at `to`. `by_page`: it is the page around the frame, at
    /// `page`, that sends it there.
    pub fn new(dom: &Dom, page: &Url, el: NodeId, to: &Url, refer: crate::net::Referrer, by_page: bool) -> Framed {
        let holder = dom.top(el);
        // The documents that hold the frame, the nearest first: those of the page itself, and those around that.
        let (mut above, mut doc) = (Vec::new(), holder);
        loop {
            above.push(if crate::sandbox::opaque() { nowhere() } else { dom.addresses.get(&doc).cloned().unwrap_or_else(|| page.clone()) });
            match dom.frames.get(&doc) {
                Some(&f) if above.len() < 64 => doc = dom.top(f),
                _ => break,
            }
        }
        above.extend(self::above().iter().flat_map(|a| a.iter().cloned()));
        let attr = |name: &str| dom.element(el).filter(|e| e.tag == "iframe").and_then(|e| e.attr(name));
        let flags = denied(dom, el);
        let away = match attr("sandbox").is_some() || flags != Flags::default() {
            false => Away::Usual,
            true if !flags.has(Flags::TOP) => Away::Free,
            true if !flags.has(Flags::TOP_ACTED) => Away::Acted,
            true => Away::Never,
        };
        let src = if flags.has(Flags::ORIGIN) || !matches!(to.scheme(), "http" | "https") { "null".to_string() } else { crate::js::origin_text(to) };
        let grants = crate::policy::grants(holder, attr("allow").unwrap_or(""), &src);
        let from = if by_page { crate::csp::handed_on(holder) } else { None };
        let name = dom.element(el).and_then(|e| e.attr("name")).unwrap_or("").to_string();
        Framed { around: ways::around(dom, el), path: ways::path(dom, el), name, above, away, flags, base: crate::loads::base_of(dom, el, page), from, refer, grants, acted: crate::audio::allowed(), #[cfg(test)] pretend: crate::audio::device::PRETEND.get() }
    }
}

/// What the page in the frame of an element is denied: what the frame's own `sandbox` does, and all
/// that the document it stands in is.
pub fn denied(dom: &Dom, el: NodeId) -> Flags {
    let said = dom.element(el).filter(|e| e.tag == "iframe").and_then(|e| e.attr("sandbox"));
    crate::sandbox::of(dom.top(el)).and(said.map_or(Flags::default(), Flags::parse))
}

/// Stands for a document that is of no origin that others could be of.
fn nowhere() -> Url {
    Url::parse("data:,").expect("an address")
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
    /// A message for the scripts of another window, from the one that is so far down in it.
    Post { data: Message, origin: String, target: String, to: Way, from: Vec<NodeId> },
    /// Another window is to go somewhere.
    Go { url: Url, to: Way, body: Option<Along> },
    /// The frames in it are these now.
    Frames(Tree),
    /// Where it says next that it goes is to stand in place of where it is.
    Replaces,
    /// It goes so many places back or on, or `only` if they are its own.
    Walk(i32, bool),
    /// It has seen to a message it was sent.
    Heard,
    /// The Tab key went past its last stop or, going back, past its first.
    Tab(bool),
    /// Where it says next that it goes, by whose doing, and what a form sends along.
    Sends(Url, Along),
    /// What was looked for stands at so many places in it, of which that one is in hand.
    /// Only for the find bar: the scripts of the page around it do not hear of it.
    Found { at: Option<usize>, of: usize },
}

/// What a page's scripts are told of its frames.
pub enum News {
    /// The document in the frame of this element is there.
    Load(NodeId),
    /// The page in it goes to an address of the page's own origin, and may be one of its own documents there.
    /// That is a new place to go back from, unless it `replaces` the one before.
    Home(NodeId, Url, Option<Along>, bool),
    /// It goes there by itself.
    Went(NodeId, Url, bool),
    /// Its scripts made a new place for the same document, or with `false` changed the one it is at.
    Step(NodeId, Url, Option<String>, bool),
    /// They go back or on.
    Walk(NodeId, i32, bool),
    /// It is to go somewhere, as another window says that may say so.
    Go(NodeId, Url, Option<Along>),
    /// A message for the window of a document here, from another.
    Message { doc: NodeId, data: Message, origin: String, from: Way },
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
    /// What was being put together in the frame is over, and not by the input method.
    Composed,
    /// The user is to be asked whether it may: the microphone, for a page at this address, or the clipboard, for
    /// this origin.
    Microphone(Url),
    Clip(String),
    /// What is at a place in the frame of this element, for the menu that opens there.
    Spot(NodeId, crate::interact::Spot),
    /// The Tab key left the frame of this element, going back or not.
    Tab(NodeId, bool),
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
    /// What has the keyboard in it takes text from an input method, and where.
    place: Option<crate::ime::Place>,
    /// The room the picture was painted for, in pixels of the screen.
    drawn: (usize, usize),
    loaded: bool,
    /// Messages sent to it that it has not seen to yet.
    owed: usize,
    load: u64,
    /// The load that was stopped: that it is over is no news to scripts.
    stopped: u64,
    link: (Option<Url>, Cursor),
    editable: Editable,
    /// It has a box in the page.
    shown: bool,
    /// What it was given to show that has no address to get it from again.
    given: Option<Resource>,
    /// By whose doing it goes somewhere, and what a form sends along, until it says that it goes there.
    sends: Option<(Url, Along)>,
    listening: bool,
    /// Gone when its thread has ended.
    thread: Weak<()>,
    /// The frames in it.
    tree: Tree,
    /// Where it goes next is to stand in place of where it is.
    replaces: bool,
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
    /// What the next page of no address is held to, if the page around this one made it.
    static FROM: RefCell<Option<(Option<crate::csp::Inherited>, crate::net::Referrer)>> = const { RefCell::new(None) };
    /// The page of this thread is a dark one.
    static DARK: Cell<bool> = const { Cell::new(false) };
    /// The user has done something in the page around this one.
    static AROUND: Cell<bool> = const { Cell::new(false) };
    /// What the page of this thread has to say to the one around it.
    static UPS: RefCell<Vec<Up>> = const { RefCell::new(Vec::new()) };
    /// What was fetched for a frame of the page's own, and is to be a page apart all the same: a PDF,
    /// whose viewer no script of the page is to reach.
    static HELD: RefCell<Option<(NodeId, Resource)>> = const { RefCell::new(None) };
    /// Wakes this thread out of waiting for its window.
    static WAKER: RefCell<Option<Arc<dyn Fn() + Send + Sync>>> = const { RefCell::new(None) };
    /// What the frame the page of this thread is in is called.
    static NAME: RefCell<String> = const { RefCell::new(String::new()) };
    static VISIBLE: Cell<bool> = const { Cell::new(true) };
    /// What the page is sent to by one in a frame, and that page.
    static BLAMED: Cell<Option<(Url, Url)>> = const { Cell::new(None) };
    /// The page of this thread, which is in a frame, has the keyboard.
    static FOCUSED: Cell<bool> = const { Cell::new(false) };
    /// When the user last did something to the page of this thread.
    static ACTED: Cell<Option<Instant>> = const { Cell::new(None) };
}

// ───────────────────────────── the page in a frame ─────────────────────────────

/// The pages of this thread are in a frame, which tells them this.
pub fn place(f: Framed) {
    AWAY.set(f.away);
    ABOVE.set(Some(Rc::new(f.above)));
    FROM.set(Some((f.from, f.refer)));
    AROUND.set(f.acted);
    #[cfg(test)]
    crate::audio::device::PRETEND.set(f.pretend);
    crate::sandbox::give(f.flags, Some(f.base));
    crate::policy::give(f.grants);
    ways::set_around(f.around.0, f.around.1);
    ways::set_path(f.path);
    NAME.set(f.name);
}

/// As if the page of this thread were in a frame of these.
#[cfg(test)]
pub fn set_above(list: Vec<Url>) {
    ABOVE.set(Some(Rc::new(list)));
}

/// What a page that no server sends is held to, if it is shown in a frame: the policies and the word on
/// what servers are told of the document that made it. `last` is the page there is until now.
pub fn handed_on(last: crate::net::Referrer) -> Option<(crate::csp::Inherited, crate::net::Referrer)> {
    let (from, refer) = FROM.take()?;
    match from {
        Some(from) => Some((from, refer)),
        None => Some((crate::csp::handed_on(0)?, last)),
    }
}

/// Has the user done something in the page around this one?
pub fn acted_around() -> bool {
    AROUND.get()
}

/// They have: so the pages in the frames of this one hear.
pub fn tell_acted() {
    if AROUND.replace(true) && framed() {
        return;
    }
    each(|k| k.remote.send(Cmd::Far(Down::Acted)));
}

/// Is a page in a frame listening to the microphone?
pub fn listening() -> bool {
    APART.with(|a| a.borrow().kids.values().any(|k| k.listening))
}

/// The user's answer to a question of some page in a frame here, or in one of those.
pub fn answer(make: impl Fn() -> Cmd) {
    each(|k| k.remote.send(make()));
}

fn each(f: impl Fn(&Kid)) {
    APART.with(|a| a.borrow().kids.values().for_each(f));
}

/// The documents that hold the page of this thread, the nearest first, if it is in a frame.
pub fn above() -> Option<Rc<Vec<Url>>> {
    ABOVE.with(|a| a.borrow().clone())
}

pub fn name() -> String {
    NAME.with(|n| n.borrow().clone())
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

/// Does the page of this thread have the keyboard? One that is not in a frame has, as far as it knows.
pub fn focused() -> bool {
    !framed() || FOCUSED.with(|f| f.get())
}

/// Answers whether that is news.
pub fn set_focused(yes: bool) -> bool {
    FOCUSED.with(|f| f.replace(yes)) != yes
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

/// When the user last did something on the page of this thread.
pub fn acted_at() -> Option<Instant> {
    ACTED.with(|a| a.get())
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

/// A script of the page of this thread has the outermost page go back or on.
pub fn walk_up(by: i32, only: bool) {
    if framed() {
        UPS.with(|u| u.borrow_mut().push(Up::Walk(by, only)));
    }
}

/// A script of the page of this thread, or a link in it, sends the page around it somewhere, or the
/// outermost. That is for a page of the same origin to do, or for one the user has just acted on.
pub fn go_up(url: Url, top: bool, from: &Url, body: Option<Along>) -> bool {
    let Some(list) = above() else { return false };
    ways::go(url, Way { up: if top { list.len() } else { 1 }, down: Vec::new() }, from, body)
}

/// A link in a page that is denied so much opens a tab. Answers whether it does: only just after the user did something.
pub fn open_tab(url: Url, flags: Flags) -> bool {
    if flags.has(Flags::POPUPS) || !lately() {
        return false;
    }
    crate::sandbox::opens(&url, flags);
    crate::places::pages::open(url);
    true
}

/// Tell the pages around of the frames in this one, if they are others than they were.
pub fn tell_ways(dom: &Dom) {
    APART.with(|a| ways::tell(dom, &mut a.borrow_mut()));
}

/// What the page of this thread has said to the one around it since this was last asked.
pub fn take_ups() -> Vec<Up> {
    UPS.with(|u| std::mem::take(&mut *u.borrow_mut()))
}

// ───────────────────────────── the frames of a page ─────────────────────────────

/// The page is sent somewhere by one in a frame: that one is who asks, whatever it comes to. Answers what goes along.
pub fn blamed(url: &Url, body: Option<Along>) -> Option<(String, Vec<u8>)> {
    let (what, from) = body?;
    BLAMED.set(Some((url.clone(), from)));
    what
}

/// Who sends the page to an address, if that is not the page itself.
pub fn blame(url: &Url) -> Option<Url> {
    BLAMED.take().filter(|b| b.0 == *url).map(|b| b.1)
}

/// The page of this thread, which is at `url`, as the one that sends a window somewhere: of no site, if it is held
/// apart from its origin or is one in a frame that no server sent.
pub fn asker(url: &Url) -> Url {
    if crate::sandbox::opaque() || (framed() && url.scheme() == "about") { nowhere() } else { url.clone() }
}

/// Addresses that are to be shown in tabs of their own, and the pages that led to them: for the tabs to find.
static OPENERS: std::sync::Mutex<Vec<(Url, Url)>> = std::sync::Mutex::new(Vec::new());

/// A tab is about to be opened for a link in the page at `from`, or by a script there.
pub fn opens(url: &Url, from: Url) {
    led(&mut OPENERS.lock().unwrap_or_else(|e| e.into_inner()), url, from);
}

/// Note that an address is about to be asked for, and the page whose doing that is.
pub fn led(all: &mut Vec<(Url, Url)>, url: &Url, from: Url) {
    if all.len() >= 1024 {
        all.remove(0);
    }
    all.push((url.clone(), from));
}

/// Take one such note for an address. It may have been asked for more often than it came to be fetched: of
/// several notes the one of another site counts, or a page that asks twice would pass for the user.
pub fn leader(all: &mut Vec<(Url, Url)>, url: &Url) -> Option<Url> {
    let other = |o: &(Url, Url)| o.0 == *url && !crate::cookies::same_site(&o.1, url);
    let i = all.iter().position(other).or_else(|| all.iter().position(|o| o.0 == *url))?;
    Some(all.remove(i).1)
}

/// The page that led to the address a new tab begins with, if one did.
pub fn opener(url: &Url) -> Option<Url> {
    leader(&mut OPENERS.lock().unwrap_or_else(|e| e.into_inner()), url)
}

/// A new page on this thread: the frames of the old one end.
pub fn new_page(live: bool) {
    APART.with(|a| {
        let mut a = a.borrow_mut();
        let ending: Vec<Weak<()>> = a.ending.iter().cloned().chain(a.kids.values().map(|k| k.thread.clone())).filter(|t| t.strong_count() > 0).collect();
        let loads = a.loads;
        *a = Apart { live, loads, ending, ..Apart::new() };
    });
    UPS.with(|u| u.borrow_mut().clear());
    ways::new_page();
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
/// `room` is what it will probably have. Answers false if there are too many already.
pub fn open(el: NodeId, url: Url, framed: Framed, room: (f32, f32), sends: Option<Along>) -> bool {
    let held = HELD.with(|h| h.borrow_mut().take()).filter(|h| h.0 == el);
    APART.with(|a| {
        let mut a = a.borrow_mut();
        a.end(el);
        if framed.above.len() >= DEEPEST || a.kids.len() >= MOST || ALIVE.load(Ordering::Relaxed) >= MOST_ALIVE {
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
        let mut kid = Kid { remote, url: url.clone(), room: (room.0.max(1.0), room.1.max(1.0), scale), scroll: 0.0, height: 0.0, picture: None, place: None, caret: None, drawn: (0, 0), floats: Vec::new(), around: None, loaded: false, owed: 0, load: a.loads, stopped: 0, link: (None, Cursor::Auto), editable: Editable::default(), shown: true, given: None, sends: None, listening: false, thread, tree: Tree::default(), replaces: false };
        kid.remote.send(Cmd::Far(Down::Framed(Box::new(framed))));
        kid.remote.send(Cmd::Visible(VISIBLE.with(|v| v.get())));
        kid.view();
        if let Some((_, r)) = held {
            kid.given = (url.scheme() == "about").then(|| r.clone());
            kid.remote.send(Cmd::Far(Down::Holds(url.clone(), Box::new(r))));
        }
        if let Some(what) = sends {
            kid.remote.send(Cmd::Far(Down::Sends(url.clone(), what)));
        }
        if let Some(state) = ways::taken_left(el) {
            kid.remote.send(Cmd::Resume(Box::new(crate::trail::Resume { id: kid.load, state: Some(state), ..Default::default() })));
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

/// To another part of the document that a frame shows, if that is all there is to an address. Answers whether it was.
pub fn part(el: NodeId, url: &Url) -> bool {
    APART.with(|a| {
        let a = a.borrow();
        let Some(kid) = a.kids.get(&el).filter(|k| k.loaded && url.fragment().is_some()) else { return false };
        let bare = |u: &Url| u.as_str().split('#').next().unwrap_or("").to_string();
        let same = bare(&kid.url) == bare(url);
        if same {
            kid.remote.send(Cmd::Far(Down::Part(url.clone())));
        }
        same
    })
}

/// The page in a frame goes somewhere else. Answers whether there is one.
fn go(el: NodeId, url: Url, framed: Framed) -> bool {
    APART.with(|a| {
        let mut a = a.borrow_mut();
        a.loads += 1;
        let (id, live) = (a.loads, a.live);
        let Some(kid) = a.kids.get_mut(&el) else { return false };
        (kid.load, kid.loaded) = (id, false);
        kid.remote.send(Cmd::Far(Down::Framed(Box::new(framed))));
        match &kid.given {
            Some(r) if url.as_str().split('#').next() == Some(r.url.as_str()) => kid.remote.send(Cmd::Far(Down::Holds(url.clone(), Box::new(r.clone())))),
            _ => {}
        }
        kid.remote.send(Cmd::Load { id, url, push: true, start_page: None, live });
        true
    })
}

/// The load of the page is stopped, and with it those of the pages in its frames.
pub fn stop() {
    APART.with(|a| {
        for kid in a.borrow_mut().kids.values_mut() {
            if !kid.loaded {
                kid.stopped = kid.load;
            }
            kid.remote.stop();
        }
    });
}

/// The page in a frame goes so many places back or on among those its document made.
pub fn hop(el: NodeId, by: i32, url: String, state: String) {
    APART.with(|a| {
        if let Some(kid) = a.borrow().kids.get(&el) {
            kid.remote.send(Cmd::Far(Down::Place(by, url, state)));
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

/// The same of a field that takes text from an input method, if the frame has the keyboard.
pub fn typing_at(el: NodeId) -> Option<crate::ime::Rect> {
    APART.with(|a| a.borrow().kids.get(&el).filter(|_| a.borrow().focus == Some(el)).and_then(|k| k.place?.0))
}

/// Whether what has the keyboard takes such text, if that is in a frame.
pub fn takes_text() -> Option<bool> {
    APART.with(|a| {
        let a = a.borrow();
        a.focus.and_then(|el| a.kids.get(&el)).map(|k| k.place.is_some())
    })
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

/// This element of the page has the keyboard now, or nothing of it has. If it is a frame of another
/// origin the page in that has it.
pub fn focus_on(el: Option<NodeId>) {
    APART.with(|a| {
        let mut a = a.borrow_mut();
        let el = el.filter(|el| a.kids.contains_key(el));
        let was = std::mem::replace(&mut a.focus, el);
        if was == el {
            return;
        }
        if let Some(kid) = was.and_then(|el| a.kids.get(&el)) {
            kid.remote.send(Cmd::Far(Down::Blur));
        }
        if let Some(kid) = el.and_then(|el| a.kids.get(&el)) {
            kid.remote.send(Cmd::Far(Down::Focus));
        }
    });
}

/// Does a frame show a page of another origin?
pub fn has(el: NodeId) -> bool {
    APART.with(|a| a.borrow().kids.contains_key(&el))
}

/// The Tab key came to a frame, which hands it on to the page in it, if that is of another origin.
pub fn tab_in(el: NodeId, back: bool) {
    APART.with(|a| {
        if let Some(kid) = a.borrow().kids.get(&el) {
            kid.remote.send(Cmd::Far(Down::Tab(back)));
        }
    });
}

/// The Tab key went past the last of this page, which is in a frame, or past the first.
pub fn tab_out(back: bool) {
    UPS.with(|u| u.borrow_mut().push(Up::Tab(back)));
}

/// How far a key that nothing else is done with scrolls what is so high.
pub fn key_scrolls(name: &str, high: f32) -> f32 {
    match name {
        "ArrowDown" => 40.0,
        "ArrowUp" => -40.0,
        "PageDown" | " " => high * 0.9,
        "PageUp" => -high * 0.9,
        "Home" => -f32::MAX,
        "End" => f32::MAX,
        _ => 0.0,
    }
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

/// A page as its thread painted it, as a picture for the page around it to draw, which is `dark` or not. One of the
/// other kind is not seen through: its letters may be of the colour of what is behind it.
fn pictured(frame: &crate::tabhost::Frame, dark: bool) -> Image {
    let mut rgba = Vec::with_capacity(frame.px.len() * 4);
    let behind = match frame.clear {
        Some(its) if its != dark => if its { 18 } else { 255 },
        _ => 0,
    };
    for p in &frame.px {
        let a = p >> 24;
        let c = [(p >> 16) & 0xFF, (p >> 8) & 0xFF, p & 0xFF];
        rgba.extend_from_slice(&match a {
            _ if frame.clear.is_none() || a == 255 => [c[0] as u8, c[1] as u8, c[2] as u8, 255],
            _ if behind != 0 => {
                let on = |c: u32| (c + behind * (255 - a) / 255).min(255) as u8;
                [on(c[0]), on(c[1]), on(c[2]), 255]
            }
            0 => [0; 4],
            _ => {
                let of = |c: u32| ((c * 255 + a / 2) / a).min(255) as u8;
                [of(c[0]), of(c[1]), of(c[2]), a as u8]
            }
        });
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
pub fn gather(dom: &Dom, at: &Url) -> Option<(Url, Option<Along>)> {
    if count() == 0 {
        return None;
    }
    let mine = crate::sandbox::origin(at);
    let (mut goes, mut away) = (Vec::new(), None);
    APART.with(|a| {
        let mut a = a.borrow_mut();
        let a = &mut *a;
        while a.rx.try_recv().is_ok() {}
        // A frame whose element has left the page ends.
        let gone: Vec<NodeId> = a.kids.keys().copied().filter(|&el| !held(dom, el)).collect();
        a.changed |= !gone.is_empty();
        gone.into_iter().for_each(|el| a.end(el));
        ways::downs(dom, a, &mine);
        ways::tell(dom, a);
        let all: Vec<(NodeId, Vec<Note>)> = a.kids.iter().map(|(&el, k)| (el, k.remote.rx.try_iter().collect())).collect();
        for (el, notes) in all {
            for note in notes {
                let Some(kid) = a.kids.get_mut(&el) else { continue };
                match note {
                    Note::Loaded { id, url, .. } if id == kid.load => {
                        (kid.loaded, kid.url, kid.scroll) = (true, url, 0.0);
                        if kid.stopped != id {
                            a.news.push_back(News::Load(el));
                        }
                    }
                    Note::Stopped { id } if id == kid.load => kid.loaded = true,
                    Note::Stayed { id } if id == kid.load => {
                        kid.loaded = true;
                        a.news.push_back(News::Load(el));
                    }
                    Note::Frame(frame) => {
                        (kid.height, kid.scroll, kid.editable, kid.drawn) = (frame.height, frame.scroll, frame.editable, (frame.w, frame.h));
                        kid.picture = Some(Rc::new(pictured(&frame, DARK.get())));
                        kid.caret = frame.caret;
                        kid.place = frame.place;
                        a.changed = true;
                    }
                    Note::Link(link, cursor) => {
                        kid.link = (link.clone(), cursor);
                        if a.hover == Some(el) {
                            a.passed.push(Pass::Link(link, cursor));
                        }
                    }
                    // The page in the frame goes elsewhere by itself: a link in it, or a script.
                    Note::Navigate(url) => {
                        let sends = kid.sends.take().filter(|s| s.0 == url).map(|s| s.1);
                        goes.push((el, url, sends, std::mem::take(&mut kid.replaces)));
                    }
                    Note::UrlChanged(url) => kid.url = url,
                    Note::Entry(crate::trail::Move::Here { push, url, state, .. }) => a.news.push_back(News::Step(el, url, state, push)),
                    Note::Up(Up::Replaces) => kid.replaces = true,
                    Note::Up(Up::Walk(by, only)) => a.news.push_back(News::Walk(el, by, only || denied(dom, el).has(Flags::OTHERS))),
                    Note::Up(Up::Frames(tree)) => {
                        kid.tree = tree;
                        ways::stale();
                    }
                    Note::ScrollTo(y, height) => {
                        kid.height = height;
                        kid.scroll_to(y);
                    }
                    Note::WheelUnhandled(dy) => {
                        if !kid.scroll_to(kid.scroll + dy) {
                            a.passed.push(Pass::Wheel(dy));
                        }
                    }
                    Note::Composed if a.focus == Some(el) => a.passed.push(Pass::Composed),
                    Note::KeyUnhandled(name) => {
                        let by = key_scrolls(&name, kid.room.1);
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
                    Note::AskMicrophone(url) => a.passed.push(Pass::Microphone(url)),
                    Note::Microphone(on) => kid.listening = on,
                    Note::AskClip(origin) => a.passed.push(Pass::Clip(origin)),
                    Note::Up(Up::Found { of, .. }) => a.found.push((el, of)),
                    Note::Up(Up::Sends(url, what)) => kid.sends = Some((url, what)),
                    Note::Up(Up::Tab(back)) => a.passed.push(Pass::Tab(el, back)),
                    Note::Up(Up::Heard) => kid.owed = kid.owed.saturating_sub(1),
                    Note::Up(Up::Post { data, origin, target, to, mut from }) => {
                        from.insert(0, el);
                        ways::up(dom, a, &mine, el, to, ways::Load::Post { data, origin, target, from: Way { up: 0, down: from } });
                    }
                    Note::Up(Up::Go { url, to, body }) => {
                        if let Some(to) = ways::up(dom, a, &mine, el, to, ways::Load::Go(url, body)) {
                            away = Some(to);
                        }
                    }
                    _ => {}
                }
            }
        }
    });
    for (el, url, sends, replaces) in goes {
        // The browser's own pages are not for frames.
        if url.scheme() == "about" && !matches!(url.path(), "blank" | "srcdoc") {
            continue;
        }
        // The page's policy has a say in where its frames go, too; and no page takes itself to a file of the user's.
        if matches!(url.scheme(), "http" | "https" | "about" | "data" | "blob") && crate::csp::within(dom.top(el), || crate::csp::frame(&url)) && !crate::trackers::refused(Some(at), &url) {
            if matches!(url.scheme(), "http" | "https") && crate::sandbox::own(at, &url) && !denied(dom, el).has(Flags::ORIGIN) {
                APART.with(|a| a.borrow_mut().news.push_back(News::Home(el, url, sends, replaces)));
                continue;
            }
            let framed = Framed::new(dom, at, el, &url, Default::default(), false);
            APART.with(|a| a.borrow_mut().news.push_back(News::Went(el, url.clone(), replaces)));
            go(el, url, framed);
        }
    }
    away
}

impl Page {
    /// A link in a page without scripts that is in a frame goes where its target says: answers whether that is not
    /// the frame itself.
    pub(crate) fn far_link(&self, a: NodeId, url: &Url) -> bool {
        self.far_target(a, "target", url, None)
    }

    /// The same of a form, and what it sends, which the button `by` may have a target of its own for.
    pub(crate) fn far_form(&self, form: NodeId, by: Option<NodeId>, (url, body): &crate::forms::Request) -> bool {
        let over = by.filter(|&b| self.dom.element(b).is_some_and(|e| e.attr("formtarget").is_some()));
        self.far_target(over.unwrap_or(form), if over.is_some() { "formtarget" } else { "target" }, url, body.clone())
    }

    fn far_target(&self, at: NodeId, name: &str, url: &Url, body: Option<(String, Vec<u8>)>) -> bool {
        if !framed() {
            return false;
        }
        // Without scripts nobody but the user sets these off.
        acted();
        let named = |n: NodeId, name: &str| self.dom.element(n).and_then(|e| e.attr(name)).map(|t| t.trim().to_ascii_lowercase());
        let of = |n: NodeId| named(n, "target");
        let all = || self.dom.descendants(Dom::ROOT).into_iter().find(|&n| self.dom.tag(n) == "base" && of(n).is_some()).and_then(of);
        match named(at, name).or_else(all).as_deref() {
            None | Some("" | "_self") => false,
            Some(up @ ("_top" | "_parent")) => {
                go_up(url.clone(), up == "_top", &self.url, Some((body, asker(&self.url))));
                true
            }
            // A tab of its own has no way to be told what is sent.
            Some(_) if body.is_some() => false,
            Some(_) => {
                if matches!(url.scheme(), "http" | "https") {
                    open_tab(url.clone(), crate::sandbox::of(Dom::ROOT));
                }
                true
            }
        }
    }

    /// The page around this one goes back or on, and this one with it.
    pub(crate) fn to_place(&mut self, net: &mut Net, fonts: &mut Fonts, by: i32, url: &str, state: &str) {
        self.have(net, fonts, |js| js.to_place(by, url, state));
    }

    /// The page around this one shows another part of it.
    pub(crate) fn to_part(&mut self, net: &mut Net, fonts: &mut Fonts, url: &Url) {
        if self.is_live() {
            self.have(net, fonts, |js| js.to_part(url));
        } else {
            self.show_part(net, fonts, url.clone());
        }
    }

    /// Take in what the pages in the frames have sent; the page is drawn again if their pictures changed.
    pub(crate) fn far_news(&mut self) {
        DARK.set(self.own_bg.1);
        if let Some((url, body)) = gather(&self.dom, &self.url) {
            self.pending_nav = Some((url.clone(), blamed(&url, body)));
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
                kid.remote.send(Cmd::Far(Down::Window(r)));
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
        if let Some(at) = el {
            // While the page is laid out, which the focus may be the end of.
            self.far_around(at);
            self.focus(net, fonts, el, false);
            focus_on(el);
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

    /// The same of what an input method has to say.
    pub(crate) fn far_compose(&mut self, step: &crate::ime::Step) -> bool {
        APART.with(|a| {
            let a = a.borrow();
            let Some(kid) = a.focus.and_then(|el| a.kids.get(&el)) else { return false };
            kid.remote.send(Cmd::Compose(step.clone()));
            true
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::paint::Canvas;
    use std::sync::Mutex;

    /// A little web server that answers by looking at the whole request.
    pub(crate) fn serve(answer: impl Fn(&str, &str) -> String + Send + Sync + 'static) -> Url {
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

    pub(crate) fn html(headers: &str, body: &str) -> String {
        format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
    }

    /// What the window would do with what the frames hand on.
    pub(crate) fn pass_on(h: &mut crate::interact::tests::Hands) {
        for p in passed() {
            if let Pass::Tab(el, back) = p {
                if h.page.dom.ui.focus == Some(el) {
                    h.page.tab(&mut h.net, &mut h.fonts, back);
                }
            }
        }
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
        let save = Cmd::Save(crate::interact::aside::Want::Link, Box::new(move |got| tx.send(got.map(|g| g.job)).unwrap()));
        assert!(hand_on(save).is_none());
        // It is on its way when the answer comes, and goes where the user says.
        let job = rx.recv_timeout(Duration::from_secs(20)).unwrap().unwrap().expect("a file on its way");
        let to = std::env::temp_dir().join(format!("swish-far-{}", crate::hoard::random_name()));
        job.put(crate::downloads::Place::At(to.clone()));
        assert_eq!((job.wait().path, std::fs::read(&to).unwrap()), (to.clone(), b"kept".to_vec()));
        std::fs::remove_file(to).unwrap();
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
    fn an_input_method_goes_to_the_page_in_the_frame() {
        use crate::ime::{Preedit, Step};
        let other = serve(|_, _| html("", "<!DOCTYPE html><body style='margin:0'><input id=i style='margin:20px;width:100px'><script>i.addEventListener('compositionend',()=>parent.postMessage(i.value,'*'))</script>"));
        let url = around(&other, "/", "addEventListener('message',e=>say(e.data));addEventListener('compositionupdate',()=>say('told'))");
        let mut p = Shown::live(&url);
        assert!(p.until(|p| p.pixel(30, 32) != 0) && takes_text().is_none());
        p.page.pointer_down(&mut p.net, &mut p.fonts, 40.0, 32.0, 1);
        p.page.pointer_up(&mut p.net, &mut p.fonts, 40.0, 32.0, 1);
        // The caret is told of in the picture of the page around.
        assert!(p.until(|p| { p.pixel(1, 1); takes_text() == Some(true) && crate::ime::take().is_some_and(|r| r.0 >= 20.0 && r.1 >= 20.0 && r.3 < 60.0) }));
        p.page.compose(&mut p.net, &mut p.fonts, Step::Preedit(Preedit::new("に", None)));
        p.page.compose(&mut p.net, &mut p.fonts, Step::Commit("日".into()));
        assert!(p.until(|p| p.title().ends_with("日")), "{}", p.title());
        assert!(!p.title().contains("told"), "the page around does not hear of it");
    }

    #[test]
    fn frames_in_frames_reach_the_outermost_page_through_those_between() {
        let inner = serve(|_, _| html("", "<!DOCTYPE html><script>top.postMessage('deep'+location.ancestorOrigins.length,'*');parent.postMessage('near','*')</script>"));
        let middle = serve(move |_, _| html("", &format!("<!DOCTYPE html><iframe id=f src='{inner}'></iframe><script>addEventListener('message',e=>parent.postMessage('between saw '+e.data+' '+(e.source===f.contentWindow),'*'))</script>")));
        let url = around(&middle, "/", "addEventListener('message',e=>say(e.data+' '+(e.source===f.contentWindow)+' '+(e.source===null)))");
        let p = Shown::once(&url);
        let mut said: Vec<String> = p.title().split('|').map(String::from).collect();
        said.sort();
        // What was meant for the outermost page comes to it from the one further in, not from the frame it came through.
        assert_eq!(said, ["between saw near true true false", "deep2 false false"]);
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
        let here = serve(move |request, path| match path.split('?').next().unwrap() {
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
        assert!(p.until(|p| inside(p) == "GET"), "{}", inside(&mut p));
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
        assert_eq!(blame(&url).unwrap().origin(), other.origin(), "the server hears who sent it");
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
    fn a_sandbox_shows_what_is_in_it() {
        let other = serve(|_, _| html("", RED));
        for said in ["sandbox", "sandbox=allow-scripts", "sandbox='allow-same-origin allow-scripts allow-forms'"] {
            let url = around_as(&other, "/", said, "f.addEventListener('load',()=>say('load'))");
            let mut p = Shown::once(&url);
            assert_eq!((p.title().as_str(), count()), ("load", 1), "{said}");
            assert_eq!(p.pixel(100, 50), 0xFF0000, "{said}");
        }
    }
}
