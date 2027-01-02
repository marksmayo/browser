//! The structure of a PDF file (PDF 32000-1, 7.5): the header, cross-reference tables and
//! streams, object streams, updates added at the end, and trailers. Objects are read when they
//! are first asked for. Tables that are wrong are made again by looking through the file for
//! objects, as every reader does: files with wrong tables are common.

use super::color::{profiled, Space};
use super::crypt::{Crypt, Method};
use super::filter;
use super::icc::{self, Profile};
use super::object::{is_space, Dict, Lexer, Obj, Stream, Tok};
use crate::map::{HashMap, HashSet};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// No stream is unpacked to more than this.
pub const LARGEST: usize = 256 << 20;
/// When what is kept of objects already read comes from more of the file than this, it is let go.
const KEPT: usize = 192 << 20;
/// The most bytes of colour profiles that are read from one file.
const PROFILES: usize = 64 << 20;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Entry {
    /// At this place in the file.
    At(usize),
    /// In the object stream of this number, at this place in its list.
    In(u32, u32),
}

/// An object stream, unpacked: its bytes and where each object in it starts.
struct Pack {
    data: Vec<u8>,
    at: Vec<(u32, usize)>,
}

pub struct File {
    pub data: Rc<Vec<u8>>,
    xref: RefCell<HashMap<u32, Entry>>,
    pub trailer: Dict,
    cache: RefCell<HashMap<u32, Obj>>,
    kept: Cell<usize>,
    packs: RefCell<HashMap<u32, Option<Rc<Pack>>>>,
    /// The colour spaces of the profiles met, by their objects, and how many bytes those were.
    profiles: RefCell<HashMap<u32, Option<Rc<Space>>>>,
    profiled: Cell<usize>,
    /// The objects being read now: one that needs itself is nothing.
    busy: RefCell<Vec<u32>>,
    rebuilt: Cell<bool>,
    pub crypt: Option<Crypt>,
    /// Where the newest of its tables is, and whether that is a stream.
    newest: (usize, bool),
    /// It is locked, and an empty password does not open it.
    pub locked: bool,
}

pub fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() {
        return None;
    }
    let first = needle[0];
    let mut i = 0;
    while i + needle.len() <= hay.len() {
        match hay[i..=hay.len() - needle.len()].iter().position(|&b| b == first) {
            Some(p) => {
                i += p;
                if &hay[i..i + needle.len()] == needle {
                    return Some(i);
                }
                i += 1;
            }
            None => return None,
        }
    }
    None
}

fn rfind(hay: &[u8], needle: &[u8]) -> Option<usize> {
    (0..=hay.len().checked_sub(needle.len())?).rev().find(|&i| &hay[i..i + needle.len()] == needle)
}

impl File {
    pub fn open(data: Vec<u8>) -> Result<File, String> {
        File::open_with(data, b"")
    }

    pub fn open_with(data: Vec<u8>, password: &[u8]) -> Result<File, String> {
        if find(&data[..data.len().min(2048)], b"%PDF-").is_none() && find(&data[data.len().saturating_sub(2048)..], b"startxref").is_none() {
            return Err("This is not a PDF file".into());
        }
        let mut f = File {
            data: Rc::new(data),
            xref: Default::default(),
            trailer: Dict::default(),
            cache: Default::default(),
            kept: Cell::new(0),
            packs: Default::default(),
            profiles: Default::default(),
            profiled: Cell::new(0),
            busy: Default::default(),
            rebuilt: Cell::new(false),
            crypt: None,
            newest: (0, false),
            locked: false,
        };
        if !f.read_tables() || !f.has_root() {
            f.xref.borrow_mut().clear();
            f.trailer = Dict::default();
            let found = f.rebuild();
            f.trailer = found;
        }
        if !f.has_root() {
            return Err("This PDF file is damaged: it does not say where its pages are".into());
        }
        // The lock's own dictionary is read before anything is deciphered, and so stays as written.
        if let Some(enc) = f.trailer.get("Encrypt").cloned() {
            let enc = f.resolve(&enc);
            if let Some(d) = enc.dict() {
                let id = f.resolve(f.trailer.get("ID").unwrap_or(&Obj::Null));
                let id = id.array().and_then(|a| a.first()).map(|o| f.resolve(o)).and_then(|o| o.bytes().map(|b| b.to_vec())).unwrap_or_default();
                match Crypt::open(d, &|o| f.resolve(o), &id, password)? {
                    Some(c) => {
                        f.crypt = Some(c);
                        // What was read so far was read as written; strings in it would be wrong.
                        let keep = f.trailer.get("Encrypt").and_then(|e| if let Obj::Ref(n, _) = e { Some(*n) } else { None });
                        f.cache.borrow_mut().retain(|n, _| Some(*n) == keep);
                        f.packs.borrow_mut().clear();
                    }
                    None => f.locked = true,
                }
            }
        }
        Ok(f)
    }

