//! The documents in the frames of a page. They live in the page's own tree of nodes, each under a
//! document node of its own; the script host styles and lays them out (`Js::frames`).

use crate::css::{Color, Overflow};
use crate::dom::{Dom, NodeId};
use crate::layout::{self, FragKind, Kind, LBox, Replaced};
use crate::page::Page;
use crate::style::StyleTree;
use crate::map::HashMap;
use std::rc::Rc;
use url::Url;

pub mod hands;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod boxed_tests;
#[cfg(test)]
mod ways_tests;
#[cfg(test)]
mod led_tests;

/// What a frame shows.
pub struct Shown {
    pub doc: NodeId,
    pub root: Rc<LBox>,
    /// Behind the document; transparent unless its root or body has a background.
    pub bg: Color,
    pub height: f32,
    pub size: (f32, f32),
    pub scroll: f32,
    /// The user cannot scroll it: it says so itself, or the frame does.
    pub still: bool,
    pub base: Url,
    /// The background images its styles name.
    pub urls: Vec<String>,
}

impl Shown {
    pub fn new(dom: &Dom, doc: NodeId, root: Rc<LBox>, tree: &StyleTree, size: (f32, f32), base: Url) -> Shown {
        let of = |n: NodeId| tree.styles.get(n).cloned().flatten();
        let kid = |n: NodeId, tag: &str| dom.nodes[n].children.iter().copied().find(|&k| dom.element(k).is_some_and(|_| dom.tag(k) == tag));
        let html = dom.nodes[doc].children.iter().copied().find(|&k| dom.element(k).is_some());
        let bg = [html, html.and_then(|h| kid(h, "body"))].into_iter().flatten().filter_map(of).find(|s| s.background_color.a > 0 || !s.bg.images.is_empty()).map(|s| s.background_color);
        let mut urls = Vec::new();
        for n in dom.all_under(doc) {
            let styles = [of(n), tree.before.get(&n).cloned(), tree.after.get(&n).cloned()];
            for s in styles.iter().flatten() {
                urls.extend(s.bg.urls().chain(s.mask_image.iter().filter(|u| !u.starts_with('#'))).map(|u| u.to_string()));
            }
        }
        let height = layout::extent(&root).max(size.1);
        // The window takes what the root says of what sticks out, or what the body does if that says nothing.
        let said = [html, html.and_then(|h| kid(h, "body"))].into_iter().flatten().filter_map(of).map(|s| s.overflow_y).find(|o| *o != Overflow::Visible);
        let still = said.is_some_and(|o| !matches!(o, Overflow::Auto | Overflow::Scroll))
            || dom.frames.get(&doc).and_then(|&el| dom.element(el)?.attr("scrolling")).is_some_and(|s| s.eq_ignore_ascii_case("no") || s.eq_ignore_ascii_case("off"));
        let mut shown = Shown { doc, root, bg: bg.unwrap_or(Color { r: 0, g: 0, b: 0, a: 0 }), height, size, scroll: 0.0, still, base, urls };
        shown.scroll = dom.scrolls.get(&doc).map_or(0.0, |s| s.1).min(shown.most());
        shown
    }
}

fn boxes<'a>(b: &'a LBox, f: &mut dyn FnMut(&'a LBox)) {
    f(b);
    for a in b.lines.iter().flat_map(|l| &l.frags) {
        if let FragKind::Atomic(a) = &a.kind {
            boxes(a, f);
        }
    }
    b.children.iter().for_each(|c| boxes(c, f));
}

/// The boxes of frame elements that have a document to show: element, document and room.
pub fn holes(top: &LBox, docs: &HashMap<NodeId, NodeId>, out: &mut Vec<(NodeId, NodeId, (f32, f32))>) {
    boxes(top, &mut |b| {
        if let (Kind::Replaced(Replaced::Empty), Some(el)) = (&b.kind, b.node) {
            if let Some(&doc) = docs.get(&el) {
                out.push((el, doc, (b.w, b.h)));
            }
        }
    });
}

/// Where the content of an element's box starts.
pub(crate) fn place(top: &LBox, el: NodeId) -> Option<(f32, f32)> {
    let mut at = None;
    boxes(top, &mut |b| {
        if b.node == Some(el) && matches!(b.kind, Kind::Replaced(_)) {
            at = Some((b.x, b.y));
        }
    });
    at
}

