//! What an input method does to the text field that has the focus (see `crate::ime`).
//!
//! What is being put together is in the field like any other text, and scripts of the page hear of
//! it as Chrome tells them: `compositionstart`, then for each change `compositionupdate`,
//! `beforeinput` and `input`, and `compositionend` when it is typed or given up. None of that can
//! be stopped. However often the text changes meanwhile, it is undone in one step.

use super::*;
use crate::ime::{Preedit, Step};
use crate::layout::LBox;
use crate::select::How;

const HOW: &str = "insertCompositionText";

/// Text being put together in a field.
pub(crate) struct Composing {
    node: NodeId,
    /// The characters of the field that it is.
    from: usize,
    len: usize,
    /// The input method's own words for it: a field may have no room for all of them.
    text: String,
    part: Option<(usize, usize)>,
    /// What the field holds with it. If it holds something else, a script has been there.
    value: String,
    /// What it held before, and where the caret was.
    was: (String, usize),
}

/// Mark what is being put together in the field that was laid out with this text.
pub(crate) fn mark(root: &mut LBox, node: NodeId, text: &str, now: Option<&Composing>, fonts: &mut Fonts) {
    let Some(c) = now.filter(|c| c.node == node) else { return };
    let Some(b) = layout::box_mut(root, node) else { return };
    let all = layout::spots(b, text, fonts);
    let Some(f) = &mut b.field else { return };
    let part = c.part.filter(|p| p.0 != p.1).map(|p| (c.from + p.0, c.from + p.1));
    for w in all.windows(2) {
        if w[0].at < c.from || w[1].at > c.from + c.len || w[0].y != w[1].y || w[1].x <= w[0].x {
            continue;
        }
        let strong = part.is_some_and(|p| w[0].at >= p.0 && w[1].at <= p.1);
        f.composed.push(((w[0].x, w[0].y, w[1].x, w[0].y + w[0].h), strong));
    }
    f.bare = c.part.is_none();
    // The list of what can be chosen from belongs to the part being converted.
    f.spot = part.and_then(|p| all.iter().find(|s| s.at >= p.0)).map(|s| (s.x, s.y, s.h));
}

impl Page {
    /// What has the focus takes text from an input method. A field for a password does not.
    pub(crate) fn takes_text(&self) -> bool {
        self.field().map_or_else(|| self.editing().is_some(), |f| self.writable(f) && !self.secret(f))
    }

    fn secret(&self, n: NodeId) -> bool {
        self.dom.element(n).is_some_and(|e| e.tag == "input" && forms::input_type(e) == "password")
    }

    /// The input method has something for what has the focus.
    pub fn compose(&mut self, net: &mut Net, fonts: &mut Fonts, step: Step) {
        if self.far_compose(&step) {
            return;
        }
        self.check_composing();
        if let Some(top) = self.editing().filter(|_| step != Step::End) {
            return self.compose_rich(net, fonts, top, step);
        }
        let old = self.caret();
        match step {
            Step::Preedit(p) => self.compose_in(net, fonts, p, false),
            Step::Commit(text) => self.compose_in(net, fonts, Preedit::new(&text, None), true),
            Step::End => self.end_composing(net, fonts),
        }
        self.tell_caret(net, fonts, old);
    }

    /// Something is being put together in the page.
    pub(crate) fn composes(&self) -> bool {
        self.input.composing.is_some() || self.input.rich.is_some()
    }

    /// The same in an element whose content is edited: `compose` in edit.js does it, and tells of it.
    fn compose_rich(&mut self, net: &mut Net, fonts: &mut Fonts, top: NodeId, step: Step) {
        let (how, text) = match step {
            Step::Preedit(p) => {
                let units = |to: usize| p.text[..to].encode_utf16().count();
                (p.part.map_or("compose -".to_string(), |(a, b)| format!("compose {},{}", units(a), units(b))), p.text.replace('\n', " "))
            }
            Step::Commit(text) => ("compose!".to_string(), text),
            Step::End => return,
        };
        self.edit_rich(net, fonts, top, &how, &text);
        self.input.rich = self.dom.editing.composing.as_ref().map(|c| c.host);
        self.repaint = true;
    }

