//! Selecting in a page with the mouse and the keys, and what is made of the selection.

use crate::css::UserSelect;
use crate::dom::{Dom, NodeId};
use crate::font::Fonts;
use crate::interact::{CTRL, SHIFT};
use crate::layout::LBox;
use crate::net::Net;
use crate::page::Page;
use crate::select::{self, Grain, How, Marks, Point, Range, Reading, What};
use crate::style::StyleTree;
use std::cmp::Ordering;

/// The pointer is held down and selects: by letters, words or paragraphs, from what it took hold of.
#[derive(Clone, Copy, Debug)]
pub struct Grab {
    pub doc: NodeId,
    from: Point,
    to: Point,
    grain: Grain,
    /// Where the pointer is, counted from the top of the window.
    at: (f32, f32),
}

impl Page {
    /// Work with the styles of one of the documents of the page.
    pub(crate) fn styled<R>(&mut self, net: &mut Net, fonts: &mut Fonts, doc: NodeId, f: impl FnOnce(&Dom, &StyleTree, &mut Fonts) -> R) -> Option<R> {
        if doc == Dom::ROOT {
            self.sync(net, fonts);
            return self.styles.as_ref().map(|s| f(&self.dom, s, fonts));
        }
        let (_, vw, vh) = self.view;
        let js = self.js.as_mut()?;
        js.enter(&mut self.dom, net, fonts, &self.url, (vw, vh), |js| js.styled(doc, f)).0
    }

    /// The layout of one of the documents of the page, and how far it is scrolled.
    pub(crate) fn laid(&self, doc: NodeId) -> Option<(&LBox, f32)> {
        if doc == Dom::ROOT {
            return self.root.as_ref().map(|r| (r, self.view.0));
        }
        self.dom.frames.get(&doc).and_then(|el| self.frames.get(el)).map(|f| (&*f.root, f.scroll))
    }

    /// The place in a document that is nearest a point of the page, and whether the point is on it.
    fn place(&self, doc: Option<NodeId>, x: f32, y: f32, fonts: &mut Fonts) -> Option<(NodeId, Point, bool)> {
        let hit = self.find(x, y);
        let of = hit.map(|h| self.dom.top(h.0));
        let doc = doc.or(of).unwrap_or(Dom::ROOT);
        let (root, scroll) = self.laid(doc)?;
        let (node, at) = match hit.filter(|_| of == Some(doc)) {
            Some((n, at)) => (Some(n), at),
            None => (None, self.within(doc, x, y)?),
        };
        // Below all the text, what is nearest counts, whatever is there.
        let node = node.filter(|&n| !matches!(self.dom.tag(n), "html" | "body"));
        select::place(root, &self.dom, node, at.0, at.1, scroll, fonts).map(|(p, on)| (doc, p, on))
    }

    /// Where the corner of a document is in the page, scrolled as it is.
    pub(crate) fn corner(&self, doc: NodeId) -> Option<(f32, f32)> {
        self.within(doc, 0.0, 0.0).map(|p| (-p.0, -p.1))
    }

    /// Where a point of the page is in the document of a frame, whether it is over the frame or not.
    pub(crate) fn within(&self, doc: NodeId, x: f32, y: f32) -> Option<(f32, f32)> {
        if doc == Dom::ROOT {
            return Some((x, y));
        }
        let el = *self.dom.frames.get(&doc)?;
        let outer = self.dom.top(el);
        let (x, y) = self.within(outer, x, y)?;
        let b = crate::layout::box_of(self.laid(outer)?.0, el)?;
        Some((x - b.x, y - b.y + self.frames.get(&el)?.scroll))
    }

