//! Where the user has been and what they marked to come back to: history and bookmarks, kept in
//! the profile folder (see `store` for how). This is what the rest of the browser asks.
//!
//! The store is read the first time something is asked of it, and a window that has just opened
//! asks nothing before its first page is drawn: visits are written down by a thread of their
//! own, which needs nothing of the store, and the store is read meanwhile on another.
use url::Url;

pub mod others;
pub mod pages;
pub mod plist;
pub mod port;
pub mod session;
pub mod sqlite;
pub mod store;

pub use store::{How, Node, Offer, Store, Tree, BAR, OTHER};

use std::sync::atomic::{AtomicU64, Ordering};

/// Counts what happens to the places, so that windows know when to look again.
static GEN: AtomicU64 = AtomicU64::new(0);

/// A number that changes whenever the places do.
pub fn generation() -> u64 {
    GEN.load(Ordering::Relaxed)
}

pub(crate) fn touch() {
    GEN.fetch_add(1, Ordering::Relaxed);
    nudge();
}

/// Wake the window: there is something new for it to show.
pub fn nudge() {
    #[cfg(not(test))]
    live::wake();
}

#[cfg(not(test))]
mod live {
    use super::*;
    use std::sync::mpsc::{Receiver, Sender};
    use std::sync::{Arc, Mutex, OnceLock};

    pub static STORE: Mutex<Option<Store>> = Mutex::new(None);
    /// The log has grown since the store last took it in.
    pub static GROWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    /// How many jobs the writer has yet to do.
    static WAITING: AtomicU64 = AtomicU64::new(0);
    static WAKE: Mutex<Option<Arc<dyn Fn() + Send + Sync>>> = Mutex::new(None);

    pub enum Job {
        Visit(String, How, i64),
        Name(String, String),
        Forgot,
        /// Say when everything before this is done.
        Sync(Sender<()>),
    }

    pub fn wake() {
        let wake = WAKE.lock().ok().and_then(|w| w.clone());
        if let Some(w) = wake {
            w();
        }
    }

    pub fn set_wake(wake: Arc<dyn Fn() + Send + Sync>) {
        if let Ok(mut w) = WAKE.lock() {
            *w = Some(wake);
        }
    }

    fn writer() -> &'static Mutex<Sender<Job>> {
        static TX: OnceLock<Mutex<Sender<Job>>> = OnceLock::new();
        TX.get_or_init(|| {
            let (tx, rx) = std::sync::mpsc::channel();
            let _ = std::thread::Builder::new().name("places".into()).spawn(move || write(rx));
            Mutex::new(tx)
        })
    }

    /// The thread that writes visits down, one after another as they come.
    fn write(jobs: Receiver<Job>) {
        let mut w = store::Writer::default();
        while let Ok(job) = jobs.recv() {
            let line = match job {
                Job::Visit(url, how, at) => w.visit(&url, how, at),
                Job::Name(url, title) => w.name(&url, &title),
                Job::Forgot => {
                    w.forgot();
                    None
                }
                Job::Sync(done) => {
                    let _ = done.send(());
                    None
                }
            };
            if let (Some(line), Some(dir)) = (line, crate::ext::profile_dir()) {
                if store::append(&dir, &line).is_ok() {
                    GROWN.store(true, Ordering::Relaxed);
                    touch();
                }
            }
            WAITING.fetch_sub(1, Ordering::Relaxed);
        }
    }

    pub fn send(job: Job) {
        WAITING.fetch_add(1, Ordering::Relaxed);
        let sent = writer().lock().is_ok_and(|tx| tx.send(job).is_ok());
        if !sent {
            WAITING.fetch_sub(1, Ordering::Relaxed);
        }
    }

    /// Wait until the writer has done all it was given, but not for ever.
    pub fn settle() {
        if WAITING.load(Ordering::Relaxed) == 0 {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        send(Job::Sync(tx));
        let _ = rx.recv_timeout(std::time::Duration::from_secs(2));
    }
}

#[cfg(test)]
mod local {
    use super::*;
    use std::cell::RefCell;

