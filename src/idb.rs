//! IndexedDB: what is kept, and who may look at it when. The objects scripts see are in `idb.js`.
//!
//! All pages and workers share one set of databases. Keys come as texts whose order is the order
//! of the keys. What a transaction changes is undone if it fails, and otherwise added to the
//! database's file, which is a log: it is read when the database is opened, and written anew when
//! most of it is out of date.

use crate::map::HashMap;
use crate::workers::Message;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

pub type Key = Vec<u16>;
/// A key, and among those of an index with the same key the record's own.
pub type Place = (Key, Key);

struct Record {
    value: Arc<Message>,
    /// Where the indexes have it.
    entries: Vec<(u32, Key)>,
}

struct Index {
    name: String,
    path: String,
    unique: bool,
    multi: bool,
    entries: BTreeSet<Place>,
}

struct Store {
    name: String,
    path: String,
    auto: bool,
    /// The next number the key generator gives.
    next: f64,
    records: BTreeMap<Key, Record>,
    indexes: BTreeMap<u32, Index>,
}

/// A change, as it is written to the file. Stores and indexes go by number.
pub enum Op {
    Version(f64),
    Make { store: u32, name: String, path: String, auto: bool },
    Drop(u32),
    /// Of a store, or of one of its indexes if there is a number for it.
    Rename { store: u32, index: u32, name: String },
    Index { store: u32, index: u32, name: String, path: String, unique: bool, multi: bool },
    Unindex { store: u32, index: u32 },
    /// A record that was there before the index.
    Entry { store: u32, index: u32, key: Key, own: Key },
    Put { store: u32, key: Key, value: Arc<Message>, entries: Vec<(u32, Key)> },
    Delete { store: u32, key: Key },
    Clear(u32),
    Next(u32, f64),
}

enum Undo {
    Nothing,
    Version(f64),
    Store(u32, Option<Store>),
    Name(u32, u32, String),
    Index(u32, u32, Option<Index>),
    Entry(u32, u32, Key, Key),
    Record(u32, Key, Option<Record>),
    Next(u32, f64),
}

#[derive(Default)]
struct Db {
    /// 0: there is none, or not yet.
    version: f64,
    stores: BTreeMap<u32, Store>,
    /// Who has it open, and the port under which they hear of it.
    open: BTreeMap<u64, u64>,
    /// Who is opening or deleting it.
    lock: Option<u64>,
    /// In the order they were made.
    txs: BTreeMap<u64, Tx>,
    /// Where it is kept, and the file that says it is in use. Without them it lasts as long as the program.
    file: Option<(PathBuf, File)>,
}

struct Tx {
    conn: u64,
    stores: Vec<u32>,
    writes: bool,
    undo: Vec<Undo>,
    redo: Vec<Op>,
}

#[derive(Default)]
struct All {
    dbs: HashMap<(String, String), Db>,
    /// Which database a lock, connection or transaction is of.
    of: HashMap<u64, (String, String)>,
    last: u64,
}

static ALL: LazyLock<Mutex<All>> = LazyLock::new(Mutex::default);

fn all() -> MutexGuard<'static, All> {
    ALL.lock().unwrap_or_else(|e| e.into_inner())
}

/// The locks and connections of this thread's page, given up when it goes away.
#[derive(Default)]
struct Mine(Vec<u64>);

impl Drop for Mine {
    fn drop(&mut self) {
        for id in self.0.drain(..) {
            close(id);
        }
    }
}

thread_local! {
    static MINE: RefCell<Mine> = RefCell::default();
}

/// Has the page on this thread a database open?
pub fn in_use() -> bool {
    MINE.with(|m| !m.borrow().0.is_empty())
}

/// The page on this thread is gone.
pub fn new_page() {
    let old = MINE.with(|m| std::mem::take(&mut *m.borrow_mut()));
    drop(old);
}

// ───────────────────────────── changes ─────────────────────────────

impl Store {
    fn put(&mut self, key: Key, new: Option<Record>) -> Option<Record> {
        let old = self.records.remove(&key);
        for (i, k) in old.iter().flat_map(|r| &r.entries) {
            if let Some(x) = self.indexes.get_mut(i) {
                x.entries.remove(&(k.clone(), key.clone()));
            }
        }
        if let Some(r) = new {
            for (i, k) in &r.entries {
                if let Some(x) = self.indexes.get_mut(i) {
                    x.entries.insert((k.clone(), key.clone()));
                }
            }
            self.records.insert(key, r);
        }
        old
    }
}

