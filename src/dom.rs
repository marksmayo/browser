//! Arena-backed DOM tree.

use crate::map::HashMap;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

pub type NodeId = usize;

/// How often a tree or an element's attributes have changed, in any document: what was found by a
/// search is kept for as long as this stands still.
static CHANGES: AtomicU64 = AtomicU64::new(1);

/// To be said by whatever changes a tree or an element's attributes without going through `Dom`'s
/// own ways of doing so.
pub fn changed() {
    CHANGES.fetch_add(1, Ordering::Relaxed);
}

/// The count itself, for those who keep what they made of a document.
pub fn changes() -> u64 {
    CHANGES.load(Ordering::Relaxed)
}

/// What elements with a name of their own are found by: whether also by the `name` of those that
/// the window names, and the name.
type Found = HashMap<(NodeId, bool), HashMap<Box<str>, Option<NodeId>>>;

#[derive(Debug)]
pub enum NodeData {
    Document,
    Doctype(String),
    Element(Element),
    Text(String),
    Comment(String),
    /// A processing instruction: its target and what follows it.
    Pi(String, String),
}

/// What is known of a document that was read as XML, or made to hold XML.
#[derive(Debug, Clone, Default)]
pub struct XmlDoc {
    /// The content type.
    pub kind: Rc<str>,
    /// The name of the encoding it was read in.
    pub encoding: Rc<str>,
}

#[derive(Debug, Default)]
pub struct Element {
    pub tag: String,
    pub attrs: Vec<(String, String)>,
    pub id: Option<String>,
    pub classes: Vec<String>,
    /// Checkedness set by script or user, overriding the `checked` attribute.
    pub checked: Option<bool>,
    /// Namespace: `None` is HTML, `Some("")` is no namespace, otherwise the namespace URI.
    pub ns: Option<Rc<str>>,
    /// The prefix the name was written with; `tag` is without it.
    pub prefix: Option<Rc<str>>,
    /// The namespaces of the attributes that are in one, by the name the attribute is kept under.
    pub attr_ns: Vec<(String, Rc<str>)>,
}

impl Element {
    pub fn new(tag: &str, attrs: Vec<(String, String)>) -> Element {
        let mut e = Element { tag: tag.to_string(), attrs, id: None, classes: Vec::new(), checked: None, ns: None, prefix: None, attr_ns: Vec::new() };
        e.refresh();
        e
    }
    /// A new element of the same name and attributes.
    pub fn copy(&self) -> Element {
        Element { ns: self.ns.clone(), prefix: self.prefix.clone(), attr_ns: self.attr_ns.clone(), ..Element::new(&self.tag, self.attrs.clone()) }
    }
    /// The name with its prefix.
    pub fn qname(&self) -> std::borrow::Cow<'_, str> {
        match &self.prefix {
            Some(p) => format!("{p}:{}", self.tag).into(),
            None => self.tag.as_str().into(),
        }
    }
    /// The namespace of an attribute, if it is in one.
    pub fn ns_of_attr(&self, name: &str) -> Option<&Rc<str>> {
        self.attr_ns.iter().find(|(k, _)| k == name).map(|(_, u)| u)
    }
    /// The name without the prefix of an attribute that is in a namespace, or the whole name of one that is not.
    pub fn local_attr<'a>(&self, name: &'a str) -> &'a str {
        if self.ns_of_attr(name).is_some() { name.split_once(':').map_or(name, |(_, l)| l) } else { name }
    }
    /// The value of the attribute with a namespace ("" for none) and local name.
    pub fn attr_in(&self, ns: &str, local: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| self.ns_of_attr(k).map_or("", |u| u) == ns && self.local_attr(k) == local).map(|(_, v)| v.as_str())
    }
    /// Recompute the cached id/class lists from the attribute list.
    pub fn refresh(&mut self) {
        changed();
        self.id = self.attr("id").map(|s| s.to_string());
        self.classes = self
            .attr("class")
            .map(|c| c.split_ascii_whitespace().map(|s| s.to_string()).collect())
            .unwrap_or_default();
    }
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
}

