//! A small non-validating XML parser with namespaces.
//!
//! XML has no error recovery: the first well-formedness error fails the whole parse,
//! and the caller shows an error document instead.

use crate::dom::{Dom, Element, NodeData, NodeId};
use std::rc::Rc;

pub const HTML_NS: &str = "http://www.w3.org/1999/xhtml";
const XML_NS: &str = "http://www.w3.org/XML/1998/namespace";
const XMLNS_NS: &str = "http://www.w3.org/2000/xmlns/";

struct Parser<'a> {
    s: &'a str,
    b: &'a [u8],
    pos: usize,
    dom: Dom,
    /// Namespace bindings in scope: (prefix, uri). The empty prefix is the default namespace.
    scope: Vec<(String, Rc<str>)>,
}

type Res<T> = Result<T, String>;

fn is_name_start(c: char) -> bool {
    c.is_alphabetic() || c == '_' || c == ':'
}

fn is_name_char(c: char) -> bool {
    is_name_start(c) || c.is_numeric() || c == '-' || c == '.' || c == '\u{b7}'
}

fn valid_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r') || (c >= ' ' && c != '\u{fffe}' && c != '\u{ffff}')
}

/// Parse an XML document. The bytes must be UTF-8 (or Latin-1 when the declaration says so).
pub fn parse(bytes: &[u8]) -> Res<Dom> {
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(200)]).to_ascii_lowercase();
    let latin1 = head.starts_with("<?xml") && head.split("?>").next().is_some_and(|d| d.contains("iso-8859-1") || d.contains("windows-1252"));
    let owned;
    let text = if latin1 {
        owned = bytes.iter().map(|&b| b as char).collect::<String>();
        owned.as_str()
    } else {
        std::str::from_utf8(bytes).map_err(|e| format!("invalid UTF-8 at byte {}", e.valid_up_to()))?
    };
    let mut p = Parser { s: text, b: text.as_bytes(), pos: 0, dom: Dom::new(), scope: vec![("xml".into(), XML_NS.into())] };
    p.document()?;
    Ok(p.dom)
}