impl Db {
    /// Make a change; answers how to undo it. What is not there is left alone.
    fn apply(&mut self, op: &Op) -> Undo {
        match op {
            Op::Version(v) => Undo::Version(std::mem::replace(&mut self.version, *v)),
            Op::Make { store, name, path, auto } => {
                let new = Store { name: name.clone(), path: path.clone(), auto: *auto, next: 1.0, records: BTreeMap::new(), indexes: BTreeMap::new() };
                Undo::Store(*store, self.stores.insert(*store, new))
            }
            Op::Drop(store) => Undo::Store(*store, self.stores.remove(store)),
            Op::Rename { store, index, name } => {
                let Some(s) = self.stores.get_mut(store) else { return Undo::Nothing };
                let at = if *index == 0 { &mut s.name } else if let Some(x) = s.indexes.get_mut(index) { &mut x.name } else { return Undo::Nothing };
                Undo::Name(*store, *index, std::mem::replace(at, name.clone()))
            }
            Op::Index { store, index, name, path, unique, multi } => {
                let Some(s) = self.stores.get_mut(store) else { return Undo::Nothing };
                // An index that is long gone may have had the number.
                s.records.values_mut().for_each(|r| r.entries.retain(|e| e.0 != *index));
                let new = Index { name: name.clone(), path: path.clone(), unique: *unique, multi: *multi, entries: BTreeSet::new() };
                Undo::Index(*store, *index, s.indexes.insert(*index, new))
            }
            Op::Unindex { store, index } => {
                let Some(s) = self.stores.get_mut(store) else { return Undo::Nothing };
                Undo::Index(*store, *index, s.indexes.remove(index))
            }
            Op::Entry { store, index, key, own } => {
                let Some(s) = self.stores.get_mut(store) else { return Undo::Nothing };
                let (Some(x), Some(r)) = (s.indexes.get_mut(index), s.records.get_mut(own)) else { return Undo::Nothing };
                if !x.entries.insert((key.clone(), own.clone())) {
                    return Undo::Nothing;
                }
                r.entries.push((*index, key.clone()));
                Undo::Entry(*store, *index, key.clone(), own.clone())
            }
            Op::Put { store, key, value, entries } => {
                let Some(s) = self.stores.get_mut(store) else { return Undo::Nothing };
                Undo::Record(*store, key.clone(), s.put(key.clone(), Some(Record { value: value.clone(), entries: entries.clone() })))
            }
            Op::Delete { store, key } => {
                let Some(s) = self.stores.get_mut(store) else { return Undo::Nothing };
                Undo::Record(*store, key.clone(), s.put(key.clone(), None))
            }
            Op::Clear(store) => {
                let Some(s) = self.stores.get_mut(store) else { return Undo::Nothing };
                let indexes = s.indexes.iter().map(|(&i, x)| (i, Index { name: x.name.clone(), path: x.path.clone(), unique: x.unique, multi: x.multi, entries: BTreeSet::new() })).collect();
                let empty = Store { name: s.name.clone(), path: s.path.clone(), auto: s.auto, next: s.next, records: BTreeMap::new(), indexes };
                Undo::Store(*store, Some(std::mem::replace(s, empty)))
            }
            Op::Next(store, n) => {
                let Some(s) = self.stores.get_mut(store) else { return Undo::Nothing };
                Undo::Next(*store, std::mem::replace(&mut s.next, *n))
            }
        }
    }

    fn undo(&mut self, u: Undo) {
        match u {
            Undo::Nothing => {}
            Undo::Version(v) => self.version = v,
            Undo::Store(id, Some(s)) => drop(self.stores.insert(id, s)),
            Undo::Store(id, None) => drop(self.stores.remove(&id)),
            Undo::Name(id, index, name) => {
                if let Some(s) = self.stores.get_mut(&id) {
                    match s.indexes.get_mut(&index) {
                        Some(x) => x.name = name,
                        None => s.name = name,
                    }
                }
            }
            Undo::Index(id, index, old) => {
                if let Some(s) = self.stores.get_mut(&id) {
                    match old {
                        Some(x) => drop(s.indexes.insert(index, x)),
                        None => drop(s.indexes.remove(&index)),
                    }
                }
            }
            Undo::Entry(id, index, key, own) => {
                if let Some(s) = self.stores.get_mut(&id) {
                    if let Some(r) = s.records.get_mut(&own) {
                        r.entries.retain(|e| e.0 != index || e.1 != key);
                    }
                    if let Some(x) = s.indexes.get_mut(&index) {
                        x.entries.remove(&(key, own));
                    }
                }
            }
            Undo::Record(id, key, old) => {
                if let Some(s) = self.stores.get_mut(&id) {
                    s.put(key, old);
                }
            }
            Undo::Next(id, n) => {
                if let Some(s) = self.stores.get_mut(&id) {
                    s.next = n;
                }
            }
        }
    }

