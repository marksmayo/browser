//! What the mouse and keyboard do to a page: pointing, focus, typing, choosing and sending forms.
//!
//! Scripts hear about everything first and may stop it. Pages without scripts have no script
//! engine at all, so what a click does is worked out here as well (see `activation`).

use crate::css::{Color, Cursor};
use crate::dom::{Dom, NodeData, NodeId};
use crate::font::Fonts;
use crate::forms;
use crate::layout;
use crate::net::Net;
use crate::page::Page;
use crate::paint::Canvas;
use url::Url;

pub const SHIFT: u32 = 1;
pub const CTRL: u32 = 2;
pub const ALT: u32 = 4;

/// What clicking an element does.
#[derive(Debug, PartialEq)]
pub enum Action {
    None,
    /// Follow this `<a>`.
    Link(NodeId),
    /// Send a form, by way of a button.
    Submit(NodeId, NodeId),
    Reset(NodeId),
    /// Open or close a `<details>`.
    Toggle(NodeId),
    /// Click the control a label stands for.
    Control(NodeId),
}

/// What a click on an element (or on something inside it) does.
pub fn activation(dom: &Dom, node: NodeId) -> Action {
    let mut cur = Some(node);
    while let Some(n) = cur {
        cur = dom.up(n);
        let Some(e) = dom.element(n) else { continue };
        let kind = match e.tag.as_str() {
            "input" => forms::input_type(e),
            "button" => e.attr("type").map(|t| t.to_ascii_lowercase()).filter(|t| t == "reset" || t == "button").unwrap_or("submit".into()),
            _ => String::new(),
        };
        match e.tag.as_str() {
            "input" | "button" | "select" | "textarea" if forms::disabled(dom, n) => return Action::None,
            "input" | "button" => {
                return match (kind.as_str(), forms::owner(dom, n)) {
                    ("submit" | "image", Some(f)) => Action::Submit(f, n),
                    ("reset", Some(f)) => Action::Reset(f),
                    _ => Action::None,
                }
            }
            "select" | "textarea" => return Action::None,
            "a" | "area" if e.attr("href").is_some() => return Action::Link(n),
            "summary" => {
                if let Some(d) = cur.filter(|&d| dom.tag(d) == "details") {
                    if dom.nodes[d].children.iter().copied().find(|&c| dom.tag(c) == "summary") == Some(n) {
                        return Action::Toggle(d);
                    }
                }
            }
            "label" => return labelled(dom, n).map_or(Action::None, Action::Control),
            _ => {}
        }
    }
    Action::None
}

/// The control a `<label>` stands for.
fn labelled(dom: &Dom, label: NodeId) -> Option<NodeId> {
    let control = |&n: &NodeId| matches!(dom.tag(n), "input" | "button" | "select" | "textarea") && dom.element(n).is_some_and(|e| e.attr("type") != Some("hidden"));
    match dom.element(label)?.attr("for") {
        Some(id) => dom.descendants(Dom::ROOT).into_iter().find(|&n| dom.element(n).is_some_and(|e| e.id.as_deref() == Some(id))).filter(control),
        None => dom.descendants(label).into_iter().find(control),
    }
}

/// Can the element take the focus? `Some(true)` if the Tab key stops there too.
fn focusable(dom: &Dom, n: NodeId) -> Option<bool> {
    let e = dom.element(n)?;
    if let Some(i) = e.attr("tabindex").and_then(|t| t.trim().parse::<i32>().ok()) {
        return (!forms::disabled(dom, n)).then_some(i >= 0);
    }
    let own = match e.tag.as_str() {
        "a" | "area" => e.attr("href").is_some(),
        "input" => forms::input_type(e) != "hidden" && !forms::disabled(dom, n),
        "button" | "select" | "textarea" => !forms::disabled(dom, n),
        "summary" => true,
        _ => e.attr("contenteditable").is_some_and(|v| !v.eq_ignore_ascii_case("false")),
    };
    own.then_some(true)
}

/// The open list of a `<select>`.
pub struct Popup {
    select: NodeId,
    /// Label, option (`None` for the heading of a group) and whether it can be chosen.
    items: Vec<(String, Option<NodeId>, bool)>,
    at: Option<usize>,
    /// Left, top, width and row height, in the document.
    rect: (f32, f32, f32, f32),
    /// Rows scrolled past, and rows shown.
    first: usize,
    rows: usize,
}

impl Popup {
    fn row(&self, x: f32, y: f32) -> Option<usize> {
        let (l, t, w, h) = self.rect;
        let i = ((y - t) / h).floor();
        (x >= l && x < l + w && i >= 0.0 && (i as usize) < self.rows).then(|| self.first + i as usize)
    }
}

/// State of the mouse and keyboard that only matters between events.
#[derive(Default)]
pub struct Input {
    pub mods: u32,
    pub popup: Option<Popup>,
    /// The button went down here.
    pressed: Option<NodeId>,
    /// Dragging selects text in the focused field.
    dragging: bool,
    /// Dragging picks text out of the page, from this place in it.
    picking: Option<usize>,
    /// Where the last press on the page's text was: a press with Shift picks from there.
    picked_from: Option<usize>,
    /// The slider being moved, and its value before.
    sliding: Option<(NodeId, String)>,
    /// What was in the field when it got the focus.
    before: String,
    /// Earlier contents of the field, with the caret.
    undo: Vec<(String, usize)>,
    redo: Vec<(String, usize)>,
    /// Kind of the last edit: letters typed in a row are undone together.
    last_edit: &'static str,
    /// Used instead of the system's clipboard when there is none.
    pub clip: String,
}

/// What the Edit menu and its keys do to whatever has the focus.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Edit {
    Cut,
    Copy,
    Paste,
    SelectAll,
}

impl Edit {
    /// The command a letter gives when pressed with Ctrl.
    pub fn of(key: &str) -> Option<Edit> {
        match key {
            "x" | "X" => Some(Edit::Cut),
            "c" | "C" => Some(Edit::Copy),
            "v" | "V" => Some(Edit::Paste),
            "a" | "A" => Some(Edit::SelectAll),
            _ => None,
        }
    }
}

