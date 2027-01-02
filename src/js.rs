//! JavaScript: Brio, our engine, plus DOM bindings.
//!
//! The Rust side exposes a small set of primitives that work on node ids. The DOM
//! API itself (Node, Element, Document, events, timers, traversal) is written in
//! JavaScript in `dom.js` on top of those primitives.

use crate::css;
use crate::dom::{Dom, Element, NodeData, NodeId};
use crate::net::{decode_text, Net};
use crate::css::Stylesheet;
use crate::style::{self, Size, Style, StyleTree};
use crate::map::HashMap;
use std::rc::Rc;
use brio::value::*;
use brio::realm::Realm;
use brio::Vm;
use std::cell::{Cell, RefCell};
use std::time::Instant;
use url::Url;

/// What makes up the platform, in order.
const PRELUDE: [(&str, &str); 9] = [("dom.js", include_str!("dom.js")), ("selection.js", include_str!("selection.js")), ("streams.js", include_str!("streams.js")), ("workers.js", include_str!("workers.js")), ("xml.js", include_str!("xml.js")), ("webrtc.js", include_str!("webrtc-lazy.js")), ("audio.js", include_str!("audio-lazy.js")), ("idb.js", include_str!("idb.js")), ("later.js", include_str!("later.js"))];

#[path = "xmljs.rs"]
mod xmljs;
#[path = "editjs.rs"]
mod editjs;
#[path = "audio/page.rs"]
pub mod audiopage;
#[path = "audio/worklet.rs"]
mod audioworklet;
#[path = "frames/bonds.rs"]
mod bonds;
#[path = "frames/reach.rs"]
mod reach;
pub(crate) use bonds::permits;

thread_local! {
    /// An engine that is ready for the next page.
    static READY: RefCell<Option<Js>> = const { RefCell::new(None) };
}

/// Do `f`, which waits for something, on another thread, and meanwhile get ready to run scripts here.
pub fn meanwhile<R: Send>(f: impl FnOnce() -> R + Send) -> R {
    if !crate::settings::on("scripts") || READY.with(|r| r.borrow().is_some()) {
        return f();
    }
    std::thread::scope(|s| {
        let work = s.spawn(crate::halt::carried(true, f));
        let mut js = Js::new();
        js.read_prelude();
        READY.with(|r| *r.borrow_mut() = Some(js));
        work.join().unwrap_or_else(|e| std::panic::resume_unwind(e))
    })
}

/// The next page needs no scripts after all.
pub fn not_needed() {
    READY.with(|r| *r.borrow_mut() = None);
}
const VOID: &[&str] = &["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr"];

/// State the native functions work on while a script runs.
struct Host {
    dom: Dom,
    net: *mut Net,
    fonts: *mut crate::font::Fonts,
    base: Url,
    viewport: (f32, f32),
    console: bool,
    dirty: bool,
    /// How many nodes there were before the scripts that run now began, and whether one of them has
    /// stopped the page's load.
    parsed: usize,
    cut: bool,
    start: Instant,
    /// Computed styles of the document rooted at the given node, valid until the next mutation.
    styles: HashMap<NodeId, StyleTree>,
    /// The indexed rules behind each document's styles, kept while its sheets stay the same.
    engines: HashMap<NodeId, style::Engine>,
    /// The documents whose every element is styled, not only the ones a script asked about.
    complete: crate::map::HashSet<NodeId>,
    /// The documents whose engines know the shadow trees as they are now.
    scoped: crate::map::HashSet<NodeId>,
    /// The pictures of the page, for the sizes they give their boxes.
    images: Rc<HashMap<NodeId, Rc<crate::layout::Image>>>,
    /// How many pictures had come in when documents were last laid out.
    came: usize,
    /// The room that frames have for their documents, as last laid out.
    sizes: HashMap<NodeId, (f32, f32)>,
    /// Something changed in the page itself, not only in its frames.
    outer: bool,
    /// Linked stylesheets already fetched, by URL.
    linked: HashMap<String, Vec<Rc<Stylesheet>>>,
    /// The laid-out boxes of the document rooted at the given node, valid until the next mutation.
    layouts: HashMap<NodeId, Option<Rc<crate::layout::LBox>>>,
    /// Where a script asked the window to go (`location.href = ...`).
    nav: Option<crate::forms::Request>,
    /// What links marked `download` asked to have kept.
    keeps: Vec<(Url, String)>,
    /// Where a script asked the window to scroll.
    scroll_to: Option<f32>,
    /// How far the window is scrolled.
    window: f32,
    /// The elements that scripts scrolled.
    parts: Vec<NodeId>,
    /// The document's new address after history.pushState or a fragment change.
    url_change: Option<Url>,
    /// A move through the window's history that a script asked for.
    history_go: Option<i32>,
}

impl Host {
    fn fonts(&mut self) -> &mut crate::font::Fonts {
        // SAFETY: set by `Js::enter`, which holds the unique borrow for the whole call.
        unsafe { &mut *self.fonts }
    }
    /// Is the node in a document (and not in a tree a script is still putting together)?
    fn connected(&self, n: NodeId) -> bool {
        let mut root = n;
        while let Some(p) = self.dom.up(root) {
            root = p;
        }
        matches!(self.dom.nodes[root].data, NodeData::Document)
    }

    fn note(&self, what: &str, n: NodeId, detail: &str) {
        if std::env::var_os("BROWSER_TRACE").is_some() {
            let parent = self.dom.nodes[n].parent.map(|p| self.dom.tag(p).to_string()).unwrap_or_default();
            WHY.with(|w| *w.borrow_mut() = format!("{what} {detail} on <{}> in <{parent}>{}", self.dom.tag(n), if self.connected(n) { "" } else { " (detached)" }));
        }
    }

    /// The address that relative ones in the document of `n` are taken against.
    fn base_of(&self, n: NodeId) -> Url {
        crate::loads::base_of(&self.dom, n, &self.base)
    }

    /// A script changed part of a document. Forget the styles that could now be different:
    /// those of `top` and of everything under it. Styles elsewhere stay as they were.
    fn invalidate(&mut self, top: NodeId) {
        let mut root = top;
        while let Some(p) = self.dom.up(root) {
            root = p;
        }
        if !matches!(self.dom.nodes[root].data, NodeData::Document) {
            // A tree that is not in any document is not shown, and has no styles to forget.
            return;
        }
        self.changed_in(root);
        let Some(tree) = self.styles.get_mut(&root) else { return };
        let count = tree.forget(&self.dom, top, true);
        if count > 500 && std::env::var_os("BROWSER_TRACE").is_some() {
            eprintln!("[trace] {count} styles to redo: {}", WHY.with(|w| w.borrow().clone()));
        }
    }

    /// Something changed in this document: its layout is out of date, and so is all that is known of
    /// the frames in it, whose sizes may hang on a style here.
    fn changed_in(&mut self, root: NodeId) {
        self.dirty = true;
        self.outer |= !self.dom.frames.contains_key(&root);
        self.layouts.remove(&root);
        self.complete.remove(&root);
        for doc in self.dom.frames.keys().copied().collect::<Vec<_>>() {
            let mut at = doc;
            while let Some(&f) = self.dom.frames.get(&at).filter(|_| at != root) {
                at = self.dom.top(f);
            }
            if at == root && doc != root {
                self.forget_doc(doc);
            }
        }
    }

    fn forget_doc(&mut self, doc: NodeId) {
        self.layouts.remove(&doc);
        self.complete.remove(&doc);
        self.scoped.remove(&doc);
        self.styles.remove(&doc);
        self.sizes.remove(&doc);
    }

    /// Everything in the document of `n` is to be styled afresh.
    fn touch_in(&mut self, n: NodeId) {
        let root = self.dom.top(n);
        if !matches!(self.dom.nodes[root].data, NodeData::Document) {
            return;
        }
        self.changed_in(root);
        if std::env::var_os("BROWSER_TRACE").is_some() && self.styles.contains_key(&root) {
            eprintln!("[trace] all styles dropped: {}", WHY.with(|w| w.borrow().clone()));
        }
        self.scoped.remove(&root);
        self.styles.remove(&root);
    }

    /// The element whose subtree holds everything a change to `n` (its attributes, or its being
    /// added or removed) can restyle: its parent, since rules reach siblings and descendants.
    fn scope_of(&self, n: NodeId) -> NodeId {
        if self.dom.has_shadows() {
            if let Some(host) = self.dom.host_of(self.dom.tree_root(n)) {
                // Slots coming and going change where the children of the host are shown.
                let slots = |k: NodeId| self.dom.tag(k) == "slot";
                if slots(n) || self.dom.descendants(n).into_iter().any(slots) {
                    return host;
                }
            }
        }
        match self.dom.nodes[n].parent {
            Some(p) if self.dom.element(p).is_some() => p,
            Some(p) => self.dom.host_of(p).unwrap_or(n),
            _ => n,
        }
    }

    /// Can a :has() selector somewhere see `n` or anything under it? Then no style is safe.
    fn seen_by_has(&self, n: NodeId) -> bool {
        let mut root = n;
        while let Some(p) = self.dom.up(root) {
            root = p;
        }
        let Some(engine) = self.engines.get(&root) else { return false };
        if !engine.has.any {
            return false;
        }
        let mut stack = vec![n];
        while let Some(k) = stack.pop() {
            match &self.dom.nodes[k].data {
                NodeData::Element(e) if engine.has.element(e) => return true,
                // Text matters only to :empty.
                NodeData::Text(_) if engine.has.text => return true,
                _ => {}
            }
            stack.extend(self.dom.nodes[k].children.iter().copied());
        }
        false
    }

    /// Does `n`, or anything under it, bring style rules with it?
    fn holds_sheet(&self, n: NodeId) -> bool {
        let is_sheet = |k: NodeId| self.dom.element(k).is_some_and(|e| e.tag == "style" || e.tag == "link");
        is_sheet(n) || self.dom.nodes[n].parent.is_some_and(is_sheet) || self.dom.descendants(n).into_iter().any(is_sheet)
    }

    /// An attribute of `n` changed.
    fn attr_changed(&mut self, n: NodeId, name: &str, old: &str, new: &str, had: bool) {
        if had && old == new {
            return;
        }
        if !self.connected(n) {
            return;
        }
        let mut root = n;
        while let Some(p) = self.dom.up(root) {
            root = p;
        }
        let sheet = self.dom.element(n).is_some_and(|e| e.tag == "style" || e.tag == "link");
        let seen = self.engines.get(&root).is_some_and(|e| name != "style" && e.has.attribute(name, old, new));
        let placed = self.dom.has_shadows() && (matches!(name, "slot" | "part" | "exportparts") || (name == "name" && self.dom.tag(n) == "slot"));
        if sheet || placed {
            self.touch_in(n);
            return;
        }
        if seen {
            self.has_seen(self.dom.up(n).unwrap_or(n));
        }
        match self.engines.get(&root).map_or(3, |e| e.reach(name, old, new)) {
            0 => {}
            1 => {
                // The element alone can match differently; what is under it follows only if
                // something it hands down changes.
                self.changed_in(root);
                if let (Some(engine), Some(tree)) = (self.engines.get_mut(&root), self.styles.get_mut(&root)) {
                    engine.restyle(&self.dom, tree, n);
                }
            }
            2 => self.invalidate(n),
            _ => self.invalidate(self.scope_of(n)),
        }
    }

    /// A `:has()` may come to something else for `n` and those it is in: style again those for
    /// which it does.
    fn has_seen(&mut self, n: NodeId) {
        let root = self.dom.top(n);
        let Some(engine) = self.engines.get_mut(&root) else { return };
        for k in engine.has_turned(&self.dom, n) {
            self.note("has", k, "");
            self.invalidate(self.scope_of(k));
        }
    }

    /// `n` was put into the tree, or is about to be taken out of it. Is it something that a `:has()`
    /// can see? Then `has_seen` is to follow, once the tree is as it will be.
    fn tree_changed(&mut self, n: NodeId) -> bool {
        if !self.connected(n) {
            return false;
        }
        if self.dom.has_shadows() {
            let host = self.dom.host_of(self.dom.tree_root(n));
            if host.is_some() || !self.dom.shadows_under(n).is_empty() {
                // Which shadow trees there are, or what sheets they bring, may be different now.
                self.scoped.clear();
            }
            if let Some(host) = host.filter(|_| self.holds_sheet(n)) {
                self.invalidate(host);
                return self.seen_by_has(n);
            }
        }
        if self.holds_sheet(n) {
            self.touch_in(n);
            return false;
        }
        self.invalidate(self.scope_of(n));
        self.seen_by_has(n)
    }

    fn stop(&mut self, at: Option<NodeId>) {
        self.nav = None;
        self.history_go = None;
        self.cut = true;
        if let Some(script) = at {
            // The parser gives its nodes numbers in the order of the markup.
            for n in script + 1..self.parsed {
                if self.dom.nodes[n].parent.is_some() && !self.dom.holds(script, Some(n)) {
                    self.dom.detach(n);
                }
            }
            self.touch();
        }
        // When it is the user who stops it, the page's thread sees to what comes after.
        let asked = !crate::halt::over();
        if asked {
            crate::halt::stop_page();
        }
        crate::loads::stop();
        crate::apart::stop();
        crate::webfont::stop(self.fonts());
        if asked {
            crate::loads::afresh();
        }
    }

    fn touch(&mut self) {
        self.dirty = true;
        self.outer = true;
        self.sizes.clear();
        self.scoped.clear();
        if std::env::var_os("BROWSER_TRACE").is_some() && !self.styles.is_empty() {
            eprintln!("[trace] styles dropped: {}", WHY.with(|w| w.borrow().clone()));
        }
        self.styles.clear();
        self.complete.clear();
        self.layouts.clear();
    }

    /// The room a frame element will probably have for what it shows, by its attributes and style.
    fn room_of(&mut self, frame: NodeId) -> (f32, f32) {
        let (pw, ph) = self.viewport;
        let attr = |h: &Host, name: &str| h.dom.element(frame).and_then(|e| e.attr(name)).and_then(|v| v.trim().trim_end_matches("px").parse::<f32>().ok());
        let (aw, ah) = (attr(self, "width").unwrap_or(300.0), attr(self, "height").unwrap_or(150.0));
        let dim = |s: Size, auto: f32, of: f32| s.resolve(of).unwrap_or(auto);
        self.style_of(frame).map_or((aw, ah), |st| (dim(st.width, aw, pw), dim(st.height, ah, ph)))
    }

    /// The viewport of the document rooted at `root`: the window, or the frame that shows it.
    fn viewport_of(&mut self, root: NodeId) -> (f32, f32) {
        let Some(&frame) = self.dom.frames.get(&root) else { return self.viewport };
        if let Some(size) = self.sizes.get(&root) {
            return *size;
        }
        let (pw, ph) = self.viewport;
        let attr = |h: &Host, name: &str| h.dom.element(frame).and_then(|e| e.attr(name)).and_then(|v| v.trim().trim_end_matches("px").parse::<f32>().ok());
        let (aw, ah) = (attr(self, "width").unwrap_or(300.0), attr(self, "height").unwrap_or(150.0));
        match self.style_of(frame) {
            Some(st) => {
                let dim = |s: Size, auto: f32, of: f32| s.resolve(of).unwrap_or(auto);
                (dim(st.width, aw, pw), dim(st.height, ah, ph))
            }
            None => (aw, ah),
        }
    }

    /// Ask as an element says with `referrerpolicy`. Gives back the page's own policy, to be put back after.
    fn refer_as(&mut self, n: NodeId) -> crate::net::Referrer {
        let own = self.dom.element(n).and_then(|e| e.attr("referrerpolicy")).and_then(crate::net::Referrer::parse);
        let was = self.net().refer;
        if let Some(p) = own {
            self.net().refer = p;
        }
        was
    }

    /// What scripts ask of the page's web fonts. 0: list them, once the page has been laid out;
    /// 1: read the descriptors in `text`; 2: load the face they describe, 3: add it to the page's,
    /// 4: take it away; 5: which faces text (`more`) in the font `text` is set in; 6: load one of the list;
    /// 7: what the descriptor `text` is told as with the value `more`;
    /// 8: describe one that is already the page's by `more` from now on.
    fn web_fonts(&mut self, what: u32, text: &str, more: &str) -> Option<String> {
        use crate::webfont::{FontRule, Source, Stage};
        let stage = |s: Stage| s as u8;
        let at = self.base.clone();
        let rule_of = |text: &str| -> Option<FontRule> {
            let mut r = crate::webfont::parse_rule(&crate::css::tokenize(text))?;
            for src in &mut r.sources {
                if let Source::Url(u) = src {
                    if !u.starts_with("bytes:") {
                        *u = at.join(u).ok()?.to_string();
                    }
                }
            }
            Some(r)
        };
        let rule = || rule_of(text);
        match what {
            0 => {
                let html = self.dom.find_tag("html")?;
                self.rect_of(html);
                let list: Vec<String> = self.fonts().stages().iter().map(|(r, s)| format!("{}{}", r.told(), stage(*s))).collect();
                Some(list.join("\n"))
            }
            1 => rule().map(|r| format!("{}0", r.told())),
            2 => {
                let r = rule()?;
                // SAFETY: the pointers are set by `Js::enter`, which holds the unique borrow for the whole call.
                let (fonts, net) = unsafe { (&mut *self.fonts, &mut *self.net) };
                Some(stage(crate::webfont::load(fonts, net, r)).to_string())
            }
            3 | 4 => {
                let r = rule()?;
                let fonts = self.fonts();
                if what == 3 {
                    fonts.added.push(r);
                } else if let Some(i) = fonts.added.iter().position(|f| *f == r) {
                    fonts.added.remove(i);
                }
                self.layouts.clear();
                (self.dirty, self.outer) = (true, true);
                Some(String::new())
            }
            6 => {
                let i: usize = text.parse().ok()?;
                // SAFETY: the pointers are set by `Js::enter`, which holds the unique borrow for the whole call.
                let (fonts, net) = unsafe { (&mut *self.fonts, &mut *self.net) };
                if i < fonts.stages().len() {
                    if fonts.patient { crate::webfont::settle(fonts, net, vec![i]) } else { crate::webfont::start(fonts, net, i) }
                }
                Some(String::new())
            }
            8 => {
                let (was, now) = (rule()?, rule_of(more)?);
                let fonts = self.fonts();
                let i = fonts.added.iter().position(|f| *f == was)?;
                fonts.added[i] = now;
                self.layouts.clear();
                (self.dirty, self.outer) = (true, true);
                Some(String::new())
            }
            7 => crate::webfont::descriptor(text, more),
            _ => {
                let mut found = Vec::new();
                if !crate::css::parse_declaration("font", &crate::css::tokenize(text), &mut found) {
                    return None;
                }
                let (mut families, mut weight, mut italic, mut look) = (Vec::new(), 400, false, Rc::default());
                for (_, v) in found {
                    match v {
                        crate::css::Val::Families(f) => families = f.to_vec(),
                        crate::css::Val::FontWeight(crate::css::FontWeight::Abs(w)) => weight = w,
                        crate::css::Val::Look(part) => crate::look::Look::set(&mut look, &mut italic, &part),
                        // One of the words that every property takes is no font.
                        crate::css::Val::Inherit | crate::css::Val::Initial | crate::css::Val::Revert => return None,
                        _ => {}
                    }
                }
                let list = self.fonts().web_for(&families, weight, italic, &look, more);
                Some(list.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(" "))
            }
        }
    }

    fn net(&mut self) -> &mut Net {
        // SAFETY: the pointer is set by `Js::enter`, which holds the unique borrow for the whole call.
        unsafe { &mut *self.net }
    }

    /// The pictures a document is laid out with: those the page has, and those that have come in since.
    fn pictures_of(&mut self, root: NodeId) -> Rc<HashMap<NodeId, Rc<crate::layout::Image>>> {
        let mut images = self.images.clone();
        for n in self.dom.descendants(root) {
            if !matches!(self.dom.tag(n), "img" | "input" | "object" | "video") {
                continue;
            }
            let Some((src, density)) = crate::loads::image_source(&self.dom, n) else { continue };
            let Ok(u) = self.base_of(n).join(&src) else { continue };
            let cors = crate::loads::image_cors(&self.dom, n);
            let was = self.refer_as(n);
            let refer = std::mem::replace(&mut self.net().refer, was);
            match crate::loads::image_here(&u, density, cors, refer) {
                Some(i) if images.get(&n).is_none_or(|o| !Rc::ptr_eq(o, &i)) => drop(Rc::make_mut(&mut images).insert(n, i)),
                _ => {}
            }
        }
        images
    }

    /// Where an element is on the page: its border box and padding box, laying its document out if needed.
    fn rect_of(&mut self, n: NodeId) -> Option<[(f32, f32, f32, f32); 2]> {
        let mut root = n;
        while let Some(p) = self.dom.up(root) {
            root = p;
        }
        // What was laid out while pictures were on their way did not know their sizes.
        let came = crate::loads::images_came();
        if self.came != came {
            self.came = came;
            self.layouts.clear();
        }
        if !self.layouts.contains_key(&root) {
            self.style_all(root)?;
            let (vw, vh) = self.viewport_of(root);
            let t = Instant::now();
            let images = self.pictures_of(root);
            let tree = self.styles.get(&root)?;
            // SAFETY: the pointer is set by `Js::enter`, which holds the unique borrow for the whole call.
            let fonts = std::cell::RefCell::new(unsafe { &mut *self.fonts });
            let builder = crate::layout::Builder { dom: &self.dom, styles: tree, images: &images, pictures: &Default::default(), fonts, counters: Default::default() };
            let mut lbox = builder.build_root_of(root);
            if let Some(r) = &mut lbox {
                // SAFETY: the pointer is set by `Js::enter`, which holds the unique borrow for the whole call.
                let (fonts, net) = unsafe { (&mut *self.fonts, &mut *self.net) };
                if let Some(engine) = self.engines.get(&root) {
                    let _held = crate::csp::hold(self.dom.top(root));
                    crate::webfont::ensure(fonts, net, &engine.sheets, tree, &self.dom);
                }
                crate::layout::Lay::new(fonts, vw, vh).layout_root(r);
                let less = crate::scroll::settle(r, &self.dom);
                self.dom.scrolls.extend(less);
            }
            if std::env::var_os("BROWSER_TRACE").is_some() {
                eprintln!("[trace] layout for a script: {:.0} ms", t.elapsed().as_secs_f64() * 1000.0);
            }
            self.layouts.insert(root, lbox.map(Rc::new));
        }
        // The page's own window has scrolled since.
        let at = (0.0, if root == Dom::ROOT { self.window } else { self.dom.scrolls.get(&root).map_or(0.0, |s| s.1) });
        if self.layouts.get(&root).and_then(|l| l.as_deref()).is_some_and(|l| !crate::scroll::settled(l, at)) {
            let size = self.viewport_of(root);
            if let Some(Some(l)) = self.layouts.get_mut(&root) {
                crate::scroll::window(Rc::make_mut(l), at, size);
            }
        }
        crate::layout::rect_of(self.layouts.get(&root)?.as_deref()?, &self.dom, n)
    }

    /// The size of the frame that shows a document, and the height of all that is in it.
    fn extent_of(&mut self, doc: NodeId) -> (f32, f32, f32) {
        let (w, h) = self.viewport_of(doc);
        let first = self.dom.nodes[doc].children.iter().copied().find(|&c| self.dom.element(c).is_some());
        let tall = first.and_then(|f| self.rect_of(f)).and_then(|_| self.layouts.get(&doc)?.as_deref()).map_or(0.0, crate::layout::extent);
        (w, h, tall.max(h))
    }

    /// What a drawing says of one of its elements: its box, its matrix, the length of its path and the like.
    fn svg_ask(&mut self, n: NodeId, what: &str, a: f64, b: f64) -> Option<Vec<f64>> {
        if matches!(what, "time" | "timing" | "begin" | "end") {
            return crate::smil::ask(&mut self.dom, n, what, a);
        }
        let top = crate::svgdom::outermost(&self.dom, n)?;
        let [_, place] = self.rect_of(top)?;
        let tree = self.styles.get(&self.root_of(n))?;
        // SAFETY: the pointer is set by `Js::enter`, which holds the unique borrow for the whole call.
        let fonts = unsafe { &mut *self.fonts };
        crate::svgdom::ask(&self.dom, tree, fonts, top, n, place, what, a, b)
    }

    fn root_of(&self, n: NodeId) -> NodeId {
        let mut root = n;
        while let Some(p) = self.dom.up(root) {
            root = p;
        }
        root
    }

    /// How far an element is scrolled, and the size of all that is in it.
    fn port_of(&mut self, n: NodeId) -> Option<((f32, f32), (f32, f32))> {
        self.rect_of(n)?;
        let b = crate::layout::box_of(self.layouts.get(&self.root_of(n))?.as_deref()?, n)?;
        Some(b.port.map_or_else(|| ((0.0, 0.0), crate::scroll::size(b)), |p| (p.at, p.size)))
    }

    fn scroll_part(&mut self, n: NodeId, at: (f32, f32)) -> bool {
        if self.rect_of(n).is_none() {
            return false;
        }
        let root = self.root_of(n);
        let Some(l) = self.layouts.get_mut(&root).and_then(|l| l.as_mut()) else { return false };
        let Some(now) = crate::scroll::to(Rc::make_mut(l), n, at) else { return false };
        self.dom.scrolls.insert(n, now);
        self.parts.push(n);
        true
    }

    /// The computed style of an element, computing its document's styles if needed.
    fn style_of(&mut self, n: NodeId) -> Option<Rc<Style>> {
        let mut root = n;
        while let Some(p) = self.dom.up(root) {
            root = p;
        }
        if !matches!(self.dom.nodes[root].data, NodeData::Document) {
            return None;
        }
        if !self.styles.contains_key(&root) {
            // Scripts ask about one element, change something and ask again: only the element
            // asked about and those above it are styled, until a layout needs them all.
            let (vw, vh) = self.viewport_of(root);
            css::set_media_viewport(vw, vh);
            let mut sheets = Vec::new();
            let home = self.base_of(root);
            // What the sheets bring in is held to the policy of the document they are for.
            let _held = crate::csp::hold(self.dom.top(root));
            for e in self.dom.descendants(root) {
                let named;
                let el = match self.dom.element(e) {
                    Some(el) => el,
                    None => match crate::xmldoc::sheet_element(&self.dom, e) {
                        Some(l) => { named = l; &named }
                        None => continue,
                    },
                };
                // A style element in a drawing is a style sheet of the page, as one outside it is.
                if (el.ns.is_some() && !(el.tag == "style" && el.ns.as_deref() == Some(crate::html::SVG_NS))) || !css::media_attr_matches(el.attr("media").unwrap_or("")) {
                    continue;
                }
                if el.tag == "style" {
                    // Parsed once for each text and viewport: scripts ask for styles again after every change they make.
                    let text = self.dom.sheet_text(e);
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    std::hash::Hash::hash(&(text.as_str(), vw.to_bits(), vh.to_bits()), &mut h);
                    let key = format!("inline:{home}:{:x}", std::hash::Hasher::finish(&h));
                    if !self.linked.contains_key(&key) {
                        let mut out = Vec::new();
                        let base = home.clone();
                        if crate::csp::within(self.dom.top(e), || crate::csp::style_inline(&text, el.attr("nonce"))) {
                            crate::page::load_sheet(&text, &base, self.net(), &mut out, 0);
                        }
                        self.linked.insert(key.clone(), out);
                    }
                    sheets.extend(self.linked[&key].iter().cloned());
                } else if el.tag == "link" && el.attr("rel").is_some_and(|r| r.to_ascii_lowercase().split_ascii_whitespace().any(|r| r == "stylesheet") && !r.contains("alternate")) {
                    if let Some(css) = self.dom.sheet_override(e).map(|c| c.to_string()) {
                        let base = home.clone();
                        crate::page::load_sheet(&css, &base, self.net(), &mut sheets, 0);
                        continue;
                    }
                    let Some(u) = el.attr("href").and_then(|h| home.join(h.trim()).ok()).filter(|u| crate::csp::within(self.dom.top(e), || crate::csp::style_link(u, el.attr("nonce")))) else { continue };
                    let wanted = el.attr("integrity").unwrap_or("").trim().to_string();
                    let key = if wanted.is_empty() { u.to_string() } else { format!("{u} {wanted}") };
                    if !self.linked.contains_key(&key) {
                        let mut out = Vec::new();
                        if let Ok(r) = self.net().fetch_for("style", &u) {
                            if !r.content_type.starts_with("text/html") && crate::net::intact(&wanted, &r.bytes) {
                                crate::page::load_sheet(&decode_text(&r.bytes, &r.content_type), &r.url, self.net(), &mut out, 0);
                            }
                        }
                        self.linked.insert(key.clone(), out);
                    }
                    sheets.extend(self.linked[&key].iter().cloned());
                }
            }
            // SAFETY: the pointer is set by `Js::enter`, which holds the unique borrow for the whole call.
            sheets.extend(crate::shadow::adopted(&self.dom, root, &home, (vw, vh), unsafe { &mut *self.net }));
            if !self.engines.get(&root).is_some_and(|e| e.is_for(&sheets, vw, vh)) {
                self.engines.insert(root, style::Engine::new(&sheets, vw, vh));
            }
            self.styles.insert(root, style::Engine::empty_tree(&self.dom));
            self.complete.remove(&root);
            css::set_media_viewport(self.viewport.0, self.viewport.1);
            self.scoped.clear();
        }
        if self.dom.has_shadows() && !self.scoped.contains(&root) {
            let size = self.viewport_of(root);
            css::set_media_viewport(size.0, size.1);
            let home = self.base_of(root);
            // SAFETY: the pointer is set by `Js::enter`, which holds the unique borrow for the whole call.
            let scopes = crate::shadow::scopes(&self.dom, root, &home, size, unsafe { &mut *self.net });
            if let Some(engine) = self.engines.get_mut(&root) {
                engine.set_scopes(scopes);
            }
            css::set_media_viewport(self.viewport.0, self.viewport.1);
            self.scoped.insert(root);
        }
        let (engine, tree) = (self.engines.get_mut(&root)?, self.styles.get_mut(&root)?);
        engine.ensure(&self.dom, tree, n);
        tree.styles.get(n).cloned().flatten()
    }