#[derive(Debug)]
pub struct Node {
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    pub data: NodeData,
}

/// What the user is pointing at, pressing and typing into.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ui {
    pub hover: Option<NodeId>,
    pub active: Option<NodeId>,
    pub focus: Option<NodeId>,
    /// The focus came from the keyboard, so it is shown.
    pub ring: bool,
    /// The caret in the focused text field and the other end of the selection, in characters.
    pub caret: usize,
    pub anchor: usize,
    /// Which part of a field of a date is in hand; past the last of them, the button of its calendar.
    pub part: usize,
    /// The field whose picker or list is open.
    pub open: Option<NodeId>,
    /// How far the focused field's text is scrolled.
    pub scroll: (f32, f32),
    /// The element the address's fragment names.
    pub target: Option<NodeId>,
    /// The document that has the focus, if that is one in a frame.
    pub home: NodeId,
}

pub struct Dom {
    pub nodes: Vec<Node>,
    pub quirks: bool,
    /// Stylesheets changed through the CSSOM (insertRule, deleteRule), by owner element:
    /// the element's text when the change was made, and the sheet's rules since.
    pub sheets: HashMap<NodeId, (String, String)>,
    /// Current values of form controls that a script or the user has set.
    pub values: HashMap<NodeId, String>,
    /// Messages set with `setCustomValidity`.
    pub custom_errors: HashMap<NodeId, String>,
    /// What was typed so far into the parts of the fields of dates that have no value (see `dates`).
    pub parts: HashMap<NodeId, crate::dates::Parts>,
    /// The controls whose text the user had a hand in since a script last set it.
    pub typed: crate::map::HashSet<NodeId>,
    /// The files in inputs that take them.
    pub files: HashMap<NodeId, Vec<std::rc::Rc<crate::files::Picked>>>,
    /// What custom elements send with their form (`ElementInternals.setFormValue`): names and values.
    pub internals: HashMap<NodeId, Vec<(String, String)>>,
    /// The states custom elements say they are in, for `:state()`.
    pub states: HashMap<NodeId, Vec<String>>,
    pub ui: Ui,
    /// How far the boxes of elements are scrolled, those that are.
    pub scrolls: HashMap<NodeId, (f32, f32)>,
    /// The animation elements of drawings that something has begun: when, and when they were ended (see `smil`).
    pub begun: HashMap<NodeId, (f64, f64)>,
    /// Animations started by scripts (`element.animate`), oldest first.
    pub animations: HashMap<NodeId, Vec<std::rc::Rc<crate::anim::Scripted>>>,
    /// Of each script the parser made: the line its tag is on, and whether its nonce may be believed
    /// (not when the tag looks as if markup had been slipped into it).
    pub scripts: HashMap<NodeId, (u32, bool)>,
    /// Shadow trees and the contents of templates.
    pub shadows: crate::shadow::Shadows,
    /// The documents in frames, each with the element that shows it.
    pub frames: HashMap<NodeId, NodeId>,
    /// Those of them that an `<object>` shows in place of what is written inside it.
    pub held: crate::map::HashSet<NodeId>,
    /// The addresses of those documents, where they have one of their own.
    pub addresses: HashMap<NodeId, url::Url>,
    /// What in those documents the fragments of their addresses name.
    pub aims: HashMap<NodeId, NodeId>,
    /// The documents that are XML, the page itself among them if it is.
    pub xml: HashMap<NodeId, XmlDoc>,
    /// The text nodes that are CDATA sections.
    pub cdata: crate::map::HashSet<NodeId>,
    /// What was found by id or name since the last change, and the count of changes it was found at.
    found: RefCell<(u64, Found)>,
    /// What is selected in the page and in its frames.
    pub chosen: crate::select::Chosen,
    pub editing: crate::editing::State,
    /// The parent and the place in it of the node last arrived at by `beside`: only where to look first.
    place: Cell<(NodeId, usize)>,
}

impl Dom {
    pub const ROOT: NodeId = 0;

