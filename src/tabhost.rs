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
use std::sync::Arc;
use std::time::Duration;
use url::Url;

pub enum Cmd {
    /// Go to an address. `id` and `push` are handed back with `Note::Loaded`. A `live` page
    /// keeps its scripts running; otherwise they run until they have nothing more to do.
    Load { id: u64, url: Url, push: bool, start_page: Option<&'static str>, live: bool },
    /// Where the window is looking: scroll offset and viewport size.
    /// All in CSS pixels, of which `scale` says how many of the window's one covers.
    View { scroll: f32, vw: f32, vh: f32, scale: f32 },
    /// The load that follows is to ask servers afresh.
    Again,
    /// What was under way has been stopped (see `Remote::stop`): the page is to hear of it.
    Stop,
    /// Whether the tab is the one on show. A hidden tab paints nothing and checks its timers rarely.
    Visible(bool),
    /// The main button went down or up at a point of the document.
    Press { x: f32, y: f32, clicks: u32 },
    Release { x: f32, y: f32, clicks: u32 },
    /// `text` is what the key types; `mods` says which of Shift, Ctrl and Alt are held (see `interact`).
    Key { name: String, text: String, mods: u32, down: bool },
    /// What an input method has for whatever has the focus.
    Compose(crate::ime::Step),
    /// The pointer is at a point of the document: what is there?
    Hover(f32, f32),
    /// The pointer left the page.
    Leave,
    /// The wheel turned over this place, by so much.
    Wheel(f32, f32, f32),
    /// The same, sideways.
    WheelAcross(f32, f32, f32),
    /// Open the link at a point of the document in a new tab.
    OpenAside(f32, f32),
    /// Look for text in the page; with a step, go on to the next place it shows or back to the last.
    Find { ask: crate::find::Ask, step: i32 },
    /// The bar for finding text was closed.
    FindDone,
    /// What is selected, for the bar that looks for it?
    Picked,
    /// Copy the picture at the place a menu was last opened at.
    CopyPicture,
    /// The user was asked whether a page of this origin may read the clipboard, and said yes or no.
    MayRead { from: String, yes: bool },
    /// Show only the article of the page, set to be read. `id` is handed back with `Note::Loaded`.
    Reader { id: u64 },
    /// Cut, copy, paste or select all, in whatever of the page has the focus: an entry of the Edit menu.
    Edit(crate::interact::Edit),
    /// The other button went down or up. What is there is told with `Note::Spot`, if the menu is to open.
    Other(crate::interact::aside::Turn),
    /// So did the key for that menu, whichever of the two asks for it: the same of the place in hand.
    MenuKey { name: String, mods: u32, down: bool, id: u64 },
    /// Load the frame that the menu was last opened in afresh.
    ReloadFrame,
    /// Have a word in place of the wrong one that the menu was last opened at; with none, only look at the spelling again.
    Respell(String),
    /// Get something to be kept in a file.
    Save(crate::interact::aside::Want, crate::interact::aside::Tell),
    /// Run a bookmark that is a script in the page, if it is still the one that was on show when
    /// the user chose it (see `Page::run_mark`).
    Mark { code: String, page: Url },
    /// Something the developer tools ask about the page.
    Dev(crate::devtools::Ask),
    /// From the page around this one, which is in a frame of it (see `apart`).
    Far(crate::apart::Down),
    /// The files the user chose where the page asked for some, and where in a chosen folder each is; none for none.
    Chosen(Vec<(std::path::PathBuf, String)>),
    /// Files are held over a point of the document, or no longer over the page.
    Drag(Option<(f32, f32)>),
    /// They were let go there, folders among them, and the user agreed to that.
    DropFolders((f32, f32), Vec<std::path::PathBuf>),
    /// They were let go there.
    Drop((f32, f32), Vec<std::path::PathBuf>),
    /// The user would have pages in other colours than before.
    Relight,
    /// Nothing to do but look around: a frame of the page has something to tell.
    Wake,
    /// The load that follows is of a page that is come back to: how it was left.
    Resume(Box<crate::trail::Resume>),
    /// Go so many places back or on among those of the page's own document.
    Hop(i32),
    /// The user was asked whether the page is to be kept as an app, and said yes or no.
    Kept(bool),
    /// The user was asked whether the page may use the microphone.
    /// (For a page at this address: another may have come in the meantime.)
    Microphone(Url, bool),
    /// The window is done with the page: its thread ends.
    Quit,
}

pub enum Note {
    /// What the load in progress is doing, for the status line.
    Stage(&'static str),
    /// The page is built. Its first frame follows.
    Loaded { id: u64, url: Url, push: bool },
    /// The load about to be told of came to nothing: there was no such page, or no way to it.
    Failed { id: u64 },
    Frame(Frame),
    Link(Option<Url>, crate::css::Cursor),
    /// Open this in a new tab.
    OpenTab(Url),
    /// The wheel turned and the page had no use for it.
    WheelUnhandled(f32),
    /// The page wants to go somewhere: a link was followed, or a script said so.
    Navigate(Url),
    History(i32),
    /// How far down, and how tall the page is by now: its first frame may not have come yet.
    ScrollTo(f32, f32),
    /// history.pushState: the same document under a new address.
    UrlChanged(Url),
    /// A script did something to the list of places.
    Entry(crate::trail::Move),
    /// What is in the forms of the page with this load, as far as it may be kept.
    Typed { id: u64, form: crate::trail::Form },
    /// The page left a key alone; the window may act on it.
    KeyUnhandled(String),
    /// What an input method was putting together is over, but not by its doing: it is to let go of it.
    Composed,
    /// What was looked for shows at so many places, of which this one (from one) is in hand.
    /// The marks are the shares of the page's height at which they are, if those are others than before.
    Found { at: usize, of: usize, marks: Option<Vec<f32>> },
    /// What is selected in the page, asked for with `Cmd::Picked`.
    Picked(String),
    /// A page of this origin would read the clipboard: the user is to be asked.
    AskClip(String),
    /// The page now shows only its article; or, with false, it has none to show.
    Reader(bool),
    /// The menu for a place on the page is to open: what is there.
    Spot(crate::interact::Spot),
    /// Something for the developer tools.
    Dev(crate::devtools::Tell),
    /// Something to tell the user for a moment: a file was kept, or could not be.
    Notice(String),
    /// The address asked for held a file to keep: the page on show stays.
    Stayed { id: u64 },
    /// A bookmark's script wrote another page in place of the one on show, at the same address.
    Rewritten,
    /// The load was stopped before there was an answer: the page on show stays.
    Stopped { id: u64 },
    /// The page on show still waits for something that belongs to it, or no longer does.
    Filling(bool),
    /// The page can be kept as an app.
    App(Box<crate::apps::Offer>),
    /// The page would have the user asked whether to keep it.
    AskApp,
    /// The page would like to use the microphone: the user is to be asked.
    AskMicrophone(Url),
    /// The page listens to the microphone, or no longer does.
    Microphone(bool),
    /// Have the user asked for files. The answer goes to the page as `Cmd::Chosen`.
    Choose(crate::files::Ask, Sender<Cmd>),
    /// Folders were dropped, with files or without, on a page at this address that would take them: may it?
    /// Where, which, and who is to hear of it, with `Cmd::DropFolders` or `Cmd::Drag(None)`.
    Folders(Url, (f32, f32), Vec<std::path::PathBuf>, Sender<Cmd>),
    /// Lists and the like of a page in a frame, which reach out of that (see `floats`).
    Floats(Vec<crate::floats::Float>),
    /// Files were dropped on the page, which has no use for them.
    Dropped(Vec<std::path::PathBuf>),
    /// For the page around this one, which is in a frame of it (see `apart`).
    Up(crate::apart::Up),
    /// A script of the page waits for what the user says to this.
    Dialog(Box<crate::dialogs::Ask>),
}

/// The page as painted for one view of it.
pub struct Frame {
    pub px: Vec<u32>,
    pub w: usize,
    pub h: usize,
    /// The scale and the scroll offset (in CSS pixels) the frame was painted at.
    pub scale: f32,
    pub scroll: f32,
    /// The height of the whole document.
    pub height: f32,
    pub title: String,
    pub url: Url,
    /// The colour the page asks for around it, in the window of an app.
    pub theme: Option<crate::css::Color>,
    /// What the page has for the Edit menu to act on.
    pub editable: crate::interact::Editable,
    /// The page has something of its own to do for Ctrl+P.
    pub prints: bool,
    /// Where the caret is, for whoever shows this to have it blink.
    pub caret: Option<crate::caret::Caret>,
    /// What has the focus takes text from an input method, and where.
    pub place: Option<crate::ime::Place>,
    /// The page may be seen through, as its background lets through what is behind it; and it is a dark one, or not.
    pub clear: Option<bool>,
}

/// The window's end of a tab's page thread. Dropping it ends the thread.
pub struct Remote {
    tx: Sender<Cmd>,
    pub rx: Receiver<Note>,
    line: Arc<crate::halt::Line>,
}

impl Remote {
    /// Of a tab that has no page yet: nobody hears what is sent.
    pub fn none() -> Remote {
        Remote { tx: std::sync::mpsc::channel().0, rx: std::sync::mpsc::channel().1, line: Default::default() }
    }

