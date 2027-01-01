//! Find in page: the places where a piece of text stands, in the page, in its text fields and in
//! its frames, also where it is folded away until something in it is looked for.

use crate::dom::{Dom, NodeData, NodeId};
use crate::font::Fonts;
use crate::map::HashMap;
use crate::net::Net;
use crate::page::Page;
use crate::select::{self, How, Point, Range, Reading, What};
use crate::style::StyleTree;
use std::rc::Rc;

/// What is looked for, and how.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Ask {
    pub text: String,
    /// Capitals and accents count.
    pub case: bool,
    /// Only whole words.
    pub words: bool,
}

impl From<&str> for Ask {
    fn from(text: &str) -> Ask {
        Ask { text: text.to_string(), ..Ask::default() }
    }
}

/// A place where the text stands.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Place {
    pub doc: NodeId,
    pub from: Point,
    pub to: Point,
}

/// What is looked for in a page, and what was found of it.
pub struct Sought {
    pub ask: Ask,
    pub places: Rc<Vec<Place>>,
    /// Which of them is in hand.
    pub at: usize,
    /// Another number whenever any of this changes.
    pub stamp: u64,
    /// The state of the document it was found in.
    changes: u64,
}

/// The same with the frames of other origins: those look through themselves, and only tell how many
/// places they have. They come after the page's own.
pub struct Hunt {
    ask: Ask,
    own: usize,
    kids: Vec<(NodeId, usize)>,
    at: Option<usize>,
    /// What the marks along the scroll bar were last made for.
    marked: (usize, u32),
}

impl Hunt {
    fn of(&self) -> usize {
        self.own + self.kids.iter().map(|k| k.1).sum::<usize>()
    }
}

fn stamp() -> u64 {
    thread_local!(static LAST: std::cell::Cell<u64> = const { std::cell::Cell::new(0) });
    LAST.with(|l| {
        l.set(l.get() + 1);
        l.get()
    })
}

/// A character as it is compared: without its accents and its case, unless they count. That may be
/// several, or none at all.
fn fold(c: char, case: bool, out: &mut Vec<char>) {
    let c = match c {
        _ if select::unseen(c) => return,
        '\n' => c,
        '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' => '\'',
        '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{201F}' => '"',
        c if c.is_whitespace() => ' ',
        c => c,
    };
    if c.is_ascii() {
        out.push(if case { c } else { c.to_ascii_lowercase() });
        return;
    }
    let mut units = [0; 2];
    let apart = brio::normal::normalize(c.encode_utf16(&mut units), false, !case);
    for c in char::decode_utf16(apart).flatten() {
        if case {
            out.push(c);
            continue;
        }
        match c {
            // The marks that make other letters of Japanese ones count.
            '\u{3099}' | '\u{309A}' => out.push(c),
            _ if select::joined(c) => {}
            '\u{DF}' | '\u{1E9E}' => out.extend(['s', 's']),
            '\u{E6}' | '\u{C6}' => out.extend(['a', 'e']),
            '\u{153}' | '\u{152}' => out.extend(['o', 'e']),
            '\u{F8}' | '\u{D8}' => out.push('o'),
            '\u{142}' | '\u{141}' => out.push('l'),
            '\u{111}' | '\u{110}' => out.push('d'),
            '\u{127}' | '\u{126}' => out.push('h'),
            '\u{30A1}'..='\u{30F6}' => out.extend(char::from_u32(c as u32 - 0x60)),
            c => out.extend(c.to_lowercase().filter(|c| !select::joined(*c))),
        }
    }
}