    /// What an update written after the file has to go on from: where its newest table is, and whether that
    /// is a stream. Nothing where the tables are wrong, and an update has to come with a whole one.
    pub fn newest(&self) -> Option<(usize, bool)> {
        (!self.rebuilt.get() && self.newest.0 > 0).then_some(self.newest)
    }

    /// Where every object is: its number, and the three fields a cross-reference stream has for it.
    pub fn places(&self) -> Vec<(u32, [usize; 3])> {
        let mut all: Vec<_> = self.xref.borrow().iter().map(|(n, e)| (*n, match *e { Entry::At(at) => [1, at, 0], Entry::In(stm, i) => [2, stm as usize, i as usize] })).collect();
        all.sort_unstable();
        all
    }

    /// The first number no object of the file has.
    pub fn next_number(&self) -> u32 {
        let said = self.trailer.get("Size").and_then(|o| o.int()).and_then(|n| u32::try_from(n).ok()).filter(|&n| n < 1 << 24).unwrap_or(1);
        self.xref.borrow().keys().max().map_or(1, |n| n.saturating_add(1)).max(said).max(1)
    }

    fn has_root(&self) -> bool {
        self.trailer.get("Root").map(|r| self.resolve(r)).is_some_and(|r| r.dict().is_some())
    }

    /// The document catalogue.
    pub fn root(&self) -> Obj {
        self.trailer.get("Root").map(|r| self.resolve(r)).unwrap_or(Obj::Null)
    }

    // ───────────────────────────── the tables ─────────────────────────────

    /// Follow `startxref` and every `/Prev` from it. False if that leads nowhere.
    fn read_tables(&mut self) -> bool {
        let data = self.data.clone();
        let tail = data.len().saturating_sub(4096);
        let Some(at) = rfind(&data[tail..], b"startxref") else { return false };
        let Some(first) = Lexer::new(&data, tail + at + 9, false).int().filter(|&o| o >= 0) else { return false };
        let mut seen = HashSet::default();
        let mut next = Some(first as usize);
        let mut any = false;
        while let Some(off) = next.take() {
            if off >= data.len() || !seen.insert(off) || seen.len() > 4096 {
                break;
            }
            let Some(d) = self.read_section(off) else { break };
            // Hybrid files: a table for old readers, and a stream with the objects they cannot see.
            if let Some(x) = d.get("XRefStm").and_then(|o| o.int()).filter(|&x| x > 0).map(|x| x as usize) {
                if x < data.len() && seen.insert(x) {
                    self.read_section(x);
                }
            }
            next = d.get("Prev").and_then(|o| o.int()).filter(|&p| p > 0).map(|p| p as usize);
            if !any {
                self.newest = (off, d.is("Type", "XRef"));
                self.trailer = d;
                any = true;
            } else {
                // What the newest trailer leaves out, older ones may say.
                for k in ["Root", "Info", "Encrypt", "ID"] {
                    if let (false, Some(v)) = (self.trailer.has(k), d.get(k)) {
                        self.trailer.set(k, v.clone());
                    }
                }
            }
        }
        any
    }