    /// The changes that lead from nothing to this.
    fn whole(&self) -> Vec<Op> {
        let mut out = vec![Op::Version(self.version)];
        for (&store, s) in &self.stores {
            out.push(Op::Make { store, name: s.name.clone(), path: s.path.clone(), auto: s.auto });
            out.push(Op::Next(store, s.next));
            for (&index, x) in &s.indexes {
                out.push(Op::Index { store, index, name: x.name.clone(), path: x.path.clone(), unique: x.unique, multi: x.multi });
            }
            for (key, r) in &s.records {
                let entries = r.entries.iter().filter(|e| s.indexes.contains_key(&e.0)).cloned().collect();
                out.push(Op::Put { store, key: key.clone(), value: r.value.clone(), entries });
            }
        }
        out
    }
}

// ───────────────────────────── the file ─────────────────────────────

const MAGIC: &[u8] = b"SwishDB1";

struct Out(Vec<u8>);

impl Out {
    fn n(&mut self, n: usize) {
        self.0.extend_from_slice(&(n as u32).to_le_bytes());
    }
    fn num(&mut self, n: f64) {
        self.0.extend_from_slice(&n.to_le_bytes());
    }
    fn bytes(&mut self, b: &[u8]) {
        self.n(b.len());
        self.0.extend_from_slice(b);
    }
    fn key(&mut self, k: &Key) {
        self.n(k.len());
        self.0.extend(k.iter().flat_map(|u| u.to_le_bytes()));
    }
    fn op(&mut self, op: &Op) {
        match op {
            Op::Version(v) => {
                self.0.push(1);
                self.num(*v);
            }
            Op::Make { store, name, path, auto } => {
                self.0.push(2);
                self.n(*store as usize);
                self.bytes(name.as_bytes());
                self.bytes(path.as_bytes());
                self.0.push(*auto as u8);
            }
            Op::Drop(store) => {
                self.0.push(3);
                self.n(*store as usize);
            }
            Op::Rename { store, index, name } => {
                self.0.push(4);
                self.n(*store as usize);
                self.n(*index as usize);
                self.bytes(name.as_bytes());
            }
            Op::Index { store, index, name, path, unique, multi } => {
                self.0.push(5);
                self.n(*store as usize);
                self.n(*index as usize);
                self.bytes(name.as_bytes());
                self.bytes(path.as_bytes());
                self.0.push(*unique as u8 | (*multi as u8) << 1);
            }
            Op::Unindex { store, index } => {
                self.0.push(6);
                self.n(*store as usize);
                self.n(*index as usize);
            }
            Op::Entry { store, index, key, own } => {
                self.0.push(7);
                self.n(*store as usize);
                self.n(*index as usize);
                self.key(key);
                self.key(own);
            }
            Op::Put { store, key, value, entries } => {
                self.0.push(8);
                self.n(*store as usize);
                self.key(key);
                self.bytes(value.0.as_bytes());
                self.n(value.1.len());
                for b in &value.1 {
                    self.bytes(b);
                }
                self.n(entries.len());
                for (i, k) in entries {
                    self.n(*i as usize);
                    self.key(k);
                }
            }
            Op::Delete { store, key } => {
                self.0.push(9);
                self.n(*store as usize);
                self.key(key);
            }
            Op::Clear(store) => {
                self.0.push(10);
                self.n(*store as usize);
            }
            Op::Next(store, n) => {
                self.0.push(11);
                self.n(*store as usize);
                self.num(*n);
            }
        }
    }
}

struct In<'a>(&'a [u8]);

