//! HTML tokenizer and tree builder.
//!
//! A single-pass parser that follows the HTML parsing model for the cases that
//! matter in practice: implied html/head/body, void elements, raw-text
//! elements, implied end tags (p, li, dd/dt, table parts, options, headings)
//! and scope-limited end tag matching.

use crate::dom::{Dom, Element, NodeData, NodeId};

const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr",
    "basefont", "bgsound", "frame", "keygen",
];
const RAW_TEXT: &[&str] = &["script", "style", "xmp", "iframe", "noembed", "noframes"];
const RCDATA: &[&str] = &["title", "textarea"];
const HEAD_ONLY: &[&str] = &["title", "meta", "link", "style", "script", "base", "noscript"];
const CLOSES_P: &[&str] = &[
    "address", "article", "aside", "blockquote", "center", "details", "dialog", "dir", "div", "dl", "fieldset",
    "figcaption", "figure", "footer", "header", "hgroup", "main", "menu", "nav", "ol", "p", "section", "summary",
    "ul", "h1", "h2", "h3", "h4", "h5", "h6", "pre", "listing", "form", "table", "hr", "xmp", "li", "dd", "dt",
    "plaintext",
];
const SCOPE: &[&str] = &["applet", "caption", "html", "table", "td", "th", "marquee", "object", "template"];
/// Elements that stop a generic end tag from matching further up the stack.
const SPECIAL: &[&str] = &[
    "address", "applet", "area", "article", "aside", "base", "blockquote", "body", "br", "button", "caption",
    "center", "col", "colgroup", "dd", "details", "dir", "div", "dl", "dt", "embed", "fieldset", "figcaption",
    "figure", "footer", "form", "frame", "frameset", "h1", "h2", "h3", "h4", "h5", "h6", "head", "header",
    "hgroup", "hr", "html", "iframe", "img", "input", "li", "link", "listing", "main", "marquee", "menu", "meta",
    "nav", "noembed", "noframes", "noscript", "object", "ol", "p", "param", "plaintext", "pre", "script",
    "section", "select", "source", "style", "summary", "table", "tbody", "td", "template", "textarea", "tfoot",
    "th", "thead", "title", "tr", "track", "ul", "wbr", "xmp",
];

/// Formatting elements: these are reopened when a block interrupts them.
const FORMATTING: &[&str] = &["a", "b", "big", "code", "em", "font", "i", "nobr", "s", "small", "strike", "strong", "tt", "u"];
const TABLE_PARTS: &[&str] = &["caption", "colgroup", "col", "tbody", "tfoot", "thead", "tr", "td", "th"];
pub const SVG_NS: &str = "http://www.w3.org/2000/svg";
pub const MATHML_NS: &str = "http://www.w3.org/1998/Math/MathML";
/// HTML start tags that end SVG or MathML content.
const BREAKOUT: &[&str] = &[
    "b", "big", "blockquote", "body", "br", "center", "code", "dd", "div", "dl", "dt", "em", "embed", "h1", "h2", "h3", "h4",
    "h5", "h6", "head", "hr", "i", "img", "li", "listing", "menu", "meta", "nobr", "ol", "p", "pre", "ruby", "s", "small",
    "span", "strong", "strike", "sub", "sup", "table", "tt", "u", "ul", "var",
];
/// SVG names that are not all lower case; the tokenizer lower-cases names, so they are put back.
const SVG_TAGS: &[&str] = &[
    "altGlyph", "altGlyphDef", "altGlyphItem", "animateColor", "animateMotion", "animateTransform", "clipPath", "feBlend",
    "feColorMatrix", "feComponentTransfer", "feComposite", "feConvolveMatrix", "feDiffuseLighting", "feDisplacementMap",
    "feDistantLight", "feDropShadow", "feFlood", "feFuncA", "feFuncB", "feFuncG", "feFuncR", "feGaussianBlur", "feImage",
    "feMerge", "feMergeNode", "feMorphology", "feOffset", "fePointLight", "feSpecularLighting", "feSpotLight", "feTile",
    "feTurbulence", "foreignObject", "glyphRef", "linearGradient", "radialGradient", "textPath",
];
const SVG_ATTRS: &[&str] = &[
    "attributeName", "attributeType", "baseFrequency", "baseProfile", "calcMode", "clipPathUnits", "diffuseConstant",
    "edgeMode", "filterUnits", "glyphRef", "gradientTransform", "gradientUnits", "kernelMatrix", "kernelUnitLength",
    "keyPoints", "keySplines", "keyTimes", "lengthAdjust", "limitingConeAngle", "markerHeight", "markerUnits", "markerWidth",
    "maskContentUnits", "maskUnits", "numOctaves", "pathLength", "patternContentUnits", "patternTransform", "patternUnits",
    "pointsAtX", "pointsAtY", "pointsAtZ", "preserveAlpha", "preserveAspectRatio", "primitiveUnits", "refX", "refY",
    "repeatCount", "repeatDur", "requiredExtensions", "requiredFeatures", "specularConstant", "specularExponent",
    "spreadMethod", "startOffset", "stdDeviation", "stitchTiles", "surfaceScale", "systemLanguage", "tableValues", "targetX",
    "targetY", "textLength", "viewBox", "viewTarget", "xChannelSelector", "yChannelSelector", "zoomAndPan",
];