    /// The pointer went down on the page itself, which is where selecting starts.
    pub(crate) fn pick_press(&mut self, net: &mut Net, fonts: &mut Fonts, x: f32, y: f32, clicks: u32) {
        self.input.picking = None;
        self.input.within = false;
        let hit = self.find(x, y).map(|h| h.0);
        let doc = hit.map_or(Dom::ROOT, |n| self.dom.top(n));
        let none = |dom: &Dom, styles: &StyleTree, _: &mut Fonts| hit.and_then(|n| if dom.element(n).is_some() { Some(n) } else { dom.shown_in(n) }).and_then(|n| styles.styles.get(n)?.as_ref()).is_some_and(|s| s.user_select == UserSelect::None);
        // What cannot be selected does not end a selection either.
        if hit.is_none_or(|n| crate::editing::mode(&self.dom, n).is_none()) && self.styled(net, fonts, doc, none).unwrap_or(false) {
            return;
        }
        let old = self.dom.chosen.get(doc);
        // In what is edited there are places without text as well.
        let top = hit.and_then(|n| crate::editing::host(&self.dom, n));
        let edited = top.zip(self.within(doc, x, y)).and_then(|(t, at)| self.edit_place(net, fonts, t, hit, at));
        if let (Some(_), Some(n), 1) = (edited, hit.filter(|&n| self.dom.tag(n) == "img"), clicks) {
            if let Some(r) = self.around_thing(n) {
                self.choose_range(net, fonts, doc, Some(r));
                return;
            }
        }
        let Some((_, p, on)) = edited.map(|p| (doc, p, true)).or_else(|| self.place(Some(doc), x, y, fonts)) else {
            self.choose_range(net, fonts, doc, None);
            return;
        };
        let extend = self.input.mods & SHIFT != 0 && old.is_some();
        if let (Some(r), true, false, 1) = (old, on, extend, clicks) {
            let (from, to) = r.ends(&self.dom);
            // A press in what is selected only ends the selection when it comes up again there.
            if from != to && select::order(&self.dom, from, p) != Ordering::Greater && select::order(&self.dom, p, to) == Ordering::Less {
                self.input.within = true;
                self.input.spot = edited;
                return;
            }
        }
        let target = Some(p.node).filter(|_| on).or(hit);
        if self.is_live() && !self.send(net, fonts, "selectstart", target, (x, y), "") {
            return;
        }
        let grain = match clicks {
            0 | 1 => Grain::Character,
            2 => Grain::Word,
            _ => Grain::Paragraph,
        };
        let now = (x, y - self.view.0);
        if let (true, Some(r)) = (extend, old) {
            self.input.picking = Some(Grab { doc, from: r.anchor, to: r.anchor, grain: Grain::Character, at: now });
            self.choose_range(net, fonts, doc, Some(Range { anchor: r.anchor, focus: p }));
            return;
        }
        let (from, to, last) = self.styled(net, fonts, doc, |dom, styles, _| around(dom, styles, p, grain)).unwrap_or((p, p, p));
        // What is edited is not selected together with what is not.
        let last = if top.is_some_and(|t| !self.dom.holds(t, Some(last.node))) { to } else { last };
        self.input.picking = Some(Grab { doc, from, to, grain, at: now });
        self.choose_range(net, fonts, doc, Some(Range { anchor: from, focus: last }));
    }

    /// The pointer moved while it is held down.
    pub(crate) fn pick_drag(&mut self, net: &mut Net, fonts: &mut Fonts, x: f32, y: f32) {
        let Some(mut g) = self.input.picking else { return };
        g.at = (x, y - self.view.0);
        self.input.picking = Some(g);
        let edited = crate::editing::host(&self.dom, g.from.node).filter(|_| self.holds_range(&Range { anchor: g.from, focus: g.to })).zip(self.within(g.doc, x, y)).and_then(|(t, at)| {
            let hit = self.find(x, y).map(|h| h.0);
            self.edit_place(net, fonts, t, hit, at)
        });
        let Some(p) = edited.or_else(|| self.place(Some(g.doc), x, y, fonts).map(|r| r.1)) else { return };
        let (from, to) = match g.grain {
            Grain::Character => (p, p),
            grain => self.styled(net, fonts, g.doc, |dom, styles, _| around(dom, styles, p, grain)).map_or((p, p), |r| (r.0, r.1)),
        };
        let back = select::order(&self.dom, from, g.from) == Ordering::Less;
        let r = if back { Range { anchor: g.to, focus: from } } else { Range { anchor: g.from, focus: if select::order(&self.dom, to, g.to) == Ordering::Less { g.to } else { to } } };
        self.choose_range(net, fonts, g.doc, Some(r));
    }

