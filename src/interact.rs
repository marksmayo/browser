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

pub mod aside;
pub(crate) mod compose;
#[cfg(test)]
mod compose_tests;
pub use aside::Spot;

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
            // A link that is being edited goes nowhere.
            "a" | "area" if e.attr("href").is_some() => return if crate::editing::mode(dom, n).is_none() { Action::Link(n) } else { Action::None },
            "a" if e.attr("xlink:href").is_some() && crate::svg::is_svg(e) => return Action::Link(n),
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
        Some(id) => dom.descendants(dom.top(label)).into_iter().find(|&n| dom.element(n).is_some_and(|e| e.id.as_deref() == Some(id))).filter(control),
        None => dom.descendants(label).into_iter().find(control),
    }
}

/// Can the element take the focus? `Some(true)` if the Tab key stops there too.
pub(crate) fn focusable(dom: &Dom, n: NodeId) -> Option<bool> {
    let e = dom.element(n)?;
    if let Some(i) = e.attr("tabindex").and_then(|t| t.trim().parse::<i32>().ok()) {
        return (!forms::disabled(dom, n)).then_some(i >= 0);
    }
    let own = match e.tag.as_str() {
        "a" | "area" => e.attr("href").is_some() && crate::editing::mode(dom, n).is_none(),
        "input" => forms::input_type(e) != "hidden" && !forms::disabled(dom, n),
        "button" | "select" | "textarea" => !forms::disabled(dom, n),
        "summary" => true,
        "iframe" => true,
        _ => crate::editing::is_host(dom, n),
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
    pub(crate) rect: (f32, f32, f32, f32),
    /// Rows scrolled past, and rows shown.
    first: usize,
    pub(crate) rows: usize,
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
    /// Dragging selects in the page, from here.
    pub(crate) picking: Option<crate::picking::Grab>,
    /// The button went down in what is selected.
    pub(crate) within: bool,
    /// The other button went down here.
    other: Option<NodeId>,
    /// What a menu was last opened at.
    place: aside::Place,
    /// What of the spelling is looked at.
    pub(crate) slips: crate::spell::Slips,
    /// The slider being moved, and its value before.
    sliding: Option<(NodeId, String)>,
    /// What was in the field when it got the focus.
    before: String,
    /// Where a press in what is selected puts the caret, if what is there is edited.
    pub(crate) spot: Option<crate::select::Point>,
    /// The caret in what is edited in a frame, and what that was worked out from.
    #[allow(clippy::type_complexity)]
    pub(crate) held: Option<(((*const layout::LBox, u32, u64), crate::select::Range), crate::stops::Held)>,
    /// Where the caret was put by going up or down, and how far along the line it is to be.
    pub(crate) goal: Option<(crate::select::Point, f32)>,
    /// The option last pressed in a list with several rows: a press with Shift takes all from there.
    picked_option: Option<NodeId>,
    /// The handle of a box's bar that the pointer holds.
    bar: Option<Held>,
    /// The same of the bar of a frame.
    pub(crate) frame_bar: Option<crate::frames::hands::Held>,
    corner: Option<Corner>,
    /// The open picker of a field, and the bubble that says what is wrong with one.
    pub(crate) picker: Option<crate::pickers::Picker>,
    pub(crate) bubble: Option<crate::pickers::Bubble>,
    /// What was typed so far into the part of a date that is in hand.
    pub(crate) typing: String,
    /// What an input method is putting together; and it was ended by something else, which the window is to hear.
    pub(crate) composing: Option<compose::Composing>,
    /// The element that is edited, if it does so there.
    pub(crate) rich: Option<NodeId>,
    pub(crate) composed: bool,
    /// Used instead of the system's clipboard when there is none.
    pub clip: String,
}

/// The handle of a bar: whose it is, whether it goes up and down, how far the box was scrolled when
/// it was taken hold of, and where the pointer was.
#[derive(Clone, Copy)]
struct Held {
    node: NodeId,
    down: bool,
    at: f32,
    from: f32,
}

/// The corner of a box that is made larger or smaller: where the pointer was when it was taken hold
/// of, and how large the box was.
#[derive(Clone, Copy)]
struct Corner {
    node: NodeId,
    from: (f32, f32),
    size: (f32, f32),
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

pub(crate) fn copy(clip: &mut String, text: &str) {
    *clip = text.to_string();
    crate::clip::write(crate::clip::Clip { text: Some(text.to_string()), ..Default::default() });
}

pub(crate) fn paste(clip: &str) -> String {
    crate::clip::taken().map_or_else(|| clip.to_string(), |c| c.text.unwrap_or_default())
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
    pub(crate) fn field(&self) -> Option<NodeId> {
        self.dom.ui.focus.filter(|&n| self.dom.element(n).is_some_and(forms::is_text_field))
    }

    pub(crate) fn writable(&self, n: NodeId) -> bool {
        self.dom.element(n).is_some_and(|e| e.attr("readonly").is_none()) && !forms::disabled(&self.dom, n)
    }

    /// Change what the user is pointing at or typing into, and restyle what that affects.
    pub(crate) fn set_ui(&mut self, f: impl FnOnce(&mut crate::dom::Ui)) {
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
        if old.focus != new.focus {
            crate::apart::focus_on(new.focus);
        }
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
    pub(crate) fn send(&mut self, net: &mut Net, fonts: &mut Fonts, kind: &str, node: Option<NodeId>, at: (f32, f32), detail: &str) -> bool {
        let (_, vw, vh) = self.view;
        if let Some(n) = node.filter(|_| matches!(kind, "click" | "mousedown" | "mouseup")) {
            crate::smil::happened(&mut self.dom, n, kind);
        }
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
        if let Some(shape) = self.picker_move(net, fonts, x, y) {
            return (None, shape);
        }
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
        if self.drag_corner(x, y) {
            return (None, Cursor::NwseResize);
        }
        if self.drag_frame_bar(net, fonts, y) || self.drag_bar(net, fonts, x, y) {
            return (None, Cursor::Default);
        }
        let node = self.at(x, y);
        let down = self.input.pressed.is_some();
        if self.dom.ui.hover != node {
            for (n, kind) in [(self.dom.ui.hover, "mouseout"), (node, "mouseover")] {
                if let Some(n) = n.filter(|&n| n < self.dom.nodes.len()) {
                    crate::smil::happened(&mut self.dom, n, kind);
                }
            }
        }
        self.set_ui(|ui| ui.hover = node);
        if let (true, Some(f)) = (self.input.dragging, self.field()) {
            self.sync(net, fonts);
            let text = self.shown(f);
            if let Some(at) = self.caret_near(f, &text, x, y, fonts) {
                let old = self.caret();
                self.set_ui(|ui| ui.caret = at);
                self.tell_caret(net, fonts, old);
            }
        }
        if let Some((n, _)) = self.input.sliding {
            self.slide(net, fonts, n, x);
        }
        if self.is_live() {
            self.send(net, fonts, "mousemove", node, (x, y), if down { "down" } else { "" });
        }
        if down {
            self.pick_drag(net, fonts, x, y);
        }
        self.sync(net, fonts);
        let node = node.filter(|&n| n < self.dom.nodes.len());
        let link = node.and_then(|n| self.link_of(n));
        let over_text = node.is_some_and(|n| self.dom.element(n).is_none());
        let shape = node.and_then(|n| self.element_of(n)).and_then(|n| self.styles.as_ref()?.styles.get(n)?.as_ref().map(|s| s.cursor)).unwrap_or(Cursor::Auto);
        let shape = match shape {
            _ if self.corner_at(x, y).is_some() => Cursor::NwseResize,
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
    pub(crate) fn shown(&self, n: NodeId) -> String {
        let raw = forms::raw(&self.dom, n);
        let secret = self.dom.element(n).is_some_and(|e| e.tag == "input" && forms::input_type(e) == "password");
        if secret { "\u{2022}".repeat(raw.chars().count()) } else { raw }
    }

    /// The nearest thing that takes the focus when a node is pressed.
    fn takes_focus(&self, node: Option<NodeId>) -> Option<NodeId> {
        let mut goal = node;
        while let Some(n) = goal {
            if focusable(&self.dom, n).is_some() {
                break;
            }
            if self.dom.tag(n) == "label" {
                return labelled(&self.dom, n);
            }
            goal = self.dom.up(n);
        }
        goal
    }

    pub fn pointer_down(&mut self, net: &mut Net, fonts: &mut Fonts, x: f32, y: f32, clicks: u32) {
        self.sync(net, fonts);
        if self.picker_press(net, fonts, x, y) {
            return;
        }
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
        if self.press_corner(x, y) || self.press_bar(net, fonts, x, y) || self.press_frame_bar(net, fonts, x, y) {
            return;
        }
        let node = self.at(x, y);
        self.input.pressed = node.and_then(|n| self.element_of(n));
        self.set_ui(|ui| (ui.hover, ui.active) = (node, node));
        if !self.send(net, fonts, "mousedown", node, (x, y), &clicks.to_string()) {
            return;
        }
        // The focus goes to the nearest thing that takes it.
        let goal = self.takes_focus(node);
        self.focus_in(net, fonts, goal, false, node.map_or(Dom::ROOT, |n| self.dom.top(n)));
        // A press on the page itself starts picking out its text: twice for a word, three times for all of a box.
        if goal.is_none_or(|g| !matches!(self.dom.tag(g), "input" | "textarea" | "select" | "button")) {
            self.end_composing(net, fonts);
            self.sync(net, fonts);
            self.pick_press(net, fonts, x, y, clicks);
        }
        let Some(n) = goal.filter(|_| self.dom.ui.focus == goal) else { return };
        if self.dated() == Some(n) && self.dom.holds(n, node) {
            self.press_part(net, fonts, n, x, y);
            return;
        }
        if self.field() == Some(n) && self.dom.holds(n, node) {
            self.end_composing(net, fonts);
            self.sync(net, fonts);
            let text = self.shown(n);
            if let Some(at) = self.caret_near(n, &text, x, y, fonts) {
                let chars: Vec<char> = text.chars().collect();
                let extend = self.input.mods & SHIFT != 0;
                let old = self.caret();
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
                self.tell_caret(net, fonts, old);
                if clicks == 1 && self.dom.element(n).is_some_and(|e| e.attr("list").is_some()) {
                    self.suggest(net, fonts, n, true);
                }
            }
        } else if let (Some(node), true) = (node, self.dom.tag(n) == "select" && forms::rows(&self.dom, n).is_some()) {
            if let Some(o) = self.dom.closest(node, "option").filter(|&o| !forms::disabled(&self.dom, n) && self.able(o)) {
                self.pick(net, fonts, n, o);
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
        let doc = self.dom.top(n);
        let (Some((root, _)), Some((x, _))) = (self.laid(doc), self.within(doc, x, 0.0)) else { return };
        let Some(b) = layout::box_of(root, n) else { return };
        let r = (b.h / 2.0).min(8.0);
        let part = ((x - b.x - r) / (b.w - 2.0 * r).max(1.0)).clamp(0.0, 1.0) as f64;
        let (min, max) = forms::ends(&self.dom, n);
        let Some(e) = self.dom.element(n) else { return };
        // Near a mark it goes to the mark.
        let near = forms::marks(&self.dom, n).into_iter().map(f64::from).find(|m| (m - part).abs() * ((b.w - 2.0 * r) as f64) < 5.0);
        let to = forms::sanitize(e, &format!("{}", min + (max - min).max(0.0) * near.unwrap_or(part)));
        if to != forms::value(&self.dom, n) {
            self.dom.values.insert(n, to);
            self.value_changed(&[n]);
            self.send(net, fonts, "input", Some(n), (0.0, 0.0), "");
        }
    }

    pub fn pointer_up(&mut self, net: &mut Net, fonts: &mut Fonts, x: f32, y: f32, clicks: u32) {
        self.sync(net, fonts);
        if self.picker_release() {
            return;
        }
        if self.far_release(x, y, clicks) {
            return;
        }
        if self.input.bar.take().is_some() || self.input.frame_bar.take().is_some() || self.input.corner.take().is_some() {
            return;
        }
        self.input.dragging = false;
        self.pick_release(net, fonts);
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
            if matches!(kind.as_str(), "color" | "file") {
                self.open_picker(net, fonts, n);
                return;
            }
        }
        match activation(&self.dom, n) {
            Action::None => {}
            Action::Link(a) => {
                let Some(u) = self.link_of(a) else { return };
                if let Some(name) = self.dom.element(a).and_then(|e| e.attr("download")).filter(|_| crate::downloads::allowed(&self.url, &u)) {
                    if crate::sandbox::of(Dom::ROOT).has(crate::sandbox::Flags::DOWNLOADS) {
                        return;
                    }
                    self.pending_keep.push((u, name.to_string()));
                    return;
                }
                let bare = |u: &Url| u.as_str().split('#').next().unwrap_or("").to_string();
                if u.fragment().is_some() && bare(&u) == bare(&self.url) {
                    self.show_part(net, fonts, u);
                } else if !self.far_link(a, &u) {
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
            changed.extend(self.dom.descendants(self.dom.top(n)).into_iter().filter(|&k| k != n && group(&self.dom, k).as_ref() == Some(&g)));
        }
        for &k in &changed {
            if let NodeData::Element(e) = &mut self.dom.nodes[k].data {
                e.checked = Some(k == n && on);
            }
        }
        self.value_changed(&changed);
    }

    /// Another part of this document.
    pub(crate) fn show_part(&mut self, net: &mut Net, fonts: &mut Fonts, url: Url) {
        self.url = url;
        self.url_changed = true;
        self.dom.ui.target = self.target();
        self.stale();
        self.sync(net, fonts);
        self.uncover_fragment(net, fonts);
        self.pending_scroll = Some(self.fragment_scroll(self.view.2));
    }

    /// Send a form without the help of scripts.
    fn submit(&mut self, net: &mut Net, fonts: &mut Fonts, form: NodeId, by: Option<NodeId>) {
        if crate::sandbox::of(Dom::ROOT).has(crate::sandbox::Flags::FORMS) {
            return;
        }
        let has = |n: Option<NodeId>, a: &str| n.and_then(|n| self.dom.element(n)).is_some_and(|e| e.attr(a).is_some());
        if !has(Some(form), "novalidate") && !has(by, "formnovalidate") {
            let bad = forms::controls(&self.dom, form).into_iter().find(|&c| forms::validity(&self.dom, c).unwrap_or(0) != 0);
            if let Some(c) = bad {
                self.focus(net, fonts, Some(c), true);
                self.show(net, fonts, c);
                let text = crate::validity::message(&self.dom, c);
                self.open_bubble(fonts, c, &text);
                return;
            }
        }
        if let Some(r) = forms::submission(&self.dom, form, by, &self.base).filter(|r| !self.far_form(form, by, r)) {
            self.pending_nav = Some(r);
        }
    }

    /// Everything about the page's look may have changed.
    pub(crate) fn stale(&mut self) {
        self.unstyle();
        self.root = None;
        self.repaint = true;
    }

    /// The contents of these controls changed.
    pub(crate) fn value_changed(&mut self, nodes: &[NodeId]) {
        if self.input.bubble.as_ref().is_some_and(|b| nodes.contains(&b.node)) {
            self.input.bubble = None;
        }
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
        self.focus_in(net, fonts, to, ring, to.map_or(Dom::ROOT, |n| self.dom.top(n)));
    }

    /// The same, or if nothing takes it, to the document `home`.
    pub(crate) fn focus_in(&mut self, net: &mut Net, fonts: &mut Fonts, to: Option<NodeId>, ring: bool, home: NodeId) {
        let from = self.dom.ui.focus;
        if from == to && (to.is_some() || self.home() == home) {
            self.set_ui(|ui| ui.ring |= ring);
            return;
        }
        self.end_composing(net, fonts);
        self.input.popup = None;
        self.input.bubble = None;
        self.input.typing.clear();
        self.close_picker(net, fonts);
        if let Some(f) = self.field() {
            self.commit(net, fonts, f);
        }
        if self.is_live() {
            self.dom.ui.ring = ring;
            self.send(net, fonts, "focus", to, (0.0, 0.0), &home.to_string());
        } else {
            // The selection of the document goes to where the field is, as `moveFocus` in dom.js has it.
            if let Some(n) = to.filter(|&n| self.dom.element(n).is_some_and(forms::is_text_field)) {
                if let Some(p) = self.dom.nodes[n].parent {
                    let at = self.dom.nodes[p].children.iter().position(|&c| c == n).unwrap_or(0);
                    self.dom.chosen.set(Dom::ROOT, Some(crate::select::Range::at(crate::select::Point { node: p, at })));
                    self.repaint = true;
                }
            }
            let len = to.map_or(0, |n| forms::raw(&self.dom, n).chars().count());
            self.set_ui(|ui| {
                (ui.focus, ui.ring, ui.caret, ui.anchor, ui.scroll, ui.home) = (to, ring, len, len, (0.0, 0.0), home);
                ui.part = 0;
            });
        }
        self.dom.editing.past.forget();
        self.input.before = self.field().map(|f| forms::raw(&self.dom, f)).unwrap_or_default();
        if let (true, Some(f)) = (ring, self.field()) {
            // Reached by keyboard, a one-line field is selected whole.
            if self.dom.tag(f) == "input" {
                self.set_ui(|ui| ui.anchor = 0);
            }
        }
    }

    /// Tell scripts that a field's contents were changed, once the user is done with it.
    pub(crate) fn commit(&mut self, net: &mut Net, fonts: &mut Fonts, f: NodeId) {
        // What is not typed into said so when it was changed.
        if self.field() != Some(f) {
            return;
        }
        let now = forms::raw(&self.dom, f);
        if now != self.input.before {
            self.input.before = now;
            self.send(net, fonts, "change", Some(f), (0.0, 0.0), "");
        }
    }

    /// Scroll so that an element can be seen.
    pub(crate) fn show(&mut self, net: &mut Net, fonts: &mut Fonts, n: NodeId) {
        self.sync(net, fonts);
        self.uncover(net, fonts, n, false);
        self.sync(net, fonts);
        let (scroll, _, vh) = self.view;
        let doc = self.dom.top(n);
        let Some([r, _]) = self.laid(doc).and_then(|(b, _)| layout::rect_of(b, &self.dom, n)) else { return };
        if doc != Dom::ROOT {
            self.show_in_frames(net, fonts, doc, (r.1, r.3), 20.0);
            return;
        }
        if r.1 < scroll {
            self.pending_scroll = Some((r.1 - 20.0).max(0.0));
        } else if r.3 > scroll + vh {
            self.pending_scroll = Some(r.3 - vh + 20.0);
        }
    }

    /// Replace characters `from..to` of a field with `text`.
    pub(crate) fn edit(&mut self, net: &mut Net, fonts: &mut Fonts, f: NodeId, from: usize, to: usize, text: &str, how: &'static str) {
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
        let was = (old.iter().collect(), self.dom.ui.caret);
        let past = &mut self.dom.editing.past;
        if past.last != how || how != "insertText" || from != to {
            past.keep(was);
        }
        past.go_on(how);
        let caret = from + add.len();
        let new: String = old[..from].iter().chain(&add).chain(&old[to..]).collect();
        self.typed_at(Some(crate::select::Point { node: f, at: caret }));
        self.put(net, fonts, f, new, caret, &format!("{how}:{data}"));
    }

    pub(crate) fn put(&mut self, net: &mut Net, fonts: &mut Fonts, f: NodeId, value: String, caret: usize, how: &str) {
        self.dom.values.insert(f, value);
        self.dom.typed.insert(f);
        (self.dom.ui.caret, self.dom.ui.anchor) = (caret, caret);
        self.value_changed(&[f]);
        self.send(net, fonts, "input", Some(f), (0.0, 0.0), how);
        if self.dom.ui.focus == Some(f) && self.dom.element(f).is_some_and(|e| e.attr("list").is_some()) && !how.starts_with("insertReplacement") {
            self.suggest(net, fonts, f, false);
        }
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
        self.key_in(net, fonts, name, text, mods, down) || (down && self.key_rolls(net, fonts, name))
    }

    fn key_in(&mut self, net: &mut Net, fonts: &mut Fonts, name: &str, text: &str, mods: u32, down: bool) -> bool {
        self.input.mods = mods;
        // While text is put together the plain keys are the input method's, and do nothing here. Others end it.
        let other = down && self.composes() && !matches!(name, "Process" | "Shift" | "Control" | "Alt" | "AltGraph" | "Super" | "CapsLock");
        let plain = mods & (CTRL | ALT) == 0;
        if other && !plain {
            self.end_composing(net, fonts);
        }
        if name == "Process" || other && plain {
            if !self.far_key("Process", "", mods, down) {
                self.send(net, fonts, if down { "keydown" } else { "keyup" }, None, (0.0, 0.0), "Process");
            }
            return true;
        }
        if down && self.picker_key(net, fonts, name, mods) {
            return true;
        }
        if self.input.popup.is_none() && self.far_key(name, text, mods, down) {
            return true;
        }
        // Whatever is done next, the user has seen what is wrong.
        if down && self.input.bubble.is_some() && name == "Escape" {
            self.input.bubble = None;
            self.repaint = true;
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
                    let begins = |i: &usize| p.items[*i].2 && !name.is_empty() && p.items[*i].0.trim_start().to_lowercase().starts_with(&name.to_lowercase());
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
        if let Some(n) = self.dated() {
            let typed = name.chars().count() == 1 && Page::plain(mods);
            if typed && self.is_live() && !self.send(net, fonts, "keypress", None, (0.0, 0.0), name) {
                return true;
            }
            if self.part_key(net, fonts, n, name, mods) {
                return true;
            }
        }
        if let Some(top) = self.editing() {
            if let Some(what) = Edit::of(name).filter(|_| ctrl && mods & ALT == 0) {
                // With Shift, only the text of what is pasted.
                return self.edit_command(net, fonts, what, shift) || self.command(net, fonts, what);
            }
            let typed = (name.chars().count() == 1 || name == "Enter") && Page::plain(mods);
            if typed && self.is_live() && !self.send(net, fonts, "keypress", None, (0.0, 0.0), name) {
                return true;
            }
            return self.edit_key(net, fonts, top, name, text, mods);
        }
        // Outside a text field, Ctrl+C copies what is picked out of the page and Ctrl+A picks all of it.
        if let (true, None, Some(what)) = (ctrl, self.field(), Edit::of(name)) {
            if self.command(net, fonts, what) {
                return true;
            }
        }
        // With Shift, the keys that move a caret move the end of what is selected in the page.
        let own = self.dom.ui.focus.is_some_and(|n| matches!(self.dom.tag(n), "input" | "textarea" | "select"));
        if shift && !own && mods & ALT == 0 && self.pick_key(net, fonts, name, mods) {
            return true;
        }
        let Some(n) = self.dom.ui.focus.filter(|&n| self.dom.element(n).is_some()) else { return false };
        if (name.chars().count() == 1 || name == "Enter") && !ctrl && mods & ALT == 0 && self.is_live() && !self.send(net, fonts, "keypress", None, (0.0, 0.0), name) {
            return true;
        }
        if let Some(f) = self.field() {
            let old = self.caret();
            let used = self.field_key(net, fonts, f, name, text, mods);
            self.tell_caret(net, fonts, old);
            return used;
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
            ("select", " " | "Enter" | "F4") if forms::rows(&self.dom, n).is_none() => {
                self.open_list(net, fonts, n);
                true
            }
            ("select", "ArrowDown" | "ArrowUp" | "Home" | "End") => {
                let able: Vec<NodeId> = forms::options(&self.dom, n).into_iter().filter(|&o| self.able(o)).collect();
                let at = forms::chosen(&self.dom, n).and_then(|c| able.iter().position(|&o| o == c));
                let last = able.len().saturating_sub(1);
                let to = match name {
                    "Home" => 0,
                    "End" => last,
                    "ArrowUp" => at.unwrap_or(0).saturating_sub(1),
                    _ => at.map_or(0, |a| (a + 1).min(last)),
                };
                if let (Some(_), Some(&o)) = (forms::rows(&self.dom, n), able.get(to)) {
                    self.input.mods = 0;
                    self.pick(net, fonts, n, o);
                    self.sync(net, fonts);
                    self.uncover(net, fonts, o, false);
                } else {
                    self.choose(net, fonts, n, able.get(to).copied());
                }
                true
            }
            ("radio", "ArrowDown" | "ArrowRight" | "ArrowUp" | "ArrowLeft") => {
                let key = |k: NodeId| self.dom.element(k).filter(|e| e.tag == "input" && forms::input_type(e) == "radio").map(|e| (e.attr("name").unwrap_or("").to_string(), forms::owner(&self.dom, k)));
                let mine = key(n);
                let group: Vec<NodeId> = self.dom.descendants(self.dom.top(n)).into_iter().filter(|&k| key(k) == mine && !forms::disabled(&self.dom, k)).collect();
                let i = group.iter().position(|&k| k == n).unwrap_or(0);
                let to = group[if matches!(name, "ArrowDown" | "ArrowRight") { (i + 1) % group.len() } else { (i + group.len() - 1) % group.len() }];
                self.focus(net, fonts, Some(to), true);
                self.click(net, fonts, to, (0.0, 0.0), 1);
                true
            }
            ("range", "ArrowDown" | "ArrowRight" | "ArrowUp" | "ArrowLeft" | "Home" | "End" | "PageUp" | "PageDown") => {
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
        // A slider whose steps may be anything is moved by a hundredth of its length.
        let (least, most) = (attr("min").or(range.then_some(0.0)), attr("max").or(range.then_some(100.0)));
        let long = most.unwrap_or(100.0) - least.unwrap_or(0.0);
        let step = crate::dates::step(e).unwrap_or(if range { long / 100.0 } else { 1.0 });
        let now = forms::parse_number(&forms::value(&self.dom, n)).unwrap_or(0.0);
        let base = crate::dates::step_base(e);
        let on = (now - base) / step;
        // From between two steps it goes to the next of them.
        let grid = |k: f64| base + k * step;
        let to = match name {
            "Home" => least.unwrap_or(now),
            "End" => most.unwrap_or(now),
            "PageDown" | "PageUp" => now + (long / 10.0).max(step) * if name == "PageUp" { 1.0 } else { -1.0 },
            "ArrowDown" | "ArrowLeft" => grid((on - 1e-9).ceil() - 1.0),
            _ => grid((on + 1e-9).floor() + 1.0),
        };
        let last = most.map(|m| if range { m } else { grid(((m - base) / step + 1e-9).floor()) });
        let to = last.map_or(to, |m| to.min(m));
        let to = least.map_or(to, |m| to.max(m));
        if range || most.is_none_or(|m| to <= m) {
            self.assign(net, fonts, n, forms::format_number((to * 1e9).round() / 1e9));
        }
    }

    /// Enter in a control sends its form, by way of the form's first button.
    pub(crate) fn enter(&mut self, net: &mut Net, fonts: &mut Fonts, n: NodeId) {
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
        if !ctrl && !shift && self.suggest_key(net, fonts, f, name) {
            return true;
        }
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
                "ArrowLeft" => to = Some(crate::emoji::before(&chars, caret)),
                "ArrowRight" => to = Some(crate::emoji::after(&chars, caret)),
                "Home" => to = Some(if ctrl { 0 } else { line_start(caret) }),
                "End" => to = Some(if ctrl { len } else { line_end(caret) }),
                "ArrowUp" | "ArrowDown" if area => {
                    self.sync(net, fonts);
                    let down = name == "ArrowDown";
                    let next = self.laid_mut(self.dom.top(f)).and_then(|r| layout::caret_line(r, f, &raw, caret, down, fonts));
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
                self.dom.editing.past.last = "";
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
                    (_, true, false) => (crate::emoji::before(&chars, caret), caret),
                    (_, false, true) => (caret, word(&chars, caret, false)),
                    (_, false, false) => (caret, crate::emoji::after(&chars, caret)),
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
                self.field_undo(net, fonts, f, k == "y" || shift);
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

    /// Take back what was done last in a text field, or with `redo` do it again.
    pub(crate) fn field_undo(&mut self, net: &mut Net, fonts: &mut Fonts, f: NodeId, redo: bool) {
        let how = if redo { "historyRedo:" } else { "historyUndo:" };
        if !self.writable(f) || !self.dom.editing.past.has(redo) || !self.send(net, fonts, "beforeinput", Some(f), (0.0, 0.0), how) {
            return;
        }
        let now = (forms::raw(&self.dom, f), self.dom.ui.caret);
        if let Some((value, at)) = self.dom.editing.past.turn(redo, now) {
            self.put(net, fonts, f, value, at, how);
        }
    }

    /// Cut, copy, paste or select all, in the focused text field or else in the text of the page:
    /// what the keys for them and the Edit menu both do. Answers whether there was anything to do it to.
    pub fn command(&mut self, net: &mut Net, fonts: &mut Fonts, what: Edit) -> bool {
        self.end_composing(net, fonts);
        if self.edit_command(net, fonts, what, false) {
            return true;
        }
        let field = self.field();
        match what {
            Edit::SelectAll => {
                let Some(f) = field else {
                    self.pick_all(net, fonts);
                    return true;
                };
                let len = forms::raw(&self.dom, f).chars().count();
                let old = self.caret();
                self.set_ui(|ui| (ui.anchor, ui.caret) = (0, len));
                self.tell_caret(net, fonts, old);
                true
            }
            Edit::Cut | Edit::Copy => {
                // The page hears of it first, and may put something else there.
                crate::clip::offered();
                let go = self.send(net, fonts, if what == Edit::Cut { "cut" } else { "copy" }, field, (0.0, 0.0), "");
                if !go {
                    if let Some(c) = crate::clip::offered() {
                        self.put_clip(c);
                    }
                    return true;
                }
                let Some(f) = self.field() else {
                    let some = what == Edit::Copy && self.range().is_some();
                    if some {
                        let c = self.picked_clip(net, fonts);
                        self.put_clip(c);
                    }
                    return some;
                };
                let chars: Vec<char> = forms::raw(&self.dom, f).chars().collect();
                let (caret, anchor) = (self.dom.ui.caret.min(chars.len()), self.dom.ui.anchor.min(chars.len()));
                let (lo, hi) = (caret.min(anchor), caret.max(anchor));
                let secret = self.dom.element(f).is_some_and(|e| e.tag == "input" && forms::input_type(e) == "password");
                if lo != hi && !secret {
                    self.put_clip(crate::clip::Clip { text: Some(chars[lo..hi].iter().collect()), ..Default::default() });
                    if what == Edit::Cut {
                        self.edit(net, fonts, f, lo, hi, "", "deleteByCut");
                    }
                }
                true
            }
            Edit::Paste => {
                let c = crate::clip::taken().unwrap_or_else(|| self.own_clip());
                let text = c.text.clone().unwrap_or_default();
                crate::clip::pasting(Some(c));
                let go = self.send(net, fonts, "paste", field, (0.0, 0.0), "");
                crate::clip::pasting(None);
                let Some(f) = self.field() else { return !go };
                if go {
                    let len = forms::raw(&self.dom, f).chars().count();
                    let (caret, anchor) = (self.dom.ui.caret.min(len), self.dom.ui.anchor.min(len));
                    self.edit(net, fonts, f, caret.min(anchor), caret.max(anchor), &text, "insertFromPaste");
                }
                true
            }
        }
    }

    /// What was last copied here, for when the system's clipboard cannot be had.
    pub(crate) fn own_clip(&self) -> crate::clip::Clip {
        let all = crate::clip::read();
        if all.text.as_deref() == Some(self.input.clip.as_str()) { all } else { crate::clip::Clip { text: Some(self.input.clip.clone()).filter(|t| !t.is_empty()), ..Default::default() } }
    }

    pub(crate) fn put_clip(&mut self, c: crate::clip::Clip) {
        self.input.clip = c.text.clone().unwrap_or_default();
        crate::clip::write(c);
    }

    /// Where the caret is, and in which field.
    fn caret(&self) -> (Option<NodeId>, usize, usize) {
        (self.field(), self.dom.ui.caret, self.dom.ui.anchor)
    }

    /// Tell scripts if the caret, or what is selected, moved within its field.
    fn tell_caret(&mut self, net: &mut Net, fonts: &mut Fonts, old: (Option<NodeId>, usize, usize)) {
        let now = self.caret();
        if now != old && now.0 == old.0 && now.0.is_some() && self.is_live() {
            self.send(net, fonts, "pick", now.0, (0.0, 0.0), "");
        }
    }

    /// What the Edit menu can act on just now.
    pub fn editable(&self) -> Editable {
        match self.field() {
            Some(f) => Editable { field: self.writable(f), picked: self.dom.ui.caret != self.dom.ui.anchor },
            None => Editable { field: self.editing().is_some(), picked: self.range().is_some() },
        }
    }

    /// Show the list of a `<select>`.
    pub(crate) fn open_list(&mut self, net: &mut Net, fonts: &mut Fonts, select: NodeId) {
        self.sync(net, fonts);
        let Some(r) = self.seen_at(select) else { return };
        let mut items = Vec::new();
        for n in self.dom.descendants(select) {
            let Some(e) = self.dom.element(n) else { continue };
            let group = self.dom.nodes[n].parent.filter(|&p| self.dom.tag(p) == "optgroup");
            let off = e.attr("disabled").is_some() || group.is_some_and(|g| self.dom.element(g).is_some_and(|g| g.attr("disabled").is_some()));
            match e.tag.as_str() {
                "optgroup" => items.push((e.attr("label").unwrap_or("").to_string(), None, false)),
                "option" if e.attr("hidden").is_none() => {
                    let text = crate::forms::label(&self.dom, n);
                    items.push((if group.is_some() { format!("    {text}") } else { text }, Some(n), !off));
                }
                _ => {}
            }
        }
        if items.is_empty() {
            return;
        }
        let room = self.room_around();
        let h = 24.0;
        let font = fonts.resolve(&["sans-serif".to_string()], 400, false);
        let wide = items.iter().map(|i| fonts.measure(font, 13.0, &i.0)).fold(0.0, f32::max) + 24.0;
        let (below, above) = (room.3 - r.3, r.1 - room.1);
        let up = below < (items.len() as f32 * h).min(200.0) && above > below;
        let rows = items.len().min((if up { above } else { below } / h).floor().clamp(1.0, 20.0) as usize);
        let w = wide.max(r.2 - r.0).min(room.2 - room.0);
        let x = r.0.min(room.2 - w).max(room.0);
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

    /// Can this option be chosen: not switched off, by itself or with its group, nor hidden?
    fn able(&self, o: NodeId) -> bool {
        let group = self.dom.nodes[o].parent.filter(|&p| self.dom.tag(p) == "optgroup").and_then(|g| self.dom.element(g));
        self.dom.element(o).is_some_and(|e| e.attr("disabled").is_none() && e.attr("hidden").is_none()) && group.is_none_or(|g| g.attr("disabled").is_none())
    }

    /// An option of a list with several rows was pressed. Where more than one can be chosen, Ctrl adds
    /// or drops one, and Shift takes all from the one before.
    fn pick(&mut self, net: &mut Net, fonts: &mut Fonts, select: NodeId, option: NodeId) {
        let all = forms::options(&self.dom, select);
        let was: Vec<bool> = all.iter().map(|&o| forms::selected(&self.dom, o)).collect();
        let many = self.dom.element(select).is_some_and(|e| e.attr("multiple").is_some());
        let place = |o: NodeId| all.iter().position(|&a| a == o);
        let at = place(option).unwrap_or(0);
        if many && self.input.mods & CTRL != 0 {
            forms::select(&mut self.dom, option, !was[at]);
        } else {
            let from = self.input.picked_option.filter(|_| many && self.input.mods & SHIFT != 0).and_then(place).unwrap_or(at);
            for (i, &o) in all.iter().enumerate() {
                let on = (from.min(at)..=from.max(at)).contains(&i) && (o == option || self.able(o));
                if on || was[i] {
                    forms::select(&mut self.dom, o, on);
                }
            }
        }
        if self.input.mods & SHIFT == 0 {
            self.input.picked_option = Some(option);
        }
        if all.iter().map(|&o| forms::selected(&self.dom, o)).eq(was) {
            return;
        }
        self.value_changed(&[select]);
        self.send(net, fonts, "input", Some(select), (0.0, 0.0), "");
        self.send(net, fonts, "change", Some(select), (0.0, 0.0), "");
    }

    /// The wheel turned over a place: scroll the open list, or tell the page's scripts.
    /// Answers whether that used it up, so that the window must not scroll.
    pub fn wheel(&mut self, net: &mut Net, fonts: &mut Fonts, x: f32, y: f32, dy: f32) -> bool {
        if self.picker_wheel(net, fonts, x, y, dy) {
            return true;
        }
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
        if !self.send(net, fonts, "wheel", node, (x, y), &dy.to_string()) {
            return true;
        }
        let by = if self.input.mods & SHIFT != 0 { (dy, 0.0) } else { (0.0, dy) };
        self.scroll_around_at(net, fonts, x, y, by)
    }

    /// The wheel, or two fingers, went sideways over a place.
    pub fn wheel_across(&mut self, net: &mut Net, fonts: &mut Fonts, x: f32, y: f32, dx: f32) {
        if self.input.popup.is_none() {
            self.scroll_around_at(net, fonts, x, y, (dx, 0.0));
        }
    }

    /// Scroll the innermost box around a place that can go that way.
    fn scroll_around_at(&mut self, net: &mut Net, fonts: &mut Fonts, x: f32, y: f32, by: (f32, f32)) -> bool {
        self.sync(net, fonts);
        let mut cur = self.at(x, y);
        while let Some(n) = cur {
            // Out of a frame, if what it shows goes no further.
            if let Some(&el) = self.dom.frames.get(&n) {
                if self.roll_frame(net, fonts, n, by.1) {
                    return true;
                }
                cur = Some(el);
                continue;
            }
            cur = self.dom.up(n);
            let Some(b) = self.box_in(n) else { continue };
            let (Some(port), able) = (b.port, crate::scroll::by_hand(b)) else { continue };
            let by = (if able.0 { by.0 } else { 0.0 }, if able.1 { by.1 } else { 0.0 });
            if by != (0.0, 0.0) && self.scroll_part(net, fonts, n, (port.at.0 + by.0, port.at.1 + by.1)) {
                return true;
            }
        }
        false
    }

    /// The box of an element, in the page or in a frame of it.
    fn box_in(&self, n: NodeId) -> Option<&layout::LBox> {
        let doc = self.dom.top(n);
        let root = if doc == Dom::ROOT { self.root.as_ref()? } else { &*self.frames.get(self.dom.frames.get(&doc)?)?.root };
        layout::box_of(root, n)
    }

    /// The bar at a place: whose it is, whether it is the one at the side, and whether its handle is there.
    fn bar_at(&self, x: f32, y: f32) -> Option<(NodeId, bool, bool)> {
        let (node, at) = self.find(x, y)?;
        let mut cur = Some(node);
        while let Some(n) = cur {
            if let Some(b) = self.box_in(n) {
                let within = |r: (f32, f32, f32, f32)| at.0 >= r.0 && at.0 < r.2 && at.1 >= r.1 && at.1 < r.3;
                for (i, bar) in crate::scroll::bars(b).into_iter().enumerate() {
                    if let Some((_, handle)) = bar.filter(|b| within(b.0)) {
                        return Some((n, i == 1, within(handle)));
                    }
                }
            }
            cur = self.dom.up(n);
        }
        None
    }

    /// The pointer moved with a corner held: the box gets a size in its own style, as in other browsers.
    fn drag_corner(&mut self, x: f32, y: f32) -> bool {
        let Some(c) = self.input.corner else { return false };
        let Some(st) = self.styles.as_ref().and_then(|s| s.styles.get(c.node)?.clone()) else { return true };
        let way = st.word(crate::css::Prop::Resize).to_string();
        let mut said = self.dom.element(c.node).and_then(|e| e.attr("style")).unwrap_or("").trim().trim_end_matches(';').to_string();
        for (name, on, to) in [("width", matches!(&*way, "both" | "horizontal" | "inline"), c.size.0 + x - c.from.0), ("height", matches!(&*way, "both" | "vertical" | "block"), c.size.1 + y - c.from.1)] {
            if on {
                let keep: Vec<&str> = said.split(';').filter(|d| !d.trim_start().to_ascii_lowercase().split(':').next().is_some_and(|n| n.trim() == name)).collect();
                said = format!("{}{}{name}: {}px", keep.join(";"), if keep.iter().all(|k| k.trim().is_empty()) { "" } else { "; " }, to.max(crate::scroll::GRIP).round());
            }
        }
        if let NodeData::Element(e) = &mut self.dom.nodes[c.node].data {
            match e.attrs.iter_mut().find(|a| a.0 == "style") {
                Some(a) => a.1 = said,
                None => e.attrs.push(("style".into(), said)),
            }
        }
        self.stale();
        true
    }

    /// A press on the corner by which a box is made larger and smaller takes hold of it.
    fn press_corner(&mut self, x: f32, y: f32) -> bool {
        self.input.corner = self.corner_at(x, y);
        self.input.corner.is_some()
    }

    fn corner_at(&mut self, x: f32, y: f32) -> Option<Corner> {
        let (node, at) = self.find(x, y)?;
        let mut cur = Some(node);
        while let Some(n) = cur {
            if let Some(b) = self.box_in(n) {
                if crate::scroll::grip(b).is_some_and(|r| at.0 >= r.0 && at.0 < r.2 && at.1 >= r.1 && at.1 < r.3) {
                    let edges = if b.style.border_box { (b.p[1] + b.p[3] + b.b[1] + b.b[3], b.p[0] + b.p[2] + b.b[0] + b.b[2]) } else { (0.0, 0.0) };
                    return Some(Corner { node: n, from: (x, y), size: (b.w + edges.0, b.h + edges.1) });
                }
            }
            cur = self.dom.up(n);
        }
        None
    }

    /// The handle of a bar is held, and the pointer moved.
    fn drag_bar(&mut self, net: &mut Net, fonts: &mut Fonts, x: f32, y: f32) -> bool {
        let Some(h) = self.input.bar else { return false };
        let Some(b) = self.box_in(h.node) else { return true };
        let mut at = b.port.map_or((0.0, 0.0), |p| p.at);
        let to = crate::scroll::dragged(b, h.down, h.at, if h.down { y } else { x } - h.from);
        if h.down { at.1 = to } else { at.0 = to }
        self.scroll_part(net, fonts, h.node, at);
        true
    }

    /// A press on a bar takes hold of its handle, or goes on by a page.
    fn press_bar(&mut self, net: &mut Net, fonts: &mut Fonts, x: f32, y: f32) -> bool {
        let Some((node, down, handle)) = self.bar_at(x, y) else { return false };
        let Some((port, room, bar)) = self.box_in(node).and_then(|b| Some((b.port?, crate::scroll::room(b), crate::scroll::bars(b)[down as usize]?))) else { return false };
        let (at, from) = if down { (port.at.1, y) } else { (port.at.0, x) };
        if handle {
            self.input.bar = Some(Held { node, down, at, from });
            return true;
        }
        let (_, place) = self.find(x, y).unwrap_or((node, (x, y)));
        let back = if down { place.1 < bar.1 .1 } else { place.0 < bar.1 .0 };
        let page = 0.9 * if back { -1.0 } else { 1.0 };
        let to = if down { (port.at.0, port.at.1 + page * room.1) } else { (port.at.0 + page * room.0, port.at.1) };
        self.scroll_part(net, fonts, node, to);
        true
    }

    /// Draw the open list over the page.
    pub(crate) fn paint_popup(&self, canvas: &mut Canvas, fonts: &mut Fonts, (ox, oy): (f32, f32)) {
        let Some(p) = &self.input.popup else { return };
        let (x, y, w, h) = p.rect;
        let (x, y, total) = (x + ox, y + oy, p.rows as f32 * h);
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

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A page with a pointer and a keyboard. Scripts on it write down what they hear in `heard`.
    pub(crate) struct Hands {
        pub net: Net,
        pub fonts: Fonts,
        pub page: Page,
    }

    const EARS: &str = "<script>var heard = []; for (const kind of ['input', 'change', 'submit', 'click']) addEventListener(kind, e => heard.push(kind + ' ' + (e.target.id || e.target.tagName)), true);</script>";

    impl Hands {
        /// A page whose scripts go on living, and hear of what is done to it.
        pub fn on(html: &str) -> Hands {
            Hands::of(&format!("<!DOCTYPE html><body style='margin:0'>{EARS}{html}"), true)
        }

        /// A page as it is when nothing of it is to run after it is built: what a press does is done without scripts.
        pub fn still(html: &str) -> Hands {
            Hands::of(&format!("<!DOCTYPE html><body style='margin:0'>{html}"), false)
        }

        pub fn of(html: &str, live: bool) -> Hands {
            let (mut net, mut fonts) = (Net::default(), Fonts::new());
            let url = Url::parse("http://site.example/dir/page").unwrap();
            let page = Page::build(&url, html, &mut net, &mut fonts, 800.0, 600.0, live);
            Hands { net, fonts, page }
        }

        pub fn id(&self, id: &str) -> NodeId {
            self.page.dom.descendants(Dom::ROOT).into_iter().find(|&n| self.page.dom.element(n).is_some_and(|e| e.id.as_deref() == Some(id))).unwrap_or_else(|| panic!("nothing is called {id}"))
        }

        pub fn rect(&mut self, id: &str) -> (f32, f32, f32, f32) {
            self.page.layout(&mut self.net, &mut self.fonts, 800.0, 600.0);
            layout::rect_of(self.page.root.as_ref().unwrap(), &self.page.dom, self.id(id)).unwrap()[0]
        }

        pub fn middle(&mut self, id: &str) -> (f32, f32) {
            let r = self.rect(id);
            ((r.0 + r.2) / 2.0, (r.1 + r.3) / 2.0)
        }

        pub fn press(&mut self, x: f32, y: f32, clicks: u32) {
            self.page.pointer_down(&mut self.net, &mut self.fonts, x, y, clicks);
            self.page.pointer_up(&mut self.net, &mut self.fonts, x, y, clicks);
        }

        pub fn click(&mut self, id: &str) {
            let (x, y) = self.middle(id);
            self.press(x, y, 1);
        }

        pub fn key(&mut self, name: &str, mods: u32) -> bool {
            let text = if name.chars().count() == 1 { name } else { "" };
            let used = self.page.key(&mut self.net, &mut self.fonts, name, text, mods, true);
            self.page.key(&mut self.net, &mut self.fonts, name, "", mods, false);
            used
        }

        pub fn keys(&mut self, names: &[&str]) {
            for name in names {
                self.key(name, 0);
            }
        }

        pub fn type_in(&mut self, text: &str) {
            for c in text.chars() {
                self.key(&c.to_string(), 0);
            }
        }

        pub fn value(&self, id: &str) -> String {
            forms::value(&self.page.dom, self.id(id))
        }

        pub fn checked(&self, id: &str) -> bool {
            let e = self.page.dom.element(self.id(id)).unwrap();
            e.checked.unwrap_or(e.attr("checked").is_some())
        }

        /// The ends of what is selected in the field with the focus: where it began, and the caret.
        pub fn span(&self) -> (usize, usize) {
            (self.page.dom.ui.anchor, self.page.dom.ui.caret)
        }

        pub fn focused(&self) -> String {
            self.page.dom.ui.focus.and_then(|n| self.page.dom.element(n)?.id.clone()).unwrap_or_default()
        }

        /// What the scripts heard since they were last asked.
        pub fn heard(&mut self) -> String {
            self.page.js_eval("document.documentElement.setAttribute('data-heard', heard.join(', ')); heard = []", &mut self.net, &mut self.fonts);
            let html = self.page.dom.find_tag("html").unwrap();
            self.page.dom.element(html).unwrap().attr("data-heard").unwrap_or("").to_string()
        }

        /// Where the form was sent, if it was.
        pub fn sent(&mut self) -> Option<String> {
            self.page.pending_nav.take().map(|r| r.0.to_string())
        }

        /// What an expression, or the last of some statements, comes to in the page.
        pub fn eval(&mut self, code: &str) -> String {
            let code = serde_json::to_string(code).unwrap();
            self.page.js_eval(&format!("document.documentElement.setAttribute('data-out', String((0, eval)({code})))"), &mut self.net, &mut self.fonts);
            let html = self.page.dom.find_tag("html").unwrap();
            self.page.dom.element(html).unwrap().attr("data-out").unwrap_or("").to_string()
        }

        /// Let what scripts asked for be seen to.
        pub fn settle(&mut self) {
            let _ = self.page.animate(&mut self.net, &mut self.fonts);
        }
    }

    const LIST: &str = "<select id=s style='display:block'>\
        <option id=one>One<option id=two disabled>Two<optgroup label=More><option id=three>Three<option id=tri>Triangle</optgroup>\
        <optgroup label=Off disabled><option id=four>Four</optgroup><option id=five hidden>Five<option id=six label='Half a dozen'>Six</select><p id=p>text</p>";

    #[test]
    fn a_list_of_choices_opens_under_its_control_and_is_chosen_from() {
        let mut h = Hands::on(LIST);
        assert!(h.page.input.popup.is_none());
        h.click("s");
        let labels: Vec<(String, bool)> = h.page.input.popup.as_ref().unwrap().items.iter().map(|i| (i.0.clone(), i.2)).collect();
        assert_eq!(labels, [("One", true), ("Two", false), ("More", false), ("    Three", true), ("    Triangle", true), ("Off", false), ("    Four", false), ("Half a dozen", true)].map(|(l, able)| (l.to_string(), able)));
        let (x, y, w, row) = h.page.input.popup.as_ref().unwrap().rect;
        let under = h.rect("s");
        assert_eq!((x, y, row), (under.0, under.3 + 2.0, 24.0));
        assert!(w >= under.2 - under.0);
        assert_eq!(h.page.input.popup.as_ref().unwrap().at, Some(0), "the one chosen now is marked");
        let at = |h: &Hands| h.page.input.popup.as_ref().map(|p| p.at);
        // The pointer marks what it is over, if that can be chosen.
        h.page.pointer_move(&mut h.net, &mut h.fonts, x + 5.0, y + 3.5 * row);
        assert_eq!(at(&h), Some(Some(3)));
        h.page.pointer_move(&mut h.net, &mut h.fonts, x + 5.0, y + 1.5 * row);
        assert_eq!(at(&h), Some(Some(3)), "not one that is switched off");
        h.page.pointer_move(&mut h.net, &mut h.fonts, x + 5.0, y + 2.5 * row);
        assert_eq!(at(&h), Some(Some(3)), "nor the name of a group");
        // A press on a row that cannot be chosen closes the list and changes nothing.
        h.heard();
        h.press(x + 5.0, y + 1.5 * row, 1);
        assert_eq!((at(&h), h.value("s").as_str(), h.heard().as_str()), (None, "One", ""));
        // A press on one that can chooses it: scripts hear input and then change.
        h.click("s");
        h.heard();
        h.press(x + 5.0, y + 3.5 * row, 1);
        assert_eq!((at(&h), h.value("s").as_str(), h.heard().as_str()), (None, "Three", "input s, change s"));
        // A press on the control itself, or anywhere else, closes the list.
        h.click("s");
        assert_eq!(at(&h), Some(Some(3)));
        h.click("s");
        assert_eq!(at(&h), None);
        h.click("s");
        h.press(400.0, 400.0, 1);
        assert_eq!((at(&h), h.value("s").as_str()), (None, "Three"));
        // Choosing what is chosen already is no change.
        h.click("s");
        h.heard();
        h.press(x + 5.0, y + 3.5 * row, 1);
        assert_eq!(h.heard(), "");
    }

    #[test]
    fn the_keys_walk_an_open_list() {
        let mut h = Hands::on(LIST);
        h.click("s");
        h.heard();
        let at = |h: &Hands| h.page.input.popup.as_ref().map(|p| p.at.unwrap());
        // The arrows pass over what cannot be chosen, and stop at the ends.
        assert!(h.key("ArrowDown", 0));
        assert_eq!(at(&h), Some(3));
        h.keys(&["ArrowDown", "ArrowDown", "ArrowDown", "ArrowDown"]);
        assert_eq!(at(&h), Some(7));
        h.keys(&["ArrowUp"]);
        assert_eq!(at(&h), Some(4));
        h.keys(&["ArrowUp", "ArrowUp", "ArrowUp", "ArrowUp"]);
        assert_eq!(at(&h), Some(0));
        // A letter goes to the next choice that begins with it, round and round.
        h.type_in("t");
        assert_eq!(at(&h), Some(3));
        h.type_in("T");
        assert_eq!(at(&h), Some(4));
        h.type_in("t");
        assert_eq!(at(&h), Some(3));
        h.type_in("h");
        assert_eq!(at(&h), Some(7), "by what it is called in the list");
        h.type_in("z");
        assert_eq!(at(&h), Some(7));
        assert_eq!((h.value("s").as_str(), h.heard().as_str()), ("One", ""), "nothing is chosen until it is said to be");
        // Escape leaves things as they were; Enter chooses.
        h.keys(&["Escape"]);
        assert_eq!((at(&h), h.value("s").as_str(), h.heard().as_str()), (None, "One", ""));
        assert!(h.key("Enter", 0), "Enter on the control opens its list again");
        assert_eq!(at(&h), Some(0));
        h.keys(&["ArrowDown", "Enter"]);
        assert_eq!((at(&h), h.value("s").as_str(), h.heard().as_str()), (None, "Three", "input s, change s"));
        h.keys(&[" ", "ArrowDown", "Tab"]);
        assert_eq!((at(&h), h.value("s").as_str(), h.focused().as_str()), (None, "Triangle", "s"));
    }

    #[test]
    fn a_list_that_is_closed_is_stepped_through_with_the_arrows() {
        let mut h = Hands::on(LIST);
        h.key("Tab", 0);
        assert_eq!(h.focused(), "s");
        let mut step = |key: &str| {
            assert!(h.key(key, 0));
            assert!(h.page.input.popup.is_none());
            (h.value("s"), h.heard())
        };
        assert_eq!(step("ArrowDown"), ("Three".into(), "input s, change s".into()));
        assert_eq!(step("ArrowDown"), ("Triangle".into(), "input s, change s".into()));
        assert_eq!(step("End"), ("Six".into(), "input s, change s".into()));
        assert_eq!(step("ArrowDown"), ("Six".into(), String::new()), "there is none after the last");
        assert_eq!(step("ArrowUp"), ("Triangle".into(), "input s, change s".into()));
        assert_eq!(step("Home"), ("One".into(), "input s, change s".into()));
        assert_eq!(step("ArrowUp"), ("One".into(), String::new()));
    }

    #[test]
    fn a_long_list_shows_as_much_as_there_is_room_for_and_scrolls() {
        let options: String = (1..=40).map(|i| format!("<option>Number {i}")).collect();
        let mut h = Hands::on(&format!("<div style='height:500px'></div><select id=s>{options}</select>"));
        h.click("s");
        let p = h.page.input.popup.as_ref().unwrap();
        let (_, y, _, row) = p.rect;
        // Above the control, where there is more room than below it, and no more than twenty rows.
        assert_eq!((p.rows, p.first, y), (20, 0, 500.0 - 20.0 * row - 2.0));
        let first = |h: &Hands| h.page.input.popup.as_ref().unwrap().first;
        // The wheel is the list's, not the page's.
        assert!(h.page.wheel(&mut h.net, &mut h.fonts, 10.0, 300.0, 100.0));
        assert_eq!(first(&h), 3);
        for _ in 0..10 {
            h.page.wheel(&mut h.net, &mut h.fonts, 10.0, 300.0, 100.0);
        }
        assert_eq!(first(&h), 20, "no further than its end");
        h.page.wheel(&mut h.net, &mut h.fonts, 10.0, 300.0, -100.0);
        assert_eq!(first(&h), 17);
        // A row is counted from the first one shown.
        h.press(10.0, y + 0.5 * row, 1);
        assert_eq!(h.value("s"), "Number 18");
        // Opened again, the list shows the one that is chosen; the arrows bring others into sight.
        h.click("s");
        assert_eq!(first(&h), 0);
        h.keys(&["ArrowDown", "ArrowDown", "ArrowDown"]);
        assert_eq!((first(&h), h.page.input.popup.as_ref().unwrap().at), (1, Some(20)));
        for _ in 0..25 {
            h.key("ArrowUp", 0);
        }
        assert_eq!((first(&h), h.page.input.popup.as_ref().unwrap().at), (0, Some(0)));
        // Drawn: the marked row in blue with white letters, the rest white, and a thumb at the right for how far along it is.
        let mut canvas = Canvas::new(800, 600);
        canvas.fill_rect(0.0, 0.0, 800.0, 600.0, Color::rgb(1, 2, 3));
        h.page.paint_popup(&mut canvas, &mut h.fonts, (0.0, 0.0));
        let w = h.page.input.popup.as_ref().unwrap().rect.2;
        let px = |x: f32, y: f32| canvas.px[y as usize * 800 + x as usize];
        assert_eq!(px(w - 20.0, y + 3.0), 0xFF1A73E8);
        assert_eq!(px(w - 20.0, y + row + 3.0), 0xFFFFFFFF);
        assert_eq!(px(w - 4.0, y + row + 3.0), 0xFFAAAEB4);
        assert_eq!(px(w - 4.0, y + 12.0 * row), 0xFFFFFFFF, "half of the choices are in sight, so the thumb is half as long");
        assert_eq!(px(w + 40.0, y + 12.0 * row), 0xFF010203);
        // When the wheel has no list to turn, scripts hear of it and may keep the page from scrolling.
        h.keys(&["Escape"]);
        assert!(!h.page.wheel(&mut h.net, &mut h.fonts, 10.0, 300.0, 100.0));
        h.page.js_eval("addEventListener('wheel', e => e.preventDefault(), { passive: false })", &mut h.net, &mut h.fonts);
        assert!(h.page.wheel(&mut h.net, &mut h.fonts, 10.0, 300.0, 100.0));
    }

    #[test]
    fn radio_buttons_take_turns_under_the_arrows() {
        let mut h = Hands::on("<form><input type=radio name=r id=a checked><input type=radio name=r id=b><input type=radio name=r id=c disabled><input type=radio name=r id=d>\
            <input type=radio name=other id=o></form><input type=radio name=r id=outside>");
        h.key("Tab", 0);
        assert_eq!(h.focused(), "a");
        let on = |h: &Hands| ["a", "b", "c", "d", "o", "outside"].into_iter().filter(|id| h.checked(id)).collect::<Vec<_>>().join(" ");
        h.key("ArrowDown", 0);
        assert_eq!((h.focused().as_str(), on(&h)), ("b", "b".into()));
        h.key("ArrowRight", 0);
        assert_eq!((h.focused().as_str(), on(&h)), ("d", "d".into()), "past the one that is switched off");
        h.key("ArrowRight", 0);
        assert_eq!((h.focused().as_str(), on(&h)), ("a", "a".into()), "and round to the first of the group: not to one of another name, nor one outside the form");
        h.key("ArrowUp", 0);
        assert_eq!((h.focused().as_str(), on(&h)), ("d", "d".into()));
        h.key("ArrowLeft", 0);
        assert_eq!((h.focused().as_str(), on(&h)), ("b", "b".into()));
        assert!(h.heard().ends_with("click b, input b, change b"));
        // The space bar checks the one with the focus; other keys are not for it.
        h.click("o");
        assert_eq!(on(&h), "b o");
        assert!(!h.key("x", 0) && !h.key("Home", 0));
    }

    #[test]
    fn a_slider_is_stepped_with_the_arrows_and_dragged_with_the_pointer() {
        let mut h = Hands::on("<input type=range id=r style='display:block;width:216px;height:16px;margin:0'><input type=range id=q min=-1 max=1 step=0.25 value=0.9><input type=number id=n min=0 max=3 value=1><input type=number id=free>");
        h.click("r");
        assert_eq!((h.focused().as_str(), h.value("r").as_str(), h.heard().as_str()), ("r", "50", "click r"), "half way between nought and a hundred, until told otherwise");
        let step = |h: &mut Hands, key: &str, id: &str| {
            assert!(h.key(key, 0), "{key}");
            (h.value(id), h.heard())
        };
        assert_eq!(step(&mut h, "ArrowRight", "r"), ("51".into(), "input r, change r".into()));
        assert_eq!(step(&mut h, "ArrowUp", "r"), ("52".into(), "input r, change r".into()));
        assert_eq!(step(&mut h, "ArrowLeft", "r"), ("51".into(), "input r, change r".into()));
        assert_eq!(step(&mut h, "ArrowDown", "r"), ("50".into(), "input r, change r".into()));
        assert_eq!(step(&mut h, "End", "r"), ("100".into(), "input r, change r".into()));
        assert_eq!(step(&mut h, "ArrowRight", "r"), ("100".into(), String::new()), "no further than the end");
        assert_eq!(step(&mut h, "Home", "r"), ("0".into(), "input r, change r".into()));
        assert_eq!(step(&mut h, "ArrowLeft", "r"), ("0".into(), String::new()));
        // Its own ends and its own step.
        h.key("Tab", 0);
        assert_eq!((h.focused().as_str(), h.value("q").as_str()), ("q", "1"), "the nearest step to what was written");
        assert_eq!(step(&mut h, "ArrowLeft", "q").0, "0.75");
        assert_eq!(step(&mut h, "ArrowLeft", "q").0, "0.5");
        assert_eq!(step(&mut h, "Home", "q").0, "-1");
        assert_eq!(step(&mut h, "End", "q").0, "1");
        // The pointer takes the thumb where it goes: scripts hear input as it moves, and change when it is let go.
        let r = h.rect("r");
        h.heard();
        h.page.pointer_down(&mut h.net, &mut h.fonts, r.0 + 8.0 + 50.0, r.1 + 8.0, 1);
        assert_eq!((h.value("r").as_str(), h.heard().as_str()), ("25", "input r"));
        h.page.pointer_move(&mut h.net, &mut h.fonts, r.0 + 8.0 + 150.0, r.1 + 30.0);
        assert_eq!((h.value("r").as_str(), h.heard().as_str()), ("75", "input r"));
        h.page.pointer_move(&mut h.net, &mut h.fonts, 700.0, r.1 + 30.0);
        assert_eq!((h.value("r").as_str(), h.heard().as_str()), ("100", "input r"));
        h.page.pointer_up(&mut h.net, &mut h.fonts, 700.0, r.1 + 30.0, 1);
        assert_eq!((h.value("r").as_str(), h.heard().as_str()), ("100", "change r, click BODY"), "and a click, on what holds both where the button went down and where it came up");
        h.page.pointer_move(&mut h.net, &mut h.fonts, r.0 + 8.0, r.1 + 8.0);
        assert_eq!(h.value("r"), "100", "let go, it stays");
        // A field for a number goes up and down by its step, between its ends.
        h.click("n");
        h.heard();
        assert_eq!(step(&mut h, "ArrowUp", "n"), ("2".into(), "input n, change n".into()));
        assert_eq!(step(&mut h, "ArrowUp", "n").0, "3");
        assert_eq!(step(&mut h, "ArrowUp", "n"), ("3".into(), String::new()));
        assert_eq!(h.span(), (1, 1), "the caret after the number");
        for _ in 0..5 {
            h.key("ArrowDown", 0);
        }
        assert_eq!(h.value("n"), "0");
        h.click("free");
        assert_eq!(step(&mut h, "ArrowDown", "free").0, "-1");
        assert_eq!(step(&mut h, "ArrowDown", "free").0, "-2");
    }

    #[test]
    fn the_caret_moves_by_letters_words_and_lines() {
        let mut h = Hands::on("<input id=f value='one two_2  three'><textarea id=t rows=4 cols=20 style='display:block'>first\nsecond line\n\nlast</textarea>");
        h.key("Tab", 0);
        assert_eq!((h.focused().as_str(), h.span()), ("f", (0, 16)), "reached by the keyboard, a field of one line is selected whole");
        // An arrow without Shift goes to that end of what is selected.
        h.key("ArrowLeft", 0);
        assert_eq!(h.span(), (0, 0));
        h.key("a", CTRL);
        h.key("ArrowRight", 0);
        assert_eq!(h.span(), (16, 16));
        let go = |h: &mut Hands, key: &str, mods: u32| {
            assert!(h.key(key, mods));
            h.span()
        };
        assert_eq!(go(&mut h, "ArrowLeft", CTRL), (11, 11));
        assert_eq!(go(&mut h, "ArrowLeft", CTRL), (4, 4), "an underline is part of a word");
        assert_eq!(go(&mut h, "ArrowRight", CTRL), (11, 11), "to where the next word begins");
        assert_eq!(go(&mut h, "Home", 0), (0, 0));
        assert_eq!(go(&mut h, "ArrowLeft", 0), (0, 0));
        assert_eq!(go(&mut h, "ArrowRight", CTRL | SHIFT), (0, 4));
        assert_eq!(go(&mut h, "ArrowRight", SHIFT), (0, 5));
        assert_eq!(go(&mut h, "End", SHIFT), (0, 16));
        assert_eq!(go(&mut h, "ArrowLeft", SHIFT), (0, 15));
        assert_eq!(go(&mut h, "End", 0), (16, 16));
        assert_eq!(go(&mut h, "ArrowRight", 0), (16, 16));
        assert!(!h.key("ArrowUp", 0), "nothing is above a line that is the only one");

        // In a field of several lines Home and End are the line's, and with Ctrl the whole text's.
        h.click("t");
        h.key("Home", CTRL);
        assert_eq!(h.span(), (0, 0));
        assert_eq!(go(&mut h, "ArrowDown", 0), (6, 6));
        assert_eq!(go(&mut h, "End", 0), (17, 17));
        assert_eq!(go(&mut h, "Home", 0), (6, 6));
        assert_eq!(go(&mut h, "End", SHIFT), (6, 17));
        assert_eq!(go(&mut h, "ArrowDown", 0), (18, 18), "onto the empty line");
        assert_eq!(go(&mut h, "ArrowDown", 0), (19, 19));
        assert_eq!(go(&mut h, "ArrowDown", 0), (23, 23), "down from the last line is the end");
        assert_eq!(go(&mut h, "ArrowUp", SHIFT), (23, 18));
        assert_eq!(go(&mut h, "Home", CTRL), (0, 0));
        assert_eq!(go(&mut h, "ArrowUp", 0), (0, 0));
        assert_eq!(go(&mut h, "End", CTRL | SHIFT), (0, 23));
    }

    #[test]
    fn text_is_typed_cut_and_put_back() {
        let mut h = Hands::on("<input id=f maxlength=14><textarea id=t></textarea><input id=secret type=password value=hidden><input id=fixed readonly value=fixed>");
        h.click("f");
        h.type_in("one two three four");
        assert_eq!((h.value("f").as_str(), h.span()), ("one two three ", (14, 14)), "no more than it may hold");
        // Backspace and Delete take a letter, or with Ctrl a word.
        h.key("Backspace", CTRL);
        assert_eq!(h.value("f"), "one two ");
        h.key("Backspace", 0);
        h.key("Home", 0);
        h.key("Delete", 0);
        assert_eq!(h.value("f"), "ne two");
        h.key("Delete", CTRL);
        assert_eq!((h.value("f").as_str(), h.span()), ("two", (0, 0)));
        assert!(h.key("Backspace", 0), "nothing is before the caret, but the key is still the field's");
        h.key("End", 0);
        h.key("Delete", 0);
        assert_eq!(h.value("f"), "two");
        // What is selected is replaced by what is typed, and goes with either key.
        h.key("ArrowLeft", SHIFT);
        h.type_in("p");
        assert_eq!(h.value("f"), "twp");
        h.key("a", CTRL);
        h.key("Delete", 0);
        assert_eq!(h.value("f"), "");
        // Scripts hear of each change as it is made, and once more when the field is left changed.
        h.heard();
        h.type_in("ab");
        assert_eq!(h.heard(), "input f, input f");
        h.click("t");
        assert_eq!(h.heard(), "change f, click t");

        // Copy, cut and paste by key and by command; Enter in a field of several lines is a new line.
        h.type_in("some text");
        h.key("Enter", 0);
        h.type_in("more");
        assert_eq!(h.value("t"), "some text\nmore");
        h.key("ArrowLeft", CTRL | SHIFT);
        h.key("c", CTRL);
        assert_eq!(h.page.input.clip, "more");
        assert_eq!(h.page.editable(), Editable { field: true, picked: true });
        h.key("Home", CTRL);
        h.key("v", CTRL);
        assert_eq!((h.value("t").as_str(), h.span()), ("moresome text\nmore", (4, 4)));
        h.key("ArrowRight", CTRL | SHIFT);
        assert!(h.page.command(&mut h.net, &mut h.fonts, Edit::Cut));
        assert_eq!((h.value("t").as_str(), h.page.input.clip.as_str()), ("moretext\nmore", "some "));
        assert_eq!(h.page.editable(), Editable { field: true, picked: false });
        h.key("x", CTRL);
        assert_eq!(h.page.input.clip, "some ", "with nothing selected there is nothing to cut");
        // What is pasted into a field of one line loses its line breaks.
        h.page.input.clip = "two\r\nlines\rof\nit".into();
        h.click("f");
        h.key("a", CTRL);
        h.key("v", CTRL);
        assert_eq!(h.value("f"), "twolinesofit");
        h.click("t");
        h.key("a", CTRL);
        h.key("v", CTRL);
        assert_eq!(h.value("t"), "two\nlines\nof\nit");

        // Undo goes back a step at a time, letters typed together as one step; redo comes forward again.
        h.click("f");
        h.key("End", 0);
        h.type_in("!?");
        h.key("Backspace", 0);
        assert_eq!(h.value("f"), "twolinesofit!");
        h.heard();
        let back = |h: &mut Hands, key: &str, mods: u32| {
            assert!(h.key(key, mods));
            (h.value("f"), h.span().1)
        };
        assert_eq!(back(&mut h, "z", CTRL), ("twolinesofit!?".into(), 14), "the caret too is where it was");
        assert_eq!(h.heard(), "input f");
        assert_eq!(back(&mut h, "z", CTRL).0, "twolinesofit");
        assert_eq!(back(&mut h, "y", CTRL).0, "twolinesofit!?");
        assert_eq!(back(&mut h, "z", CTRL | SHIFT).0, "twolinesofit!");
        assert_eq!(back(&mut h, "y", CTRL).0, "twolinesofit!", "nothing more to bring back");
        assert_eq!(back(&mut h, "z", CTRL).0, "twolinesofit!?");
        assert_eq!(back(&mut h, "z", CTRL).0, "twolinesofit");
        h.type_in("x");
        assert_eq!(back(&mut h, "y", CTRL).0, "twolinesofitx", "typing forgets what was undone");

        // A secret is neither copied nor cut; a field that may only be read is not written in.
        h.click("secret");
        h.key("a", CTRL);
        h.page.input.clip = "kept".into();
        h.key("c", CTRL);
        h.key("x", CTRL);
        assert_eq!((h.page.input.clip.as_str(), h.value("secret").as_str()), ("kept", "hidden"));
        assert_eq!(h.page.shown(h.id("secret")), "\u{2022}".repeat(6));
        h.click("fixed");
        h.type_in("x");
        h.key("Backspace", 0);
        h.key("v", CTRL);
        assert_eq!(h.value("fixed"), "fixed");
        assert_eq!(h.page.editable(), Editable { field: false, picked: false });
        // Keys held with Ctrl or Alt that mean nothing to a field are left for the window.
        h.click("f");
        assert!(!h.key("s", CTRL) && !h.key("f", ALT) && !h.key("F5", 0));
    }

    #[test]
    fn presses_in_a_field_put_the_caret_and_select() {
        let mut h = Hands::on("<input id=f value='alpha beta_2 gamma' style='display:block;margin:0;font:16px monospace;width:400px'><p id=p>some words here</p>");
        let r = h.rect("f");
        let (x, y) = (r.0 + 40.0, (r.1 + r.3) / 2.0);
        h.press(x, y, 1);
        let (_, at) = h.span();
        assert_eq!(h.span(), (at, at));
        assert!((1..=6).contains(&at), "{at}");
        // Twice selects the word under the pointer, three times everything.
        h.press(r.0 + 100.0, y, 2);
        assert_eq!(h.span(), (6, 12));
        h.press(r.0 + 100.0, y, 3);
        assert_eq!(h.span(), (0, 18));
        // With Shift a press moves only the caret; so does dragging.
        h.press(x, y, 1);
        h.page.input.mods = SHIFT;
        h.press(r.0 + 100.0, y, 1);
        h.page.input.mods = 0;
        let (from, to) = h.span();
        assert!(from == at && to > from + 3, "{from} {to}");
        h.page.pointer_down(&mut h.net, &mut h.fonts, x, y, 1);
        h.page.pointer_move(&mut h.net, &mut h.fonts, r.0 + 100.0, y);
        assert_eq!(h.span(), (from, to));
        h.page.pointer_move(&mut h.net, &mut h.fonts, 790.0, y + 100.0);
        assert_eq!(h.span(), (from, 18), "past the end of the text is its end");
        h.page.pointer_up(&mut h.net, &mut h.fonts, 790.0, y + 100.0, 1);
        h.page.pointer_move(&mut h.net, &mut h.fonts, x, y);
        assert_eq!(h.span(), (from, 18), "let go, the pointer selects no more");
    }

    #[test]
    fn the_tab_key_goes_round_what_can_take_the_focus() {
        let mut h = Hands::on("<a id=link href=x>link</a><a id=nowhere>no link</a><input id=hidden type=hidden><input id=off disabled><button id=b>b</button>\
            <div id=gone style='display:none'><input id=unseen></div><input id=ghost style='visibility:hidden'>\
            <div id=edit contenteditable>edit</div><div id=not contenteditable=false>not</div><span id=never tabindex=-1>never</span><span id=second tabindex=2>second</span><span id=first tabindex=1>first</span>\
            <details><summary id=sum>more</summary>inside</details><textarea id=t></textarea><select id=s><option>o</select><div style='height:2000px'></div><input id=far>");
        let mut round = Vec::new();
        for _ in 0..10 {
            assert!(h.key("Tab", 0));
            round.push(h.focused());
        }
        assert_eq!(round, ["first", "second", "link", "b", "edit", "sum", "t", "s", "far", "first"], "those given a place in the order first, then the rest as they come");
        assert!(h.page.dom.ui.ring, "shown, having come by the keyboard");
        // What is far down the page is brought into sight.
        h.key("Tab", SHIFT);
        assert_eq!(h.focused(), "far");
        let far = h.rect("far");
        assert_eq!(h.page.pending_scroll.take(), Some(far.3 - 600.0 + 20.0));
        h.key("Tab", SHIFT);
        assert_eq!(h.focused(), "s");
        // With nothing in hand, backwards begins at the end.
        h.page.focus(&mut h.net, &mut h.fonts, None, false);
        h.key("Tab", SHIFT);
        assert_eq!(h.focused(), "far");
        // A press gives the focus to things Tab passes by, but not to what is switched off.
        h.click("never");
        assert_eq!((h.focused().as_str(), h.page.dom.ui.ring), ("never", false));
        h.click("off");
        assert_eq!(h.focused(), "");
        // Ctrl+Tab is the window's.
        h.click("b");
        h.key("Tab", CTRL);
        assert_eq!(h.focused(), "b");
    }

    #[test]
    fn a_page_that_is_still_does_what_a_press_means_without_scripts() {
        let mut h = Hands::still("<form id=form action=/go><input id=name name=name value=old required><input type=checkbox id=box name=box><label id=lab for=box>label</label>\
            <label id=wrap><span id=inner>wrapped</span><input type=radio name=r id=r1></label><input type=radio name=r id=r2 checked><input type=radio name=r id=r3 disabled>\
            <input type=reset id=reset><input type=submit id=send><button id=loose formnovalidate>loose</button></form>\
            <details id=d><summary id=sum>more</summary><p>inside</p></details><details id=d2><p>no summary of its own here</p><summary id=late>late</summary><summary id=second>second</summary></details>");
        // A box is ticked by a press on it or on its label; a radio button puts out the others of its group.
        h.click("box");
        assert!(h.checked("box"));
        h.click("lab");
        assert!(!h.checked("box"));
        h.click("inner");
        assert!(h.checked("r1") && !h.checked("r2"));
        h.click("r1");
        assert!(h.checked("r1"), "a radio button is not put out by a press on it");
        h.click("r3");
        assert!(h.checked("r1") && !h.checked("r3"));
        // Reset puts everything back as the page had it.
        h.click("name");
        h.key("a", CTRL);
        h.type_in("new");
        h.click("box");
        assert_eq!((h.value("name").as_str(), h.checked("box")), ("new", true));
        h.click("reset");
        assert_eq!((h.value("name").as_str(), h.checked("box"), h.checked("r2")), ("old", false, true));
        // A form with something wrong in it is not sent: the first thing wrong gets the focus instead.
        h.click("name");
        h.key("a", CTRL);
        h.key("Delete", 0);
        h.click("send");
        assert_eq!((h.sent(), h.focused().as_str()), (None, "name"));
        h.key("Tab", 0);
        h.key("Enter", 0);
        assert_eq!(h.sent(), None, "nor by Enter in one of its fields");
        // Unless the button pressed says not to look.
        h.click("loose");
        assert_eq!(h.sent().as_deref(), Some("http://site.example/go?name=&r=on"));
        h.click("name");
        h.type_in("x y");
        h.click("box");
        h.key("Enter", 0);
        assert_eq!(h.sent().as_deref(), Some("http://site.example/go?name=x+y&box=on&r=on"), "Enter in a box sends the form by its first button");
        // The first summary of a details opens and shuts it.
        let open = |h: &Hands, id: &str| h.page.dom.element(h.id(id)).unwrap().attr("open").is_some();
        h.click("sum");
        assert!(open(&h, "d"));
        h.click("sum");
        assert!(!open(&h, "d"));
        h.key("Enter", 0);
        assert!(open(&h, "d"), "by key as well, once it has the focus");
        h.key(" ", 0);
        assert!(!open(&h, "d"));
        h.click("late");
        assert!(open(&h, "d2"));
        h.click("second");
        assert!(open(&h, "d2"), "a second summary is ordinary content");
    }

    #[test]
    fn enter_in_a_field_sends_its_form_by_the_first_button() {
        let mut h = Hands::still("<form action=/a><input id=a name=q value=1><button id=first name=by value=first>go</button><button name=by value=second>go</button></form>\
            <form action=/b><input id=b name=q value=2><button disabled>go</button><input type=submit name=by value=late></form>\
            <form action=/c><input id=c name=q value=3></form>\
            <form action=/d method=dialog><input id=d name=q value=4><button>go</button></form>");
        let mut enter = |id: &str| {
            h.click(id);
            assert!(h.key("Enter", 0));
            h.sent()
        };
        assert_eq!(enter("a").as_deref(), Some("http://site.example/a?q=1&by=first"));
        assert_eq!(enter("b"), None, "a first button that is switched off sends nothing");
        assert_eq!(enter("c").as_deref(), Some("http://site.example/c?q=3"), "one field and no button");
        assert_eq!(enter("d"), None);
    }

    #[test]
    fn the_pointer_takes_the_shape_of_what_it_is_over() {
        let mut h = Hands::on("<div style='height:30px'><a id=a href='/there?x=1'>link <b id=b>bold</b></a></div><p id=p style='margin:0;height:30px'>text</p>\
            <div id=plain style='height:30px'></div><div id=wait style='height:30px;cursor:wait'>wait</div><a id=help href=/h style='display:block;height:30px;cursor:help'>help</a>");
        let over = |h: &mut Hands, x: f32, y: f32| {
            let (link, shape) = h.page.pointer_move(&mut h.net, &mut h.fonts, x, y);
            (link.map(|u| u.to_string()), shape)
        };
        let (bx, by) = h.middle("b");
        assert_eq!(over(&mut h, bx, by), (Some("http://site.example/there?x=1".into()), Cursor::Pointer));
        assert_eq!(h.page.dom.ui.hover.and_then(|n| h.page.dom.up(n)), Some(h.id("b")));
        assert_eq!(over(&mut h, 5.0, 40.0), (None, Cursor::Text));
        assert_eq!(over(&mut h, 400.0, 75.0), (None, Cursor::Auto));
        assert_eq!(over(&mut h, 400.0, 105.0), (None, Cursor::Wait));
        assert_eq!(over(&mut h, 400.0, 135.0), (Some("http://site.example/h".into()), Cursor::Help), "the page's own choice comes before a link's");
        h.page.pointer_left();
        assert_eq!(h.page.dom.ui.hover, None);
        // What the other button finds at a place: the link there, and whether there is something to cut or paste.
        let spot = h.page.spot(&mut h.net, &mut h.fonts, bx, by);
        assert_eq!((spot.link.map(|u| u.to_string()), spot.editable), (Some("http://site.example/there?x=1".into()), Editable::default()));
    }
}
