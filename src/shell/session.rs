//! The window as it was: its tabs are written down as they change, so that they can be brought
//! back after a crash, when the browser is started again, or when a closed window or tab is
//! opened again (the files are in `places::session`, what a page has to do with it in `trail`).
//!
//! Each window writes a file of its own, a little while after something changed and on a thread of
//! its own. One that finds the file of a window that did not close properly offers to bring it
//! back, and does nothing by itself: a page that crashes the browser cannot do so over and over.
//! A tab that is brought back has no page, and no thread for one, until it is looked at.

use super::*;
use crate::places::session::{self as files, Left, Live};
use crate::trail::{Form, Move, Resume};
use serde_json::{json, Value};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

/// How long after a change it is written down, and how long after the last time at the soonest.
const SOON: (Duration, Duration) = (Duration::from_millis(1000), Duration::from_millis(3000));
/// So many places are kept of a tab, addresses no longer than this, and so much of states and fields in a window.
const MOST_PLACES: usize = 50;
const MOST_ADDRESS: usize = 64 << 10;
const MOST_EXTRA: usize = 8 << 20;

/// What is kept of a place a tab has been to, besides its address.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Spot {
    /// `history.state` there, as JSON.
    state: Option<String>,
    /// How far down the page was, once it has been left.
    scroll: Option<f32>,
    /// Its scripts see to the scrolling (`history.scrollRestoration`).
    manual: bool,
    form: Form,
    /// When it was gone to.
    at: i64,
    /// The load its document came with: places with the same one are places of one document.
    doc: u64,
    /// What its page was called. (This is not written down: the history knows it.)
    title: String,
}

/// The places of a tab, as its history has them, and the document on show.
#[derive(Default)]
pub(super) struct Trail {
    spots: Vec<Spot>,
    /// The load of the document on show; 0 when that is not the one of the place the tab is at.
    shown: u64,
    /// Counts what changed that shows nowhere else.
    rev: u64,
    /// The tab was brought back and has not been looked at: it has no page, nor a thread for one.
    asleep: bool,
    /// Where the tab was before the loads that are under way.
    before: Option<Before>,
}

/// Where a tab was when a load was asked for, to be there again if it comes to nothing.
struct Before {
    pos: usize,
    shown: u64,
    spot: Spot,
    /// The loads asked for since, each with the place it is for.
    goals: Vec<(u64, usize)>,
    /// A page whose turn was over when it came: another had been asked for.
    passed: Option<(u64, Url, bool)>,
}

/// The user is asked whether to bring back what did not close properly.
struct Ask {
    left: Vec<Left>,
    /// Which button is in hand: bring back (0), or close (1).
    at: Option<u8>,
}

enum Job {
    /// This is the window's file from now on.
    Become(Box<Live>),
    /// Make a file for the window, and say which windows did not close, if that is asked.
    Begin(bool),
    Write(Option<Value>),
    Closed(Value),
    Dismiss(Vec<Left>),
    /// The window closes: it goes among the closed ones, and its file goes.
    End(Value),
    Settle(Sender<()>),
}

