//! Dictionaries as Hunspell has them, which most Linux systems keep: a list of words with flags, and
//! the endings and beginnings that the flags stand for. Words that are made of others are taken for
//! right if each of their parts is one, whatever the dictionary says of which may be joined.

use super::Speller;
use crate::map::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

/// The dictionaries at hand, read when they are first asked.
pub struct Shelf {
    places: Vec<PathBuf>,
    open: HashMap<String, Option<Rc<Book>>>,
}

/// Where dictionaries are kept.
#[cfg(not(any(test, windows, target_os = "macos")))]
pub fn places() -> Vec<PathBuf> {
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty());
    let mut out: Vec<PathBuf> = env("DICPATH").map(|v| std::env::split_paths(&v).collect()).unwrap_or_default();
    let home = env("XDG_DATA_HOME").map(PathBuf::from).or_else(|| env("HOME").map(|h| PathBuf::from(h).join(".local/share")));
    let shared = env("XDG_DATA_DIRS").map(|v| std::env::split_paths(&v).collect()).unwrap_or_else(|| vec![PathBuf::from("/usr/local/share"), PathBuf::from("/usr/share")]);
    for dir in home.into_iter().chain(shared) {
        out.extend(["hunspell", "myspell", "myspell/dicts"].map(|d| dir.join(d)));
    }
    out
}

/// The language the system is in, as its variables have it.
fn own() -> String {
    let said = ["LC_ALL", "LC_MESSAGES", "LANG"].iter().filter_map(|k| std::env::var(k).ok()).find(|v| !v.is_empty());
    said.map(|v| v.split(['.', '@']).next().unwrap_or("").to_string()).filter(|v| v != "C" && v != "POSIX").unwrap_or_else(|| "en_US".into())
}

impl Shelf {
    pub fn new(places: Vec<PathBuf>) -> Shelf {
        Shelf { places, open: HashMap::default() }
    }

    #[cfg(test)]
    pub fn for_tests() -> Shelf {
        let mut s = Shelf::new(Vec::new());
        let aff = "TRY esianrtolcdugmphbyfvkwz\nSFX S Y 1\nSFX S 0 s .\n";
        let dic = "20\nhello/S\nhelp/S\nworld/S\nthis\nis\na\nthe\nright\nword/S\none\ntwo\nI\ngood\nday/S\n";
        s.open.insert("xx_test".into(), Some(Rc::new(Book::read(aff, dic))));
        s.open.insert(String::new(), None);
        s
    }

    fn book(&mut self, lang: &str) -> Option<Rc<Book>> {
        let named = if lang.is_empty() { own() } else { lang.to_string() };
        let want = named.replace('-', "_").to_ascii_lowercase();
        // A name that could lead out of the folders is no language.
        if !want.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return None;
        }
        if let Some(b) = self.open.get(&want) {
            return b.clone();
        }
        let found = self.find(&want).and_then(|(aff, dic)| {
            let (aff, dic) = (std::fs::read(aff).ok()?, std::fs::read(dic).ok()?);
            let set = aff.split(|&b| b == b'\n').find_map(|l| std::str::from_utf8(l).ok()?.trim().strip_prefix("SET ").map(|s| s.trim().to_ascii_uppercase())).unwrap_or_else(|| "ISO8859-1".into());
            let read = |bytes: &[u8]| crate::charsets::find(&label(&set)).map_or_else(|| String::from_utf8_lossy(bytes).into_owned(), |t| crate::charsets::decode(bytes, t.1));
            Some(Rc::new(Book::read(&read(&aff), &read(&dic))))
        });
        self.open.insert(want, found.clone());
        found
    }

    /// The files of a language: for the same country if there are any, else for any.
    fn find(&self, want: &str) -> Option<(PathBuf, PathBuf)> {
        let base = want.split('_').next()?;
        let mut best: Option<(u32, PathBuf)> = None;
        for dir in &self.places {
            for f in std::fs::read_dir(dir).into_iter().flatten().flatten().map(|f| f.path()) {
                let Some(name) = f.file_stem().and_then(|s| s.to_str()).filter(|_| f.extension().is_some_and(|e| e == "dic")) else { continue };
                let name = name.replace('-', "_").to_ascii_lowercase();
                // Lists of where words are hyphenated are kept beside them.
                let rank = match name.strip_prefix(base) {
                    Some(_) if name == want => 3,
                    Some("") => 2,
                    Some(r) if r.starts_with('_') => if name == "en_us" { 2 } else { 1 },
                    _ => continue,
                };
                let first = |(r, old): &(u32, PathBuf)| rank > *r || (rank == *r && f < *old);
                if f.with_extension("aff").is_file() && best.as_ref().is_none_or(first) {
                    best = Some((rank, f));
                }
            }
        }
        best.map(|(_, dic)| (dic.with_extension("aff"), dic))
    }
}