    /// Mark it in the text of a document.
    pub(crate) fn mark_composing(&self, doc: NodeId, wanted: &mut crate::map::HashMap<NodeId, Vec<(usize, usize, How)>>) {
        let Some(c) = self.dom.editing.composing.as_ref().filter(|c| c.node < self.dom.nodes.len() && self.dom.top(c.node) == doc && c.read(&self.dom) == c.text) else { return };
        let all = wanted.entry(c.node).or_default();
        all.push((c.from, c.to, How::Composed));
        all.extend(c.part.filter(|p| p.0 < p.1).map(|(a, b)| (a, b.min(c.to), How::Converted)));
    }

    /// Give up what is being put together if its field is no longer there for it, or a script has
    /// put something else in the field. What the field holds is left alone.
    pub(crate) fn check_composing(&mut self) {
        if let Some(top) = self.input.rich {
            if self.editing() != Some(top) || self.dom.editing.composing.as_ref().is_none_or(|c| c.read(&self.dom) != c.text) {
                (self.input.rich, self.dom.editing.composing) = (None, None);
                self.input.composed = true;
                self.repaint = true;
            }
        }
        let Some(c) = &self.input.composing else { return };
        if self.field() != Some(c.node) || !self.writable(c.node) || forms::raw(&self.dom, c.node) != c.value {
            self.input.composing = None;
            self.input.composed = true;
            self.repaint = true;
        }
    }

    /// Something other than the input method ends it, as a press elsewhere does: what was put
    /// together so far stays.
    pub(crate) fn end_composing(&mut self, net: &mut Net, fonts: &mut Fonts) {
        self.check_composing();
        if let Some(top) = self.input.rich.take() {
            self.send(net, fonts, "edit", Some(top), (0.0, 0.0), "compose.:");
            (self.input.composed, self.repaint) = (true, true);
        }
        let Some(c) = &self.input.composing else { return };
        let (n, text) = (c.node, c.text.clone());
        if self.most(n).is_some_and(|m| c.value.chars().count() > m) {
            // It was let be longer than the field takes, until now.
            self.compose_in(net, fonts, Preedit::new(&text, None), true);
        } else {
            self.done_composing();
            self.send(net, fonts, "compositionend", Some(n), (0.0, 0.0), &text);
        }
        self.input.composed = true;
    }

    /// The page is about to go: what was only being put together is not kept of it.
    pub(crate) fn drop_composing(&mut self) {
        self.check_composing();
        if let Some(c) = self.input.composing.take() {
            self.dom.values.insert(c.node, c.was.0);
        }
    }

    fn done_composing(&mut self) {
        let Some(c) = self.input.composing.take() else { return };
        self.repaint = true;
        self.root = None;
        // If all is as it was, there is nothing to undo.
        if c.value == c.was.0 {
            self.dom.editing.past.same(&c.value);
        }
    }

    fn most(&self, n: NodeId) -> Option<usize> {
        self.dom.element(n)?.attr("maxlength")?.trim().parse().ok()
    }

