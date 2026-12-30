use crate::css::{self, Color, Display};
use crate::dom::{Dom, NodeId};
use crate::font::Fonts;
use crate::layout::{FragKind, LBox};
use crate::net::Net;
use crate::page::Page;
use crate::{html, style};
use std::rc::Rc;
use url::Url;

fn tags(dom: &Dom, id: NodeId) -> String {
    let mut s = String::new();
    for &c in &dom.nodes[id].children {
        if dom.element(c).is_some() {
            s.push_str(dom.tag(c));
            let inner = tags(dom, c);
            if !inner.is_empty() {
                s.push('(');
                s.push_str(&inner);
                s.push(')');
            }
            s.push(' ');
        }
    }
    s.trim_end().to_string()
}

#[test]
fn html_implied_structure() {
    let dom = html::parse("<title>t</title><p>one<p>two<ul><li>a<li>b</ul>");
    assert_eq!(tags(&dom, Dom::ROOT), "html(head(title) body(p p ul(li li)))");
}

#[test]
fn html_table_gets_tbody_and_rows() {
    let dom = html::parse("<!DOCTYPE html><table><td>x<td>y<tr><th>z</table><p>after");
    assert_eq!(tags(&dom, Dom::ROOT), "html(head body(table(tbody(tr(td td) tr(th))) p))");
    assert!(!dom.quirks);
}

#[test]
fn html_entities_and_raw_text() {
    let dom = html::parse("<p title='a&amp;b'>&lt;x&gt; &#65;&#x42; &copy; &bogus; AT&T</p><script>if (a<b) '</p>'</script>");
    let p = dom.find_tag("p").unwrap();
    assert_eq!(dom.text_content(p), "<x> AB \u{A9} &bogus; AT&T");
    assert_eq!(dom.element(p).unwrap().attr("title"), Some("a&b"));
    let s = dom.find_tag("script").unwrap();
    assert_eq!(dom.text_content(s), "if (a<b) '</p>'");
}

#[test]
fn html_quirks_without_doctype() {
    assert!(html::parse("<p>x").quirks);
}

#[test]
fn css_error_recovery() {
    let sheet = css::parse_stylesheet(
        "p { color: red; color: ; bogus: 1; width: 10 } \
         @unknown { x } \
         div & span { color: blue } \
         .ok { margin: 1px 2px; color: #0f0 !important } \
         a { color: 'unterminated\n; } b { color: blue }",
    );
    // p (only `color: red` survives), .ok, and b; the invalid selector and bad string are dropped.
    assert_eq!(sheet.rules.len(), 3);
    assert_eq!(sheet.rules[0].decls.len(), 1);
    assert_eq!(sheet.rules[1].decls.len(), 5);
    assert!(sheet.rules[1].decls[4].2);
}

#[test]
fn css_colors() {
    let c = |s: &str| css::parse_color(&css::tokenize(s)[0]).unwrap().unwrap();
    assert_eq!(c("red"), Color::rgb(255, 0, 0));
    assert_eq!(c("#0f0"), Color::rgb(0, 255, 0));
    assert_eq!(c("rgb(1, 2, 3)"), Color::rgb(1, 2, 3));
    assert_eq!(c("hsl(240, 100%, 50%)"), Color::rgb(0, 0, 255));
    assert_eq!(c("rgba(0,0,0,0.5)").a, 128);
}

#[test]
fn selector_specificity_and_matching() {
    let sel = |s: &str| css::parse_selector(&css::tokenize(s)).unwrap();
    assert_eq!(sel("#a .b p").specificity, (1 << 16) | (1 << 8) | 1);
    assert_eq!(sel("li:nth-child(2n+1)").specificity, (1 << 8) | 1);
    assert!(css::parse_selector(&css::tokenize("p >")).is_none());

    let dom = html::parse("<div id=a><p class='x y'>1</p><p>2</p><span>3</span></div>");
    let ps: Vec<NodeId> = dom.descendants(Dom::ROOT).into_iter().filter(|&n| dom.tag(n) == "p").collect();
    let span = dom.find_tag("span").unwrap();
    let m = |n: NodeId, s: &str| {
        let s = sel(s);
        style::matches(&dom, n, &s, s.compounds.len() - 1)
    };
    assert!(m(ps[0], "div > p.x.y"));
    assert!(m(ps[0], "#a p:first-child"));
    assert!(!m(ps[1], "p:first-child"));
    assert!(m(ps[1], "p + p"));
    assert!(m(span, "p ~ span:last-child"));
    assert!(m(ps[1], "p:nth-child(2)"));
    assert!(m(ps[0], "p:not(.z)[class~=y]"));
    assert!(!m(span, "body > span"));
}

