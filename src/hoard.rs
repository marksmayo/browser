//! The Cache API (Service Workers, 5): responses that a site keeps for itself, by the request they
//! answer. The objects scripts see are in `service.js`.
//!
//! Each origin has caches by name, each cache its entries in the order they were put in. An entry
//! is a file of its own: a line that says what it is, and the body. The lines are read when a cache
//! is first opened, a body when it is asked for. A private session keeps everything in memory.

use crate::map::HashMap;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::{BufRead, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

/// How much one origin may keep: its caches, databases and the rest together.
pub const QUOTA: u64 = 2 << 30;

pub type Headers = Vec<(String, String)>;

/// A request and the response to it, without the body.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Entry {
    pub url: String,
    pub method: String,
    pub asked: Headers,
    pub status: u16,
    pub status_text: String,
    /// The type of the response ("basic", "cors", "default", "opaque"), and where it came from.
    pub kind: String,
    pub from: String,
    pub redirected: bool,
    pub headers: Headers,
}

impl Entry {
    /// As it is written to the disk and told to scripts.
    pub fn json(&self) -> serde_json::Value {
        serde_json::json!([self.url, self.method, self.asked, self.status, self.status_text, self.kind, self.from, self.redirected, self.headers])
    }

    pub fn from_json(v: &serde_json::Value) -> Option<Entry> {
        let text = |i: usize| v[i].as_str().map(str::to_string);
        let list = |i: usize| serde_json::from_value::<Headers>(v[i].clone()).ok();
        Some(Entry { url: text(0)?, method: text(1)?, asked: list(2)?, status: v[3].as_u64()? as u16, status_text: text(4)?, kind: text(5)?, from: text(6)?, redirected: v[7].as_bool()?, headers: list(8)? })
    }
}

#[derive(Clone)]
enum Body {
    Here(Arc<[u8]>),
    /// In a file, from this byte on.
    There(PathBuf, u64),
}

struct Kept {
    entry: Entry,
    body: Body,
    size: u64,
}

struct Cache {
    key: String,
    /// Where its entries are, if they are kept on disk.
    dir: Option<PathBuf>,
    entries: BTreeMap<u64, Kept>,
    /// The entries for each address, without its query.
    by: HashMap<String, Vec<u64>>,
    next: u64,
    /// No name leads to it any more: it goes when those who have it open do.
    doomed: bool,
    held: usize,
}

/// The caches of an origin: their names in the order they were made, their folders, and their numbers once read.
#[derive(Default)]
struct Shelf {
    names: Vec<(String, String, Option<u64>)>,
}

#[derive(Default)]
struct All {
    shelves: HashMap<String, Shelf>,
    caches: HashMap<u64, Cache>,
    last: u64,
}

static ALL: LazyLock<Mutex<All>> = LazyLock::new(Mutex::default);

fn all() -> MutexGuard<'static, All> {
    ALL.lock().unwrap_or_else(|e| e.into_inner())
}

/// What a request is looked for with.
#[derive(Default, Clone, Copy)]
pub struct Loosely {
    pub ignore_search: bool,
    pub ignore_method: bool,
    pub ignore_vary: bool,
}

/// The caches this thread's page has open, let go of when it goes away.
#[derive(Default)]
struct Mine(Vec<u64>);

impl Drop for Mine {
    fn drop(&mut self) {
        if self.0.is_empty() {
            return;
        }
        let mut a = all();
        for id in self.0.drain(..) {
            let gone = a.caches.get_mut(&id).is_some_and(|c| {
                c.held -= 1;
                c.held == 0 && c.doomed
            });
            if gone {
                a.caches.remove(&id).iter().for_each(Cache::wipe);
            }
        }
    }
}

thread_local! {
    static MINE: RefCell<Mine> = RefCell::default();
}

pub fn new_page() {
    let old = MINE.with(|m| std::mem::take(&mut *m.borrow_mut()));
    drop(old);
}

/// A name for a file that says nothing of what it is named after.
pub fn digest(of: &str) -> String {
    ring::digest::digest(&ring::digest::SHA256, of.as_bytes()).as_ref()[..16].iter().map(|b| format!("{b:02x}")).collect()
}

pub fn random_name() -> String {
    let mut b = [0u8; 12];
    let _ = ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut b);
    b.iter().map(|b| format!("{b:02x}")).collect()
}