    /// Put text in the focused field as the input method has it; with `done`, for good.
    fn compose_in(&mut self, net: &mut Net, fonts: &mut Fonts, p: Preedit, done: bool) {
        let Some(f) = self.field().filter(|&f| self.writable(f)) else { return };
        let raw = forms::raw(&self.dom, f);
        let len = raw.chars().count();
        let (a, b) = (self.dom.ui.caret.min(len), self.dom.ui.anchor.min(len));
        let (lo, hi) = (a.min(b), a.max(b));
        let mut picked = None;
        match &self.input.composing {
            Some(c) => {
                // What is there already is what the new text takes the place of.
                let (from, to) = (c.from, c.from + c.len);
                self.set_ui(|ui| (ui.anchor, ui.caret) = (from, to));
            }
            None if p.text.is_empty() => return,
            None if done => {
                self.dom.editing.past.last = "";
                self.edit(net, fonts, f, lo, hi, &p.text, "insertText");
                return;
            }
            None if self.secret(f) => return,
            None => picked = Some(raw.chars().skip(lo).take(hi - lo).collect::<String>()),
        }
        let done = done || p.text.is_empty();
        let text = p.text.clone();
        self.compose_around(net, fonts, f, picked.as_deref(), &text, done, &mut |page, net, fonts| page.compose_put(net, fonts, f, &p, done));
        if self.field() == Some(f) && done && self.dom.element(f).is_some_and(|e| e.attr("list").is_some()) {
            self.suggest(net, fonts, f, false);
        }
    }

    /// Tell scripts of a change an input method makes in a field, around the change itself. `picked` is what was selected, if this is the first of it;
    /// `done`, if it is the last. `put` takes out what is selected by then, puts the text there and
    /// answers what of it went in, or nothing if there is no longer a place for it.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn compose_around(&mut self, net: &mut Net, fonts: &mut Fonts, n: NodeId, picked: Option<&str>, text: &str, done: bool, put: &mut dyn FnMut(&mut Page, &mut Net, &mut Fonts) -> Option<String>) {
        let at = (0.0, 0.0);
        if let Some(picked) = picked {
            self.send(net, fonts, "compositionstart", Some(n), at, picked);
        }
        self.send(net, fonts, "compositionupdate", Some(n), at, text);
        self.send(net, fonts, "beforeinput", Some(n), at, &format!("{HOW}:{text}"));
        let Some(went) = put(self, net, fonts) else {
            self.send(net, fonts, "compositiondrop", Some(n), at, "");
            return;
        };
        self.send(net, fonts, "input", Some(n), at, &format!("{HOW}:{went}"));
        if done {
            self.done_composing();
            self.send(net, fonts, "compositionend", Some(n), at, text);
        }
    }

    /// The change itself, in a text field.
    fn compose_put(&mut self, _: &mut Net, _: &mut Fonts, f: NodeId, p: &Preedit, done: bool) -> Option<String> {
        // Scripts have just been told, and may have done anything.
        if self.field() != Some(f) || !self.writable(f) {
            self.input.composing = None;
            self.input.composed = true;
            return None;
        }
        let raw = forms::raw(&self.dom, f);
        let old: Vec<char> = raw.chars().collect();
        let (a, b) = (self.dom.ui.caret.min(old.len()), self.dom.ui.anchor.min(old.len()));
        let (lo, hi) = (a.min(b), a.max(b));
        let was = match self.input.composing.take() {
            Some(c) => c.was,
            None => {
                let was = (raw, self.dom.ui.caret);
                self.dom.editing.past.keep(was.clone());
                was
            }
        };
        self.dom.editing.past.go_on(HOW);
        let one_line = self.dom.tag(f) == "input";
        let mut add: Vec<char> = p.text.chars().filter(|c| !(one_line && *c == '\n')).collect();
        // While it is put together it may be longer than the field takes.
        if let Some(max) = self.most(f).filter(|_| done) {
            add.truncate(max.saturating_sub(old.len() - (hi - lo)));
        }
        let value: String = old[..lo].iter().chain(&add).chain(&old[hi..]).collect();
        let went: String = add.iter().collect();
        let part = p.chars().map(|(a, b)| (a.min(add.len()), b.min(add.len())));
        let caret = lo + part.map_or(add.len(), |p| p.1);
        self.dom.values.insert(f, value.clone());
        self.dom.typed.insert(f);
        (self.dom.ui.caret, self.dom.ui.anchor) = (caret, caret);
        self.input.composing = Some(Composing { node: f, from: lo, len: add.len(), text: p.text.clone(), part, value, was });
        self.typed_at(Some(crate::select::Point { node: f, at: caret }));
        self.value_changed(&[f]);
        Some(went)
    }
}
