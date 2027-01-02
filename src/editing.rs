//! Elements of a page that can be edited (`contenteditable`, `designMode`): which they are, and what
//! the keys, the mouse and the clipboard do in them. What becomes of the document is for `edit.js`,
//! which the page's scripts hear of as it goes; where the caret can stand, for `stops`.

use crate::dom::{Dom, NodeData, NodeId};
use crate::font::Fonts;
use crate::interact::{ALT, CTRL, Edit, SHIFT};
use crate::net::Net;
use crate::page::Page;
use crate::select::{Grain, Point, Range};
use crate::stops::{self, Held, Stops};

/// What can be undone in the text field that has the focus: its earlier contents, with the caret.
#[derive(Default)]
pub struct Past {
    undo: Vec<(String, usize)>,
    redo: Vec<(String, usize)>,
    /// Kind of the last edit: letters typed in a row are undone together.
    pub last: &'static str,
}

impl Past {
    pub fn keep(&mut self, was: (String, usize)) {
        self.undo.push(was);
        self.redo.clear();
        self.last = "";
    }
    /// Something was typed on to what was kept before it.
    pub fn go_on(&mut self, how: &'static str) {
        self.redo.clear();
        self.last = how;
    }
    pub fn has(&self, redo: bool) -> bool {
        !(if redo { &self.redo } else { &self.undo }).is_empty()
    }
    /// Take back what was done last, or with `redo` do it again: the contents to go back to.
    pub fn turn(&mut self, redo: bool, now: (String, usize)) -> Option<(String, usize)> {
        let (from, to) = if redo { (&mut self.redo, &mut self.undo) } else { (&mut self.undo, &mut self.redo) };
        let was = from.pop()?;
        to.push(now);
        self.last = "";
        Some(was)
    }
    /// What was done last came to nothing, if this is how it was before.
    pub fn same(&mut self, now: &str) {
        self.undo.pop_if(|u| u.0 == now);
    }
    pub fn forget(&mut self) {
        *self = Past::default();
    }
}

/// What a page keeps of the editing of it.
#[derive(Default)]
pub struct State {
    /// The documents all of which can be edited (`designMode`).
    pub design: crate::map::HashSet<NodeId>,
    pub past: Past,
    /// What an input method is putting together, if that is not in a text field.
    pub composing: Option<Composing>,
}

/// Text in what is edited that an input method is putting together.
pub struct Composing {
    pub host: NodeId,
    pub node: NodeId,
    /// From where to where in the text, and of that the part being converted.
    pub from: usize,
    pub to: usize,
    pub part: Option<(usize, usize)>,
    /// How it reads there.
    pub text: Vec<u16>,
}

impl Composing {
    /// What is in its place now: nothing, if the text was taken out of what is edited.
    pub fn read(&self, dom: &Dom) -> Vec<u16> {
        if !std::iter::successors(Some(self.node), |&n| dom.nodes.get(n)?.parent).any(|n| n == self.host) {
            return Vec::new();
        }
        match dom.nodes.get(self.node).map(|n| &n.data) {
            Some(NodeData::Text(t)) => t.encode_utf16().skip(self.from).take(self.to.saturating_sub(self.from)).collect(),
            _ => Vec::new(),
        }
    }
}

/// How far a node can be edited.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Rich,
    Plain,
}

/// What an element itself says of it, if it says anything.
fn said(dom: &Dom, n: NodeId) -> Option<Option<Mode>> {
    let v = dom.element(n).filter(|e| e.ns.is_none())?.attr("contenteditable")?;
    Some(match v {
        "" => Some(Mode::Rich),
        v if v.eq_ignore_ascii_case("true") => Some(Mode::Rich),
        v if v.eq_ignore_ascii_case("plaintext-only") => Some(Mode::Plain),
        v if v.eq_ignore_ascii_case("false") => None,
        _ => return None,
    })
}

pub fn mode(dom: &Dom, n: NodeId) -> Option<Mode> {
    let mut cur = Some(n);
    while let Some(k) = cur {
        if let Some(m) = said(dom, k) {
            return m;
        }
        if matches!(dom.nodes.get(k)?.data, NodeData::Document) {
            return dom.editing.design.contains(&k).then_some(Mode::Rich);
        }
        cur = dom.nodes[k].parent;
    }
    None
}

