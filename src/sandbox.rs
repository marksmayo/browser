//! What a document is denied by the frame it is in or the policy it came with (`sandbox`), and to
//! whom what it stores belongs: in a frame of another site's page, to it under that site alone.
//!
//! A document that is held apart from its origin is never one of the page's own tree: it is a page
//! of its own (`apart`), whose origin is like no other. So what is kept here by thread is the
//! page's, and by document only what the frames of its own origin are denied besides.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use url::{Host, Url};

/// What is denied. The tokens for pointer lock, the orientation of the screen and presentations are
/// known and change nothing: there is nothing here that they would allow.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Flags(pub u32);

impl Flags {
    /// To send any but itself and the frames in it elsewhere.
    pub const OTHERS: Flags = Flags(1);
    pub const POPUPS: Flags = Flags(2);
    /// To send the outermost page elsewhere, of itself and after the user has done something.
    pub const TOP: Flags = Flags(4);
    pub const TOP_ACTED: Flags = Flags(8);
    /// To be of the origin it came from.
    pub const ORIGIN: Flags = Flags(16);
    pub const FORMS: Flags = Flags(32);
    pub const SCRIPTS: Flags = Flags(64);
    /// To play or take the focus by itself.
    pub const AUTOMATIC: Flags = Flags(128);
    /// To have what it opens be free of all this.
    pub const ESCAPE: Flags = Flags(256);
    pub const MODALS: Flags = Flags(512);
    pub const DOWNLOADS: Flags = Flags(1024);
    /// To hand an address to another program.
    pub const PROGRAMS: Flags = Flags(2048);
    const ALL: Flags = Flags(4095);

    /// What a `sandbox` attribute or directive that says this denies.
    pub fn parse(text: &str) -> Flags {
        let mut left = Flags::ALL.0;
        let mut allow = |f: Flags| left &= !f.0;
        for word in text.split_ascii_whitespace() {
            match word.to_ascii_lowercase().as_str() {
                "allow-popups" => (allow(Flags::POPUPS), allow(Flags::PROGRAMS)).0,
                "allow-popups-to-escape-sandbox" => allow(Flags::ESCAPE),
                "allow-top-navigation" => [Flags::TOP, Flags::TOP_ACTED, Flags::PROGRAMS].into_iter().for_each(&mut allow),
                "allow-top-navigation-by-user-activation" => allow(Flags::TOP_ACTED),
                "allow-top-navigation-to-custom-protocols" => allow(Flags::PROGRAMS),
                "allow-same-origin" => allow(Flags::ORIGIN),
                "allow-forms" => allow(Flags::FORMS),
                "allow-scripts" => (allow(Flags::SCRIPTS), allow(Flags::AUTOMATIC)).0,
                "allow-modals" => allow(Flags::MODALS),
                "allow-downloads" => allow(Flags::DOWNLOADS),
                _ => {}
            }
        }
        Flags(left)
    }

    /// All that either denies.
    pub fn and(self, other: Flags) -> Flags {
        Flags(self.0 | other.0)
    }

    pub fn has(self, one: Flags) -> bool {
        self.0 & one.0 != 0
    }
}

/// What a page, or the worker of one, is held to.
#[derive(Clone, Default, Debug)]
pub struct Standing {
    pub flags: Flags,
    /// The outermost page, for one in a frame (see `outermost`).
    pub top: Option<Url>,
    /// Its origin is like no other, and it keeps nothing.
    pub opaque: bool,
}

thread_local! {
    static STANDING: RefCell<Standing> = RefCell::default();
    /// What the frame that this thread's pages are shown in denies.
    static GIVEN: Cell<Flags> = const { Cell::new(Flags(0)) };
    static DOCS: RefCell<HashMap<usize, Flags>> = RefCell::default();
    /// What relative addresses are taken against in a document that has no address of its own.
    static BASE: RefCell<Option<Url>> = const { RefCell::new(None) };
}