    /// One table (7.5.4) or cross-reference stream (7.5.8), and the dictionary that comes with it.
    /// Earlier sections were read first and are newer: what they say stands.
    fn read_section(&mut self, off: usize) -> Option<Dict> {
        let data = self.data.clone();
        let mut lx = Lexer::new(&data, off, true);
        if lx.take(b"xref") {
            loop {
                let before = lx.pos;
                let (Some(start), Some(count)) = (lx.int(), lx.int()) else {
                    lx.pos = before;
                    break;
                };
                if start < 0 || count < 0 {
                    return None;
                }
                for i in 0..count {
                    let (Some(at), Some(_generation)) = (lx.int(), lx.int()) else { return None };
                    let used = lx.take(b"n");
                    if !used && !lx.take(b"f") {
                        return None;
                    }
                    let num = start + i;
                    if used && at > 0 && num <= u32::MAX as i64 {
                        self.xref.borrow_mut().entry(num as u32).or_insert(Entry::At(at as usize));
                    }
                }
            }
            if !lx.take(b"trailer") {
                return None;
            }
            return lx.object()?.dict().cloned();
        }
        let (_, _, obj) = self.parse_at(off, None)?;
        let s = obj.stream()?.clone();
        let w = s.dict.get("W")?.nums();
        if w.len() < 3 || w.iter().any(|&n| !(0.0..=8.0).contains(&n)) {
            return None;
        }
        let w = [w[0] as usize, w[1] as usize, w[2] as usize];
        let width = w[0] + w[1] + w[2];
        if width == 0 {
            return None;
        }
        // Never deciphered: it is what says how to find the rest.
        let bytes = filter::decode(self, &s.dict, self.data[s.at..s.at + s.len].to_vec(), LARGEST).data;
        let size = s.dict.get("Size").and_then(|o| o.int()).unwrap_or(0);
        let index = s.dict.get("Index").map(|o| o.nums()).filter(|i| i.len() >= 2).unwrap_or_else(|| vec![0.0, size as f32]);
        let mut rows = bytes.chunks_exact(width);
        let field = |row: &[u8], from: usize, n: usize| row[from..from + n].iter().fold(0u64, |v, &b| v << 8 | b as u64);
        'all: for pair in index.chunks_exact(2) {
            let (start, count) = (pair[0] as i64, pair[1] as i64);
            for i in 0..count.max(0) {
                let Some(row) = rows.next() else { break 'all };
                let kind = if w[0] == 0 { 1 } else { field(row, 0, w[0]) };
                let (a, b) = (field(row, w[0], w[1]), field(row, w[0] + w[1], w[2]));
                let num = start + i;
                if !(0..=u32::MAX as i64).contains(&num) {
                    continue;
                }
                let entry = match kind {
                    1 if a > 0 => Entry::At(a as usize),
                    2 if a <= u32::MAX as u64 => Entry::In(a as u32, b as u32),
                    _ => continue,
                };
                self.xref.borrow_mut().entry(num as u32).or_insert(entry);
            }
        }
        Some(s.dict.clone())
    }