    /// Style every element of a document, as a layout needs.
    fn style_all(&mut self, root: NodeId) -> Option<()> {
        let first = self.dom.nodes[root].children.iter().copied().find(|&c| self.dom.element(c).is_some())?;
        self.style_of(first)?;
        if self.complete.insert(root) {
            let t = Instant::now();
            let (engine, tree) = (self.engines.get_mut(&root)?, self.styles.get_mut(&root)?);
            engine.fill(&self.dom, tree, root);
            if std::env::var_os("BROWSER_TRACE").is_some() {
                eprintln!("[trace] script asked for a layout; styles took {:.0} ms", t.elapsed().as_secs_f64() * 1000.0);
            }
        }
        Some(())
    }
}

thread_local! {
    /// Calls and seconds spent in each native function, when tracing.
    static PROFILE: std::cell::RefCell<HashMap<&'static str, (u64, f64)>> = std::cell::RefCell::new(HashMap::default());
}

/// Print where scripts spent their time inside the browser, slowest first.
pub fn print_profile() {
    PROFILE.with(|p| {
        let mut rows: Vec<(&str, u64, f64)> = p.borrow().iter().map(|(k, v)| (*k, v.0, v.1)).collect();
        rows.sort_by(|a, b| b.2.total_cmp(&a.2));
        let total: f64 = rows.iter().map(|r| r.2).sum();
        eprintln!("[trace] {:.0} ms inside natives (nested calls count twice)", total * 1000.0);
        for (name, calls, secs) in rows.iter().take(14) {
            eprintln!("[trace]   {:>7.0} ms {:>8} calls  {name}", secs * 1000.0, calls);
        }
    });
}

thread_local! {
    /// The last change a script made to the document, for the trace.
    static WHY: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}
/// Print console output and uncaught script errors to stderr.
pub static CONSOLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Set by `--no-script`: pages are rendered without running their scripts.
pub static NO_SCRIPT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Script to evaluate once the page has settled; its result is printed (the --eval flag).
pub static EVAL: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

thread_local! {
    static HOST: RefCell<Option<Host>> = const { RefCell::new(None) };
}

fn host<R>(f: impl FnOnce(&mut Host) -> R) -> R {
    HOST.with(|h| f(h.borrow_mut().as_mut().expect("script host is not active")))
}

/// Fetch something for a running script, waiting for it.
pub fn fetch(url: &Url) -> Option<crate::net::Resource> {
    host(|h| match h.net().scripts.clone() {
        // A service worker has all its scripts from when it was installed.
        Some(s) => s.get(h.net(), url).ok(),
        None => h.net().fetch_for("script", url).ok(),
    })
}

/// The address relative ones in the running page are taken against.
pub fn base() -> Url {
    host(|h| crate::loads::base(&h.dom, &h.base))
}

/// What a request brought, as scripts get it: [status, type, body, address, headers as JSON].
fn response(r: Option<crate::net::Resource>, binary: bool, ctx: &mut Vm) -> Value {
    match r {
        Some(r) => {
            crate::service::mind(&r);
            let body = if binary { byte_string(&r.bytes, ctx) } else { s(&decode_text(&r.bytes, &r.content_type), ctx) };
            let headers = serde_json::to_string(&r.headers).unwrap_or_else(|_| "[]".into());
            array([Value::from(r.status as i32), s(&r.content_type, ctx), body, s(r.url.as_str(), ctx), s(&headers, ctx)], ctx)
        }
        None => NULL,
    }
}

/// What is known of the documents in frames from one time scripts run to the next.
#[derive(Default)]
struct Kept {
    styles: HashMap<NodeId, StyleTree>,
    layouts: HashMap<NodeId, Option<Rc<crate::layout::LBox>>>,
    complete: crate::map::HashSet<NodeId>,
    scoped: crate::map::HashSet<NodeId>,
    sizes: HashMap<NodeId, (f32, f32)>,
    came: usize,
    window: f32,
}

/// How many seconds a script may run without a pause. Someone who asked for a page to be kept
/// running for longer (`--wait`) is as patient as that.
pub static PATIENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(60);

pub struct Js {
    ctx: Vm,
    /// The scripts of the platform, once they are read.
    prelude: Vec<Rc<brio::ast::Program>>,
    /// What holds the functions that the platform's scripts have for this file.
    internals: Option<u32>,
    /// Set when a worker is to end.
    stop: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// When the script that is running was started.
    begun: Rc<Cell<Instant>>,
    loader: Rc<crate::modules::Loader>,
    console: bool,
    start: Instant,
    kept: Kept,
    images: Rc<HashMap<NodeId, Rc<crate::layout::Image>>>,
    /// The last scripts changed the page itself, not only its frames.
    pub outer: bool,
    engines: HashMap<NodeId, style::Engine>,
    linked: HashMap<String, Vec<Rc<Stylesheet>>>,
    /// A navigation a script asked for, until the window takes it.
    pub nav: Option<crate::forms::Request>,
    /// What links marked `download` asked to have kept, until the window takes it.
    pub keeps: Vec<(Url, String)>,
    /// A scroll position a script asked for, until the window takes it.
    pub scroll_to: Option<f32>,
    /// The elements that scripts scrolled, until the page has moved what is in them.
    pub parts: Vec<NodeId>,
    /// The document's address, when a script changed it without loading (pushState).
    pub url_change: Option<Url>,
    pub history_go: Option<i32>,
    /// The documents in frames whose room is another than before, until their scripts are told.
    resized: Vec<NodeId>,
    /// The room each of them had when it was last shown.
    rooms: HashMap<NodeId, (f32, f32)>,
}

fn id_arg(a: Args, i: usize) -> Option<NodeId> {
    let n = Some(a.get(i)).filter(|v| v.is_num())?.as_num();
    host(|h| if n >= 0.0 && (n as usize) < h.dom.nodes.len() { Some(n as usize) } else { None })
}

/// What else is said of a request, in words: what it is for, what to do if it is sent elsewhere,
/// and whether the server is to be asked in any case.
fn how_of(s: &str) -> crate::loads::How {
    use crate::net::Redirect;
    let mut how = crate::loads::How::default();
    for w in s.split(' ') {
        match w {
            "manual" => how.redirect = Redirect::Manual,
            "error" => how.redirect = Redirect::Error,
            "again" => how.again = true,
            "lasts" => how.lasts = true,
            _ => how.dest = ["script", "style", "image", "font", "manifest", "worker"].into_iter().find(|d| *d == w).unwrap_or(how.dest),
        }
    }
    how
}

/// How much an origin keeps with localStorage, in bytes.
pub fn stored_size(origin: &str) -> u64 {
    match storage_file(origin) {
        Some(f) => f.metadata().map_or(0, |m| m.len()),
        None => UNKEPT.lock().ok().and_then(|m| m.as_ref()?.get(origin).map(|t| t.len() as u64)).unwrap_or(0),
    }
}

fn mode_of(s: &str) -> crate::net::Mode {
    match s {
        "no-cors" => crate::net::Mode::NoCors,
        "same-origin" | "navigate" => crate::net::Mode::SameOrigin,
        "script" => crate::net::Mode::Script,
        _ => crate::net::Mode::Cors,
    }
}

fn credentials_of(s: &str) -> crate::net::Credentials {
    match s {
        "include" => crate::net::Credentials::Include,
        "omit" => crate::net::Credentials::Omit,
        _ => crate::net::Credentials::SameOrigin,
    }
}

fn number(a: Args, i: usize, ctx: &mut Vm) -> Res<f64> {
    ctx.to_num(a.get(i))
}

/// A number argument that counts as zero when it is left out.
fn or_zero(a: Args, i: usize, ctx: &mut Vm) -> Res<f64> {
    if i < a.n { ctx.to_num(a.get(i)) } else { Ok(0.0) }
}

/// The arguments from `from` on, as numbers.
fn numbers(a: Args, from: usize, ctx: &mut Vm) -> Res<Vec<f64>> {
    (from..a.n).map(|i| ctx.to_num(a.get(i))).collect()
}

fn array(items: impl IntoIterator<Item = Value>, ctx: &mut Vm) -> Value {
    Value::obj(ctx.array(items.into_iter().collect()))
}

/// Texts as an array.
fn texts<T: AsRef<str>>(items: &[T], ctx: &mut Vm) -> Value {
    let v: Vec<Value> = items.iter().map(|t| ctx.str(t.as_ref())).collect();
    array(v, ctx)
}

/// Bytes as an ArrayBuffer.
fn buffer(bytes: Vec<u8>, ctx: &mut Vm) -> Value {
    Value::obj(ctx.new_buffer(bytes))
}

/// The picture two arguments speak of: whether it is on a canvas, and which canvas or element.
fn picture(a: Args, i: usize, ctx: &mut Vm) -> Res<Option<Rc<crate::layout::Image>>> {
    if ctx.truthy(a.get(i)) {
        return Ok(crate::canvas::image(number(a, i + 1, ctx)? as u64));
    }
    let Some(n) = id_arg(a, i + 1) else { return Ok(None) };
    Ok(host(|h| {
        let (src, density) = crate::loads::image_source(&h.dom, n)?;
        let u = h.base_of(n).join(&src).ok()?;
        let cors = crate::loads::image_cors(&h.dom, n);
        let was = h.refer_as(n);
        let got = crate::csp::within(h.dom.top(n), || crate::loads::image(h.net(), &u, density, cors)).flatten();
        h.net().refer = was;
        got
    }))
}

/// The world a global object belongs to; the running one if there is no such argument.
fn realm_arg(a: Args, i: usize, ctx: &Vm) -> Gc<Realm> {
    let global = a.get(i).to_obj();
    ctx.realms.iter().copied().find(|r| Some(r.global) == global).unwrap_or(ctx.realm)
}

/// Do something with scripts running in another world than the current one.
fn within<R>(realm: Gc<Realm>, ctx: &mut Vm, f: impl FnOnce(&mut Vm) -> R) -> R {
    let was = std::mem::replace(&mut ctx.realm, realm);
    let out = f(ctx);
    ctx.realm = was;
    out
}

fn str_arg(a: Args, i: usize, ctx: &mut Vm) -> Res<String> {
    if i < a.n { ctx.to_text(a.get(i)) } else { Ok(String::new()) }
}

/// A byte string argument: each character's code is one byte.
fn bytes_arg(a: Args, i: usize, ctx: &mut Vm) -> Res<Vec<u8>> {
    if i >= a.n {
        return Ok(Vec::new());
    }
    Ok(match ctx.to_str(a.get(i))?.chars() {
        Chars::One(b) => b.to_vec(),
        Chars::Two(u) => u.iter().map(|&c| c as u8).collect(),
    })
}

/// The bytes of an ArrayBuffer from the second argument on, as many as the third says.
fn part(a: Args, ctx: &mut Vm) -> Res<Option<Vec<u8>>> {
    let (from, n) = (or_zero(a, 1, ctx)? as usize, or_zero(a, 2, ctx)? as usize);
    Ok(a.get(0).to_obj().and_then(|o| o.buffer()).and_then(|d| d.bytes.get(from..from.checked_add(n)?).map(<[u8]>::to_vec)))
}

/// A message for another thread: its text and the buffers that follow.
fn message(a: Args, from: usize, ctx: &mut Vm) -> Res<crate::workers::Message> {
    let text = str_arg(a, from, ctx)?;
    Ok((text, (from + 1..a.n).map(|i| a.get(i).to_obj().and_then(|o| o.buffer()).map(|b| b.bytes.to_vec()).unwrap_or_default()).collect()))
}

/// An origin the way `location.origin` gives it.
pub fn origin_text(url: &Url) -> String {
    url.origin().ascii_serialization()
}

/// Compress, or undo it; `None` if the bytes are not of the format or go on after its end.
fn pack(data: &[u8], format: &str, back: bool) -> Option<Vec<u8>> {
    use flate2::{Compression, bufread, write};
    use std::io::{Read, Write};
    let mut out = Vec::new();
    if back {
        // A small file can hold a great deal: no more than this.
        const MOST: u64 = 1 << 30;
        let mut rest = data;
        let n = match format {
            "gzip" => bufread::GzDecoder::new(&mut rest).take(MOST).read_to_end(&mut out),
            "deflate" => bufread::ZlibDecoder::new(&mut rest).take(MOST).read_to_end(&mut out),
            _ => bufread::DeflateDecoder::new(&mut rest).take(MOST).read_to_end(&mut out),
        };
        return (n.is_ok() && rest.is_empty()).then_some(out);
    }
    let level = Compression::default();
    match format {
        "gzip" => {
            let mut w = write::GzEncoder::new(out, level);
            w.write_all(data).ok()?;
            w.finish().ok()
        }
        "deflate" => {
            let mut w = write::ZlibEncoder::new(out, level);
            w.write_all(data).ok()?;
            w.finish().ok()
        }
        _ => {
            let mut w = write::DeflateEncoder::new(out, level);
            w.write_all(data).ok()?;
            w.finish().ok()
        }
    }
}

/// Bytes as a string with one character per byte.
fn byte_string(bytes: &[u8], ctx: &mut Vm) -> Value {
    Value::str(ctx.core.heap.str(Text::One(bytes.into()), bytes.len()))
}

/// The origin an address keeps its localStorage under, or None for those that keep nothing (data:, about:).
/// A page in a frame of another site's page keeps its own apart from what it keeps elsewhere.
fn storage_origin(url: &Url) -> Option<String> {
    let origin = match url.scheme() {
        "http" | "https" => url.origin().ascii_serialization(),
        "file" => "file://".to_string(),
        _ => return None,
    };
    crate::sandbox::place(url, origin)
}

/// Where an origin's localStorage is kept on the disk, if it is.
fn storage_file(origin: &str) -> Option<std::path::PathBuf> {
    Some(crate::ext::data_dir()?.join("storage").join(format!("{}.json", crate::ext::derive_id(origin))))
}

/// What origins stored in a private session, which the disk never sees.
static UNKEPT: std::sync::Mutex<Option<std::collections::HashMap<String, String>>> = std::sync::Mutex::new(None);

/// The JSON text an origin saved with localStorage.
pub(crate) fn stored(url: &Url) -> String {
    let Some(origin) = storage_origin(url) else { return "{}".into() };
    let kept = match storage_file(&origin) {
        Some(f) => std::fs::read_to_string(f).ok(),
        None => UNKEPT.lock().ok().and_then(|m| m.as_ref()?.get(&origin).cloned()),
    };
    kept.unwrap_or_else(|| "{}".into())
}

fn store(url: &Url, json: String) {
    let Some(origin) = storage_origin(url) else { return };
    match storage_file(&origin) {
        Some(f) => {
            if let Some(dir) = f.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(f, json);
        }
        None if crate::ext::private() => {
            if let Ok(mut m) = UNKEPT.lock() {
                m.get_or_insert_with(Default::default).insert(origin, json);
            }
        }
        None => {}
    }
}

fn s(v: &str, ctx: &mut Vm) -> Value {
    ctx.str(v)
}

fn opt_id(v: Option<NodeId>) -> Value {
    match v {
        Some(n) => Value::from(n as f64),
        None => NULL,
    }
}

fn ids(v: Vec<NodeId>, ctx: &mut Vm) -> Value {
    array(v.into_iter().map(|n| Value::from(n as f64)), ctx)
}

fn detach(dom: &mut Dom, child: NodeId) {
    crate::dom::changed();
    if let Some(p) = dom.nodes[child].parent.take() {
        dom.nodes[p].children.retain(|&c| c != child);
    }
}

fn escape(text: &str, attr: bool, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' if !attr => out.push_str("&lt;"),
            '>' if !attr => out.push_str("&gt;"),
            '"' if attr => out.push_str("&quot;"),
            '\u{a0}' => out.push_str("&nbsp;"),
            c => out.push(c),
        }
    }
}

pub fn serialize(dom: &Dom, n: NodeId, outer: bool, out: &mut String) {
    let node = &dom.nodes[n];
    match &node.data {
        NodeData::Text(t) => {
            let raw = node.parent.is_some_and(|p| matches!(dom.tag(p), "script" | "style" | "xmp" | "iframe" | "noembed" | "noframes" | "plaintext"));
            if raw {
                out.push_str(t)
            } else {
                escape(t, false, out)
            }
        }
        NodeData::Comment(c) => {
            out.push_str("<!--");
            out.push_str(c);
            out.push_str("-->");
        }
        NodeData::Doctype(d) => {
            out.push_str("<!DOCTYPE ");
            out.push_str(d.split_whitespace().next().unwrap_or(""));
            out.push('>');
        }
        NodeData::Pi(t, d) => {
            out.push_str(&format!("<?{t} {d}>"));
        }
        NodeData::Document => {
            for &c in &node.children {
                serialize(dom, c, true, out);
            }
        }
        NodeData::Element(e) => {
            let wrap = outer && !e.tag.starts_with('#');
            // Elements of HTML, SVG and MathML go by their local names, others by their whole names.
            let name = match e.ns.as_deref() {
                None | Some(crate::html::SVG_NS | "http://www.w3.org/1998/Math/MathML") => e.tag.as_str().into(),
                _ => e.qname(),
            };
            if wrap {
                out.push('<');
                out.push_str(&name);
                for (k, v) in &e.attrs {
                    out.push(' ');
                    out.push_str(k);
                    out.push_str("=\"");
                    escape(v, true, out);
                    out.push('"');
                }
                out.push('>');
                if e.ns.is_none() && VOID.contains(&e.tag.as_str()) {
                    return;
                }
            }
            for &c in &dom.nodes[dom.content(n).unwrap_or(n)].children {
                serialize(dom, c, true, out);
            }
            if wrap {
                out.push_str("</");
                out.push_str(&name);
                out.push('>');
            }
        }
    }
}

/// Copy a subtree from one DOM into another, returning the new root.
pub(crate) fn import(src: &Dom, n: NodeId, dst: &mut Dom) -> NodeId {
    let data = match &src.nodes[n].data {
        NodeData::Element(e) => NodeData::Element(e.copy()),
        NodeData::Pi(t, d) => NodeData::Pi(t.clone(), d.clone()),
        NodeData::Text(t) => NodeData::Text(t.clone()),
        NodeData::Comment(t) => NodeData::Comment(t.clone()),
        NodeData::Doctype(t) => NodeData::Doctype(t.clone()),
        NodeData::Document => NodeData::Element(Element::new("#document-fragment", Vec::new())),
    };
    let id = dst.create(data);
    if src.cdata.contains(&n) {
        dst.cdata.insert(id);
    }
    for &c in &src.nodes[n].children {
        let k = import(src, c, dst);
        dst.append(id, k);
    }
    if let Some(content) = src.content(n) {
        let into = dst.content_of(id);
        for &c in &src.nodes[content].children {
            let k = import(src, c, dst);
            dst.append(into, k);
        }
    }
    if let Some((root, open)) = src.shadow_of(n) {
        let into = dst.attach_shadow(id, open);
        for &c in &src.nodes[root].children {
            let k = import(src, c, dst);
            dst.append(into, k);
        }
    }
    id
}

fn clone_node(dom: &mut Dom, n: NodeId, deep: bool) -> NodeId {
    let data = match &dom.nodes[n].data {
        NodeData::Element(e) => NodeData::Element(e.copy()),
        NodeData::Pi(t, d) => NodeData::Pi(t.clone(), d.clone()),
        NodeData::Text(t) => NodeData::Text(t.clone()),
        NodeData::Comment(t) => NodeData::Comment(t.clone()),
        NodeData::Doctype(t) => NodeData::Doctype(t.clone()),
        NodeData::Document if dom.host_of(n).is_none() => NodeData::Document,
        NodeData::Document => NodeData::Element(Element::new("#document-fragment", Vec::new())),
    };
    let id = dom.create(data);
    // A copy of a control holds what the control does.
    if matches!(dom.tag(n), "input" | "textarea") {
        let checked = dom.element(n).and_then(|e| e.checked);
        if let NodeData::Element(e) = &mut dom.nodes[id].data {
            e.checked = checked;
        }
        if let Some(v) = dom.values.get(&n).cloned() {
            dom.values.insert(id, v);
        }
        if let Some(f) = dom.files.get(&n).cloned() {
            dom.files.insert(id, f);
        }
    }
    if let Some(d) = dom.xml.get(&n).cloned() {
        dom.xml.insert(id, d);
    }
    if dom.cdata.contains(&n) {
        dom.cdata.insert(id);
    }
    if deep {
        for c in dom.nodes[n].children.clone() {
            let k = clone_node(dom, c, true);
            dom.append(id, k);
        }
        if let Some(content) = dom.content(n) {
            let into = dom.content_of(id);
            for c in dom.nodes[content].children.clone() {
                let k = clone_node(dom, c, true);
                dom.append(into, k);
            }
        }
    }
    id
}

fn selectors(text: &str) -> Option<Vec<css::Selector>> {
    let toks = css::tokenize(text);
    let mut out = Vec::new();
    for part in toks.split(|t| matches!(t, css::Tok::Comma)) {
        out.push(css::parse_selector(part)?);
    }
    Some(out)
}

fn matches_any(dom: &Dom, n: NodeId, sels: &[css::Selector]) -> bool {
    sels.iter().filter(|sel| sel.pseudo_el == css::PseudoEl::None).any(|sel| style::matches(dom, n, sel, sel.compounds.len() - 1))
}

/// A key of a database: a text, of which every unit counts.
fn key_arg(a: Args, i: usize, ctx: &mut Vm) -> Res<crate::idb::Key> {
    Ok(ctx.to_str(a.get(i))?.chars().units())
}

/// Four arguments that say from which place in a store or index up to which. No end: null.
fn span_arg(a: Args, i: usize, ctx: &mut Vm) -> Res<crate::idb::Span> {
    let from = (key_arg(a, i, ctx)?, key_arg(a, i + 1, ctx)?);
    let to = if a.get(i + 2) == NULL { None } else { Some((key_arg(a, i + 2, ctx)?, key_arg(a, i + 3, ctx)?)) };
    Ok(crate::idb::Span { from, to })
}

