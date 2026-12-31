//! A small non-validating XML parser with namespaces.
//!
//! XML has no error recovery: reading ends at the first well-formedness error. What was read before
//! it is kept, for those who show it, and the error says where it is.
//!
//! What comes from outside is not trusted: nothing a document type names is fetched, entities
//! may only expand to so much, and neither they nor elements may nest without end.

use crate::dom::{Dom, Element, NodeData, NodeId};
use crate::map::{HashMap, HashSet};
use std::rc::Rc;

pub const HTML_NS: &str = "http://www.w3.org/1999/xhtml";
pub const XML_NS: &str = "http://www.w3.org/XML/1998/namespace";
pub const XMLNS_NS: &str = "http://www.w3.org/2000/xmlns/";

/// How deep elements may be in one another. Other browsers stop at as many.
const MAX_DEPTH: usize = 5000;
/// How deep entities may be in one another.
const MAX_ENTITY_DEPTH: usize = 40;
/// How much text entities may expand to, all together: this much, or this many times the document.
const MAX_EXPANSION: usize = 1 << 20;
const MAX_GROWTH: usize = 10;

/// What is wrong with a document, and where: line and column count from 1.
#[derive(Clone, Debug, PartialEq)]
pub struct Error {
    pub message: String,
    pub line: usize,
    pub column: usize,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{} (line {})", self.message, self.line)
    }
}

/// What came of reading a document: the tree as far as it goes, and what ended it early.
pub struct Read {
    pub dom: Dom,
    pub error: Option<Error>,
}

/// A text being read: the document, or the replacement text of an entity in it.
struct Input {
    text: Rc<str>,
    pos: usize,
    /// The entity it is the text of, and how many elements were open where it was referred to.
    entity: Option<(String, usize)>,
}

#[derive(Clone)]
enum Entity {
    Text(Rc<str>),
    /// Kept elsewhere, and so not read.
    Outside,
    /// Not of XML text, which may only be named in attributes.
    Unparsed,
}

struct Open {
    /// Where what is in it goes: the element, or for a template its contents.
    into: NodeId,
    qname: String,
    line: usize,
    /// How many namespace bindings there were before it.
    scope: usize,
}

struct Parser {
    s: Rc<str>,
    pos: usize,
    /// The texts around the one being read.
    outer: Vec<Input>,
    entity: Option<(String, usize)>,
    dom: Dom,
    open: Vec<Open>,
    root: NodeId,
    /// Namespace bindings in scope: (prefix, uri). The empty prefix is the default namespace.
    scope: Vec<(String, Rc<str>)>,
    entities: HashMap<String, Entity>,
    parameters: HashMap<String, Entity>,
    /// Values for attributes that are not written, by element.
    defaults: HashMap<String, Vec<(String, Option<String>, bool)>>,
    /// The document type is one of XHTML's, whose entities are known.
    xhtml: bool,
    /// There are declarations that were not read: a name that is not known may be declared there.
    unread: bool,
    grown: usize,
    room: usize,
    /// How far the lines have been counted, and what they came to.
    counted: (usize, usize),
}

type Res<T> = Result<T, String>;

fn is_name_start(c: char) -> bool {
    matches!(c, ':' | '_' | 'A'..='Z' | 'a'..='z' | '\u{C0}'..='\u{D6}' | '\u{D8}'..='\u{F6}' | '\u{F8}'..='\u{2FF}' | '\u{370}'..='\u{37D}' | '\u{37F}'..='\u{1FFF}'
        | '\u{200C}'..='\u{200D}' | '\u{2070}'..='\u{218F}' | '\u{2C00}'..='\u{2FEF}' | '\u{3001}'..='\u{D7FF}' | '\u{F900}'..='\u{FDCF}' | '\u{FDF0}'..='\u{FFFD}' | '\u{10000}'..='\u{EFFFF}')
}

fn is_name_char(c: char) -> bool {
    is_name_start(c) || matches!(c, '-' | '.' | '0'..='9' | '\u{B7}' | '\u{300}'..='\u{36F}' | '\u{203F}'..='\u{2040}')
}

/// Is this a name, as elements and attributes have?
pub fn is_name(s: &str) -> bool {
    s.chars().next().is_some_and(is_name_start) && s.chars().all(is_name_char)
}

pub fn valid_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r') || (c >= ' ' && c != '\u{fffe}' && c != '\u{ffff}')
}

fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

/// The public identifiers whose documents may use the entities of XHTML and MathML without declaring them (HTML, 14.2).
const XHTML_IDS: [&str; 11] = [
    "-//W3C//DTD XHTML 1.0 Transitional//EN",
    "-//W3C//DTD XHTML 1.1//EN",
    "-//W3C//DTD XHTML 1.0 Strict//EN",
    "-//W3C//DTD XHTML 1.0 Frameset//EN",
    "-//W3C//DTD XHTML Basic 1.0//EN",
    "-//W3C//DTD XHTML 1.1 plus MathML 2.0//EN",
    "-//W3C//DTD XHTML 1.1 plus MathML 2.0 plus SVG 1.1//EN",
    "-//W3C//DTD MathML 2.0//EN",
    "-//WAPFORUM//DTD XHTML Mobile 1.0//EN",
    "-//WAPFORUM//DTD XHTML Mobile 1.1//EN",
    "-//WAPFORUM//DTD XHTML Mobile 1.2//EN",
];

/// The value of a pseudo-attribute, as in an XML declaration or a style sheet instruction. `None` if
/// there is no such, or what is before it is not made of such.
pub fn pseudo_attr(data: &str, name: &str) -> Option<String> {
    let mut rest = data.trim_start_matches(is_space);
    while !rest.is_empty() {
        let end = rest.find(|c| is_space(c) || c == '=')?;
        let key = &rest[..end];
        rest = rest[end..].trim_start_matches(is_space).strip_prefix('=')?.trim_start_matches(is_space);
        let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let close = rest[1..].find(quote)? + 1;
        if key == name {
            let value = &rest[1..close];
            return Some(value.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&"));
        }
        rest = rest[close + 1..].trim_start_matches(is_space);
    }
    None
}

/// Turn the bytes of a document into text, and name the encoding they are in. A byte order mark
/// says most, then the content type, then the XML declaration; without any it is UTF-8.
pub fn decode(bytes: &[u8], content_type: &str) -> Result<(String, &'static str), Error> {
    let error = |message: String, before: &[u8]| {
        let line = before.iter().filter(|b| **b == b'\n').count() + 1;
        let column = before.iter().rev().take_while(|b| **b != b'\n').count() + 1;
        Error { message, line, column }
    };
    let utf16 = |bytes: &[u8], little: bool| -> Result<(String, &'static str), Error> {
        let units: Vec<u16> = bytes.chunks_exact(2).map(|p| if little { u16::from_le_bytes([p[0], p[1]]) } else { u16::from_be_bytes([p[0], p[1]]) }).collect();
        let text = String::from_utf16(&units).ok().filter(|_| bytes.len() % 2 == 0).ok_or_else(|| error("this is not UTF-16".into(), &[]))?;
        Ok((text, if little { "UTF-16LE" } else { "UTF-16BE" }))
    };
    let utf8 = |bytes: &[u8]| match std::str::from_utf8(bytes) {
        Ok(s) => Ok((s.to_string(), "UTF-8")),
        Err(e) => Err(error("invalid UTF-8: the document says, or by saying nothing means, that it is in that encoding".into(), &bytes[..e.valid_up_to()])),
    };
    match bytes {
        [0xEF, 0xBB, 0xBF, rest @ ..] => return utf8(rest),
        [0xFF, 0xFE, rest @ ..] => return utf16(rest, true),
        [0xFE, 0xFF, rest @ ..] => return utf16(rest, false),
        _ => {}
    }
    let of_type = content_type.split(';').skip(1).find_map(|p| {
        let (k, v) = p.split_once('=')?;
        k.trim().eq_ignore_ascii_case("charset").then(|| v.trim().trim_matches(['"', '\'']).to_string())
    });
    let label = match of_type {
        Some(l) => l,
        None => match bytes {
            // "<?" in sixteen bits to a character.
            [b'<', 0, b'?', 0, ..] => return utf16(bytes, true),
            [0, b'<', 0, b'?', ..] => return utf16(bytes, false),
            _ => {
                let head = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]);
                let declared = head.strip_prefix("<?xml").and_then(|h| h.split_once("?>")).and_then(|(d, _)| pseudo_attr(d, "encoding"));
                // What could be read so far is not in sixteen bits, whatever it says.
                declared.filter(|l| !l.to_ascii_lowercase().starts_with("utf-16")).unwrap_or_else(|| "utf-8".into())
            }
        },
    };
    match label.to_ascii_lowercase().as_str() {
        "utf-8" | "utf8" | "unicode-1-1-utf-8" => utf8(bytes),
        "utf-16" | "utf-16le" | "ucs-2" | "unicode" => utf16(bytes, true),
        "utf-16be" => utf16(bytes, false),
        l => match crate::charsets::find(l) {
            Some((name, upper)) => Ok((crate::charsets::decode(bytes, upper), name)),
            // Where the text keeps to ASCII, what it says it is in makes no odds.
            None if bytes.is_ascii() => utf8(bytes),
            None => Err(error(format!("the encoding {label} is not one this browser reads"), &[])),
        },
    }
}

