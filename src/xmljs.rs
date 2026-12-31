//! What scripts need of XML: reading and writing it, namespaces, and XPath. Part of `js.rs`.

use super::*;
use crate::dom::XmlDoc;
use crate::xml::{HTML_NS, XMLNS_NS, XML_NS};
use crate::xpath::{self, Fault, Spot};

/// An optional text: nothing for null and undefined.
fn maybe(a: Args, i: usize, ctx: &mut Vm) -> Res<Option<String>> {
    if a.get(i).is_nullish() { Ok(None) } else { str_arg(a, i, ctx).map(Some) }
}

fn or_null(t: Option<String>, ctx: &mut Vm) -> Value {
    t.map_or(NULL, |t| s(&t, ctx))
}

/// The namespace a prefix ("" for none) stands for at a node (DOM, "locate a namespace").
fn locate(dom: &Dom, mut n: NodeId, prefix: &str) -> Option<String> {
    match prefix {
        "xml" => return Some(XML_NS.into()),
        "xmlns" => return Some(XMLNS_NS.into()),
        _ => {}
    }
    loop {
        let e = dom.element(n)?;
        let own = e.ns.as_deref().unwrap_or(HTML_NS);
        if !own.is_empty() && e.prefix.as_deref().unwrap_or("") == prefix {
            return Some(own.into());
        }
        let said = e.attrs.iter().find(|(k, _)| e.ns_of_attr(k).is_some_and(|u| **u == *XMLNS_NS) && if prefix.is_empty() { k == "xmlns" } else { k.strip_prefix("xmlns:") == Some(prefix) });
        if let Some((_, u)) = said {
            return (!u.is_empty()).then(|| u.clone());
        }
        n = dom.nodes[n].parent?;
    }
}

/// The prefix a namespace has at a node (DOM, "locate a namespace prefix").
fn prefix_at(dom: &Dom, mut n: NodeId, ns: &str) -> Option<String> {
    loop {
        let e = dom.element(n)?;
        if let Some(p) = e.prefix.as_ref().filter(|_| e.ns.as_deref().unwrap_or(HTML_NS) == ns) {
            return Some(p.to_string());
        }
        if let Some((k, _)) = e.attrs.iter().find(|(k, v)| v == ns && k.starts_with("xmlns:") && e.ns_of_attr(k).is_some_and(|u| **u == *XMLNS_NS)) {
            return Some(k[6..].to_string());
        }
        n = dom.nodes[n].parent?;
    }
}

/// All the prefixes with a meaning at a node, the nearest last.
fn scope_at(dom: &Dom, n: NodeId) -> Vec<(String, Rc<str>)> {
    let mut chain = Vec::new();
    let mut cur = Some(n);
    while let Some(n) = cur {
        chain.push(n);
        cur = dom.nodes[n].parent;
    }
    let mut out = Vec::new();
    for e in chain.into_iter().rev().filter_map(|n| dom.element(n)).filter(|e| e.tag != "#document-fragment") {
        out.push((e.prefix.as_deref().unwrap_or("").to_string(), e.ns.clone().unwrap_or_else(|| HTML_NS.into())));
        for (k, v) in e.attrs.iter().filter(|(k, _)| e.ns_of_attr(k).is_some_and(|u| **u == *XMLNS_NS)) {
            // The element's own name is as it is, whatever its attributes say of the prefix.
            let p = k.strip_prefix("xmlns:").unwrap_or("");
            if p != e.prefix.as_deref().unwrap_or("") || e.ns.as_deref() == Some("") {
                out.push((p.to_string(), v.as_str().into()));
            }
        }
    }
    out
}