/// What the page has for the Edit menu to act on.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Editable {
    /// A text field has the focus, and can be typed into.
    pub field: bool,
    /// Something is selected: in the focused field, or in the text of the page.
    pub picked: bool,
}

/// What is under a place of the page, for the menu a press of the other button opens there.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Spot {
    pub link: Option<Url>,
    pub editable: Editable,
}

pub(crate) fn copy(clip: &mut String, text: &str) {
    *clip = text.to_string();
    #[cfg(not(test))]
    if let Ok(mut c) = arboard::Clipboard::new() {
        let _ = c.set_text(text);
    }
}

pub(crate) fn paste(clip: &str) -> String {
    #[cfg(not(test))]
    if let Ok(t) = arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
        return t;
    }
    clip.to_string()
}

/// The start of the word before `at`, or the end of the one after.
fn word(text: &[char], at: usize, back: bool) -> usize {
    let mut i = at;
    let is = |c: char| c.is_alphanumeric() || c == '_';
    if back {
        while i > 0 && !is(text[i - 1]) {
            i -= 1;
        }
        while i > 0 && is(text[i - 1]) {
            i -= 1;
        }
    } else {
        while i < text.len() && is(text[i]) {
            i += 1;
        }
        while i < text.len() && !is(text[i]) {
            i += 1;
        }
    }
    i
}

impl Page {
    /// The text field that has the focus.
    fn field(&self) -> Option<NodeId> {
        self.dom.ui.focus.filter(|&n| self.dom.element(n).is_some_and(forms::is_text_field))
    }

    fn writable(&self, n: NodeId) -> bool {
        self.dom.element(n).is_some_and(|e| e.attr("readonly").is_none()) && !forms::disabled(&self.dom, n)
    }

    /// Change what the user is pointing at or typing into, and restyle what that affects.
    fn set_ui(&mut self, f: impl FnOnce(&mut crate::dom::Ui)) {
        let old = self.dom.ui.clone();
        f(&mut self.dom.ui);
        self.ui_changed(&old);
    }

    /// Bring styles and layout up to date after `Dom::ui` changed from `old`.
    pub(crate) fn ui_changed(&mut self, old: &crate::dom::Ui) {
        let new = self.dom.ui.clone();
        if *old == new {
            return;
        }
        let chain = |mut n: Option<NodeId>| {
            let mut out = Vec::new();
            while let Some(k) = n {
                out.push(k);
                n = self.dom.up(k);
            }
            out
        };
        let mut nodes = Vec::new();
        for (a, b) in [(old.hover, new.hover), (old.active, new.active), (old.focus, new.focus)] {
            if a != b {
                let (a, b) = (chain(a), chain(b));
                nodes.extend(a.iter().filter(|n| !b.contains(n)).chain(b.iter().filter(|n| !a.contains(n))));
            }
        }
        if old.ring != new.ring {
            nodes.extend(new.focus);
        }
        nodes.sort_unstable();
        nodes.dedup();
        self.restyle_states(&nodes);
        if (old.focus, old.caret, old.anchor) != (new.focus, new.caret, new.anchor) {
            self.root = None;
            self.repaint = true;
        }
    }

    pub(crate) fn sync(&mut self, net: &mut Net, fonts: &mut Fonts) {
        let (_, vw, vh) = self.view;
        self.layout(net, fonts, vw, vh);
    }

    /// Tell scripts, and answer whether to carry on.
    fn send(&mut self, net: &mut Net, fonts: &mut Fonts, kind: &str, node: Option<NodeId>, at: (f32, f32), detail: &str) -> bool {
        let (_, vw, vh) = self.view;
        self.deliver(net, fonts, kind, node, at, detail, vw, vh).0
    }

    fn at(&self, x: f32, y: f32) -> Option<NodeId> {
        self.find(x, y).map(|f| f.0)
    }

    /// The element a node is, or the one that holds it.
    fn element_of(&self, n: NodeId) -> Option<NodeId> {
        if self.dom.element(n).is_some() { Some(n) } else { self.dom.up(n) }
    }

    /// The pointer moved. Answers the link under it and the shape it should take.
    pub fn pointer_move(&mut self, net: &mut Net, fonts: &mut Fonts, x: f32, y: f32) -> (Option<Url>, Cursor) {
        self.sync(net, fonts);
        if let Some(far) = self.far_hover(x, y) {
            return far;
        }
        if let Some(p) = &mut self.input.popup {
            if let Some(i) = p.row(x, y) {
                if p.at != Some(i) && p.items[i].2 {
                    p.at = Some(i);
                    self.repaint = true;
                }
                return (None, Cursor::Default);
            }
        }
        let node = self.at(x, y);
        let down = self.input.pressed.is_some();
        self.set_ui(|ui| ui.hover = node);
        if let (true, Some(f)) = (self.input.dragging, self.field()) {
            self.sync(net, fonts);
            let text = self.shown(f);
            if let Some(at) = self.root.as_mut().and_then(|r| layout::caret_at(r, f, &text, x, y, fonts)) {
                self.set_ui(|ui| ui.caret = at);
            }
        }
        if let Some((n, _)) = self.input.sliding {
            self.slide(net, fonts, n, x);
        }
        if let (Some(from), true, Some(root)) = (self.input.picking, down, &self.root) {
            let to = layout::text_at(root, x, y, fonts).map_or(from, |t| t.0);
            let now = (from != to).then_some((from, to));
            self.repaint |= now != self.picked;
            self.picked = now;
        }
        if self.is_live() {
            self.send(net, fonts, "mousemove", node, (x, y), if down { "down" } else { "" });
        }
        self.sync(net, fonts);
        let node = node.filter(|&n| n < self.dom.nodes.len());
        let link = node.and_then(|n| self.link_of(n));
        let over_text = node.is_some_and(|n| self.dom.element(n).is_none());
        let shape = node.and_then(|n| self.element_of(n)).and_then(|n| self.styles.as_ref()?.styles.get(n)?.as_ref().map(|s| s.cursor)).unwrap_or(Cursor::Auto);
        let shape = match shape {
            Cursor::Auto if link.is_some() => Cursor::Pointer,
            Cursor::Auto if over_text => Cursor::Text,
            s => s,
        };
        (link, shape)
    }

