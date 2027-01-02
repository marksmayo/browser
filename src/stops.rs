//! Where a caret can stand in what is being edited: between its characters, beside its pictures and
//! on its empty lines. Selecting text that is only read goes by `select`, which knows nothing of
//! places without text.

use crate::css::{Display, Float, Visibility, WhiteSpace};
use crate::dom::{Dom, NodeData, NodeId};
use crate::font::Fonts;
use crate::layout::{FragKind, LBox};
use crate::map::HashMap;
use crate::select::{self, Along, Ch, Grain, Point, Range, Reading, THING};
use crate::style::{Style, StyleTree};
use std::cmp::Ordering;
use std::rc::Rc;

/// A place for the caret, and the character after it: the end of a line is one too.
#[derive(Clone, Copy, Debug)]
pub struct Stop {
    /// Where that is in the document, as what is typed there goes: after what comes before on the line.
    pub p: Point,
    /// Where the character itself begins and ends.
    pub own: Point,
    pub end: Point,
    pub c: char,
    /// What is there if it is no text: a picture, a `<br>`, or an empty block.
    pub mark: Option<NodeId>,
}

pub struct Stops {
    pub list: Vec<Stop>,
    pub top: NodeId,
}

/// A caret as it shows: left, top and bottom.
pub type Bar = (f32, f32, f32);

/// The piece of a layout that a caret is drawn with. It is only ever compared.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Holder(pub *const ());

/// A caret, and the piece of the layout that it stands at.
pub type Held = Option<(Bar, Holder)>;

/// Does a box begin on a line of its own?
pub fn block(st: &Style) -> bool {
    !matches!(st.display, Display::Inline | Display::InlineBlock | Display::InlineFlex | Display::InlineGrid | Display::InlineTable | Display::InlineOldBox | Display::Contents)
}

struct Walk<'a> {
    dom: &'a Dom,
    styles: &'a StyleTree,
    out: Vec<Stop>,
    /// White space that shows only if more follows on the line.
    gap: Option<(Point, Point)>,
    /// Where the last thing on the line ends, if there is any.
    last: Option<Point>,
}

