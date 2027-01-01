//! Breaking off what is under way.
//!
//! Everything a page asks the network for is asked on behalf of a `Halt`, which the window holds
//! the other end of. When the user has had enough, or goes elsewhere, the connections that wait
//! are closed from outside: whoever reads from one is told at once that there is nothing more.
//! What cannot be broken off (a name being looked up, a connection being made) is left to a
//! thread of its own, which nobody waits for any longer and which ends by itself in a few seconds.

use std::cell::{Cell, RefCell};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Why there is to be no more.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Why {
    /// Somebody asked for the load to stop: what has come is shown.
    Stop,
    /// The page is being left, or its tab was closed.
    Gone,
}

/// How long a script that is running may go on after that.
const GRACE: Duration = Duration::from_secs(1);

type Hook = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct Inner {
    /// 0: nothing has happened; 1: stopped; 2: gone.
    how: AtomicU8,
    hooks: Mutex<Hooks>,
}

#[derive(Default)]
struct Hooks {
    next: u64,
    all: Vec<(u64, Hook)>,
    since: Option<Instant>,
}

/// What a page's requests have in common: they can be broken off together.
#[derive(Clone, Default)]
pub struct Halt(Arc<Inner>);

/// Something to be done when it comes to that, for as long as this is held.
pub struct Held<'a>(&'a Halt, u64);

impl Drop for Held<'_> {
    fn drop(&mut self) {
        self.0 .0.hooks.lock().unwrap().all.retain(|h| h.0 != self.1);
    }
}

impl Halt {
    /// Break off what is under way, and whatever is begun under this from now on.
    pub fn cancel(&self, why: Why) {
        let mut h = self.0.hooks.lock().unwrap();
        let how = if why == Why::Stop { 1 } else { 2 };
        // A page that is gone is not merely stopped.
        if self.0.how.fetch_max(how, Ordering::SeqCst) == 0 {
            h.since = Some(Instant::now());
        }
        // Done with the lock held: a socket is not given up by its reader while it is being closed.
        h.all.drain(..).for_each(|(_, f)| f());
    }

    pub fn why(&self) -> Option<Why> {
        match self.0.how.load(Ordering::SeqCst) {
            0 => None,
            1 => Some(Why::Stop),
            _ => Some(Why::Gone),
        }
    }

    pub fn over(&self) -> bool {
        self.0.how.load(Ordering::SeqCst) != 0
    }

    /// Since when it is over, if it is.
    fn since(&self) -> Option<Instant> {
        if self.over() { self.0.hooks.lock().unwrap().since } else { None }
    }