    /// While the pointer is held past an edge of the window, the page goes on that way. Answers
    /// whether it does, and is to be asked again soon.
    pub(crate) fn pick_scroll(&mut self, net: &mut Net, fonts: &mut Fonts) -> bool {
        let Some(g) = self.input.picking else { return false };
        let (scroll, _, vh) = self.view;
        let past = if g.at.1 < 0.0 { g.at.1 } else { (g.at.1 - vh).max(0.0) };
        // A box that scrolls goes on when the pointer is past its edge.
        let part = self.dom.chosen.get(g.doc).and_then(|r| self.port_around(r.focus.node));
        if let Some((n, b, at)) = part {
            let (_, y) = self.within(g.doc, g.at.0, g.at.1 + scroll).unwrap_or((0.0, 0.0));
            let by = if y < b.1 { y - b.1 } else { (y - b.3).max(0.0) };
            if by != 0.0 {
                if self.scroll_part(net, fonts, n, (at.0, at.1 + (by / 2.0).clamp(-40.0, 40.0))) {
                    self.pick_drag(net, fonts, g.at.0, g.at.1 + scroll);
                }
                return true;
            }
        }
        if self.pick_scroll_frame(net, fonts, g.doc, g.at) {
            self.pick_drag(net, fonts, g.at.0, g.at.1 + scroll);
            return true;
        }
        if past == 0.0 {
            return false;
        }
        let to = (scroll + (past / 2.0).clamp(-60.0, 60.0)).clamp(0.0, (self.height - vh).max(0.0));
        if to != scroll {
            self.pending_scroll = Some(to);
            self.pick_drag(net, fonts, g.at.0, g.at.1 + to);
            self.input.picking = self.input.picking.map(|n| Grab { at: g.at, ..n });
        }
        true
    }

    /// The box that scrolls up and down around a node: what it is, its place, and how far it is scrolled.
    pub(crate) fn port_around(&self, n: NodeId) -> Option<(NodeId, (f32, f32, f32, f32), (f32, f32))> {
        let root = self.laid(self.dom.top(n))?.0;
        let mut up = self.dom.up(n);
        while let Some(p) = up {
            if let Some(b) = crate::layout::box_of(root, p).filter(|b| crate::scroll::by_hand(b).1) {
                return Some((p, b.padding_box(), b.port.map_or((0.0, 0.0), |o| o.at)));
            }
            up = self.dom.up(p);
        }
        None
    }

    /// The pointer came up. A press in the selection that did not go anywhere ends it.
    pub(crate) fn pick_release(&mut self, net: &mut Net, fonts: &mut Fonts) {
        self.input.picking = None;
        if std::mem::take(&mut self.input.within) {
            let doc = self.dom.chosen.hand;
            let to = self.input.spot.take().map(Range::at).filter(|r| self.holds_range(r));
            self.choose_range(net, fonts, doc, to);
        }
    }

    /// Set what is selected in a document, and tell its scripts.
    pub(crate) fn choose_range(&mut self, net: &mut Net, fonts: &mut Fonts, doc: NodeId, r: Option<Range>) {
        let old = self.dom.chosen.get(doc);
        self.dom.chosen.set(doc, r);
        if old != r {
            self.repaint = true;
            self.tell_picked(net, fonts, doc);
        }
    }

    pub(crate) fn tell_picked(&mut self, net: &mut Net, fonts: &mut Fonts, doc: NodeId) {
        if self.is_live() {
            self.send(net, fonts, "pick", None, (0.0, 0.0), &doc.to_string());
        }
    }