/// What `idb.js` needs: see `idb.rs`.
/// The frames of other origins, which are pages of their own (see `apart`).
fn frames_apart(v: &mut Vec<(&'static str, NativeFn)>) {
    // __docScroll(document in a frame[, y]) -> how far it is scrolled, having been taken there
    v.push(("__docScroll", |ctx, _, a| {
        let Some(doc) = id_arg(a, 0) else { return Ok(Value::from(0.0)) };
        let to = if a.get(1).is_nullish() { None } else { Some(or_zero(a, 1, ctx)?) };
        Ok(Value::from(host(|h| {
            let now = h.dom.scrolls.get(&doc).map_or(0.0, |s| s.1);
            let Some(to) = to.filter(|_| h.dom.frames.contains_key(&doc)) else { return now as f64 };
            let (_, vh, tall) = h.extent_of(doc);
            let to = if to.is_finite() { (to.max(0.0) as f32).round().min((tall - vh).max(0.0).round()) } else { 0.0 };
            if to != now {
                h.dom.scrolls.insert(doc, (0.0, to));
                h.parts.push(doc);
            }
            to as f64
        })))
    }));
    // __docSize(document in a frame) -> [the width and height of its frame, the height of all that is in it]
    v.push(("__docSize", |ctx, _, a| {
        let Some(doc) = id_arg(a, 0) else { return Ok(NULL) };
        let (w, h, tall) = host(|h| h.extent_of(doc));
        Ok(array([w, h, tall].map(|v| Value::from(v as f64)), ctx))
    }));
    // __aim(document in a frame, id|null): what the fragment of its address names
    v.push(("__aim", |_, _, a| {
        let (Some(doc), at) = (id_arg(a, 0), id_arg(a, 1)) else { return Ok(UNDEFINED) };
        host(|h| {
            if h.dom.aims.get(&doc).copied() != at {
                match at {
                    Some(n) => h.dom.aims.insert(doc, n),
                    None => h.dom.aims.remove(&doc),
                };
                h.changed_in(doc);
            }
        });
        Ok(UNDEFINED)
    }));
    // __farOpen(frame, address) -> whether a page was started for the frame
    v.push(("__farOpen", |ctx, _, a| {
        let Some(el) = id_arg(a, 0) else { return Ok(Value::from(false)) };
        let to = str_arg(a, 1, ctx)?;
        Ok(Value::from(host(|h| {
            // What was fetched for it already may have come from anywhere a frame of the page's own may.
            let held = crate::apart::holds(el);
            let fits = |u: &Url| match u.scheme() {
                "http" | "https" | "data" => true,
                "blob" => crate::workers::own_blob(u, crate::sandbox::origin(&h.base)),
                _ => false,
            };
            let Some(url) = Url::parse(&to).ok().filter(|u| held || fits(u)) else { return false };
            // The page's policy says what its frames may show.
            if !held && !crate::csp::within(h.dom.top(el), || crate::csp::frame(&url)) {
                return false;
            }
            // What follows people from site to site is not asked into a frame either.
            if crate::trackers::refused(Some(&h.base), &url) {
                return false;
            }
            let refer = h.net().refer;
            let framed = crate::apart::Framed::new(&h.dom, &h.base, el, &url, refer, true);
            // Whoever sent it there: it is this page, if not another.
            let (room, sends) = (h.room_of(el), bonds::posted(&url).or_else(|| Some((None, crate::apart::asker(&h.base)))));
            crate::apart::open(el, url, framed, room, sends)
        })))
    }));
    v.push(("__farClose", |_, _, a| {
        if let Some(el) = id_arg(a, 0) {
            crate::apart::close(el);
            host(|h| h.dirty = true);
        }
        Ok(UNDEFINED)
    }));
    // __farNews() -> null, or what is new: ["load", frame], ["home" or "went", frame, address, in place of where it was],
    // ["step", frame, address, state, is it a new place?], ["walk", frame, by, only its own places?], ["go", frame, address]
    // or ["message", document, text, buffers, origin, the way to who sent it]
    v.push(("__farNews", |ctx, _, _| {
        host(|h| {
            if let Some((url, body)) = crate::apart::gather(&h.dom, &h.base) {
                h.nav = Some((url.clone(), crate::apart::blamed(&url, body)));
            }
        });
        Ok(match crate::apart::next_news() {
            None => NULL,
            Some(crate::apart::News::Load(el)) => array([s("load", ctx), Value::from(el as f64)], ctx),
            Some(crate::apart::News::Home(el, url, what, replaces)) => {
                let to = s(url.as_str(), ctx);
                bonds::post(url, what);
                array([s("home", ctx), Value::from(el as f64), to, Value::from(replaces)], ctx)
            }
            Some(crate::apart::News::Went(el, url, replaces)) => array([s("went", ctx), Value::from(el as f64), s(url.as_str(), ctx), Value::from(replaces)], ctx),
            Some(crate::apart::News::Step(el, url, state, push)) => {
                array([s("step", ctx), Value::from(el as f64), s(url.as_str(), ctx), s(&state.unwrap_or_default(), ctx), Value::from(push)], ctx)
            }
            Some(crate::apart::News::Walk(el, by, only)) => array([s("walk", ctx), Value::from(el as f64), Value::from(by as f64), Value::from(only)], ctx),
            Some(crate::apart::News::Go(el, url, body)) => {
                let to = s(url.as_str(), ctx);
                bonds::post(url, body);
                array([s("go", ctx), Value::from(el as f64), to], ctx)
            }
            Some(crate::apart::News::Message { doc, data: (text, buffers), origin, from }) => {
                let items: Vec<Value> = buffers.into_iter().map(|b| buffer(b, ctx)).collect();
                let buffers = array(items, ctx);
                array([s("message", ctx), Value::from(doc as f64), s(&text, ctx), buffers, s(&origin, ctx), s(&reach::written(&from), ctx)], ctx)
            }
        })
    }));
}

/// Service workers and the caches of an origin (see `service.js`).
fn services(v: &mut Vec<(&'static str, NativeFn)>) {
    use crate::hoard::{self, Entry, Loosely};
    use serde_json::{Value as Json, json};
    /// The arguments from the second on: a text of JSON, and buffers.
    fn asked(a: Args, ctx: &mut Vm) -> Res<(Json, Vec<Vec<u8>>)> {
        let (text, buffers) = message(a, 1, ctx)?;
        Ok((serde_json::from_str(&text).unwrap_or(Json::Null), buffers))
    }
    // __serviceFile(): what scripts see of service workers, read when a page first looks for it
    v.push(("__serviceFile", |ctx, _, _| {
        ctx.eval(include_str!("service.js"), "service.js")?;
        Ok(UNDEFINED)
    }));
    // __sw(what, json, ...buffers) -> json, or null
    v.push(("__sw", |ctx, _, a| {
        let what = str_arg(a, 0, ctx)?;
        // A page that can be kept as an app would have the user asked.
        if what == "app" {
            return Ok(s(&json!(crate::apps::want()).to_string(), ctx));
        }
        let (v, buffers) = asked(a, ctx)?;
        let (url, top) = host(|h| (h.net().page.clone().unwrap_or_else(|| h.base.clone()), h.net().top.clone()));
        let out = crate::service::op(&what, &v, buffers, &crate::service::Who { url: &url, top: top.as_ref() });
        Ok(out.map_or(NULL, |v| s(&v.to_string(), ctx)))
    }));
    // __hoard(what, json, body) -> [json, body], or null if the page has no caches
    v.push(("__hoard", |ctx, _, a| {
        let what = str_arg(a, 0, ctx)?;
        let (v, mut buffers) = asked(a, ctx)?;
        let Some(key) = crate::service::my_key() else { return Ok(NULL) };
        let (id, text) = (v[0].as_u64().unwrap_or(0), |i: usize| v[i].as_str().unwrap_or("").to_string());
        // [.., url, method, headers, how]: a request, and how closely it has to be matched
        let request = |i: usize| {
            let how = &v[i + 3];
            let how = Loosely { ignore_search: how["ignoreSearch"] == true, ignore_method: how["ignoreMethod"] == true, ignore_vary: how["ignoreVary"] == true };
            (text(i), text(i + 1), serde_json::from_value::<hoard::Headers>(v[i + 2].clone()).unwrap_or_default(), how)
        };
        // What scripts get to know of an entry: of a response that is not for them to see, nothing.
        let shown = |cache: u64, n: u64, e: Entry| {
            if !e.kind.starts_with("opaque") {
                return json!({ "n": n, "cache": cache, "e": e.json() });
            }
            let bytes = hoard::body(&key, cache, n).map(|b| b.to_vec()).unwrap_or_default();
            let Ok(url) = Url::parse(&e.from) else { return Json::Null };
            let r = crate::service::hide(crate::net::Resource { bytes, content_type: e.headers.iter().find(|h| h.0 == "content-type").map(|h| h.1.clone()).unwrap_or_default(), url, status: e.status, headers: e.headers }, &e.kind);
            crate::service::mind(&r);
            let hidden = crate::service::aside(&r, ":hidden").and_then(|h| h.parse::<u64>().ok());
            json!({ "n": n, "cache": cache, "hidden": hidden, "e": [e.url, e.method, e.asked, 0, "", e.kind, "", false, []] })
        };
        let mut body = None;
        let out = match what.as_str() {
            "open" => json!(hoard::open(&key, &text(0))),
            "names" => json!(hoard::names(&key)),
            "drop" => json!(hoard::delete(&key, &text(0))),
            "find" => {
                let q = v[1].is_string().then(|| request(1));
                let found = hoard::find(&key, id, q.as_ref().map(|q| (q.0.as_str(), q.1.as_str(), q.2.as_slice())), q.as_ref().map(|q| q.3).unwrap_or_default());
                // The addresses alone are wanted, or the first, or all.
                match v[5].as_str() {
                    Some("keys") => found.into_iter().map(|f| json!([f.1.url, f.1.method, f.1.asked])).collect(),
                    Some("first") => found.into_iter().next().map_or(Json::Null, |f| shown(id, f.0, f.1)),
                    _ => found.into_iter().map(|f| shown(id, f.0, f.1)).collect(),
                }
            }
            "any" => {
                let q = request(1);
                hoard::find_any(&key, v[0].as_str(), &q.0, &q.1, &q.2, q.3).map_or(Json::Null, |f| shown(f.0, f.1, f.2))
            }
            "body" => {
                let n = v[1].as_u64().unwrap_or(0);
                let open = hoard::find(&key, id, None, Loosely::default()).into_iter().any(|e| e.0 == n && !e.1.kind.starts_with("opaque"));
                body = if open { hoard::body(&key, id, n) } else { None };
                json!(body.is_some())
            }
            // [cache, number of one put away, entry], body
            "put" => {
                let entry = Entry::from_json(&v[2]);
                let bytes = buffers.pop().unwrap_or_default();
                let whole = match v[1].as_u64() {
                    Some(h) => crate::service::reveal(h).zip(entry).map(|((r, kind), e)| {
                        let headers = r.headers.into_iter().filter(|h| !h.0.starts_with(':')).collect();
                        (Entry { status: r.status, status_text: String::new(), kind, from: r.url.into(), redirected: false, headers, ..e }, r.bytes)
                    }),
                    None => entry.filter(|e| !e.kind.starts_with("opaque")).map(|e| (e, bytes)),
                };
                match whole.ok_or("the response is gone".to_string()).and_then(|(e, b)| hoard::put(&key, id, e, b.into())) {
                    Ok(()) => json!(true),
                    Err(why) => json!({ "e": why }),
                }
            }
            "remove" => {
                let q = request(1);
                json!(hoard::remove(&key, id, &q.0, &q.1, &q.2, q.3))
            }
            "size" => json!([hoard::usage(&key), hoard::beside(&key), hoard::QUOTA, crate::service::home().is_some()]),
            _ => Json::Null,
        };
        let text = s(&out.to_string(), ctx);
        let body = body.map_or(NULL, |b| buffer(b.to_vec(), ctx));
        Ok(array([text, body], ctx))
    }));
}

fn databases(v: &mut Vec<(&'static str, NativeFn)>) {
    use crate::idb::{self, Op};
    fn origin() -> Option<String> {
        // A worker's script may have come from a blob, of the page that made the worker.
        host(|h| if h.base.scheme() == "blob" { h.net().page.as_ref().and_then(storage_origin) } else { storage_origin(&h.base) })
    }
    fn id(a: Args, i: usize, ctx: &mut Vm) -> Res<u64> {
        Ok(or_zero(a, i, ctx)? as u64)
    }
    // __dbOrigin() -> may this page have databases?
    v.push(("__dbOrigin", |_, _, _| Ok(Value::bool(origin().is_some()))));
    // __dbLock(name) -> a lock, or 0; __dbClose(lock or connection); __dbVersion(lock); __dbOthers(lock) -> [connection, port, ...]
    v.push(("__dbLock", |ctx, _, a| {
        let name = str_arg(a, 0, ctx)?;
        Ok(Value::from(origin().map_or(0, |o| idb::lock(&o, &name)) as f64))
    }));
    v.push(("__dbClose", |ctx, _, a| {
        idb::close(id(a, 0, ctx)?);
        Ok(UNDEFINED)
    }));
    v.push(("__dbVersion", |ctx, _, a| Ok(Value::from(idb::version(id(a, 0, ctx)?)))));
    v.push(("__dbOthers", |ctx, _, a| {
        let l: Vec<Value> = idb::others(id(a, 0, ctx)?).into_iter().flat_map(|(c, p)| [Value::from(c as f64), Value::from(p as f64)]).collect();
        Ok(array(l, ctx))
    }));
    // __dbConnect(lock, port) -> a connection; __dbDestroy(lock); __dbList() -> [name, version, ...]; __dbSchema(connection) -> JSON
    v.push(("__dbConnect", |ctx, _, a| Ok(Value::from(idb::connect(id(a, 0, ctx)?, id(a, 1, ctx)?) as f64))));
    v.push(("__dbDestroy", |ctx, _, a| {
        idb::destroy(id(a, 0, ctx)?);
        Ok(UNDEFINED)
    }));
    v.push(("__dbList", |ctx, _, _| {
        let l: Vec<Value> = origin().map_or(Vec::new(), |o| idb::list(&o)).into_iter().flat_map(|(n, v)| [ctx.str(&n), Value::from(v)]).collect();
        Ok(array(l, ctx))
    }));
    v.push(("__dbSchema", |ctx, _, a| {
        let t = idb::schema(id(a, 0, ctx)?);
        Ok(s(&t, ctx))
    }));
    // __dbBegin(connection, writes, ...stores) -> a transaction; __dbReady(tx); __dbEnd(tx, keep, surely) -> null or what went wrong
    v.push(("__dbBegin", |ctx, _, a| {
        let stores = numbers(a, 2, ctx)?.into_iter().map(|n| n as u32).collect();
        Ok(Value::from(idb::begin(id(a, 0, ctx)?, stores, ctx.truthy(a.get(1))) as f64))
    }));
    v.push(("__dbReady", |ctx, _, a| Ok(Value::bool(idb::ready(id(a, 0, ctx)?)))));
    v.push(("__dbEnd", |ctx, _, a| {
        let wrong = idb::end(id(a, 0, ctx)?, ctx.truthy(a.get(1)), ctx.truthy(a.get(2)));
        Ok(wrong.map_or(NULL, |w| s(&w, ctx)))
    }));
    // __dbChange(tx, what, store, index, name, path, flag, flag)
    v.push(("__dbChange", |ctx, _, a| {
        let (tx, what, n, index) = (id(a, 0, ctx)?, str_arg(a, 1, ctx)?, or_zero(a, 2, ctx)?, or_zero(a, 3, ctx)? as u32);
        let (name, path, one, two) = (str_arg(a, 4, ctx)?, str_arg(a, 5, ctx)?, ctx.truthy(a.get(6)), ctx.truthy(a.get(7)));
        let store = n as u32;
        let op = match what.as_str() {
            "version" => Op::Version(n),
            "make" => Op::Make { store, name, path, auto: one },
            "drop" => Op::Drop(store),
            "rename" => Op::Rename { store, index, name },
            "index" => Op::Index { store, index, name, path, unique: one, multi: two },
            "unindex" => Op::Unindex { store, index },
            "clear" => Op::Clear(store),
            _ => return Ok(UNDEFINED),
        };
        idb::change(tx, op);
        Ok(UNDEFINED)
    }));
    // __dbNext(tx, store) -> the generator's number, or 0; __dbBump(tx, store, n)
    v.push(("__dbNext", |ctx, _, a| Ok(Value::from(idb::next(id(a, 0, ctx)?, id(a, 1, ctx)? as u32)))));
    v.push(("__dbBump", |ctx, _, a| {
        idb::bump(id(a, 0, ctx)?, id(a, 1, ctx)? as u32, or_zero(a, 2, ctx)?);
        Ok(UNDEFINED)
    }));
    // __dbPut(tx, store, key, new, [index, key, ...], text, ...buffers) -> could it be?
    v.push(("__dbPut", |ctx, _, a| {
        let (tx, store, key, new) = (id(a, 0, ctx)?, id(a, 1, ctx)? as u32, key_arg(a, 2, ctx)?, ctx.truthy(a.get(3)));
        let mut entries = Vec::new();
        let mut index = None;
        ctx.iterate(a.get(4), |ctx, v| {
            match index.take() {
                None => index = Some(ctx.to_num(v)? as u32),
                Some(i) => entries.push((i, ctx.to_str(v)?.chars().units())),
            }
            Ok(())
        })?;
        let value = message(a, 5, ctx)?;
        Ok(Value::bool(idb::put(tx, store, key, new, value, entries)))
    }));
    // __dbEntry(tx, store, index, key, the record's key) -> could it be?
    v.push(("__dbEntry", |ctx, _, a| {
        let (tx, store, index) = (id(a, 0, ctx)?, id(a, 1, ctx)? as u32, id(a, 2, ctx)? as u32);
        Ok(Value::bool(idb::entry(tx, store, index, key_arg(a, 3, ctx)?, key_arg(a, 4, ctx)?)))
    }));
    // __dbDelete(tx, store, ...span); __dbCount(tx, store, index, ...span)
    v.push(("__dbDelete", |ctx, _, a| {
        idb::delete(id(a, 0, ctx)?, id(a, 1, ctx)? as u32, &span_arg(a, 2, ctx)?);
        Ok(UNDEFINED)
    }));
    v.push(("__dbCount", |ctx, _, a| {
        let span = span_arg(a, 3, ctx)?;
        Ok(Value::from(idb::count(id(a, 0, ctx)?, id(a, 1, ctx)? as u32, id(a, 2, ctx)? as u32, &span) as f64))
    }));
    // __dbWalk(tx, store, index, ...span, backwards, once, values, most) -> [key, the record's key, [text, buffers] or null, ...]
    v.push(("__dbWalk", |ctx, _, a| {
        let span = span_arg(a, 3, ctx)?;
        let (back, once, values, most) = (ctx.truthy(a.get(7)), ctx.truthy(a.get(8)), ctx.truthy(a.get(9)), or_zero(a, 10, ctx)? as usize);
        let found = idb::walk(id(a, 0, ctx)?, id(a, 1, ctx)? as u32, id(a, 2, ctx)? as u32, &span, back, once, values, most);
        let mut out = Vec::with_capacity(found.len() * 3);
        for (key, own, value) in found {
            out.push(ctx.ustr(&key));
            out.push(ctx.ustr(&own));
            out.push(match value {
                Some(m) => {
                    let text = s(&m.0, ctx);
                    let buffers: Vec<Value> = m.1.iter().map(|b| buffer(b.clone(), ctx)).collect();
                    let buffers = array(buffers, ctx);
                    array([text, buffers], ctx)
                }
                None => NULL,
            });
        }
        Ok(array(out, ctx))
    }));
}

fn natives() -> Vec<(&'static str, NativeFn)> {
    let mut v: Vec<(&'static str, NativeFn)> = Vec::new();
    v.push(("__type", |_, _, a| {
        let Some(n) = id_arg(a, 0) else { return Ok(Value::from(0)) };
        Ok(Value::from(host(|h| match &h.dom.nodes[n].data {
            NodeData::Document if h.dom.host_of(n).is_some() => 11,
            NodeData::Document => 9,
            NodeData::Doctype(_) => 10,
            NodeData::Element(e) if e.tag == "#document-fragment" => 11,
            NodeData::Element(_) => 1,
            NodeData::Text(_) => 3,
            NodeData::Comment(_) => 8,
            NodeData::Pi(..) => 7,
        })))
    }));
    v.push(("__name", |ctx, _, a| {
        let Some(n) = id_arg(a, 0) else { return Ok(NULL) };
        Ok(host(|h| match &h.dom.nodes[n].data {
            NodeData::Element(e) => s(&e.tag, ctx),
            NodeData::Doctype(d) => s(d.split_whitespace().next().unwrap_or(""), ctx),
            NodeData::Pi(t, _) => s(t, ctx),
            _ => NULL,
        }))
    }));
    v.push(("__doctype", |ctx, _, a| {
        let Some(n) = id_arg(a, 0) else { return Ok(NULL) };
        Ok(host(|h| match &h.dom.nodes[n].data {
            NodeData::Doctype(d) => s(d, ctx),
            _ => NULL,
        }))
    }));
    // __ns(id) -> null for an HTML element, "" for no namespace, otherwise the namespace URI
    v.push(("__ns", |ctx, _, a| {
        let Some(n) = id_arg(a, 0) else { return Ok(NULL) };
        Ok(host(|h| h.dom.element(n).and_then(|e| e.ns.as_deref()).map(|v| s(v, ctx)).unwrap_or(NULL)))
    }));
    // __parseDoc(doc, html): replace the document's content with the parsed markup
    v.push(("__parseDoc", |ctx, _, a| {
        let html = str_arg(a, 1, ctx)?;
        let Some(doc) = id_arg(a, 0) else { return Ok(UNDEFINED) };
        let parsed = crate::html::parse(&html);
        host(|h| {
            for c in h.dom.nodes[doc].children.clone() {
                detach(&mut h.dom, c);
            }
            for &c in &parsed.nodes[Dom::ROOT].children {
                let k = import(&parsed, c, &mut h.dom);
                h.dom.append(doc, k);
            }
            h.touch_in(doc);
        });
        Ok(UNDEFINED)
    }));
    // __setSheet(owner, css): the CSSOM changed the rules of the sheet owned by this <style> or <link>
    v.push(("__setSheet", |ctx, _, a| {
        let css = str_arg(a, 1, ctx)?;
        if let Some(n) = id_arg(a, 0) {
            host(|h| {
                let src = h.dom.text_content(n);
                h.dom.sheets.insert(n, (src, css));
                h.touch_in(n);
            });
        }
        Ok(UNDEFINED)
    }));
    // Shadow trees: __attachShadow(host, open) -> root; __shadow(host) -> [root, open]; __host(root).
    v.push(("__attachShadow", |ctx, _, a| {
        let Some(n) = id_arg(a, 0) else { return Ok(NULL) };
        let open = ctx.truthy(a.get(1));
        Ok(Value::from(host(|h| {
            let root = h.dom.attach_shadow(n, open);
            if h.connected(n) {
                h.scoped.clear();
                h.invalidate(n);
            }
            root
        }) as f64))
    }));
    v.push(("__shadow", |ctx, _, a| {
        let found = id_arg(a, 0).and_then(|n| host(|h| h.dom.shadow_of(n)));
        Ok(match found {
            Some((root, open)) => array([Value::from(root as f64), Value::from(open)], ctx),
            None => NULL,
        })
    }));
    v.push(("__shadowed", |_, _, _| Ok(Value::from(host(|h| h.dom.has_shadows())))));
    v.push(("__host", |_, _, a| Ok(opt_id(id_arg(a, 0).and_then(|n| host(|h| h.dom.host_of(n)))))));
    v.push(("__up", |_, _, a| Ok(opt_id(id_arg(a, 0).and_then(|n| host(|h| h.dom.up(n)))))));
    v.push(("__top", |_, _, a| Ok(opt_id(id_arg(a, 0).map(|n| host(|h| h.dom.top(n)))))));
    v.push(("__tpl", |_, _, a| Ok(opt_id(id_arg(a, 0).map(|n| host(|h| h.dom.content_of(n)))))));
    v.push(("__assigned", |ctx, _, a| {
        let v = id_arg(a, 0).map(|n| host(|h| h.dom.assigned(n))).unwrap_or_default();
        Ok(ids(v, ctx))
    }));
    v.push(("__slotOf", |_, _, a| Ok(opt_id(id_arg(a, 0).and_then(|n| host(|h| h.dom.slot_of(n)))))));
    // __allUnder(node): the elements under a node, those in shadow trees too
    v.push(("__allUnder", |ctx, _, a| {
        let v = id_arg(a, 0).map(|n| host(|h| h.dom.all_under(n).into_iter().filter(|&k| h.dom.element(k).is_some()).collect())).unwrap_or_default();
        Ok(ids(v, ctx))
    }));
    // __adopt(root, ...texts): the sheets a document or shadow root has adopted
    v.push(("__adopt", |ctx, _, a| {
        let mut texts: Vec<Rc<str>> = Vec::new();
        for i in 1..a.n {
            texts.push(str_arg(a, i, ctx)?.as_str().into());
        }
        if let Some(n) = id_arg(a, 0) {
            host(|h| {
                if h.dom.shadows.adopted.get(&n).map_or(&[][..], |v| v) == &texts[..] {
                    return;
                }
                h.dom.shadows.adopted.insert(n, texts);
                match h.dom.host_of(n) {
                    Some(host) if h.connected(host) => {
                        h.scoped.clear();
                        h.invalidate(host);
                    }
                    Some(_) => {}
                    None => h.touch_in(n),
                }
            });
        }
        Ok(UNDEFINED)
    }));
    v.push(("__parent", |_, _, a| Ok(opt_id(id_arg(a, 0).and_then(|n| host(|h| h.dom.nodes[n].parent))))));
    // The node before (a true second argument) or after a node, and the first or last (likewise) in
    // one; a true third argument looks at elements only.
    v.push(("__beside", |ctx, _, a| {
        let (back, elements) = (ctx.truthy(a.get(1)), ctx.truthy(a.get(2)));
        Ok(opt_id(id_arg(a, 0).and_then(|n| host(|h| h.dom.beside(n, back, elements)))))
    }));
    v.push(("__end", |ctx, _, a| {
        let (last, elements) = (ctx.truthy(a.get(1)), ctx.truthy(a.get(2)));
        Ok(opt_id(id_arg(a, 0).and_then(|n| host(|h| h.dom.end(n, last, elements)))))
    }));
    v.push(("__children", |ctx, _, a| {
        // A true second argument keeps only the element children.
        let only_elements = ctx.truthy(a.get(1));
        let kids = id_arg(a, 0)
            .map(|n| {
                host(|h| {
                    let mut kids = h.dom.nodes[n].children.clone();
                    if only_elements {
                        kids.retain(|&k| h.dom.element(k).is_some());
                    }
                    kids
                })
            })
            .unwrap_or_default();
        Ok(ids(kids, ctx))
    }));
    v.push(("__data", |ctx, _, a| {
        let Some(n) = id_arg(a, 0) else { return Ok(NULL) };
        Ok(host(|h| match &h.dom.nodes[n].data {
            NodeData::Text(t) | NodeData::Comment(t) | NodeData::Pi(_, t) => s(t, ctx),
            _ => NULL,
        }))
    }));
    v.push(("__setData", |ctx, _, a| {
        let text = str_arg(a, 1, ctx)?;
        if let Some(n) = id_arg(a, 0) {
            host(|h| {
                if let NodeData::Text(t) | NodeData::Comment(t) | NodeData::Pi(_, t) = &mut h.dom.nodes[n].data {
                    *t = text;
                    h.note("setData", n, "");
                    if h.tree_changed(n) {
                        h.has_seen(n);
                    }
                }
            });
        }
        Ok(UNDEFINED)
    }));
    v.push(("__text", |ctx, _, a| Ok(id_arg(a, 0).map(|n| host(|h| s(&h.dom.text_content(n), ctx))).unwrap_or(NULL))));
    v.push(("__getAttr", |ctx, _, a| {
        let name = str_arg(a, 1, ctx)?;
        let Some(n) = id_arg(a, 0) else { return Ok(NULL) };
        Ok(host(|h| h.dom.element(n).and_then(|e| e.attr(&name)).map(|v| s(v, ctx)).unwrap_or(NULL)))
    }));
    v.push(("__setAttr", |ctx, _, a| {
        let (name, value) = (str_arg(a, 1, ctx)?, str_arg(a, 2, ctx)?);
        if let Some(n) = id_arg(a, 0) {
            host(|h| {
                let input = h.dom.tag(n) == "input";
                let was = (input && name == "type").then(|| (h.dom.element(n).map(crate::forms::input_type).unwrap_or_default(), crate::forms::value(&h.dom, n)));
                if let NodeData::Element(e) = &mut h.dom.nodes[n].data {
                    let mut had = true;
                    let old = match e.attrs.iter_mut().find(|(k, _)| *k == name) {
                        Some(slot) => std::mem::replace(&mut slot.1, value.clone()),
                        None => {
                            had = false;
                            e.attrs.push((name.clone(), value.clone()));
                            String::new()
                        }
                    };
                    e.refresh();
                    h.note("setAttr", n, &name);
                    h.attr_changed(n, &name, &old, &value, had);
                }
                match was {
                    Some(was) => crate::forms::turned(&mut h.dom, n, was),
                    None if input && matches!(name.as_str(), "name" | "form") => crate::forms::joined(&mut h.dom, n),
                    None => {}
                }
            });
        }
        Ok(UNDEFINED)
    }));
    v.push(("__removeAttr", |ctx, _, a| {
        let name = str_arg(a, 1, ctx)?;
        if let Some(n) = id_arg(a, 0) {
            host(|h| {
                let input = h.dom.tag(n) == "input";
                let was = (input && name == "type").then(|| (h.dom.element(n).map(crate::forms::input_type).unwrap_or_default(), crate::forms::value(&h.dom, n)));
                if let NodeData::Element(e) = &mut h.dom.nodes[n].data {
                    let Some(old) = e.attr(&name).map(|v| v.to_string()) else { return };
                    e.attrs.retain(|(k, _)| *k != name);
                    e.attr_ns.retain(|(k, _)| *k != name);
                    e.refresh();
                    h.note("removeAttr", n, &name);
                    h.attr_changed(n, &name, &old, "", false);
                }
                match was {
                    Some(was) => crate::forms::turned(&mut h.dom, n, was),
                    None if input && matches!(name.as_str(), "name" | "form") => crate::forms::joined(&mut h.dom, n),
                    None => {}
                }
            });
        }
        Ok(UNDEFINED)
    }));
    v.push(("__attrNames", |ctx, _, a| {
        let names: Vec<String> = id_arg(a, 0).map(|n| host(|h| h.dom.element(n).map(|e| e.attrs.iter().map(|(k, _)| k.clone()).collect()).unwrap_or_default())).unwrap_or_default();
        Ok(texts(&names, ctx))
    }));
    // __create(nodeType, nameOrData)
    v.push(("__create", |ctx, _, a| {
        let kind = number(a, 0, ctx)? as i32;
        let text = str_arg(a, 1, ctx)?;
        let data = match kind {
            3 => NodeData::Text(text),
            8 => NodeData::Comment(text),
            10 => NodeData::Doctype(text),
            9 => NodeData::Document,
            11 => NodeData::Element(Element::new("#document-fragment", Vec::new())),
            _ => {
                // A third argument gives the namespace: null for HTML, "" for none.
                let ns = match a.get(2) {
                    v if !v.is_nullish() => Some(ctx.to_text(v)?.as_str().into()),
                    _ => None,
                };
                NodeData::Element(Element { ns, ..Element::new(&text, Vec::new()) })
            }
        };
        Ok(Value::from(host(|h| h.dom.create(data)) as f64))
    }));
    // __insert(parent, child, before|null)
    v.push(("__insert", |_, _, a| {
        let (Some(p), Some(c)) = (id_arg(a, 0), id_arg(a, 1)) else { return Ok(UNDEFINED) };
        let before = id_arg(a, 2);
        host(|h| {
            // A move also changes the place it leaves.
            let from = h.dom.up(c);
            let seen = h.tree_changed(c);
            detach(&mut h.dom, c);
            if let Some(from) = from.filter(|_| seen) {
                h.has_seen(from);
            }
            let kids = &mut h.dom.nodes[p].children;
            let at = before.and_then(|b| kids.iter().position(|&k| k == b)).unwrap_or(kids.len());
            kids.insert(at, c);
            h.dom.nodes[c].parent = Some(p);
            crate::dom::changed();
            h.note("insert", c, "");
            crate::forms::joined(&mut h.dom, c);
            if h.tree_changed(c) {
                h.has_seen(h.dom.up(c).unwrap_or(c));
            }
        });
        Ok(UNDEFINED)
    }));
    v.push(("__remove", |_, _, a| {
        if let Some(c) = id_arg(a, 0) {
            host(|h| {
                h.note("remove", c, "");
                let from = h.dom.up(c);
                let seen = h.tree_changed(c);
                detach(&mut h.dom, c);
                if let Some(from) = from.filter(|_| seen) {
                    h.has_seen(from);
                }
            });
        }
        Ok(UNDEFINED)
    }));
    v.push(("__clone", |ctx, _, a| {
        let Some(n) = id_arg(a, 0) else { return Ok(NULL) };
        let deep = ctx.truthy(a.get(1));
        // Less than nothing says that there are scripts in the copy.
        Ok(Value::from(host(|h| {
            let new = h.dom.nodes.len();
            let id = clone_node(&mut h.dom, n, deep);
            let scripts = h.dom.nodes[new..].iter().any(|n| matches!(&n.data, NodeData::Element(e) if e.tag == "script"));
            if scripts { -(id as f64) } else { id as f64 }
        })))
    }));
    // __parse(html) -> id of a detached fragment holding the parsed nodes
    v.push(("__parse", |ctx, _, a| {
        let html = str_arg(a, 0, ctx)?;
        // The element the markup will go into decides how it is parsed (table parts, SVG, raw text...).
        let context = match a.get(1) {
            v if !v.is_nullish() => ctx.to_text(v)?,
            _ => "body".to_string(),
        };
        let ns = match a.get(2) {
            v if !v.is_nullish() => Some(ctx.to_text(v)?),
            _ => None,
        };
        let (parsed, root) = crate::html::parse_fragment(&html, &context, ns.as_deref());
        let id = host(|h| {
            let frag = h.dom.create(NodeData::Element(Element::new("#document-fragment", Vec::new())));
            let roots = parsed.nodes[root].children.clone();
            for c in roots {
                let k = import(&parsed, c, &mut h.dom);
                h.dom.append(frag, k);
            }
            frag
        });
        Ok(Value::from(id as f64))
    }));
    v.push(("__serialize", |ctx, _, a| {
        let Some(n) = id_arg(a, 0) else { return Ok(s("", ctx)) };
        let outer = ctx.truthy(a.get(1));
        Ok(host(|h| {
            let mut out = String::new();
            serialize(&h.dom, n, outer, &mut out);
            s(&out, ctx)
        }))
    }));
    // __query(root, selector, firstOnly) -> ids, or null for an invalid selector
    // The first element under a node with this id, or (with a true third argument) named so in the
    // way that makes an element a variable of the window.
    v.push(("__byId", |ctx, _, a| {
        let key = str_arg(a, 1, ctx)?;
        let named = ctx.truthy(a.get(2));
        Ok(opt_id(id_arg(a, 0).and_then(|root| host(|h| h.dom.by_name(root, &key, named)))))
    }));
    v.push(("__query", |ctx, _, a| {
        let sel = str_arg(a, 1, ctx)?;
        let first = ctx.truthy(a.get(2));
        let Some(root) = id_arg(a, 0) else { return Ok(NULL) };
        let Some(sels) = selectors(&sel) else { return Ok(NULL) };
        let found = host(|h| {
            let mut out = Vec::new();
            for n in h.dom.descendants(root) {
                if h.dom.element(n).is_some() && matches_any(&h.dom, n, &sels) {
                    out.push(n);
                    if first {
                        break;
                    }
                }
            }
            out
        });
        Ok(ids(found, ctx))
    }));
    v.push(("__matches", |ctx, _, a| {
        let sel = str_arg(a, 1, ctx)?;
        let Some(n) = id_arg(a, 0) else { return Ok(Value::from(false)) };
        let Some(sels) = selectors(&sel) else { return Ok(NULL) };
        Ok(Value::from(host(|h| matches_any(&h.dom, n, &sels))))
    }));
    v.push(("__log", |ctx, _, a| {
        let text = str_arg(a, 0, ctx)?;
        if host(|h| h.console) {
            eprintln!("{text}");
        }
        // The developer tools keep it, with where it was said if they are looking.
        let level = str_arg(a, 1, ctx)?;
        // With them looking, what was said comes also as it is (see devtools/dev.js), to be opened.
        let more = if a.n > 2 && a.get(2).is_str() { Some(str_arg(a, 2, ctx)?) } else { None };
        crate::devtools::said(&level, text, more, || ctx.trace());
        Ok(UNDEFINED)
    }));
    v.push(("__now", |_, _, _| Ok(Value::from(host(|h| h.start.elapsed().as_secs_f64() * 1000.0)))));
    v.push(("__env", |ctx, _, a| {
        let key = str_arg(a, 0, ctx)?;
        Ok(host(|h| match key.as_str() {
            "url" => s(h.base.as_str(), ctx),
            "origin" => s(&crate::sandbox::origin(&h.base), ctx),
            "opaque" => Value::from(crate::sandbox::opaque()),
            "box" => Value::from(crate::sandbox::of(Dom::ROOT).0 as f64),
            // Did all that is around it come safely? That is asked for what no server sent.
            "safe" => Value::from(crate::apart::above().is_none_or(|l| l.iter().all(|u| crate::service::secure(u) || u.scheme() == "data"))),
            "scale" => Value::from(css::device_scale() as f64),
            // The developer tools' end in the page, if somebody is looking.
            "dev" => s(crate::devtools::script(), ctx),
            "width" => Value::from(h.viewport.0 as f64),
            "height" => Value::from(h.viewport.1 as f64),
            "agent" => s(crate::net::USER_AGENT, ctx),
            "brands" => s(&serde_json::json!(crate::net::BRANDS).to_string(), ctx),
            "system" => s(crate::net::SYSTEM, ctx),
            "quirks" => Value::from(h.dom.quirks),
            // The load was stopped, or the page is being left.
            "halted" => Value::from(crate::halt::over()),
            // What is kept with the place in the list of places that the page is at.
            "state" => {
                let (state, manual) = crate::trail::found(&h.base);
                s(&format!("{}{}", if manual { "m" } else { "a" }, state.unwrap_or_default()), ctx)
            }
            // In a frame of another origin: the origins of the documents that hold this page, the nearest first.
            "framed" => match crate::apart::above() {
                Some(list) => s(&serde_json::Value::from(list.iter().map(origin_text).collect::<Vec<_>>()).to_string(), ctx),
                None => s("", ctx),
            },
            "path" => s(&crate::apart::ways::here().iter().map(|n| n.to_string()).collect::<Vec<_>>().join(","), ctx),
            // What the frame it is in is called.
            "name" => s(&if crate::apart::framed() { crate::apart::name() } else { String::new() }, ctx),
            "focused" => Value::from(crate::apart::focused()),
            _ => UNDEFINED,
        }))
    }));
    // __extGet(id) -> JSON text saved by an extension, __extSet(id, text)
    v.push(("__extGet", |ctx, _, a| Ok(s(&crate::ext::stored(&str_arg(a, 0, ctx)?), ctx))));
    v.push(("__extSet", |ctx, _, a| {
        crate::ext::store(&str_arg(a, 0, ctx)?, &str_arg(a, 1, ctx)?);
        Ok(UNDEFINED)
    }));
    v.push(("__navigate", |ctx, _, a| {
        let to = str_arg(a, 0, ctx)?;
        crate::apart::ways::replaces(ctx.truthy(a.get(1)));
        host(|h| h.nav = h.base.join(to.trim()).ok().map(|u| (u, None)));
        Ok(UNDEFINED)
    }));
    // __stop(script): what the page has asked for is broken off, and it goes nowhere. If a script
    // of its markup stops it while the markup is read, what comes after that script is not read.
    v.push(("__stop", |_, _, a| {
        let at = id_arg(a, 0);
        host(|h| h.stop(at));
        Ok(UNDEFINED)
    }));
    // __loaded(): the page has all it waited for, or has given up on it
    v.push(("__loaded", |_, _, _| {
        crate::halt::set_there(true);
        Ok(UNDEFINED)
    }));
    // __keep(address, name): a link marked `download` was followed
    v.push(("__keep", |ctx, _, a| {
        let (to, name) = (str_arg(a, 0, ctx)?, str_arg(a, 1, ctx)?);
        host(|h| {
            if let Ok(u) = h.base.join(to.trim()) {
                h.keeps.push((u, name));
            }
        });
        Ok(UNDEFINED)
    }));
    // __pdfOpen(number, password) -> the page for a PDF that waited for a password, or null when none does
    v.push(("__pdfOpen", |ctx, _, a| {
        let (id, word) = (or_zero(a, 0, ctx)?, str_arg(a, 1, ctx)?);
        Ok(host(|h| crate::pdf::view::unlock(id as u64, &word, h.fonts())).map_or(NULL, |html| ctx.str(&html)))
    }));
    // __pdfAsk(what, request) -> what the viewer wants to know or have done about the PDF a canvas shows, both
    // as JSON; null for anyone who does not know the document's number
    v.push(("__pdfAsk", |ctx, _, a| {
        let (what, want) = (str_arg(a, 0, ctx)?, str_arg(a, 1, ctx)?);
        let got = host(|h| {
            let (said, redraw) = crate::pdf::view::ask(&what, &want, h.fonts())?;
            h.dirty |= redraw;
            Some(said)
        });
        Ok(got.map_or(NULL, |said| ctx.str(&said)))
    }));
    v.push(("__scrollTo", |ctx, _, a| {
        let y = or_zero(a, 0, ctx)?;
        let y = if y.is_finite() { y.max(0.0) as f32 } else { 0.0 };
        Ok(Value::from(host(|h| {
            // As far as the page goes.
            let y = h.rect_of(Dom::ROOT).map_or(y, |_| {
                let tall = h.layouts.get(&Dom::ROOT).and_then(|l| l.as_deref()).map_or(0.0, crate::layout::extent);
                y.round().min((tall - h.viewport.1).max(0.0))
            });
            (h.scroll_to, h.window) = (Some(y), y);
            y as f64
        })))
    }));
    // __port(id) -> [left, top, width, height]: how far an element is scrolled, and the size of all that is in it
    v.push(("__port", |ctx, _, a| {
        let Some(n) = id_arg(a, 0) else { return Ok(NULL) };
        Ok(match host(|h| h.port_of(n)) {
            Some((at, size)) => array([at.0, at.1, size.0, size.1].map(|v| Value::from(v as f64)), ctx),
            None => NULL,
        })
    }));
    // __scrollPart(id, x, y) -> whether anything moved
    v.push(("__scrollPart", |ctx, _, a| {
        let Some(n) = id_arg(a, 0) else { return Ok(Value::from(false)) };
        let at = (or_zero(a, 1, ctx)?, or_zero(a, 2, ctx)?);
        let whole = |v: f64| if v.is_nan() { 0.0 } else { v.clamp(0.0, 1e8) as f32 };
        Ok(Value::from(host(|h| h.scroll_part(n, (whole(at.0), whole(at.1))))))
    }));
    // __seen(id, end) -> [left, top, right, bottom]: what the boxes around an element, up to that of `end`, leave of it
    v.push(("__seen", |ctx, _, a| {
        let (Some(n), end) = (id_arg(a, 0), id_arg(a, 1)) else { return Ok(NULL) };
        let cut = host(|h| {
            h.rect_of(n)?;
            crate::scroll::cut_around(h.layouts.get(&h.root_of(n))?.as_deref()?, &h.dom, n, end)
        });
        Ok(cut.map_or(NULL, |c| array([c.0, c.1, c.2, c.3].map(|v| Value::from(v as f64)), ctx)))
    }));
    // __hit(root, x, y, scroll) -> the element that shows at a place in the document
    v.push(("__hit", |ctx, _, a| {
        let Some(top) = id_arg(a, 0) else { return Ok(NULL) };
        let at = (or_zero(a, 1, ctx)? as f32, or_zero(a, 2, ctx)? as f32, or_zero(a, 3, ctx)? as f32);
        Ok(opt_id(host(|h| {
            h.rect_of(top)?;
            let mut n = crate::layout::hit(h.layouts.get(&h.root_of(top))?.as_deref()?, at.0, at.1, at.2)?;
            while h.dom.element(n).is_none() {
                n = h.dom.up(n)?;
            }
            // In a drawing it is the shape drawn there.
            if h.dom.tag(n) == "svg" {
                n = h.svg_ask(n, "hit", at.0 as f64, at.1 as f64).map_or(n, |v| v[0] as NodeId);
            }
            Some(n)
        })))
    }));
    // __scrolled(id, end) -> [x, y]: how far the boxes around an element are scrolled together, out to that of `end`
    v.push(("__scrolled", |ctx, _, a| {
        let (n, end) = (id_arg(a, 0), id_arg(a, 1));
        let sum = host(|h| {
            if h.dom.scrolls.is_empty() {
                return None;
            }
            let (mut sum, mut cur) = ((0.0, 0.0), n.and_then(|n| h.dom.up(n)));
            while let Some(c) = cur {
                let at = h.dom.scrolls.get(&c).copied().unwrap_or_default();
                sum = (sum.0 + at.0, sum.1 + at.1);
                cur = if cur == end { None } else { h.dom.up(c) };
            }
            Some(sum)
        });
        Ok(sum.map_or(NULL, |s| array([s.0, s.1].map(|v| Value::from(v as f64)), ctx)))
    }));
    v.push(("__resolve", |ctx, _, a| {
        let rel = str_arg(a, 0, ctx)?;
        let node = id_arg(a, 1);
        let base = host(|h| node.map_or_else(|| h.base.clone(), |n| h.base_of(n)));
        // Nothing is relative to an address such as a blob:, but it is what it is.
        let to = if rel.trim().is_empty() && base.cannot_be_a_base() { Ok(base) } else { base.join(rel.trim()) };
        let to = to.map_or(rel, String::from);
        Ok(s(&to, ctx))
    }));
    // __checked(id) -> bool|null, __setChecked(id, bool)
    v.push(("__checked", |_, _, a| {
        let Some(n) = id_arg(a, 0) else { return Ok(NULL) };
        Ok(host(|h| h.dom.element(n).and_then(|e| e.checked).map(Value::from).unwrap_or(NULL)))
    }));
    // __ticked(id) -> the button that is ticked in the group of a radio button, or null
    v.push(("__ticked", |_, _, a| {
        let Some(n) = id_arg(a, 0) else { return Ok(NULL) };
        let on = |h: &Host, r: NodeId| h.dom.element(r).is_some_and(|e| e.checked.unwrap_or(e.attr("checked").is_some()));
        Ok(host(|h| crate::forms::radio_group(&h.dom, n).into_iter().find(|&r| on(h, r))).map_or(NULL, |r| Value::from(r as i32)))
    }));
    v.push(("__setChecked", |ctx, _, a| {
        let on = ctx.truthy(a.get(1));
        if let Some(n) = id_arg(a, 0) {
            host(|h| {
                crate::forms::check(&mut h.dom, n, on);
                h.touch_in(n);
            });
        }
        Ok(UNDEFINED)
    }));
    // __activation(id) -> [kind, node, extra] or null: what a click on an element does.
    v.push(("__activation", |ctx, _, a| {
        use crate::interact::Action;
        let Some(n) = id_arg(a, 0) else { return Ok(NULL) };
        let (kind, node, extra) = match host(|h| crate::interact::activation(&h.dom, n)) {
            Action::None => return Ok(NULL),
            Action::Link(a) => ("link", a, None),
            Action::Submit(f, b) => ("submit", f, Some(b)),
            Action::Reset(f) => ("reset", f, None),
            Action::Toggle(d) => ("toggle", d, None),
            Action::Control(c) => ("control", c, None),
        };
        Ok(array([s(kind, ctx), Value::from(node as f64), opt_id(extra)], ctx))
    }));
    // __submit(form, submitter): go where the form sends its data.
    // __submit(form, by, names and values or null, type or null, bytes, is it for another window than the page's?)
    // -> where that window is to go: what is sent is kept for when it does; null if the page itself goes there
    v.push(("__submit", |ctx, _, a| {
        let Some(f) = id_arg(a, 0) else { return Ok(NULL) };
        let (by, other) = (id_arg(a, 1), ctx.truthy(a.get(5)));
        let text = |i: usize, ctx: &mut Vm| -> Res<Option<String>> { if i < a.n && a.get(i) != NULL { str_arg(a, i, ctx).map(Some) } else { Ok(None) } };
        let (pairs, kind, bytes) = (text(2, ctx)?, text(3, ctx)?, bytes_arg(a, 4, ctx)?);
        let given = pairs.map(|p| crate::forms::Given { pairs: url::form_urlencoded::parse(p.as_bytes()).into_owned().collect(), whole: kind.map(|k| (k, bytes)) });
        let to = host(|h| {
            let (url, body) = crate::forms::submission_of(&h.dom, f, by, &h.base_of(f), given)?;
            if !other {
                h.nav = Some((url, body));
                return None;
            }
            let to = url.to_string();
            bonds::post(url, Some((body, crate::apart::asker(&h.base))));
            Some(to)
        });
        Ok(match to {
            Some(to) => s(&to, ctx),
            None => NULL,
        })
    }));
    // __focus(id|null, the document it is in)
    v.push(("__focus", |_, _, a| {
        let (n, home) = (id_arg(a, 0), id_arg(a, 1).unwrap_or(Dom::ROOT));
        host(|h| {
            h.dom.ui.home = home;
            if h.dom.ui.focus != n {
                h.dom.ui.focus = n;
                h.dom.editing.past.forget();
                h.dom.ui.scroll = (0.0, 0.0);
                let len = n.map_or(0, |n| crate::forms::raw(&h.dom, n).chars().count());
                (h.dom.ui.caret, h.dom.ui.anchor, h.dom.ui.part) = (len, len, 0);
                h.styles.clear();
                h.complete.clear();
                h.layouts.clear();
            }
        });
        Ok(UNDEFINED)
    }));
    // __animate(id, animation, keyframes css|null, easing, [duration, delay, iterations, direction, fill, current time, paused])
    v.push(("__animate", |ctx, _, a| {
        let Some(n) = id_arg(a, 0) else { return Ok(UNDEFINED) };
        let which = or_zero(a, 1, ctx)? as u32;
        let mut t = [0.0f64; 7];
        if let Some(o) = a.get(4).to_obj() {
            for (i, x) in t.iter_mut().enumerate() {
                let v = ctx.get(o, Key::index(i as u32))?;
                *x = ctx.to_num(v)?;
            }
        }
        let text = |i: usize, ctx: &mut Vm| match a.get(i) {
            v if !v.is_nullish() => ctx.to_text(v).map(Some),
            _ => Ok(None),
        };
        let (css, ease) = (text(2, ctx)?, text(3, ctx)?.unwrap_or_default());
        thread_local!(static COUNT: std::cell::Cell<u32> = const { std::cell::Cell::new(0) });
        let count = COUNT.with(|c| c.replace(c.get() + 1));
        host(|h| {
            let list = h.dom.animations.entry(n).or_default();
            let old = list.iter().position(|s| s.id == which);
            let new = css.map(|css| Rc::new(crate::anim::Scripted {
                id: which,
                name: format!("\u{0}{count}").into(),
                frames: Rc::new(crate::anim::parse_keyframes(&crate::css::tokenize(&css))),
                time: t[0] as f32,
                delay: t[1] as f32,
                count: t[2] as f32,
                direction: t[3] as u8,
                fill: t[4] as u8,
                ease: crate::css::tokenize(&ease).first().and_then(crate::anim::Ease::parse).unwrap_or(crate::anim::Ease::Linear),
                at: t[5],
                paused: t[6] != 0.0,
            }));
            match (old, new) {
                (Some(i), Some(s)) => list[i] = s,
                (None, Some(s)) => list.push(s),
                (Some(i), None) => {
                    list.remove(i);
                }
                (None, None) => return,
            }
            if list.is_empty() {
                h.dom.animations.remove(&n);
            }
            h.touch();
        });
        Ok(UNDEFINED)
    }));
    // __picked(document) -> [anchor node, offset, focus node, offset], or null when nothing is selected
    v.push(("__picked", |ctx, _, a| {
        let r = id_arg(a, 0).and_then(|doc| host(|h| h.dom.chosen.get(doc)));
        Ok(match r {
            Some(r) => array([r.anchor.node, r.anchor.at, r.focus.node, r.focus.at].map(|v| Value::from(v as f64)), ctx),
            None => NULL,
        })
    }));
    // __pick(document, anchor node, offset, focus node, offset), or only the document to select nothing
    v.push(("__pick", |ctx, _, a| {
        let Some(doc) = id_arg(a, 0) else { return Ok(UNDEFINED) };
        let (x, y) = (or_zero(a, 2, ctx)? as usize, or_zero(a, 4, ctx)? as usize);
        let r = id_arg(a, 1).zip(id_arg(a, 3)).map(|(m, n)| crate::select::Range { anchor: crate::select::Point { node: m, at: x }, focus: crate::select::Point { node: n, at: y } });
        host(|h| h.dom.chosen.set(doc, r));
        crate::canvas::changed();
        Ok(UNDEFINED)
    }));
    // __pickedText(document) -> what is selected, as text
    v.push(("__pickedText", |ctx, _, a| {
        let Some(doc) = id_arg(a, 0) else { return Ok(NULL) };
        let text = host(|h| {
            let r = h.dom.chosen.get(doc)?;
            h.style_all(doc)?;
            Some(crate::select::plain(&h.dom, h.styles.get(&doc)?, &r))
        });
        Ok(s(&text.unwrap_or_default(), ctx))
    }));
    // __pickedHtml(document) -> the same as HTML
    v.push(("__pickedHtml", |ctx, _, a| {
        let Some(doc) = id_arg(a, 0) else { return Ok(NULL) };
        let html = host(|h| {
            let r = h.dom.chosen.get(doc)?;
            h.style_all(doc)?;
            let base = h.base_of(doc);
            Some(crate::clip::html(&h.dom, h.styles.get(&doc)?, &base, &r))
        });
        Ok(s(&html.unwrap_or_default(), ctx))
    }));
    // __pickedHand() -> the document last worked in
    v.push(("__pickedHand", |_, _, _| Ok(Value::from(host(|h| if h.dom.frames.contains_key(&h.dom.chosen.hand) { h.dom.chosen.hand } else { Dom::ROOT }) as f64))));
    editjs::natives(&mut v);
    // The clipboard. What may be done with it is for `clip` to say, whatever the scripts think.
    fn clip(c: Option<crate::clip::Clip>, ctx: &mut Vm) -> Value {
        let Some(c) = c else { return NULL };
        let text = c.text.map_or(NULL, |t| s(&t, ctx));
        let html = c.html.map_or(NULL, |t| s(&t, ctx));
        let png = c.png.map_or(NULL, |b| buffer(b, ctx));
        array([text, html, png], ctx)
    }
    fn clip_arg(a: Args, ctx: &mut Vm) -> Res<crate::clip::Clip> {
        let text = |i: usize, ctx: &mut Vm| if a.get(i).is_nullish() { Ok(None) } else { str_arg(a, i, ctx).map(Some) };
        let png = if a.get(2).is_nullish() { None } else { Some(bytes_arg(a, 2, ctx)?) };
        Ok(crate::clip::Clip { text: text(0, ctx)?, html: text(1, ctx)?, png })
    }
    v.push(("__clipMay", |ctx, _, _| Ok(Value::from(permits(ctx, "clipboard-write") && crate::clip::just_acted()))));
    // __clipPut(text, html, png) writes that, or without any of them what the page offered
    v.push(("__clipPut", |ctx, _, a| {
        let c = if a.n == 0 { crate::clip::offered().unwrap_or_default() } else { clip_arg(a, ctx)? };
        let fits = c.png.as_ref().is_none_or(|p| p.starts_with(b"\x89PNG") && crate::page::decode_image(p).is_some());
        let may = permits(ctx, "clipboard-write") && crate::clip::just_acted() && fits && !c.is_empty();
        if may {
            crate::clip::write(c);
        }
        Ok(Value::from(may))
    }));
    v.push(("__clipOffer", |ctx, _, a| {
        let c = clip_arg(a, ctx)?;
        crate::clip::offer(c);
        Ok(UNDEFINED)
    }));
    v.push(("__clipPasted", |ctx, _, _| Ok(clip(crate::clip::pasted(), ctx))));
    v.push(("__clipAsk", |ctx, _, _| Ok(Value::from(permits(ctx, "clipboard-read") && crate::clip::ask()))));
    v.push(("__clipMayRead", |ctx, _, _| Ok(Value::from(permits(ctx, "clipboard-read") && crate::clip::may_read()))));
    v.push(("__clipRead", |ctx, _, _| Ok(clip((permits(ctx, "clipboard-read") && crate::clip::may_read()).then(crate::clip::read), ctx))));
    // __find(document, text, match case, backwards, go round, whole words) -> whether it was found, and selected
    v.push(("__find", |ctx, _, a| {
        let Some(doc) = id_arg(a, 0) else { return Ok(Value::from(false)) };
        let ask = crate::find::Ask { text: str_arg(a, 1, ctx)?, case: ctx.truthy(a.get(2)), words: ctx.truthy(a.get(5)) };
        let (back, round) = (ctx.truthy(a.get(3)), ctx.truthy(a.get(4)));
        let r = host(|h| {
            h.style_all(doc)?;
            crate::find::next(&h.dom, h.styles.get(&doc)?, doc, &ask, h.dom.chosen.get(doc), back, round)
        });
        if r.is_some() {
            host(|h| h.dom.chosen.set(doc, r));
            crate::canvas::changed();
        }
        Ok(Value::from(r.is_some()))
    }));
    // __pickMove(document, extend, back, granularity) -> whether the selection was moved
    v.push(("__pickMove", |ctx, _, a| {
        let Some((doc, by)) = id_arg(a, 0).zip(crate::select::Grain::parse(&str_arg(a, 3, ctx)?)) else { return Ok(Value::from(false)) };
        let (extend, back) = (ctx.truthy(a.get(1)), ctx.truthy(a.get(2)));
        let done = host(|h| {
            let r = h.dom.chosen.get(doc)?;
            h.rect_of(r.focus.node);
            h.style_all(doc)?;
            let layout = h.layouts.get(&doc).cloned().flatten();
            // SAFETY: the pointer is set by `Js::enter`, which holds the unique borrow for the whole call.
            let new = crate::select::moved(&h.dom, h.styles.get(&doc)?, layout.as_deref(), unsafe { &mut *h.fonts }, r, extend, back, by);
            h.dom.chosen.set(doc, Some(new));
            Some(())
        });
        crate::canvas::changed();
        Ok(Value::from(done.is_some()))
    }));
    // __selection(id) -> [start, end] in UTF-16 units if the element is being typed into, else null
    v.push(("__selection", |ctx, _, a| {
        let Some(n) = id_arg(a, 0) else { return Ok(NULL) };
        let found = host(|h| {
            if h.dom.ui.focus != Some(n) {
                return None;
            }
            let text = crate::forms::raw(&h.dom, n);
            let units = |k: usize| text.chars().take(k).map(|c| c.len_utf16()).sum::<usize>() as f64;
            let (c, k) = (h.dom.ui.caret, h.dom.ui.anchor);
            Some((units(c.min(k)), units(c.max(k))))
        });
        Ok(match found {
            Some((x, y)) => array([Value::from(x), Value::from(y)], ctx),
            None => NULL,
        })
    }));
    v.push(("__setSelection", |ctx, _, a| {
        let at = |i: usize, ctx: &mut Vm| or_zero(a, i, ctx).map(|v| v.max(0.0) as usize);
        let (from, to) = (at(1, ctx)?, at(2, ctx)?);
        if let Some(n) = id_arg(a, 0) {
            host(|h| {
                if h.dom.ui.focus == Some(n) {
                    let text = crate::forms::raw(&h.dom, n);
                    let chars = |units: usize| {
                        let mut left = units;
                        text.chars().take_while(|c| { let go = left > 0; left = left.saturating_sub(c.len_utf16()); go }).count()
                    };
                    (h.dom.ui.anchor, h.dom.ui.caret) = (chars(from), chars(to));
                }
            });
        }
        Ok(UNDEFINED)
    }));
    // __selected(option) -> bool, __select(option, on)
    v.push(("__selected", |_, _, a| Ok(Value::from(id_arg(a, 0).is_some_and(|n| host(|h| crate::forms::selected(&h.dom, n)))))));
    v.push(("__select", |ctx, _, a| {
        let on = ctx.truthy(a.get(1));
        if let Some(n) = id_arg(a, 0) {
            host(|h| {
                crate::forms::select(&mut h.dom, n, on);
                h.touch();
            });
        }
        Ok(UNDEFINED)
    }));
    // Form control state: __value(id), __setValue(id, text), __validity(id) -> flags or -1,
    // __custom(id) -> message, __setCustom(id, message)
    v.push(("__value", |ctx, _, a| Ok(id_arg(a, 0).map(|n| s(&host(|h| crate::forms::value(&h.dom, n)), ctx)).unwrap_or(s("", ctx)))));
    v.push(("__setValue", |ctx, _, a| {
        let text = str_arg(a, 1, ctx)?;
        if let Some(n) = id_arg(a, 0) {
            host(|h| {
                let len = text.chars().count();
                if h.dom.ui.focus == Some(n) && crate::forms::raw(&h.dom, n) != text {
                    (h.dom.ui.caret, h.dom.ui.anchor) = (len, len);
                }
                h.dom.untyped(n);
                // Only the user can leave something in a field that is no value of it.
                let strict = h.dom.element(n).is_some_and(|e| e.tag == "input" && crate::dates::step_scale(&crate::forms::input_type(e)).is_some());
                let text = if strict { h.dom.element(n).map(|e| crate::forms::sanitize(e, &text)).unwrap_or_default() } else { text };
                h.dom.values.insert(n, text);
                h.touch();
            });
        }
        Ok(UNDEFINED)
    }));
    v.push(("__resetValue", |_, _, a| {
        if let Some(n) = id_arg(a, 0) {
            host(|h| {
                h.dom.untyped(n);
                h.dom.values.remove(&n);
                h.dom.custom_errors.remove(&n);
                if let NodeData::Element(e) = &mut h.dom.nodes[n].data {
                    e.checked = None;
                }
                h.touch();
            });
        }
        Ok(UNDEFINED)
    }));
    v.push(("__validity", |ctx, _, a| {
        let ask = if ctx.truthy(a.get(1)) { crate::forms::flaws } else { crate::forms::validity };
        Ok(Value::from(id_arg(a, 0).and_then(|n| host(|h| ask(&h.dom, n))).map(|f| f as i32).unwrap_or(-1)))
    }));
    v.push(("__custom", |ctx, _, a| Ok(id_arg(a, 0).map(|n| s(host(|h| h.dom.custom_errors.get(&n).cloned().unwrap_or_default()).as_str(), ctx)).unwrap_or(s("", ctx)))));
    // __formValue(id, JSON of [name, value] pairs) and __states(id, JSON of names): what a custom element keeps to itself
    v.push(("__formValue", |ctx, _, a| {
        let list: Vec<(String, String)> = serde_json::from_str(&str_arg(a, 1, ctx)?).unwrap_or_default();
        if let Some(n) = id_arg(a, 0) {
            host(|h| drop(h.dom.internals.insert(n, list)));
        }
        Ok(UNDEFINED)
    }));
    v.push(("__states", |ctx, _, a| {
        let list: Vec<String> = serde_json::from_str(&str_arg(a, 1, ctx)?).unwrap_or_default();
        if let Some(n) = id_arg(a, 0) {
            host(|h| {
                h.dom.states.insert(n, list);
                h.touch_in(n);
            });
        }
        Ok(UNDEFINED)
    }));
    v.push(("__setCustom", |ctx, _, a| {
        let text = str_arg(a, 1, ctx)?;
        if let Some(n) = id_arg(a, 0) {
            host(|h| {
                h.dom.custom_errors.insert(n, text);
                h.touch();
            });
        }
        Ok(UNDEFINED)
    }));
    // __svg(id, what, a, b) -> the numbers a drawing gives about one of its elements (see `svgdom::ask`), or null
    v.push(("__svg", |ctx, _, a| {
        let what = str_arg(a, 1, ctx)?;
        let Some(n) = id_arg(a, 0) else { return Ok(NULL) };
        let num = |i: usize| if a.get(i).is_num() { a.get(i).as_num() } else { 0.0 };
        Ok(match host(|h| h.svg_ask(n, &what, num(2), num(3))) {
            Some(v) => array(v.into_iter().map(Value::from), ctx),
            None => NULL,
        })
    }));
    // __rect(id) -> [left, top, right, bottom] of the border box then of the padding box, or null if the node has no box
    v.push(("__rect", |ctx, _, a| {
        let Some(n) = id_arg(a, 0) else { return Ok(NULL) };
        Ok(match host(|h| h.rect_of(n)) {
            Some([b, p]) => array([b.0, b.1, b.2, b.3, p.0, p.1, p.2, p.3].map(|v| Value::from(v as f64)), ctx),
            None => NULL,
        })
    }));
    // __rects(id) -> [left, top, right, bottom, ...] of each piece of an inline box, or null if it is none
    v.push(("__rects", |ctx, _, a| {
        let Some(n) = id_arg(a, 0) else { return Ok(NULL) };
        let all = host(|h| {
            h.rect_of(n)?;
            let l = h.layouts.get(&h.root_of(n))?.as_deref()?;
            if crate::layout::box_of(l, n).is_some() {
                return None;
            }
            let mut out = Vec::new();
            crate::layout::inline_rects(l, &h.dom, n, &mut out);
            Some(out).filter(|o| !o.is_empty())
        });
        Ok(all.map_or(NULL, |all| array(all.into_iter().flat_map(|r| [r.0, r.1, r.2, r.3]).map(|v| Value::from(v as f64)), ctx)))
    }));
    v.push(("__computed", |ctx, _, a| {
        let prop = str_arg(a, 1, ctx)?;
        let pseudo = if a.get(2).is_num() { a.get(2).as_num() as u8 } else { 0 };
        let Some(n) = id_arg(a, 0) else { return Ok(UNDEFINED) };
        Ok(host(|h| {
            let Some(own) = h.style_of(n) else { return UNDEFINED };
            let mut root = n;
            while let Some(p) = h.dom.up(root) {
                root = p;
            }
            // `::before` or `::after`; one that makes no box says so. And what `::selection` says.
            let st = match pseudo {
                0 => own,
                3 => {
                    let said = own.selection.as_deref().cloned().unwrap_or_default();
                    let mut st = Style::inherit(&own);
                    st.color = said.color.unwrap_or(st.color);
                    st.background_color = said.background.unwrap_or(st.background_color);
                    let (lines, color) = said.decoration.unwrap_or_default();
                    st.text_decoration = lines;
                    st.say(css::Prop::DecorationColor, color.map(|c| crate::rare::R::Color(Some(c))));
                    st.text_shadow = said.shadow.unwrap_or_default();
                    Rc::new(st)
                }
                _ => match h.styles.get(&root).and_then(|t| if pseudo == 1 { &t.before } else { &t.after }.get(&n)) {
                    Some(st) => st.clone(),
                    None if prop == "content" => return s("none", ctx),
                    None => Rc::new(Style::inherit(&own)),
                },
            };
            // The items of a flex or grid container are blocks.
            if prop == "display" && pseudo == 0 && matches!(st.display, css::Display::Inline | css::Display::InlineBlock | css::Display::InlineFlex | css::Display::InlineGrid | css::Display::InlineTable) {
                use css::Display::*;
                let above = h.dom.up(n).filter(|&p| h.dom.element(p).is_some()).and_then(|p| h.style_of(p)).map(|p| p.display);
                if matches!(above, Some(Flex | InlineFlex | Grid | InlineGrid)) {
                    let d = match st.display {
                        InlineFlex => Flex,
                        InlineGrid => Grid,
                        InlineTable => Table,
                        _ => Block,
                    };
                    return s(d.name(), ctx);
                }
            }
            // Sizing 3, 5.4: only an item has an automatic least size.
            if (prop == "min-width" && st.min_width.is_auto() || prop == "min-height" && st.min_height.is_auto()) && pseudo == 0 {
                use css::Display::*;
                let mut above = h.dom.up(n);
                // A box that is not there leaves its children to the one around it.
                while let Some(p) = above.filter(|&p| h.style_of(p).is_some_and(|s| s.display == Contents)) {
                    above = h.dom.up(p);
                }
                let above = above.filter(|&p| h.dom.element(p).is_some()).and_then(|p| h.style_of(p)).map(|p| p.display);
                if matches!(above, Some(Flex | InlineFlex | Grid | InlineGrid)) && !st.is_abs() && st.display != None {
                    return s("auto", ctx);
                }
            }
            if let Some(v) = h.dom.element(n).filter(|_| pseudo == 0).and_then(|e| crate::svgcss::by_attribute(&st, e, &prop)) {
                return s(&v, ctx);
            }
            let mut used = || {
                if pseudo != 0 {
                    return None;
                }
                h.rect_of(n)?;
                let l = h.layouts.get(&root)?.as_deref()?;
                let b = crate::layout::box_of(l, n)?;
                let r = b.border_box();
                Some(crate::computed::Used {
                    size: crate::layout::used_size(l, n),
                    outer: (r.2 - r.0, r.3 - r.1),
                    margin: b.m,
                    padding: b.p,
                    tracks: b.tracks.as_deref().cloned(),
                })
            };
            crate::computed::value(&st, &prop, &mut used).map(|v| s(&v, ctx)).unwrap_or(UNDEFINED)
        }))
    }));
    // __textRects(text node, from, to) -> [left, top, right, bottom, ...]; offsets count UTF-16 units
    v.push(("__textRects", |ctx, _, a| {
        let Some(n) = id_arg(a, 0) else { return Ok(NULL) };
        let at = |i: usize| if a.get(i).is_num() { a.get(i).as_num() as usize } else { 0 };
        let (from, to) = (at(1), at(2));
        let rects = host(|h| {
            h.rect_of(n);
            let mut root = n;
            while let Some(p) = h.dom.up(root) {
                root = p;
            }
            let NodeData::Text(text) = &h.dom.nodes[n].data else { return Vec::new() };
            let chars = |units: usize| {
                let mut left = units;
                text.chars().take_while(|c| { let fits = left >= c.len_utf16(); left = left.saturating_sub(c.len_utf16()); fits }).count()
            };
            let Some(Some(l)) = h.layouts.get(&root) else { return Vec::new() };
            // SAFETY: the pointer is set by `Js::enter`, which holds the unique borrow for the whole call.
            crate::layout::text_rects(l, n, text, chars(from), chars(to), unsafe { &mut *h.fonts })
        });
        Ok(array(rects.into_iter().flat_map(|r| [r.0, r.1, r.2, r.3]).map(|v| Value::from(v as f64)), ctx))
    }));
    // __loadDoc(url, frame|null) -> [id, kind]: a new document node holding the parsed resource.
    // kind is "html" or "xml", or "" when nothing could be shown (the document is then empty HTML).
    v.push(("__loadDoc", |ctx, _, a| {
        let rel = str_arg(a, 0, ctx)?;
        let frame = id_arg(a, 1);
        let (id, kind, apart, at) = host(|h| {
            let doc = h.dom.create(NodeData::Document);
            if let Some(f) = frame {
                h.dom.frames.insert(doc, f);
                h.changed_in(doc);
            }
            let mut kind = "";
            let url = if rel.trim().is_empty() { None } else { frame.map_or_else(|| h.base.clone(), |f| h.base_of(f)).join(rel.trim()).ok().filter(|u| u.scheme() != "about") };
            // The documents of other origins are not for this page to see.
            let url = url.filter(|u| match u.scheme() {
                "http" | "https" => crate::sandbox::own(&h.base, u),
                "blob" => crate::workers::own_blob(u, crate::sandbox::origin(&h.base)),
                _ => true,
            });
            // Nor those the page's policy keeps out of its frames.
            let url = url.filter(|u| frame.is_none_or(|f| crate::csp::within(h.dom.top(f), || crate::csp::frame(u))));
            // A document that no server sent (one written into the frame, or carried whole in a data:
            // address) is the work of the document that holds the frame, and is held to that one's policy.
            let mut sent = false;
            let mut plain = None;
            // One that is held apart from its origin is not for that one's service worker.
            let mut apart = frame.is_some_and(|f| crate::service::apart(&h.dom, f));
            let got = url.and_then(|u| {
                let was = std::mem::replace(&mut h.net().bypass, apart);
                // A form in the frame may have sent something along.
                let (what, from) = bonds::posted(&u).map_or((None, None), |(what, from)| (what, Some(from)));
                let base = h.base.clone();
                let may = frame.filter(|&f| !crate::sandbox::of(h.dom.top(f)).has(crate::sandbox::Flags::DOWNLOADS));
                h.net().into = may.and_then(|f| crate::downloads::in_frame(&u, &base, h.dom.element(f).and_then(|e| e.attr("sandbox")), what.is_some()));
                h.net().post = what;
                // One of another origin may be who sends it there, and not the page.
                h.net().sender = from.filter(|f| !crate::sandbox::own(f, &base));
                let got = h.net().fetch_frame(&u).ok();
                (h.net().post, h.net().into, h.net().sender) = (None, None, None);
                h.net().bypass = was;
                got
            });
            let boxed = got.as_ref().filter(|_| frame.is_some()).map_or(Default::default(), |r| crate::csp::sandbox(&r.headers));
            apart |= boxed.has(crate::sandbox::Flags::ORIGIN);
            let client = got.as_ref().and_then(|r| crate::service::aside(r, ":client")).map(str::to_string);
            // What the page's own origin answers with may be a document of another, where it sends
            // the asker on: that is no more for this page to see, and is shown as a page of its own.
            let far = got.as_ref().is_some_and(|r| matches!(r.url.scheme(), "http" | "https") && !crate::sandbox::own(&h.base, &r.url));
            let got = got.filter(|_| !far);
            // A document may refuse to be shown in a frame, or in the frames of others.
            let mut got = got.filter(|r| frame.is_none() || crate::csp::may_be_framed(&r.headers, &r.url, &h.base));
            // A PDF in a frame is shown by the viewer built in, a page of the browser's own making. The
            // page around it is not to read what is filled in there, nor to work its buttons: whatever
            // the PDF's origin, its viewer is a page apart.
            // So is what asks to be held apart from its origin.
            let pdf = frame.filter(|_| apart || got.as_ref().is_some_and(crate::pdf::view::shows));
            if let Some((f, r)) = pdf.and_then(|f| Some((f, got.take()?))) {
                crate::style::visit(Some(&h.base), &r.url);
                crate::apart::hold(f, r);
            }
            if far || pdf.is_some() {
                kind = if far { "far" } else { "pdf" };
            }
            let headers = got.as_ref().map(|r| r.headers.clone()).unwrap_or_default();
            if let Some(r) = got {
                if frame.is_some() && !matches!(r.url.scheme(), "data" | "blob" | "about") {
                    crate::csp::frame_doc(doc, &r.url, &r.headers);
                    sent = true;
                }
                h.dom.addresses.insert(doc, r.url.clone());
                let ty = r.content_type.to_ascii_lowercase();
                if let Some(f) = frame {
                    // It has been gone to, as far as links to it are concerned.
                    crate::style::visit(Some(&h.base), &r.url);
                    // An object shows the document it was given, unless that is only the server's word that there is none.
                    if h.dom.tag(f) == "object" && (200..300).contains(&r.status) && (ty.contains("html") || ty.contains("xml")) {
                        h.dom.held.insert(doc);
                        h.invalidate(f);
                    }
                }
                if crate::xmldoc::is_xml(&ty) {
                    kind = "xml";
                    crate::xmldoc::into(&mut h.dom, doc, &r.bytes, &r.content_type);
                } else if (ty.starts_with("text/") && !ty.contains("html")) || ty.contains("json") || ty.contains("javascript") {
                    // Text is shown as it is.
                    plain = Some(decode_text(&r.bytes, &r.content_type));
                } else if ty.contains("html") {
                    kind = "html";
                    let parsed = crate::html::parse(&decode_text(&r.bytes, &r.content_type));
                    for &c in &parsed.nodes[Dom::ROOT].children {
                        let k = import(&parsed, c, &mut h.dom);
                        h.dom.append(doc, k);
                    }
                    if sent {
                        crate::csp::read_metas(&h.dom, doc);
                    }
                }
            }
            if let Some(f) = frame {
                let (flags, allow) = (crate::apart::denied(&h.dom, f).and(boxed), h.dom.element(f).filter(|e| e.tag == "iframe").and_then(|e| e.attr("allow")).unwrap_or(""));
                crate::sandbox::frame_doc(doc, flags);
                crate::policy::frame_doc(doc, h.dom.top(f), allow, &headers);
                let at = h.dom.addresses.get(&doc).cloned().filter(|_| sent);
                match apart {
                    true => crate::service::apart_doc(doc),
                    false => crate::service::frame_doc(doc, at.as_ref(), client, h.dom.top(f)),
                }
            }
            if let Some(f) = frame.filter(|_| !sent) {
                crate::csp::frame_doc_from(doc, h.dom.top(f));
                if kind == "html" {
                    crate::csp::read_metas(&h.dom, doc);
                }
            }
            if kind.is_empty() || kind == "far" {
                let html = h.dom.create(NodeData::Element(Element::new("html", Vec::new())));
                h.dom.append(doc, html);
                for tag in ["head", "body"] {
                    let k = h.dom.create(NodeData::Element(Element::new(tag, Vec::new())));
                    h.dom.append(html, k);
                    if let Some(t) = plain.take_if(|_| tag == "body") {
                        let pre = h.dom.create(NodeData::Element(Element::new("pre", Vec::new())));
                        let t = h.dom.create(NodeData::Text(t));
                        h.dom.append(pre, t);
                        h.dom.append(k, pre);
                    }
                }
            }
            let at = h.dom.addresses.get(&doc).filter(|u| sent && matches!(u.scheme(), "http" | "https")).map(|u| u.to_string());
            (doc, kind, apart, at.unwrap_or_default())
        });
        Ok(array([Value::from(id as f64), s(kind, ctx), Value::from(apart), s(&at, ctx)], ctx))
    }));
    // __fetch(url, method, body, headersJson, binary, mode, credentials, how, document) -> [status, contentType, body, finalUrl, headersJson] or null.
    // Bodies cross as byte strings (one character per byte) when binary is set, else as text.
    v.push(("__fetch", |ctx, _, a| {
        let rel = str_arg(a, 0, ctx)?;
        let method = match a.get(1) {
            v if !v.is_nullish() => ctx.to_text(v)?.to_ascii_uppercase(),
            _ => "GET".to_string(),
        };
        let body = match a.get(2) {
            v if !v.is_nullish() => Some(bytes_arg(a, 2, ctx)?),
            _ => None,
        };
        let headers: Vec<(String, String)> = match a.get(3) {
            v if !v.is_nullish() => serde_json::from_str::<Vec<(String, String)>>(&ctx.to_text(v)?).unwrap_or_default(),
            _ => Vec::new(),
        };
        let binary = ctx.truthy(a.get(4));
        let (how, doc) = (if a.n > 7 { how_of(&str_arg(a, 7, ctx)?) } else { Default::default() }, id_arg(a, 8).unwrap_or(0));
        let (mode, credentials) = if a.n > 6 && !a.get(5).is_nullish() { (Some(mode_of(&str_arg(a, 5, ctx)?)), Some(credentials_of(&str_arg(a, 6, ctx)?))) } else { (None, None) };
        let t = Instant::now();
        let res = host(|h| {
            let url = h.base.join(rel.trim()).ok()?;
            let _for = crate::csp::hold(doc);
            let was = (h.net().redirect, h.net().again);
            let net = h.net();
            (net.dest, net.redirect, net.again) = (how.dest, how.redirect, how.again || was.1);
            // Only a page's own requests come with a mode; the rest are for scripts and styles.
            let out = match (mode, credentials) {
                (Some(m), Some(c)) => net.for_script(&url, &method, &headers, body.as_deref(), m, c).ok(),
                _ => net.request(&url, &method, &headers, body.as_deref()).ok(),
            };
            (net.dest, net.redirect, net.again) = ("", was.0, was.1);
            out
        });
        if std::env::var_os("BROWSER_TRACE").is_some() {
            eprintln!("[trace] script fetch: {:.0} ms {method} {}", t.elapsed().as_secs_f64() * 1000.0, rel.chars().take(100).collect::<String>());
        }
        Ok(response(res, binary, ctx))
    }));
    // __send(url, method, body, headers, mode, credentials, how, document) -> a number under which `__arrived` gives the answer, or 0
    v.push(("__send", |ctx, _, a| {
        let (rel, method) = (str_arg(a, 0, ctx)?, str_arg(a, 1, ctx)?.to_ascii_uppercase());
        let body = match a.get(2) {
            v if !v.is_nullish() => Some(bytes_arg(a, 2, ctx)?),
            _ => None,
        };
        let headers = serde_json::from_str::<Vec<(String, String)>>(&str_arg(a, 3, ctx)?).unwrap_or_default();
        let (mode, credentials) = (mode_of(&str_arg(a, 4, ctx)?), credentials_of(&str_arg(a, 5, ctx)?));
        let (how, doc) = (how_of(&str_arg(a, 6, ctx)?), id_arg(a, 7).unwrap_or(0));
        let _for = crate::csp::hold(doc);
        let id = host(|h| h.base.join(rel.trim()).ok().map(|url| crate::loads::send(h.net(), url, &method, headers, body, mode, credentials, how)));
        Ok(Value::from(id.unwrap_or(0)))
    }));
    // __arrived(wait) -> [number, answer, its text] for a request, true for an image, or null if nothing came within `wait` ms
    v.push(("__arrived", |ctx, _, a| {
        let wait = or_zero(a, 0, ctx)?.max(0.0);
        Ok(match crate::loads::arrived(std::time::Duration::from_secs_f64(wait / 1000.0)) {
            None => NULL,
            Some(crate::loads::Arrival::Image) => {
                host(|h| h.touch());
                Value::from(true)
            }
            Some(crate::loads::Arrival::Socket(id, what)) => {
                use crate::socket::Said;
                let (kind, data, more, clean) = match what {
                    Said::Open(p, ext) => ("open", s(&p, ctx), s(&ext, ctx), true),
                    Said::Text(t) => ("text", s(&t, ctx), NULL, true),
                    Said::Bytes(b) => ("bytes", byte_string(&b, ctx), NULL, true),
                    Said::Closed(code, why, clean) => ("close", Value::from(code as i32), s(&why, ctx), clean),
                };
                array([Value::from(id), s(kind, ctx), data, more, Value::from(clean)], ctx)
            }
            Some(crate::loads::Arrival::Message(id, kind, (text, buffers))) => {
                let items: Vec<Value> = buffers.into_iter().map(|b| buffer(b, ctx)).collect();
                let buffers = array(items, ctx);
                array([Value::from(id), s(kind, ctx), s(&text, ctx), buffers], ctx)
            }
            Some(crate::loads::Arrival::Data(id, r)) => {
                let answer = response(r, true, ctx);
                array([Value::from(id), answer], ctx)
            }
            Some(crate::loads::Arrival::Frame) => Value::from(0),
        })
    }));
    // __worker(url, module, name) -> its number, or 0 if the page may not
    v.push(("__worker", |ctx, _, a| {
        let (at, module, name) = (str_arg(a, 0, ctx)?, ctx.truthy(a.get(1)), str_arg(a, 2, ctx)?);
        let page = host(|h| h.net().page.clone().or_else(|| Some(h.base.clone())));
        let _by = or_zero(a, 3, ctx).map(|d| crate::csp::hold(d as usize))?;
        Ok(match Url::parse(&at) {
            Ok(url) if crate::workers::allowed(&url, page.as_ref()) && crate::csp::allows(crate::csp::Kind::Worker, &url) => Value::from(crate::loads::worker(crate::workers::Order { url, module, name, page, holder: crate::service::holder(), standing: crate::sandbox::standing() })),
            _ => Value::from(0),
        })
    }));
    // __tellWorker(number, text, ...buffers), __endWorker(number)
    v.push(("__tellWorker", |ctx, _, a| {
        crate::loads::tell_worker(or_zero(a, 0, ctx)? as u32, message(a, 1, ctx)?);
        Ok(UNDEFINED)
    }));
    v.push(("__endWorker", |ctx, _, a| {
        crate::loads::end_worker(or_zero(a, 0, ctx)? as u32);
        Ok(UNDEFINED)
    }));
    // From a worker to its page: __workerPost(text, ...buffers), __workerError(json), __workerClose()
    v.push(("__workerPost", |ctx, _, a| {
        let m = message(a, 0, ctx)?;
        crate::loads::up(|u| crate::loads::Note::Post(m).to(u));
        Ok(UNDEFINED)
    }));
    v.push(("__workerError", |ctx, _, a| {
        let text = str_arg(a, 0, ctx)?;
        crate::loads::up(|u| crate::loads::Note::Error(text).to(u));
        Ok(UNDEFINED)
    }));
    v.push(("__workerClose", |_, _, _| {
        crate::loads::up(|u| u.closing = true);
        Ok(UNDEFINED)
    }));
    // __portPair() -> two numbers; __portHere(n); __portLeaves(n, closed); __portSay(n, text, ...buffers)
    v.push(("__portPair", |ctx, _, _| {
        let (x, y) = crate::workers::port_pair();
        Ok(array([Value::from(x as f64), Value::from(y as f64)], ctx))
    }));
    v.push(("__portHere", |ctx, _, a| {
        crate::loads::port_here(or_zero(a, 0, ctx)? as u64);
        Ok(UNDEFINED)
    }));
    v.push(("__portLeaves", |ctx, _, a| {
        crate::workers::port_leaves(or_zero(a, 0, ctx)? as u64, ctx.truthy(a.get(1)));
        Ok(UNDEFINED)
    }));
    v.push(("__portSay", |ctx, _, a| {
        crate::loads::port_say(or_zero(a, 0, ctx)? as u64, message(a, 1, ctx)?);
        Ok(UNDEFINED)
    }));
    databases(&mut v);
    xmljs::natives(&mut v);
    audiopage::natives(&mut v);
    bonds::natives(&mut v);
    reach::natives(&mut v);
    services(&mut v);
    frames_apart(&mut v);
    // __jobs(): do what promises have to do now
    v.push(("__jobs", |ctx, _, _| {
        ctx.run_jobs();
        Ok(UNDEFINED)
    }));
    // __rest(): the same after a listener was called, unless a script goes on when it returns
    v.push(("__rest", |ctx, _, _| {
        ctx.rest(|name| PRELUDE.iter().any(|p| p.0 == name));
        Ok(UNDEFINED)
    }));
    // __dateNumber(type, value) -> number, __dateText(type, number) -> value, for the types `dates` knows
    v.push(("__dateNumber", |ctx, _, a| {
        let (kind, v) = (str_arg(a, 0, ctx)?, str_arg(a, 1, ctx)?);
        Ok(Value::from(crate::dates::number(&kind, &v).filter(|_| !v.is_empty()).unwrap_or(f64::NAN)))
    }));
    v.push(("__dateText", |ctx, _, a| {
        let (kind, n) = (str_arg(a, 0, ctx)?, ctx.to_num(a.get(1))?);
        Ok(s(&crate::dates::text(&kind, n), ctx))
    }));
    // __steps(id) -> [step or 0, what steps are counted from, least, most]
    v.push(("__steps", |ctx, _, a| {
        let n = id_arg(a, 0);
        let of = host(|h| {
            let e = n.and_then(|n| h.dom.element(n))?;
            let (least, most) = crate::dates::ends(&crate::forms::input_type(e));
            use crate::dates::{limit, step, step_base};
            Some([step(e).unwrap_or(0.0), step_base(e), limit(e, "min").unwrap_or(least), limit(e, "max").unwrap_or(most)])
        });
        Ok(array(of.unwrap_or_default().map(Value::from), ctx))
    }));
    // __fault(id) -> what is wrong with a control; __complain(id, text): say so to the user, at the control
    v.push(("__fault", |ctx, _, a| Ok(id_arg(a, 0).map(|n| s(&host(|h| crate::validity::message(&h.dom, n)), ctx)).unwrap_or(s("", ctx)))));
    v.push(("__complain", |ctx, _, a| {
        let text = str_arg(a, 1, ctx)?;
        if let Some(n) = id_arg(a, 0) {
            crate::pickers::ask(n, Some(text));
        }
        Ok(UNDEFINED)
    }));
    // __openPicker(id) -> whether it will be: only just after the user did something
    v.push(("__openPicker", |_, _, a| {
        let Some(n) = id_arg(a, 0).filter(|_| crate::apart::lately()) else { return Ok(Value::from(false)) };
        crate::pickers::ask(n, None);
        Ok(Value::from(true))
    }));
    // __files(id, or null and numbers) -> JSON of [number, name, type, size, changed, place in the folder]; __setFiles(id, JSON of numbers)
    v.push(("__files", |ctx, _, a| {
        let list = match id_arg(a, 0) {
            Some(n) => host(|h| h.dom.files.get(&n).cloned().unwrap_or_default()),
            None => str_arg(a, 1, ctx)?.split(',').filter_map(|k| crate::files::by_key(k.parse().ok()?)).collect(),
        };
        let told: Vec<_> = list.iter().map(|f| serde_json::json!([f.key, f.name, f.kind, f.size, f.modified, f.relative])).collect();
        Ok(s(&serde_json::Value::from(told).to_string(), ctx))
    }));
    v.push(("__setFiles", |ctx, _, a| {
        let keys: Vec<usize> = serde_json::from_str(&str_arg(a, 1, ctx)?).unwrap_or_default();
        if let Some(n) = id_arg(a, 0) {
            host(|h| {
                h.dom.files.insert(n, keys.into_iter().filter_map(crate::files::by_key).collect());
                h.touch();
            });
        }
        Ok(UNDEFINED)
    }));
    // __keepFile(name, type, changed, ArrayBuffer, from, length) -> its number; __fileBytes(number, from, to) -> ArrayBuffer, or null if it is not to be read
    v.push(("__keepFile", |ctx, _, a| {
        let (name, kind, modified) = (str_arg(a, 0, ctx)?, str_arg(a, 1, ctx)?, or_zero(a, 2, ctx)?);
        let (from, n) = (or_zero(a, 4, ctx)? as usize, or_zero(a, 5, ctx)? as usize);
        let bytes = a.get(3).to_obj().and_then(|o| o.buffer()).and_then(|d| d.bytes.get(from..from + n).map(<[u8]>::to_vec)).unwrap_or_default();
        Ok(Value::from(crate::files::made(name, kind, modified, bytes).key as f64))
    }));
    v.push(("__fileBytes", |ctx, _, a| {
        let (key, from, to) = (or_zero(a, 0, ctx)?, or_zero(a, 1, ctx)?, or_zero(a, 2, ctx)?);
        let bytes = crate::files::by_key(key as usize).and_then(|f| f.read(from as u64, to as u64));
        Ok(bytes.map_or(NULL, |b| buffer(b, ctx)))
    }));
    // __blobPut(url, type, ArrayBuffer, from, length), __blobGet(url) -> [type, ArrayBuffer] or null, __blobDrop(url)
    v.push(("__blobPut", |ctx, _, a| {
        let (url, kind) = (str_arg(a, 0, ctx)?, str_arg(a, 1, ctx)?);
        let (from, n) = (or_zero(a, 3, ctx)? as usize, or_zero(a, 4, ctx)? as usize);
        let bytes = a.get(2).to_obj().and_then(|o| o.buffer()).and_then(|d| d.bytes.get(from..from + n).map(<[u8]>::to_vec)).unwrap_or_default();
        crate::loads::blob_put(&url, kind, bytes);
        Ok(UNDEFINED)
    }));
    v.push(("__blobGet", |ctx, _, a| {
        let url = str_arg(a, 0, ctx)?;
        let own = |u: &Url| host(|h| crate::workers::own_blob(u, crate::sandbox::origin(&h.net().page.clone().unwrap_or_else(|| h.base.clone()))));
        let Some((kind, bytes)) = Url::parse(&url).ok().filter(own).and_then(|_| crate::workers::blob(&url)) else { return Ok(NULL) };
        let b = buffer(bytes.to_vec(), ctx);
        Ok(array([s(&kind, ctx), b], ctx))
    }));
    v.push(("__blobDrop", |ctx, _, a| {
        crate::workers::blob_drop(&str_arg(a, 0, ctx)?);
        Ok(UNDEFINED)
    }));
    // __socket(url, protocols) -> a number under which `__arrived` tells what comes of it
    v.push(("__socket", |ctx, _, a| {
        let (at, protocols) = (str_arg(a, 0, ctx)?, str_arg(a, 1, ctx)?);
        Ok(match Url::parse(&at) {
            Ok(u) => Value::from(host(|h| crate::loads::connect(h.net(), u, protocols))),
            Err(_) => Value::from(0),
        })
    }));
    // __listen(url, last id, with credentials) -> a number under which `__arrived` tells what a stream of events says
    v.push(("__listen", |ctx, _, a| {
        let (at, last, credentials) = (str_arg(a, 0, ctx)?, str_arg(a, 1, ctx)?, ctx.truthy(a.get(2)));
        Ok(match Url::parse(&at) {
            Ok(u) => Value::from(host(|h| crate::loads::listen(h.net(), u, last, credentials))),
            Err(_) => Value::from(0),
        })
    }));
    // __say(number, kind, data, reason): send text or bytes on a socket, or close it
    v.push(("__say", |ctx, _, a| {
        use crate::socket::Say;
        let id = or_zero(a, 0, ctx)? as u32;
        let what = match str_arg(a, 1, ctx)?.as_str() {
            "text" => Say::Text(str_arg(a, 2, ctx)?),
            "bytes" => Say::Bytes(bytes_arg(a, 2, ctx)?),
            _ => Say::Close(str_arg(a, 2, ctx)?.parse().unwrap_or(1005), str_arg(a, 3, ctx)?),
        };
        crate::loads::say(id, what);
        Ok(UNDEFINED)
    }));
    // __rtc(what, ..) -> JSON: what WebRTC asks of `rtc::api`; `open` starts a peer connection's
    // network side and gives the number under which `__arrived` tells what comes of it.
    v.push(("__rtc", |ctx, _, a| {
        let (op, x, y, z) = (str_arg(a, 0, ctx)?, str_arg(a, 1, ctx)?, str_arg(a, 2, ctx)?, str_arg(a, 3, ctx)?);
        if op == "open" {
            let secure = host(|h| matches!(h.base.scheme(), "https" | "file") || matches!(h.base.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")));
            return Ok(Value::from(crate::loads::peer(&x, secure)));
        }
        Ok(s(&crate::rtc::api::call(&op, &x, &y, &z), ctx))
    }));
    // __rtcLoad() -> function: WebRTC's part of the platform, read the first time a page asks for it.
    v.push(("__rtcLoad", |ctx, _, _| {
        let how = brio::parser::Options { module: false, strict: false, outer: None, eval: false };
        let p = ctx.parse(include_str!("webrtc.js").encode_utf16().collect(), "webrtc.js", how)?;
        ctx.run_script(p)
    }));
    fn among(url: &Url) -> Option<String> {
        crate::sandbox::stranger(url, crate::sandbox::standing().top.as_ref())
    }
    v.push(("__cookies", |ctx, _, _| Ok(s(&host(|h| if crate::sandbox::opaque() { String::new() } else { crate::cookies::for_script_in(&h.base, among(&h.base).as_deref()) }), ctx))));
    // __stranger() -> is this a frame of another site than the page's, which keeps its things apart?
    v.push(("__stranger", |_, _, _| Ok(Value::from(crate::sandbox::opaque() || host(|h| among(&h.base)).is_some()))));
    v.push(("__setCookie", |ctx, _, a| {
        let text = str_arg(a, 0, ctx)?;
        if !crate::sandbox::opaque() {
            host(|h| crate::cookies::set_by_script_in(&h.base, &text, among(&h.base).as_deref()));
        }
        Ok(UNDEFINED)
    }));
    // __csp(kind, what, nonce, by script) -> whether the page's policy allows it
    v.push(("__csp", |ctx, _, a| {
        use crate::csp::Kind;
        let (kind, what) = (str_arg(a, 0, ctx)?, str_arg(a, 1, ctx)?);
        let nonce = if a.n > 2 && !a.get(2).is_nullish() { Some(str_arg(a, 2, ctx)?) } else { None };
        let by_script = or_zero(a, 3, ctx)? != 0.0;
        let doc = or_zero(a, 4, ctx)? as usize;
        let at = |rel: &str| host(|h| h.base.join(rel.trim()).ok());
        Ok(Value::from(crate::csp::within(doc, || match kind.as_str() {
            "script-url" => at(&what).is_none_or(|u| crate::csp::allows_element(Kind::Script, &u, nonce.as_deref(), by_script)),
            "script-inline" => crate::csp::allows_inline(Kind::Script, &what, nonce.as_deref(), by_script),
            "script-attr" => crate::csp::allows_inline(Kind::ScriptAttr, &what, None, false),
            "connect" => at(&what).is_none_or(|u| crate::csp::allows(Kind::Connect, &u)),
            "media" => at(&what).is_none_or(|u| crate::csp::allows(Kind::Media, &u)),
            "eval" => crate::csp::allows_eval(),
            "guards" => crate::csp::guards_eval(),
            "on" => crate::csp::any(),
            _ => true,
        })))
    }));
    v.push(("__cspTake", |ctx, _, _| Ok(crate::csp::take_json().map_or(NULL, |t| s(&t, ctx)))));
    v.push(("__busy", |_, _, _| Ok(Value::int(if crate::apart::busy() { 2 } else { crate::loads::busy() as i32 }))));
    // __image(id) -> [state, width, height, address]: 0 no image, 1 on its way, 2 here, 3 broken
    v.push(("__image", |ctx, _, a| {
        let Some(n) = id_arg(a, 0) else { return Ok(NULL) };
        let (state, size, url) = host(|h| {
            css::set_media_viewport(h.viewport.0, h.viewport.1);
            let Some((src, density)) = crate::loads::image_source(&h.dom, n) else { return (0, (0.0, 0.0), String::new()) };
            let Ok(u) = h.base_of(n).join(&src) else { return (3, (0.0, 0.0), src) };
            let cors = crate::loads::image_cors(&h.dom, n);
            let was = h.refer_as(n);
            let got = crate::csp::within(h.dom.top(n), || crate::loads::image(h.net(), &u, density, cors));
            h.net().refer = was;
            match got {
                None => (1, (0.0, 0.0), u.into()),
                Some(Some(i)) => (2, i.natural(), u.into()),
                Some(None) => (3, (0.0, 0.0), u.into()),
            }
        });
        Ok(array([Value::int(state), Value::from(size.0.round() as f64), Value::from(size.1.round() as f64), s(&url, ctx)], ctx))
    }));
    // __cv(canvas, what, numbers...): the 2D drawing calls; see canvas.rs
    v.push(("__cv", |ctx, _, a| {
        let mut n = [0.0f64; 16];
        let count = a.n.saturating_sub(2).min(16);
        for (i, x) in n[..count].iter_mut().enumerate() {
            *x = ctx.to_num(a.get(i + 2))?;
        }
        Ok(crate::canvas::op(number(a, 0, ctx)? as u64, number(a, 1, ctx)? as u32, &n[..count]).map_or(UNDEFINED, Value::from))
    }));
    // __cvs(canvas, what, text, numbers...) -> what scripts read back, or null
    v.push(("__cvs", |ctx, _, a| {
        let text = str_arg(a, 2, ctx)?;
        let n: Vec<f64> = numbers(a, 3, ctx)?;
        let (key, code) = (number(a, 0, ctx)? as u64, number(a, 1, ctx)? as u32);
        let got = host(|h| crate::canvas::say(key, code, &text, &n, h.fonts()));
        Ok(got.map_or(NULL, |t| s(&t, ctx)))
    }));
    // __cvDraw(canvas, from a canvas?, source, numbers...): draw a picture; false if there is none
    v.push(("__cvDraw", |ctx, _, a| {
        let n: Vec<f64> = numbers(a, 3, ctx)?;
        let Some(img) = picture(a, 1, ctx)? else { return Ok(false.into()) };
        crate::canvas::draw(number(a, 0, ctx)? as u64, img, &n);
        Ok(true.into())
    }));
    // __cvPattern(canvas, stroke?, from a canvas?, source, repeat x, repeat y, matrix...)
    v.push(("__cvPattern", |ctx, _, a| {
        let n: Vec<f64> = numbers(a, 6, ctx)?;
        let Some(img) = picture(a, 2, ctx)? else { return Ok(false.into()) };
        crate::canvas::pattern(number(a, 0, ctx)? as u64, number(a, 1, ctx)? as usize, img, (ctx.truthy(a.get(4)), ctx.truthy(a.get(5))), &n);
        Ok(true.into())
    }));
    // __cvRead(canvas, x, y, w, h) -> ArrayBuffer, or null when the page may not look
    v.push(("__cvRead", |ctx, _, a| {
        let key = number(a, 0, ctx)? as u64;
        if !crate::canvas::readable(key) {
            return Ok(NULL);
        }
        let n = [number(a, 1, ctx)?, number(a, 2, ctx)?, number(a, 3, ctx)?, number(a, 4, ctx)?];
        Ok(buffer(crate::canvas::read(key, n[0] as i64, n[1] as i64, n[2] as usize, n[3] as usize), ctx))
    }));
    // __cvWrite(canvas, ArrayBuffer, w, x, y, left, top, right, bottom)
    v.push(("__cvWrite", |ctx, _, a| {
        let Some(data) = a.get(1).to_obj().and_then(|o| o.buffer()) else { return Ok(UNDEFINED) };
        let key = number(a, 0, ctx)? as u64;
        let n: Vec<i64> = numbers(a, 2, ctx)?.into_iter().map(|n| n as i64).collect();
        if let [w, x, y, left, top, right, bottom] = n[..] {
            crate::canvas::write(key, &data.bytes, w as usize, x, y, (left, top, right, bottom));
        }
        Ok(UNDEFINED)
    }));
    // __cvEncode(canvas, type, quality) -> [type, ArrayBuffer], null when there is nothing to
    // encode, false when the page may not look
    v.push(("__cvEncode", |ctx, _, a| {
        let key = number(a, 0, ctx)? as u64;
        if !crate::canvas::readable(key) {
            return Ok(false.into());
        }
        let (kind, quality) = (str_arg(a, 1, ctx)?, number(a, 2, ctx)?);
        match crate::canvas::encode(key, &kind, quality) {
            Some((kind, bytes)) if ctx.truthy(a.get(3)) => Ok(s(&format!("data:{kind};base64,{}", crate::socket::base64(&bytes)), ctx)),
            Some((kind, bytes)) => {
                let b = buffer(bytes, ctx);
                Ok(array([s(kind, ctx), b], ctx))
            }
            None => Ok(NULL),
        }
    }));
    // __cvDecode(canvas, bytes) -> [w, h]: put a picture file on a new surface
    v.push(("__cvDecode", |ctx, _, a| {
        let key = number(a, 0, ctx)?;
        let bytes = bytes_arg(a, 1, ctx)?;
        let Some(img) = std::panic::catch_unwind(|| crate::page::decode_image(&bytes)).ok().flatten() else { return Ok(NULL) };
        let (w, h) = img.natural();
        let (w, h) = (w.round(), h.round());
        crate::canvas::op(key as u64, 0, &[w as f64, h as f64]);
        crate::canvas::draw(key as u64, Rc::new(img), &[0.0, 0.0]);
        Ok(array([Value::from(w as f64), Value::from(h as f64)], ctx))
    }));
    // __fonts(what, text, more): the page's web fonts, for `FontFace` and `document.fonts`
    v.push(("__fonts", |ctx, _, a| {
        let (what, text, more) = (number(a, 0, ctx)? as u32, str_arg(a, 1, ctx)?, str_arg(a, 2, ctx)?);
        let got = host(|h| h.web_fonts(what, &text, &more));
        Ok(got.map_or(NULL, |t| s(&t, ctx)))
    }));
    // __fontData(buffer, from, length) -> an address the bytes of a font go by, or null if they are none
    v.push(("__fontData", |ctx, _, a| {
        let bytes = part(a, ctx)?.unwrap_or_default();
        let got = host(|h| {
            let fonts = h.fonts();
            fonts.given += 1;
            let name = format!("bytes:{}", fonts.given);
            fonts.remember(name.clone(), crate::webfont::unpack(bytes));
            (fonts.web_known(&name) == Some(true)).then_some(name)
        });
        Ok(got.map_or(NULL, |t| s(&t, ctx)))
    }));
    // __settleImages(): wait for every image asked for
    v.push(("__settleImages", |_, _, _| {
        crate::loads::settle_images();
        Ok(UNDEFINED)
    }));
    // __module(code, address) -> a promise for the module having run
    v.push(("__module", |ctx, _, a| {
        let (code, at) = (str_arg(a, 0, ctx)?, str_arg(a, 1, ctx)?);
        let url = Url::parse(&at).unwrap_or_else(|_| base());
        let realm = realm_arg(a, 2, ctx);
        within(realm, ctx, |vm| {
            let run = vm.load_module(url.as_str(), url.as_str(), code.encode_utf16().collect()).and_then(|m| vm.evaluate(&m));
            run.or_else(|e| {
                let p = vm.new_promise();
                vm.reject_promise(p, e);
                Ok(Value::obj(p))
            })
        })
    }));
    // __importMap(json, address, global): the import map of a frame
    v.push(("__importMap", |ctx, _, a| {
        let (json, at) = (str_arg(a, 0, ctx)?, str_arg(a, 1, ctx)?);
        let url = Url::parse(&at).unwrap_or_else(|_| base());
        let realm = realm_arg(a, 2, ctx);
        let loader = ctx.own.as_ref().and_then(|o| o.downcast_ref::<Rc<crate::modules::Loader>>()).cloned();
        if let Some(Err(e)) = loader.map(|l| l.import_map(realm, &json, &url)) {
            return ctx.syntax_err(&e);
        }
        Ok(UNDEFINED)
    }));
    // __world() -> the global object of a new world, with language built-ins of its own
    v.push(("__world", |ctx, _, _| {
        Ok(Value::obj(ctx.new_realm().global))
    }));
    // __runIn(global, code, address): run a script in a frame's world
    v.push(("__runIn", |ctx, _, a| {
        let (code, at) = (str_arg(a, 1, ctx)?, str_arg(a, 2, ctx)?);
        let realm = realm_arg(a, 0, ctx);
        within(realm, ctx, |vm| vm.eval(&code, &at))
    }));
    // __dropDoc(id): a frame has gone, or shows something else
    v.push(("__dropDoc", |_, _, a| {
        if let Some(n) = id_arg(a, 0) {
            host(|h| {
                h.changed_in(n);
                h.forget_doc(n);
                h.engines.remove(&n);
                h.dom.addresses.remove(&n);
                h.dom.scrolls.remove(&n);
                h.dom.aims.remove(&n);
                h.dom.frames.remove(&n);
            });
            crate::service::drop_frame(n);
        }
        Ok(UNDEFINED)
    }));
    // __urlParse(href, base) -> [href, protocol, username, password, hostname, port, pathname, search, hash, origin] or null
    v.push(("__urlParse", |ctx, _, a| {
        let href = str_arg(a, 0, ctx)?;
        let base = match a.get(1) {
            v if !v.is_nullish() => match Url::parse(ctx.to_text(v)?.trim()) {
                Ok(b) => Some(b),
                Err(_) => return Ok(NULL),
            },
            _ => None,
        };
        let parsed = match &base {
            Some(b) => b.join(href.trim()),
            None => Url::parse(href.trim()),
        };
        let Ok(u) = parsed else { return Ok(NULL) };
        let origin = u.origin().ascii_serialization();
        let parts = [
            u.as_str().to_string(),
            format!("{}:", u.scheme()),
            u.username().to_string(),
            u.password().unwrap_or("").to_string(),
            u.host_str().unwrap_or("").to_string(),
            u.port().map(|p| p.to_string()).unwrap_or_default(),
            u.path().to_string(),
            u.query().filter(|q| !q.is_empty()).map(|q| format!("?{q}")).unwrap_or_default(),
            u.fragment().filter(|f| !f.is_empty()).map(|f| format!("#{f}")).unwrap_or_default(),
            origin,
        ];
        Ok(texts(&parts, ctx))
    }));
    // __media(query) -> whether a media query list matches the window
    v.push(("__media", |ctx, _, a| {
        let query = str_arg(a, 0, ctx)?;
        // The window as it is now, not as it was when the page was last laid out.
        host(|h| css::set_media_viewport(h.viewport.0, h.viewport.1));
        Ok(Value::from(css::media_attr_matches(&query)))
    }));
    // __cssSupports(condition) -> whether an @supports condition holds
    v.push(("__cssSupports", |ctx, _, a| {
        let text = str_arg(a, 0, ctx)?;
        // A bare declaration will do as well.
        Ok(Value::from(crate::cssx::supports(&css::tokenize(&text)) || crate::cssx::supports(&css::tokenize(&format!("({text})")))))
    }));
    // __cssExpand(property, value) -> [longhand, text, ...] for a shorthand that can be taken apart, else null
    v.push(("__cssExpand", |ctx, _, a| {
        let (name, value) = (str_arg(a, 0, ctx)?, str_arg(a, 1, ctx)?);
        Ok(match crate::cssx::expand_shorthand(&name, &css::tokenize(&value)) {
            Some(parts) => texts(&parts.into_iter().flat_map(|(n, v)| [n.to_string(), v]).collect::<Vec<_>>(), ctx),
            None => NULL,
        })
    }));
    // __cssGrid(property, value...) -> the value of a grid property in the usual words, or null; of a
    // shorthand, given the values of its longhands, the one that says as much
    v.push(("__cssGrid", |ctx, _, a| {
        let name = str_arg(a, 0, ctx)?;
        let values = (1..a.n).map(|i| str_arg(a, i, ctx)).collect::<Result<Vec<_>, _>>()?;
        let said = if let [value] = &values[..] {
            let toks = css::tokenize(value);
            let toks = crate::cssx::simplify(&toks).unwrap_or(toks);
            crate::gridcss::written(&name, &toks.iter().filter(|t| !matches!(t, css::Tok::Ws)).collect::<Vec<_>>())
        } else {
            crate::gridcss::together(&name, &values)
        };
        Ok(match said {
            Some(s) => ctx.str(&s),
            None => NULL,
        })
    }));
    // __random(n) -> n random bytes as a byte string
    v.push(("__random", |ctx, _, a| {
        let n = or_zero(a, 0, ctx)?.clamp(0.0, 65536.0) as usize;
        let mut buf = vec![0u8; n];
        if ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut buf).is_err() {
            return ctx.type_err("no source of randomness");
        }
        Ok(byte_string(&buf, ctx))
    }));
    // __digest(algorithm, bytes) -> the hash as a byte string, or null for an unknown algorithm
    v.push(("__digest", |ctx, _, a| {
        let name = str_arg(a, 0, ctx)?.to_ascii_uppercase();
        let data = bytes_arg(a, 1, ctx)?;
        let alg = match name.as_str() {
            "SHA-1" => &ring::digest::SHA1_FOR_LEGACY_USE_ONLY,
            "SHA-256" => &ring::digest::SHA256,
            "SHA-384" => &ring::digest::SHA384,
            "SHA-512" => &ring::digest::SHA512,
            _ => return Ok(NULL),
        };
        Ok(byte_string(ring::digest::digest(alg, &data).as_ref(), ctx))
    }));
    // __utf8(text) -> its bytes in UTF-8 as an ArrayBuffer
    v.push(("__utf8", |ctx, _, a| {
        let text = str_arg(a, 0, ctx)?;
        Ok(buffer(text.into_bytes(), ctx))
    }));
    // __fromUtf8(ArrayBuffer, from, length, fatal) -> the text of UTF-8 bytes, or null if they are none
    v.push(("__fromUtf8", |ctx, _, a| {
        let Some(data) = part(a, ctx)? else { return Ok(NULL) };
        Ok(match std::str::from_utf8(&data) {
            Ok(t) => s(t, ctx),
            Err(_) if ctx.truthy(a.get(3)) => NULL,
            Err(_) => s(&String::from_utf8_lossy(&data), ctx),
        })
    }));
    // __bytes(byte string) -> ArrayBuffer; __byteString(ArrayBuffer, from, length) -> byte string
    v.push(("__bytes", |ctx, _, a| {
        let b = bytes_arg(a, 0, ctx)?;
        Ok(buffer(b, ctx))
    }));
    // __intact(buffer, from, length, what an integrity attribute says) -> are the bytes what it asks for?
    v.push(("__intact", |ctx, _, a| {
        let wanted = str_arg(a, 3, ctx)?;
        Ok(Value::from(part(a, ctx)?.is_some_and(|b| crate::net::intact(&wanted, &b))))
    }));
    v.push(("__byteString", |ctx, _, a| Ok(match part(a, ctx)? {
        Some(b) => byte_string(&b, ctx),
        None => NULL,
    })));
    // __base64(byte string) and back: null for what cannot be turned
    v.push(("__base64", |ctx, _, a| {
        let text = ctx.to_str(a.get(0))?.chars();
        let units = text.units();
        if units.iter().any(|&u| u > 255) {
            return Ok(NULL);
        }
        Ok(s(&crate::socket::base64(&units.iter().map(|&u| u as u8).collect::<Vec<_>>()), ctx))
    }));
    v.push(("__unbase64", |ctx, _, a| {
        let text: Vec<u8> = str_arg(a, 0, ctx)?.bytes().filter(|b| !matches!(b, b'\t' | b'\n' | b'\x0c' | b'\r' | b' ')).collect();
        let mut text = &text[..];
        if text.len() % 4 == 0 {
            text = text.strip_suffix(b"==").or(text.strip_suffix(b"=")).unwrap_or(text);
        }
        if text.len() % 4 == 1 || !text.iter().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/')) {
            return Ok(NULL);
        }
        let out = crate::net::base64_decode(std::str::from_utf8(text).unwrap_or(""));
        Ok(byte_string(&out, ctx))
    }));
    // __holds(a, b) -> is b, or something it is in, a? (within one tree)
    v.push(("__holds", |_, _, a| {
        let (Some(top), Some(n)) = (id_arg(a, 0), id_arg(a, 1)) else { return Ok(Value::from(false)) };
        Ok(Value::from(host(|h| std::iter::successors(Some(n), |&n| h.dom.nodes[n].parent).any(|n| n == top))))
    }));
    // __pack(ArrayBuffer, from, length, format, back) -> bytes made smaller or, with `back`, larger
    // again, as an ArrayBuffer; null for those that are not of the format
    v.push(("__pack", |ctx, _, a| {
        let Some(data) = part(a, ctx)? else { return Ok(NULL) };
        let (format, back) = (str_arg(a, 3, ctx)?, ctx.truthy(a.get(4)));
        Ok(pack(&data, &format, back).map_or(NULL, |b| buffer(b, ctx)))
    }));
    // __swish(json) -> json: what the browser's own pages about places ask of it; any other page gets "{}"
    v.push(("__swish", |ctx, _, a| {
        let ask = str_arg(a, 0, ctx)?;
        Ok(s(&host(|h| crate::places::pages::ask(&h.base, &ask)), ctx))
    }));
    // __storeGet() -> the JSON text this origin saved with localStorage; __storeSet(json)
    v.push(("__storeGet", |ctx, _, _| Ok(s(&host(|h| stored(&h.base)), ctx))));
    v.push(("__storeSet", |ctx, _, a| {
        let json = str_arg(a, 0, ctx)?;
        host(|h| store(&h.base, json));
        Ok(UNDEFINED)
    }));
    // __setUrl(url): the document's address changed without a load (history.pushState, a fragment change)
    v.push(("__setUrl", |ctx, _, a| {
        let to = str_arg(a, 0, ctx)?;
        Ok(Value::from(host(|h| match h.base.join(to.trim()) {
            // Never to another site, nor (from a page that is of none, as `data:` is) to one of the browser's own pages.
            Ok(u) if u.origin() == h.base.origin() || (u.scheme() == h.base.scheme() && (u.scheme() == "file" || u.path() == h.base.path())) => {
                h.base = u.clone();
                h.url_change = Some(u);
                true
            }
            _ => false,
        })))
    }));
    // __entry(how, by, state, by hand): the scripts made a place in the list of places (0), changed the one
    // they are at (1), went to another (2), or have no such place to go to (3)
    v.push(("__entry", |ctx, _, a| {
        let (how, by) = (or_zero(a, 0, ctx)? as i32, or_zero(a, 1, ctx)? as i32);
        let state = str_arg(a, 2, ctx)?;
        let manual = or_zero(a, 3, ctx)? != 0.0;
        host(|h| crate::trail::moved(how, by, Some(state).filter(|s| !s.is_empty()), &h.base, manual));
        Ok(UNDEFINED)
    }));
    // __dialog(kind, message, what the field holds, does a frame ask?) -> undefined if there is nobody to ask,
    // false if the user turns it down, otherwise what is in the field
    v.push(("__dialog", |ctx, _, a| {
        use crate::dialogs::{Kind, Said};
        let kind = match str_arg(a, 0, ctx)?.as_str() {
            "alert" => Kind::Alert,
            "confirm" => Kind::Confirm,
            _ => Kind::Prompt,
        };
        let (message, value) = (str_arg(a, 1, ctx)?, str_arg(a, 2, ctx)?);
        let from = host(|h| h.base.clone());
        Ok(match crate::dialogs::ask(kind, from, ctx.truthy(a.get(3)), &message, &value) {
            Said::Nobody => UNDEFINED,
            Said::No => Value::from(false),
            Said::Yes(text) => s(&text, ctx),
            Said::Left => {
                ctx.stopping = true;
                return ctx.range_err("Script stopped: its page is left");
            }
        })
    }));
    // __historyGo(delta): ask the window to move through its own history
    v.push(("__historyGo", |ctx, _, a| {
        let d = or_zero(a, 0, ctx)? as i32;
        host(|h| h.history_go = Some(d));
        Ok(UNDEFINED)
    }));
    v
}

impl Js {
    pub fn new() -> Js {
        let console = CONSOLE.load(std::sync::atomic::Ordering::Relaxed);
        let loader = Rc::new(crate::modules::Loader::default());
        let mut ctx = Vm::new();
        ctx.host = Box::new(crate::modules::Names(loader.clone()));
        ctx.own = Some(Box::new(loader.clone()));
        // A page that never stops looping must not hang the browser.
        let begun = Rc::new(Cell::new(Instant::now()));
        let since = begun.clone();
        ctx.interrupt = Some(Box::new(move || {
            let began = since.get();
            crate::dialogs::may_run(began, PATIENCE.load(std::sync::atomic::Ordering::Relaxed)) && !crate::halt::outrun(crate::dialogs::awake(began))
        }));
        let global = ctx.realm.global;
        let profile = std::env::var_os("BROWSER_TRACE").is_some();
        for (name, f) in natives() {
            if !profile {
                ctx.method_on(global, name, 0, f);
                continue;
            }
            // Time what the page's scripts spend inside the browser, by entry point.
            let timed = ctx.host_function(name, 0, Rc::new(move |vm, this, args| {
                vm.sample();
                let t = Instant::now();
                let r = f(vm, this, args);
                let spent = t.elapsed().as_secs_f64();
                PROFILE.with(|p| {
                    let mut p = p.borrow_mut();
                    let slot = p.entry(name).or_insert((0, 0.0));
                    slot.0 += 1;
                    slot.1 += spent;
                });
                r
            }));
            ctx.put_name(global, name, Value::obj(timed), HIDDEN);
        }
        if profile {
            let s = Box::<brio::vm::Sampler>::default();
            let due = std::sync::Arc::downgrade(&s.due);
            std::thread::spawn(move || {
                while let Some(d) = due.upgrade() {
                    d.store(true, std::sync::atomic::Ordering::Relaxed);
                    drop(d);
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            });
            ctx.sampler = Some(s);
        }
        Js { ctx, prelude: Vec::new(), internals: None, stop: None, begun, loader, console, start: Instant::now(), kept: Default::default(), images: Default::default(), outer: false, linked: HashMap::default(), engines: HashMap::default(), nav: None, keeps: Vec::new(), parts: Vec::new(), scroll_to: None, url_change: None, history_go: None, resized: Vec::new(), rooms: HashMap::default() }
    }

    /// Print where scripts spent their time: the functions they were in, and how they got there.
    pub fn print_samples(&self) {
        let Some(s) = &self.ctx.sampler else { return };
        let total: u32 = s.seen.values().sum();
        let mut inner: HashMap<&str, u32> = HashMap::default();
        for (at, n) in &s.seen {
            *inner.entry(at.split(" < ").next().unwrap_or("")).or_insert(0) += n;
        }
        eprintln!("[trace] {total} samples of scripts");
        let mut rows: Vec<_> = inner.into_iter().collect();
        rows.sort_by(|a, b| b.1.cmp(&a.1));
        for (at, n) in rows.iter().take(25) {
            eprintln!("[trace]   {n:>6}  {at}");
        }
        let mut rows: Vec<_> = s.seen.iter().collect();
        rows.sort_by(|a, b| b.1.cmp(a.1));
        for (at, n) in rows.iter().take(12) {
            eprintln!("[trace]   {n:>6}  {at}");
        }
    }

    /// Run `f` with the DOM made available to scripts. Returns `f`'s result and whether the DOM changed.
    pub fn enter<R>(&mut self, dom: &mut Dom, net: &mut Net, fonts: &mut crate::font::Fonts, base: &Url, viewport: (f32, f32), f: impl FnOnce(&mut Js) -> R) -> (R, bool) {
        // What is known of the documents in frames holds until a script changes them. The page itself
        // may have changed in other ways since.
        let mut kept = std::mem::take(&mut self.kept);
        kept.styles.remove(&Dom::ROOT);
        kept.layouts.remove(&Dom::ROOT);
        kept.complete.remove(&Dom::ROOT);
        kept.scoped.remove(&Dom::ROOT);
        let state = Host {
            parsed: dom.nodes.len(),
            cut: false,
            dom: std::mem::replace(dom, Dom::new()),
            net,
            fonts,
            layouts: kept.layouts,
            base: base.clone(),
            viewport,
            console: self.console,
            dirty: false,
            outer: false,
            start: self.start,
            styles: kept.styles,
            engines: std::mem::take(&mut self.engines),
            complete: kept.complete,
            scoped: kept.scoped,
            sizes: kept.sizes,
            images: self.images.clone(),
            came: kept.came,
            linked: std::mem::take(&mut self.linked),
            nav: None,
            keeps: Vec::new(),
            scroll_to: None,
            window: kept.window,
            parts: Vec::new(),
            url_change: None,
            history_go: None,
        };
        HOST.with(|h| *h.borrow_mut() = Some(state));
        let out = f(self);
        let state = HOST.with(|h| h.borrow_mut().take()).expect("script host vanished");
        *dom = state.dom;
        self.kept = Kept { styles: state.styles, layouts: state.layouts, complete: state.complete, scoped: state.scoped, sizes: state.sizes, came: state.came, window: state.window };
        self.outer = state.outer;
        self.linked = state.linked;
        self.engines = state.engines;
        if state.nav.is_some() {
            self.nav = state.nav;
        }
        self.keeps.extend(state.keeps);
        self.parts.extend(state.parts);
        if state.scroll_to.is_some() {
            self.scroll_to = state.scroll_to;
        }
        if state.url_change.is_some() {
            self.url_change = state.url_change;
        }
        if state.history_go.is_some() {
            self.history_go = state.history_go;
        }
        (out, state.dirty)
    }

    /// The user scrolled something in the document of a frame.
    pub fn forget_layout(&mut self, doc: NodeId) {
        self.kept.layouts.remove(&doc);
    }

    /// Fonts have come: what is asked of the layout is worked out again.
    pub fn relayout(&mut self) {
        self.kept.layouts.clear();
    }

    /// The user would have pages in other colours: what was chosen by that is chosen again.
    pub fn relight(&mut self) {
        self.kept = Default::default();
        self.engines.clear();
        self.linked.clear();
    }

    /// The page's pictures have come in, or are others than before.
    pub fn set_images(&mut self, images: Rc<HashMap<NodeId, Rc<crate::layout::Image>>>) {
        let same = self.images.len() == images.len() && images.iter().all(|(n, i)| self.images.get(n).is_some_and(|o| Rc::ptr_eq(o, i)));
        if !same {
            self.kept.layouts.clear();
        }
        self.images = images;
    }

    /// The documents in the frames of a page laid out as `top`, as they are to be shown, by frame
    /// element. Must be called inside `enter`.
    pub fn frames(&mut self, top: &crate::layout::LBox) -> HashMap<NodeId, crate::frames::Shown> {
        let mut out = HashMap::default();
        let mut rooms = HashMap::default();
        host(|h| {
            let docs: HashMap<NodeId, NodeId> = h.dom.frames.iter().map(|(d, f)| (*f, *d)).collect();
            let mut todo = Vec::new();
            crate::frames::holes(top, &docs, &mut todo);
            while let Some((el, doc, size)) = todo.pop() {
                if h.viewport_of(doc) != size {
                    h.forget_doc(doc);
                }
                h.sizes.insert(doc, size);
                rooms.insert(doc, size);
                let first = h.dom.nodes[doc].children.iter().copied().find(|&c| h.dom.element(c).is_some());
                let Some(first) = first else { continue };
                h.rect_of(first);
                let (Some(Some(root)), Some(tree)) = (h.layouts.get(&doc).cloned(), h.styles.get(&doc)) else { continue };
                crate::frames::holes(&root, &docs, &mut todo);
                let base = h.base_of(doc);
                out.insert(el, crate::frames::Shown::new(&h.dom, doc, root, tree, size, base));
            }
        });
        let was = self.resized.len();
        self.resized.extend(rooms.iter().filter(|(doc, size)| self.rooms.get(doc).is_some_and(|old| old != *size)).map(|r| *r.0));
        self.rooms = rooms;
        if self.resized.len() > was {
            crate::loads::waker()();
        }
        out
    }

    /// What is pointed at, pressed or has the focus in the document of a frame is another than before.
    /// Answers whether that shows.
    pub fn restyle_states(&mut self, dom: &Dom, doc: NodeId, nodes: &[NodeId]) -> bool {
        let (Some(engine), Some(tree)) = (self.engines.get_mut(&doc), self.kept.styles.get_mut(&doc)) else { return false };
        if tree.styles.len() != dom.nodes.len() || !self.kept.complete.contains(&doc) {
            return false;
        }
        let size = self.kept.sizes.get(&doc).copied();
        if let Some(s) = size {
            crate::css::set_media_viewport(s.0, s.1);
        }
        let any = engine.state_changed(dom, tree, nodes);
        if any {
            self.kept.layouts.remove(&doc);
        }
        any
    }

    /// Work with the styles of a document in a frame. Must be called inside `enter`.
    pub fn styled<R>(&mut self, doc: NodeId, f: impl FnOnce(&Dom, &StyleTree, &mut crate::font::Fonts) -> R) -> Option<R> {
        host(|h| {
            h.style_all(doc)?;
            // SAFETY: the pointer is set by `Js::enter`, which holds the unique borrow for the whole call.
            Some(f(&h.dom, h.styles.get(&doc)?, unsafe { &mut *h.fonts }))
        })
    }

    /// Install the DOM API. Must be called inside `enter`, once.
    pub fn boot(&mut self) {
        self.read_prelude();
        for p in std::mem::take(&mut self.prelude) {
            self.begun.set(Instant::now());
            if let Err(e) = self.ctx.run_script(p) {
                self.uncaught("the platform", e);
            }
            self.jobs();
        }
        // What the platform's scripts leave for this file to call is not for pages: with it they could
        // pass off as the user's what they do themselves.
        // The browser's own pages keep the one they ask about places with.
        if !host(|h| h.base.scheme() == "about") || crate::apart::framed() {
            if let Err(e) = self.ctx.eval("delete globalThis.__swish", "the platform") {
                self.uncaught("the platform", e);
            }
        }
        let take = "(() => { const own = { __proto__: null }; for (const k of Object.getOwnPropertyNames(globalThis)) if (k.startsWith('__') && k !== '__swish') { own[k] = globalThis[k]; delete globalThis[k]; } return own; })()";
        match self.ctx.eval(take, "the platform") {
            Ok(own) => self.internals = Some(self.ctx.keep(own)),
            Err(e) => self.uncaught("the platform", e),
        }
    }

    fn read_prelude(&mut self) {
        if !self.prelude.is_empty() {
            return;
        }
        for (name, text) in PRELUDE {
            let how = brio::parser::Options { module: false, strict: false, outer: None, eval: false };
            match self.ctx.parse(text.encode_utf16().collect(), name, how) {
                Ok(p) => self.prelude.push(p),
                Err(e) => self.uncaught(name, e),
            }
        }
    }

    /// One that was made ready, or a new one.
    pub fn next() -> Js {
        let mut js = READY.with(|r| r.borrow_mut().take()).unwrap_or_else(Js::new);
        js.start = Instant::now();
        bonds::new_page();
        js
    }

    /// Scripts here run for as long as they like, until this is set.
    pub fn stop_when(&mut self, stop: std::sync::Arc<std::sync::atomic::AtomicBool>) {
        self.stop = Some(stop.clone());
        self.ctx.interrupt = Some(Box::new(move || !stop.load(std::sync::atomic::Ordering::Relaxed)));
    }

    /// Set up as a worker instead of a page, and run its script. Must be called inside `enter`.
    pub fn be_worker(&mut self, name: &str, url: &str, code: &str, module: bool) {
        self.boot();
        let (name, at) = (self.s(name), self.s(url));
        self.call("__beWorker", &[name, at]);
        self.call("__goLive", &[]);
        if module {
            let (code, at) = (self.s(code), self.s(url));
            self.call("__runModule", &[NULL, code, at]);
        } else {
            self.exec(code, url);
        }
    }

    /// Set up as a service worker instead of a page, and run its script. Must be called inside `enter`.
    pub fn be_service(&mut self, url: &str, code: &str, module: bool) {
        self.boot();
        let at = self.s(url);
        self.call("__beService", &[at]);
        if crate::csp::any() {
            self.csp_on();
        }
        self.call("__goLive", &[]);
        let (code, at) = (self.s(code), self.s(url));
        // It comes with a file that only service workers read, before any code of theirs.
        let global = self.ctx.realm.global;
        if let Ok(run) = self.ctx.get_name(global, "__runService") {
            if let Err(e) = self.ctx.call(run, UNDEFINED, &[code, at, Value::from(module)]) {
                self.uncaught("the platform", e);
            }
        }
    }

    pub fn exec(&mut self, src: &str, name: &str) {
        self.exec_for(src, name, false);
    }

    /// The same. Answers what it comes to if that is wanted and is a string.
    pub fn exec_for(&mut self, src: &str, name: &str, want: bool) -> Option<String> {
        self.begun.set(Instant::now());
        let _timed = crate::devtools::Timed::new("Scripts", name);
        let out = self.ctx.eval(src, name);
        let said = out.as_ref().ok().filter(|v| want && v.is_str()).and_then(|&v| self.ctx.to_text(v).ok());
        if let Err(e) = out {
            self.ctx.stopping = false;
            if self.stopped() {
                return None;
            }
            // The page hears of it first, and has it shown if it does nothing about it.
            let e = self.ctx.keep(e);
            let told = self.function("__uncaught").map(|f| {
                let e = self.ctx.kept(e);
                self.ctx.call(f, UNDEFINED, &[UNDEFINED, e]).is_ok()
            });
            if told != Some(true) {
                let e = self.ctx.kept(e);
                self.uncaught(name, e);
            }
            self.ctx.release(e);
        }
        self.jobs();
        said
    }

    /// Do what promises have left to do, and tell of what went wrong unseen.
    fn jobs(&mut self) {
        loop {
            self.ctx.run_jobs();
            self.ctx.stopping = false;
            let lost = std::mem::take(&mut self.ctx.uncaught);
            if lost.is_empty() || self.stopped() {
                break;
            }
            for (promise, e) in lost {
                let handles = [self.ctx.keep(promise), self.ctx.keep(e)];
                let told = self.function("__uncaught").and_then(|f| self.ctx.call(f, UNDEFINED, &[promise, e]).ok());
                if told.is_none() {
                    self.uncaught("job", e);
                }
                for h in handles {
                    self.ctx.release(h);
                }
            }
        }
    }

    /// The worker is to end, or the page is being left: what scripts have to say matters no more.
    fn stopped(&self) -> bool {
        crate::dialogs::left() || self.stop.as_ref().is_some_and(|s| s.load(std::sync::atomic::Ordering::Relaxed))
    }

    fn uncaught(&mut self, origin: &str, e: Value) {
        self.ctx.stopping = false;
        if !self.stopped() {
            let text = self.ctx.describe(e);
            self.report(origin, &text);
        }
    }

    fn report(&self, origin: &str, msg: &str) {
        if self.console {
            eprintln!("[js error] {origin}: {msg}");
        }
        crate::devtools::log("error", format!("{origin}: {msg}"), String::new);
    }

    /// Text as a value to call a function with.
    fn s(&mut self, text: &str) -> Value {
        self.ctx.str(text)
    }

    /// One of the functions that the platform's scripts have for this file.
    fn function(&mut self, name: &str) -> Option<Value> {
        let own = self.ctx.kept(self.internals?).to_obj()?;
        self.ctx.get_name(own, name).ok().filter(|f| f.is_callable())
    }

    /// Call one of the functions of the platform's scripts.
    pub fn call(&mut self, name: &str, args: &[Value]) -> Value {
        self.begun.set(Instant::now());
        let _timed = crate::devtools::Timed::new("Scripts", "");
        let Some(f) = self.function(name) else { return UNDEFINED };
        let out = self.ctx.call(f, UNDEFINED, args).unwrap_or_else(|e| {
            self.uncaught(name, e);
            UNDEFINED
        });
        // The jobs may well collect garbage, of which this is no part.
        let handle = self.ctx.keep(out);
        self.jobs();
        self.ctx.release(handle);
        out
    }

    /// Run a script from the page's markup, and tell its element how that went.
    pub fn run_page_script(&mut self, script: &crate::page::PageScript) {
        use crate::page::ScriptKind;
        let node = Value::from(script.node as f64);
        let Some(code) = &script.code else {
            self.report(script.url.as_str(), "could not be fetched");
            self.call("__scriptDone", &[node, Value::from(false)]);
            return;
        };
        match script.kind {
            ScriptKind::ImportMap => {
                let base = base();
                if let Err(e) = self.loader.import_map(self.ctx.realm, code, &base) {
                    self.report("import map", &e);
                }
            }
            ScriptKind::Module => {
                let (code, at) = (self.s(code), self.s(script.url.as_str()));
                self.call("__runModule", &[node, code, at]);
            }
            ScriptKind::Classic => {
                self.call("__setCurrentScript", &[node]);
                self.exec(code, if script.external { script.url.as_str() } else { "inline script" });
                self.call("__setCurrentScript", &[NULL]);
                if script.external {
                    self.call("__scriptDone", &[node, Value::from(true)]);
                }
            }
        }
    }

    /// Has a script stopped the load of the page? Must be called inside `enter`.
    pub fn cut(&self) -> bool {
        host(|h| h.cut)
    }

    /// The load of the page was stopped: its scripts hear of what does not come. `read` says that
    /// its markup was read to the end, as far as they know.
    pub fn stopped_loading(&mut self, read: bool) {
        self.call("__stopped", &[Value::from(read)]);
    }

    /// The document has been read to its end: what waited for that runs next.
    pub fn document_read(&mut self) {
        self.call("__documentRead", &[]);
    }

    /// Run an extension's content script for this page.
    /// Start an extension's content scripts for this page: the `document_start` part runs now, the
    /// rest when `content_scripts_end` is called.
    pub fn content_script(&mut self, inj: &crate::ext::Injection) {
        if !(inj.js_start.is_empty() && inj.js_end.is_empty()) {
            let e = &inj.ext;
            let args = [&e.id, &e.manifest, &e.messages, &inj.js_start, &inj.js_end, &e.name].map(|t| self.s(t));
            self.call("__content", &args);
        }
    }

    pub fn content_scripts_end(&mut self) {
        self.call("__contentEnd", &[]);
    }

    /// Fire DOMContentLoaded and load, then switch timers to the real clock: the page stays alive
    /// and `pump` runs whatever has come due.
    /// The page has a content security policy: its scripts are held to it and told of what it refuses.
    pub fn csp_on(&mut self) {
        self.call("__cspOn", &[]);
    }

    pub fn go_live(&mut self) {
        self.call("__fireLoad", &[]);
        self.call("__goLive", &[]);
    }

    /// Run the timers that are due, for at most a few milliseconds. Returns how long until the
    /// next one, in ms, or None when no timer is waiting.
    pub fn pump(&mut self) -> Option<f64> {
        for doc in std::mem::take(&mut self.resized) {
            self.input("resize", Some(doc), 0.0, 0.0, "", 0);
        }
        Some(self.call("__pump", &[])).filter(|v| v.is_num()).map(|v| v.as_num()).filter(|d| *d >= 0.0)
    }

    /// Deliver an input event to a node. Returns false when the page cancelled the default action.
    pub fn input(&mut self, kind: &str, node: Option<NodeId>, x: f32, y: f32, detail: &str, mods: u32) -> bool {
        // What the user does lets a page in a frame send the page around it elsewhere, for a moment.
        if matches!(kind, "mousedown" | "mouseup" | "click" | "keydown" | "otherdown") {
            crate::apart::acted();
            crate::audio::acted();
            crate::clip::acted();
            crate::apart::tell_acted();
        }
        if (kind, node) == ("scroll", None) {
            host(|h| h.window = y);
        }
        let (kind, detail) = (self.s(kind), self.s(detail));
        let go = self.call("__input", &[kind, opt_id(node), Value::from(x as f64), Value::from(y as f64), detail, Value::from(mods)]);
        self.ctx.truthy(go)
    }

    /// Tell scripts of a message from the page around this one. Where time does not pass by itself,
    /// what comes of it is done at once. Must be called inside `enter`.
    pub fn hear(&mut self, data: &crate::workers::Message, origin: &str, from: &crate::apart::ways::Way, live: bool) {
        let items: Vec<Value> = data.1.iter().map(|b| buffer(b.clone(), &mut self.ctx)).collect();
        let buffers = array(items, &mut self.ctx);
        let (text, origin, from) = (self.s(&data.0), self.s(origin), self.s(&reach::written(from)));
        self.call("__farMessage", &[text, buffers, origin, from]);
        let t = Instant::now();
        while !live && t.elapsed().as_secs() < 5 && self.call("__tick", &[]).is_num() {}
    }

    /// Go so many places back or on among those the document made.
    /// To a place that the page around this one knows of.
    pub fn to_place(&mut self, by: i32, url: &str, state: &str) {
        let (url, state) = (self.s(url), self.s(state));
        self.call("__place", &[Value::from(by as f64), url, state]);
    }

    /// To another part of the page.
    pub fn to_part(&mut self, url: &Url) {
        let to = self.s(url.as_str());
        self.call("__part", &[to]);
    }

    pub fn hop(&mut self, by: i32) {
        self.call("__hop", &[Value::from(by as f64)]);
    }

    /// Fire DOMContentLoaded and load, then run timers in virtual time until
    /// the queue is empty or the budget runs out.
    pub fn settle(&mut self, wall_ms: f64) {
        self.call("__fireLoad", &[]);
        // With an expression to evaluate, everything the page does may matter. For a picture it is
        // enough that nothing has changed for a while, whatever scripts go on polling.
        let framed = crate::apart::framed();
        let thorough = !framed && EVAL.lock().is_ok_and(|e| e.is_some());
        let wall_ms = if thorough { wall_ms } else { wall_ms.min(10000.0) };
        let t = Instant::now();
        let mut changed = host(|h| std::mem::take(&mut h.dirty));
        let mut last = 0.0;
        while t.elapsed().as_secs_f64() * 1000.0 < wall_ms {
            let step = Instant::now();
            let now = self.call("__tick", &[]);
            if !now.is_num() {
                break;
            }
            let now = now.as_num();
            if step.elapsed().as_millis() > 200 && std::env::var_os("BROWSER_TRACE").is_some() {
                let last_step = self.call("__lastStep", &[]);
                let last_step = self.ctx.describe(last_step);
                eprintln!("[trace] a step of {} ms at {now:.0}, {:.0} ms after load: {}", step.elapsed().as_millis(), t.elapsed().as_secs_f64() * 1000.0, last_step);
            }
            if host(|h| std::mem::take(&mut h.dirty)) {
                changed = true;
                last = now;
            } else if !thorough && now - last > 3000.0 {
                break;
            }
        }
        host(|h| h.dirty |= changed);
        // What was asked on the command line is asked of the page itself, not of a page in a frame of it.
        if let Some(code) = EVAL.lock().ok().filter(|_| !framed).and_then(|mut e| e.take()) {
            println!("{}", self.ask(&code));
        }
    }

    /// What an expression comes to as the console shows it, or what went wrong working it out.
    pub fn inspect(&mut self, code: &str) -> Result<String, String> {
        self.look(code, false)
    }

    /// The same of a function that is given the developer tools' end in the page.
    pub fn ask_tools(&mut self, code: &str) -> Result<String, String> {
        self.look(code, true)
    }

    fn look(&mut self, code: &str, tools: bool) -> Result<String, String> {
        self.begun.set(Instant::now());
        let mut out = self.ctx.eval(code, "console");
        if tools {
            let end = self.function("__dev").ok_or("no tools in this page")?;
            out = out.and_then(|f| self.ctx.call(f, UNDEFINED, &[end]));
        }
        let out = match out {
            Ok(v) => {
                let handle = self.ctx.keep(v);
                let shown = self.function("__inspect").and_then(|f| self.ctx.call(f, UNDEFINED, &[v]).ok()).unwrap_or(v);
                self.ctx.release(handle);
                Ok(self.ctx.to_text(shown).unwrap_or_default())
            }
            Err(e) => {
                self.ctx.stopping = false;
                Err(self.ctx.describe(e))
            }
        };
        self.jobs();
        out
    }

    /// The value of an expression, as text.
    pub fn ask(&mut self, code: &str) -> String {
        self.begun.set(Instant::now());
        match self.ctx.eval(code, "eval") {
            Ok(v) => self.ctx.to_text(v).unwrap_or_default(),
            Err(e) => format!("eval error: {}", self.ctx.describe(e)),
        }
    }
}

#[cfg(test)]
mod markup_tests {
    #[test]
    fn scripts_in_markup_set_as_text_do_not_run() {
        // HTML: the fragment parser marks its scripts "already started", as does a parser without
        // scripting (DOMParser); they stay so wherever they are moved. Scripts made as elements, and
        // those cloned out of a template, run when they are put in the page.
        let html = "<!DOCTYPE html><body><div id=d></div><div id=e></div><template id=t><script>document.body.setAttribute('template', 'ran')</script></template><script>\n\
            const note = (k) => \"<script>document.body.setAttribute('\" + k + \"', 'ran')<\\/script>\";\n\
            const d = document.getElementById('d');\n\
            d.innerHTML = '<p>x</p>' + note('inner');\n\
            d.insertAdjacentHTML('beforeend', note('adjacent'));\n\
            document.getElementById('e').outerHTML = '<section>' + note('outer') + '</section>';\n\
            const moved = d.querySelector('script'); document.body.appendChild(moved);\n\
            const read = new DOMParser().parseFromString(note('parsed'), 'text/html'); document.body.appendChild(document.adoptNode(read.querySelector('script')));\n\
            document.body.appendChild(document.getElementById('t').content.cloneNode(true));\n\
            const s = document.createElement('script'); s.textContent = \"document.body.setAttribute('made', 'ran')\"; document.body.appendChild(s);\n\
            document.body.setAttribute('kept', String(document.querySelectorAll('script').length));\n</script>";
        let mut fonts = crate::font::Fonts::new();
        let mut net = crate::net::Net::default();
        let page = crate::page::Page::from_html(&url::Url::parse("about:blank").unwrap(), html, &mut net, &mut fonts, 800.0, 600.0);
        let got = |name: &str| page.dom.element(page.dom.find_tag("body").unwrap()).unwrap().attr(name).map(str::to_string);
        for k in ["inner", "adjacent", "outer", "parsed"] {
            assert_eq!(got(k), None, "a script in markup given as text ran ({k})");
        }
        assert_eq!((got("template").as_deref(), got("made").as_deref()), (Some("ran"), Some("ran")));
        // They are in the tree all the same.
        assert_eq!(got("kept").as_deref(), Some("7"));
    }
    #[test]
    fn a_frame_written_into_over_time_keeps_what_was_written_first() {
        // A document written into and not closed has its scripts run when the writing script is done,
        // and stays open: what is written in a later task is added, and nothing runs or loads twice.
        let html = "<!DOCTYPE html><body><iframe id=f></iframe><iframe id=g></iframe><iframe id=h></iframe><script>\n\
            const b = document.body; var note = (k) => b.setAttribute(k, (b.getAttribute(k) || '') + 'x');\n\
            const doc = (id) => document.getElementById(id).contentDocument, s = (k) => '<script>parent.note(\"' + k + '\")<\\/script>';\n\
            const f = doc('f'); f.open(); f.write('<body><p id=one>one</p>' + s('f1') + '<script>document.write(\"<p id=w>w</p>\")<\\/script>');\n\
            const g = doc('g'); g.open(); g.write('<body onload=\"parent.note(\\'gload\\')\">' + s('g1'));\n\
            const h = doc('h'); h.open(); h.write('<p id=old>old</p>' + s('h1')); h.close();\n\
            setTimeout(() => {\n\
              f.write('<p id=two>two</p>' + s('f2')); f.close();\n\
              g.close();\n\
              h.write('<p id=new>new</p>' + s('h2')); h.close();\n\
              setTimeout(() => {\n\
                b.setAttribute('f', ['one', 'two'].map((id) => !!f.getElementById(id)).join());\n\
                b.setAttribute('h', ['old', 'new'].map((id) => !!h.getElementById(id)).join());\n\
              }, 10);\n\
            }, 10);\n</script>";
        let mut fonts = crate::font::Fonts::new();
        let mut net = crate::net::Net::default();
        let page = crate::page::Page::from_html(&url::Url::parse("about:blank").unwrap(), html, &mut net, &mut fonts, 800.0, 600.0);
        let got = |name: &str| page.dom.element(page.dom.find_tag("body").unwrap()).unwrap().attr(name).map(str::to_string);
        assert_eq!(got("f").as_deref(), Some("true,true"), "what was written first was lost when more was written");
        for k in ["f1", "f2", "g1", "gload", "h1", "h2"] {
            assert_eq!(got(k).as_deref(), Some("x"), "{k} ran this often");
        }
        // A document that was closed is begun anew by the next write.
        assert_eq!(got("h").as_deref(), Some("false,true"));
    }
}

#[cfg(test)]
mod tests {
    use crate::font::Fonts;
    use crate::net::Net;
    use crate::page::Page;

    #[test]
    fn scripts_know_the_sizes_of_pictures_that_have_come_in() {
        let pic = "data:image/svg+xml,%3Csvg xmlns=%22http://www.w3.org/2000/svg%22 width=%2240%22 height=%2220%22/%3E";
        let mut p = page(&format!("<img id=a src='{pic}'><div style='display:flex'><img id=b src='{pic}'></div><script>onload = () => {{ seen = [a.offsetWidth, a.offsetHeight, b.offsetWidth, b.getBoundingClientRect().height] }}</script>"));
        assert_eq!(p.ask("seen"), "[40,20,40,20]");
    }

    #[test]
    fn flex_is_told_back_by_what_it_stands_for() {
        let mut p = page("<div id=a></div>");
        for (said, told) in [("none", "0 0 auto"), ("auto", "1 1 auto"), ("2", "2 1 0%"), ("1 10px", "1 1 10px"), ("1 3px 2", ""), ("10px 3 2", "3 2 10px"), ("content", "1 1 content")] {
            assert_eq!(p.ask(&format!("(a.style.flex = '', a.style.flex = '{said}', a.style.flex)")), format!("\"{told}\""), "{said}");
        }
        assert_eq!(p.ask("(a.style.flexFlow = 'column nowrap', a.style.flexFlow)"), r#""column""#);
        // The names they had with a prefix stand for the same properties.
        assert_eq!(p.ask("(a.style.webkitAlignItems = 'center', a.style.setProperty('-webkit-order', '3'), [a.style.alignItems, a.style.order, getComputedStyle(a).webkitAlignItems])"), r#"["center","3","center"]"#);
        assert_eq!(p.ask("(a.style.cssText = '-webkit-flex: 1; all: initial; direction: rtl', a.dir = 'ltr', getComputedStyle(a).direction)"), r#""rtl""#);
    }

    /// A page whose scripts may be asked things.
    struct Asked(Net, Fonts, Page);

    fn page(body: &str) -> Asked {
        let (mut net, mut fonts) = (Net::default(), Fonts::new());
        let url = url::Url::parse("https://site.example/dir/page.html").unwrap();
        let page = Page::build(&url, &format!("<!DOCTYPE html><title></title><body style='margin:0'>{body}<script></script>"), &mut net, &mut fonts, 800.0, 600.0, true);
        Asked(net, fonts, page)
    }

    impl Asked {
        /// What an expression comes to, as JSON.
        #[track_caller]
        fn ask(&mut self, expr: &str) -> String {
            let Asked(net, fonts, page) = self;
            page.evaluate(net, fonts, &format!("try {{ document.title = JSON.stringify({expr}) }} catch (e) {{ document.title = 'threw ' + e }}")).unwrap();
            let title = page.dom.descendants(crate::dom::Dom::ROOT).into_iter().find(|&n| page.dom.element(n).is_some_and(|e| e.tag == "title")).unwrap();
            page.dom.text_content(title)
        }
    }

    #[test]
    fn a_range_of_text_says_where_it_is_shown() {
        // CSSOM View, 9: the rectangles of a range are those of the characters in it.
        let mut p = page("<span id=t style='font:40px sans-serif'>HHHH</span><p id=two style='font:20px sans-serif;width:10px;margin:0'>HH HH</p>");
        p.ask("(globalThis.t = document.getElementById('t').firstChild, globalThis.all = t.parentNode.getBoundingClientRect(), globalThis.r = document.createRange(), 0)");
        assert_eq!(p.ask("all.width > 60 && all.left"), "0");
        // The two letters in the middle are the middle half.
        p.ask("(r.setStart(t, 1), r.setEnd(t, 3), globalThis.b = r.getBoundingClientRect(), 0)");
        assert_eq!(p.ask("[Math.round(b.left * 4 / all.width), Math.round(b.width * 4 / all.width), r.getClientRects().length, b.top === all.top, b.height === all.height]"), "[1,2,1,true,true]");
        // A range with nothing in it is where the caret would be, and has no width.
        p.ask("(r.setStart(t, 2), r.collapse(true), globalThis.b = r.getClientRects()[0], 0)");
        assert_eq!(p.ask("[Math.round(b.left * 4 / all.width), b.width]"), "[2,0]");
        // Text on two lines has a rectangle for each, one under the other.
        p.ask("(globalThis.two = document.getElementById('two'), r.selectNodeContents(two.firstChild), globalThis.rs = [...r.getClientRects()], 0)");
        assert_eq!(p.ask("[rs.length, rs[1].top >= rs[0].bottom, rs[0].left === rs[1].left, Math.round(rs[0].width) === Math.round(rs[1].width)]"), "[2,true,true,true]");
        // And a range from one node into another takes in what lies between.
        p.ask("(r.setStart(t, 3), r.setEnd(two.firstChild, 2), globalThis.rs = [...r.getClientRects()], 0)");
        assert_eq!(p.ask("[rs.length, Math.round(rs[0].width * 4 / all.width), rs[1].top === two.getBoundingClientRect().top]"), "[2,1,true]");
    }

    #[test]
    fn copies_of_nodes_are_like_what_they_copy() {
        // DOM, 4.4 "clone a node".
        let mut p = page("<template id=tp><b class=k>x</b><!--c--></template><div id=d title='a&amp;b'>text<i>in</i></div><div id=host></div>");
        p.ask("(globalThis.tp = document.getElementById('tp'), globalThis.d = document.getElementById('d'), 0)");
        assert_eq!(p.ask("tp.cloneNode(true).content.firstChild.outerHTML"), r#""<b class=\"k\">x</b>""#);
        assert_eq!(p.ask("[tp.cloneNode(true).content.childNodes.length, tp.cloneNode(false).content.childNodes.length, tp.cloneNode(true).content !== tp.content]"), "[2,0,true]");
        assert_eq!(p.ask("[d.cloneNode().outerHTML, d.cloneNode(true).outerHTML, d.cloneNode(true).isEqualNode(d), d.cloneNode(true).parentNode]"), r#"["<div id=\"d\" title=\"a&amp;b\"></div>","<div id=\"d\" title=\"a&amp;b\">text<i>in</i></div>",true,null]"#);
        assert_eq!(p.ask("[d.firstChild.cloneNode().data, tp.content.lastChild.cloneNode().nodeType, tp.content.lastChild.cloneNode().data]"), r#"["text",8,"c"]"#);
        // What is brought in from another document is a copy that belongs here.
        p.ask("(globalThis.other = new DOMParser().parseFromString('<p id=a>hi<template><i>t</i></template></p>', 'text/html'), globalThis.got = document.importNode(other.getElementById('a'), true), 0)");
        assert_eq!(p.ask("[got.ownerDocument === document, got.outerHTML, got.lastChild.content.firstChild.localName, other.getElementById('a') !== null, document.importNode(other.getElementById('a')).childNodes.length]"), r#"[true,"<p id=\"a\">hi<template><i>t</i></template></p>","i",true,0]"#);
        // A shadow tree is not copied with the element it hangs on.
        assert_eq!(p.ask("(document.getElementById('host').attachShadow({ mode: 'open' }).innerHTML = '<u>s</u>', [document.getElementById('host').shadowRoot.innerHTML, document.getElementById('host').cloneNode(true).shadowRoot])"), r#"["<u>s</u>",null]"#);
        // A fragment's copy is a fragment.
        assert_eq!(p.ask("(globalThis.f = tp.content.cloneNode(true), [f.nodeType, f.childNodes.length, f.firstChild !== tp.content.firstChild])"), "[11,2,true]");
    }

    #[test]
    fn markup_is_read_into_documents_of_its_own() {
        // HTML, 8.5.1: DOMParser.
        let mut p = page("");
        p.ask("(globalThis.doc = new DOMParser().parseFromString('<!DOCTYPE html><title>T</title><template><i>t</i></template><p id=a>hi<script>globalThis.ran = 1</' + 'script>', 'text/html'), 0)");
        assert_eq!(p.ask("[doc.doctype.name, doc.title, doc.getElementById('a').firstChild.data, doc.querySelector('template').content.firstChild.localName, doc.documentElement.namespaceURI, doc.contentType, typeof ran, doc !== document, doc.defaultView]"), r#"["html","T","hi","i","http://www.w3.org/1999/xhtml","text/html","undefined",true,null]"#);
        assert_eq!(p.ask("[document.doctype.name, document.doctype.nodeType, document.doctype.publicId, document.doctype.systemId, new DOMParser().parseFromString('<p>', 'text/html').doctype]"), r#"["html",10,"","",null]"#);
        // XML keeps the names as written, and the namespaces they are in.
        p.ask("(globalThis.x = new DOMParser().parseFromString('<a xmlns=\"urn:x\" xmlns:k=\"urn:k\"><B k:at=\"1\"/><k:c>t</k:c></a>', 'application/xml'), 0)");
        assert_eq!(p.ask("[x.documentElement.namespaceURI, x.documentElement.tagName, x.documentElement.firstChild.tagName, x.documentElement.lastChild.namespaceURI, x.documentElement.lastChild.localName, x.documentElement.lastChild.prefix, x.documentElement.lastChild.textContent, x.contentType]"), r#"["urn:x","a","B","urn:k","c","k","t","application/xml"]"#);
        assert_eq!(p.ask("[x.documentElement.firstChild.getAttribute('k:at'), x.createElement('Q').tagName, document.createElement('Q').tagName, document.createElementNS('http://www.w3.org/2000/svg', 'linearGradient').tagName]"), r#"["1","Q","Q","linearGradient"]"#);
        // XML that is not well formed gives a document that says so.
        assert_eq!(p.ask("new DOMParser().parseFromString('<a><b></a>', 'application/xml').getElementsByTagName('parsererror').length"), "1");
        assert_eq!(p.ask("new DOMParser().parseFromString('<svg xmlns=\"http://www.w3.org/2000/svg\"/>', 'image/svg+xml').documentElement.namespaceURI"), r#""http://www.w3.org/2000/svg""#);
        assert!(p.ask("new DOMParser().parseFromString('<p>', 'text/plain')").starts_with("threw TypeError"));
    }

    #[test]
    fn an_element_is_a_variable_by_its_id_for_as_long_as_it_has_one() {
        // HTML, 7.2.2.3 "Named access on the Window object". The names in the document are gathered
        // once and again when it changes, so what is named or unnamed after being asked for must show.
        let mut p = page("<div id=first></div><form name=sign></form>");
        assert_eq!(p.ask("[typeof first, first === document.getElementById('first'), sign.localName, typeof later, 'later' in window, window.later === undefined]"), r#"["object",true,"form","undefined",false,true]"#);
        assert_eq!(p.ask("(document.body.appendChild(document.createElement('p')).id = 'later', [typeof later, later.localName, 'later' in window])"), r#"["object","p",true]"#);
        assert_eq!(p.ask("(later.removeAttribute('id'), first.setAttribute('id', 'other'), [typeof later, typeof first, typeof other])"), r#"["undefined","undefined","object"]"#);
        assert_eq!(p.ask("(document.body.insertAdjacentHTML('beforeend', '<img name=pic><b id=made></b>'), [pic.localName, made.localName])"), r#"["img","b"]"#);
        assert_eq!(p.ask("(made.remove(), other.innerHTML = '<i id=inner></i>', [typeof made, inner.localName])"), r#"["undefined","i"]"#);
        // A variable of the page's own comes before an element of that name.
        assert_eq!(p.ask("(globalThis.other = 5, other)"), "5");
    }

    #[test]
    fn a_list_is_walked_by_its_siblings_while_it_changes() {
        // The place arrived at is remembered between steps: it must not be believed once the list is another.
        let mut p = page("<ul id=l><li>0</li> <li>1</li><!--c--><li>2</li>x<li>3</li></ul><p id=lone></p>");
        assert_eq!(p.ask("(() => { let s = ''; for (let n = l.firstChild; n; n = n.nextSibling) s += n.nodeType; return s; })()"), r#""1318131""#);
        assert_eq!(p.ask("(() => { let s = ''; for (let n = l.lastElementChild; n; n = n.previousElementSibling) s += n.textContent; return s; })()"), r#""3210""#);
        assert_eq!(p.ask("(() => { let s = ''; for (let n = l.firstElementChild; n;) { const next = n.nextElementSibling; if (n.textContent === '1') n.remove(); else s += n.textContent; n = next; } return s; })()"), r#""023""#);
        assert_eq!(p.ask("(() => { const a = l.firstElementChild, b = a.nextElementSibling; l.insertBefore(document.createElement('b'), a); return [b.previousElementSibling === a, a.previousSibling.localName, a.nextElementSibling === b]; })()"), r#"[true,"b",true]"#);
        assert_eq!(p.ask("[lone.firstChild, lone.lastElementChild, l.nextSibling === lone, document.createElement('i').nextSibling]"), "[null,null,true,null]");
    }

    #[test]
    fn text_is_changed_in_place() {
        // DOM, 4.10: CharacterData.
        let mut p = page("<p id=p>one two</p><!--note-->");
        p.ask("(globalThis.p = document.getElementById('p'), globalThis.t = p.firstChild, 0)");
        assert_eq!(p.ask("(t.data = 'three four', [p.textContent, t.length, t.nodeValue, p.innerHTML])"), r#"["three four",10,"three four","three four"]"#);
        assert_eq!(p.ask("(t.appendData('!'), t.insertData(0, '>'), t.deleteData(1, 6), t.replaceData(1, 4, 'x'), [t.data, t.substringData(1, 1), t.substringData(1, 99)])"), r#"[">x!","x","x!"]"#);
        assert!(p.ask("t.substringData(9, 1)").starts_with("threw IndexSizeError"));
        assert_eq!(p.ask("(t.data = 'ab<c>&', globalThis.rest = t.splitText(2), [t.data, rest.data, p.childNodes.length, p.innerHTML, rest.previousSibling === t])"), r#"["ab","<c>&",2,"ab&lt;c&gt;&amp;",true]"#);
        assert_eq!(p.ask("(p.normalize(), [p.childNodes.length, p.firstChild.data])"), r#"[1,"ab<c>&"]"#);
        assert_eq!(p.ask("(globalThis.c = p.nextSibling, c.data += ' more', [c.nodeType, c.data, c.length, t.data = null, t.data])"), r#"[8,"note more",9,null,""]"#);
    }

    #[test]
    fn markup_is_written_out_as_the_standard_says() {
        // HTML, 13.3: serialising HTML fragments.
        let mut p = page("<div id=d></div>");
        p.ask("(globalThis.d = document.getElementById('d'), 0)");
        assert_eq!(p.ask("(d.textContent = 'a < b & c > d \\u00a0', d.innerHTML)"), r#""a &lt; b &amp; c &gt; d &nbsp;""#);
        assert_eq!(p.ask("(d.textContent = '', d.setAttribute('title', 'say \"hi\" & go\\u00a0'), d.outerHTML)"), r#""<div id=\"d\" title=\"say &quot;hi&quot; &amp; go&nbsp;\"></div>""#);
        // Elements with no content have no end tag; what is in a script or a style is not escaped.
        assert_eq!(p.ask("(d.removeAttribute('title'), d.innerHTML = '<br><img src=x><input value=1><hr><p>a<p>b<script>1 < 2 && 3</' + 'script><style>a > b {}</style><!-- c --><textarea>x\\ny</textarea>', d.innerHTML)"), r#""<br><img src=\"x\"><input value=\"1\"><hr><p>a</p><p>b<script>1 < 2 && 3</script><style>a > b {}</style><!-- c --><textarea>x\ny</textarea></p>""#);
        assert_eq!(p.ask("(d.innerHTML = '<template><b>t</b></template><svg viewBox=\"0 0 1 1\"><foreignObject/></svg>', [d.innerHTML, d.firstChild.innerHTML, d.firstChild.childNodes.length])"), r#"["<template><b>t</b></template><svg viewBox=\"0 0 1 1\"><foreignObject></foreignObject></svg>","<b>t</b>",0]"#);
        assert_eq!(p.ask("(d.outerHTML = '<i id=d>new</i> tail', [document.getElementById('d').outerHTML, document.getElementById('d').nextSibling.data])"), r#"["<i id=\"d\">new</i>"," tail"]"#);
    }

    #[test]
    fn the_selection_in_a_field_is_counted_in_code_units() {
        // HTML, 4.10.20: the text control selection APIs.
        let mut p = page("<input id=i value='h\u{e9}llo \u{1F600} you'><input id=c type=checkbox><textarea id=ta>one\ntwo</textarea>");
        p.ask("(globalThis.i = document.getElementById('i'), i.focus(), i.setSelectionRange(1, 3), 0)");
        assert_eq!(p.ask("[i.selectionStart, i.selectionEnd, i.selectionDirection, document.activeElement === i]"), r#"[1,3,"none",true]"#);
        // The face is two units long: 6 and 7.
        assert_eq!(p.ask("(i.setSelectionRange(6, 8, 'backward'), [i.selectionStart, i.selectionEnd, i.selectionDirection, i.value.slice(i.selectionStart, i.selectionEnd)])"), r#"[6,8,"backward","\ud83d\ude00"]"#.replace("\\ud83d\\ude00", "\u{1F600}"));
        // Ends past the text are at its end, and a start past the end is the end.
        assert_eq!(p.ask("(i.setSelectionRange(4, 99), [i.selectionStart, i.selectionEnd, i.value.length])"), "[4,12,12]");
        assert_eq!(p.ask("(i.setSelectionRange(9, 2), [i.selectionStart, i.selectionEnd])"), "[2,2]");
        assert_eq!(p.ask("(i.select(), [i.selectionStart, i.selectionEnd])"), "[0,12]");
        // Setting the value puts the caret at the end.
        assert_eq!(p.ask("(i.value = 'abc', [i.selectionStart, i.selectionEnd])"), "[3,3]");
        // A box to tick has no selection, and says so.
        assert_eq!(p.ask("document.getElementById('c').selectionStart"), "null");
        assert!(p.ask("document.getElementById('c').setSelectionRange(0, 1)").starts_with("threw InvalidStateError"));
        assert_eq!(p.ask("(globalThis.ta = document.getElementById('ta'), ta.focus(), ta.setSelectionRange(2, 5), [ta.selectionStart, ta.selectionEnd, ta.value.slice(2, 5)])"), r#"[2,5,"e\nt"]"#);
    }

    #[test]
    fn the_options_of_a_list_are_chosen_one_or_many() {
        // HTML, 4.10.7: the select element.
        let mut p = page("<select id=s><option value=a>A<option value=b selected>B<option>C</select><select id=m multiple><option selected>1<option>2<option selected>3</select>");
        p.ask("(globalThis.s = document.getElementById('s'), globalThis.m = document.getElementById('m'), 0)");
        assert_eq!(p.ask("[s.value, s.selectedIndex, s.options.length, s.type, m.type, [...s.options].map(o => o.selected), s.selectedOptions.length]"), r#"["b",1,3,"select-one","select-multiple",[false,true,false],1]"#);
        // Choosing one of a list of one lets go of the others; an option with no value has its text for one.
        assert_eq!(p.ask("(s.options[2].selected = true, [s.value, s.selectedIndex, [...s.options].map(o => o.selected)])"), r#"["C",2,[false,false,true]]"#);
        assert_eq!(p.ask("(s.value = 'a', [s.selectedIndex, s.options[0].selected, s.options[0].index, s.options[0].text, s.options[0].form])"), r#"[0,true,0,"A",null]"#);
        assert_eq!(p.ask("(s.selectedIndex = 1, [s.value, m.value, m.selectedIndex, [...m.selectedOptions].map(o => o.value)])"), r#"["b","1",0,["1","3"]]"#);
        // In a list of many each is chosen for itself.
        assert_eq!(p.ask("(m.options[1].selected = true, m.options[0].selected = false, [[...m.options].map(o => o.selected), m.value, m.selectedIndex])"), r#"[[false,true,true],"2",1]"#);
        // An option that is added chosen takes the choice.
        assert_eq!(p.ask("(s.add(new Option('D', 'd', false, true)), [s.value, s.length, s.options[3].defaultSelected, new Option('E', 'e', true).defaultSelected, new Option('E', 'e', true).selected, new Option('E').value])"), r#"["d",4,false,true,false,"E"]"#);
        assert_eq!(p.ask("(s.remove(3), s.remove(9), [s.value, s.length, s.isConnected])"), r#"["b",3,true]"#);
        assert_eq!(p.ask("(s.remove(), [s.isConnected, document.getElementById('s')])"), "[false,null]");
    }

    #[test]
    #[ignore = "a list of one with nothing chosen says its first option is: see the report"]
    fn a_value_no_option_has_chooses_nothing() {
        // HTML, 4.10.7: setting value to what no option has leaves every option unchosen, and selectedIndex is then -1.
        let mut p = page("<select id=s><option value=a>A<option value=b selected>B</select>");
        assert_eq!(p.ask("(globalThis.s = document.getElementById('s'), s.value = 'nope', [s.selectedIndex, s.value, s.selectedOptions.length])"), r#"[-1,"",0]"#);
        assert_eq!(p.ask("(s.selectedIndex = -1, [s.selectedIndex, s.value])"), r#"[-1,""]"#);
    }

    #[test]
    fn digests_are_those_of_the_standard() {
        // FIPS 180-4, appendix: the digests of "abc". Web Cryptography, 14.3.5: digest.
        let mut p = page("");
        p.ask("(globalThis.got = {}, globalThis.hex = b => [...new Uint8Array(b)].map(x => x.toString(16).padStart(2, '0')).join(''), ['SHA-1', 'SHA-256', 'sha-384', { name: 'SHA-512' }, 'MD5'].forEach((a, k) => crypto.subtle.digest(a, new TextEncoder().encode('abc')).then(b => got[k] = hex(b), e => got[k] = e.name)), 0)");
        assert_eq!(p.ask("got[0]"), r#""a9993e364706816aba3e25717850c26c9cd0d89d""#);
        assert_eq!(p.ask("got[1]"), r#""ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad""#);
        assert_eq!(p.ask("got[2]"), r#""cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7""#);
        assert_eq!(p.ask("got[3]"), r#""ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f""#);
        assert_eq!(p.ask("got[4]"), r#""NotSupportedError""#);
        // Of nothing, and of a view onto part of a buffer.
        p.ask("(crypto.subtle.digest('SHA-256', new ArrayBuffer(0)).then(b => got.none = hex(b)), crypto.subtle.digest('SHA-1', new Uint8Array(new TextEncoder().encode('xabcx').buffer, 1, 3)).then(b => got.part = hex(b)), 0)");
        assert_eq!(p.ask("[got.none, got.part]"), r#"["e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855","a9993e364706816aba3e25717850c26c9cd0d89d"]"#);
    }
}
