//! XML documents as pages: reading them, the style sheets they name, what is shown of one that is
//! not well formed, and the tree that one without any style is shown as.

use crate::dom::{Dom, Element, NodeData, NodeId, XmlDoc};
use crate::xml::{pseudo_attr, Error};

/// Is this the content type of XML?
pub fn is_xml(content_type: &str) -> bool {
    let ty = essence(content_type);
    ty == "text/xml" || ty == "application/xml" || (ty.ends_with("+xml") && ty.contains('/'))
}

fn essence(content_type: &str) -> String {
    content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase()
}

/// Read a page.
pub fn page(bytes: &[u8], content_type: &str) -> Dom {
    let mut dom = Dom::new();
    let whole = into(&mut dom, Dom::ROOT, bytes, content_type);
    if whole && !known(&dom) && sheet_links(&dom, Dom::ROOT).is_empty() {
        show_tree(&mut dom);
    }
    dom
}

/// Read a document into a node made for it. True if it was well formed; if not, it holds what was
/// read before the error, and says what that was.
pub fn into(dom: &mut Dom, doc: NodeId, bytes: &[u8], content_type: &str) -> bool {
    let (text, encoding, error) = match crate::xml::decode(bytes, content_type) {
        Ok((text, name)) => (text, name, None),
        Err(e) => (String::new(), "UTF-8", Some(e)),
    };
    let read = crate::xml::read(&text);
    let error = error.or(read.error);
    take(read.dom, dom, doc);
    dom.xml.insert(doc, XmlDoc { kind: essence(content_type).into(), encoding: encoding.into() });
    if let Some(e) = &error {
        complain(dom, doc, e);
    }
    error.is_none()
}

/// Move all of a document that was read by itself to a node of another.
pub fn take(from: Dom, dom: &mut Dom, doc: NodeId) {
    if doc == Dom::ROOT && dom.nodes.len() == 1 {
        *dom = from;
        return;
    }
    for &c in &from.nodes[Dom::ROOT].children {
        let k = crate::js::import(&from, c, dom);
        dom.append(doc, k);
    }
}

/// Is there anything in the document whose look is known: HTML, SVG or MathML?
fn known(dom: &Dom) -> bool {
    dom.nodes.iter().any(|n| matches!(&n.data, NodeData::Element(e) if match e.ns.as_deref() {
        None => e.tag != "#document-fragment",
        Some(u) => matches!(u, crate::html::SVG_NS | "http://www.w3.org/1998/Math/MathML"),
    }))
}

/// The style sheets that a document names before its root element, by the nodes that name them.
pub fn sheet_links(dom: &Dom, doc: NodeId) -> Vec<NodeId> {
    dom.nodes[doc].children.iter().copied().take_while(|&n| dom.element(n).is_none()).filter(|&n| sheet_element(dom, n).is_some()).collect()
}

/// The `<link>` that says the same as an `<?xml-stylesheet?>` with a sheet of CSS.
pub fn sheet_element(dom: &Dom, n: NodeId) -> Option<Element> {
    let NodeData::Pi(target, data) = &dom.nodes[n].data else { return None };
    let doc = dom.nodes[n].parent?;
    if target != "xml-stylesheet" || !dom.xml.contains_key(&doc) || dom.nodes[doc].children.iter().take_while(|&&k| k != n).any(|&k| dom.element(k).is_some()) {
        return None;
    }
    let get = |name: &str| pseudo_attr(data, name);
    if get("type").is_some_and(|t| essence(&t) != "text/css") {
        return None;
    }
    let href = get("href").filter(|h| !h.starts_with('#'))?;
    let rel = if get("alternate").as_deref() == Some("yes") { "alternate stylesheet" } else { "stylesheet" };
    let mut attrs = vec![("rel".to_string(), rel.to_string()), ("href".to_string(), href)];
    attrs.extend(["type", "media", "title"].into_iter().filter_map(|k| Some((k.to_string(), get(k)?))));
    Some(Element::new("link", attrs))
}

/// The element whose text is the title of a document: `<title>`, of HTML or, for a drawing, its own.
pub fn title(dom: &Dom, doc: NodeId) -> Option<NodeId> {
    let root = dom.document_element(doc)?;
    let kids = |of: NodeId| dom.nodes[of].children.iter().copied();
    if let Some(svg) = dom.element(root)?.ns.as_deref().filter(|u| *u == crate::html::SVG_NS) {
        return kids(root).find(|&k| dom.element(k).is_some_and(|e| e.tag == "title" && e.ns.as_deref() == Some(svg)));
    }
    dom.descendants(doc).into_iter().find(|&k| dom.element(k).is_some_and(|e| e.tag == "title" && e.ns.is_none()))
}