    /// The document that the keys work in: of a frame, if that was last clicked in.
    pub(crate) fn hand(&self) -> NodeId {
        let doc = self.dom.chosen.hand;
        if doc == Dom::ROOT || self.dom.frames.contains_key(&doc) { doc } else { Dom::ROOT }
    }

    /// The selection in hand, if there is anything in it.
    pub(crate) fn range(&self) -> Option<Range> {
        self.dom.chosen.get(self.hand()).filter(|r| !r.empty() && self.holds_range(r))
    }

    /// Whether both ends are still in the same document.
    pub(crate) fn holds_range(&self, r: &Range) -> bool {
        let n = self.dom.nodes.len();
        r.anchor.node < n && r.focus.node < n && self.dom.top(r.anchor.node) == self.dom.top(r.focus.node)
    }

    /// An element as the one thing that is selected.
    fn around_thing(&self, n: NodeId) -> Option<Range> {
        let node = self.dom.nodes[n].parent?;
        let at = self.dom.nodes[node].children.iter().position(|&c| c == n)?;
        Some(Range { anchor: Point { node, at }, focus: Point { node, at: at + 1 } })
    }

    /// Select everything in the document in hand.
    pub(crate) fn pick_all(&mut self, net: &mut Net, fonts: &mut Fonts) {
        let doc = self.hand();
        let body = self.dom.nodes[doc].children.iter().copied().find(|&c| self.dom.element(c).is_some()).map(|h| self.dom.nodes[h].children.iter().copied().find(|&b| matches!(self.dom.tag(b), "body" | "frameset")).unwrap_or(h));
        let Some(body) = body else { return };
        if self.is_live() && !self.send(net, fonts, "selectstart", Some(body), (0.0, 0.0), "") {
            return;
        }
        let r = self.styled(net, fonts, doc, |dom, styles, _| {
            let all = Reading::new(dom, styles, body, What::Selectable);
            let first = all.chars.iter().find_map(|c| c.start())?;
            Some(Range { anchor: first, focus: all.chars.iter().rev().find_map(|c| c.end())? })
        });
        if let Some(Some(r)) = r {
            self.choose_range(net, fonts, doc, Some(r));
        }
    }

    /// A key with Shift moves the end of the selection. Answers whether it did.
    pub(crate) fn pick_key(&mut self, net: &mut Net, fonts: &mut Fonts, name: &str, mods: u32) -> bool {
        let ctrl = mods & CTRL != 0;
        let (back, by) = match name {
            "ArrowLeft" | "ArrowRight" => (name == "ArrowLeft", if ctrl { Grain::Word } else { Grain::Character }),
            "ArrowUp" | "ArrowDown" => (name == "ArrowUp", if ctrl { Grain::Paragraph } else { Grain::Line }),
            "Home" | "End" => (name == "Home", if ctrl { Grain::DocumentEnd } else { Grain::LineEnd }),
            _ => return false,
        };
        let doc = self.hand();
        let Some(r) = self.dom.chosen.get(doc).filter(|r| self.holds_range(r)) else { return false };
        let new = if doc == Dom::ROOT {
            self.sync(net, fonts);
            let Some(styles) = &self.styles else { return false };
            select::moved(&self.dom, styles, self.root.as_ref(), fonts, r, true, back, by)
        } else {
            let Some(root) = self.dom.frames.get(&doc).and_then(|el| self.frames.get(el)).map(|f| f.root.clone()) else { return false };
            let done = self.styled(net, fonts, doc, |dom, styles, fonts| select::moved(dom, styles, Some(&root), fonts, r, true, back, by));
            let Some(new) = done else { return false };
            new
        };
        self.choose_range(net, fonts, doc, Some(new));
        self.show_place(net, fonts, new.focus);
        true
    }

