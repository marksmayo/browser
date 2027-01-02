//! Spelling: which words of what the user types are not in the dictionary, and what they may have
//! meant. The dictionary is the system's own, asked on this machine by a thread of its own: no text
//! goes anywhere else, and a page is told nothing of it. Words that the user adds are kept in the
//! browser's profile; the system's dictionary is only ever read.

#[cfg(any(test, not(any(windows, target_os = "macos"))))]
mod hunspell;
#[cfg(target_os = "macos")]
mod mac;
mod page;
#[cfg(windows)]
mod win;

pub use page::Slip;
pub(crate) use page::Slips;

use crate::map::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// A dictionary of the system's.
trait Speller {
    /// Is the word in the dictionary? A language that there is none for has no wrong words.
    fn knows(&mut self, lang: &str, word: &str) -> bool;
    /// What may have been meant, the likeliest first.
    fn suggest(&mut self, lang: &str, word: &str) -> Vec<String>;
}

enum Ask {
    Words(String, Vec<String>, Option<Arc<dyn Fn() + Send + Sync>>),
    Suggest(String, String, Sender<Vec<String>>),
}

#[derive(Default)]
struct Store {
    /// What the dictionary said of each word of a language; nothing while it is being asked.
    told: HashMap<(String, String), Option<bool>>,
    /// The words that the user added, once they are read.
    own: Option<HashSet<String>>,
    way: Option<Sender<Ask>>,
}

static STORE: Mutex<Option<Store>> = Mutex::new(None);
static ANSWERED: Condvar = Condvar::new();
/// Counts the answers, so that a page knows when to look again.
static STAMP: AtomicU64 = AtomicU64::new(0);
/// How many words are kept, how long a word may be, and how many suggestions there are at most.
const MANY: usize = 50_000;
const LONG: usize = 60;
pub const BEST: usize = 5;

pub fn stamp() -> u64 {
    STAMP.load(Ordering::Relaxed)
}

fn store() -> MutexGuard<'static, Option<Store>> {
    let mut s = STORE.lock().unwrap_or_else(PoisonError::into_inner);
    s.get_or_insert_default();
    s
}

/// The dictionaries there are here.
fn system() -> Box<dyn Speller> {
    #[cfg(test)]
    return Box::new(hunspell::Shelf::for_tests());
    #[cfg(all(not(test), windows))]
    return Box::new(win::Windows::new());
    #[cfg(all(not(test), target_os = "macos"))]
    return Box::new(mac::Mac::new());
    #[cfg(all(not(test), not(any(windows, target_os = "macos"))))]
    return Box::new(hunspell::Shelf::new(hunspell::places()));
}

fn serve(asked: Receiver<Ask>) {
    let mut speller = system();
    while let Ok(ask) = asked.recv() {
        match ask {
            Ask::Words(lang, words, wake) => {
                let all: Vec<(String, bool)> = words.into_iter().map(|w| (speller.knows(&lang, &w), w)).map(|(k, w)| (w, k)).collect();
                if let Some(s) = store().as_mut() {
                    for (w, known) in all {
                        s.told.insert((lang.clone(), w), Some(known));
                    }
                }
                STAMP.fetch_add(1, Ordering::Relaxed);
                ANSWERED.notify_all();
                if let Some(wake) = wake {
                    wake();
                }
            }
            Ask::Suggest(lang, word, answer) => {
                let mut all = speller.suggest(&lang, &word);
                all.retain(|w| !w.is_empty() && *w != word);
                all.truncate(BEST);
                let _ = answer.send(all);
            }
        }
    }
}

impl Store {
    fn ask(&mut self, ask: Ask) {
        let way = self.way.get_or_insert_with(|| {
            let (way, asked) = channel();
            if let Err(e) = std::thread::Builder::new().name("spelling".into()).spawn(move || serve(asked)) {
                eprintln!("error: no spelling is checked: {e}");
            }
            way
        });
        let _ = way.send(ask);
    }

    fn own(&mut self) -> &mut HashSet<String> {
        self.own.get_or_insert_with(|| {
            let text = file().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
            text.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect()
        })
    }

    /// Is it a word that the user added, as it is or at the start of a sentence?
    fn added(&mut self, word: &str) -> bool {
        let own = self.own();
        own.contains(word) || {
            let mut cs = word.chars();
            cs.next().is_some_and(|c| own.contains(&(c.to_lowercase().collect::<String>() + cs.as_str())))
        }
    }
}

/// Where the words are that the user added.
fn file() -> Option<PathBuf> {
    crate::ext::profile_dir().map(|d| d.join("words.txt"))
}

/// Which of these words are wrong in a language; the system's own if none is named. What is not known
/// yet is asked for, and the page's thread is woken when the answer is there.
pub fn wrong(lang: &str, words: &[&str]) -> Vec<bool> {
    let mut held = store();
    let Some(s) = held.as_mut() else { return vec![false; words.len()] };
    if s.told.len() > MANY {
        s.told.clear();
    }
    let key = |w: &str| (lang.to_string(), w.to_string());
    let mut fresh: Vec<String> = Vec::new();
    for w in words.iter().filter(|w| w.len() <= LONG) {
        if let std::collections::hash_map::Entry::Vacant(e) = s.told.entry(key(w)) {
            e.insert(None);
            fresh.push(w.to_string());
        }
    }
    if !fresh.is_empty() {
        s.ask(Ask::Words(lang.to_string(), fresh, crate::apart::woken()));
    }
    // A few words take no time to speak of: then there is no need to draw everything twice.
    let wait = if cfg!(test) { Duration::from_secs(20) } else { Duration::from_millis(8) };
    let some = |s: &mut Option<Store>| s.as_ref().is_some_and(|s| words.iter().any(|w| matches!(s.told.get(&key(w)), Some(None))));
    let (mut held, _) = ANSWERED.wait_timeout_while(held, wait, some).unwrap_or_else(PoisonError::into_inner);
    let Some(s) = held.as_mut() else { return vec![false; words.len()] };
    words.iter().map(|w| s.told.get(&key(w)) == Some(&Some(false)) && !s.added(w)).collect()
}