/// Parse an XML document, or say what is wrong with it.
pub fn parse(bytes: &[u8]) -> Res<Dom> {
    let (text, _) = decode(bytes, "").map_err(|e| e.to_string())?;
    let r = read(&text);
    match r.error {
        Some(e) => Err(e.to_string()),
        None => Ok(r.dom),
    }
}

/// Read a document as far as it is well formed.
pub fn read(text: &str) -> Read {
    let mut p = Parser::new(text);
    let error = p.document().err().map(|m| p.locate(m));
    Read { dom: p.dom, error }
}

/// Read what may stand in an element, where these prefixes mean these namespaces. The answer is
/// the tree and the node in it that holds what was read.
pub fn read_fragment(text: &str, scope: Vec<(String, Rc<str>)>, xhtml: bool) -> Result<(Dom, NodeId), Error> {
    let mut p = Parser::new(text);
    p.scope.extend(scope);
    p.xhtml = xhtml;
    let root = p.dom.create(NodeData::Element(Element::new("#document-fragment", Vec::new())));
    p.root = root;
    match p.content() {
        Ok(()) => Ok((p.dom, root)),
        Err(m) => Err(p.locate(m)),
    }
}

impl Parser {
    fn new(text: &str) -> Parser {
        // Line ends are made one character before anything else looks at them (XML 1.0, 2.11).
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let s: Rc<str> = if text.contains('\r') { text.replace("\r\n", "\n").replace('\r', "\n").into() } else { text.into() };
        Parser {
            room: MAX_EXPANSION.max(s.len().saturating_mul(MAX_GROWTH)),
            s,
            pos: 0,
            outer: Vec::new(),
            entity: None,
            dom: Dom::new(),
            open: Vec::new(),
            root: Dom::ROOT,
            scope: vec![("xml".into(), XML_NS.into())],
            entities: HashMap::default(),
            parameters: HashMap::default(),
            defaults: HashMap::default(),
            xhtml: false,
            unread: false,
            grown: 0,
            counted: (0, 1),
        }
    }

    /// Where reading ended: in the document itself, even if it was in the text of an entity.
    fn place(&self) -> (usize, usize) {
        let (text, pos) = self.outer.first().map_or((&self.s, self.pos), |i| (&i.text, i.pos));
        let mut pos = pos.min(text.len());
        while !text.is_char_boundary(pos) {
            pos -= 1;
        }
        let before = &text[..pos];
        (before.matches('\n').count() + 1, before[before.rfind('\n').map_or(0, |i| i + 1)..].chars().count() + 1)
    }

    /// The line reading has come to, counted on from the last time this was asked.
    fn line(&mut self) -> usize {
        let (text, pos) = self.outer.first().map_or((&self.s, self.pos), |i| (&i.text, i.pos));
        let new = text.as_bytes()[self.counted.0.min(pos)..pos].iter().filter(|b| **b == b'\n').count();
        self.counted = (pos, self.counted.1 + new);
        self.counted.1
    }

    fn locate(&self, message: String) -> Error {
        let (line, column) = self.place();
        Error { message, line, column }
    }

    fn err<T>(&self, msg: impl Into<String>) -> Res<T> {
        Err(msg.into())
    }

    fn at(&self, lit: &str) -> bool {
        self.s.as_bytes()[self.pos..].starts_with(lit.as_bytes())
    }

    fn eat(&mut self, lit: &str) -> bool {
        let ok = self.at(lit);
        if ok {
            self.pos += lit.len();
        }
        ok
    }

    fn peek(&self) -> Option<char> {
        self.s[self.pos..].chars().next()
    }

    fn ws(&mut self) -> bool {
        let start = self.pos;
        while self.s.as_bytes().get(self.pos).is_some_and(|b| is_space(*b as char)) {
            self.pos += 1;
        }
        self.pos > start
    }

    /// Skip to just after `end`, returning the text before it.
    fn until(&mut self, end: &str, what: &str) -> Res<String> {
        let rest = &self.s[self.pos..];
        let Some(i) = rest.find(end) else {
            self.pos = self.s.len();
            return self.err(format!("unterminated {what}"));
        };
        let text = rest[..i].to_string();
        if let Some((at, c)) = text.char_indices().find(|(_, c)| !valid_char(*c)) {
            self.pos += at;
            return self.err(format!("invalid character U+{:04X}", c as u32));
        }
        self.pos += i + end.len();
        Ok(text)
    }

    fn name(&mut self) -> Res<String> {
        let rest = &self.s[self.pos..];
        let end = rest.char_indices().find(|&(i, c)| !(if i == 0 { is_name_start(c) } else { is_name_char(c) })).map_or(rest.len(), |(i, _)| i);
        if end == 0 {
            return self.err("expected a name");
        }
        let name = rest[..end].to_string();
        self.pos += end;
        Ok(name)
    }

    fn quoted(&mut self, what: &str) -> Res<String> {
        let quote = match self.peek() {
            Some(q @ ('"' | '\'')) => q,
            _ => return self.err(format!("{what} must be quoted")),
        };
        self.pos += 1;
        self.until(if quote == '"' { "\"" } else { "'" }, what)
    }

    /// `<?xml version="1.0" encoding="..." standalone="..."?>`, exactly so.
    fn declaration(&mut self) -> Res<()> {
        self.pos += "<?xml".len();
        let mut space = false;
        for (i, key) in ["version", "encoding", "standalone"].into_iter().enumerate() {
            space |= self.ws();
            if !self.at(key) {
                if i == 0 {
                    return self.err("the XML declaration has no version");
                }
                continue;
            }
            if !space {
                return self.err("expected whitespace in the XML declaration");
            }
            self.pos += key.len();
            self.ws();
            if !self.eat("=") {
                return self.err("malformed XML declaration");
            }
            self.ws();
            let v = self.quoted("a value in the XML declaration")?;
            let good = match key {
                "version" => v.strip_prefix("1.").is_some_and(|m| !m.is_empty() && m.bytes().all(|b| b.is_ascii_digit())),
                "encoding" => v.starts_with(|c: char| c.is_ascii_alphabetic()) && v.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-')),
                _ => matches!(v.as_str(), "yes" | "no"),
            };
            if !good {
                return self.err(format!("the XML declaration says {key}=\"{v}\""));
            }
            space = false;
        }
        self.ws();
        if !self.eat("?>") {
            return self.err("malformed XML declaration");
        }
        Ok(())
    }

