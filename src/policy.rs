//! Permissions Policy: which features a document may use, by the `Permissions-Policy` header it came
//! with and by the `allow` attribute of the frame it is in. Only the features that there are here.
//!
//! A document has of a feature what the one around it has and hands on, never more.

use std::cell::RefCell;
use std::collections::HashMap;
use url::Url;

/// None of them is for the frames of other origins unless they are given it.
pub const FEATURES: [&str; 5] = ["autoplay", "camera", "clipboard-read", "clipboard-write", "microphone"];
const N: usize = FEATURES.len();

/// The origins a feature is for.
#[derive(Clone, Debug, Default, PartialEq)]
struct List {
    all: bool,
    origins: Vec<String>,
    /// The document that the frame was given, if that is of an origin like no other.
    given: bool,
}

impl List {
    fn has(&self, origin: &str) -> bool {
        self.all || (if origin == "null" { self.given } else { self.origins.iter().any(|o| covers(o, origin)) })
    }
}

/// An origin as a policy names it may have a `*` for the first part of its host.
fn covers(named: &str, origin: &str) -> bool {
    match named.split_once("://*.") {
        Some((scheme, rest)) => origin.strip_prefix(scheme).and_then(|o| o.strip_prefix("://")).and_then(|o| o.strip_suffix(rest)).is_some_and(|o| o.len() > 1 && o.ends_with('.')),
        None => named == origin,
    }
}

/// An address in a policy, as the origin it stands for.
fn named(text: &str) -> Option<String> {
    let text = text.to_ascii_lowercase();
    if let Some((scheme, rest)) = text.split_once("://*.") {
        let u = Url::parse(&format!("{scheme}://{rest}")).ok()?;
        return Some(crate::js::origin_text(&u).replacen("://", "://*.", 1));
    }
    Url::parse(&text).ok().map(|u| crate::js::origin_text(&u)).filter(|o| o != "null")
}

/// What a document has, and what it hands on.
#[derive(Clone, Debug)]
pub struct Policy {
    has: [bool; N],
    said: [Option<List>; N],
    origin: String,
}

impl Default for Policy {
    fn default() -> Policy {
        Policy { has: [true; N], said: Default::default(), origin: String::new() }
    }
}

/// What a frame hands to whatever document comes to be in it.
#[derive(Clone, Debug, Default)]
pub struct Grants(Vec<Grant>);

#[derive(Clone, Debug)]
struct Grant {
    has: bool,
    said: Option<List>,
    allow: Option<List>,
    /// The origin of the document that holds the frame, which is given it where nothing is said.
    holder: String,
}