/// Does the document ask to be turned into another by a style sheet of XSLT?
fn wants_xslt(dom: &Dom) -> bool {
    dom.nodes[Dom::ROOT].children.iter().any(|&n| matches!(&dom.nodes[n].data, NodeData::Pi(t, d) if t == "xml-stylesheet" && pseudo_attr(d, "type").is_some_and(|t| essence(&t).contains("xsl"))))
}

// ───────────────────────────── making nodes ─────────────────────────────

fn el(dom: &mut Dom, parent: NodeId, tag: &str, attrs: &[(&str, &str)]) -> NodeId {
    let n = dom.create(NodeData::Element(Element::new(tag, attrs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect())));
    dom.append(parent, n);
    n
}

fn text(dom: &mut Dom, parent: NodeId, t: &str) {
    let n = dom.create(NodeData::Text(t.to_string()));
    dom.append(parent, n);
}

fn styled(dom: &mut Dom, parent: NodeId, class: &str, t: &str) -> NodeId {
    let n = el(dom, parent, "span", &[("class", class)]);
    text(dom, n, t);
    n
}

// ───────────────────────────── errors ─────────────────────────────

/// Say at the head of a document what is wrong with it.
fn complain(dom: &mut Dom, doc: NodeId, e: &Error) {
    let root = dom.document_element(doc);
    let holder = match root {
        // A drawing has no room for text: the page is made around it.
        Some(r) if dom.element(r).is_some_and(|e| e.ns.as_deref() == Some(crate::html::SVG_NS)) => {
            dom.detach(r);
            let html = el(dom, doc, "html", &[]);
            let body = el(dom, html, "body", &[]);
            dom.append(body, r);
            body
        }
        Some(r) => r,
        None => {
            let html = el(dom, doc, "html", &[]);
            el(dom, html, "body", &[])
        }
    };
    let first = dom.nodes[holder].children.first().copied();
    let look = "display: block; white-space: pre-wrap; border: 2px solid #c77; padding: 0 1em 0 1em; margin: 1em; background-color: #fdd; color: black";
    let b = el(dom, holder, "parsererror", &[("style", look)]);
    let h = el(dom, b, "h3", &[]);
    text(dom, h, "This page contains the following errors:");
    let d = el(dom, b, "div", &[("style", "font-family:monospace;font-size:12px")]);
    text(dom, d, &format!("error on line {} at column {}: {}\n", e.line, e.column, e.message));
    let h = el(dom, b, "h3", &[]);
    text(dom, h, "Below is a rendering of the page up to the first error.");
    if let Some(f) = first {
        dom.detach(b);
        dom.insert_before(holder, b, f);
    }
}

// ───────────────────────────── the tree ─────────────────────────────