    /// Scroll so that a place in a text is seen.
    pub(crate) fn show_place(&mut self, net: &mut Net, fonts: &mut Fonts, p: Point) {
        self.sync(net, fonts);
        let doc = self.dom.top(p.node);
        let Some((_, top, bottom)) = self.laid(doc).and_then(|(root, _)| select::caret(root, &self.dom, p, fonts)) else { return };
        if let Some((n, b, at)) = self.port_around(p.node) {
            let by = crate::scroll::needed(top, bottom, b.1, b.3);
            if by != 0.0 {
                self.scroll_part(net, fonts, n, (at.0, at.1 + by));
            }
        } else if doc == Dom::ROOT {
            let (scroll, _, vh) = self.view;
            if top < scroll {
                self.pending_scroll = Some((top - 10.0).max(0.0));
            } else if bottom > scroll + vh {
                self.pending_scroll = Some(bottom - vh + 10.0);
            }
        } else {
            self.show_in_frames(net, fonts, doc, (top, bottom), 10.0);
        }
    }

    /// What is selected, as text.
    pub fn picked_text(&mut self, net: &mut Net, fonts: &mut Fonts) -> String {
        let Some(r) = self.range() else { return String::new() };
        let doc = self.hand();
        self.styled(net, fonts, doc, |dom, styles, _| select::plain(dom, styles, &r)).unwrap_or_default()
    }

    /// What is selected, as it goes on the clipboard.
    pub(crate) fn picked_clip(&mut self, net: &mut Net, fonts: &mut Fonts) -> crate::clip::Clip {
        let Some(r) = self.range() else { return Default::default() };
        let doc = self.hand();
        let base = if doc == Dom::ROOT { self.base.clone() } else { crate::loads::base_of(&self.dom, r.focus.node, &self.url) };
        let both = self.styled(net, fonts, doc, |dom, styles, _| (select::plain(dom, styles, &r), crate::clip::html(dom, styles, &base, &r)));
        let Some((text, html)) = both else { return Default::default() };
        // A space that may not break is only a space to what it is pasted in.
        crate::clip::Clip { text: Some(text.replace('\u{A0}', " ")), html: Some(html).filter(|h| !h.is_empty()), png: None }
    }

    /// What is marked in the page and its frames, for the painter.
    pub(crate) fn marks(&mut self, fonts: &mut Fonts) -> std::rc::Rc<Marks> {
        let ids: Vec<(NodeId, *const LBox, u32)> = std::iter::once(Dom::ROOT).chain(self.dom.frames.keys().copied()).filter_map(|d| self.laid(d).map(|l| (d, l.0 as *const LBox, l.0.stamp()))).collect();
        let key = (self.dom.chosen.clone(), ids, self.sought.as_ref().map_or(0, |s| s.stamp), crate::dom::changes(), (self.dom.ui.focus, self.slips_key()));
        if let Some((old, marks)) = &self.marked {
            if *old == key {
                return marks.clone();
            }
        }
        let mut out = Marks { caret: self.edit_caret(fonts).filter(|_| self.dom.editing.composing.as_ref().is_none_or(|c| c.part.is_some())), ..Default::default() };
        for &(doc, ..) in &key.1 {
            let mut wanted: crate::map::HashMap<NodeId, Vec<(usize, usize, How)>> = Default::default();
            let mut things = Default::default();
            if let Some(r) = self.dom.chosen.get(doc).filter(|r| !r.empty() && self.holds_range(r)) {
                let (from, to) = r.ends(&self.dom);
                let all = select::spans(&self.dom, from, to);
                wanted.extend(all.texts.into_iter().map(|(n, (a, z))| (n, vec![(a, z, How::Selected)])));
                things = all.things;
            }
            self.mark_found(doc, &mut wanted);
            self.mark_slips(doc, &mut wanted);
            self.mark_composing(doc, &mut wanted);
            let Some((root, _)) = self.laid(doc) else { continue };
            select::mark(root, &self.dom, &wanted, &mut out);
            select::mark_things(root, &things, &mut out);
        }
        let out = std::rc::Rc::new(out);
        self.marked = Some((key, out.clone()));
        out
    }
}