    fn document(&mut self) -> Res<()> {
        if self.at("<?xml") && self.s[self.pos + 5..].starts_with(is_space) {
            self.declaration()?;
        }
        let mut seen_root = false;
        let mut seen_doctype = false;
        loop {
            self.ws();
            if self.pos >= self.s.len() {
                break;
            }
            if self.at("<!--") {
                self.comment(Some(Dom::ROOT))?;
            } else if self.at("<?") {
                self.pi(Some(Dom::ROOT))?;
            } else if self.at("<!DOCTYPE") {
                if seen_root || seen_doctype {
                    return self.err("misplaced DOCTYPE");
                }
                seen_doctype = true;
                self.doctype()?;
            } else if self.at("<") && !seen_root {
                seen_root = true;
                self.element()?;
                self.content()?;
            } else {
                return self.err(if seen_root { "content after the root element" } else { "text before the root element" });
            }
        }
        if !seen_root {
            return self.err("no root element");
        }
        Ok(())
    }

    // ───────────────────────────── the document type ─────────────────────────────

    /// `SYSTEM "..."` or `PUBLIC "..." "..."`: the identifiers. For a notation the second may be left out.
    fn external_id(&mut self, notation: bool) -> Res<Option<(Option<String>, Option<String>)>> {
        let public = self.at("PUBLIC");
        if !public && !self.at("SYSTEM") {
            return Ok(None);
        }
        self.pos += 6;
        if !self.ws() {
            return self.err("expected whitespace before an identifier");
        }
        let mut id = None;
        if public {
            let p = self.quoted("a public identifier")?;
            if !p.chars().all(|c| c.is_ascii_alphanumeric() || " \n-'()+,./:=?;!*#@$_%".contains(c)) {
                return self.err("a character that may not be in a public identifier");
            }
            id = Some(p);
            let space = self.ws();
            if notation && !matches!(self.peek(), Some('"' | '\'')) {
                return Ok(Some((id, None)));
            }
            if !space {
                return self.err("expected whitespace between identifiers");
            }
        }
        Ok(Some((id, Some(self.quoted("a system identifier")?))))
    }

    fn doctype(&mut self) -> Res<()> {
        self.pos += "<!DOCTYPE".len();
        if !self.ws() {
            return self.err("expected whitespace after DOCTYPE");
        }
        let start = self.pos;
        self.name()?;
        self.ws();
        if let Some((public, _)) = self.external_id(false)? {
            self.unread = true;
            self.xhtml = public.is_some_and(|p| XHTML_IDS.contains(&p.split_whitespace().collect::<Vec<_>>().join(" ").as_str()));
        }
        // Keep the name and identifiers; the internal subset is not exposed.
        let text = self.s[start..self.pos].trim().to_string();
        let n = self.dom.create(NodeData::Doctype(text));
        self.dom.append(Dom::ROOT, n);
        self.ws();
        if self.eat("[") {
            self.subset()?;
            self.ws();
        }
        if !self.eat(">") {
            return self.err("malformed DOCTYPE");
        }
        Ok(())
    }

    /// The declarations written in the document type itself, up to and with the "]".
    fn subset(&mut self) -> Res<()> {
        // A parameter entity that is not read may declare anything: what comes after it no longer counts.
        let mut count = true;
        loop {
            self.ws();
            if self.pos >= self.s.len() {
                if self.outer.is_empty() {
                    return self.err("unterminated DOCTYPE");
                }
                self.leave();
                continue;
            }
            if self.outer.is_empty() && self.eat("]") {
                return Ok(());
            }
            if self.eat("%") {
                let name = self.name()?;
                if !self.eat(";") {
                    return self.err("malformed parameter entity reference");
                }
                match self.parameters.get(&name).cloned() {
                    Some(Entity::Text(t)) => self.enter(name, t)?,
                    Some(_) => (self.unread, count) = (true, false),
                    None if self.unread => count = false,
                    None => return self.err(format!("undefined entity %{name};")),
                }
            } else if self.at("<!--") {
                self.comment(None)?;
            } else if self.at("<?") {
                self.pi(None)?;
            } else if self.eat("<!ENTITY") {
                self.entity_declaration(count)?;
            } else if self.eat("<!ATTLIST") {
                self.attlist(count)?;
            } else if self.eat("<!NOTATION") {
                self.ws();
                self.name()?;
                self.ws();
                if self.external_id(true)?.is_none() {
                    return self.err("a notation without an identifier");
                }
                self.end_declaration()?;
            } else if self.eat("<!ELEMENT") {
                if !self.ws() {
                    return self.err("malformed element declaration");
                }
                self.name()?;
                if !self.ws() {
                    return self.err("malformed element declaration");
                }
                let model = self.until(">", "element declaration")?;
                let model = model.trim();
                let depth = model.chars().try_fold(0i32, |d, c| match c {
                    '(' => Some(d + 1),
                    ')' => (d > 0).then(|| d - 1),
                    '<' | '"' | '\'' | '&' => None,
                    _ => Some(d),
                });
                if !(model == "EMPTY" || model == "ANY" || (model.starts_with('(') && depth == Some(0))) {
                    return self.err("malformed element declaration");
                }
            } else {
                return self.err("this may not be in a document type");
            }
        }
    }

    fn end_declaration(&mut self) -> Res<()> {
        self.ws();
        if self.eat(">") { Ok(()) } else { self.err("malformed declaration") }
    }

    fn entity_declaration(&mut self, count: bool) -> Res<()> {
        if !self.ws() {
            return self.err("malformed entity declaration");
        }
        let parameter = self.eat("%");
        if parameter && !self.ws() {
            return self.err("malformed entity declaration");
        }
        let name = self.name()?;
        if name.contains(':') {
            return self.err("a colon in the name of an entity");
        }
        if !self.ws() {
            return self.err("malformed entity declaration");
        }
        let what = if self.external_id(false)?.is_some() {
            let space = self.ws();
            if self.at("NDATA") {
                if parameter || !space {
                    return self.err("malformed entity declaration");
                }
                self.pos += 5;
                self.ws();
                self.name()?;
                Entity::Unparsed
            } else {
                Entity::Outside
            }
        } else {
            let raw = self.quoted("the value of an entity")?;
            Entity::Text(self.entity_value(&raw)?.into())
        };
        self.end_declaration()?;
        if count {
            // The first declaration of a name is the one that holds.
            (if parameter { &mut self.parameters } else { &mut self.entities }).entry(name).or_insert(what);
        }
        Ok(())
    }

    /// The replacement text of an entity: character references are read now, others where it is used.
    fn entity_value(&mut self, raw: &str) -> Res<String> {
        let mut out = String::with_capacity(raw.len());
        let mut rest = raw;
        while let Some(i) = rest.find(['&', '%']) {
            out.push_str(&rest[..i]);
            if rest[i..].starts_with('%') {
                return self.err("a parameter entity may not be used here");
            }
            let Some(end) = rest[i..].find(';') else { return self.err("malformed entity reference") };
            let body = &rest[i + 1..i + end];
            if body.starts_with('#') {
                out.push(self.character(body)?);
            } else if is_name(body) {
                out.push_str(&rest[i..=i + end]);
            } else {
                return self.err("malformed entity reference");
            }
            rest = &rest[i + end + 1..];
        }
        out.push_str(rest);
        Ok(out)
    }