/// The thread that writes, and the window's end of it. Dropping it waits until all is written.
struct Keeper {
    tx: Option<Sender<Job>>,
    left: Receiver<Vec<Left>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Keeper {
    fn start(profile: PathBuf, wake: Wake) -> Keeper {
        let (tx, jobs) = std::sync::mpsc::channel();
        let (found, left) = std::sync::mpsc::channel();
        let thread = std::thread::Builder::new().name("session".into()).spawn(move || keep(&profile, jobs, found, wake)).ok();
        Keeper { tx: Some(tx), left, thread }
    }

    fn send(&self, job: Job) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(job);
        }
    }

    /// Wait until all that was asked is done, but not for ever.
    fn settle(&self) {
        let (tx, rx) = std::sync::mpsc::channel();
        self.send(Job::Settle(tx));
        let _ = rx.recv_timeout(Duration::from_secs(2));
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        self.tx = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn keep(profile: &Path, jobs: Receiver<Job>, found: Sender<Vec<Left>>, wake: Wake) {
    let mut live: Option<Live> = None;
    while let Ok(job) = jobs.recv() {
        match job {
            Job::Become(new) => {
                if let Some(old) = live.replace(*new) {
                    old.end();
                }
            }
            Job::Begin(look) => {
                live = live.or_else(|| Live::begin(profile));
                if look {
                    let left = files::left(profile);
                    files::tidy(profile);
                    if !left.is_empty() && found.send(left).is_ok() {
                        wake();
                    }
                }
            }
            Job::Write(window) => {
                if let Some(l) = &mut live {
                    l.write(window.as_ref());
                }
            }
            Job::Closed(what) => {
                files::put_closed(profile, what);
            }
            Job::Dismiss(left) => files::dismiss(profile, &left),
            Job::End(window) => {
                files::put_closed(profile, window);
                if let Some(l) = live.take() {
                    l.end();
                }
            }
            Job::Settle(done) => {
                let _ = done.send(());
            }
        }
    }
}

/// What a window keeps for all this.
pub(super) struct Session {
    /// The browser is to go on where it was left, by the user's choice.
    pub continues: bool,
    keeper: Option<Keeper>,
    /// The window's tabs are written down as they change.
    on: bool,
    /// What the window is to bring back as it opens, with the file that is then its own.
    back: Option<(Box<Live>, Value)>,
    /// Other windows to open with it, by the names of their files.
    others: Vec<String>,
    /// Whether to look for windows that did not close.
    look: bool,
    ask: Option<Ask>,
    /// The state of the window last seen, when it is to be written and when it last was.
    seen: u64,
    due: Option<Instant>,
    wrote: Option<Instant>,
    soon: (Duration, Duration),
    /// Counts the times the window was moved or sized, and where it was when it did not fill the screen.
    moved: u64,
    place: Option<Value>,
    /// What had been forgotten when last looked at, and when that was.
    gone: u64,
    since: i64,
}

impl Session {
    pub fn new() -> Session {
        Session { continues: false, keeper: None, on: false, back: None, others: Vec::new(), look: false, ask: None, seen: 0, due: None, wrote: None, soon: SOON, moved: 0, place: None, gone: 0, since: files::now() }
    }
}

fn now() -> i64 {
    crate::cookies::now()
}

fn blank(url: &Url) -> bool {
    url.as_str() == "about:blank"
}

/// Would a window at this place, of this size, be where the user can take hold of it, on one of these screens?
fn in_sight(at: (i32, i32), size: (f32, f32), screens: &[(i32, i32, u32, u32)]) -> bool {
    screens.iter().any(|&(x, y, w, h)| at.0 + 60 < x + w as i32 && at.0 + size.0 as i32 - 60 > x && at.1 >= y - 12 && at.1 + 30 < y + h as i32)
}

// ---------------------------------------------------------------- a tab

/// Take what was gone to between two times out of a tab's places; the one it is at may stay.
fn forget_places(history: &mut Vec<Url>, spots: &mut Vec<Spot>, pos: &mut usize, (from, to): (i64, i64), open: bool) {
    spots.resize_with(history.len(), Spot::default);
    let goes: Vec<bool> = spots.iter().enumerate().map(|(i, s)| !(open && i == *pos) && (from..=to).contains(&if s.at > 0 { s.at } else { now() })).collect();
    if !goes.contains(&true) {
        return;
    }
    let mut i = 0;
    history.retain(|_| {
        i += 1;
        !goes[i - 1]
    });
    i = 0;
    spots.retain(|_| {
        i += 1;
        !goes[i - 1]
    });
    *pos = goes.iter().take(*pos).filter(|g| !**g).count().min(history.len().saturating_sub(1));
    // What the page knows of its places is no longer so: they are loaded, not walked to.
    for (i, s) in spots.iter_mut().enumerate() {
        if i != *pos {
            s.doc = 0;
        }
    }
}

/// A tab's places as they are written down. `None` if it has been nowhere.
fn written(title: &str, zoom: f32, history: &[Url], spots: &[Spot], pos: usize, room: &mut usize) -> Option<Value> {
    if history.iter().all(blank) {
        return None;
    }
    let none = Spot::default();
    // The place it is at comes first where there is not the room for all.
    let pos = pos.min(history.len() - 1);
    let from = (pos + 1).saturating_sub(MOST_PLACES).max(history.len().saturating_sub(MOST_PLACES).min(pos));
    let mut order: Vec<usize> = (from..history.len()).take(MOST_PLACES).filter(|&i| history[i].as_str().len() <= MOST_ADDRESS).collect();
    order.sort_by_key(|&i| (i != pos, i));
    let mut list: Vec<(usize, Value)> = order
        .into_iter()
        .map(|i| {
            let s = spots.get(i).unwrap_or(&none);
            let mut v = json!({ "u": history[i].as_str(), "t": s.at });
            if let Some(y) = s.scroll {
                v["y"] = json!(y.round());
            }
            if s.manual {
                v["m"] = json!(true);
            }
            let size = s.state.as_ref().map_or(0, String::len) + s.form.iter().map(|f| f.0.len() + f.1.len()).sum::<usize>();
            if size > 0 && size <= *room {
                *room -= size;
                if let Some(state) = &s.state {
                    v["s"] = json!(state);
                }
                if !s.form.is_empty() {
                    v["f"] = json!(s.form);
                }
            }
            (i, v)
        })
        .collect();
    list.sort_by_key(|l| l.0);
    let at = list.iter().position(|l| l.0 >= pos).unwrap_or(list.len().checked_sub(1)?);
    Some(json!({ "title": title, "pos": at, "zoom": zoom, "list": list.into_iter().map(|l| l.1).collect::<Vec<_>>() }))
}

/// The places of a tab that was written down, now or in the way of before.
fn read(tab: &Value) -> Option<(Vec<Url>, Vec<Spot>, usize)> {
    let pos = files::pos_of(tab);
    let (mut history, mut spots, mut at) = (Vec::new(), Vec::new(), 0);
    for (i, p) in files::list_of(tab).iter().enumerate().take(4 * MOST_PLACES) {
        let Some(url) = files::address_of(p).and_then(|u| Url::parse(u).ok()) else { continue };
        if url.scheme() == "javascript" {
            continue;
        }
        if i <= pos {
            at = history.len();
        }
        let form = p["f"].as_array().into_iter().flatten().filter_map(|f| Some((f[0].as_str()?.to_string(), f[1].as_str()?.to_string()))).collect();
        history.push(url);
        spots.push(Spot { state: p["s"].as_str().map(str::to_string), scroll: p["y"].as_f64().map(|y| (y as f32).max(0.0)).filter(|y| y.is_finite()), manual: p["m"] == json!(true), form, at: p["t"].as_i64().unwrap_or(0), doc: 0, title: String::new() });
    }
    (!history.is_empty()).then_some((history, spots, at))
}

impl Tab {
    /// What is kept of the place the tab is at.
    fn spot(&mut self) -> &mut Spot {
        let n = self.history.len().max(1);
        self.trail.spots.resize_with(n, Spot::default);
        &mut self.trail.spots[self.hist_pos.min(n - 1)]
    }

    /// The page is being left, or written down: how far it was scrolled is kept with its place.
    pub(super) fn remember(&mut self) {
        let (y, shown) = (self.scroll, self.trail.shown);
        if shown != 0 && !self.reader && !self.trail.asleep && self.spot().doc == shown {
            self.spot().scroll = Some(y);
        }
    }

    /// The page for a load is there, at a new place or at the one the tab is at.
    pub(super) fn arrived(&mut self, id: u64, push: bool) {
        let at = now();
        if push {
            let pos = self.hist_pos;
            self.trail.spots.truncate(pos);
            *self.spot() = Spot { at, ..Spot::default() };
        }
        let s = self.spot();
        s.doc = id;
        if s.at == 0 {
            s.at = at;
        }
        self.trail.shown = id;
    }

    /// The tab is about to go somewhere.
    fn leaving(&mut self) -> &mut Before {
        self.remember();
        if self.trail.before.is_none() {
            self.trail.before = Some(Before { pos: self.hist_pos, shown: self.trail.shown, spot: self.spot().clone(), goals: Vec::new(), passed: None });
        }
        self.trail.before.as_mut().expect("it was just put there")
    }

    /// The load with this number has been asked for, for the place the tab is at.
    pub(super) fn setting_out(&mut self, id: u64) {
        let pos = self.hist_pos;
        self.leaving().goals.push((id, pos));
    }

    /// It has come to a page.
    pub(super) fn settled_in(&mut self) {
        self.trail.before = None;
    }

    /// The page for an earlier load has come after another was asked for.
    pub(super) fn passed(&mut self, id: u64, url: Url, push: bool) {
        if let Some(b) = self.trail.before.as_mut().filter(|b| b.goals.iter().any(|g| g.0 == id)) {
            b.passed = Some((id, url, push));
        }
    }

    /// A script wrote another document in place of the one on show. It has the same place, but is not
    /// what is there when the place is come back to, nor what the other places of the old one are of.
    pub(super) fn rewritten(&mut self) {
        self.remember();
        self.trail.shown = 0;
        self.trail.rev += 1;
    }

    /// The page on show is called this: so is its place, in the lists of where the tab has been.
    pub(super) fn called(&mut self, title: &str) {
        if !self.trail.asleep && self.spot().title != title {
            self.spot().title = title.to_string();
        }
    }

    /// What the page at one of the tab's places was called, if it has been on show since the window opened.
    pub(super) fn title_at(&self, i: usize) -> Option<&str> {
        self.trail.spots.get(i).map(|s| s.title.as_str()).filter(|t| !t.is_empty())
    }

    /// The load asked for last came to nothing: the tab is where it was. Answers the page that came
    /// meanwhile for an earlier one, with its place, if there is one: it is that which is on show.
    pub(super) fn back_again(&mut self) -> Option<(u64, Url, bool)> {
        let b = self.trail.before.take()?;
        self.hist_pos = b.pos.min(self.history.len().saturating_sub(1));
        self.trail.shown = b.shown;
        self.trail.rev += 1;
        let now = self.spot();
        // What was typed is told of when a page is left, which may have been after that.
        let form = if now.form.is_empty() { b.spot.form } else { std::mem::take(&mut now.form) };
        *now = Spot { form, ..b.spot };
        let goal = b.passed.as_ref().and_then(|p| b.goals.iter().find(|g| g.0 == p.0));
        if let (Some(&(_, pos)), Some((_, _, false))) = (goal, &b.passed) {
            self.hist_pos = pos.min(self.history.len().saturating_sub(1));
        }
        b.passed
    }

    /// The load that follows is of the place the tab is at: tell the page how it was left.
    pub(super) fn come_back(&mut self, id: u64) {
        self.remember();
        // Loaded anew where it stands, a page begins with its fields as it gives them.
        if self.trail.shown != 0 {
            self.spot().form.clear();
        }
        let s = self.spot();
        let resume = Resume { id, scroll: s.scroll.filter(|_| !s.manual), state: s.state.clone(), manual: s.manual, form: s.form.clone() };
        self.remote.send(Cmd::Resume(Box::new(resume)));
    }

    /// Go so many places back or on. Answers whether there is a page to be loaded for it: among
    /// the places of one document its scripts do the going.
    pub(super) fn walk(&mut self, delta: isize, live: bool) -> Option<Url> {
        let target = usize::try_from(self.hist_pos as isize + delta).ok().filter(|&t| t < self.history.len())?;
        self.remember();
        let shown = self.trail.shown;
        if live && delta != 0 && shown != 0 && !self.reader && self.loading.is_none() && self.spot().doc == shown && self.trail.spots.get(target).is_some_and(|s| s.doc == shown) {
            self.remote.send(Cmd::Hop(delta as i32));
            return None;
        }
        self.leaving();
        self.hist_pos = target;
        self.trail.shown = 0;
        Some(self.history[target].clone())
    }

    fn back(tab: &Value) -> Option<Tab> {
        let (history, spots, pos) = read(tab)?;
        let mut t = Tab::on(Remote::none());
        t.url = Some(history[pos].clone());
        t.marked = crate::places::marked(&history[pos]);
        (t.history, t.hist_pos) = (history, pos);
        t.title = tab["title"].as_str().unwrap_or("").to_string();
        t.zoom = tab["zoom"].as_f64().map_or(1.0, |z| (z as f32).clamp(menu::ZOOMS[0], menu::ZOOMS[menu::ZOOMS.len() - 1]));
        t.trail = Trail { spots, asleep: true, ..Trail::default() };
        Some(t)
    }
}

// ---------------------------------------------------------------- the window

impl App {
    /// Where this window's tabs are written down. `None` for a private window, and for an app's.
    fn profile(&self) -> Option<PathBuf> {
        if crate::places::private() || self.app.is_some() {
            return None;
        }
        #[cfg(test)]
        return Some(crate::places::test_dir());
        #[cfg(not(test))]
        crate::ext::profile_dir()
    }

    /// Before the window opens: what it is to bring back. `asked` is what the window that opened
    /// this one had to say: the time a closed window was closed, the name of a window's file, or
    /// "none" for a new window. Without it this is a start of the browser.
    pub(super) fn session_prepare(&mut self, asked: Option<&str>) {
        let Some(profile) = self.profile() else { return };
        let s = &mut self.session;
        s.continues = crate::settings::get("start") == "continue";
        // A start of the browser with nowhere to go is one with the page the user has chosen, if there is one.
        if let Some(page) = crate::settings::start_page().filter(|_| asked.is_none() && blank(&self.initial)) {
            self.initial = page;
        }
        let mut names = match asked {
            Some("none") => Vec::new(),
            Some(name) => match name.parse::<i64>() {
                Ok(at) => files::revive(&profile, at).into_iter().collect(),
                Err(_) => vec![name.to_string()],
            },
            None if s.continues => files::resume(&profile),
            None => Vec::new(),
        };
        while s.back.is_none() && !names.is_empty() {
            s.back = Live::adopt(&profile, &names.remove(0)).map(|(live, w)| (Box::new(live), w));
        }
        s.others = names;
        s.look = asked.is_none() && s.back.is_none();
        s.on = true;
    }

    /// Where the window is to be, if it is one that was open before.
    pub(super) fn session_place(&self, screens: &[(i32, i32, u32, u32)], attrs: winit::window::WindowAttributes) -> winit::window::WindowAttributes {
        let Some(p) = self.session.back.as_ref().map(|b| &b.1["place"]).filter(|p| p.is_object()) else { return attrs };
        let n = |k: &str| p[k].as_f64().filter(|v| v.abs() < 30_000.0).map(|v| v as f32);
        let (Some(w), Some(h)) = (n("w"), n("h")) else { return attrs };
        let size = (w.max(420.0), h.max(260.0));
        let mut attrs = attrs.with_inner_size(LogicalSize::new(size.0, size.1)).with_maximized(p["max"] == json!(true));
        if let Some(at) = n("x").zip(n("y")).map(|(x, y)| (x as i32, y as i32)).filter(|&at| in_sight(at, size, screens)) {
            attrs = attrs.with_position(winit::dpi::PhysicalPosition::new(at.0, at.1));
        }
        attrs
    }

    /// The window has opened. Answers whether it has brought tabs back: then it has its page.
    pub(super) fn session_begin(&mut self) -> bool {
        let back = self.session.back.take();
        let look = std::mem::take(&mut self.session.look);
        if self.session.on {
            self.session.place = back.as_ref().map(|b| b.1["place"].clone()).filter(Value::is_object);
        }
        let window = back.map(|(live, window)| {
            self.keep(Job::Become(live));
            window
        });
        if self.session.on {
            self.keep(Job::Begin(look));
        }
        for name in std::mem::take(&mut self.session.others) {
            self.open_window("", false, Some(&name));
        }
        if !window.is_some_and(|w| self.bring_back(&w)) {
            return false;
        }
        // An address the browser was started with goes in a tab beside them.
        if !blank(&self.initial) {
            let url = self.initial.clone();
            self.tabs.push(Tab::new(&self.wake));
            self.show(self.tabs.len() - 1);
            self.load(url, true);
        }
        true
    }

    /// Have the thread that writes do something, if there is anything to be written for this window.
    fn keep(&mut self, job: Job) {
        if self.session.keeper.is_none() {
            let Some(profile) = self.profile() else { return };
            self.session.keeper = Some(Keeper::start(profile, self.wake.clone()));
        }
        if let Some(k) = &self.session.keeper {
            k.send(job);
        }
    }

    /// See that what was closed is written down, before the list is read.
    fn settled(&self) -> Option<PathBuf> {
        if let Some(k) = &self.session.keeper {
            k.settle();
        }
        self.profile()
    }

    /// Put the tabs of a window that was written down in place of this one's. Answers whether there were any.
    fn bring_back(&mut self, window: &Value) -> bool {
        let mut active = 0;
        let mut tabs = Vec::new();
        for (i, v) in window["tabs"].as_array().into_iter().flatten().enumerate() {
            let Some(tab) = Tab::back(v) else { continue };
            if i as u64 <= window["active"].as_u64().unwrap_or(0) {
                active = tabs.len();
            }
            tabs.push(tab);
        }
        if tabs.is_empty() {
            return false;
        }
        self.tabs = tabs;
        self.active = active;
        self.show(active);
        self.sync_address();
        self.redraw();
        true
    }

    /// A tab that was brought back is looked at for the first time: its page is loaded.
    pub(super) fn rouse(&mut self, i: usize) {
        if !std::mem::take(&mut self.tabs[i].trail.asleep) {
            return;
        }
        let wake = self.wake.clone();
        self.tabs[i].remote = crate::tabhost::spawn(move || wake());
        self.tabs[i].sent = (0.0, 0.0, 0.0, 0.0);
        if let Some(url) = self.tabs[i].history.get(self.tabs[i].hist_pos).cloned() {
            self.load_tab(i, url, false);
        }
    }

    // ------------------------------------------------------------ what the pages tell

    /// A script moved about in the places of its document, or made one.
    pub(super) fn entry(&mut self, i: usize, what: Move) {
        let tab = &mut self.tabs[i];
        tab.trail.rev += 1;
        tab.remember();
        match what {
            Move::Here { push, url, state, manual } => {
                if push && !tab.history.is_empty() {
                    tab.hist_pos += 1;
                }
                let (pos, doc) = (tab.hist_pos, tab.trail.shown);
                if push {
                    tab.history.truncate(pos);
                    tab.trail.spots.truncate(pos);
                }
                match tab.history.get_mut(pos) {
                    Some(here) => *here = url,
                    None => tab.history.push(url),
                }
                let form = tab.trail.spots.last().map(|s| s.form.clone()).unwrap_or_default();
                let s = tab.spot();
                (s.state, s.manual, s.doc) = (state, manual, doc);
                if push {
                    (s.at, s.form) = (now(), form);
                }
            }
            Move::By(by) => {
                let Some(to) = usize::try_from(tab.hist_pos as isize + by as isize).ok().filter(|&t| t < tab.history.len()) else { return };
                tab.hist_pos = to;
                let s = tab.spot();
                if let Some(y) = s.scroll.filter(|_| !s.manual) {
                    let max = if i == self.active { self.max_scroll() } else { f32::MAX };
                    self.tabs[i].scroll = y.min(max);
                    self.send_view(i);
                }
            }
            Move::Lost(by) => {
                // The page has no such place after all: it is loaded.
                tab.trail.shown = 0;
                if let Some(url) = tab.walk(by as isize, false) {
                    self.load_tab(i, url, false);
                }
            }
        }
    }

    /// What is typed into the forms of the page with this load.
    pub(super) fn typed_in(&mut self, i: usize, id: u64, form: Form) {
        let trail = &mut self.tabs[i].trail;
        // The places of one document share its fields.
        for s in trail.spots.iter_mut().filter(|s| id != 0 && s.doc == id) {
            s.form = form.clone();
            trail.rev += 1;
        }
    }

    // ------------------------------------------------------------ writing it down

    /// A number that is another when there is something new to write down.
    fn session_sign(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.active, self.tabs.len(), self.session.moved).hash(&mut h);
        for t in &self.tabs {
            (t.trail.shown, t.trail.rev, t.hist_pos, t.history.len(), t.scroll.to_bits(), t.zoom.to_bits(), t.trail.asleep, &t.title).hash(&mut h);
            t.history.get(t.hist_pos).map(Url::as_str).hash(&mut h);
        }
        h.finish()
    }

    /// The window as it is written down. `None` if there is nothing in it.
    fn session_now(&mut self) -> Option<Value> {
        let mut room = MOST_EXTRA;
        let mut active = 0;
        let mut tabs = Vec::new();
        for (i, t) in self.tabs.iter_mut().enumerate() {
            t.remember();
            t.trail.spots.resize_with(t.history.len(), Spot::default);
            let Some(v) = written(&t.title, t.zoom, &t.history, &t.trail.spots, t.hist_pos, &mut room) else { continue };
            if i <= self.active {
                active = tabs.len();
            }
            tabs.push(v);
        }
        if let Some(w) = self.window.as_ref().filter(|w| w.is_minimized() != Some(true)) {
            let max = w.is_maximized();
            let mut place = self.session.place.take().unwrap_or_else(|| json!({}));
            // The place to go back to is the one it had before it filled the screen.
            if !max || !place["w"].is_number() {
                let size = w.inner_size().to_logical::<f32>(w.scale_factor());
                place = json!({ "w": size.width.round(), "h": size.height.round() });
                if let Ok(at) = w.outer_position() {
                    (place["x"], place["y"]) = (json!(at.x), json!(at.y));
                }
            }
            place["max"] = json!(max);
            self.session.place = Some(place);
        }
        (!tabs.is_empty()).then(|| {
            let mut v = json!({ "at": files::now(), "active": active, "tabs": tabs });
            if let Some(p) = &self.session.place {
                v["place"] = p.clone();
            }
            v
        })
    }

    /// Between events: see whether there is something to write down, or to ask. Answers when to look again.
    pub(super) fn session_tick(&mut self) -> Option<Instant> {
        if let Some(left) = self.session.keeper.as_ref().and_then(|k| k.left.try_recv().ok()) {
            self.session.ask = Some(Ask { left, at: None });
            self.redraw();
        }
        if !self.session.on {
            return None;
        }
        if self.session.gone != files::gone() {
            self.session.gone = files::gone();
            self.session_forget();
        }
        let (sign, now) = (self.session_sign(), Instant::now());
        let s = &mut self.session;
        if sign != s.seen {
            s.seen = sign;
            let (after, since) = s.soon;
            s.due.get_or_insert_with(|| s.wrote.map_or(now + after, |w| (now + after).max(w + since)));
        }
        if s.due.is_some_and(|d| d <= now) {
            (s.due, s.wrote) = (None, Some(now));
            self.session_write();
        }
        self.session.due
    }

    fn session_write(&mut self) {
        // What another window has forgotten meanwhile is not written down again.
        self.session_forget();
        let window = self.session_now();
        self.keep(Job::Write(window));
    }

    /// Forget in the tabs what some window has had forgotten.
    fn session_forget(&mut self) {
        let Some(profile) = self.profile() else { return };
        let since = std::mem::replace(&mut self.session.since, files::now());
        for range in files::forgotten(&profile, since) {
            for t in &mut self.tabs {
                forget_places(&mut t.history, &mut t.trail.spots, &mut t.hist_pos, range, true);
            }
            for c in &mut self.places.closed {
                forget_places(&mut c.history, &mut c.spots, &mut c.pos, range, false);
            }
            self.places.closed.retain(|c| !c.history.is_empty());
            self.redraw();
        }
    }

    /// The window is closing: it goes among those closed lately, from where it can be opened
    /// again or gone on with. A private window leaves nothing.
    pub(super) fn places_end(&mut self) {
        crate::places::flush();
        if self.profile().is_none() {
            return;
        }
        // While it was not known what to do with what was left, it stays as it is.
        self.session.ask = None;
        self.session_forget();
        // One with nothing in it is written down too: there is then nothing to go on with.
        let window = self.session_now().unwrap_or_else(|| json!({ "at": files::now(), "tabs": [] }));
        self.keep(Job::End(window));
        self.session.on = false;
        // Until it is done, the browser does not end.
        self.session.keeper = None;
    }

    /// The user would have the browser go on where it was left when it starts, or not.
    pub(super) fn session_choose(&mut self) {
        self.session.continues = !self.session.continues;
        let _ = crate::settings::set("start", if self.session.continues { "continue" } else { "new" });
        let said = if self.session.continues { "Swish will start with the tabs that were open when it was closed" } else { "Swish will start with a new tab" };
        self.notice = Some((said.to_string(), Instant::now()));
        self.redraw();
    }

    // ------------------------------------------------------------ what was closed

    /// A tab is about to be closed: it is kept to be opened again.
    pub(super) fn tab_closing(&mut self, i: usize) {
        self.tabs[i].remember();
        let tab = &mut self.tabs[i];
        tab.trail.spots.resize_with(tab.history.len(), Spot::default);
        let Some(v) = written(&tab.title, tab.zoom, &tab.history, &tab.trail.spots, tab.hist_pos, &mut { MOST_EXTRA / 8 }) else { return };
        // The time names it, so no two have the same.
        let at = files::now().max(self.places.closed.last().map_or(0, |c| c.at + 1));
        let tab = &self.tabs[i];
        self.places.closed.push(bar::Closed { history: tab.history.clone(), spots: tab.trail.spots.clone(), pos: tab.hist_pos.min(tab.history.len() - 1), title: tab.title.clone(), zoom: tab.zoom, index: i, at });
        if self.places.closed.len() > 25 {
            self.places.closed.remove(0);
        }
        self.keep(Job::Closed(json!({ "at": at, "index": i, "tab": v })));
    }

    /// What was closed lately that this window did not close itself, or has closed before: the oldest first.
    fn closed_before(&self) -> Vec<files::Closed> {
        let Some(profile) = self.settled() else { return Vec::new() };
        let mut all = files::closed(&profile);
        all.retain(|c| c.window.is_some() || !self.places.closed.iter().any(|m| m.at == c.at));
        all
    }

    /// The tabs and windows closed lately, the latest first.
    pub(super) fn closed_rows(&self) -> Vec<bar::Row> {
        use bar::{Does, Row};
        let before = self.closed_before();
        let mut tabs: Vec<(i64, Row)> = self.places.closed.iter().enumerate().map(|(i, c)| (c.at, Row::place(c.history[c.pos].as_str(), &c.title).doing(Does::Tab(i)))).collect();
        tabs.extend(before.iter().filter(|c| c.window.is_none()).map(|c| (c.at, Row::place(&c.url, &c.title).doing(Does::TabBefore(c.at)))));
        tabs.sort_by_key(|t| std::cmp::Reverse(t.0));
        let mut rows: Vec<Row> = tabs.into_iter().take(12).map(|t| t.1).collect();
        let windows: Vec<Row> = before.iter().rev().filter_map(|c| Some((c, c.window?))).take(6).map(|(c, n)| {
            let title = if c.title.is_empty() { &c.url } else { &c.title };
            Row::window(&if n == 1 { format!("Window: {title}") } else { format!("Window of {n} tabs: {title}") }, c.at)
        }).collect();
        if !rows.is_empty() && !windows.is_empty() {
            rows.push(Row::rule());
        }
        rows.extend(windows);
        if rows.is_empty() {
            rows.push(Row::new("Nothing was closed lately", Does::Nothing));
        }
        rows
    }

    /// Open again what was closed last, be it a tab or a window. While the user is asked about
    /// windows that did not close, it is those.
    pub(super) fn reopen_last(&mut self) {
        if self.session.ask.is_some() {
            return self.session_answer(true);
        }
        let before = self.closed_before().pop();
        match (self.places.closed.last().map(|c| c.at), before) {
            (at, Some(b)) if at.is_none_or(|at| b.at > at) => match b.window {
                Some(_) => self.reopen_window(b.at),
                None => self.reopen_before(b.at),
            },
            (Some(_), _) => self.reopen(self.places.closed.len() - 1),
            _ => {}
        }
    }

    /// Open a closed tab of this window again where it was, with the places it could go back to.
    pub(super) fn reopen(&mut self, which: usize) {
        if which >= self.places.closed.len() {
            return;
        }
        let c = self.places.closed.remove(which);
        if let Some(profile) = self.settled() {
            files::take_closed(&profile, c.at);
        }
        let mut tab = Tab::on(Remote::none());
        (tab.history, tab.hist_pos, tab.title, tab.zoom) = (c.history, c.pos, c.title, c.zoom);
        tab.url = tab.history.get(tab.hist_pos).cloned();
        // The documents they were of are gone.
        let spots = c.spots.into_iter().map(|s| Spot { doc: 0, ..s }).collect();
        tab.trail = Trail { spots, asleep: true, ..Trail::default() };
        self.put_tab(c.index, tab);
    }

    /// The same of one that another window closed, or the browser before it was last started.
    pub(super) fn reopen_before(&mut self, at: i64) {
        let Some(v) = self.settled().and_then(|p| files::take_closed(&p, at)) else { return };
        if let Some(tab) = Tab::back(&v["tab"]) {
            self.put_tab(v["index"].as_u64().unwrap_or(u64::MAX) as usize, tab);
        }
    }

    fn put_tab(&mut self, index: usize, tab: Tab) {
        let i = index.min(self.tabs.len());
        self.tabs.insert(i, tab);
        self.show(i);
        self.sync_address();
        self.redraw();
    }

    pub(super) fn reopen_window(&mut self, at: i64) {
        self.open_window("", false, Some(&at.to_string()));
    }

    // ------------------------------------------------------------ asking

    /// Where the question is, its button, and the cross that closes it.
    pub(super) fn session_rects(&self) -> [(f32, f32, f32, f32); 3] {
        let s = self.scale;
        let x1 = self.canvas.w as f32 - 14.0 * s;
        let w = (340.0 * s).min(x1 - 8.0 * s);
        // The find bar has the same corner.
        let y0 = self.chrome() + if self.tabs[self.active].find.is_some() { 52.0 } else { 8.0 } * s;
        let y1 = y0 + 132.0 * s;
        [(x1 - w, y0, x1, y1), (x1 - 108.0 * s, y1 - 46.0 * s, x1 - 16.0 * s, y1 - 14.0 * s), (x1 - 36.0 * s, y0 + 10.0 * s, x1 - 12.0 * s, y0 + 34.0 * s)]
    }

    /// Is something else open that lies over the question?
    fn session_under(&self) -> bool {
        self.menu.is_some() || self.asking.is_some() || !self.places.pops.is_empty() || self.places.bubble.is_some() || self.places.drop.is_some()
    }

    /// Something happened to the window. Answers whether it was for the question alone.
    pub(super) fn session_event(&mut self, event: &WindowEvent) -> bool {
        if matches!(event, WindowEvent::Moved(_) | WindowEvent::Resized(_)) {
            self.session.moved += 1;
        }
        if self.session.ask.is_none() || self.pressing || self.session_under() {
            return false;
        }
        let [panel, yes, no] = self.session_rects();
        let on = |r: (f32, f32, f32, f32), p: (f32, f32)| p.0 >= r.0 && p.0 < r.2 && p.1 >= r.1 && p.1 < r.3;
        let part = |p: (f32, f32)| if on(yes, p) { Some(0) } else if on(no, p) { Some(1) } else { None };
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                let p = (position.x as f32, position.y as f32);
                let at = part(p);
                if let Some(a) = self.session.ask.as_mut().filter(|a| a.at != at) {
                    a.at = at;
                    self.redraw();
                }
                if !on(panel, p) {
                    return false;
                }
                self.cursor = p;
                if self.hover != Hit::None {
                    self.tabs[self.active].remote.send(Cmd::Leave);
                    (self.hover, self.status) = (Hit::None, None);
                }
                if let Some(w) = &self.window {
                    w.set_cursor(CursorIcon::Default);
                }
                true
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button, .. } if on(panel, self.cursor) => {
                if let (MouseButton::Left, Some(k)) = (button, part(self.cursor)) {
                    self.session_answer(k == 0);
                }
                true
            }
            _ => false,
        }
    }

    /// Escape closes the question, if nothing else is open that it would close.
    pub(super) fn session_key(&mut self, key: &Key, pressed: bool) -> bool {
        let ours = pressed && matches!(key, Key::Named(NamedKey::Escape)) && self.session.ask.is_some() && !self.session_under() && !self.editing && self.tabs[self.active].find.is_none();
        if ours {
            self.session_answer(false);
        }
        ours
    }

    /// The user would have back what did not close properly, or not.
    fn session_answer(&mut self, yes: bool) {
        let Some(ask) = self.session.ask.take() else { return };
        self.redraw();
        if !yes {
            return self.keep(Job::Dismiss(ask.left));
        }
        let mut names: Vec<String> = ask.left.into_iter().map(|l| l.name).collect();
        // A window with nothing in it yet takes the place of the first of them.
        let free = self.tabs.iter().all(|t| t.history.iter().all(blank) && t.loading.as_ref().is_none_or(|l| blank(&l.url)));
        let profile = self.profile().filter(|_| free);
        while let (Some(profile), false) = (&profile, names.is_empty()) {
            let Some((live, window)) = Live::adopt(profile, &names.remove(0)) else { continue };
            self.keep(Job::Become(Box::new(live)));
            self.bring_back(&window);
            self.session.place = Some(window["place"].clone()).filter(Value::is_object);
            if let (Some(w), Some(p)) = (&self.window, &self.session.place) {
                if let (Some(pw), Some(ph)) = (p["w"].as_f64(), p["h"].as_f64()) {
                    let _ = w.request_inner_size(LogicalSize::new(pw.clamp(420.0, 30_000.0), ph.clamp(260.0, 30_000.0)));
                }
                w.set_maximized(p["max"] == json!(true));
            }
            break;
        }
        for name in names {
            self.open_window("", false, Some(&name));
        }
    }

    /// Put the question on show, for a picture of it.
    pub(super) fn session_show(&mut self) {
        self.session.ask = Some(Ask { left: vec![Left { name: String::new(), tabs: 4 }, Left { name: String::new(), tabs: 1 }], at: None });
    }

    pub(super) fn session_draw(&mut self) {
        let Some(ask) = &self.session.ask else { return };
        let (at, windows, tabs) = (ask.at, ask.left.len(), ask.left.iter().map(|l| l.tabs).sum::<usize>());
        let s = self.scale;
        let [p, yes, no] = self.session_rects();
        let (font, bold) = (self.ui_font, self.ui_bold);
        let c = &mut self.canvas;
        for k in 0..6 {
            let k = k as f32 * s;
            c.fill_rect(p.0 - k, p.1 - k + 3.0 * s, p.2 + k, p.3 + k + 3.0 * s, Color { r: 0, g: 0, b: 0, a: 9 });
        }
        rrect(c, p.0 - 1.0, p.1 - 1.0, p.2 + 1.0, p.3 + 1.0, 10.0 * s, FAINT);
        rrect(c, p.0, p.1, p.2, p.3, 9.0 * s, Color::WHITE);
        let x = p.0 + 16.0 * s;
        let were = match (tabs, windows) {
            (1, _) => "One tab was open.".to_string(),
            (t, 1) => format!("{t} tabs were open."),
            (t, w) => format!("{t} tabs in {w} windows were open."),
        };
        let old = c.set_clip(p.0, p.1, p.2 - 8.0 * s, p.3);
        c.text(&mut self.fonts, bold, 15.0 * s, x, p.1 + 28.0 * s, "Bring your tabs back?", TEXT, 0.0);
        c.text(&mut self.fonts, font, 12.5 * s, x, p.1 + 52.0 * s, "Swish did not close properly last time.", MUTED, 0.0);
        c.text(&mut self.fonts, font, 12.5 * s, x, p.1 + 70.0 * s, &were, MUTED, 0.0);
        c.restore_clip(old);
        rrect(c, yes.0, yes.1, yes.2, yes.3, 7.0 * s, if at == Some(0) { INK_HOVER } else { INK });
        let w = self.fonts.measure(bold, 12.5 * s, "Restore");
        c.text(&mut self.fonts, bold, 12.5 * s, (yes.0 + yes.2 - w) / 2.0, (yes.1 + yes.3) / 2.0 + 4.5 * s, "Restore", Color::WHITE, 0.0);
        let (cx, cy) = ((no.0 + no.2) / 2.0, (no.1 + no.3) / 2.0);
        if at == Some(1) {
            c.fill_circle(cx, cy, 11.0 * s, PAPER_HOVER);
        }
        cross(c, cx, cy, 3.8 * s, 1.5 * s, MUTED);
    }
}

