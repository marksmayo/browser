//! Reading the tables of an SQLite database, which is what other browsers keep their history in.
//!
//! Only what that takes: the rows of ordinary tables, each once, with the columns asked for. There
//! is no SQL here, no index is read and nothing is ever written, so a library (all of SQLite, in C,
//! or a wrapper of it) would be a great deal of code for it.
//!
//! The file is opened as any file is and read into memory: no lock is taken, so a browser that is
//! running is not kept from its own history. What it has written but not yet put into the database
//! itself is in the log beside it (`-wal`), which is read too, as far as its checksums say that it
//! is whole. If either file changed while it was read, it is read again.
//!
//! The bytes are taken for what anybody may have written. Every page is used once at most, so
//! what points in circles ends, and no row costs more than its bytes; what makes no sense is
//! passed over and counted.

use crate::map::HashMap;
use std::borrow::Cow;
use std::io::Read;
use std::path::{Path, PathBuf};

/// A database longer than this is not read, nor a log, nor a row.
const MOST_MAIN: u64 = 512 << 20;
const MOST_LOG: u64 = 128 << 20;
const MOST_ROW: u64 = 4 << 20;

#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Null,
    Int(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

impl Val {
    pub fn int(&self) -> Option<i64> {
        match self {
            Val::Int(i) => Some(*i),
            // A whole number in a column of fractions is kept as either.
            Val::Real(r) if r.is_finite() => Some(r.floor() as i64),
            _ => None,
        }
    }

    pub fn real(&self) -> Option<f64> {
        match self {
            Val::Int(i) => Some(*i as f64),
            Val::Real(r) if r.is_finite() => Some(*r),
            _ => None,
        }
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            Val::Text(t) => Some(t),
            _ => None,
        }
    }
}

struct Table {
    root: u32,
    /// The columns as they stand in a row, and which of them is only another name for the row's number.
    columns: Vec<String>,
    number: Option<usize>,
}

pub struct Db {
    main: Vec<u8>,
    log: Vec<u8>,
    /// The pages that are in the log, each with where its latest version begins.
    newer: HashMap<u32, usize>,
    page: usize,
    /// How much of a page is used: some databases keep room at the end for something else.
    usable: usize,
    pages: u32,
    /// How text is written: 1 is UTF-8, 2 and 3 are UTF-16 with the low or the high byte first.
    letters: u8,
    tables: HashMap<String, Table>,
}

fn be16(b: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_be_bytes(b.get(at..at.checked_add(2)?)?.try_into().ok()?) as usize)
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

/// A number of one to nine bytes, seven bits in each but the ninth. Moves `at` past it.
fn varint(b: &[u8], at: &mut usize) -> Option<u64> {
    let mut v = 0u64;
    for i in 0..9 {
        let byte = *b.get(*at)?;
        *at += 1;
        if i == 8 {
            return Some(v << 8 | byte as u64);
        }
        v = v << 7 | (byte & 127) as u64;
        if byte < 128 {
            break;
        }
    }
    Some(v)
}

/// The words, signs and quoted names of a piece of SQL, without its comments.
fn words(sql: &str) -> Vec<String> {
    let c: Vec<char> = sql.chars().collect();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < c.len() {
        let from = i;
        match c[i] {
            w if w.is_whitespace() => i += 1,
            '-' if c.get(i + 1) == Some(&'-') => i += c[i..].iter().position(|&x| x == '\n').unwrap_or(c.len() - i),
            '/' if c.get(i + 1) == Some(&'*') => i = (i + 2..c.len()).find(|&k| c[k] == '*' && c.get(k + 1) == Some(&'/')).map_or(c.len(), |k| k + 2),
            q @ ('"' | '\'' | '`' | '[') => {
                let end = if q == '[' { ']' } else { q };
                let mut name = String::from("\u{0}");
                i += 1;
                while i < c.len() {
                    if c[i] == end {
                        i += 1;
                        // Written twice, it stands for itself.
                        if end == ']' || c.get(i) != Some(&end) {
                            break;
                        }
                    }
                    name.push(c[i]);
                    i += 1;
                }
                out.push(name);
            }
            x if x.is_alphanumeric() || x == '_' || x == '$' => {
                while i < c.len() && (c[i].is_alphanumeric() || matches!(c[i], '_' | '$')) {
                    i += 1;
                }
                out.push(c[from..i].iter().collect());
            }
            x => {
                i += 1;
                out.push(x.to_string());
            }
        }
    }
    out
}