/// The outermost of the pages around a document, the nearest coming first. Where not all of them are of
/// its site, its address is one of no site at all, though it still tells which it was: what is in such a
/// frame is among strangers even if it is of the outermost's own site.
pub fn outermost(above: &[Url]) -> Option<Url> {
    let top = above.last()?;
    if above.iter().all(|u| crate::cookies::same_site(u, top)) {
        return Some(top.clone());
    }
    let mut site = crate::cookies::site(top);
    if !matches!(top.host(), Some(Host::Domain(_))) {
        site = site.replace(['.', ':', '[', ']'], "-");
    }
    Url::parse(&format!("{}+far://{site}/", top.scheme())).ok().or_else(|| Url::parse("data:,").ok())
}

/// This thread's pages are shown in a frame that denies so much.
pub fn give(flags: Flags, base: Option<Url>) {
    GIVEN.set(flags);
    BASE.set(base);
}

pub fn given() -> Flags {
    GIVEN.get()
}

/// A page is about to be built on this thread, at this address; `own` is what the policy it came with denies.
pub fn new_page(url: &Url, top: Option<&Url>, own: Flags) {
    let flags = GIVEN.get().and(own);
    // Of a page in a frame, what no server sent is of no origin either: had it that of the page around it,
    // it would be in that one's own tree.
    let opaque = flags.has(Flags::ORIGIN) || (crate::apart::framed() && matches!(url.scheme(), "data" | "about" | "blob"));
    DOCS.with(|d| d.borrow_mut().clear());
    stand(Standing { flags, top: top.cloned(), opaque });
}

pub fn stand(as_this: Standing) {
    STANDING.set(as_this);
}

pub fn standing() -> Standing {
    STANDING.with(|s| s.borrow().clone())
}

/// What the document of a frame of the page's own origin is denied.
pub fn frame_doc(doc: usize, flags: Flags) {
    DOCS.with(|d| d.borrow_mut().insert(doc, flags));
}

pub fn drop_doc(doc: usize) {
    DOCS.with(|d| d.borrow_mut().remove(&doc));
}

/// What a document of this thread is denied: 0 is the page.
pub fn of(doc: usize) -> Flags {
    DOCS.with(|d| d.borrow().get(&doc).copied()).unwrap_or_else(|| STANDING.with(|s| s.borrow().flags))
}

/// Is the page of this thread of an origin like no other?
pub fn opaque() -> bool {
    STANDING.with(|s| s.borrow().opaque)
}

/// The origin of the page of this thread, which is at `url`.
pub fn origin(url: &Url) -> String {
    if opaque() { "null".into() } else { crate::js::origin_text(url) }
}

/// Is an address of the origin of this thread's page, which is at `page`?
pub fn own(page: &Url, url: &Url) -> bool {
    !opaque() && page.origin() == url.origin()
}

/// The site whose frames an address is a stranger in, if it is one.
pub fn stranger(url: &Url, top: Option<&Url>) -> Option<String> {
    top.filter(|t| !crate::cookies::same_site(t, url)).map(crate::cookies::site)
}

/// Places a page in a sandbox had opened in tabs of their own, and what they are denied too: for the tabs to find.
static OPENED: std::sync::Mutex<Vec<(Url, Flags)>> = std::sync::Mutex::new(Vec::new());

/// A tab is about to be opened by a document that is denied so much.
pub fn opens(url: &Url, flags: Flags) {
    if flags != Flags::default() && flags.has(Flags::ESCAPE) {
        let mut all = OPENED.lock().unwrap();
        if all.len() >= 256 {
            all.remove(0);
        }
        all.push((url.clone(), flags));
    }
}

/// A new tab shows its first page: if a page in a sandbox had it opened, it is held to the same.
pub fn first(url: &Url) {
    let mut all = OPENED.lock().unwrap();
    if let Some(i) = all.iter().position(|o| o.0 == *url) {
        GIVEN.set(all.remove(i).1);
    }
}

