//! Shadow trees, slots and the contents of templates: how they hang on the document, and the
//! style sheets each shadow tree brings.
//!
//! A shadow root is a node of the kind `Document` without a parent; `Dom::hosts` leads from it to
//! its host. "Up" goes from it to the host, so that climbing by `up` ends at the document shown.

use crate::css::Stylesheet;
use crate::dom::{Dom, Element, NodeData, NodeId};
use crate::net::{decode_text, Net};
use std::borrow::Cow;
use std::cell::RefCell;
use crate::map::HashMap;
use std::rc::Rc;
use url::Url;

#[derive(Default)]
pub struct Shadows {
    /// Host to shadow root, and whether scripts can reach it.
    roots: HashMap<NodeId, (NodeId, bool)>,
    /// Shadow root to host.
    hosts: HashMap<NodeId, NodeId>,
    /// The fragments that hold what is in `<template>` elements.
    contents: HashMap<NodeId, NodeId>,
    /// The texts of the sheets a document or shadow root has adopted.
    pub adopted: HashMap<NodeId, Vec<Rc<str>>>,
}

impl Dom {
    pub fn has_shadows(&self) -> bool {
        !self.shadows.roots.is_empty()
    }

    pub fn attach_shadow(&mut self, host: NodeId, open: bool) -> NodeId {
        let root = self.create(NodeData::Document);
        self.shadows.roots.insert(host, (root, open));
        self.shadows.hosts.insert(root, host);
        root
    }

    pub fn shadow_of(&self, host: NodeId) -> Option<(NodeId, bool)> {
        self.shadows.roots.get(&host).copied()
    }

    /// The host of a shadow root.
    pub fn host_of(&self, root: NodeId) -> Option<NodeId> {
        self.shadows.hosts.get(&root).copied()
    }

    /// The parent, or for a shadow root its host.
    pub fn up(&self, n: NodeId) -> Option<NodeId> {
        self.nodes[n].parent.or_else(|| if self.has_shadows() { self.host_of(n) } else { None })
    }

    /// The document (or loose tree) a node is in, shadow trees being part of their host's.
    pub fn top(&self, mut n: NodeId) -> NodeId {
        while let Some(p) = self.up(n) {
            n = p;
        }
        n
    }

    /// The root of the tree a node is in, which a shadow tree has of its own.
    pub fn tree_root(&self, mut n: NodeId) -> NodeId {
        while let Some(p) = self.nodes[n].parent {
            n = p;
        }
        n
    }

    /// The contents of a `<template>`, a fragment made when first needed.
    pub fn content_of(&mut self, template: NodeId) -> NodeId {
        if let Some(&f) = self.shadows.contents.get(&template) {
            return f;
        }
        let f = self.create(NodeData::Element(Element::new("#document-fragment", Vec::new())));
        self.shadows.contents.insert(template, f);
        f
    }

    pub fn content(&self, template: NodeId) -> Option<NodeId> {
        self.shadows.contents.get(&template).copied()
    }

    fn slot_name(&self, n: NodeId) -> Option<&str> {
        match &self.nodes[n].data {
            NodeData::Element(e) => Some(e.attr("slot").unwrap_or("")),
            NodeData::Text(_) => Some(""),
            _ => None,
        }
    }

    fn is_slot(&self, n: NodeId) -> bool {
        self.element(n).is_some_and(|e| e.tag == "slot" && e.ns.is_none())
    }

    fn find_slot(&self, root: NodeId, name: &str) -> Option<NodeId> {
        let mut stack: Vec<NodeId> = self.nodes[root].children.iter().rev().copied().collect();
        while let Some(n) = stack.pop() {
            if self.is_slot(n) && self.element(n).is_some_and(|e| e.attr("name").unwrap_or("") == name) {
                return Some(n);
            }
            stack.extend(self.nodes[n].children.iter().rev().copied());
        }
        None
    }

    /// The slot a child of a host is shown in.
    pub fn slot_of(&self, n: NodeId) -> Option<NodeId> {
        if !self.has_shadows() {
            return None;
        }
        let (root, _) = self.shadow_of(self.nodes[n].parent?)?;
        self.find_slot(root, self.slot_name(n)?)
    }

    /// The children of the host that a slot shows.
    pub fn assigned(&self, slot: NodeId) -> Vec<NodeId> {
        if !self.has_shadows() || !self.is_slot(slot) {
            return Vec::new();
        }
        let root = self.tree_root(slot);
        let Some(host) = self.host_of(root) else { return Vec::new() };
        let name = self.element(slot).and_then(|e| e.attr("name")).unwrap_or("");
        if self.find_slot(root, name) != Some(slot) {
            return Vec::new();
        }
        self.nodes[host].children.iter().copied().filter(|&c| self.slot_name(c) == Some(name)).collect()
    }

