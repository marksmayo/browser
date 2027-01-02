//! How the places are kept on the disk, and what is asked of them.
//!
//! Two files in the profile folder, and a third that only says whose turn it is:
//!
//! - `history.log`: every visit, one line each, only ever added to. A line that is torn or makes
//!   no sense is passed over, so nothing that goes wrong with one line costs the others. Now and
//!   then the log is written out afresh without what has expired or been forgotten; the file it
//!   takes the place of stays beside it as `history.log.bak`.
//! - `bookmarks.json`: the tree of bookmarks. It is written to a file of another name that then
//!   takes its place, and the one before it stays as `bookmarks.json.bak`. A file that cannot be
//!   read is never written over: it is set aside as `bookmarks.json.corrupt-<time>`.
//! - `places.lock`: held (with the system's own file lock, which goes when the program does)
//!   while either file is changed, and the file is read again first, so that windows add to
//!   what the others wrote and do not undo it.

use crate::map::{HashMap, HashSet};
use serde_json::{json, Value};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

pub const DAY: i64 = 86400;
/// A visit is forgotten after this many days.
pub const KEEP_DAYS: i64 = 90;
/// And no more visits are kept than this: the oldest go first.
pub const MOST_VISITS: usize = 250_000;
/// A visit counts half as much for every thirty days gone by.
const HALF_LIFE: f64 = 30.0 * DAY as f64;
/// Scores are reckoned from here, so that they can be added up as visits come.
const EPOCH: i64 = 1_700_000_000;

/// How a place was reached.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum How {
    /// A link was followed, or a script went there.
    Link,
    /// Its address was typed, or chosen from what the address field offered.
    Typed,
    /// It was chosen from the bookmarks.
    Marked,
}

impl How {
    fn letter(self) -> char {
        match self {
            How::Link => 'l',
            How::Typed => 't',
            How::Marked => 'b',
        }
    }

    fn of(s: &str) -> How {
        match s {
            "t" => How::Typed,
            "b" => How::Marked,
            _ => How::Link,
        }
    }

    /// How much a visit counts for: a typed address shows that the place is wanted.
    fn weight(self) -> f64 {
        match self {
            How::Link => 1.0,
            How::Typed => 2.0,
            How::Marked => 1.5,
        }
    }
}

pub struct Place {
    pub url: String,
    pub title: String,
    pub visits: u32,
    pub typed: u32,
    /// When it was last gone to.
    pub last: i64,
    /// The visits added up, each weighted by how it was reached and by when (see `frecency`).
    score: f64,
    /// The address without its scheme and the title, in small letters: what typed text is looked for in.
    key: String,
}

#[derive(Clone, Copy)]
pub struct Visit {
    pub place: u32,
    pub at: i64,
    pub how: How,
}

/// A visit as the history page lists it.
#[derive(Debug, PartialEq)]
pub struct Row<'a> {
    pub url: &'a str,
    pub title: &'a str,
    pub at: i64,
}

/// A place offered for what is typed in the address field.
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub url: String,
    pub title: String,
    pub marked: bool,
    pub score: f64,
}

fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}

/// An address without what nobody types: the scheme and "www.".
pub fn bare(url: &str) -> &str {
    let u = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")).unwrap_or(url);
    u.strip_prefix("www.").unwrap_or(u)
}

fn key_of(url: &str, title: &str) -> String {
    format!("{}\n{}", bare(url).to_lowercase(), title.to_lowercase())
}

/// Can an address be a bookmark? One that is a script can (see `is_script`): whoever shows it or
/// goes to it has to treat it as what it is.
pub fn may_mark(url: &str) -> bool {
    url::Url::parse(url).is_ok()
}

/// Is an address a script rather than a place? Such a bookmark is never gone to: it runs, when
/// the user chooses it, in the web page on show and nowhere else (`shell::bar`, `Page::run_mark`).
pub fn is_script(url: &str) -> bool {
    // As the address is read, not as it is written: " JavaScript:" and "java\nscript:" are scripts too.
    url::Url::parse(url).is_ok_and(|u| u.scheme() == "javascript")
}

/// The code of a bookmark that is a script.
pub fn script(url: &str) -> Option<String> {
    let u = url::Url::parse(url).ok().filter(|u| u.scheme() == "javascript")?;
    Some(crate::downloads::unpercent(&u.as_str()["javascript:".len()..]))
}

/// The tags written in a line, with commas between them: each once, whatever the case of its letters.
pub fn tags_of(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for tag in text.split(',').map(flat).filter(|t| !t.is_empty()) {
        if !out.iter().any(|o| o.to_lowercase() == tag.to_lowercase()) {
            out.push(tag);
        }
    }
    out
}

