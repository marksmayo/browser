//! The spelling checker that macOS has (`NSSpellChecker`). Only what reads is asked of it.

use super::Speller;
use crate::map::HashMap;
use std::ffi::{CStr, CString, c_char, c_void};

type Id = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy)]
struct Span {
    at: usize,
    len: usize,
}

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}
#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> Id;
    fn sel_registerName(name: *const c_char) -> Id;
    fn objc_msgSend();
    fn objc_autoreleasePoolPush() -> *mut c_void;
    fn objc_autoreleasePoolPop(pool: *mut c_void);
}

/// Send a message: the types of what it takes and gives are written out, as the system needs them.
macro_rules! send {
    ($to:expr, $name:literal $(, $arg:expr => $t:ty)* ; $r:ty) => {
        std::mem::transmute::<unsafe extern "C" fn(), unsafe extern "C" fn(Id, Id $(, $t)*) -> $r>(objc_msgSend)($to, sel_registerName($name.as_ptr()) $(, $arg)*)
    };
}

/// What is made while this is held goes when it does.
struct Pool(*mut c_void);

impl Pool {
    fn new() -> Pool {
        // SAFETY: undone by `drop`, on the same thread.
        Pool(unsafe { objc_autoreleasePoolPush() })
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        // SAFETY: the pool that `new` made.
        unsafe { objc_autoreleasePoolPop(self.0) };
    }
}

fn string(text: &str) -> Id {
    let text = CString::new(text.replace('\0', "")).unwrap_or_default();
    // SAFETY: a class that is always there, and a text that ends with a zero.
    unsafe { send!(objc_getClass(c"NSString".as_ptr()), c"stringWithUTF8String:", text.as_ptr() => *const c_char; Id) }
}

/// The texts of a list, no more than `most`.
fn texts(list: Id, most: usize) -> Vec<String> {
    if list.is_null() {
        return Vec::new();
    }
    // SAFETY: a list of texts, each of which lives as long as the pool around this.
    unsafe {
        let n = send!(list, c"count"; usize).min(most);
        (0..n).filter_map(|i| {
            let text = send!(send!(list, c"objectAtIndex:", i => usize; Id), c"UTF8String"; *const c_char);
            (!text.is_null()).then(|| CStr::from_ptr(text).to_string_lossy().into_owned())
        }).collect()
    }
}

pub struct Mac {
    checker: Id,
    /// What the system calls each language asked for, if it has a dictionary for it.
    langs: HashMap<String, Option<String>>,
}

impl Mac {
    /// For the thread it is used on, and no other.
    pub fn new() -> Mac {
        let _pool = Pool::new();
        // SAFETY: the one checker that the program has, which is never let go.
        let checker = unsafe {
            let class = objc_getClass(c"NSSpellChecker".as_ptr());
            if class.is_null() { class } else { send!(class, c"sharedSpellChecker"; Id) }
        };
        Mac { checker, langs: HashMap::default() }
    }

    fn lang(&mut self, lang: &str) -> Option<String> {
        if self.checker.is_null() {
            return None;
        }
        let checker = self.checker;
        self.langs.entry(lang.to_string()).or_insert_with(|| {
            // SAFETY: both only ask.
            unsafe {
                if lang.is_empty() {
                    return texts(send!(checker, c"userPreferredLanguages"; Id), 1).pop().or_else(|| Some("en".into()));
                }
                let want = lang.replace('-', "_");
                let all = texts(send!(checker, c"availableLanguages"; Id), 1000);
                let base = |l: &str| l.split(['-', '_']).next().unwrap_or("").to_ascii_lowercase();
                all.iter().find(|l| l.replace('-', "_").eq_ignore_ascii_case(&want)).or_else(|| all.iter().find(|l| l.eq_ignore_ascii_case(&base(&want)))).or_else(|| all.iter().find(|l| base(l) == base(&want))).cloned()
            }
        }).clone()
    }
}

impl Speller for Mac {
    fn knows(&mut self, lang: &str, word: &str) -> bool {
        let _pool = Pool::new();
        let Some(lang) = self.lang(lang) else { return true };
        // SAFETY: nothing is kept of what goes in; there is no need to know how many words there are.
        let wrong = unsafe {
            send!(self.checker, c"checkSpellingOfString:startingAt:language:wrap:inSpellDocumentWithTag:wordCount:",
                string(word) => Id, 0 => isize, string(&lang) => Id, false => bool, 0 => isize, std::ptr::null_mut() => *mut isize; Span)
        };
        wrong.len == 0
    }

    fn suggest(&mut self, lang: &str, word: &str) -> Vec<String> {
        let _pool = Pool::new();
        let Some(lang) = self.lang(lang) else { return Vec::new() };
        let all = Span { at: 0, len: word.encode_utf16().count() };
        // SAFETY: as above; the stretch is that of the whole word.
        unsafe { texts(send!(self.checker, c"guessesForWordRange:inString:language:inSpellDocumentWithTag:", all => Span, string(word) => Id, string(&lang) => Id, 0 => isize; Id), super::BEST + 1) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_knows_its_words() {
        let mut m = Mac::new();
        assert!(m.knows("xx-NONE", "wordd") && m.suggest("xx-NONE", "wordd").is_empty());
        // Not every system has the dictionary.
        if m.lang("en-US").is_some() && !m.knows("en-US", "wrods") {
            assert!(m.knows("en-US", "word"));
            assert!(m.suggest("en-US", "helllo").iter().any(|s| s == "hello"));
        }
    }
}