    pub fn send(&self, cmd: Cmd) {
        if let Cmd::Load { id, .. } = &cmd {
            self.line.load(*id);
        }
        let _ = self.tx.send(cmd);
    }

    /// Stop the load that is under way, or whatever the page on show still waits for. Does not wait
    /// for the thread: what that waits for comes to an end by itself.
    pub fn stop(&self) {
        self.line.stop();
        let _ = self.tx.send(Cmd::Stop);
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        // The thread can wake itself, so it does not see by the line going dead that nobody is left.
        let _ = self.tx.send(Cmd::Quit);
        self.line.end();
    }
}

/// Start a page thread. `wake` is called whenever there are notes to read.
pub fn spawn(wake: impl Fn() + Send + 'static) -> Remote {
    let (tx, cmds) = std::sync::mpsc::channel();
    let (notes, rx) = std::sync::mpsc::channel();
    let own = tx.clone();
    let line: Arc<crate::halt::Line> = Default::default();
    let theirs = line.clone();
    #[cfg(test)]
    let book = crate::downloads::book();
    let spawned = std::thread::Builder::new().name("page".into()).stack_size(64 << 20).spawn(move || {
        crate::halt::attend(theirs);
        #[cfg(test)]
        crate::downloads::share(book);
        run(cmds, notes, wake, own);
    });
    if let Err(e) = spawned {
        eprintln!("error: could not start a page thread: {e}");
    }
    Remote { tx, rx, line }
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
    /// What to send with the next request for this address.
    post: Option<(Url, (String, Vec<u8>))>,
    /// Addresses that the window is about to ask for, and the pages whose doing that is.
    senders: Vec<(Url, Url)>,
    /// Pages come to from other sites, and which: who goes back to one or reloads it still comes from there.
    led: Vec<(Url, Url)>,
    /// Whether the page can be kept as an app is being found out.
    offer: Option<Receiver<crate::apps::Offer>>,
    /// To wake this thread with.
    own: Sender<Cmd>,
    /// Coming back to pages as they were left.
    trail: crate::trail::Keeper,
    /// The window was told that the page still waits for something.
    filling: bool,
}

impl<W: Fn()> Host<W> {
    fn tell(&self, note: Note) {
        let _ = self.notes.send(note);
        (self.wake)();
    }