/// What the web calls an encoding.
fn label(set: &str) -> String {
    match set.strip_prefix("ISO8859-") {
        Some(n) => format!("ISO-8859-{n}"),
        None => set.strip_prefix("MICROSOFT-CP").map_or_else(|| set.to_string(), |n| format!("WINDOWS-{n}")),
    }
}

impl Speller for Shelf {
    fn knows(&mut self, lang: &str, word: &str) -> bool {
        self.book(lang).is_none_or(|b| b.knows(word))
    }
    fn suggest(&mut self, lang: &str, word: &str) -> Vec<String> {
        self.book(lang).map(|b| b.suggest(word)).unwrap_or_default()
    }
}

type Flag = u32;

/// An ending or a beginning: what goes, what comes in its place, and what the word has to be like.
struct Affix {
    flag: Flag,
    cross: bool,
    strip: String,
    add: String,
    more: Vec<Flag>,
    when: Vec<(bool, String)>,
}

#[derive(Default)]
pub struct Book {
    words: HashMap<String, Vec<Flag>>,
    endings: HashMap<Option<char>, Vec<Affix>>,
    beginnings: HashMap<Option<char>, Vec<Affix>>,
    /// Mistakes that are often made.
    often: Vec<(String, String)>,
    letters: Vec<char>,
    joins: bool,
    least: usize,
    never: Option<Flag>,
    partly: Option<Flag>,
    inside: Option<Flag>,
    unsaid: Option<Flag>,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    One,
    Two,
    Number,
}

fn flags(text: &str, kind: Kind, alias: &[Vec<Flag>]) -> Vec<Flag> {
    if let Some(a) = text.parse::<usize>().ok().filter(|_| !alias.is_empty()).and_then(|n| alias.get(n.checked_sub(1)?)) {
        return a.clone();
    }
    match kind {
        Kind::One => text.chars().map(|c| c as Flag).collect(),
        Kind::Two => text.chars().collect::<Vec<_>>().chunks(2).map(|c| (c[0] as Flag) << 16 | c.get(1).map_or(0, |&c| c as Flag & 0xFFFF)).collect(),
        Kind::Number => text.split(',').filter_map(|n| n.trim().parse().ok()).collect(),
    }
}

/// What a word has to end or begin with for an affix: letters, each one of some or none of some.
fn condition(text: &str) -> Vec<(bool, String)> {
    let mut out = Vec::new();
    let mut cs = text.chars();
    while let Some(c) = cs.next() {
        match c {
            '.' => out.push((false, String::new())),
            '[' => {
                let set: String = cs.by_ref().take_while(|&c| c != ']').collect();
                out.push(match set.strip_prefix('^') {
                    Some(s) => (false, s.to_string()),
                    None => (true, set),
                });
            }
            c => out.push((true, c.to_string())),
        }
    }
    if text == "." { Vec::new() } else { out }
}

impl Affix {
    /// The word that this was put to, if it was.
    fn taken(&self, word: &str, ending: bool) -> Option<String> {
        let fits = |c: char, (is, set): &(bool, String)| set.contains(c) == *is;
        if ending {
            let stem = word.strip_suffix(self.add.as_str())?.to_string() + &self.strip;
            let n = stem.chars().count().checked_sub(self.when.len())?;
            (stem.chars().count() > 0 && stem.chars().skip(n).zip(&self.when).all(|(c, w)| fits(c, w))).then_some(stem)
        } else {
            let stem = self.strip.clone() + word.strip_prefix(self.add.as_str())?;
            (stem.chars().count() >= self.when.len().max(1) && stem.chars().zip(&self.when).all(|(c, w)| fits(c, w))).then_some(stem)
        }
    }
}