    /// What is shown inside an element: its shadow tree if it has one, what a slot was given,
    /// or else its children.
    pub fn shown(&self, n: NodeId) -> Cow<'_, [NodeId]> {
        if self.has_shadows() {
            if let Some((root, _)) = self.shadow_of(n) {
                return Cow::Borrowed(&self.nodes[root].children);
            }
            let given = self.assigned(n);
            if !given.is_empty() {
                return Cow::Owned(given);
            }
        }
        Cow::Borrowed(&self.nodes[n].children)
    }

    /// The element whose style a node inherits: where it is shown, not where it stands.
    pub fn shown_in(&self, n: NodeId) -> Option<NodeId> {
        let p = self.nodes[n].parent?;
        if !self.has_shadows() {
            return Some(p).filter(|&p| self.element(p).is_some());
        }
        if let Some(host) = self.host_of(p) {
            return Some(host);
        }
        self.slot_of(n).or(Some(p).filter(|&p| self.element(p).is_some()))
    }

    /// Everything under a node, shadow trees included.
    pub fn all_under(&self, id: NodeId) -> Vec<NodeId> {
        if !self.has_shadows() {
            return self.descendants(id);
        }
        let mut out = Vec::new();
        let mut stack = vec![id];
        while let Some(n) = stack.pop() {
            if n != id {
                out.push(n);
            }
            stack.extend(self.nodes[n].children.iter().rev().copied());
            if let Some((root, _)) = self.shadow_of(n) {
                stack.extend(self.nodes[root].children.iter().rev().copied());
            }
        }
        out
    }

    /// The shadow roots of `id` and of what is under it, outer ones first.
    pub fn shadows_under(&self, id: NodeId) -> Vec<NodeId> {
        if !self.has_shadows() {
            return Vec::new();
        }
        std::iter::once(id).chain(self.all_under(id)).filter_map(|n| self.shadow_of(n).map(|s| s.0)).collect()
    }

    /// After parsing: move what templates hold out of the document, and make shadow trees of
    /// those that ask for it.
    pub fn set_templates_apart(&mut self, declarative: bool) {
        for t in 0..self.nodes.len() {
            let Some(e) = self.element(t).filter(|e| e.tag == "template" && e.ns.is_none()) else { continue };
            let mode = e.attr("shadowrootmode").map(|m| m.to_ascii_lowercase()).filter(|m| declarative && (m == "open" || m == "closed"));
            let kids = std::mem::take(&mut self.nodes[t].children);
            let parent = self.nodes[t].parent;
            let into = match (mode, parent) {
                (Some(mode), Some(p)) if self.shadow_of(p).is_none() => {
                    self.detach(t);
                    self.attach_shadow(p, mode == "open")
                }
                _ => self.content_of(t),
            };
            for &k in &kids {
                self.nodes[k].parent = Some(into);
            }
            self.nodes[into].children = kids;
            crate::dom::changed();
        }
    }
}

type Sheets = Vec<Rc<Stylesheet>>;

thread_local! {
    /// Sheets already parsed, by text and address. The same text gives the same sheets, by which
    /// shadow trees that share their style are known to.
    static PARSED: RefCell<HashMap<(Rc<str>, String), Sheets>> = RefCell::new(HashMap::default());
}

fn parsed(text: Rc<str>, base: &Url, size: (f32, f32), net: &mut Net) -> Sheets {
    let key = (text, format!("{base} {}x{}", size.0, size.1));
    if let Some(s) = PARSED.with(|p| p.borrow().get(&key).cloned()) {
        return s;
    }
    let mut out = Vec::new();
    crate::page::load_sheet(&key.0, base, net, &mut out, 0);
    PARSED.with(|p| {
        let mut p = p.borrow_mut();
        if p.len() > 500 {
            p.clear();
        }
        p.insert(key, out.clone());
    });
    out
}

/// The sheets that scripts gave a document or shadow root.
pub fn adopted(dom: &Dom, root: NodeId, base: &Url, size: (f32, f32), net: &mut Net) -> Sheets {
    dom.shadows.adopted.get(&root).into_iter().flatten().flat_map(|t| parsed(t.clone(), base, size, net)).collect()
}

/// The shadow trees in a document, each with its sheets.
pub fn scopes(dom: &Dom, doc: NodeId, base: &Url, size: (f32, f32), net: &mut Net) -> Vec<(NodeId, Sheets)> {
    let mut out = Vec::new();
    for root in dom.shadows_under(doc) {
        let mut sheets = Vec::new();
        for n in dom.descendants(root) {
            let Some(e) = dom.element(n).filter(|e| e.ns.is_none() && (e.tag == "style" || e.tag == "link")) else { continue };
            if !crate::css::media_attr_matches(e.attr("media").unwrap_or("")) {
                continue;
            }
            if e.tag == "style" {
                sheets.extend(parsed(dom.sheet_text(n).into(), base, size, net));
            } else if let Some(css) = dom.sheet_override(n) {
                sheets.extend(parsed(css.into(), base, size, net));
            } else if e.attr("rel").is_some_and(|r| r.to_ascii_lowercase().split_ascii_whitespace().any(|r| r == "stylesheet")) {
                let Some(u) = e.attr("href").and_then(|h| base.join(h.trim()).ok()) else { continue };
                // Kept by address: the empty text stands for "not fetched yet".
                let key = (Rc::from(""), u.to_string());
                let known = PARSED.with(|p| p.borrow().get(&key).cloned());
                let found = known.unwrap_or_else(|| {
                    let r = net.fetch_for("style", &u).ok().filter(|r| !r.content_type.starts_with("text/html"));
                    let s = r.map(|r| parsed(decode_text(&r.bytes, &r.content_type).into(), &r.url, size, net)).unwrap_or_default();
                    PARSED.with(|p| p.borrow_mut().insert(key, s.clone()));
                    s
                });
                sheets.extend(found);
            }
        }
        sheets.extend(adopted(dom, root, base, size, net));
        out.push((root, sheets));
    }
    out
}