fn is_heading(t: &str) -> bool {
    matches!(t, "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
}

fn new_parser(src: &str) -> Parser<'_> {
    Parser { s: src.as_bytes(), src, pos: 0, dom: Dom::new(), stack: Vec::new(), html: None, head: None, body: None, text: String::new(), saw_doctype: false, base: 2, afe: Vec::new(), dup: false, lines: (0, 1) }
}

/// Newlines are normalised before parsing: CR and CRLF become LF.
fn normalise(src: &str) -> std::borrow::Cow<'_, str> {
    if src.contains('\r') { src.replace("\r\n", "\n").replace('\r', "\n").into() } else { src.into() }
}

pub fn parse(src: &str) -> Dom {
    let src = normalise(src);
    let mut p = new_parser(&src);
    p.run();
    p.flush_text();
    p.ensure_body();
    if !p.saw_doctype {
        p.dom.quirks = true;
    }
    p.dom.set_templates_apart(true);
    p.dom
}

/// Parse markup as the children of an element with the given tag and namespace (what `innerHTML`
/// does). Returns the document and the node whose children are the result.
pub fn parse_fragment(src: &str, context: &str, ns: Option<&str>) -> (Dom, NodeId) {
    let src = normalise(src);
    if ns.is_none() && context == "html" {
        let mut p = new_parser(&src);
        p.run();
        p.flush_text();
        p.ensure_body();
        let html = p.html.unwrap_or(Dom::ROOT);
        p.dom.set_templates_apart(false);
        return (p.dom, html);
    }
    let mut p = new_parser("");
    let body = p.ensure_body();
    if ns.is_none() && (RAW_TEXT.contains(&context) || RCDATA.contains(&context) || context == "plaintext") {
        if !src.is_empty() {
            let text = if RCDATA.contains(&context) { decode_text(&src, false) } else { src.to_string() };
            let t = p.dom.create(NodeData::Text(text));
            p.dom.append(body, t);
        }
        return (p.dom, body);
    }
    let mut p = Parser { s: src.as_bytes(), src: &src, pos: 0, ..p };
    let mut root = body;
    if ns.is_some() || !matches!(context, "body" | "div" | "span") {
        let mut e = Element::new(context, Vec::new());
        e.ns = ns.map(|n| n.into());
        root = p.dom.create(NodeData::Element(e));
        p.dom.append(body, root);
        p.stack.push(root);
        p.base = 3;
    }
    p.run();
    p.flush_text();
    p.dom.set_templates_apart(false);
    if ns.is_none() && context == "template" {
        root = p.dom.content_of(root);
    }
    (p.dom, root)
}

struct Parser<'a> {
    s: &'a [u8],
    src: &'a str,
    pos: usize,
    /// The tag just read gave an attribute twice.
    dup: bool,
    /// A place in the source and the line it is on, from which the lines of later places are counted.
    lines: (usize, u32),
    dom: Dom,
    stack: Vec<NodeId>,
    html: Option<NodeId>,
    head: Option<NodeId>,
    body: Option<NodeId>,
    text: String,
    saw_doctype: bool,
    /// Stack entries below this index are never popped: html and body, plus a fragment's context element.
    base: usize,
    /// The list of active formatting elements; `None` is a marker (a table cell, caption or object boundary).
    afe: Vec<Option<NodeId>>,
}

impl<'a> Parser<'a> {
    fn run(&mut self) {
        let n = self.s.len();
        while self.pos < n {
            // Fast path: copy a run of plain text.
            let start = self.pos;
            while self.pos < n && self.s[self.pos] != b'<' && self.s[self.pos] != b'&' {
                self.pos += 1;
            }
            if self.pos > start {
                self.text.push_str(&self.src[start..self.pos]);
            }
            if self.pos >= n {
                break;
            }
            if self.s[self.pos] == b'&' {
                self.pos += 1;
                let (out, used) = decode_entity(&self.src[self.pos..], false);
                self.text.push_str(&out);
                self.pos += used;
                continue;
            }
            // '<'
            let rest = &self.s[self.pos..];
            if rest.starts_with(b"<!--") {
                self.flush_text();
                let body_start = self.pos + 4;
                // "<!-->" and "<!--->" are empty comments.
                let (text, end) = if self.s[body_start..].starts_with(b">") {
                    ("", body_start + 1)
                } else if self.s[body_start..].starts_with(b"->") {
                    ("", body_start + 2)
                } else {
                    match find(self.s, body_start, b"-->") {
                        Some(e) => (&self.src[body_start..e], e + 3),
                        None => (&self.src[body_start..], n),
                    }
                };
                self.comment(text);
                self.pos = end;
            } else if rest.len() > 2 && rest[1] == b'!' {
                self.flush_text();
                let end = find(self.s, self.pos, b">").unwrap_or(n - 1);
                let decl = &self.src[self.pos + 2..end];
                if decl.len() >= 7 && decl.is_char_boundary(7) && decl[..7].eq_ignore_ascii_case("doctype") {
                    if self.html.is_none() {
                        self.doctype(decl[7..].trim());
                    }
                } else if rest.starts_with(b"<![CDATA[") && self.is_foreign(self.cur()) {
                    // A CDATA section is text, but only inside SVG and MathML.
                    let from = self.pos + 9;
                    let to = find(self.s, from, b"]]>").unwrap_or(n);
                    self.text.push_str(&self.src[from..to]);
                    self.pos = (to + 3).min(n);
                    continue;
                } else {
                    // Any other "<!...>" is a comment.
                    self.comment(decl);
                }
                self.pos = end + 1;
            } else if rest.len() > 1 && rest[1] == b'?' {
                self.flush_text();
                let end = find(self.s, self.pos, b">").unwrap_or(n);
                self.comment(&self.src[self.pos + 1..end]);
                self.pos = (end + 1).min(n);
            } else if rest.len() > 2 && rest[1] == b'/' && rest[2].is_ascii_alphabetic() {
                self.flush_text();
                self.pos += 2;
                let name = self.read_name();
                // Skip anything up to '>'.
                self.pos = find(self.s, self.pos, b">").map(|e| e + 1).unwrap_or(n);
                self.end_tag(&name);
            } else if rest.len() > 1 && rest[1] == b'/' {
                // "</>" is dropped; any other malformed end tag such as "</ x>" is a comment.
                self.flush_text();
                let end = find(self.s, self.pos, b">").unwrap_or(n);
                if end > self.pos + 2 {
                    self.comment(&self.src[self.pos + 2..end]);
                }
                self.pos = (end + 1).min(n);
            } else if rest.len() > 1 && rest[1].is_ascii_alphabetic() {
                self.flush_text();
                let at = self.pos;
                self.pos += 1;
                let name = self.read_name();
                let (attrs, self_closing) = self.read_attrs();
                let script = name == "script";
                let slipped = |t: &String| t.contains("<script") || t.contains("<style");
                let believed = script && !self.dup && !attrs.iter().any(|(k, v)| slipped(k) || slipped(&v.to_ascii_lowercase()));
                let before = self.dom.nodes.len();
                self.start_tag(&name, attrs, self_closing);
                let made = if script { (before..self.dom.nodes.len()).find(|&n| self.dom.element(n).is_some_and(|e| e.tag == "script")) } else { None };
                if let Some(made) = made.filter(|_| at >= self.lines.0) {
                    self.lines = (at, self.lines.1 + self.s[self.lines.0..at].iter().filter(|&&b| b == b'\n').count() as u32);
                    self.dom.scripts.insert(made, (self.lines.1, believed));
                }
            } else {
                self.text.push('<');
                self.pos += 1;
            }
        }
    }

