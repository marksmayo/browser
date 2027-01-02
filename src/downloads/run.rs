//! A file on its way: a thread of its own writes it to the disk as it comes, under a name that is
//! only for the meantime, and gives it its own once it is whole.
//!
//! - Paused, the connection is kept and nothing is read from it. Most servers wait a while.
//! - Where the connection is lost, the rest is asked for (`Range`), but only if the server had a
//!   name for this very state of the file (`If-Range`), and its answer repeats it. Otherwise it
//!   is fetched from the beginning again, when the user says so.
//! - The user may cancel at any time; what came is then thrown away.

use super::list::{Book, Entry, State};
use super::names;
use crate::halt::{Halt, Why};
use crate::net::{Net, Resource};
use std::fs::File;
use std::io::{Cursor, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use url::Url;

pub type Reader = Box<dyn Read + Send>;

/// A server that says nothing for so long is taken to be gone.
const SILENCE: Duration = Duration::from_secs(60);
/// How often in a row the rest is asked for in vain, and how often in all.
const TRIES: u32 = 3;
const ALL_TRIES: u32 = 30;
/// How long is waited before that, twice as long each time.
const WAIT: Duration = Duration::from_millis(if cfg!(test) { 5 } else { 1000 });

/// Stands among the headers of an answer whose body went elsewhere. No header is called that.
pub const COMING: &str = ":coming";

/// Takes the body of an answer as it comes, if it is a file to keep.
#[derive(Clone)]
pub struct Taker(Arc<Hands>);

type Wants = Box<dyn Fn(&Resource) -> bool + Send + Sync>;
type Takes = Box<dyn Fn(Resource, Reader, bool) -> String + Send + Sync>;

struct Hands {
    wants: Wants,
    take: Takes,
}

impl Taker {
    /// `take` is given the answer without its body, the body, and whether it may be asked for
    /// again as it was. Its answer is the value of the header `COMING`.
    pub fn new(wants: impl Fn(&Resource) -> bool + Send + Sync + 'static, take: impl Fn(Resource, Reader, bool) -> String + Send + Sync + 'static) -> Taker {
        Taker(Arc::new(Hands { wants: Box::new(wants), take: Box::new(take) }))
    }

    pub fn wants(&self, r: &Resource) -> bool {
        (self.0.wants)(r)
    }

    pub fn take(&self, r: Resource, body: Reader, get: bool) -> String {
        (self.0.take)(r, body, get)
    }
}

/// Ask for something, and have the answer as soon as it begins to come.
pub fn open(net: &mut Net, url: &Url, headers: &[(String, String)]) -> Result<(Resource, Reader), String> {
    let slot: Arc<Mutex<Option<(Resource, Reader)>>> = Arc::default();
    let into = slot.clone();
    net.into = Some(Taker::new(
        |r| !matches!(r.status, 300..=399),
        move |r, body, _| {
            *into.lock().unwrap() = Some((r, body));
            String::new()
        },
    ));
    let got = net.request(url, "GET", headers, None);
    net.into = None;
    let mut r = got?;
    let came = slot.lock().unwrap().take();
    Ok(came.unwrap_or_else(|| {
        // It was here already, or no server was asked.
        let bytes = std::mem::take(&mut r.bytes);
        r.headers.retain(|h| !h.0.eq_ignore_ascii_case("content-encoding") && !h.0.eq_ignore_ascii_case("content-length"));
        r.headers.push(("content-length".into(), bytes.len().to_string()));
        (r, Box::new(Cursor::new(bytes)) as Reader)
    }))
}

fn header<'a>(r: &'a Resource, name: &str) -> &'a str {
    r.headers.iter().find(|h| h.0.eq_ignore_ascii_case(name)).map_or("", |h| h.1.trim())
}

/// What the server calls this very state of the file, if it is a name to go on from: a strong
/// `ETag`, or a time of its last change that is over, so that it cannot have changed again within it.
///
/// What was packed for the journey has no such name: a place in it is none in the file. `ureq`
/// unpacks some of it by itself and takes away the headers that say so, the length among them.
pub fn tag_of(r: &Resource) -> String {
    if header(r, "content-length").is_empty() || !header(r, "content-encoding").is_empty() {
        return String::new();
    }
    let tag = header(r, "etag");
    if !tag.is_empty() {
        return if tag.starts_with('"') { tag.to_string() } else { String::new() };
    }
    let changed = header(r, "last-modified");
    match (crate::cookies::parse_date(changed), crate::cookies::parse_date(header(r, "date"))) {
        (Some(c), Some(now)) if c < now => changed.to_string(),
        _ => String::new(),
    }
}