    /// Pass on what a page in a frame has for the page around it.
    fn ups(&self) {
        if let Some(page) = self.page.as_ref().filter(|_| crate::apart::framed()) {
            crate::apart::tell_ways(&page.dom);
        }
        for up in crate::apart::take_ups() {
            self.tell(Note::Up(up));
        }
    }

    /// Pass on what the page's scripts asked of the window.
    fn requests(&mut self) {
        self.ups();
        if crate::apps::wanted() {
            self.tell(Note::AskApp);
        }
        if let Some(on) = crate::audio::mic::turned() {
            self.tell(Note::Microphone(on));
        }
        for m in crate::trail::moves() {
            self.tell(Note::Entry(m));
        }
        for url in crate::places::pages::opened() {
            if let Some(p) = &self.page {
                crate::apart::opens(&url, crate::apart::asker(&p.url));
            }
            self.tell(Note::OpenTab(url));
        }
        if crate::clip::wanted() {
            if let Some(p) = &self.page {
                self.tell(Note::AskClip(crate::js::origin_text(&p.url)));
            }
        }
        let Some(page) = &mut self.page else { return };
        if crate::audio::mic::wanted() {
            let url = page.url.clone();
            return self.tell(Note::AskMicrophone(url));
        }
        let mut out = Vec::new();
        if let Some(y) = page.pending_scroll.take() {
            let (_, vw, vh) = self.view;
            page.layout(&mut self.net, &mut self.fonts, vw, vh);
            // The next frame is of that place already.
            self.view.0 = y.clamp(0.0, (page.height - vh).max(0.0));
            self.stale = true;
            out.push(Note::ScrollTo(y, page.height));
        }
        for (url, name) in std::mem::take(&mut page.pending_keep) {
            crate::halt::under(None, || crate::downloads::linked(&mut self.net, &url, &name));
        }
        if let Some(ask) = page.pending_ask.take() {
            out.push(Note::Choose(ask, self.own.clone()));
        }
        if let Some((at, paths)) = page.pending_folders.take() {
            out.push(Note::Folders(page.url.clone(), at, paths, self.own.clone()));
        }
        if page.url_changed {
            page.url_changed = false;
            out.push(Note::UrlChanged(page.url.clone()));
        }
        if let Some(d) = page.pending_history.take() {
            out.push(Note::History(d));
        } else if let Some((u, body)) = page.pending_nav.take() {
            crate::downloads::sent(&u);
            // The window will ask for this address in a moment: keep what a form sends with it.
            self.post = body.map(|b| (u.clone(), b));
            let from = crate::apart::blame(&u).unwrap_or_else(|| crate::apart::asker(&page.url));
            crate::apart::led(&mut self.senders, &u, from.clone());
            // The page around this one may find that it is for it to do.
            if crate::apart::framed() {
                out.push(Note::Up(crate::apart::Up::Sends(u.clone(), (self.post.as_ref().map(|p| p.1.clone()), from))));
            }
            if crate::apart::ways::taken_replaces() && crate::apart::framed() {
                out.push(Note::Up(crate::apart::Up::Replaces));
            }
            out.push(Note::Navigate(u));
        }
        for n in out {
            self.tell(n);
        }
    }

    /// Let the page act on something the user did, then see to what came of it.
    fn act<R>(&mut self, f: impl FnOnce(&mut Page, &mut Net, &mut Fonts) -> R) -> Option<R> {
        let page = self.page.as_mut()?;
        page.view = self.view;
        let out = f(page, &mut self.net, &mut self.fonts);
        self.stale |= std::mem::take(&mut page.repaint);
        self.requests();
        Some(out)
    }

    /// See, aside from everything else, whether the page can be kept as an app: only where there
    /// is a window to ask the user in, and for a page that is not in a frame.
    fn look(&mut self) {
        self.offer = None;
        if !crate::apps::WINDOW.load(std::sync::atomic::Ordering::Relaxed) || self.net.top.is_some() || crate::apps::open().is_some() {
            return;
        }
        let Some(page) = self.page.as_ref().filter(|p| p.is_live() && crate::service::secure(&p.url)) else { return };
        let Some(home) = crate::apps::home() else { return };
        let Some((at, known)) = crate::apps::named(&page.dom, &page.base).filter(|n| crate::csp::manifest(&n.0)) else { return };
        let (tx, rx) = std::sync::mpsc::channel();
        let (url, own, client) = (page.url.clone(), self.own.clone(), crate::service::of_doc(0));
        // An icon may be a drawing with a great deal in it.
        let spawned = std::thread::Builder::new().name("manifest".into()).stack_size(16 << 20).spawn(move || {
            let mut net = Net { client, ..Net::default() };
            if let Some(offer) = crate::apps::look(&mut net, &url, &at, known, &home) {
                let _ = tx.send(offer);
                let _ = own.send(Cmd::Wake);
            }
        });
        self.offer = spawned.is_ok().then_some(rx);
    }

    /// Something for the page's scripts to hear of its being kept as an app.
    fn say(&mut self, what: serde_json::Value) {
        if self.page.as_ref().is_some_and(|p| p.is_live()) {
            let _ = crate::loads::sender().send(crate::loads::Sent::Service((what.to_string(), Vec::new())));
        }
    }