impl Walk<'_> {
    fn style(&self, n: NodeId) -> Option<&Rc<Style>> {
        self.styles.styles.get(n)?.as_ref()
    }

    fn put(&mut self, c: char, own: Point, end: Point, mark: Option<NodeId>) {
        if let Some((a, z)) = self.gap.take() {
            self.out.push(Stop { p: self.last.unwrap_or(a), own: a, end: z, c: ' ', mark: None });
            self.last = Some(z);
        }
        self.out.push(Stop { p: self.last.unwrap_or(own), own, end, c, mark });
        self.last = Some(end);
    }

    /// A line ends here, if there is one; a `<br>` ends one whatever is on it.
    fn cut(&mut self, own: Point, br: Option<NodeId>) {
        self.gap = None;
        match self.last.take() {
            Some(p) => self.out.push(Stop { p, own, end: own, c: '\n', mark: None }),
            None if br.is_some() => self.out.push(Stop { p: own, own, end: own, c: '\n', mark: br }),
            None => {}
        }
    }

    fn text(&mut self, n: NodeId, text: &str, st: &Style) {
        let joins = st.white_space.joins();
        let lines = !matches!(st.white_space, WhiteSpace::Normal | WhiteSpace::Nowrap);
        let mut at = 0;
        for c in text.chars() {
            let (own, end) = (Point { node: n, at }, Point { node: n, at: at + c.len_utf16() });
            at = end.at;
            match c {
                '\n' if lines => {
                    self.gap = None;
                    let p = self.last.take().unwrap_or(own);
                    self.out.push(Stop { p, own, end, c, mark: None });
                }
                ' ' | '\t' | '\n' | '\r' | '\x0C' if joins => {
                    // The first of several is the one that shows.
                    let after = self.out.last().is_some_and(|s| s.c == ' ');
                    if self.gap.is_none() && self.last.is_some() && !after {
                        self.gap = Some((own, end));
                    }
                }
                '\r' => {}
                c => self.put(c, own, end, None),
            }
        }
    }

    fn inside(&mut self, n: NodeId) {
        let dom = self.dom;
        for (i, &c) in dom.shown(n).iter().enumerate() {
            self.node(c, Point { node: n, at: i });
        }
    }

    fn node(&mut self, n: NodeId, own: Point) {
        let dom = self.dom;
        let e = match &dom.nodes[n].data {
            NodeData::Text(t) => {
                if let Some(st) = self.style(own.node).cloned().filter(|s| s.visibility == Visibility::Visible) {
                    self.text(n, t, &st);
                }
                return;
            }
            NodeData::Element(e) => e,
            _ => return,
        };
        let Some(st) = self.style(n).cloned().filter(|s| s.display != Display::None) else { return };
        let past = Point { at: own.at + 1, ..own };
        let tag = if e.ns.is_none() { e.tag.as_str() } else { "svg" };
        if tag == "br" {
            self.cut(own, Some(n));
            return;
        }
        let shut = e.attr("contenteditable").is_some_and(|v| v.eq_ignore_ascii_case("false"));
        let thing = shut || matches!(tag, "img" | "canvas" | "iframe" | "object" | "embed" | "video" | "audio" | "input" | "select" | "textarea" | "button" | "progress" | "meter" | "svg" | "hr");
        let own_lines = block(&st) || st.is_abs() || st.float != Float::None;
        if own_lines {
            self.cut(own, None);
        }
        if thing {
            self.put(THING, own, past, Some(n));
            if own_lines {
                self.cut(past, None);
            }
            return;
        }
        let had = self.out.len();
        self.inside(n);
        if own_lines {
            self.cut(Point { node: n, at: dom.shown(n).len() }, None);
            // What has room for a line though there is nothing in it.
            if self.out.len() == had && matches!(st.display, Display::TableCell | Display::ListItem) {
                let p = Point { node: n, at: 0 };
                self.out.push(Stop { p, own: p, end: p, c: '\n', mark: Some(n) });
            }
        }
    }
}

impl Stops {
    /// The places in an element that is edited. There is always one.
    pub fn new(dom: &Dom, styles: &StyleTree, top: NodeId) -> Stops {
        let mut w = Walk { dom, styles, out: Vec::new(), gap: None, last: None };
        w.inside(top);
        w.cut(Point { node: top, at: dom.shown(top).len() }, None);
        if w.out.is_empty() {
            let p = Point { node: top, at: 0 };
            w.out.push(Stop { p, own: p, end: p, c: '\n', mark: Some(top) });
        }
        Stops { list: w.out, top }
    }

    /// The one that a place in the document comes to.
    pub fn index(&self, dom: &Dom, styles: &StyleTree, p: Point) -> usize {
        let i = self.list.partition_point(|s| select::order(dom, s.own, p) == Ordering::Less);
        // After the only thing on an empty line is still on it.
        let around = |p: Point| {
            let mut n = if select::is_text(dom, p.node) { dom.shown_in(p.node) } else { Some(p.node) };
            while let Some(k) = n.filter(|&k| k != self.top && !styles.styles.get(k).and_then(|s| s.as_ref()).is_some_and(|s| block(s))) {
                n = dom.shown_in(k);
            }
            n
        };
        if let Some(before) = i.checked_sub(1).and_then(|k| self.list.get(k)) {
            let here = around(p);
            if before.c == '\n' && around(before.own) == here && self.list.get(i).is_none_or(|s| around(s.own) != here) {
                return i - 1;
            }
        }
        i.min(self.list.len() - 1)
    }

    /// The characters alone, to count words by.
    pub fn reading(&self) -> Reading {
        // The last is the end of the last line, after which there is nothing.
        Reading { chars: self.list[..self.list.len() - 1].iter().map(|s| Ch::new(s.c, s.own, s.end.at)).collect() }
    }

