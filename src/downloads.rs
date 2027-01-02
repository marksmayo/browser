//! What is fetched to be kept and not shown: files put in the Downloads folder, and the list of
//! them in the profile folder, shown at `about:downloads`.
//!
//! A file is written to the disk as it comes (`run`), whoever asked for it: a page that was gone
//! to and is none, a link marked `download`, or the menu for a place on the page. None of them
//! waits for it, and it goes on when the page is left or its load is stopped.
use crate::net::{Net, Resource};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use url::Url;

mod list;
mod mark;
mod names;
pub mod page;
mod run;
mod sys;

pub use list::book;
#[cfg(test)]
pub use list::share;
use list::{Book, Entry, State};
pub use names::name_for;
pub(crate) use names::unpercent;
use names::{ending, safe};
pub use run::{Job, Place, Taker, COMING};
use run::{Body, Reader};

/// What is said of one that was under way when its window closed.
const CLOSED: &str = "Swish was closed";
/// Of the files a page wants unasked, no more than this many are put on the list for the user to decide about.
const MOST_HELD: u32 = 20;

/// A file that was kept, or is on its way.
#[derive(Clone, Debug, PartialEq)]
pub struct Kept {
    pub name: String,
    pub path: PathBuf,
    pub from: String,
    pub size: u64,
    /// It is not there yet; what becomes of it is told by `listen`.
    pub coming: bool,
}

impl From<Entry> for Kept {
    fn from(e: Entry) -> Kept {
        Kept { name: e.name, path: e.path, from: e.from, size: e.got, coming: e.state != State::Done }
    }
}