    /// Look through the whole file for objects, and take the last of each number: the tables
    /// were wrong or missing. Answers what trailers and the like said, as one dictionary.
    fn rebuild(&self) -> Dict {
        self.rebuilt.set(true);
        let data = self.data.clone();
        let d = &data[..];
        let mut found: HashMap<u32, Entry> = HashMap::default();
        let mut trailer = Dict::default();
        let mut catalogue = None;
        let mut packs = Vec::new();
        let mut i = 0;
        while let Some(p) = find(&d[i..], b"obj") {
            let at = i + p;
            i = at + 3;
            // "12 0 obj", and not the end of "endobj".
            if d.get(at + 3).is_some_and(|b| b.is_ascii_alphanumeric()) {
                continue;
            }
            let mut k = at;
            let back_over = |k: &mut usize, f: &dyn Fn(u8) -> bool| {
                let from = *k;
                while *k > 0 && f(d[*k - 1]) {
                    *k -= 1;
                }
                from - *k
            };
            if back_over(&mut k, &is_space) == 0 || back_over(&mut k, &|b| b.is_ascii_digit()) == 0 || back_over(&mut k, &is_space) == 0 {
                continue;
            }
            let end = k;
            if back_over(&mut k, &|b| b.is_ascii_digit()) == 0 || end - k > 10 {
                continue;
            }
            let Some(num) = std::str::from_utf8(&d[k..end]).ok().and_then(|s| s.parse::<u32>().ok()) else { continue };
            found.insert(num, Entry::At(k));
            // What kind of thing it is, where that matters for finding the rest.
            let mut lx = Lexer::new(d, at + 3, true);
            if lx.peek_word().is_empty() && d.get(lx.pos) == Some(&b'<') {
                if let Some(Obj::Dict(dict)) = lx.object() {
                    match dict.name("Type") {
                        Some("Catalog") => catalogue = Some(Obj::Ref(num, 0)),
                        Some("ObjStm") => packs.push(num),
                        Some("XRef") => {
                            for key in ["Root", "Info", "Encrypt", "ID"] {
                                if let Some(v) = dict.get(key) {
                                    trailer.set(key, v.clone());
                                }
                            }
                        }
                        _ => {}
                    }
                    i = lx.pos.max(i);
                }
            }
        }
        let mut i = 0;
        while let Some(p) = find(&d[i..], b"trailer") {
            i += p + 7;
            if let Some(Obj::Dict(dict)) = Lexer::new(d, i, true).object() {
                for key in ["Root", "Info", "Encrypt", "ID"] {
                    if let Some(v) = dict.get(key) {
                        trailer.set(key, v.clone());
                    }
                }
            }
        }
        *self.xref.borrow_mut() = found;
        self.cache.borrow_mut().clear();
        self.packs.borrow_mut().clear();
        // What lies in object streams is found through them; an object written out in the file
        // itself is taken to be the newer.
        for stm in packs {
            if let Some(pack) = self.pack(stm) {
                for (idx, (num, _)) in pack.at.iter().enumerate() {
                    self.xref.borrow_mut().entry(*num).or_insert(Entry::In(stm, idx as u32));
                }
            }
        }
        if !trailer.has("Root") || self.resolve(trailer.get("Root").unwrap_or(&Obj::Null)).dict().is_none() {
            if let Some(c) = catalogue {
                trailer.set("Root", c);
            } else {
                // The catalogue may lie in an object stream.
                let nums: Vec<u32> = self.xref.borrow().iter().filter(|e| matches!(e.1, Entry::In(..))).map(|e| *e.0).collect();
                if let Some(n) = nums.into_iter().find(|&n| self.get(n).dict().is_some_and(|d| d.is("Type", "Catalog"))) {
                    trailer.set("Root", Obj::Ref(n, 0));
                }
            }
        }
        trailer
    }

    // ───────────────────────────── objects ─────────────────────────────

    /// The object written at a place in the file: its number, generation and itself.
    fn parse_at(&self, off: usize, want: Option<u32>) -> Option<(u32, u16, Obj)> {
        let data = &self.data[..];
        let mut lx = Lexer::new(data, off, true);
        let (num, generation) = (lx.int()?, lx.int()?);
        if !lx.take(b"obj") || !(0..=u32::MAX as i64).contains(&num) || want.is_some_and(|w| w as i64 != num) {
            return None;
        }
        let (num, generation) = (num as u32, generation.clamp(0, 65535) as u16);
        let obj = match lx.next() {
            Tok::Obj(o) => o,
            Tok::Op(b"endobj") => Obj::Null,
            _ => return None,
        };
        let Obj::Dict(dict) = &obj else { return Some((num, generation, obj)) };
        if !lx.take(b"stream") {
            return Some((num, generation, obj));
        }
        // The bytes start after the end of the line the word is on.
        let mut at = lx.pos;
        if data.get(at) == Some(&b'\r') {
            at += 1;
        }
        if data.get(at) == Some(&b'\n') {
            at += 1;
        }
        let said = dict.get("Length").map(|l| self.resolve(l)).and_then(|l| l.int()).filter(|&l| l >= 0).map(|l| l as usize);
        let ends_at = |end: usize| {
            let mut e = end;
            while e < data.len() && e < end + 8 && is_space(data[e]) {
                e += 1;
            }
            data[e.min(data.len())..].starts_with(b"endstream") || data[e.min(data.len())..].starts_with(b"endobj")
        };
        let len = match said.filter(|&l| at.checked_add(l).is_some_and(|end| end <= data.len() && ends_at(end))) {
            Some(l) => l,
            None => {
                // The length is wrong: the stream goes as far as the word that ends it.
                let rest = &data[at.min(data.len())..];
                let mut end = find(rest, b"endstream").or_else(|| find(rest, b"endobj")).unwrap_or(rest.len());
                if end > 0 && rest[end - 1] == b'\n' {
                    end -= 1;
                }
                if end > 0 && rest[end - 1] == b'\r' {
                    end -= 1;
                }
                end
            }
        };
        let at = at.min(data.len());
        Some((num, generation, Obj::Stream(Rc::new(Stream { dict: (**dict).clone(), at, len: len.min(data.len() - at), id: (num, generation), own: None }))))
    }