impl Parser<'_> {
    fn err<T>(&self, msg: &str) -> Res<T> {
        let line = self.s[..self.pos.min(self.s.len())].matches('\n').count() + 1;
        Err(format!("{msg} (line {line})"))
    }

    fn at(&self, lit: &str) -> bool {
        self.b[self.pos.min(self.b.len())..].starts_with(lit.as_bytes())
    }

    fn eat(&mut self, lit: &str) -> bool {
        let ok = self.at(lit);
        if ok {
            self.pos += lit.len();
        }
        ok
    }

    fn ws(&mut self) -> bool {
        let start = self.pos;
        while self.pos < self.b.len() && matches!(self.b[self.pos], b' ' | b'\t' | b'\n' | b'\r') {
            self.pos += 1;
        }
        self.pos > start
    }

    /// Skip to just after `end`, returning the text before it.
    fn until(&mut self, end: &str, what: &str) -> Res<&str> {
        match self.s[self.pos..].find(end) {
            Some(i) => {
                let text = &self.s[self.pos..self.pos + i];
                self.pos += i + end.len();
                Ok(text)
            }
            None => self.err(&format!("unterminated {what}")),
        }
    }

    fn name(&mut self) -> Res<String> {
        let rest = &self.s[self.pos..];
        let mut end = 0;
        for (i, c) in rest.char_indices() {
            if if i == 0 { is_name_start(c) } else { is_name_char(c) } {
                end = i + c.len_utf8();
            } else {
                break;
            }
        }
        if end == 0 {
            return self.err("expected a name");
        }
        self.pos += end;
        Ok(rest[..end].to_string())
    }

    fn document(&mut self) -> Res<()> {
        if self.at("<?xml") && self.b.get(self.pos + 5).is_some_and(|c| c.is_ascii_whitespace()) {
            self.until("?>", "XML declaration")?;
        }
        let mut seen_root = false;
        let mut seen_doctype = false;
        loop {
            self.ws();
            if self.pos >= self.b.len() {
                break;
            }
            if self.at("<!--") {
                self.comment(Dom::ROOT)?;
            } else if self.at("<?") {
                self.pi()?;
            } else if self.at("<!DOCTYPE") {
                if seen_root || seen_doctype {
                    return self.err("misplaced DOCTYPE");
                }
                seen_doctype = true;
                self.doctype()?;
            } else if self.at("<") && !seen_root {
                seen_root = true;
                self.element(Dom::ROOT)?;
            } else {
                return self.err(if seen_root { "content after the root element" } else { "text before the root element" });
            }
        }
        if !seen_root {
            return self.err("no root element");
        }
        Ok(())
    }

    fn doctype(&mut self) -> Res<()> {
        self.pos += "<!DOCTYPE".len();
        let start = self.pos;
        let mut depth = 0;
        let mut quote = 0u8;
        loop {
            let Some(&c) = self.b.get(self.pos) else { return self.err("unterminated DOCTYPE") };
            self.pos += 1;
            if quote != 0 {
                if c == quote {
                    quote = 0;
                }
                continue;
            }
            match c {
                b'"' | b'\'' => quote = c,
                b'[' => depth += 1,
                b']' => depth -= 1,
                b'>' if depth <= 0 => break,
                _ => {}
            }
        }
        // Keep the name and identifiers; the internal subset is not exposed.
        let text = self.s[start..self.pos - 1].split('[').next().unwrap_or("").trim().to_string();
        let n = self.dom.create(NodeData::Doctype(text));
        self.dom.append(Dom::ROOT, n);
        Ok(())
    }

    fn comment(&mut self, parent: NodeId) -> Res<()> {
        self.pos += 4;
        let text = self.until("-->", "comment")?.to_string();
        if text.contains("--") || text.ends_with('-') {
            return self.err("\"--\" inside a comment");
        }
        let n = self.dom.create(NodeData::Comment(text));
        self.dom.append(parent, n);
        Ok(())
    }

    fn pi(&mut self) -> Res<()> {
        self.pos += 2;
        let target = self.name()?;
        if target.eq_ignore_ascii_case("xml") {
            return self.err("misplaced XML declaration");
        }
        self.until("?>", "processing instruction")?;
        Ok(())
    }

    /// Expand an entity or character reference; `self.pos` is just after the '&'.
    fn reference(&mut self, out: &mut String) -> Res<()> {
        let body = self.until(";", "entity reference")?.to_string();
        let c = match body.as_str() {
            "lt" => '<',
            "gt" => '>',
            "amp" => '&',
            "quot" => '"',
            "apos" => '\'',
            _ => {
                let code = if let Some(hex) = body.strip_prefix("#x") {
                    u32::from_str_radix(hex, 16).ok()
                } else if let Some(dec) = body.strip_prefix('#') {
                    dec.parse().ok()
                } else {
                    None
                };
                match code.and_then(char::from_u32).filter(|c| valid_char(*c)) {
                    Some(c) => c,
                    None => return self.err(&format!("undefined entity &{body};")),
                }
            }
        };
        out.push(c);
        Ok(())
    }

    fn resolve(&self, prefix: &str) -> Option<Rc<str>> {
        self.scope.iter().rev().find(|(p, _)| p == prefix).map(|(_, u)| u.clone())
    }

    fn element(&mut self, parent: NodeId) -> Res<()> {
        self.pos += 1;
        let qname = self.name()?;
        let mut attrs: Vec<(String, String)> = Vec::new();
        let self_closing;
        loop {
            let space = self.ws();
            if self.eat("/>") {
                self_closing = true;
                break;
            }
            if self.eat(">") {
                self_closing = false;
                break;
            }
            if !space {
                return self.err("expected whitespace between attributes");
            }
            let name = self.name()?;
            self.ws();
            if !self.eat("=") {
                return self.err("attribute without a value");
            }
            self.ws();
            let quote = match self.b.get(self.pos) {
                Some(&q @ (b'"' | b'\'')) => q,
                _ => return self.err("attribute value must be quoted"),
            };
            self.pos += 1;
            let mut value = String::new();
            loop {
                let Some(c) = self.s[self.pos..].chars().next() else { return self.err("unterminated attribute value") };
                self.pos += c.len_utf8();
                match c {
                    _ if c as u32 == quote as u32 => break,
                    '<' => return self.err("'<' in an attribute value"),
                    '&' => self.reference(&mut value)?,
                    '\t' | '\n' | '\r' => value.push(' '),
                    _ if !valid_char(c) => return self.err("invalid character"),
                    _ => value.push(c),
                }
            }
            if attrs.iter().any(|(k, _)| *k == name) {
                return self.err(&format!("duplicate attribute {name}"));
            }
            attrs.push((name, value));
        }
        // Namespace declarations on this element apply to it and its descendants.
        let mark = self.scope.len();
        for (k, v) in &attrs {
            if k == "xmlns" {
                self.scope.push((String::new(), v.as_str().into()));
            } else if let Some(prefix) = k.strip_prefix("xmlns:") {
                if v.is_empty() || prefix == "xmlns" || (prefix == "xml") != (v == XML_NS) || v == XMLNS_NS {
                    return self.err("invalid namespace declaration");
                }
                self.scope.push((prefix.to_string(), v.as_str().into()));
            }
        }
        let (prefix, local) = match qname.split_once(':') {
            Some((p, l)) if !p.is_empty() && !l.is_empty() && !l.contains(':') => (p, l),
            Some(_) => return self.err("malformed qualified name"),
            None => ("", qname.as_str()),
        };
        let uri = match self.resolve(prefix) {
            Some(u) => u,
            None if prefix.is_empty() => "".into(),
            None => return self.err(&format!("unbound namespace prefix {prefix}")),
        };
        for (k, _) in &attrs {
            if let Some((p, _)) = k.split_once(':') {
                if p != "xmlns" && self.resolve(p).is_none() {
                    return self.err(&format!("unbound namespace prefix {p}"));
                }
            }
        }
        let mut el = if &*uri == HTML_NS { Element::new(local, attrs) } else { Element::new(&qname, attrs) };
        if &*uri != HTML_NS {
            el.ns = Some(uri);
        }
        let node = self.dom.create(NodeData::Element(el));
        self.dom.append(parent, node);
        if !self_closing {
            self.content(node)?;
            // content() stops just after "</".
            let close = self.name()?;
            if close != qname {
                return self.err(&format!("mismatched end tag: expected </{qname}>, found </{close}>"));
            }
            self.ws();
            if !self.eat(">") {
                return self.err("malformed end tag");
            }
        }
        self.scope.truncate(mark);
        Ok(())
    }

    fn content(&mut self, parent: NodeId) -> Res<()> {
        let mut text = String::new();
        loop {
            let Some(c) = self.s[self.pos..].chars().next() else { return self.err("unclosed element") };
            if c == '<' {
                if self.at("<![CDATA[") {
                    self.pos += 9;
                    let data = self.until("]]>", "CDATA section")?.to_string();
                    text.push_str(&data);
                    continue;
                }
                if !text.is_empty() {
                    let n = self.dom.create(NodeData::Text(std::mem::take(&mut text)));
                    self.dom.append(parent, n);
                }
                if self.eat("</") {
                    return Ok(());
                }
                if self.at("<!--") {
                    self.comment(parent)?;
                } else if self.at("<?") {
                    self.pi()?;
                } else {
                    self.element(parent)?;
                }
                continue;
            }
            self.pos += c.len_utf8();
            match c {
                '&' => self.reference(&mut text)?,
                '\r' => {
                    if !self.at("\n") {
                        text.push('\n');
                    }
                }
                _ if !valid_char(c) => return self.err("invalid character"),
                _ => {
                    if c == '>' && text.ends_with("]]") {
                        return self.err("\"]]>\" in text");
                    }
                    text.push(c);
                }
            }
        }
    }
}
