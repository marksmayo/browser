//! What is selected in a document: two places in its tree, which the user and scripts both set, and
//! the text that lies between them as Chrome reads it, with its words, lines and paragraphs.

use crate::css::{Display, Float, TextTransform, UserSelect, Visibility, WhiteSpace};
use crate::dom::{Dom, NodeData, NodeId};
use crate::font::Fonts;
use crate::layout::{self, Frag, FragKind, Kind, LBox, Replaced};
use crate::map::{HashMap, HashSet};
use crate::style::{Style, StyleTree};
use std::cmp::Ordering;
use std::rc::Rc;

/// A place in a document: before a UTF-16 unit of a text, or before a child of anything else.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Point {
    pub node: NodeId,
    pub at: usize,
}

/// A selection runs from where it was begun to where it was last moved, which may come before.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Range {
    pub anchor: Point,
    pub focus: Point,
}

impl Range {
    pub fn at(p: Point) -> Range {
        Range { anchor: p, focus: p }
    }
    pub fn empty(&self) -> bool {
        self.anchor == self.focus
    }
    /// Its two ends, the first one first.
    pub fn ends(&self, dom: &Dom) -> (Point, Point) {
        if order(dom, self.anchor, self.focus) == Ordering::Greater { (self.focus, self.anchor) } else { (self.anchor, self.focus) }
    }
}

/// The selections of a page: one for each of its documents, and the document last worked in.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Chosen {
    pub of: HashMap<NodeId, Range>,
    pub hand: NodeId,
}

impl Chosen {
    pub fn get(&self, doc: NodeId) -> Option<Range> {
        self.of.get(&doc).copied()
    }
    pub fn set(&mut self, doc: NodeId, r: Option<Range>) {
        match r {
            Some(r) => drop(self.of.insert(doc, r)),
            None => drop(self.of.remove(&doc)),
        }
        self.hand = doc;
    }
}

pub fn is_text(dom: &Dom, n: NodeId) -> bool {
    dom.nodes.get(n).is_some_and(|n| matches!(n.data, NodeData::Text(_)))
}

/// The way down to a place from the top of its tree, as numbers that can be compared one by one:
/// odd for what is in a child, even for what is between two.
fn way(dom: &Dom, p: Point) -> Vec<usize> {
    let mut out = vec![p.at * 2];
    let mut n = p.node;
    while let Some(up) = dom.shown_in(n).or_else(|| dom.up(n)) {
        let i = dom.shown(up).iter().position(|&c| c == n).unwrap_or(0);
        out.push(i * 2 + 1);
        n = up;
    }
    out.reverse();
    out
}

/// Which of two places comes first as the page is shown, shadow trees being where their hosts are.
pub fn order(dom: &Dom, a: Point, b: Point) -> Ordering {
    if a.node == b.node {
        return a.at.cmp(&b.at);
    }
    way(dom, a).cmp(&way(dom, b))
}

/// The characters of a text as they are shown before white space is dealt with, each with the
/// UTF-16 units of the text that it stands for.
fn spell(text: &str, how: TextTransform, mut each: impl FnMut(char, usize, usize)) {
    let mut at = 0;
    let mut start = true;
    for c in text.chars() {
        let to = at + c.len_utf16();
        let first = start && c.is_alphanumeric();
        if first {
            start = false;
        } else if c.is_whitespace() {
            start = true;
        }
        match how {
            TextTransform::Uppercase => c.to_uppercase().for_each(|c| each(c, at, to)),
            TextTransform::Capitalize if first => c.to_uppercase().for_each(|c| each(c, at, to)),
            TextTransform::Lowercase => c.to_lowercase().for_each(|c| each(c, at, to)),
            _ => each(c, at, to),
        }
        at = to;
    }
}

/// A character that takes no room of its own.
pub fn unseen(c: char) -> bool {
    matches!(c, '\u{AD}' | '\u{200B}'..='\u{200F}' | '\u{2060}' | '\u{FEFF}')
}

/// Where there is something that is not text, which no word goes across.
pub const THING: char = '\0';
const NOWHERE: u32 = u32::MAX;

/// A character of what a document reads as, and the part of a text it comes from. Line breaks
/// and tabs between boxes come from nowhere.
#[derive(Clone, Copy, Debug)]
pub struct Ch {
    pub c: char,
    node: u32,
    at: u32,
    to: u32,
}

impl Ch {
    pub fn new(c: char, at: Point, to: usize) -> Ch {
        Ch { c, node: at.node as u32, at: at.at as u32, to: to as u32 }
    }
    pub fn node(&self) -> Option<NodeId> {
        (self.node != NOWHERE).then_some(self.node as usize)
    }
    pub fn start(&self) -> Option<Point> {
        self.node().map(|node| Point { node, at: self.at as usize })
    }
    pub fn end(&self) -> Option<Point> {
        self.node().map(|node| Point { node, at: self.to as usize })
    }
}

/// What to read of a document.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum What {
    /// What can be selected.
    Selectable,
    /// What can be found: also what is in text fields and what can be opened up.
    Findable,
}

/// The text of a document, or of part of it, as it reads.
pub struct Reading {
    pub chars: Vec<Ch>,
}

struct Walk<'a> {
    dom: &'a Dom,
    styles: &'a StyleTree,
    what: What,
    out: Vec<Ch>,
    /// Something was read, and this was the last of it.
    last: Option<char>,
    /// White space that shows only if more text follows on the line.
    gap: Option<(NodeId, usize, usize)>,
    /// There is text on the line.
    line: bool,
    from: Option<Point>,
    to: Option<Point>,
    /// Nothing was read yet since the place to begin at, which the line break before a block shows.
    begun: bool,
    /// The end was come to, but white space before it is not settled yet.
    ending: bool,
    done: bool,
}