/// What a page or worker of this thread stores its things under, given the name of its origin.
pub fn place(url: &Url, origin: String) -> Option<String> {
    STANDING.with(|s| {
        let s = s.borrow();
        (!s.opaque).then(|| match stranger(url, s.top.as_ref()) {
            Some(site) => format!("{origin} in {site}"),
            None => origin,
        })
    })
}

/// What relative addresses are taken against in a page at `url`, before any `<base>`.
pub fn base(url: &Url) -> Option<Url> {
    BASE.with(|b| b.borrow().clone()).filter(|_| url.scheme() == "about")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn a_sandbox_denies_all_that_it_does_not_allow() {
        assert_eq!(Flags::parse(""), Flags::ALL);
        for (word, allowed) in [
            ("allow-same-origin", vec![Flags::ORIGIN]),
            ("ALLOW-Scripts", vec![Flags::SCRIPTS, Flags::AUTOMATIC]),
            ("allow-forms", vec![Flags::FORMS]),
            ("allow-popups", vec![Flags::POPUPS, Flags::PROGRAMS]),
            ("allow-popups-to-escape-sandbox", vec![Flags::ESCAPE]),
            ("allow-modals", vec![Flags::MODALS]),
            ("allow-downloads", vec![Flags::DOWNLOADS]),
            ("allow-top-navigation", vec![Flags::TOP, Flags::TOP_ACTED, Flags::PROGRAMS]),
            ("allow-top-navigation-by-user-activation", vec![Flags::TOP_ACTED]),
            ("allow-top-navigation-to-custom-protocols", vec![Flags::PROGRAMS]),
            ("allow-pointer-lock allow-orientation-lock allow-presentation allow-storage-access-by-user-activation allow-everything", vec![]),
        ] {
            let left = Flags::parse(&format!("  {word}\n"));
            assert_eq!(left.0, Flags::ALL.0 - allowed.iter().map(|f| f.0).sum::<u32>(), "{word}");
            // One that allows it in another that does not does not allow it.
            assert_eq!(left.and(Flags::parse("")), Flags::ALL);
        }
        assert!(Flags::parse("allow-scripts").has(Flags::ORIGIN) && !Flags::default().has(Flags::ORIGIN));
    }

    #[test]
    fn whose_a_frame_is_hangs_on_all_that_is_around_it() {
        let (a, sub, b) = (at("https://a.example/"), at("https://www.a.example/x"), at("https://b.example/"));
        assert_eq!(outermost(&[]), None);
        assert_eq!(outermost(&[sub.clone(), a.clone()]), Some(a.clone()));
        let place = |url: &Url, above: &[Url]| {
            stand(Standing { top: outermost(above), ..Standing::default() });
            place(url, crate::js::origin_text(url))
        };
        // As a page, and among its own.
        assert_eq!(place(&a, &[]).unwrap(), "https://a.example");
        assert_eq!(place(&sub, &[a.clone()]).unwrap(), "https://www.a.example");
        // With another site, and with its own again inside that.
        assert_eq!(place(&b, &[a.clone()]).unwrap(), "https://b.example in a.example");
        assert_eq!(place(&b, &[a.clone(), b.clone()]).unwrap(), "https://b.example in b.example");
        assert_eq!(place(&a, &[b.clone(), a.clone()]).unwrap(), "https://a.example in a.example");
        // The scheme is part of a site, and the machines of a network are not one.
        assert_eq!(place(&a, &[at("http://a.example/")]).unwrap(), "https://a.example in a.example");
        assert_ne!(place(&a, &[b.clone(), at("http://127.0.0.1/")]), place(&a, &[b.clone(), at("http://10.0.0.1/")]));
        assert_eq!(place(&a, &[b, at("data:,")]).unwrap(), "https://a.example in data");
        stand(Standing { opaque: true, ..Standing::default() });
        assert_eq!((super::place(&a, "x".into()), origin(&a), own(&a, &a)), (None, "null".to_string(), false));
        stand(Standing::default());
        assert!(own(&a, &a) && !own(&a, &sub));
    }
}