    /// The page whose doing it is that an address is asked for. None if it is the user who goes there, by more
    /// than going back to it or reloading it (then it is not `push`).
    fn led_by(&mut self, url: &Url, push: bool) -> Option<Url> {
        let sent = crate::apart::leader(&mut self.senders, url);
        let sent = sent.or_else(|| crate::apart::opener(url).filter(|_| self.page.is_none() && !crate::apart::framed()));
        let was = self.led.iter().position(|l| l.0 == *url).map(|i| self.led.remove(i).1).filter(|_| !push);
        let from = sent.or(was);
        if let Some(f) = from.as_ref().filter(|f| !crate::cookies::same_site(f, url)) {
            if self.led.len() >= 256 {
                self.led.remove(0);
            }
            self.led.push((url.clone(), f.clone()));
        }
        from
    }

    fn load(&mut self, id: u64, url: Url, push: bool, start_page: Option<&'static str>, live: bool) {
        let (_, vw, vh) = self.view;
        // Another address has been asked for since: this one is for nobody.
        let Some(halt) = crate::halt::begin(id) else { return };
        self.typed(true);
        crate::dialogs::load(id);
        crate::dialogs::new_page(live);
        let resume = self.trail.take(id);
        crate::trail::arriving(resume.as_ref());
        crate::devtools::new_page(&url);
        crate::clip::new_page();
        if self.page.is_none() && !crate::apart::framed() {
            crate::sandbox::first(&url);
        }
        let posted = self.post.as_ref().is_some_and(|(u, _)| *u == url);
        let from = self.led_by(&url, push);
        let mut page = match start_page {
            Some(html) => Page::from_html(&url, html, &mut self.net, &mut self.fonts, vw, vh),
            None => {
                self.net.sender = from;
                self.net.post = self.post.take().filter(|(u, _)| *u == url).map(|p| p.1);
                if matches!(url.scheme(), "http" | "https") {
                    self.tell(Note::Stage("Fetching"));
                    // What is fetched ahead is fetched as for a page of its own, which one in a frame is not.
                    if self.net.post.is_none() && self.net.top.is_none() {
                        self.net.warm = crate::net::prefetch(&url, self.net.again, self.net.sender.clone(), crate::downloads::instead(&url, &self.net, self.page.as_ref().map(|p| &p.url)));
                        if halt.over() && !self.net.warm.contains_key(url.as_str()) && self.page.is_some() {
                            return self.unanswered(id, &halt);
                        }
                    }
                }
                self.tell(Note::Stage("Building"));
                let got = match (&self.page, live) {
                    (Some(_), _) => Page::follow(&url, &mut self.net, &mut self.fonts, vw, vh, live),
                    (None, true) => Ok(Page::load_live(&url, &mut self.net, &mut self.fonts, vw, vh)),
                    (None, false) => Ok(Page::load(&url, &mut self.net, &mut self.fonts, vw, vh)),
                };
                self.net.warm.clear();
                self.net.again = false;
                match got {
                    Ok(page) => page,
                    Err(None) => return self.unanswered(id, &halt),
                    Err(Some(kept)) => {
                        crate::halt::done(&halt);
                        // What becomes of one on its way is told by others, and of one that was not let nothing.
                        if !kept.coming && !kept.name.is_empty() {
                            self.tell(Note::Notice(format!("{} is kept in Downloads (Ctrl+J)", kept.name)));
                        }
                        self.tell(Note::Stayed { id });
                        return;
                    }
                }
            }
        };
        page.posted = posted;
        self.view.0 = 0.0;
        self.trail.built(id, &mut page, resume);
        crate::halt::done(&halt);
        if crate::halt::why() == Some(crate::halt::Why::Stop) {
            page.stop(&mut self.net, &mut self.fonts);
            crate::loads::afresh();
        }
        // What its scripts said to the page around it while it loaded comes before the news that it is there.
        self.ups();
        if live && !halt.over() {
            crate::favicon::wanted(&page);
        }
        if page.failed.is_some() || page.status >= 400 {
            self.tell(Note::Failed { id });
        }
        // Places its scripts have made already are told of after the one it was loaded at.
        let at = crate::trail::loaded_at().unwrap_or_else(|| page.url.clone());
        self.tell(Note::Loaded { id, url: at, push });
        self.page = Some(page);
        self.stale = true;
        self.filling = false;
        self.look();
    }

    /// What a bookmark's script came to is shown in place of the page it ran in.
    fn rewrite(&mut self, html: &str) {
        self.typed(true);
        let Some(mut old) = self.page.take() else { return };
        old.view = (0.0, self.view.1, self.view.2);
        crate::dialogs::new_page(old.is_live());
        crate::trail::arriving(None);
        crate::devtools::new_page(&old.url);
        crate::clip::new_page();
        let mut page = old.written(html, &mut self.net, &mut self.fonts);
        self.view.0 = 0.0;
        // What is typed here is no part of the page that its address leads to.
        self.trail.built(0, &mut page, None);
        self.ups();
        self.tell(Note::Rewritten);
        self.page = Some(page);
        self.stale = true;
        self.filling = false;
        self.look();
        self.requests();
    }

    /// A load ended before there was an answer: the page that was there stays.
    fn unanswered(&mut self, id: u64, halt: &crate::halt::Halt) {
        self.net.warm.clear();
        (self.net.again, self.net.post, self.net.sender) = (false, None, None);
        crate::halt::done(halt);
        crate::trail::arriving(None);
        if let Some(p) = &self.page {
            crate::devtools::stay(&p.url);
        }
        self.stop();
        // (If it was given up for another load, that is what comes next.)
        if halt.why() == Some(crate::halt::Why::Stop) {
            self.tell(Note::Stopped { id });
        }
    }

