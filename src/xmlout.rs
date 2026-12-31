//! Writing trees as XML, with the namespace declarations and prefixes that make them read back the
//! same (DOM Parsing and Serialization, 3.2).

use crate::dom::{Dom, Element, NodeData, NodeId};
use crate::html::VOID;
use crate::xml::{is_name, valid_char, HTML_NS, XMLNS_NS, XML_NS};
use std::rc::Rc;

/// The prefixes in scope with their namespaces, oldest first.
type Map = Vec<(Rc<str>, Rc<str>)>;

enum Work {
    Node(NodeId, Option<Rc<str>>, Rc<Map>),
    Text(String),
}

struct Writer<'a> {
    dom: &'a Dom,
    out: String,
    /// Only what can be read again may be written.
    strict: bool,
    made: usize,
}

/// Write a node, or only what is in it. With `strict`, `None` if that would not be well formed.
pub fn write(dom: &Dom, node: NodeId, outer: bool, strict: bool) -> Option<String> {
    let map: Rc<Map> = Rc::new(vec![("xml".into(), XML_NS.into())]);
    let mut w = Writer { dom, out: String::new(), strict, made: 0 };
    // Nodes and end tags still to be written, the next one last: trees may be deeper than the stack.
    let mut todo = Vec::new();
    if outer {
        todo.push(Work::Node(node, None, map));
    } else {
        todo.extend(dom.nodes[dom.content(node).unwrap_or(node)].children.iter().rev().map(|&c| Work::Node(c, None, map.clone())));
    }
    while let Some(work) = todo.pop() {
        match work {
            Work::Text(t) => w.out.push_str(&t),
            Work::Node(n, ns, map) => w.node(n, ns, map, &mut todo)?,
        }
    }
    Some(w.out)
}

fn escape(text: &str, attr: bool, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if attr => out.push_str("&quot;"),
            '\t' if attr => out.push_str("&#9;"),
            '\n' if attr => out.push_str("&#xA;"),
            '\r' if attr => out.push_str("&#xD;"),
            c => out.push(c),
        }
    }
}

fn prefix_for(map: &Map, wanted: Option<&str>, ns: &str) -> Option<Rc<str>> {
    let of_ns = || map.iter().filter(|(_, u)| **u == *ns);
    of_ns().find(|(p, _)| Some(&**p) == wanted).or_else(|| of_ns().last()).map(|(p, _)| p.clone())
}