/// The columns that a `CREATE TABLE` names, in order, and which of them stands for the row's number.
fn columns(sql: &str) -> (Vec<String>, Option<usize>) {
    let words = words(sql);
    let from = words.iter().position(|w| w == "(").map_or(words.len(), |i| i + 1);
    let (mut deep, mut defs) = (0, vec![Vec::new()]);
    for w in &words[from..] {
        match w.as_str() {
            ")" if deep == 0 => break,
            "," if deep == 0 => {
                defs.push(Vec::new());
                continue;
            }
            "(" => deep += 1,
            ")" => deep -= 1,
            _ => {}
        }
        defs.last_mut().expect("there is one to begin with").push(w.as_str());
    }
    let (mut names, mut number, mut whole) = (Vec::<String>::new(), None, Vec::new());
    for d in defs {
        let Some(first) = d.first() else { continue };
        let says = |word: &str| d.iter().position(|w| w.eq_ignore_ascii_case(word));
        let plain = |w: &str| w.trim_start_matches('\u{0}').to_ascii_lowercase();
        if ["constraint", "primary", "unique", "check", "foreign"].iter().any(|k| first.eq_ignore_ascii_case(k)) {
            // PRIMARY KEY (id) below the columns says the same as beside one.
            if let (Some(k), None) = (says("primary"), number) {
                if let [_, open, name, close, ..] = d[k + 1..] {
                    if open == "(" && close == ")" {
                        number = names.iter().position(|n| *n == plain(name)).filter(|i| whole.contains(i));
                    }
                }
            }
            continue;
        }
        // What is worked out as it is asked for is not in the rows.
        if says("generated").is_some() && says("stored").is_none() {
            continue;
        }
        if d.get(1).is_some_and(|t| t.eq_ignore_ascii_case("integer")) {
            whole.push(names.len());
            if says("primary").is_some() {
                number = Some(names.len());
            }
        }
        names.push(plain(first));
    }
    (names, number)
}

/// A file as it is now, or nothing where there is none.
fn slurp(path: &Path, most: u64) -> Result<Vec<u8>, String> {
    let said = |e: std::io::Error| match (e.kind(), e.raw_os_error()) {
        // Windows: in use by another program, as a whole or in part.
        (_, Some(32 | 33)) if cfg!(windows) => format!("{} is in use: close the browser it belongs to and try again", path.display()),
        _ => format!("{}: {e}", path.display()),
    };
    let f = std::fs::File::open(path).map_err(said)?;
    let long = || format!("{}: too large to be read", path.display());
    if f.metadata().map_err(said)?.len() > most {
        return Err(long());
    }
    let mut out = Vec::new();
    f.take(most + 1).read_to_end(&mut out).map_err(said)?;
    if out.len() as u64 > most { Err(long()) } else { Ok(out) }
}

fn beside(path: &Path, what: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(what);
    PathBuf::from(name)
}