impl Walk<'_> {
    fn style(&self, n: NodeId) -> Option<&Rc<Style>> {
        self.styles.styles.get(n)?.as_ref()
    }

    fn push(&mut self, c: char, from: Option<(NodeId, usize, usize)>) {
        let (node, at, to) = from.map_or((NOWHERE, 0, 0), |f| (f.0 as u32, f.1 as u32, f.2 as u32));
        self.out.push(Ch { c, node, at, to });
        (self.last, self.begun) = (Some(c), false);
    }

    /// Text or a thing comes on the line: the white space before it shows. Answers whether to put it there.
    fn flow(&mut self) -> bool {
        if let Some(g) = self.gap.take() {
            self.push(' ', Some(g));
        }
        self.line = true;
        self.done |= self.ending;
        !self.done
    }

    /// A line ends or begins here, whatever is on it.
    fn cut(&mut self) {
        (self.gap, self.line) = (None, false);
        self.done |= self.ending;
    }

    fn begin(&mut self) {
        self.out.clear();
        // In the midst of white space, what shows of it was before.
        let last = self.gap.map(|_| ' ');
        (self.last, self.gap, self.from, self.begun) = (last, None, None, true);
    }

    fn end(&mut self) {
        self.to = None;
        (self.ending, self.done) = (true, self.gap.is_none());
    }

    /// Whether reading has come to the places it was asked to begin and end at.
    fn pass(&mut self, n: NodeId, at: usize) {
        if self.from.is_some_and(|p| p.node == n && p.at <= at) {
            self.begin();
        }
        if self.to.is_some_and(|p| p.node == n && p.at <= at) {
            self.end();
        }
    }

    fn text(&mut self, n: NodeId, text: &str, st: &Rc<Style>) {
        let show = st.visibility == Visibility::Visible && (self.what == What::Findable || st.user_select != UserSelect::None);
        let collapse = st.white_space.joins();
        let lines = !matches!(st.white_space, WhiteSpace::Normal | WhiteSpace::Nowrap);
        // `spell` runs a closure, which must not hold on to the walk while it is worked with.
        let mut all = Vec::with_capacity(text.len());
        spell(text, st.text_transform, |c, a, z| all.push((c, a, z)));
        let mut len = 0;
        for (c, a, z) in all {
            self.pass(n, a);
            if self.done {
                return;
            }
            len = z;
            if !show {
                // Text that cannot be selected parts the white space on both sides of it.
                if let Some(g) = self.gap.take_if(|_| st.visibility == Visibility::Visible && !c.is_whitespace()) {
                    self.push(' ', Some(g));
                    self.last = Some('x');
                }
                continue;
            }
            if c == '\n' && lines {
                self.cut();
                if self.done {
                    return;
                }
                self.push('\n', Some((n, a, z)));
            } else if matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0C') && collapse {
                // The first of several is the one that shows.
                if self.gap.is_none() && self.line && self.last != Some(' ') {
                    self.gap = Some((n, a, z));
                }
            } else if c != '\r' {
                if !self.flow() {
                    return;
                }
                self.push(c, Some((n, a, z)));
            }
        }
        self.pass(n, len.max(self.from.filter(|p| p.node == n).map_or(0, |p| p.at)).max(self.to.filter(|p| p.node == n).map_or(0, |p| p.at)));
    }

    fn thing(&mut self, n: NodeId, at: usize) {
        if self.flow() {
            self.push(THING, Some((n, at, at + 1)));
            self.last = Some('x');
        }
    }

    fn inside(&mut self, n: NodeId) {
        let dom = self.dom;
        for (i, &c) in dom.shown(n).iter().enumerate() {
            self.pass(n, i);
            if self.done {
                return;
            }
            self.node(c);
            if self.done {
                return;
            }
        }
        self.pass(n, dom.shown(n).len());
    }

    fn node(&mut self, n: NodeId) {
        let dom = self.dom;
        let e = match &dom.nodes[n].data {
            NodeData::Text(t) => {
                if let Some(st) = self.dom.shown_in(n).and_then(|p| self.style(p)).cloned() {
                    if st.display != Display::None {
                        self.text(n, t, &st);
                    }
                }
                return;
            }
            NodeData::Element(e) => e,
            _ => return,
        };
        let Some(st) = self.style(n).cloned() else { return };
        if st.display == Display::None {
            return;
        }
        let tag = match e.ns.as_deref() {
            None => e.tag.as_str(),
            Some(crate::html::SVG_NS) => if e.tag == "text" { "svg text" } else if e.tag == "title" { "img" } else { "svg" },
            Some(_) => "",
        };
        let finding = self.what == What::Findable;
        match tag {
            "br" => {
                self.pass(n, 0);
                if !self.done && st.user_select != UserSelect::None && st.visibility == Visibility::Visible {
                    self.cut();
                    if !self.done {
                        self.push('\n', None);
                    }
                }
                return;
            }
            "img" | "canvas" | "iframe" | "object" | "embed" | "video" | "audio" | "input" | "select" | "textarea" | "progress" | "meter" => {
                self.pass(n, 0);
                if self.done {
                    return;
                }
                let at = self.dom.nodes[n].parent.and_then(|p| self.dom.nodes[p].children.iter().position(|&c| c == n)).unwrap_or(0);
                let parent = self.dom.nodes[n].parent.unwrap_or(n);
                self.thing(parent, at);
                if finding && crate::forms::is_text_field(e) && !(tag == "input" && crate::forms::input_type(e) == "password") && st.visibility == Visibility::Visible {
                    let mut at = 0;
                    for c in crate::forms::raw(self.dom, n).chars() {
                        self.push(c, Some((n, at, at + c.len_utf16())));
                        at += c.len_utf16();
                    }
                    self.thing(parent, at);
                }
                return;
            }
            _ => {}
        }
        // What is cut to nothing is not there.
        if !finding && st.clips() && (st.height == crate::style::Size::Px(0.0) || st.width == crate::style::Size::Px(0.0)) && self.from.is_none() && self.to.is_none() {
            return;
        }
        // The text of a page of a PDF is placed line by line over its picture.
        let of_pdf = || dom.shown_in(n).and_then(|p| dom.shown(p).first().copied()).and_then(|c| dom.element(c)).is_some_and(|e| e.attr("data-swish-pdf").is_some());
        let apart = (st.is_abs() || st.float != Float::None) && !of_pdf();
        let inner = matches!(st.display, Display::InlineBlock | Display::InlineFlex | Display::InlineGrid | Display::InlineTable | Display::InlineOldBox);
        // Items of flex boxes and grids are blocks, whatever they say.
        let item = self.dom.shown_in(n).and_then(|p| self.style(p)).is_some_and(|p| matches!(p.display, Display::Flex | Display::InlineFlex | Display::Grid | Display::InlineGrid));
        let block = item || tag == "svg text" || matches!(st.display, Display::Block | Display::ListItem | Display::Table | Display::TableRow | Display::TableCaption | Display::Flex | Display::Grid | Display::FlowRoot | Display::OldBox);
        let own_lines = block || apart || inner || st.display == Display::TableCell;
        let before = (self.gap, self.line);
        if inner && !apart && !item {
            if finding {
                self.thing(n, 0);
            } else if !self.flow() {
                return;
            }
        }
        if own_lines {
            if block && !apart || st.display == Display::TableCell {
                self.cut();
            } else {
                (self.gap, self.line) = (None, false);
            }
            if self.done {
                return;
            }
            if finding && apart {
                self.push(THING, None);
            }
        }
        let fresh = self.last.map_or(self.begun, |c| c != '\n');
        if st.display == Display::TableCell {
            let later = self.dom.shown_in(n).is_some_and(|p| self.dom.shown(p).iter().find(|&&c| self.style(c).is_some_and(|s| s.display == Display::TableCell)) != Some(&n));
            if later && fresh {
                self.push('\t', None);
            }
        } else if block && !apart && tag != "body" && fresh {
            self.push('\n', None);
        }
        let closed = e.ns.is_none() && ((tag == "details" && e.attr("open").is_none()) || until_found(e));
        if !closed {
            self.inside(n);
        } else {
            let summary = self.dom.nodes[n].children.iter().copied().find(|&c| tag == "details" && self.dom.tag(c) == "summary");
            if let Some(s) = summary {
                self.node(s);
            }
            if finding && !self.done {
                if tag == "details" {
                    self.cut();
                    self.push('\n', None);
                }
                for &c in dom.shown(n).iter().filter(|&&c| Some(c) != summary) {
                    self.node(c);
                }
            }
        }
        if self.done {
            return;
        }
        if apart && !finding {
            (self.gap, self.line) = before;
        } else if own_lines {
            if inner && !item && !apart {
                (self.gap, self.line) = (None, true);
                if finding {
                    self.push(THING, None);
                }
            } else {
                if finding && apart {
                    self.push(THING, None);
                }
                self.cut();
            }
        }
        if self.done {
            return;
        }
        if block && !apart && tag != "body" && self.last.is_some() {
            if self.last != Some('\n') {
                self.push('\n', None);
                if tag == "p" {
                    self.push('\n', None);
                }
            } else if tag == "p" {
                self.push('\n', None);
            }
        }
    }
}