impl Writer<'_> {
    fn may(&self, ok: bool) -> Option<()> {
        (ok || !self.strict).then_some(())
    }

    fn node(&mut self, n: NodeId, parent_ns: Option<Rc<str>>, map: Rc<Map>, todo: &mut Vec<Work>) -> Option<()> {
        match &self.dom.nodes[n].data {
            NodeData::Text(t) if self.dom.cdata.contains(&n) => {
                self.may(!t.contains("]]>"))?;
                self.out += &format!("<![CDATA[{t}]]>");
            }
            NodeData::Text(t) => {
                self.may(t.chars().all(valid_char))?;
                escape(t, false, &mut self.out);
            }
            NodeData::Comment(t) => {
                self.may(t.chars().all(valid_char) && !t.contains("--") && !t.ends_with('-'))?;
                self.out += &format!("<!--{t}-->");
            }
            NodeData::Pi(target, data) => {
                self.may(!target.contains(':') && !target.eq_ignore_ascii_case("xml") && data.chars().all(valid_char) && !data.contains("?>"))?;
                self.out += &format!("<?{target} {data}?>");
            }
            NodeData::Doctype(d) => self.out += &format!("<!DOCTYPE {d}>"),
            NodeData::Document => {
                self.may(self.dom.host_of(n).is_some() || self.dom.document_element(n).is_some())?;
                todo.extend(self.dom.nodes[n].children.iter().rev().map(|&c| Work::Node(c, parent_ns.clone(), map.clone())));
            }
            NodeData::Element(e) if e.tag == "#document-fragment" => {
                todo.extend(self.dom.nodes[n].children.iter().rev().map(|&c| Work::Node(c, parent_ns.clone(), map.clone())));
            }
            NodeData::Element(e) => self.element(n, e, parent_ns, map, todo)?,
        }
        Some(())
    }

    fn make(&mut self, map: &mut Rc<Map>, ns: &Rc<str>) -> Rc<str> {
        self.made += 1;
        let p: Rc<str> = format!("ns{}", self.made).into();
        Rc::make_mut(map).push((p.clone(), ns.clone()));
        p
    }

    fn element(&mut self, n: NodeId, e: &Element, parent_ns: Option<Rc<str>>, mut map: Rc<Map>, todo: &mut Vec<Work>) -> Option<()> {
        self.may(!e.tag.contains(':') && is_name(&e.tag))?;
        let ns: Option<Rc<str>> = match &e.ns {
            None => Some(HTML_NS.into()),
            Some(u) if u.is_empty() => None,
            Some(u) => Some(u.clone()),
        };
        // What the element declares itself.
        let mut default: Option<&str> = None;
        let mut local: Vec<(&str, &str)> = Vec::new();
        for (k, v) in &e.attrs {
            if e.ns_of_attr(k).is_none_or(|u| **u != *XMLNS_NS) {
                continue;
            }
            match k.split_once(':') {
                None => default = Some(v),
                Some((_, p)) => {
                    if v == XML_NS || map.iter().any(|(q, u)| **q == *p && **u == **v) {
                        continue;
                    }
                    Rc::make_mut(&mut map).push((p.into(), v.as_str().into()));
                    local.push((p, v));
                }
            }
        }
        let mut inherited = parent_ns.clone();
        let mut drop_default = false;
        let mut declare = String::new();
        let qname;
        if parent_ns == ns {
            drop_default = default.is_some();
            qname = if ns.as_deref() == Some(XML_NS) { format!("xml:{}", e.tag) } else { e.tag.clone() };
        } else {
            let own = e.prefix.as_deref();
            let mut found = ns.as_deref().and_then(|u| prefix_for(&map, own, u));
            if own == Some("xmlns") {
                self.may(false)?;
                found = Some("xmlns".into());
            }
            if let Some(p) = found {
                qname = format!("{p}:{}", e.tag);
                if let Some(d) = default.filter(|d| *d != XML_NS) {
                    inherited = (!d.is_empty()).then(|| d.into());
                }
            } else if let (Some(own), Some(u)) = (own, &ns) {
                let p: Rc<str> = if local.iter().any(|(q, _)| *q == own) {
                    self.make(&mut map, u)
                } else {
                    Rc::make_mut(&mut map).push((own.into(), u.clone()));
                    own.into()
                };
                qname = format!("{p}:{}", e.tag);
                declare = format!(" xmlns:{p}=\"");
                escape(u, true, &mut declare);
                declare.push('"');
                if let Some(d) = default {
                    inherited = (!d.is_empty()).then(|| d.into());
                }
            } else {
                qname = e.tag.clone();
                inherited = ns.clone();
                if default.is_none_or(|d| d != ns.as_deref().unwrap_or("")) {
                    drop_default = true;
                    declare = " xmlns=\"".into();
                    escape(ns.as_deref().unwrap_or(""), true, &mut declare);
                    declare.push('"');
                }
            }
        }
        self.out.push('<');
        self.out.push_str(&qname);
        self.out.push_str(&declare);
        self.attributes(e, &mut map, &local, drop_default)?;
        let kids = &self.dom.nodes[self.dom.content(n).filter(|_| e.ns.is_none()).unwrap_or(n)].children;
        if kids.is_empty() {
            if e.ns.is_some() {
                self.out.push_str("/>");
                return Some(());
            }
            if VOID.contains(&e.tag.as_str()) {
                self.out.push_str(" />");
                return Some(());
            }
        }
        self.out.push('>');
        todo.push(Work::Text(format!("</{qname}>")));
        todo.extend(kids.iter().rev().map(|&c| Work::Node(c, inherited.clone(), map.clone())));
        Some(())
    }

    fn attributes(&mut self, e: &Element, map: &mut Rc<Map>, local: &[(&str, &str)], drop_default: bool) -> Option<()> {
        for (i, (k, v)) in e.attrs.iter().enumerate() {
            let ns = e.ns_of_attr(k).filter(|u| !u.is_empty());
            let name = e.local_attr(k);
            self.may(!e.attrs[..i].iter().any(|(o, _)| e.local_attr(o) == name && e.ns_of_attr(o) == ns))?;
            let mut prefix = None;
            if let Some(u) = ns {
                let own = k.split_once(':').map(|(p, _)| p);
                prefix = prefix_for(map, own, u);
                if **u == *XMLNS_NS {
                    if v == XML_NS || (own.is_none() && drop_default) {
                        continue;
                    }
                    // Said already further out.
                    if own.is_some() && !local.iter().any(|(p, u)| *p == name && *u == v) && map.iter().any(|(p, u)| **p == *name && **u == **v) {
                        continue;
                    }
                    self.may(v != XMLNS_NS && !(own.is_some() && v.is_empty()))?;
                    prefix = (own == Some("xmlns")).then(|| "xmlns".into());
                } else if prefix.is_none() {
                    let p: Rc<str> = match own.filter(|p| !local.iter().any(|(q, _)| q == p) && !map.iter().any(|(q, _)| **q == **p)) {
                        Some(p) => {
                            Rc::make_mut(map).push((p.into(), u.clone()));
                            p.into()
                        }
                        None => self.make(map, u),
                    };
                    self.out += &format!(" xmlns:{p}=\"");
                    escape(u, true, &mut self.out);
                    self.out.push('"');
                    prefix = Some(p);
                }
            }
            self.may(!name.contains(':') && is_name(name) && !(name == "xmlns" && ns.is_none()) && v.chars().all(valid_char))?;
            self.out.push(' ');
            if let Some(p) = prefix {
                self.out.push_str(&p);
                self.out.push(':');
            }
            self.out.push_str(name);
            self.out.push_str("=\"");
            escape(v, true, &mut self.out);
            self.out.push('"');
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn again(text: &str) -> String {
        write(&crate::xml::read(text).dom, Dom::ROOT, true, true).unwrap()
    }

    #[test]
    fn what_was_read_is_written_the_same() {
        for same in [
            "<a/>", "<a><b>1</b></a>", "<a xmlns=\"urn:a\"><b xmlns=\"\"/></a>", "<p:a xmlns:p=\"urn:p\"><p:b p:c=\"1\"/></p:a>", "<!DOCTYPE a PUBLIC \"x\" \"y\"><!--c--><?p q?><a>&lt;<![CDATA[<b>]]>&amp;</a>",
            "<a xml:lang=\"en\" b=\"&quot;&lt;&#xA;\"/>", "<html xmlns=\"http://www.w3.org/1999/xhtml\"><br /><p></p><svg xmlns=\"http://www.w3.org/2000/svg\"><g/></svg></html>",
            "<a xmlns:p=\"urn:p\"><b xmlns:p=\"urn:q\" p:x=\"1\"/></a>",
        ] {
            assert_eq!(again(same), same);
        }
        // Declarations that say nothing new are left out.
        assert_eq!(again("<a xmlns:p='urn:p'><b xmlns:p='urn:p'/></a>"), "<a xmlns:p=\"urn:p\"><b/></a>");
    }

    #[test]
    fn made_trees_get_the_declarations_they_need() {
        let mut dom = Dom::new();
        let put = |dom: &mut Dom, parent: NodeId, prefix: Option<&str>, tag: &str, ns: &str| {
            let n = dom.create(NodeData::Element(Element { ns: Some(ns.into()), prefix: prefix.map(Into::into), ..Element::new(tag, Vec::new()) }));
            dom.append(parent, n);
            n
        };
        let a = put(&mut dom, Dom::ROOT, Some("p"), "a", "urn:p");
        put(&mut dom, a, None, "b", "urn:p");
        put(&mut dom, a, None, "c", "");
        if let NodeData::Element(e) = &mut dom.nodes[a].data {
            e.attrs = vec![("x".into(), "1".into()), ("y".into(), "2".into())];
            e.attr_ns = vec![("x".into(), "urn:q".into()), ("y".into(), "urn:p".into())];
        }
        assert_eq!(write(&dom, a, true, true).unwrap(), "<p:a xmlns:p=\"urn:p\" xmlns:ns1=\"urn:q\" ns1:x=\"1\" p:y=\"2\"><p:b/><c/></p:a>");
        // What cannot be read back is refused where that is asked for.
        let bad = dom.create(NodeData::Comment("a--b".into()));
        assert_eq!((write(&dom, bad, true, true), write(&dom, bad, true, false).as_deref()), (None, Some("<!--a--b-->")));
    }

    #[test]
    fn deep_trees_are_written_without_using_up_the_stack() {
        let deep = format!("{}<b/>{}", "<a>".repeat(4000), "</a>".repeat(4000));
        assert_eq!(again(&deep), deep);
    }
}