/// The stretches of a reading that match, as places among its characters.
pub fn matches(read: &Reading, ask: &Ask) -> Vec<(usize, usize)> {
    let mut wanted = Vec::new();
    ask.text.chars().for_each(|c| fold(c, ask.case, &mut wanted));
    let Some(&first) = wanted.first() else { return Vec::new() };
    let mut text: Vec<char> = Vec::with_capacity(read.chars.len());
    let mut of: Vec<u32> = Vec::with_capacity(read.chars.len());
    for (i, c) in read.chars.iter().enumerate() {
        // What stands between boxes is not text, whatever it is written as.
        if c.node().is_none() {
            text.push(select::THING);
        } else {
            fold(c.c, ask.case, &mut text);
        }
        of.resize(text.len(), i as u32);
    }
    let letter = |i: Option<usize>| i.and_then(|i| read.chars.get(i)).is_some_and(|c| c.c.is_alphanumeric() || c.c == '_');
    let m = wanted.len();
    let mut out = Vec::new();
    let mut k = 0;
    while k + m <= text.len() {
        if text[k] != first || text[k..k + m] != wanted[..] {
            k += 1;
            continue;
        }
        let (a, z) = (of[k] as usize, of[k + m - 1] as usize);
        // It begins and ends where characters do, and not before an accent that counts.
        let whole = (k == 0 || of[k - 1] as usize != a) && of.get(k + m).is_none_or(|&n| n as usize != z) && !(ask.case && text.get(k + m).is_some_and(|c| select::joined(*c)));
        let mut end = z + 1;
        while read.chars.get(end).is_some_and(|c| select::joined(c.c)) {
            end += 1;
        }
        let word = !ask.words || (!(letter(Some(a)) && letter(a.checked_sub(1))) && !(letter(Some(z)) && letter(Some(end))));
        if whole && word {
            out.push((a, end));
            k += m;
        } else {
            k += 1;
        }
    }
    out
}

/// The places in one document, and where among them those of the frames in it go.
fn places(dom: &Dom, doc: NodeId, read: &Reading, ask: &Ask) -> Vec<(usize, Place)> {
    matches(read, ask).into_iter().filter_map(|(a, z)| Some((a, Place { doc, from: read.chars[a].start()?, to: read.chars[z - 1].end()? }))).filter(|(_, p)| p.from.node < dom.nodes.len()).collect()
}

/// For `window.find`: the next place after what is selected, or the last before it.
pub fn next(dom: &Dom, styles: &StyleTree, doc: NodeId, ask: &Ask, from: Option<Range>, back: bool, round: bool) -> Option<Range> {
    let read = Reading::new(dom, styles, doc, What::Findable);
    // Fields and what is folded away are for the user's own looking.
    let folded = |n: NodeId| {
        let Some(e) = dom.element(n) else { return false };
        select::until_found(e) || e.tag == "details" && e.attr("open").is_none()
    };
    let open = |n: NodeId| dom.element(n).is_none() && {
        let up: Vec<NodeId> = std::iter::successors(Some(n), |&n| dom.shown_in(n)).collect();
        !up.iter().enumerate().any(|(i, &n)| folded(n) && !(i > 0 && dom.tag(up[i - 1]) == "summary"))
    };
    let all: Vec<_> = matches(&read, ask).into_iter().filter(|m| read.chars[m.0].start().is_some_and(|p| open(p.node))).collect();
    let range = |&(a, z): &(usize, usize)| Some(Range { anchor: read.chars[a].start()?, focus: read.chars[z - 1].end()? });
    let found = match from.map(|r| r.ends(dom)) {
        Some((_, to)) if !back => {
            let i = read.index(dom, to);
            all.iter().find(|m| m.0 >= i)
        }
        Some((from, _)) => {
            let i = read.index(dom, from);
            all.iter().rev().find(|m| m.1 <= i)
        }
        None => if back { all.last() } else { all.first() },
    };
    found.or(if !round { None } else if back { all.last() } else { all.first() }).and_then(range)
}

impl Page {
    /// Every place where the text stands, in the order the page is read.
    fn search(&mut self, net: &mut Net, fonts: &mut Fonts, doc: NodeId, ask: &Ask, out: &mut Vec<Place>) {
        let inner: HashMap<NodeId, NodeId> = self.dom.frames.iter().map(|(d, e)| (*e, *d)).collect();
        let found = self.styled(net, fonts, doc, |dom, styles, _| {
            let read = Reading::new(dom, styles, doc, What::Findable);
            let mine = places(dom, doc, &read, ask);
            let mut frames = Vec::new();
            if !inner.is_empty() {
                for (i, c) in read.chars.iter().enumerate().filter(|(_, c)| c.c == select::THING) {
                    let el = c.start().and_then(|p| dom.nodes[p.node].children.get(p.at));
                    frames.extend(el.and_then(|el| inner.get(el)).map(|d| (i, *d)));
                }
            }
            (mine, frames)
        });
        let Some((mine, frames)) = found else { return };
        let mut mine = mine.into_iter().peekable();
        for (i, d) in frames {
            while let Some((_, p)) = mine.next_if(|m| m.0 < i) {
                out.push(p);
            }
            self.search(net, fonts, d, ask, out);
        }
        out.extend(mine.map(|m| m.1));
    }