/// The parts of `bytes 5-9/10`: from where, and how much there is in all.
fn part(r: &Resource) -> Option<(u64, Option<u64>)> {
    let (range, all) = header(r, "content-range").strip_prefix("bytes")?.trim().split_once('/')?;
    let (from, to) = range.split_once('-')?;
    let (from, to): (u64, u64) = (from.trim().parse().ok()?, to.trim().parse().ok()?);
    let all = if all.trim() == "*" { None } else { Some(all.trim().parse().ok()?) };
    (from <= to && all.is_none_or(|a| to < a)).then_some((from, all))
}

/// Does this answer hold the rest of the very file there is `got` of?
pub fn goes_on(r: &Resource, e: &Entry) -> bool {
    let same = if e.tag.starts_with('"') { header(r, "etag") == e.tag } else { header(r, "last-modified") == e.tag && header(r, "etag").is_empty() };
    let encoded = header(r, "content-length").is_empty() || !matches!(header(r, "content-encoding").to_ascii_lowercase().as_str(), "" | "identity");
    r.status == 206 && same && !encoded && !e.tag.is_empty() && part(r).is_some_and(|(from, all)| from == e.got && (all.is_none() || e.size.is_none() || all == e.size))
}

/// The body of an answer, and what is known of its length.
pub struct Body {
    from: Reader,
    /// Its end is only to be seen by the connection closing, which a server may do rudely.
    open: bool,
}

impl Body {
    /// Unpacks what was packed for the journey. Answers how large the file is as well, if that is said.
    pub fn of(r: &Resource, reader: Reader) -> (Body, Option<u64>) {
        let encoding = header(r, "content-encoding").to_ascii_lowercase();
        let mut packed = false;
        let mut from = reader;
        for e in encoding.rsplit(',').map(str::trim) {
            from = match e {
                "gzip" | "x-gzip" => Box::new(flate2::read::MultiGzDecoder::new(from)),
                "zstd" => Box::new(crate::zstd::Unpack::new(from)),
                "br" => Box::new(brotli_decompressor::Decompressor::new(from, 16384)),
                "deflate" => Box::new(Deflated::Yet(from)),
                _ => continue,
            };
            packed = true;
        }
        let length = header(r, "content-length").parse().ok().filter(|_| header(r, "transfer-encoding").is_empty());
        let open = length.is_none() && !packed && header(r, "transfer-encoding").is_empty();
        (Body { from, open }, length.filter(|_| !packed))
    }
}

/// `deflate` is meant to have a wrapping of its own, and from some servers has none.
enum Deflated {
    Yet(Reader),
    Known(Reader),
}

impl Read for Deflated {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if let Deflated::Yet(r) = self {
            let mut head = Vec::new();
            r.by_ref().take(2).read_to_end(&mut head)?;
            let wrapped = matches!(head[..], [a, b] if a & 15 == 8 && (a as u32 * 256 + b as u32) % 31 == 0);
            let whole = Cursor::new(head).chain(std::mem::replace(r, Box::new(std::io::empty())));
            *self = Deflated::Known(if wrapped { Box::new(flate2::read::ZlibDecoder::new(whole)) } else { Box::new(flate2::read::DeflateDecoder::new(whole)) });
        }
        match self {
            Deflated::Known(r) => r.read(buf),
            Deflated::Yet(_) => Ok(0),
        }
    }
}

/// What the user wants of it.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Want {
    Go,
    Pause,
    Cancel,
    /// The window closes: it is left as it is.
    Leave,
}

/// Where the file goes once it is whole.
#[derive(Clone, PartialEq, Debug)]
pub enum Place {
    /// Beside the others, under a name that no file there has.
    Beside,
    /// The user is being asked.
    Asked,
    /// Where the user said, in place of what is there.
    At(PathBuf),
}