    pub fn new() -> Dom {
        Dom { nodes: vec![Node { parent: None, children: Vec::new(), data: NodeData::Document }], quirks: false, sheets: HashMap::default(), values: HashMap::default(), custom_errors: HashMap::default(), parts: HashMap::default(), typed: Default::default(), files: HashMap::default(), internals: HashMap::default(), states: HashMap::default(), ui: Ui::default(), scrolls: HashMap::default(), begun: HashMap::default(), animations: HashMap::default(), scripts: HashMap::default(), shadows: Default::default(), frames: HashMap::default(), addresses: HashMap::default(), aims: HashMap::default(), xml: HashMap::default(), cdata: Default::default(), found: Default::default(), place: Default::default(), held: Default::default(), chosen: Default::default(), editing: Default::default() }
    }
    /// What was typed into a control no longer counts: a script gave it a value, or its form was reset.
    pub fn untyped(&mut self, n: NodeId) {
        self.files.remove(&n);
        self.parts.remove(&n);
        self.typed.remove(&n);
    }
    /// The first element under `root`, in tree order, whose id is `key`; with `named`, or which the
    /// window names by its `name` (HTML, 7.2.2.3: frames, forms, images, embeds and objects).
    ///
    /// Scripts ask this over and over (`getElementById`, an element named as a variable, and every
    /// name the window does not have), so the answer is kept until something changes.
    pub fn by_name(&self, root: NodeId, key: &str, named: bool) -> Option<NodeId> {
        if key.is_empty() {
            return None;
        }
        let now = CHANGES.load(Ordering::Relaxed);
        let mut found = self.found.borrow_mut();
        if found.0 != now {
            *found = (now, Found::default());
        }
        let of_root = found.1.entry((root, named)).or_default();
        if let Some(&n) = of_root.get(key) {
            return n;
        }
        let mut hit = None;
        let mut stack: Vec<NodeId> = self.nodes[root].children.iter().rev().copied().collect();
        while let Some(n) = stack.pop() {
            if let NodeData::Element(e) = &self.nodes[n].data {
                let is = e.id.as_deref() == Some(key)
                    || (named && e.ns.is_none() && matches!(e.tag.as_str(), "iframe" | "form" | "img" | "embed" | "object") && e.attr("name") == Some(key));
                if is {
                    hit = Some(n);
                    break;
                }
            }
            stack.extend(self.nodes[n].children.iter().rev().copied());
        }
        // A page that asks for name after name that nothing has is not let fill the memory with them.
        if of_root.len() >= 4096 {
            of_root.clear();
        }
        of_root.insert(key.into(), hit);
        hit
    }
    /// The node before or after `id` among its parent's children; with `elements`, the nearest that is an element.
    ///
    /// Scripts walk long lists by this, so where the last step arrived is remembered, and the next
    /// does not search the list for the place it is at.
    pub fn beside(&self, id: NodeId, back: bool, elements: bool) -> Option<NodeId> {
        let parent = self.nodes[id].parent?;
        let kids = &self.nodes[parent].children;
        let (of, i) = self.place.get();
        let at = if of == parent && kids.get(i) == Some(&id) { i } else { kids.iter().position(|&k| k == id)? };
        let fits = |i: &usize| !elements || self.element(kids[*i]).is_some();
        let to = if back { (0..at).rev().find(fits) } else { (at + 1..kids.len()).find(fits) };
        self.place.set((parent, to.unwrap_or(at)));
        to.map(|i| kids[i])
    }
    /// The first or last child of `id`; with `elements`, of those that are elements.
    pub fn end(&self, id: NodeId, last: bool, elements: bool) -> Option<NodeId> {
        let kids = &self.nodes[id].children;
        let fits = |k: &&NodeId| !elements || self.element(**k).is_some();
        if last { kids.iter().rev().find(fits).copied() } else { kids.iter().find(fits).copied() }
    }
    /// Is a node in an XML document? One that is in no document is taken to belong to the page.
    pub fn in_xml(&self, n: NodeId) -> bool {
        if self.xml.is_empty() {
            return false;
        }
        let top = self.top(n);
        self.xml.contains_key(&if matches!(self.nodes[top].data, NodeData::Document) { top } else { Dom::ROOT })
    }
    /// The element that holds all others of a document.
    pub fn document_element(&self, doc: NodeId) -> Option<NodeId> {
        self.nodes[doc].children.iter().copied().find(|&c| self.element(c).is_some())
    }
    pub fn create(&mut self, data: NodeData) -> NodeId {
        changed();
        self.nodes.push(Node { parent: None, children: Vec::new(), data });
        self.nodes.len() - 1
    }
    pub fn append(&mut self, parent: NodeId, child: NodeId) {
        changed();
        self.nodes[child].parent = Some(parent);
        self.nodes[parent].children.push(child);
    }
    /// Insert `child` into `parent` just before `before` (or at the end if `before` is not a child).
    pub fn insert_before(&mut self, parent: NodeId, child: NodeId, before: NodeId) {
        changed();
        self.nodes[child].parent = Some(parent);
        let kids = &mut self.nodes[parent].children;
        let at = kids.iter().position(|&c| c == before).unwrap_or(kids.len());
        kids.insert(at, child);
    }
    /// Take a node out of its parent.
    pub fn detach(&mut self, child: NodeId) {
        changed();
        if let Some(p) = self.nodes[child].parent.take() {
            self.nodes[p].children.retain(|&c| c != child);
        }
    }
    /// Is `node` an ancestor of `inner`, or `inner` itself?
    pub fn holds(&self, node: NodeId, inner: Option<NodeId>) -> bool {
        let mut cur = inner;
        while let Some(n) = cur {
            if n == node {
                return true;
            }
            cur = self.up(n);
        }
        false
    }
    pub fn element(&self, id: NodeId) -> Option<&Element> {
        match &self.nodes[id].data {
            NodeData::Element(e) => Some(e),
            _ => None,
        }
    }
    pub fn tag(&self, id: NodeId) -> &str {
        self.element(id).map(|e| e.tag.as_str()).unwrap_or("")
    }
    pub fn text_content(&self, id: NodeId) -> String {
        let mut out = String::new();
        self.collect_text(id, &mut out);
        out
    }
    fn collect_text(&self, id: NodeId, out: &mut String) {
        // Documents may nest deeper than a function should.
        let mut stack = vec![id];
        while let Some(n) = stack.pop() {
            match &self.nodes[n].data {
                NodeData::Text(t) => out.push_str(t),
                _ => stack.extend(self.nodes[n].children.iter().rev()),
            }
        }
    }
    /// All element descendants of `id` in document order.
    pub fn descendants(&self, id: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut stack: Vec<NodeId> = self.nodes[id].children.iter().rev().copied().collect();
        while let Some(n) = stack.pop() {
            out.push(n);
            stack.extend(self.nodes[n].children.iter().rev().copied());
        }
        out
    }
    /// The CSS text of a `<style>` element's sheet: its text, unless the CSSOM has changed the rules since.
    pub fn sheet_text(&self, id: NodeId) -> String {
        let text = self.text_content(id);
        match self.sheets.get(&id) {
            Some((src, css)) if *src == text => css.clone(),
            _ => text,
        }
    }
    /// The rules the CSSOM gave a linked sheet, if it changed them.
    pub fn sheet_override(&self, id: NodeId) -> Option<&str> {
        self.sheets.get(&id).filter(|(src, _)| *src == self.text_content(id)).map(|(_, css)| css.as_str())
    }
    pub fn find_tag(&self, tag: &str) -> Option<NodeId> {
        self.descendants(Dom::ROOT).into_iter().find(|&n| self.tag(n) == tag)
    }
    /// Nearest ancestor-or-self element with the given tag.
    pub fn closest(&self, mut id: NodeId, tag: &str) -> Option<NodeId> {
        loop {
            if self.tag(id) == tag {
                return Some(id);
            }
            id = self.up(id)?;
        }
    }
}