/// Is an element hidden until something in it is looked for?
pub fn until_found(e: &crate::dom::Element) -> bool {
    e.ns.is_none() && e.attr("hidden").is_some_and(|v| v.eq_ignore_ascii_case("until-found"))
}

/// Groups of characters that belong together in a word.
fn group(c: char) -> u8 {
    match c {
        ' ' | '\t' | '\n' | '\u{A0}' | '\u{3000}' => 0,
        '\u{3041}'..='\u{309F}' => 2,
        '\u{30A0}'..='\u{30FF}' => 3,
        '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}' | '\u{20000}'..='\u{3FFFF}' => 9,
        c if c.is_alphanumeric() || c == '_' || unseen(c) || joined(c) => 1,
        _ => 8,
    }
}

/// A mark that goes on the character before it.
pub fn joined(c: char) -> bool {
    matches!(c as u32, 0x300..=0x36F | 0x483..=0x489 | 0x591..=0x5BD | 0x610..=0x61A | 0x64B..=0x65F | 0x93A..=0x94F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0x3099..=0x309A | 0xFE20..=0xFE2F)
}

/// How far a selection is moved at a time.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Grain {
    Character,
    Word,
    Sentence,
    Line,
    Paragraph,
    LineEnd,
    SentenceEnd,
    ParagraphEnd,
    DocumentEnd,
}

impl Grain {
    pub fn parse(s: &str) -> Option<Grain> {
        Some(match s {
            "character" => Grain::Character,
            "word" => Grain::Word,
            "sentence" => Grain::Sentence,
            "line" => Grain::Line,
            "paragraph" => Grain::Paragraph,
            "lineboundary" => Grain::LineEnd,
            "sentenceboundary" => Grain::SentenceEnd,
            "paragraphboundary" => Grain::ParagraphEnd,
            "documentboundary" => Grain::DocumentEnd,
            _ => return None,
        })
    }
}

impl Reading {
    pub fn new(dom: &Dom, styles: &StyleTree, top: NodeId, what: What) -> Reading {
        Reading::part(dom, styles, top, what, None)
    }

    /// What lies between two places in texts (see `settle`), or everything.
    fn part(dom: &Dom, styles: &StyleTree, top: NodeId, what: What, ends: Option<(Point, Point)>) -> Reading {
        let mut w = Walk { dom, styles, what, out: Vec::new(), last: None, gap: None, line: false, from: ends.map(|e| e.0), to: ends.map(|e| e.1), begun: false, ending: false, done: false };
        if dom.element(top).is_some() { w.node(top) } else { w.inside(top) }
        if w.from.is_some() {
            w.out.clear();
        }
        Reading { chars: w.out }
    }

    /// The place among the characters that a place in the document is at.
    pub fn index(&self, dom: &Dom, p: Point) -> usize {
        // Characters from nowhere go with the next one that comes from somewhere.
        let (mut lo, mut hi) = (0, self.chars.len());
        let seek = way(dom, p);
        while lo < hi {
            let mid = (lo + hi) / 2;
            let Some(i) = (mid..hi).find(|&i| self.chars[i].node().is_some()) else {
                hi = mid;
                continue;
            };
            let c = self.chars[i].start().unwrap();
            let before = if c.node == p.node { c.at < p.at } else { way(dom, c) < seek };
            if before { lo = i + 1 } else { hi = mid }
        }
        // After the last character of a text, or before the first of the next: not between the two.
        let last = self.chars[..lo].iter().rposition(|c| c.node().is_some());
        let end = last.map_or(0, |i| i + 1);
        if last.is_some_and(|i| self.chars[i].node() == Some(p.node)) {
            return end;
        }
        self.chars[lo..].iter().position(|c| c.node().is_some()).map_or(end, |i| lo + i)
    }

    /// The place in the document that is before the `i`th character.
    pub fn point(&self, i: usize, back: bool) -> Option<Point> {
        let before = i.checked_sub(1).and_then(|i| self.chars.get(i)).and_then(|c| c.end());
        let after = self.chars.get(i).and_then(|c| c.start());
        if back { after.or(before) } else { before.or(after) }
    }

    /// Can a selection end before the `i`th character?
    fn stop(&self, i: usize) -> bool {
        let to = |c: Option<&Ch>| c.is_some_and(|c| c.node().is_some());
        let blank = self.chars.get(i).is_some_and(|c| c.c == '\n') && i > 0 && self.chars[i - 1].c == '\n';
        (to(self.chars.get(i)) || (i > 0 && to(self.chars.get(i - 1))) || blank) && !self.chars.get(i).is_some_and(|c| joined(c.c) || unseen(c.c))
    }

