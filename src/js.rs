//! JavaScript: the Boa engine plus DOM bindings.
//!
//! The Rust side exposes a small set of primitives that work on node ids. The DOM
//! API itself (Node, Element, Document, events, timers, traversal) is written in
//! JavaScript in `dom.js` on top of those primitives.

use crate::css;
use crate::dom::{Dom, Element, NodeData, NodeId};
use crate::net::{decode_text, Net};
use crate::css::Stylesheet;
use crate::style::{self, LineH, Size, Style, StyleTree, VAlignC};
use std::collections::HashMap;
use std::rc::Rc;
use boa_engine::object::builtins::JsArray;
use boa_engine::{Context, JsResult, JsString, JsValue, NativeFunction, Source};
use std::cell::RefCell;
use std::time::Instant;
use url::Url;

const PRELUDE: &str = include_str!("dom.js");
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
    start: Instant,
    /// Computed styles of the document rooted at the given node, valid until the next mutation.
    styles: HashMap<NodeId, StyleTree>,
    /// The indexed rules behind each document's styles, kept while its sheets stay the same.
    engines: HashMap<NodeId, style::Engine>,
    /// The documents whose every element is styled, not only the ones a script asked about.
    complete: std::collections::HashSet<NodeId>,
    /// The documents whose engines know the shadow trees as they are now.
    scoped: std::collections::HashSet<NodeId>,
    /// The pictures of the page, for the sizes they give their boxes.
    images: Rc<HashMap<NodeId, Rc<crate::layout::Image>>>,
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
    /// Where a script asked the window to scroll.
    scroll_to: Option<f32>,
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
        if sheet || seen || placed {
            self.touch_in(n);
            return;
        }
        match self.engines.get(&root).map_or(3, |e| e.reach(name, old, new)) {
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

    /// `n` was put into the tree, or is about to be taken out of it.
    fn tree_changed(&mut self, n: NodeId) {
        if !self.connected(n) {
            return;
        }
        if self.dom.has_shadows() {
            let host = self.dom.host_of(self.dom.tree_root(n));
            if host.is_some() || !self.dom.shadows_under(n).is_empty() {
                // Which shadow trees there are, or what sheets they bring, may be different now.
                self.scoped.clear();
            }
            if let Some(host) = host.filter(|_| self.holds_sheet(n)) {
                self.invalidate(host);
                return;
            }
        }
        if self.holds_sheet(n) || self.seen_by_has(n) {
            self.touch_in(n);
        } else {
            self.invalidate(self.scope_of(n));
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
                let dim = |s: Size, auto: f32, of: f32| match s {
                    Size::Auto => auto,
                    Size::Px(v) => v,
                    Size::Pct(p) => of * p / 100.0,
                    Size::Calc(v, p) => v + of * p / 100.0,
                };
                (dim(st.width, aw, pw), dim(st.height, ah, ph))
            }
            None => (aw, ah),
        }
    }

    fn net(&mut self) -> &mut Net {
        // SAFETY: the pointer is set by `Js::enter`, which holds the unique borrow for the whole call.
        unsafe { &mut *self.net }
    }

    /// Where an element is on the page: its border box and padding box, laying its document out if needed.
    fn rect_of(&mut self, n: NodeId) -> Option<[(f32, f32, f32, f32); 2]> {
        let mut root = n;
        while let Some(p) = self.dom.up(root) {
            root = p;
        }
        if !self.layouts.contains_key(&root) {
            self.style_all(root)?;
            let (vw, vh) = self.viewport_of(root);
            let t = Instant::now();
            let images = self.images.clone();
            let tree = self.styles.get(&root)?;
            // SAFETY: the pointer is set by `Js::enter`, which holds the unique borrow for the whole call.
            let fonts = std::cell::RefCell::new(unsafe { &mut *self.fonts });
            let builder = crate::layout::Builder { dom: &self.dom, styles: tree, images: &images, fonts };
            let mut lbox = builder.build_root_of(root);
            if let Some(r) = &mut lbox {
                // SAFETY: the pointer is set by `Js::enter`, which holds the unique borrow for the whole call.
                let (fonts, net) = unsafe { (&mut *self.fonts, &mut *self.net) };
                if let Some(engine) = self.engines.get(&root) {
                    crate::webfont::ensure(fonts, net, &engine.sheets, tree, &self.dom);
                }
                crate::layout::Lay::new(fonts, vw, vh).layout_root(r);
            }
            if std::env::var_os("BROWSER_TRACE").is_some() {
                eprintln!("[trace] layout for a script: {:.0} ms", t.elapsed().as_secs_f64() * 1000.0);
            }
            self.layouts.insert(root, lbox.map(Rc::new));
        }
        crate::layout::rect_of(self.layouts.get(&root)?.as_deref()?, &self.dom, n)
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
            for e in self.dom.descendants(root) {
                let Some(el) = self.dom.element(e) else { continue };
                if el.ns.is_some() || !css::media_attr_matches(el.attr("media").unwrap_or("")) {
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
                        crate::page::load_sheet(&text, &base, self.net(), &mut out, 0);
                        self.linked.insert(key.clone(), out);
                    }
                    sheets.extend(self.linked[&key].iter().cloned());
                } else if el.tag == "link" && el.attr("rel").is_some_and(|r| r.to_ascii_lowercase().split_ascii_whitespace().any(|r| r == "stylesheet")) {
                    if let Some(css) = self.dom.sheet_override(e).map(|c| c.to_string()) {
                        let base = home.clone();
                        crate::page::load_sheet(&css, &base, self.net(), &mut sheets, 0);
                        continue;
                    }
                    let Some(u) = el.attr("href").and_then(|h| home.join(h.trim()).ok()) else { continue };
                    if !self.linked.contains_key(u.as_str()) {
                        let mut out = Vec::new();
                        if let Ok(r) = self.net().fetch(&u) {
                            if !r.content_type.starts_with("text/html") {
                                crate::page::load_sheet(&decode_text(&r.bytes, &r.content_type), &r.url, self.net(), &mut out, 0);
                            }
                        }
                        self.linked.insert(u.to_string(), out);
                    }
                    sheets.extend(self.linked[u.as_str()].iter().cloned());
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

fn kebab(debug: String) -> String {
    let mut out = String::new();
    for (i, c) in debug.chars().enumerate() {
        if c.is_ascii_uppercase() && i > 0 {
            out.push('-');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

fn px(v: f32) -> String {
    if v == v.round() { format!("{}px", v as i64) } else { format!("{}px", (v * 1000.0).round() / 1000.0) }
}

fn size(s: Size, auto: &str) -> String {
    match s {
        Size::Auto => auto.to_string(),
        Size::Px(v) => px(v),
        Size::Pct(p) => format!("{p}%"),
        Size::Calc(v, p) => format!("calc({p}% + {})", px(v)),
    }
}

fn color(c: css::Color) -> String {
    if c.a == 255 {
        format!("rgb({}, {}, {})", c.r, c.g, c.b)
    } else {
        format!("rgba({}, {}, {}, {})", c.r, c.g, c.b, (c.a as f32 / 255.0 * 1000.0).round() / 1000.0)
    }
}

/// Serialise one property of a computed style, as getComputedStyle reports it.
fn computed(st: &Style, prop: &str) -> Option<String> {
    let side = |p: &str| ["top", "right", "bottom", "left"].iter().position(|s| p.contains(s));
    Some(match prop {
        "display" => kebab(format!("{:?}", st.display)),
        "position" => kebab(format!("{:?}", st.position)),
        "float" | "css-float" => kebab(format!("{:?}", st.float)),
        "clear" => kebab(format!("{:?}", st.clear)),
        "transition-duration" => list(&st.anim.t_time, |t| format!("{}s", t / 1000.0)),
        "transition-delay" => list(&st.anim.t_delay, |t| format!("{}s", t / 1000.0)),
        "transition-property" => list(&st.anim.which, |w| match w {
            crate::anim::Which::All => "all".to_string(),
            crate::anim::Which::None => "none".to_string(),
            crate::anim::Which::Props(n, _) => n.to_string(),
        }),
        "animation-name" => list(&st.anim.names, |n| n.as_deref().unwrap_or("none").to_string()),
        "animation-duration" => list(&st.anim.time, |t| format!("{}s", t / 1000.0)),
        "animation-delay" => list(&st.anim.delay, |t| format!("{}s", t / 1000.0)),
        "animation-iteration-count" => list(&st.anim.count, |c| if c.is_finite() { c.to_string() } else { "infinite".to_string() }),
        "animation-play-state" => list(&st.anim.paused, |p| if *p { "paused" } else { "running" }.to_string()),
        "pointer-events" => if st.pointer_events { "auto" } else { "none" }.to_string(),
        "visibility" => kebab(format!("{:?}", st.visibility)),
        "cursor" => kebab(format!("{:?}", st.cursor)),
        "overflow" | "overflow-x" | "overflow-y" => kebab(format!("{:?}", st.overflow)),
        "white-space" => kebab(format!("{:?}", st.white_space)),
        "text-align" => kebab(format!("{:?}", st.text_align)),
        "text-transform" => kebab(format!("{:?}", st.text_transform)),
        "z-index" => st.z_index.map(|z| z.to_string()).unwrap_or("auto".into()),
        "color" => color(st.color),
        "background-color" => color(st.background_color),
        "background-image" => st.bg.urls().next().map(|u| format!("url(\"{u}\")")).unwrap_or(if st.bg.has_gradient() { "linear-gradient()" } else { "none" }.into()),
        "transform" => {
            // Percentages would need the box: they count for nothing here, as in a box without a size.
            let m = crate::effects::Effects { translate: (Size::Px(0.0), Size::Px(0.0)), rotate: 0.0, scale: (1.0, 1.0), origin: (Size::Px(0.0), Size::Px(0.0)), ..(*st.fx).clone() }.matrix(0.0, 0.0);
            if st.fx.transform.is_empty() { "none".to_string() } else { format!("matrix({}, {}, {}, {}, {}, {})", m[0], m[1], m[2], m[3], m[4], m[5]) }
        }
        "filter" => if st.fx.filter.is_empty() { "none" } else { "blur(0px)" }.to_string(),
        "backdrop-filter" => if st.fx.backdrop.is_empty() { "none" } else { "blur(0px)" }.to_string(),
        "font-size" => px(st.font_size),
        "font-weight" => st.font_weight.to_string(),
        "font-style" => if st.italic { "italic" } else { "normal" }.to_string(),
        "font-family" => st.font_family.join(", "),
        "line-height" => match st.line_height {
            LineH::Normal => "normal".to_string(),
            LineH::Number(n) => px(n * st.font_size),
            LineH::Px(v) => px(v),
        },
        "width" => size(st.width, "auto"),
        "height" => size(st.height, "auto"),
        "min-width" => size(st.min_width, "0px"),
        "min-height" => size(st.min_height, "0px"),
        "max-width" => size(st.max_width, "none"),
        "max-height" => size(st.max_height, "none"),
        "top" | "right" | "bottom" | "left" => size(st.offset[side(prop)?], "auto"),
        "opacity" => st.opacity.to_string(),
        "text-indent" => size(st.text_indent, "0px"),
        "letter-spacing" => if st.letter_spacing == 0.0 { "normal".to_string() } else { px(st.letter_spacing) },
        "word-spacing" => px(st.word_spacing),
        "border-collapse" => if st.border_collapse { "collapse" } else { "separate" }.to_string(),
        "border-spacing" => format!("{} {}", px(st.border_spacing.0), px(st.border_spacing.1)),
        "caption-side" => if st.caption_below { "bottom" } else { "top" }.to_string(),
        "table-layout" => if st.table_fixed { "fixed" } else { "auto" }.to_string(),
        "empty-cells" => if st.empty_hide { "hide" } else { "show" }.to_string(),
        "box-sizing" => if st.border_box { "border-box" } else { "content-box" }.to_string(),
        "vertical-align" => match st.vertical_align {
            VAlignC::Px(v) => px(v),
            VAlignC::Pct(p) => format!("{p}%"),
            other => kebab(format!("{other:?}")),
        },
        p if p.starts_with("margin-") => size(st.margin[side(p)?], "auto"),
        p if p.starts_with("padding-") => size(st.padding[side(p)?], "0px"),
        p if p.starts_with("border-") && p.ends_with("-width") => px(st.bw(side(p)?)),
        p if p.starts_with("border-") && p.ends_with("-style") => kebab(format!("{:?}", st.border_style[side(p)?])),
        p if p.starts_with("border-") && p.ends_with("-color") => color(st.bc(side(p)?)),
        _ => return None,
    })
}

thread_local! {
    /// Calls and seconds spent in each native function, when tracing.
    static PROFILE: std::cell::RefCell<HashMap<&'static str, (u64, f64)>> = std::cell::RefCell::new(HashMap::new());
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
    host(|h| h.net().fetch(url).ok())
}

/// The address relative ones in the running page are taken against.
pub fn base() -> Url {
    host(|h| crate::loads::base(&h.dom, &h.base))
}

/// What a request brought, as scripts get it: [status, type, body, address, headers as JSON].
fn response(r: Option<crate::net::Resource>, binary: bool, ctx: &mut Context) -> JsValue {
    match r {
        Some(r) => {
            let body = if binary { byte_string(&r.bytes) } else { s(&decode_text(&r.bytes, &r.content_type)) };
            let headers = serde_json::to_string(&r.headers).unwrap_or_else(|_| "[]".into());
            JsArray::from_iter([JsValue::from(r.status as i32), s(&r.content_type), body, s(r.url.as_str()), s(&headers)], ctx).into()
        }
        None => JsValue::null(),
    }
}

/// What is known of the documents in frames from one time scripts run to the next.
#[derive(Default)]
struct Kept {
    styles: HashMap<NodeId, StyleTree>,
    layouts: HashMap<NodeId, Option<Rc<crate::layout::LBox>>>,
    complete: std::collections::HashSet<NodeId>,
    scoped: std::collections::HashSet<NodeId>,
    sizes: HashMap<NodeId, (f32, f32)>,
}

pub struct Js {
    ctx: Context,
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
    /// A scroll position a script asked for, until the window takes it.
    pub scroll_to: Option<f32>,
    /// The document's address, when a script changed it without loading (pushState).
    pub url_change: Option<Url>,
    pub history_go: Option<i32>,
}

fn list<T>(items: &[T], f: impl Fn(&T) -> String) -> String {
    items.iter().map(f).collect::<Vec<_>>().join(", ")
}

fn id_arg(args: &[JsValue], i: usize) -> Option<NodeId> {
    let n = args.get(i)?.as_number()?;
    host(|h| if n >= 0.0 && (n as usize) < h.dom.nodes.len() { Some(n as usize) } else { None })
}

fn mode_of(s: &str) -> crate::net::Mode {
    match s {
        "no-cors" => crate::net::Mode::NoCors,
        "same-origin" => crate::net::Mode::SameOrigin,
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

fn number(args: &[JsValue], i: usize, ctx: &mut Context) -> JsResult<f64> {
    args.get(i).map_or(Ok(f64::NAN), |v| v.to_number(ctx))
}

/// Bytes as an ArrayBuffer.
fn buffer(bytes: &[u8], ctx: &mut Context) -> JsResult<JsValue> {
    let block = boa_engine::object::builtins::AlignedVec::from_iter(0, bytes.iter().copied());
    Ok(boa_engine::object::builtins::JsArrayBuffer::from_byte_block(block, ctx)?.into())
}

/// The picture two arguments speak of: whether it is on a canvas, and which canvas or element.
fn picture(args: &[JsValue], i: usize, ctx: &mut Context) -> JsResult<Option<Rc<crate::layout::Image>>> {
    if args[i].to_boolean() {
        return Ok(crate::canvas::image(number(args, i + 1, ctx)? as u64));
    }
    let Some(n) = id_arg(args, i + 1) else { return Ok(None) };
    Ok(host(|h| {
        let (src, density) = crate::loads::image_source(&h.dom, n)?;
        let u = h.base_of(n).join(&src).ok()?;
        let cors = crate::loads::image_cors(&h.dom, n);
        crate::loads::image(h.net(), &u, density, cors).flatten()
    }))
}

/// The global objects of frames, and the worlds they belong to.
#[derive(Default)]
struct Worlds(RefCell<Vec<(boa_engine::JsObject, boa_engine::realm::Realm)>>);

/// The world a global object belongs to; the running one if there is no such argument.
fn realm_arg(args: &[JsValue], i: usize, ctx: &Context) -> boa_engine::realm::Realm {
    let global = args.get(i).and_then(|v| v.as_object());
    let known = global.and_then(|g| ctx.get_data::<Worlds>()?.0.borrow().iter().find(|(o, _)| boa_engine::JsObject::equals(o, &g)).map(|(_, r)| r.clone()));
    known.unwrap_or_else(|| ctx.realm().clone())
}

/// A script's text without the HTML comment markers that hid it from old browsers: at the start
/// of a line they are single-line comments.
fn without_markers(src: &str) -> std::borrow::Cow<'_, str> {
    if !(src.contains("<!--") || src.contains("-->")) {
        return src.into();
    }
    let hide = |l| if str::trim_start(l).starts_with("<!--") || str::trim_start(l).starts_with("-->") { "//" } else { l };
    src.lines().map(hide).collect::<Vec<_>>().join("\n").into()
}

fn str_arg(args: &[JsValue], i: usize, ctx: &mut Context) -> JsResult<String> {
    match args.get(i) {
        Some(v) => Ok(v.to_string(ctx)?.to_std_string_lossy()),
        None => Ok(String::new()),
    }
}

/// A byte string argument: each character's code is one byte.
fn bytes_arg(args: &[JsValue], i: usize, ctx: &mut Context) -> JsResult<Vec<u8>> {
    match args.get(i) {
        Some(v) => Ok(v.to_string(ctx)?.iter().map(|c| c as u8).collect()),
        None => Ok(Vec::new()),
    }
}

/// Bytes as a string with one character per byte.
fn byte_string(bytes: &[u8]) -> JsValue {
    let units: Vec<u16> = bytes.iter().map(|&b| b as u16).collect();
    JsValue::from(JsString::from(&units[..]))
}

/// Where an origin's localStorage is kept, or None for origins that keep nothing (data:, about:).
fn storage_file(url: &Url) -> Option<std::path::PathBuf> {
    let origin = match url.scheme() {
        "http" | "https" => url.origin().ascii_serialization(),
        "file" => "file://".to_string(),
        _ => return None,
    };
    Some(crate::ext::profile_dir()?.join("storage").join(format!("{}.json", crate::ext::derive_id(&origin))))
}

fn s(v: &str) -> JsValue {
    JsValue::from(JsString::from(v))
}

fn opt_id(v: Option<NodeId>) -> JsValue {
    match v {
        Some(n) => JsValue::from(n as f64),
        None => JsValue::null(),
    }
}

fn ids(v: Vec<NodeId>, ctx: &mut Context) -> JsValue {
    JsArray::from_iter(v.into_iter().map(|n| JsValue::from(n as f64)), ctx).into()
}

fn detach(dom: &mut Dom, child: NodeId) {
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
            out.push_str(d);
            out.push('>');
        }
        NodeData::Document => {
            for &c in &node.children {
                serialize(dom, c, true, out);
            }
        }
        NodeData::Element(e) => {
            let wrap = outer && !e.tag.starts_with('#');
            if wrap {
                out.push('<');
                out.push_str(&e.tag);
                for (k, v) in &e.attrs {
                    out.push(' ');
                    out.push_str(k);
                    out.push_str("=\"");
                    escape(v, true, out);
                    out.push('"');
                }
                out.push('>');
                if VOID.contains(&e.tag.as_str()) {
                    return;
                }
            }
            for &c in &dom.nodes[dom.content(n).unwrap_or(n)].children {
                serialize(dom, c, true, out);
            }
            if wrap {
                out.push_str("</");
                out.push_str(&e.tag);
                out.push('>');
            }
        }
    }
}

/// Copy a subtree from one DOM into another, returning the new root.
fn import(src: &Dom, n: NodeId, dst: &mut Dom) -> NodeId {
    let data = match &src.nodes[n].data {
        NodeData::Element(e) => NodeData::Element(Element { ns: e.ns.clone(), ..Element::new(&e.tag, e.attrs.clone()) }),
        NodeData::Text(t) => NodeData::Text(t.clone()),
        NodeData::Comment(t) => NodeData::Comment(t.clone()),
        NodeData::Doctype(t) => NodeData::Doctype(t.clone()),
        NodeData::Document => NodeData::Element(Element::new("#document-fragment", Vec::new())),
    };
    let id = dst.create(data);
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
        NodeData::Element(e) => NodeData::Element(Element { ns: e.ns.clone(), ..Element::new(&e.tag, e.attrs.clone()) }),
        NodeData::Text(t) => NodeData::Text(t.clone()),
        NodeData::Comment(t) => NodeData::Comment(t.clone()),
        NodeData::Doctype(t) => NodeData::Doctype(t.clone()),
        NodeData::Document => NodeData::Element(Element::new("#document-fragment", Vec::new())),
    };
    let id = dom.create(data);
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

type Native = fn(&JsValue, &[JsValue], &mut Context) -> JsResult<JsValue>;

fn natives() -> Vec<(&'static str, Native)> {
    let mut v: Vec<(&'static str, Native)> = Vec::new();
    v.push(("__type", |_, a, _| {
        let Some(n) = id_arg(a, 0) else { return Ok(JsValue::from(0)) };
        Ok(JsValue::from(host(|h| match &h.dom.nodes[n].data {
            NodeData::Document if h.dom.host_of(n).is_some() => 11,
            NodeData::Document => 9,
            NodeData::Doctype(_) => 10,
            NodeData::Element(e) if e.tag == "#document-fragment" => 11,
            NodeData::Element(_) => 1,
            NodeData::Text(_) => 3,
            NodeData::Comment(_) => 8,
        })))
    }));
    v.push(("__name", |_, a, _| {
        let Some(n) = id_arg(a, 0) else { return Ok(JsValue::null()) };
        Ok(host(|h| match &h.dom.nodes[n].data {
            NodeData::Element(e) => s(&e.tag),
            NodeData::Doctype(d) => s(d.split_whitespace().next().unwrap_or("")),
            _ => JsValue::null(),
        }))
    }));
    v.push(("__doctype", |_, a, _| {
        let Some(n) = id_arg(a, 0) else { return Ok(JsValue::null()) };
        Ok(host(|h| match &h.dom.nodes[n].data {
            NodeData::Doctype(d) => s(d),
            _ => JsValue::null(),
        }))
    }));
    // __ns(id) -> null for an HTML element, "" for no namespace, otherwise the namespace URI
    v.push(("__ns", |_, a, _| {
        let Some(n) = id_arg(a, 0) else { return Ok(JsValue::null()) };
        Ok(host(|h| h.dom.element(n).and_then(|e| e.ns.as_deref()).map(s).unwrap_or(JsValue::null())))
    }));
    // __parseDoc(doc, html): replace the document's content with the parsed markup
    v.push(("__parseDoc", |_, a, ctx| {
        let html = str_arg(a, 1, ctx)?;
        let Some(doc) = id_arg(a, 0) else { return Ok(JsValue::undefined()) };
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
        Ok(JsValue::undefined())
    }));
    // __setSheet(owner, css): the CSSOM changed the rules of the sheet owned by this <style> or <link>
    v.push(("__setSheet", |_, a, ctx| {
        let css = str_arg(a, 1, ctx)?;
        if let Some(n) = id_arg(a, 0) {
            host(|h| {
                let src = h.dom.text_content(n);
                h.dom.sheets.insert(n, (src, css));
                h.touch_in(n);
            });
        }
        Ok(JsValue::undefined())
    }));
    // Shadow trees: __attachShadow(host, open) -> root; __shadow(host) -> [root, open]; __host(root).
    v.push(("__attachShadow", |_, a, _| {
        let Some(n) = id_arg(a, 0) else { return Ok(JsValue::null()) };
        let open = a.get(1).is_some_and(|v| v.to_boolean());
        Ok(JsValue::from(host(|h| {
            let root = h.dom.attach_shadow(n, open);
            if h.connected(n) {
                h.scoped.clear();
                h.invalidate(n);
            }
            root
        }) as f64))
    }));
    v.push(("__shadow", |_, a, ctx| {
        let found = id_arg(a, 0).and_then(|n| host(|h| h.dom.shadow_of(n)));
        Ok(match found {
            Some((root, open)) => JsArray::from_iter([JsValue::from(root as f64), JsValue::from(open)], ctx).into(),
            None => JsValue::null(),
        })
    }));
    v.push(("__shadowed", |_, _, _| Ok(JsValue::from(host(|h| h.dom.has_shadows())))));
    v.push(("__host", |_, a, _| Ok(opt_id(id_arg(a, 0).and_then(|n| host(|h| h.dom.host_of(n)))))));
    v.push(("__up", |_, a, _| Ok(opt_id(id_arg(a, 0).and_then(|n| host(|h| h.dom.up(n)))))));
    v.push(("__top", |_, a, _| Ok(opt_id(id_arg(a, 0).map(|n| host(|h| h.dom.top(n)))))));
    v.push(("__tpl", |_, a, _| Ok(opt_id(id_arg(a, 0).map(|n| host(|h| h.dom.content_of(n)))))));
    v.push(("__assigned", |_, a, ctx| {
        let v = id_arg(a, 0).map(|n| host(|h| h.dom.assigned(n))).unwrap_or_default();
        Ok(ids(v, ctx))
    }));
    v.push(("__slotOf", |_, a, _| Ok(opt_id(id_arg(a, 0).and_then(|n| host(|h| h.dom.slot_of(n)))))));
    // __allUnder(node): the elements under a node, those in shadow trees too
    v.push(("__allUnder", |_, a, ctx| {
        let v = id_arg(a, 0).map(|n| host(|h| h.dom.all_under(n).into_iter().filter(|&k| h.dom.element(k).is_some()).collect())).unwrap_or_default();
        Ok(ids(v, ctx))
    }));
    // __adopt(root, ...texts): the sheets a document or shadow root has adopted
    v.push(("__adopt", |_, a, ctx| {
        let mut texts: Vec<Rc<str>> = Vec::new();
        for i in 1..a.len() {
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
        Ok(JsValue::undefined())
    }));
    v.push(("__parent", |_, a, _| Ok(opt_id(id_arg(a, 0).and_then(|n| host(|h| h.dom.nodes[n].parent))))));
    v.push(("__children", |_, a, ctx| {
        // A true second argument keeps only the element children.
        let only_elements = a.get(1).is_some_and(|v| v.to_boolean());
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
    v.push(("__data", |_, a, _| {
        let Some(n) = id_arg(a, 0) else { return Ok(JsValue::null()) };
        Ok(host(|h| match &h.dom.nodes[n].data {
            NodeData::Text(t) | NodeData::Comment(t) => s(t),
            _ => JsValue::null(),
        }))
    }));
    v.push(("__setData", |_, a, ctx| {
        let text = str_arg(a, 1, ctx)?;
        if let Some(n) = id_arg(a, 0) {
            host(|h| {
                if let NodeData::Text(t) | NodeData::Comment(t) = &mut h.dom.nodes[n].data {
                    *t = text;
                    h.note("setData", n, "");
                    h.tree_changed(n);
                }
            });
        }
        Ok(JsValue::undefined())
    }));
    v.push(("__text", |_, a, _| Ok(id_arg(a, 0).map(|n| host(|h| s(&h.dom.text_content(n)))).unwrap_or(JsValue::null()))));
    v.push(("__getAttr", |_, a, ctx| {
        let name = str_arg(a, 1, ctx)?;
        let Some(n) = id_arg(a, 0) else { return Ok(JsValue::null()) };
        Ok(host(|h| h.dom.element(n).and_then(|e| e.attr(&name)).map(s).unwrap_or(JsValue::null())))
    }));
    v.push(("__setAttr", |_, a, ctx| {
        let (name, value) = (str_arg(a, 1, ctx)?, str_arg(a, 2, ctx)?);
        if let Some(n) = id_arg(a, 0) {
            host(|h| {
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
            });
        }
        Ok(JsValue::undefined())
    }));
    v.push(("__removeAttr", |_, a, ctx| {
        let name = str_arg(a, 1, ctx)?;
        if let Some(n) = id_arg(a, 0) {
            host(|h| {
                if let NodeData::Element(e) = &mut h.dom.nodes[n].data {
                    let Some(old) = e.attr(&name).map(|v| v.to_string()) else { return };
                    e.attrs.retain(|(k, _)| *k != name);
                    e.refresh();
                    h.note("removeAttr", n, &name);
                    h.attr_changed(n, &name, &old, "", false);
                }
            });
        }
        Ok(JsValue::undefined())
    }));
    v.push(("__attrNames", |_, a, ctx| {
        let names: Vec<String> = id_arg(a, 0).map(|n| host(|h| h.dom.element(n).map(|e| e.attrs.iter().map(|(k, _)| k.clone()).collect()).unwrap_or_default())).unwrap_or_default();
        Ok(JsArray::from_iter(names.iter().map(|n| s(n)), ctx).into())
    }));
    // __create(nodeType, nameOrData)
    v.push(("__create", |_, a, ctx| {
        let kind = a.first().and_then(|v| v.as_number()).unwrap_or(1.0) as i32;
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
                    Some(v) if !v.is_null_or_undefined() => Some(v.to_string(ctx)?.to_std_string_lossy().as_str().into()),
                    _ => None,
                };
                NodeData::Element(Element { ns, ..Element::new(&text, Vec::new()) })
            }
        };
        Ok(JsValue::from(host(|h| h.dom.create(data)) as f64))
    }));
    // __insert(parent, child, before|null)
    v.push(("__insert", |_, a, _| {
        let (Some(p), Some(c)) = (id_arg(a, 0), id_arg(a, 1)) else { return Ok(JsValue::undefined()) };
        let before = id_arg(a, 2);
        host(|h| {
            // A move also changes the place it leaves.
            h.tree_changed(c);
            detach(&mut h.dom, c);
            let kids = &mut h.dom.nodes[p].children;
            let at = before.and_then(|b| kids.iter().position(|&k| k == b)).unwrap_or(kids.len());
            kids.insert(at, c);
            h.dom.nodes[c].parent = Some(p);
            h.note("insert", c, "");
            h.tree_changed(c);
        });
        Ok(JsValue::undefined())
    }));
    v.push(("__remove", |_, a, _| {
        if let Some(c) = id_arg(a, 0) {
            host(|h| {
                h.note("remove", c, "");
                h.tree_changed(c);
                detach(&mut h.dom, c);
            });
        }
        Ok(JsValue::undefined())
    }));
    v.push(("__clone", |_, a, _| {
        let Some(n) = id_arg(a, 0) else { return Ok(JsValue::null()) };
        let deep = a.get(1).is_some_and(|v| v.to_boolean());
        Ok(JsValue::from(host(|h| clone_node(&mut h.dom, n, deep)) as f64))
    }));
    // __parse(html) -> id of a detached fragment holding the parsed nodes
    v.push(("__parse", |_, a, ctx| {
        let html = str_arg(a, 0, ctx)?;
        // The element the markup will go into decides how it is parsed (table parts, SVG, raw text...).
        let context = match a.get(1) {
            Some(v) if !v.is_null_or_undefined() => v.to_string(ctx)?.to_std_string_lossy(),
            _ => "body".to_string(),
        };
        let ns = match a.get(2) {
            Some(v) if !v.is_null_or_undefined() => Some(v.to_string(ctx)?.to_std_string_lossy()),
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
        Ok(JsValue::from(id as f64))
    }));
    v.push(("__serialize", |_, a, _| {
        let Some(n) = id_arg(a, 0) else { return Ok(s("")) };
        let outer = a.get(1).is_some_and(|v| v.to_boolean());
        Ok(host(|h| {
            let mut out = String::new();
            serialize(&h.dom, n, outer, &mut out);
            s(&out)
        }))
    }));
    // __query(root, selector, firstOnly) -> ids, or null for an invalid selector
    v.push(("__query", |_, a, ctx| {
        let sel = str_arg(a, 1, ctx)?;
        let first = a.get(2).is_some_and(|v| v.to_boolean());
        let Some(root) = id_arg(a, 0) else { return Ok(JsValue::null()) };
        let Some(sels) = selectors(&sel) else { return Ok(JsValue::null()) };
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
    v.push(("__matches", |_, a, ctx| {
        let sel = str_arg(a, 1, ctx)?;
        let Some(n) = id_arg(a, 0) else { return Ok(JsValue::from(false)) };
        let Some(sels) = selectors(&sel) else { return Ok(JsValue::null()) };
        Ok(JsValue::from(host(|h| matches_any(&h.dom, n, &sels))))
    }));
    v.push(("__log", |_, a, ctx| {
        let text = str_arg(a, 0, ctx)?;
        if host(|h| h.console) {
            eprintln!("{text}");
        }
        Ok(JsValue::undefined())
    }));
    v.push(("__now", |_, _, _| Ok(JsValue::from(host(|h| h.start.elapsed().as_secs_f64() * 1000.0)))));
    v.push(("__env", |_, a, ctx| {
        let key = str_arg(a, 0, ctx)?;
        Ok(host(|h| match key.as_str() {
            "url" => s(h.base.as_str()),
            "scale" => JsValue::from(css::device_scale() as f64),
            "width" => JsValue::from(h.viewport.0 as f64),
            "height" => JsValue::from(h.viewport.1 as f64),
            "agent" => s(crate::net::USER_AGENT),
            "quirks" => JsValue::from(h.dom.quirks),
            _ => JsValue::undefined(),
        }))
    }));
    // __extGet(id) -> JSON text saved by an extension, __extSet(id, text)
    v.push(("__extGet", |_, a, ctx| Ok(s(&crate::ext::stored(&str_arg(a, 0, ctx)?)))));
    v.push(("__extSet", |_, a, ctx| {
        crate::ext::store(&str_arg(a, 0, ctx)?, &str_arg(a, 1, ctx)?);
        Ok(JsValue::undefined())
    }));
    v.push(("__navigate", |_, a, ctx| {
        let to = str_arg(a, 0, ctx)?;
        host(|h| h.nav = h.base.join(to.trim()).ok().map(|u| (u, None)));
        Ok(JsValue::undefined())
    }));
    v.push(("__scrollTo", |_, a, ctx| {
        let y = a.first().map(|v| v.to_number(ctx)).transpose()?.unwrap_or(0.0);
        host(|h| h.scroll_to = Some(if y.is_finite() { y.max(0.0) as f32 } else { 0.0 }));
        Ok(JsValue::undefined())
    }));
    v.push(("__resolve", |_, a, ctx| {
        let rel = str_arg(a, 0, ctx)?;
        let node = id_arg(a, 1);
        Ok(host(|h| match node {
            Some(n) => h.base_of(n),
            None => h.base.clone(),
        }
        .join(rel.trim())
        .map(|u| s(u.as_str()))
        .unwrap_or(s(&rel))))
    }));
    // __checked(id) -> bool|null, __setChecked(id, bool)
    v.push(("__checked", |_, a, _| {
        let Some(n) = id_arg(a, 0) else { return Ok(JsValue::null()) };
        Ok(host(|h| h.dom.element(n).and_then(|e| e.checked).map(JsValue::from).unwrap_or(JsValue::null())))
    }));
    v.push(("__setChecked", |_, a, _| {
        let on = a.get(1).is_some_and(|v| v.to_boolean());
        if let Some(n) = id_arg(a, 0) {
            host(|h| {
                if let NodeData::Element(e) = &mut h.dom.nodes[n].data {
                    e.checked = Some(on);
                    h.touch_in(n);
                }
            });
        }
        Ok(JsValue::undefined())
    }));
    // __activation(id) -> [kind, node, extra] or null: what a click on an element does.
    v.push(("__activation", |_, a, ctx| {
        use crate::interact::Action;
        let Some(n) = id_arg(a, 0) else { return Ok(JsValue::null()) };
        let (kind, node, extra) = match host(|h| crate::interact::activation(&h.dom, n)) {
            Action::None => return Ok(JsValue::null()),
            Action::Link(a) => ("link", a, None),
            Action::Submit(f, b) => ("submit", f, Some(b)),
            Action::Reset(f) => ("reset", f, None),
            Action::Toggle(d) => ("toggle", d, None),
            Action::Control(c) => ("control", c, None),
        };
        Ok(JsArray::from_iter([s(kind), JsValue::from(node as f64), opt_id(extra)], ctx).into())
    }));
    // __submit(form, submitter): go where the form sends its data.
    v.push(("__submit", |_, a, _| {
        if let Some(f) = id_arg(a, 0) {
            let by = id_arg(a, 1);
            host(|h| h.nav = crate::forms::submission(&h.dom, f, by, &h.base).or(h.nav.take()));
        }
        Ok(JsValue::undefined())
    }));
    // __focus(id|null, fromScript)
    v.push(("__focus", |_, a, _| {
        let n = id_arg(a, 0);
        host(|h| {
            if h.dom.ui.focus != n {
                h.dom.ui.focus = n;
                h.dom.ui.scroll = (0.0, 0.0);
                let len = n.map_or(0, |n| crate::forms::raw(&h.dom, n).chars().count());
                (h.dom.ui.caret, h.dom.ui.anchor) = (len, len);
                h.styles.clear();
                h.complete.clear();
                h.layouts.clear();
            }
        });
        Ok(JsValue::undefined())
    }));
    // __animate(id, animation, keyframes css|null, easing, [duration, delay, iterations, direction, fill, current time, paused])
    v.push(("__animate", |_, a, ctx| {
        let Some(n) = id_arg(a, 0) else { return Ok(JsValue::undefined()) };
        let which = a.get(1).map(|v| v.to_number(ctx)).transpose()?.unwrap_or(0.0) as u32;
        let mut t = [0.0f64; 7];
        if let Some(o) = a.get(4).and_then(|v| v.as_object()) {
            for (i, x) in t.iter_mut().enumerate() {
                *x = o.get(i as u32, ctx)?.to_number(ctx)?;
            }
        }
        let text = |i: usize, ctx: &mut Context| match a.get(i) {
            Some(v) if !v.is_null_or_undefined() => v.to_string(ctx).map(|s| Some(s.to_std_string_lossy())),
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
        Ok(JsValue::undefined())
    }));
    // __selection(id) -> [start, end] in UTF-16 units if the element is being typed into, else null
    v.push(("__selection", |_, a, ctx| {
        let Some(n) = id_arg(a, 0) else { return Ok(JsValue::null()) };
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
            Some((x, y)) => JsArray::from_iter([JsValue::from(x), JsValue::from(y)], ctx).into(),
            None => JsValue::null(),
        })
    }));
    v.push(("__setSelection", |_, a, ctx| {
        let at = |i: usize, ctx: &mut Context| a.get(i).map(|v| v.to_number(ctx)).transpose().map(|v| v.unwrap_or(0.0).max(0.0) as usize);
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
        Ok(JsValue::undefined())
    }));
    // __selected(option) -> bool, __select(option, on)
    v.push(("__selected", |_, a, _| Ok(JsValue::from(id_arg(a, 0).is_some_and(|n| host(|h| crate::forms::selected(&h.dom, n)))))));
    v.push(("__select", |_, a, _| {
        let on = a.get(1).is_some_and(|v| v.to_boolean());
        if let Some(n) = id_arg(a, 0) {
            host(|h| {
                crate::forms::select(&mut h.dom, n, on);
                h.touch();
            });
        }
        Ok(JsValue::undefined())
    }));
    // Form control state: __value(id), __setValue(id, text), __validity(id) -> flags or -1,
    // __custom(id) -> message, __setCustom(id, message)
    v.push(("__value", |_, a, _| Ok(id_arg(a, 0).map(|n| s(&host(|h| crate::forms::value(&h.dom, n)))).unwrap_or(s("")))));
    v.push(("__setValue", |_, a, ctx| {
        let text = str_arg(a, 1, ctx)?;
        if let Some(n) = id_arg(a, 0) {
            host(|h| {
                let len = text.chars().count();
                if h.dom.ui.focus == Some(n) && crate::forms::raw(&h.dom, n) != text {
                    (h.dom.ui.caret, h.dom.ui.anchor) = (len, len);
                }
                h.dom.values.insert(n, text);
                h.touch();
            });
        }
        Ok(JsValue::undefined())
    }));
    v.push(("__resetValue", |_, a, _| {
        if let Some(n) = id_arg(a, 0) {
            host(|h| {
                h.dom.values.remove(&n);
                h.dom.custom_errors.remove(&n);
                if let NodeData::Element(e) = &mut h.dom.nodes[n].data {
                    e.checked = None;
                }
                h.touch();
            });
        }
        Ok(JsValue::undefined())
    }));
    v.push(("__validity", |_, a, _| {
        Ok(JsValue::from(id_arg(a, 0).and_then(|n| host(|h| crate::forms::validity(&h.dom, n))).map(|f| f as i32).unwrap_or(-1)))
    }));
    v.push(("__custom", |_, a, _| Ok(id_arg(a, 0).map(|n| s(host(|h| h.dom.custom_errors.get(&n).cloned().unwrap_or_default()).as_str())).unwrap_or(s("")))));
    v.push(("__setCustom", |_, a, ctx| {
        let text = str_arg(a, 1, ctx)?;
        if let Some(n) = id_arg(a, 0) {
            host(|h| {
                h.dom.custom_errors.insert(n, text);
                h.touch();
            });
        }
        Ok(JsValue::undefined())
    }));
    // __rect(id) -> [left, top, right, bottom] of the border box then of the padding box, or null if the node has no box
    v.push(("__rect", |_, a, ctx| {
        let Some(n) = id_arg(a, 0) else { return Ok(JsValue::null()) };
        Ok(match host(|h| h.rect_of(n)) {
            Some([b, p]) => JsArray::from_iter([b.0, b.1, b.2, b.3, p.0, p.1, p.2, p.3].map(|v| JsValue::from(v as f64)), ctx).into(),
            None => JsValue::null(),
        })
    }));
    v.push(("__computed", |_, a, ctx| {
        let prop = str_arg(a, 1, ctx)?;
        let Some(n) = id_arg(a, 0) else { return Ok(JsValue::undefined()) };
        Ok(host(|h| {
            let Some(st) = h.style_of(n) else { return JsValue::undefined() };
            // Of a box that is shown, the size it came out at.
            if matches!(prop.as_str(), "width" | "height") && !matches!(st.display, css::Display::None | css::Display::Contents) && h.rect_of(n).is_some() {
                let mut root = n;
                while let Some(p) = h.dom.up(root) {
                    root = p;
                }
                let used = h.layouts.get(&root).and_then(|l| l.as_deref()).and_then(|l| crate::layout::used_size(l, n));
                if let Some((w, tall)) = used {
                    return s(&px(if prop == "width" { w } else { tall }));
                }
            }
            computed(&st, &prop).map(|v| s(&v)).unwrap_or(JsValue::undefined())
        }))
    }));
    // __textRects(text node, from, to) -> [left, top, right, bottom, ...]; offsets count UTF-16 units
    v.push(("__textRects", |_, a, ctx| {
        let Some(n) = id_arg(a, 0) else { return Ok(JsValue::null()) };
        let at = |i: usize| a.get(i).and_then(|v| v.as_number()).unwrap_or(0.0) as usize;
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
        Ok(JsArray::from_iter(rects.into_iter().flat_map(|r| [r.0, r.1, r.2, r.3]).map(|v| JsValue::from(v as f64)), ctx).into())
    }));
    // __loadDoc(url, frame|null) -> [id, kind]: a new document node holding the parsed resource.
    // kind is "html" or "xml", or "" when nothing could be shown (the document is then empty HTML).
    v.push(("__loadDoc", |_, a, ctx| {
        let rel = str_arg(a, 0, ctx)?;
        let frame = id_arg(a, 1);
        let (id, kind) = host(|h| {
            let doc = h.dom.create(NodeData::Document);
            if let Some(f) = frame {
                h.dom.frames.insert(doc, f);
            }
            let mut kind = "";
            let url = if rel.trim().is_empty() { None } else { frame.map_or_else(|| h.base.clone(), |f| h.base_of(f)).join(rel.trim()).ok().filter(|u| u.scheme() != "about") };
            // The documents of other origins are not for this page to see.
            let url = url.filter(|u| !matches!(u.scheme(), "http" | "https") || u.origin() == h.base.origin());
            if let Some(r) = url.and_then(|u| h.net().fetch(&u).ok()) {
                h.dom.addresses.insert(doc, r.url.clone());
                let ty = r.content_type.to_ascii_lowercase();
                if ty.contains("xml") && !ty.starts_with("text/html") {
                    kind = "xml";
                    match crate::xml::parse(&r.bytes) {
                        Ok(parsed) => {
                            for &c in &parsed.nodes[Dom::ROOT].children {
                                let k = import(&parsed, c, &mut h.dom);
                                h.dom.append(doc, k);
                            }
                        }
                        Err(msg) => {
                            // Not well formed: the document holds only a description of the error.
                            let ns = Some("http://www.mozilla.org/newlayout/xml/parsererror.xml".into());
                            let root = h.dom.create(NodeData::Element(Element { ns, ..Element::new("parsererror", Vec::new()) }));
                            let text = h.dom.create(NodeData::Text(format!("XML parsing error: {msg}")));
                            h.dom.append(root, text);
                            h.dom.append(doc, root);
                        }
                    }
                } else if ty.contains("html") {
                    kind = "html";
                    let parsed = crate::html::parse(&decode_text(&r.bytes, &r.content_type));
                    for &c in &parsed.nodes[Dom::ROOT].children {
                        let k = import(&parsed, c, &mut h.dom);
                        h.dom.append(doc, k);
                    }
                }
            }
            if kind.is_empty() {
                let html = h.dom.create(NodeData::Element(Element::new("html", Vec::new())));
                h.dom.append(doc, html);
                for tag in ["head", "body"] {
                    let k = h.dom.create(NodeData::Element(Element::new(tag, Vec::new())));
                    h.dom.append(html, k);
                }
            }
            (doc, kind)
        });
        Ok(JsArray::from_iter([JsValue::from(id as f64), s(kind)], ctx).into())
    }));
    // __fetch(url, method, body, headersJson, binary) -> [status, contentType, body, finalUrl, headersJson] or null.
    // Bodies cross as byte strings (one character per byte) when binary is set, else as text.
    v.push(("__fetch", |_, a, ctx| {
        let rel = str_arg(a, 0, ctx)?;
        let method = match a.get(1) {
            Some(v) if !v.is_null_or_undefined() => v.to_string(ctx)?.to_std_string_lossy().to_ascii_uppercase(),
            _ => "GET".to_string(),
        };
        let body = match a.get(2) {
            Some(v) if !v.is_null_or_undefined() => Some(bytes_arg(a, 2, ctx)?),
            _ => None,
        };
        let headers: Vec<(String, String)> = match a.get(3) {
            Some(v) if !v.is_null_or_undefined() => serde_json::from_str::<Vec<(String, String)>>(&v.to_string(ctx)?.to_std_string_lossy()).unwrap_or_default(),
            _ => Vec::new(),
        };
        let binary = a.get(4).is_some_and(|v| v.to_boolean());
        let (mode, credentials) = (a.get(5).map(|v| v.to_string(ctx)).transpose()?.map(|m| mode_of(&m.to_std_string_lossy())), a.get(6).map(|v| v.to_string(ctx)).transpose()?.map(|m| credentials_of(&m.to_std_string_lossy())));
        let t = Instant::now();
        let res = host(|h| {
            let url = h.base.join(rel.trim()).ok()?;
            // Only a page's own requests come with a mode; the rest are for scripts and styles.
            match (mode, credentials) {
                (Some(m), Some(c)) => h.net().for_script(&url, &method, &headers, body.as_deref(), m, c).ok(),
                _ => h.net().request(&url, &method, &headers, body.as_deref()).ok(),
            }
        });
        if std::env::var_os("BROWSER_TRACE").is_some() {
            eprintln!("[trace] script fetch: {:.0} ms {method} {}", t.elapsed().as_secs_f64() * 1000.0, rel.chars().take(100).collect::<String>());
        }
        Ok(response(res, binary, ctx))
    }));
    // __send(url, method, body, headers) -> a number under which `__arrived` gives the answer, or 0
    v.push(("__send", |_, a, ctx| {
        let (rel, method) = (str_arg(a, 0, ctx)?, str_arg(a, 1, ctx)?.to_ascii_uppercase());
        let body = match a.get(2) {
            Some(v) if !v.is_null_or_undefined() => Some(bytes_arg(a, 2, ctx)?),
            _ => None,
        };
        let headers = serde_json::from_str::<Vec<(String, String)>>(&str_arg(a, 3, ctx)?).unwrap_or_default();
        let (mode, credentials) = (mode_of(&str_arg(a, 4, ctx)?), credentials_of(&str_arg(a, 5, ctx)?));
        let id = host(|h| h.base.join(rel.trim()).ok().map(|url| crate::loads::send(h.net(), url, &method, headers, body, mode, credentials)));
        Ok(JsValue::from(id.unwrap_or(0)))
    }));
    // __arrived(wait) -> [number, answer, its text] for a request, true for an image, or null if nothing came within `wait` ms
    v.push(("__arrived", |_, a, ctx| {
        let wait = a.first().map(|v| v.to_number(ctx)).transpose()?.unwrap_or(0.0).max(0.0);
        Ok(match crate::loads::arrived(std::time::Duration::from_secs_f64(wait / 1000.0)) {
            None => JsValue::null(),
            Some(crate::loads::Arrival::Image) => {
                host(|h| h.touch());
                JsValue::from(true)
            }
            Some(crate::loads::Arrival::Socket(id, what)) => {
                use crate::socket::Said;
                let (kind, data, more, clean) = match what {
                    Said::Open(p) => ("open", s(&p), JsValue::null(), true),
                    Said::Text(t) => ("text", s(&t), JsValue::null(), true),
                    Said::Bytes(b) => ("bytes", byte_string(&b), JsValue::null(), true),
                    Said::Closed(code, why, clean) => ("close", JsValue::from(code as i32), s(&why), clean),
                };
                JsArray::from_iter([JsValue::from(id), s(kind), data, more, JsValue::from(clean)], ctx).into()
            }
            Some(crate::loads::Arrival::Data(id, r)) => {
                let answer = response(r, true, ctx);
                JsArray::from_iter([JsValue::from(id), answer], ctx).into()
            }
        })
    }));
    // __socket(url, protocols) -> a number under which `__arrived` tells what comes of it
    v.push(("__socket", |_, a, ctx| {
        let (at, protocols) = (str_arg(a, 0, ctx)?, str_arg(a, 1, ctx)?);
        Ok(match Url::parse(&at) {
            Ok(u) => JsValue::from(host(|h| crate::loads::connect(h.net(), u, protocols))),
            Err(_) => JsValue::from(0),
        })
    }));
    // __say(number, kind, data, reason): send text or bytes on a socket, or close it
    v.push(("__say", |_, a, ctx| {
        use crate::socket::Say;
        let id = a.first().map(|v| v.to_number(ctx)).transpose()?.unwrap_or(0.0) as u32;
        let what = match str_arg(a, 1, ctx)?.as_str() {
            "text" => Say::Text(str_arg(a, 2, ctx)?),
            "bytes" => Say::Bytes(bytes_arg(a, 2, ctx)?),
            _ => Say::Close(str_arg(a, 2, ctx)?.parse().unwrap_or(1005), str_arg(a, 3, ctx)?),
        };
        crate::loads::say(id, what);
        Ok(JsValue::undefined())
    }));
    v.push(("__cookies", |_, _, _| Ok(s(&host(|h| crate::cookies::for_script(&h.base))))));
    v.push(("__setCookie", |_, a, ctx| {
        let text = str_arg(a, 0, ctx)?;
        host(|h| crate::cookies::set_by_script(&h.base, &text));
        Ok(JsValue::undefined())
    }));
    v.push(("__busy", |_, _, _| Ok(JsValue::from(crate::loads::busy()))));
    // __image(id) -> [state, width, height, address]: 0 no image, 1 on its way, 2 here, 3 broken
    v.push(("__image", |_, a, ctx| {
        let Some(n) = id_arg(a, 0) else { return Ok(JsValue::null()) };
        let (state, size, url) = host(|h| {
            css::set_media_viewport(h.viewport.0, h.viewport.1);
            let Some((src, density)) = crate::loads::image_source(&h.dom, n) else { return (0, (0.0, 0.0), String::new()) };
            let Ok(u) = h.base_of(n).join(&src) else { return (3, (0.0, 0.0), src) };
            let cors = crate::loads::image_cors(&h.dom, n);
            match crate::loads::image(h.net(), &u, density, cors) {
                None => (1, (0.0, 0.0), u.into()),
                Some(Some(i)) => (2, i.natural(), u.into()),
                Some(None) => (3, (0.0, 0.0), u.into()),
            }
        });
        Ok(JsArray::from_iter([JsValue::from(state), JsValue::from(size.0.round()), JsValue::from(size.1.round()), s(&url)], ctx).into())
    }));
    // __cv(canvas, what, numbers...): the 2D drawing calls; see canvas.rs
    v.push(("__cv", |_, a, ctx| {
        let mut n = [0.0f64; 16];
        let count = a.len().saturating_sub(2).min(16);
        for (i, x) in n[..count].iter_mut().enumerate() {
            *x = a[i + 2].to_number(ctx)?;
        }
        Ok(crate::canvas::op(number(a, 0, ctx)? as u64, number(a, 1, ctx)? as u32, &n[..count]).map_or(JsValue::undefined(), JsValue::from))
    }));
    // __cvs(canvas, what, text, numbers...) -> what scripts read back, or null
    v.push(("__cvs", |_, a, ctx| {
        let text = str_arg(a, 2, ctx)?;
        let n: Vec<f64> = a.iter().skip(3).map(|v| v.to_number(ctx)).collect::<JsResult<_>>()?;
        let (key, code) = (number(a, 0, ctx)? as u64, number(a, 1, ctx)? as u32);
        let got = host(|h| crate::canvas::say(key, code, &text, &n, h.fonts()));
        Ok(got.map_or(JsValue::null(), |t| s(&t)))
    }));
    // __cvDraw(canvas, from a canvas?, source, numbers...): draw a picture; false if there is none
    v.push(("__cvDraw", |_, a, ctx| {
        let n: Vec<f64> = a.iter().skip(3).map(|v| v.to_number(ctx)).collect::<JsResult<_>>()?;
        let Some(img) = picture(a, 1, ctx)? else { return Ok(false.into()) };
        crate::canvas::draw(number(a, 0, ctx)? as u64, img, &n);
        Ok(true.into())
    }));
    // __cvPattern(canvas, stroke?, from a canvas?, source, repeat x, repeat y, matrix...)
    v.push(("__cvPattern", |_, a, ctx| {
        let n: Vec<f64> = a.iter().skip(6).map(|v| v.to_number(ctx)).collect::<JsResult<_>>()?;
        let Some(img) = picture(a, 2, ctx)? else { return Ok(false.into()) };
        crate::canvas::pattern(number(a, 0, ctx)? as u64, number(a, 1, ctx)? as usize, img, (a[4].to_boolean(), a[5].to_boolean()), &n);
        Ok(true.into())
    }));
    // __cvRead(canvas, x, y, w, h) -> ArrayBuffer, or null when the page may not look
    v.push(("__cvRead", |_, a, ctx| {
        let key = number(a, 0, ctx)? as u64;
        if !crate::canvas::readable(key) {
            return Ok(JsValue::null());
        }
        let n = [number(a, 1, ctx)?, number(a, 2, ctx)?, number(a, 3, ctx)?, number(a, 4, ctx)?];
        buffer(&crate::canvas::read(key, n[0] as i64, n[1] as i64, n[2] as usize, n[3] as usize), ctx)
    }));
    // __cvWrite(canvas, ArrayBuffer, w, x, y, left, top, right, bottom)
    v.push(("__cvWrite", |_, a, ctx| {
        let Some(data) = a.get(1).and_then(|v| v.as_object()) else { return Ok(JsValue::undefined()) };
        let n: Vec<i64> = a.iter().skip(2).map(|v| v.to_number(ctx).map(|n| n as i64)).collect::<JsResult<_>>()?;
        let data = boa_engine::object::builtins::JsArrayBuffer::from_object(data.clone())?;
        if let Some(d) = data.data() {
            crate::canvas::write(number(a, 0, ctx)? as u64, &d, n[0] as usize, n[1], n[2], (n[3], n[4], n[5], n[6]));
        }
        Ok(JsValue::undefined())
    }));
    // __cvEncode(canvas, type, quality) -> [type, ArrayBuffer], null when there is nothing to
    // encode, false when the page may not look
    v.push(("__cvEncode", |_, a, ctx| {
        let key = number(a, 0, ctx)? as u64;
        if !crate::canvas::readable(key) {
            return Ok(false.into());
        }
        let (kind, quality) = (str_arg(a, 1, ctx)?, number(a, 2, ctx)?);
        match crate::canvas::encode(key, &kind, quality) {
            Some((kind, bytes)) if a.get(3).is_some_and(|v| v.to_boolean()) => Ok(s(&format!("data:{kind};base64,{}", crate::socket::base64(&bytes)))),
            Some((kind, bytes)) => {
                let b = buffer(&bytes, ctx)?;
                Ok(JsArray::from_iter([s(kind), b], ctx).into())
            }
            None => Ok(JsValue::null()),
        }
    }));
    // __cvDecode(canvas, bytes) -> [w, h]: put a picture file on a new surface
    v.push(("__cvDecode", |_, a, ctx| {
        let key = number(a, 0, ctx)?;
        let bytes = bytes_arg(a, 1, ctx)?;
        let Some(img) = std::panic::catch_unwind(|| crate::page::decode_image(&bytes)).ok().flatten() else { return Ok(JsValue::null()) };
        let (w, h) = img.natural();
        let (w, h) = (w.round(), h.round());
        crate::canvas::op(key as u64, 0, &[w as f64, h as f64]);
        crate::canvas::draw(key as u64, Rc::new(img), &[0.0, 0.0]);
        Ok(JsArray::from_iter([JsValue::from(w), JsValue::from(h)], ctx).into())
    }));
    // __settleImages(): wait for every image asked for
    v.push(("__settleImages", |_, _, _| {
        crate::loads::settle_images();
        Ok(JsValue::undefined())
    }));
    // __module(code, address) -> a promise for the module having run
    v.push(("__module", |_, a, ctx| {
        let (code, at) = (str_arg(a, 0, ctx)?, str_arg(a, 1, ctx)?);
        let url = Url::parse(&at).unwrap_or_else(|_| base());
        let Some(loader) = ctx.downcast_module_loader::<crate::modules::Loader>() else { return Ok(JsValue::undefined()) };
        let realm = realm_arg(a, 2, ctx);
        let m = loader.parse(&realm, &code, &url, ctx)?;
        Ok(m.load_link_evaluate(ctx).into())
    }));
    // __importMap(json, address, global): the import map of a frame
    v.push(("__importMap", |_, a, ctx| {
        let (json, at) = (str_arg(a, 0, ctx)?, str_arg(a, 1, ctx)?);
        let url = Url::parse(&at).unwrap_or_else(|_| base());
        let realm = realm_arg(a, 2, ctx);
        if let Some(loader) = ctx.downcast_module_loader::<crate::modules::Loader>() {
            loader.import_map(&realm, &json, &url).map_err(|e| boa_engine::JsNativeError::syntax().with_message(e))?;
        }
        Ok(JsValue::undefined())
    }));
    // __world() -> the global object of a new world, with language built-ins of its own
    v.push(("__world", |_, _, ctx| {
        let realm = ctx.create_realm()?;
        let was = ctx.enter_realm(realm.clone());
        let global = ctx.global_object();
        ctx.enter_realm(was);
        if !ctx.has_data::<Worlds>() {
            ctx.insert_data(Worlds::default());
        }
        if let Some(w) = ctx.get_data::<Worlds>() {
            w.0.borrow_mut().push((global.clone(), realm));
        }
        Ok(global.into())
    }));
    // __runIn(global, code, address): run a script in a frame's world
    v.push(("__runIn", |_, a, ctx| {
        let (code, at) = (str_arg(a, 1, ctx)?, str_arg(a, 2, ctx)?);
        let realm = realm_arg(a, 0, ctx);
        let code = without_markers(&code);
        // Entered for parsing too: the parser notes the script's names in the scope of the current realm.
        let was = ctx.enter_realm(realm.clone());
        let out = boa_engine::Script::parse(Source::from_bytes(code.as_bytes()).with_path(std::path::Path::new(&at)), Some(realm), ctx).and_then(|s| s.evaluate(ctx));
        ctx.enter_realm(was);
        out
    }));
    // __dropDoc(id): a frame has gone, or shows something else
    v.push(("__dropDoc", |_, a, _| {
        if let Some(n) = id_arg(a, 0) {
            host(|h| {
                h.changed_in(n);
                h.forget_doc(n);
                h.engines.remove(&n);
                h.dom.addresses.remove(&n);
                h.dom.frames.remove(&n);
            });
        }
        Ok(JsValue::undefined())
    }));
    // __urlParse(href, base) -> [href, protocol, username, password, hostname, port, pathname, search, hash, origin] or null
    v.push(("__urlParse", |_, a, ctx| {
        let href = str_arg(a, 0, ctx)?;
        let base = match a.get(1) {
            Some(v) if !v.is_null_or_undefined() => match Url::parse(v.to_string(ctx)?.to_std_string_lossy().trim()) {
                Ok(b) => Some(b),
                Err(_) => return Ok(JsValue::null()),
            },
            _ => None,
        };
        let parsed = match &base {
            Some(b) => b.join(href.trim()),
            None => Url::parse(href.trim()),
        };
        let Ok(u) = parsed else { return Ok(JsValue::null()) };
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
        Ok(JsArray::from_iter(parts.iter().map(|p| s(p)), ctx).into())
    }));
    // __media(query) -> whether a media query list matches the window
    v.push(("__media", |_, a, ctx| Ok(JsValue::from(css::media_attr_matches(&str_arg(a, 0, ctx)?)))));
    // __cssSupports(condition) -> whether an @supports condition holds
    v.push(("__cssSupports", |_, a, ctx| Ok(JsValue::from(crate::cssx::supports(&css::tokenize(&str_arg(a, 0, ctx)?))))));
    // __random(n) -> n random bytes as a byte string
    v.push(("__random", |_, a, ctx| {
        let n = a.first().map(|v| v.to_number(ctx)).transpose()?.unwrap_or(0.0).clamp(0.0, 65536.0) as usize;
        let mut buf = vec![0u8; n];
        ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut buf).map_err(|_| boa_engine::JsNativeError::error().with_message("no source of randomness"))?;
        Ok(byte_string(&buf))
    }));
    // __digest(algorithm, bytes) -> the hash as a byte string, or null for an unknown algorithm
    v.push(("__digest", |_, a, ctx| {
        let name = str_arg(a, 0, ctx)?.to_ascii_uppercase();
        let data = bytes_arg(a, 1, ctx)?;
        let alg = match name.as_str() {
            "SHA-1" => &ring::digest::SHA1_FOR_LEGACY_USE_ONLY,
            "SHA-256" => &ring::digest::SHA256,
            "SHA-384" => &ring::digest::SHA384,
            "SHA-512" => &ring::digest::SHA512,
            _ => return Ok(JsValue::null()),
        };
        Ok(byte_string(ring::digest::digest(alg, &data).as_ref()))
    }));
    // __storeGet() -> the JSON text this origin saved with localStorage; __storeSet(json)
    v.push(("__storeGet", |_, _, _| Ok(s(&host(|h| storage_file(&h.base)).and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_else(|| "{}".into())))));
    v.push(("__storeSet", |_, a, ctx| {
        let json = str_arg(a, 0, ctx)?;
        if let Some(f) = host(|h| storage_file(&h.base)) {
            if let Some(dir) = f.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(f, json);
        }
        Ok(JsValue::undefined())
    }));
    // __setUrl(url): the document's address changed without a load (history.pushState, a fragment change)
    v.push(("__setUrl", |_, a, ctx| {
        let to = str_arg(a, 0, ctx)?;
        Ok(JsValue::from(host(|h| match h.base.join(to.trim()) {
            Ok(u) => {
                h.base = u.clone();
                h.url_change = Some(u);
                true
            }
            Err(_) => false,
        })))
    }));
    // __historyGo(delta): ask the window to move through its own history
    v.push(("__historyGo", |_, a, ctx| {
        let d = a.first().map(|v| v.to_number(ctx)).transpose()?.unwrap_or(0.0) as i32;
        host(|h| h.history_go = Some(d));
        Ok(JsValue::undefined())
    }));
    v
}

impl Js {
    pub fn new() -> Js {
        let console = CONSOLE.load(std::sync::atomic::Ordering::Relaxed);
        let loader = Rc::new(crate::modules::Loader::default());
        let mut ctx = Context::builder().module_loader(loader.clone()).build().unwrap_or_default();
        // A page that never stops looping must not hang the browser.
        ctx.runtime_limits_mut().set_loop_iteration_limit(200_000_000);
        ctx.runtime_limits_mut().set_recursion_limit(6000);
        ctx.runtime_limits_mut().set_stack_size_limit(1 << 20);
        let profile = std::env::var_os("BROWSER_TRACE").is_some();
        for (name, f) in natives() {
            let native = if profile {
                // Time what the page's scripts spend inside the browser, by entry point.
                NativeFunction::from_copy_closure(move |this, args, ctx| {
                    let t = Instant::now();
                    let r = f(this, args, ctx);
                    let spent = t.elapsed().as_secs_f64();
                    PROFILE.with(|p| {
                        let mut p = p.borrow_mut();
                        let slot = p.entry(name).or_insert((0, 0.0));
                        slot.0 += 1;
                        slot.1 += spent;
                    });
                    r
                })
            } else {
                NativeFunction::from_fn_ptr(f)
            };
            let _ = ctx.register_global_callable(JsString::from(name), 0, native);
        }
        Js { ctx, loader, console, start: Instant::now(), kept: Default::default(), images: Default::default(), outer: false, linked: HashMap::new(), engines: HashMap::new(), nav: None, scroll_to: None, url_change: None, history_go: None }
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
            linked: std::mem::take(&mut self.linked),
            nav: None,
            scroll_to: None,
            url_change: None,
            history_go: None,
        };
        HOST.with(|h| *h.borrow_mut() = Some(state));
        let out = f(self);
        let state = HOST.with(|h| h.borrow_mut().take()).expect("script host vanished");
        *dom = state.dom;
        self.kept = Kept { styles: state.styles, layouts: state.layouts, complete: state.complete, scoped: state.scoped, sizes: state.sizes };
        self.outer = state.outer;
        self.linked = state.linked;
        self.engines = state.engines;
        if state.nav.is_some() {
            self.nav = state.nav;
        }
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
        let mut out = HashMap::new();
        host(|h| {
            let docs: HashMap<NodeId, NodeId> = h.dom.frames.iter().map(|(d, f)| (*f, *d)).collect();
            let mut todo = Vec::new();
            crate::frames::holes(top, &docs, &mut todo);
            while let Some((el, doc, size)) = todo.pop() {
                if h.viewport_of(doc) != size {
                    h.forget_doc(doc);
                }
                h.sizes.insert(doc, size);
                let first = h.dom.nodes[doc].children.iter().copied().find(|&c| h.dom.element(c).is_some());
                let Some(first) = first else { continue };
                h.rect_of(first);
                let (Some(Some(root)), Some(tree)) = (h.layouts.get(&doc).cloned(), h.styles.get(&doc)) else { continue };
                crate::frames::holes(&root, &docs, &mut todo);
                let base = h.base_of(doc);
                out.insert(el, crate::frames::Shown::new(&h.dom, doc, root, tree, size, base));
            }
        });
        out
    }

    /// Install the DOM API. Must be called inside `enter`, once.
    pub fn boot(&mut self) {
        self.exec(PRELUDE, "dom.js");
    }

    pub fn exec(&mut self, src: &str, name: &str) {
        let src = without_markers(src);
        if let Err(e) = self.ctx.eval(Source::from_bytes(src.as_bytes())) {
            self.report(name, &e.to_string());
        }
        self.jobs();
    }

    fn jobs(&mut self) {
        if let Err(e) = self.ctx.run_jobs() {
            self.report("job", &e.to_string());
        }
    }

    fn report(&self, origin: &str, msg: &str) {
        if self.console {
            eprintln!("[js error] {origin}: {msg}");
        }
    }

    /// Call a function on the global object by name.
    pub fn call(&mut self, name: &str, args: &[JsValue]) -> JsValue {
        let global = self.ctx.global_object();
        let out = match global.get(JsString::from(name), &mut self.ctx) {
            Ok(f) => match f.as_callable() {
                Some(f) => f.call(&JsValue::undefined(), args, &mut self.ctx),
                None => Ok(JsValue::undefined()),
            },
            Err(e) => Err(e),
        };
        let out = out.unwrap_or_else(|e| {
            self.report(name, &e.to_string());
            JsValue::undefined()
        });
        self.jobs();
        out
    }

    /// Run a script from the page's markup, and tell its element how that went.
    pub fn run_page_script(&mut self, script: &crate::page::PageScript) {
        use crate::page::ScriptKind;
        let node = JsValue::from(script.node as f64);
        let Some(code) = &script.code else {
            self.report(script.url.as_str(), "could not be fetched");
            self.call("__scriptDone", &[node, JsValue::from(false)]);
            return;
        };
        match script.kind {
            ScriptKind::ImportMap => {
                let base = base();
                if let Err(e) = self.loader.import_map(self.ctx.realm(), code, &base) {
                    self.report("import map", &e);
                }
            }
            ScriptKind::Module => {
                self.call("__runModule", &[node, s(code), s(script.url.as_str())]);
            }
            ScriptKind::Classic => {
                self.call("__setCurrentScript", &[node.clone()]);
                self.exec(code, if script.external { script.url.as_str() } else { "inline script" });
                self.call("__setCurrentScript", &[JsValue::null()]);
                if script.external {
                    self.call("__scriptDone", &[node, JsValue::from(true)]);
                }
            }
        }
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
            self.call("__content", &[s(&e.id), s(&e.manifest), s(&e.messages), s(&inj.js_start), s(&inj.js_end), s(&e.name)]);
        }
    }

    pub fn content_scripts_end(&mut self) {
        self.call("__contentEnd", &[]);
    }

    /// Fire DOMContentLoaded and load, then switch timers to the real clock: the page stays alive
    /// and `pump` runs whatever has come due.
    pub fn go_live(&mut self) {
        self.call("__fireLoad", &[]);
        self.call("__goLive", &[]);
    }

    /// Run the timers that are due, for at most a few milliseconds. Returns how long until the
    /// next one, in ms, or None when no timer is waiting.
    pub fn pump(&mut self) -> Option<f64> {
        self.call("__pump", &[]).as_number().filter(|d| *d >= 0.0)
    }

    /// Deliver an input event to a node. Returns false when the page cancelled the default action.
    pub fn input(&mut self, kind: &str, node: Option<NodeId>, x: f32, y: f32, detail: &str, mods: u32) -> bool {
        self.call("__input", &[s(kind), opt_id(node), JsValue::from(x as f64), JsValue::from(y as f64), s(detail), JsValue::from(mods)]).to_boolean()
    }

    /// Fire DOMContentLoaded and load, then run timers in virtual time until
    /// the queue is empty or the budget runs out.
    pub fn settle(&mut self, wall_ms: f64) {
        self.call("__fireLoad", &[]);
        // With an expression to evaluate, everything the page does may matter. For a picture it is
        // enough that nothing has changed for a while, whatever scripts go on polling.
        let thorough = EVAL.lock().is_ok_and(|e| e.is_some());
        let wall_ms = if thorough { wall_ms } else { wall_ms.min(10000.0) };
        let t = Instant::now();
        let mut changed = host(|h| std::mem::take(&mut h.dirty));
        let mut last = 0.0;
        while t.elapsed().as_secs_f64() * 1000.0 < wall_ms {
            let step = Instant::now();
            let Some(now) = self.call("__tick", &[]).as_number() else { break };
            if step.elapsed().as_millis() > 200 && std::env::var_os("BROWSER_TRACE").is_some() {
                eprintln!("[trace] a step of {} ms at {now:.0}, {:.0} ms after load: {}", step.elapsed().as_millis(), t.elapsed().as_secs_f64() * 1000.0, self.call("__lastStep", &[]).to_string(&mut self.ctx).map(|s| s.to_std_string_lossy()).unwrap_or_default());
            }
            if host(|h| std::mem::take(&mut h.dirty)) {
                changed = true;
                last = now;
            } else if !thorough && now - last > 3000.0 {
                break;
            }
        }
        host(|h| h.dirty |= changed);
        if let Some(code) = EVAL.lock().ok().and_then(|mut e| e.take()) {
            println!("{}", self.ask(&code));
        }
    }

    /// The value of an expression, as text.
    pub fn ask(&mut self, code: &str) -> String {
        match self.ctx.eval(Source::from_bytes(code.as_bytes())) {
            Ok(v) => v.to_string(&mut self.ctx).map(|s| s.to_std_string_lossy()).unwrap_or_default(),
            Err(e) => format!("eval error: {e}"),
        }
    }
}
