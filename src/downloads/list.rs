//! The list of what was fetched to be kept: in the profile folder, where every window reads and
//! writes it, or in memory for a private window, with which it is gone.
use super::run::Job;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use url::Url;

/// No more downloads are remembered than this.
const MOST: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum State {
    #[default]
    Done,
    Going,
    Paused,
    /// It ended before the file was whole; `why` says what happened.
    Cut,
    Cancelled,
    /// A page wanted it unasked, and it was not fetched.
    Held,
}

const STATES: [(State, &str); 6] = [(State::Done, "done"), (State::Going, "going"), (State::Paused, "paused"), (State::Cut, "cut"), (State::Cancelled, "cancelled"), (State::Held, "held")];

impl State {
    pub fn name(self) -> &'static str {
        STATES.iter().find(|s| s.0 == self).map_or("done", |s| s.1)
    }
}

/// One file of the list.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Entry {
    pub id: String,
    pub name: String,
    /// Where it is, or is to be.
    pub path: PathBuf,
    pub from: String,
    /// Seconds since 1970.
    pub at: i64,
    /// How large it is, if that is known, and how much of it is there.
    pub size: Option<u64>,
    pub got: u64,
    pub state: State,
    pub why: String,
    /// The file that what has come is in meanwhile.
    pub temp: Option<PathBuf>,
    /// Where it can be asked for again, and the page that it was asked for from.
    pub url: Option<Url>,
    pub page: Option<Url>,
    /// What the server named this state of the file by, if that is good enough to go on from.
    pub tag: String,
}

/// An address as it is written down: without the name and password in it, and not for ever long.
pub fn plain(u: &Url) -> Url {
    let mut u = u.clone();
    let _ = u.set_username("");
    let _ = u.set_password(None);
    u
}

impl Entry {
    fn json(&self) -> Value {
        let mut v = json!({ "id": self.id, "name": self.name, "path": self.path.to_string_lossy(), "from": self.from, "at": self.at, "size": self.size.unwrap_or(self.got) });
        let text = |u: &Option<Url>| u.as_ref().filter(|u| matches!(u.scheme(), "http" | "https")).map(|u| plain(u).to_string());
        if let Some(u) = text(&self.url) {
            v["url"] = json!(u);
        }
        if let Some(u) = text(&self.page) {
            v["page"] = json!(u);
        }
        if self.state != State::Done {
            v["state"] = json!(self.state.name());
            v["got"] = json!(self.got);
            v["known"] = json!(self.size.is_some());
            v["why"] = json!(self.why);
            v["tag"] = json!(self.tag);
            v["temp"] = json!(self.temp.as_ref().map(|t| t.to_string_lossy()));
        }
        v
    }

    fn read(v: &Value) -> Entry {
        let text = |k: &str| v[k].as_str().unwrap_or("").to_string();
        let url = |k: &str| v[k].as_str().and_then(|u| Url::parse(u).ok());
        let state = v["state"].as_str().and_then(|n| STATES.iter().find(|s| s.1 == n)).map_or(State::Done, |s| s.0);
        let size = v["size"].as_u64().unwrap_or(0);
        let (path, at) = (text("path"), v["at"].as_i64().unwrap_or(0));
        // Those written down before they had numbers get one that stays the same.
        let id = Some(text("id")).filter(|i| !i.is_empty()).unwrap_or_else(|| {
            let h = path.bytes().chain(at.to_le_bytes()).fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
            format!("{h:x}")
        });
        Entry {
            id,
            name: text("name"),
            path: PathBuf::from(path),
            from: text("from"),
            at,
            size: (state == State::Done || v["known"] == json!(true)).then_some(size),
            got: if state == State::Done { size } else { v["got"].as_u64().unwrap_or(0) },
            state,
            why: text("why"),
            temp: v["temp"].as_str().map(PathBuf::from),
            url: url("url"),
            page: url("page"),
            tag: text("tag"),
        }
    }

    pub fn running(&self) -> bool {
        matches!(self.state, State::Going | State::Paused)
    }