impl Db {
    /// Read a database as it is just now. Nothing is written, and nobody is kept from it.
    pub fn open(path: &Path) -> Result<Db, String> {
        let (log, journal) = (beside(path, "-wal"), beside(path, "-journal"));
        let sign = || [path, &log].map(|p| std::fs::metadata(p).ok().map(|m| (m.len(), m.modified().ok())));
        for _ in 0..4 {
            let before = sign();
            // Old pages are in this while new ones are being put in their place.
            let halfway = std::fs::File::open(&journal).is_ok_and(|mut f| {
                let mut head = [0u8; 8];
                f.read_exact(&mut head).is_ok() && head == [0xd9, 0xd5, 0x05, 0xf9, 0x20, 0xa1, 0x63, 0xd7]
            });
            let main = slurp(path, MOST_MAIN)?;
            let wal = if log.is_file() { slurp(&log, MOST_LOG)? } else { Vec::new() };
            if !halfway && sign() == before {
                return Db::of(main, wal).ok_or_else(|| format!("{}: not a database that Swish can read", path.display()));
            }
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
        Err(format!("{} is being written to: close the browser it belongs to and try again", path.display()))
    }

    fn of(main: Vec<u8>, log: Vec<u8>) -> Option<Db> {
        if !main.starts_with(b"SQLite format 3\0") || main.len() < 100 {
            return None;
        }
        let page = match be16(&main, 16)? {
            1 => 65536,
            n => n,
        };
        let usable = page.checked_sub(main[20] as usize)?;
        if !page.is_power_of_two() || page < 512 || usable < 480 {
            return None;
        }
        let pages = (main.len() / page) as u32;
        let mut db = Db { letters: main[59], main, log, newer: HashMap::default(), page, usable, pages, tables: HashMap::default() };
        // Only a database that is written by way of a log has one that counts.
        if db.main[19] == 2 {
            db.read_log();
        }
        let mut found = Vec::new();
        db.walk(1, &mut |_, row| {
            if let [Val::Text(kind), Val::Text(name), Val::Int(root), Val::Text(sql)] = &db.row(0, row, &[Some(0), Some(1), Some(3), Some(4)], None)[..] {
                if kind == "table" && *root > 0 && *root <= u32::MAX as i64 {
                    let (columns, number) = columns(sql);
                    found.push((name.to_ascii_lowercase(), Table { root: *root as u32, columns, number }));
                }
            }
        })?;
        db.tables.extend(found);
        Some(db)
    }

    /// Find the pages in the log: of every change that was finished, and as far as the sums are right.
    fn read_log(&mut self) {
        let log = &self.log;
        let (Some(magic), Some(size)) = (be32(log, 0), be32(log, 8)) else { return };
        if magic & !1 != 0x377f_0682 || size as usize != self.page || log.len() < 32 {
            return;
        }
        let sum = |(mut a, mut b): (u32, u32), bytes: &[u8]| {
            let word = |w: &[u8]| {
                let w = [w[0], w[1], w[2], w[3]];
                if magic & 1 == 1 { u32::from_be_bytes(w) } else { u32::from_le_bytes(w) }
            };
            for pair in bytes.chunks_exact(8) {
                a = a.wrapping_add(word(pair)).wrapping_add(b);
                b = b.wrapping_add(word(&pair[4..])).wrapping_add(a);
            }
            (a, b)
        };
        let mut so_far = sum((0, 0), &log[..24]);
        if (be32(log, 24), be32(log, 28)) != (Some(so_far.0), Some(so_far.1)) {
            return;
        }
        let mut waiting = Vec::new();
        for (i, frame) in log[32..].chunks_exact(24 + self.page).enumerate() {
            so_far = sum(sum(so_far, &frame[..8]), &frame[24..]);
            // What is left of an older log follows the new one, with other numbers in it.
            if frame[8..16] != log[16..24] || (be32(frame, 16), be32(frame, 20)) != (Some(so_far.0), Some(so_far.1)) {
                break;
            }
            waiting.push((be32(frame, 0).unwrap_or(0), 32 + i * (24 + self.page) + 24));
            // The last page of a change says how many pages there are after it.
            if let Some(pages) = be32(frame, 4).filter(|&n| n > 0) {
                self.newer.extend(waiting.drain(..));
                // (No more than can be there: it is what the pages are counted by.)
                self.pages = pages.min(((self.main.len() + self.log.len()) / self.page) as u32);
            }
        }
    }

    fn page(&self, n: u32) -> Option<&[u8]> {
        if n == 0 || n > self.pages {
            return None;
        }
        match self.newer.get(&n) {
            Some(&at) => self.log.get(at..at + self.page),
            None => self.main.get((n as usize - 1).checked_mul(self.page)?..(n as usize).checked_mul(self.page)?),
        }
    }

    /// Go through the rows of a table: the number of each, and its bytes. Answers how many things
    /// made no sense and were passed over, or `None` if it is no table at all.
    fn walk(&self, root: u32, each: &mut dyn FnMut(i64, &[u8])) -> Option<usize> {
        self.page(root)?;
        let mut used = vec![false; self.pages as usize + 1];
        let mut bad = 0;
        let mut ahead = vec![root];
        while let Some(n) = ahead.pop() {
            let fresh = used.get_mut(n as usize).is_some_and(|u| !std::mem::replace(u, true));
            let Some(p) = self.page(n).filter(|_| fresh) else {
                bad += 1;
                continue;
            };
            // The first page begins with what is said of the whole database.
            let head = if n == 1 { 100 } else { 0 };
            let (kind, cells) = (p[head], be16(p, head + 3)?);
            let cell = |i: usize| be16(p, head + if kind == 5 { 12 } else { 8 } + 2 * i).filter(|&at| at < self.usable);
            match kind {
                5 => {
                    // The pages below, in order; the last is taken first from the pile.
                    ahead.extend(be32(p, head + 8));
                    let from = ahead.len();
                    // A page has no room for more than these.
                    for i in 0..cells.min(self.usable / 6) {
                        match cell(i).and_then(|at| be32(p, at)) {
                            Some(below) => ahead.push(below),
                            None => bad += 1,
                        }
                    }
                    ahead[from..].reverse();
                }
                13 => {
                    let mut room = self.usable;
                    for i in 0..cells.min(self.usable / 4) {
                        match cell(i).and_then(|at| self.cell(&p[..self.usable], at, &mut room, &mut used)) {
                            Some((number, row)) => each(number, &row),
                            None => bad += 1,
                        }
                    }
                }
                _ if n == root => return None,
                _ => bad += 1,
            }
        }
        Some(bad)
    }

    /// A row of a page: its number and its bytes, which may go on in pages of their own. `room` is
    /// what the rows of one page may still have of it: they do not overlap.
    fn cell<'a>(&self, p: &'a [u8], mut at: usize, room: &mut usize, used: &mut [bool]) -> Option<(i64, Cow<'a, [u8]>)> {
        let size = varint(p, &mut at).filter(|&s| s <= MOST_ROW)? as usize;
        let number = varint(p, &mut at)? as i64;
        let (most, least) = (self.usable - 35, (self.usable - 12) * 32 / 255 - 23);
        let here = if size <= most {
            size
        } else {
            let fill = least + (size - least) % (self.usable - 4);
            if fill <= most { fill } else { least }
        };
        *room = room.checked_sub(here)?;
        let row = p.get(at..at + here)?;
        if here == size {
            return Some((number, Cow::Borrowed(row)));
        }
        let (mut row, mut next) = (row.to_vec(), be32(p, at + here)?);
        while row.len() < size {
            let more = self.page(next)?;
            if std::mem::replace(used.get_mut(next as usize)?, true) {
                return None;
            }
            next = be32(more, 0)?;
            row.extend_from_slice(&more[4..self.usable.min(4 + size - row.len())]);
        }
        Some((number, Cow::Owned(row)))
    }