    /// One step on from the `i`th place, or back, as far as that needs no layout.
    pub fn step(&self, i: usize, back: bool, by: Grain) -> usize {
        let last = self.list.len() - 1;
        let edge = |k: usize| self.list[k].c == '\n';
        match by {
            Grain::DocumentEnd => if back { 0 } else { last },
            Grain::LineEnd | Grain::ParagraphEnd => {
                if back { (0..i).rev().find(|&k| edge(k)).map_or(0, |k| k + 1) } else { (i..=last).find(|&k| edge(k)).unwrap_or(last) }
            }
            Grain::Paragraph => {
                let from = self.step(i, true, Grain::ParagraphEnd);
                if !back {
                    (self.step(i, false, Grain::ParagraphEnd) + 1).min(last)
                } else if from < i {
                    from
                } else {
                    self.step(i.saturating_sub(1), true, Grain::ParagraphEnd)
                }
            }
            _ => self.reading().step(i, back, by).min(last),
        }
    }

    /// Where a caret shows at each of the places, those that are laid out.
    pub fn bars(&self, root: &LBox, dom: &Dom, fonts: &mut Fonts) -> Vec<Held> {
        let n = self.list.len();
        let (mut left, mut right): (Vec<Held>, Vec<Held>) = (vec![None; n], vec![None; n]);
        let mut by_node: HashMap<NodeId, Vec<usize>> = HashMap::default();
        for (i, s) in self.list.iter().enumerate() {
            by_node.entry(s.mark.unwrap_or(s.own.node)).or_default().push(i);
        }
        let mut along: HashMap<NodeId, Along> = HashMap::default();
        select::pieces(root, &mut |f| {
            let (Some(n), FragKind::Text { text, font }) = (f.node, &f.kind) else { return };
            let Some(mine) = by_node.get(&n) else { return };
            let holder = Holder(f as *const _ as *const ());
            let NodeData::Text(t) = &dom.nodes[n].data else {
                // The end of an empty line.
                mine.iter().for_each(|&i| left[i] = Some(((f.x, f.y, f.y + f.h), holder)));
                return;
            };
            let along = along.entry(n).or_insert_with(|| Along::new(t, f.style.text_transform));
            let wide = fonts.widths(*font, f.style.font_size, f.style.letter_spacing, text);
            let mut x = f.x;
            for (c, w) in text.chars().zip(wide) {
                let (a, z) = along.next(c);
                let k = mine.partition_point(|&i| self.list[i].own.at < a);
                if let Some(&i) = mine.get(k).filter(|&&i| self.list[i].own.at == a && a < z) {
                    left[i].get_or_insert(((x, f.y, f.y + f.h), holder));
                    right[i] = Some(((x + w, f.y, f.y + f.h), holder));
                }
                x += w;
            }
        });
        for (i, s) in self.list.iter().enumerate() {
            let Some(m) = s.mark.filter(|&m| left[i].is_none() && dom.tag(m) != "br") else { continue };
            let Some(b) = crate::layout::box_of(root, m) else { continue };
            let holder = Holder(b as *const _ as *const ());
            if s.c == THING {
                let r = b.border_box();
                left[i] = Some(((r.0, r.1, r.3), holder));
                right[i] = Some(((r.2, r.1, r.3), holder));
            } else {
                left[i] = Some(((b.x, b.y, b.y + b.style.font_size * 1.15), holder));
            }
        }
        let bar = |i: usize| {
            let s = &self.list[i];
            let on = s.p != s.own || s.c == '\n' && s.mark.is_none();
            let before = i.checked_sub(1).filter(|_| on).and_then(|k| right[k]);
            match (left[i], before) {
                // Before a picture it is as high as the letter before that.
                (Some(l), Some(b)) if s.c == THING && l.0.1 < b.0.2 && b.0.1 < l.0.2 => Some(b),
                (None, b) => b,
                (l, _) => l,
            }
        };
        (0..n).map(bar).collect()
    }