    /// Where a paragraph starts and ends that has the `i`th character in it.
    pub fn paragraph(&self, i: usize) -> (usize, usize) {
        let edge = |c: &Ch| matches!(c.c, '\n' | '\t') && c.node().is_none() || c.c == '\n';
        let i = i.min(self.chars.len());
        let from = self.chars[..i].iter().rposition(edge).map_or(0, |k| k + 1);
        let to = self.chars[i..].iter().position(edge).map_or(self.chars.len(), |k| i + k);
        (from, to)
    }

    /// The word, the white space or the sign that the `i`th character is in.
    pub fn word(&self, i: usize) -> (usize, usize) {
        let (from, to) = self.paragraph(i);
        if from == to {
            return (from, to);
        }
        let i = i.clamp(from, to - 1);
        let mut at = from;
        while at < to {
            let end = self.word_end(at, to);
            if i < end {
                return (at, end);
            }
            at = end;
        }
        (i, i + 1)
    }

    /// The end of what begins at `at`: a word, a run of white space, or one sign.
    fn word_end(&self, at: usize, to: usize) -> usize {
        let c = |i: usize| self.chars[i].c;
        let kind = group(c(at));
        let mut i = at + 1;
        if kind == 8 || kind == 9 {
            let some: Vec<char> = self.chars[at..to.min(at + 64)].iter().map(|c| c.c).collect();
            return at + crate::emoji::after(&some, 0).max(1);
        }
        while i < to {
            let k = group(c(i));
            // An apostrophe between letters is in the word, and a point or a comma between digits.
            let inside = kind == 1 && i + 1 < to && group(c(i + 1)) == 1
                && (matches!(c(i), '\'' | '\u{2019}') && (c(i - 1).is_alphabetic() && c(i + 1).is_alphabetic()) || matches!(c(i), '\'' | '.' | ',' | ';') && c(i - 1).is_numeric() && c(i + 1).is_numeric());
            if k != kind && !inside && !joined(c(i)) {
                break;
            }
            i += 1;
        }
        i
    }

    /// From `i`, the next or the last place of a kind, as far as the text alone can tell.
    pub fn step(&self, i: usize, back: bool, by: Grain) -> usize {
        let n = self.chars.len();
        let blank = |k: usize| group(self.chars[k].c) == 0;
        match (by, back) {
            (Grain::DocumentEnd, true) => (0..=n).find(|&k| self.stop(k)).unwrap_or(0),
            (Grain::DocumentEnd, false) => (0..=n).rev().find(|&k| self.stop(k)).unwrap_or(n),
            (Grain::ParagraphEnd | Grain::LineEnd, true) => self.paragraph(i).0,
            (Grain::ParagraphEnd | Grain::LineEnd, false) => self.paragraph(i).1,
            (Grain::Character | Grain::Line, true) => {
                let from = i.saturating_sub(256);
                let some: Vec<char> = self.chars[from..i].iter().map(|c| c.c).collect();
                let k = from + crate::emoji::before(&some, some.len());
                (0..=k.min(i.saturating_sub(1))).rev().find(|&k| self.stop(k)).unwrap_or(i)
            }
            (Grain::Character | Grain::Line, false) => {
                let some: Vec<char> = self.chars[i..n.min(i + 64)].iter().map(|c| c.c).collect();
                let k = i + crate::emoji::after(&some, 0);
                (k.max(i + 1)..=n).find(|&k| self.stop(k)).unwrap_or(i)
            }
            (Grain::Word, true) => {
                let mut k = i;
                while k > 0 && blank(k - 1) {
                    k -= 1;
                }
                if k > 0 { self.word(k - 1).0 } else { self.step(0, true, Grain::DocumentEnd) }
            }
            (Grain::Word, false) => {
                // As on Windows, on to where the next word starts.
                let mut k = if i < n && !blank(i) { self.word(i).1 } else { i };
                while k < n && blank(k) && (k == i || self.chars[k].c != '\n') {
                    k += 1;
                }
                if k < n { k } else { self.step(n, false, Grain::DocumentEnd) }
            }
            (Grain::Sentence | Grain::SentenceEnd, _) => self.sentence(i, back),
            (Grain::Paragraph, back) => {
                // As far into the next one as it is into this one.
                let (from, to) = self.paragraph(i);
                let next = if back { (0..from).rev().find(|&k| self.chars[k].c != '\n') } else { (to..n).find(|&k| self.chars[k].c != '\n') };
                let Some(k) = next else { return if back { from } else { to } };
                let (a, z) = self.paragraph(k);
                (a + (i - from)).min(z)
            }
        }
    }

    fn sentence(&self, i: usize, back: bool) -> usize {
        let (from, to) = self.paragraph(if back { i.saturating_sub(1) } else if self.chars.get(i).is_some_and(|c| c.c == '\n') { i + 1 } else { i });
        let mut starts = vec![from];
        for k in from + 1..to {
            let c = |k: usize| self.chars[k].c;
            if group(c(k - 1)) == 0 && group(c(k)) != 0 {
                let end = (from..k - 1).rev().find(|&j| group(c(j)) != 0 && !matches!(c(j), '"' | '\'' | ')' | '\u{201D}' | '\u{2019}'));
                if end.is_some_and(|j| matches!(c(j), '!' | '?' | '\u{2026}') || (c(j) == '.' && !c(k).is_lowercase())) {
                    starts.push(k);
                }
            }
        }
        if back {
            starts.into_iter().rev().find(|&s| s < i).unwrap_or(from)
        } else {
            starts.into_iter().find(|&s| s > i).unwrap_or(to)
        }
    }

    pub fn text(&self) -> String {
        self.chars.iter().map(|c| c.c).filter(|c| *c != THING).collect()
    }
}