thread_local! {
    static DOCS: RefCell<HashMap<usize, Policy>> = RefCell::default();
    /// What this thread's pages are handed by the frame they are shown in.
    static GIVEN: RefCell<Option<Grants>> = const { RefCell::new(None) };
    /// What the page that is about to be built came with.
    static COMING: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// What those of the page there is now said.
    static HERE: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn index(feature: &str) -> Option<usize> {
    FEATURES.iter().position(|f| *f == feature)
}

/// Cut at a mark that stands in no brackets and in no quotes.
fn parts(text: &str, at: char) -> Vec<&str> {
    let (mut out, mut from, mut deep, mut quoted) = (Vec::new(), 0, 0i32, false);
    for (i, c) in text.char_indices() {
        match c {
            '"' => quoted = !quoted,
            _ if quoted => {}
            '(' => deep += 1,
            ')' => deep -= 1,
            c if c == at && deep <= 0 => {
                out.push(&text[from..i]);
                from = i + c.len_utf8();
            }
            _ => {}
        }
    }
    out.push(&text[from..]);
    out
}

/// What a `Permissions-Policy` header says.
fn header(text: &str, own: &str) -> [Option<List>; N] {
    let mut out: [Option<List>; N] = Default::default();
    for p in parts(text, ',') {
        let Some((name, value)) = p.split_once('=') else { continue };
        let Some(i) = index(name.trim()) else { continue };
        let value = parts(value, ';')[0].trim();
        let inner = value.strip_prefix('(').and_then(|v| v.strip_suffix(')'));
        let mut list = List::default();
        for word in inner.unwrap_or(value).split_ascii_whitespace() {
            match word {
                "*" => list.all = true,
                "self" => list.origins.push(own.to_string()),
                w => list.origins.extend(w.strip_prefix('"').and_then(|w| w.strip_suffix('"')).and_then(named)),
            }
        }
        // The last one counts, as in any such header.
        out[i] = Some(list);
    }
    out
}

/// What an `allow` attribute says. `own` is the origin of the document it stands in, and `src` that of
/// the document the frame is given.
fn allow(text: &str, own: &str, src: &str) -> [Option<List>; N] {
    let mut out: [Option<List>; N] = Default::default();
    for d in text.split(';') {
        let mut words = d.split_ascii_whitespace();
        let Some(i) = words.next().and_then(|w| index(&w.to_ascii_lowercase())) else { continue };
        if out[i].is_some() {
            continue;
        }
        let mut list = List::default();
        let words: Vec<&str> = words.collect();
        for w in if words.is_empty() { vec!["'src'"] } else { words } {
            match w.to_ascii_lowercase().as_str() {
                "*" => list.all = true,
                "'self'" => if own != "null" { list.origins.push(own.to_string()) },
                "'src'" => if src == "null" { list.given = true } else { list.origins.push(src.to_string()) },
                "'none'" => {}
                _ => list.origins.extend(named(w)),
            }
        }
        out[i] = Some(list);
    }
    out
}

fn told(headers: &[(String, String)]) -> Vec<String> {
    headers.iter().filter(|h| h.0.eq_ignore_ascii_case("permissions-policy")).map(|h| h.1.clone()).collect()
}

fn said(all: Vec<String>, origin: &str) -> [Option<List>; N] {
    if all.is_empty() { Default::default() } else { header(&all.join(","), origin) }
}

/// A page is about to be built of what came with these headers.
pub fn arriving(headers: &[(String, String)]) {
    COMING.set(told(headers));
}

/// A page is about to be built that no server sent, in place of the one there is: it is held to the same.
pub fn staying() {
    COMING.set(HERE.with(|h| h.borrow().clone()));
}

impl Grants {
    fn to(&self, origin: &str) -> [bool; N] {
        std::array::from_fn(|i| {
            let Some(g) = self.0.get(i) else { return false };
            g.has && g.said.as_ref().is_none_or(|l| l.has(origin)) && g.allow.as_ref().map_or(origin != "null" && g.holder == origin, |l| l.has(origin))
        })
    }
}

/// What a frame in the document `holder` hands on, if it says this much in its `allow` attribute and is given
/// a document of the origin `src`.
pub fn grants(holder: usize, said: &str, src: &str) -> Grants {
    let p = of(holder);
    let mut allowed = allow(said, &p.origin, src);
    Grants((0..N).map(|i| Grant { has: p.has[i], said: p.said[i].clone(), allow: allowed[i].take(), holder: p.origin.clone() }).collect())
}

/// The pages of this thread are in a frame that hands them this.
pub fn give(g: Grants) {
    GIVEN.set(Some(g));
}

/// A page is about to be built on this thread, of this origin.
pub fn new_page(origin: &str) {
    let has = GIVEN.with(|g| g.borrow().as_ref().map_or([true; N], |g| g.to(origin)));
    let coming = COMING.take();
    HERE.set(coming.clone());
    DOCS.with(|d| {
        let mut d = d.borrow_mut();
        d.clear();
        d.insert(0, Policy { has, said: said(coming, origin), origin: origin.to_string() });
    });
}

/// The document of a frame of the page's own origin.
pub fn frame_doc(doc: usize, holder: usize, allow: &str, headers: &[(String, String)]) {
    let origin = of(holder).origin;
    let g = grants(holder, allow, &origin);
    // What is about:blank in a page of no origin is of the same none as the page.
    let has = if origin == "null" { std::array::from_fn(|i| g.0[i].has && g.0[i].said.is_none() && g.0[i].allow.as_ref().is_none_or(|l| l.all || l.given)) } else { g.to(&origin) };
    DOCS.with(|d| d.borrow_mut().insert(doc, Policy { has, said: said(told(headers), &origin), origin }));
}

pub fn drop_doc(doc: usize) {
    DOCS.with(|d| d.borrow_mut().remove(&doc));
}

fn of(doc: usize) -> Policy {
    DOCS.with(|d| {
        let d = d.borrow();
        d.get(&doc).or_else(|| d.get(&0)).cloned().unwrap_or_default()
    })
}

/// May a document use a feature itself?
pub fn allows(doc: usize, feature: &str) -> bool {
    let (p, Some(i)) = (of(doc), index(feature)) else { return false };
    p.has[i] && p.said[i].as_ref().is_none_or(|l| l.has(&p.origin))
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "https://a.example";
    const B: &str = "https://b.example";

    fn page(headers: &str) {
        arriving(&[("Permissions-Policy".to_string(), headers.to_string())]);
        new_page(A);
    }

    #[test]
    fn a_header_says_what_a_page_and_its_frames_may() {
        let may = |origin: &str, said: &str, src: &str| grants(0, said, src).to(origin)[4];
        new_page(A);
        assert!(FEATURES.iter().all(|f| allows(0, f)) && !allows(0, "geolocation"));
        // Its own origin's frames have it, and others where they are given it.
        assert!(may(A, "", A) && !may(B, "", B) && !may("null", "", "null"));
        assert!(may(B, "microphone", B) && may(B, "camera; Microphone 'src'", B) && may(B, "microphone *", B) && may(B, "microphone https://b.example/x", B));
        assert!(!may(B, "microphone 'self'", B) && !may(B, "microphone 'none'", B) && !may(B, "microphone https://c.example", B) && !may(A, "microphone 'none'", A));
        // What is sent on to somewhere else is not what it was given to.
        assert!(!may("https://c.example", "microphone", B) && may("https://c.example", "microphone *", B));
        // What is held apart from its origin has it only if that is what was given.
        assert!(may("null", "microphone", "null") && may("null", "microphone *", B) && !may("null", "microphone", B) && !may("null", "microphone 'self'", "null") && !may("null", "microphone https://b.example", "null"));
        // The first of two counts.
        assert!(!may(B, "microphone 'none'; microphone *", B));
        page("microphone=()");
        assert!(!allows(0, "microphone") && allows(0, "camera"));
        assert!(!may(A, "", A) && !may(B, "microphone *", B));
        page("camera=*, microphone=(self \"https://b.example\");report-to=x");
        assert!(allows(0, "microphone") && may(B, "microphone", B) && !may(B, "", B) && !may("https://c.example", "microphone *", B));
        page("microphone=(\"https://*.b.example\" self)");
        assert!(may("https://x.b.example", "microphone *", B) && !may(B, "microphone *", B) && !may("https://xb.example", "microphone *", B));
        page("microphone=*, microphone=self, clipboard-read=\"https://b.example\"");
        assert!(allows(0, "microphone") && !may(B, "microphone", B) && !allows(0, "clipboard-read"));
        page("nonsense, microphone=(\"data:,\" x), =,(((");
        assert!(!allows(0, "microphone"));
    }

    #[test]
    fn a_document_in_a_frame_never_has_more_than_the_one_around_it() {
        new_page(A);
        frame_doc(5, 0, "microphone 'none'", &[]);
        frame_doc(6, 5, "microphone *; camera", &[]);
        assert!(!allows(5, "microphone") && !allows(6, "microphone") && allows(5, "camera") && allows(6, "camera"));
        frame_doc(7, 0, "", &[("permissions-policy".into(), "camera=()".into())]);
        frame_doc(8, 7, "camera *", &[]);
        assert!(!allows(7, "camera") && !allows(8, "camera") && allows(8, "microphone"));
        drop_doc(7);
        // A page that is itself in a frame.
        give(grants(0, "microphone", B));
        new_page(B);
        assert!(allows(0, "microphone") && !allows(0, "camera"));
        frame_doc(5, 0, "camera *; microphone", &[]);
        assert!(!allows(5, "camera") && allows(5, "microphone"));
        new_page("https://c.example");
        assert!(!allows(0, "microphone"));
        give(grants(0, "microphone *; camera *", "null"));
        new_page("null");
        assert!(!allows(0, "microphone"));
        GIVEN.set(None);
        new_page("null");
        frame_doc(3, 0, "", &[]);
        assert!(allows(3, "microphone") && !grants(3, "", "null").to("null")[4]);
    }
}