struct Live {
    e: Entry,
    want: Want,
    halt: Halt,
    place: Place,
    /// How fast it comes, in bytes a second: when that was last reckoned, and how much there was then.
    speed: f64,
    since: (Instant, u64),
    over: bool,
}

/// A file on its way.
pub struct Job {
    pub id: String,
    book: Arc<Book>,
    live: Mutex<Live>,
    turn: Condvar,
}

/// Why it came to an end before the file was whole.
enum End {
    Told(Want),
    Lost(String),
    Disk(String),
}

pub fn disk(e: &std::io::Error) -> String {
    match e.kind() {
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => "there is no room left on the disk".into(),
        ErrorKind::FileTooLarge => "the disk takes no file as large as that".into(),
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => "the folder may not be written to".into(),
        _ => e.to_string(),
    }
}

fn lost(e: &std::io::Error) -> String {
    match e.kind() {
        ErrorKind::TimedOut | ErrorKind::WouldBlock => "the server stopped sending".into(),
        _ => "the connection was lost".into(),
    }
}

/// Make the file that what comes is put in meanwhile.
fn meantime(dir: &Path, name: &str) -> std::io::Result<(PathBuf, File)> {
    std::fs::create_dir_all(dir)?;
    loop {
        let r = crate::hoard::random_name();
        let path = dir.join(format!("{name}.{}.part", r.get(..8).unwrap_or(&r)));
        match std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(&path) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            got => return got.map(|f| (path, f)),
        }
    }
}

/// Take a name in a folder that no file there has.
pub fn claim(dir: &Path, name: &str) -> std::io::Result<(PathBuf, File)> {
    std::fs::create_dir_all(dir)?;
    let (stem, ext) = match name.rfind('.').filter(|&i| i > 0) {
        Some(i) => (&name[..i], &name[i..]),
        None => (name, ""),
    };
    for n in 0..10_000 {
        let path = dir.join(if n == 0 { name.to_string() } else { format!("{stem} ({n}){ext}") });
        // Never over a file that is there: another download, or something of the user's.
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            got => return got.map(|f| (path, f)),
        }
    }
    Err(std::io::Error::other("too many files of that name"))
}

/// Move a file in place of another. Who looks through new files for what does harm may hold it for a moment.
fn change_places(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut left = 20;
    loop {
        match std::fs::rename(from, to) {
            Err(e) if cfg!(windows) && e.kind() == ErrorKind::PermissionDenied && left > 0 && !to.is_dir() => {
                left -= 1;
                std::thread::sleep(Duration::from_millis(50));
            }
            got => return got,
        }
    }
}

/// Is somebody writing to this file, in this window or another?
pub fn busy(temp: &Path) -> bool {
    File::open(temp).is_ok_and(|f| matches!(f.try_lock_shared(), Err(std::fs::TryLockError::WouldBlock)))
}

/// Begin to keep what comes.
pub fn begin(book: &Arc<Book>, mut e: Entry, place: Place, body: Body) -> Result<Arc<Job>, String> {
    let dir = book.folder().ok_or("There is no Downloads folder to keep the file in")?;
    let made = meantime(&dir, &e.name).map_err(|x| format!("{}: {}", dir.display(), disk(&x)))?;
    e.path = dir.join(&e.name);
    Ok(Job::start(book, e, place, Some(body), made))
}

/// Go on with one of the list that is not under way.
pub fn again(book: &Arc<Book>, mut e: Entry) -> Result<Arc<Job>, String> {
    let there = e.temp.as_ref().and_then(|t| Some((t.clone(), std::fs::OpenOptions::new().read(true).write(true).open(t).ok()?)));
    let made = match there {
        Some((t, f)) => {
            e.got = f.metadata().map_or(0, |m| m.len());
            (t, f)
        }
        None => {
            let dir = book.folder().ok_or("There is no Downloads folder to keep the file in")?;
            e.got = 0;
            e.path = dir.join(&e.name);
            meantime(&dir, &e.name).map_err(|x| format!("{}: {}", dir.display(), disk(&x)))?
        }
    };
    Ok(Job::start(book, e, Place::Beside, None, made))
}