/// The place in a text that a place between nodes comes to, as Chrome has it: what is just after
/// it if that begins there, or else the end of what came before.
pub fn settle(dom: &Dom, styles: &StyleTree, p: Point, end: bool) -> Point {
    if is_text(dom, p.node) || (dom.element(p.node).is_none() && !matches!(dom.nodes[p.node].data, NodeData::Document)) {
        return p;
    }
    let shown = |n: NodeId| -> bool {
        let of = if is_text(dom, n) { dom.shown_in(n) } else { Some(n) };
        let Some(st) = of.and_then(|p| styles.styles.get(p)?.as_ref()) else { return false };
        let NodeData::Text(t) = &dom.nodes[n].data else { return st.display != Display::None && st.visibility == Visibility::Visible };
        st.display != Display::None && st.visibility == Visibility::Visible && (!t.trim_matches(|c: char| c.is_ascii_whitespace()).is_empty() || !st.white_space.joins() && !t.is_empty())
    };
    /// The first text or picture, or the last.
    fn first(dom: &Dom, n: NodeId, shown: &dyn Fn(NodeId) -> bool, last: bool) -> Option<NodeId> {
        if is_text(dom, n) || matches!(dom.tag(n), "img" | "input" | "textarea" | "select" | "canvas" | "iframe") {
            return shown(n).then_some(n);
        }
        if matches!(dom.tag(n), "br" | "script" | "style") {
            return None;
        }
        let kids = dom.shown(n);
        if last { kids.iter().rev().find_map(|&c| first(dom, c, shown, true)) } else { kids.iter().find_map(|&c| first(dom, c, shown, false)) }
    }
    let kids = dom.shown(p.node);
    let whole = |n: NodeId| if let NodeData::Text(t) = &dom.nodes[n].data { t.encode_utf16().count() } else { 0 };
    let start = |n: NodeId| {
        let NodeData::Text(t) = &dom.nodes[n].data else { return 0 };
        let keep = styles.styles.get(dom.shown_in(n).unwrap_or(0)).and_then(|s| s.as_ref()).is_some_and(|s| !s.white_space.joins());
        if keep { 0 } else { t.len() - t.trim_start_matches(|c: char| c.is_ascii_whitespace()).len() }
    };
    // Beside a picture is a place in what it stands in.
    let beside = |(node, at): (NodeId, usize), after: bool| match dom.shown_in(node).filter(|_| !is_text(dom, node)) {
        Some(p) => Point { node: p, at: dom.shown(p).iter().position(|&c| c == node).unwrap_or(0) + after as usize },
        None => Point { node, at },
    };
    if let Some(n) = kids.get(p.at).and_then(|&c| first(dom, c, &shown, false)) {
        return beside((n, start(n)), false);
    }
    if kids.get(p.at).is_some_and(|&c| matches!(dom.tag(c), "img" | "input" | "canvas" | "br")) {
        return p;
    }
    let back = kids[..p.at.min(kids.len())].iter().rev().find_map(|&c| first(dom, c, &shown, true));
    let on = || kids.get(p.at..).unwrap_or_default().iter().find_map(|&c| first(dom, c, &shown, false));
    let back = back.map(|n| beside((n, whole(n)), true));
    let on = || on().map(|n| beside((n, start(n)), false));
    if end { back.or_else(on) } else { on().or(back) }.unwrap_or(p)
}

/// The selected text, as it is to be written down.
pub fn plain(dom: &Dom, styles: &StyleTree, r: &Range) -> String {
    let (from, to) = r.ends(dom);
    if from == to {
        return String::new();
    }
    let top = dom.top(from.node);
    let (a, z) = (settle(dom, styles, from, false), settle(dom, styles, to, true));
    if order(dom, a, z) != Ordering::Less {
        return String::new();
    }
    // Only the block that holds both ends has to be read.
    let mut root = common(dom, a.node, z.node).unwrap_or(top);
    let whole = |n: NodeId| dom.element(n).is_some() && styles.styles.get(n).and_then(|s| s.as_ref()).is_some_and(|st| matches!(st.display, Display::Block | Display::Table | Display::Flex | Display::Grid | Display::ListItem | Display::FlowRoot));
    while !whole(root) {
        match dom.shown_in(root) {
            Some(p) => root = p,
            None => break,
        }
    }
    let mut out = Reading::part(dom, styles, root, What::Selectable, Some((a, z))).text();
    // Chrome writes the end of a table's last row when the selection ends after the table.
    if !is_text(dom, to.node) && to != z && to.at > 0 {
        let mut last = dom.shown(to.node).get(to.at - 1).copied();
        while let Some(n) = last {
            if dom.tag(n) == "table" {
                if !out.ends_with('\n') {
                    out.push('\n');
                }
                break;
            }
            last = dom.shown(n).iter().rev().copied().find(|&c| dom.element(c).is_some() || matches!(&dom.nodes[c].data, NodeData::Text(t) if !t.trim().is_empty()));
        }
    }
    out
}

/// The innermost node that two are both in.
pub fn common(dom: &Dom, a: NodeId, b: NodeId) -> Option<NodeId> {
    let chain = |n: NodeId| std::iter::successors(Some(n), |&n| dom.shown_in(n).or_else(|| dom.up(n)));
    let of_a: HashSet<NodeId> = chain(a).collect();
    chain(b).find(|n| of_a.contains(n))
}

/// The parts of texts, and the other things, that lie between two places.
#[derive(Default)]
pub struct Spans {
    /// UTF-16 units; the whole of a text goes up to `usize::MAX`.
    pub texts: HashMap<NodeId, (usize, usize)>,
    pub things: HashSet<NodeId>,
}

pub fn spans(dom: &Dom, from: Point, to: Point) -> Spans {
    fn go(dom: &Dom, n: NodeId, ends: (Point, Point), on: &mut bool, out: &mut Spans) -> bool {
        let (from, to) = ends;
        if is_text(dom, n) {
            let a = if n == from.node { from.at } else { 0 };
            let z = if n == to.node { to.at } else { usize::MAX };
            *on |= n == from.node;
            if *on && a < z {
                out.texts.insert(n, (a, z));
            }
            return n != to.node;
        }
        let kids = dom.shown(n);
        for i in 0..=kids.len() {
            *on |= n == from.node && i == from.at.min(kids.len());
            if n == to.node && i == to.at.min(kids.len()) {
                return false;
            }
            let Some(&c) = kids.get(i) else { break };
            if *on && (is_picture(dom, c) || matches!(dom.tag(c), "video" | "svg")) {
                out.things.insert(c);
            }
            if !go(dom, c, ends, on, out) {
                return false;
            }
        }
        true
    }
    let mut out = Spans::default();
    let top = common(dom, from.node, to.node).unwrap_or(Dom::ROOT);
    go(dom, top, (from, to), &mut false, &mut out);
    out
}

/// What is marked in a piece of text: characters of it as it is laid out, and how they are marked.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Mark {
    pub from: usize,
    pub to: usize,
    pub how: How,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum How {
    Selected,
    /// A place that is looked for, and the one of them in hand.
    Found,
    InHand,
    /// A word that is not in the dictionary: it has a line under it.
    Misspelt,
    /// What an input method is putting together, and the part of it being converted: a line, and a strong one.
    Composed,
    Converted,
}