/// What a press takes hold of around a place: where that starts and ends, and where a selection of
/// just that ends, which for a paragraph is at the start of the next.
fn around(dom: &Dom, styles: &StyleTree, p: Point, grain: Grain) -> (Point, Point, Point) {
    if let Some(n) = select::whole(dom, styles, p.node) {
        let parent = dom.nodes[n].parent.unwrap_or(n);
        let i = dom.nodes[parent].children.iter().position(|&c| c == n).unwrap_or(0);
        let end = select::settle(dom, styles, Point { node: parent, at: i + 1 }, true);
        // Where more follows, that settles on what follows: the end wanted is that of the element itself.
        let own = dom.shown(n).len();
        let end = if dom.holds(n, Some(end.node)) { end } else { select::settle(dom, styles, Point { node: n, at: own }, true) };
        return (select::settle(dom, styles, Point { node: n, at: 0 }, false), end, end);
    }
    if grain == Grain::Character {
        return (p, p, p);
    }
    let all = Reading::new(dom, styles, dom.top(p.node), What::Selectable);
    let i = all.index(dom, p);
    if grain == Grain::Word {
        let (a, z) = all.word(i);
        let (Some(from), Some(to)) = (all.point(a, true), all.point(z, false)) else { return (p, p, p) };
        // As on Windows, one word selected by itself takes the space after it.
        let blank = |k: usize| all.chars.get(k).is_some_and(|c| matches!(c.c, ' ' | '\u{A0}') && c.node().is_some());
        let mut last = z;
        while !blank(a) && blank(last) {
            last += 1;
        }
        return (from, to, all.point(last, false).unwrap_or(to));
    }
    let (a, z) = all.paragraph(i);
    let (Some(from), Some(to)) = (all.point(a, true), all.point(z, false)) else { return (p, p, p) };
    let next = all.chars[z..].iter().find_map(|c| c.start()).map(|q| {
        // Before the block that the next text begins.
        let mut b = q.node;
        while let Some(up) = dom.shown_in(b).filter(|&u| dom.shown(u).first() == Some(&b) || select::is_text(dom, b)) {
            b = up;
            if styles.styles.get(b).and_then(|s| s.as_ref()).is_some_and(|s| s.display != crate::css::Display::Inline) {
                return Point { node: b, at: dom.shown(b).iter().position(|&c| dom.holds(c, Some(q.node))).unwrap_or(0) };
            }
        }
        q
    });
    (from, to, next.unwrap_or(to))
}

#[cfg(test)]
mod tests {
    use crate::interact::tests::Hands;
    use crate::interact::{CTRL, SHIFT};

    const LOG: &str = "<pre id=log></pre><script>const log = document.getElementById('log'), say = (...a) => { log.textContent += a.join(' ') + '\\n'; };\
        const at = (n) => n === null ? 'null' : n.id || n.data || n.nodeName; const told = (s = getSelection()) => `${at(s.anchorNode)}:${s.anchorOffset} ${at(s.focusNode)}:${s.focusOffset} ${s.type} ${s.direction} [${s}]`;</script>";

    fn page(body: &str, script: &str) -> Hands {
        Hands::of(&format!("<!DOCTYPE html><body style='margin:0'>{body}{LOG}<script>{script}</script>"), true)
    }

    fn log(h: &mut Hands) -> String {
        for _ in 0..3 {
            std::thread::sleep(std::time::Duration::from_millis(3));
            h.page.pump(&mut h.net, &mut h.fonts, 0.0, 800.0, 600.0);
        }
        h.page.sync(&mut h.net, &mut h.fonts);
        let id = h.id("log");
        h.page.dom.text_content(id).trim().to_string()
    }

    fn picked(h: &mut Hands) -> String {
        h.page.picked_text(&mut h.net, &mut h.fonts)
    }