#[test]
fn cascade_and_inheritance() {
    let dom = html::parse("<div style='color: red'><p id=p class=c>x<em>y</em></p></div>");
    let sheet = Rc::new(css::parse_stylesheet("p { color: blue; display: inline } .c { color: green !important } #p { color: black; font-size: 2em }"));
    let tree = style::compute(&dom, &[sheet], 800.0, 600.0);
    let p = tree.styles[dom.find_tag("p").unwrap()].clone().unwrap();
    let em = tree.styles[dom.find_tag("em").unwrap()].clone().unwrap();
    assert_eq!(p.color, Color::rgb(0, 128, 0));
    assert_eq!(p.display, Display::Inline);
    assert_eq!(p.font_size, 32.0);
    assert_eq!(em.color, Color::rgb(0, 128, 0));
    assert!(em.italic);
}

fn load(html: &str) -> Page {
    let mut fonts = Fonts::new();
    let mut net = Net::default();
    Page::from_html(&Url::parse("about:blank").unwrap(), html, &mut net, &mut fonts, 800.0, 600.0)
}

fn find<'a>(b: &'a LBox, dom: &Dom, id: &str) -> Option<&'a LBox> {
    if b.node.filter(|&n| n != usize::MAX).and_then(|n| dom.element(n)).is_some_and(|e| e.id.as_deref() == Some(id)) {
        return Some(b);
    }
    for l in &b.lines {
        for f in &l.frags {
            if let FragKind::Atomic(a) = &f.kind {
                if let Some(r) = find(a, dom, id) {
                    return Some(r);
                }
            }
        }
    }
    b.children.iter().find_map(|c| find(c, dom, id))
}

#[test]
fn layout_block_and_margin_collapsing() {
    let page = load("<!DOCTYPE html><div id=a style='width:100px;height:50px;margin:10px;padding:5px;border:2px solid'></div><div id=b style='margin-top:30px;height:10px'></div>");
    let root = page.root.as_ref().unwrap();
    let a = find(root, &page.dom, "a").unwrap();
    // Body margin (8) collapses with the div's top margin (10): the larger wins.
    assert_eq!((a.x, a.y, a.w, a.h), (8.0 + 10.0 + 7.0, 10.0 + 7.0, 100.0, 50.0));
    let b = find(root, &page.dom, "b").unwrap();
    // a's bottom margin (10) collapses with b's top margin (30).
    assert_eq!(b.y, 10.0 + 64.0 + 30.0);
    assert_eq!(b.w, 800.0 - 16.0);
}

#[test]
fn layout_floats_and_clear() {
    let page = load(
        "<!DOCTYPE html><body style='margin:0'><div id=l style='float:left;width:300px;height:40px'></div>\
         <div id=r style='float:right;width:200px;height:80px'></div>\
         <div id=w style='float:left;width:400px;height:10px'></div>\
         <div id=c style='clear:both;height:5px'></div>",
    );
    let root = page.root.as_ref().unwrap();
    let g = |id| {
        let b = find(root, &page.dom, id).unwrap();
        (b.x, b.y)
    };
    assert_eq!(g("l"), (0.0, 0.0));
    assert_eq!(g("r"), (600.0, 0.0));
    // 400px does not fit in the 300px gap, so it drops below the left float.
    assert_eq!(g("w"), (0.0, 40.0));
    assert_eq!(g("c"), (0.0, 80.0));
}

#[test]
fn layout_text_wraps_and_positions() {
    let page = load(
        "<!DOCTYPE html><body style='margin:0'><p id=p style='width:120px;margin:0'>aaaa bbbb cccc dddd eeee ffff gggg hhhh</p>\
         <div style='position:relative;margin-left:50px;height:100px'><div id=abs style='position:absolute;right:10px;bottom:5px;width:20px;height:20px'></div></div>",
    );
    let root = page.root.as_ref().unwrap();
    let p = find(root, &page.dom, "p").unwrap();
    assert!(p.lines.len() >= 2, "text should wrap, got {} lines", p.lines.len());
    assert!(p.lines.iter().all(|l| l.frags.iter().all(|f| f.x + f.w <= 120.5)));
    let abs = find(root, &page.dom, "abs").unwrap();
    assert_eq!((abs.x, abs.y), (800.0 - 10.0 - 20.0, p.h + 100.0 - 5.0 - 20.0));
}