#[cfg(test)]
impl App {
    /// Write everything down at once.
    pub(super) fn session_hurry(&mut self) {
        self.session.soon = (Duration::ZERO, Duration::ZERO);
    }

    pub(super) fn session_asks(&self) -> bool {
        self.session.ask.is_some()
    }

    pub(super) fn session_settle(&self) {
        self.settled();
    }

    pub(super) fn session_form(&self, i: usize) -> Form {
        self.tabs[i].trail.spots.get(self.tabs[i].hist_pos).map(|s| s.form.clone()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn a_tab_is_written_and_read_again() {
        let history: Vec<Url> = (0..120).map(|i| u(&format!("https://a.test/{i}"))).collect();
        let mut spots = vec![Spot { at: 5, ..Spot::default() }; 120];
        spots[100] = Spot { title: String::new(), state: Some("{\"a\":1}".into()), scroll: Some(40.4), manual: true, form: vec![("text q 0".into(), "x".into())], at: 9, doc: 3 };
        let v = written("T", 1.5, &history, &spots, 100, &mut { 1000 }).unwrap();
        let (h, s, pos) = read(&v).unwrap();
        assert!(h.len() <= MOST_PLACES && h[pos] == history[100] && h.last() == history.last());
        assert_eq!(s[pos], Spot { scroll: Some(40.0), doc: 0, ..spots[100].clone() });
        // Where there is no room for what the page keeps, the address is kept all the same.
        let v = written("T", 1.5, &history, &spots, 100, &mut { 3 }).unwrap();
        let (_, s, pos) = read(&v).unwrap();
        assert!(s[pos].state.is_none() && s[pos].form.is_empty() && s[pos].scroll == Some(40.0));
        // An address too long to keep goes, and a tab that has been nowhere has nothing to keep.
        let long = u(&format!("https://a.test/{}", "x".repeat(MOST_ADDRESS)));
        let (h, _, pos) = read(&written("T", 1.0, &[history[0].clone(), long.clone()], &[], 1, &mut { 10 }).unwrap()).unwrap();
        assert_eq!((h, pos), (vec![history[0].clone()], 0));
        assert!(written("T", 1.0, &[long], &[], 0, &mut { 10 }).is_none());
        assert!(written("T", 1.0, &[u("about:blank")], &[], 0, &mut { 10 }).is_none() && written("T", 1.0, &[], &[], 0, &mut { 10 }).is_none());
        // What makes no sense is passed over.
        let odd = json!({ "pos": 2, "zoom": 1e9, "list": [{ "u": "https://a.test/" }, 7, { "u": "https://b.test/", "s": 4, "y": -3, "f": [[1], ["a", "b"]] }, { "u": "javascript:alert(1)" }, { "u": "nowhere" }] });
        let (h, s, pos) = read(&odd).unwrap();
        assert_eq!((h.len(), pos, s[1].scroll, s[1].form.len()), (2, 1, Some(0.0), 1));
        assert!(read(&json!({ "list": [] })).is_none() && read(&json!(3)).is_none());
        assert_eq!(Tab::back(&odd).unwrap().zoom, 5.0);
    }

    #[test]
    fn a_window_is_put_only_where_it_can_be_seen() {
        let screens = [(0, 0, 1920, 1080), (-1280, 0, 1280, 1024)];
        for (at, seen) in [((10, 10), true), ((-1200, 50), true), ((1900, 10), false), ((-5000, 10), false), ((-8, -8), true), ((100, -400), false), ((100, 1070), false)] {
            assert_eq!(in_sight(at, (900.0, 600.0), &screens), seen, "{at:?}");
        }
        assert!(!in_sight((0, 0), (900.0, 600.0), &[]));
        let mut app = new_app(u("about:blank"), (900, 600), std::sync::Arc::new(|| {}), false);
        let place = |app: &mut App, p: Value| {
            let live = Live::begin(&crate::places::test_dir()).unwrap();
            app.session.back = Some((Box::new(live), json!({ "place": p })));
            let a = app.session_place(&screens, Window::default_attributes());
            (a.inner_size.is_some(), a.position.is_some(), a.maximized)
        };
        assert_eq!(place(&mut app, json!({ "x": 10, "y": 20, "w": 800, "h": 700, "max": true })), (true, true, true));
        assert_eq!(place(&mut app, json!({ "x": 9999, "y": 20, "w": 800, "h": 700 })), (true, false, false));
        assert_eq!(place(&mut app, json!({ "x": 9999, "w": 1e99, "h": 700 })), (false, false, false));
        assert_eq!(place(&mut app, json!("no")), (false, false, false));
    }

    #[test]
    fn places_are_forgotten_by_when_they_were_gone_to() {
        let urls: Vec<Url> = (0..4).map(|i| u(&format!("https://a.test/{i}"))).collect();
        let spots: Vec<Spot> = (0..4).map(|i| Spot { at: 10 * (i + 1), doc: 2, ..Spot::default() }).collect();
        let run = |pos: usize, range: (i64, i64), open: bool| {
            let (mut h, mut s, mut p) = (urls.clone(), spots.clone(), pos);
            forget_places(&mut h, &mut s, &mut p, range, open);
            assert_eq!(h.len(), s.len());
            (h.iter().map(|u| u.path()[1..].to_string()).collect::<Vec<_>>().join(""), p, s.iter().filter(|s| s.doc == 2).count())
        };
        assert_eq!(run(2, (15, 35), true), ("023".into(), 1, 1));
        assert_eq!(run(2, (15, 35), false), ("03".into(), 1, 1));
        assert_eq!(run(3, (0, 100), false), ("".into(), 0, 0));
        assert_eq!(run(0, (100, 200), true), ("0123".into(), 0, 4));
    }
}