/// Write a file so that it is either as it was or as it is to be.
pub fn write_whole(path: &Path, parts: &[&[u8]]) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let part = path.with_extension(format!("{}-part", random_name()));
    let done = std::fs::File::create(&part).and_then(|mut f| parts.iter().try_for_each(|p| f.write_all(p))).and_then(|_| std::fs::rename(&part, path));
    if done.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    done
}

fn folder(key: &str) -> Option<PathBuf> {
    Some(crate::service::home_of(key)?.join("caches").join(digest(key)))
}

fn bare(url: &str) -> &str {
    url.split(['?', '#']).next().unwrap_or(url)
}

fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers.iter().find(|h| h.0.eq_ignore_ascii_case(name)).map(|h| h.1.trim())
}

/// Does an entry answer a request? (Service Workers, "request matches cached item")
fn fits(e: &Entry, url: &str, method: &str, asked: &[(String, String)], how: Loosely) -> bool {
    if !how.ignore_method && method != "GET" {
        return false;
    }
    let cut = |u: &str| if how.ignore_search { bare(u).to_string() } else { u.split('#').next().unwrap_or(u).to_string() };
    if cut(url) != cut(&e.url) {
        return false;
    }
    // Of what another origin said, how it varies is not for the site to know.
    if how.ignore_vary || e.kind.starts_with("opaque") {
        return true;
    }
    header(&e.headers, "vary").unwrap_or("").split(',').map(str::trim).filter(|v| !v.is_empty()).all(|v| v != "*" && header(asked, v) == header(&e.asked, v))
}

/// What an entry counts for. How large a response of another origin is, is not for the site to
/// find out: such a one counts as so many blocks.
fn weight(e: &Entry, body: u64) -> u64 {
    let own = (e.url.len() + e.from.len()) as u64 + e.headers.iter().chain(&e.asked).map(|h| (h.0.len() + h.1.len()) as u64).sum::<u64>();
    const BLOCK: u64 = 256 << 10;
    if e.kind.starts_with("opaque") { (body / BLOCK + 1) * BLOCK } else { body + own }
}

impl Cache {
    fn wipe(&self) {
        if let Some(d) = &self.dir {
            let _ = std::fs::remove_dir_all(d);
            // The folder of the origin goes with its last cache.
            let _ = d.parent().map(std::fs::remove_dir);
        }
    }

    fn read(&mut self) {
        let Some(dir) = self.dir.clone() else { return };
        let mut found: Vec<(u64, PathBuf)> = std::fs::read_dir(&dir).into_iter().flatten().flatten().filter_map(|f| {
            let path = f.path();
            (path.extension()? == "entry").then_some(())?;
            Some((path.file_stem()?.to_str()?.parse().ok()?, path))
        }).collect();
        found.sort();
        for (n, path) in found {
            let read = || -> Option<Kept> {
                let f = std::fs::File::open(&path).ok()?;
                let size = f.metadata().ok()?.len();
                let mut line = Vec::new();
                let head = std::io::BufReader::new(f).read_until(b'\n', &mut line).ok()? as u64;
                let entry = Entry::from_json(&serde_json::from_slice(&line).ok()?)?;
                Some(Kept { size: weight(&entry, size - head), entry, body: Body::There(path.clone(), head) })
            };
            self.next = self.next.max(n + 1);
            if let Some(k) = read() {
                self.by.entry(bare(&k.entry.url).to_string()).or_default().push(n);
                self.entries.insert(n, k);
            }
        }
    }

    fn drop_entry(&mut self, n: u64) {
        let Some(k) = self.entries.remove(&n) else { return };
        if let Some(l) = self.by.get_mut(bare(&k.entry.url)) {
            l.retain(|&x| x != n);
        }
        if let Body::There(p, _) = k.body {
            let _ = std::fs::remove_file(p);
        }
    }

    fn find(&self, url: &str, method: &str, asked: &[(String, String)], how: Loosely) -> Vec<u64> {
        let Some(l) = self.by.get(bare(url)) else { return Vec::new() };
        l.iter().copied().filter(|n| self.entries.get(n).is_some_and(|k| fits(&k.entry, url, method, asked, how))).collect()
    }
}