    /// Look for text in the page, or with a `step` go on to the next or the last place it stands.
    /// Answers which place is in hand (from one) of how many, and where to scroll to see it.
    pub fn seek(&mut self, net: &mut Net, fonts: &mut Fonts, ask: impl Into<Ask>, step: i32) -> (usize, usize, Option<f32>) {
        let ask = &ask.into();
        self.sync(net, fonts);
        self.repaint = true;
        if ask.text.is_empty() {
            self.sought = None;
            return (0, 0, None);
        }
        let changes = crate::dom::changes();
        let old = self.sought.take();
        let places = match &old {
            Some(o) if o.ask == *ask && o.changes == changes => o.places.clone(),
            _ => {
                let mut all = Vec::new();
                self.search(net, fonts, Dom::ROOT, ask, &mut all);
                Rc::new(all)
            }
        };
        let n = places.len();
        if n == 0 {
            self.sought = Some(Sought { ask: ask.clone(), places, at: 0, stamp: stamp(), changes });
            return (0, 0, None);
        }
        let last = old.as_ref().and_then(|o| o.places.get(o.at)).copied();
        let same = last.and_then(|l| places.iter().position(|p| p.from == l.from));
        let at = match same {
            Some(i) if step != 0 => (i as i32 + step).rem_euclid(n as i32) as usize,
            // The place in hand stays so while more of it is typed.
            Some(i) => i,
            // Else the first after where that was or after what is selected, or the first in view or below.
            None => self.first(&places, last, fonts),
        };
        self.sought = Some(Sought { ask: ask.clone(), places, at, stamp: stamp(), changes });
        let scroll = self.show_found(net, fonts);
        (at + 1, n, scroll)
    }

    /// Look for text in the page and in its frames, or go on by a `step`. Answers where to scroll to.
    pub fn hunt(&mut self, net: &mut Net, fonts: &mut Fonts, ask: Ask, step: i32) -> Option<f32> {
        let on = self.hunt.as_ref().filter(|h| h.ask == ask && step != 0 && !h.kids.is_empty()).map(|h| (h.at, h.of()));
        if let Some((at, of)) = on {
            if of == 0 {
                return None;
            }
            let to = at.map_or(if step > 0 { 0 } else { of - 1 }, |a| (a as i32 + step).rem_euclid(of as i32) as usize);
            return self.turn_to(net, fonts, Some(to));
        }
        let (at, own, to) = self.seek(net, fonts, ask.clone(), step);
        let mut kids: Vec<(NodeId, usize)> = crate::apart::shown().into_iter().map(|el| (el, 0)).collect();
        kids.sort_by(|a, b| select::order(&self.dom, Point { node: a.0, at: 0 }, Point { node: b.0, at: 0 }));
        for k in &kids {
            crate::apart::find(k.0, &ask, None);
        }
        let marked = self.hunt.as_ref().filter(|h| h.ask == ask).map_or((usize::MAX, 0), |h| h.marked);
        self.hunt = Some(Hunt { ask, own, kids, at: at.checked_sub(1), marked });
        to
    }

    /// The same for a page in a frame, which the page around it tells which place to have in hand.
    pub fn hunt_at(&mut self, net: &mut Net, fonts: &mut Fonts, ask: Ask, at: Option<usize>) -> Option<f32> {
        if self.hunt.as_ref().is_none_or(|h| h.ask != ask) || at.is_none() {
            self.hunt(net, fonts, ask, 0);
        }
        self.turn_to(net, fonts, at)
    }