    /// Have something done when it comes to that; at once if it has.
    pub fn hold(&self, f: impl FnOnce() + Send + 'static) -> Held<'_> {
        let mut h = self.0.hooks.lock().unwrap();
        h.next += 1;
        let n = h.next;
        if self.over() {
            drop(h);
            f();
        } else {
            h.all.push((n, Box::new(f)));
        }
        Held(self, n)
    }

    /// The same, for good.
    pub fn when(&self, f: impl FnOnce() + Send + 'static) {
        std::mem::forget(self.hold(f));
    }

    /// Is this the very same?
    pub fn is(&self, other: &Halt) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

// ───────────────────────────── whose requests these are ─────────────────────────────

thread_local! {
    /// What the requests made on this thread are asked on behalf of. None for those of nobody in
    /// particular, which nobody breaks off.
    static MINE: RefCell<Option<Halt>> = const { RefCell::new(None) };
    /// This thread has better things to do than to wait for a server once it is over.
    static PROMPT: Cell<bool> = const { Cell::new(false) };
    /// The page has all it waited for, or has given up on it.
    static THERE: Cell<bool> = const { Cell::new(true) };
    /// Only the beginning of the page about to be built is there.
    static SHORT: Cell<bool> = const { Cell::new(false) };
    /// The line to the window, on the thread of a page.
    static LINE: RefCell<Option<Arc<Line>>> = const { RefCell::new(None) };
}

pub fn mine() -> Option<Halt> {
    MINE.with(|m| m.borrow().clone())
}

/// Why what this thread does is over, if it is.
pub fn why() -> Option<Why> {
    MINE.with(|m| m.borrow().as_ref().and_then(Halt::why))
}

pub fn over() -> bool {
    MINE.with(|m| m.borrow().as_ref().is_some_and(Halt::over))
}

/// Do something on behalf of somebody, or of nobody.
pub fn under<R>(halt: Option<Halt>, f: impl FnOnce() -> R) -> R {
    struct Back(Option<Halt>);
    impl Drop for Back {
        fn drop(&mut self) {
            MINE.with(|m| *m.borrow_mut() = self.0.take());
        }
    }
    let _back = Back(MINE.with(|m| m.replace(halt)));
    f()
}

/// The same on another thread, as this one would do it. `waited` says that this one waits for it.
pub fn carried<R>(waited: bool, f: impl FnOnce() -> R) -> impl FnOnce() -> R {
    let (halt, prompt) = (mine(), PROMPT.get());
    move || {
        PROMPT.set(waited && prompt);
        under(halt, f)
    }
}

// ───────────────────────────── between a window and a page's thread ─────────────────────────────

/// What a window and the thread of a tab's page both know of the loads under way.
#[derive(Default)]
pub struct Line {
    at: Mutex<Under>,
    /// Somebody waits for the thread to do something other than run scripts.
    waited: AtomicBool,
}

#[derive(Default)]
struct Under {
    /// The load asked for last, by its number, until its page is there.
    load: Option<(u64, Halt)>,
    /// What the page on show asks for, and the page being built once that has begun.
    page: Halt,
    /// The tab is closed.
    ended: bool,
    /// Since when the thread is waited for.
    since: Option<Instant>,
}

impl Line {
    /// A load is being asked for: one that is under way is for nothing.
    pub fn load(&self, id: u64) {
        let mut at = self.at.lock().unwrap();
        if let Some((_, h)) = at.load.replace((id, Halt::default())) {
            h.cancel(Why::Gone);
        }
        at.since = Some(Instant::now());
        self.waited.store(true, Ordering::SeqCst);
    }

    /// Stop whatever is under way.
    pub fn stop(&self) {
        let at = self.at.lock().unwrap();
        if let Some((_, h)) = &at.load {
            h.cancel(Why::Stop);
        }
        at.page.cancel(Why::Stop);
    }

    /// The tab is closed.
    pub fn end(&self) {
        let mut at = self.at.lock().unwrap();
        if let Some((_, h)) = &at.load {
            h.cancel(Why::Gone);
        }
        at.page.cancel(Why::Gone);
        at.ended = true;
    }
}

/// This thread is a page's, and the window has the other end of this.
pub fn attend(line: Arc<Line>) {
    let at = line.at.lock().unwrap();
    MINE.with(|m| *m.borrow_mut() = Some(at.page.clone()));
    drop(at);
    PROMPT.set(true);
    LINE.with(|l| *l.borrow_mut() = Some(line));
}

fn line() -> Option<Arc<Line>> {
    LINE.with(|l| l.borrow().clone())
}

/// The thread has come to this load. Answers what it is to be done under, or nothing if another
/// has been asked for since.
pub fn begin(id: u64) -> Option<Halt> {
    let Some(line) = line() else { return Some(Halt::default()) };
    let mut at = line.at.lock().unwrap();
    let halt = match &at.load {
        Some((n, h)) if *n == id => h.clone(),
        Some(_) => return None,
        // Two were asked for under one number, and the other is done with.
        None => at.load.insert((id, Halt::default())).1.clone(),
    };
    line.waited.store(false, Ordering::SeqCst);
    MINE.with(|m| *m.borrow_mut() = Some(halt.clone()));
    Some(halt)
}

pub fn set_there(yes: bool) {
    THERE.set(yes);
}

pub fn there() -> bool {
    THERE.get()
}

pub fn set_short(yes: bool) {
    SHORT.set(yes);
}

pub fn take_short() -> bool {
    SHORT.take()
}

/// A page is about to be built: it takes the place of the one that was there, of which nothing more
/// is wanted.
pub fn arrive() {
    THERE.set(false);
    let Some(line) = line() else {
        // Without a window there is nobody to stop it but the page itself.
        if let Some(was) = MINE.with(|m| m.replace(Some(Halt::default()))) {
            was.cancel(Why::Gone);
        }
        return;
    };
    let mut at = line.at.lock().unwrap();
    let mut new = mine().unwrap_or_default();
    // One that is made here of the page on show asks for things of its own.
    if new.is(&at.page) {
        new = Halt::default();
    }
    let was = std::mem::replace(&mut at.page, new.clone());
    drop(at);
    was.cancel(Why::Gone);
    MINE.with(|m| *m.borrow_mut() = Some(new));
}

/// The load is over, one way or another: what is asked for from now on is for the page on show.
pub fn done(halt: &Halt) {
    if let Some(line) = line() {
        let mut at = line.at.lock().unwrap();
        if at.load.as_ref().is_some_and(|l| l.1.is(halt)) {
            at.load = None;
        }
        MINE.with(|m| *m.borrow_mut() = Some(at.page.clone()));
    }
}

/// What was stopped has been seen to: what the page asks for from now on is asked for.
pub fn afresh() {
    let new = Halt::default();
    if let Some(line) = line() {
        let mut at = line.at.lock().unwrap();
        if !at.ended {
            at.page = new.clone();
        }
        MINE.with(|m| *m.borrow_mut() = Some(at.page.clone()));
    } else if MINE.with(|m| m.borrow().is_some()) {
        MINE.with(|m| *m.borrow_mut() = Some(new));
    }
}

/// A page's own script stops its load: everything it has asked for is broken off.
pub fn stop_page() {
    if let Some(h) = mine() {
        h.cancel(Why::Stop);
    }
}

/// Has a script that began to run then run for longer than it may? One is given a moment more when
/// the user stops the load, goes elsewhere or closes the tab, and is then broken off.
pub fn outrun(began: Instant) -> bool {
    let late = |since: Instant| since.max(began).elapsed() > GRACE;
    if MINE.with(|m| m.borrow().as_ref().and_then(Halt::since)).is_some_and(late) {
        return true;
    }
    LINE.with(|l| l.borrow().as_ref().is_some_and(|l| l.waited.load(Ordering::SeqCst) && l.at.lock().unwrap().since.is_some_and(late)))
}

// ───────────────────────────── waiting for somebody else ─────────────────────────────

type Errand = Box<dyn FnOnce() + Send>;
/// Threads that have nothing to do just now, by number.
static IDLE: Mutex<Vec<(u64, Sender<Errand>)>> = Mutex::new(Vec::new());

fn send_out(mut f: Errand) {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    loop {
        let Some((_, free)) = IDLE.lock().unwrap().pop() else { break };
        match free.send(f) {
            Ok(()) => return,
            Err(e) => f = e.0,
        }
    }
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let work = move || {
        f();
        loop {
            let (tx, rx) = channel::<Errand>();
            IDLE.lock().unwrap().push((n, tx));
            let next = rx.recv_timeout(Duration::from_secs(5)).or_else(|_| {
                let mut idle = IDLE.lock().unwrap();
                let at = idle.iter().position(|t| t.0 == n);
                at.map(|i| idle.remove(i));
                // One that is no longer among them has been given something just now.
                drop(idle);
                if at.is_some() { Err(()) } else { rx.recv().map_err(drop) }
            });
            match next {
                Ok(f) => f(),
                Err(()) => return,
            }
        }
    };
    std::thread::Builder::new().name("errand".into()).spawn(work).expect("a thread for an errand");
}

/// What is known of an errand on both sides.
#[derive(Default)]
pub struct Progress {
    /// What is waited for has begun to come: the rest, or what there is of it, is a moment away.
    pub begun: AtomicBool,
    /// 1 once the answer is handed over, 2 once nobody waits for it any longer.
    end: AtomicU8,
}

/// Do something that may have to wait for a server, and have its answer. A thread that is not to
/// be kept waiting has it done by another, and has nothing once all is over, unless the answer has
/// begun to come. What then becomes of the answer is for `late`, on that other thread.
pub fn aside<R: Send + 'static>(f: impl FnOnce(&Progress) -> R + Send + 'static, late: impl FnOnce(R) + Send + 'static) -> Option<R> {
    if over() {
        return None;
    }
    let Some(halt) = mine().filter(|_| PROMPT.get()) else { return Some(f(&Progress::default())) };
    let (tx, rx) = channel();
    let progress = Arc::new(Progress::default());
    let (back, of, seen) = (tx.clone(), halt.clone(), progress.clone());
    send_out(Box::new(move || {
        under(Some(of), || {
            let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&seen)));
            match (seen.end.swap(1, Ordering::SeqCst), got) {
                (2, Ok(got)) => late(got),
                (_, got) => drop(back.send(Some(got))),
            }
        })
    }));
    let _held = halt.hold(move || drop(tx.send(None)));
    let mut got = rx.recv().ok().flatten();
    if got.is_none() && progress.begun.load(Ordering::SeqCst) {
        got = rx.recv_timeout(Duration::from_secs(2)).ok().flatten();
    }
    if got.is_none() && progress.end.swap(2, Ordering::SeqCst) == 1 {
        got = rx.recv().ok().flatten();
    }
    got.map(|g| g.unwrap_or_else(|e| std::panic::resume_unwind(e)))
}