    /// The pointer left the page.
    pub fn pointer_left(&mut self) {
        self.set_ui(|ui| ui.hover = None);
    }

    /// The text of a field as it is drawn.
    fn shown(&self, n: NodeId) -> String {
        let raw = forms::raw(&self.dom, n);
        let secret = self.dom.element(n).is_some_and(|e| e.tag == "input" && forms::input_type(e) == "password");
        if secret { "\u{2022}".repeat(raw.chars().count()) } else { raw }
    }

    pub fn pointer_down(&mut self, net: &mut Net, fonts: &mut Fonts, x: f32, y: f32, clicks: u32) {
        self.sync(net, fonts);
        if self.input.popup.is_none() && self.far_press(net, fonts, x, y, clicks) {
            return;
        }
        if let Some(p) = self.input.popup.take() {
            self.repaint = true;
            match p.row(x, y) {
                Some(i) => {
                    self.choose(net, fonts, p.select, p.items[i].1.filter(|_| p.items[i].2));
                    return;
                }
                // A press on the control itself only closes its list.
                None if self.at(x, y).is_some_and(|n| self.dom.holds(p.select, Some(n))) => return,
                None => {}
            }
        }
        let node = self.at(x, y);
        self.input.pressed = node.and_then(|n| self.element_of(n));
        self.set_ui(|ui| (ui.hover, ui.active) = (node, node));
        if !self.send(net, fonts, "mousedown", node, (x, y), &clicks.to_string()) {
            return;
        }
        // The focus goes to the nearest thing that takes it.
        let mut goal = node;
        while let Some(n) = goal {
            if focusable(&self.dom, n).is_some() {
                break;
            }
            if self.dom.tag(n) == "label" {
                goal = labelled(&self.dom, n);
                break;
            }
            goal = self.dom.up(n);
        }
        self.focus(net, fonts, goal, false);
        // A press on the page itself starts picking out its text: twice for a word, three times for all of a box.
        if goal.is_none_or(|g| !matches!(self.dom.tag(g), "input" | "textarea" | "select" | "button")) {
            self.sync(net, fonts);
            let old = self.picked.take();
            self.input.picking = None;
            if let Some(root) = &self.root {
                match (layout::text_at(root, x, y, fonts), clicks) {
                    (Some((at, true)), 2..) => self.picked = Some(layout::text_around(root, at, clicks > 2)),
                    (Some((at, _)), _) => {
                        let from = self.input.picked_from.filter(|_| self.input.mods & SHIFT != 0).unwrap_or(at);
                        (self.input.picking, self.input.picked_from) = (Some(from), Some(from));
                        self.picked = (from != at).then_some((from, at));
                    }
                    _ => {}
                }
            }
            self.repaint |= old != self.picked;
        }
        let Some(n) = goal.filter(|_| self.dom.ui.focus == goal) else { return };
        if self.field() == Some(n) && self.dom.holds(n, node) {
            self.sync(net, fonts);
            let text = self.shown(n);
            if let Some(at) = self.root.as_mut().and_then(|r| layout::caret_at(r, n, &text, x, y, fonts)) {
                let chars: Vec<char> = text.chars().collect();
                let extend = self.input.mods & SHIFT != 0;
                self.set_ui(|ui| match clicks {
                    0 | 1 => {
                        ui.caret = at;
                        if !extend {
                            ui.anchor = at;
                        }
                    }
                    2 => {
                        ui.anchor = word(&chars, (at + 1).min(chars.len()), true);
                        ui.caret = at + chars[at..].iter().take_while(|c| c.is_alphanumeric() || **c == '_').count();
                    }
                    _ => (ui.anchor, ui.caret) = (0, chars.len()),
                });
                self.input.dragging = clicks < 2;
            }
        } else if self.dom.tag(n) == "select" && self.dom.holds(n, node) {
            self.open_list(net, fonts, n);
        } else if node == Some(n) && self.dom.element(n).is_some_and(|e| e.tag == "input" && forms::input_type(e) == "range") {
            self.input.sliding = Some((n, forms::value(&self.dom, n)));
            self.slide(net, fonts, n, x);
        }
    }

    /// Bring the thumb of a slider under the pointer.
    fn slide(&mut self, net: &mut Net, fonts: &mut Fonts, n: NodeId, x: f32) {
        self.sync(net, fonts);
        let Some(b) = self.root.as_ref().and_then(|r| layout::box_of(r, n)) else { return };
        let r = (b.h / 2.0).min(8.0);
        let part = ((x - b.x - r) / (b.w - 2.0 * r).max(1.0)).clamp(0.0, 1.0) as f64;
        let (min, max) = forms::ends(&self.dom, n);
        let Some(e) = self.dom.element(n) else { return };
        let to = forms::sanitize(e, &format!("{}", min + (max - min).max(0.0) * part));
        if to != forms::value(&self.dom, n) {
            self.dom.values.insert(n, to);
            self.value_changed(&[n]);
            self.send(net, fonts, "input", Some(n), (0.0, 0.0), "");
        }
    }

    pub fn pointer_up(&mut self, net: &mut Net, fonts: &mut Fonts, x: f32, y: f32, clicks: u32) {
        self.sync(net, fonts);
        if self.far_release(x, y, clicks) {
            return;
        }
        self.input.dragging = false;
        self.input.picking = None;
        if let Some((n, before)) = self.input.sliding.take() {
            if n < self.dom.nodes.len() && forms::value(&self.dom, n) != before {
                self.send(net, fonts, "change", Some(n), (0.0, 0.0), "");
            }
        }
        let node = self.at(x, y);
        let pressed = self.input.pressed.take();
        self.send(net, fonts, "mouseup", node, (x, y), &clicks.to_string());
        self.set_ui(|ui| ui.active = None);
        // A click happens on what holds both ends of the press.
        let mut target = node.and_then(|n| self.element_of(n));
        while let Some(t) = target {
            if self.dom.holds(t, pressed) {
                break;
            }
            target = self.dom.up(t);
        }
        if let (Some(t), Some(_)) = (target, pressed) {
            self.click(net, fonts, t, (x, y), clicks);
            if clicks == 2 {
                self.send(net, fonts, "dblclick", Some(t), (x, y), "2");
            }
        }
    }

