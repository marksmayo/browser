//! What the user does to the documents in the frames of a page: scrolling them, with the wheel, the
//! keys and a bar of their own, and going through them with the Tab key.

use crate::dom::{Dom, NodeId};
use crate::font::Fonts;
use crate::forms;
use crate::interact::focusable;
use crate::layout::{self, LBox};
use crate::net::Net;
use crate::page::Page;
use crate::scroll::BAR;
use std::rc::Rc;

use super::Shown;

type Rect = (f32, f32, f32, f32);

/// The handle of the bar of a frame's document, held: whose it is, how far that was scrolled when it
/// was taken hold of, and how far down the pointer was.
#[derive(Clone, Copy)]
pub struct Held {
    doc: NodeId,
    at: f32,
    from: f32,
}

impl Shown {
    /// How far its document can be scrolled.
    pub(crate) fn most(&self) -> f32 {
        let over = self.height - self.size.1;
        if over < 1.0 { 0.0 } else { over.round() }
    }

    /// The bar at its side, if the user can scroll it, counted from the corner of the frame: where the
    /// whole of it is and where its handle.
    pub(crate) fn bar(&self) -> Option<(Rect, Rect)> {
        let (most, (w, h)) = (self.most(), self.size);
        if self.still || most == 0.0 || w < BAR {
            return None;
        }
        let long = (h * h / self.height).max(20.0).min(h);
        let at = (h - long) * self.scroll / most;
        Some(((w - BAR, 0.0, w, h), (w - BAR, at, w, at + long)))
    }
}

impl Page {
    /// The laid out boxes of one of the documents of the page.
    pub(crate) fn laid_mut(&mut self, doc: NodeId) -> Option<&mut LBox> {
        if doc == Dom::ROOT {
            return self.root.as_mut();
        }
        let f = self.frames.get_mut(self.dom.frames.get(&doc)?)?;
        Some(Rc::make_mut(&mut f.root))
    }

    /// What a frame shows, by its document.
    fn shown_by(&self, doc: NodeId) -> Option<&Shown> {
        self.frames.get(self.dom.frames.get(&doc)?)
    }

    /// The document that has the focus.
    pub(crate) fn home(&self) -> NodeId {
        Some(self.dom.ui.home).filter(|d| self.dom.frames.contains_key(d)).unwrap_or(Dom::ROOT)
    }

    /// Where in the text of a field a point of the page is.
    pub(crate) fn caret_near(&mut self, n: NodeId, text: &str, x: f32, y: f32, fonts: &mut Fonts) -> Option<usize> {
        let doc = self.dom.top(n);
        let (x, y) = self.within(doc, x, y)?;
        layout::caret_at(self.laid_mut(doc)?, n, text, x, y, fonts)
    }

    /// Scroll the document of a frame as far as it goes towards a place, and tell scripts if it moved.
    pub(crate) fn scroll_frame(&mut self, net: &mut Net, fonts: &mut Fonts, doc: NodeId, to: f32) -> bool {
        let Some(f) = self.dom.frames.get(&doc).and_then(|el| self.frames.get_mut(el)) else { return false };
        let to = to.round().clamp(0.0, f.most());
        if to == f.scroll {
            return false;
        }
        f.scroll = to;
        self.dom.scrolls.insert(doc, (0.0, to));
        self.repaint = true;
        self.send(net, fonts, "scroll", Some(doc), (0.0, 0.0), "");
        true
    }

    /// The same by so much, for the user: not where the document does not let it be scrolled by hand.
    pub(crate) fn roll_frame(&mut self, net: &mut Net, fonts: &mut Fonts, doc: NodeId, by: f32) -> bool {
        let Some(to) = self.shown_by(doc).filter(|f| !f.still).map(|f| f.scroll + by) else { return false };
        by != 0.0 && self.scroll_frame(net, fonts, doc, to)
    }

    /// A key that the document in a frame made no use of scrolls it, or else the one around it. Answers
    /// whether one of them moved: if not, it is the window's turn.
    pub(crate) fn key_rolls(&mut self, net: &mut Net, fonts: &mut Fonts, name: &str) -> bool {
        let mut doc = self.home();
        while let Some(f) = self.shown_by(doc) {
            let by = crate::apart::key_scrolls(name, f.size.1);
            if by == 0.0 {
                return false;
            }
            if self.roll_frame(net, fonts, doc, by) {
                return true;
            }
            let Some(&el) = self.dom.frames.get(&doc) else { return false };
            doc = self.dom.top(el);
        }
        false
    }