    /// Throw away what has come of a file that did not come whole.
    pub fn scrap(&self) {
        if let Some(t) = self.temp.as_ref().filter(|_| self.state != State::Done) {
            let _ = std::fs::remove_file(t);
        }
    }
}

/// How files are kept, as the user has it.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct How {
    /// Ask where, for every file.
    pub ask: bool,
    /// Another folder than the system's own for downloads.
    pub folder: Option<PathBuf>,
}

type Teller = Box<dyn Fn(String) + Send>;

/// Which pages had files fetched since the user last asked one of them for something, how many,
/// and those that may fetch what they like.
#[derive(Default)]
pub struct Turns {
    count: std::collections::HashMap<String, u32>,
    free: std::collections::HashSet<String>,
}

/// What this window knows of downloads.
#[derive(Default)]
pub struct Book {
    /// The list, where there is no file for it.
    text: Mutex<String>,
    /// The choices of a private window, which are not written down.
    how: Mutex<Option<How>>,
    /// Those under way here.
    pub jobs: Mutex<Vec<Arc<Job>>>,
    tell: Mutex<Option<Teller>>,
    turns: Mutex<Turns>,
    /// What pages made and would have kept, unasked: number, and the bytes.
    pub held: Mutex<Vec<(String, Vec<u8>)>>,
    /// Tests have a folder of their own, a disk of no more than so many bytes, and an answer to
    /// where a file is to be put.
    #[cfg(test)]
    pub dir: Mutex<Option<PathBuf>>,
    #[cfg(test)]
    pub room: Mutex<Option<u64>>,
    #[cfg(test)]
    pub answer: Mutex<Option<Option<PathBuf>>>,
    #[cfg(test)]
    pub secret: std::sync::atomic::AtomicBool,
}

#[cfg(test)]
thread_local!(static BOOK: std::cell::RefCell<Arc<Book>> = Default::default());

/// The book of this window. Tests have one each, which the threads of their pages share.
pub fn book() -> Arc<Book> {
    #[cfg(test)]
    return BOOK.with(|b| b.borrow().clone());
    #[cfg(not(test))]
    {
        static BOOK: std::sync::OnceLock<Arc<Book>> = std::sync::OnceLock::new();
        BOOK.get_or_init(Default::default).clone()
    }
}

#[cfg(test)]
pub fn share(b: Arc<Book>) {
    BOOK.with(|k| *k.borrow_mut() = b);
}

/// The folder the list and the choices are in, if they are written down.
fn place() -> Option<PathBuf> {
    if cfg!(test) { None } else { crate::ext::data_dir() }
}

/// Write a file so that whoever reads it finds the old text or the new.
fn write(path: &Path, text: &str) -> std::io::Result<()> {
    let new = path.with_extension(format!("{}.new", std::process::id()));
    std::fs::write(&new, text)?;
    std::fs::rename(&new, path).inspect_err(|_| drop(std::fs::remove_file(&new)))
}

pub(super) fn entries(text: &str) -> Vec<Entry> {
    let v: Value = serde_json::from_str(text).unwrap_or(Value::Null);
    v.as_array().map(|a| a.iter().map(Entry::read).collect()).unwrap_or_default()
}

impl Book {
    pub fn private(&self) -> bool {
        #[cfg(test)]
        if self.secret.load(std::sync::atomic::Ordering::Relaxed) {
            return true;
        }
        crate::ext::private()
    }

    /// The list as it is written down.
    pub fn read(&self) -> Vec<Entry> {
        match place() {
            Some(dir) => entries(&std::fs::read_to_string(dir.join("downloads.json")).unwrap_or_default()),
            None => entries(&self.text.lock().unwrap()),
        }
    }