    /// Have that place in hand, or none.
    fn turn_to(&mut self, net: &mut Net, fonts: &mut Fonts, at: Option<usize>) -> Option<f32> {
        let h = self.hunt.as_mut()?;
        let mut first = h.own;
        let mut el = None;
        for &(kid, n) in &h.kids {
            let mine = at.filter(|a| (first..first + n).contains(a)).map(|a| a - first);
            let had = h.at.is_some_and(|a| (first..first + n).contains(&a));
            if mine.is_some() || had {
                crate::apart::find(kid, &h.ask, mine);
            }
            if mine.is_some() {
                el = Some(kid);
            }
            first += n;
        }
        h.at = at.filter(|a| *a < first);
        let own = h.at.filter(|a| *a < h.own);
        if let Some(s) = &mut self.sought {
            (s.at, s.stamp) = (own.unwrap_or(usize::MAX), stamp());
            self.repaint = true;
        }
        if let Some(el) = el {
            // The frame is brought into view; where in it the place is, is for the page in it to see to.
            let root = self.root.as_ref()?;
            let [r, _] = crate::layout::rect_of(root, &self.dom, el)?;
            let (scroll, _, vh) = self.view;
            return (r.1 < scroll || r.3 > scroll + vh).then(|| (r.1 - ((vh - (r.3 - r.1)) / 2.0).max(0.0)).max(0.0));
        }
        own.and_then(|_| self.show_found(net, fonts))
    }

    /// Frames tell how many places they have.
    pub fn far_found(&mut self, net: &mut Net, fonts: &mut Fonts, told: Vec<(NodeId, usize)>) -> Option<f32> {
        let framed = net.top.is_some();
        let h = self.hunt.as_mut()?;
        for (el, n) in told {
            let Some(i) = h.kids.iter().position(|k| k.0 == el) else { continue };
            let first = h.own + h.kids[..i].iter().map(|k| k.1).sum::<usize>();
            let was = std::mem::replace(&mut h.kids[i].1, n);
            // The place in hand stays the same one, though there are others before it now.
            if let Some(a) = h.at.as_mut().filter(|a| **a >= first + was) {
                *a = *a - was + n;
            }
        }
        // With nothing in the page itself it is the first there is in a frame.
        if h.at.is_none() && h.of() > 0 && !framed {
            return self.turn_to(net, fonts, Some(0));
        }
        None
    }

    /// Which place is in hand, and how many there are.
    pub fn found(&self) -> (Option<usize>, usize) {
        self.hunt.as_ref().map_or((None, 0), |h| (h.at, h.of()))
    }

    /// The marks along the scroll bar, if there are others than before.
    pub fn new_marks(&mut self, fonts: &mut Fonts) -> Option<Vec<f32>> {
        let now = (self.sought.as_ref().map_or(0, |s| Rc::as_ptr(&s.places) as usize), self.height.to_bits());
        let h = self.hunt.as_mut()?;
        if std::mem::replace(&mut h.marked, now) == now {
            return None;
        }
        Some(self.found_marks(fonts))
    }

    /// The place to begin with.
    fn first(&self, places: &[Place], last: Option<Place>, fonts: &mut Fonts) -> usize {
        let doc = self.hand();
        let from = last.map(|l| (l.doc, l.from)).or_else(|| self.range().map(|r| (doc, r.ends(&self.dom).0)));
        if let Some((doc, p)) = from.filter(|f| f.1.node < self.dom.nodes.len()) {
            // Of many places, the first not before this one is looked for by halves.
            let mine: Vec<usize> = (0..places.len()).filter(|&i| places[i].doc == doc).collect();
            let i = mine.partition_point(|&i| select::order(&self.dom, places[i].from, p) == std::cmp::Ordering::Less);
            if let Some(&i) = mine.get(i) {
                return i;
            }
        }
        let scroll = self.view.0;
        let tops = self.found_tops(places, fonts);
        tops.iter().position(|t| t.is_some_and(|t| t.1 >= scroll)).unwrap_or(0)
    }

    /// Where places show in the page: left, top and bottom of where each begins.
    fn found_tops(&self, places: &[Place], fonts: &mut Fonts) -> Vec<Option<(f32, f32, f32)>> {
        let mut out = vec![None; places.len()];
        let mut docs: Vec<NodeId> = places.iter().map(|p| p.doc).collect();
        docs.sort_unstable();
        docs.dedup();
        for doc in docs {
            let (Some((root, _)), Some(off)) = (self.laid(doc), self.corner(doc)) else { continue };
            let mine: Vec<(usize, Point)> = places.iter().enumerate().filter(|(_, p)| p.doc == doc).map(|(i, p)| (i, p.from)).collect();
            for (i, at) in select::tops(root, &self.dom, &mine, fonts) {
                out[i] = Some((at.0 + off.0, at.1 + off.1, at.2 + off.1));
            }
        }
        out
    }