/// Words as they stand in an address, where nothing in them means anything but itself.
fn encoded(words: &str) -> String {
    words.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// The address of a bookmark with words put where it says `%s` (and, just as they are, where it
/// says `%S`). `None` if it has no place for them, or if they would make it an address of
/// somewhere else.
fn filled(url: &str, words: &str) -> Option<String> {
    if !url.contains("%s") && !url.contains("%S") {
        return words.is_empty().then(|| url.to_string());
    }
    let out = url.replace("%s", &encoded(words)).replace("%S", words);
    let (from, to) = (url::Url::parse(url).ok()?, url::Url::parse(&out).ok()?);
    (from.scheme() == to.scheme() && from.host_str() == to.host_str() && from.port() == to.port()).then_some(out)
}

/// Does `word` begin a word of `hay`? Both in small letters.
pub fn begins_word(hay: &str, word: &str) -> bool {
    if word.is_empty() {
        return true;
    }
    let mut from = 0;
    while let Some(i) = hay[from..].find(word) {
        let at = from + i;
        let whole = hay[..at].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
        // Inside a word counts too when what is typed is not itself the beginning of a word (".com", "/docs").
        if whole || !word.starts_with(char::is_alphanumeric) {
            return true;
        }
        from = at + hay[at..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

/// Text that fits on a line of the log: nothing in it that ends a line or a field.
pub(super) fn flat(s: &str) -> String {
    s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().trim().to_string()
}

#[derive(Default)]
pub struct History {
    pub places: Vec<Place>,
    /// In the order of their times.
    pub visits: Vec<Visit>,
    index: HashMap<u64, u32>,
    /// How much of the log has been taken in, and the first line of the log that it was.
    seen: u64,
    stamp: String,
    /// Lines of the log that writing it afresh would drop, of how many; and those that made no sense.
    waste: usize,
    lines: usize,
    pub bad: usize,
    /// Visits were taken away: the places are to be counted again.
    stale: bool,
}

impl History {
    fn place(&mut self, url: &str) -> u32 {
        let h = fnv(url);
        if let Some(&i) = self.index.get(&h) {
            return i;
        }
        self.places.push(Place { url: url.to_string(), title: String::new(), visits: 0, typed: 0, last: 0, score: 0.0, key: key_of(url, "") });
        self.index.insert(h, self.places.len() as u32 - 1);
        self.places.len() as u32 - 1
    }

    pub fn find(&self, url: &str) -> Option<&Place> {
        self.index.get(&fnv(url)).map(|&i| &self.places[i as usize]).filter(|p| p.url == url)
    }

    fn name(&mut self, i: u32, title: &str) {
        let p = &mut self.places[i as usize];
        if p.title != title {
            p.title = title.to_string();
            p.key = key_of(&p.url, title);
        }
    }

    fn add(&mut self, place: u32, at: i64, how: How) {
        let p = &mut self.places[place as usize];
        p.visits += 1;
        p.typed += (how == How::Typed) as u32;
        p.last = p.last.max(at);
        p.score += how.weight() * (((at - EPOCH) as f64) / HALF_LIFE).exp2();
        self.visits.push(Visit { place, at, how });
    }

    /// Take in lines of the log. `cutoff`: visits before this have expired.
    fn take(&mut self, text: &str, cutoff: i64) {
        let hex = |s: &str| u64::from_str_radix(s, 16).ok();
        for line in text.lines() {
            self.lines += 1;
            let mut f = line.split('\t');
            let kind = f.next().unwrap_or("");
            let (a, b, c) = (f.next(), f.next(), f.next());
            match (kind, a, b, c) {
                // As the log is written out afresh: places by a number, and their visits by it.
                ("u", Some(h), Some(url), title) => match (hex(h), self.index.contains_key(&fnv(url))) {
                    (Some(h), false) if h == fnv(url) => {
                        let i = self.place(url);
                        self.name(i, title.unwrap_or(""));
                    }
                    (Some(_), true) => self.waste += 1,
                    _ => self.bad += 1,
                },
                ("v", Some(h), Some(at), Some(how)) => match (hex(h).and_then(|h| self.index.get(&h).copied()), at.parse::<i64>()) {
                    (Some(i), Ok(at)) if at >= cutoff => self.add(i, at, How::of(how)),
                    (Some(_), Ok(_)) => self.waste += 1,
                    _ => self.bad += 1,
                },
                // As visits are added: each line says all there is to say.
                ("V", Some(at), Some(how), Some(url)) => match at.parse::<i64>() {
                    Ok(at) if at >= cutoff => {
                        let i = self.place(url);
                        self.add(i, at, How::of(how));
                    }
                    Ok(_) => self.waste += 1,
                    Err(_) => self.bad += 1,
                },
                ("T", Some(url), Some(title), None) => {
                    if let Some(&i) = self.index.get(&fnv(url)) {
                        self.waste += !self.places[i as usize].title.is_empty() as usize;
                        self.name(i, title);
                    } else {
                        self.waste += 1;
                    }
                }
                ("X", Some(at), Some(url), None) => {
                    self.waste += 2;
                    if let (Ok(at), Some(&i)) = (at.parse::<i64>(), self.index.get(&fnv(url))) {
                        if let Some(k) = self.visits.iter().rposition(|v| v.place == i && v.at == at) {
                            self.visits.remove(k);
                            self.stale = true;
                        }
                    }
                }
                ("D", Some(url), None, None) => {
                    self.waste += 2;
                    if let Some(&i) = self.index.get(&fnv(url)) {
                        self.visits.retain(|v| v.place != i);
                        self.stale = true;
                    }
                }
                ("C", Some(from), Some(to), None) => {
                    self.waste += 2;
                    if let (Ok(from), Ok(to)) = (from.parse::<i64>(), to.parse::<i64>()) {
                        self.visits.retain(|v| v.at < from || v.at > to);
                        self.stale = true;
                    }
                }
                ("", None, ..) => self.lines -= 1,
                _ => self.bad += 1,
            }
        }
        if self.visits.windows(2).any(|w| w[0].at > w[1].at) {
            self.visits.sort_by_key(|v| v.at);
        }
        if self.visits.len() > MOST_VISITS {
            let over = self.visits.len() - MOST_VISITS;
            self.visits.drain(..over);
            self.waste += over;
            self.stale = true;
        }
        if std::mem::take(&mut self.stale) {
            self.recount();
        }
    }

    /// Count the visits of every place again.
    fn recount(&mut self) {
        for p in &mut self.places {
            (p.visits, p.typed, p.last, p.score) = (0, 0, 0, 0.0);
        }
        for v in std::mem::take(&mut self.visits) {
            self.add(v.place, v.at, v.how);
        }
    }

    /// How much a place is gone to, and how lately: each visit counts for one (a typed one for two,
    /// one from the bookmarks for one and a half), halved for every thirty days since.
    pub fn frecency(&self, p: &Place, now: i64) -> f64 {
        p.score * (-((now - EPOCH) as f64) / HALF_LIFE).exp2()
    }

    /// The log as it would be written out afresh.
    fn fresh(&self, stamp: &str) -> String {
        let mut out = String::with_capacity(self.visits.len() * 32 + self.places.len() * 96);
        out.push_str(stamp);
        out.push('\n');
        for p in self.places.iter().filter(|p| p.visits > 0) {
            out.push_str(&format!("u\t{:x}\t{}\t{}\n", fnv(&p.url), p.url, p.title));
        }
        for v in &self.visits {
            out.push_str(&format!("v\t{:x}\t{}\t{}\n", fnv(&self.places[v.place as usize].url), v.at, v.how.letter()));
        }
        out
    }
}

// ---------------------------------------------------------------- bookmarks

/// A bookmark, or (with no address) a folder of them, or a line between others.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Node {
    pub id: u64,
    pub title: String,
    pub url: Option<String>,
    /// When it was added, in seconds since 1970.
    pub added: i64,
    pub kids: Vec<Node>,
    /// Words the user filed it under.
    pub tags: Vec<String>,
    /// What to type in the address field to go to it; empty for none.
    pub keyword: String,
    /// It only keeps others apart: a separator.
    pub rule: bool,
}

impl Node {
    pub fn rule(added: i64) -> Node {
        Node { rule: true, added, ..Node::default() }
    }

    pub fn is_folder(&self) -> bool {
        self.url.is_none() && !self.rule
    }

    /// Is it a bookmark, and not a folder or a line?
    pub fn is_mark(&self) -> bool {
        self.url.is_some()
    }

    /// Is it a script, to be run in the page on show rather than gone to?
    pub fn is_script(&self) -> bool {
        self.url.as_deref().is_some_and(is_script)
    }

    /// What to call it where there is room for one line: its title, or failing that its address.
    pub fn label(&self) -> &str {
        if self.rule {
            return "Separator";
        }
        if self.title.trim().is_empty() { self.url.as_deref().map(bare).unwrap_or("(no name)") } else { &self.title }
    }

    pub fn find(&self, id: u64) -> Option<&Node> {
        if self.id == id {
            return Some(self);
        }
        self.kids.iter().find_map(|k| k.find(id))
    }

    fn find_mut(&mut self, id: u64) -> Option<&mut Node> {
        if self.id == id {
            return Some(self);
        }
        self.kids.iter_mut().find_map(|k| k.find_mut(id))
    }

    fn walk<'a>(&'a self, depth: usize, f: &mut dyn FnMut(&'a Node, usize, u64), parent: u64) {
        f(self, depth, parent);
        for k in &self.kids {
            k.walk(depth + 1, f, self.id);
        }
    }

    fn to_json(&self) -> Value {
        if self.rule {
            return json!({ "id": self.id, "separator": true, "added": self.added });
        }
        let mut v = json!({ "id": self.id, "title": self.title, "added": self.added });
        match &self.url {
            Some(u) => v["url"] = json!(u),
            None => v["children"] = Value::Array(self.kids.iter().map(Node::to_json).collect()),
        }
        if !self.tags.is_empty() {
            v["tags"] = json!(self.tags);
        }
        if !self.keyword.is_empty() {
            v["keyword"] = json!(self.keyword);
        }
        v
    }

    fn from_json(v: &Value) -> Option<Node> {
        // (A Swish from before there were separators passes over them, as over anything it does not know.)
        if v["separator"] == json!(true) {
            return Some(Node { id: v["id"].as_u64()?, ..Node::rule(v["added"].as_i64().unwrap_or(0)) });
        }
        let kids = match v.get("children") {
            Some(c) => c.as_array()?.iter().filter_map(Node::from_json).collect(),
            None => Vec::new(),
        };
        let url = v.get("url").and_then(|u| u.as_str()).map(str::to_string);
        if url.is_none() && v.get("children").is_none() {
            return None;
        }
        // Files written before there were tags and keywords have neither.
        let tags = v["tags"].as_array().map(|a| a.iter().filter_map(|t| t.as_str().map(str::to_string)).collect()).unwrap_or_default();
        let keyword = v["keyword"].as_str().unwrap_or("").to_string();
        Some(Node { id: v["id"].as_u64()?, title: v["title"].as_str().unwrap_or("").to_string(), url, added: v["added"].as_i64().unwrap_or(0), kids, tags, keyword, rule: false })
    }
}

/// The folder whose bookmarks show on the bar, and the one for the rest.
pub const BAR: u64 = 1;
pub const OTHER: u64 = 2;

#[derive(Clone, Debug, PartialEq)]
pub struct Tree {
    pub roots: [Node; 2],
    next: u64,
    /// Places the user took off the new tab page.
    pub hidden: Vec<String>,
}

impl Default for Tree {
    fn default() -> Tree {
        let root = |id, title: &str| Node { id, title: title.to_string(), ..Node::default() };
        Tree { roots: [root(BAR, "Bookmarks bar"), root(OTHER, "Other bookmarks")], next: 3, hidden: Vec::new() }
    }
}

impl Tree {
    pub fn find(&self, id: u64) -> Option<&Node> {
        self.roots.iter().find_map(|r| r.find(id))
    }

    fn find_mut(&mut self, id: u64) -> Option<&mut Node> {
        self.roots.iter_mut().find_map(|r| r.find_mut(id))
    }

    /// Every folder and bookmark, each with how deep it is (the two roots are at 0) and the folder it is in.
    pub fn walk<'a>(&'a self, mut f: impl FnMut(&'a Node, usize, u64)) {
        for r in &self.roots {
            r.walk(0, &mut f, 0);
        }
    }

    /// The folder a node is in, and where in it.
    pub fn parent_of(&self, id: u64) -> Option<(u64, usize)> {
        let mut found = None;
        self.walk(|n, _, _| {
            if let Some(i) = n.kids.iter().position(|k| k.id == id) {
                found = Some((n.id, i));
            }
        });
        found
    }

    /// Is a folder (or bookmark) the one named `outer`, or somewhere inside it?
    pub fn holds(&self, outer: u64, inner: u64) -> bool {
        self.find(outer).is_some_and(|n| n.find(inner).is_some())
    }

    /// The bookmark that has a keyword. A script has none: what is typed never runs one.
    pub fn by_keyword(&self, word: &str) -> Option<&Node> {
        let word = word.to_lowercase();
        let mut found = None;
        self.walk(|n, _, _| {
            if found.is_none() && !word.is_empty() && n.keyword == word && n.is_mark() && !n.is_script() {
                found = Some(n);
            }
        });
        found
    }

    /// The first bookmark of an address, however that is written: one brought in from elsewhere may
    /// have capitals in the name of its site, or no slash after it.
    pub fn by_url(&self, url: &str) -> Option<&Node> {
        let bare = |u: &str| u.trim_end_matches('/').len();
        let read = std::cell::OnceCell::new();
        let same = |u: &str| {
            let (a, b) = (&u.as_bytes()[..bare(u)], &url.as_bytes()[..bare(url)]);
            u == url || a.eq_ignore_ascii_case(b) && url::Url::parse(u).ok().is_some_and(|u| read.get_or_init(|| url::Url::parse(url).ok()).as_ref() == Some(&u))
        };
        let mut found = None;
        self.walk(|n, _, _| {
            if found.is_none() && n.url.as_deref().is_some_and(same) {
                found = Some(n);
            }
        });
        found
    }

    /// How many bookmarks there are (folders are not counted).
    pub fn count(&self) -> usize {
        let mut n = 0;
        self.walk(|k, _, _| n += k.is_mark() as usize);
        n
    }

    /// The folders, in the order of the tree, each with how deep it is.
    pub fn folders(&self) -> Vec<(u64, String, usize)> {
        let mut out = Vec::new();
        self.walk(|n, depth, _| {
            if n.is_folder() {
                out.push((n.id, n.title.clone(), depth));
            }
        });
        out
    }

    /// Add a bookmark (or, with no address, a folder) to a folder: at a place in it, or at its end.
    pub fn add(&mut self, parent: u64, at: Option<usize>, title: &str, url: Option<&str>, now: i64) -> Option<u64> {
        let id = self.next;
        let folder = self.find_mut(parent).filter(|p| p.is_folder())?;
        let at = at.unwrap_or(usize::MAX).min(folder.kids.len());
        folder.kids.insert(at, Node { id, title: flat(title), url: url.map(str::to_string), added: now, ..Node::default() });
        self.next += 1;
        Some(id)
    }

    /// Put a separator in a folder: at a place in it, or at its end.
    pub fn divide(&mut self, parent: u64, at: Option<usize>, now: i64) -> Option<u64> {
        self.graft(parent, at, Node::rule(now))
    }

    /// Add a bookmark or a whole folder of them, as read from another browser or copied here: it
    /// is given numbers of its own. At a place in the folder, or at its end.
    pub fn graft(&mut self, parent: u64, at: Option<usize>, mut node: Node) -> Option<u64> {
        fn number(n: &mut Node, next: &mut u64) {
            n.id = *next;
            *next += 1;
            n.kids.iter_mut().for_each(|k| number(k, next));
        }
        number(&mut node, &mut self.next);
        let id = node.id;
        let kids = &mut self.find_mut(parent).filter(|p| p.is_folder())?.kids;
        kids.insert(at.unwrap_or(usize::MAX).min(kids.len()), node);
        Some(id)
    }

    /// Take a bookmark or a folder out. Answers it, with where it was.
    pub fn remove(&mut self, id: u64) -> Option<(Node, u64, usize)> {
        let (parent, i) = self.parent_of(id)?;
        Some((self.find_mut(parent)?.kids.remove(i), parent, i))
    }

    /// Put back what was taken out, where it was if that folder is still there.
    pub fn put_back(&mut self, node: Node, parent: u64, at: usize) {
        if self.find(node.id).is_some() {
            return;
        }
        let parent = if self.find(parent).is_some_and(Node::is_folder) { parent } else { OTHER };
        if let Some(p) = self.find_mut(parent) {
            p.kids.insert(at.min(p.kids.len()), node);
        }
    }

    /// Move a bookmark or folder into a folder, at a place in it. A folder does not go into itself.
    pub fn move_to(&mut self, id: u64, parent: u64, at: usize) -> bool {
        if self.holds(id, parent) || !self.find(parent).is_some_and(Node::is_folder) {
            return false;
        }
        let Some((from, i)) = self.parent_of(id) else { return false };
        // Taking it out moves what came after it in the same folder up by one.
        let at = if from == parent && i < at { at - 1 } else { at };
        let Some((node, ..)) = self.remove(id) else { return false };
        let p = self.find_mut(parent).unwrap();
        p.kids.insert(at.min(p.kids.len()), node);
        true
    }

    pub fn edit(&mut self, id: u64, title: Option<&str>, url: Option<&str>) -> bool {
        if id == BAR || id == OTHER {
            return false;
        }
        let Some(n) = self.find_mut(id).filter(|n| !n.rule) else { return false };
        if let Some(t) = title {
            n.title = flat(t);
        }
        if let (Some(u), false) = (url, n.is_folder()) {
            n.url = Some(u.to_string());
        }
        true
    }

    /// Say what tags a bookmark has, written with commas between them.
    pub fn tag(&mut self, id: u64, tags: &str) -> bool {
        let Some(n) = self.find_mut(id).filter(|n| n.is_mark()) else { return false };
        n.tags = tags_of(tags);
        true
    }

    /// Say what the keyword of a bookmark is. Another that had the same one loses it. A script gets none.
    pub fn set_keyword(&mut self, id: u64, word: &str) -> bool {
        let word: String = word.split_whitespace().collect::<String>().to_lowercase();
        let Some(n) = self.find(id).filter(|n| n.is_mark()) else { return false };
        let word = if n.is_script() { String::new() } else { word };
        while let Some(other) = self.by_keyword(&word).map(|n| n.id).filter(|&o| o != id) {
            if let Some(o) = self.find_mut(other) {
                o.keyword.clear();
            }
        }
        if let Some(n) = self.find_mut(id) {
            n.keyword = word;
        }
        true
    }

    /// Put what a folder holds in order, folders first: by the names, by "date" (the latest
    /// first), or by the address ("url"). Separators stay, and what is between two of them too.
    pub fn sort(&mut self, folder: u64, by: &str) -> bool {
        let Some(f) = self.find_mut(folder) else { return false };
        for part in f.kids.split_mut(|k| k.rule) {
            match by {
                "date" => part.sort_by_key(|k| (!k.is_folder(), std::cmp::Reverse(k.added))),
                "url" => part.sort_by_key(|k| (!k.is_folder(), bare(k.url.as_deref().unwrap_or(&k.title)).to_lowercase())),
                _ => part.sort_by_key(|k| (!k.is_folder(), k.label().to_lowercase())),
            }
        }
        true
    }

    pub fn to_json(&self) -> String {
        json!({ "version": 1, "next": self.next, "bar": self.roots[0].to_json(), "other": self.roots[1].to_json(), "hidden": self.hidden }).to_string()
    }

    pub fn from_json(text: &str) -> Option<Tree> {
        let v: Value = serde_json::from_str(text).ok()?;
        let (bar, other) = (Node::from_json(&v["bar"])?, Node::from_json(&v["other"])?);
        if !bar.is_folder() || !other.is_folder() {
            return None;
        }
        let mut t = Tree { roots: [Node { id: BAR, ..bar }, Node { id: OTHER, ..other }], next: v["next"].as_u64()?, hidden: Vec::new() };
        t.hidden = v["hidden"].as_array().map(|a| a.iter().filter_map(|u| u.as_str().map(str::to_string)).collect()).unwrap_or_default();
        // Whatever the file says, no two have the same number and the next is a new one.
        let mut ids = HashSet::default();
        let mut most = OTHER;
        let mut twice = false;
        t.walk(|n, _, _| {
            twice |= !ids.insert(n.id);
            most = most.max(n.id);
        });
        if twice {
            return None;
        }
        t.next = t.next.max(most + 1);
        Some(t)
    }
}

// ---------------------------------------------------------------- the files

fn stamp_now() -> String {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    format!("swish-history 1 {t:x}-{:x}", std::process::id())
}

/// Hold the lock of a profile folder until what is answered is dropped. `None` where there is no way to.
fn lock(dir: &Path) -> Option<std::fs::File> {
    lock_as(dir, "places.lock")
}

fn lock_as(dir: &Path, name: &str) -> Option<std::fs::File> {
    let _ = std::fs::create_dir_all(dir);
    let f = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join(name)).ok()?;
    f.lock().ok()?;
    Some(f)
}

/// Write a file by way of another that then takes its place, so that it is never there half written.
pub(super) fn replace(path: &Path, text: &str, backup: Option<&Path>) -> std::io::Result<()> {
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    let done = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_data()?;
        drop(f);
        if let (Some(b), true) = (backup, path.exists()) {
            let _ = std::fs::remove_file(b);
            std::fs::rename(path, b)?;
        }
        std::fs::rename(&tmp, path)
    })();
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

/// Add lines to the log of a profile folder. The store need not have been read for this.
pub fn append(dir: &Path, lines: &str) -> std::io::Result<()> {
    let _held = lock(dir);
    append_held(dir, lines)
}

fn append_held(dir: &Path, lines: &str) -> std::io::Result<()> {
    let mut f = std::fs::OpenOptions::new().create(true).read(true).append(true).open(dir.join("history.log"))?;
    let len = f.metadata()?.len();
    let mut text = String::new();
    if len == 0 {
        text = stamp_now() + "\n";
    } else {
        // A line torn off by a crash is not run into the next one.
        let mut last = [0u8];
        f.seek(SeekFrom::End(-1))?;
        f.read_exact(&mut last)?;
        if last[0] != b'\n' {
            text.push('\n');
        }
    }
    text.push_str(lines);
    f.write_all(text.as_bytes())
}

/// Change a small file of the folder, with the lock held so that no other window changes it
/// meanwhile: `f` is given what the file holds (if it is there) and answers what it is to hold.
pub fn keep(dir: &Path, name: &str, f: impl FnOnce(Option<String>) -> Option<String>) -> Option<String> {
    let _ = std::fs::create_dir_all(dir);
    let _held = lock(dir);
    let path = dir.join(name);
    let new = f(std::fs::read_to_string(&path).ok())?;
    replace(&path, &new, None).ok()?;
    Some(new)
}

/// What a file is like on the disk: its length and when it was last written.
fn sign(path: &Path) -> Option<(u64, std::time::SystemTime)> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.len(), m.modified().ok()?))
}