/// The element that is edited as a whole which a node is in: the outermost that can be.
pub fn host(dom: &Dom, n: NodeId) -> Option<NodeId> {
    mode(dom, n)?;
    let (mut top, mut cur) = (None, Some(n));
    while let Some(k) = cur.filter(|&k| mode(dom, k).is_some()) {
        if dom.element(k).is_some() {
            // All of a document is edited by its body.
            if dom.tag(k) == "html" && top.is_some() {
                break;
            }
            top = Some(k);
        }
        cur = dom.nodes[k].parent;
    }
    top
}

/// Is an element one that is edited as a whole?
pub fn is_host(dom: &Dom, n: NodeId) -> bool {
    matches!(said(dom, n), Some(Some(_))) && dom.nodes[n].parent.is_none_or(|p| mode(dom, p).is_none())
}

/// Has an element nothing in it that shows, whatever styles put there?
pub fn is_empty(dom: &Dom, n: NodeId) -> bool {
    dom.shown(n).iter().all(|&c| match &dom.nodes[c].data {
        NodeData::Text(t) => t.trim().is_empty(),
        _ => dom.element(c).is_none(),
    })
}

impl Page {
    /// What is edited and has the keyboard.
    pub(crate) fn editing(&self) -> Option<NodeId> {
        if let Some(f) = self.dom.ui.focus.filter(|&f| f < self.dom.nodes.len()) {
            if self.dom.element(f).is_some_and(|e| matches!(e.tag.as_str(), "input" | "textarea" | "select" | "button")) {
                return None;
            }
            if let Some(h) = host(&self.dom, f) {
                return Some(h);
            }
        }
        // Where all of a document is edited nothing in it needs to have the focus.
        let doc = self.hand();
        self.dom.chosen.get(doc).filter(|_| self.dom.editing.design.contains(&doc)).and_then(|r| host(&self.dom, r.focus.node))
    }

    /// The selection in what is edited.
    fn edited_range(&self, top: NodeId) -> Option<Range> {
        self.dom.chosen.get(self.dom.top(top)).filter(|r| self.holds_range(r) && self.dom.holds(top, Some(r.focus.node)) && self.dom.holds(top, Some(r.anchor.node)))
    }

    /// A page that has no scripts gets an engine when something in it is edited.
    fn ready_to_edit(&mut self, net: &mut Net, fonts: &mut Fonts) {
        if self.js.is_none() {
            let _ = self.look(net, fonts, |_| Ok(String::new()));
        }
    }

    /// The user does something to what is edited: `how` is a kind of input, and `data` what is typed.
    pub(crate) fn edit_rich(&mut self, net: &mut Net, fonts: &mut Fonts, top: NodeId, how: &str, data: &str) {
        self.ready_to_edit(net, fonts);
        self.send(net, fonts, "edit", Some(top), (0.0, 0.0), &format!("{how}:{data}"));
        self.input.goal = None;
        if let Some(r) = self.edited_range(top) {
            self.show_place(net, fonts, r.focus);
            self.typed_at(Some(r.focus));
        }
    }

    /// A key in what is edited. Answers whether it was of use there.
    pub(crate) fn edit_key(&mut self, net: &mut Net, fonts: &mut Fonts, top: NodeId, name: &str, text: &str, mods: u32) -> bool {
        let (shift, ctrl, alt) = (mods & SHIFT != 0, mods & CTRL != 0, mods & ALT != 0);
        if !alt && self.edit_move(net, fonts, top, name, shift, ctrl) {
            return true;
        }
        let how = match (name, ctrl) {
            ("Enter", _) => if shift { "insertLineBreak" } else { "insertParagraph" },
            ("Backspace", false) => "deleteContentBackward",
            ("Backspace", true) => "deleteWordBackward",
            ("Delete", false) => "deleteContentForward",
            ("Delete", true) => "deleteWordForward",
            ("z" | "Z", true) if !alt => if shift { "historyRedo" } else { "historyUndo" },
            ("y" | "Y", true) if !alt => "historyRedo",
            ("b" | "B", true) if !alt => "formatBold",
            ("i" | "I", true) if !alt => "formatItalic",
            ("u" | "U", true) if !alt => "formatUnderline",
            _ => {
                let typed: String = text.chars().filter(|c| !c.is_control()).collect();
                if ctrl || alt || typed.is_empty() {
                    return false;
                }
                self.edit_rich(net, fonts, top, "insertText", &typed);
                return true;
            }
        };
        self.edit_rich(net, fonts, top, how, "");
        true
    }