    /// The object of a number; nothing if there is none, or if reading it needs itself.
    pub fn get(&self, num: u32) -> Obj {
        if let Some(o) = self.cache.borrow().get(&num) {
            return o.clone();
        }
        if self.busy.borrow().contains(&num) || self.busy.borrow().len() > 48 {
            return Obj::Null;
        }
        self.busy.borrow_mut().push(num);
        let (o, weight) = self.load(num);
        self.busy.borrow_mut().pop();
        if self.kept.get() + weight > KEPT {
            self.cache.borrow_mut().clear();
            self.kept.set(0);
        }
        self.kept.set(self.kept.get() + weight);
        self.cache.borrow_mut().insert(num, o.clone());
        o
    }

    /// An object and how much of the file it came from.
    fn load(&self, num: u32) -> (Obj, usize) {
        let entry = self.xref.borrow().get(&num).copied();
        match entry {
            Some(Entry::At(off)) => match self.parse_at(off, Some(num)) {
                Some((_, generation, o)) => {
                    let weight = match &o {
                        Obj::Array(a) => a.len() * 16,
                        Obj::Dict(d) => d.0.len() * 32,
                        _ => 64,
                    };
                    (self.deciphered(o, num, generation, 0), weight + 64)
                }
                None if !self.rebuilt.get() => {
                    // The table is wrong about this one, and so maybe about others.
                    self.rebuild();
                    self.load(num)
                }
                None => (Obj::Null, 0),
            },
            Some(Entry::In(stm, idx)) => {
                let Some(pack) = self.pack(stm) else { return (Obj::Null, 0) };
                let Some(&(_, off)) = pack.at.get(idx as usize).filter(|e| e.0 == num).or_else(|| pack.at.iter().find(|e| e.0 == num)) else { return (Obj::Null, 0) };
                let mut lx = Lexer::new(&pack.data, off, true);
                let o = match lx.next() {
                    Tok::Obj(o) => o,
                    _ => Obj::Null,
                };
                (o, (lx.pos - off) * 4 + 64)
            }
            None => (Obj::Null, 0),
        }
    }

    /// An object stream (7.5.7), unpacked once.
    fn pack(&self, stm: u32) -> Option<Rc<Pack>> {
        if let Some(p) = self.packs.borrow().get(&stm) {
            return p.clone();
        }
        let made = (|| {
            let o = self.get(stm);
            let s = o.stream()?;
            let n = self.resolve(s.dict.get("N")?).int()?.clamp(0, 1 << 22) as usize;
            let first = self.resolve(s.dict.get("First")?).int()?.max(0) as usize;
            let data = self.stream_bytes(s);
            let mut lx = Lexer::new(&data[..first.min(data.len())], 0, false);
            let mut at = Vec::new();
            for _ in 0..n {
                let (Some(num), Some(off)) = (lx.int(), lx.int()) else { break };
                if (0..=u32::MAX as i64).contains(&num) && off >= 0 {
                    at.push((num as u32, first + off as usize));
                }
            }
            Some(Rc::new(Pack { data, at }))
        })();
        self.packs.borrow_mut().insert(stm, made.clone());
        made
    }