    fn comment(&mut self, text: &str) {
        let c = self.dom.create(NodeData::Comment(text.to_string()));
        let parent = self.stack.last().copied().unwrap_or(Dom::ROOT);
        self.dom.append(parent, c);
    }

    /// Whether a node is an SVG or MathML element.
    fn is_foreign(&self, n: NodeId) -> bool {
        self.dom.element(n).is_some_and(|e| e.ns.is_some())
    }

    /// The namespace new elements take from the current node, if it is SVG or MathML content
    /// (and not a point where HTML resumes, such as `foreignObject`).
    fn foreign_ns(&self) -> Option<std::rc::Rc<str>> {
        let e = self.dom.element(self.cur())?;
        let ns = e.ns.clone()?;
        let html_inside = match &*ns {
            SVG_NS => matches!(e.tag.as_str(), "foreignObject" | "desc" | "title"),
            MATHML_NS => {
                matches!(e.tag.as_str(), "mi" | "mo" | "mn" | "ms" | "mtext")
                    || (e.tag == "annotation-xml" && e.attr("encoding").is_some_and(|v| v.eq_ignore_ascii_case("text/html") || v.eq_ignore_ascii_case("application/xhtml+xml")))
            }
            _ => false,
        };
        (!html_inside).then_some(ns)
    }

    fn insert_foreign(&mut self, name: &str, mut attrs: Vec<(String, String)>, ns: std::rc::Rc<str>) -> NodeId {
        let mut tag = name.to_string();
        if &*ns == SVG_NS {
            if let Some(t) = SVG_TAGS.iter().find(|t| t.eq_ignore_ascii_case(name)) {
                tag = t.to_string();
            }
            for (k, _) in attrs.iter_mut() {
                if let Some(a) = SVG_ATTRS.iter().find(|a| a.eq_ignore_ascii_case(k)) {
                    *k = a.to_string();
                }
            }
        } else if let Some((k, _)) = attrs.iter_mut().find(|(k, _)| k == "definitionurl") {
            *k = "definitionURL".to_string();
        }
        let mut e = Element::new(&tag, attrs);
        e.ns = Some(ns);
        let n = self.dom.create(NodeData::Element(e));
        let parent = self.cur();
        self.dom.append(parent, n);
        n
    }

    /// Whether a `<template>` is open: what is in it has nothing to do with the page around it.
    fn in_template(&self) -> bool {
        self.stack.iter().any(|&n| self.dom.tag(n) == "template")
    }

    /// Whether the current node is a table context, where stray content is moved in front of the table.
    fn in_table_context(&self) -> bool {
        matches!(self.cur_tag(), "table" | "tbody" | "thead" | "tfoot" | "tr") && !self.is_foreign(self.cur())
    }

    /// Put a node where stray table content goes: just before the innermost open table.
    fn foster(&mut self, node: NodeId) {
        let table = self.stack.iter().rev().copied().take_while(|&n| self.dom.tag(n) != "template").find(|&n| self.dom.tag(n) == "table");
        match table.and_then(|t| self.dom.nodes[t].parent.map(|p| (p, t))) {
            Some((parent, t)) => self.dom.insert_before(parent, node, t),
            None => {
                let parent = self.cur();
                self.dom.append(parent, node);
            }
        }
    }

