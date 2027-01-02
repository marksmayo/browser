//! The spelling checker that Windows has (`ISpellChecker`). Only what reads is asked of it.

use super::Speller;
use crate::map::HashMap;
use std::ffi::c_void;
use std::ptr::{null, null_mut};

type Hr = i32;
type This = *mut c_void;

#[repr(C)]
struct Guid(u32, u16, u16, [u8; 8]);

const FACTORY: Guid = Guid(0x7AB3_6653, 0x1796, 0x484B, [0xBD, 0xFA, 0xE7, 0x4F, 0x1D, 0xB7, 0xC1, 0xDC]);
const I_FACTORY: Guid = Guid(0x8E01_8A9D, 0x2415, 0x4677, [0xBF, 0x08, 0x79, 0x4E, 0xA6, 0x1F, 0x94, 0xBB]);

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: *const c_void, how: u32) -> Hr;
    fn CoCreateInstance(class: *const Guid, outer: *const c_void, context: u32, id: *const Guid, out: *mut This) -> Hr;
    fn CoTaskMemFree(p: *const c_void);
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetUserDefaultLocaleName(name: *mut u16, len: i32) -> i32;
}

/// An object of the system's, let go when it is dropped.
struct Com(This);

impl Com {
    /// The function at a place in the table of the object.
    ///
    /// # Safety
    /// `F` has to be the type of the function that the interface has there.
    unsafe fn call<F: Copy>(&self, at: usize) -> F {
        // SAFETY: an object of COM begins with the address of a table of functions, as long as its
        // interface says; the caller answers for the type.
        unsafe { std::mem::transmute_copy::<*const c_void, F>(&*(*(self.0 as *const *const *const c_void)).add(at)) }
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: the third function of every interface lets go of it.
        unsafe { self.call::<unsafe extern "system" fn(This) -> u32>(2)(self.0) };
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().filter(|&c| c != 0).chain([0]).collect()
}

/// The next texts of a list, no more than `most`.
fn texts(list: &Com, most: usize) -> Vec<String> {
    let mut out = Vec::new();
    while out.len() < most {
        let (mut text, mut n): (*mut u16, u32) = (null_mut(), 0);
        // SAFETY: `IEnumString::Next`, for one text, which is then ours to free.
        let got = unsafe { list.call::<unsafe extern "system" fn(This, u32, *mut *mut u16, *mut u32) -> Hr>(3)(list.0, 1, &mut text, &mut n) };
        if got != 0 || text.is_null() {
            break;
        }
        // SAFETY: the text ends with a zero.
        unsafe {
            let len = (0..).take_while(|&i| *text.add(i) != 0).count();
            out.push(String::from_utf16_lossy(std::slice::from_raw_parts(text, len)));
            CoTaskMemFree(text.cast_const().cast());
        }
    }
    out
}

pub struct Windows {
    factory: Option<Com>,
    /// The checker of each language asked for, if there is one.
    open: HashMap<String, Option<Com>>,
}

impl Windows {
    /// For the thread it is used on, and no other.
    pub fn new() -> Windows {
        let mut out = null_mut();
        // SAFETY: plain calls; the thread is the one that uses what comes of them, and lives as long.
        let made = unsafe {
            CoInitializeEx(null(), 0);
            CoCreateInstance(&FACTORY, null(), 1, &I_FACTORY, &mut out)
        };
        Windows { factory: Some(Com(out)).filter(|_| made >= 0 && !out.is_null()), open: HashMap::default() }
    }

    fn checker(&mut self, lang: &str) -> Option<&Com> {
        if !self.open.contains_key(lang) {
            let made = self.make(lang);
            self.open.insert(lang.to_string(), made);
        }
        self.open.get(lang)?.as_ref()
    }

    fn make(&self, lang: &str) -> Option<Com> {
        let factory = self.factory.as_ref()?;
        let named = if lang.is_empty() {
            let mut name = [0u16; 85];
            // SAFETY: the room is as long as is said.
            let n = unsafe { GetUserDefaultLocaleName(name.as_mut_ptr(), name.len() as i32) };
            String::from_utf16_lossy(&name[..(n.max(1) as usize - 1).min(name.len())])
        } else {
            lang.to_string()
        };
        let mut list = null_mut();
        // SAFETY: `get_SupportedLanguages`.
        let got = unsafe { factory.call::<unsafe extern "system" fn(This, *mut This) -> Hr>(3)(factory.0, &mut list) };
        if got < 0 || list.is_null() {
            return None;
        }
        let all = texts(&Com(list), 1000);
        let base = |l: &str| l.split(['-', '_']).next().unwrap_or("").to_ascii_lowercase();
        let same = |l: &&String| base(l) == base(&named);
        let tag = all.iter().find(|l| l.eq_ignore_ascii_case(&named)).or_else(|| all.iter().filter(same).find(|l| l.as_str() == "en-US")).or_else(|| all.iter().find(same))?;
        let (tag, mut out) = (wide(tag), null_mut());
        // SAFETY: `CreateSpellChecker`, with a text that ends with a zero.
        let got = unsafe { factory.call::<unsafe extern "system" fn(This, *const u16, *mut This) -> Hr>(5)(factory.0, tag.as_ptr(), &mut out) };
        (got >= 0 && !out.is_null()).then_some(Com(out))
    }
}

/// Ask a checker for a list about a word: its faults (4) or what was meant (5).
fn about(checker: &Com, at: usize, word: &str) -> Option<Com> {
    let (word, mut list) = (wide(word), null_mut());
    // SAFETY: `Check` and `Suggest` both take a text that ends with a zero, and give a list.
    let got = unsafe { checker.call::<unsafe extern "system" fn(This, *const u16, *mut This) -> Hr>(at)(checker.0, word.as_ptr(), &mut list) };
    (got >= 0 && !list.is_null()).then_some(Com(list))
}

impl Speller for Windows {
    fn knows(&mut self, lang: &str, word: &str) -> bool {
        let Some(faults) = self.checker(lang).and_then(|c| about(c, 4, word)) else { return true };
        let mut first = null_mut();
        // SAFETY: `IEnumSpellingError::Next`, which gives nothing and says so (1) where there is no fault.
        let got = unsafe { faults.call::<unsafe extern "system" fn(This, *mut This) -> Hr>(3)(faults.0, &mut first) };
        if first.is_null() {
            return true;
        }
        drop(Com(first));
        got != 0
    }

    fn suggest(&mut self, lang: &str, word: &str) -> Vec<String> {
        self.checker(lang).and_then(|c| about(c, 5, word)).map(|l| texts(&l, super::BEST + 1)).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_knows_its_words() {
        let mut w = Windows::new();
        assert!(w.knows("xx-NONE", "wordd") && w.suggest("xx-NONE", "wordd").is_empty());
        // Not every system has the dictionary.
        if w.checker("en-US").is_some() {
            assert!(w.knows("en-US", "word") && !w.knows("en-US", "wrods"));
            assert!(w.suggest("en-US", "helllo").iter().any(|s| s == "hello"));
            assert!(!w.knows("en-XX", "wrods"), "another country's will do");
        }
    }
}