impl Page {
    /// What is at a point of the page, looking into frames, and the point in the document it is in.
    pub(crate) fn find(&self, x: f32, y: f32) -> Option<(NodeId, (f32, f32))> {
        let mut top = self.root.as_ref()?;
        let mut n = layout::hit(top, x, y, self.view.0)?;
        let mut at = (x, y);
        while let Some(f) = self.frames.get(&n) {
            let Some(p) = place(top, n) else { break };
            let inner = (at.0 - p.0, at.1 - p.1 + f.scroll);
            // Beside all that is in the frame there is still its document.
            let Some(hit) = layout::hit(&f.root, inner.0, inner.1, f.scroll).or_else(|| self.root_in(n)) else { break };
            (top, n, at) = (&f.root, hit, inner);
        }
        // In a drawing, what is under the point is the shape drawn there.
        if let Some(shape) = self.shape_at(top, n, at) {
            n = shape;
        }
        Some((n, at))
    }

    /// The outermost element of the document in a frame.
    fn root_in(&self, el: NodeId) -> Option<NodeId> {
        let doc = *self.dom.frames.iter().find(|f| *f.1 == el)?.0;
        self.dom.nodes[doc].children.iter().copied().find(|&c| self.dom.element(c).is_some())
    }

    /// The shape of a drawing in the page that is under a point, if `n` is such a drawing.
    fn shape_at(&self, top: &LBox, n: NodeId, at: (f32, f32)) -> Option<NodeId> {
        self.dom.element(n).filter(|e| e.tag == "svg" && crate::svg::is_svg(e))?;
        let styles = self.styles.as_ref().filter(|_| self.dom.top(n) == Dom::ROOT)?;
        let mut r = None;
        boxes(top, &mut |b| {
            if b.node == Some(n) && matches!(b.kind, Kind::Replaced(_)) {
                r = Some((b.x, b.y, b.w, b.h));
            }
        });
        let (x, y, w, h) = r?;
        crate::svgdom::hit(&self.dom, styles, &self.images, n, (w, h), (at.0 - x, at.1 - y))
    }

    /// The same, for what is drawn in a box that it fills: the point counts from the corner of that box.
    pub(crate) fn find_in_box(&self, x: f32, y: f32) -> Option<(NodeId, (f32, f32))> {
        let mut top = self.root.as_ref()?;
        let mut n = layout::hit(top, x, y, self.view.0)?;
        let mut at = (x, y);
        while let Some(f) = self.frames.get(&n) {
            let p = place(top, n)?;
            let inner = (at.0 - p.0, at.1 - p.1 + f.scroll);
            let hit = layout::hit(&f.root, inner.0, inner.1, f.scroll)?;
            (top, n, at) = (&f.root, hit, inner);
        }
        let p = place(top, n)?;
        Some((n, (at.0 - p.0, at.1 - p.1)))
    }

    /// How far the document of a node in a frame is scrolled.
    pub(crate) fn scroll_around(&self, n: NodeId) -> f32 {
        self.dom.frames.get(&self.dom.top(n)).and_then(|el| self.frames.get(el)).map_or(0.0, |f| f.scroll)
    }

    /// Style and lay out the documents in frames, those that changed.
    pub(crate) fn show_frames(&mut self, net: &mut crate::net::Net, fonts: &mut crate::font::Fonts) {
        self.frames_stale = false;
        let (Some(js), Some(root)) = (&mut self.js, &self.root) else { return };
        if self.dom.frames.is_empty() {
            self.frames.clear();
            return;
        }
        let (_, vw, vh) = self.view;
        let mut shown = js.enter(&mut self.dom, net, fonts, &self.url, (vw, vh), |js| js.frames(root)).0;
        for f in shown.values_mut() {
            // It may have grown shorter.
            if let Some(at) = self.dom.scrolls.get_mut(&f.doc) {
                at.1 = f.scroll;
            }
            for u in &f.urls {
                if !self.bg_images.contains_key(u) {
                    let img = f.base.join(u).ok().and_then(|abs| net.fetch_for("image", &abs).ok()).and_then(|r| crate::page::decode_image(&r.bytes)).map(Rc::new);
                    self.bg_images.insert(u.clone(), img);
                }
            }
        }
        self.frames = shown;
        self.caret_in_frames(fonts);
    }
}