impl<'a> In<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }
    fn byte(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    fn n(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn num(&mut self) -> Option<f64> {
        Some(f64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
    fn bytes(&mut self) -> Option<&'a [u8]> {
        let n = self.n()? as usize;
        self.take(n)
    }
    fn text(&mut self) -> Option<String> {
        String::from_utf8(self.bytes()?.to_vec()).ok()
    }
    fn key(&mut self) -> Option<Key> {
        let n = self.n()? as usize;
        Some(self.take(n.checked_mul(2)?)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect())
    }
    fn op(&mut self) -> Option<Op> {
        Some(match self.byte()? {
            1 => Op::Version(self.num()?),
            2 => Op::Make { store: self.n()?, name: self.text()?, path: self.text()?, auto: self.byte()? != 0 },
            3 => Op::Drop(self.n()?),
            4 => Op::Rename { store: self.n()?, index: self.n()?, name: self.text()? },
            5 => {
                let (store, index, name, path, how) = (self.n()?, self.n()?, self.text()?, self.text()?, self.byte()?);
                Op::Index { store, index, name, path, unique: how & 1 != 0, multi: how & 2 != 0 }
            }
            6 => Op::Unindex { store: self.n()?, index: self.n()? },
            7 => Op::Entry { store: self.n()?, index: self.n()?, key: self.key()?, own: self.key()? },
            8 => {
                let (store, key, text) = (self.n()?, self.key()?, self.text()?);
                let buffers = (0..self.n()?).map(|_| self.bytes().map(<[u8]>::to_vec)).collect::<Option<Vec<_>>>()?;
                let entries = (0..self.n()?).map(|_| Some((self.n()?, self.key()?))).collect::<Option<Vec<_>>>()?;
                Op::Put { store, key, value: Arc::new((text, buffers)), entries }
            }
            9 => Op::Delete { store: self.n()?, key: self.key()? },
            10 => Op::Clear(self.n()?),
            11 => Op::Next(self.n()?, self.num()?),
            _ => return None,
        })
    }
}

fn sum(bytes: &[u8]) -> u32 {
    let mut c = flate2::Crc::new();
    c.update(bytes);
    c.sum()
}

/// What one transaction did: its length, a check sum, and the changes. One that was cut short is
/// not read back.
fn batch(ops: &[Op]) -> Vec<u8> {
    let mut o = Out(vec![0; 8]);
    ops.iter().for_each(|op| o.op(op));
    let (n, c) = ((o.0.len() - 8) as u32, sum(&o.0[8..]));
    o.0[..4].copy_from_slice(&n.to_le_bytes());
    o.0[4..8].copy_from_slice(&c.to_le_bytes());
    o.0
}

fn head(name: &str) -> Vec<u8> {
    let mut o = Out(MAGIC.to_vec());
    o.bytes(name.as_bytes());
    o.0
}

/// The name of the database in a file, and what follows.
fn opened(bytes: &[u8]) -> Option<(String, In<'_>)> {
    let mut i = In(bytes.strip_prefix(MAGIC)?);
    Some((i.text()?, i))
}

/// Read what a file has; answers how many changes that took, and how many bytes were good.
fn replay(db: &mut Db, bytes: &[u8]) -> (usize, usize) {
    let Some((_, mut rest)) = opened(bytes) else { return (0, 0) };
    let (mut n, mut good) = (0, bytes.len() - rest.0.len());
    while let (Some(len), Some(c)) = (rest.n(), rest.n()) {
        let Some(body) = rest.take(len as usize).filter(|b| sum(b) == c) else { break };
        let mut ops = In(body);
        while let Some(op) = ops.op() {
            db.apply(&op);
            n += 1;
        }
        good = bytes.len() - rest.0.len();
    }
    (n, good)
}

/// Where the databases of an origin are.
fn folder(origin: &str) -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    Some(crate::ext::data_dir()?.join("databases").join(crate::ext::derive_id(origin)))
}

/// How much the databases of an origin take up on the disk.
pub fn usage(origin: &str) -> u64 {
    folder(origin).and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten().filter_map(|f| f.metadata().ok()).map(|m| m.len()).sum()
}

/// Read a database, if there is one, and see to it that nobody else writes to it.
fn load(dir: Option<&Path>, name: &str) -> Db {
    let mut db = Db::default();
    let Some(dir) = dir else { return db };
    let path = dir.join(format!("{}.db", crate::ext::derive_id(name)));
    let _ = std::fs::create_dir_all(dir);
    // Another running browser may have it; then what is done here is not kept.
    let lock = File::create(path.with_extension("lock")).ok().filter(|f| f.try_lock().is_ok());
    let bytes = std::fs::read(&path).unwrap_or_default();
    let (n, good) = replay(&mut db, &bytes);
    let Some(lock) = lock else { return db };
    let live: usize = db.stores.values().map(|s| s.records.len() + s.indexes.len() + 2).sum();
    if !bytes.is_empty() && (n > live * 2 + 100 || good < bytes.len()) {
        let (new, mut text) = (path.with_extension("new"), head(name));
        text.extend(batch(&db.whole()));
        if let Err(e) = std::fs::write(&new, text).and_then(|_| std::fs::rename(&new, &path)) {
            eprintln!("error: a database could not be tidied up: {e}");
        }
    }
    db.file = Some((path, lock));
    db
}

/// Add to the file what a transaction did.
fn save(db: &Db, name: &str, ops: &[Op], surely: bool) -> std::io::Result<()> {
    let Some((path, _)) = &db.file else { return Ok(()) };
    let mut f = File::options().append(true).create(true).open(path)?;
    let mut text = if f.metadata()?.len() == 0 { head(name) } else { Vec::new() };
    text.extend(batch(ops));
    let before = f.metadata()?.len();
    let done = f.write_all(&text).and_then(|_| if surely { f.sync_data() } else { Ok(()) });
    if done.is_err() {
        // Half a transaction would hide all that come after it.
        let _ = f.set_len(before);
    }
    done
}

// ───────────────────────────── who may do what ─────────────────────────────

impl All {
    fn db(&mut self, id: u64) -> Option<&mut Db> {
        self.dbs.get_mut(self.of.get(&id)?)
    }
    fn number(&mut self, of: (String, String)) -> u64 {
        self.last += 1;
        self.of.insert(self.last, of);
        self.last
    }
    /// Forget a database nobody uses, unless this is the only place that has it.
    fn rest(&mut self, of: &(String, String)) {
        if self.dbs.get(of).is_some_and(|d| d.open.is_empty() && d.lock.is_none() && (d.file.is_some() || d.version == 0.0)) {
            let gone = self.dbs.remove(of);
            // A file for a database that was never made says nothing.
            if let Some((path, lock)) = gone.filter(|d| d.version == 0.0).and_then(|d| d.file) {
                drop(lock);
                let _ = std::fs::remove_file(path.with_extension("lock"));
            }
        }
    }
}

/// The right to open or delete a database, which one has at a time; 0: somebody else has it.
pub fn lock(origin: &str, name: &str) -> u64 {
    let of = (origin.to_string(), name.to_string());
    let mut a = all();
    if !a.dbs.contains_key(&of) {
        a.dbs.insert(of.clone(), load(folder(origin).as_deref(), name));
    }
    if a.dbs[&of].lock.is_some() {
        return 0;
    }
    let id = a.number(of);
    a.db(id).unwrap().lock = Some(id);
    MINE.with(|m| m.borrow_mut().0.push(id));
    id
}

/// Give up a lock or a connection, and what a connection has under way.
pub fn close(id: u64) {
    let mut a = all();
    let a = &mut *a;
    let Some(of) = a.of.remove(&id) else { return };
    if let Some(d) = a.dbs.get_mut(&of) {
        if d.lock == Some(id) {
            d.lock = None;
        }
        d.open.remove(&id);
        let left: Vec<u64> = d.txs.iter().filter(|t| t.1.conn == id).map(|t| *t.0).collect();
        for t in left {
            for u in d.txs.remove(&t).into_iter().flat_map(|t| t.undo.into_iter().rev()) {
                d.undo(u);
            }
            a.of.remove(&t);
        }
    }
    a.rest(&of);
    // The page that goes away has taken its list along.
    let _ = MINE.try_with(|m| m.try_borrow_mut().map(|mut m| m.0.retain(|x| *x != id)));
}

/// The version of a locked database; 0: there is none.
pub fn version(lock: u64) -> f64 {
    all().db(lock).map_or(0.0, |d| d.version)
}

/// Who else has a locked database open: connections and their ports.
pub fn others(lock: u64) -> Vec<(u64, u64)> {
    all().db(lock).map_or(Vec::new(), |d| d.open.iter().map(|(a, b)| (*a, *b)).collect())
}

pub fn connect(lock: u64, port: u64) -> u64 {
    let mut a = all();
    let Some(of) = a.of.get(&lock).cloned() else { return 0 };
    let id = a.number(of);
    a.db(id).unwrap().open.insert(id, port);
    MINE.with(|m| m.borrow_mut().0.push(id));
    id
}

/// Delete a locked database.
pub fn destroy(lock: u64) {
    let mut a = all();
    let Some(d) = a.db(lock) else { return };
    d.version = 0.0;
    d.stores.clear();
    if let Some((path, _)) = &d.file {
        let _ = std::fs::remove_file(path);
    }
}

/// The names (as JSON) and versions of an origin's databases.
pub fn list(origin: &str) -> Vec<(String, f64)> {
    let a = all();
    let mut out: BTreeMap<String, f64> = BTreeMap::new();
    for e in folder(origin).and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten() {
        if e.path().extension().is_some_and(|x| x == "db") {
            let bytes = std::fs::read(e.path()).unwrap_or_default();
            if let Some((name, _)) = opened(&bytes) {
                if !a.dbs.contains_key(&(origin.to_string(), name.clone())) {
                    let mut db = Db::default();
                    replay(&mut db, &bytes);
                    out.insert(name, db.version);
                }
            }
        }
    }
    out.extend(a.dbs.iter().filter(|d| d.0.0 == origin).map(|d| (d.0.1.clone(), d.1.version)));
    out.into_iter().filter(|d| d.1 > 0.0).collect()
}

/// The stores and indexes, as JSON; names and paths are JSON already.
pub fn schema(conn: u64) -> String {
    let mut a = all();
    let Some(d) = a.db(conn) else { return "[]".into() };
    let stores: Vec<String> = d
        .stores
        .iter()
        .map(|(id, s)| {
            let indexes: Vec<String> = s.indexes.iter().map(|(i, x)| format!("[{i},{},{},{},{}]", x.name, x.path, x.unique, x.multi)).collect();
            format!("[{id},{},{},{},[{}]]", s.name, s.path, s.auto, indexes.join(","))
        })
        .collect();
    format!("[{}]", stores.join(","))
}

/// A transaction on some of the stores; none named: on all there are and will be.
pub fn begin(conn: u64, stores: Vec<u32>, writes: bool) -> u64 {
    let mut a = all();
    let Some(of) = a.of.get(&conn).cloned() else { return 0 };
    let id = a.number(of);
    a.db(id).unwrap().txs.insert(id, Tx { conn, stores, writes, undo: Vec::new(), redo: Vec::new() });
    id
}

/// May the transaction start? Not while an earlier one is at work that it could disturb, or that
/// could disturb it.
pub fn ready(tx: u64) -> bool {
    let mut a = all();
    let Some(d) = a.db(tx) else { return true };
    let Some(own) = d.txs.get(&tx) else { return true };
    let meet = |t: &Tx| own.stores.is_empty() || t.stores.is_empty() || t.stores.iter().any(|s| own.stores.contains(s));
    !d.txs.range(..tx).any(|(_, t)| (t.writes || own.writes) && meet(t))
}

/// End a transaction, keeping what it did or not. Answers what went wrong when keeping it.
pub fn end(tx: u64, keep: bool, surely: bool) -> Option<String> {
    let mut a = all();
    let a = &mut *a;
    let of = a.of.remove(&tx)?;
    let d = a.dbs.get_mut(&of)?;
    let t = d.txs.remove(&tx)?;
    let failed = if keep && !t.redo.is_empty() { save(d, &of.1, &t.redo, surely).err() } else { None };
    if !keep || failed.is_some() {
        for u in t.undo.into_iter().rev() {
            d.undo(u);
        }
    }
    failed.map(|e| e.to_string())
}

// ───────────────────────────── reading and writing ─────────────────────────────

pub fn change(tx: u64, op: Op) {
    let mut a = all();
    let Some(d) = a.db(tx) else { return };
    let kept = d.file.is_some();
    let u = d.apply(&op);
    if let Some(t) = d.txs.get_mut(&tx) {
        if !matches!(u, Undo::Nothing) {
            t.undo.push(u);
            if kept {
                t.redo.push(op);
            }
        }
    }
}

/// The highest number a key generator gives. After it comes the next that a float can hold.
const MOST: f64 = 9007199254740992.0;

/// The key generator's next number, or 0 if it has run out. It gives the same until `bump`.
pub fn next(tx: u64, store: u32) -> f64 {
    with(tx, store, |s| s.next).filter(|n| *n <= MOST).unwrap_or(0.0)
}

/// A number was used as a key: the generator goes on after it.
pub fn bump(tx: u64, store: u32, n: f64) {
    let n = n.min(MOST).floor();
    if with(tx, store, |s| s.next).is_some_and(|next| n >= next) {
        change(tx, Op::Next(store, if n < MOST { n + 1.0 } else { MOST + 2.0 }));
    }
}

fn with<R>(tx: u64, store: u32, f: impl FnOnce(&Store) -> R) -> Option<R> {
    all().db(tx)?.stores.get(&store).map(f)
}

/// Is an entry in the way of this one?
fn taken(x: &Index, key: &Key, own: &Key) -> bool {
    x.unique && x.entries.range((key.clone(), Vec::new())..).take_while(|e| e.0 == *key).any(|e| e.1 != *own)
}

/// Put a record. `new`: there must be none with the key. Answers whether it could be.
pub fn put(tx: u64, store: u32, key: Key, new: bool, value: Message, entries: Vec<(u32, Key)>) -> bool {
    let fits = with(tx, store, |s| !(new && s.records.contains_key(&key)) && !entries.iter().any(|(i, k)| s.indexes.get(i).is_some_and(|x| taken(x, k, &key))));
    if fits == Some(true) {
        change(tx, Op::Put { store, key, value: Arc::new(value), entries });
    }
    fits == Some(true)
}

/// Add a record that is there to an index.
pub fn entry(tx: u64, store: u32, index: u32, key: Key, own: Key) -> bool {
    let fits = with(tx, store, |s| s.indexes.get(&index).is_some_and(|x| !taken(x, &key, &own))) == Some(true);
    if fits {
        change(tx, Op::Entry { store, index, key, own });
    }
    fits
}

pub struct Span {
    pub from: Place,
    /// The first place that is no longer part of it.
    pub to: Option<Place>,
}

pub fn delete(tx: u64, store: u32, span: &Span) {
    let keys = with(tx, store, |s| s.records.range::<Key, _>(bounds(&span.from.0, span.to.as_ref().map(|t| &t.0))).map(|r| r.0.clone()).collect::<Vec<_>>());
    for key in keys.unwrap_or_default() {
        change(tx, Op::Delete { store, key });
    }
}

fn bounds<'a, T: Ord>(from: &'a T, to: Option<&'a T>) -> (std::ops::Bound<&'a T>, std::ops::Bound<&'a T>) {
    use std::ops::Bound::*;
    match to {
        // A span that ends before it begins is empty.
        Some(t) if t <= from => (Included(from), Excluded(from)),
        Some(t) => (Included(from), Excluded(t)),
        None => (Included(from), Unbounded),
    }
}