    /// The columns asked for of a row, by where they stand. One that is not there is `Null`, and so
    /// is one that makes no sense.
    fn row(&self, number: i64, row: &[u8], want: &[Option<usize>], own: Option<usize>) -> Vec<Val> {
        let mut out = vec![Val::Null; want.len()];
        let most = want.iter().flatten().max().map_or(0, |m| m + 1);
        let mut at = 0;
        let Some(head) = varint(row, &mut at).map(|h| h as usize).filter(|&h| h <= row.len()) else { return out };
        let mut from = head;
        for i in 0..most {
            if at >= head {
                break;
            }
            let Some(kind) = varint(&row[..head], &mut at) else { break };
            let size = match kind {
                0 | 8 | 9 => 0,
                1..=4 => kind as usize,
                5 => 6,
                6 | 7 => 8,
                10 | 11 => break,
                n => ((n - 12) / 2).min(MOST_ROW + 1) as usize,
            };
            let Some(b) = row.get(from..from + size) else { break };
            from += size;
            for (k, _) in want.iter().enumerate().filter(|w| *w.1 == Some(i)) {
                out[k] = match kind {
                    0 if own == Some(i) => Val::Int(number),
                    0 => Val::Null,
                    7 => Val::Real(f64::from_be_bytes(b.try_into().unwrap_or_default())),
                    8 | 9 => Val::Int(kind as i64 - 8),
                    1..=6 => Val::Int(b[1..].iter().fold(b[0] as i8 as i64, |v, &b| v << 8 | b as i64)),
                    n if n % 2 == 0 => Val::Blob(b.to_vec()),
                    _ => Val::Text(self.letters(b)),
                };
            }
        }
        out
    }