    /// Click an element.
    pub fn click(&mut self, net: &mut Net, fonts: &mut Fonts, n: NodeId, at: (f32, f32), clicks: u32) {
        if self.is_live() {
            // The page's scripts hear of it, and then carry out what it does.
            self.send(net, fonts, "click", Some(n), at, &clicks.to_string());
            return;
        }
        if let Some(e) = self.dom.element(n).filter(|e| e.tag == "input") {
            let kind = forms::input_type(e);
            let on = e.checked.unwrap_or(e.attr("checked").is_some());
            if matches!(kind.as_str(), "checkbox" | "radio") && !forms::disabled(&self.dom, n) {
                self.check(n, kind == "radio" || !on);
                return;
            }
        }
        match activation(&self.dom, n) {
            Action::None => {}
            Action::Link(a) => {
                let Some(u) = self.link_of(a) else { return };
                if let Some(name) = self.dom.element(a).and_then(|e| e.attr("download")).filter(|_| crate::downloads::allowed(&self.url, &u)) {
                    self.pending_keep.push((u, name.to_string()));
                    return;
                }
                let bare = |u: &Url| u.as_str().split('#').next().unwrap_or("").to_string();
                if u.fragment().is_some() && bare(&u) == bare(&self.url) {
                    // Another part of this document.
                    self.url = u;
                    self.url_changed = true;
                    self.dom.ui.target = self.target();
                    self.stale();
                    self.sync(net, fonts);
                    self.pending_scroll = Some(self.fragment_scroll(self.view.2));
                } else {
                    self.pending_nav = Some((u, None));
                }
            }
            Action::Submit(f, b) => self.submit(net, fonts, f, Some(b)),
            Action::Reset(f) => {
                forms::reset(&mut self.dom, f);
                self.stale();
            }
            Action::Toggle(d) => {
                if let NodeData::Element(e) = &mut self.dom.nodes[d].data {
                    match e.attrs.iter().position(|a| a.0 == "open") {
                        Some(i) => drop(e.attrs.remove(i)),
                        None => e.attrs.push(("open".into(), String::new())),
                    }
                }
                self.stale();
            }
            Action::Control(c) => self.click(net, fonts, c, at, clicks),
        }
    }

    /// Set a checkbox or radio button, clearing the others of its group.
    fn check(&mut self, n: NodeId, on: bool) {
        let group = |dom: &Dom, k: NodeId| {
            let e = dom.element(k)?;
            (e.tag == "input" && forms::input_type(e) == "radio").then(|| (e.attr("name").unwrap_or("").to_string(), forms::owner(dom, k)))
        };
        let mut changed = vec![n];
        if let Some(g) = group(&self.dom, n).filter(|g| on && !g.0.is_empty()) {
            changed.extend(self.dom.descendants(Dom::ROOT).into_iter().filter(|&k| k != n && group(&self.dom, k).as_ref() == Some(&g)));
        }
        for &k in &changed {
            if let NodeData::Element(e) = &mut self.dom.nodes[k].data {
                e.checked = Some(k == n && on);
            }
        }
        self.value_changed(&changed);
    }

    /// Send a form without the help of scripts.
    fn submit(&mut self, net: &mut Net, fonts: &mut Fonts, form: NodeId, by: Option<NodeId>) {
        let has = |n: Option<NodeId>, a: &str| n.and_then(|n| self.dom.element(n)).is_some_and(|e| e.attr(a).is_some());
        if !has(Some(form), "novalidate") && !has(by, "formnovalidate") {
            let bad = forms::controls(&self.dom, form).into_iter().find(|&c| forms::validity(&self.dom, c).unwrap_or(0) != 0);
            if let Some(c) = bad {
                self.focus(net, fonts, Some(c), true);
                self.show(net, fonts, c);
                return;
            }
        }
        if let Some(r) = forms::submission(&self.dom, form, by, &self.base) {
            self.pending_nav = Some(r);
        }
    }

    /// Everything about the page's look may have changed.
    fn stale(&mut self) {
        self.unstyle();
        self.root = None;
        self.repaint = true;
    }

    /// The contents of these controls changed.
    fn value_changed(&mut self, nodes: &[NodeId]) {
        let mut all = Vec::new();
        for &n in nodes {
            let mut cur = Some(n);
            while let Some(k) = cur {
                all.push(k);
                cur = self.dom.up(k);
            }
        }
        all.sort_unstable();
        all.dedup();
        self.restyle_states(&all);
        self.root = None;
        self.repaint = true;
    }

    /// Move the focus.
    pub fn focus(&mut self, net: &mut Net, fonts: &mut Fonts, to: Option<NodeId>, ring: bool) {
        let from = self.dom.ui.focus;
        if from == to {
            self.set_ui(|ui| ui.ring |= ring);
            return;
        }
        self.input.popup = None;
        if to.is_some() {
            crate::apart::unfocus();
        }
        if let Some(f) = self.field() {
            self.commit(net, fonts, f);
        }
        if self.is_live() {
            self.dom.ui.ring = ring;
            self.send(net, fonts, "focus", to, (0.0, 0.0), "");
        } else {
            let len = to.map_or(0, |n| forms::raw(&self.dom, n).chars().count());
            self.set_ui(|ui| {
                (ui.focus, ui.ring, ui.caret, ui.anchor, ui.scroll) = (to, ring, len, len, (0.0, 0.0));
            });
        }
        self.input.undo.clear();
        self.input.redo.clear();
        self.input.last_edit = "";
        self.input.before = self.field().map(|f| forms::raw(&self.dom, f)).unwrap_or_default();
        if let (true, Some(f)) = (ring, self.field()) {
            // Reached by keyboard, a one-line field is selected whole.
            if self.dom.tag(f) == "input" {
                self.set_ui(|ui| ui.anchor = 0);
            }
        }
    }