    fn attlist(&mut self, count: bool) -> Res<()> {
        if !self.ws() {
            return self.err("malformed attribute declaration");
        }
        let element = self.name()?;
        loop {
            let space = self.ws();
            if self.eat(">") {
                return Ok(());
            }
            if !space {
                return self.err("malformed attribute declaration");
            }
            let name = self.name()?;
            if !self.ws() {
                return self.err("malformed attribute declaration");
            }
            let mut plain = false;
            if self.at("(") {
                self.until(")", "list of values")?;
            } else {
                let kind = self.name()?;
                plain = kind == "CDATA";
                match kind.as_str() {
                    "CDATA" | "ID" | "IDREF" | "IDREFS" | "ENTITY" | "ENTITIES" | "NMTOKEN" | "NMTOKENS" => {}
                    "NOTATION" => {
                        self.ws();
                        if !self.eat("(") {
                            return self.err("malformed attribute declaration");
                        }
                        self.until(")", "list of notations")?;
                    }
                    _ => return self.err("malformed attribute declaration"),
                }
            }
            if !self.ws() {
                return self.err("malformed attribute declaration");
            }
            let mut value = None;
            if !self.eat("#REQUIRED") && !self.eat("#IMPLIED") {
                if self.eat("#FIXED") && !self.ws() {
                    return self.err("malformed attribute declaration");
                }
                value = Some(self.value()?);
                if !plain {
                    value = value.map(|v| tidy(&v));
                }
            }
            if count {
                let list = self.defaults.entry(element.clone()).or_default();
                if !list.iter().any(|(k, ..)| *k == name) {
                    list.push((name, value, plain));
                }
            }
        }
    }

    // ───────────────────────────── entities ─────────────────────────────

    /// Note that entities have added this much to what is read.
    fn grow(&mut self, by: usize) -> Res<()> {
        // Even one that holds nothing takes time.
        self.grown += by + 16;
        if self.grown > self.room { self.err("the entities of this document expand to too much") } else { Ok(()) }
    }

    fn enter(&mut self, name: String, text: Rc<str>) -> Res<()> {
        if self.entity.iter().chain(self.outer.iter().filter_map(|i| i.entity.as_ref())).any(|(n, _)| *n == name) {
            return self.err(format!("the entity {name} contains itself"));
        }
        if self.outer.len() >= MAX_ENTITY_DEPTH {
            return self.err("entities nested too deep");
        }
        self.grow(text.len())?;
        let entity = self.entity.replace((name, self.open.len()));
        self.outer.push(Input { text: std::mem::replace(&mut self.s, text), pos: std::mem::take(&mut self.pos), entity });
        Ok(())
    }

    fn leave(&mut self) {
        if let Some(i) = self.outer.pop() {
            (self.s, self.pos, self.entity) = (i.text, i.pos, i.entity);
        }
    }