/// What the user may have meant by a word.
pub fn suggest(lang: &str, word: &str) -> Vec<String> {
    let (way, answer) = channel();
    if let Some(s) = store().as_mut() {
        s.ask(Ask::Suggest(lang.to_string(), word.to_string(), way));
    }
    answer.recv_timeout(Duration::from_secs(if cfg!(test) { 20 } else { 1 })).unwrap_or_default()
}

/// The user says that this is a word. In a private session that is forgotten with the rest.
pub fn learn(word: &str) {
    let word = word.trim();
    if word.is_empty() || word.len() > LONG || word.contains(char::is_whitespace) {
        return;
    }
    let fresh = store().as_mut().is_some_and(|s| s.own().insert(word.to_string()));
    STAMP.fetch_add(1, Ordering::Relaxed);
    if let Some(f) = file().filter(|_| fresh && !crate::ext::private()) {
        use std::io::Write;
        let written = std::fs::create_dir_all(f.parent().unwrap_or(&f)).and_then(|_| std::fs::OpenOptions::new().create(true).append(true).open(&f)).and_then(|mut f| writeln!(f, "{word}"));
        if let Err(e) = written {
            eprintln!("error: the word could not be kept: {e}");
        }
    }
}

/// The words of a text that can be looked up, as places among its characters. Addresses, names of
/// files and whatever has digits in it are none; nor is what is written without spaces between words.
pub fn words(text: &[char]) -> Vec<(usize, usize)> {
    let mark = |c: char| matches!(c, '\u{300}'..='\u{36F}' | '\u{591}'..='\u{5C7}' | '\u{64B}'..='\u{65F}' | '\u{AD}');
    let letter = |c: char| c.is_alphabetic() || mark(c);
    let apostrophe = |c: char| matches!(c, '\'' | '\u{2019}');
    let other = |c: char| matches!(c, '\u{E00}'..='\u{FFF}' | '\u{1000}'..='\u{109F}' | '\u{1780}'..='\u{17FF}' | '\u{3040}'..='\u{30FF}' | '\u{3400}'..='\u{9FFF}' | '\u{AC00}'..='\u{D7AF}' | '\u{20000}'..='\u{3FFFF}');
    let mut out = Vec::new();
    let mut at = 0;
    while at < text.len() {
        if text[at].is_whitespace() || text[at] == crate::select::THING {
            at += 1;
            continue;
        }
        let end = text[at..].iter().position(|&c| c.is_whitespace() || c == crate::select::THING).map_or(text.len(), |k| at + k);
        let part = &text[at..end];
        let inner = |k: usize| k > 0 && letter(part[k - 1]) && part.get(k + 1).is_some_and(|&c| letter(c));
        let odd = part.iter().enumerate().any(|(k, &c)| c.is_numeric() || other(c) || matches!(c, '@' | '/' | '\\' | '_' | '#' | '~' | '=' | '<' | '>') || (matches!(c, '.' | ':') && inner(k)));
        let mut k = 0;
        while !odd && k < part.len() {
            if !letter(part[k]) || mark(part[k]) {
                k += 1;
                continue;
            }
            let from = k;
            while k < part.len() && (letter(part[k]) || apostrophe(part[k]) && inner(k)) {
                k += 1;
            }
            if k - from > 1 {
                out.push((at + from, at + k));
            }
        }
        at = end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str) -> Vec<String> {
        let cs: Vec<char> = text.chars().collect();
        words(&cs).into_iter().map(|(a, z)| cs[a..z].iter().collect()).collect()
    }

    #[test]
    fn words_are_what_can_be_looked_up() {
        assert_eq!(found("It's 'quoted', well-known (so) a don\u{2019}t."), ["It's", "quoted", "well", "known", "so", "don\u{2019}t"]);
        assert!(found("me@site.example www.site.example C:\\dir x2 v1.2 a_b #tag \u{65E5}\u{672C}\u{8A9E} 12").is_empty());
        assert_eq!(found("e\u{301}te\u{301} na\u{EF}ve"), ["e\u{301}te\u{301}", "na\u{EF}ve"]);
        assert!(found("").is_empty());
    }

    #[test]
    fn what_the_user_adds_is_a_word_from_then_on() {
        assert_eq!(wrong("xx-TEST", &["hello", "helo", "Helo"]), [false, true, true]);
        assert_eq!(wrong("xx-NONE", &["helo"]), [false], "there is no dictionary for it");
        assert_eq!(suggest("xx-TEST", "helo"), ["hello", "help"]);
        assert!(suggest("xx-NONE", "helo").is_empty());
        let before = stamp();
        assert_eq!(wrong("xx-TEST", &["zorble", "Zorble"]), [true, true]);
        STORE.lock().unwrap().as_mut().unwrap().own().insert("zorble".into());
        assert_eq!(wrong("xx-TEST", &["zorble", "Zorble", "zorbl"]), [false, false, true]);
        assert!(stamp() > before);
        learn("two words");
        learn("");
        learn(&"x".repeat(100));
        assert!(!STORE.lock().unwrap().as_mut().unwrap().own().contains("two words"));
    }
}