impl How {
    /// It is a line under the text, and changes nothing else.
    pub fn line(self) -> bool {
        matches!(self, How::Misspelt | How::Composed | How::Converted)
    }
}

/// The marks of a layout, by the pieces of it: they stay where they are while it lives.
#[derive(Default)]
pub struct Marks {
    pub texts: HashMap<*const Frag, Vec<Mark>>,
    pub things: HashSet<*const LBox>,
    /// The caret in what is edited.
    pub caret: crate::stops::Held,
}

/// Follows the pieces of a text through the layout, telling which character of the text each shown one is.
pub struct Along {
    list: Vec<(char, usize, usize)>,
    i: usize,
}

impl Along {
    pub fn new(text: &str, how: TextTransform) -> Along {
        let mut list = Vec::with_capacity(text.len());
        spell(text, how, |c, a, z| list.push((c, a, z)));
        Along { list, i: 0 }
    }
    /// The units that a shown character stands for; none if the layout put it there.
    pub fn next(&mut self, c: char) -> (usize, usize) {
        let end = self.list.last().map_or(0, |l| l.2);
        let same = |a: char, b: char| a == b || (a.is_whitespace() && b.is_whitespace()) || (a == layout::SOFT && b == '\u{AD}');
        let mut k = self.i;
        while let Some(&(a, ..)) = self.list.get(k) {
            if same(a, c) {
                self.i = k + 1;
                return (self.list[k].1, self.list[k].2);
            }
            if !(a.is_whitespace() || unseen(a)) {
                break;
            }
            k += 1;
        }
        // A hyphen where the line was broken, or dots where it was cut; or a letter that changed in a way not foreseen.
        let here = self.list.get(self.i).map_or(end, |l| l.1);
        if matches!(c, '-' | '\u{2010}' | '\u{2026}') || unseen(c) || k >= self.list.len() {
            return (here, here);
        }
        self.i = k + 1;
        (self.list[k].1, self.list[k].2)
    }
}

/// Every piece of text in a layout, in the order the document has them.
pub fn pieces<'a>(b: &'a LBox, each: &mut dyn FnMut(&'a Frag)) {
    for f in b.lines.iter().flat_map(|l| &l.frags) {
        match &f.kind {
            FragKind::Atomic(a) => pieces(a, each),
            FragKind::Text { .. } => each(f),
            _ => {}
        }
    }
    b.children.iter().for_each(|c| pieces(c, each));
}

/// Mark parts of texts in a layout. What is in a text field goes by the field.
pub fn mark(root: &LBox, dom: &Dom, wanted: &HashMap<NodeId, Vec<(usize, usize, How)>>, out: &mut Marks) {
    if wanted.is_empty() {
        return;
    }
    let mut along: HashMap<NodeId, Along> = HashMap::default();
    pieces(root, &mut |f| {
        let (Some(n), FragKind::Text { text, .. }) = (f.node, &f.kind) else { return };
        let Some(parts) = wanted.get(&n) else { return };
        if let [(0, usize::MAX, how)] = parts[..] {
            if how != How::Selected || f.style.user_select != UserSelect::None {
                out.texts.entry(f).or_default().push(Mark { from: 0, to: usize::MAX, how });
            }
            return;
        }
        let along = along.entry(n).or_insert_with(|| match &dom.nodes[n].data {
            NodeData::Text(t) => Along::new(t, f.style.text_transform),
            _ => Along::new(&crate::forms::raw(dom, n), TextTransform::None),
        });
        let units: Vec<(usize, usize)> = text.chars().map(|c| along.next(c)).collect();
        let (Some(first), Some(last)) = (units.first(), units.last()) else { return };
        for &(a, z, how) in parts {
            if z <= first.0 || a >= last.1 || (how == How::Selected && f.style.user_select == UserSelect::None) {
                continue;
            }
            let hit = |u: &(usize, usize)| u.1 > a && u.0 < z && u.0 != u.1;
            if let (Some(from), Some(to)) = (units.iter().position(hit), units.iter().rposition(hit)) {
                out.texts.entry(f).or_default().push(Mark { from, to: to + 1, how });
            }
        }
    });
}

/// Mark the pictures of a layout that are selected.
pub fn mark_things(b: &LBox, things: &HashSet<NodeId>, out: &mut Marks) {
    if things.is_empty() {
        return;
    }
    if matches!(b.kind, Kind::Replaced(Replaced::Image(_) | Replaced::Canvas(..))) && b.node.is_some_and(|n| things.contains(&n)) && b.style.user_select != UserSelect::None {
        out.things.insert(b);
    }
    for f in b.lines.iter().flat_map(|l| &l.frags) {
        if let FragKind::Atomic(a) = &f.kind {
            mark_things(a, things, out);
        }
    }
    b.children.iter().for_each(|c| mark_things(c, things, out));
}

/// Where pieces of a text with marks show, one rectangle for each.
pub fn marked_rects(root: &LBox, marks: &Marks, fonts: &mut Fonts) -> Vec<(How, (f32, f32, f32, f32))> {
    let mut out = Vec::new();
    if marks.texts.is_empty() {
        return out;
    }
    pieces(root, &mut |f| {
        for m in marks.texts.get(&(f as *const Frag)).into_iter().flatten() {
            let (a, z) = extent(f, m, fonts);
            out.push((m.how, (a, f.y, z, f.y + f.h)));
        }
    });
    out
}

/// From where to where a mark reaches in a piece of text.
pub fn extent(f: &Frag, m: &Mark, fonts: &mut Fonts) -> (f32, f32) {
    let FragKind::Text { text, font } = &f.kind else { return (f.x, f.x) };
    // A tab is as wide as the line has it.
    if m.from == 0 && (m.to == usize::MAX || text == "\t") {
        return (f.x, f.x + f.w);
    }
    let wide = fonts.widths(*font, f.style.font_size, f.style.letter_spacing, text);
    let up = |k: usize| f.x + wide.iter().take(k).sum::<f32>();
    (up(m.from), up(m.to))
}

/// What a point of a layout is nearest to.
struct Near<'a> {
    off: (f32, f32),
    x: f32,
    frag: Option<&'a Frag>,
    thing: Option<&'a LBox>,
}