#[test]
fn layout_table_columns() {
    let page = load(
        "<!DOCTYPE html><body style='margin:0'><table style='border-spacing:0'><tr><td id=a style='padding:0;width:50px'></td><td id=b style='padding:0;width:70px'></td></tr>\
         <tr><td id=c colspan=2 style='padding:0;height:10px'></td></tr></table>",
    );
    let root = page.root.as_ref().unwrap();
    let a = find(root, &page.dom, "a").unwrap();
    let b = find(root, &page.dom, "b").unwrap();
    let c = find(root, &page.dom, "c").unwrap();
    assert_eq!((a.x, a.w, b.x, b.w), (0.0, 50.0, 50.0, 70.0));
    assert_eq!((c.x, c.w, c.h), (0.0, 120.0, 10.0));
}

#[test]
fn script_changes_the_dom() {
    let mut dom = crate::html::parse("<!DOCTYPE html><p id=a class=x>one</p><p>two</p>");
    let mut net = crate::net::Net::default();
    let url = url::Url::parse("about:blank").unwrap();
    let mut js = crate::js::Js::new();
    js.enter(&mut dom, &mut net, &url, (800.0, 600.0), |js| {
        js.boot();
        js.exec(
            "var a = document.getElementById('a');
             var d = document.createElement('div');
             d.innerHTML = '<b>bold</b>';
             document.body.appendChild(d);
             setTimeout(function () { a.textContent = [document.querySelectorAll('p').length, a.className, d.firstChild.tagName, getComputedStyle(a).display].join(' '); }, 10);",
            "test",
        );
        js.settle(1000.0);
    });
    let a = dom.descendants(crate::dom::Dom::ROOT).into_iter().find(|&n| dom.element(n).is_some_and(|e| e.id.as_deref() == Some("a"))).unwrap();
    assert_eq!(dom.text_content(a), "2 x B block");
}

#[test]
fn xml_is_strict_and_namespaced() {
    let dom = crate::xml::parse(b"<a xmlns='urn:x' xmlns:h='http://www.w3.org/1999/xhtml'><h:p id='k'>t &amp; u</h:p><b/></a>").unwrap();
    let kids = dom.descendants(crate::dom::Dom::ROOT);
    let a = dom.element(kids[0]).unwrap();
    assert_eq!((a.tag.as_str(), a.ns.as_deref()), ("a", Some("urn:x")));
    let p = dom.element(kids[1]).unwrap();
    assert_eq!((p.tag.as_str(), p.ns.as_deref()), ("p", None));
    assert_eq!(dom.text_content(kids[1]), "t & u");
    for bad in ["<a><b></a>", "<a>", "<a/><b/>", "<a x=1/>", "<a>&nope;</a>", "<p:a/>", "<a x='1' x='2'/>", "text"] {
        assert!(crate::xml::parse(bad.as_bytes()).is_err(), "{bad} should not parse");
    }
    assert!(crate::xml::parse(b"<a>\xff</a>").is_err(), "invalid UTF-8 should not parse");
}

#[test]
fn media_queries() {
    crate::css::set_media_viewport(800.0, 600.0);
    let m = crate::css::media_attr_matches;
    for q in ["", "all", "screen and (min-width: 50em)", "(max-width: 800px)", "not print", "(bogus), all", "(orientation: landscape)", "only screen and (color)"] {
        assert!(m(q), "{q:?} should match");
    }
    for q in ["print", "(min-width: 801px)", "(bogus)", "not all and (bogus)", "all and color", "not screen", "(monochrome)"] {
        assert!(!m(q), "{q:?} should not match");
    }
}