    /// Tell scripts that a field's contents were changed, once the user is done with it.
    fn commit(&mut self, net: &mut Net, fonts: &mut Fonts, f: NodeId) {
        let now = forms::raw(&self.dom, f);
        if now != self.input.before {
            self.input.before = now;
            self.send(net, fonts, "change", Some(f), (0.0, 0.0), "");
        }
    }

    /// Scroll so that an element can be seen.
    fn show(&mut self, net: &mut Net, fonts: &mut Fonts, n: NodeId) {
        self.sync(net, fonts);
        let (scroll, _, vh) = self.view;
        let Some([r, _]) = self.root.as_ref().and_then(|b| layout::rect_of(b, &self.dom, n)) else { return };
        if r.1 < scroll {
            self.pending_scroll = Some((r.1 - 20.0).max(0.0));
        } else if r.3 > scroll + vh {
            self.pending_scroll = Some(r.3 - vh + 20.0);
        }
    }

    /// Move the focus to the next thing the Tab key stops at.
    fn tab(&mut self, net: &mut Net, fonts: &mut Fonts, back: bool) {
        self.sync(net, fonts);
        let Some(styles) = &self.styles else { return };
        let seen = |n: NodeId| {
            styles.styles.get(n).and_then(|s| s.as_ref()).is_some_and(|s| s.display != crate::css::Display::None && s.visibility == crate::css::Visibility::Visible)
        };
        let order = |n: NodeId| self.dom.element(n).and_then(|e| e.attr("tabindex")).and_then(|t| t.trim().parse::<i32>().ok()).filter(|i| *i > 0).unwrap_or(i32::MAX);
        let mut stops: Vec<NodeId> = self.dom.descendants(Dom::ROOT).into_iter().filter(|&n| focusable(&self.dom, n) == Some(true) && seen(n)).collect();
        stops.sort_by_key(|&n| order(n));
        if stops.is_empty() {
            return;
        }
        let k = stops.len();
        let next = match stops.iter().position(|&n| Some(n) == self.dom.ui.focus) {
            Some(i) => stops[if back { (i + k - 1) % k } else { (i + 1) % k }],
            None => stops[if back { k - 1 } else { 0 }],
        };
        self.focus(net, fonts, Some(next), true);
        self.show(net, fonts, next);
    }

    /// Replace characters `from..to` of a field with `text`.
    fn edit(&mut self, net: &mut Net, fonts: &mut Fonts, f: NodeId, from: usize, to: usize, text: &str, how: &'static str) {
        let data = if how.starts_with("insert") { text } else { "" };
        if !self.writable(f) || !self.send(net, fonts, "beforeinput", Some(f), (0.0, 0.0), &format!("{how}:{data}")) {
            return;
        }
        let old: Vec<char> = forms::raw(&self.dom, f).chars().collect();
        let (from, to) = (from.min(old.len()), to.min(old.len()));
        let one_line = self.dom.tag(f) == "input";
        let mut add: Vec<char> = text.replace("\r\n", "\n").replace('\r', "\n").chars().filter(|c| !(one_line && *c == '\n')).collect();
        if let Some(max) = self.dom.element(f).and_then(|e| e.attr("maxlength")).and_then(|m| m.trim().parse::<usize>().ok()) {
            add.truncate(max.saturating_sub(old.len() - (to - from)));
        }
        if add.is_empty() && from == to {
            return;
        }
        if self.input.last_edit != how || how != "insertText" || from != to {
            self.input.undo.push((old.iter().collect(), self.dom.ui.caret));
        }
        self.input.redo.clear();
        self.input.last_edit = how;
        let caret = from + add.len();
        let new: String = old[..from].iter().chain(&add).chain(&old[to..]).collect();
        self.put(net, fonts, f, new, caret, &format!("{how}:{data}"));
    }

    fn put(&mut self, net: &mut Net, fonts: &mut Fonts, f: NodeId, value: String, caret: usize, how: &str) {
        self.dom.values.insert(f, value);
        (self.dom.ui.caret, self.dom.ui.anchor) = (caret, caret);
        self.value_changed(&[f]);
        self.send(net, fonts, "input", Some(f), (0.0, 0.0), how);
    }

    /// Set a control to a value the keyboard or a list gave it.
    fn assign(&mut self, net: &mut Net, fonts: &mut Fonts, n: NodeId, value: String) {
        if forms::value(&self.dom, n) != value {
            self.dom.values.insert(n, value);
            self.value_changed(&[n]);
            self.send(net, fonts, "input", Some(n), (0.0, 0.0), "");
            self.send(net, fonts, "change", Some(n), (0.0, 0.0), "");
        }
    }