pub fn count(tx: u64, store: u32, index: u32, span: &Span) -> usize {
    with(tx, store, |s| {
        let (whole, to) = (span.from.0.is_empty() && span.to.is_none(), span.to.as_ref());
        match s.indexes.get(&index) {
            Some(x) if whole => x.entries.len(),
            Some(x) => x.entries.range::<Place, _>(bounds(&span.from, to)).count(),
            None if whole => s.records.len(),
            None => s.records.range::<Key, _>(bounds(&span.from.0, to.map(|t| &t.0))).count(),
        }
    })
    .unwrap_or(0)
}

pub type Found = (Key, Key, Option<Arc<Message>>);

/// The first `most` records of a span, from its start or from its end; with `once`, one for each
/// key of the index.
#[allow(clippy::too_many_arguments)]
pub fn walk(tx: u64, store: u32, index: u32, span: &Span, back: bool, once: bool, values: bool, most: usize) -> Vec<Found> {
    let look = |s: &Store| -> Vec<Found> {
        let to = span.to.as_ref();
        let Some(x) = s.indexes.get(&index) else {
            let found = |(k, r): (&Key, &Record)| (k.clone(), k.clone(), values.then(|| r.value.clone()));
            let all = s.records.range::<Key, _>(bounds(&span.from.0, to.map(|t| &t.0)));
            return if back { all.rev().take(most).map(found).collect() } else { all.take(most).map(found).collect() };
        };
        let found = |(k, own): &Place| (k.clone(), own.clone(), if values { s.records.get(own).map(|r| r.value.clone()) } else { None });
        let mut out: Vec<Found> = Vec::new();
        let all = x.entries.range::<Place, _>(bounds(&span.from, to));
        let mut each = |e: &Place| {
            if once && out.last().is_some_and(|l| l.0 == e.0) {
                return true;
            }
            // Backwards too, it is the first record of those with the same key.
            let first = if once && back { x.entries.range((e.0.clone(), Vec::new())..).next() } else { None };
            if out.len() == most {
                return false;
            }
            out.push(found(first.unwrap_or(e)));
            true
        };
        let _ = if back { all.rev().all(&mut each) } else { all.into_iter().all(&mut each) };
        out
    };
    with(tx, store, look).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(s: &str) -> Key {
        s.encode_utf16().collect()
    }
    fn span(from: &str, to: Option<&str>) -> Span {
        Span { from: (key(from), Vec::new()), to: to.map(|t| (key(t), Vec::new())) }
    }
    fn value(s: &str) -> Arc<Message> {
        Arc::new((s.to_string(), vec![s.as_bytes().to_vec()]))
    }
    fn made() -> Vec<Op> {
        vec![
            Op::Version(3.0),
            Op::Make { store: 1, name: "\"a\"".into(), path: "null".into(), auto: true },
            Op::Put { store: 1, key: key("k1"), value: value("one"), entries: Vec::new() },
            Op::Index { store: 1, index: 2, name: "\"i\"".into(), path: "\"p\"".into(), unique: false, multi: true },
            Op::Entry { store: 1, index: 2, key: key("x"), own: key("k1") },
            Op::Put { store: 1, key: key("k2"), value: value("two"), entries: vec![(2, key("x")), (2, key("y"))] },
            Op::Next(1, 7.0),
        ]
    }
    /// All there is, to compare.
    fn seen(db: &Db) -> Vec<u8> {
        let mut out = batch(&db.whole());
        for x in db.stores.values().flat_map(|s| s.indexes.values()) {
            for e in &x.entries {
                out.extend(e.0.iter().chain(&e.1).map(|&c| c as u8));
            }
        }
        out
    }

    #[test]
    fn what_is_done_can_be_undone() {
        let more = vec![
            Op::Put { store: 1, key: key("k1"), value: value("new"), entries: vec![(2, key("z"))] },
            Op::Delete { store: 1, key: key("k2") },
            Op::Rename { store: 1, index: 0, name: "\"b\"".into() },
            Op::Rename { store: 1, index: 2, name: "\"j\"".into() },
            Op::Clear(1),
            Op::Next(1, 9.0),
            Op::Unindex { store: 1, index: 2 },
            Op::Make { store: 5, name: "\"c\"".into(), path: "null".into(), auto: false },
            Op::Drop(1),
            Op::Drop(77),
            Op::Version(4.0),
        ];
        let mut db = Db::default();
        for op in made() {
            db.apply(&op);
        }
        let mut states = Vec::new();
        for op in &more {
            states.push((seen(&db), None));
            let u = db.apply(op);
            states.last_mut().unwrap().1 = Some(u);
        }
        for (was, u) in states.into_iter().rev() {
            db.undo(u.unwrap());
            assert_eq!(seen(&db), was);
        }
    }

    #[test]
    fn files_are_read_back() {
        let mut db = Db::default();
        let (first, then) = (made(), vec![Op::Delete { store: 1, key: key("k1") }]);
        for op in first.iter().chain(&then) {
            db.apply(op);
        }
        let mut file = head("\"name\"");
        file.extend(batch(&first));
        let one = file.len();
        file.extend(batch(&then));
        assert_eq!(opened(&file).unwrap().0, "\"name\"");
        let mut back = Db::default();
        assert_eq!(replay(&mut back, &file), (first.len() + 1, file.len()));
        assert_eq!(seen(&back), seen(&db));
        // The end is missing, or not what it was: as far as it is good.
        for bad in [file[..file.len() - 1].to_vec(), { let mut f = file.clone(); *f.last_mut().unwrap() ^= 1; f }] {
            let mut back = Db::default();
            assert_eq!(replay(&mut back, &bad), (first.len(), one));
            assert_eq!(back.stores[&1].records.len(), 2);
        }
        assert_eq!(replay(&mut Db::default(), b"nothing"), (0, 0));
        // Written anew it is the same.
        let mut file = head("\"name\"");
        file.extend(batch(&db.whole()));
        let mut back = Db::default();
        replay(&mut back, &file);
        assert_eq!(seen(&back), seen(&db));
    }

    #[test]
    fn a_log_with_much_that_is_old_is_written_anew() {
        let dir = std::env::temp_dir().join(format!("swish-idb-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut db = load(Some(&dir), "\"n\"");
        let path = db.file.as_ref().unwrap().0.clone();
        // While it is in use, another gets nothing to write to.
        assert!(load(Some(&dir), "\"n\"").file.is_none());
        save(&db, "\"n\"", &made(), false).unwrap();
        for i in 0..200 {
            save(&db, "\"n\"", &[Op::Put { store: 1, key: key("k1"), value: value(&i.to_string()), entries: Vec::new() }], i == 0).unwrap();
        }
        let long = path.metadata().unwrap().len();
        db.file = None;
        let db = load(Some(&dir), "\"n\"");
        assert!(path.metadata().unwrap().len() < long / 10);
        assert_eq!(db.stores[&1].records[&key("k1")].value.0, "199");
        drop(db);
        assert_eq!(load(Some(&dir), "\"n\"").stores[&1].records.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn transactions_wait_for_each_other() {
        let l = lock("null-test", "\"w\"");
        assert!(l != 0 && lock("null-test", "\"w\"") == 0);
        let c = connect(l, 0);
        assert_eq!(others(l).len(), 1);
        let up = begin(c, Vec::new(), true);
        for op in made() {
            change(up, op);
        }
        assert_eq!(next(up, 1), 7.0);
        bump(up, 1, 3.0);
        assert_eq!(next(up, 1), 7.0);
        bump(up, 1, 10.5);
        assert_eq!(next(up, 1), 11.0);
        bump(up, 1, 1e300);
        assert_eq!(next(up, 1), 0.0);
        assert!(!put(up, 1, key("k1"), true, ("".into(), Vec::new()), Vec::new()));
        assert_eq!(end(up, true, false), None);
        assert_eq!(schema(c), r#"[[1,"a",null,true,[[2,"i","p",false,true]]]]"#);

        let (r1, w1, r2, other) = (begin(c, vec![1], false), begin(c, vec![1], true), begin(c, vec![1], false), begin(c, vec![9], true));
        assert_eq!([r1, w1, r2, other].map(ready), [true, false, false, true]);
        end(r1, true, false);
        assert_eq!([w1, r2].map(ready), [true, false]);
        delete(w1, 1, &span("k1", Some("k2")));
        assert_eq!(count(w1, 1, 0, &span("", None)), 1);
        end(w1, false, false);
        assert!(ready(r2));
        assert_eq!(count(r2, 1, 0, &span("", None)), 2);
        assert_eq!(count(r2, 1, 2, &span("y", None)), 1);
        assert_eq!(count(r2, 1, 2, &span("y", Some("a"))), 0);

        let names = |back, once| walk(r2, 1, 2, &span("", None), back, once, true, 9).iter().map(|f| String::from_utf16(&[&f.0[..], &f.1[..]].concat()).unwrap()).collect::<Vec<_>>().join(" ");
        assert_eq!(names(false, false), "xk1 xk2 yk2");
        assert_eq!(names(true, false), "yk2 xk2 xk1");
        assert_eq!(names(false, true), "xk1 yk2");
        assert_eq!(names(true, true), "yk2 xk1");
        assert_eq!(walk(r2, 1, 0, &span("", None), true, false, true, 1)[0].2.as_ref().unwrap().0, "two");
        close(c);
        assert!(list("null-test").iter().any(|d| d.1 == 3.0));
        destroy(l);
        close(l);
        assert!(list("null-test").is_empty());
    }
}