pub struct Store {
    /// The profile folder; `None` keeps nothing anywhere.
    dir: Option<PathBuf>,
    pub history: History,
    pub tree: Tree,
    /// The file of bookmarks as it was when read.
    tree_sign: Option<(u64, std::time::SystemTime)>,
    /// The addresses that are bookmarked, each with the name its bookmark has, and its tags.
    marked: HashMap<String, (String, String)>,
    /// The file of bookmarks is there but cannot be read: nothing is written over it.
    pub frozen: bool,
    /// The log is there but could not be read the last time: it is not written out afresh.
    unread: bool,
    /// What there is to tell the user: a file set aside, a copy fallen back on.
    pub said: Vec<String>,
    /// Bookmarks taken out, to be put back: each with the folder it was in and where, and the
    /// number of the time it was taken out at, with whatever went with it.
    pub undo: Vec<(Node, u64, usize, u64)>,
    /// Bookmarks copied or cut, to be pasted, and the text that stood for them on the clipboard.
    pub clip: (Vec<Node>, String),
}

impl Store {
    /// Read the places of a profile folder.
    pub fn open(dir: Option<PathBuf>) -> Store {
        let mut s = Store { dir, history: History::default(), tree: Tree::default(), tree_sign: None, marked: HashMap::default(), frozen: false, unread: false, said: Vec::new(), undo: Vec::new(), clip: Default::default() };
        s.read_tree();
        s.read_log();
        s.adopt();
        s
    }

    fn file(&self, name: &str) -> Option<PathBuf> {
        Some(self.dir.as_ref()?.join(name))
    }

    fn cutoff() -> i64 {
        crate::cookies::now() - KEEP_DAYS * DAY
    }

    // ------------------------------------------------------------ bookmarks