// ───────────────────────────── connections ─────────────────────────────

fn broken_off() -> std::io::Error {
    // Of a kind that nobody takes for a reason to try again.
    std::io::Error::other("the load was stopped")
}

/// How long this thread waits for a connection that passes through here to bring something.
#[derive(Clone, Copy)]
pub enum Patience {
    /// As long as whoever reads from it has said.
    Any,
    /// Until then, whatever comes.
    Until(Instant),
    /// So long each time.
    Each(Duration),
}

thread_local!(static PATIENCE: Cell<Patience> = const { Cell::new(Patience::Any) });

/// Do something with no more patience than this.
pub fn patient<R>(how: Patience, f: impl FnOnce() -> R) -> R {
    struct Back(Patience);
    impl Drop for Back {
        fn drop(&mut self) {
            PATIENCE.set(self.0);
        }
    }
    let _back = Back(PATIENCE.replace(how));
    f()
}

/// A connection that the thread using it can be made to let go of.
struct Wire(Box<dyn ureq::ReadWrite>);

/// Close a connection, and wake whoever waits for something to come on it.
fn hang_up(tcp: &TcpStream) -> impl FnOnce() + Send + 'static {
    #[cfg(windows)]
    {
        use std::os::windows::io::{AsRawSocket, FromRawSocket};
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn CancelIoEx(file: usize, overlapped: *mut u8) -> i32;
        }
        let n = tcp.as_raw_socket();
        move || {
            // Its owner is using it, and is waited for by `Held` before it is done with.
            let tcp = std::mem::ManuallyDrop::new(unsafe { TcpStream::from_raw_socket(n) });
            let _ = tcp.shutdown(std::net::Shutdown::Both);
            // Closing both ways wakes nobody on Windows.
            unsafe { CancelIoEx(n as usize, std::ptr::null_mut()) };
        }
    }
    #[cfg(not(windows))]
    {
        use std::os::fd::{AsRawFd, FromRawFd};
        let n = tcp.as_raw_fd();
        move || {
            let tcp = std::mem::ManuallyDrop::new(unsafe { TcpStream::from_raw_fd(n) });
            let _ = tcp.shutdown(std::net::Shutdown::Both);
        }
    }
}