impl All {
    fn shelf(&mut self, key: &str) -> &mut Shelf {
        self.shelves.entry(key.to_string()).or_insert_with(|| {
            let read = || -> Option<Shelf> {
                let dir = folder(key)?;
                let v: Vec<(String, String)> = serde_json::from_slice(&std::fs::read(dir.join("names.json")).ok()?).ok()?;
                // What no name leads to was deleted while somebody still had it open.
                for f in std::fs::read_dir(&dir).into_iter().flatten().flatten().filter(|f| f.path().is_dir()) {
                    if !v.iter().any(|n| f.file_name().to_str() == Some(&n.1)) {
                        let _ = std::fs::remove_dir_all(f.path());
                    }
                }
                Some(Shelf { names: v.into_iter().map(|(n, d)| (n, d, None)).collect() })
            };
            read().unwrap_or_default()
        })
    }

    fn write_names(&mut self, key: &str) {
        let list: Vec<(String, String)> = self.shelf(key).names.iter().map(|n| (n.0.clone(), n.1.clone())).collect();
        let Some(dir) = folder(key) else { return };
        if list.is_empty() {
            let _ = std::fs::remove_file(dir.join("names.json"));
            let _ = std::fs::remove_dir(dir);
        } else if let Ok(t) = serde_json::to_vec(&list) {
            let _ = write_whole(&dir.join("names.json"), &[&t]);
        }
    }

    /// The number of the cache of this name, read if it has not been.
    fn number(&mut self, key: &str, name: &str) -> Option<u64> {
        let at = self.shelf(key).names.iter().position(|n| n.0 == name)?;
        let (_, dir, known) = self.shelf(key).names[at].clone();
        if known.is_some() {
            return known;
        }
        let mut c = Cache { key: key.to_string(), dir: folder(key).map(|f| f.join(dir)), entries: BTreeMap::new(), by: HashMap::default(), next: 1, doomed: false, held: 0 };
        c.read();
        self.last += 1;
        let id = self.last;
        self.caches.insert(id, c);
        self.shelf(key).names[at].2 = Some(id);
        Some(id)
    }
}

/// Open the cache of this name, making it if there is none. Answers its number.
pub fn open(key: &str, name: &str) -> u64 {
    let mut a = all();
    if !a.shelf(key).names.iter().any(|n| n.0 == name) {
        a.shelf(key).names.push((name.to_string(), random_name(), None));
        a.write_names(key);
    }
    let id = a.number(key, name).unwrap_or(0);
    if let Some(c) = a.caches.get_mut(&id) {
        c.held += 1;
        MINE.with(|m| m.borrow_mut().0.push(id));
    }
    id
}

pub fn names(key: &str) -> Vec<String> {
    all().shelf(key).names.iter().map(|n| n.0.clone()).collect()
}

/// Delete the cache of this name. Whoever has it open keeps what is in it until they are done.
pub fn delete(key: &str, name: &str) -> bool {
    let mut a = all();
    let Some(id) = a.number(key, name) else { return false };
    a.shelf(key).names.retain(|n| n.0 != name);
    a.write_names(key);
    if a.caches.get_mut(&id).is_some_and(|c| {
        c.doomed = true;
        c.held == 0
    }) {
        a.caches.remove(&id).iter().for_each(Cache::wipe);
    }
    true
}

/// The entries of a cache that answer a request, or all of them, oldest first, each with its number.
/// A cache is only for the origin it is of.
pub fn find(key: &str, id: u64, what: Option<(&str, &str, &[(String, String)])>, how: Loosely) -> Vec<(u64, Entry)> {
    let a = all();
    let Some(c) = a.caches.get(&id).filter(|c| c.key == key) else { return Vec::new() };
    match what {
        Some((url, method, asked)) => c.find(url, method, asked, how).into_iter().map(|n| (n, c.entries[&n].entry.clone())).collect(),
        None => c.entries.iter().map(|(n, k)| (*n, k.entry.clone())).collect(),
    }
}

/// The first entry that answers a request in any cache of an origin, or in the one of this name.
pub fn find_any(key: &str, name: Option<&str>, url: &str, method: &str, asked: &[(String, String)], how: Loosely) -> Option<(u64, u64, Entry)> {
    let mut a = all();
    let names: Vec<String> = a.shelf(key).names.iter().map(|n| n.0.clone()).filter(|n| name.is_none_or(|w| w == n)).collect();
    names.into_iter().find_map(|n| {
        let id = a.number(key, &n)?;
        let c = a.caches.get(&id)?;
        let at = *c.find(url, method, asked, how).first()?;
        Some((id, at, c.entries[&at].entry.clone()))
    })
}