    /// Read the bookmarks: the file, or if it cannot be read the copy of the one before it. A
    /// file that makes no sense is set aside under another name and said to be.
    fn read_tree(&mut self) {
        let Some(path) = self.file("bookmarks.json") else { return };
        let bak = path.with_extension("json.bak");
        self.frozen = false;
        let from = |p: &Path| std::fs::read(p).map(|b| std::str::from_utf8(&b).ok().and_then(Tree::from_json));
        match from(&path) {
            Ok(Some(tree)) => self.tree = tree,
            Ok(None) => {
                let aside = path.with_extension(format!("json.corrupt-{}", crate::cookies::now()));
                if std::fs::rename(&path, &aside).is_err() {
                    self.frozen = true;
                    self.said.push("The file of bookmarks cannot be read, nor moved out of the way: bookmarks are not changed until it can".to_string());
                    return;
                }
                let name = aside.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                match from(&bak) {
                    Ok(Some(tree)) => {
                        self.tree = tree;
                        self.said.push(format!("The file of bookmarks made no sense and is set aside as {name}: the copy from before it is used"));
                    }
                    _ => self.said.push(format!("The file of bookmarks made no sense and is set aside as {name}")),
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // Between the two renames of a write that was cut short, only the copy is there.
                if let Ok(Some(tree)) = from(&bak) {
                    self.tree = tree;
                }
            }
            Err(e) => {
                self.frozen = true;
                self.said.push(format!("The file of bookmarks cannot be read ({e}): bookmarks are not changed until it can"));
            }
        }
        self.tree_sign = sign(&path);
        self.marks();
    }

    fn marks(&mut self) {
        let mut marked = HashMap::default();
        self.tree.walk(|n, _, _| {
            if let Some(u) = &n.url {
                marked.entry(u.clone()).or_insert_with(|| (n.title.clone(), n.tags.join(" ")));
            }
        });
        self.marked = marked;
    }

    pub fn marked(&self, url: &str) -> bool {
        self.marked.contains_key(url)
    }

    /// Change the bookmarks. The file is read again first, under the lock, so the change is made
    /// to what is there now, whichever window wrote it. `Err` says why nothing was changed.
    pub fn change<R>(&mut self, f: impl FnOnce(&mut Tree, i64) -> R) -> Result<R, String> {
        let Some(path) = self.file("bookmarks.json") else {
            let out = f(&mut self.tree, crate::cookies::now());
            self.marks();
            return Ok(out);
        };
        let _held = self.dir.as_deref().and_then(lock);
        // Always: two writes can be too close together for the file's time to tell them apart.
        self.read_tree();
        if self.frozen {
            return Err("The file of bookmarks cannot be read, so nothing is changed in it".to_string());
        }
        let before = self.tree.clone();
        let out = f(&mut self.tree, crate::cookies::now());
        if self.tree != before {
            if let Err(e) = replace(&path, &self.tree.to_json(), Some(&path.with_extension("json.bak"))) {
                self.tree = before;
                return Err(format!("The bookmarks could not be written: {e}"));
            }
            self.tree_sign = sign(&path);
            self.marks();
        }
        Ok(out)
    }

    /// Take a bookmark or folder out, keeping it to be put back.
    pub fn remove(&mut self, ids: &[u64]) -> usize {
        let taken = self.change(|t, _| ids.iter().filter_map(|&id| t.remove(id)).collect::<Vec<_>>()).unwrap_or_default();
        let n = taken.len();
        let time = self.undo.last().map_or(0, |u| u.3) + 1;
        self.undo.extend(taken.into_iter().map(|(node, parent, at)| (node, parent, at, time)));
        let over = self.undo.len().saturating_sub(200);
        self.undo.drain(..over);
        n
    }

    /// Put back what was last taken out, all that went together. Answers whether there was anything.
    pub fn put_back(&mut self) -> bool {
        let Some(time) = self.undo.last().map(|u| u.3) else { return false };
        let from = self.undo.iter().position(|u| u.3 == time).unwrap_or(0);
        let back = self.undo.split_off(from);
        let done = self.change(|t, _| {
            // The last taken out first, so that each finds its place as it left it.
            for (node, parent, at, _) in back.iter().rev() {
                t.put_back(node.clone(), *parent, *at);
            }
        });
        if done.is_err() {
            self.undo.extend(back);
        }
        done.is_ok()
    }

    /// Keep copies of bookmarks and folders, to be pasted. Answers what stands for them as text:
    /// their addresses, a line for each.
    pub fn copy(&mut self, ids: &[u64]) -> String {
        // What is inside a folder that is copied too goes with it.
        let whole = |id: &&u64| !ids.iter().any(|o| o != *id && self.tree.holds(*o, **id));
        let nodes: Vec<Node> = ids.iter().filter(whole).filter_map(|&id| self.tree.find(id).cloned()).collect();
        let mut lines = Vec::new();
        for n in &nodes {
            n.walk(0, &mut |k, _, _| lines.extend(k.url.clone()), 0);
        }
        if lines.is_empty() {
            lines.extend(nodes.iter().map(|n| if n.rule { "-".repeat(20) } else { n.title.clone() }));
        }
        self.clip = (nodes, lines.join("\n"));
        self.clip.1.clone()
    }

    /// Put what was copied or cut in a folder: at a place in it, or at its end. Answers how many
    /// came, or why none could.
    pub fn paste(&mut self, parent: u64, at: Option<usize>) -> Result<usize, String> {
        let clip = self.clip.0.clone();
        self.change(|t, _| {
            let mut n = 0;
            for node in clip {
                n += t.graft(parent, at.map(|a| a + n), node).is_some() as usize;
            }
            n
        })
    }

    /// Where typed text goes if its first word is the keyword of a bookmark: what the bookmark is
    /// called, and its address with the rest of the words filled in.
    pub fn keyed(&self, typed: &str) -> Option<(String, String)> {
        let typed = typed.trim();
        let (word, rest) = typed.split_once(char::is_whitespace).unwrap_or((typed, ""));
        let node = self.tree.by_keyword(word)?;
        Some((node.label().to_string(), filled(node.url.as_deref()?, rest.trim())?))
    }

    // ------------------------------------------------------------ history

    fn read_log(&mut self) {
        let Some(path) = self.file("history.log") else { return };
        let read = std::fs::read(&path);
        self.unread = read.as_ref().is_err_and(|e| e.kind() != std::io::ErrorKind::NotFound);
        if self.unread {
            return;
        }
        self.history = History::default();
        let Ok(bytes) = read else { return };
        let text = String::from_utf8_lossy(&bytes);
        let (first, rest) = text.split_once('\n').unwrap_or((&text, ""));
        if first.starts_with("swish-history ") {
            self.history.stamp = first.to_string();
            self.history.take(rest, Self::cutoff());
        } else {
            // Not a log of ours, or its first line is lost: what makes sense in it is still taken in.
            self.history.take(&text, Self::cutoff());
        }
        self.history.seen = bytes.len() as u64;
    }

    /// Take in what other windows, and this one's own writer, have added to the log since it was
    /// last read. Answers whether there was anything.
    pub fn catch_up(&mut self) -> bool {
        let Some(path) = self.file("history.log") else { return false };
        let mut f = match std::fs::File::open(&path) {
            Ok(f) => f,
            Err(e) => {
                // Gone, or only held by something else for now.
                self.unread = e.kind() != std::io::ErrorKind::NotFound;
                let had = self.history.seen > 0 && !self.unread;
                if had {
                    self.history = History::default();
                }
                return had;
            }
        };
        self.unread = false;
        let len = f.metadata().map_or(0, |m| m.len());
        let mut first = vec![0u8; self.history.stamp.len()];
        let same = len >= self.history.seen && !self.history.stamp.is_empty() && f.read_exact(&mut first).is_ok() && first == self.history.stamp.as_bytes();
        if !same {
            // Another window wrote the log out afresh.
            let before = (self.history.seen, self.history.stamp.clone());
            self.read_log();
            return before != (self.history.seen, self.history.stamp.clone());
        }
        if len == self.history.seen {
            return false;
        }
        let mut more = Vec::new();
        if f.seek(SeekFrom::Start(self.history.seen)).is_err() || f.read_to_end(&mut more).is_err() {
            self.unread = true;
            return false;
        }
        // Only whole lines: the rest of a line being written is read the next time.
        let whole = more.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
        self.history.take(&String::from_utf8_lossy(&more[..whole]), Self::cutoff());
        self.history.seen += whole as u64;
        whole > 0
    }

    /// See what other windows have written since: bookmarks and visits. Answers whether anything is new.
    pub fn refresh(&mut self) -> bool {
        let mut new = self.catch_up();
        if let Some(path) = self.file("bookmarks.json") {
            if sign(&path) != self.tree_sign {
                self.read_tree();
                new = true;
            }
        }
        new
    }

    /// Is the log worth writing out afresh? When a fifth of it would go.
    pub fn untidy(&self) -> bool {
        let h = &self.history;
        h.bad == 0 && h.waste > 500 && h.waste * 5 > h.lines
    }

    /// Write the log out afresh, without what has expired or was forgotten. The log before it
    /// stays as `history.log.bak`, unless it held what the user asked to have forgotten.
    pub fn compact(&mut self, keep: bool) {
        let Some(path) = self.file("history.log") else { return };
        let _held = self.dir.as_deref().and_then(lock);
        self.catch_up();
        if self.unread {
            return;
        }
        let stamp = stamp_now();
        let text = self.history.fresh(&stamp);
        let bak = path.with_extension("log.bak");
        // A log with lines that made no sense is kept as it was, for whoever wants to look.
        if self.history.bad > 0 && keep {
            let _ = std::fs::copy(&path, path.with_extension(format!("log.corrupt-{}", crate::cookies::now())));
        }
        if !keep {
            self.forget_copies();
        }
        if replace(&path, &text, keep.then_some(bak.as_path())).is_ok() {
            let h = &mut self.history;
            (h.seen, h.stamp, h.waste, h.bad) = (text.len() as u64, stamp, 0, 0);
            h.lines = h.visits.len() + h.places.iter().filter(|p| p.visits > 0).count();
        }
    }

    /// Forget visits: add what says so to the log, take it in, and write the log out without them.
    fn forget(&mut self, lines: &str) {
        match &self.dir {
            Some(dir) => {
                let _ = append(dir, lines);
                self.catch_up();
                self.compact(false);
            }
            None => self.history.take(lines, 0),
        }
    }

    /// Forget one visit to a place.
    pub fn forget_visit(&mut self, url: &str, at: i64) {
        self.forget(&format!("X\t{at}\t{url}\n"));
    }

    /// Forget several visits at once.
    pub fn forget_visits(&mut self, which: &[(String, i64)]) {
        let lines: String = which.iter().map(|(url, at)| format!("X\t{at}\t{url}\n")).collect();
        if !lines.is_empty() {
            self.forget(&lines);
        }
    }

    /// Forget every visit to a place.
    pub fn forget_url(&mut self, url: &str) {
        self.forget(&format!("D\t{url}\n"));
    }

    /// Forget the visits between two times.
    pub fn forget_between(&mut self, from: i64, to: i64) {
        self.forget(&format!("C\t{from}\t{to}\n"));
    }

    /// Put the visits that another browser knows of among those here. One that is here already, by
    /// its place and its second, is not put here twice, nor one that is too old to be kept.
    /// Answers how many came.
    pub fn join(&mut self, past: &super::others::Past) -> Result<usize, String> {
        let held = self.dir.as_deref().and_then(lock);
        self.catch_up();
        if self.unread {
            return Err("The history here cannot be read just now, so nothing is added to it".to_string());
        }
        let h = &self.history;
        let mut have: HashSet<(u64, i64)> = h.visits.iter().map(|v| (fnv(&h.places[v.place as usize].url), v.at)).collect();
        let (mut lines, mut n, cutoff) = (String::new(), 0, Self::cutoff());
        let mut come = vec![false; past.places.len()];
        for &(place, at, how) in &past.visits {
            let url = &past.places[place].0;
            if at >= cutoff && have.insert((fnv(url), at)) {
                lines.push_str(&format!("V\t{at}\t{}\t{url}\n", how.letter()));
                come[place] = true;
                n += 1;
            }
        }
        for ((url, title), _) in past.places.iter().zip(come).filter(|p| p.1 && !p.0 .1.is_empty()) {
            // What a place is called here stands.
            if self.history.find(url).is_none_or(|p| p.title.is_empty()) {
                lines.push_str(&format!("T\t{url}\t{}\n", flat(title)));
            }
        }
        if n > 0 {
            match &self.dir {
                Some(dir) => append_held(dir, &lines).map_err(|e| format!("The history could not be written: {e}"))?,
                None => self.history.take(&lines, cutoff),
            }
            self.catch_up();
        }
        drop(held);
        Ok(n)
    }

    /// Bring in what an earlier Swish kept in `places.json`: whatever of it is not here already, as
    /// this window may have written its first visit by now, or another been stopped half way. The
    /// file is then renamed, which says that it is done, and stays.
    fn adopt(&mut self) {
        let (Some(dir), Some(old)) = (self.dir.clone(), self.file("places.json")) else { return };
        if !old.exists() {
            return;
        }
        let _held = lock_as(&dir, "places.old.lock");
        // Another window may have done it while this one waited.
        self.refresh();
        let Ok(bytes) = std::fs::read(&old) else { return };
        let Ok(v) = serde_json::from_slice::<Value>(&bytes) else {
            let aside = old.with_extension(format!("json.corrupt-{}", crate::cookies::now()));
            if std::fs::rename(&old, &aside).is_ok() {
                self.said.push(format!("The old file of places made no sense and is set aside as {}", aside.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
            }
            return;
        };
        let list = |k: &str| v[k].as_array().cloned().unwrap_or_default();
        let mut lines = String::new();
        let have: HashSet<(&str, i64)> = self.history.visits.iter().map(|v| (self.history.places[v.place as usize].url.as_str(), v.at)).collect();
        for e in list("history") {
            if let (Some(url), Some(at)) = (e["url"].as_str().filter(|u| !u.contains(['\t', '\n', '\r'])), e["at"].as_i64()) {
                if !have.contains(&(url, at)) {
                    lines.push_str(&format!("V\t{at}\tl\t{url}\n"));
                }
                let named = self.history.find(url).is_some_and(|p| !p.title.is_empty());
                if let Some(t) = e["title"].as_str().filter(|t| !t.is_empty() && !named) {
                    lines.push_str(&format!("T\t{url}\t{}\n", flat(t)));
                }
            }
        }
        if !lines.is_empty() && append(&dir, &lines).is_err() {
            return;
        }
        let marks = list("bookmarks");
        let done = self.change(|t, now| {
            for e in &marks {
                if let Some(url) = e["url"].as_str().filter(|u| t.by_url(u).is_none()) {
                    t.add(BAR, None, e["title"].as_str().unwrap_or(""), Some(url), now);
                }
            }
        });
        if done.is_err() {
            return;
        }
        self.catch_up();
        let mut to = old.with_extension("json.migrated");
        if to.exists() {
            to = old.with_extension(format!("json.migrated-{}", crate::cookies::now()));
        }
        let _ = std::fs::rename(&old, to);
    }

    /// The copies of old files hold visits too: when some are forgotten, those go. (The
    /// bookmarks in them stay.)
    fn forget_copies(&self) {
        let Some(dir) = &self.dir else { return };
        for path in std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()) {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if name == "history.log.bak" || name.starts_with("history.log.corrupt-") {
                let _ = std::fs::remove_file(&path);
            } else if name.starts_with("places.json.migrated") {
                let Some(mut v) = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { continue };
                if v["history"].as_array().is_some_and(|h| !h.is_empty()) {
                    v["history"] = json!([]);
                    let _ = replace(&path, &v.to_string(), None);
                }
            }
        }
    }

    // ------------------------------------------------------------ questions

    /// The visits, the latest first, that have every word of `q` in their title or address:
    /// `n` of them after passing over `skip`. Answers them, and whether there are more.
    pub fn visits(&self, q: &str, skip: usize, n: usize) -> (Vec<Row<'_>>, bool) {
        let h = &self.history;
        let words: Vec<String> = q.split_whitespace().map(str::to_lowercase).collect();
        let fits: Option<Vec<bool>> = (!words.is_empty()).then(|| h.places.iter().map(|p| words.iter().all(|w| p.key.contains(w.as_str()))).collect());
        let mut rows = Vec::new();
        let mut matching = h.visits.iter().rev().filter(|v| fits.as_ref().is_none_or(|f| f[v.place as usize])).skip(skip);
        for v in matching.by_ref().take(n) {
            let p = &h.places[v.place as usize];
            rows.push(Row { url: &p.url, title: &p.title, at: v.at });
        }
        (rows, matching.next().is_some())
    }

    /// The places last gone to, each once, the latest first.
    pub fn recent(&self, n: usize) -> Vec<(&str, &str)> {
        let h = &self.history;
        let mut seen = HashSet::default();
        let mut out = Vec::new();
        for v in h.visits.iter().rev() {
            if seen.insert(v.place) {
                let p = &h.places[v.place as usize];
                out.push((p.url.as_str(), p.title.as_str()));
                if out.len() == n {
                    break;
                }
            }
        }
        out
    }

    /// The places gone to most and most lately, one for each site, for the new tab page.
    pub fn top(&self, n: usize, now: i64) -> Vec<(&str, &str)> {
        let h = &self.history;
        let mut all: Vec<(&Place, f64)> = h.places.iter().filter(|p| p.visits > 0 && p.url.starts_with("http") && !self.tree.hidden.contains(&p.url)).map(|p| (p, h.frecency(p, now))).collect();
        all.sort_by(|a, b| b.1.total_cmp(&a.1));
        let mut sites = HashSet::default();
        all.into_iter().filter(|(p, _)| sites.insert(host_of(&p.url).to_string())).take(n).map(|(p, _)| (p.url.as_str(), p.title.as_str())).collect()
    }

    /// What to offer for what is typed in the address field: the places and bookmarks with every
    /// typed word at the beginning of a word of their title or address, the most and most lately
    /// gone to first. A place whose address begins with what is typed counts double, a
    /// bookmarked one a third more (and never for nothing).
    pub fn offers(&self, typed: &str, n: usize, now: i64) -> Vec<Offer> {
        let h = &self.history;
        let words: Vec<String> = typed.split_whitespace().map(|w| bare(&w.to_lowercase()).to_string()).filter(|w| !w.is_empty()).collect();
        if words.is_empty() {
            return Vec::new();
        }
        let fits = |key: &str| words.iter().all(|w| begins_word(key, w));
        let rank = |key: &str, frecency: f64, marked: bool| {
            let first = if words.len() == 1 && key.starts_with(words[0].as_str()) { 2.0 } else { 1.0 };
            (frecency * if marked { 1.3 } else { 1.0 } + if marked { 0.5 } else { 0.0 }) * first
        };
        let mut all: Vec<Offer> = Vec::new();
        for p in &h.places {
            // A bookmarked place is found by the name and the tags its bookmark has as well.
            let mark = self.marked.get(&p.url);
            if (p.visits > 0 || mark.is_some()) && (fits(&p.key) || mark.is_some_and(|(t, tags)| fits(&key_of(&p.url, &format!("{t} {tags}"))))) {
                let title = if p.title.is_empty() { mark.map(|m| m.0.clone()).unwrap_or_default() } else { p.title.clone() };
                all.push(Offer { url: p.url.clone(), title, marked: mark.is_some(), score: rank(&p.key, h.frecency(p, now), mark.is_some()) });
            }
        }
        // Bookmarks never gone to, or not since their visits expired. Scripts are not offered: one
        // is run by choosing it from the bookmarks, not while typing.
        self.tree.walk(|k, _, _| {
            if let Some(url) = k.url.as_deref().filter(|u| h.find(u).is_none() && !k.is_script()) {
                let key = key_of(url, &format!("{} {}", k.title, k.tags.join(" ")));
                if fits(&key) && !all.iter().any(|o| o.url == url) {
                    all.push(Offer { url: url.to_string(), title: k.title.clone(), marked: true, score: rank(&key, 0.0, true) });
                }
            }
        });
        all.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.url.len().cmp(&b.url.len())));
        all.truncate(n);
        all
    }