    #[test]
    fn scripts_read_what_the_user_selects() {
        let mut h = page("<p id=a>alpha <b>beta</b> gamma</p><p id=b>delta</p>", "document.addEventListener('selectstart', e => say('start', at(e.target))); document.addEventListener('selectionchange', () => say(told()))");
        let (x, y) = h.middle("b");
        let r = h.rect("b");
        h.press(r.0 + 2.0, y, 2);
        assert_eq!(picked(&mut h), "delta");
        assert_eq!(log(&mut h), "start delta\ndelta:0 delta:5 Range forward [delta]");
        h.press(x, y + 1.0, 1);
        assert_eq!(picked(&mut h), "");
        h.key("a", CTRL);
        assert!(picked(&mut h).starts_with("alpha beta gamma\n\ndelta"), "{:?}", picked(&mut h));
    }

    #[test]
    fn places_in_two_trees_select_nothing_between_them() {
        let mut h = page("<div id=a></div><p id=b>bb</p>", "\
            const c = a.attachShadow({ mode: 'open' }), s = getSelection(); c.innerHTML = '<i>x</i>';\
            const tell = () => say([s.anchorNode, s.focusNode].map((n) => n === c ? 'root' : n.id).join(), s.anchorOffset, s.focusOffset);\
            s.setBaseAndExtent(b, 0, c, 0); tell(); s.setBaseAndExtent(c, 0, b, 1); tell();\
            s.collapse(b, 0); s.extend(c, 1); tell(); s.selectAllChildren(c); tell(); say(s.toString());");
        assert_eq!(log(&mut h), "b,b 0 0\nb,b 1 1\nroot,root 1 1\nroot,root 0 1\nx");
    }

    #[test]
    fn what_scripts_select_is_the_users_too() {
        let mut h = page("<p id=a>alpha <b id=c>beta</b> gamma</p><p id=b>delta</p>", "\
            document.addEventListener('selectionchange', () => say('change'));\
            const s = getSelection(), t = a.firstChild; say(s === document.getSelection(), s.rangeCount, told());\
            s.setBaseAndExtent(b.firstChild, 2, t, 1); say(told());\
            const r = s.getRangeAt(0); say(r === s.getRangeAt(0), r.toString());\
            r.setStart(t, 3); say(told());\
            t.insertData(0, 'XX'); say(s.focusOffset, r.startOffset);\
            a.remove(); say(told());\
            s.selectAllChildren(b); say(told(), s.containsNode(b.firstChild), s.containsNode(b), s.containsNode(b, true));\
            s.collapse(b.firstChild, 1); s.modify('extend', 'forward', 'character'); say(told());\
            s.extend(b.firstChild, 4);\
            for (const f of [() => s.collapse(b, 9), () => s.getRangeAt(1), () => s.removeRange(new Range()), () => new Selection()]) try { f(); say('ok'); } catch (e) { say(e.name); }");
        assert_eq!(
            log(&mut h),
            "true 0 null:0 null:0 None none []\n\
            delta:2 alpha :1 Range backward [lpha beta gamma\n\nde]\n\
            true lpha beta gammade\n\
            alpha :3 delta:2 Range forward [ha beta gamma\n\nde]\n\
            2 5\n\
            BODY:0 delta:2 Range forward [de]\n\
            b:0 b:1 Range forward [delta] true false true\n\
            delta:1 delta:2 Range forward [e]\n\
            IndexSizeError\nIndexSizeError\nNotFoundError\nTypeError\nchange"
        );
        assert_eq!(picked(&mut h), "elt");
        h.key("c", CTRL);
        assert_eq!(h.page.input.clip, "elt");
    }