fn closer<'a>(best: &mut Option<Near<'a>>, new: Near<'a>) {
    if best.as_ref().is_none_or(|b| new.off < b.off) {
        *best = Some(new);
    }
}

fn distance(x: f32, y: f32, r: (f32, f32, f32, f32)) -> (f32, f32) {
    let far = |v: f32, a: f32, b: f32| if v < a { a - v } else { (v - b).max(0.0) };
    (far(y, r.1, r.3), far(x, r.0, r.2))
}

/// Look for the text and pictures nearest a point, all of it where it was laid out.
fn nearest<'a>(b: &'a LBox, at: (f32, f32), off: (f32, f32), scroll: f32, held: bool, fits: &dyn Fn(NodeId) -> bool, best: &mut Option<Near<'a>>) {
    let (mut x, mut y) = at;
    let fixed = held || b.style.position == crate::css::Position::Fixed;
    if fixed && !held {
        y -= scroll;
    }
    if let Some(m) = &b.matrix {
        let Some(back) = crate::effects::invert(m) else { return };
        (x, y) = crate::effects::apply(&back, x, y);
    }
    if b.style.visibility == Visibility::Collapse {
        return;
    }
    if let (Kind::Replaced(Replaced::Image(_) | Replaced::Canvas(..)), Some(n)) = (&b.kind, b.node) {
        if b.style.user_select != UserSelect::None && b.style.visibility == Visibility::Visible && fits(n) {
            let d = distance(x, y, b.border_box());
            closer(best, Near { off: (off.0 + d.0, off.1 + d.1), x, frag: None, thing: Some(b) });
        }
        return;
    }
    let mut off = off;
    if let Some(r) = layout::clip_box(b) {
        let d = distance(x, y, r);
        off = (off.0 + d.0, off.1 + d.1);
        (x, y) = (x.clamp(r.0, r.2.max(r.0)), y.clamp(r.1, (r.3 - 1.0).max(r.1)));
        if best.as_ref().is_some_and(|b| off >= b.off) {
            return;
        }
    }
    for l in &b.lines {
        for f in &l.frags {
            match &f.kind {
                FragKind::Text { .. } if f.style.visibility == Visibility::Visible && f.style.user_select != UserSelect::None && f.node.is_some_and(fits) => {
                    let d = distance(x, y, (f.x, f.y.min(l.y), f.x + f.w, (f.y + f.h).max(l.y + l.h)));
                    closer(best, Near { off: (off.0 + d.0, off.1 + d.1), x, frag: Some(f), thing: None });
                }
                FragKind::Atomic(a) => nearest(a, (x, y), off, scroll, fixed, fits, best),
                _ => {}
            }
        }
    }
    b.children.iter().for_each(|c| nearest(c, (x, y), off, scroll, fixed, fits, best));
}

/// A picture is selected as a whole. That of a page of a PDF is what its text is written on.
fn is_picture(dom: &Dom, n: NodeId) -> bool {
    n < dom.nodes.len() && dom.element(n).is_some_and(|e| e.tag == "img" || e.tag == "canvas" && e.attr("data-swish-pdf").is_none())
}

/// The place in a document nearest a point of its layout, and whether the point is on what is there.
/// `hit` is the node that shows at the point: what is in it comes first.
pub fn place(root: &LBox, dom: &Dom, hit: Option<NodeId>, x: f32, y: f32, scroll: f32, fonts: &mut Fonts) -> Option<(Point, bool)> {
    let mut best = None;
    let mut within = hit;
    while let Some(w) = within {
        let known = std::cell::RefCell::new(HashMap::<NodeId, bool>::default());
        let fits = |n: NodeId| -> bool {
            if let Some(&k) = known.borrow().get(&n) {
                return k;
            }
            let is = n < dom.nodes.len() && (is_text(dom, n) || is_picture(dom, n)) && std::iter::successors(Some(n), |&n| dom.shown_in(n)).any(|n| n == w);
            known.borrow_mut().insert(n, is);
            is
        };
        nearest(root, (x, y), (0.0, 0.0), scroll, false, &fits, &mut best);
        if best.is_some() {
            break;
        }
        within = dom.shown_in(w);
    }
    if best.is_none() {
        let fits = |n: NodeId| is_text(dom, n) || is_picture(dom, n);
        nearest(root, (x, y), (0.0, 0.0), scroll, false, &fits, &mut best);
    }
    let near = best?;
    let on = near.off == (0.0, 0.0);
    if let Some(b) = near.thing {
        let n = b.node?;
        let parent = dom.nodes[n].parent?;
        let i = dom.nodes[parent].children.iter().position(|&c| c == n)?;
        let r = b.border_box();
        return Some((Point { node: parent, at: i + (near.x > (r.0 + r.2) / 2.0) as usize }, on));
    }
    let f = near.frag?;
    let n = f.node?;
    let FragKind::Text { text, font } = &f.kind else { return None };
    // Which characters of the text these are is found by going through all of its pieces.
    let NodeData::Text(t) = &dom.nodes[n].data else { return None };
    let mut along = Along::new(t, f.style.text_transform);
    let mut units: Vec<(usize, usize)> = Vec::new();
    pieces(root, &mut |p| {
        if let (true, FragKind::Text { text, .. }) = (p.node == Some(n) && units.is_empty(), &p.kind) {
            let here: Vec<(usize, usize)> = text.chars().map(|c| along.next(c)).collect();
            if std::ptr::eq(p, f) {
                units = here;
            }
        }
    });
    let wide = fonts.widths(*font, f.style.font_size, f.style.letter_spacing, text);
    let mut left = f.x;
    let mut at = units.last()?.1;
    for (i, (w, first)) in wide.into_iter().zip(crate::emoji::firsts(text)).enumerate() {
        if first && near.x < left + w / 2.0 {
            at = units.get(i)?.0;
            break;
        }
        left += w;
    }
    Some((Point { node: n, at }, on))
}