    /// What to finish a typed address with: the site gone to most that begins so, or, once what
    /// is typed goes past the name of a site, the page there that begins so.
    pub fn complete(&self, typed: &str, now: i64) -> Option<String> {
        if typed.len() < 2 || typed.contains(' ') {
            return None;
        }
        let h = &self.history;
        let wanted = bare(typed).to_lowercase();
        if wanted.is_empty() {
            return None;
        }
        let urls = h.places.iter().filter(|p| p.visits > 0 || self.marked(&p.url)).map(|p| (p.url.as_str(), h.frecency(p, now).max(0.01)));
        let mut marks = Vec::new();
        self.tree.walk(|k, _, _| marks.extend(k.url.as_deref().filter(|u| h.find(u).is_none())));
        let all = urls.chain(marks.into_iter().map(|u| (u, 0.01))).filter(|(u, _)| u.starts_with("http"));
        if wanted.contains('/') {
            return all.filter(|(u, _)| bare(u).to_lowercase().starts_with(&wanted)).max_by(|a, b| a.1.total_cmp(&b.1).then_with(|| b.0.len().cmp(&a.0.len()))).map(|(u, _)| bare(u).to_string());
        }
        let mut sites: Vec<(&str, f64)> = Vec::new();
        for (u, f) in all {
            let host = host_of(u);
            if host.starts_with(&wanted) {
                match sites.iter_mut().find(|s| s.0 == host) {
                    Some(s) => s.1 += f,
                    None => sites.push((host, f)),
                }
            }
        }
        sites.into_iter().max_by(|a, b| a.1.total_cmp(&b.1)).map(|s| s.0.to_string())
    }
}

/// The name of the site of an address, without "www.".
pub fn host_of(url: &str) -> &str {
    let rest = bare(url);
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = &rest[..end];
    // Without the name and password some addresses carry, and without the port.
    let host = host.rsplit('@').next().unwrap_or(host);
    host.split(':').next().unwrap_or(host)
}

/// What writes visits down as they happen. It needs nothing of the store, so a window that has
/// only just opened can write before the store has been read.
#[derive(Default)]
pub struct Writer {
    /// The place last written down.
    last: Option<String>,
    /// The titles written down for places, so that each is written once.
    titles: HashMap<u64, String>,
}

impl Writer {
    /// The line for a visit: `None` for going to the same place again at once, which is one visit.
    pub fn visit(&mut self, url: &str, how: How, at: i64) -> Option<String> {
        if self.last.as_deref() == Some(url) || url.contains(['\t', '\n', '\r']) {
            return None;
        }
        self.last = Some(url.to_string());
        Some(format!("V\t{at}\t{}\t{url}\n", how.letter()))
    }

    /// The line for what a place turned out to be called.
    pub fn name(&mut self, url: &str, title: &str) -> Option<String> {
        let title = flat(title);
        if title.is_empty() || self.last.as_deref() != Some(url) || self.titles.get(&fnv(url)) == Some(&title) {
            return None;
        }
        if self.titles.len() > 4096 {
            self.titles.clear();
        }
        let line = format!("T\t{url}\t{title}\n");
        self.titles.insert(fnv(url), title);
        Some(line)
    }