    /// How far down the page each of the places is, as shares of its height: for the marks along the scroll bar.
    pub fn found_marks(&self, fonts: &mut Fonts) -> Vec<f32> {
        let Some(s) = &self.sought else { return Vec::new() };
        let all = self.height.max(1.0);
        let mut out: Vec<f32> = self.found_tops(&s.places, fonts).into_iter().flatten().map(|t| (t.1 / all).clamp(0.0, 1.0)).collect();
        out.sort_by(f32::total_cmp);
        // No bar is as many pixels high.
        out.dedup_by(|a, b| (*a - *b).abs() < 0.0005);
        out
    }

    /// Bring the place in hand into view: what it is folded away in is opened, and the boxes around
    /// it are scrolled. Answers how far the page itself is to be scrolled.
    fn show_found(&mut self, net: &mut Net, fonts: &mut Fonts) -> Option<f32> {
        let p = *self.sought.as_ref().and_then(|s| s.places.get(s.at))?;
        self.open_up(net, fonts, p.from.node);
        // Scripts may have heard of it, and changed anything.
        if p.from.node >= self.dom.nodes.len() {
            return None;
        }
        let (_, top, bottom) = self.found_tops(&[p], fonts)[0]?;
        if let Some((n, b, at)) = self.port_around(p.from.node) {
            let y = self.corner(p.doc).map_or(0.0, |o| o.1);
            let by = crate::scroll::needed(top - y, bottom - y, b.1, b.3);
            if by != 0.0 {
                let middle = (b.3 - b.1 - (bottom - top)) / 3.0;
                self.scroll_part(net, fonts, n, (at.0, at.1 + top - y - b.1 - middle));
            }
        }
        let (_, top, bottom) = self.found_tops(&[p], fonts)[0]?;
        let (scroll, _, vh) = self.view;
        let seen = top >= scroll && bottom <= scroll + vh;
        (!seen).then(|| (top - vh / 3.0).max(0.0))
    }

    /// Open what a node is folded away in: a closed `<details>`, or something hidden until it is found.
    fn open_up(&mut self, net: &mut Net, fonts: &mut Fonts, n: NodeId) {
        let mut shut = Vec::new();
        let mut last = n;
        let mut up = self.dom.up(n);
        while let Some(p) = up {
            if let Some(e) = self.dom.element(p) {
                let folded = e.tag == "details" && e.ns.is_none() && e.attr("open").is_none() && self.dom.nodes[p].children.iter().copied().find(|&c| self.dom.tag(c) == "summary") != Some(last);
                if folded || select::until_found(e) {
                    shut.push(p);
                }
            }
            last = p;
            up = self.dom.up(p);
        }
        if shut.is_empty() {
            return;
        }
        // The outermost first, as they would be opened by hand.
        for p in shut.into_iter().rev() {
            if self.is_live() {
                self.send(net, fonts, "reveal", Some(p), (0.0, 0.0), "");
            } else if let NodeData::Element(e) = &mut self.dom.nodes[p].data {
                if e.tag == "details" {
                    e.attrs.push(("open".into(), String::new()));
                }
                e.attrs.retain(|a| a.0 != "hidden");
                crate::dom::changed();
                self.stale();
            }
        }
        self.sync(net, fonts);
        // That changed the document, but not what there is to find in it.
        if let Some(s) = &mut self.sought {
            (s.changes, s.stamp) = (crate::dom::changes(), stamp());
        }
    }

    /// The find bar was closed: the place in hand is left selected.
    pub fn found_done(&mut self, net: &mut Net, fonts: &mut Fonts) {
        self.repaint = true;
        self.hunt = None;
        crate::apart::find_done();
        let Some(s) = self.sought.take() else { return };
        let Some(&p) = s.places.get(s.at).filter(|p| p.from.node < self.dom.nodes.len() && p.to.node < self.dom.nodes.len()) else { return };
        if self.dom.element(p.from.node).is_some_and(crate::forms::is_text_field) {
            self.focus(net, fonts, Some(p.from.node), false);
            let text = crate::forms::raw(&self.dom, p.from.node);
            let chars = |units: usize| text.chars().scan(0, |at, c| { *at += c.len_utf16(); Some(*at) }).take_while(|at| *at <= units).count();
            let (a, z) = (chars(p.from.at), chars(p.to.at));
            self.set_ui(|ui| (ui.anchor, ui.caret) = (a, z));
            return;
        }
        self.choose_range(net, fonts, p.doc, Some(Range { anchor: p.from, focus: p.to }));
    }