    /// Scroll the document of a frame, and those around it, so that what is from `span.0` to `span.1` in it is
    /// seen, with some room to spare.
    pub(crate) fn show_in_frames(&mut self, net: &mut Net, fonts: &mut Fonts, mut doc: NodeId, mut span: (f32, f32), spare: f32) {
        while let Some(&el) = self.dom.frames.get(&doc) {
            let Some(f) = self.frames.get(&el) else { return };
            let (at, h) = (f.scroll, f.size.1);
            if span.0 < at {
                self.scroll_frame(net, fonts, doc, span.0 - spare);
            } else if span.1 > at + h {
                self.scroll_frame(net, fonts, doc, (span.1 - h + spare).min(span.0));
            }
            self.sync(net, fonts);
            self.uncover(net, fonts, el, false);
            let outer = self.dom.top(el);
            let place = self.laid(outer).and_then(|(root, _)| super::place(root, el));
            let (Some(place), Some(f)) = (place, self.frames.get(&el)) else { return };
            let down = place.1 - f.scroll;
            span = ((span.0 + down).max(place.1), (span.1 + down).min(place.1 + f.size.1));
            doc = outer;
        }
        let (scroll, _, vh) = self.view;
        if span.0 < scroll {
            self.pending_scroll = Some((span.0 - spare).max(0.0));
        } else if span.1 > scroll + vh {
            self.pending_scroll = Some(span.1 - vh + spare);
        }
    }

    /// The pointer is held past the edge of a frame while it selects there: its document goes on that way.
    pub(crate) fn pick_scroll_frame(&mut self, net: &mut Net, fonts: &mut Fonts, doc: NodeId, at: (f32, f32)) -> bool {
        let Some((scroll, h)) = self.shown_by(doc).map(|f| (f.scroll, f.size.1)) else { return false };
        let Some((_, y)) = self.within(doc, at.0, at.1 + self.view.0) else { return false };
        let past = if y < scroll { y - scroll } else { (y - scroll - h).max(0.0) };
        self.roll_frame(net, fonts, doc, (past / 2.0).clamp(-40.0, 40.0))
    }

    /// The frame whose bar is at a point of the page, by its document, and how far down in the frame that is.
    fn frame_bar_at(&self, x: f32, y: f32) -> Option<(NodeId, f32)> {
        if self.frames.is_empty() {
            return None;
        }
        let doc = self.dom.top(self.find(x, y)?.0);
        let f = self.shown_by(doc)?;
        let (x, y) = self.within(doc, x, y)?;
        let (bar, _) = f.bar()?;
        let y = y - f.scroll;
        (x >= bar.0 && x < bar.2 && y >= bar.1 && y < bar.3).then_some((doc, y))
    }

    /// A press on the bar of a frame takes hold of its handle, or goes on by a page.
    pub(crate) fn press_frame_bar(&mut self, net: &mut Net, fonts: &mut Fonts, x: f32, y: f32) -> bool {
        let Some((doc, down)) = self.frame_bar_at(x, y) else { return false };
        let Some((f, (_, handle))) = self.shown_by(doc).and_then(|f| Some((f, f.bar()?))) else { return false };
        let (at, page) = (f.scroll, f.size.1 * 0.9);
        if down >= handle.1 && down < handle.3 {
            self.input.frame_bar = Some(Held { doc, at, from: y });
        } else {
            self.roll_frame(net, fonts, doc, if down < handle.1 { -page } else { page });
        }
        true
    }

    /// The handle of the bar of a frame is held, and the pointer moved.
    pub(crate) fn drag_frame_bar(&mut self, net: &mut Net, fonts: &mut Fonts, y: f32) -> bool {
        let Some(h) = self.input.frame_bar else { return false };
        if let Some((f, (all, handle))) = self.shown_by(h.doc).and_then(|f| Some((f, f.bar()?))) {
            let free = (all.3 - all.1 - (handle.3 - handle.1)).max(1.0);
            let to = h.at + (y - h.from) * f.most() / free;
            self.scroll_frame(net, fonts, h.doc, to);
        }
        true
    }

    /// Put the caret, and what is selected, into the field that has the focus, if it is in a frame.
    pub(super) fn caret_in_frames(&mut self, fonts: &mut Fonts) {
        let Some(n) = self.dom.ui.focus.filter(|&n| n < self.dom.nodes.len()) else { return };
        let doc = self.dom.top(n);
        if doc == Dom::ROOT || self.shown_by(doc).is_none() {
            return;
        }
        if self.dom.element(n).is_some_and(forms::is_text_field) {
            let (text, ui) = (self.shown(n), self.dom.ui.clone());
            let mut scroll = ui.scroll;
            if let Some(root) = self.laid_mut(doc) {
                layout::place_caret(root, n, &text, ui.caret, ui.anchor, &mut scroll, fonts);
            }
            self.dom.ui.scroll = scroll;
        }
        if let Some(root) = self.dom.frames.get(&doc).and_then(|el| self.frames.get_mut(el)) {
            crate::fields::mark(Rc::make_mut(&mut root.root), &self.dom, fonts);
        }
    }