    /// Everything was forgotten: the next visit is a new one wherever it goes.
    pub fn forgot(&mut self) {
        self.last = None;
        self.titles.clear();
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A folder of its own for a test, taken away when the test is over.
    pub struct Temp(pub PathBuf);

    impl Temp {
        pub fn new(name: &str) -> Temp {
            let dir = std::env::temp_dir().join(format!("swish-places-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Temp(dir)
        }

        pub fn open(&self) -> Store {
            Store::open(Some(self.0.clone()))
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn now() -> i64 {
        crate::cookies::now()
    }

    fn visit(dir: &Path, w: &mut Writer, url: &str, how: How, at: i64) {
        if let Some(line) = w.visit(url, how, at) {
            append(dir, &line).unwrap();
        }
    }

    #[test]
    fn visits_are_kept_between_runs_each_with_its_time() {
        let t = Temp::new("visits");
        let mut w = Writer::default();
        let n = now();
        visit(&t.0, &mut w, "https://a.test/", How::Typed, n - 100);
        visit(&t.0, &mut w, "https://b.test/x", How::Link, n - 50);
        visit(&t.0, &mut w, "https://b.test/x", How::Link, n - 49);
        visit(&t.0, &mut w, "https://a.test/", How::Link, n - 10);
        append(&t.0, &w.name("https://a.test/", "A\tplace\nof <ours>").unwrap()).unwrap();
        assert_eq!(w.name("https://a.test/", "A place of <ours>"), None, "the same title is written once");
        assert_eq!(w.name("https://b.test/x", "Too late"), None, "only the place last gone to is named");
        let s = t.open();
        let (rows, more) = s.visits("", 0, 10);
        assert_eq!(rows, [Row { url: "https://a.test/", title: "A place of <ours>", at: n - 10 }, Row { url: "https://b.test/x", title: "", at: n - 50 }, Row { url: "https://a.test/", title: "A place of <ours>", at: n - 100 }]);
        assert!(!more);
        let a = s.history.find("https://a.test/").unwrap();
        assert_eq!((a.visits, a.typed, a.last), (2, 1, n - 10));
        // Paging: so many at a time, and whether there are more.
        let (rows, more) = s.visits("", 1, 1);
        assert_eq!((rows[0].url, more), ("https://b.test/x", true));
        // Looking for words: all of them, in the title or the address.
        assert_eq!(s.visits("ours place", 0, 10).0.len(), 2);
        assert_eq!(s.visits("B.TEST", 0, 10).0.len(), 1);
        assert_eq!(s.visits("ours b.test", 0, 10).0.len(), 0);
        assert_eq!(s.recent(5), [("https://a.test/", "A place of <ours>"), ("https://b.test/x", "")]);
    }

    #[test]
    fn a_torn_or_senseless_line_costs_only_itself() {
        let t = Temp::new("torn");
        let n = now();
        append(&t.0, &format!("V\t{}\tl\thttps://a.test/\n", n - 5)).unwrap();
        // A crash in the middle of a line; then another window goes on writing.
        let mut f = std::fs::OpenOptions::new().append(true).open(t.0.join("history.log")).unwrap();
        f.write_all(b"V\t17987").unwrap();
        drop(f);
        append(&t.0, &format!("V\t{}\tt\thttps://b.test/\n", n - 4)).unwrap();
        append(&t.0, "what is this\nV\tnot a time\tl\thttps://c.test/\n\u{0}\u{1}\n").unwrap();
        append(&t.0, &format!("V\t{}\tl\thttps://d.test/\n", n - 3)).unwrap();
        let mut s = t.open();
        assert_eq!(s.visits("", 0, 10).0.iter().map(|r| r.url).collect::<Vec<_>>(), ["https://d.test/", "https://b.test/", "https://a.test/"]);
        assert_eq!(s.history.bad, 4);
        // Writing the log out afresh keeps the log that had the bad lines, twice over.
        s.compact(true);
        let names: Vec<String> = std::fs::read_dir(&t.0).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert!(names.iter().any(|n| n.starts_with("history.log.corrupt-")) && names.contains(&"history.log.bak".to_string()), "{names:?}");
        let again = t.open();
        assert_eq!((again.history.bad, again.visits("", 0, 10).0.len()), (0, 3));
        // A file that is not text at all is not the end of the history either.
        std::fs::write(t.0.join("history.log"), [0xFFu8, 0xFE, 0x00, b'\n', 0x80]).unwrap();
        append(&t.0, &format!("V\t{}\tl\thttps://e.test/\n", n)).unwrap();
        assert_eq!(t.open().visits("", 0, 10).0.len(), 1);
    }

    #[test]
    fn windows_add_to_what_the_others_wrote() {
        let t = Temp::new("windows");
        let n = now();
        let (mut one, mut two) = (t.open(), t.open());
        let (mut w1, mut w2) = (Writer::default(), Writer::default());
        // Each writes visits; neither undoes the other's, and each sees them when it looks.
        visit(&t.0, &mut w1, "https://one.test/", How::Link, n - 9);
        visit(&t.0, &mut w2, "https://two.test/", How::Link, n - 8);
        visit(&t.0, &mut w1, "https://one.test/again", How::Link, n - 7);
        assert!(one.catch_up() && two.catch_up());
        assert!(!one.catch_up());
        assert_eq!((one.history.visits.len(), two.history.visits.len()), (3, 3));
        // The same with bookmarks: the second window had read the file before the first wrote it.
        let a = one.change(|tree, now| tree.add(BAR, None, "One", Some("https://one.test/"), now)).unwrap().unwrap();
        let b = two.change(|tree, now| tree.add(BAR, None, "Two", Some("https://two.test/"), now)).unwrap().unwrap();
        assert_ne!(a, b, "and they do not give two bookmarks the same number");
        assert!(!one.marked("https://two.test/"));
        assert!(one.refresh());
        assert!(one.marked("https://two.test/") && one.marked("https://one.test/") && two.marked("https://one.test/"));
        assert_eq!(t.open().tree.roots[0].kids.iter().map(|k| k.title.as_str()).collect::<Vec<_>>(), ["One", "Two"]);
        // One window forgets a place and writes the log out afresh: the other finds its way in the new log.
        one.forget_url("https://one.test/");
        visit(&t.0, &mut w2, "https://two.test/more", How::Link, n - 1);
        assert!(two.catch_up());
        assert_eq!(two.visits("", 0, 10).0.iter().map(|r| r.url).collect::<Vec<_>>(), ["https://two.test/more", "https://one.test/again", "https://two.test/"]);
        assert!(!std::fs::read_to_string(t.0.join("history.log")).unwrap().contains("https://one.test/\t"));
        assert!(!t.0.join("history.log.bak").exists(), "what was forgotten is in no copy either");
        // Many threads writing at once lose nothing.
        let dir = t.0.clone();
        let threads: Vec<_> = (0..4)
            .map(|k| {
                let dir = dir.clone();
                std::thread::spawn(move || {
                    let mut s = Store::open(Some(dir.clone()));
                    for i in 0..10 {
                        append(&dir, &format!("V\t{}\tl\thttps://t{k}.test/{i}\n", n)).unwrap();
                        s.change(|tree, now| tree.add(OTHER, None, &format!("{k}-{i}"), Some(&format!("https://t{k}.test/{i}")), now)).unwrap();
                    }
                })
            })
            .collect();
        threads.into_iter().for_each(|t| t.join().unwrap());
        let all = t.open();
        assert_eq!((all.history.visits.len(), all.tree.roots[1].kids.len(), all.history.bad), (3 + 40, 40, 0));
        let mut ids: Vec<u64> = all.tree.roots[1].kids.iter().map(|k| k.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 40);
    }

    #[test]
    fn a_file_of_bookmarks_that_cannot_be_read_is_never_written_over() {
        let t = Temp::new("corrupt");
        let mut s = t.open();
        s.change(|tree, now| tree.add(BAR, None, "First", Some("https://first.test/"), now)).unwrap();
        s.change(|tree, now| tree.add(BAR, None, "Second", Some("https://second.test/"), now)).unwrap();
        let path = t.0.join("bookmarks.json");
        let good = std::fs::read_to_string(&path).unwrap();
        // The file is cut short: it is set aside, the copy from before the last change is used, and the user is told.
        std::fs::write(&path, &good[..good.len() / 2]).unwrap();
        let mut s = t.open();
        assert_eq!(s.tree.roots[0].kids.iter().map(|k| k.title.as_str()).collect::<Vec<_>>(), ["First"]);
        assert!(s.said[0].contains("set aside as bookmarks.json.corrupt-") && s.said[0].contains("copy from before"), "{:?}", s.said);
        let aside = std::fs::read_dir(&t.0).unwrap().map(|e| e.unwrap().path()).find(|p| p.file_name().unwrap().to_string_lossy().contains("corrupt-")).unwrap();
        assert_eq!(std::fs::read_to_string(aside).unwrap(), good[..good.len() / 2]);
        // A change now is written, and can be read back.
        s.change(|tree, now| tree.add(BAR, None, "Third", Some("https://third.test/"), now)).unwrap();
        assert_eq!(t.open().tree.count(), 2);
        // Nonsense with no copy to fall back on: set aside all the same, and the bookmarks begin empty.
        std::fs::write(&path, "{\"bar\": 5}").unwrap();
        std::fs::remove_file(t.0.join("bookmarks.json.bak")).unwrap();
        let s = t.open();
        assert_eq!(s.tree.count(), 0);
        assert!(s.said[0].contains("set aside") && !path.exists());
        // A write that was cut short between its two renames leaves only the copy: it is read.
        std::fs::write(t.0.join("bookmarks.json.bak"), &good).unwrap();
        assert_eq!(t.open().tree.count(), 2);
        // A file that is there but cannot be read at all (here: it is a folder) is left alone, and nothing is changed.
        let _ = std::fs::remove_file(&path);
        std::fs::create_dir(&path).unwrap();
        let mut s = t.open();
        assert!(s.frozen && s.said[0].contains("cannot be read"));
        assert!(s.change(|tree, now| tree.add(BAR, None, "Lost", Some("https://lost.test/"), now)).is_err());
        assert!(path.is_dir());
        // Once it can be read again, changes are made again.
        std::fs::remove_dir(&path).unwrap();
        std::fs::write(&path, &good).unwrap();
        assert!(s.change(|tree, now| tree.add(BAR, None, "Found", Some("https://found.test/"), now)).is_ok());
        assert_eq!(t.open().tree.count(), 3);
    }

    #[test]
    fn bookmarks_are_kept_in_folders_in_the_order_given() {
        let t = Temp::new("folders");
        let mut s = t.open();
        let (work, a, b, deep) = s
            .change(|tree, now| {
                let work = tree.add(BAR, None, "Work", None, now).unwrap();
                let a = tree.add(work, None, "Zebra", Some("https://z.test/"), now).unwrap();
                let b = tree.add(work, Some(0), "apple", Some("https://a.test/"), now).unwrap();
                let deep = tree.add(work, None, "Deep", None, now).unwrap();
                tree.add(deep, None, "", Some("https://www.d.test/page"), now).unwrap();
                assert_eq!(tree.add(a, None, "In a bookmark", Some("https://no.test/"), now), None, "a bookmark holds nothing");
                (work, a, b, deep)
            })
            .unwrap();
        let names = |s: &Store, id: u64| s.tree.find(id).unwrap().kids.iter().map(|k| k.label().to_string()).collect::<Vec<_>>();
        assert_eq!(names(&s, work), ["apple", "Zebra", "Deep"]);
        assert_eq!(names(&s, deep), ["d.test/page"], "a bookmark without a name goes by its address");
        assert_eq!(s.tree.folders().iter().map(|f| (f.1.as_str(), f.2)).collect::<Vec<_>>(), [("Bookmarks bar", 0), ("Work", 1), ("Deep", 2), ("Other bookmarks", 0)]);
        // Moving within a folder, and into another; a folder does not go into itself.
        s.change(|tree, _| {
            assert!(tree.move_to(b, work, 3));
            assert!(!tree.move_to(work, deep, 0) && !tree.move_to(work, work, 0) && !tree.move_to(a, a, 0));
            assert!(tree.move_to(a, OTHER, 0));
        })
        .unwrap();
        assert_eq!((names(&s, work), names(&s, OTHER)), (vec!["Deep".to_string(), "apple".to_string()], vec!["Zebra".to_string()]));
        assert_eq!(s.tree.parent_of(a), Some((OTHER, 0)));
        // By name: folders first.
        s.change(|tree, now| {
            tree.add(work, Some(0), "banana", Some("https://b.test/"), now);
            tree.sort(work, "name")
        })
        .unwrap();
        assert_eq!(names(&s, work), ["Deep", "apple", "banana"]);
        // Edited; the two roots keep their names.
        s.change(|tree, _| {
            assert!(tree.edit(b, Some("Apple\tpie"), Some("https://pie.test/")));
            assert!(tree.edit(deep, Some("Deeper"), Some("https://ignored.test/")));
            assert!(!tree.edit(BAR, Some("Mine"), None) && !tree.edit(999, Some("x"), None));
        })
        .unwrap();
        assert_eq!(s.tree.find(b).map(|n| (n.title.as_str(), n.url.as_deref())), Some(("Apple pie", Some("https://pie.test/"))));
        assert!(s.tree.find(deep).unwrap().is_folder());
        assert!(s.marked("https://pie.test/") && !s.marked("https://a.test/"));
        // A folder taken out goes with all it holds, and comes back where it was.
        assert_eq!(s.remove(&[deep, a]), 2);
        assert!(!s.marked("https://www.d.test/page") && !s.marked("https://z.test/"));
        assert!(s.put_back() && !s.put_back(), "what was taken out together comes back together");
        assert_eq!(names(&s, work), ["Deeper", "Apple pie", "banana"]);
        assert!(s.marked("https://www.d.test/page"));
        // And all of it is the same when read again.
        let again = t.open();
        assert_eq!(again.tree, s.tree);
        assert_eq!(again.tree.count(), 4);
    }

    #[test]
    fn what_is_typed_is_met_with_the_places_gone_to_most_and_most_lately() {
        let t = Temp::new("offers");
        let n = now();
        let mut lines = String::new();
        let mut put = |url: &str, how: char, ago: i64| lines.push_str(&format!("V\t{}\t{how}\t{url}\n", n - ago * DAY));
        // A place gone to often but long ago; one gone to lately; one typed.
        for ago in 60..70 {
            put("https://old.example/news", 'l', ago);
        }
        for ago in 1..4 {
            put("https://new.example/news", 'l', ago);
        }
        put("https://typed.example/news", 't', 2);
        put("https://typed.example/news", 't', 3);
        put("https://www.rust-lang.org/learn", 'l', 1);
        put("https://docs.rs/serde_json/latest/", 'l', 1);
        put("https://expired.example/news", 'l', 200);
        lines.push_str("T\thttps://www.rust-lang.org/learn\tLearn Rust\nT\thttps://docs.rs/serde_json/latest/\tserde_json - Rust\n");
        append(&t.0, &lines).unwrap();
        let mut s = t.open();
        s.change(|tree, now| {
            tree.add(BAR, None, "News of the marked", Some("https://marked.example/"), now);
            tree.add(BAR, None, "Rust docs", Some("https://docs.rs/serde_json/latest/"), now);
        })
        .unwrap();
        let f = |url: &str| s.history.frecency(s.history.find(url).unwrap(), n);
        // Three visits in the last days outweigh ten of two months ago: 3 × ~0.95 against 10 × ~0.23.
        assert!(f("https://new.example/news") > f("https://old.example/news"));
        assert!((f("https://old.example/news") - (60..70).map(|d| (-(d as f64) / 30.0).exp2()).sum::<f64>()).abs() < 1e-6);
        // Two typed visits count as four.
        assert!((f("https://typed.example/news") - 2.0 * ((-2.0f64 / 30.0).exp2() + (-3.0f64 / 30.0).exp2())).abs() < 1e-6);
        assert!(s.history.find("https://expired.example/news").is_none(), "what is older than ninety days is forgotten");
        let urls = |typed: &str| s.offers(typed, 6, n).into_iter().map(|o| o.url).collect::<Vec<_>>();
        assert_eq!(urls("news"), ["https://typed.example/news", "https://new.example/news", "https://old.example/news", "https://marked.example/"]);
        // Words match where words begin, in the title or the address, in any order and any case.
        assert_eq!(urls("rust learn"), ["https://www.rust-lang.org/learn"]);
        assert_eq!(urls("LANG"), ["https://www.rust-lang.org/learn"]);
        assert_eq!(urls("ust"), [] as [&str; 0]);
        assert_eq!(urls("json"), ["https://docs.rs/serde_json/latest/"]);
        assert_eq!(urls(".org"), ["https://www.rust-lang.org/learn"]);
        assert_eq!(urls("https://www.rust"), ["https://www.rust-lang.org/learn", "https://docs.rs/serde_json/latest/"]);
        assert_eq!(urls("docs"), ["https://docs.rs/serde_json/latest/"], "by the name of its bookmark too");
        assert_eq!(urls("  "), [] as [&str; 0]);
        // A bookmarked place says so, and goes before one that is not when gone to as much; but a
        // place whose address begins with what is typed goes before both.
        let rust = s.offers("rust l", 6, n);
        assert_eq!(rust.iter().map(|o| (o.url.as_str(), o.marked)).collect::<Vec<_>>(), [("https://docs.rs/serde_json/latest/", true), ("https://www.rust-lang.org/learn", false)]);
        assert_eq!(urls("rust"), ["https://www.rust-lang.org/learn", "https://docs.rs/serde_json/latest/"]);
        assert_eq!(s.offers("marked", 6, n)[0].title, "News of the marked");
        // The address is finished with the site gone to most; past the site's name, with the page.
        assert_eq!(s.complete("ne", n).as_deref(), Some("new.example"));
        assert_eq!(s.complete("ty", n).as_deref(), Some("typed.example"));
        assert_eq!(s.complete("mar", n).as_deref(), Some("marked.example"));
        assert_eq!(s.complete("docs.rs/s", n).as_deref(), Some("docs.rs/serde_json/latest/"));
        assert_eq!(s.complete("https://www.rust", n).as_deref(), Some("rust-lang.org"));
        assert_eq!((s.complete("n", n), s.complete("new example", n), s.complete("xample", n)), (None, None, None));
        // The new tab page: one place for each site, the most gone to first, without what was taken off.
        assert_eq!(s.top(3, n).iter().map(|p| p.0).collect::<Vec<_>>(), ["https://typed.example/news", "https://new.example/news", "https://old.example/news"]);
        s.change(|tree, _| tree.hidden.push("https://new.example/news".to_string())).unwrap();
        assert_eq!(s.top(2, n).iter().map(|p| p.0).collect::<Vec<_>>(), ["https://typed.example/news", "https://old.example/news"]);
    }

    #[test]
    fn visits_are_forgotten_one_by_one_by_the_day_and_when_they_are_old() {
        let t = Temp::new("forget");
        let n = now();
        let mut lines = String::new();
        for (url, ago) in [("https://a.test/", 5 * DAY), ("https://b.test/", 3 * DAY), ("https://a.test/", 2 * DAY), ("https://c.test/", 3000), ("https://a.test/", 60), ("https://gone.test/", 91 * DAY)] {
            lines.push_str(&format!("V\t{}\tl\t{url}\n", n - ago));
        }
        append(&t.0, &lines).unwrap();
        let mut s = t.open();
        assert_eq!(s.history.visits.len(), 5, "the one from ninety-one days ago has expired");
        s.forget_visit("https://a.test/", n - 2 * DAY);
        assert_eq!((s.history.visits.len(), s.history.find("https://a.test/").unwrap().visits), (4, 2));
        // The last hour; then a place altogether.
        s.forget_between(n - 3600, i64::MAX);
        assert_eq!(s.visits("", 0, 9).0.iter().map(|r| r.url).collect::<Vec<_>>(), ["https://b.test/", "https://a.test/"]);
        s.forget_visits(&[("https://b.test/".to_string(), n - 3 * DAY), ("https://nowhere.test/".to_string(), 5)]);
        s.forget_url("https://nowhere.test/");
        assert_eq!(s.visits("", 0, 9).0.iter().map(|r| r.url).collect::<Vec<_>>(), ["https://a.test/"]);
        // What is forgotten is nowhere on the disk: not in the log, and in no copy of it.
        let left: String = std::fs::read_dir(&t.0).unwrap().map(|e| std::fs::read_to_string(e.unwrap().path()).unwrap_or_default()).collect();
        assert!(!left.contains("b.test") && !left.contains("c.test") && !left.contains("gone.test") && left.contains("a.test"), "{left}");
        let again = t.open();
        assert_eq!((again.history.visits.len(), again.history.bad), (1, 0));
        // A log that is mostly waste is written out afresh; one that is not is left alone.
        assert!(!again.untidy());
        let mut lines = String::new();
        for i in 0..600 {
            lines.push_str(&format!("V\t{}\tl\thttps://old.test/{i}\n", n - 100 * DAY));
        }
        append(&t.0, &lines).unwrap();
        let mut s = t.open();
        assert!(s.untidy());
        s.compact(true);
        assert!(!s.untidy() && t.0.join("history.log.bak").exists());
        assert!(!std::fs::read_to_string(t.0.join("history.log")).unwrap().contains("old.test"));
    }

    #[test]
    fn what_an_earlier_swish_kept_is_brought_in() {
        let t = Temp::new("adopt");
        let n = now();
        std::fs::write(t.0.join("places.json"), json!({ "history": [{ "url": "https://a.test/", "title": "A", "at": n - 50 }, { "url": "https://b.test/", "title": "", "at": n - 40 }], "bookmarks": [{ "url": "https://m.test/", "title": "M" }] }).to_string()).unwrap();
        let s = t.open();
        assert_eq!(s.visits("", 0, 9).0, [Row { url: "https://b.test/", title: "", at: n - 40 }, Row { url: "https://a.test/", title: "A", at: n - 50 }]);
        assert_eq!(s.tree.roots[0].kids[0].url.as_deref(), Some("https://m.test/"));
        assert!(t.0.join("places.json.migrated").exists() && !t.0.join("places.json").exists());
        // It is no hindrance that this window has written a visit, or that an earlier try got only
        // so far; and an older Swish run since then has its file brought in as well.
        std::fs::remove_file(t.0.join("bookmarks.json")).unwrap();
        append(&t.0, &format!("V\t{n}\tl\thttps://first.test/\nT\thttps://b.test/\tNewer\n")).unwrap();
        std::fs::rename(t.0.join("places.json.migrated"), t.0.join("places.json")).unwrap();
        let s = t.open();
        assert_eq!(s.visits("", 0, 9).0.iter().map(|r| (r.url, r.title)).collect::<Vec<_>>(), [("https://first.test/", ""), ("https://b.test/", "Newer"), ("https://a.test/", "A")]);
        assert_eq!(s.tree.count(), 1);
        std::fs::write(t.0.join("places.json"), json!({ "history": [{ "url": "https://c.test/", "title": "C", "at": n }], "bookmarks": [{ "url": "https://m.test/", "title": "M" }, { "url": "https://o.test/", "title": "O" }] }).to_string()).unwrap();
        let mut s = t.open();
        assert_eq!((s.history.visits.len(), s.tree.count()), (4, 2));
        let copies = || std::fs::read_dir(&t.0).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("places.json.migrated")).map(|e| std::fs::read_to_string(e.path()).unwrap()).collect::<Vec<_>>();
        assert_eq!(copies().len(), 2, "neither copy takes the place of the other");
        // What is forgotten is not left in them, though the bookmarks are.
        s.forget_between(0, i64::MAX);
        assert!(copies().iter().all(|c| !c.contains("a.test") && !c.contains("c.test") && c.contains("https://m.test/")), "{:?}", copies());
        // An old file that makes no sense is set aside, not lost.
        let u = Temp::new("adopt-bad");
        std::fs::write(u.0.join("places.json"), "{\"history\": [").unwrap();
        let s = u.open();
        assert!(s.said[0].contains("set aside as places.json.corrupt-"), "{:?}", s.said);
        assert_eq!(s.tree.count(), 0);
    }

    #[test]
    fn a_bookmark_has_tags_and_a_keyword() {
        let t = Temp::new("tags");
        let mut s = t.open();
        let n = now();
        let (wiki, other, js) = s
            .change(|tree, now| {
                let wiki = tree.add(BAR, None, "Encyclopedia", Some("https://wiki.test/find?q=%s&go=1"), now).unwrap();
                let other = tree.add(OTHER, None, "Plain", Some("https://plain.test/"), now).unwrap();
                let js = tree.add(OTHER, None, "Gadget", Some("javascript:go('%s')"), now).unwrap();
                assert!(tree.tag(wiki, " reading, Work ,,work,caf\u{e9}\ttables") && !tree.tag(BAR, "no"));
                assert!(tree.set_keyword(wiki, " W ") && tree.set_keyword(other, "p") && tree.set_keyword(js, "j"));
                (wiki, other, js)
            })
            .unwrap();
        assert_eq!(s.tree.find(wiki).map(|k| (k.tags.join("|"), k.keyword.clone())), Some(("reading|Work|caf\u{e9} tables".to_string(), "w".to_string())));
        // What follows the keyword is filled in, and means nothing but itself there.
        let to = |s: &Store, typed: &str| s.keyed(typed).map(|k| k.1);
        assert_eq!(to(&s, "w cats").as_deref(), Some("https://wiki.test/find?q=cats&go=1"));
        assert_eq!(to(&s, " W  a&b=c #1 50% caf\u{e9}/../x").as_deref(), Some("https://wiki.test/find?q=a%26b%3Dc%20%231%2050%25%20caf%C3%A9%2F..%2Fx&go=1"));
        assert_eq!(to(&s, "w").as_deref(), Some("https://wiki.test/find?q=&go=1"));
        assert_eq!(s.keyed("w x").unwrap().0, "Encyclopedia");
        // Without a place for words there is nothing to say after it; and a script is never reached by typing.
        assert_eq!((to(&s, "p").as_deref(), to(&s, "p more"), to(&s, "j x"), to(&s, "nothing"), to(&s, "")), (Some("https://plain.test/"), None, None, None, None));
        assert_eq!(s.tree.find(js).unwrap().keyword, "");
        // A keyword belongs to one bookmark; words put in as they are do not lead elsewhere.
        s.change(|tree, _| tree.set_keyword(other, "w")).unwrap();
        assert_eq!((to(&s, "w").as_deref(), s.tree.find(wiki).unwrap().keyword.as_str()), (Some("https://plain.test/"), ""));
        assert_eq!(filled("https://a.test/%S", "x/y?z").as_deref(), Some("https://a.test/x/y?z"));
        assert_eq!((filled("mine:%S", "//evil.test/"), filled("https://a.test/", "x")), (None, None));
        // Found by its tags in the address field; the script is not offered by its name or anything else.
        let urls = |s: &Store, typed: &str| s.offers(typed, 6, n).into_iter().map(|o| o.url).collect::<Vec<_>>();
        assert_eq!(urls(&s, "tabl"), ["https://wiki.test/find?q=%s&go=1"]);
        append(&t.0, &format!("V\t{n}\tl\thttps://wiki.test/find?q=%s&go=1\n")).unwrap();
        s.catch_up();
        assert_eq!(urls(&s, "read work"), ["https://wiki.test/find?q=%s&go=1"]);
        assert_eq!((urls(&s, "gadget"), urls(&s, "javascript"), s.complete("javascript", n)), (vec![], vec![], None));
        // All of it is there when the file is read again; a file from before there were any reads as it did.
        assert_eq!(t.open().tree, s.tree);
        let old = r#"{"version":1,"next":9,"bar":{"id":1,"title":"Bookmarks bar","added":0,"children":[{"id":5,"title":"Old","added":7,"url":"https://old.test/"}]},"other":{"id":2,"title":"Other bookmarks","added":0,"children":[]},"hidden":[]}"#;
        let tree = Tree::from_json(old).unwrap();
        assert_eq!(tree.find(5).cloned(), Some(Node { id: 5, title: "Old".into(), url: Some("https://old.test/".into()), added: 7, ..Node::default() }));
        assert_eq!(Tree::from_json(&tree.to_json()), Some(tree));
    }

    #[test]
    fn bookmarks_are_copied_pasted_and_put_in_order() {
        let mut s = Store::open(None);
        let (folder, in_it, loose) = s
            .change(|tree, _| {
                let folder = tree.add(BAR, None, "Folder", None, 1).unwrap();
                let in_it = tree.add(folder, None, "In it", Some("https://b.test/"), 2).unwrap();
                tree.tag(in_it, "kept");
                (folder, in_it, tree.add(OTHER, None, "Loose", Some("https://a.test/"), 9).unwrap())
            })
            .unwrap();
        // A folder takes what is in it along, once, and the copies have numbers of their own.
        assert_eq!(s.copy(&[in_it, folder, loose]), "https://b.test/\nhttps://a.test/");
        assert_eq!(s.paste(OTHER, Some(0)), Ok(2));
        let names = |s: &Store| s.tree.roots[1].kids.iter().map(|k| k.title.clone()).collect::<Vec<_>>();
        assert_eq!(names(&s), ["Folder", "Loose", "Loose"]);
        assert_eq!(s.tree.roots[1].kids[0].kids[0].tags, ["kept"]);
        assert!(s.tree.roots[1].kids[0].id > loose && Tree::from_json(&s.tree.to_json()).is_some());
        assert_eq!(s.paste(777, None), Ok(0), "there is no such folder");
        // By date the latest is first, by address the site's name counts; folders stay first.
        s.change(|tree, _| {
            tree.add(OTHER, None, "Apple", Some("https://www.z.test/"), 5);
            tree.sort(OTHER, "date");
        })
        .unwrap();
        assert_eq!(names(&s), ["Folder", "Loose", "Loose", "Apple"]);
        s.change(|tree, _| tree.sort(OTHER, "name")).unwrap();
        assert_eq!(names(&s), ["Folder", "Apple", "Loose", "Loose"]);
        s.change(|tree, _| tree.sort(OTHER, "url")).unwrap();
        assert_eq!(names(&s), ["Folder", "Loose", "Loose", "Apple"]);
    }

    #[test]
    fn small_things_of_addresses() {
        // A script is known for one however it is written, and its code is what the address says.
        for bad in ["javascript:x()", " JavaScript:x()", "java\nscript:x()", "\u{1}javascript:x()"] {
            assert!(is_script(bad) && script(bad).as_deref() == Some("x()"), "{bad:?}");
        }
        assert!(!is_script("https://a.test/javascript:x()") && !is_script("x()") && script("https://a.test/").is_none());
        assert_eq!(script("javascript:a(%22%C3%A9 %25%22)?b:c#d").as_deref(), Some("a(\"\u{e9} %\")?b:c#d"));
        assert!(may_mark("javascript:x()") && !may_mark("x y") && !may_mark("https://%s.test/"));
        assert_eq!((bare("https://www.a.test/x"), bare("http://a.test"), bare("file:///C:/x")), ("a.test/x", "a.test", "file:///C:/x"));
        assert_eq!((host_of("https://www.a.test/x?y"), host_of("https://user:pw@a.test:8080/x"), host_of("a.test#f")), ("a.test", "a.test", "a.test"));
        assert!(begins_word("the quick-brown fox", "bro") && begins_word("the quick", "the") && !begins_word("the quick", "uick"));
        assert!(begins_word("a.test/docs", "/docs") && begins_word("crème brûlée", "brû") && !begins_word("abc", "abcd"));
    }

    /// How long the store takes with a hundred thousand visits and two thousand bookmarks:
    /// `cargo test --release store_times -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn store_times() {
        let t = Temp::new("times");
        fill(&t.0, 100_000, 2000);
        let size = std::fs::metadata(t.0.join("history.log")).unwrap().len();
        let time = |what: &str, f: &mut dyn FnMut()| {
            let begun = std::time::Instant::now();
            f();
            println!("{what}: {:.2} ms", begun.elapsed().as_secs_f64() * 1000.0);
        };
        let mut s = t.open();
        println!("log as added to: {size} bytes; {} visits to {} places; {} bookmarks", s.history.visits.len(), s.history.places.len(), s.tree.count());
        time("read everything (log as added to)", &mut || drop(t.open()));
        time("write the log out afresh", &mut || s.compact(true));
        println!("log written afresh: {} bytes", std::fs::metadata(t.0.join("history.log")).unwrap().len());
        time("read everything (log written afresh)", &mut || drop(t.open()));
        let n = now();
        time("add one visit to the log", &mut || append(&t.0, &format!("V\t{n}\tl\thttps://site7.example/new\n")).unwrap());
        time("take in what was added", &mut || {
            let _ = s.catch_up();
        });
        time("finish an address (complete)", &mut || drop(s.complete("site4", n)));
        time("offers for two typed words", &mut || drop(s.offers("site page", 8, n)));
        time("offers for one letter", &mut || drop(s.offers("s", 8, n)));
        time("a page of history", &mut || drop(s.visits("", 0, 150)));
        time("a page of history, looked for, far down", &mut || drop(s.visits("page 7", 5000, 150)));
        time("add a bookmark (read, change, write, flush)", &mut || drop(s.change(|tree, now| tree.add(BAR, None, "New", Some("https://new.example/"), now))));
        time("is this address bookmarked", &mut || {
            let _ = s.marked("https://site7.example/page/7");
        });
        time("forget one visit (the log is written afresh)", &mut || s.forget_visit("https://site7.example/new", n));
    }

    /// A profile with this many visits and bookmarks in it, as a window would have written them.
    pub fn fill(dir: &Path, visits: usize, marks: usize) {
        let n = now();
        let mut lines = String::new();
        let mut seed = 12345u64;
        let mut rand = move |below: u64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) % below
        };
        for i in 0..visits {
            // Some sites and pages are gone to again and again, most a few times.
            let site = rand(40).min(rand(3000));
            let page = rand(60).min(rand(12));
            let at = n - (KEEP_DAYS - 1) * DAY + (i as i64 * (KEEP_DAYS - 2) * DAY / visits as i64);
            let url = format!("https://www.site{site}.example/section/page/{page}?ref=home");
            lines.push_str(&format!("V\t{at}\t{}\t{url}\n", if i % 9 == 0 { 't' } else { 'l' }));
            if i % 3 == 0 {
                lines.push_str(&format!("T\t{url}\tPage {page} of the site numbered {site} - Example\n"));
            }
        }
        append(dir, &lines).unwrap();
        let mut s = Store::open(Some(dir.to_path_buf()));
        s.change(|tree, now| {
            let mut folder = BAR;
            for i in 0..marks {
                if i % 40 == 0 {
                    folder = tree.add(if i % 200 == 0 { BAR } else { OTHER }, None, &format!("Folder {}", i / 40), None, now).unwrap();
                }
                tree.add(folder, None, &format!("Bookmark number {i} of the lot"), Some(&format!("https://www.site{}.example/bookmarked/{i}", i % 300)), now);
            }
        })
        .unwrap();
    }
}