    /// The keys that move the caret, or with Shift the end of what is selected.
    fn edit_move(&mut self, net: &mut Net, fonts: &mut Fonts, top: NodeId, name: &str, shift: bool, ctrl: bool) -> bool {
        let (back, by) = match name {
            "ArrowLeft" | "ArrowRight" => (name == "ArrowLeft", if ctrl { Grain::Word } else { Grain::Character }),
            "ArrowUp" | "ArrowDown" => (name == "ArrowUp", if ctrl { Grain::Paragraph } else { Grain::Line }),
            "Home" | "End" => (name == "Home", if ctrl { Grain::DocumentEnd } else { Grain::LineEnd }),
            _ => return false,
        };
        let doc = self.dom.top(top);
        let r = self.edited_range(top).unwrap_or(Range::at(Point { node: top, at: 0 }));
        let goal = self.input.goal.filter(|g| g.0 == r.focus).map(|g| g.1);
        let Some((new, goal)) = self.with_layout(net, fonts, doc, |dom, styles, root, fonts| stops::moved(dom, styles, Some(root), fonts, top, r, shift, back, by, goal)) else { return false };
        self.input.goal = goal.map(|g| (new.focus, g));
        self.choose_range(net, fonts, doc, Some(new));
        self.show_place(net, fonts, new.focus);
        true
    }

    /// Work with the styles and the layout of one of the documents of the page.
    pub(crate) fn with_layout<R>(&mut self, net: &mut Net, fonts: &mut Fonts, doc: NodeId, f: impl FnOnce(&Dom, &crate::style::StyleTree, &crate::layout::LBox, &mut Fonts) -> R) -> Option<R> {
        self.sync(net, fonts);
        if doc == Dom::ROOT {
            return Some(f(&self.dom, self.styles.as_ref()?, self.root.as_ref()?, fonts));
        }
        let root = self.dom.frames.get(&doc).and_then(|el| self.frames.get(el)).map(|f| f.root.clone())?;
        self.styled(net, fonts, doc, |dom, styles, fonts| f(dom, styles, &root, fonts))
    }

    /// The place in what is edited that is nearest a point of the document it is in.
    pub(crate) fn edit_place(&mut self, net: &mut Net, fonts: &mut Fonts, top: NodeId, hit: Option<NodeId>, at: (f32, f32)) -> Option<Point> {
        let doc = self.dom.top(top);
        self.with_layout(net, fonts, doc, |dom, styles, root, fonts| {
            let all = Stops::new(dom, styles, top);
            let bars = all.bars(root, dom, fonts);
            all.nearest(&bars, dom, hit, at.0, at.1).map(|i| all.list[i].p)
        })?
    }

    /// Where the caret is to be drawn, if it is in what is edited.
    pub(crate) fn edit_caret(&self, fonts: &mut Fonts) -> Held {
        let top = self.editing()?;
        let r = self.edited_range(top).filter(|r| r.empty())?;
        if self.dom.top(top) != Dom::ROOT {
            return self.input.held.as_ref().filter(|h| h.0.1 == r).and_then(|h| h.1);
        }
        stops::shown(self.root.as_ref()?, &self.dom, self.styles.as_ref()?, top, r.focus, fonts)
    }

    /// The styles of a frame are the scripts' to ask for, which cannot be done while painting: where
    /// the caret is in one is found out before.
    pub(crate) fn hold_caret(&mut self, net: &mut Net, fonts: &mut Fonts) {
        let Some(top) = self.editing().filter(|&t| self.dom.top(t) != Dom::ROOT) else { return };
        let Some(r) = self.edited_range(top).filter(|r| r.empty()) else { return };
        let doc = self.dom.top(top);
        let Some(root) = self.dom.frames.get(&doc).and_then(|el| self.frames.get(el)).map(|f| f.root.clone()) else { return };
        let key = ((std::rc::Rc::as_ptr(&root), root.stamp(), crate::dom::changes()), r);
        if self.input.held.as_ref().is_some_and(|h| h.0 == key) {
            return;
        }
        let held = self.styled(net, fonts, doc, |dom, styles, fonts| stops::shown(&root, dom, styles, top, r.focus, fonts)).flatten();
        self.input.held = Some((key, held));
    }