    #[test]
    fn a_page_can_keep_text_from_being_selected() {
        let mut h = page("<p id=a>one</p><p id=n style='user-select:none'>two <i id=i style='user-select:text'>in</i></p><p id=b>three</p><p id=l style='user-select:all'>all of <b id=m>it</b></p>", "b.addEventListener('selectstart', e => { say('no'); e.preventDefault(); });");
        h.press(3.0, 1.0, 1);
        let y = h.middle("n").1;
        h.press(3.0, y, 2);
        assert_eq!(picked(&mut h), "");
        let (x, y) = h.middle("i");
        h.press(x, y, 2);
        assert_eq!(picked(&mut h), "in");
        let (r, y) = (h.rect("b"), h.middle("b").1);
        h.press(r.0 + 3.0, y, 2);
        assert_eq!((log(&mut h).as_str(), picked(&mut h).as_str()), ("no", "in"));
        let (x, y) = h.middle("m");
        h.press(x, y, 1);
        assert_eq!(picked(&mut h), "all of it");
        h.key("a", CTRL);
        let all = picked(&mut h);
        assert!(all.starts_with("one\n\nin\n\nthree\n\nall of it"), "{all:?}");
    }

    #[test]
    fn keys_make_the_selection_longer_and_shorter() {
        let mut h = Hands::still("<p id=a>one two three</p><p>four</p>");
        let y = h.middle("a").1;
        h.press(1.0, y, 1);
        for (key, mods, want) in [("ArrowRight", SHIFT, "o"), ("ArrowRight", SHIFT | CTRL, "one "), ("End", SHIFT, "one two three"), ("ArrowLeft", SHIFT | CTRL, "one two "), ("Home", SHIFT, ""), ("End", SHIFT | CTRL, "one two three\n\nfour")] {
            h.key(key, mods);
            assert_eq!(picked(&mut h), want, "{key}");
        }
    }

    #[test]
    fn a_field_has_a_selection_of_its_own() {
        let mut h = page("<p id=p>text</p><input id=f value='one two'>", "document.addEventListener('selectionchange', e => say(at(e.target), told())); f.addEventListener('select', () => say('select'))");
        h.click("f");
        h.key("a", CTRL);
        let got = log(&mut h);
        assert!(got.ends_with("f BODY:1 BODY:1 Range none [one two]\nselect"), "{got}");
        assert_eq!(picked(&mut h), "");
    }

    #[test]
    fn pages_see_what_is_copied_and_pasted() {
        let mut h = page("<p id=a>some words</p><input id=f>", "\
            addEventListener('copy', e => { say('copy', getSelection()); e.clipboardData.setData('text/plain', 'mine'); if (window.mine) e.preventDefault(); mine = true; });\
            addEventListener('paste', e => { say('paste', e.clipboardData.types, e.clipboardData.getData('text')); });\
            say(document.execCommand('copy'));\
            navigator.clipboard && navigator.clipboard.writeText('x').catch(e => say(e.name));");
        let (x, y) = h.middle("a");
        h.press(x, y, 3);
        h.key("c", CTRL);
        assert_eq!(h.page.input.clip.trim(), "some words", "what is not cancelled is copied as it stands");
        h.key("c", CTRL);
        assert_eq!(h.page.input.clip, "mine");
        h.click("f");
        h.key("v", CTRL);
        let f = h.id("f");
        assert_eq!(crate::forms::raw(&h.page.dom, f), "mine");
        let got = log(&mut h);
        assert!(got.starts_with("false") && got.ends_with("paste text/plain mine"), "{got}");
    }

    #[test]
    fn only_what_the_user_does_lets_a_page_write() {
        let mut h = page("<button id=b>b</button>", "\
            const put = (t) => { const i = document.createElement('input'); i.value = t; document.body.append(i); i.select(); const ok = document.execCommand('copy'); i.remove(); return ok; };\
            say(put('early')); b.onclick = () => say(put('late'));");
        assert_eq!(log(&mut h), "false");
        h.click("b");
        assert_eq!(log(&mut h), "false\ntrue");
        assert_eq!(crate::clip::read().text.as_deref(), Some("late"));
    }
}