    /// A key went down or up. Answers whether the page made use of it.
    pub fn key(&mut self, net: &mut Net, fonts: &mut Fonts, name: &str, text: &str, mods: u32, down: bool) -> bool {
        self.input.mods = mods;
        if self.input.popup.is_none() && self.far_key(name, text, mods, down) {
            return true;
        }
        if let (true, Some(p)) = (down, &mut self.input.popup) {
            self.repaint = true;
            let step = |p: &Popup, back: bool| {
                let on = |i: &usize| p.items[*i].2;
                let at = p.at.map_or(-1, |a| a as isize);
                if back { (0..at.max(0) as usize).rev().find(on) } else { ((at + 1) as usize..p.items.len()).find(on) }
            };
            match name {
                "ArrowDown" | "ArrowUp" => {
                    p.at = step(p, name == "ArrowUp").or(p.at);
                    if let Some(a) = p.at {
                        p.first = p.first.min(a).max((a + 1).saturating_sub(p.rows));
                    }
                }
                "Enter" | " " | "Tab" => {
                    let (s, o) = (p.select, p.at.and_then(|i| p.items[i].1));
                    self.input.popup = None;
                    self.choose(net, fonts, s, o);
                }
                "Escape" => self.input.popup = None,
                _ => {
                    // Typing goes to the next option that begins so.
                    let at = p.at.map_or(0, |a| a + 1);
                    let n = p.items.len();
                    let begins = |i: &usize| p.items[*i].2 && !name.is_empty() && p.items[*i].0.to_lowercase().starts_with(&name.to_lowercase());
                    if let Some(i) = (0..n).map(|k| (at + k) % n).find(begins) {
                        p.at = Some(i);
                        p.first = p.first.min(i).max((i + 1).saturating_sub(p.rows));
                    }
                }
            }
            return true;
        }
        if !self.send(net, fonts, if down { "keydown" } else { "keyup" }, None, (0.0, 0.0), name) || !down {
            return true;
        }
        let (shift, ctrl) = (mods & SHIFT != 0, mods & CTRL != 0);
        if name == "Tab" && !ctrl {
            self.tab(net, fonts, shift);
            return true;
        }
        // Outside a text field, Ctrl+C copies what is picked out of the page and Ctrl+A picks all of it.
        if let (true, None, Some(what)) = (ctrl, self.field(), Edit::of(name)) {
            if self.command(net, fonts, what) {
                return true;
            }
        }
        let Some(n) = self.dom.ui.focus.filter(|&n| self.dom.element(n).is_some()) else { return false };
        if (name.chars().count() == 1 || name == "Enter") && !ctrl && mods & ALT == 0 && self.is_live() && !self.send(net, fonts, "keypress", None, (0.0, 0.0), name) {
            return true;
        }
        if let Some(f) = self.field() {
            return self.field_key(net, fonts, f, name, text, mods);
        }
        let Some(e) = self.dom.element(n) else { return false };
        let kind = if e.tag == "input" { forms::input_type(e) } else { e.tag.clone() };
        match (kind.as_str(), name) {
            ("a", "Enter") | ("button" | "submit" | "reset" | "image" | "color" | "file" | "summary", "Enter" | " ") | ("checkbox" | "radio", " ") => {
                self.click(net, fonts, n, (0.0, 0.0), 1);
                true
            }
            ("checkbox" | "radio", "Enter") => {
                self.enter(net, fonts, n);
                true
            }
            ("select", " " | "Enter") => {
                self.open_list(net, fonts, n);
                true
            }
            ("select", "ArrowDown" | "ArrowUp" | "Home" | "End") => {
                let able: Vec<NodeId> = forms::options(&self.dom, n).into_iter().filter(|&o| self.dom.element(o).is_some_and(|e| e.attr("disabled").is_none())).collect();
                let at = forms::chosen(&self.dom, n).and_then(|c| able.iter().position(|&o| o == c));
                let last = able.len().saturating_sub(1);
                let to = match name {
                    "Home" => 0,
                    "End" => last,
                    "ArrowUp" => at.unwrap_or(0).saturating_sub(1),
                    _ => at.map_or(0, |a| (a + 1).min(last)),
                };
                self.choose(net, fonts, n, able.get(to).copied());
                true
            }
            ("radio", "ArrowDown" | "ArrowRight" | "ArrowUp" | "ArrowLeft") => {
                let key = |k: NodeId| self.dom.element(k).filter(|e| e.tag == "input" && forms::input_type(e) == "radio").map(|e| (e.attr("name").unwrap_or("").to_string(), forms::owner(&self.dom, k)));
                let mine = key(n);
                let group: Vec<NodeId> = self.dom.descendants(Dom::ROOT).into_iter().filter(|&k| key(k) == mine && !forms::disabled(&self.dom, k)).collect();
                let i = group.iter().position(|&k| k == n).unwrap_or(0);
                let to = group[if matches!(name, "ArrowDown" | "ArrowRight") { (i + 1) % group.len() } else { (i + group.len() - 1) % group.len() }];
                self.focus(net, fonts, Some(to), true);
                self.click(net, fonts, to, (0.0, 0.0), 1);
                true
            }
            ("range", "ArrowDown" | "ArrowRight" | "ArrowUp" | "ArrowLeft" | "Home" | "End") => {
                self.nudge(net, fonts, n, name);
                true
            }
            _ => false,
        }
    }

    /// Step a number or range control.
    fn nudge(&mut self, net: &mut Net, fonts: &mut Fonts, n: NodeId, name: &str) {
        let Some(e) = self.dom.element(n) else { return };
        let range = forms::input_type(e) == "range";
        let attr = |a: &str| e.attr(a).and_then(forms::parse_number);
        let step = attr("step").filter(|s| *s > 0.0).unwrap_or(1.0);
        let now = forms::parse_number(&forms::value(&self.dom, n)).unwrap_or(0.0);
        let (min, max) = (attr("min").or(range.then_some(0.0)), attr("max").or(range.then_some(100.0)));
        let mut to = match name {
            "Home" => min.unwrap_or(now),
            "End" => max.unwrap_or(now),
            "ArrowDown" | "ArrowLeft" => now - step,
            _ => now + step,
        };
        to = max.map_or(to, |m| to.min(m));
        to = min.map_or(to, |m| to.max(m));
        let to = (to * 1e9).round() / 1e9;
        self.assign(net, fonts, n, format!("{to}"));
    }

    /// Enter in a control sends its form, by way of the form's first button.
    fn enter(&mut self, net: &mut Net, fonts: &mut Fonts, n: NodeId) {
        self.commit(net, fonts, n);
        let Some(form) = forms::owner(&self.dom, n) else { return };
        let button = forms::controls(&self.dom, form).into_iter().find(|&c| matches!(activation(&self.dom, c), Action::Submit(..)) || (self.dom.tag(c) == "button" && forms::disabled(&self.dom, c)));
        match button {
            Some(b) => self.click(net, fonts, b, (0.0, 0.0), 1),
            None if self.is_live() => {
                // `submitForm` in dom.js.
                self.send(net, fonts, "submit", Some(form), (0.0, 0.0), "");
            }
            None => self.submit(net, fonts, form, None),
        }
    }