    /// The character a reference such as `#65` or `#x41` stands for.
    fn character(&self, body: &str) -> Res<char> {
        let digits = &body[1..];
        let code = match digits.strip_prefix('x') {
            Some(h) if !h.is_empty() && h.bytes().all(|b| b.is_ascii_hexdigit()) => u32::from_str_radix(h, 16).ok(),
            None if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) => digits.parse().ok(),
            _ => None,
        };
        code.and_then(char::from_u32).filter(|c| valid_char(*c)).ok_or_else(|| format!("invalid character reference &{body};"))
    }

    /// The name in a reference; `self.pos` is just after the '&'.
    fn reference(&mut self) -> Res<String> {
        let rest = &self.s[self.pos..];
        let end = rest.find(|c| !(c == '#' || is_name_char(c))).unwrap_or(rest.len());
        let body = rest[..end].to_string();
        if body.is_empty() || !rest[end..].starts_with(';') || !(body.starts_with('#') || is_name(&body)) {
            return self.err("malformed entity reference: an \"&\" that is meant as such is written \"&amp;\"");
        }
        self.pos += end + 1;
        Ok(body)
    }

    /// What a name every document knows, or a number, stands for.
    fn known(&self, body: &str) -> Res<Option<String>> {
        if body.starts_with('#') {
            return self.character(body).map(|c| Some(c.into()));
        }
        Ok(match body {
            "lt" => Some("<".into()),
            "gt" => Some(">".into()),
            "amp" => Some("&".into()),
            "quot" => Some("\"".into()),
            "apos" => Some("'".into()),
            _ if self.entities.contains_key(body) => None,
            _ if self.xhtml => crate::entities::lookup(&format!("{body};")).map(str::to_string),
            _ => None,
        })
    }

    /// An attribute's value, with its quotes.
    fn value(&mut self) -> Res<String> {
        let quote = match self.peek() {
            Some(q @ ('"' | '\'')) => q,
            _ => return self.err("attribute value must be quoted"),
        };
        self.pos += 1;
        let depth = self.outer.len();
        let mut value = String::new();
        loop {
            let Some(c) = self.peek() else {
                if self.outer.len() > depth {
                    self.leave();
                    continue;
                }
                return self.err("unterminated attribute value");
            };
            if c == quote && self.outer.len() == depth {
                self.pos += 1;
                return Ok(value);
            }
            match c {
                '<' => return self.err("'<' in an attribute value"),
                '&' => {
                    self.pos += 1;
                    let body = self.reference()?;
                    match self.known(&body)? {
                        Some(t) => value.push_str(&t),
                        None => match self.entities.get(&body).cloned() {
                            Some(Entity::Text(t)) => self.enter(body, t)?,
                            Some(_) => return self.err(format!("the entity {body} may not be used in an attribute")),
                            // It may be declared where this browser does not look.
                            None if self.unread => {}
                            None => return self.err(format!("undefined entity &{body};")),
                        },
                    }
                    continue;
                }
                '\t' | '\n' | '\r' => value.push(' '),
                _ if !valid_char(c) => return self.err(format!("invalid character U+{:04X}", c as u32)),
                _ => value.push(c),
            }
            self.pos += c.len_utf8();
        }
    }

    // ───────────────────────────── the tree ─────────────────────────────

    fn comment(&mut self, parent: Option<NodeId>) -> Res<()> {
        self.pos += 4;
        let start = self.pos;
        let text = self.until("-->", "comment")?;
        if let Some(i) = text.find("--").or(text.ends_with('-').then(|| text.len() - 1)) {
            self.pos = start + i;
            return self.err("\"--\" inside a comment");
        }
        if let Some(parent) = parent {
            let n = self.dom.create(NodeData::Comment(text));
            self.dom.append(parent, n);
        }
        Ok(())
    }

    fn pi(&mut self, parent: Option<NodeId>) -> Res<()> {
        self.pos += 2;
        let target = self.name()?;
        if target.eq_ignore_ascii_case("xml") {
            return self.err("misplaced XML declaration");
        }
        if target.contains(':') {
            return self.err("a colon in the target of a processing instruction");
        }
        let space = self.ws();
        if !space && !self.at("?>") {
            return self.err("malformed processing instruction");
        }
        let data = self.until("?>", "processing instruction")?;
        if let Some(parent) = parent {
            let n = self.dom.create(NodeData::Pi(target, data));
            self.dom.append(parent, n);
        }
        Ok(())
    }

    fn resolve(&self, prefix: &str) -> Option<Rc<str>> {
        self.scope.iter().rev().find(|(p, _)| p == prefix).map(|(_, u)| u.clone())
    }

    /// The prefix and local name in a qualified name.
    fn split<'a>(&self, qname: &'a str) -> Res<(&'a str, &'a str)> {
        match qname.split_once(':') {
            Some((p, l)) if !p.is_empty() && l.chars().next().is_some_and(is_name_start) && !l.contains(':') => Ok((p, l)),
            Some(_) => self.err(format!("malformed qualified name {qname}")),
            None => Ok(("", qname)),
        }
    }

    /// Read a start tag, and leave the element open if that is what it says.
    fn element(&mut self) -> Res<()> {
        let line = self.line();
        self.pos += 1;
        let qname = self.name()?;
        let mut attrs: Vec<(String, String)> = Vec::new();
        let mut names: HashSet<String> = HashSet::default();
        let self_closing = loop {
            let space = self.ws();
            if self.eat("/>") {
                break true;
            }
            if self.eat(">") {
                break false;
            }
            if self.pos >= self.s.len() {
                return self.err(format!("the start tag of {qname} is not finished"));
            }
            if !space {
                return self.err("expected whitespace between attributes");
            }
            let name = self.name()?;
            self.ws();
            if !self.eat("=") {
                return self.err(format!("the attribute {name} has no value"));
            }
            self.ws();
            let mut value = self.value()?;
            if !names.insert(name.clone()) {
                return self.err(format!("duplicate attribute {name}"));
            }
            if self.defaults.get(&qname).is_some_and(|l| l.iter().any(|(k, _, plain)| *k == name && !plain)) {
                value = tidy(&value);
            }
            attrs.push((name, value));
        };
        for (k, v, _) in self.defaults.get(&qname).into_iter().flatten() {
            if let Some(v) = v.as_ref().filter(|_| !names.contains(k)) {
                attrs.push((k.clone(), v.clone()));
            }
        }
        // Namespace declarations on this element apply to it and its descendants.
        let mark = self.scope.len();
        for (k, v) in &attrs {
            if k == "xmlns" {
                if v == XML_NS || v == XMLNS_NS {
                    return self.err("invalid namespace declaration");
                }
                self.scope.push((String::new(), v.as_str().into()));
            } else if let Some(prefix) = k.strip_prefix("xmlns:") {
                if v.is_empty() || prefix == "xmlns" || (prefix == "xml") != (v == XML_NS) || v == XMLNS_NS {
                    return self.err("invalid namespace declaration");
                }
                self.scope.push((prefix.to_string(), v.as_str().into()));
            }
        }
        let (prefix, local) = self.split(&qname)?;
        let uri = match self.resolve(prefix) {
            Some(u) => u,
            None if prefix.is_empty() => "".into(),
            None => return self.err(format!("unbound namespace prefix {prefix}")),
        };
        let mut attr_ns: Vec<(String, Rc<str>)> = Vec::new();
        for (k, _) in &attrs {
            let (p, l) = self.split(k)?;
            let u = match p {
                "" if k == "xmlns" => XMLNS_NS.into(),
                "" => continue,
                "xmlns" => XMLNS_NS.into(),
                p => match self.resolve(p) {
                    Some(u) => u,
                    None => return self.err(format!("unbound namespace prefix {p}")),
                },
            };
            if attr_ns.iter().any(|(o, ou)| *ou == u && o.split_once(':').is_some_and(|(_, ol)| ol == l)) {
                return self.err(format!("duplicate attribute {l}"));
            }
            attr_ns.push((k.clone(), u));
        }
        let mut el = Element::new(local, attrs);
        el.prefix = (!prefix.is_empty()).then(|| prefix.into());
        el.attr_ns = attr_ns;
        if &*uri != HTML_NS {
            el.ns = Some(uri);
        }
        let (template, script) = (el.ns.is_none() && el.tag == "template", el.tag == "script");
        let node = self.dom.create(NodeData::Element(el));
        self.dom.append(self.parent(), node);
        if script {
            self.dom.scripts.insert(node, (line as u32, true));
        }
        if self_closing {
            self.scope.truncate(mark);
            return Ok(());
        }
        if self.open.len() >= MAX_DEPTH {
            return self.err("elements nested too deep");
        }
        let into = if template { self.dom.content_of(node) } else { node };
        self.open.push(Open { into, qname, line, scope: mark });
        Ok(())
    }

    fn parent(&self) -> NodeId {
        self.open.last().map_or(self.root, |o| o.into)
    }

    fn text(&mut self, text: &mut String) {
        if !text.is_empty() {
            let n = self.dom.create(NodeData::Text(std::mem::take(text)));
            self.dom.append(self.parent(), n);
        }
    }

    /// Read on until every element that is open has been closed, or for a fragment to its end.
    fn content(&mut self) -> Res<()> {
        let mut text = String::new();
        let r = self.content_with(&mut text);
        // What was read before an error is shown too.
        self.text(&mut text);
        r
    }

    fn content_with(&mut self, text: &mut String) -> Res<()> {
        let fragment = self.open.is_empty() && self.root != Dom::ROOT;
        loop {
            if self.open.is_empty() && !fragment {
                return Ok(());
            }
            let rest = &self.s[self.pos..];
            // Plain text, as much as there is at once.
            let run = rest.find(|c: char| matches!(c, '<' | '&' | '>') || !valid_char(c)).unwrap_or(rest.len());
            if run > 0 {
                text.push_str(&rest[..run]);
                self.pos += run;
                continue;
            }
            let Some(c) = rest.chars().next() else {
                if let Some((name, depth)) = &self.entity {
                    if self.open.len() != *depth {
                        return self.err(format!("an element does not begin and end in the same entity ({name})"));
                    }
                    self.leave();
                    continue;
                }
                return match self.open.last() {
                    Some(o) => {
                        let m = format!("the document ends before </{}>, whose start is in line {}", o.qname, o.line);
                        self.err(m)
                    }
                    None => Ok(()),
                };
            };
            match c {
                '&' => {
                    self.pos += 1;
                    let body = self.reference()?;
                    match self.known(&body)? {
                        Some(t) => text.push_str(&t),
                        None => match self.entities.get(&body).cloned() {
                            Some(Entity::Text(t)) => self.enter(body, t)?,
                            // What is kept elsewhere is not fetched, and nothing stands in its place.
                            Some(Entity::Outside) => {}
                            Some(Entity::Unparsed) => return self.err(format!("the entity {body} is not of XML")),
                            // It may be declared where this browser does not look.
                            None if self.unread => {}
                            None => return self.err(format!("undefined entity &{body};")),
                        },
                    }
                }
                '<' => {
                    if self.eat("<![CDATA[") {
                        let data = self.until("]]>", "CDATA section")?;
                        self.text(text);
                        let n = self.dom.create(NodeData::Text(data));
                        self.dom.cdata.insert(n);
                        self.dom.append(self.parent(), n);
                        continue;
                    }
                    self.text(text);
                    if self.eat("</") {
                        self.close()?;
                    } else if self.at("<!--") {
                        self.comment(Some(self.parent()))?;
                    } else if self.at("<?") {
                        self.pi(Some(self.parent()))?;
                    } else {
                        self.element()?;
                    }
                }
                '>' => {
                    // A bracket that a reference stands for is not one written there.
                    if self.s[..self.pos].ends_with("]]") {
                        return self.err("\"]]>\" in text");
                    }
                    text.push('>');
                    self.pos += 1;
                }
                _ => return self.err(format!("invalid character U+{:04X}", c as u32)),
            }
        }
    }

    /// Read an end tag, after its "</".
    fn close(&mut self) -> Res<()> {
        let start = self.pos;
        let name = self.name()?;
        let depth = self.entity.as_ref().map_or(0, |(_, d)| *d);
        let Some(o) = self.open.last().filter(|_| self.open.len() > depth) else {
            return self.err(format!("</{name}> closes nothing"));
        };
        if name != o.qname {
            let m = format!("mismatched end tag: expected </{}>, whose start is in line {}, found </{name}>", o.qname, o.line);
            self.pos = start;
            return self.err(m);
        }
        let mark = o.scope;
        self.ws();
        if !self.eat(">") {
            return self.err("malformed end tag");
        }
        self.scope.truncate(mark);
        self.open.pop();
        Ok(())
    }
}