    fn clone_element(&mut self, n: NodeId) -> NodeId {
        let src = self.dom.element(n).expect("formatting entries are elements");
        let mut e = Element::new(&src.tag, src.attrs.clone());
        e.ns = src.ns.clone();
        self.dom.create(NodeData::Element(e))
    }

    /// Reopen formatting elements that an earlier end tag or block closed while they were still in effect.
    fn reconstruct(&mut self) {
        let Some(&Some(last)) = self.afe.last() else { return };
        if self.stack.contains(&last) {
            return;
        }
        let mut i = self.afe.len() - 1;
        while i > 0 {
            match self.afe[i - 1] {
                Some(n) if !self.stack.contains(&n) => i -= 1,
                _ => break,
            }
        }
        for k in i..self.afe.len() {
            let Some(old) = self.afe[k] else { continue };
            let n = self.clone_element(old);
            if self.in_table_context() {
                self.foster(n);
            } else {
                let parent = self.cur();
                self.dom.append(parent, n);
            }
            self.stack.push(n);
            self.afe[k] = Some(n);
        }
    }

    fn clear_afe_to_marker(&mut self) {
        while let Some(e) = self.afe.pop() {
            if e.is_none() {
                break;
            }
        }
    }

    /// The adoption agency algorithm: close a formatting element whose end tag is mis-nested with
    /// blocks, splitting it so each block keeps the formatting. Returns false when the end tag
    /// should be handled like any other.
    fn adoption_agency(&mut self, subject: &str) -> bool {
        let cur = self.cur();
        if self.cur_tag() == subject && !self.afe.contains(&Some(cur)) {
            if self.stack.len() > self.base {
                self.stack.pop();
            }
            return true;
        }
        for _ in 0..8 {
            let found = self.afe.iter().rposition(|e| e.is_none_or(|n| self.dom.tag(n) == subject));
            let Some(fi) = found.filter(|&i| self.afe[i].is_some()) else { return false };
            let fe = self.afe[fi].unwrap();
            let Some(si) = self.stack.iter().position(|&n| n == fe) else {
                self.afe.remove(fi);
                return true;
            };
            if si < self.base || self.stack[si + 1..].iter().any(|&n| SCOPE.contains(&self.dom.tag(n)) && !self.is_foreign(n)) {
                return true;
            }
            let furthest_at = (si + 1..self.stack.len()).find(|&i| SPECIAL.contains(&self.dom.tag(self.stack[i])) && !self.is_foreign(self.stack[i]));
            let Some(mut node_i) = furthest_at else {
                self.stack.truncate(si);
                self.afe.remove(fi);
                return true;
            };
            let common = self.stack[si - 1];
            let furthest = self.stack[node_i];
            let mut bookmark = fi;
            let mut last = furthest;
            let mut inner = 0;
            loop {
                inner += 1;
                node_i -= 1;
                let node = self.stack[node_i];
                if node == fe {
                    break;
                }
                let mut at = self.afe.iter().position(|&e| e == Some(node));
                if let Some(a) = at.filter(|_| inner > 3) {
                    self.afe.remove(a);
                    if a < bookmark {
                        bookmark -= 1;
                    }
                    at = None;
                }
                let Some(a) = at else {
                    self.stack.remove(node_i);
                    continue;
                };
                let clone = self.clone_element(node);
                self.afe[a] = Some(clone);
                self.stack[node_i] = clone;
                if last == furthest {
                    bookmark = a + 1;
                }
                self.dom.detach(last);
                self.dom.append(clone, last);
                last = clone;
            }
            self.dom.detach(last);
            if matches!(self.dom.tag(common), "table" | "tbody" | "tfoot" | "thead" | "tr") {
                self.foster(last);
            } else {
                self.dom.append(common, last);
            }
            let clone = self.clone_element(fe);
            for c in std::mem::take(&mut self.dom.nodes[furthest].children) {
                self.dom.nodes[c].parent = Some(clone);
                self.dom.nodes[clone].children.push(c);
            }
            self.dom.append(furthest, clone);
            if let Some(a) = self.afe.iter().position(|&e| e == Some(fe)) {
                self.afe.remove(a);
                if a < bookmark {
                    bookmark -= 1;
                }
            }
            self.afe.insert(bookmark.min(self.afe.len()), Some(clone));
            self.stack.retain(|&n| n != fe);
            let at = self.stack.iter().position(|&n| n == furthest).map_or(self.stack.len(), |i| i + 1);
            self.stack.insert(at, clone);
        }
        true
    }

    fn doctype(&mut self, d: &str) {
        self.saw_doctype = true;
        let lower = d.to_ascii_lowercase();
        let has_system = lower.contains("http://") || lower.contains(".dtd");
        let quirky = lower.contains("html 3.2")
            || lower.contains("html 2.0")
            || lower.contains("//dtd html 3")
            || ((lower.contains("transitional") || lower.contains("frameset")) && lower.contains("html 4") && !has_system)
            || !lower.starts_with("html");
        self.dom.quirks = quirky;
        let n = self.dom.create(NodeData::Doctype(d.to_string()));
        self.dom.append(Dom::ROOT, n);
    }

    fn read_name(&mut self) -> String {
        let start = self.pos;
        while self.pos < self.s.len() {
            let c = self.s[self.pos];
            if c.is_ascii_whitespace() || c == b'/' || c == b'>' {
                break;
            }
            self.pos += 1;
        }
        self.src[start..self.pos].to_ascii_lowercase()
    }