    /// See to what the page on show was still waiting for, if that has been stopped.
    fn stop(&mut self) {
        if !crate::halt::over() {
            return;
        }
        if let Some(page) = &mut self.page {
            page.view = self.view;
            page.stop(&mut self.net, &mut self.fonts);
            self.stale = true;
        }
        crate::loads::afresh();
        self.requests();
    }

    /// Tell the window whether the page still waits for something that belongs to it.
    fn fills(&mut self) {
        let fills = self.page.as_ref().is_some_and(|p| p.is_live() && !crate::halt::there()) || !self.fonts.coming.out.is_empty();
        if fills != self.filling {
            self.filling = fills;
            self.tell(Note::Filling(fills));
        }
    }

    /// Tell the window what was typed into the page, if it is time to.
    fn typed(&mut self, leaving: bool) {
        if let Some(p) = self.page.as_mut().filter(|_| leaving) {
            p.drop_composing();
        }
        if let Some((id, form)) = self.trail.look(self.page.as_ref(), leaving) {
            self.tell(Note::Typed { id, form });
        }
    }

    /// Take in what the pages in the frames of this one have sent, and hand on what is for the window.
    fn frames(&mut self) {
        let Some(page) = &mut self.page else { return };
        page.far_news();
        self.stale |= std::mem::take(&mut page.repaint);
        for pass in crate::apart::passed() {
            use crate::apart::Pass;
            self.tell(match pass {
                Pass::Wheel(dy) => Note::WheelUnhandled(dy),
                Pass::Key(name) => Note::KeyUnhandled(name),
                Pass::Composed => Note::Composed,
                Pass::Link(link, cursor) => Note::Link(link, cursor),
                Pass::Open(url) => Note::OpenTab(url),
                Pass::Notice(text) => Note::Notice(text),
                Pass::Choose(ask, to) => Note::Choose(ask, to),
                Pass::Folders(from, at, paths, to) => Note::Folders(from, at, paths, to),
                Pass::Dropped(files) => Note::Dropped(files),
                Pass::Microphone(url) => Note::AskMicrophone(url),
                Pass::Clip(from) => Note::AskClip(from),
                Pass::Spot(el, spot) => match self.page.as_ref().and_then(|p| p.far_spot(el, spot)) {
                    Some(spot) => Note::Spot(spot),
                    None => continue,
                },
                Pass::Tab(el, back) => {
                    // Unless the focus has gone somewhere else since.
                    self.act(|p, net, fonts| if p.dom.ui.focus == Some(el) { p.tab(net, fonts, back) });
                    continue;
                }
            });
        }
        // The frames looked through themselves for what the page is looked through for.
        let told = crate::apart::found();
        if !told.is_empty() {
            let to = self.act(|p, net, fonts| p.far_found(net, fonts, told)).flatten();
            self.found(to);
        }
        self.requests();
    }

    /// Tell which place of what is looked for is in hand, and have the page moved to it.
    fn found(&mut self, to: Option<f32>) {
        let Some(page) = &mut self.page else { return };
        let (at, of) = page.found();
        let marks = page.new_marks(&mut self.fonts);
        let height = page.height;
        if self.net.top.is_some() {
            self.tell(Note::Up(crate::apart::Up::Found { at, of }));
        } else {
            self.tell(Note::Found { at: at.map_or(0, |a| a + 1), of, marks });
        }
        if let Some(y) = to {
            self.tell(Note::ScrollTo(y, height));
        }
    }

    /// Have the input method let go, if what it was putting together was ended by something else.
    fn composed(&mut self) {
        if self.page.as_mut().is_some_and(|p| std::mem::take(&mut p.input.composed)) {
            self.tell(Note::Composed);
        }
    }