    /// Cut, paste or select all where something is edited. Answers whether that was it.
    pub(crate) fn edit_command(&mut self, net: &mut Net, fonts: &mut Fonts, what: Edit, plain: bool) -> bool {
        let Some(top) = self.editing() else { return false };
        self.ready_to_edit(net, fonts);
        match what {
            Edit::Copy => return false,
            Edit::SelectAll => {
                let doc = self.dom.top(top);
                let all = self.with_layout(net, fonts, doc, |dom, styles, _, _| {
                    let all = Stops::new(dom, styles, top).list;
                    Range { anchor: all[0].p, focus: all[all.len() - 1].p }
                });
                if all.is_some() && self.send(net, fonts, "selectstart", Some(top), (0.0, 0.0), "") {
                    self.choose_range(net, fonts, doc, all);
                }
            }
            Edit::Cut => {
                crate::clip::offered();
                if !self.send(net, fonts, "cut", None, (0.0, 0.0), "") {
                    if let Some(c) = crate::clip::offered() {
                        self.put_clip(c);
                    }
                } else if self.range().is_some() {
                    let c = self.picked_clip(net, fonts);
                    self.put_clip(c);
                    self.edit_rich(net, fonts, top, "deleteByCut", "");
                }
            }
            Edit::Paste => {
                let mut c = crate::clip::taken().unwrap_or_else(|| self.own_clip());
                if plain {
                    (c.html, c.png) = (None, None);
                }
                // The page may read it for as long as this goes on, and no longer.
                crate::clip::pasting(Some(c));
                if self.send(net, fonts, "paste", None, (0.0, 0.0), "") {
                    self.edit_rich(net, fonts, top, "insertFromPaste", "");
                }
                crate::clip::pasting(None);
            }
        }
        true
    }

    /// Is there anything to undo, or with `redo` to do again, where the keyboard is?
    pub fn can_undo(&mut self, net: &mut Net, fonts: &mut Fonts, redo: bool) -> bool {
        if self.field().is_some() {
            return self.dom.editing.past.has(redo);
        }
        self.editing().is_some() && self.js.is_some() && self.send(net, fonts, "canundo", None, (0.0, 0.0), if redo { "redo" } else { "undo" })
    }

    /// Take back what was done last where the keyboard is, or with `redo` do it again: what Ctrl+Z
    /// and the Edit menu do. Answers whether there is anything there that is edited.
    pub fn undo(&mut self, net: &mut Net, fonts: &mut Fonts, redo: bool) -> bool {
        self.end_composing(net, fonts);
        if let Some(f) = self.field() {
            self.field_undo(net, fonts, f, redo);
            return true;
        }
        let Some(top) = self.editing() else { return false };
        self.edit_rich(net, fonts, top, if redo { "historyRedo" } else { "historyUndo" }, "");
        true
    }
}

#[cfg(test)]
mod tests {
    use crate::interact::tests::Hands;
    use crate::interact::{CTRL, SHIFT};

    fn page(body: &str, script: &str) -> Hands {
        Hands::of(&format!("<!DOCTYPE html><body style='margin:0;font:16px monospace'>{body}<script>var log = []; const s = getSelection();\
            const at = () => s.rangeCount ? [s.anchorNode, s.anchorOffset, s.focusNode, s.focusOffset].map((n) => typeof n === 'number' ? n : n.id || n.data || n.nodeName).join() : 'none';\
            const hear = (el) => {{ for (const k of ['keydown', 'keypress', 'beforeinput', 'input', 'keyup']) el.addEventListener(k, (x) => log.push(x.inputType ? k + ':' + x.inputType + ':' + x.data : k)); }};{script}</script>"), true)
    }

    fn clip(h: &mut Hands, text: &str, html: Option<&str>) {
        h.page.put_clip(crate::clip::Clip { text: Some(text.into()), html: html.map(Into::into), png: None });
    }

    #[test]
    fn what_is_empty_has_room_for_a_line() {
        let mut h = page("<style>#a::before { content: '' }</style><div id=a contenteditable></div><div id=b contenteditable> <!-- --> </div><div id=c contenteditable=false></div>", "");
        assert_eq!(h.eval("[a, b, c].map((e) => e.offsetHeight > 10).join()"), "true,true,false");
        h.click("a");
        h.type_in("x");
        assert_eq!(h.eval("a.innerHTML"), "x");
    }