    fn letters(&self, b: &[u8]) -> String {
        let wide = |f: fn([u8; 2]) -> u16| String::from_utf16_lossy(&b.chunks_exact(2).map(|p| f([p[0], p[1]])).collect::<Vec<_>>());
        match self.letters {
            2 => wide(u16::from_le_bytes),
            3 => wide(u16::from_be_bytes),
            _ => String::from_utf8_lossy(b).into_owned(),
        }
    }

    pub fn has(&self, table: &str) -> bool {
        self.tables.contains_key(table)
    }

    /// Go through a table, with these columns of every row. Answers how much was passed over because it
    /// made no sense, or `None` if there is no such table.
    pub fn each(&self, table: &str, want: &[&str], mut f: impl FnMut(&[Val])) -> Option<usize> {
        let t = self.tables.get(table)?;
        let places: Vec<Option<usize>> = want.iter().map(|w| t.columns.iter().position(|c| c.eq_ignore_ascii_case(w))).collect();
        self.walk(t.root, &mut |number, row| f(&self.row(number, row, &places, t.number)))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// One of the databases in `samples`, which Python made (see `make.py` there).
    pub fn sample(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/places/samples").join(name)
    }

    fn put(out: &mut Vec<u8>, v: u64) {
        let n = (1..9).find(|n| v >> (7 * n) == 0).expect("no test has a number of nine bytes");
        (0..n).rev().for_each(|i| out.push((v >> (7 * i)) as u8 & 127 | if i > 0 { 128 } else { 0 }));
    }

    fn leaf(rows: &[Vec<Val>], head: usize) -> Vec<u8> {
        let mut p = vec![0u8; 4096];
        let mut end = p.len();
        for (i, row) in rows.iter().enumerate() {
            let (mut kinds, mut body) = (Vec::new(), Vec::new());
            for v in row {
                match v {
                    Val::Null => put(&mut kinds, 0),
                    Val::Int(i) => (put(&mut kinds, 6), body.extend(i.to_be_bytes())).1,
                    Val::Real(r) => (put(&mut kinds, 7), body.extend(r.to_be_bytes())).1,
                    Val::Text(t) => (put(&mut kinds, 13 + 2 * t.len() as u64), body.extend(t.as_bytes())).1,
                    Val::Blob(b) => (put(&mut kinds, 12 + 2 * b.len() as u64), body.extend(b)).1,
                }
            }
            let mut cell = Vec::new();
            put(&mut cell, (1 + kinds.len() + body.len()) as u64);
            put(&mut cell, i as u64 + 1);
            put(&mut cell, 1 + kinds.len() as u64);
            cell.extend(kinds);
            cell.extend(body);
            end -= cell.len();
            p[end..end + cell.len()].copy_from_slice(&cell);
            p[head + 8 + 2 * i..head + 10 + 2 * i].copy_from_slice(&(end as u16).to_be_bytes());
        }
        assert!(end > head + 8 + 2 * rows.len(), "one page has to do");
        p[head] = 13;
        p[head + 3..head + 5].copy_from_slice(&(rows.len() as u16).to_be_bytes());
        p
    }

    /// A small database of these tables, for what has to have the times of today in it.
    pub fn make(tables: &[(&str, Vec<Vec<Val>>)]) -> Vec<u8> {
        let text = |t: &str| Val::Text(t.to_string());
        let named = |sql: &str| sql.split(['(', ' ']).nth(2).unwrap().to_string();
        let all: Vec<Vec<Val>> = tables.iter().enumerate().map(|(i, t)| vec![text("table"), text(&named(t.0)), text(&named(t.0)), Val::Int(i as i64 + 2), text(t.0)]).collect();
        let mut out = leaf(&all, 100);
        out[..16].copy_from_slice(b"SQLite format 3\0");
        out[16..20].copy_from_slice(&[16, 0, 1, 1]);
        out[59] = 1;
        tables.iter().for_each(|t| out.extend(leaf(&t.1, 0)));
        out
    }

    #[test]
    fn the_columns_of_a_table_are_known_by_what_made_it() {
        let of = |sql: &str| {
            let (names, number) = columns(sql);
            (names.join(" "), number)
        };
        assert_eq!(of("CREATE TABLE urls(id INTEGER PRIMARY KEY AUTOINCREMENT,url LONGVARCHAR,\"Last, one\" NUMERIC(3, 4) DEFAULT (1+(2)) NOT NULL)"), ("id url last, one".into(), Some(0)));
        assert_eq!(of("CREATE TABLE [a (b] ( `x` TEXT, -- a, comment\n y INTEGER /* , z */, 'w', PRIMARY KEY (y), UNIQUE (x, y))"), ("x y w".into(), Some(1)));
        assert_eq!(of("CREATE TABLE t(a INT PRIMARY KEY, b INTEGER, c GENERATED ALWAYS AS (a, b) VIRTUAL, d, CONSTRAINT k PRIMARY KEY (b, a))"), ("a b d".into(), None));
        assert_eq!((of("CREATE TABLE t AS SELECT"), of("")), ((String::new(), None), (String::new(), None)));
        assert_eq!(of("CREATE TABLE t(a, \"b"), ("a b".into(), None));
    }

    #[test]
    fn rows_of_every_kind_are_read() {
        // Pages of 512 bytes, so that there are pages above pages, and long rows go on in others.
        for name in ["kinds.db", "kinds16.db"] {
            let db = Db::open(&sample(name)).unwrap();
            let mut rows = Vec::new();
            assert_eq!(db.each("kinds", &["id", "n", "t", "later", "r", "b", "none"], |v| rows.push(v.to_vec())), Some(0), "{name}");
            assert_eq!(rows.len(), 300);
            for (i, r) in rows.iter().enumerate() {
                let i = i as i64 + 1;
                assert_eq!(r[0], Val::Int(i));
                let n = [0, 1, -1, 127, -128, 300, -70_000, 1 << 40, i64::MIN, i64::MAX][i as usize % 10];
                assert_eq!(r[1], Val::Int(n), "{i}");
                let t = if matches!(i, 100 | 200) { "long é ".repeat(2 * i as usize) } else { format!("row {i} \u{1F310}") };
                assert!(r[2] == Val::Text(t), "{i}");
                assert_eq!(r[3], if i > 290 { Val::Text("late".into()) } else { Val::Null }, "a column that came later is in the later rows only");
                assert_eq!(r[4], Val::Real(i as f64 / 4.0 + 0.1));
                assert_eq!((&r[5], &r[6]), (&Val::Blob(vec![i as u8; 3]), &Val::Null));
            }
            assert!(db.each("other", &["id"], |_| ()).is_none() && db.has("kinds") && !db.has("an_index"));
        }
    }

    #[test]
    fn what_is_still_in_the_log_is_read_as_far_as_it_is_whole() {
        let read = |main: &[u8], log: &[u8]| {
            let mut out = Vec::new();
            Db::of(main.to_vec(), log.to_vec()).unwrap().each("t", &["v"], |v| out.extend(v[0].int()));
            out
        };
        let (main, log) = (std::fs::read(sample("log.db")).unwrap(), std::fs::read(sample("log.db-wal")).unwrap());
        // 200 rows were in the database, then one was changed and 100 added, then ten more.
        let (first, all): (Vec<i64>, Vec<i64>) = ((1..=200).collect(), (1..=310).map(|i| if i == 7 { -7 } else { i }).collect());
        assert_eq!(read(&main, &[]), first);
        assert_eq!(read(&main, &log), all);
        let mut out = Vec::new();
        Db::open(&sample("log.db")).unwrap().each("t", &["v"], |v| out.extend(v[0].int()));
        assert_eq!(out, all);
        // A change that is not there to its end, or whose bytes are not what was written, did not happen.
        assert_eq!(read(&main, &log[..log.len() - 1]), all[..300]);
        let mut bad = log.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert_eq!(read(&main, &bad), all[..300]);
        bad = log.clone();
        bad[40] ^= 1;
        assert_eq!(read(&main, &bad), first);
        bad = log;
        bad[30] ^= 1;
        assert_eq!(read(&main, &bad), first);
    }

    #[test]
    fn nonsense_neither_stops_it_nor_keeps_it_for_ever() {
        assert!(Db::of(b"SQLite format 3\0".to_vec(), Vec::new()).is_none());
        assert!(Db::open(&sample("make.py")).err().unwrap().contains("not a database"));
        assert!(Db::open(&sample("none.db")).is_err());
        let (main, log) = (std::fs::read(sample("log.db")).unwrap(), std::fs::read(sample("log.db-wal")).unwrap());
        let kinds = std::fs::read(sample("kinds.db")).unwrap();
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut next = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        for round in 0..300 {
            let (mut main, log) = if round % 2 == 0 { (main.clone(), log.clone()) } else { (kinds.clone(), Vec::new()) };
            for _ in 0..1 + next(40) {
                // At the heads of pages as often as anywhere: that is where the harm is done.
                let at = if next(2) == 0 { next(main.len() / 512) * 512 + next(24) } else { next(main.len()) };
                main[at] = [0, 1, 5, 13, 127, 128, 255, next(256) as u8][next(8)];
            }
            if next(4) == 0 {
                main.truncate(next(main.len()));
            }
            if let Some(db) = Db::of(main, log) {
                let mut n = 0;
                for name in db.tables.keys() {
                    db.each(name, &["id", "n", "t", "v", "b"], |_| n += 1);
                }
                assert!(n < 100_000);
            }
        }
        // A page that is its own child, and rows that are all the same bytes.
        let mut round = make(&[("CREATE TABLE t(v)", vec![vec![Val::Int(1)]])]);
        round[4096] = 5;
        round[4096 + 8..4096 + 12].copy_from_slice(&2u32.to_be_bytes());
        let (mut n, db) = (0, Db::of(round, Vec::new()).unwrap());
        assert!(db.each("t", &["v"], |_| n += 1).is_some_and(|bad| bad > 0) && n == 0);
        let mut same = make(&[("CREATE TABLE t(v)", vec![vec![Val::Text("x".repeat(3000))]])]);
        same[4096 + 4] = 200;
        for i in 1..200 {
            same.copy_within(4096 + 8..4096 + 10, 4096 + 8 + 2 * i);
        }
        assert_eq!(Db::of(same, Vec::new()).unwrap().each("t", &["v"], |_| n += 1), Some(199));
        assert_eq!(n, 1);
    }
}