impl Book {
    pub fn read(aff: &str, dic: &str) -> Book {
        let mut b = Book { least: 3, ..Book::default() };
        let mut kind = Kind::One;
        for l in aff.lines() {
            match l.trim() {
                "FLAG long" => kind = Kind::Two,
                "FLAG num" => kind = Kind::Number,
                _ => {}
            }
        }
        let mut alias: Vec<Vec<Flag>> = Vec::new();
        let mut cross: HashMap<(bool, Flag), bool> = HashMap::default();
        let mut aliased = false;
        for l in aff.lines() {
            let p: Vec<&str> = l.split_whitespace().collect();
            let one = |t: &str| flags(t, kind, &[]).first().copied();
            match p[..] {
                // The first such line says how many there are.
                ["AF", _, ..] if !aliased => aliased = true,
                ["AF", f, ..] => alias.push(flags(f, kind, &[])),
                ["SFX" | "PFX", f, x @ ("Y" | "N"), n] if n.parse::<usize>().is_ok() => {
                    if let Some(f) = one(f) {
                        cross.insert((p[0] == "SFX", f), x == "Y");
                    }
                }
                ["SFX" | "PFX", f, strip, add, ref rest @ ..] => {
                    let Some(flag) = one(f) else { continue };
                    let ending = p[0] == "SFX";
                    let none = |t: &str| if t == "0" { String::new() } else { t.to_string() };
                    let (add, more) = add.split_once('/').unwrap_or((add, ""));
                    let more = if more.is_empty() { Vec::new() } else { flags(more, kind, &alias) };
                    let add = none(add);
                    let key = if ending { add.chars().next_back() } else { add.chars().next() };
                    let a = Affix { flag, cross: cross.get(&(ending, flag)) == Some(&true), strip: none(strip), add, more, when: condition(rest.first().unwrap_or(&".")) };
                    if ending { &mut b.endings } else { &mut b.beginnings }.entry(key).or_default().push(a);
                }
                ["REP", from, to, ..] => b.often.push((from.to_string(), to.replace('_', " "))),
                ["TRY", t, ..] => b.letters = t.chars().filter(|c| c.is_alphabetic()).collect(),
                ["COMPOUNDMIN", n, ..] => b.least = n.parse().unwrap_or(3).max(1),
                ["COMPOUNDFLAG" | "COMPOUNDBEGIN", ..] => b.joins = true,
                ["FORBIDDENWORD", f, ..] => b.never = one(f),
                ["NEEDAFFIX" | "PSEUDOROOT", f, ..] => b.partly = one(f),
                ["ONLYINCOMPOUND", f, ..] => b.inside = one(f),
                ["NOSUGGEST", f, ..] => b.unsaid = one(f),
                _ => {}
            }
        }
        for l in dic.lines().skip(1) {
            let l = l.split('\t').next().unwrap_or("").trim();
            // What is after a space there is about the word, as `st:`.
            let l = l.find(" ").filter(|&i| l[i + 1..].split_once(':').is_some_and(|m| m.0.len() == 2)).map_or(l, |i| l[..i].trim());
            let (word, own) = match l.replace("\\/", "\u{1}").rsplit_once('/') {
                Some((w, f)) => (w.replace('\u{1}', "/"), flags(f.trim(), kind, &alias)),
                None => (l.replace("\\/", "/"), Vec::new()),
            };
            if !word.is_empty() {
                b.words.entry(word).or_default().extend(own);
            }
        }
        b
    }

    fn has(own: &[Flag], f: Option<Flag>) -> bool {
        f.is_some_and(|f| own.contains(&f))
    }

    /// Is there such a word, with one of these flags if it has to have one?
    fn stem(&self, word: &str, need: Option<Flag>) -> bool {
        self.words.get(word).is_some_and(|own| !Self::has(own, self.never) && !Self::has(own, self.inside) && match need {
            Some(f) => own.contains(&f),
            None => !Self::has(own, self.partly),
        })
    }