    fn read_attrs(&mut self) -> (Vec<(String, String)>, bool) {
        let mut attrs: Vec<(String, String)> = Vec::new();
        let n = self.s.len();
        let mut self_closing = false;
        self.dup = false;
        loop {
            while self.pos < n && (self.s[self.pos].is_ascii_whitespace() || self.s[self.pos] == b'/') {
                self_closing = self.s[self.pos] == b'/';
                self.pos += 1;
            }
            if self.pos >= n {
                break;
            }
            if self.s[self.pos] == b'>' {
                self.pos += 1;
                break;
            }
            self_closing = false;
            let start = self.pos;
            // An attribute name may start with '=' (parse error, but still a name).
            self.pos += 1;
            while self.pos < n {
                let c = self.s[self.pos];
                if c.is_ascii_whitespace() || c == b'/' || c == b'>' || c == b'=' {
                    break;
                }
                self.pos += 1;
            }
            let name = self.src[start..self.pos].to_ascii_lowercase();
            while self.pos < n && self.s[self.pos].is_ascii_whitespace() {
                self.pos += 1;
            }
            let mut value = String::new();
            if self.pos < n && self.s[self.pos] == b'=' {
                self.pos += 1;
                while self.pos < n && self.s[self.pos].is_ascii_whitespace() {
                    self.pos += 1;
                }
                if self.pos < n && (self.s[self.pos] == b'"' || self.s[self.pos] == b'\'') {
                    let q = self.s[self.pos];
                    self.pos += 1;
                    let vs = self.pos;
                    while self.pos < n && self.s[self.pos] != q {
                        self.pos += 1;
                    }
                    value = decode_text(&self.src[vs..self.pos], true);
                    self.pos = (self.pos + 1).min(n);
                } else {
                    let vs = self.pos;
                    while self.pos < n && !self.s[self.pos].is_ascii_whitespace() && self.s[self.pos] != b'>' {
                        self.pos += 1;
                    }
                    value = decode_text(&self.src[vs..self.pos], true);
                }
            }
            if !attrs.iter().any(|(k, _)| *k == name) {
                attrs.push((name, value));
            } else {
                self.dup = true;
            }
        }
        (attrs, self_closing)
    }

    fn cur(&self) -> NodeId {
        self.stack.last().copied().unwrap_or(Dom::ROOT)
    }
    fn cur_tag(&self) -> &str {
        self.dom.tag(self.cur())
    }

    fn flush_text(&mut self) {
        if self.text.is_empty() {
            return;
        }
        let text = std::mem::take(&mut self.text);
        let ws_only = text.bytes().all(|b| b.is_ascii_whitespace());
        if self.body.is_none() && !self.in_template() {
            if ws_only {
                return;
            }
            // Inside a head element such as <title> the text belongs there.
            if !(self.stack.len() > 2) {
                self.ensure_body();
            }
        } else if ws_only && self.cur_tag() == "html" {
            return;
        }
        // Formatting still in effect is opened again around text that strays into a table.
        if !ws_only && self.in_table_context() && matches!(self.afe.last(), Some(Some(n)) if !self.stack.contains(n)) {
            self.reconstruct();
        }
        if !ws_only && self.in_table_context() {
            // Text directly inside a table is moved in front of it.
            let table = self.stack.iter().rev().copied().take_while(|&n| self.dom.tag(n) != "template").find(|&n| self.dom.tag(n) == "table");
            if let Some((parent, t)) = table.and_then(|t| self.dom.nodes[t].parent.map(|p| (p, t))) {
                let at = self.dom.nodes[parent].children.iter().position(|&c| c == t).unwrap_or(0);
                if at > 0 {
                    let prev = self.dom.nodes[parent].children[at - 1];
                    if let NodeData::Text(existing) = &mut self.dom.nodes[prev].data {
                        existing.push_str(&text);
                        return;
                    }
                }
                let n = self.dom.create(NodeData::Text(text));
                self.dom.insert_before(parent, n, t);
                return;
            }
        }
        if self.body.is_some() && !self.in_table_context() {
            self.reconstruct();
        }
        let parent = self.cur();
        if let Some(&last) = self.dom.nodes[parent].children.last() {
            if let NodeData::Text(t) = &mut self.dom.nodes[last].data {
                t.push_str(&text);
                return;
            }
        }
        let n = self.dom.create(NodeData::Text(text));
        self.dom.append(parent, n);
    }

    fn ensure_html(&mut self) -> NodeId {
        if let Some(h) = self.html {
            return h;
        }
        let h = self.dom.create(NodeData::Element(Element::new("html", Vec::new())));
        self.dom.append(Dom::ROOT, h);
        self.html = Some(h);
        self.stack.push(h);
        h
    }
    fn ensure_head(&mut self) -> NodeId {
        if let Some(h) = self.head {
            return h;
        }
        let html = self.ensure_html();
        let h = self.dom.create(NodeData::Element(Element::new("head", Vec::new())));
        self.dom.append(html, h);
        self.head = Some(h);
        h
    }
    fn ensure_body(&mut self) -> NodeId {
        if let Some(b) = self.body {
            return b;
        }
        self.ensure_head();
        let html = self.ensure_html();
        let b = self.dom.create(NodeData::Element(Element::new("body", Vec::new())));
        self.dom.append(html, b);
        self.body = Some(b);
        self.stack.truncate(1);
        self.stack.push(b);
        b
    }