    /// Change the list. Other windows do so too, one at a time.
    pub fn edit<R>(&self, f: impl FnOnce(&mut Vec<Entry>) -> R) -> R {
        let mut held = self.text.lock().unwrap();
        let dir = place();
        let lock = dir.as_ref().and_then(|d| {
            let _ = std::fs::create_dir_all(d);
            let l = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(d.join("downloads.lock")).ok()?;
            l.lock().ok().map(|_| l)
        });
        let text = match &dir {
            Some(d) => std::fs::read_to_string(d.join("downloads.json")).unwrap_or_default(),
            None => std::mem::take(&mut *held),
        };
        let mut all = entries(&text);
        let out = f(&mut all);
        // The oldest go, but not those that are on their way.
        while all.len() > MOST {
            let Some(i) = all.iter().position(|e| !e.running()) else { break };
            all.remove(i).scrap();
        }
        let new = Value::Array(all.iter().map(Entry::json).collect()).to_string();
        match &dir {
            Some(d) => drop(write(&d.join("downloads.json"), &new)),
            None => *held = new,
        }
        drop(lock);
        out
    }

    /// Write one down, in place of what was there under its number.
    pub fn note(&self, e: &Entry) {
        self.edit(|all| match all.iter_mut().find(|o| o.id == e.id) {
            Some(o) => *o = e.clone(),
            None => all.push(e.clone()),
        });
    }

    pub fn how(&self) -> How {
        if let Some(h) = self.how.lock().unwrap().clone() {
            return h;
        }
        let text = if cfg!(test) { None } else { crate::ext::profile_dir() }.and_then(|d| std::fs::read_to_string(d.join("downloads-how.json")).ok());
        let v: Value = text.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
        How { ask: v["ask"] == json!(true), folder: v["folder"].as_str().map(PathBuf::from).filter(|f| f.is_absolute()) }
    }

    pub fn set_how(&self, h: How) {
        match place() {
            Some(d) => {
                let _ = std::fs::create_dir_all(&d);
                let _ = write(&d.join("downloads-how.json"), &json!({ "ask": h.ask, "folder": h.folder }).to_string());
            }
            None => *self.how.lock().unwrap() = Some(h),
        }
    }

    /// Where files are kept: `SWISH_DOWNLOADS`, the folder the user chose, or the system's own.
    pub fn folder(&self) -> Option<PathBuf> {
        #[cfg(test)]
        if let Some(d) = self.dir.lock().unwrap().clone() {
            return Some(self.how().folder.unwrap_or(d));
        }
        // And never among the user's own files.
        #[cfg(test)]
        return Some(std::env::temp_dir().join("swish-test-downloads"));
        #[cfg(not(test))]
        let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
        #[cfg(not(test))]
        env("SWISH_DOWNLOADS").or_else(|| self.how().folder).or_else(|| Some(env(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?.join("Downloads")))
    }

    /// Have what becomes of downloads told.
    pub fn listen(&self, f: impl Fn(String) + Send + 'static) {
        *self.tell.lock().unwrap() = Some(Box::new(f));
    }

    /// Is there a window, with somebody to ask?
    pub fn heard(&self) -> bool {
        self.tell.lock().unwrap().is_some()
    }

    pub fn say(&self, text: String) {
        if let Some(t) = &*self.tell.lock().unwrap() {
            t(text);
        }
    }

    /// May a page have a file fetched? One for each time the user does something on it, and one
    /// that it thinks of by itself. Answers how many are too many.
    pub fn over(&self, page: &Url, asked: bool) -> u32 {
        let key = page.origin().ascii_serialization();
        let mut t = self.turns.lock().unwrap();
        if t.free.contains(&key) {
            return 0;
        }
        let n = t.count.entry(key).or_default();
        *n = if asked { 1 } else { *n + 1 };
        *n - 1
    }

    /// The user went to this site without being led there.
    pub fn afresh(&self, to: &Url) {
        self.turns.lock().unwrap().count.remove(&to.origin().ascii_serialization());
    }

    /// The user lets this site fetch what it likes, for as long as the window is open.
    pub fn free(&self, page: &Url) {
        self.turns.lock().unwrap().free.insert(page.origin().ascii_serialization());
    }

    pub fn job(&self, id: &str) -> Option<Arc<Job>> {
        self.jobs.lock().unwrap().iter().find(|j| j.id == id).cloned()
    }
}