/// Do something that waits on a connection; it ends when what this thread does is over.
pub fn waiting<R>(tcp: Option<&TcpStream>, f: impl FnOnce() -> std::io::Result<R>) -> std::io::Result<R> {
    let (Some(halt), Some(tcp)) = (mine(), tcp) else { return f() };
    if halt.over() {
        return Err(broken_off());
    }
    let held = halt.hold(hang_up(tcp));
    let out = f();
    drop(held);
    if halt.over() { Err(broken_off()) } else { out }
}

impl Wire {
    fn using<R>(&mut self, f: impl FnOnce(&mut dyn ureq::ReadWrite) -> std::io::Result<R>) -> std::io::Result<R> {
        let all: *mut dyn ureq::ReadWrite = &mut *self.0;
        // The socket stays where it is, inside what is read from.
        let tcp = self.0.socket().map(|t| t as *const TcpStream);
        waiting(tcp.map(|t| unsafe { &*t }), || f(unsafe { &mut *all }))
    }
}

impl Read for Wire {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let most = match PATIENCE.get() {
            Patience::Any => None,
            Patience::Each(t) => Some(t),
            Patience::Until(t) => match t.saturating_duration_since(Instant::now()) {
                Duration::ZERO => return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "timed out reading response")),
                left => Some(left),
            },
        };
        if let (Some(t), Some(tcp)) = (most, self.0.socket()) {
            tcp.set_read_timeout(Some(t))?;
        }
        self.using(|w| w.read(buf))
    }
}

impl Write for Wire {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.using(|w| w.write(buf))
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

impl ureq::ReadWrite for Wire {
    fn socket(&self) -> Option<&TcpStream> {
        self.0.socket()
    }
}

impl std::fmt::Debug for Wire {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Wire")
    }
}

/// Makes a connection that can be broken off, and secures nothing.
pub struct Plain;

impl ureq::TlsConnector for Plain {
    fn connect(&self, _: &str, io: Box<dyn ureq::ReadWrite>) -> Result<Box<dyn ureq::ReadWrite>, ureq::Error> {
        Ok(Box::new(Wire(io)))
    }
}

/// Secures a connection that can be broken off, while it is being made secure too.
pub struct Secure(pub Arc<rustls::ClientConfig>);

impl ureq::TlsConnector for Secure {
    fn connect(&self, name: &str, io: Box<dyn ureq::ReadWrite>) -> Result<Box<dyn ureq::ReadWrite>, ureq::Error> {
        self.0.connect(name, Box::new(Wire(io)))
    }
}