/// The body of an entry.
pub fn body(key: &str, id: u64, n: u64) -> Option<Arc<[u8]>> {
    let body = all().caches.get(&id).filter(|c| c.key == key)?.entries.get(&n)?.body.clone();
    match body {
        Body::Here(b) => Some(b),
        Body::There(path, from) => {
            let mut f = std::fs::File::open(path).ok()?;
            f.seek(SeekFrom::Start(from)).ok()?;
            let mut out = Vec::new();
            f.read_to_end(&mut out).ok()?;
            Some(out.into())
        }
    }
}

/// Keep a response, instead of those that answer the same request.
pub fn put(key: &str, id: u64, entry: Entry, bytes: Arc<[u8]>) -> Result<(), String> {
    let size = weight(&entry, bytes.len() as u64);
    // What the origin has beside its caches is on the disk, and is looked for without the lock.
    let beside = beside(key);
    let mut a = all();
    if usage_in(&mut a, key) + beside + size > QUOTA {
        return Err("the site has no more room".into());
    }
    let c = a.caches.get_mut(&id).filter(|c| c.key == key).ok_or("there is no such cache")?;
    for n in c.find(&entry.url, "GET", &entry.asked, Loosely::default()) {
        c.drop_entry(n);
    }
    let n = c.next;
    c.next += 1;
    let body = match &c.dir {
        Some(d) => {
            let head = entry.json().to_string().into_bytes();
            let head = [head.as_slice(), b"\n"].concat();
            let path = d.join(format!("{n:010}.entry"));
            write_whole(&path, &[&head, &bytes]).map_err(|e| format!("it could not be written: {e}"))?;
            Body::There(path, head.len() as u64)
        }
        None => Body::Here(bytes),
    };
    c.by.entry(bare(&entry.url).to_string()).or_default().push(n);
    c.entries.insert(n, Kept { entry, body, size });
    Ok(())
}

/// Remove the entries that answer a request. Answers whether there were any.
pub fn remove(key: &str, id: u64, url: &str, method: &str, asked: &[(String, String)], how: Loosely) -> bool {
    let mut a = all();
    let Some(c) = a.caches.get_mut(&id).filter(|c| c.key == key) else { return false };
    let found = c.find(url, method, asked, how);
    found.iter().for_each(|&n| c.drop_entry(n));
    !found.is_empty()
}

fn usage_in(a: &mut All, key: &str) -> u64 {
    let names: Vec<String> = a.shelf(key).names.iter().map(|n| n.0.clone()).collect();
    for n in &names {
        a.number(key, n);
    }
    a.caches.values().filter(|c| c.key == key).flat_map(|c| c.entries.values()).map(|k| k.size).sum()
}

/// How much the caches of an origin come to.
pub fn usage(key: &str) -> u64 {
    usage_in(&mut all(), key)
}

/// What the origin keeps that is no cache: databases, localStorage, the scripts of its service workers.
pub fn beside(key: &str) -> u64 {
    let origin = key.split(" in ").next().unwrap_or(key);
    crate::idb::usage(origin) + crate::js::stored_size(origin) + crate::service::scripts_size(key)
}

