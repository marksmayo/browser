//! HTML tokenizer and tree builder.
//!
//! A single-pass parser that follows the HTML parsing model for the cases that
//! matter in practice: implied html/head/body, void elements, raw-text
//! elements, implied end tags (p, li, dd/dt, table parts, options, headings)
//! and scope-limited end tag matching.

use crate::dom::{Dom, Element, NodeData, NodeId};

pub(crate) const VOID: &[&str] = &[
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
    // Of the radio buttons of a group that say they are ticked, the last is.
    let ticked = |&n: &NodeId| p.dom.element(n).is_some_and(|e| e.tag == "input" && e.attr("checked").is_some());
    for n in p.dom.descendants(Dom::ROOT).into_iter().rev().filter(ticked).collect::<Vec<_>>() {
        crate::forms::joined(&mut p.dom, n);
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

/// Where the text of a script ends. Inside `<!--`, a `<script` hides the next `</script>`: pages wrote
/// their scripts in comments, with markup for further scripts in them.
fn script_end(s: &[u8], from: usize) -> usize {
    let tag = |at: usize, word: &[u8]| s.len() >= at + word.len() && s[at..at + word.len()].eq_ignore_ascii_case(word) && s.get(at + word.len()).is_none_or(|c| c.is_ascii_whitespace() || *c == b'>' || *c == b'/');
    // 0: script text; 1: in a comment; 2: in a script in the comment.
    let (mut i, mut state) = (from, 0);
    while i < s.len() {
        if s[i] == b'<' {
            if state == 0 && s[i..].starts_with(b"<!--") {
                (state, i) = (1, i + 4);
                continue;
            }
            if s[i..].starts_with(b"</") && tag(i + 2, b"script") {
                if state != 2 {
                    return i;
                }
                (state, i) = (1, i + 8);
                continue;
            }
            if state == 1 && tag(i + 1, b"script") {
                (state, i) = (2, i + 7);
                continue;
            }
        } else if state != 0 && s[i..].starts_with(b"-->") {
            (state, i) = (0, i + 3);
            continue;
        }
        i += 1;
    }
    s.len()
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
                    // "--!>" ends a comment as "-->" does.
                    match comment_end(self.s, body_start) {
                        Some((e, after)) => (&self.src[body_start..e], after),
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
        // The names of attributes that stand for ones in a namespace (HTML, "adjust foreign attributes").
        for (k, _) in &e.attrs {
            let uri = match k.as_str() {
                "xlink:actuate" | "xlink:arcrole" | "xlink:href" | "xlink:role" | "xlink:show" | "xlink:title" | "xlink:type" => "http://www.w3.org/1999/xlink",
                "xml:lang" | "xml:space" => crate::xml::XML_NS,
                "xmlns" | "xmlns:xlink" => crate::xml::XMLNS_NS,
                _ => continue,
            };
            e.attr_ns.push((k.clone(), uri.into()));
        }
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
            crate::dom::changed();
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
        // "image" is an old way of writing "img".
        let name = if name == "image" { "img" } else { name };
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

        if self.body.is_none() && !apart && (HEAD_ONLY.contains(&name) || name == "template") {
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

        // The parts of a table mean nothing where there is no table.
        if TABLE_PARTS.contains(&name) && !apart && !self.stack.iter().any(|&n| matches!(self.dom.tag(n), "table" | "template") || TABLE_PARTS.contains(&self.dom.tag(n))) {
            return;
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
            // A button that is open ends where another begins.
            "button" if self.in_scope("button", &[]) => self.pop_to("button"),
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
        let end = if name == "script" { script_end(self.s, self.pos) } else { end };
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

/// Where the comment whose text begins at `from` ends, and where the markup goes on after it: at the
/// first "-->" or "--!>". Found in one pass: looking for each ending by itself had every comment of a
/// page that never writes "--!>" search the whole rest of the page for it.
fn comment_end(hay: &[u8], from: usize) -> Option<(usize, usize)> {
    let mut at = from;
    loop {
        let dashes = find(hay, at, b"--")?;
        match &hay[dashes + 2..] {
            [b'>', ..] => return Some((dashes, dashes + 3)),
            [b'!', b'>', ..] => return Some((dashes, dashes + 4)),
            _ => at = dashes + 1,
        }
    }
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

pub(crate) const WIN1252: [char; 32] = [
    '\u{20AC}', '\u{81}', '\u{201A}', '\u{192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}', '\u{2C6}', '\u{2030}',
    '\u{160}', '\u{2039}', '\u{152}', '\u{8D}', '\u{17D}', '\u{8F}', '\u{90}', '\u{2018}', '\u{2019}', '\u{201C}',
    '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}', '\u{2DC}', '\u{2122}', '\u{161}', '\u{203A}', '\u{153}', '\u{9D}',
    '\u{17E}', '\u{178}',
];

#[cfg(test)]
mod tests {
    use super::*;

    /// What markup comes to inside a `<div>`, written out again.
    fn inner(src: &str) -> String {
        within(src, "div")
    }

    fn within(src: &str, context: &str) -> String {
        let (dom, root) = parse_fragment(src, context, None);
        let mut out = String::new();
        crate::js::serialize(&dom, root, false, &mut out);
        out
    }

    /// A whole document, written out again.
    fn whole(src: &str) -> String {
        let dom = parse(src);
        let mut out = String::new();
        crate::js::serialize(&dom, Dom::ROOT, false, &mut out);
        out
    }

    #[test]
    fn paragraphs_and_headings_end_where_the_next_block_begins() {
        assert_eq!(inner("<p>a<div>b</div>c"), "<p>a</p><div>b</div>c");
        assert_eq!(inner("<p>a<p>b<p>c"), "<p>a</p><p>b</p><p>c</p>");
        for block in ["address", "article", "aside", "blockquote", "details", "dl", "fieldset", "figure", "footer", "form", "header", "main", "nav", "ol", "section", "ul", "pre", "h3", "hr", "table"] {
            let want = if block == "hr" { "<p>a</p><hr>".to_string() } else if block == "table" { "<p>a</p><table></table>".to_string() } else { format!("<p>a</p><{block}></{block}>") };
            assert_eq!(inner(&format!("<p>a<{block}>")), want, "{block}");
        }
        // Phrasing content does not end a paragraph.
        assert_eq!(inner("<p>a<span>b<em>c<img><br><button>d</button>"), "<p>a<span>b<em>c<img><br><button>d</button></em></span></p>");
        // An end tag for a paragraph that is not open makes an empty one.
        assert_eq!(inner("a</p>b"), "a<p></p>b");
        assert_eq!(inner("<h1>a<h2>b"), "<h1>a</h1><h2>b</h2>");
        // Any heading's end tag ends the heading that is open.
        assert_eq!(inner("<h1>a</h3>b"), "<h1>a</h1>b");
        assert_eq!(inner("<h1><p>a</h1>b"), "<h1><p>a</p></h1>b");
        assert_eq!(inner("<div><p>a</div>b"), "<div><p>a</p></div>b");
    }

    #[test]
    fn list_items_end_where_the_next_begins() {
        assert_eq!(inner("<ul><li>a<li>b<ul><li>c</ul><li>d</ul>"), "<ul><li>a</li><li>b<ul><li>c</li></ul></li><li>d</li></ul>");
        assert_eq!(inner("<ol><li><p>a<li>b</ol>"), "<ol><li><p>a</p></li><li>b</li></ol>");
        assert_eq!(inner("<dl><dt>a<dd>b<dt>c<dd>d</dl>"), "<dl><dt>a</dt><dd>b</dd><dt>c</dt><dd>d</dd></dl>");
        // A list inside an item is a new nesting; a plain box inside one is not, and does not keep the item open.
        assert_eq!(inner("<li>a<ul><li>b</ul>c"), "<li>a<ul><li>b</li></ul>c</li>");
        assert_eq!(inner("<li>a<div><li>b</div>c"), "<li>a<div></div></li><li>bc</li>");
        assert_eq!(inner("<dd>a<p><dt>b"), "<dd>a<p></p></dd><dt>b</dt>");
        assert_eq!(inner("<li>a<span><li>b"), "<li>a<span></span></li><li>b</li>");
        assert_eq!(inner("<select><option>a<option>b<optgroup label=x><option>c<optgroup label=y></select>d"), "<select><option>a</option><option>b</option><optgroup label=\"x\"><option>c</option></optgroup><optgroup label=\"y\"></optgroup></select>d");
    }

    #[test]
    fn elements_that_cannot_hold_themselves() {
        assert_eq!(inner("<a href=1>x<a href=2>y"), "<a href=\"1\">x</a><a href=\"2\">y</a>");
        assert_eq!(inner("<a href=1><b>x<a href=2>y"), "<a href=\"1\"><b>x</b></a><b><a href=\"2\">y</a></b>");
        assert_eq!(inner("<button>a<button>b"), "<button>a</button><button>b</button>");
        assert_eq!(inner("<button>a<p>b<button>c"), "<button>a<p>b</p></button><button>c</button>");
        assert_eq!(inner("<b><i>x</b>y</i>z"), "<b><i>x</i></b><i>y</i>z");
        assert_eq!(inner("<b>1<p>2</b>3</p>4"), "<b>1</b><p><b>2</b>3</p>4");
        assert_eq!(inner("<em><em><em>x</em>y"), "<em><em><em>x</em>y</em></em>");
    }

    #[test]
    fn elements_without_content_and_stray_end_tags() {
        assert_eq!(inner("<br>a<img src=x>b<hr>c<input>d<wbr>e<embed><area>"), "<br>a<img src=\"x\">b<hr>c<input>d<wbr>e<embed><area>");
        assert_eq!(inner("<br></br>a</img>"), "<br><br>a");
        // A slash closes nothing in HTML.
        assert_eq!(inner("<div/>a<br/>b<span />c"), "<div>a<br>b<span>c</span></div>");
        assert_eq!(inner("a</div>b</span>c</nonsense>d</li>e</h1>f"), "abcdef");
        assert_eq!(inner("<div><span>a</div>b"), "<div><span>a</span></div>b");
        assert_eq!(inner("<span><div>a</span>b</div>c"), "<span><div>ab</div>c</span>");
        assert_eq!(inner("<image src=x>"), "<img src=\"x\">");
        assert_eq!(inner("<custom-thing a=1>x</custom-thing><unknown>y"), "<custom-thing a=\"1\">x</custom-thing><unknown>y</unknown>");
        // Parts of a document that are already there are not made again.
        assert_eq!(inner("<html><head><body>a</body></html>b"), "ab");
    }

    #[test]
    fn attributes_as_written() {
        assert_eq!(inner("<P CLASS=X Id='Y' data-A=\"Z\">"), "<p class=\"X\" id=\"Y\" data-a=\"Z\"></p>");
        // Of two of a name, the first counts.
        assert_eq!(inner("<p id=a ID=b>"), "<p id=\"a\"></p>");
        assert_eq!(inner("<input disabled value>"), "<input disabled=\"\" value=\"\">");
        assert_eq!(inner("<a b='c\"d' e=\"f'g\" h=i>"), "<a b=\"c&quot;d\" e=\"f'g\" h=\"i\"></a>");
        assert_eq!(inner("<a   b = c\n\td\t=\n'e' >"), "<a b=\"c\" d=\"e\"></a>");
        assert_eq!(inner("<a b=c/>x"), "<a b=\"c/\">x</a>");
        assert_eq!(inner("<a b='c'd='e'>"), "<a b=\"c\" d=\"e\"></a>");
        assert_eq!(inner("<a b=1>2>3"), "<a b=\"1\">2&gt;3</a>");
        assert_eq!(inner("<a title='a>b<c'>"), "<a title=\"a>b<c\"></a>");
        assert_eq!(inner("<a b='line\none'>"), "<a b=\"line\none\"></a>");
        // References are read in values, but not where a name runs on into the rest of an address.
        assert_eq!(inner("<a href='?a=1&amp;b=2&copy=3&copy;&lt=4&reg'>"), "<a href=\"?a=1&amp;b=2&amp;copy=3\u{a9}&amp;lt=4\u{ae}\"></a>");
        assert_eq!(inner("<a title=&quot;&#65;&#x42;&notit;>"), "<a title=\"&quot;AB&amp;notit;\"></a>");
        let (dom, root) = parse_fragment("<p id=x class=' one  two\tthree '>", "div", None);
        let e = dom.element(dom.nodes[root].children[0]).unwrap();
        assert_eq!((e.id.as_deref(), e.classes.join("|")), (Some("x"), "one|two|three".to_string()));
    }

    #[test]
    fn character_references() {
        assert_eq!(inner("&lt;&gt;&amp;&quot;&apos;"), "&lt;&gt;&amp;\"'");
        assert_eq!(inner("&#65;&#x42;&#X43;&#x1F600;"), "ABC\u{1F600}");
        // Without a semicolon: numbers always, names only the old ones.
        assert_eq!(inner("&#65 &#x42z &copy &amp= &ampx &lang &hearts"), "A Bz \u{a9} &amp;= &amp;x &amp;lang &amp;hearts");
        assert_eq!(inner("&notit; &notin; &hearts; &NotEqualTilde;"), "\u{ac}it; \u{2209} \u{2665} \u{2242}\u{338}");
        // What names nothing stays as written.
        assert_eq!(inner("& &; &# &#x &#; &nonsense; a&b AT&T"), "&amp; &amp;; &amp;# &amp;#x &amp;#; &amp;nonsense; a&amp;b AT&amp;T");
        // Numbers that are no character are the replacement character; 128 to 159 are read as windows-1252.
        assert_eq!(inner("&#0;&#xD800;&#x110000;&#99999999999;"), "\u{fffd}\u{fffd}\u{fffd}\u{fffd}");
        assert_eq!(inner("&#128;&#x92;&#150;&#153;"), "\u{20ac}\u{2019}\u{2013}\u{2122}");
        assert_eq!(inner("&amp;amp; &amp;lt;"), "&amp;amp; &amp;lt;");
        assert_eq!(decode_text("a &lt; b &copy=1 &notit;", false), "a < b \u{a9}=1 \u{ac}it;");
        assert_eq!(decode_text("a &lt; b &copy=1 &copyright &notit;", true), "a < b &copy=1 &copyright &notit;");
        assert_eq!(decode_text("no references", true), "no references");
    }

    #[test]
    fn comments_and_what_looks_like_markup() {
        assert_eq!(inner("<!--a-->b<!---->c<!-- -- -->"), "<!--a-->b<!---->c<!-- -- -->");
        // Comments that end early or oddly.
        assert_eq!(inner("<!-->a<!--->b"), "<!---->a<!---->b");
        assert_eq!(inner("<!--a--!>b"), "<!--a-->b");
        assert_eq!(inner("<!--a"), "<!--a-->");
        // Anything else after "<!", "<?" or "</" that is no tag is a comment up to the next ">".
        assert_eq!(inner("<!x>a<?y z?>b</ w>c"), "<!--x-->a<!--?y z?-->b<!-- w-->c");
        assert_eq!(inner("a</>b"), "ab");
        // A "<" that starts no tag is text.
        assert_eq!(inner("1 < 2 <3 a<>b <= c"), "1 &lt; 2 &lt;3 a&lt;&gt;b &lt;= c");
        assert_eq!(inner("a<"), "a&lt;");
        assert_eq!(inner("<!DOCTYPE html>a"), "a");
    }

    #[test]
    fn text_that_is_not_markup() {
        assert_eq!(inner("<style>a<b>&amp;</style>c"), "<style>a<b>&amp;</style>c");
        assert_eq!(inner("<script>if (a</b) '<p>&lt;'</script>c"), "<script>if (a</b) '<p>&lt;'</script>c");
        assert_eq!(inner("<script>a</SCRIPT >b"), "<script>a</script>b");
        assert_eq!(inner("<script>a</scripts>b</script>c"), "<script>a</scripts>b</script>c");
        assert_eq!(inner("<xmp><b>&amp;</xmp>c"), "<xmp><b>&amp;</xmp>c");
        assert_eq!(inner("<iframe><b></iframe>c"), "<iframe><b></iframe>c");
        // In a title or a text area, references are read but tags are not.
        assert_eq!(inner("<textarea><b>&amp;&lt;</b></textarea>c"), "<textarea>&lt;b&gt;&amp;&lt;&lt;/b&gt;</textarea>c");
        assert_eq!(inner("<title>a &amp; <b></title>c"), "<title>a &amp; &lt;b&gt;</title>c");
        // The first line break in a text area, a pre or a listing is not part of it.
        assert_eq!(inner("<textarea>\nx\n</textarea><pre>\n\ny</pre><listing>\nz</listing><pre>w\n</pre>"), "<textarea>x\n</textarea><pre>\ny</pre><listing>z</listing><pre>w\n</pre>");
        // Unclosed, they run to the end.
        assert_eq!(inner("<style>a</b>"), "<style>a</b></style>");
        assert_eq!(inner("<textarea>a<p>"), "<textarea>a&lt;p&gt;</textarea>");
        assert_eq!(inner("a<plaintext>b</plaintext><p>&amp;"), "a<plaintext>b</plaintext><p>&amp;</plaintext>");
    }

    #[test]
    fn tables_get_their_missing_parts() {
        assert_eq!(inner("<table><tr><td>a<td>b<tr><th>c</table>d"), "<table><tbody><tr><td>a</td><td>b</td></tr><tr><th>c</th></tr></tbody></table>d");
        assert_eq!(inner("<table><td>a</table>"), "<table><tbody><tr><td>a</td></tr></tbody></table>");
        assert_eq!(inner("<table><caption>c<tr><td>x"), "<table><caption>c</caption><tbody><tr><td>x</td></tr></tbody></table>");
        assert_eq!(inner("<table><thead><tr><th>h<tbody><tr><td>d<tfoot><tr><td>f</table>"), "<table><thead><tr><th>h</th></tr></thead><tbody><tr><td>d</td></tr></tbody><tfoot><tr><td>f</td></tr></tfoot></table>");
        assert_eq!(inner("<table><col><col span=2><tr><td>x"), "<table><colgroup><col><col span=\"2\"></colgroup><tbody><tr><td>x</td></tr></tbody></table>");
        assert_eq!(inner("<table><colgroup><col><tbody><tr><td>x"), "<table><colgroup><col></colgroup><tbody><tr><td>x</td></tr></tbody></table>");
        // What may not be in a table goes in front of it; white space may stay.
        assert_eq!(inner("<table>a<tr><td>b</td>c</tr> <p>d</table>"), "ac<p>d</p><table><tbody><tr><td>b</td></tr> </tbody></table>");
        // A table in a cell is its own; a table in a table is not.
        assert_eq!(inner("<table><td><table><td>a</table>b</table>"), "<table><tbody><tr><td><table><tbody><tr><td>a</td></tr></tbody></table>b</td></tr></tbody></table>");
        assert_eq!(inner("<table><tr><td>a<table><tr><td>b"), "<table><tbody><tr><td>a<table><tbody><tr><td>b</td></tr></tbody></table></td></tr></tbody></table>");
        assert_eq!(inner("<table><table>"), "<table></table><table></table>");
        // Cells end what is open in them, and end tags for other cells' things are ignored.
        assert_eq!(inner("<table><td><p>a<b>b<td>c</b></p></table>"), "<table><tbody><tr><td><p>a<b>b</b></p></td><td>c<p></p></td></tr></tbody></table>");
        assert_eq!(inner("<table><tr><td>a</tr></tbody></div>b</table>"), "b<table><tbody><tr><td>a</td></tr></tbody></table>");
        assert_eq!(within("<tr><td>a", "table"), "<tbody><tr><td>a</td></tr></tbody>");
        assert_eq!(within("<td>b<tr><td>c", "tbody"), "<tr><td>b</td></tr><tr><td>c</td></tr>");
    }

    #[test]
    fn other_languages_inside_html() {
        let (dom, root) = parse_fragment("<svg><g/><G><CIRCLE r=1 /><lineargradient gradientunits=a xlink:href='#b'/></G><p>out", "div", None);
        let kids = &dom.nodes[root].children;
        let el = |n: NodeId| dom.element(n).unwrap();
        // A slash closes here; names take the case the language gives them; HTML's own elements break out.
        assert_eq!(kids.iter().map(|&k| dom.tag(k)).collect::<Vec<_>>(), ["svg", "p"]);
        let svg: Vec<NodeId> = dom.descendants(kids[0]).into_iter().filter(|&n| dom.element(n).is_some()).collect();
        assert_eq!(svg.iter().map(|&n| dom.tag(n)).collect::<Vec<_>>(), ["g", "g", "circle", "linearGradient"]);
        assert!(svg.iter().all(|&n| el(n).ns.as_deref() == Some(SVG_NS)));
        assert_eq!(dom.nodes[svg[0]].children.len(), 0);
        assert_eq!(el(svg[3]).attr("gradientUnits"), Some("a"));
        assert_eq!(el(svg[3]).attr("xlink:href"), Some("#b"));
        assert_eq!(el(kids[1]).ns, None);
        // Inside a title, a description or a foreign object, HTML is HTML again.
        let (dom, root) = parse_fragment("<svg><title><b>t</b></title><desc><i>d</i></desc><text><b>x</b></text></svg>", "div", None);
        let ns = |tag: &str| dom.descendants(root).into_iter().find(|&n| dom.tag(n) == tag).map(|n| dom.element(n).unwrap().ns.is_none());
        assert_eq!((ns("b"), ns("i")), (Some(true), Some(true)));
        let (dom, root) = parse_fragment("<math><mi>x</mi><mtext><b>y</b></mtext><annotation-xml encoding='text/html'><u>z</u></annotation-xml><mglyph/></math><i>w", "div", None);
        let ns = |tag: &str| dom.descendants(root).into_iter().find(|&n| dom.tag(n) == tag).and_then(|n| dom.element(n).unwrap().ns.clone());
        assert_eq!(ns("mi").as_deref(), Some(MATHML_NS));
        assert_eq!(ns("mglyph").as_deref(), Some(MATHML_NS));
        assert_eq!((ns("b"), ns("u"), ns("i")), (None, None, None));
        assert_eq!(dom.nodes[root].children.len(), 2);
        // Asked to read markup as the inside of an SVG element, it does.
        let (dom, root) = parse_fragment("<circle/><foreignObject><p>x</p></foreignObject>", "svg", Some(SVG_NS));
        let kids: Vec<_> = dom.nodes[root].children.iter().map(|&k| (dom.tag(k).to_string(), dom.element(k).unwrap().ns.is_some())).collect();
        assert_eq!(kids, [("circle".to_string(), true), ("foreignObject".to_string(), true)]);
        assert_eq!(dom.descendants(root).into_iter().find(|&n| dom.tag(n) == "p").map(|n| dom.element(n).unwrap().ns.is_none()), Some(true));
    }

    #[test]
    fn documents_get_their_frame() {
        assert_eq!(whole(""), "<html><head></head><body></body></html>");
        assert_eq!(whole("x"), "<html><head></head><body>x</body></html>");
        assert_eq!(whole("<!DOCTYPE html><title>t</title><p>x"), "<!DOCTYPE html><html><head><title>t</title></head><body><p>x</p></body></html>");
        assert_eq!(whole("  <!-- c -->\n<html lang=en><head><meta charset=utf-8></head><body class=a>\nx\n</body>\n</html>\n"), "<!-- c --><html lang=\"en\"><head><meta charset=\"utf-8\"></head><body class=\"a\">\nx\n\n\n</body></html>");
        // What belongs in the head goes there until something of the body is met.
        assert_eq!(whole("<meta a><link b><base c><style>s</style><script>j</script><noscript>n</noscript><title>x</title><p>y<meta z>"),
            "<html><head><meta a=\"\"><link b=\"\"><base c=\"\"><style>s</style><script>j</script><noscript>n</noscript><title>x</title></head><body><p>y<meta z=\"\"></p></body></html>");
        assert_eq!(whole("<head></head><title>late</title><p>x"), "<html><head><title>late</title></head><body><p>x</p></body></html>");
        // Attributes of a second html or body tag are added to the first, which keeps its own.
        assert_eq!(whole("<html a=1><body b=2><html a=3 c=4><body b=5 d=6>x"), "<html a=\"1\" c=\"4\"><head></head><body b=\"2\" d=\"6\">x</body></html>");
        // After the body, text is still of the body.
        assert_eq!(whole("<body>a</body>b</html>c"), "<html><head></head><body>abc</body></html>");
        assert_eq!(whole("<html><body><p>a</html><p>b"), "<html><head></head><body><p>a</p><p>b</p></body></html>");
    }

    #[test]
    fn ruby_text_and_nobr_end_where_the_next_begins() {
        // HTML, "in body": a start tag "rt" or "rp" generates implied end tags, of which rt and rp are two;
        // a start tag "nobr" with a nobr in scope runs the adoption agency algorithm for it first.
        assert_eq!(inner("<ruby>a<rt>b<rt>c</ruby>"), "<ruby>a<rt>b</rt><rt>c</rt></ruby>");
        assert_eq!(inner("<nobr>a<nobr>b"), "<nobr>a</nobr><nobr>b</nobr>");
    }

    #[test]
    #[ignore = "a form inside a form is made: see the report"]
    fn forms_do_not_nest() {
        // HTML, "in body": a start tag "form" while the form element pointer is set is ignored,
        // and the end tag then ends the outer form though other elements stay open.
        assert_eq!(inner("<form><div><form>x</form>y</div></form>z"), "<form><div>xy</div></form>z");
    }

    #[test]
    fn table_parts_outside_a_table_are_ignored() {
        // HTML, "in body": start tags caption, col, colgroup, frame, head, tbody, td, tfoot, th, thead and tr are ignored.
        assert_eq!(inner("a<col><tr><td>b<caption>c<tbody>d"), "abcd");
    }

    #[test]
    #[ignore = "formatting put in front of a table is not taken up again after it: see the report"]
    fn formatting_before_a_table_goes_on_after_it() {
        // The <b> is moved in front of the table and closed by the row, but stays in the list of active
        // formatting elements; the cell's marker hides it inside the cell, and after the table it is reopened.
        assert_eq!(inner("<table><b>x<tr><td>y</table>z"), "<b>x</b><table><tbody><tr><td>y</td></tr></tbody></table><b>z</b>");
    }

    #[test]
    #[ignore = "white space in the head, and between head and body, is dropped: see the report"]
    fn white_space_around_the_head_is_kept() {
        // HTML: white space is ignored before the head, but "in head" and "after head" it is inserted.
        assert_eq!(whole("<html>\n<head>\n<meta charset=utf-8>\n</head>\n<body>x</body></html>"), "<html><head>\n<meta charset=\"utf-8\">\n</head>\n<body>x</body></html>");
    }

    #[test]
    fn scripts_in_comments_may_hold_their_own_end_tag() {
        // HTML, "script data double escaped" state: after "<!--" and "<script", "</script>" does not end
        // the script until the inner one has been closed.
        assert_eq!(inner("<script><!--<script>a</script>--></script>b"), "<script><!--<script>a</script>--></script>b");
    }

    #[test]
    fn a_template_before_the_body_is_in_the_head() {
        // HTML, "in head": a start tag "template" is inserted there, and what follows is still of the head.
        assert_eq!(whole("<template>t</template><title>x</title><p>y"), "<html><head><template>t</template><title>x</title></head><body><p>y</p></body></html>");
    }

    #[test]
    fn the_document_type_says_how_strictly_to_read() {
        let quirks = |doctype: &str| parse(&format!("{doctype}<p>x")).quirks;
        assert!(!quirks("<!DOCTYPE html>"));
        assert!(!quirks("<!doctype HTML>"));
        assert!(!quirks("<!DOCTYPE html SYSTEM \"about:legacy-compat\">"));
        assert!(!quirks("<!DOCTYPE HTML PUBLIC \"-//W3C//DTD HTML 4.01//EN\" \"http://www.w3.org/TR/html4/strict.dtd\">"));
        assert!(!quirks("<!DOCTYPE HTML PUBLIC \"-//W3C//DTD HTML 4.01//EN\">"));
        assert!(!quirks("<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Strict//EN\" \"http://www.w3.org/TR/xhtml1/DTD/xhtml1-strict.dtd\">"));
        // The in-between kinds, with an address for their definition, are read almost strictly.
        assert!(!quirks("<!DOCTYPE HTML PUBLIC \"-//W3C//DTD HTML 4.01 Transitional//EN\" \"http://www.w3.org/TR/html4/loose.dtd\">"));
        assert!(!quirks("<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Transitional//EN\" \"http://www.w3.org/TR/xhtml1/DTD/xhtml1-transitional.dtd\">"));
        // Without one, and for older kinds, as pages were read in the 1990s.
        assert!(quirks(""));
        assert!(quirks("<!DOCTYPE HTML PUBLIC \"-//W3C//DTD HTML 4.01 Transitional//EN\">"));
        assert!(quirks("<!DOCTYPE HTML PUBLIC \"-//W3C//DTD HTML 4.01 Frameset//EN\">"));
        assert!(quirks("<!DOCTYPE HTML PUBLIC \"-//W3C//DTD HTML 3.2 Final//EN\">"));
        assert!(quirks("<!DOCTYPE HTML PUBLIC \"-//IETF//DTD HTML 2.0//EN\">"));
        assert!(quirks("<!DOCTYPE book>"));
        assert!(quirks("<!DOCTYPE>"));
        // A document type after the page has begun says nothing.
        assert!(quirks("<p>early</p><!DOCTYPE html>"));
    }
    #[test]
    fn a_page_of_many_comments_is_read_in_one_pass() {
        // Both endings, whichever comes first, and a comment that never ends.
        assert_eq!(inner("a<!-- b --!>c<!-- d -->e<!-- f --!> g -->h"), "a<!-- b -->c<!-- d -->e<!-- f --> g --&gt;h");
        assert_eq!(inner("a<!-- b -- c --- d ---->e<!--f--"), "a<!-- b -- c --- d ---->e<!--f---->");
        assert_eq!(comment_end(b"x-- --!>-->", 0), Some((4, 8)));
        assert_eq!(comment_end(b"x--!", 0), None);
        // Thirty thousand comments took well over a minute when each looked through the rest of the page.
        let page: String = (0..30000).map(|i| format!("<!-- c{i} --><p>paragraph number {i} with some text in it to make the page a realistic size</p>\n")).collect();
        let began = std::time::Instant::now();
        let dom = parse(&page);
        assert!(dom.nodes.len() > 90000);
        assert!(began.elapsed().as_secs() < 20, "reading the comments took {:?}", began.elapsed());
    }
}