    /// A key pressed in a text field.
    fn field_key(&mut self, net: &mut Net, fonts: &mut Fonts, f: NodeId, name: &str, text: &str, mods: u32) -> bool {
        let (shift, ctrl, alt) = (mods & SHIFT != 0, mods & CTRL != 0, mods & ALT != 0);
        let raw = forms::raw(&self.dom, f);
        let chars: Vec<char> = raw.chars().collect();
        let len = chars.len();
        let (caret, anchor) = (self.dom.ui.caret.min(len), self.dom.ui.anchor.min(len));
        let (lo, hi) = (caret.min(anchor), caret.max(anchor));
        let area = self.dom.tag(f) == "textarea";
        let line_start = |at: usize| chars[..at].iter().rposition(|c| *c == '\n').map_or(0, |i| i + 1);
        let line_end = |at: usize| chars[at..].iter().position(|c| *c == '\n').map_or(len, |i| at + i);
        if !ctrl || name.len() > 1 {
            let mut to = None;
            match name {
                "ArrowLeft" if lo != hi && !shift => to = Some(lo),
                "ArrowRight" if lo != hi && !shift => to = Some(hi),
                "ArrowLeft" if ctrl => to = Some(word(&chars, caret, true)),
                "ArrowRight" if ctrl => to = Some(word(&chars, caret, false)),
                "ArrowLeft" => to = Some(caret.saturating_sub(1)),
                "ArrowRight" => to = Some((caret + 1).min(len)),
                "Home" => to = Some(if ctrl { 0 } else { line_start(caret) }),
                "End" => to = Some(if ctrl { len } else { line_end(caret) }),
                "ArrowUp" | "ArrowDown" if area => {
                    self.sync(net, fonts);
                    let down = name == "ArrowDown";
                    let next = self.root.as_mut().and_then(|r| layout::caret_line(r, f, &raw, caret, down, fonts));
                    to = Some(next.unwrap_or(if down { len } else { 0 }));
                }
                "ArrowUp" | "ArrowDown" if self.dom.element(f).is_some_and(|e| forms::input_type(e) == "number") && self.writable(f) => {
                    self.nudge(net, fonts, f, name);
                    let end = forms::raw(&self.dom, f).chars().count();
                    to = Some(end);
                }
                _ => {}
            }
            if let Some(to) = to {
                self.input.last_edit = "";
                self.set_ui(|ui| {
                    ui.caret = to;
                    if !shift {
                        ui.anchor = to;
                    }
                });
                return true;
            }
        }
        match name.to_lowercase().as_str() {
            "backspace" | "delete" => {
                let back = name == "Backspace";
                let (from, to) = match (lo != hi, back, ctrl) {
                    (true, ..) => (lo, hi),
                    (_, true, true) => (word(&chars, caret, true), caret),
                    (_, true, false) => (caret.saturating_sub(1), caret),
                    (_, false, true) => (caret, word(&chars, caret, false)),
                    (_, false, false) => (caret, (caret + 1).min(len)),
                };
                if from != to {
                    self.edit(net, fonts, f, from, to, "", if back { "deleteContentBackward" } else { "deleteContentForward" });
                }
                true
            }
            "enter" if area => {
                self.edit(net, fonts, f, lo, hi, "\n", "insertLineBreak");
                true
            }
            "enter" => {
                self.enter(net, fonts, f);
                true
            }
            k @ ("a" | "c" | "x" | "v") if ctrl => {
                if let Some(what) = Edit::of(k) {
                    self.command(net, fonts, what);
                }
                true
            }
            k @ ("z" | "y") if ctrl => {
                let undo = k == "z" && !shift;
                let from = if undo { self.input.undo.pop() } else { self.input.redo.pop() };
                if let Some((value, at)) = from {
                    let other = if undo { &mut self.input.redo } else { &mut self.input.undo };
                    other.push((raw, caret));
                    self.input.last_edit = "";
                    self.put(net, fonts, f, value, at, if undo { "historyUndo:" } else { "historyRedo:" });
                }
                true
            }
            _ => {
                let typed: String = text.chars().filter(|c| !c.is_control()).collect();
                if ctrl || alt || typed.is_empty() {
                    return false;
                }
                self.edit(net, fonts, f, lo, hi, &typed, "insertText");
                true
            }
        }
    }

    /// Cut, copy, paste or select all, in the focused text field or else in the text of the page:
    /// what the keys for them and the Edit menu both do. Answers whether there was anything to do it to.
    pub fn command(&mut self, net: &mut Net, fonts: &mut Fonts, what: Edit) -> bool {
        if let Some(f) = self.field() {
            let chars: Vec<char> = forms::raw(&self.dom, f).chars().collect();
            let len = chars.len();
            let (caret, anchor) = (self.dom.ui.caret.min(len), self.dom.ui.anchor.min(len));
            let (lo, hi) = (caret.min(anchor), caret.max(anchor));
            let secret = self.dom.element(f).is_some_and(|e| e.tag == "input" && forms::input_type(e) == "password");
            match what {
                Edit::SelectAll => self.set_ui(|ui| (ui.anchor, ui.caret) = (0, len)),
                Edit::Cut | Edit::Copy => {
                    if lo != hi && !secret {
                        let cut: String = chars[lo..hi].iter().collect();
                        copy(&mut self.input.clip, &cut);
                        if what == Edit::Cut {
                            self.edit(net, fonts, f, lo, hi, "", "deleteByCut");
                        }
                    }
                }
                Edit::Paste => {
                    let t = paste(&self.input.clip);
                    self.edit(net, fonts, f, lo, hi, &t, "insertFromPaste");
                }
            }
            return true;
        }
        let Some(root) = &self.root else { return false };
        match (what, self.picked) {
            (Edit::Copy, Some((a, b))) => {
                copy(&mut self.input.clip, &layout::picked_text(root, a, b));
                true
            }
            (Edit::SelectAll, _) => {
                let all = layout::text_len(root);
                self.picked = (all > 0).then_some((0, all));
                self.repaint = true;
                true
            }
            _ => false,
        }
    }

    /// What the Edit menu can act on just now.
    pub fn editable(&self) -> Editable {
        match self.field() {
            Some(f) => Editable { field: self.writable(f), picked: self.dom.ui.caret != self.dom.ui.anchor },
            None => Editable { field: false, picked: self.picked.is_some() },
        }
    }