/// Forget what is known of an origin, as when the browser is closed, but not what is on the disk.
#[cfg(test)]
pub fn forget(key: &str) {
    let mut a = all();
    a.shelves.remove(key);
    a.caches.retain(|_, c| c.key != key);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(url: &str, asked: &[(&str, &str)], headers: &[(&str, &str)]) -> Entry {
        let own = |l: &[(&str, &str)]| l.iter().map(|h| (h.0.to_string(), h.1.to_string())).collect();
        Entry { url: url.into(), method: "GET".into(), asked: own(asked), status: 200, kind: "basic".into(), from: url.into(), headers: own(headers), ..Entry::default() }
    }

    #[test]
    fn requests_are_matched_as_the_specification_says() {
        // Service Workers, 5.4: "request matches cached item".
        let strict = Loosely::default();
        let e = entry("https://a.example/x?q=1", &[], &[]);
        let fit = |url: &str, method: &str, how: Loosely| fits(&e, url, method, &[], how);
        assert!(fit("https://a.example/x?q=1", "GET", strict) && fit("https://a.example/x?q=1#part", "GET", strict));
        assert!(!fit("https://a.example/x", "GET", strict) && !fit("https://a.example/x?q=2", "GET", strict) && !fit("https://a.example/x?q=1", "HEAD", strict));
        assert!(fit("https://a.example/x?q=2", "GET", Loosely { ignore_search: true, ..strict }) && fit("https://a.example/x?q=1", "POST", Loosely { ignore_method: true, ..strict }));
        // Vary: the headers it names have to be the same in both requests.
        let v = entry("https://a.example/", &[("X-Lang", "mi")], &[("vary", "x-lang, x-none")]);
        let fit = |asked: &[(&str, &str)], how: Loosely| fits(&v, "https://a.example/", "GET", &entry("", asked, &[]).asked, how);
        assert!(fit(&[("x-lang", "mi")], strict) && !fit(&[("x-lang", "en")], strict) && !fit(&[], strict) && !fit(&[("x-lang", "mi"), ("x-none", "1")], strict));
        assert!(fit(&[], Loosely { ignore_vary: true, ..strict }));
        assert!(!fits(&entry("https://a.example/", &[], &[("vary", "*")]), "https://a.example/", "GET", &[], strict));
    }

    #[test]
    fn caches_are_kept_apart_and_deleted_ones_last_as_long_as_they_are_open() {
        let (one, two) = ("https://hoard-one.example", "https://hoard-two.example");
        let id = open(one, "v1");
        put(one, id, entry("https://hoard-one.example/a", &[], &[]), b"first".to_vec().into()).unwrap();
        put(one, id, entry("https://hoard-one.example/b", &[], &[]), b"b".to_vec().into()).unwrap();
        // The same request again: the new response comes instead of the old, and last.
        put(one, id, entry("https://hoard-one.example/a", &[], &[]), b"second".to_vec().into()).unwrap();
        let all = find(one, id, None, Loosely::default());
        assert_eq!(all.iter().map(|e| e.1.url.rsplit('/').next().unwrap()).collect::<String>(), "ba");
        assert_eq!(&*body(one, id, all[1].0).unwrap(), b"second");
        assert!(find_any(one, None, "https://hoard-one.example/a", "GET", &[], Loosely::default()).is_some() && find_any(one, Some("v2"), "https://hoard-one.example/a", "GET", &[], Loosely::default()).is_none());
        // Another origin sees none of it, not even with the cache's number.
        assert!(names(two).is_empty() && find(two, id, None, Loosely::default()).is_empty() && body(two, id, all[1].0).is_none());
        assert!(put(two, id, entry("https://hoard-two.example/", &[], &[]), Vec::new().into()).is_err() && usage(two) == 0 && usage(one) > 7);
        assert!(delete(one, "v1") && !delete(one, "v1") && names(one).is_empty());
        assert_eq!(find(one, id, None, Loosely::default()).len(), 2);
        assert_ne!(open(one, "v1"), id);
        new_page();
        assert!(find(one, id, None, Loosely::default()).is_empty());
        // How large the response of another origin is stays its own affair.
        let far = Entry { kind: "opaque".into(), ..entry("https://x.example/", &[], &[]) };
        assert_eq!((weight(&far, 0), weight(&far, 100_000)), (256 << 10, 256 << 10));
    }

    #[test]
    fn caches_are_read_from_the_disk_again() {
        let dir = std::env::temp_dir().join(format!("swish-hoard-{}", std::process::id()));
        let made = || {
            let mut c = Cache { key: "k".into(), dir: Some(dir.clone()), entries: BTreeMap::new(), by: HashMap::default(), next: 1, doomed: false, held: 0 };
            c.read();
            c
        };
        assert!(made().entries.is_empty());
        let e = entry("https://a.example/x?q=1", &[("a", "b")], &[("content-type", "text/plain")]);
        let head = [e.json().to_string().as_bytes(), b"\n"].concat();
        write_whole(&dir.join("0000000003.entry"), &[&head, b"line\nline"]).unwrap();
        std::fs::write(dir.join("0000000004.entry"), "torn").unwrap();
        let c = made();
        assert_eq!((c.next, c.entries.len(), &c.entries[&3].entry), (5, 1, &e));
        assert!(matches!(&c.entries[&3].body, Body::There(_, at) if *at == head.len() as u64));
        assert_eq!(c.find("https://a.example/x?q=1", "GET", &[], Loosely::default()), [3]);
        let _ = std::fs::remove_dir_all(dir);
    }
}