impl Job {
    fn start(book: &Arc<Book>, mut e: Entry, place: Place, body: Option<Body>, (temp, file): (PathBuf, File)) -> Arc<Job> {
        let _ = file.try_lock();
        (e.temp, e.state, e.why) = (Some(temp), State::Going, String::new());
        book.note(&e);
        let since = (Instant::now(), e.got);
        let job = Arc::new(Job { id: e.id.clone(), book: book.clone(), live: Mutex::new(Live { e, want: Want::Go, halt: Halt::default(), place, speed: 0.0, since, over: false }), turn: Condvar::new() });
        book.jobs.lock().unwrap().push(job.clone());
        let own = job.clone();
        let spawned = std::thread::Builder::new().name("download".into()).stack_size(8 << 20).spawn(move || own.work(file, body));
        if let Err(x) = spawned {
            job.end(State::Cut, x.to_string());
        }
        job
    }

    fn live(&self) -> MutexGuard<'_, Live> {
        self.live.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// As it is now, with how fast it comes.
    pub fn now(&self) -> (Entry, f64) {
        let l = self.live();
        // One that has stood still for a while is not as fast as it was.
        let still = l.since.0.elapsed().as_secs_f64();
        (l.e.clone(), if still > 2.0 { l.speed / still } else { l.speed })
    }

    fn told(&self, want: Want) {
        let mut l = self.live();
        if l.over || l.want == Want::Leave || l.want == Want::Cancel {
            return;
        }
        l.want = want;
        if matches!(want, Want::Cancel | Want::Leave) {
            l.halt.cancel(Why::Gone);
        }
        if l.e.running() {
            l.e.state = if want == Want::Pause { State::Paused } else { State::Going };
        }
        l.since = (Instant::now(), l.e.got);
        l.speed = 0.0;
        let e = l.e.clone();
        drop(l);
        if matches!(want, Want::Go | Want::Pause) {
            self.book.note(&e);
        }
        self.turn.notify_all();
    }

    pub fn pause(&self) {
        self.told(Want::Pause);
    }

    pub fn go(&self) {
        self.told(Want::Go);
    }

    pub fn cancel(&self) {
        self.told(Want::Cancel);
    }

    pub fn leave(&self) {
        self.told(Want::Leave);
    }

    /// The user said where the file is to be.
    pub fn put(&self, at: Place) {
        let mut l = self.live();
        if let Place::At(p) = &at {
            l.e.path = p.clone();
            l.e.name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        }
        l.place = at;
        drop(l);
        self.turn.notify_all();
    }

    /// Wait until it is over, one way or another.
    pub fn wait(&self) -> Entry {
        let mut l = self.live();
        while !l.over {
            l = self.turn.wait(l).unwrap_or_else(|e| e.into_inner());
        }
        l.e.clone()
    }

    fn end(&self, state: State, why: String) {
        let mut l = self.live();
        (l.e.state, l.e.why) = (state, why);
        if matches!(state, State::Done | State::Cancelled) {
            l.e.temp = None;
        }
        let e = l.e.clone();
        drop(l);
        self.book.note(&e);
        // It is on the list before it is off this one.
        self.book.jobs.lock().unwrap().retain(|j| j.id != self.id);
        match state {
            State::Done => self.book.say(match self.live().place {
                Place::At(_) => format!("{} is saved in {}", e.name, e.path.parent().unwrap_or(&e.path).display()),
                _ => format!("{} is kept in Downloads (Ctrl+J)", e.name),
            }),
            State::Cut if !e.why.starts_with("Swish") => self.book.say(format!("{} did not come whole: {} (Ctrl+J)", e.name, e.why)),
            _ => {}
        }
        self.live().over = true;
        self.turn.notify_all();
    }