    /// Tests keep their places to themselves: each thread has a folder of its own, taken away with it.
    pub struct Local {
        pub store: Option<Store>,
        pub writer: store::Writer,
        dir: Option<std::path::PathBuf>,
    }

    impl Local {
        pub fn dir(&mut self) -> std::path::PathBuf {
            static N: AtomicU64 = AtomicU64::new(0);
            self.dir.get_or_insert_with(|| std::env::temp_dir().join(format!("swish-places-thread-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)))).clone()
        }

        pub fn clear(&mut self) {
            if let Some(dir) = self.dir.take() {
                let _ = std::fs::remove_dir_all(dir);
            }
            self.store = None;
            self.writer = store::Writer::default();
        }
    }

    impl Drop for Local {
        fn drop(&mut self) {
            self.clear();
        }
    }

    thread_local! {
        pub static LOCAL: RefCell<Local> = RefCell::new(Local { store: None, writer: store::Writer::default(), dir: None });
        /// This test's thread is a private window.
        pub static PRIVATE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
}

/// Forget everything this test's thread has kept, and begin again with an empty folder.
#[cfg(test)]
pub fn reset() {
    local::LOCAL.with(|l| l.borrow_mut().clear());
}

/// The folder this test's thread keeps its places in.
#[cfg(test)]
pub fn test_dir() -> std::path::PathBuf {
    local::LOCAL.with(|l| l.borrow_mut().dir())
}

/// Ask something of the store, or change it. It is read first if it has not been.
pub fn with<R>(f: impl FnOnce(&mut Store) -> R) -> R {
    #[cfg(test)]
    return local::LOCAL.with(|l| {
        let mut l = l.borrow_mut();
        let dir = l.dir();
        f(l.store.get_or_insert_with(|| Store::open(Some(dir))))
    });
    #[cfg(not(test))]
    {
        live::settle();
        let mut held = live::STORE.lock().unwrap_or_else(|e| e.into_inner());
        let s = held.get_or_insert_with(|| Store::open(crate::ext::profile_dir()));
        if live::GROWN.swap(false, Ordering::Relaxed) {
            s.catch_up();
        }
        f(s)
    }
}

/// Ask something of the store only if that takes no waiting: `None` while it is being read, or
/// has not been yet. For what is asked on the way to a window's first picture.
pub fn peek<R>(f: impl FnOnce(&Store) -> R) -> Option<R> {
    #[cfg(test)]
    return Some(with(|s| f(s)));
    #[cfg(not(test))]
    {
        let held = live::STORE.try_lock().ok()?;
        held.as_ref().map(f)
    }
}

/// Read the store on a thread of its own, so that it is there when it is first wanted, and tidy
/// the log if it has grown untidy. `wake` is called whenever the places change.
pub fn warm(wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
    #[cfg(test)]
    let _ = wake;
    #[cfg(not(test))]
    {
        live::set_wake(wake);
        let _ = std::thread::Builder::new().name("places reader".into()).spawn(|| {
            with(|s| {
                if s.untidy() {
                    s.compact(true);
                }
            });
            touch();
        });
    }
}

/// See that everything is written down: when the window closes.
pub fn flush() {
    #[cfg(not(test))]
    live::settle();
}

/// See what other windows have written since.
pub fn refresh() {
    if with(|s| s.refresh()) {
        touch();
    }
}

/// What the store has to tell the user, once.
pub fn said() -> Vec<String> {
    peek(|s| !s.said.is_empty()).filter(|any| *any).map(|_| with(|s| std::mem::take(&mut s.said))).unwrap_or_default()
}

/// Is this window a private one, which writes no visit down?
pub fn private() -> bool {
    #[cfg(test)]
    if local::PRIVATE.get() {
        return true;
    }
    crate::ext::private()
}

/// Make this test's thread a private window, or an ordinary one again.
#[cfg(test)]
pub fn set_private(on: bool) {
    local::PRIVATE.set(on);
}

fn kept(url: &Url) -> bool {
    !private() && matches!(url.scheme(), "http" | "https" | "file")
}

/// A page was gone to. A private session leaves no trace of it, and the browser's own pages are not places.
pub fn visit(url: &Url) {
    visit_as(url, How::Link);
}

/// A page was gone to, in this way.
pub fn visit_as(url: &Url, how: How) {
    if !kept(url) {
        return;
    }
    let at = crate::cookies::now();
    #[cfg(not(test))]
    live::send(live::Job::Visit(url.to_string(), how, at));
    #[cfg(test)]
    wrote(local::LOCAL.with(|l| l.borrow_mut().writer.visit(url.as_str(), how, at)));
}

/// The page last gone to turned out to be called this.
pub fn name(url: &Url, title: &str) {
    if !kept(url) || title.is_empty() {
        return;
    }
    #[cfg(not(test))]
    live::send(live::Job::Name(url.to_string(), title.to_string()));
    #[cfg(test)]
    wrote(local::LOCAL.with(|l| l.borrow_mut().writer.name(url.as_str(), title)));
}

#[cfg(test)]
fn wrote(line: Option<String>) {
    if let Some(line) = line {
        store::append(&test_dir(), &line).unwrap();
        with(|s| s.catch_up());
        touch();
    }
}

/// Forget where the user has been: all of it.
pub fn forget() {
    forget_between(0, i64::MAX);
}

/// Forget where the user was between two times.
pub fn forget_between(from: i64, to: i64) {
    with(|s| s.forget_between(from, to));
    forget_in_windows(session::Forget::Between(from, to));
    #[cfg(not(test))]
    live::send(live::Job::Forgot);
    #[cfg(test)]
    local::LOCAL.with(|l| l.borrow_mut().writer.forgot());
    touch();
}

/// The same in the lists of the tabs that are open or were closed lately.
pub(crate) fn forget_in_windows(what: session::Forget) {
    #[cfg(test)]
    let dir = Some(test_dir());
    #[cfg(not(test))]
    let dir = crate::ext::profile_dir();
    if let Some(dir) = dir {
        session::forget(&dir, &what);
    }
}

/// Forget one place altogether: every visit to it.
pub fn forget_place(url: &str) {
    with(|s| s.forget_url(url));
    forget_in_windows(session::Forget::Places(vec![url.to_string()]));
    #[cfg(not(test))]
    live::send(live::Job::Forgot);
    #[cfg(test)]
    local::LOCAL.with(|l| l.borrow_mut().writer.forgot());
    touch();
}

/// Copy bookmarks and folders, or cut them, to be pasted. Answers the text that stands for them.
pub fn copy(ids: &[u64], cut: bool) -> String {
    let text = with(|s| s.copy(ids));
    if cut {
        remove(ids);
    }
    text
}

/// Said when a bookmark that is a script was chosen with no page for it on show.
pub const NO_PAGE: &str = "This bookmark is a script: it runs only in a web page, and there is none in this tab";

/// Bring in the history that another browser keeps in a file. Answers what to tell the user.
pub fn bring_history(path: &std::path::Path, from: &str) -> String {
    if private() {
        return "A private window adds nothing to the history".to_string();
    }
    let now = crate::cookies::now();
    // (A time a little ahead is only a clock that was; one further ahead would be the latest for ever.)
    let past = match others::read_file(path, now - store::KEEP_DAYS * store::DAY, now + 3600) {
        Ok(past) => past,
        Err(e) => return e,
    };
    let many = |n: usize| if n == 1 { "1 visit".to_string() } else { format!("{n} visits") };
    let old = if past.older > 0 { format!(". {} from more than {} days ago left out: that is longer than visits are kept here", many(past.older), store::KEEP_DAYS) } else { String::new() };
    let said = match with(|s| s.join(&past)) {
        Ok(0) if past.visits.is_empty() => format!("There are no visits to bring in from {from}{old}"),
        Ok(0) => format!("Every visit in {from} is here already{old}"),
        Ok(n) => format!("{} came in from {from}{old}", many(n)),
        Err(e) => e,
    };
    touch();
    said
}

/// May a bookmark that is a script run in the page at an address? Only in a page of the web (or a
/// file of the user's): never in one of the browser's own, nor in an extension's.
pub fn runs_in(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https" | "file")
}

/// Put the bookmarks copied or cut in a folder, at a place in it or at its end. Answers how many came.
pub fn paste(parent: u64, at: Option<usize>) -> usize {
    let n = with(|s| {
        s.paste(parent, at).unwrap_or_else(|e| {
            s.said.push(e);
            0
        })
    });
    touch();
    n
}

/// Take bookmarks or folders out (they can be put back from the bookmarks page). Answers how many went.
pub fn remove(ids: &[u64]) -> usize {
    let n = with(|s| s.remove(ids));
    touch();
    n
}

/// What came of asking the user which file to bring bookmarks in from.
enum Asked {
    Nobody,
    Waiting,
    Chose(crate::shell::Chosen),
}

static ASKED: std::sync::Mutex<Asked> = std::sync::Mutex::new(Asked::Nobody);

/// Ask the user for a file of bookmarks with the system's chooser, off this thread. `chosen` has the answer.
pub fn choose() {
    let mut asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
    // (A test says beforehand what was chosen.)
    if matches!(*asked, Asked::Waiting) || cfg!(test) && matches!(*asked, Asked::Chose(_)) {
        return;
    }
    *asked = Asked::Waiting;
    drop(asked);
    let spawned = std::thread::Builder::new().name("file chooser".into()).spawn(|| {
        let chose = crate::shell::choose_file("Import bookmarks", "Bookmarks|*.html;*.htm;*.json;*.jsonlz4;*.sqlite;*.plist;Bookmarks;*.bak");
        answer(chose);
    });
    if spawned.is_err() {
        answer(None);
    }
}

pub(crate) fn answer(chose: crate::shell::Chosen) {
    *ASKED.lock().unwrap_or_else(|e| e.into_inner()) = Asked::Chose(chose);
}

/// What the user chose: `None` while they have yet to. (Inside: see `shell::Chosen`.)
pub fn chosen() -> Option<crate::shell::Chosen> {
    let mut asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
    match std::mem::replace(&mut *asked, Asked::Nobody) {
        Asked::Chose(c) => Some(c),
        // Nobody was asked: nothing was chosen.
        Asked::Nobody => Some(Some(None)),
        Asked::Waiting => {
            *asked = Asked::Waiting;
            None
        }
    }
}

/// Read or change a small file kept beside the places (see `store::keep`). Nothing is kept for a private window.
pub fn keep_file(name: &str, f: impl FnOnce(Option<String>) -> Option<String>) -> Option<String> {
    #[cfg(test)]
    let dir = Some(test_dir());
    #[cfg(not(test))]
    let dir = crate::ext::profile_dir();
    store::keep(&dir?, name, f)
}

/// Is the page among the bookmarks? While the store is still being read the answer is no: the
/// window asks again when it is told that the places changed.
pub fn marked(url: &Url) -> bool {
    peek(|s| s.marked(url.as_str())).unwrap_or(false)
}

/// Change the bookmarks, and let the windows know. `None` says that nothing could be changed; why is in `said`.
pub fn change<R>(f: impl FnOnce(&mut Tree, i64) -> R) -> Option<R> {
    let out = with(|s| match s.change(f) {
        Ok(r) => Some(r),
        Err(e) => {
            s.said.push(e);
            None
        }
    });
    touch();
    out
}

/// Mark a page to come back to (on the bookmarks bar), or take the mark off. Answers whether it is marked now.
pub fn mark(url: &Url, title: &str) -> bool {
    change(|t, now| {
        let mut any = false;
        while let Some(id) = t.by_url(url.as_str()).map(|n| n.id) {
            t.remove(id);
            any = true;
        }
        if !any {
            t.add(BAR, None, title, Some(url.as_str()), now);
        }
        !any
    })
    .unwrap_or(false)
}

/// What to finish a typed address with: the place gone to most that begins so.
pub fn complete(typed: &str) -> Option<String> {
    if typed.len() < 2 || typed.contains(' ') {
        return None;
    }
    with(|s| s.complete(typed, crate::cookies::now()))
}

/// Where typed text goes if it begins with the keyword of a bookmark (see `store::Store::keyed`).
pub fn keyed(typed: &str) -> Option<(String, String)> {
    with(|s| s.keyed(typed))
}

/// What to offer for what is typed in the address field.
pub fn offers(typed: &str, n: usize) -> Vec<Offer> {
    with(|s| s.offers(typed, n, crate::cookies::now()))
}

/// The day a time falls on, as "2026-12-31", and the time of day, as "09:05" (UTC).
pub(crate) fn day(at: i64) -> (String, String) {
    let (days, secs) = (at.div_euclid(86400), at.rem_euclid(86400));
    // Days to a date in the calendar, by the usual reckoning from the first of March.
    let z = days + 719468;
    let (era, doe) = (z.div_euclid(146097), z.rem_euclid(146097));
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + i64::from(m <= 2);
    (format!("{y}-{m:02}-{d:02}"), format!("{:02}:{:02}", secs / 3600, secs % 3600 / 60))
}

/// How many seconds the clocks here are ahead of UTC just now.
pub fn zone() -> i64 {
    #[cfg(test)]
    return 0;
    #[cfg(not(test))]
    {
        static ZONE: std::sync::OnceLock<i64> = std::sync::OnceLock::new();
        *ZONE.get_or_init(zone_of_system)
    }
}

#[cfg(all(windows, not(test)))]
fn zone_of_system() -> i64 {
    #[repr(C)]
    struct SystemTime([u16; 8]);
    #[repr(C)]
    struct TimeZone {
        bias: i32,
        standard_name: [u16; 32],
        standard_date: SystemTime,
        standard_bias: i32,
        daylight_name: [u16; 32],
        daylight_date: SystemTime,
        daylight_bias: i32,
    }
    unsafe extern "system" {
        fn GetTimeZoneInformation(info: *mut TimeZone) -> u32;
    }
    // SAFETY: the structure is the one the call fills in, and it is all plain numbers.
    let mut tz: TimeZone = unsafe { std::mem::zeroed() };
    let which = unsafe { GetTimeZoneInformation(&mut tz) };
    let bias = tz.bias + match which {
        1 => tz.standard_bias,
        2 => tz.daylight_bias,
        _ => 0,
    };
    -(bias as i64) * 60
}

#[cfg(all(unix, not(test)))]
fn zone_of_system() -> i64 {
    #[repr(C)]
    struct Tm {
        parts: [std::ffi::c_int; 9],
        gmtoff: std::ffi::c_long,
        zone: *const std::ffi::c_char,
    }
    unsafe extern "C" {
        fn localtime_r(t: *const std::ffi::c_long, tm: *mut Tm) -> *mut Tm;
    }
    let t = crate::cookies::now() as std::ffi::c_long;
    // SAFETY: the structure is the one the call fills in, as every system here lays it out.
    let mut tm: Tm = unsafe { std::mem::zeroed() };
    if unsafe { localtime_r(&t, &mut tm) }.is_null() { 0 } else { tm.gmtoff as i64 }
}

#[cfg(not(any(windows, unix, test)))]
fn zone_of_system() -> i64 {
    0
}

/// The `about:bookmarks` page.
pub fn bookmarks_page() -> String {
    pages::bookmarks()
}

/// The `about:history` page.
pub fn history_page() -> String {
    pages::history()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_told_as_days_and_hours() {
        let d = |at: i64| {
            let (date, time) = day(at);
            format!("{date} {time}")
        };
        assert_eq!(d(0), "1970-01-01 00:00");
        assert_eq!(d(59), "1970-01-01 00:00");
        assert_eq!(d(86399), "1970-01-01 23:59");
        assert_eq!(d(86400), "1970-01-02 00:00");
        assert_eq!(d(784111777), "1994-11-06 08:49");
        // Leap days, in a year that has one because it divides by 400 and around one that has none.
        assert_eq!(d(951782400), "2000-02-29 00:00");
        assert_eq!(d(951868800), "2000-03-01 00:00");
        assert_eq!(d(1709164800), "2024-02-29 00:00");
        assert_eq!(d(4107456000), "2100-02-28 00:00");
        assert_eq!(d(4107542400), "2100-03-01 00:00");
        assert_eq!(d(1798761599), "2026-12-31 23:59");
        assert_eq!(d(1798761600), "2027-01-01 00:00");
        assert_eq!(d(-1), "1969-12-31 23:59");
        // And it is the same reckoning as the one that reads dates.
        for at in [0, 1, 86399, 951782400, 1709164800, 1798761599, 4107542400, 32503680000] {
            let (date, time) = day(at);
            let (y, rest) = date.split_once('-').unwrap();
            let (m, dd) = rest.split_once('-').unwrap();
            let month = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][m.parse::<usize>().unwrap() - 1];
            assert_eq!(crate::cookies::parse_date(&format!("{dd} {month} {y} {time}:00")), Some(at - at % 60));
        }
    }

    #[test]
    fn typed_addresses_are_finished_with_the_place_gone_to_most() {
        reset();
        for u in ["https://www.example.com/a", "https://example.com/b", "http://example.org/", "https://example.org/x", "https://example.org/y", "https://exotic.test/", "file:///C:/page.html", "about:blank", "data:text/html,x"] {
            visit(&Url::parse(u).unwrap());
        }
        assert_eq!(complete("ex").as_deref(), Some("example.org"));
        assert_eq!(complete("example.c").as_deref(), Some("example.com"));
        assert_eq!(complete("exo").as_deref(), Some("exotic.test"));
        // The scheme and "www." are neither needed nor in the way.
        assert_eq!(complete("https://www.example.c").as_deref(), Some("example.com"));
        assert_eq!(complete("www.exo").as_deref(), Some("exotic.test"));
        assert_eq!(complete("e"), None);
        assert_eq!(complete("example com"), None);
        assert_eq!(complete("nowhere"), None);
        assert_eq!(complete("xample"), None);
        // The browser's own pages are not places, and going to a page again at once is one visit.
        let count = || with(|s| s.history.visits.len());
        assert_eq!(count(), 7);
        visit(&Url::parse("file:///C:/page.html").unwrap());
        assert_eq!(count(), 7);
        visit(&Url::parse("https://exotic.test/").unwrap());
        assert_eq!(count(), 8);
        // A page is named once it is known what it is called, if it is still the last.
        name(&Url::parse("https://exotic.test/").unwrap(), "Exotic <things> & \"more\"");
        name(&Url::parse("https://example.org/y").unwrap(), "Too late");
        name(&Url::parse("https://exotic.test/").unwrap(), "");
        let titles: Vec<String> = with(|s| s.visits("", 0, 99).0.iter().map(|r| r.title.to_string()).collect());
        assert_eq!(titles[0], "Exotic <things> & \"more\"");
        assert!(!titles.contains(&"Too late".to_string()));
        let before = generation();
        forget();
        assert!(generation() > before, "the windows are told");
        assert_eq!((count(), complete("ex")), (0, None));
        // And the place last gone to before that is a new visit after it.
        visit(&Url::parse("https://exotic.test/").unwrap());
        assert_eq!(count(), 1);
    }

    #[test]
    fn marks_are_put_on_and_taken_off() {
        reset();
        let (a, b) = (Url::parse("https://a.test/one?x=<1>&y=\"2\"").unwrap(), Url::parse("https://b.test/").unwrap());
        assert!(!marked(&a));
        assert!(mark(&a, "One"));
        assert!(mark(&b, ""));
        assert!(marked(&a) && marked(&b));
        // On the bar, in the order they were marked.
        let bar: Vec<String> = with(|s| s.tree.roots[0].kids.iter().map(|k| k.label().to_string()).collect());
        assert_eq!(bar, ["One", "b.test/"]);
        // A marked place finishes an address too, and forgetting where one has been leaves the marks.
        assert_eq!(complete("a.t").as_deref(), Some("a.test"));
        forget();
        assert!(marked(&a));
        assert!(!mark(&a, "One"));
        assert!(!marked(&a) && marked(&b));
    }

    #[test]
    fn a_private_window_writes_no_visit_down() {
        reset();
        let u = Url::parse("https://secret.test/").unwrap();
        set_private(true);
        visit(&u);
        name(&u, "Secret");
        set_private(false);
        assert_eq!(with(|s| s.history.visits.len()), 0);
        assert!(offers("secret", 5).is_empty());
        assert!(!test_dir().join("history.log").exists());
    }
}