impl Kept {
    /// Stands for a file that was not kept, as its frame may keep none.
    pub fn not() -> Kept {
        Kept { name: String::new(), path: PathBuf::new(), from: String::new(), size: 0, coming: false }
    }
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// Where files are kept.
pub fn folder() -> Option<PathBuf> {
    book().folder()
}

/// Have what becomes of downloads told: when one begins, and how it ends.
pub fn listen(f: impl Fn(String) + Send + 'static) {
    book().listen(f);
}

/// How many are under way in this window.
pub fn under_way() -> usize {
    book().jobs.lock().unwrap().len()
}

/// The window closes: what is under way is left as it is, to be gone on with another time. In a
/// private window it is thrown away.
pub fn leave() {
    let book = book();
    let jobs = book.jobs.lock().unwrap().clone();
    jobs.iter().for_each(|j| j.leave());
    let begun = std::time::Instant::now();
    while under_way() > 0 && begun.elapsed().as_millis() < 1500 {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// What is written down of a file from an address.
fn entry(name: String, from: &Url) -> Entry {
    let from: String = list::plain(from).as_str().chars().take(2000).collect();
    Entry { id: crate::hoard::random_name(), name, from, at: now(), ..Entry::default() }
}

/// Write down that a file was made with what came from an address.
fn noted(path: PathBuf, size: usize, from: &Url) -> Kept {
    let book = book();
    mark::mark(&path, from, None, book.private());
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let e = Entry { path, size: Some(size as u64), got: size as u64, ..entry(name, from) };
    book.note(&e);
    e.into()
}

/// Put bytes in the Downloads folder under a name no file there has yet, and write it down.
pub fn save(name: &str, bytes: &[u8], from: &Url) -> Result<Kept, String> {
    use std::io::Write;
    let dir = folder().ok_or("There is no Downloads folder to keep the file in")?;
    let failed = |e: std::io::Error| format!("{}: {}", dir.display(), run::disk(&e));
    let name = Some(safe(name)).filter(|n| !n.is_empty()).unwrap_or_else(|| "download".to_string());
    let (path, mut f) = run::claim(&dir, &name).map_err(failed)?;
    if let Err(e) = f.write_all(bytes) {
        drop(f);
        let _ = std::fs::remove_file(&path);
        return Err(failed(e));
    }
    drop(f);
    Ok(noted(path, bytes.len(), from))
}

/// Put bytes where the user chose to have them, in place of what is there, and write it down.
pub fn put(path: &Path, bytes: &[u8], from: &Url) -> Result<Kept, String> {
    std::fs::write(path, bytes).map_err(|e| format!("{}: {}", path.display(), run::disk(&e)))?;
    Ok(noted(path.to_path_buf(), bytes.len(), from))
}

/// Is this something to keep, not to show? What its server says is an attachment, and what there
/// is no way to show: archives, programs, documents of other makers, sound and film.
pub fn wanted(r: &Resource) -> bool {
    if !matches!(r.url.scheme(), "http" | "https") || !(200..300).contains(&r.status) {
        return false;
    }
    if disposition(&r.headers).is_some_and(|d| d.trim_start().to_ascii_lowercase().starts_with("attachment")) {
        return true;
    }
    // A PDF is shown by the viewer built in.
    if crate::pdf::view::shows(r) {
        return false;
    }
    let ty = r.content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    !(ty.is_empty() || ty.starts_with("text/") || ty.starts_with("image/") || ty.starts_with("multipart/") || ["html", "xml", "json", "javascript", "ecmascript"].iter().any(|k| ty.contains(k)))
}

fn disposition(headers: &[(String, String)]) -> Option<&str> {
    headers.iter().find(|h| h.0.eq_ignore_ascii_case("content-disposition")).map(|h| h.1.as_str())
}

/// A body that was cut short is not kept as if it were whole.
fn whole(r: &Resource) -> Result<(), String> {
    let header = |n: &str| r.headers.iter().find(|h| h.0.eq_ignore_ascii_case(n)).map(|h| h.1.trim());
    let said: Option<u64> = header("content-length").and_then(|v| v.parse().ok());
    if header("content-encoding").is_none() && said.is_some_and(|n| n > r.bytes.len() as u64) {
        return Err(format!("Only {} of its {} arrived: it is larger than Swish fetches in one piece", size(r.bytes.len() as u64), size(said.unwrap_or(0))));
    }
    Ok(())
}

/// Keep what a server sent.
pub fn keep(r: &Resource) -> Result<Kept, String> {
    whole(r)?;
    save(&name_for(&r.url, &r.headers, &r.content_type), &r.bytes, &r.url)
}

/// The name of a file: the one a link gives, or the one its server does.
fn called(name: &str, r: &Resource) -> String {
    let mut called = safe(name);
    if called.is_empty() {
        called = name_for(&r.url, &r.headers, &r.content_type);
    }
    let ext = ending(&r.content_type);
    if !called.contains('.') && !ext.is_empty() {
        called = format!("{called}.{ext}");
    }
    called
}

/// What a file is fetched for.
struct Errand {
    book: Arc<Book>,
    /// The name a link gives it.
    name: String,
    /// Where it can be asked for again.
    url: Option<Url>,
    page: Option<Url>,
}

impl Errand {
    fn entry(&self, r: &Resource) -> Entry {
        Entry { url: self.url.clone(), page: self.page.clone(), tag: run::tag_of(r), ..entry(called(&self.name, r), &r.url) }
    }

    /// Begin to keep an answer. The user is asked where, if that is how they have it.
    fn begin(&self, r: &Resource, body: Reader) -> Result<Arc<Job>, String> {
        let asks = self.book.how().ask && self.book.heard();
        let job = self.start(r, body, if asks { Place::Asked } else { Place::Beside })?;
        if asks {
            ask(&self.book, job.clone());
        } else {
            // (A small one may be there already, and that is what there is to tell then.)
            let e = job.now().0;
            if e.running() {
                self.book.say(format!("{} is coming to Downloads (Ctrl+J)", e.name));
            }
        }
        Ok(job)
    }

    fn start(&self, r: &Resource, body: Reader, place: Place) -> Result<Arc<Job>, String> {
        let mut e = self.entry(r);
        let (body, size) = Body::of(r, body);
        e.size = size;
        run::begin(&self.book, e, place, body)
    }

    /// It came to nothing before it began: on the list it can be tried again.
    fn failed(&self, url: &Url, why: &str) {
        let name = called(&self.name, &Resource { bytes: Vec::new(), content_type: String::new(), url: url.clone(), status: 0, headers: Vec::new() });
        self.book.note(&Entry { url: self.url.clone(), page: self.page.clone(), state: State::Cut, why: why.into(), ..entry(name, url) });
        self.book.say(format!("Not kept: {why}"));
    }

    /// A page wants more than its turn: the user decides, on the list.
    fn hold(&self, name: String, from: &Url, over: u32, bytes: Option<Vec<u8>>) -> String {
        let e = Entry { url: self.url.clone(), page: self.page.clone(), state: State::Held, ..entry(name, from) };
        if over <= MOST_HELD && (e.url.is_some() || bytes.is_some()) {
            self.book.held.lock().unwrap().extend(bytes.map(|b| (e.id.clone(), b)));
            self.book.note(&e);
        }
        let who = self.page.as_ref().and_then(Url::host_str).unwrap_or("This page").to_string();
        self.book.say(format!("{who} wanted to fetch more files: you decide in Downloads (Ctrl+J)"));
        e.id
    }
}

/// Ask the user where a file is to be, which comes meanwhile.
fn ask(book: &Arc<Book>, job: Arc<Job>) {
    #[cfg(test)]
    let said = book.answer.lock().unwrap().clone();
    #[cfg(not(test))]
    let _ = book;
    let asker = job.clone();
    let spawned = std::thread::Builder::new().name("save as".into()).spawn(move || {
        #[cfg(not(test))]
        let said = crate::shell::ask_where(&asker.now().0.name);
        match said {
            Some(Some(path)) => asker.put(Place::At(path)),
            Some(None) => asker.cancel(),
            // There is nothing to ask with here.
            None => asker.put(Place::Beside),
        }
    });
    if spawned.is_err() {
        job.put(Place::Beside);
    }
}

thread_local! {
    /// The address the page of this thread sends the window to, and whether the user had just done something there.
    static SENT: std::cell::RefCell<Option<(Url, bool)>> = const { std::cell::RefCell::new(None) };
    /// When the user did what the page of this thread last had a file for.
    static SPENT: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}

/// Has the user done something on the page of this thread that no file was fetched for yet?
fn asked() -> bool {
    let did = crate::apart::acted_at().filter(|_| crate::apart::lately());
    did.is_some() && SPENT.replace(did) != did
}

/// The page of this thread would have the window go to an address.
pub fn sent(url: &Url) {
    SENT.with(|s| *s.borrow_mut() = Some((url.clone(), asked())));
}

/// The window has gone where it was sent, or elsewhere.
pub fn went() {
    SENT.with(|s| *s.borrow_mut() = None);
}

/// Somebody to take the answer, should it be a file to keep, when a page is gone to. `from` is the
/// page on show. Nobody, where the `sandbox` of a frame, or what a tab was opened by, forbids it.
pub fn instead(url: &Url, net: &Net, from: Option<&Url>) -> Option<Taker> {
    if crate::sandbox::given().has(crate::sandbox::Flags::DOWNLOADS) {
        return None;
    }
    // (It may be asked for twice: a server that fails at first has not ended it.)
    let led = SENT.with(|s| s.borrow().clone()).filter(|s| s.0 == *url);
    // In a frame of another page nobody types an address.
    let free = led.as_ref().map_or(net.top.is_none(), |s| s.1);
    let page = net.top.clone().or_else(|| from.filter(|_| led.is_some()).cloned());
    Some(taker(url, page, free, net.post.is_some()))
}

/// The same for the document of a frame in the page, unless its `sandbox` forbids it.
pub fn in_frame(url: &Url, page: &Url, sandbox: Option<&str>, posted: bool) -> Option<Taker> {
    let may = sandbox.is_none_or(|s| s.split_ascii_whitespace().any(|t| t.eq_ignore_ascii_case("allow-downloads")));
    may.then(|| taker(url, Some(page.clone()), asked(), posted))
}

fn taker(url: &Url, page: Option<Url>, free: bool, posted: bool) -> Taker {
    let (book, url) = (book(), url.clone());
    if page.is_none() {
        book.afresh(&url);
    }
    Taker::new(wanted, move |r, body, get| {
        // What a form was sent for is not asked for again.
        let again = if posted { Some(r.url.clone()).filter(|_| get) } else { Some(url.clone()) };
        let e = Errand { book: book.clone(), name: String::new(), url: again, page: page.clone() };
        let over = page.as_ref().map_or(0, |p| book.over(p, free));
        if over > 0 {
            return e.hold(called("", &r), &r.url, over, None);
        }
        match e.begin(&r, body) {
            Ok(job) => job.id.clone(),
            Err(why) => {
                e.failed(&r.url, &why);
                format!("!{why}")
            }
        }
    })
}

/// What became of the answer to a page gone to, if it is a file to keep and no page. Where there
/// is no window, it is waited for.
pub fn landed(r: &Resource, wait: bool) -> Option<Result<Kept, String>> {
    let Some(id) = r.headers.iter().find(|h| h.0 == COMING).map(|h| h.1.as_str()) else {
        return wanted(r).then(|| keep(r));
    };
    if let Some(why) = id.strip_prefix('!') {
        return Some(Err(why.to_string()));
    }
    let book = book();
    let e = match book.job(id) {
        Some(job) if wait => job.wait(),
        Some(job) => job.now().0,
        None => book.read().into_iter().find(|e| e.id == id).unwrap_or_default(),
    };
    if wait && e.state == State::Cut {
        return Some(Err(e.why));
    }
    let mut k: Kept = e.into();
    k.coming |= !wait;
    Some(Ok(k))
}

/// Fetch what a link marked `download` on the page of this thread points at, and keep it under
/// the name the link gives. The page does not wait for it.
pub fn linked(net: &mut Net, url: &Url, name: &str) {
    let (book, page) = (book(), net.page.clone());
    let over = page.as_ref().map_or(0, |p| book.over(p, asked()));
    let far = matches!(url.scheme(), "http" | "https");
    let e = Errand { book, name: name.to_string(), url: Some(url.clone()).filter(|_| far), page };
    if !far {
        // What the page made is there only for as long as the page likes.
        match net.fetch(url) {
            Ok(r) if over > 0 => drop(e.hold(called(name, &r), url, over, Some(r.bytes))),
            Ok(mut r) => {
                let bytes = std::mem::take(&mut r.bytes);
                r.headers.push(("content-length".into(), bytes.len().to_string()));
                if let Err(why) = e.begin(&r, Box::new(std::io::Cursor::new(bytes))) {
                    e.failed(url, &why);
                }
            }
            Err(why) => e.book.say(format!("Not kept: {why}")),
        }
        return;
    }
    if over > 0 {
        let as_is = Resource { bytes: Vec::new(), content_type: String::new(), url: url.clone(), status: 0, headers: Vec::new() };
        e.hold(called(name, &as_is), url, over, None);
        return;
    }
    let (mut with, url) = (Net { page: net.page.clone(), top: net.top.clone(), refer: net.refer, client: crate::service::here(), ..Net::default() }, url.clone());
    let fetch = move || match run::open(&mut with, &url, &[]).and_then(|(r, body)| good(&url, &r, false).map(|_| (r, body))) {
        Ok((r, body)) => drop(e.begin(&r, body).inspect_err(|why| e.failed(&url, why))),
        Err(why) => e.failed(&url, &why),
    };
    if let Err(e) = std::thread::Builder::new().name("saving".into()).stack_size(8 << 20).spawn(fetch) {
        eprintln!("error: nothing was fetched: {e}");
    }
}

/// A server's word that it has no such thing is not kept, unless whatever it says is wanted (`any`).
fn good(url: &Url, r: &Resource, any: bool) -> Result<(), String> {
    if any || (200..300).contains(&r.status) { Ok(()) } else { Err(format!("{url}: the server answered {}", r.status)) }
}

/// Fetch something that the user is to be asked about where to have it, and say what to call it: by
/// the name given, or the one its server gives it. What a server sends is on its way when this answers.
pub fn get(book: &Arc<Book>, net: &mut Net, url: &Url, name: &str, any: bool) -> Result<(String, Resource, Option<Arc<Job>>), String> {
    let page = net.page.clone().or_else(|| net.sender.clone());
    let (mut r, mut body) = run::open(net, url, &[])?;
    good(url, &r, any)?;
    if matches!(url.scheme(), "http" | "https") {
        let e = Errand { book: book.clone(), name: name.to_string(), url: Some(url.clone()), page };
        let job = e.start(&r, body, Place::Asked)?;
        return Ok((job.now().0.name, r, Some(job)));
    }
    std::io::Read::read_to_end(&mut body, &mut r.bytes).map_err(|e| e.to_string())?;
    Ok((called(name, &r), r, None))
}

/// May a link marked `download` on a page keep what it points at? What is the page's own, or
/// made by it; other sites say for themselves what is an attachment.
pub fn allowed(page: &Url, url: &Url) -> bool {
    matches!(url.scheme(), "blob" | "data") || url.origin() == page.origin()
}

/// Take off the list what was fetched since a time (the files stay where they are), but not what
/// is on its way. Answers how many went.
pub fn forget_since(from: i64) -> usize {
    book().edit(|all| {
        let before = all.len();
        all.retain(|e| {
            let stays = e.at < from || (e.running() && page::alive(e));
            if !stays {
                e.scrap();
            }
            stays
        });
        before - all.len()
    })
}

/// A size as people say it: 532 bytes, 1.4 MB.
pub fn size(n: u64) -> String {
    match n {
        0..=1023 => format!("{n} bytes"),
        _ => {
            let (mut v, mut unit) = (n as f64 / 1024.0, 0);
            while v >= 1024.0 && unit < 3 {
                v /= 1024.0;
                unit += 1;
            }
            format!("{v:.1} {}", ["KB", "MB", "GB", "TB"][unit])
        }
    }
}

const LOOK: &str = "<style>body{font-family:sans-serif;margin:0 auto;max-width:760px;padding:34px 24px;background:#f8f7f3;color:#1b1d26}\
h1{font-size:30px;margin:0 0 6px}p{overflow-wrap:anywhere}.where{color:#7c7d84;font-size:13px;margin:0 0 22px}</style>";

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;")
}

/// The page shown where there was none to go back to: what was kept, and where.
pub fn kept_page(k: &Kept) -> String {
    let (head, size) = if k.coming { ("On its way to Downloads", String::new()) } else { ("Kept in Downloads", format!("{} of ", size(k.size))) };
    format!("<!DOCTYPE html><title>{}</title>{LOOK}<h1>{head}</h1><p>{}</p><p class=where>{size}{}</p><p><a href=\"about:downloads\">All downloads</a></p>", esc(&k.name), esc(&k.name), esc(&k.from))
}

/// The page shown when a file could not be kept.
pub fn failed_page(url: &Url, why: &str) -> String {
    format!("<!DOCTYPE html><title>Not kept</title>{LOOK}<h1>This file could not be kept</h1><p>{}</p><p class=where>{}</p>", esc(url.as_str()), esc(why))
}

/// The page that shows a picture gone to by itself.
pub fn picture_page(url: &Url) -> String {
    let name = name_for(url, &[], "");
    format!("<!DOCTYPE html><title>{}</title><body style=\"margin:0;min-height:100vh;display:flex;background:#1b1d26\"><img style=\"margin:auto;max-width:100%\" src=\"{}\" alt=\"\">", esc(&name), esc(url.as_str()))
}

#[cfg(test)]
pub fn keep_in(dir: &Path) {
    let b = book();
    *b.dir.lock().unwrap() = Some(dir.to_path_buf());
    b.edit(|all| all.clear());
}

#[cfg(test)]
#[path = "downloads/tests.rs"]
mod tests;