    /// Follow references until there is something that is none.
    pub fn resolve(&self, o: &Obj) -> Obj {
        let mut cur = o.clone();
        for _ in 0..32 {
            match cur {
                Obj::Ref(n, _) => cur = self.get(n),
                other => return other,
            }
        }
        Obj::Null
    }

    /// What a key of a dictionary has, with references followed; nothing if it has none.
    pub fn at(&self, d: &Dict, key: &str) -> Obj {
        d.get(key).map(|o| self.resolve(o)).unwrap_or(Obj::Null)
    }

    /// The same under either of two names: inline images and some dictionaries have short ones.
    pub fn at2(&self, d: &Dict, key: &str, short: &str) -> Obj {
        match d.get(key).or_else(|| d.get(short)) {
            Some(o) => self.resolve(o),
            None => Obj::Null,
        }
    }

    /// The strings of an object written in the file itself are deciphered one by one.
    fn deciphered(&self, o: Obj, num: u32, generation: u16, depth: usize) -> Obj {
        let Some(c) = self.crypt.as_ref().filter(|c| c.strings != Method::None && depth < 64) else { return o };
        match o {
            Obj::Str(s) => Obj::Str(Rc::new(c.bytes(c.strings, &s, num, generation))),
            Obj::Array(a) if a.iter().any(|o| matches!(o, Obj::Str(_) | Obj::Array(_) | Obj::Dict(_))) => Obj::Array(Rc::new(a.iter().map(|o| self.deciphered(o.clone(), num, generation, depth + 1)).collect())),
            Obj::Dict(d) => Obj::Dict(Rc::new(self.deciphered_dict(&d, num, generation, depth))),
            Obj::Stream(s) => Obj::Stream(Rc::new(Stream { dict: self.deciphered_dict(&s.dict, num, generation, depth), at: s.at, len: s.len, id: s.id, own: None })),
            other => other,
        }
    }

    fn deciphered_dict(&self, d: &Dict, num: u32, generation: u16, depth: usize) -> Dict {
        Dict(d.0.iter().map(|(k, v)| (k.clone(), self.deciphered(v.clone(), num, generation, depth + 1))).collect())
    }

    /// The bytes of a stream as the file holds them, deciphered.
    pub fn raw(&self, s: &Stream) -> Vec<u8> {
        if let Some(own) = &s.own {
            return own.to_vec();
        }
        let bytes = &self.data[s.at..s.at + s.len];
        match &self.crypt {
            Some(c) if !s.dict.is("Type", "XRef") && !(s.dict.is("Type", "Metadata") && !c.metadata) => c.bytes(c.streams, bytes, s.id.0, s.id.1),
            _ => bytes.to_vec(),
        }
    }

    /// The bytes a stream stands for, its filters undone. A picture's own packing (JPEG and the
    /// like) is not undone here: see `stream_parts`.
    pub fn stream_bytes(&self, s: &Stream) -> Vec<u8> {
        filter::decode(self, &s.dict, self.raw(s), LARGEST).data
    }

    /// The same, with the filter that was left to do, if it is one that makes a picture.
    pub fn stream_parts(&self, s: &Stream, most: usize) -> filter::Decoded {
        filter::decode(self, &s.dict, self.raw(s), most)
    }

    /// The colour space of a profile for `n` numbers (8.6.5.5), read once; none if it is broken.
    pub(super) fn profile(&self, s: &Stream, n: i64) -> Option<Rc<Space>> {
        if let Some(known) = self.profiles.borrow().get(&s.id.0) {
            return known.clone().filter(|k| k.n() as i64 == n);
        }
        let room = PROFILES.saturating_sub(self.profiled.get()).min(icc::LARGEST);
        let data = if room > 0 && matches!(n, 1 | 3 | 4) { self.stream_parts(s, room).data } else { Vec::new() };
        self.profiled.set(self.profiled.get() + data.len());
        let made = Profile::read(&data, n as usize).map(profiled);
        self.profiles.borrow_mut().insert(s.id.0, made.clone());
        made
    }

    /// How many objects the tables know of.
    pub fn count(&self) -> usize {
        self.xref.borrow().len()
    }
}