    fn work(&self, mut file: File, mut body: Option<Body>) {
        let temp = self.live().e.temp.clone().unwrap_or_default();
        let (mut vain, mut all) = (0, 0);
        let end = loop {
            let had = self.live().e.got;
            let whole = |l: &Live| l.e.size.is_some_and(|s| s > 0 && s == l.e.got);
            let halt = self.live().halt.clone();
            let got = match body.take() {
                Some(b) => Ok(b),
                // All of it had come before, and only its name was missing.
                None if whole(&self.live()) => break None,
                None => crate::halt::under(Some(halt.clone()), || self.ask(&mut file)),
            };
            let over = match got {
                Ok(b) => match crate::halt::under(Some(halt), || crate::halt::patient(crate::halt::Patience::Each(SILENCE), || self.pour(b, &mut file))) {
                    Ok(()) => break None,
                    Err(e) => e,
                },
                Err(e) => e,
            };
            let told = self.live().want;
            let why = match over {
                _ if matches!(told, Want::Cancel | Want::Leave) => break Some(End::Told(told)),
                End::Lost(why) => why,
                other => break Some(other),
            };
            let (e, want) = (self.live().e.clone(), told);
            vain = if e.got > had { 1 } else { vain + 1 };
            all += 1;
            // Without a name for the state of the file there is nothing to go on from.
            if e.tag.is_empty() || e.url.is_none() || e.got == 0 || vain > TRIES || all > ALL_TRIES {
                break Some(End::Lost(why));
            }
            if want == Want::Go {
                let l = self.live();
                let _ = self.turn.wait_timeout_while(l, WAIT * (1 << (vain - 1)), |l| l.want == Want::Go);
            }
            if let Err(want) = self.may_go() {
                break Some(End::Told(want));
            }
        };
        match end {
            None => match self.land(file, &temp) {
                Ok(()) => self.end(State::Done, String::new()),
                Err(End::Told(Want::Leave)) => self.left(&temp),
                Err(End::Told(_)) => self.thrown(&temp),
                Err(End::Lost(why) | End::Disk(why)) => self.end(State::Cut, why),
            },
            Some(End::Told(Want::Leave)) => {
                drop(file);
                self.left(&temp);
            }
            Some(End::Told(_)) => {
                drop(file);
                self.thrown(&temp);
            }
            Some(End::Lost(why) | End::Disk(why)) => {
                drop(file);
                self.end(State::Cut, why);
            }
        }
    }

    fn thrown(&self, temp: &Path) {
        let _ = std::fs::remove_file(temp);
        self.end(State::Cancelled, String::new());
    }

    /// The window closes. What a private one was fetching is not to be found later.
    fn left(&self, temp: &Path) {
        if self.book.private() {
            return self.thrown(temp);
        }
        self.end(State::Cut, super::CLOSED.into());
    }

    /// Wait for as long as the user has it paused.
    fn may_go(&self) -> Result<(), Want> {
        let mut l = self.live();
        while l.want == Want::Pause {
            l = self.turn.wait(l).unwrap_or_else(|e| e.into_inner());
        }
        if l.want == Want::Go { Ok(()) } else { Err(l.want) }
    }

    /// Write what comes, until there is no more.
    fn pour(&self, mut body: Body, file: &mut File) -> Result<(), End> {
        let mut buf = vec![0u8; 64 << 10];
        loop {
            self.may_go().map_err(End::Told)?;
            let n = match body.from.read(&mut buf) {
                Ok(n) => n,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                // (The other way to end too soon is in the middle of what was packed.)
                Err(e) if body.open && e.kind() == ErrorKind::UnexpectedEof && e.to_string().contains("close_notify") => 0,
                Err(e) => return Err(End::Lost(lost(&e))),
            };
            if n == 0 {
                let mut l = self.live();
                let short = l.e.size.is_some_and(|s| s > l.e.got);
                if !short {
                    l.e.size = Some(l.e.got);
                }
                return if short { Err(End::Lost("the connection was lost".into())) } else { Ok(()) };
            }
            let full = || std::io::Error::from(ErrorKind::StorageFull);
            #[cfg(test)]
            let room = self.book.room.lock().unwrap().is_none_or(|r| self.live().e.got + n as u64 <= r);
            #[cfg(not(test))]
            let room = true;
            let wrote = if room { file.write_all(&buf[..n]) } else { Err(full()) };
            let mut l = self.live();
            if let Err(e) = wrote {
                // Of what did not fit, a part may be there.
                let _ = file.set_len(l.e.got);
                return Err(End::Disk(disk(&e)));
            }
            l.e.got += n as u64;
            let past = l.since.0.elapsed().as_secs_f64();
            if past >= 0.5 {
                let now = (l.e.got - l.since.1) as f64 / past;
                l.speed = if l.speed == 0.0 { now } else { l.speed * 0.6 + now * 0.4 };
                l.since = (Instant::now(), l.e.got);
            }
        }
    }