/// Where places in texts show, each with the number it came with: left, top and bottom. Those that
/// are not laid out are left out.
pub fn tops(root: &LBox, dom: &Dom, wanted: &[(usize, Point)], fonts: &mut Fonts) -> Vec<(usize, (f32, f32, f32))> {
    let mut by_node: HashMap<NodeId, Vec<(usize, usize)>> = HashMap::default();
    for &(i, p) in wanted {
        by_node.entry(p.node).or_default().push((p.at, i));
    }
    let mut along: HashMap<NodeId, Along> = HashMap::default();
    let mut out = Vec::new();
    pieces(root, &mut |f| {
        let (Some(n), FragKind::Text { text, font }) = (f.node, &f.kind) else { return };
        let Some(left) = by_node.get_mut(&n).filter(|l| !l.is_empty()) else { return };
        let along = along.entry(n).or_insert_with(|| match &dom.nodes[n].data {
            NodeData::Text(t) => Along::new(t, f.style.text_transform),
            _ => Along::new(&crate::forms::raw(dom, n), TextTransform::None),
        });
        let units: Vec<(usize, usize)> = text.chars().map(|c| along.next(c)).collect();
        let mut wide = None;
        left.retain(|&(at, i)| {
            let Some(k) = units.iter().position(|u| u.1 > at) else { return true };
            let wide = wide.get_or_insert_with(|| fonts.widths(*font, f.style.font_size, f.style.letter_spacing, text));
            out.push((i, (f.x + wide.iter().take(k).sum::<f32>(), f.y, f.y + f.h)));
            false
        });
    });
    out
}

/// Where a caret at a place in a text would show: left, top and bottom.
pub fn caret(root: &LBox, dom: &Dom, p: Point, fonts: &mut Fonts) -> Option<(f32, f32, f32)> {
    let NodeData::Text(t) = &dom.nodes[p.node].data else { return None };
    let mut along: Option<Along> = None;
    let mut out = None;
    pieces(root, &mut |f| {
        let FragKind::Text { text, font } = &f.kind else { return };
        if f.node != Some(p.node) {
            return;
        }
        let along = along.get_or_insert_with(|| Along::new(t, f.style.text_transform));
        let units: Vec<(usize, usize)> = text.chars().map(|c| along.next(c)).collect();
        if units.first().is_none_or(|u| u.0 > p.at) && out.is_some() {
            return;
        }
        let wide = fonts.widths(*font, f.style.font_size, f.style.letter_spacing, text);
        let k = units.iter().position(|u| u.0 >= p.at).unwrap_or(units.len());
        out = Some((f.x + wide.iter().take(k).sum::<f32>(), f.y, f.y + f.h));
    });
    out
}

/// From a place, the one on the line above or below, or at an end of its own line.
pub fn by_line(root: &LBox, dom: &Dom, p: Point, back: bool, to_end: bool, x: Option<f32>, fonts: &mut Fonts) -> Option<Point> {
    let (own_x, top, bottom) = caret(root, dom, p, fonts)?;
    let x = x.unwrap_or(own_x);
    let middle = (top + bottom) / 2.0;
    if to_end {
        // The pieces of the line it stands on, as the layout has them.
        fn line<'a>(b: &'a LBox, n: NodeId, x: f32, y: f32) -> Option<&'a layout::Line> {
            for l in &b.lines {
                if l.frags.iter().any(|f| f.node == Some(n) && matches!(f.kind, FragKind::Text { .. }) && y >= f.y && y <= f.y + f.h && x >= f.x - 0.5 && x <= f.x + f.w + 0.5) {
                    return Some(l);
                }
                for f in &l.frags {
                    if let FragKind::Atomic(a) = &f.kind {
                        if let Some(l) = line(a, n, x, y) {
                            return Some(l);
                        }
                    }
                }
            }
            b.children.iter().find_map(|c| line(c, n, x, y))
        }
        let l = line(root, p.node, own_x, middle)?;
        let mut on = l.frags.iter().filter(|f| matches!(f.kind, FragKind::Text { .. }) && f.node.is_some_and(|n| is_text(dom, n)));
        let f = if back { on.next()? } else { on.next_back()? };
        return place(root, dom, f.node, if back { f.x - 1.0 } else { f.x + f.w + 1.0 }, f.y + f.h / 2.0, 0.0, fonts).map(|p| p.0);
    }
    // The nearest line that lies wholly on that side.
    let mut best: Option<((f32, f32), &Frag)> = None;
    pieces(root, &mut |f| {
        if !f.node.is_some_and(|n| is_text(dom, n)) || f.style.visibility != Visibility::Visible || f.style.user_select == UserSelect::None {
            return;
        }
        let m = f.y + f.h / 2.0;
        let dy = if back { top - m } else { m - bottom };
        if dy <= 0.0 {
            return;
        }
        let d = (dy.round(), distance(x, m, (f.x, f.y, f.x + f.w, f.y + f.h)).1);
        if best.as_ref().is_none_or(|b| d < b.0) {
            best = Some((d, f));
        }
    });
    let f = best?.1;
    place(root, dom, f.node, x, f.y + f.h / 2.0, 0.0, fonts).map(|p| p.0)
}

/// The outermost element around a node that can only be selected whole.
pub fn whole(dom: &Dom, styles: &StyleTree, n: NodeId) -> Option<NodeId> {
    std::iter::successors(Some(n), |&n| dom.shown_in(n)).filter(|&n| dom.element(n).is_some()).take_while(|&n| styles.styles.get(n).and_then(|s| s.as_ref()).is_some_and(|s| s.user_select == UserSelect::All)).last()
}

/// What a selection becomes when it is moved, or one end of it is, as the keys and `Selection.modify` do.
#[allow(clippy::too_many_arguments)]
pub fn moved(dom: &Dom, styles: &StyleTree, root: Option<&LBox>, fonts: &mut Fonts, r: Range, extend: bool, back: bool, by: Grain) -> Range {
    if let Some(top) = crate::editing::host(dom, r.focus.node) {
        return crate::stops::moved(dom, styles, root, fonts, top, r, extend, back, by, None).0;
    }
    let all = Reading::new(dom, styles, dom.top(r.focus.node), What::Selectable);
    if !extend && !r.empty() && by == Grain::Character {
        let (from, to) = r.ends(dom);
        return Range::at(if back { from } else { to });
    }
    let focus = settle(dom, styles, r.focus, true);
    let laid = match by {
        Grain::Line | Grain::LineEnd => root.and_then(|l| by_line(l, dom, focus, back, by == Grain::LineEnd, None, fonts)),
        _ => None,
    };
    let to = laid.or_else(|| {
        if by == Grain::DocumentEnd {
            return if back { all.chars.iter().find_map(|c| c.start()) } else { all.chars.iter().rev().find_map(|c| c.end()) };
        }
        let by = if by == Grain::Line { Grain::DocumentEnd } else { by };
        let i = all.step(all.index(dom, focus), back, by);
        all.point(i, back || matches!(by, Grain::Word | Grain::Paragraph))
    });
    let to = to.unwrap_or(r.focus);
    if extend { Range { focus: to, ..r } } else { Range::at(to) }
}