    /// Hundreds of pieces of markup and what commands make of them, as Chrome has it. Where it is not
    /// the same here, `differs` says what it is: nothing may change without being seen.
    #[test]
    fn commands_do_what_they_do_in_chrome() {
        const RUN: &str = include_str!("testpages/editing/run.js");
        let differs = include_str!("testpages/editing/differs.txt").replace('\r', "");
        // What comes of each is on a line of its own, set in.
        fn read(text: &str) -> Vec<(String, &str)> {
            let (mut out, mut name) = (Vec::new(), String::new());
            for l in text.lines() {
                match l.strip_prefix("    ") {
                    Some(made) => out.push((std::mem::take(&mut name), made)),
                    None => name += l,
                }
            }
            out
        }
        let known = read(&differs);
        let sets = [
            (include_str!("testpages/editing/cases.js"), include_str!("testpages/editing/cases.chrome")),
            (include_str!("testpages/editing/cases2.js"), include_str!("testpages/editing/cases2.chrome")),
            (include_str!("testpages/editing/cases3.js"), include_str!("testpages/editing/cases3.chrome")),
        ];
        let (mut wrong, mut same, mut other) = (Vec::new(), 0, 0);
        for (cases, chrome) in sets {
            let mut h = Hands::of(&format!("<!DOCTYPE html><meta charset=utf-8><body><script>{RUN}{cases}</script>"), true);
            let ours = h.eval("lines.join('\\n')");
            let chrome = chrome.replace('\r', "");
            let (ours, chrome) = (read(&ours), read(&chrome));
            assert_eq!(ours.len(), chrome.len());
            for (o, c) in ours.iter().zip(&chrome) {
                assert_eq!(o.0, c.0);
                if o.1 == c.1 {
                    same += 1;
                } else if known.contains(o) {
                    other += 1;
                } else {
                    wrong.push(format!("{}\n  Chrome {}\n  here   {}", c.0, c.1, o.1));
                }
            }
        }
        assert!(wrong.is_empty(), "{} of {}:\n{}", wrong.len(), same + other + wrong.len(), wrong.join("\n"));
        assert!(same > 500 && other == known.len(), "{same} the same, {other} of {} otherwise", known.len());
    }

    #[test]
    fn typing_is_told_and_can_be_stopped() {
        let mut h = page("<div id=e contenteditable>ab</div>", "hear(e); e.focus(); s.collapse(e.firstChild, 1);");
        h.key("x", 0);
        assert_eq!(h.eval("e.innerHTML + ' ' + at() + ' ' + log"), "axb axb,2,axb,2 keydown,keypress,beforeinput:insertText:x,input:insertText:x,keyup");
        h.key("Enter", 0);
        h.key("y", 0);
        assert_eq!(h.eval("e.innerHTML"), "ax<div>yb</div>");
        h.key("Enter", SHIFT);
        assert_eq!(h.eval("e.innerHTML"), "ax<div>y<br>b</div>");
        h.keys(&["Backspace", "Backspace", "Backspace", "Delete"]);
        assert_eq!(h.eval("e.innerHTML"), "ax");
        h.eval("log = []; e.addEventListener('beforeinput', stop = (x) => { log.push(x.getTargetRanges().map((r) => [r.startOffset, r.endOffset, r instanceof StaticRange]).join('|')); x.preventDefault(); })");
        h.key("Backspace", 0);
        assert_eq!(h.eval("e.innerHTML + ' ' + log"), "ax keydown,beforeinput:deleteContentBackward:null,1,2,true,keyup");
        h.eval("log = []; e.removeEventListener('beforeinput', stop); e.onkeydown = (x) => x.preventDefault()");
        h.key("q", 0);
        assert_eq!(h.eval("e.innerHTML + ' ' + log"), "ax keydown,keyup");
    }

    #[test]
    fn undo_goes_back_by_what_was_typed_in_a_row() {
        let mut h = page("<p id=e contenteditable>a</p>", "e.focus(); s.collapse(e.firstChild, 1);");
        h.type_in("bcd");
        h.key("b", CTRL);
        h.type_in("ef");
        assert_eq!(h.eval("e.innerHTML"), "abcd<b>ef</b>");
        h.keys(&["Backspace"]);
        assert!(h.page.can_undo(&mut h.net, &mut h.fonts, false) && !h.page.can_undo(&mut h.net, &mut h.fonts, true));
        h.key("z", CTRL);
        assert_eq!(h.eval("e.innerHTML"), "abcd<b>ef</b>");
        for _ in 0..3 {
            h.key("z", CTRL);
        }
        assert_eq!(h.eval("e.innerHTML + at()"), "aa,1,a,1");
        assert!(!h.page.can_undo(&mut h.net, &mut h.fonts, false));
        assert!(h.page.undo(&mut h.net, &mut h.fonts, true));
        h.key("z", CTRL | SHIFT);
        h.key("y", CTRL);
        assert_eq!(h.eval("e.textContent"), "abcde");
    }