    /// The marks of what was found in one of the documents.
    pub(crate) fn mark_found(&self, doc: NodeId, wanted: &mut HashMap<NodeId, Vec<(usize, usize, How)>>) {
        let Some(s) = &self.sought else { return };
        for (i, p) in s.places.iter().enumerate().filter(|(_, p)| p.doc == doc) {
            let how = if i == s.at { How::InHand } else { How::Found };
            if p.from.node == p.to.node {
                wanted.entry(p.from.node).or_default().push((p.from.at, p.to.at, how));
                continue;
            }
            for (n, (a, z)) in select::spans(&self.dom, p.from, p.to).texts {
                wanted.entry(n).or_default().push((a, z, how));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interact::tests::Hands;

    fn count(html: &str, ask: impl Into<Ask>) -> usize {
        let mut h = Hands::still(html);
        h.page.seek(&mut h.net, &mut h.fonts, ask, 0).1
    }

    #[test]
    fn text_is_found_however_it_is_written() {
        for (html, text, n) in [
            ("sp<b>li</b>t", "split", 1),
            ("so\u{AD}ft", "soft", 1),
            ("a&nbsp;b", "a b", 1),
            ("caf\u{E9} CAFE cafe\u{301}", "cafe", 3),
            ("Stra\u{DF}e", "strasse", 1),
            ("\u{201C}it\u{2019}s\u{201D}", "\"it's\"", 1),
            ("<p>one</p><p>two</p>", "onetwo", 0),
            ("one<br>two", "one two", 0),
            ("a<span hidden>x</span>b", "ab", 1),
            ("<p hidden>word</p>", "word", 0),
            ("aaa", "aa", 1),
            ("<input value='a needle'><textarea>needle</textarea>", "needle", 2),
            ("<input type=password value='needle'>", "needle", 0),
            ("<iframe srcdoc='a needle'></iframe>needle", "needle", 2),
            ("<p style='user-select:none'>needle", "needle", 1),
        ] {
            assert_eq!(count(html, text), n, "{text:?} in {html}");
        }
        let ask = |text: &str, case, words| Ask { text: text.into(), case, words };
        assert_eq!(count("Word word words", ask("word", false, true)), 2);
        assert_eq!(count("Word word words", ask("word", true, false)), 2);
        assert_eq!(count("Word word words", ask("word", true, true)), 1);
    }

    #[test]
    fn what_is_folded_away_is_opened_to_show_it() {
        for live in [false, true] {
            let mut h = Hands::of("<!DOCTYPE html><details id=d><summary>s</summary>needle one</details><div id=u hidden=until-found>needle two</div>", live);
            assert_eq!(h.page.seek(&mut h.net, &mut h.fonts, "needle", 0).1, 2);
            let has = |h: &Hands, id: &str, a: &str| h.page.dom.element(h.id(id)).unwrap().attr(a).is_some();
            assert_eq!((has(&h, "d", "open"), has(&h, "u", "hidden")), (true, true), "{live}");
            h.page.seek(&mut h.net, &mut h.fonts, "needle", 1);
            assert!(!has(&h, "u", "hidden"), "{live}");
        }
    }

    #[test]
    fn the_place_in_hand_is_left_selected() {
        let mut h = Hands::still("<p>one needle<p>two needle");
        h.page.hunt(&mut h.net, &mut h.fonts, "needle".into(), 0);
        h.page.hunt(&mut h.net, &mut h.fonts, "needle".into(), 1);
        assert_eq!(h.page.found(), (Some(1), 2));
        assert_eq!(h.page.new_marks(&mut h.fonts).map(|m| m.len()), Some(2));
        assert_eq!(h.page.new_marks(&mut h.fonts), None);
        assert!(h.page.range().is_none(), "the page is not told while it is looked through");
        h.page.found_done(&mut h.net, &mut h.fonts);
        assert_eq!(h.page.picked_text(&mut h.net, &mut h.fonts), "needle");
        // It is where looking begins the next time.
        h.page.hunt(&mut h.net, &mut h.fonts, "two".into(), 0);
        assert_eq!(h.page.found(), (Some(0), 1));
    }
}