    fn insert(&mut self, name: &str, attrs: Vec<(String, String)>) -> NodeId {
        let n = self.dom.create(NodeData::Element(Element::new(name, attrs)));
        let parent = self.cur();
        self.dom.append(parent, n);
        n
    }

    fn merge_attrs(&mut self, node: NodeId, attrs: Vec<(String, String)>) {
        if let NodeData::Element(e) = &mut self.dom.nodes[node].data {
            for (k, v) in attrs {
                if e.attr(&k).is_none() {
                    e.attrs.push((k, v));
                }
            }
            e.refresh();
        }
    }

    fn in_scope(&self, tag: &str, extra: &[&str]) -> bool {
        for &n in self.stack.iter().rev() {
            let t = self.dom.tag(n);
            if t == tag {
                return true;
            }
            if SCOPE.contains(&t) || extra.contains(&t) {
                return false;
            }
        }
        false
    }

    /// Pop up to and including the nearest open `tag`. The html and body elements (and a fragment's
    /// context element) stay open for the whole parse.
    fn pop_to(&mut self, tag: &str) {
        while self.stack.len() > self.base {
            let n = self.stack.pop().unwrap();
            if self.dom.tag(n) == tag {
                break;
            }
        }
    }

    fn close_p(&mut self) {
        if self.in_scope("p", &["button"]) {
            self.pop_to("p");
        }
    }

    /// Pop until the current node is one of `tags` (used for table contexts).
    fn pop_until_cur_is(&mut self, tags: &[&str]) {
        while self.stack.len() > self.base && !tags.contains(&self.cur_tag()) && self.cur_tag() != "template" {
            if matches!(self.cur_tag(), "td" | "th" | "caption") {
                self.clear_afe_to_marker();
            }
            self.stack.pop();
        }
    }

    fn in_table_part(&self) -> bool {
        self.stack.iter().rev().take_while(|&&n| self.dom.tag(n) != "template").any(|&n| matches!(self.dom.tag(n), "table" | "tbody" | "thead" | "tfoot" | "tr"))
    }