    #[test]
    fn a_field_keeps_a_past_of_its_own() {
        let mut h = page("<input id=i><div id=e contenteditable>x</div>", "hear(i);");
        h.click("i");
        h.type_in("ab");
        h.key("Backspace", 0);
        h.eval("log = []");
        h.key("z", CTRL);
        assert_eq!((h.value("i").as_str(), h.eval("String(log)").as_str()), ("ab", "keydown,beforeinput:historyUndo:null,input:historyUndo:null,keyup"));
        assert_eq!(h.eval("[document.execCommand('insertText', false, 'Z'), i.value, document.execCommand('undo'), i.value, document.execCommand('redo'), i.value, document.execCommand('bold')]"), "true,abZ,true,ab,true,abZ,false");
        h.page.undo(&mut h.net, &mut h.fonts, false);
        assert_eq!(h.value("i"), "ab");
        h.eval("e.focus()");
        assert!(!h.page.can_undo(&mut h.net, &mut h.fonts, false), "nothing was done there");
    }

    #[test]
    fn the_mouse_puts_the_caret_where_there_is_no_text_too() {
        let mut h = page("<div id=e contenteditable><p id=a style='margin:0'>one two</p><p id=b style='margin:0'><br></p><p id=c style='margin:0'><a id=l href=/x>link</a></p></div><div id=n contenteditable></div>", "");
        let (x, y) = h.middle("b");
        h.press(x, y, 1);
        assert_eq!(h.eval("at() + ' ' + document.activeElement.id"), "b,0,b,0 e");
        h.key("x", 0);
        assert_eq!(h.eval("b.innerHTML"), "x");
        let r = h.rect("a");
        h.press(r.0 + 2.0, (r.1 + r.3) / 2.0, 2);
        h.key("z", 0);
        assert_eq!(h.eval("a.textContent").trim_start_matches('z').trim(), "two");
        h.click("l");
        assert!(h.page.pending_nav.is_none(), "a link that is edited is not followed");
        h.key("End", 0);
        h.key("q", 0);
        assert_eq!(h.eval("c.innerHTML"), "<a id=\"l\" href=\"/x\">link</a>q");
        let r = h.rect("n");
        assert!(r.3 - r.1 > 10.0, "an empty one is a line high");
        h.press(r.0 + 5.0, (r.1 + r.3) / 2.0, 1);
        h.key("w", 0);
        assert_eq!(h.eval("n.innerHTML"), "w");
    }

    #[test]
    fn keys_move_the_caret_over_lines_and_blocks() {
        let mut h = page("<div id=e contenteditable style='margin:0'><p id=a>alpha</p><p><br></p><p id=b>be<b>ta</b></p></div>", "e.focus(); s.collapse(a.firstChild, 4);");
        for (key, mods, want) in [
            ("ArrowDown", 0, "P,0,P,0"), ("ArrowDown", 0, "ta,2,ta,2"), ("Home", 0, "be,0,be,0"), ("ArrowLeft", 0, "P,0,P,0"), ("ArrowUp", 0, "alpha,0,alpha,0"),
            ("ArrowRight", SHIFT, "alpha,0,alpha,1"), ("End", SHIFT, "alpha,0,alpha,5"), ("ArrowLeft", 0, "alpha,0,alpha,0"), ("ArrowRight", CTRL, "alpha,5,alpha,5"), ("End", CTRL, "ta,2,ta,2"), ("Home", CTRL | SHIFT, "ta,2,alpha,0"),
        ] {
            h.key(key, mods);
            assert_eq!(h.eval("at()"), want, "{key} {mods}");
        }
    }

    #[test]
    fn what_is_pasted_brings_nothing_that_runs() {
        let mut h = page("<div id=e contenteditable>ab</div><div id=t contenteditable=plaintext-only>c</div>", "hear(e); e.focus(); s.collapse(e.firstChild, 1);");
        clip(&mut h, "x y", Some("<b onclick='evil()'>x</b><script>evil()</script> <a href='javascript:evil()'>y</a>"));
        h.key("v", CTRL);
        assert_eq!(h.eval("e.innerHTML"), "a<b>x</b> <a>y</a>b");
        assert!(h.eval("String(log)").contains("beforeinput:insertFromPaste:null,input:insertFromPaste:null"));
        h.key("z", CTRL);
        h.key("V", CTRL | SHIFT);
        assert_eq!(h.eval("e.innerHTML"), "ax yb");
        h.eval("t.focus()");
        h.key("v", CTRL);
        h.key("b", CTRL);
        h.key("!", 0);
        assert_eq!(h.eval("t.innerHTML"), "x y!c");
        assert_eq!(h.eval("[document.execCommand('paste'), document.queryCommandEnabled('paste'), document.queryCommandSupported('paste')]"), "false,false,false");
        h.eval("e.focus(); e.onpaste = (x) => { x.preventDefault(); e.textContent = x.clipboardData.getData('text/plain'); window.kept = x.clipboardData; }");
        h.key("v", CTRL);
        assert_eq!(h.eval("e.innerHTML + '/' + kept.getData('text/plain')"), "x y/", "only while it is pasted");
    }