    fn with<'a>(map: &'a HashMap<Option<char>, Vec<Affix>>, c: Option<char>) -> impl Iterator<Item = &'a Affix> {
        map.get(&c).into_iter().chain(map.get(&None).filter(|_| c.is_some())).flatten()
    }

    /// A word that has an ending, which may have one itself.
    fn ended(&self, word: &str, need: Option<Flag>, deep: bool) -> bool {
        Self::with(&self.endings, word.chars().next_back()).any(|a| {
            need.is_none_or(|f| a.more.contains(&f)) && !(need.is_none() && Self::has(&a.more, self.partly)) && a.taken(word, true).is_some_and(|s| self.stem(&s, Some(a.flag)) || deep && self.ended(&s, Some(a.flag), false))
        })
    }

    fn plain(&self, word: &str) -> bool {
        if self.words.get(word).is_some_and(|own| Self::has(own, self.never)) {
            return false;
        }
        self.stem(word, None) || self.ended(word, None, true) || Self::with(&self.beginnings, word.chars().next()).any(|p| {
            p.taken(word, false).is_some_and(|s| {
                self.stem(&s, Some(p.flag)) || p.cross && Self::with(&self.endings, s.chars().next_back()).filter(|a| a.cross).any(|a| a.taken(&s, true).is_some_and(|t| self.words.get(&t).is_some_and(|own| own.contains(&a.flag) && (own.contains(&p.flag) || a.more.contains(&p.flag)))))
            })
        })
    }

    /// A word made of others.
    fn joined(&self, word: &str, parts: usize) -> bool {
        let cuts: Vec<usize> = word.char_indices().map(|c| c.0).collect();
        let n = cuts.len();
        (self.least..n.saturating_sub(self.least - 1)).any(|k| {
            let (a, z) = word.split_at(cuts[k]);
            let (upper, known) = (capital(z), |w: &str| self.plain(w) || self.words.contains_key(w));
            (known(a) || known(&capital(a))) && (known(z) || known(&upper) || parts > 2 && self.joined(z, parts - 1))
        })
    }

    pub fn knows(&self, word: &str) -> bool {
        let word = word.replace('\u{2019}', "'").replace('\u{AD}', "");
        let lower = word.to_lowercase();
        let first = word.chars().next().is_some_and(char::is_uppercase);
        let all = first && word.chars().all(|c| !c.is_lowercase());
        let any = |w: &str| self.plain(w) || self.joins && self.joined(w, 3);
        any(&word) || first && (all || word.chars().skip(1).all(|c| !c.is_uppercase())) && any(&lower) || all && any(&capital(&lower))
    }

    pub fn suggest(&self, word: &str) -> Vec<String> {
        let word = word.replace('\u{2019}', "'");
        if word.is_empty() {
            return Vec::new();
        }
        let first = word.chars().next().is_some_and(char::is_uppercase);
        let low = word.to_lowercase();
        let cs: Vec<char> = low.chars().collect();
        let mut tries: Vec<String> = Vec::new();
        for (from, to) in &self.often {
            tries.extend(low.match_indices(from.as_str()).map(|(i, _)| format!("{}{to}{}", &low[..i], &low[i + from.len()..])));
        }
        let n = cs.len();
        let made = |f: &dyn Fn(&mut Vec<char>)| {
            let mut c = cs.clone();
            f(&mut c);
            c.into_iter().collect::<String>()
        };
        tries.extend((1..n).map(|i| made(&|c| c.swap(i - 1, i))));
        for i in 0..=n {
            tries.extend(self.letters.iter().map(|&l| made(&|c| c.insert(i, l))));
        }
        tries.extend((0..n).map(|i| made(&|c| {
            c.remove(i);
        })));
        for i in 0..n {
            tries.extend(self.letters.iter().map(|&l| made(&|c| c[i] = l)));
        }
        tries.extend((1..n).map(|i| made(&|c| c.insert(i, ' '))));
        let mut seen: HashSet<String> = HashSet::default();
        let mut out = Vec::new();
        for t in tries {
            if out.len() >= super::BEST || !seen.insert(t.clone()) {
                continue;
            }
            let named = capital(&t);
            let silent = |w: &str| self.words.get(w).is_some_and(|o| Self::has(o, self.unsaid));
            let ok = !t.trim().is_empty() && t.split(' ').all(|p| !p.is_empty() && !silent(p) && (self.plain(p) || p == named.to_lowercase() && self.plain(&named)));
            if ok {
                out.push(if first || !t.contains(' ') && !self.plain(&t) { named } else { t });
            }
        }
        out
    }
}