    /// The other button went down at a place: what is there, for the menu that opens. A text
    /// field pressed so takes the focus, so that Paste has somewhere to go.
    pub fn spot(&mut self, net: &mut Net, fonts: &mut Fonts, x: f32, y: f32) -> Spot {
        self.sync(net, fonts);
        let node = self.at(x, y);
        let mut cur = node;
        while let Some(n) = cur {
            if self.dom.element(n).is_some_and(forms::is_text_field) {
                if self.dom.ui.focus != Some(n) && !forms::disabled(&self.dom, n) {
                    self.focus(net, fonts, Some(n), false);
                }
                break;
            }
            cur = self.dom.up(n);
        }
        let link = node.filter(|&n| n < self.dom.nodes.len()).and_then(|n| self.link_of(n));
        Spot { link, editable: self.editable() }
    }

    /// Show the list of a `<select>`.
    fn open_list(&mut self, net: &mut Net, fonts: &mut Fonts, select: NodeId) {
        self.sync(net, fonts);
        let Some([r, _]) = self.root.as_ref().and_then(|b| layout::rect_of(b, &self.dom, select)) else { return };
        let mut items = Vec::new();
        for n in self.dom.descendants(select) {
            let Some(e) = self.dom.element(n) else { continue };
            let group = self.dom.nodes[n].parent.filter(|&p| self.dom.tag(p) == "optgroup");
            let off = e.attr("disabled").is_some() || group.is_some_and(|g| self.dom.element(g).is_some_and(|g| g.attr("disabled").is_some()));
            match e.tag.as_str() {
                "optgroup" => items.push((e.attr("label").unwrap_or("").to_string(), None, false)),
                "option" if e.attr("hidden").is_none() => {
                    let text = e.attr("label").map(str::to_string).unwrap_or_else(|| self.dom.text_content(n).split_whitespace().collect::<Vec<_>>().join(" "));
                    items.push((if group.is_some() { format!("    {text}") } else { text }, Some(n), !off));
                }
                _ => {}
            }
        }
        if items.is_empty() {
            return;
        }
        let (scroll, vw, vh) = self.view;
        let h = 24.0;
        let font = fonts.resolve(&["sans-serif".to_string()], 400, false);
        let wide = items.iter().map(|i| fonts.measure(font, 13.0, &i.0)).fold(0.0, f32::max) + 24.0;
        let (below, above) = (scroll + vh - r.3, r.1 - scroll);
        let up = below < (items.len() as f32 * h).min(200.0) && above > below;
        let rows = items.len().min((if up { above } else { below } / h).floor().clamp(1.0, 20.0) as usize);
        let w = wide.max(r.2 - r.0).min(vw);
        let x = r.0.min(vw - w).max(0.0);
        let y = if up { r.1 - rows as f32 * h - 2.0 } else { r.3 + 2.0 };
        let chosen = forms::chosen(&self.dom, select);
        let at = items.iter().position(|i| i.1.is_some() && i.1 == chosen);
        let first = at.map_or(0, |a| (a + 1).saturating_sub(rows));
        self.input.popup = Some(Popup { select, items, at, rect: (x, y, w, h), first, rows });
        self.repaint = true;
    }

    fn choose(&mut self, net: &mut Net, fonts: &mut Fonts, select: NodeId, option: Option<NodeId>) {
        let Some(o) = option.filter(|&o| Some(o) != forms::chosen(&self.dom, select)) else { return };
        forms::select(&mut self.dom, o, true);
        self.value_changed(&[select]);
        self.send(net, fonts, "input", Some(select), (0.0, 0.0), "");
        self.send(net, fonts, "change", Some(select), (0.0, 0.0), "");
    }

    /// The wheel turned over a place: scroll the open list, or tell the page's scripts.
    /// Answers whether that used it up, so that the window must not scroll.
    pub fn wheel(&mut self, net: &mut Net, fonts: &mut Fonts, x: f32, y: f32, dy: f32) -> bool {
        if let Some(p) = &mut self.input.popup {
            let most = p.items.len() - p.rows;
            p.first = if dy > 0.0 { (p.first + 3).min(most) } else { p.first.saturating_sub(3) };
            self.repaint = true;
            return true;
        }
        self.sync(net, fonts);
        if self.far_wheel(x, y, dy) {
            return true;
        }
        let node = self.at(x, y);
        !self.send(net, fonts, "wheel", node, (x, y), &dy.to_string())
    }

    /// Draw the open list over the page.
    pub(crate) fn paint_popup(&self, canvas: &mut Canvas, fonts: &mut Fonts, oy: f32) {
        let Some(p) = &self.input.popup else { return };
        let (x, y, w, h) = p.rect;
        let (y, total) = (y + oy, p.rows as f32 * h);
        for i in 0..6 {
            let k = i as f32;
            canvas.fill_rect(x - k, y - k + 3.0, x + w + k, y + total + k + 3.0, Color { r: 0, g: 0, b: 0, a: 10 });
        }
        canvas.fill_rect(x - 1.0, y - 1.0, x + w + 1.0, y + total + 1.0, Color::rgb(190, 194, 200));
        canvas.fill_rect(x, y, x + w, y + total, Color::WHITE);
        let (plain, bold) = (fonts.resolve(&["sans-serif".to_string()], 400, false), fonts.resolve(&["sans-serif".to_string()], 700, false));
        for (row, i) in (p.first..(p.first + p.rows).min(p.items.len())).enumerate() {
            let (label, option, able) = &p.items[i];
            let top = y + row as f32 * h;
            let mut ink = if *able { Color::rgb(32, 33, 36) } else { Color::rgb(150, 154, 160) };
            if p.at == Some(i) {
                canvas.fill_rect(x, top, x + w, top + h, Color::rgb(26, 115, 232));
                ink = Color::WHITE;
            }
            if option.is_none() {
                ink = Color::rgb(80, 84, 90);
            }
            canvas.text(fonts, if option.is_none() { bold } else { plain }, 13.0, x + 8.0, top + 16.5, label, ink, 0.0);
        }
        if p.rows < p.items.len() {
            let n = p.items.len() as f32;
            let (a, b) = (p.first as f32 / n, (p.first + p.rows) as f32 / n);
            canvas.fill_rect(x + w - 6.0, y + a * total, x + w - 2.0, y + b * total, Color::rgb(170, 174, 180));
        }
    }
}