    fn start_tag(&mut self, name: &str, attrs: Vec<(String, String)>, self_closing: bool) {
        // Inside SVG or MathML, tags make elements of that namespace, until an HTML-only tag breaks out.
        if let Some(ns) = self.foreign_ns() {
            let breaks = BREAKOUT.contains(&name) || (name == "font" && attrs.iter().any(|(k, _)| matches!(k.as_str(), "color" | "face" | "size")));
            if !breaks {
                let n = self.insert_foreign(name, attrs, ns);
                if !self_closing {
                    self.stack.push(n);
                }
                return;
            }
            while self.stack.len() > self.base && self.foreign_ns().is_some() {
                self.stack.pop();
            }
        }
        let apart = self.in_template();
        if apart && matches!(name, "html" | "head" | "body") {
            return;
        }
        match name {
            "html" => {
                if let Some(h) = self.html {
                    self.merge_attrs(h, attrs);
                } else {
                    let h = self.ensure_html();
                    self.merge_attrs(h, attrs);
                }
                return;
            }
            "head" => {
                let h = self.ensure_head();
                self.merge_attrs(h, attrs);
                return;
            }
            "body" => {
                let existed = self.body.is_some();
                let b = self.ensure_body();
                let _ = existed;
                self.merge_attrs(b, attrs);
                return;
            }
            _ => {}
        }

        if self.body.is_none() && !apart && HEAD_ONLY.contains(&name) {
            let head = self.ensure_head();
            let html = self.ensure_html();
            self.stack.truncate(1);
            debug_assert_eq!(self.stack[0], html);
            self.stack.push(head);
            let n = self.insert(name, attrs);
            if RAW_TEXT.contains(&name) || RCDATA.contains(&name) {
                self.raw_text(n, name);
            } else if !VOID.contains(&name) && !self_closing {
                // <noscript> in head: parse children as head content.
                if name == "template" {
                    self.afe.push(None);
                }
                self.stack.push(n);
                return;
            }
            self.stack.truncate(1);
            return;
        }
        if self.body.is_none() && !apart {
            self.ensure_body();
        }

        // A form inside a form is not one.
        if name == "form" && !apart && self.stack.iter().any(|&n| self.dom.tag(n) == "form" && !self.is_foreign(n)) {
            return;
        }
        if CLOSES_P.contains(&name) {
            self.close_p();
        }
        match name {
            // A button ends the button it is in, and a nobr the nobr.
            "button" if self.in_scope("button", &[]) => self.pop_to("button"),
            "nobr" => {
                self.reconstruct();
                if self.in_scope("nobr", &[]) {
                    self.adoption_agency("nobr");
                }
            }
            // The parts of a ruby annotation end one another.
            "rp" | "rt" | "rb" | "rtc" if self.in_scope("ruby", &[]) => {
                while matches!(self.cur_tag(), "rp" | "rt" | "rb") || (self.cur_tag() == "rtc" && matches!(name, "rb" | "rtc")) {
                    self.stack.pop();
                }
            }
            _ if is_heading(name) => {
                if is_heading(self.cur_tag()) {
                    self.stack.pop();
                }
            }
            "li" => self.close_list_item(&["li"]),
            "dd" | "dt" => self.close_list_item(&["dd", "dt"]),
            "option" => {
                if self.cur_tag() == "option" {
                    self.stack.pop();
                }
            }
            "optgroup" => {
                if self.cur_tag() == "option" {
                    self.stack.pop();
                }
                if self.cur_tag() == "optgroup" {
                    self.stack.pop();
                }
            }
            "a" => {
                // An <a> that is still in effect is closed by a new one.
                let open = self.afe.iter().rev().take_while(|e| e.is_some()).flatten().copied().find(|&n| self.dom.tag(n) == "a");
                if let Some(old) = open {
                    self.adoption_agency("a");
                    self.afe.retain(|&e| e != Some(old));
                    if let Some(i) = self.stack.iter().position(|&n| n == old).filter(|&i| i >= self.base) {
                        self.stack.remove(i);
                    }
                }
            }
            "tr" if self.in_table_part() => {
                self.pop_until_cur_is(&["tbody", "thead", "tfoot", "table"]);
                if self.cur_tag() == "table" {
                    let n = self.insert("tbody", Vec::new());
                    self.stack.push(n);
                }
            }
            "td" | "th" if self.in_table_part() => {
                self.pop_until_cur_is(&["tr", "tbody", "thead", "tfoot", "table"]);
                if self.cur_tag() == "table" {
                    let n = self.insert("tbody", Vec::new());
                    self.stack.push(n);
                }
                if self.cur_tag() != "tr" {
                    let n = self.insert("tr", Vec::new());
                    self.stack.push(n);
                }
            }
            "tbody" | "thead" | "tfoot" | "caption" | "colgroup" if self.in_table_part() => {
                self.pop_until_cur_is(&["table"]);
            }
            "col" if self.in_table_part() => {
                self.pop_until_cur_is(&["colgroup", "table"]);
                if self.cur_tag() == "table" {
                    let n = self.insert("colgroup", Vec::new());
                    self.stack.push(n);
                }
            }
            _ => {}
        }

        if matches!(name, "svg" | "math") {
            self.reconstruct();
            let n = self.insert_foreign(name, attrs, if name == "svg" { SVG_NS.into() } else { MATHML_NS.into() });
            if !self_closing {
                self.stack.push(n);
            }
            return;
        }
        // Stray content directly inside a table goes in front of the table.
        let mut fostered = false;
        if self.in_table_context() && !TABLE_PARTS.contains(&name) && !matches!(name, "style" | "script" | "template") {
            let hidden = name == "input" && attrs.iter().any(|(k, v)| k == "type" && v.eq_ignore_ascii_case("hidden"));
            if name == "form" || hidden {
                self.insert(name, attrs);
                return;
            }
            fostered = true;
        } else if !CLOSES_P.contains(&name) && !TABLE_PARTS.contains(&name) && !HEAD_ONLY.contains(&name) && !matches!(name, "param" | "source" | "track") {
            self.reconstruct();
        }
        let n = if fostered {
            let n = self.dom.create(NodeData::Element(Element::new(name, attrs)));
            self.foster(n);
            n
        } else {
            self.insert(name, attrs)
        };
        if VOID.contains(&name) {
            return;
        }
        if FORMATTING.contains(&name) {
            self.afe.push(Some(n));
        } else if matches!(name, "td" | "th" | "caption" | "applet" | "object" | "marquee" | "template") {
            self.afe.push(None);
        }
        if RAW_TEXT.contains(&name) || RCDATA.contains(&name) {
            self.raw_text(n, name);
            return;
        }
        if name == "plaintext" {
            let rest = self.src[self.pos..].to_string();
            self.pos = self.s.len();
            let t = self.dom.create(NodeData::Text(rest));
            self.dom.append(n, t);
            return;
        }
        // "/>" only self-closes foreign (SVG/MathML) elements, which are handled above.
        let _ = self_closing;
        self.stack.push(n);
        if matches!(name, "pre" | "listing" | "textarea") && self.s.get(self.pos) == Some(&b'\n') {
            self.pos += 1;
        }
    }

    fn close_list_item(&mut self, tags: &[&str]) {
        for i in (0..self.stack.len()).rev() {
            let t = self.dom.tag(self.stack[i]);
            if tags.contains(&t) {
                self.stack.truncate(i.max(self.base));
                return;
            }
            if SPECIAL.contains(&t) && !matches!(t, "address" | "div" | "p") {
                return;
            }
        }
    }

    fn raw_text(&mut self, node: NodeId, name: &str) {
        let n = self.s.len();
        let mut i = self.pos;
        let end;
        loop {
            match find(self.s, i, b"</") {
                Some(e) => {
                    let after = e + 2;
                    if self.s.len() >= after + name.len()
                        && self.src.is_char_boundary(after + name.len())
                        && self.src[after..after + name.len()].eq_ignore_ascii_case(name)
                        && self.s.get(after + name.len()).is_none_or(|c| c.is_ascii_whitespace() || *c == b'>' || *c == b'/')
                    {
                        end = e;
                        break;
                    }
                    i = after;
                }
                None => {
                    end = n;
                    break;
                }
            }
        }
        let mut body = &self.src[self.pos..end];
        if name == "textarea" && body.starts_with('\n') {
            body = &body[1..];
        }
        if !body.is_empty() {
            let text = if RCDATA.contains(&name) { decode_text(body, false) } else { body.to_string() };
            let t = self.dom.create(NodeData::Text(text));
            self.dom.append(node, t);
        }
        self.pos = if end < n { find(self.s, end, b">").map(|e| e + 1).unwrap_or(n) } else { n };
    }