fn capital(word: &str) -> String {
    let mut cs = word.chars();
    cs.next().map_or(String::new(), |c| c.to_uppercase().collect::<String>() + cs.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    const AFF: &str = "SET UTF-8\nTRY esianrtolcdugmphbyfvkwz\nFORBIDDENWORD !\nNOSUGGEST %\nNEEDAFFIX ~\nREP 2\nREP f ph\nREP alot a_lot\n\
        PFX U Y 1\nPFX U 0 un .\nSFX D Y 4\nSFX D 0 d e\nSFX D y ied [^aeiou]y\nSFX D 0 ed [^ey]\nSFX D 0 ed [aeiou]y\nSFX S N 1\nSFX S 0 s/P .\nSFX P N 1\nSFX P 0 ' s\n";
    const DIC: &str = "9\nlock/UDS\nplay/D\ncarry/D\nphone/S\nParis\nNATO\nbad/!\nrude/%\nstem/~S\na\nlot\nkm\\/h\nmouse st:mouse po:noun\n";

    #[test]
    fn endings_and_beginnings_are_told_by_their_flags() {
        let b = Book::read(AFF, DIC);
        for w in ["lock", "Lock", "LOCK", "unlock", "unlocked", "locked", "locks", "locks'", "played", "carried", "Paris", "PARIS", "NATO", "stems", "mouse", "km/h", "rude"] {
            assert!(b.knows(w), "{w}");
        }
        for w in ["carryed", "plaied", "unplay", "paris", "nato", "Nato", "bad", "stem", "loks", "lOCK", "unlocks", ""] {
            assert!(!b.knows(w), "{w}");
        }
    }

    #[test]
    fn what_was_meant_is_near_what_was_typed() {
        let b = Book::read(AFF, DIC);
        assert_eq!(b.suggest("fone")[0], "phone");
        assert_eq!(b.suggest("alot")[0], "a lot");
        assert_eq!(b.suggest("Lokc"), ["Lock"]);
        assert_eq!(b.suggest("paris"), ["Paris"]);
        assert!(!b.suggest("rud").contains(&"rude".to_string()));
        assert!(b.suggest("zzzzzz").is_empty() && b.suggest("").is_empty());
    }

    #[test]
    fn flags_come_in_several_ways_and_words_are_joined() {
        let b = Book::read("FLAG long\nCOMPOUNDFLAG zz\nAF 2\nAF AaBb\nAF Bb\nSFX Bb Y 1\nSFX Bb 0 en .\n", "3\nHaus/1\nT\u{FC}r/2\nboot\n");
        for (w, is) in [("Haus", true), ("Hausen", true), ("T\u{FC}ren", true), ("Haust\u{FC}r", true), ("Haust\u{FC}ren", true), ("Hausboot", true), ("Hausx", false), ("booten", false)] {
            assert_eq!(b.knows(w), is, "{w}");
        }
        let b = Book::read("FLAG num\nSFX 7 N 1\nSFX 7 0 s .\n", "1\ncat/12,7\n");
        assert!(b.knows("cats") && !b.knows("dogs"));
    }

    #[test]
    fn dictionaries_are_found_by_language() {
        let dir = std::env::temp_dir().join(format!("swish-spell-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, word) in [("en_GB", "colour"), ("en_US", "color"), ("fr", "\u{E9}t\u{E9}"), ("hyph_de_DE", "x")] {
            std::fs::write(dir.join(format!("{name}.aff")), if name == "fr" { "SET ISO8859-1\n" } else { "SET UTF-8\n" }).unwrap();
            let bytes = if name == "fr" { [b"1\n" as &[u8], &[0xE9, b't', 0xE9]].concat() } else { format!("1\n{word}\n").into_bytes() };
            std::fs::write(dir.join(format!("{name}.dic")), bytes).unwrap();
        }
        let mut s = Shelf::new(vec![dir.clone(), dir.join("none")]);
        assert!(s.knows("en-GB", "colour") && !s.knows("en-GB", "color"));
        assert!(s.knows("en-AU", "color") && !s.knows("en", "colour"), "the one most use stands for the others");
        assert!(s.knows("fr-CA", "\u{E9}t\u{E9}") && !s.knows("fr", "ete"));
        assert!(s.knows("de", "anything") && s.knows("../en", "anything"), "without a dictionary nothing is wrong");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
