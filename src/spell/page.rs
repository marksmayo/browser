//! What is checked of a page: the text fields and the editable elements that the user has been in.
//! The underlines are only drawn: no script can ask for them, nor for what is suggested.

use crate::dom::{Dom, NodeData, NodeId};
use crate::font::Fonts;
use crate::forms;
use crate::map::{HashMap, HashSet};
use crate::net::Net;
use crate::page::Page;
use crate::select::{How, Point, Range, THING};

/// A word at the place a menu is asked for that is not in the dictionary.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Slip {
    pub word: String,
    pub best: Vec<String>,
}

#[derive(Default)]
pub(crate) struct Slips {
    /// The fields and editing hosts the user has been in.
    seen: HashSet<NodeId>,
    /// Where the caret was left by typing: the word that ends there may not be finished.
    typed: Option<Point>,
    stamp: u64,
    /// What a menu was last opened at.
    at: Option<(NodeId, Wrong)>,
}

/// A wrong word: its characters in what was read, what it is, and the texts that it is in.
#[derive(Clone, Debug)]
struct Wrong {
    from: usize,
    to: usize,
    word: String,
    lang: String,
    parts: Vec<(NodeId, usize, usize)>,
}

/// How much of one element is read.
const MOST: usize = 200_000;

/// The characters of something that is edited, and which units of which text each is.
#[derive(Default)]
struct Read {
    chars: Vec<char>,
    spots: Vec<(NodeId, usize, usize)>,
}

impl Read {
    fn text(&mut self, n: NodeId, text: &str) {
        let mut at = 0;
        for c in text.chars().take(MOST.saturating_sub(self.chars.len())) {
            self.chars.push(c);
            self.spots.push((n, at, at + c.len_utf16()));
            at += c.len_utf16();
        }
    }

    fn part(&mut self, n: NodeId) {
        self.chars.push(THING);
        self.spots.push((n, 0, 0));
    }

    fn inside(&mut self, dom: &Dom, n: NodeId) {
        for &c in &dom.nodes[n].children {
            if let NodeData::Text(t) = &dom.nodes[c].data {
                self.text(c, t);
                continue;
            }
            if dom.element(c).is_none() {
                continue;
            }
            let runs = matches!(dom.tag(c), "a" | "abbr" | "b" | "bdi" | "bdo" | "big" | "cite" | "code" | "data" | "del" | "dfn" | "em" | "font" | "i" | "ins" | "kbd" | "mark" | "q" | "s" | "samp" | "small" | "span" | "strike" | "strong" | "sub" | "sup" | "time" | "tt" | "u" | "var" | "wbr");
            let read = !matches!(dom.tag(c), "script" | "style" | "textarea" | "select" | "title" | "svg" | "math") && crate::editing::mode(dom, c).is_some();
            if !runs || !read {
                self.part(c);
            }
            if read {
                self.inside(dom, c);
            }
            if !runs {
                self.part(c);
            }
        }
    }

    /// The character that a place is before.
    fn index(&self, p: Point) -> Option<usize> {
        let before = self.spots.iter().position(|s| s.0 == p.node && s.1 >= p.at && s.2 > s.1);
        before.or_else(|| self.spots.iter().rposition(|s| s.0 == p.node && s.2 == p.at && s.2 > s.1).map(|i| i + 1))
    }
}

/// The nearest answer that an element or one around it gives.
fn nearest<R>(dom: &Dom, n: NodeId, f: impl Fn(&crate::dom::Element) -> Option<R>) -> Option<R> {
    let mut cur = Some(n);
    while let Some(k) = cur {
        if let Some(r) = dom.element(k).and_then(&f) {
            return Some(r);
        }
        cur = dom.up(k);
    }
    None
}