const LOOK: &str = ":host { display: block !important; background: white; color: black; font: 13px monospace }
.head { font: 16px serif; border-bottom: 2px solid black; padding: 10px 0 5px; margin: 0 10px 10px }
.tree { margin: 0 10px 10px 24px }
details, .line { display: block; margin: 0 }
summary { display: block; margin-left: -14px; cursor: default }
summary::before { content: '\\25B8'; display: inline-block; width: 14px; color: #888 }
details[open] > summary::before { content: '\\25BE' }
details[open] > summary > .rest { display: none }
.in { margin-left: 13px }
.tag { color: #881280 }
.name { color: #994500 }
.value { color: #1a1aa6 }
.note { color: #236e25; white-space: pre-wrap }
.text { white-space: pre-wrap }";

/// Show the page as the tree it is, in a shadow tree of its root element, where the page's own nodes stay as they are.
fn show_tree(dom: &mut Dom) {
    let Some(root) = dom.document_element(Dom::ROOT) else { return };
    let message = if wants_xslt(dom) {
        "This document asks to be formatted with XSLT, which this browser does not support. The document tree is shown below."
    } else {
        "This XML file does not appear to have any style information associated with it. The document tree is shown below."
    };
    let nodes = dom.nodes[Dom::ROOT].children.clone();
    let shadow = dom.attach_shadow(root, false);
    let style = el(dom, shadow, "style", &[]);
    text(dom, style, LOOK);
    let head = el(dom, shadow, "div", &[("class", "head")]);
    text(dom, head, message);
    let tree = el(dom, shadow, "div", &[("class", "tree")]);
    // What is still to be shown, and where: the next one last. Documents may be deeper than the stack.
    let mut todo: Vec<Todo> = nodes.iter().rev().map(|&n| Todo::Node(n, tree, 0)).collect();
    while let Some(next) = todo.pop() {
        match next {
            Todo::Node(n, at, depth) => show(dom, n, at, depth, &mut todo),
            Todo::End(name, at) => {
                let l = el(dom, at, "div", &[("class", "line")]);
                styled(dom, l, "tag", &format!("</{name}>"));
            }
        }
    }
}

enum Todo {
    /// A node, where to show it, and how deep it is.
    Node(NodeId, NodeId, usize),
    End(String, NodeId),
}

/// Elements deeper than this no longer fold, nor stand further in.
const FOLDS: usize = 100;

fn show(dom: &mut Dom, n: NodeId, at: NodeId, depth: usize, todo: &mut Vec<Todo>) {
    let line = |dom: &mut Dom, class: &str, t: &str| {
        let l = el(dom, at, "div", &[("class", "line")]);
        styled(dom, l, class, t);
    };
    match &dom.nodes[n].data {
        NodeData::Text(t) if dom.cdata.contains(&n) => line(dom, "text", &format!("<![CDATA[{t}]]>")),
        NodeData::Text(t) if t.trim().is_empty() => {}
        NodeData::Text(t) => line(dom, "text", &t.trim().to_string()),
        NodeData::Comment(t) => line(dom, "note", &format!("<!--{t}-->")),
        NodeData::Pi(t, d) => line(dom, "note", &format!("<?{t} {d}?>")),
        NodeData::Element(e) => {
            let (name, attrs) = (e.qname().into_owned(), e.attrs.clone());
            let kids = dom.nodes[n].children.clone();
            let start = |dom: &mut Dom, at: NodeId, end: &str| {
                let tag = styled(dom, at, "tag", &format!("<{name}"));
                for (k, v) in &attrs {
                    text(dom, tag, " ");
                    styled(dom, tag, "name", k);
                    text(dom, tag, "=\"");
                    styled(dom, tag, "value", v);
                    text(dom, tag, "\"");
                }
                text(dom, tag, end);
            };
            let only_text = match kids.as_slice() {
                [k] if !dom.cdata.contains(k) => match &dom.nodes[*k].data {
                    NodeData::Text(t) => Some(t.trim().to_string()),
                    _ => None,
                },
                _ => None,
            };
            if kids.is_empty() || only_text.as_ref().is_some_and(|t| t.len() < 1000) {
                let l = el(dom, at, "div", &[("class", "line")]);
                start(dom, l, if kids.is_empty() { "/>" } else { ">" });
                if let Some(t) = only_text {
                    styled(dom, l, "text", &t);
                    styled(dom, l, "tag", &format!("</{name}>"));
                }
                return;
            }
            if depth >= FOLDS {
                let l = el(dom, at, "div", &[("class", "line")]);
                start(dom, l, ">");
                todo.push(Todo::End(name, at));
                todo.extend(kids.iter().rev().map(|&k| Todo::Node(k, at, depth + 1)));
                return;
            }
            let fold = el(dom, at, "details", &[("open", "")]);
            let summary = el(dom, fold, "summary", &[]);
            start(dom, summary, ">");
            let rest = el(dom, summary, "span", &[("class", "rest")]);
            text(dom, rest, "\u{2026}");
            styled(dom, rest, "tag", &format!("</{name}>"));
            let inside = el(dom, fold, "div", &[("class", "in")]);
            let l = el(dom, fold, "div", &[("class", "line")]);
            styled(dom, l, "tag", &format!("</{name}>"));
            todo.extend(kids.iter().rev().map(|&k| Todo::Node(k, inside, depth + 1)));
        }
        NodeData::Doctype(_) | NodeData::Document => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::font::Fonts;
    use crate::net::Net;
    use crate::page::Page;

    struct Asked(Net, Fonts, Page);

    fn show_bytes(kind: &str, bytes: &[u8]) -> Asked {
        let (mut net, mut fonts) = (Net::default(), Fonts::new());
        let url = url::Url::parse("https://site.example/dir/page.xml").unwrap();
        let page = Page::build_with(&url, || super::page(bytes, kind), &mut net, &mut fonts, 800.0, 600.0, true);
        Asked(net, fonts, page)
    }

    fn show(kind: &str, text: &str) -> Asked {
        show_bytes(kind, text.as_bytes())
    }

    impl Asked {
        /// What an expression comes to, as JSON.
        fn ask(&mut self, expr: &str) -> String {
            let Asked(net, fonts, page) = self;
            page.evaluate(net, fonts, &format!("try {{ document.documentElement.setAttribute('out', JSON.stringify({expr})) }} catch (e) {{ document.documentElement.setAttribute('out', 'threw ' + e.name) }}")).unwrap();
            let root = page.dom.document_element(Dom::ROOT).unwrap();
            page.dom.element(root).unwrap().attr("out").unwrap_or("").to_string()
        }

        /// The colour of the text of the first element with this name.
        fn color(&self, name: &str) -> (u8, u8, u8) {
            let dom = &self.2.dom;
            let n = dom.descendants(Dom::ROOT).into_iter().find(|&n| dom.element(n).is_some_and(|e| e.qname() == name)).unwrap();
            let c = self.2.styles.as_ref().unwrap().styles[n].as_ref().unwrap().color;
            (c.r, c.g, c.b)
        }
    }

    const XHTML: &str = "application/xhtml+xml";
    const RED: (u8, u8, u8) = (255, 0, 0);

    fn xhtml(body: &str) -> Asked {
        show(XHTML, &format!("<html xmlns='http://www.w3.org/1999/xhtml'><head><title>T</title></head><body>{body}</body></html>"))
    }

    #[test]
    fn a_page_of_xhtml_is_read_as_xml() {
        let mut p = xhtml("<p id='a'>1<br/>2</p><div/><P>x</P><table><tr><td>c</td></tr></table><script>//<![CDATA[\nif (1 < 2 && true) document.body.setAttribute('ran', 'yes');\n//]]></script>");
        assert_eq!(p.2.title, "T");
        assert_eq!(p.ask("[document.contentType, document.compatMode, document.constructor.name, document.body.getAttribute('ran')]"), r#"["application/xhtml+xml","CSS1Compat","XMLDocument","yes"]"#);
        // Nothing is implied and names keep their case; an element that closes itself holds nothing.
        assert_eq!(p.ask("[document.querySelector('p').tagName, document.querySelector('tbody'), document.querySelector('div').childNodes.length, document.querySelectorAll('P').length, document.getElementsByTagName('p').length]"), r#"["p",null,0,1,1]"#);
        assert_eq!(p.ask("[document.createElement('DIV').localName, document.createElement('div').namespaceURI, document.createElement('div').constructor.name]"), r#"["DIV","http://www.w3.org/1999/xhtml","HTMLDivElement"]"#);
        assert_eq!(p.ask("document.write('x')"), "threw InvalidStateError");
        assert_eq!(p.ask("[document.querySelector('#a').innerHTML, new XMLSerializer().serializeToString(document.querySelector('#a br'))]"), r#"["1<br xmlns=\"http://www.w3.org/1999/xhtml\" />2","<br xmlns=\"http://www.w3.org/1999/xhtml\" />"]"#);
        assert_eq!(p.ask("document.body.innerHTML = '<br>'"), "threw SyntaxError");
        assert_eq!(p.ask("(document.querySelector('#a').innerHTML = '<B>x</B><i/>', document.querySelector('#a').firstChild.localName + document.querySelector('#a').childNodes.length)"), r#""B2""#);
    }

    #[test]
    fn styles_of_xhtml_go_by_exact_names_and_namespaces() {
        let p = show(XHTML, "<html xmlns='http://www.w3.org/1999/xhtml'><head><style><![CDATA[ @namespace s 'urn:s'; P { color: red } s|q { color: red } r > *|q { color: red } ]]></style></head><body><p>a</p><P>b</P><s:q xmlns:s='urn:s'>c</s:q><q>d</q></body></html>");
        assert_eq!((p.color("p"), p.color("P"), p.color("s:q"), p.color("q")), ((0, 0, 0), RED, RED, (0, 0, 0)));
    }

    #[test]
    fn what_namespace_rules_say() {
        let look = |css: &str| {
            let p = show("text/xml", &format!("<r xmlns='http://www.w3.org/1999/xhtml'><style>{css}</style><x:e xmlns:x='urn:x' x:k='v'>1</x:e><n xmlns=''>2</n><e k='v'>3</e></r>"));
            [p.color("x:e") == RED, p.color("n") == RED, p.color("e") == RED]
        };
        for (css, is) in [
            ("@namespace 'urn:x'; e { color: red }", [true, false, false]), ("@namespace 'urn:x'; * { color: red }", [true, false, false]), ("@namespace 'urn:x'; *|e { color: red }", [true, false, true]),
            ("|n { color: red }", [false, true, false]), ("|* { color: red }", [false, true, false]), ("@namespace y 'urn:x'; y|* { color: red }", [true, false, false]),
            ("@namespace y 'urn:x'; [y|k] { color: red }", [true, false, false]), ("[k] { color: red }", [false, false, true]), ("[*|k=v] { color: red }", [true, false, true]),
            // What is no rule, or not where it may be, is passed over; so is a declaration with a block.
            ("@import x {} @odd y { z: 1 } @namespace \u{5c}75rl(urn:x); @import 'n'; @namespace y 'urn:x'; @namespace 'urn:n' {} y|e, e { color: red }", [true, false, false]),
            // A prefix nobody declared spoils the rule, and a declaration after a rule is none.
            ("z|e, e { color: red }", [false; 3]), ("a { } @namespace 'urn:x'; e { color: red }", [true, false, true]),
            // Names in :is() and :not() that name no type mean any namespace.
            ("@namespace 'urn:x'; *|*:not([k]):not(*|style):not(*|r) { color: red }", [true, true, false]),
        ] {
            assert_eq!(look(css), is, "{css}");
        }
    }

    #[test]
    fn a_document_names_its_style_sheets_before_its_root() {
        let mut p = show("application/xml", "<?xml-stylesheet type='text/css' href='data:text/css,Item{color:red;display:block}'?><?xml-stylesheet href='data:text/css,item{color:red}' alternate='yes'?><?xml-stylesheet href='data:text/css,item{color:red}' media='print'?><doc><Item>a</Item><item>b</item></doc>");
        assert_eq!((p.color("Item"), p.color("item")), (RED, (0, 0, 0)));
        assert_eq!(p.ask("[document.styleSheets.length, document.firstChild.target, document.firstChild.sheet === document.styleSheets[0], document.styleSheets[0].cssRules.length, document.documentElement.shadowRoot]"), r#"[3,"xml-stylesheet",true,1,null]"#);
        // It has a style of its own, and so is not shown as a tree.
        assert!(p.2.dom.shadow_of(p.2.dom.document_element(Dom::ROOT).unwrap()).is_none());
    }

    #[test]
    fn a_document_without_style_is_shown_as_a_tree_that_scripts_do_not_see() {
        let mut p = show("text/xml", "<!--c--><r a='1'><b>t</b><e/><?p d?><![CDATA[<x>]]></r>");
        let dom = &p.2.dom;
        let shadow = dom.shadow_of(dom.document_element(Dom::ROOT).unwrap()).unwrap().0;
        let text = dom.descendants(shadow).into_iter().filter(|&n| dom.tag(n) != "style" && dom.nodes[n].parent.is_some_and(|p| dom.tag(p) != "style")).filter_map(|n| if let NodeData::Text(t) = &dom.nodes[n].data { Some(t.as_str()) } else { None }).collect::<String>();
        assert!(text.contains("does not appear to have any style"), "{text}");
        assert!(text.ends_with("<!--c--><r a=\"1\">\u{2026}</r><b>t</b><e/><?p d?><![CDATA[<x>]]></r>"), "{text}");
        assert!(p.2.height > 100.0);
        assert_eq!(p.ask("[document.documentElement.childNodes.length, document.childNodes.length, document.documentElement.shadowRoot, document.contentType, document.createElement('A').namespaceURI]"), r#"[4,2,null,"text/xml",null]"#);
    }

    #[test]
    fn a_click_folds_an_element_of_the_tree() {
        let Asked(mut net, mut fonts, mut page) = show("text/xml", "<r><b>one</b><b>two</b></r>");
        let summary = page.dom.descendants(page.dom.shadow_of(page.dom.document_element(Dom::ROOT).unwrap()).unwrap().0).into_iter().find(|&n| page.dom.tag(n) == "summary").unwrap();
        let mut tall = Vec::new();
        for _ in 0..3 {
            page.layout(&mut net, &mut fonts, 800.0, 600.0);
            let details = page.dom.nodes[summary].parent.unwrap();
            let [r, _] = crate::layout::rect_of(page.root.as_ref().unwrap(), &page.dom, details).unwrap();
            tall.push(r.3 - r.1);
            let [r, _] = crate::layout::rect_of(page.root.as_ref().unwrap(), &page.dom, summary).unwrap();
            page.pointer_down(&mut net, &mut fonts, r.0 + 20.0, (r.1 + r.3) / 2.0, 1);
            page.pointer_up(&mut net, &mut fonts, r.0 + 20.0, (r.1 + r.3) / 2.0, 1);
        }
        assert!(tall[1] < tall[0] / 2.0 && tall[2] == tall[0], "{tall:?}");
    }

    #[test]
    fn what_is_not_well_formed_says_where() {
        let mut p = xhtml("<p>one</p>\n<p>two</b>");
        assert_eq!(p.ask("[document.documentElement.firstChild.localName, document.querySelectorAll('p').length, /line 2 at column 9/.test(document.documentElement.firstChild.textContent)]"), r#"["parsererror",2,true]"#);
        let mut p = show("text/xml", "");
        assert_eq!(p.ask("document.querySelector('parsererror') !== null"), "true");
    }

    #[test]
    fn hostile_documents_are_shown_as_errors_and_end_nothing() {
        // As deep as is read, laid out and painted, and written by scripts, on a thread like those of tabs.
        let deep = format!("{}x{}", "<div>".repeat(4990), "</div>".repeat(4990));
        let run = move || {
            let mut p = xhtml(&deep);
            assert_eq!(p.ask("new XMLSerializer().serializeToString(document).length > 50000 && document.body.cloneNode(true).textContent"), r#""x""#);
            for text in ["<a>".repeat(100_000), format!("<!DOCTYPE a [<!ENTITY a0 'ha'>{}]><a>&a9;</a>", (1..10).map(|i| format!("<!ENTITY a{i} '{}'>", format!("&a{};", i - 1).repeat(10))).collect::<String>())] {
                let mut p = show("text/xml", &text);
                assert_eq!(p.ask("document.querySelector('parsererror') !== null"), "true");
            }
            // A tree without a style that is as deep.
            show("text/xml", &format!("{}{}", "<a>".repeat(5000), "</a>".repeat(5000)));
        };
        std::thread::Builder::new().stack_size(64 << 20).spawn(run).unwrap().join().unwrap();
    }

    #[test]
    fn scripts_read_and_write_xml() {
        let mut p = show("application/xml", "<r xmlns:p='urn:p' p:k='1'><p:c/></r>");
        assert_eq!(p.ask("['r', null, 'urn:p'].map((x, i) => i ? document.documentElement.lookupPrefix(x) : document.documentElement.lookupNamespaceURI('p'))"), r#"["urn:p",null,"p"]"#);
        assert_eq!(p.ask("(e => [e.getAttributeNS('urn:p', 'k'), e.getAttribute('p:k'), e.getAttributeNode('p:k').localName, e.firstChild.prefix, e.firstChild.tagName, document.getElementsByTagNameNS('urn:p', '*').length])(document.documentElement)"), r#"["1","1","k","p","p:c",1]"#);
        assert_eq!(p.ask("(d => [d.contentType, d.documentElement.firstChild.nodeType, d.documentElement.lastChild.target, d.documentElement.ownerDocument === d, new XMLSerializer().serializeToString(d)])(new DOMParser().parseFromString('<a><![CDATA[<]]><?t u?></a>', 'text/xml'))"), r#"["text/xml",4,"t",true,"<a><![CDATA[<]]><?t u?></a>"]"#);
        assert_eq!(p.ask("(d => [d.documentElement.localName, d.documentElement.namespaceURI])(new DOMParser().parseFromString('<a>', 'text/xml'))"), r#"["parsererror","http://www.mozilla.org/newlayout/xml/parsererror.xml"]"#);
        assert_eq!(p.ask("(d => { const e = d.documentElement; e.setAttributeNS('urn:z', 'z:k', 'v'); e.appendChild(d.createCDATASection('c')); e.appendChild(d.createProcessingInstruction('t', 'u')); return [d.contentType, new XMLSerializer().serializeToString(d)]; })(document.implementation.createDocument('urn:q', 'q:r'))"), r#"["application/xml","<q:r xmlns:q=\"urn:q\" xmlns:z=\"urn:z\" z:k=\"v\"><![CDATA[c]]><?t u?></q:r>"]"#);
        assert_eq!(p.ask("document.createProcessingInstruction('t', 'a?>b')"), "threw InvalidCharacterError");
    }

    #[test]
    fn copies_of_documents_are_documents_and_scripts_run_once() {
        let mut p = xhtml("<script id='s'>window.ran = (window.ran || 0) + 1;</script>");
        assert_eq!(p.ask("(d => [d.nodeType, d.contentType, d.URL, d.baseURI, d.querySelectorAll('script').length])(document.cloneNode(true))"), r#"[9,"application/xhtml+xml","https://site.example/dir/page.xml","https://site.example/dir/page.xml",1]"#);
        assert_eq!(p.ask("(document.body.appendChild(document.querySelector('#s').cloneNode(true)), document.body.appendChild(new DOMParser().parseFromString(\"<script xmlns='http://www.w3.org/1999/xhtml'>window.ran = 9</script>\", 'text/xml').documentElement), window.ran)"), "1");
        assert_eq!(p.ask("window.ran"), "1");
        assert_eq!(p.ask("(d => { d.documentElement.innerHTML = \"<base xmlns='http://www.w3.org/1999/xhtml' href='/other/'/>\"; return [d.URL, d.baseURI]; })(new DOMParser().parseFromString('<a/>', 'text/xml'))"), r#"["https://site.example/dir/page.xml","https://site.example/other/"]"#);
        assert_eq!(p.ask("[document.implementation.createDocument('urn:a', 'a').baseURI, new Text('t').data, new Comment().data, new DocumentFragment().nodeType]"), r#"["about:blank","t","",11]"#);
        assert_eq!(p.ask("(r => { r.selectNodeContents(document.documentElement); return new XMLSerializer().serializeToString(r.createContextualFragment(\"<html><head><title>t</title></head><body><b>x</b>y</body></html>\")); })(document.createRange())"), r#""<title xmlns=\"http://www.w3.org/1999/xhtml\">t</title><b xmlns=\"http://www.w3.org/1999/xhtml\">x</b>y""#);
    }

    #[test]
    fn scripts_ask_with_xpath() {
        let mut p = show("application/xml", "<r xmlns:p='urn:p'><i n='2'>b</i><i n='1'>a</i><p:j/></r>");
        assert_eq!(p.ask("[document.evaluate('count(//i)', document, null, 1).numberValue, document.evaluate('//i[@n=1]', document, null, XPathResult.STRING_TYPE).stringValue, document.evaluate('//p:j', document, document.documentElement, 9).singleNodeValue.prefix]"), r#"[2,"a","p"]"#);
        assert_eq!(p.ask("(r => { const o = []; for (let n; (n = r.iterateNext());) o.push(n.value); return o; })(document.evaluate('//@n', document, null, 0))"), r#"["2","1"]"#);
        assert_eq!(p.ask("document.evaluate('//x:j', document, null)"), "threw NamespaceError");
        assert_eq!(p.ask("document.evaluate('//[', document, null)"), "threw SyntaxError");
    }

    #[test]
    fn a_drawing_of_its_own_fills_the_window_and_runs_its_scripts() {
        let mut p = show("image/svg+xml", "<svg xmlns='http://www.w3.org/2000/svg'><title>D</title><rect width='100%' height='100%' fill='red'/><script>document.documentElement.setAttribute('ran', 'yes')</script></svg>");
        assert_eq!(p.2.title, "D");
        assert_eq!(p.ask("(r => [document.documentElement.getAttribute('ran'), document.documentElement.namespaceURI, r.left, r.top, r.width, r.height])(document.documentElement.getBoundingClientRect())"), r#"["yes","http://www.w3.org/2000/svg",0,0,800,600]"#);
    }

    #[test]
    fn pages_say_what_encoding_they_were_in() {
        let mut p = show_bytes("text/xml", b"<?xml version='1.0' encoding='koi8-r'?><a>\xD0</a>");
        assert_eq!(p.ask("[document.characterSet, document.documentElement.textContent]"), "[\"KOI8-R\",\"\u{43f}\"]");
    }
}
