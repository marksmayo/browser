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

fn is_heading(t: &str) -> bool {
    matches!(t, "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
}

pub fn parse(src: &str) -> Dom {
    let mut p = Parser { s: src.as_bytes(), src, pos: 0, dom: Dom::new(), stack: Vec::new(), html: None, head: None, body: None, text: String::new(), saw_doctype: false };
    p.run();
    p.flush_text();
    p.ensure_body();
    if !p.saw_doctype {
        p.dom.quirks = true;
    }
    p.dom
}

struct Parser<'a> {
    s: &'a [u8],
    src: &'a str,
    pos: usize,
    dom: Dom,
    stack: Vec<NodeId>,
    html: Option<NodeId>,
    head: Option<NodeId>,
    body: Option<NodeId>,
    text: String,
    saw_doctype: bool,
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
                let c = self.dom.create(NodeData::Comment(text.to_string()));
                let parent = self.stack.last().copied().unwrap_or(Dom::ROOT);
                self.dom.append(parent, c);
                self.pos = end;
            } else if rest.len() > 2 && rest[1] == b'!' {
                self.flush_text();
                let end = find(self.s, self.pos, b">").unwrap_or(n - 1);
                let decl = &self.src[self.pos + 2..end];
                if decl.len() >= 7 && decl[..7].eq_ignore_ascii_case("doctype") {
                    self.doctype(decl[7..].trim());
                }
                self.pos = end + 1;
            } else if rest.len() > 1 && rest[1] == b'?' {
                self.flush_text();
                self.pos = find(self.s, self.pos, b">").map(|e| e + 1).unwrap_or(n);
            } else if rest.len() > 2 && rest[1] == b'/' && rest[2].is_ascii_alphabetic() {
                self.flush_text();
                self.pos += 2;
                let name = self.read_name();
                // Skip anything up to '>'.
                self.pos = find(self.s, self.pos, b">").map(|e| e + 1).unwrap_or(n);
                self.end_tag(&name);
            } else if rest.len() > 1 && rest[1] == b'/' {
                // Bogus end tag such as "</>" or "</ x>": drop it.
                self.pos = find(self.s, self.pos, b">").map(|e| e + 1).unwrap_or(n);
            } else if rest.len() > 1 && rest[1].is_ascii_alphabetic() {
                self.flush_text();
                self.pos += 1;
                let name = self.read_name();
                let (attrs, self_closing) = self.read_attrs();
                self.start_tag(&name, attrs, self_closing);
            } else {
                self.text.push('<');
                self.pos += 1;
            }
        }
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
        if self.body.is_none() {
            if ws_only {
                return;
            }
            // Inside a head element such as <title> the text belongs there.
            if !(self.stack.len() > 2) {
                self.ensure_body();
            }
        } else if ws_only && matches!(self.cur_tag(), "table" | "tbody" | "thead" | "tfoot" | "tr" | "html" | "colgroup") {
            return;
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

    fn pop_to(&mut self, tag: &str) {
        while let Some(n) = self.stack.pop() {
            if self.dom.tag(n) == tag {
                break;
            }
        }
        if self.stack.is_empty() {
            // Never lose the root; html/body stay open for the whole parse.
            if let Some(h) = self.html {
                self.stack.push(h);
            }
            if let Some(b) = self.body {
                self.stack.push(b);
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
        while self.stack.len() > 2 && !tags.contains(&self.cur_tag()) {
            self.stack.pop();
        }
    }

    fn in_table_part(&self) -> bool {
        self.stack.iter().rev().any(|&n| matches!(self.dom.tag(n), "table"))
    }

    fn start_tag(&mut self, name: &str, attrs: Vec<(String, String)>, self_closing: bool) {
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

        if self.body.is_none() && HEAD_ONLY.contains(&name) {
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
                self.stack.push(n);
                return;
            }
            self.stack.truncate(1);
            return;
        }
        if self.body.is_none() {
            self.ensure_body();
        }

        if CLOSES_P.contains(&name) {
            self.close_p();
        }
        match name {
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
                // An open <a> is implicitly closed by a new one.
                for &n in self.stack.iter().rev() {
                    let t = self.dom.tag(n);
                    if t == "a" {
                        self.pop_to("a");
                        break;
                    }
                    if SCOPE.contains(&t) || t == "div" || t == "p" {
                        break;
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

        let n = self.insert(name, attrs);
        if VOID.contains(&name) {
            return;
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
        // "/>" only self-closes foreign (SVG/MathML) elements.
        if self_closing && self.stack.iter().any(|&a| matches!(self.dom.tag(a), "svg" | "math")) {
            return;
        }
        self.stack.push(n);
        if matches!(name, "pre" | "listing" | "textarea") && self.s.get(self.pos) == Some(&b'\n') {
            self.pos += 1;
        }
    }

    fn close_list_item(&mut self, tags: &[&str]) {
        for i in (0..self.stack.len()).rev() {
            let t = self.dom.tag(self.stack[i]);
            if tags.contains(&t) {
                self.stack.truncate(i);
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
        match name {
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
                if self.body.is_none() {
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
        if self.body.is_none() {
            // End tag for a head-level element (e.g. </noscript>).
            if self.stack.len() > 1 && self.cur_tag() == name {
                self.stack.pop();
            }
            return;
        }
        if is_heading(name) {
            for i in (2..self.stack.len()).rev() {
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
        for i in (2..self.stack.len()).rev() {
            let t = self.dom.tag(self.stack[i]);
            if t == name {
                self.stack.truncate(i);
                return;
            }
            if table_part {
                if t == "table" {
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
    let name = &s[..i];
    let has_semi = b.get(i) == Some(&b';');
    if has_semi {
        if let Some(v) = named_entity(name) {
            return (v.to_string(), i + 1);
        }
    }
    // Legacy entities that work without a trailing semicolon; match the longest prefix.
    for len in (2..=name.len().min(6)).rev() {
        let cand = &name[..len];
        if LEGACY.contains(&cand) {
            if let Some(v) = named_entity(cand) {
                if in_attr && (len < name.len() || b.get(len) == Some(&b'=')) {
                    break;
                }
                return (v.to_string(), len);
            }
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

const LEGACY: &[&str] = &[
    "amp", "lt", "gt", "quot", "nbsp", "copy", "reg", "AMP", "LT", "GT", "QUOT", "COPY", "REG", "deg", "middot",
    "laquo", "raquo", "para", "sect", "times", "pound", "yen", "cent", "eacute", "egrave", "agrave", "aacute",
    "uuml", "ouml", "auml", "szlig", "ccedil", "ntilde",
];

fn named_entity(name: &str) -> Option<&'static str> {
    Some(match name {
        "amp" | "AMP" => "&",
        "lt" | "LT" => "<",
        "gt" | "GT" => ">",
        "quot" | "QUOT" => "\"",
        "apos" => "'",
        "nbsp" => "\u{A0}",
        "copy" | "COPY" => "\u{A9}",
        "reg" | "REG" => "\u{AE}",
        "trade" => "\u{2122}",
        "hellip" => "\u{2026}",
        "mdash" => "\u{2014}",
        "ndash" => "\u{2013}",
        "lsquo" => "\u{2018}",
        "rsquo" => "\u{2019}",
        "ldquo" => "\u{201C}",
        "rdquo" => "\u{201D}",
        "sbquo" => "\u{201A}",
        "bdquo" => "\u{201E}",
        "laquo" => "\u{AB}",
        "raquo" => "\u{BB}",
        "lsaquo" => "\u{2039}",
        "rsaquo" => "\u{203A}",
        "bull" => "\u{2022}",
        "middot" => "\u{B7}",
        "deg" => "\u{B0}",
        "plusmn" => "\u{B1}",
        "times" => "\u{D7}",
        "divide" => "\u{F7}",
        "minus" => "\u{2212}",
        "le" => "\u{2264}",
        "ge" => "\u{2265}",
        "ne" => "\u{2260}",
        "asymp" => "\u{2248}",
        "infin" => "\u{221E}",
        "micro" => "\u{B5}",
        "para" => "\u{B6}",
        "sect" => "\u{A7}",
        "cent" => "\u{A2}",
        "pound" => "\u{A3}",
        "yen" => "\u{A5}",
        "euro" => "\u{20AC}",
        "curren" => "\u{A4}",
        "iexcl" => "\u{A1}",
        "iquest" => "\u{BF}",
        "frac12" => "\u{BD}",
        "frac14" => "\u{BC}",
        "frac34" => "\u{BE}",
        "sup1" => "\u{B9}",
        "sup2" => "\u{B2}",
        "sup3" => "\u{B3}",
        "larr" => "\u{2190}",
        "uarr" => "\u{2191}",
        "rarr" => "\u{2192}",
        "darr" => "\u{2193}",
        "harr" => "\u{2194}",
        "lArr" => "\u{21D0}",
        "rArr" => "\u{21D2}",
        "check" => "\u{2713}",
        "cross" => "\u{2717}",
        "star" => "\u{2606}",
        "hearts" => "\u{2665}",
        "spades" => "\u{2660}",
        "clubs" => "\u{2663}",
        "diams" => "\u{2666}",
        "ensp" => "\u{2002}",
        "emsp" => "\u{2003}",
        "thinsp" => "\u{2009}",
        "zwnj" => "\u{200C}",
        "zwj" => "\u{200D}",
        "shy" => "\u{AD}",
        "dagger" => "\u{2020}",
        "Dagger" => "\u{2021}",
        "permil" => "\u{2030}",
        "prime" => "\u{2032}",
        "Prime" => "\u{2033}",
        "alpha" => "\u{3B1}",
        "beta" => "\u{3B2}",
        "gamma" => "\u{3B3}",
        "delta" => "\u{3B4}",
        "epsilon" => "\u{3B5}",
        "lambda" => "\u{3BB}",
        "mu" => "\u{3BC}",
        "pi" => "\u{3C0}",
        "sigma" => "\u{3C3}",
        "tau" => "\u{3C4}",
        "phi" => "\u{3C6}",
        "omega" => "\u{3C9}",
        "Delta" => "\u{394}",
        "Omega" => "\u{3A9}",
        "Sigma" => "\u{3A3}",
        "Pi" => "\u{3A0}",
        "agrave" => "\u{E0}",
        "aacute" => "\u{E1}",
        "acirc" => "\u{E2}",
        "atilde" => "\u{E3}",
        "auml" => "\u{E4}",
        "aring" => "\u{E5}",
        "aelig" => "\u{E6}",
        "ccedil" => "\u{E7}",
        "egrave" => "\u{E8}",
        "eacute" => "\u{E9}",
        "ecirc" => "\u{EA}",
        "euml" => "\u{EB}",
        "igrave" => "\u{EC}",
        "iacute" => "\u{ED}",
        "icirc" => "\u{EE}",
        "iuml" => "\u{EF}",
        "ntilde" => "\u{F1}",
        "ograve" => "\u{F2}",
        "oacute" => "\u{F3}",
        "ocirc" => "\u{F4}",
        "otilde" => "\u{F5}",
        "ouml" => "\u{F6}",
        "oslash" => "\u{F8}",
        "ugrave" => "\u{F9}",
        "uacute" => "\u{FA}",
        "ucirc" => "\u{FB}",
        "uuml" => "\u{FC}",
        "yacute" => "\u{FD}",
        "yuml" => "\u{FF}",
        "szlig" => "\u{DF}",
        "Agrave" => "\u{C0}",
        "Aacute" => "\u{C1}",
        "Auml" => "\u{C4}",
        "Aring" => "\u{C5}",
        "AElig" => "\u{C6}",
        "Ccedil" => "\u{C7}",
        "Egrave" => "\u{C8}",
        "Eacute" => "\u{C9}",
        "Ntilde" => "\u{D1}",
        "Ouml" => "\u{D6}",
        "Oslash" => "\u{D8}",
        "Uuml" => "\u{DC}",
        _ => return None,
    })
}