    #[test]
    fn a_link_that_runs_something_is_known_in_disguise() {
        for to in ["java&#9;script:evil()", "&#1; javascript:evil()", "JaVa&#10;Script&#13;:evil()"] {
            let mut h = page("<div id=e contenteditable>ab</div>", "e.focus(); s.collapse(e.firstChild, 1);");
            clip(&mut h, "y", Some(&format!("<a href='{to}'>y</a>")));
            h.key("v", CTRL);
            assert_eq!(h.eval("e.innerHTML"), "a<a>y</a>b", "{to}");
        }
    }

    #[test]
    fn cutting_and_selecting_all_stay_in_what_is_edited() {
        // A script cannot cut what the user did nothing to have cut.
        let mut h = page("<div id=e contenteditable>word</div>", "e.focus(); s.selectAllChildren(e); log.push(document.execCommand('cut'), e.innerHTML);");
        assert_eq!(h.eval("String(log)"), "false,word");
        let mut h = page("<p>out</p><div id=e contenteditable><p>one</p><p>two</p></div>", "hear(e); e.focus();");
        h.key("a", CTRL);
        assert_eq!(h.eval("at()"), "one,0,two,3");
        h.key("x", CTRL);
        assert_eq!(h.page.own_clip().text.as_deref(), Some("one\n\ntwo"));
        assert_eq!(h.eval("e.innerHTML"), "<p><br></p>");
        h.key("c", CTRL);
        assert_eq!(h.page.own_clip().text.as_deref(), Some("one\n\ntwo"), "nothing is selected to take its place");
        h.eval("e.innerHTML = 'word'; s.selectAllChildren(e); e.oncut = (x) => { x.clipboardData.setData('text/plain', 'mine'); x.preventDefault(); }");
        h.key("x", CTRL);
        assert_eq!((h.eval("e.innerHTML").as_str(), h.page.own_clip().text.as_deref()), ("word", Some("mine")));
    }

    #[test]
    fn scripts_see_what_can_be_edited() {
        let mut h = page("<div id=e contenteditable>foo <b id=b>bar</b> <i id=f contenteditable=false>x</i></div><div id=t contenteditable=PLAINTEXT-only></div><p id=p contenteditable=zzz>text</p><button id=k>k</button>", "");
        assert_eq!(h.eval("[e, b, f, t, p].map((n) => n.isContentEditable + ':' + n.contentEditable + ':' + n.matches(':read-write'))"), "true:true:true,true:inherit:true,false:false:false,true:plaintext-only:true,false:inherit:false");
        assert_eq!(h.eval("try { p.contentEditable = 'x'; } catch (x) { x.name }"), "SyntaxError");
        assert_eq!(h.eval("p.contentEditable = 'TRUE'; const was = p.getAttribute('contenteditable'); p.contentEditable = 'inherit'; was + p.hasAttribute('contenteditable')"), "truefalse");
        assert_eq!(h.eval("k.focus(); s.collapse(b.firstChild, 2); const one = document.activeElement.id; s.collapse(p.firstChild, 1); k.focus(); e.focus(); one + ' ' + at()"), "e foo ,0,foo ,0");
        // All of a document.
        assert_eq!(h.eval("document.designMode = 'ON'; s.collapse(p.firstChild, 2); document.designMode + p.isContentEditable + document.activeElement.tagName"), "ontrueBODY");
        h.key("X", 0);
        assert_eq!(h.eval("document.designMode = 'off'; p.textContent + p.isContentEditable + document.execCommand('insertText', false, 'no') + p.textContent"), "teXxtfalsefalseteXxt");
        assert_eq!(h.eval("[new InputEvent('input').getTargetRanges().length, document.execCommand('nonsense'), document.queryCommandSupported('BOLD'), document.queryCommandState('bold')]"), "0,false,true,false");
        assert_eq!(h.eval("e.spellcheck = false; [b.spellcheck, p.spellcheck]"), "false,true");
    }