pub(super) fn natives(v: &mut Vec<(&'static str, NativeFn)>) {
    // __docKind(doc) -> [content type, encoding] of a document that is XML, else null
    v.push(("__docKind", |ctx, _, a| {
        let found = id_arg(a, 0).and_then(|n| host(|h| h.dom.xml.get(&n).cloned()));
        Ok(match found {
            Some(d) => texts(&[d.kind, d.encoding], ctx),
            None => NULL,
        })
    }));
    // __beXml(doc, content type): a document made by a script is XML
    v.push(("__beXml", |ctx, _, a| {
        let kind = str_arg(a, 1, ctx)?;
        if let Some(n) = id_arg(a, 0) {
            host(|h| h.dom.xml.insert(n, XmlDoc { kind: kind.as_str().into(), encoding: "UTF-8".into() }));
        }
        Ok(UNDEFINED)
    }));
    // __parseXml(text, content type) -> a new document; one that says so if the text is not well formed
    v.push(("__parseXml", |ctx, _, a| {
        let (text, kind) = (str_arg(a, 0, ctx)?, str_arg(a, 1, ctx)?);
        let read = crate::xml::read(&text);
        Ok(Value::from(host(|h| {
            let doc = h.dom.create(NodeData::Document);
            h.dom.xml.insert(doc, XmlDoc { kind: kind.as_str().into(), encoding: "UTF-8".into() });
            match read.error {
                None => crate::xmldoc::take(read.dom, &mut h.dom, doc),
                Some(e) => {
                    let ns = Some("http://www.mozilla.org/newlayout/xml/parsererror.xml".into());
                    let root = h.dom.create(NodeData::Element(Element { ns, ..Element::new("parsererror", Vec::new()) }));
                    let text = h.dom.create(NodeData::Text(format!("XML parsing error on line {} at column {}: {}", e.line, e.column, e.message)));
                    h.dom.append(root, text);
                    h.dom.append(doc, root);
                }
            }
            doc
        }) as f64))
    }));
    // __xmlOf(bytes, content type) -> the document that was sent, or null if it is not well formed
    v.push(("__xmlOf", |ctx, _, a| {
        let (text, kind) = (str_arg(a, 0, ctx)?, str_arg(a, 1, ctx)?);
        let bytes: Vec<u8> = text.chars().map(|c| c as u32 as u8).collect();
        let Ok((text, encoding)) = crate::xml::decode(&bytes, &kind) else { return Ok(NULL) };
        let read = crate::xml::read(&text);
        if read.error.is_some() {
            return Ok(NULL);
        }
        let kind = kind.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
        Ok(Value::from(host(|h| {
            let doc = h.dom.create(NodeData::Document);
            h.dom.xml.insert(doc, XmlDoc { kind: kind.as_str().into(), encoding: encoding.into() });
            crate::xmldoc::take(read.dom, &mut h.dom, doc);
            doc
        }) as f64))
    }));
    // __xmlPiece(text, context) -> a fragment read as what is in the context element, or why it cannot be
    v.push(("__xmlPiece", |ctx, _, a| {
        let text = str_arg(a, 0, ctx)?;
        let context = id_arg(a, 1);
        let (scope, xhtml) = host(|h| match context {
            Some(n) => {
                let top = h.dom.top(n);
                (scope_at(&h.dom, n), h.dom.xml.get(&top).is_some_and(|d| &*d.kind == "application/xhtml+xml"))
            }
            None => (Vec::new(), false),
        });
        Ok(match crate::xml::read_fragment(&text, scope, xhtml) {
            Ok((dom, root)) => Value::from(host(|h| import(&dom, root, &mut h.dom)) as f64),
            Err(e) => s(&format!("line {}, column {}: {}", e.line, e.column, e.message), ctx),
        })
    }));
    // __writeXml(node, itself too, only what is well formed) -> the text, or null
    v.push(("__writeXml", |ctx, _, a| {
        let (outer, strict) = (ctx.truthy(a.get(1)), ctx.truthy(a.get(2)));
        let out = id_arg(a, 0).and_then(|n| host(|h| crate::xmlout::write(&h.dom, n, outer, strict)));
        Ok(or_null(out, ctx))
    }));
    v.push(("__prefix", |ctx, _, a| {
        let p = id_arg(a, 0).and_then(|n| host(|h| h.dom.element(n).and_then(|e| e.prefix.as_deref().map(str::to_string))));
        Ok(or_null(p, ctx))
    }));
    // __createNs(namespace ("" for none, null for HTML), prefix or null, local name)
    v.push(("__createNs", |ctx, _, a| {
        let (ns, prefix, local) = (maybe(a, 0, ctx)?, maybe(a, 1, ctx)?, str_arg(a, 2, ctx)?);
        let e = Element { ns: ns.map(|n| n.as_str().into()), prefix: prefix.map(|p| p.as_str().into()), ..Element::new(&local, Vec::new()) };
        Ok(Value::from(host(|h| h.dom.create(NodeData::Element(e))) as f64))
    }));
    v.push(("__createPi", |ctx, _, a| {
        let (target, data) = (str_arg(a, 0, ctx)?, str_arg(a, 1, ctx)?);
        Ok(Value::from(host(|h| h.dom.create(NodeData::Pi(target, data))) as f64))
    }));
    // __cdata(id): is this text a CDATA section? With a true second argument it becomes one.
    v.push(("__cdata", |ctx, _, a| {
        let make = ctx.truthy(a.get(1));
        Ok(Value::from(id_arg(a, 0).is_some_and(|n| host(|h| if make { h.dom.cdata.insert(n) } else { h.dom.cdata.contains(&n) }))))
    }));
    // __attrNs(element, name) -> the namespace of an attribute, or null
    v.push(("__attrNs", |ctx, _, a| {
        let name = str_arg(a, 1, ctx)?;
        let ns = id_arg(a, 0).and_then(|n| host(|h| h.dom.element(n).and_then(|e| e.ns_of_attr(&name).map(|u| u.to_string()))));
        Ok(or_null(ns, ctx))
    }));
    // __nameAttr(element, name, namespace or null): say which namespace an attribute is in
    v.push(("__nameAttr", |ctx, _, a| {
        let (name, ns) = (str_arg(a, 1, ctx)?, maybe(a, 2, ctx)?);
        if let Some(n) = id_arg(a, 0) {
            host(|h| {
                if let NodeData::Element(e) = &mut h.dom.nodes[n].data {
                    e.attr_ns.retain(|(k, _)| *k != name);
                    if let Some(ns) = ns.filter(|u| !u.is_empty()) {
                        e.attr_ns.push((name, ns.as_str().into()));
                    }
                    crate::dom::changed();
                }
            });
        }
        Ok(UNDEFINED)
    }));
    // __findAttr(element, namespace or null, local name) -> the name an attribute is kept under, or null
    v.push(("__findAttr", |ctx, _, a| {
        let (ns, local) = (maybe(a, 1, ctx)?.unwrap_or_default(), str_arg(a, 2, ctx)?);
        let found = id_arg(a, 0).and_then(|n| {
            host(|h| {
                let e = h.dom.element(n)?;
                e.attrs.iter().find(|(k, _)| e.ns_of_attr(k).map_or("", |u| u) == ns && e.local_attr(k) == local).map(|(k, _)| k.clone())
            })
        });
        Ok(or_null(found, ctx))
    }));
    // __byTag(root, name): the elements with a name, as `getElementsByTagName` has it
    v.push(("__byTag", |ctx, _, a| {
        let name = str_arg(a, 1, ctx)?;
        let low = name.to_ascii_lowercase();
        let found = id_arg(a, 0).map(|root| {
            host(|h| {
                let html = !h.dom.in_xml(root);
                let mut all = h.dom.descendants(root);
                all.retain(|&n| h.dom.element(n).is_some_and(|e| name == "*" || {
                    let want = if html && e.ns.is_none() { &low } else { &name };
                    if e.prefix.is_none() { e.tag == *want } else { e.qname() == want.as_str() }
                }));
                all
            })
        });
        Ok(ids(found.unwrap_or_default(), ctx))
    }));
    // __byTagNs(root, namespace ("*" for any), local name ("*" for any))
    v.push(("__byTagNs", |ctx, _, a| {
        let (ns, local) = (maybe(a, 1, ctx)?.unwrap_or_default(), str_arg(a, 2, ctx)?);
        let found = id_arg(a, 0).map(|root| {
            host(|h| {
                let mut all = h.dom.descendants(root);
                all.retain(|&n| h.dom.element(n).is_some_and(|e| (local == "*" || e.tag == local) && (ns == "*" || e.ns.as_deref().unwrap_or(HTML_NS) == ns)));
                all
            })
        });
        Ok(ids(found.unwrap_or_default(), ctx))
    }));
    // __nsOf(element, prefix) -> namespace or null; __prefixOf(element, namespace) -> prefix or null
    v.push(("__nsOf", |ctx, _, a| {
        let prefix = maybe(a, 1, ctx)?.unwrap_or_default();
        let ns = id_arg(a, 0).and_then(|n| host(|h| locate(&h.dom, n, &prefix)));
        Ok(or_null(ns, ctx))
    }));
    v.push(("__prefixOf", |ctx, _, a| {
        let ns = str_arg(a, 1, ctx)?;
        let p = id_arg(a, 0).and_then(|n| host(|h| prefix_at(&h.dom, n, &ns)));
        Ok(or_null(p, ctx))
    }));
    // __sheetPis(doc) -> the instructions of a document that name style sheets, and __sheetPi(pi) -> [href, media, title]
    v.push(("__sheetPis", |ctx, _, a| {
        let found = id_arg(a, 0).map(|n| host(|h| crate::xmldoc::sheet_links(&h.dom, n))).unwrap_or_default();
        Ok(ids(found, ctx))
    }));
    v.push(("__sheetPi", |ctx, _, a| {
        let e = id_arg(a, 0).and_then(|n| host(|h| crate::xmldoc::sheet_element(&h.dom, n)));
        Ok(match e {
            Some(e) => texts(&["href", "media", "title"].map(|k| e.attr(k).unwrap_or("").to_string()), ctx),
            None => NULL,
        })
    }));
    // __xpathNames(expression) -> the prefixes in it, or null if it is not one
    v.push(("__xpathNames", |ctx, _, a| {
        let q = str_arg(a, 0, ctx)?;
        Ok(match xpath::prefixes(&q) {
            Ok(p) => texts(&p, ctx),
            Err(_) => NULL,
        })
    }));
    // __xpath(expression, node, name of an attribute of it or null, ...prefixes and namespaces)
    // -> a number, text or truth value, or the nodes, each as [node] or [element, name of attribute];
    // null if it asks for what is not there
    v.push(("__xpath", |ctx, _, a| {
        let (q, attr) = (str_arg(a, 0, ctx)?, maybe(a, 2, ctx)?);
        let mut spaces = Vec::new();
        for i in (3..a.n).step_by(2) {
            spaces.push((str_arg(a, i, ctx)?, str_arg(a, i + 1, ctx)?));
        }
        let Some(n) = id_arg(a, 1) else { return Ok(NULL) };
        let found = xpath::read(&q, &spaces).and_then(|q| {
            host(|h| {
                let from = match attr.and_then(|k| h.dom.element(n)?.attrs.iter().position(|(o, _)| *o == k)) {
                    Some(i) => Spot::Attr(n, i),
                    None => Spot::Node(n),
                };
                let v = xpath::find(&h.dom, &q, from)?;
                let named = match &v {
                    xpath::Value::Set(set) => set.iter().map(|s| match *s {
                        Spot::Node(n) => (n, None),
                        Spot::Attr(n, i) => (n, h.dom.element(n).map(|e| e.attrs[i].0.clone())),
                    }).collect(),
                    _ => Vec::new(),
                };
                Ok::<_, Fault>((v, named))
            })
        });
        Ok(match found {
            Err(_) => NULL,
            Ok((xpath::Value::Number(n), _)) => Value::from(n),
            Ok((xpath::Value::Text(t), _)) => s(&t, ctx),
            Ok((xpath::Value::Truth(b), _)) => Value::from(b),
            Ok((xpath::Value::Set(_), named)) => {
                let mut out = Vec::with_capacity(named.len());
                for (n, k) in named {
                    let id = Value::from(n as f64);
                    out.push(match k {
                        Some(k) => { let k = s(&k, ctx); array([id, k], ctx) }
                        None => array([id], ctx),
                    });
                }
                array(out, ctx)
            }
        })
    }));
}