    /// Things in frames are pointed at, pressed or have the focus that were not before, or no longer.
    pub(crate) fn restyle_frames(&mut self, nodes: &[NodeId]) {
        if self.frames.is_empty() {
            return;
        }
        let Some(js) = &mut self.js else { return };
        for &doc in self.dom.frames.keys() {
            let mine: Vec<NodeId> = nodes.iter().copied().filter(|&n| n < self.dom.nodes.len() && self.dom.top(n) == doc).collect();
            if !mine.is_empty() && js.restyle_states(&self.dom, doc, &mine) {
                self.frames_stale = true;
                self.repaint = true;
            }
        }
    }

    /// What the Tab key stops at in a document, in order. What a frame shows is gone through where the
    /// frame is; one with nothing in it to stop at takes the focus itself.
    fn stops(&mut self, net: &mut Net, fonts: &mut Fonts, doc: NodeId) -> Vec<NodeId> {
        let found = self.styled(net, fonts, doc, |dom, styles, _| {
            let seen = |n: NodeId| {
                styles.styles.get(n).and_then(|s| s.as_ref()).is_some_and(|s| s.display != crate::css::Display::None && s.visibility == crate::css::Visibility::Visible)
            };
            let order = |n: NodeId| dom.element(n).and_then(|e| e.attr("tabindex")).and_then(|t| t.trim().parse::<i32>().ok()).filter(|i| *i > 0).unwrap_or(i32::MAX);
            let mut stops: Vec<NodeId> = dom.descendants(doc).into_iter().filter(|&n| focusable(dom, n) == Some(true) && seen(n)).collect();
            stops.sort_by_key(|&n| order(n));
            stops
        });
        let mut out = Vec::new();
        for n in found.unwrap_or_default() {
            if let Some(d) = self.frames.get(&n).map(|f| f.doc) {
                let inner = self.stops(net, fonts, d);
                if inner.is_empty() { out.push(n) } else { out.extend(inner) }
            } else if !matches!(self.dom.tag(n), "iframe" | "object" | "embed") || crate::apart::has(n) {
                out.push(n);
            }
        }
        out
    }

    /// Move the focus to the next thing the Tab key stops at, in the page and in its frames.
    pub(crate) fn tab(&mut self, net: &mut Net, fonts: &mut Fonts, back: bool) {
        self.sync(net, fonts);
        if self.tab_part(back) {
            return;
        }
        let stops = self.stops(net, fonts, Dom::ROOT);
        let at = self.dom.ui.focus.or_else(|| self.dom.frames.get(&self.home()).copied());
        let k = stops.len();
        let next = match at.and_then(|a| stops.iter().position(|&n| n == a)) {
            Some(i) => if back { i.checked_sub(1) } else { Some(i + 1).filter(|&i| i < k) },
            // Nothing in the frame has the focus, but the frame has: on from its beginning.
            None => match at.and_then(|a| stops.iter().position(|&n| self.is_in_frame(n, a))) {
                Some(i) if back => i.checked_sub(1),
                Some(i) => Some(i),
                None => if back { k.checked_sub(1) } else { Some(0).filter(|_| k > 0) },
            },
        };
        let Some(next) = next else {
            // Past the last of a page that is in a frame, the page around it goes on.
            if crate::apart::framed() {
                self.focus(net, fonts, None, false);
                crate::apart::tab_out(back);
            } else if k > 0 {
                self.tab_to(net, fonts, stops[if back { k - 1 } else { 0 }], back);
            }
            return;
        };
        self.tab_to(net, fonts, stops[next], back);
    }

    /// Is a node in the document of a frame, or in one further in?
    fn is_in_frame(&self, n: NodeId, frame: NodeId) -> bool {
        let mut doc = self.dom.top(n);
        while let Some(&el) = self.dom.frames.get(&doc) {
            if el == frame {
                return true;
            }
            doc = self.dom.top(el);
        }
        false
    }

    fn tab_to(&mut self, net: &mut Net, fonts: &mut Fonts, next: NodeId, back: bool) {
        self.focus(net, fonts, Some(next), true);
        if back {
            self.enter_last_part();
        }
        self.show(net, fonts, next);
        // The page of another origin goes to the first or the last of its own.
        crate::apart::tab_in(next, back);
    }

    /// The Tab key came into this page, which is in a frame, from the page around it.
    pub(crate) fn tab_from_above(&mut self, net: &mut Net, fonts: &mut Fonts, back: bool) {
        self.focus(net, fonts, None, false);
        self.sync(net, fonts);
        let stops = self.stops(net, fonts, Dom::ROOT);
        if let Some(&n) = if back { stops.last() } else { stops.first() } {
            self.tab_to(net, fonts, n, back);
        }
    }
}