    #[test]
    fn a_page_without_scripts_is_edited_too() {
        let mut h = Hands::of("<!DOCTYPE html><body style='margin:0'><div id=e contenteditable>ab</div><p id=p>no</p>", true);
        let r = h.rect("e");
        h.press(r.0 + 1.0, (r.1 + r.3) / 2.0, 1);
        h.type_in("xy");
        let e = h.id("e");
        assert_eq!(h.page.dom.text_content(e), "xyab");
        h.click("p");
        h.type_in("z");
        let p = h.id("p");
        assert_eq!((h.page.dom.text_content(p).as_str(), h.page.dom.text_content(e).as_str()), ("no", "xyab"));
    }

    #[test]
    fn the_caret_shows_where_it_stands() {
        let mut h = page("<div id=e contenteditable>ab<br><br></div><iframe id=f srcdoc='<body style=\"margin:0\" contenteditable>in</body>'></iframe>", "e.focus();");
        let bar = |h: &mut Hands| {
            h.page.layout(&mut h.net, &mut h.fonts, 800.0, 600.0);
            h.page.marks(&mut h.fonts).caret.map(|c| (c.0.0.round(), c.0.1.round()))
        };
        let (_, top) = bar(&mut h).unwrap();
        h.key("ArrowRight", 0);
        let next = bar(&mut h).unwrap();
        assert!(next.0 > 5.0 && next.1 == top);
        h.key("ArrowDown", 0);
        let low = bar(&mut h).unwrap();
        assert!(low.0 == 0.0 && low.1 > top + 10.0, "{low:?}");
        h.key("ArrowUp", SHIFT);
        assert_eq!(bar(&mut h), None, "none where something is selected");
        let mut canvas = crate::paint::Canvas::new(800, 600);
        h.key("ArrowUp", 0);
        h.page.paint(&mut canvas, &mut h.fonts, 0.0, 0.0);
        assert!(crate::caret::take(&canvas).is_some(), "and it blinks");
        h.eval("f.contentDocument.body.focus()");
        h.page.layout(&mut h.net, &mut h.fonts, 800.0, 600.0);
        h.key("Z", 0);
        assert_eq!(h.eval("f.contentDocument.body.innerHTML"), "Zin");
        assert!(bar(&mut h).is_some());
    }

    #[test]
    fn odd_ways_of_editing_do_no_harm() {
        let mut h = page("<div id=e contenteditable>ab</div>", "e.focus();");
        // What is edited goes away, or changes, while it is.
        h.eval("window.E = e; E.addEventListener('beforeinput', () => E.remove(), { once: true })");
        h.key("x", 0);
        h.key("x", 0);
        assert_eq!(h.eval("E.innerHTML + E.isConnected"), "abfalse");
        h.eval("document.body.append(E); e.focus(); e.oninput = () => { e.innerHTML = '<p>new</p>'; }");
        h.key("x", 0);
        h.eval("e.oninput = null");
        for key in ["z", "y", "z", "z"] {
            h.key(key, CTRL);
        }
        h.eval("s.removeAllRanges()");
        h.key("q", 0);
        h.key("Backspace", 0);
        assert!(!h.eval("e.innerHTML").contains('q'), "nothing is typed where there is no caret");
        for html in ["<table><tr><td></table>", "<ul></ul>", "<!--x-->", "<p contenteditable=false>x</p>", "<svg></svg>", "<ul><li><ul><li></ul></ul>", "&nbsp;", "<input>"] {
            h.eval(&format!("e.innerHTML = {html:?}; e.blur(); e.focus()"));
            for (key, mods) in [("a", 0), ("Enter", 0), ("Backspace", 0), ("Delete", 0), ("a", CTRL), ("b", CTRL), ("Backspace", 0), ("z", CTRL), ("z", CTRL), ("ArrowUp", 0), ("End", CTRL), ("Enter", SHIFT)] {
                h.key(key, mods);
            }
            for c in ["insertUnorderedList", "indent", "outdent", "formatBlock", "justifyCenter", "removeFormat", "insertHTML", "createLink"] {
                h.eval(&format!("document.execCommand('{c}', false, '<h2>x</h2>')"));
            }
            assert_eq!(h.eval("e.isConnected"), "true", "{html}");
        }
    }
}