/// Does the page leave the spelling there to be checked?
fn checked(dom: &Dom, n: NodeId) -> bool {
    nearest(dom, n, |e| match e.attr("spellcheck")?.to_ascii_lowercase().as_str() {
        "" | "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }).unwrap_or(true)
}

/// The language the text there is in; nothing if the page does not say.
fn lang(dom: &Dom, n: NodeId) -> String {
    let said = nearest(dom, n, |e| e.attr_in(crate::xml::XML_NS, "lang").or_else(|| e.attr("lang")).map(|l| l.trim().to_string()));
    said.filter(|l| l != "und" && l.len() < 40).unwrap_or_default()
}

impl Page {
    fn read_for_spelling(&self, top: NodeId) -> Read {
        let mut r = Read::default();
        if self.dom.element(top).is_some_and(forms::is_text_field) {
            r.text(top, &forms::raw(&self.dom, top));
        } else {
            r.inside(&self.dom, top);
        }
        r
    }

    /// The caret, if it is where typing left it. In a field it is counted in characters.
    fn typing(&self) -> Option<Point> {
        let p = self.input.slips.typed?;
        let now = match self.field() {
            Some(f) => Point { node: f, at: self.dom.ui.caret },
            None => self.dom.chosen.get(self.dom.top(self.editing()?))?.focus,
        };
        (p == now).then_some(p)
    }

    /// Something was typed there, or nothing is being typed any more.
    pub(crate) fn typed_at(&mut self, p: Option<Point>) {
        self.input.slips.typed = p;
    }

    /// The element whose spelling is looked at now: the one with the caret.
    fn spelt(&self) -> Option<NodeId> {
        let top = match self.field() {
            Some(f) => Some(f).filter(|&f| self.writable(f)),
            None => self.editing(),
        }?;
        // What is asked for in the others is no prose.
        let e = self.dom.element(top)?;
        (e.tag != "input" || matches!(forms::input_type(e).as_str(), "text" | "search")).then_some(top)
    }

    fn wrong_in(&self, top: NodeId) -> Vec<Wrong> {
        let r = self.read_for_spelling(top);
        let field = self.dom.element(top).is_some_and(forms::is_text_field);
        let typing = self.typing();
        let mut by_lang: HashMap<String, Vec<(usize, usize)>> = HashMap::default();
        let mut known: HashMap<NodeId, Option<String>> = HashMap::default();
        for (a, z) in super::words(&r.chars) {
            let (first, last) = (r.spots[a], r.spots[z - 1]);
            let end = Point { node: last.0, at: if field { z } else { last.2 } };
            if typing == Some(end) {
                continue;
            }
            let said = known.entry(first.0).or_insert_with(|| checked(&self.dom, first.0).then(|| lang(&self.dom, first.0)));
            if let Some(l) = said {
                by_lang.entry(l.clone()).or_default().push((a, z));
            }
        }
        let mut out = Vec::new();
        for (lang, places) in by_lang {
            let words: Vec<String> = places.iter().map(|&(a, z)| r.chars[a..z].iter().collect()).collect();
            let wrong = super::wrong(&lang, &words.iter().map(String::as_str).collect::<Vec<_>>());
            for (((from, to), word), _) in places.into_iter().zip(words).zip(wrong).filter(|w| w.1) {
                let mut parts: Vec<(NodeId, usize, usize)> = Vec::new();
                for &(n, a, z) in &r.spots[from..to] {
                    match parts.last_mut() {
                        Some(p) if p.0 == n => p.2 = z,
                        _ => parts.push((n, a, z)),
                    }
                }
                out.push(Wrong { from, to, word, lang: lang.clone(), parts });
            }
        }
        out
    }

    /// What the marks of the page depend on besides the document.
    pub(crate) fn slips_key(&self) -> (u64, bool) {
        (super::stamp(), self.typing().is_some())
    }

    /// The dictionary answered, or the user added a word: is there anything to draw again?
    pub(crate) fn slips_news(&mut self) -> bool {
        let now = super::stamp();
        std::mem::replace(&mut self.input.slips.stamp, now) != now && !self.input.slips.seen.is_empty()
    }

    /// Put the wrong words of a document with what else is marked in it. Only where somebody looks at the page.
    pub(crate) fn mark_slips(&mut self, doc: NodeId, wanted: &mut HashMap<NodeId, Vec<(usize, usize, How)>>) {
        if !self.lives {
            return;
        }
        if let Some(n) = self.spelt() {
            self.input.slips.seen.insert(n);
        }
        let dom = &self.dom;
        let still = |n: NodeId| dom.element(n).is_some_and(|e| forms::is_text_field(e) || crate::editing::host(dom, n) == Some(n));
        self.input.slips.seen.retain(|&n| n < dom.nodes.len() && still(n));
        let tops: Vec<NodeId> = self.input.slips.seen.iter().copied().filter(|&n| self.dom.top(n) == doc).collect();
        for w in tops.into_iter().flat_map(|n| self.wrong_in(n)) {
            for (n, a, z) in w.parts {
                wanted.entry(n).or_default().push((a, z, How::Misspelt));
            }
        }
    }

    /// The wrong word at the caret, or that is selected, with what may have been meant.
    pub(crate) fn slip_here(&mut self) -> Option<Slip> {
        self.input.slips.at = None;
        let top = self.spelt().filter(|_| self.lives)?;
        self.typed_at(None);
        let (a, b) = if self.field() == Some(top) {
            (self.dom.ui.anchor, self.dom.ui.caret)
        } else {
            let (r, range) = (self.read_for_spelling(top), self.dom.chosen.get(self.dom.top(top))?);
            (r.index(range.anchor)?, r.index(range.focus)?)
        };
        let (lo, hi) = (a.min(b), a.max(b));
        // A word that was pressed twice is selected with the space after it.
        let found = self.wrong_in(top).into_iter().find(|w| w.from <= lo && lo <= w.to && (hi <= w.to || lo < w.to && hi == w.to + 1))?;
        let mut best = super::suggest(&found.lang, &found.word);
        best.retain(|w| w.len() <= crate::menu::Word::MOST);
        let word = found.word.clone();
        self.input.slips.at = Some((top, found));
        Some(Slip { word, best })
    }

    /// The user chose a word to have in place of the wrong one that the menu was opened at.
    pub fn respell(&mut self, net: &mut Net, fonts: &mut Fonts, word: &str) {
        self.repaint = true;
        self.sync(net, fonts);
        let Some((top, w)) = self.input.slips.at.take().filter(|_| !word.is_empty()) else { return };
        // The page may have changed it meanwhile.
        if top >= self.dom.nodes.len() || self.spelt() != Some(top) || self.read_for_spelling(top).chars.get(w.from..w.to).is_none_or(|c| !c.iter().copied().eq(w.word.chars())) {
            return;
        }
        if self.field() == Some(top) {
            self.edit(net, fonts, top, w.from, w.to, word, "insertReplacementText");
        } else if let (Some(a), Some(z)) = (w.parts.first(), w.parts.last()) {
            let all = Range { anchor: Point { node: a.0, at: a.1 }, focus: Point { node: z.0, at: z.2 } };
            self.choose_range(net, fonts, self.dom.top(top), Some(all));
            self.edit_rich(net, fonts, top, "insertReplacementText", word);
        }
        self.typed_at(None);
    }
}

#[cfg(test)]
mod tests {
    use crate::interact::tests::Hands;
    use crate::select::How;

    /// The wrong words that are underlined, as the pieces of the layout have them.
    fn lines(h: &mut Hands) -> Vec<String> {
        h.page.sync(&mut h.net, &mut h.fonts);
        let marks = h.page.marks(&mut h.fonts);
        let mut out = Vec::new();
        crate::select::pieces(h.page.root.as_ref().unwrap(), &mut |f| {
            let crate::layout::FragKind::Text { text, .. } = &f.kind else { return };
            for m in marks.texts.get(&(f as *const _)).into_iter().flatten().filter(|m| m.how == How::Misspelt) {
                out.push(text.chars().skip(m.from).take(m.to - m.from).collect());
            }
        });
        out
    }

    /// The caret at a place in the text of an element.
    fn caret(h: &mut Hands, id: &str, at: usize) {
        h.eval(&format!("getSelection().collapse({id}.firstChild, {at}); 1"));
    }

    fn spot(h: &mut Hands, id: &str) -> crate::interact::Spot {
        let (x, y) = h.middle(id);
        h.page.spot(&mut h.net, &mut h.fonts, x, y)
    }

    #[test]
    fn wrong_words_are_underlined_where_the_user_writes() {
        let mut h = Hands::on("<div lang=xx-test><textarea id=a>helo world wrold</textarea><p>helo</p><input id=b value='teh one'><input id=c type=email value=helo><input id=d value=helo spellcheck=false><input id=e value=helo lang=xx-none><input id=f value=helo readonly></div>");
        assert!(lines(&mut h).is_empty(), "nobody has been there");
        h.click("a");
        assert_eq!(lines(&mut h), ["helo", "wrold"]);
        // What was looked at once stays so.
        h.click("b");
        assert_eq!(lines(&mut h), ["helo", "wrold", "teh"]);
        for id in ["c", "d", "e", "f"] {
            h.click(id);
            assert_eq!(lines(&mut h).len(), 3, "{id}");
        }
        h.eval("a.spellcheck = false; 1");
        assert_eq!(lines(&mut h), ["teh"]);
    }

    #[test]
    fn the_word_being_typed_is_left_alone() {
        let mut h = Hands::on("<textarea id=a lang=xx-test></textarea><div id=b contenteditable lang=xx-test><br></div>");
        for id in ["a", "b"] {
            h.click(id);
            h.type_in("a wrod");
            assert!(lines(&mut h).is_empty(), "{id}");
            h.type_in(" ");
            assert_eq!(lines(&mut h), ["wrod"], "{id}");
            h.key("Backspace", 0);
            assert!(lines(&mut h).is_empty(), "{id}");
            h.key("ArrowLeft", 0);
            assert_eq!(lines(&mut h), ["wrod"], "{id}");
            h.eval("a.value = ''; 1");
        }
    }

    #[test]
    fn words_go_on_over_what_is_bold_and_end_with_a_block() {
        let mut h = Hands::on("<div id=b contenteditable lang=xx-test>wo<b>rld</b> w<i>rl</i>d<p>hel</p><p>lo</p><span contenteditable=false>wrold</span> <span spellcheck=false>wrnog</span> <span lang=xx-none>wrnog</span><br>good<br>day</div>");
        h.click("b");
        h.key("Home", crate::interact::CTRL);
        assert_eq!(lines(&mut h), ["w", "rl", "d", "hel", "lo"]);
    }

    #[test]
    fn what_was_meant_takes_the_place_of_what_was_typed() {
        let mut h = Hands::on("<textarea id=a lang=xx-test>this is helo world</textarea><div id=b contenteditable lang=xx-test>this h<b>el</b>o world</div><script>addEventListener('beforeinput', (e) => heard.push(e.inputType))</script>");
        h.click("a");
        h.eval("a.setSelectionRange(9, 9); 1");
        let slip = spot(&mut h, "a").slip.unwrap();
        assert_eq!((slip.word.as_str(), slip.best), ("helo", vec!["hello".to_string(), "help".into()]));
        h.page.respell(&mut h.net, &mut h.fonts, "hello");
        assert_eq!(h.value("a"), "this is hello world");
        // That is done once, and can be undone.
        h.page.respell(&mut h.net, &mut h.fonts, "help");
        assert_eq!(h.value("a"), "this is hello world");
        h.key("z", crate::interact::CTRL);
        assert_eq!(h.value("a"), "this is helo world");
        // The page changed the text while the menu was open.
        h.eval("a.setSelectionRange(9, 9); 1");
        assert!(spot(&mut h, "a").slip.is_some());
        h.eval("a.value = 'something else here'; 1");
        h.page.respell(&mut h.net, &mut h.fonts, "hello");
        assert_eq!(h.value("a"), "something else here");

        h.click("b");
        caret(&mut h, "b", 6);
        let s = spot(&mut h, "b");
        assert!(s.editable.field);
        assert_eq!(s.slip.unwrap().word, "helo");
        h.page.respell(&mut h.net, &mut h.fonts, "hello");
        assert_eq!(h.eval("b.textContent"), "this hello\u{A0}world", "as in Chrome");
        assert!(h.heard().contains("insertReplacementText"));
        caret(&mut h, "b", 1);
        assert!(spot(&mut h, "b").slip.is_none(), "the word is right");
        h.key("z", crate::interact::CTRL);
        assert_eq!(h.eval("b.innerHTML"), "this h<b>el</b>o world");
    }

    #[test]
    fn a_page_is_told_nothing_of_it() {
        let mut h = Hands::on("<div id=b contenteditable lang=xx-test>helo</div><div id=c contenteditable lang=xx-test>good</div>");
        h.click("b");
        assert_eq!(lines(&mut h), ["helo"]);
        h.click("c");
        assert_eq!(lines(&mut h), ["helo"]);
        for what in ["getComputedStyle(@).textDecorationLine", "getComputedStyle(@).textDecorationStyle", "@.outerHTML.replace(/\\W?(helo|good|id=.[bc].)/g, '')", "@.getClientRects().length + ':' + @.offsetHeight"] {
            assert_eq!(h.eval(&what.replace('@', "b")), h.eval(&what.replace('@', "c")), "{what}");
        }
    }
}