#[test]
fn script_cssom_svg_and_forms() {
    let mut dom = crate::html::parse(
        "<!DOCTYPE html><style>#a { color: red }</style><p id=a>x</p><input type=radio name=g id=r1><input type=radio name=g id=r2>\
         <table><tr><td></tbody> </table>",
    );
    let mut net = crate::net::Net::default();
    let url = url::Url::parse("about:blank").unwrap();
    let mut js = crate::js::Js::new();
    js.enter(&mut dom, &mut net, &url, (800.0, 600.0), |js| {
        js.boot();
        js.exec(
            "var a = document.getElementById('a'), out = [];
             var s = document.styleSheets[0], rules = s.cssRules;
             s.insertRule('#a { cursor: pointer; }', rules.length);
             out.push(getComputedStyle(a).cursor, rules.length, rules[0].selectorText);
             var r = document.createElementNS('http://www.w3.org/2000/svg', 'rect');
             r.setAttribute('width', '2in');
             out.push(r.width.baseVal.value, r instanceof SVGElement, r.cloneNode(false).namespaceURI === r.namespaceURI);
             var r1 = document.getElementById('r1'), r2 = document.getElementById('r2');
             r1.checked = true; r2.checked = true;
             out.push(r1.checked, document.querySelector('table').childNodes.length);
             a.textContent = out.join(' ');",
            "test",
        );
        js.settle(1000.0);
    });
    let a = dom.descendants(crate::dom::Dom::ROOT).into_iter().find(|&n| dom.element(n).is_some_and(|e| e.id.as_deref() == Some("a"))).unwrap();
    assert_eq!(dom.text_content(a), "pointer 2 #a 192 true true false 2");
}

#[test]
fn live_page_runs_timers_and_input() {
    let mut fonts = crate::font::Fonts::new();
    let mut net = crate::net::Net::default();
    let url = url::Url::parse("https://example.com/a/").unwrap();
    let html = "<!DOCTYPE html><body style='margin:0'><div id=b style='width:100px;height:50px' onclick=\"this.textContent='clicked'\">button</div>
        <a id=l href='https://example.com/' onclick='return false' style='display:block;height:20px'>link</a><p id=t>waiting</p>
        <script>
          setTimeout(function () { document.getElementById('t').textContent = 'fired'; }, 30);
          addEventListener('keydown', function (e) { document.title = e.key + e.isTrusted; if (e.key == 'x') location.href = '/next'; });
          addEventListener('scroll', function () { document.body.setAttribute('data-y', scrollY); scrollTo(0, 7); });
        </script>";
    let mut page = crate::page::Page::build(&url, html, &mut net, &mut fonts, 800.0, 600.0, true);
    assert!(page.is_live());
    let text = |p: &crate::page::Page, id: &str| {
        let n = p.dom.descendants(Dom::ROOT).into_iter().find(|&n| p.dom.element(n).is_some_and(|e| e.id.as_deref() == Some(id))).unwrap();
        p.dom.text_content(n)
    };
    // The timer has not come due at load; it does once real time has passed.
    assert_eq!(text(&page, "t"), "waiting");
    let (_, wait) = page.pump(&mut net, 0.0, 800.0, 600.0);
    assert!(wait.is_some());
    std::thread::sleep(std::time::Duration::from_millis(60));
    let (dirty, wait) = page.pump(&mut net, 0.0, 800.0, 600.0);
    assert!(dirty && wait.is_none());
    assert_eq!(text(&page, "t"), "fired");
    page.layout(&mut net, &mut fonts, 800.0, 600.0);
    // A click reaches the element under the point; a handler returning false cancels the link.
    let (go, dirty) = page.input(&mut net, "click", Some((10.0, 10.0)), "", 800.0, 600.0);
    assert!(go && dirty);
    assert_eq!(text(&page, "b"), "clicked");
    page.layout(&mut net, &mut fonts, 800.0, 600.0);
    assert!(!page.input(&mut net, "click", Some((10.0, 60.0)), "", 800.0, 600.0).0);
    // Keys, scrolling and script-driven navigation.
    page.input(&mut net, "keydown", None, "a", 800.0, 600.0);
    assert_eq!(page.title, "atrue");
    page.pump(&mut net, 120.0, 800.0, 600.0);
    let body = page.dom.find_tag("body").unwrap();
    assert_eq!(page.dom.element(body).unwrap().attr("data-y"), Some("120"));
    assert_eq!(page.pending_scroll, Some(7.0));
    page.input(&mut net, "keydown", None, "x", 800.0, 600.0);
    assert_eq!(page.pending_nav.as_ref().map(|u| u.as_str()), Some("https://example.com/next"));
}