    /// The place nearest a point, in what was hit if there are any there.
    pub fn nearest(&self, bars: &[Held], dom: &Dom, hit: Option<NodeId>, x: f32, y: f32) -> Option<usize> {
        let best = |within: Option<NodeId>| {
            let mut best: Option<((f32, f32), usize)> = None;
            for (i, b) in bars.iter().enumerate() {
                let (Some((b, _)), s) = (b, &self.list[i]) else { continue };
                if within.is_some_and(|w| !(dom.holds(w, Some(s.own.node)) || s.mark == Some(w) || dom.holds(w, Some(s.p.node)))) {
                    continue;
                }
                let d = ((b.1 - y).max(y - b.2).max(0.0).round(), (x - b.0).abs());
                if best.is_none_or(|(old, _)| d < old) {
                    best = Some((d, i));
                }
            }
            best.map(|b| b.1)
        };
        let mut up = hit.filter(|&h| dom.holds(self.top, Some(h)));
        while let Some(w) = up.filter(|&w| w != self.top) {
            if let Some(i) = best(Some(w)) {
                return Some(i);
            }
            up = dom.shown_in(w);
        }
        best(None)
    }

    /// The place on the line above or below that is nearest to `x`, or the end of this line.
    fn by_line(&self, bars: &[Held], i: usize, back: bool, to_end: bool, x: f32) -> Option<usize> {
        let (_, top, bottom) = bars.get(i)?.as_ref()?.0;
        let middle = (top + bottom) / 2.0;
        let on = |b: &Bar| b.1 < middle && b.2 > middle || (b.1 >= top && b.2 <= bottom);
        if to_end {
            let same = |k: &usize| bars[*k].as_ref().is_some_and(|b| on(&b.0));
            return if back { (0..=i).rev().take_while(same).last() } else { (i..bars.len()).take_while(same).last() };
        }
        let mut best: Option<((f32, f32), usize)> = None;
        for (k, b) in bars.iter().enumerate() {
            let Some((b, _)) = b else { continue };
            let m = (b.1 + b.2) / 2.0;
            let dy = if back { top - m } else { m - bottom };
            if dy <= 0.0 || on(b) {
                continue;
            }
            let d = (dy, (b.0 - x).abs());
            // Letters of different heights may stand on one line.
            if best.is_none_or(|(o, _)| if (d.0 - o.0).abs() < 4.0 { d.1 < o.1 } else { d.0 < o.0 }) {
                best = Some((d, k));
            }
        }
        best.map(|b| b.1)
    }
}

/// Where the caret shows at a place in what is edited.
pub fn shown(root: &LBox, dom: &Dom, styles: &StyleTree, host: NodeId, p: Point, fonts: &mut Fonts) -> Held {
    let all = Stops::new(dom, styles, host);
    let i = all.index(dom, styles, p);
    *all.bars(root, dom, fonts).get(i)?
}

/// Move the end of a selection in what is edited, or the caret. `goal` is how far along the line it
/// was when it began to go up and down, which is told back.
#[allow(clippy::too_many_arguments)]
pub fn moved(dom: &Dom, styles: &StyleTree, root: Option<&LBox>, fonts: &mut Fonts, host: NodeId, r: Range, extend: bool, back: bool, by: Grain, goal: Option<f32>) -> (Range, Option<f32>) {
    if !extend && !r.empty() && by == Grain::Character {
        let (from, to) = r.ends(dom);
        return (Range::at(if back { from } else { to }), None);
    }
    let all = Stops::new(dom, styles, host);
    let i = all.index(dom, styles, r.focus);
    let mut kept = None;
    let to = match (by, root) {
        (Grain::Line | Grain::LineEnd, Some(root)) => {
            let bars = all.bars(root, dom, fonts);
            let x = goal.or(bars[i].map(|b| b.0.0)).unwrap_or(0.0);
            if by == Grain::Line {
                kept = Some(x);
            }
            let to = all.by_line(&bars, i, back, by == Grain::LineEnd, x);
            to.unwrap_or_else(|| all.step(i, back, if by == Grain::Line { Grain::DocumentEnd } else { by }))
        }
        (Grain::Line, None) => i,
        _ => all.step(i, back, by),
    };
    let to = all.list[to].p;
    (if extend { Range { focus: to, ..r } } else { Range::at(to) }, kept)
}