    /// Ask for the rest, or for all of it if there is no going on.
    fn ask(&self, file: &mut File) -> Result<Body, End> {
        let e = self.live().e.clone();
        let Some(url) = e.url.clone() else { return Err(End::Disk("it can only be asked for on its page again".into())) };
        let ask = |more: &[(&str, String)]| {
            let mut headers = vec![("Accept-Encoding".to_string(), "identity".to_string())];
            headers.extend(more.iter().map(|(n, v)| (n.to_string(), v.clone())));
            let mut net = Net { sender: e.page.clone(), ..Net::default() };
            open(&mut net, &url, &headers).map_err(End::Lost)
        };
        // (That the server turns it down is nothing that passes by itself.)
        let refused = |status: u16| End::Disk(format!("the server answered {status}"));
        if e.got > 0 && !e.tag.is_empty() {
            let (r, body) = ask(&[("Range", format!("bytes={}-", e.got)), ("If-Range", e.tag.clone())])?;
            if goes_on(&r, &e) {
                file.set_len(e.got).and_then(|_| file.seek(SeekFrom::Start(e.got))).map_err(|x| End::Disk(disk(&x)))?;
                let mut l = self.live();
                l.e.size = l.e.size.or(part(&r).and_then(|p| p.1));
                return Ok(Body { from: body, open: false });
            }
            match r.status {
                206 | 416 => {}
                200..=299 => return self.afresh(file, r, body),
                s => return Err(refused(s)),
            }
        }
        let (r, body) = ask(&[])?;
        match r.status {
            206 => Err(refused(206)),
            200..=299 => self.afresh(file, r, body),
            s => Err(refused(s)),
        }
    }

    /// What comes is the whole file, from its beginning.
    fn afresh(&self, file: &mut File, r: Resource, body: Reader) -> Result<Body, End> {
        file.set_len(0).and_then(|_| file.seek(SeekFrom::Start(0))).map_err(|x| End::Disk(disk(&x)))?;
        let mut l = self.live();
        let (body, size) = Body::of(&r, body);
        (l.e.got, l.e.size) = (0, size);
        l.e.tag = tag_of(&r);
        l.since = (Instant::now(), 0);
        let e = l.e.clone();
        drop(l);
        self.book.note(&e);
        Ok(body)
    }

    /// The file is whole: give it its name, as soon as that is known.
    fn land(&self, mut file: File, temp: &Path) -> Result<(), End> {
        let failed = |x: std::io::Error| End::Disk(disk(&x));
        file.flush().map_err(failed)?;
        let mut l = self.live();
        while l.place == Place::Asked && matches!(l.want, Want::Go | Want::Pause) {
            l = self.turn.wait(l).unwrap_or_else(|e| e.into_inner());
        }
        let want = l.want;
        let (e, place) = (l.e.clone(), l.place.clone());
        drop(l);
        // Nothing else can be written to it while it is held, not even its mark.
        drop(file);
        if matches!(want, Want::Cancel | Want::Leave) {
            return Err(End::Told(want));
        }
        let from = Url::parse(&e.from).ok().or(e.url.clone());
        if let Some(from) = from {
            super::mark::mark(temp, &from, e.page.as_ref(), self.book.private());
        }
        let path = match place {
            Place::At(path) => {
                if change_places(temp, &path).is_err() {
                    // Another disk: it is whole there, too, before it takes the place of what is there.
                    let dir = path.parent().unwrap_or(&path);
                    let (near, _) = meantime(dir, &names::safe(&e.name)).map_err(failed)?;
                    let moved = std::fs::copy(temp, &near).and_then(|_| change_places(&near, &path));
                    if let Err(x) = moved {
                        let _ = std::fs::remove_file(&near);
                        return Err(failed(x));
                    }
                    let _ = std::fs::remove_file(temp);
                }
                path
            }
            _ => {
                let dir = e.path.parent().unwrap_or(Path::new("."));
                // The name is taken first, by an empty file, whose place this one then has.
                let (path, _) = claim(dir, &e.name).map_err(failed)?;
                if let Err(x) = change_places(temp, &path) {
                    let _ = std::fs::remove_file(&path);
                    return Err(failed(x));
                }
                path
            }
        };
        let mut l = self.live();
        l.e.name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        l.e.path = path;
        Ok(())
    }
}