    fn end_tag(&mut self, name: &str) {
        // An end tag inside SVG or MathML closes the nearest matching element of that content.
        if self.is_foreign(self.cur()) {
            for i in (self.base..self.stack.len()).rev() {
                let n = self.stack[i];
                if !self.is_foreign(n) {
                    break;
                }
                if self.dom.tag(n).eq_ignore_ascii_case(name) {
                    self.stack.truncate(i);
                    return;
                }
            }
        }
        if FORMATTING.contains(&name) && (self.body.is_some() || self.in_template()) && self.adoption_agency(name) {
            return;
        }
        let apart = self.in_template();
        match name {
            "head" if apart => return,
            "html" | "body" => return,
            "head" => {
                if self.body.is_none() {
                    self.stack.truncate(1);
                }
                return;
            }
            "br" => {
                self.start_tag("br", Vec::new(), false);
                return;
            }
            "p" => {
                if self.body.is_none() && !apart {
                    self.ensure_body();
                }
                if !self.in_scope("p", &["button"]) {
                    let n = self.insert("p", Vec::new());
                    self.stack.push(n);
                }
                self.pop_to("p");
                return;
            }
            _ => {}
        }
        if self.body.is_none() && !apart {
            // End tag for a head-level element (e.g. </noscript>).
            if self.stack.len() > 1 && self.cur_tag() == name {
                self.stack.pop();
            }
            return;
        }
        if is_heading(name) {
            for i in (self.base..self.stack.len()).rev() {
                let t = self.dom.tag(self.stack[i]);
                if is_heading(t) {
                    self.stack.truncate(i);
                    return;
                }
                if SCOPE.contains(&t) {
                    return;
                }
            }
            return;
        }
        let table_part = matches!(name, "table" | "tbody" | "thead" | "tfoot" | "tr" | "td" | "th" | "caption");
        // The head's templates stand lower in the stack than a body would.
        let base = if apart { self.stack.iter().position(|&n| self.dom.tag(n) == "template").unwrap_or(0).min(self.base) } else { self.base };
        for i in (base..self.stack.len()).rev() {
            let t = self.dom.tag(self.stack[i]);
            if t == name {
                self.stack.truncate(i);
                if matches!(name, "td" | "th" | "caption" | "applet" | "object" | "marquee" | "template") {
                    self.clear_afe_to_marker();
                }
                return;
            }
            if table_part {
                if t == "table" || t == "template" {
                    return;
                }
            } else if SPECIAL.contains(&t) && !SPECIAL.contains(&name) {
                // A formatting end tag never closes a block-level ancestor.
                return;
            } else if SCOPE.contains(&t) {
                return;
            }
        }
    }
}

fn find(hay: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    if from >= hay.len() {
        return None;
    }
    hay[from..].windows(needle.len()).position(|w| w == needle).map(|p| p + from)
}

/// Decode character references in a text or attribute value.
pub fn decode_text(s: &str, in_attr: bool) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let (d, used) = decode_entity(&rest[i + 1..], in_attr);
        out.push_str(&d);
        rest = &rest[i + 1 + used..];
    }
    out.push_str(rest);
    out
}

/// Decode one character reference. `s` starts just after the '&'. Returns the
/// replacement text and the number of bytes consumed from `s`.
fn decode_entity(s: &str, in_attr: bool) -> (String, usize) {
    let b = s.as_bytes();
    if b.first() == Some(&b'#') {
        let (hex, mut i) = if matches!(b.get(1), Some(b'x') | Some(b'X')) { (true, 2) } else { (false, 1) };
        let start = i;
        while i < b.len() && (if hex { b[i].is_ascii_hexdigit() } else { b[i].is_ascii_digit() }) {
            i += 1;
        }
        if i == start {
            return ("&".to_string(), 0);
        }
        let code = u32::from_str_radix(&s[start..i], if hex { 16 } else { 10 }).unwrap_or(0xFFFD);
        if b.get(i) == Some(&b';') {
            i += 1;
        }
        let code = match code {
            0 => 0xFFFD,
            0x80..=0x9F => WIN1252[(code - 0x80) as usize] as u32,
            c => c,
        };
        return (char::from_u32(code).unwrap_or('\u{FFFD}').to_string(), i);
    }
    let mut i = 0;
    while i < b.len() && i < 32 && b[i].is_ascii_alphanumeric() {
        i += 1;
    }
    if i == 0 {
        return ("&".to_string(), 0);
    }
    if b.get(i) == Some(&b';') {
        if let Some(v) = crate::entities::lookup(&s[..=i]) {
            return (v.to_string(), i + 1);
        }
    }
    // Legacy names work without a trailing semicolon; match the longest prefix.
    for len in (2..=i).rev() {
        if let Some(v) = crate::entities::lookup(&s[..len]) {
            // In an attribute value, "&copy=1" and "&copyright" are left as written.
            if in_attr && b.get(len).is_some_and(|c| *c == b'=' || c.is_ascii_alphanumeric()) {
                break;
            }
            return (v.to_string(), len);
        }
    }
    ("&".to_string(), 0)
}

const WIN1252: [char; 32] = [
    '\u{20AC}', '\u{81}', '\u{201A}', '\u{192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}', '\u{2C6}', '\u{2030}',
    '\u{160}', '\u{2039}', '\u{152}', '\u{8D}', '\u{17D}', '\u{8F}', '\u{90}', '\u{2018}', '\u{2019}', '\u{201C}',
    '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}', '\u{2DC}', '\u{2122}', '\u{161}', '\u{203A}', '\u{153}', '\u{9D}',
    '\u{17E}', '\u{178}',
];