/// White space as in the values of attributes that are lists of names: none around, one between.
fn tidy(v: &str) -> String {
    v.split(' ').filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(s: &str) -> Dom {
        parse(s.as_bytes()).unwrap_or_else(|e| panic!("{s}: {e}"))
    }

    /// The children of the root element: text in quotes, elements by name, comments in brackets.
    fn inside(dom: &Dom) -> Vec<String> {
        let root = *dom.nodes[Dom::ROOT].children.iter().find(|&&n| dom.element(n).is_some()).unwrap();
        dom.nodes[root].children.iter().map(|&c| match &dom.nodes[c].data {
            NodeData::Text(t) if dom.cdata.contains(&c) => format!("!{t:?}"),
            NodeData::Text(t) => format!("{t:?}"),
            NodeData::Element(e) => e.tag.clone(),
            NodeData::Comment(c) => format!("[{c}]"),
            NodeData::Pi(t, d) => format!("?{t}|{d}"),
            other => format!("{other:?}"),
        }).collect()
    }

    #[test]
    fn documents_have_one_root_and_what_may_stand_around_it() {
        let dom = read("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!-- before -->\n<?style sheet?>\n<!DOCTYPE a>\n<a/>\n<!-- after -->\n<?done?>\n");
        let kinds: Vec<String> = dom.nodes[Dom::ROOT].children.iter().map(|&c| match &dom.nodes[c].data {
            NodeData::Element(e) => e.tag.clone(),
            NodeData::Comment(c) => format!("[{c}]"),
            NodeData::Doctype(d) => format!("!{d}"),
            NodeData::Pi(t, d) => format!("?{t}|{d}"),
            other => format!("{other:?}"),
        }).collect();
        assert_eq!(kinds, ["[ before ]", "?style|sheet", "!a", "a", "[ after ]", "?done|"]);
        assert_eq!(read("\u{feff}<a/>").tag(1), "a");
        // The inner part of a document type is passed over, brackets, quotes and all.
        let dom = read("<!DOCTYPE a PUBLIC \"-//X//Y\" 'z.dtd' [<!ELEMENT a (#PCDATA)> <!ENTITY x \"]>\"> ]>\n<a/>");
        assert!(matches!(&dom.nodes[1].data, NodeData::Doctype(d) if d == "a PUBLIC \"-//X//Y\" 'z.dtd'"));
        assert_eq!(dom.tag(2), "a");
    }

    #[test]
    fn text_is_what_was_written_once_references_are_read() {
        assert_eq!(inside(&read("<a>one &lt;two&gt; &amp; &quot;three&quot; &apos;four&apos; &#65;&#x42;&#x1F600;</a>")), ["\"one <two> & \\\"three\\\" 'four' AB\u{1F600}\""]);
        // A marked section is text as it stands, in a node of its own.
        assert_eq!(inside(&read("<a>x<![CDATA[<b>&amp;]]]]><![CDATA[>]]>y</a>")), ["\"x\"", "!\"<b>&amp;]]\"", "!\">\"", "\"y\""]);
        // Line ends are all one kind.
        assert_eq!(inside(&read("<a>1\r\n2\r3\n4</a>")), ["\"1\\n2\\n3\\n4\""]);
        assert_eq!(inside(&read("<a> <b/> x <!--c--><?p i?><d>y</d></a>")), ["\" \"", "b", "\" x \"", "[c]", "?p|i", "d"]);
        assert_eq!(inside(&read("<a>&#9;&#10;&#13;</a>")), ["\"\\t\\n\\r\""]);
        assert_eq!(inside(&read("<a><!----><!-- - --></a>")), ["[]", "[ - ]"]);
        assert_eq!(inside(&read("<a>a]]b]>c>d</a>")), ["\"a]]b]>c>d\""]);
    }

    #[test]
    fn attributes_are_quoted_and_said_once() {
        let dom = read("<a one='1' two = \"t&lt;w&amp;o&#33;\" three=\"it's\" four='say \"hi\"' five='a\tb\nc' xml:lang='mi' empty=''/>");
        let e = dom.element(1).unwrap();
        assert_eq!(e.attr("one"), Some("1"));
        assert_eq!(e.attr("two"), Some("t<w&o!"));
        assert_eq!(e.attr("three"), Some("it's"));
        assert_eq!(e.attr("four"), Some("say \"hi\""));
        // White space in a value is all spaces.
        assert_eq!(e.attr("five"), Some("a b c"));
        assert_eq!(e.attr("xml:lang"), Some("mi"));
        assert_eq!(e.attr("empty"), Some(""));
        assert_eq!(e.attrs.len(), 7);
        let dom = read("<a id='x' class='one two'/>");
        assert_eq!((dom.element(1).unwrap().id.as_deref(), dom.element(1).unwrap().classes.len()), (Some("x"), 2));
    }

    #[test]
    fn names_are_in_the_namespaces_declared_for_them() {
        let dom = read("<svg xmlns='http://www.w3.org/2000/svg' xmlns:x='urn:x' xmlns:h='http://www.w3.org/1999/xhtml'><x:a/><b xmlns=''><c/></b><h:p/><g><x:d x:e='1'/></g></svg>");
        let ns = |tag: &str| dom.element(dom.find_tag(tag).unwrap_or_else(|| panic!("no {tag}"))).unwrap().ns.as_deref().map(str::to_string);
        assert_eq!(ns("svg").as_deref(), Some("http://www.w3.org/2000/svg"));
        assert_eq!(ns("a").as_deref(), Some("urn:x"));
        assert_eq!(ns("g").as_deref(), Some("http://www.w3.org/2000/svg"));
        assert_eq!(ns("d").as_deref(), Some("urn:x"));
        // The default can be taken away again, for an element and what is in it.
        assert_eq!(ns("b").as_deref(), Some(""));
        assert_eq!(ns("c").as_deref(), Some(""));
        // Elements of HTML are known by their plain names, whatever prefix they came with.
        assert_eq!(ns("p"), None);
        let dom = read("<html xmlns='http://www.w3.org/1999/xhtml'><body><svg xmlns='http://www.w3.org/2000/svg'><a/></svg><a/></body></html>");
        let found: Vec<bool> = dom.descendants(Dom::ROOT).into_iter().filter(|&n| dom.tag(n) == "a").map(|n| dom.element(n).unwrap().ns.is_none()).collect();
        assert_eq!(found, [false, true]);
        assert_eq!(read("<a/>").element(1).unwrap().ns.as_deref(), Some(""));
        // A prefix lasts as long as the element that declared it.
        assert!(parse(b"<a><b xmlns:p='urn:p'><p:c/></b><p:d/></a>").is_err());
        assert!(parse(b"<a xmlns:p='urn:p'><b><p:c p:x='1'/></b></a>").is_ok());
        assert!(parse(b"<a xmlns:xml='http://www.w3.org/XML/1998/namespace'/>").is_ok());
    }

    #[test]
    fn older_encodings_are_read_when_declared() {
        let dom = parse(b"<?xml version='1.0' encoding='ISO-8859-1'?><a>caf\xE9</a>").unwrap();
        assert_eq!(dom.text_content(Dom::ROOT), "caf\u{e9}");
        assert!(parse(b"<a>caf\xE9</a>").err().unwrap().contains("UTF-8"));
        assert_eq!(parse("<a>caf\u{e9}</a>".as_bytes()).unwrap().text_content(Dom::ROOT), "caf\u{e9}");
    }

    #[test]
    fn what_is_not_well_formed_is_not_read_at_all() {
        for bad in [
            "", "   ", "text", "<a>", "<a", "<a></b>", "<a></a", "<a></a x>", "<a/><b/>", "<a/>text", "text<a/>", "<a><b></a></b>", "<A></a>",
            // Attributes.
            "<a b=1/>", "<a b/>", "<a b='1' b='2'/>", "<a b='<'/>", "<a b='1'c='2'/>", "<a b='1/>", "<a ='1'/>", "<a b='&nope;'/>",
            // References.
            "<a>&nbsp;</a>", "<a>&#0;</a>", "<a>&#xD800;</a>", "<a>&#xFFFF;</a>", "<a>&#x110000;</a>", "<a>&amp</a>", "<a>&;</a>", "<a>&#;</a>", "<a>&#x;</a>", "<a>a & b</a>",
            // Comments, marked sections and instructions.
            "<a><!-- a -- b --></a>", "<a><!--a---></a>", "<a><!-- never closed</a>", "<a>]]></a>", "<a><![CDATA[x</a>", "<a><?p never closed</a>", "<a><?xml version='1.0'?></a>", " <?xml version='1.0'?><a/>",
            "<?xml version='1.0'?><?xml version='1.0'?><a/>",
            // Names and namespaces.
            "<1a/>", "<-a/>", "< a/>", "<p:a/>", "<a p:b='1'/>", "<a xmlns:p=''/>", "<a xmlns:xmlns='urn:x'/>", "<a xmlns:xml='urn:x'/>", "<a xmlns:p='http://www.w3.org/XML/1998/namespace'/>",
            "<a xmlns:p='http://www.w3.org/2000/xmlns/'/>", "<a:b:c xmlns:a='urn:a'/>", "<:a/>", "<a:/>",
            // Document types and characters.
            "<a/><!DOCTYPE a>", "<!DOCTYPE a><!DOCTYPE a><a/>", "<!DOCTYPE a", "<!DOCTYPE a [ <a/>", "<a>\u{1}</a>", "<a b='\u{0}'/>", "<a>\u{ffff}</a>",
        ] {
            assert!(parse(bad.as_bytes()).is_err(), "{bad:?} was read");
        }
        // The complaint says where.
        let e = parse(b"<a>\n\n<b></c>\n</a>").err().unwrap();
        assert!(e.contains("</b>") && e.contains("</c>") && e.ends_with("(line 3)"), "{e}");
        assert!(parse(b"<a>\n&nbsp;</a>").err().unwrap().contains("nbsp"));
    }

    #[test]
    fn a_line_end_in_an_attribute_is_one_space() {
        // XML 1.0, 2.11 and 3.3.3: line ends are made one character before attribute values are normalised.
        assert_eq!(read("<a b='1\r\n2'/>").element(1).unwrap().attr("b"), Some("1 2"));
    }

    #[test]
    fn names_keep_their_prefixes_and_attributes_their_namespaces() {
        let dom = read("<x:a xmlns:x='urn:x' x:b='1' c='2' xml:lang='en'><h:p xmlns:h='http://www.w3.org/1999/xhtml' h:q='3'/></x:a>");
        let (a, p) = (dom.element(1).unwrap(), dom.element(2).unwrap());
        assert_eq!((a.tag.as_str(), &*a.qname(), &*p.qname()), ("a", "x:a", "h:p"));
        assert_eq!((a.attr("x:b"), a.attr_in("urn:x", "b"), a.attr_in("", "b"), a.attr_in("", "c")), (Some("1"), Some("1"), None, Some("2")));
        assert_eq!((a.attr_in(XML_NS, "lang"), a.attr_in(XMLNS_NS, "x"), p.attr_in(HTML_NS, "q")), (Some("en"), Some("urn:x"), Some("3")));
        assert!(parse(b"<a xmlns:p='urn:x' xmlns:q='urn:x' p:b='1' q:b='2'/>").is_err());
        assert!(parse(b"<a xmlns:p='urn:x' xmlns='urn:x' p:b='1' b='2'/>").is_ok());
    }

    #[test]
    fn an_error_leaves_what_was_read_before_it() {
        let r = super::read("<a><b>one</b>\n<c>two</b></a>");
        let e = r.error.unwrap();
        assert_eq!((e.line, e.column), (2, 9));
        assert_eq!(inside(&r.dom), ["b", "\"\\n\"", "c"]);
        assert_eq!(r.dom.text_content(Dom::ROOT), "one\ntwo");
        let e = super::read("<a>\u{e9}\u{e9}&nbsp;</a>").error.unwrap();
        assert_eq!((e.line, e.column, e.message.as_str()), (1, 12, "undefined entity &nbsp;"));
    }

    #[test]
    fn entities_are_what_the_document_type_declares() {
        let dom = read("<!DOCTYPE a [<!ENTITY x 'X<b>y&z;</b>'><!ENTITY z '&#38;amp;'><!ENTITY x 'later'><!ENTITY v 'q&lt;\"'>]><a k='&v;'>&x;&x;</a>");
        assert_eq!(dom.text_content(Dom::ROOT), "Xy&Xy&");
        assert_eq!(dom.element(dom.find_tag("a").unwrap()).unwrap().attr("k"), Some("q<\""));
        // Parameter entities that are written here hold declarations.
        assert_eq!(read("<!DOCTYPE a [<!ENTITY % p '<!ENTITY x \"in\">'> %p; ]><a>&x;</a>").text_content(Dom::ROOT), "in");
        // Attributes may have values that are not written.
        let dom = read("<!DOCTYPE a [<!ATTLIST a k CDATA 'given' l (m|n) 'm' xmlns CDATA #FIXED 'urn:a' r CDATA #REQUIRED ids NMTOKENS #IMPLIED>]><a l='n' ids='  b   c '/>");
        let a = dom.element(dom.find_tag("a").unwrap()).unwrap();
        assert_eq!((a.attr("k"), a.attr("l"), a.attr("ids"), a.attr("r"), a.ns.as_deref()), (Some("given"), Some("n"), Some("b c"), None, Some("urn:a")));
        for bad in [
            "<!DOCTYPE a [<!ENTITY x '&y;'><!ENTITY y '&x;'>]><a>&x;</a>", "<!DOCTYPE a [<!ENTITY x '&x;'>]><a k='&x;'/>", "<!DOCTYPE a [<!ENTITY x '<b>'>]><a>&x;</b></a>",
            "<!DOCTYPE a [<!ENTITY x '</a><a>'>]><a>&x;</a>", "<!DOCTYPE a [<!ENTITY x '&#60;'>]><a k='&x;'/>", "<!DOCTYPE a [<!ENTITY x>]><a/>", "<!DOCTYPE a [<!FOO>]><a/>", "<!DOCTYPE a [<!ELEMENT a (b>]><a/>",
            "<!DOCTYPE a [%p;]><a/>", "<!DOCTYPE a [<!ATTLIST a b>]><a/>", "<!DOCTYPE a [<!ENTITY x SYSTEM 'u' NDATA n>]><a>&x;</a>", "<!DOCTYPE a SYSTEM><a/>", "<!DOCTYPE><a/>",
        ] {
            assert!(parse(bad.as_bytes()).is_err(), "{bad:?} was read");
        }
    }

    #[test]
    fn xhtml_documents_know_its_entities_by_their_type() {
        let page = |id: &str| format!("<!DOCTYPE html PUBLIC \"{id}\" \"http://nowhere.invalid/x.dtd\"><html xmlns='http://www.w3.org/1999/xhtml'>&nbsp;&eacute;&InvisibleTimes;</html>");
        for id in XHTML_IDS {
            assert_eq!(read(&page(id)).text_content(Dom::ROOT), "\u{a0}\u{e9}\u{2062}");
        }
        assert_eq!(read(&page("-//Someone//DTD Else//EN")).text_content(Dom::ROOT), "");
        assert!(parse(b"<!DOCTYPE html><html>&nbsp;</html>").is_err());
    }

    #[test]
    fn nothing_is_fetched_for_a_document_type() {
        // There is no way from here to the network or the disk: what is declared as kept elsewhere is left out.
        let dom = read("<!DOCTYPE a SYSTEM 'file:///etc/passwd' [<!ENTITY x SYSTEM 'file:///etc/passwd'><!ENTITY y PUBLIC 'p' 'http://nowhere.invalid/'><!ENTITY % z SYSTEM 'http://nowhere.invalid/z'> %z; <!ENTITY w 'late'>]><a>[&x;&y;]</a>");
        assert_eq!(dom.text_content(Dom::ROOT), "[]");
        assert!(parse(b"<!DOCTYPE a [<!ENTITY x SYSTEM 'file:///etc/passwd'>]><a k='&x;'/>").is_err());
        // After declarations that were not read, others do not count.
        assert_eq!(read("<!DOCTYPE a [<!ENTITY % z SYSTEM 'z'> %z; <!ENTITY w 'late'>]><a k='[&w;]'>[&w;]</a>").text_content(Dom::ROOT), "[]");
    }

    #[test]
    fn entities_cannot_fill_the_memory() {
        // A thousand million laughs, in text and in an attribute, and the kind that is one long text many times.
        let mut dtd = String::from("<!DOCTYPE a [<!ENTITY a0 'lollollol'>");
        for i in 1..10 {
            dtd += &format!("<!ENTITY a{i} '{}'>", format!("&a{};", i - 1).repeat(10));
        }
        for body in ["<a>&a9;</a>", "<a b='&a9;'/>"] {
            let began = std::time::Instant::now();
            let r = super::read(&format!("{dtd}]>{body}"));
            assert!(r.error.unwrap().message.contains("too much"));
            assert!(r.dom.text_content(Dom::ROOT).len() < 4 * MAX_EXPANSION);
            assert!(began.elapsed().as_secs() < 5);
        }
        let long = format!("<!DOCTYPE a [<!ENTITY x '{}'>]><a>{}</a>", "x".repeat(100_000), "&x;".repeat(50_000));
        assert!(super::read(&long).error.unwrap().message.contains("too much"));
        let empty = dtd.replace("lollollol", "");
        assert!(super::read(&format!("{empty}]><a>&a9;</a>")).error.is_some());
        // Honest use is not in the way.
        assert!(parse(format!("<!DOCTYPE a [<!ENTITY x 'some words'>]><a>{}</a>", "&x; ".repeat(10_000)).as_bytes()).is_ok());
    }

    #[test]
    fn depth_has_an_end_and_does_not_use_up_the_stack() {
        let deep = |n: usize| format!("{}{}", "<a>".repeat(n), "</a>".repeat(n));
        assert!(parse(deep(MAX_DEPTH).as_bytes()).is_ok());
        let r = super::read(&deep(200_000));
        assert!(r.error.unwrap().message.contains("deep"));
        assert!(r.dom.nodes.len() <= MAX_DEPTH + 3);
        // Entities that hold one another, each once: long chains end too.
        let chain: String = (1..200).map(|i| format!("<!ENTITY a{i} '&a{};'>", i - 1)).collect();
        assert!(super::read(&format!("<!DOCTYPE a [<!ENTITY a0 'x'>{chain}]><a>&a199;</a>")).error.unwrap().message.contains("deep"));
    }

    #[test]
    fn encodings_are_told_by_mark_then_type_then_declaration() {
        let utf16 = |s: &str, little: bool| s.encode_utf16().flat_map(|u| if little { u.to_le_bytes() } else { u.to_be_bytes() }).collect::<Vec<u8>>();
        let doc = "<?xml version='1.0' encoding='UTF-16'?><a>\u{4e2d}\u{1F600}</a>";
        for little in [true, false] {
            let name = if little { "UTF-16LE" } else { "UTF-16BE" };
            // With a mark, and without one: "<?" tells.
            for mark in ["\u{feff}", ""] {
                let (text, enc) = decode(&utf16(&format!("{mark}{doc}"), little), "").unwrap();
                assert_eq!((text.as_str(), enc), (doc, name));
            }
        }
        let koi = b"<?xml version='1.0' encoding='koi8-r'?><a>\xD0</a>";
        assert_eq!((decode(koi, "text/xml").unwrap().1, parse(koi).unwrap().text_content(Dom::ROOT).as_str()), ("KOI8-R", "\u{43f}"));
        assert_eq!(decode(koi, "text/xml; charset=windows-1251").unwrap().1, "windows-1251");
        assert_eq!(decode(b"\xEF\xBB\xBF<a/>", "text/xml; charset=koi8-r").unwrap(), ("<a/>".to_string(), "UTF-8"));
        // What cannot be so is an error that says where.
        let e = decode(b"<a>\n<b>\xE9</b></a>", "").unwrap_err();
        assert_eq!((e.line, e.column), (2, 4));
        assert!(decode(b"\xFF\xFEa", "").is_err());
        assert!(decode(b"<?xml version='1.0' encoding='x-nothing'?><a>\xE9</a>", "").unwrap_err().message.contains("x-nothing"));
        assert!(decode(b"<?xml version='1.0' encoding='x-nothing'?><a/>", "").is_ok());
    }

    #[test]
    fn declarations_say_what_they_may() {
        for good in ["<?xml version='1.0'?><a/>", "<?xml version=\"1.1\" encoding='utf-8' standalone='yes' ?><a/>", "<?xml version='1.0' standalone='no'?><a/>"] {
            assert!(parse(good.as_bytes()).is_ok(), "{good}");
        }
        for bad in ["<?xml?><a/>", "<?xml encoding='utf-8'?><a/>", "<?xml version='2.0'?><a/>", "<?xml version='1.0' standalone='maybe'?><a/>", "<?xml version='1.0'encoding='utf-8'?><a/>", "<?xml version='1.0' standalone='yes' encoding='utf-8'?><a/>", "<a><?p:q r?></a>"] {
            assert!(parse(bad.as_bytes()).is_err(), "{bad}");
        }
        assert_eq!(pseudo_attr(" type = 'text/css' href=\"a&amp;b\"", "href").as_deref(), Some("a&b"));
        assert_eq!((pseudo_attr("href=a", "href"), pseudo_attr("a='1", "b"), pseudo_attr("", "b")), (None, None, None));
    }

    #[test]
    fn pieces_are_read_with_the_names_known_around_them() {
        let (dom, root) = read_fragment("a<x:b/>&nbsp;<c/>", vec![("x".into(), "urn:x".into()), (String::new(), HTML_NS.into())], true).unwrap();
        let kids = &dom.nodes[root].children;
        assert_eq!(kids.len(), 4);
        assert_eq!((dom.element(kids[1]).unwrap().ns.as_deref(), dom.element(kids[3]).unwrap().ns.as_deref()), (Some("urn:x"), None));
        for bad in ["<b>", "</b>", "<b></c>", "<y:b/>", "&", "<!DOCTYPE a>", "<br>"] {
            assert!(read_fragment(bad, vec![("x".into(), "urn:x".into())], false).is_err(), "{bad}");
        }
        assert!(read_fragment("", Vec::new(), false).is_ok());
    }
}