    fn paint(&mut self) {
        let (scroll, vw, vh) = self.view;
        let Some(page) = &mut self.page else { return };
        page.check_composing();
        page.layout(&mut self.net, &mut self.fonts, vw, vh);
        let scroll = scroll.clamp(0.0, (page.height - vh).max(0.0));
        let mut canvas = {
            let s = crate::css::device_scale();
            let size = ((vw * s).round().max(1.0) as usize, (vh * s).round().max(1.0) as usize);
            // What is behind a frame is seen through the page in it, where that has no background.
            let clear = crate::apart::framed() && page.own_bg.0.a < 255;
            let mut c = if clear { Canvas::transparent(size.0, size.1) } else { Canvas::new(size.0, size.1) };
            (c.scale, c.clear) = (s, clear);
            c
        };
        crate::caret::forget();
        crate::ime::take();
        page.paint(&mut canvas, &mut self.fonts, 0.0, scroll);
        crate::devtools::overlay(&mut canvas, &mut self.fonts, page, scroll);
        let caret = crate::caret::take(&canvas);
        let spot = crate::ime::take();
        let place = crate::apart::takes_text().unwrap_or_else(|| page.takes_text()).then_some(crate::ime::Place(spot));
        self.stale = false;
        let theme = crate::apps::open().and_then(|_| crate::manifest::theme(&page.dom));
        let editable = crate::apart::editable().unwrap_or_else(|| page.editable());
        let frame = Frame { w: canvas.w, h: canvas.h, px: canvas.px, scale: canvas.scale, scroll, height: page.height, title: page.title.clone(), url: page.url.clone(), theme, editable, prints: crate::pdf::view::prints(), caret, place, clear: canvas.clear.then_some(page.own_bg.1) };
        self.tell(Note::Frame(frame));
        if let Some(all) = crate::floats::news() {
            self.tell(Note::Floats(all));
        }
        self.composed();
    }
}

fn run(cmds: Receiver<Cmd>, notes: Sender<Note>, wake: impl Fn() + 'static, own: Sender<Cmd>) {
    let waker = own.clone();
    crate::apart::set_waker(move || drop(waker.send(Cmd::Wake)));
    let wake = std::rc::Rc::new(wake);
    let (to, ring) = (notes.clone(), wake.clone());
    crate::dialogs::reach(move |ask| {
        let _ = to.send(Note::Dialog(Box::new(ask)));
        ring();
    });
    let mut host = Host { notes, wake: move || wake(), net: Net::default(), fonts: Fonts::new(), page: None, view: (0.0, 1024.0, 768.0), visible: true, stale: false, post: None, senders: Vec::new(), led: Vec::new(), offer: None, own, trail: Default::default(), filling: false };
    // In a window text shows before its fonts have come.
    host.fonts.patient = false;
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
        if batch.iter().any(|c| matches!(c, Cmd::Quit)) {
            return;
        }
        // Of several addresses asked for while the thread was busy, only the last matters, and
        // what came before it was meant for a page that is going away.
        if let Some(i) = batch.iter().rposition(|c| matches!(c, Cmd::Load { .. })) {
            // Whoever sent a message to the page that is going away is told that it has been seen to.
            for _ in batch[..i].iter().filter(|c| matches!(c, Cmd::Far(crate::apart::Down::Post { .. }))) {
                host.tell(Note::Up(crate::apart::Up::Heard));
            }
            let keep: Vec<Cmd> = batch.drain(..i).filter(|c| matches!(c, Cmd::View { .. } | Cmd::Visible(_) | Cmd::Again | Cmd::Resume(_) | Cmd::Dev(_) | Cmd::Far(crate::apart::Down::Framed(..) | crate::apart::Down::Holds(..) | crate::apart::Down::Sends(..) | crate::apart::Down::Acted | crate::apart::Down::Around(..) | crate::apart::Down::Window(..)))).collect();
            batch.splice(0..0, keep);
        }
        let mut hover = None;
        for cmd in batch {
            if matches!(cmd, Cmd::Press { .. } | Cmd::Release { .. } | Cmd::Key { .. } | Cmd::Compose(_) | Cmd::Edit(_) | Cmd::Other(_)) {
                host.trail.touched();
            }
            match cmd {
                Cmd::Resume(r) => host.trail.next = Some(*r),
                Cmd::Hop(by) => {
                    host.act(|p, net, fonts| p.hop(net, fonts, by));
                }
                Cmd::Again => host.net.again = true,
                Cmd::Stop => host.stop(),
                Cmd::Load { id, url, push, start_page, live } => host.load(id, url, push, start_page, live),
                Cmd::View { scroll, vw, vh, scale } => {
                    if crate::css::device_scale() != scale {
                        crate::css::set_device_scale(scale);
                        host.stale = true;
                    }
                    if scroll != host.view.0 {
                        host.trail.let_go();
                    }
                    if host.view != (scroll, vw, vh) {
                        host.view = (scroll, vw, vh);
                        host.stale = true;
                    }
                }
                Cmd::Visible(v) => {
                    host.visible = v;
                    if !v {
                        // What was being put together stays as it is.
                        host.act(|p, net, fonts| p.compose(net, fonts, crate::ime::Step::End));
                        host.composed();
                    }
                    crate::apart::visible(v);
                }
                Cmd::Wake | Cmd::Quit => {}
                Cmd::Relight => {
                    crate::apart::answer(|| Cmd::Relight);
                    if let Some(page) = &mut host.page {
                        page.relight(&mut host.net);
                    }
                    host.stale = true;
                }
                Cmd::Microphone(url, yes) => {
                    crate::apart::answer(|| Cmd::Microphone(url.clone(), yes));
                    if host.page.as_ref().is_some_and(|p| p.url == url || p.url.origin() == url.origin()) {
                        crate::js::audiopage::answered(yes);
                    }
                }
                Cmd::Kept(yes) => host.say(serde_json::json!({ "k": "app-answer", "yes": yes })),
                Cmd::Far(crate::apart::Down::Framed(f)) => {
                    // What it asks for is asked for in a page of the outermost one's site.
                    host.net.top = crate::sandbox::outermost(&f.above);
                    crate::apart::place(*f);
                }
                Cmd::Far(crate::apart::Down::Sends(url, (what, from))) => {
                    crate::apart::led(&mut host.senders, &url, from);
                    host.post = what.map(|w| (url, w));
                }
                Cmd::Far(crate::apart::Down::Window(r)) => crate::floats::set_around(r),
                Cmd::Far(crate::apart::Down::Acted) => crate::apart::tell_acted(),
                Cmd::Far(crate::apart::Down::Part(url)) => drop(host.act(|p, net, fonts| p.to_part(net, fonts, &url))),
                Cmd::Far(crate::apart::Down::Place(by, url, state)) => drop(host.act(|p, net, fonts| p.to_place(net, fonts, by, &url, &state))),
                Cmd::Far(crate::apart::Down::Holds(url, r)) => drop(host.net.warm.insert(url.to_string(), *r)),
                Cmd::Far(crate::apart::Down::Around(trees, places)) => crate::apart::ways::set_around(trees, places),
                Cmd::Far(crate::apart::Down::Go(url, to, body)) => {
                    host.act(|p, _, _| crate::apart::ways::pass_down(&p.dom, &crate::sandbox::origin(&p.url), &to, Err((url, body))));
                }
                Cmd::Far(crate::apart::Down::Post { data, origin, target, to, from }) => {
                    // Only the origin it was meant for gets to see it.
                    host.act(|p, net, fonts| {
                        let mine = crate::sandbox::origin(&p.url);
                        if !to.is_empty() {
                            crate::apart::ways::pass_down(&p.dom, &mine, &to, Ok((data, origin, target, from)));
                        } else if crate::apart::ways::meant(&target, &mine) {
                            p.hear(net, fonts, &data, &origin, &from);
                        }
                    });
                    host.tell(Note::Up(crate::apart::Up::Heard));
                }
                Cmd::Far(crate::apart::Down::Blur) => {
                    host.act(|p, net, fonts| p.focus(net, fonts, None, false));
                    crate::apart::focus_on(None);
                    if crate::apart::set_focused(false) {
                        host.act(|p, net, fonts| p.send(net, fonts, "window", None, (0.0, 0.0), "blur"));
                    }
                }
                Cmd::Far(crate::apart::Down::Focus) => {
                    if crate::apart::set_focused(true) {
                        host.act(|p, net, fonts| p.send(net, fonts, "window", None, (0.0, 0.0), "focus"));
                    }
                }
                Cmd::Far(crate::apart::Down::Tab(back)) => drop(host.act(|p, net, fonts| p.tab_from_above(net, fonts, back))),
                Cmd::Press { x, y, clicks } => {
                    crate::apps::acted();
                    host.act(|p, net, fonts| p.pointer_down(net, fonts, x, y, clicks));
                }
                Cmd::Release { x, y, clicks } => {
                    crate::apps::acted();
                    host.act(|p, net, fonts| p.pointer_up(net, fonts, x, y, clicks));
                }
                Cmd::Key { name, text, mods, down } => {
                    crate::apps::acted();
                    let used = host.act(|p, net, fonts| p.key(net, fonts, &name, &text, mods, down));
                    if down && used == Some(false) {
                        // The window has a use for this one, too.
                        let save = mods == crate::interact::CTRL && name.eq_ignore_ascii_case("s");
                        host.tell(Note::KeyUnhandled(if save { "Ctrl+s".into() } else { name }));
                    }
                }
                Cmd::Compose(step) => {
                    crate::apps::acted();
                    host.act(|p, net, fonts| p.compose(net, fonts, step));
                }
                Cmd::Leave => {
                    hover = None;
                    crate::apart::left();
                    host.act(|p, _, _| p.pointer_left());
                }
                Cmd::Wheel(x, y, dy) => {
                    if host.act(|p, net, fonts| p.wheel(net, fonts, x, y, dy)) != Some(true) {
                        host.tell(Note::WheelUnhandled(dy));
                    }
                }
                Cmd::WheelAcross(x, y, dx) => {
                    host.act(|p, net, fonts| p.wheel_across(net, fonts, x, y, dx));
                }
                Cmd::OpenAside(x, y) => {
                    if let Some((u, from)) = host.page.as_ref().and_then(|p| Some((p.link_at(x, y)?, crate::apart::asker(&p.url)))) {
                        crate::apart::opens(&u, from);
                        host.tell(Note::OpenTab(u));
                    }
                }
                Cmd::Hover(x, y) => hover = Some((x, y)),
                Cmd::Reader { id } => {
                    crate::dialogs::load(id);
                    let made = host.page.as_ref().and_then(|p| crate::reader::page(&p.dom, &p.base, &p.title).map(|html| (html, p.url.clone())));
                    match made {
                        Some((html, url)) => {
                            let (_, vw, vh) = host.view;
                            crate::devtools::new_page(&url);
                            crate::clip::new_page();
                            host.typed(true);
                            let mut page = Page::from_html(&url, &html, &mut host.net, &mut host.fonts, vw, vh);
                            host.trail.built(0, &mut page, None);
                            host.view.0 = 0.0;
                            host.tell(Note::Loaded { id, url, push: false });
                            host.tell(Note::Reader(true));
                            host.page = Some(page);
                            host.stale = true;
                        }
                        None => host.tell(Note::Reader(false)),
                    }
                }
                Cmd::Edit(what) if crate::apart::edit(what) => {}
                Cmd::Edit(what) => {
                    host.act(|p, net, fonts| {
                        p.sync(net, fonts);
                        p.command(net, fonts, what)
                    });
                }
                Cmd::Chosen(files) => {
                    host.act(|p, net, fonts| p.chosen(net, fonts, files));
                }
                Cmd::Drag(at) => {
                    host.act(|p, net, fonts| p.drag_files(net, fonts, at));
                }
                Cmd::Drop(at, paths) => {
                    if host.act(|p, net, fonts| p.drop_files(net, fonts, at, paths.clone())) != Some(true) {
                        host.tell(Note::Dropped(paths));
                    }
                }
                Cmd::DropFolders(at, paths) => {
                    host.act(|p, net, fonts| p.drop_folders(net, fonts, at, paths));
                }
                Cmd::Other(turn) => {
                    crate::apps::acted();
                    let spot = host.act(|p, net, fonts| p.other_button(net, fonts, &turn)).flatten();
                    spot.into_iter().for_each(|s| host.tell(Note::Spot(s)));
                }
                Cmd::MenuKey { name, mods, down, id } => {
                    crate::apps::acted();
                    let spot = host.act(|p, net, fonts| p.menu_key(net, fonts, &name, mods, down, id)).flatten();
                    spot.into_iter().for_each(|s| host.tell(Note::Spot(s)));
                }
                Cmd::ReloadFrame => {
                    if crate::apart::hand_on(Cmd::ReloadFrame).is_some() && host.act(|p, net, fonts| p.reload_frame(net, fonts)) == Some(false) && crate::apart::framed() {
                        // It is this page that is in the frame: the one around it has it loaded.
                        host.net.again = true;
                        if let Some(u) = host.page.as_ref().map(|p| p.url.clone()) {
                            let from = host.led.iter().find(|l| l.0 == u).map_or_else(|| crate::apart::asker(&u), |l| l.1.clone());
                            crate::apart::led(&mut host.senders, &u, from);
                            host.tell(Note::Navigate(u));
                        }
                    }
                }
                Cmd::Save(want, tell) => {
                    let save = Cmd::Save(want, tell);
                    // The page to be kept is the one the tab shows, wherever the menu was opened.
                    let mine = if want == crate::interact::aside::Want::Page { Some(save) } else { crate::apart::hand_on(save) };
                    if let (Some(Cmd::Save(want, tell)), Some(p)) = (mine, &mut host.page) {
                        p.save(&host.net, want, tell);
                    }
                }
                Cmd::Mark { code, page } => {
                    crate::apps::acted();
                    match host.act(|p, net, fonts| p.run_mark(net, fonts, &page, &code)).flatten() {
                        Some(Some(html)) => host.rewrite(&html),
                        Some(None) => {}
                        None => host.tell(Note::Notice(crate::places::NO_PAGE.to_string())),
                    }
                }
                Cmd::Dev(ask) => {
                    let mut told = Vec::new();
                    host.stale |= crate::devtools::answer(ask, host.page.as_mut(), &mut host.net, &mut host.fonts, &mut told);
                    told.into_iter().for_each(|t| host.tell(Note::Dev(t)));
                }
                Cmd::Find { ask, step } => {
                    let to = host.act(|p, net, fonts| p.hunt(net, fonts, ask, step)).flatten();
                    host.found(to);
                }
                Cmd::Far(crate::apart::Down::Find { ask, at }) => {
                    let to = host.act(|p, net, fonts| p.hunt_at(net, fonts, ask, at)).flatten();
                    host.found(to);
                }
                Cmd::FindDone => {
                    host.act(|p, net, fonts| p.found_done(net, fonts));
                }
                Cmd::Picked => {
                    let text = host.act(|p, net, fonts| p.picked_text(net, fonts)).unwrap_or_default();
                    host.tell(Note::Picked(text));
                }
                Cmd::Respell(word) => {
                    if let Some(Cmd::Respell(word)) = crate::apart::hand_on(Cmd::Respell(word)) {
                        host.act(|p, net, fonts| p.respell(net, fonts, &word));
                    }
                }
                Cmd::CopyPicture if crate::apart::hand_on(Cmd::CopyPicture).is_none() => {}
                Cmd::CopyPicture => {
                    host.act(|p, _, _| p.copy_picture());
                }
                Cmd::MayRead { from, yes } => {
                    crate::apart::answer(|| Cmd::MayRead { from: from.clone(), yes });
                    // The page may have gone elsewhere since it asked.
                    if host.page.as_ref().is_some_and(|p| crate::js::origin_text(&p.url) == from) {
                        crate::clip::allow(yes);
                        host.say(serde_json::json!({ "k": "app-clip", "yes": yes }));
                    }
                }
            }
        }
        if let Some(offer) = host.offer.as_ref().and_then(|o| o.try_recv().ok()) {
            host.offer = None;
            host.tell(Note::App(offer.into()));
            host.say(serde_json::json!({ "k": "app-offer" }));
        }
        host.frames();
        // Timers that have come due, and news of scrolling and resizing.
        wait = None;
        let (scroll, vw, vh) = host.view;
        // A page without scripts is waited on as well while fonts of it are on their way.
        let fonts = host.fonts.next_change().is_some();
        if let Some(page) = host.page.as_mut().filter(|p| p.is_live() || fonts) {
            let (dirty, next) = page.pump(&mut host.net, &mut host.fonts, scroll, vw, vh);
            host.stale |= dirty | std::mem::take(&mut page.repaint);
            let floor = Duration::from_millis(if host.visible { 1 } else { 1000 });
            wait = next.map(|d| d.max(floor));
            host.requests();
            host.frames();
        }
        if host.visible {
            let due = host.act(|p, net, fonts| p.animate(net, fonts)).flatten();
            // Text goes on being selected past the edge of the window for as long as the pointer is there.
            let more = host.act(|p, net, fonts| p.pick_scroll(net, fonts)) == Some(true);
            for due in [due, more.then_some(Duration::from_millis(40))] {
                wait = match (wait, due) {
                    (Some(a), Some(b)) => Some(a.min(b)),
                    (a, b) => a.or(b),
                };
            }
        }
        if let Some((x, y)) = hover {
            if let Some((link, cursor)) = host.act(|p, net, fonts| p.pointer_move(net, fonts, x, y)) {
                host.tell(Note::Link(link, cursor));
            }
        }
        if host.trail.busy() {
            // The page is put back as it was left, as far as it is there yet.
            let to = host.page.as_mut().and_then(|p| host.trail.put_back(p, &mut host.net, &mut host.fonts, host.view).map(|y| (y, p.height)));
            if let Some((y, height)) = to {
                host.view.0 = y;
                host.stale = true;
                host.tell(Note::ScrollTo(y, height));
            }
            host.stale |= host.page.as_mut().is_some_and(|p| std::mem::take(&mut p.repaint));
            host.requests();
        }
        host.typed(false);
        wait = wait.into_iter().chain(host.trail.wait()).min();
        let changed = host.stale;
        if host.stale && host.visible {
            host.paint();
        }
        host.fills();
        // The developer tools hear of what is new, if they are showing.
        let mut told = Vec::new();
        crate::devtools::news(host.page.as_mut(), &mut host.net, &mut host.fonts, changed, &mut told);
        told.into_iter().for_each(|t| host.tell(Note::Dev(t)));
    }
}
