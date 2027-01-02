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
         div % span { color: blue } \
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
    js.enter(&mut dom, &mut net, &mut crate::font::Fonts::new(), &url, (800.0, 600.0), |js| {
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

/// Run a script against a document and return what it leaves in the element with id "out".
#[cfg(test)]
fn run_script(html: &str, script: &str) -> String {
    let mut dom = crate::html::parse(html);
    let mut net = crate::net::Net::default();
    let url = url::Url::parse("about:blank").unwrap();
    let mut js = crate::js::Js::new();
    js.enter(&mut dom, &mut net, &mut crate::font::Fonts::new(), &url, (800.0, 600.0), |js| {
        js.boot();
        js.exec(script, "test");
        js.settle(1000.0);
    });
    let out = dom.descendants(crate::dom::Dom::ROOT).into_iter().find(|&n| dom.element(n).is_some_and(|e| e.id.as_deref() == Some("out"))).unwrap();
    dom.text_content(out)
}

#[test]
fn styles_follow_changes_a_script_makes() {
    // Each answer must be the same as if every style were computed afresh.
    let html = "<!DOCTYPE html><style>.a{color:rgb(255,0,0)} .a + p{color:rgb(0,0,255)} div:has(.z) span{color:rgb(0,128,0)} \
        #w p:first-child{font-size:30px} #q{color:rgb(5,5,5)} #q b{border-top-color:inherit;border-top-style:solid} \
        .anc i{color:rgb(7,7,7)} [data-x] + u{color:rgb(8,8,8)}</style>\
        <div id=w><p id=p1>one</p><p id=p2>two</p><span id=s>s</span></div>\
        <div id=q><b id=qb>b</b><i id=qi>i</i></div><u id=qu>u</u><pre id=out></pre>";
    let script = "var o = [], $ = function (i) { return document.getElementById(i); }, c = function (i, p) { return getComputedStyle($(i))[p || 'color']; };
        o.push(c('p2')); $('p1').className = 'a'; o.push(c('p1'), c('p2'));
        $('p1').style.color = 'rgb(1,2,3)'; o.push(c('p1'));
        $('p2').className = 'z'; o.push(c('s')); $('p2').className = ''; o.push(c('s'));
        var n = document.createElement('p'); $('w').insertBefore(n, $('p1')); o.push(c('p1', 'fontSize')); $('w').removeChild(n); o.push(c('p1', 'fontSize'));
        var st = document.createElement('style'); st.textContent = '#s{color:rgb(9,9,9)}'; document.head.appendChild(st); o.push(c('s'));
        $('q').style.borderTopColor = 'rgb(1,1,1)'; o.push(c('qb', 'borderTopColor'));
        $('q').style.color = 'rgb(2,2,2)'; o.push(c('qi'));
        $('q').className = 'anc'; o.push(c('qi'));
        $('q').setAttribute('data-x', '1'); o.push(c('qu'));
        $('q').style.display = 'none'; o.push($('qi').getBoundingClientRect().height); $('q').style.display = ''; o.push($('qi').getBoundingClientRect().height > 0);
        $('out').textContent = o.join('|');";
    assert_eq!(
        run_script(html, script),
        "rgb(0, 0, 0)|rgb(255, 0, 0)|rgb(0, 0, 255)|rgb(1, 2, 3)|rgb(0, 128, 0)|rgb(0, 0, 0)|16px|30px|rgb(9, 9, 9)|rgb(1, 1, 1)|rgb(2, 2, 2)|rgb(7, 7, 7)|rgb(8, 8, 8)|0|true"
    );
}

#[test]
fn observers_report_geometry() {
    let html = "<!DOCTYPE html><body style='margin:0'><div id=a style='width:200px;height:50px;padding:5px'>x</div><div style='height:3000px'></div><div id=b>far</div><pre id=out></pre>";
    let script = "var o = [], a = document.getElementById('a'), b = document.getElementById('b');
        new ResizeObserver(function (es) { o.push('RO ' + es[0].contentRect.width + 'x' + es[0].contentRect.height); }).observe(a);
        var io = new IntersectionObserver(function (es) { es.forEach(function (e) { o.push('IO ' + e.target.id + ' ' + e.isIntersecting); }); });
        io.observe(a); io.observe(b);
        performance.mark('m'); performance.measure('x', 'm');
        new PerformanceObserver(function (l) { o.push('PO ' + l.getEntries().map(function (e) { return e.name; }).join(',')); }).observe({ entryTypes: ['mark', 'measure'], buffered: true });
        o.push(CSS.supports('display', 'grid'), CSS.supports('(display: wibble)'), CSS.escape('1a.b'));
        setTimeout(function () { document.getElementById('out').textContent = o.join('|'); }, 50);";
    assert_eq!(run_script(html, script), "true|false|\\31 a\\.b|PO m,x|RO 200x50|IO a true|IO b false");
}

#[test]
fn modern_layout_details() {
    // Sticky boxes keep their place in the flow while they are held elsewhere, clipped boxes keep their place, and clamped text loses lines.
    let page = load(
        "<!DOCTYPE html><body style='margin:0;font:16px/20px sans-serif'>\
         <div id=s style='position:sticky;top:80px;height:10px'></div>\
         <div id=c style='width:100px;-webkit-line-clamp:2;overflow:hidden'>one two three four five six seven eight nine ten eleven twelve</div>\
         <button id=b style='border:0;padding:0;font:16px sans-serif'>\n    <span style='display:inline-block;width:24px;height:24px'></span>\n   </button>\
         <div id=t style='border-inline-start:6px solid black'>t</div>",
    );
    let root = page.root.as_ref().unwrap();
    assert_eq!((find(root, &page.dom, "s").unwrap().y, find(root, &page.dom, "c").unwrap().y), (80.0, 10.0));
    assert_eq!(find(root, &page.dom, "c").unwrap().h, 40.0);
    assert_eq!(find(root, &page.dom, "b").unwrap().w, 24.0);
    assert_eq!(find(root, &page.dom, "t").unwrap().b[3], 6.0);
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
    js.enter(&mut dom, &mut net, &mut crate::font::Fonts::new(), &url, (800.0, 600.0), |js| {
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
        <a id=l href='https://example.com/' onclick='return false' style='display:block;height:20px'>link</a><p id=t>waiting</p><div style='height:2000px'></div>
        <script>
          setTimeout(function () { document.getElementById('t').textContent = 'fired'; }, 700);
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
    let (_, wait) = page.pump(&mut net, &mut fonts, 0.0, 800.0, 600.0);
    assert!(wait.is_some());
    std::thread::sleep(std::time::Duration::from_millis(750));
    let (dirty, wait) = page.pump(&mut net, &mut fonts, 0.0, 800.0, 600.0);
    assert!(dirty && wait.is_none());
    assert_eq!(text(&page, "t"), "fired");
    page.layout(&mut net, &mut fonts, 800.0, 600.0);
    // A click reaches the element under the point; a handler returning false cancels the link.
    let (go, dirty) = page.input(&mut net, &mut fonts, "click", Some((10.0, 10.0)), "", 800.0, 600.0);
    assert!(go && dirty);
    assert_eq!(text(&page, "b"), "clicked");
    page.layout(&mut net, &mut fonts, 800.0, 600.0);
    assert!(!page.input(&mut net, &mut fonts, "click", Some((10.0, 60.0)), "", 800.0, 600.0).0);
    // Keys, scrolling and script-driven navigation.
    page.input(&mut net, &mut fonts, "keydown", None, "a", 800.0, 600.0);
    assert_eq!(page.title, "atrue");
    page.pump(&mut net, &mut fonts, 120.0, 800.0, 600.0);
    let body = page.dom.find_tag("body").unwrap();
    assert_eq!(page.dom.element(body).unwrap().attr("data-y"), Some("120"));
    assert_eq!(page.pending_scroll, Some(7.0));
    page.input(&mut net, &mut fonts, "keydown", None, "x", 800.0, 600.0);
    assert_eq!(page.pending_nav.as_ref().map(|u| u.0.as_str()), Some("https://example.com/next"));
}

/// A zip archive with stored (uncompressed) entries.
pub(crate) fn zip_of(files: &[(&str, &str)]) -> Vec<u8> {
    let (mut out, mut dir) = (Vec::new(), Vec::new());
    for (name, body) in files {
        let at = out.len() as u32;
        let size = (body.len() as u32).to_le_bytes();
        let nlen = (name.len() as u16).to_le_bytes();
        out.extend_from_slice(b"PK\x03\x04\x14\0\0\0\0\0\0\0\0\0\0\0\0\0");
        out.extend_from_slice(&[size, size].concat());
        out.extend_from_slice(&nlen);
        out.extend_from_slice(&[0, 0]);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(body.as_bytes());
        dir.extend_from_slice(b"PK\x01\x02\x14\0\x14\0\0\0\0\0\0\0\0\0\0\0\0\0");
        dir.extend_from_slice(&[size, size].concat());
        dir.extend_from_slice(&nlen);
        dir.extend_from_slice(&[0; 12]);
        dir.extend_from_slice(&at.to_le_bytes());
        dir.extend_from_slice(name.as_bytes());
    }
    let start = out.len() as u32;
    let n = (files.len() as u16).to_le_bytes();
    out.extend_from_slice(&dir);
    out.extend_from_slice(b"PK\x05\x06\0\0\0\0");
    out.extend_from_slice(&[n, n].concat());
    out.extend_from_slice(&(dir.len() as u32).to_le_bytes());
    out.extend_from_slice(&start.to_le_bytes());
    out.extend_from_slice(&[0, 0]);
    out
}

#[test]
fn extension_packages_and_content_scripts() {
    use crate::ext::{pattern_matches, Extension};
    let u = |s: &str| url::Url::parse(s).unwrap();
    assert!(pattern_matches("<all_urls>", &u("https://a.example/x")));
    assert!(!pattern_matches("<all_urls>", &u("about:blank")));
    assert!(pattern_matches("*://*.example.com/*", &u("http://www.example.com/a/b?q=1")));
    assert!(pattern_matches("*://*.example.com/*", &u("https://example.com/")));
    assert!(!pattern_matches("*://*.example.com/*", &u("https://badexample.com/")));
    assert!(!pattern_matches("https://example.com/docs/*", &u("https://example.com/blog/1")));
    assert!(!pattern_matches("https://*/*", &u("http://example.com/")));

    // A Chrome package: Manifest V3 inside a crx (version 3 header in front of the zip).
    let manifest = r#"{ // comments are allowed
        "manifest_version": 3, "name": "__MSG_title__", "version": "1.2", "default_locale": "en",
        "content_scripts": [
          {"matches": ["https://ext-test.example/*"], "js": ["lib.js", "main.js"], "css": ["page.css"]},
          {"matches": ["https://ext-test.example/*"], "js": ["early.js"], "run_at": "document_start"},
          {"matches": ["https://elsewhere.example/*"], "js": ["never.js"]}
        ] }"#;
    let zip = zip_of(&[
        ("manifest.json", manifest),
        ("_locales/en/messages.json", r#"{"title": {"message": "Test Helper"}, "hello": {"message": "Hello $1"}}"#),
        ("lib.js", "var helper = function (s) { return '[' + s + ']'; };"),
        ("main.js", "document.body.setAttribute('data-ext', helper(chrome.i18n.getMessage('hello', 'page')) + typeof early + browser.runtime.getURL('a.png').split('/').pop());"),
        ("early.js", "var early = 1; document.documentElement.setAttribute('data-early', typeof pageVar);"),
        ("never.js", "document.title = 'wrong';"),
        ("page.css", "p { width: 123px }"),
    ]);
    let mut crx = b"Cr24\x03\0\0\0\x04\0\0\0abcd".to_vec();
    crx.extend_from_slice(&zip);
    let dir = std::env::temp_dir().join(format!("browser-ext-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("helper.crx");
    std::fs::write(&file, &crx).unwrap();
    let ext = Extension::load(&file).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!((ext.name.as_str(), ext.version.as_str(), ext.manifest_version, ext.scripts.len()), ("Test Helper", "1.2", 3, 3));
    assert_eq!(ext.id.len(), 32);
    crate::ext::add(ext);

    // A Firefox package: Manifest V2 with a gecko id.
    let xpi = zip_of(&[("manifest.json", r#"{"manifest_version": 2, "name": "Fox", "version": "1", "browser_specific_settings": {"gecko": {"id": "fox@example.org"}}}"#)]);
    let fox = Extension::from_files(crate::ext::unzip(&xpi).unwrap(), std::path::Path::new("fox.xpi")).unwrap();
    assert_eq!(fox.id, "fox@example.org");
    assert!(Extension::from_files(crate::ext::unzip(&zip_of(&[("readme.txt", "x")])).unwrap(), std::path::Path::new("x")).is_err());
    assert!(crate::ext::unzip(b"not a zip").is_err());

    let mut fonts = crate::font::Fonts::new();
    let mut net = crate::net::Net::default();
    let html = "<!DOCTYPE html><body><p id=p>text</p><script>var pageVar = 1;</script>";
    let page = crate::page::Page::from_html(&u("https://ext-test.example/a"), html, &mut net, &mut fonts, 800.0, 600.0);
    let attr = |tag: &str, name: &str| page.dom.element(page.dom.find_tag(tag).unwrap()).unwrap().attr(name).map(|s| s.to_string());
    // document_start runs before page scripts; the others after, sharing its declarations.
    assert_eq!(attr("html", "data-early").as_deref(), Some("undefined"));
    assert_eq!(attr("body", "data-ext").as_deref(), Some("[Hello page]numbera.png"));
    assert_eq!(page.title, "");
    // The extension's stylesheet applies.
    assert_eq!(find(page.root.as_ref().unwrap(), &page.dom, "p").unwrap().w, 123.0);
    // A page the patterns do not cover is left alone.
    let other = crate::page::Page::from_html(&u("https://other.example/"), html, &mut net, &mut fonts, 800.0, 600.0);
    assert_eq!(other.dom.element(other.dom.find_tag("body").unwrap()).unwrap().attr("data-ext"), None);
}

#[test]
fn html5_tree_building() {
    let inner = |src: &str, ctx: &str| {
        let (dom, root) = html::parse_fragment(src, ctx, None);
        let mut out = String::new();
        crate::js::serialize(&dom, root, false, &mut out);
        out
    };
    // Mis-nested formatting is split around the block (the adoption agency algorithm).
    assert_eq!(inner("<i>A<b>B<p></i>C</b>D", "div"), "<i>A<b>B</b></i><b></b><p><b><i></i>C</b>D</p>");
    // Formatting still in effect is reopened in the next block.
    assert_eq!(inner("<p><b>x<p>y", "div"), "<p><b>x</b></p><p><b>y</b></p>");
    // Stray content in a table moves in front of it; a form and hidden inputs stay.
    assert_eq!(inner("<table><form><input type=hidden><input></form><div></div>x</table>", "div"), "<input><div></div>x<table><form></form><input type=\"hidden\"></table>");
    // The context element decides how markup is read.
    assert_eq!(inner("<col>", "table"), "<colgroup><col></colgroup>");
    assert_eq!(inner("<td>a<td>b", "tr"), "<td>a</td><td>b</td>");
    assert_eq!(inner("", "html"), "<head></head><body></body>");
    assert_eq!(inner("<b>&amp;</b>", "textarea"), "&lt;b&gt;&amp;&lt;/b&gt;");
    // Character references, newlines and malformed markup.
    assert_eq!(inner("&lang;&notinva;&Kopf;&copy", "div"), "\u{27E8}\u{2209}\u{1D542}\u{A9}");
    assert_eq!(inner("a\r\nb\rc", "div"), "a\nb\nc");
    assert_eq!(inner("<?x y><![CDATA[z]]><!--c-->", "div"), "<!--?x y--><!--[CDATA[z]]--><!--c-->");
    // SVG and MathML get their namespaces and their mixed-case names; HTML resumes where it should.
    let (dom, root) = html::parse_fragment("<svg viewbox='0 0 1 1'><foreignobject><p>x</p></foreignobject><circle/><![CDATA[<t>]]></svg><math><mi>y</mi></math><p>z", "div", None);
    let kids = &dom.nodes[root].children;
    let el = |n: NodeId| dom.element(n).unwrap();
    assert_eq!((el(kids[0]).ns.as_deref(), el(kids[0]).attrs[0].0.as_str()), (Some(html::SVG_NS), "viewBox"));
    let fo = dom.nodes[kids[0]].children[0];
    assert_eq!((el(fo).tag.as_str(), el(dom.nodes[fo].children[0]).ns.as_deref()), ("foreignObject", None));
    assert_eq!(dom.text_content(kids[0]), "x<t>");
    assert_eq!((el(kids[1]).ns.as_deref(), el(kids[2]).ns.as_deref()), (Some(html::MATHML_NS), None));
}

#[test]
fn script_forms_validation_and_geometry() {
    let html = "<!DOCTYPE html><body style='margin:10px'><div id=box style='width:200px;height:50px;padding:5px;border:2px solid;position:relative'><span id=sp>hi</span></div>
        <form id=f><input id=n type=number min=40 max=50 required><input id=e type=email><input id=d type=date><input id=r type=range><input id=c type=color>
        <input id=t pattern='[a-z]+' value='ABC'><input id=w type=week><label for=n id=lab>L</label></form><details id=det><summary>a</summary><p>hidden until open</p></details>
        <script>
        var out = [], $ = function (i) { return document.getElementById(i); };
        var b = $('box'); out.push([b.offsetWidth, b.offsetHeight, b.clientWidth, b.offsetLeft, b.offsetTop, $('sp').offsetParent === b, b.getBoundingClientRect().right].join());
        var n = $('n'); n.value = 'x'; out.push(n.value === '' && n.validity.valueMissing && document.querySelector('#n:invalid') === n && !$('f').checkValidity());
        n.value = 100; out.push(n.validity.rangeOverflow + '' + !!document.querySelector('#n:out-of-range')); n.value = 42; n.stepUp(3); out.push(n.value + n.validity.valid + n.valueAsNumber);
        var e = $('e'); e.value = 'foo'; out.push(e.validity.typeMismatch); e.value = 'a@b.org'; out.push(e.validity.valid); e.setCustomValidity('no'); out.push(e.validationMessage + !!document.querySelector('#e:invalid')); e.setCustomValidity('');
        var d = $('d'); d.value = 'junk'; out.push(d.value === ''); d.value = '2024-02-29'; d.stepUp(); out.push(d.value + d.valueAsDate.getUTCDate());
        out.push($('r').value + $('c').value + $('t').validity.patternMismatch);
        var w = $('w'); w.value = '2024-W01'; w.stepUp(52); out.push(w.value);
        out.push(n.labels.length + '' + (n.labels[0] === $('lab')) + (n.form === $('f')) + ('oninput' in n) + ('ondrag' in n));
        var det = $('det'), h = det.offsetHeight; det.open = true; out.push(det.offsetHeight > h);
        document.title = out.join(' ');
        </script>";
    let page = load(html);
    assert_eq!(
        page.title,
        "214,64,210,10,10,true,224 true truetrue 45true45 true true notrue true 2024-03-011 50#000000true 2025-W01 1truetruetruefalse true"
    );
}

#[test]
fn font_face_rules() {
    use crate::webfont::Source;
    let sheet = crate::css::parse_stylesheet(
        "@font-face { font-family: 'My Font'; font-weight: 100 900; font-style: italic; unicode-range: U+0000-00FF, u+4??, U+1E00-1E9F;\
           src: url(a.eot); src: local('Arial'), url(a.svg) format('svg'), url('a.woff2') format('woff2') }\
         @font-face { font-family: nothing }\
         u+a { color: red }",
    );
    assert_eq!(sheet.fonts.len(), 1);
    let f = &sheet.fonts[0];
    assert_eq!((f.family.as_str(), f.weight, f.slope), ("My Font", (100, 900), (14.0, 14.0)));
    assert_eq!(f.sources, [Source::Local("arial".into()), Source::Url("a.woff2".into())]);
    assert_eq!(&f.ranges[..], [(0, 0xFF), (0x400, 0x4FF), (0x1E00, 0x1E9F)]);
    // The sibling selector after them is still a rule.
    assert_eq!(sheet.rules.len(), 1);
}

/// The answers of Chrome 159 for a font that shows by the widths of its letters where on its axes it is.
#[test]
fn a_variable_font_is_set_as_the_text_and_its_rule_say() {
    let url = crate::fontkit::meter();
    let rules = [("m", ""), ("clamped", "font-weight: 300 500; font-stretch: 80% 120%"), ("normal", "font-weight: normal; font-style: normal"), ("lean", "font-style: oblique 0deg 20deg"), ("said", "font-variation-settings: 'wght' 500")];
    let css: String = rules.iter().map(|(n, d)| format!("@font-face {{ font-family: {n}; src: url({url}); {d} }}")).collect();
    let cases: [(&str, &str, u32); 31] = [
        // The weight, and as much of it as the rule lets through.
        ("w", "font-family: m; font-weight: 400", 100), ("w", "font-family: m; font-weight: 700", 130), ("w", "font-family: m; font-weight: 250", 85), ("w", "font-family: m; font-weight: 850", 145),
        ("w", "font-family: clamped; font-weight: 700", 110), ("w", "font-family: clamped; font-weight: 250", 90), ("w", "font-family: normal; font-weight: 700", 100),
        // The width.
        ("d", "font-family: m; font-stretch: 75%", 75), ("d", "font-family: m; font-stretch: extra-expanded", 150), ("d", "font-family: clamped; font-stretch: 75%", 80), ("d", "font-family: clamped; font-stretch: 150%", 120),
        // Italic letters are an axis of their own if there is one, and lean if not.
        ("i", "font-family: m; font-style: italic", 150), ("i", "font-family: m; font-style: oblique", 150), ("i", "font-family: m; font-style: oblique 14deg", 150), ("i", "font-family: m; font-style: oblique 10deg", 100),
        ("s", "font-family: m; font-style: italic", 100), ("s", "font-family: m; font-style: oblique 10deg", 110), ("s", "font-family: m; font-style: oblique 25deg", 120), ("s", "font-family: m; font-style: oblique -5deg", 100),
        ("s", "font-family: lean; font-style: oblique 10deg", 110), ("s", "font-family: normal; font-style: oblique 10deg", 100),
        // The size of the text.
        ("o", "font-family: m", 186), ("o", "font-family: m; font-optical-sizing: none", 100), ("o", "font-family: m; font-variation-settings: 'opsz' 24", 110),
        // What is said of an axis counts before the rest, and that of the element before that of the rule.
        ("w", "font-family: m; font-variation-settings: 'wght' 850", 145), ("w", "font-family: said; font-weight: 700", 110), ("w", "font-family: said; font-variation-settings: 'wght' 600", 120),
        ("w", "font-family: m; font-variation-settings: 'wght' 9000", 150), ("w", "font-family: m; font-variation-settings: 'none' 5", 100), ("d", "font-family: m; font: condensed 100px m", 75),
        ("w", "font-family: m; font-variation-settings: 'wght' 850; font: 100px m", 100),
    ];
    let html: String = cases.iter().map(|(c, st, _)| format!("<span style=\"position: absolute; font-size: 100px; {st}\">{c}</span>")).collect();
    let got = run_script(&format!("<!DOCTYPE html><style>{css}</style>{html}<pre id=out></pre>"), "document.getElementById('out').textContent = [...document.querySelectorAll('span')].map((e) => Math.round(e.getBoundingClientRect().width)).join()");
    for ((_, st, want), got) in cases.iter().zip(got.split(',')) {
        assert_eq!(got, want.to_string(), "{st}");
    }
}

/// The answers of Chrome 159: the width first, then the slant, then the weight.
#[test]
fn the_nearest_face_of_a_family_is_chosen() {
    let face = |fam: &str, wide: u16, more: &str| {
        let chars: Vec<char> = (' '..='~').collect();
        let font = crate::fontkit::font(&chars, 0, |_| wide * 10, &[]);
        format!("@font-face {{ font-family: {fam}; src: url(data:font/ttf;base64,{}); {more} }}", crate::socket::base64(&font))
    };
    let css = [face("s", 20, "font-stretch: 50%"), face("s", 30, "font-stretch: 75%"), face("s", 40, ""), face("s", 50, "font-stretch: 125% 150%"), face("c", 20, "font-stretch: 75%"), face("c", 30, "font-weight: 700"),
        face("c", 40, "font-stretch: 80%; font-weight: 900"), face("o", 20, "font-style: oblique 10deg"), face("o", 30, "font-style: oblique 20deg 30deg"), face("o", 40, "font-style: italic")].concat();
    let cases = [("s", "font-stretch: 50%", 20), ("s", "font-stretch: 60%", 20), ("s", "font-stretch: 80%", 30), ("s", "font-stretch: 90%", 30), ("s", "", 40), ("s", "font-stretch: 110%", 50), ("s", "font-stretch: 200%", 50),
        ("c", "font-weight: 700", 30), ("c", "font-style: italic", 30), ("c", "font-stretch: 75%; font-style: italic", 20), ("c", "font-stretch: 80%; font-weight: 900", 40),
        ("o", "", 20), ("o", "font-style: italic", 40), ("o", "font-style: oblique 5deg", 20), ("o", "font-style: oblique 14deg", 40), ("o", "font-style: oblique 25deg", 30), ("o", "font-style: oblique -10deg", 20),
        ("o", "font-style: oblique 18deg", 30), ("o", "font-style: oblique 40deg", 30)];
    let html: String = cases.iter().map(|(f, st, _)| format!("<span style=\"position: absolute; font-size: 100px; font-family: {f}; {st}\">x</span>")).collect();
    let got = run_script(&format!("<!DOCTYPE html><style>{css}</style>{html}<pre id=out></pre>"), "document.getElementById('out').textContent = [...document.querySelectorAll('span')].map((e) => Math.round(e.getBoundingClientRect().width)).join()");
    for ((f, st, want), got) in cases.iter().zip(got.split(',')) {
        assert_eq!(got, want.to_string(), "{f}: {st}");
    }
}

/// The answers of Chrome 159: a font that stands in for another is made to take the same room.
#[test]
fn a_font_can_be_made_larger_and_its_lines_higher() {
    let url = crate::fontkit::even();
    let css: String = [("a", "size-adjust: 200%"), ("b", "ascent-override: 150%; descent-override: 50%; line-gap-override: 20%"), ("c", "size-adjust: 200%; ascent-override: 100%"), ("d", "size-adjust: 0%"), ("e", "")].iter()
        .map(|(n, d)| format!("@font-face {{ font-family: {n}; src: url({url}); {d} }}")).collect();
    let cases = [("font-family: a", "100x200"), ("font-family: b", "50x220"), ("font-family: c", "100x240"), ("font-family: d", "0x0"), ("font-family: e", "50x100"),
        ("font-family: e; font-size-adjust: ch-width 1", "100x200"), ("font-family: e; font-size-adjust: cap-height 0.35", "25x50"), ("font-family: a; font-size-adjust: ch-width 1", "100x200"), ("font-family: e; font-size-adjust: 0", "0x0"),
        ("font-family: e; font-size-adjust: ch-width from-font", "50x100")];
    let html: String = cases.iter().map(|(st, _)| format!("<div style=\"position: absolute; font-size: 100px; {st}\">x</div>")).collect();
    let got = run_script(&format!("<!DOCTYPE html><style>{css}</style>{html}<pre id=out></pre>"), "document.getElementById('out').textContent = [...document.querySelectorAll('div')].map((e) => { const r = e.getBoundingClientRect(); return Math.round(r.width) + 'x' + Math.round(r.height); }).join()");
    for ((st, want), got) in cases.iter().zip(got.split(',')) {
        assert_eq!(got, *want, "{st}");
    }
}

/// The answers of Chrome 159.
#[test]
fn what_is_said_of_a_font_is_told_again() {
    let html = "<!DOCTYPE html><style>@font-face { font-family: 'My Font'; src: local(Arial); font-weight: 900 100; font-stretch: 50% 75%; size-adjust: 90% }</style><p id=p></p><pre id=out></pre>";
    let script = r#"const p = document.getElementById('p'), out = [];
        const say = (css, name) => { p.style.cssText = css; out.push(getComputedStyle(p).getPropertyValue(name)); };
        say('font-stretch: condensed', 'font-stretch'); say('font-variation-settings: "wght" 5, "wdth" 7, "wght" 6', 'font-variation-settings'); say('font-style: oblique 5deg', 'font-style'); say('font-style: oblique 0deg', 'font-style');
        say('font-size-adjust: ex-height 0.5', 'font-size-adjust'); say('font-synthesis: style', 'font-synthesis'); say('font-synthesis: none', 'font-synthesis-weight'); say('font-palette: --mine', 'font-palette');
        say('font-stretch: 80%; font-variation-settings: "wght" 5; font: 20px serif', 'font-variation-settings'); say('font-stretch: 80%; font: 20px serif', 'font-stretch'); say('font-family: "serif", serif, My Font, Arial', 'font-family');
        say('font-variant-alternates: stylistic(y) historical-forms', 'font-variant-alternates');
        const f = [...document.fonts][0];
        out.push(f.family, f.weight, f.stretch, f.sizeAdjust, f.variationSettings);
        const g = new FontFace('x', 'url(x)', { variationSettings: "'wght' 5", stretch: '80%' });
        out.push(g.variationSettings, g.stretch);
        try { g.weight = 'foo'; } catch (e) { out.push(e.name); }
        out.push(new FontFace('x', 'url(x)', { weight: 'foo' }).status, CSS.supports('font-variation-settings', '"a" 1'), CSS.supports('font-size-adjust', 'from-font'));
        document.getElementById('out').textContent = out.join('|');"#;
    assert_eq!(run_script(html, script), "75%|\"wdth\" 7, \"wght\" 6|oblique 5deg|normal|0.5|style|none|--mine|normal|100%|\"serif\", serif, \"My Font\", Arial|stylistic(y) historical-forms|My Font|900 100|50% 75%|90%|normal|\"wght\" 5|80%|SyntaxError|error|false|true");
}

/// A colour of a font's palette can be another one, and its palettes chosen from.
#[test]
fn a_page_chooses_the_colours_of_a_font() {
    use crate::fontkit::{colr0, cpal, font};
    use crate::paint::shots::*;
    let data = font(&['x'], 1, |_| 1000, &[(b"COLR", colr0(1, &[(2, 0)])), (b"CPAL", cpal(&[[255, 0, 0, 255]]))]);
    let url = format!("data:font/ttf;base64,{}", crate::socket::base64(&data));
    let html = format!("<style>@font-face {{ font-family: c; src: url({url}) }} @font-palette-values --blue {{ font-family: c; override-colors: 0 #00f }} @font-palette-values --other {{ font-family: d; override-colors: 0 #0f0 }}
        body {{ margin: 0; font: 100px/100px c }} div {{ height: 100px }}</style><div>x</div><div style='font-palette: --blue'>x</div><div style='font-palette: --other'>x</div>");
    shot(&html).is(&[(50, 50, (255, 0, 0)), (50, 150, (0, 0, 255)), (50, 250, (255, 0, 0))]);
}

/// The glyphs of a font can be drawings.
#[test]
fn a_glyph_can_be_a_drawing() {
    use crate::fontkit::{font, w};
    use crate::paint::shots::*;
    let doc = b"<svg xmlns='http://www.w3.org/2000/svg'><g id='glyph1'><rect x='100' y='-700' width='800' height='700' fill='#00f'/><rect x='300' y='-500' width='400' height='300' fill='currentColor'/></g></svg>";
    let svg = w().h(&[0]).l(&[10, 0]).h(&[1, 1, 1]).l(&[14, doc.len() as u32]).b(doc).0;
    let url = format!("data:font/ttf;base64,{}", crate::socket::base64(&font(&['x'], 0, |_| 1000, &[(b"SVG ", svg)])));
    let html = format!("<style>@font-face {{ font-family: c; src: url({url}) }} body {{ margin: 0; color: #0f0; font: 100px/100px c }}</style><div>x</div>");
    shot(&html).is(&[(15, 30, (0, 0, 255)), (50, 55, (0, 255, 0)), (5, 50, WHITE)]);
}

/// The names that `font-variant-alternates` uses are said for each family.
#[test]
fn shapes_can_be_asked_for_by_name() {
    use crate::fontkit::{font, layout, single};
    let data = font(&['x'], 1, |g| if g == 2 { 200 } else { 500 }, &[(b"GSUB", layout(&[(b"ss03", 1, single(1, 2))]))]);
    let url = format!("data:font/ttf;base64,{}", crate::socket::base64(&data));
    let html = format!("<!DOCTYPE html><style>@font-face {{ font-family: Named; src: url({url}) }} @font-feature-values named {{ @styleset {{ thin: 3 }} }} span {{ font: 100px Named; position: absolute }}</style>
        <span>x</span><span style='font-variant-alternates: styleset(thin)'>x</span><span style='font-variant-alternates: styleset(other)'>x</span><pre id=out></pre>");
    assert_eq!(run_script(&html, "document.getElementById('out').textContent = [...document.querySelectorAll('span')].map((e) => Math.round(e.getBoundingClientRect().width)).join()"), "50,20,50");
}

/// `load()` of a face of a style sheet that no text uses loads it.
#[test]
fn a_face_of_a_style_sheet_can_be_loaded_by_itself() {
    let html = format!("<!DOCTYPE html><style>@font-face {{ font-family: lone; src: url({}) }}</style><pre id=out></pre>", crate::fontkit::even());
    let script = "const f = [...document.fonts][0], was = f.status; f.load().then((g) => { document.getElementById('out').textContent = [was, f === g, f.status].join(); });";
    assert_eq!(run_script(&html, script), "unloaded,true,loaded");
}

#[test]
fn transforms_move_where_a_box_shows() {
    let html = "<!DOCTYPE html><body style='margin:0'><div id=a style='width:100px;height:50px;transform:scale(2);transform-origin:0 0'><b id=b style='display:block;width:10px;height:10px;margin-left:20px'></b></div>\
        <div id=c style='width:100px;height:100px;transform:rotate(90deg) translateX(10px)'></div><div id=d style='width:50px;height:10px;translate:50% 5px'></div><pre id=out></pre>";
    let script = "var r = function (i) { var q = document.getElementById(i).getBoundingClientRect(); return [q.x, q.y, q.width, q.height].map(Math.round).join(); };
        document.getElementById('out').textContent = ['a', 'b', 'c', 'd'].map(r).join('|') + '|' + getComputedStyle(document.getElementById('a')).transform;";
    assert_eq!(run_script(html, script), "0,0,200,100|40,0,20,20|0,60,100,100|25,155,50,10|matrix(2, 0, 0, 2, 0, 0)");
    let page = load(html);
    let root = page.root.as_ref().unwrap();
    let id = |n: Option<usize>| n.and_then(|n| page.dom.element(n)).and_then(|e| e.id.clone());
    assert_eq!(id(crate::layout::hit(root, 45.0, 15.0, 0.0)).as_deref(), Some("b"));
    assert_eq!(id(crate::layout::hit(root, 190.0, 90.0, 0.0)).as_deref(), Some("a"));
}

/// A page with a pointer and a keyboard.
struct Hands {
    net: crate::net::Net,
    fonts: crate::font::Fonts,
    page: Page,
}

impl Hands {
    fn on(html: &str) -> Hands {
        let (mut net, mut fonts) = (crate::net::Net::default(), crate::font::Fonts::new());
        let url = url::Url::parse("http://site.example/dir/page").unwrap();
        let page = Page::build(&url, html, &mut net, &mut fonts, 800.0, 600.0, true);
        Hands { net, fonts, page }
    }
    fn at(url: Url) -> Hands {
        let (mut net, mut fonts) = (crate::net::Net::default(), crate::font::Fonts::new());
        let page = Page::load_live(&url, &mut net, &mut fonts, 800.0, 600.0);
        Hands { net, fonts, page }
    }
    fn id(&self, id: &str) -> usize {
        self.page.dom.descendants(crate::dom::Dom::ROOT).into_iter().find(|&n| self.page.dom.element(n).is_some_and(|e| e.id.as_deref() == Some(id))).unwrap()
    }
    fn middle(&mut self, id: &str) -> (f32, f32) {
        self.page.layout(&mut self.net, &mut self.fonts, 800.0, 600.0);
        let [r, _] = crate::layout::rect_of(self.page.root.as_ref().unwrap(), &self.page.dom, self.id(id)).unwrap();
        ((r.0 + r.2) / 2.0, (r.1 + r.3) / 2.0)
    }
    fn click(&mut self, id: &str) {
        let (x, y) = self.middle(id);
        self.page.pointer_down(&mut self.net, &mut self.fonts, x, y, 1);
        self.page.pointer_up(&mut self.net, &mut self.fonts, x, y, 1);
    }
    fn over(&mut self, id: &str) {
        let (x, y) = self.middle(id);
        self.page.pointer_move(&mut self.net, &mut self.fonts, x, y);
    }
    fn key(&mut self, name: &str, mods: u32) -> bool {
        let text = if name.chars().count() == 1 { name } else { "" };
        let used = self.page.key(&mut self.net, &mut self.fonts, name, text, mods, true);
        self.page.key(&mut self.net, &mut self.fonts, name, "", mods, false);
        used
    }
    fn type_in(&mut self, text: &str) {
        for c in text.chars() {
            self.key(&c.to_string(), 0);
        }
    }
    fn color(&mut self, id: &str) -> (u8, u8, u8) {
        self.page.layout(&mut self.net, &mut self.fonts, 800.0, 600.0);
        let n = self.id(id);
        let c = self.page.styles.as_ref().unwrap().styles[n].as_ref().unwrap().color;
        (c.r, c.g, c.b)
    }
    fn text(&self, id: &str) -> String {
        self.page.dom.text_content(self.id(id))
    }
    /// What an expression comes to, as text.
    fn eval(&mut self, js: &str) -> String {
        self.page.js_eval(&format!("document.documentElement.setAttribute('data-out', String({js}))"), &mut self.net, &mut self.fonts);
        let html = self.page.dom.find_tag("html").unwrap();
        self.page.dom.element(html).unwrap().attr("data-out").unwrap_or("(nothing)").to_string()
    }
}

const FORM: &str = "<!DOCTYPE html><style>#h{color:rgb(1,1,1)} #w:hover #h{color:rgb(2,2,2)} input:focus + #n{color:rgb(3,3,3)} label:hover{color:rgb(4,4,4)}</style>\
    <div id=w style='width:200px'><p id=h>hover</p></div>\
    <form action='/search?old=1' id=f><input name=q id=q value=ab><i id=n>next</i><textarea name=t id=t></textarea><input type=checkbox name=c id=c><label id=l for=c>label</label>\
    <input type=radio name=r value=1 id=r1 checked><input type=radio name=r value=2 id=r2><select name=s id=s><option>one<option value=2>two<option>three</select><input type=hidden name=k value='x y'>\
    <button name=go value=1 id=b>Go</button></form><details id=d><summary id=su>more</summary><p id=in>inside</p></details><a href='#h' id=a>up</a>";

#[test]
fn scripts_hear_the_same_names_as_servers() {
    // Only pages that came safely are told in parts.
    assert_eq!(Hands::on("<!DOCTYPE html><script>0</script>").eval("[isSecureContext, 'userAgentData' in navigator]"), "false,false");
    let (mut net, mut fonts) = (crate::net::Net::default(), crate::font::Fonts::new());
    let page = Page::build(&Url::parse("https://site.example/").unwrap(), "<!DOCTYPE html><script>0</script>", &mut net, &mut fonts, 800.0, 600.0, true);
    let mut p = Hands { net, fonts, page };
    assert_eq!(p.eval("navigator.userAgent + '|' + navigator.appVersion"), format!("{}|{}", crate::net::USER_AGENT, &crate::net::USER_AGENT[8..]));
    let system = match crate::net::SYSTEM {
        "Windows" => "Win32",
        "macOS" => "MacIntel",
        _ => "Linux x86_64",
    };
    assert_eq!(p.eval("[navigator.platform, navigator.vendor, navigator.productSub]"), format!("{system},Google Inc.,20030107"));
    assert_eq!(p.eval("navigator.userAgentData.brands.map((b) => b.brand + ' ' + b.version)"), "Chromium 159,Swish 0,Not?A_Brand 24");
    assert_eq!(p.eval("[navigator.userAgentData.mobile, navigator.userAgentData.platform, JSON.stringify(navigator.userAgentData).length > 50]"), format!("false,{},true", crate::net::SYSTEM));
    p.eval("navigator.userAgentData.getHighEntropyValues(['uaFullVersion', 'model', 'nonsense']).then((v) => { window.told = Object.keys(v) + ' ' + v.uaFullVersion })");
    assert_eq!(p.eval("window.told"), "brands,mobile,platform,uaFullVersion,model 159.0.0.0");
}

#[test]
fn an_emoji_of_several_characters_is_passed_and_deleted_whole() {
    let mut p = Hands::on("<!DOCTYPE html><input id=q>");
    let value = |p: &Hands| crate::forms::value(&p.page.dom, p.id("q"));
    p.click("q");
    let (family, flag) = ("\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F466}", "\u{1F1F3}\u{1F1FF}");
    p.type_in(&format!("a{family}{flag}b"));
    p.key("ArrowLeft", 0);
    p.key("ArrowLeft", 0);
    p.type_in("x");
    assert_eq!(value(&p), format!("a{family}x{flag}b"));
    p.key("Delete", 0);
    p.key("Backspace", 0);
    assert_eq!(value(&p), format!("a{family}b"));
    p.key("Backspace", 0);
    assert_eq!(value(&p), "ab");
    p.key("ArrowLeft", 0);
    p.type_in(flag);
    p.key("ArrowLeft", crate::interact::SHIFT);
    p.type_in("-");
    assert_eq!(value(&p), "-ab", "and picked whole");
}

/// A font in which every letter of "ab" is as wide as the text is high, or twice.
fn wide_font(wide: u16) -> Vec<u8> {
    crate::fontkit::font(&['a', 'b', ' '], 0, |_| wide, &[])
}

/// A server that has a page, and fonts, which it keeps back until it is told to let go.
fn keeps(html: &str) -> (Url, std::sync::Arc<std::sync::atomic::AtomicBool>) {
    use std::io::{Read, Write};
    let go = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = Url::parse(&format!("http://127.0.0.1:{}/", listener.local_addr().unwrap().port())).unwrap();
    let (gate, html) = (go.clone(), html.to_string());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let (Ok(mut stream), gate, html) = (stream, gate.clone(), html.clone()) else { return };
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                if buf.starts_with(b"GET / ") {
                    let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}", html.len());
                    return;
                }
                while !gate.load(std::sync::atomic::Ordering::SeqCst) {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                let body = if String::from_utf8_lossy(&buf[..n]).contains("lost") { Vec::new() } else { wide_font(2000) };
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: font/ttf\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(&body);
            });
        }
    });
    (url, go)
}

/// A page of such a server whose text shows before its fonts have come.
fn held(html: &str) -> (Hands, std::sync::Arc<std::sync::atomic::AtomicBool>) {
    let (url, go) = keeps(html);
    let (net, mut fonts) = (crate::net::Net::default(), crate::font::Fonts::new());
    fonts.patient = false;
    let mut p = Hands { page: Page::build(&url, html, &mut crate::net::Net::default(), &mut fonts, 800.0, 600.0, true), net, fonts };
    p.width("t");
    (p, go)
}

impl Hands {
    fn width(&mut self, id: &str) -> f32 {
        self.page.layout(&mut self.net, &mut self.fonts, 800.0, 600.0);
        let [r, _] = crate::layout::rect_of(self.page.root.as_ref().unwrap(), &self.page.dom, self.id(id)).unwrap();
        r.2 - r.0
    }
    /// Is any of the text of these families kept back?
    fn unseen(&mut self, family: &str) -> bool {
        let s = self.fonts.resolve(&[family.to_string(), "stand-in".to_string()], 400, false);
        self.fonts.hidden(s)
    }
    /// Let the page go on until this holds, or for a long time.
    fn until(&mut self, done: impl Fn(&mut Hands) -> bool) -> bool {
        let start = std::time::Instant::now();
        while start.elapsed().as_secs() < 20 {
            self.page.pump(&mut self.net, &mut self.fonts, 0.0, 800.0, 600.0);
            if done(self) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        false
    }
}

fn face(family: &str, src: &str, more: &str) -> String {
    format!("@font-face {{ font-family: {family}; src: url({src}); {more} }}")
}

fn as_data(font: &[u8]) -> String {
    format!("data:font/ttf;base64,{}", crate::socket::base64(font))
}

#[test]
fn text_shows_as_font_display_has_it_while_its_font_is_awaited() {
    let html = |display: &str| {
        format!("<!DOCTYPE html><style>{}{} span {{ font: 10px web, stand-in }}</style><span id=t>ab</span><script></script>", face("stand-in", &as_data(&wide_font(1000)), ""), face("web", "web.ttf", &format!("font-display: {display}")))
    };
    for (display, unseen) in [("block", true), ("auto", true), ("swap", false)] {
        let (mut p, go) = held(&html(display));
        assert_eq!((p.width("t"), p.unseen("web")), (20.0, unseen), "{display}: laid out in the other font, and seen or not");
        go.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(p.until(|p| p.width("t") == 40.0), "{display}: laid out again when it has come");
        assert!(!p.unseen("web"));
    }
    // One that is not needed much is not waited for long, and is not used when it comes late.
    let (mut p, go) = held(&html("optional"));
    assert!(p.until(|p| !p.unseen("web")), "seen after a moment");
    std::thread::sleep(std::time::Duration::from_millis(120));
    go.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(p.until(|p| p.eval("[...document.fonts][1].status") == "loaded"), "{} {:?}", p.eval("[...document.fonts].map(x => x.family + x.status)"), p.fonts.stages());
    assert_eq!(p.width("t"), 20.0);
    // One that cannot be had leaves the other, which is seen.
    let (mut p, go) = held(&html("block").replace("web.ttf", "lost.ttf"));
    assert!(p.unseen("web"));
    go.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(p.until(|p| !p.unseen("web")));
    assert_eq!(p.width("t"), 20.0);
}

#[test]
fn a_tab_shows_a_page_without_scripts_again_when_its_font_has_come() {
    use crate::tabhost::{Cmd, Note};
    let html = format!("<!DOCTYPE html><style>{}{} body {{ margin: 0; font: 10px web, stand-in; color: #f00 }}</style>ab", face("stand-in", &as_data(&wide_font(1000)), ""), face("web", "/web.ttf", "font-display: swap"));
    let (url, go) = keeps(&html);
    let tab = crate::tabhost::spawn(|| ());
    tab.send(Cmd::View { scroll: 0.0, vw: 200.0, vh: 100.0, scale: 1.0 });
    tab.send(Cmd::Load { id: 1, url, push: false, start_page: None, live: true });
    let widest = |most: usize| loop {
        match tab.rx.recv_timeout(std::time::Duration::from_secs(30)).expect("a frame") {
            Note::Frame(f) => {
                let row = |y: usize| f.px[y * f.w..][..f.w].iter().filter(|&&p| p & 0xFF_FFFF == 0xFF_0000).count();
                let w = (0..f.h).map(row).max().unwrap_or(0);
                if w > most {
                    return w;
                }
            }
            _ => {}
        }
    };
    let first = widest(0);
    assert!((16..=20).contains(&first), "{first}");
    go.store(true, std::sync::atomic::Ordering::SeqCst);
    let then = widest(first);
    assert!((36..=40).contains(&then), "{then}");
}

#[test]
fn scripts_are_told_when_fonts_are_loading_and_when_they_have_loaded() {
    let html = format!("<!DOCTYPE html><title>-</title><style>{}{} span {{ font: 10px web, stand-in }}</style><span id=t>ab</span><script>\
        const log = [], f = document.fonts; f.onloading = e => log.push('loading ' + e.fontfaces.length); f.addEventListener('loadingdone', e => log.push('done ' + e.fontfaces[0].family));\
        f.ready.then(x => log.push('ready ' + (x === f) + f.status + document.getElementById('t').offsetWidth))</script>", face("stand-in", &as_data(&wide_font(1000)), ""), face("web", "web.ttf", "font-display: swap"));
    let (mut p, go) = held(&html);
    assert!(p.until(|p| p.eval("log") == "loading 1"), "{}", p.eval("log"));
    assert_eq!(p.eval("[f.status, [...f].map(x => x.family + ':' + x.status + ':' + x.display), f.check('10px web', 'a'), f.check('10px stand-in')]"), "loading,stand-in:loaded:auto,web:loading:swap,false,true");
    go.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(p.until(|p| p.eval("log.length") == "3"), "{}", p.eval("log"));
    assert_eq!(p.eval("log.slice().sort()"), "done web,loading 1,ready trueloaded40");
}

#[test]
fn scripts_make_fonts_of_their_own() {
    let html = format!("<!DOCTYPE html><title>-</title><style>{} span {{ font: 10px mine, stand-in }}</style><span id=t>ab</span><script>(async () => {{\
        const log = [], say = (...x) => log.push(x.join(' ')), w = () => document.getElementById('t').getBoundingClientRect().width;\
        const a = new FontFace('mine', 'url({})', {{ display: 'swap', weight: '400' }});\
        say(a.family, a.display, a.weight, a.status, w(), document.fonts.size, document.fonts.has(a));\
        a.display = 'block'; say(a.display); document.fonts.add(a); say(document.fonts.size, document.fonts.has(a));\
        const got = await a.load(); say(got === a, a.status, w(), document.fonts.check('10px mine'));\
        say(document.fonts.delete(a), document.fonts.delete(a), w());\
        const bytes = Uint8Array.from(atob('{}'), c => c.charCodeAt(0)), b = new FontFace('mine', bytes.buffer); say(b.status); document.fonts.add(b); say(w());\
        await new FontFace('x', 'nonsense').load().catch(e => say(e.name)); await new FontFace('x', new ArrayBuffer(8)).loaded.catch(e => say(e.name));\
        await new FontFace('x', 'url(data:font/ttf;base64,AAAA)').load().catch(e => say(e.name));\
        const of = await document.fonts.load('10px stand-in'); say(of.length, of[0].status); await document.fonts.load('nonsense').catch(e => say(e.name));\
        document.title = log.join('\\n') }})()</script>", face("stand-in", &as_data(&wide_font(1000)), "font-display: optional"), as_data(&wide_font(2000)), crate::socket::base64(&wide_font(3000)));
    page_says(&html, "mine swap 400 unloaded 20 1 false\nblock\n2 true\ntrue loaded 40 true\ntrue false 20\nloaded\n60\nSyntaxError\nSyntaxError\nNetworkError\n1 loaded\nSyntaxError");
}

#[test]
fn a_page_without_scripts_takes_input() {
    let mut p = Hands::on(FORM);
    assert!(!p.page.is_live());
    // Hovering restyles what a rule reaches from the hovered element, and leaving undoes it.
    assert_eq!(p.color("h"), (1, 1, 1));
    p.over("h");
    assert_eq!(p.color("h"), (2, 2, 2));
    p.over("l");
    assert_eq!((p.color("h"), p.color("l")), ((1, 1, 1), (4, 4, 4)));
    // Typing: the caret goes where the click was, then the keyboard moves it.
    p.click("q");
    assert_eq!(p.color("n"), (3, 3, 3));
    p.key("End", 0);
    p.type_in("cd");
    p.key("ArrowLeft", 0);
    p.key("ArrowLeft", crate::interact::SHIFT);
    p.type_in("X");
    let value = |p: &Hands, id: &str| crate::forms::value(&p.page.dom, p.id(id));
    assert_eq!(value(&p, "q"), "abXd");
    p.key("z", crate::interact::CTRL);
    p.key("z", crate::interact::CTRL);
    assert_eq!(value(&p, "q"), "ab");
    p.key("a", crate::interact::CTRL);
    p.key("c", crate::interact::CTRL);
    p.key("Tab", 0);
    assert_eq!(p.page.dom.ui.focus, Some(p.id("t")));
    p.key("v", crate::interact::CTRL);
    p.key("Enter", 0);
    p.type_in("z&");
    p.key("ArrowUp", 0);
    p.key("Delete", 0);
    assert_eq!(value(&p, "t"), "abz&");
    // A label works its checkbox; radio buttons go one at a time; a list opens and is chosen from.
    p.click("l");
    p.click("r2");
    p.click("s");
    p.key("ArrowDown", 0);
    p.key("Enter", 0);
    assert_eq!(value(&p, "s"), "2");
    p.click("b");
    let (url, body) = p.page.pending_nav.take().unwrap();
    assert_eq!((url.as_str(), body), ("http://site.example/search?q=ab&t=abz%26&c=on&r=2&s=2&k=x+y&go=1", None));
    p.click("su");
    assert!(p.middle("in").1 > 0.0);
    p.click("a");
    assert_eq!(p.page.url.fragment(), Some("h"));
    assert!(p.page.pending_nav.is_none());
    assert!(!p.key("PageDown", 0));
}

#[test]
fn scripts_hear_about_input() {
    let mut p = Hands::on(&format!("{FORM}<pre id=log></pre><script>
        var log = document.getElementById('log'), $ = function (i) {{ return document.getElementById(i); }};
        function note(e) {{ log.textContent += e.type + (e.data ? '=' + e.data : '') + '@' + (e.target.id || e.target.nodeName) + ' '; }}
        ['focus', 'blur', 'beforeinput', 'input', 'change', 'submit'].forEach(function (t) {{ $('f').addEventListener(t, note, true); }});
        $('q').addEventListener('keydown', function (e) {{ if (e.key === 'x') e.preventDefault(); }});
        $('w').addEventListener('mouseenter', note); $('w').addEventListener('mouseleave', note);
        </script>"));
    assert!(p.page.is_live());
    p.over("h");
    p.over("l");
    p.click("q");
    p.key("End", 0);
    p.type_in("xy");
    p.click("c");
    assert_eq!(p.text("log"), "mouseenter@w mouseleave@w focus@q beforeinput=y@q input=y@q change@q blur@q focus@c input@c change@c ");
    p.click("b");
    assert!(p.text("log").ends_with("blur@c focus@b submit@f "));
    assert_eq!(p.page.pending_nav.take().unwrap().0.as_str(), "http://site.example/search?q=aby&t=&c=on&r=1&s=one&k=x+y&go=1");
    // POST carries a body.
    p.page.js_eval("document.getElementById('f').method = 'post'; document.getElementById('f').submit()", &mut p.net, &mut p.fonts);
    let (url, body) = p.page.pending_nav.take().unwrap();
    assert_eq!(url.as_str(), "http://site.example/search?old=1");
    assert_eq!(String::from_utf8(body.unwrap().1).unwrap(), "q=aby&t=&c=on&r=1&s=one&k=x+y");
}

#[test]
fn transitions_and_animations_take_their_time() {
    let mut p = Hands::on("<!DOCTYPE html><style>#a{width:100px;height:20px;opacity:0;margin-left:0;transition:margin-left 1000s linear,opacity 100s linear}\
        #a:hover{margin-left:200px;opacity:1} @keyframes go{from{transform:translateX(0)}to{transform:translateX(100px)}} #b{animation:go 1000s linear 100s 2 alternate both}\
        #c{animation:go 1000s steps(4)}</style><div id=a>a</div><div id=b>b</div><div id=c>c</div><script>var log=[];for(const t of ['transitionend','animationstart','animationiteration','animationend'])\
        document.addEventListener(t,e=>{log.push(t+':'+e.target.id+':'+(e.propertyName||e.animationName)+':'+e.elapsedTime);document.title=log.join(' ')})</script>");
    let near = |a: f32, b: f32| assert!((a - b).abs() < 1.0, "{a} is not near {b}");
    let look = |p: &mut Hands, secs: u64| {
        p.page.ahead += std::time::Duration::from_secs(secs);
        p.page.animate(&mut p.net, &mut p.fonts);
        p.page.layout(&mut p.net, &mut p.fonts, 800.0, 600.0);
        let st = |id: &str| p.page.styles.as_ref().unwrap().styles[p.id(id)].clone().unwrap();
        let x = |id: &str| st(id).fx.matrix(0.0, 0.0)[4];
        (st("a").margin[3].or0(0.0), st("a").opacity * 100.0, x("b"), x("c"))
    };
    let s = look(&mut p, 0);
    (near(s.0, 0.0), near(s.2, 0.0), near(s.3, 0.0));
    p.over("a");
    let s = look(&mut p, 50);
    (near(s.0, 10.0), near(s.1, 50.0), near(s.2, 0.0), near(s.3, 0.0));
    let s = look(&mut p, 450);
    (near(s.0, 100.0), near(s.1, 100.0), near(s.2, 40.0), near(s.3, 50.0));
    // Turning back half way goes from what shows, and the other animations go on.
    p.over("c");
    let s = look(&mut p, 500);
    (near(s.0, 50.0), near(s.2, 90.0), near(s.3, 0.0));
    let s = look(&mut p, 300);
    (near(s.2, 80.0), near(s.3, 0.0));
    look(&mut p, 1000);
    assert_eq!(look(&mut p, 0).2, 0.0);
    p.page.js_eval("document.title = log.join(' ')", &mut p.net, &mut p.fonts);
    let title = p.page.dom.text_content(p.page.dom.find_tag("title").unwrap());
    for want in ["transitionend:a:opacity:100", "animationstart:b:go:0", "animationiteration:b:go:1000", "animationend:b:go:2000", "animationend:c:go:1000"] {
        assert!(title.contains(want), "{want} is not in {title}");
    }
}

#[test]
fn scripts_animate_elements() {
    let mut p = Hands::on("<!DOCTYPE html><style>#a{width:10px}</style><div id=a>a</div><div id=b>b</div><script>\
        var a=document.getElementById('a').animate({marginLeft:['0px','100px'],opacity:[0,1]},{duration:1000000,fill:'forwards',iterations:2,direction:'alternate'});\
        var b=document.getElementById('b').animate([{width:'100px'},{width:'200px',offset:0.25},{width:'0px'}],1000000);b.pause();b.currentTime=125000;</script>");
    let look = |p: &mut Hands, secs: u64| {
        p.page.ahead += std::time::Duration::from_secs(secs);
        p.page.layout(&mut p.net, &mut p.fonts, 800.0, 600.0);
        p.page.animate(&mut p.net, &mut p.fonts);
        p.page.layout(&mut p.net, &mut p.fonts, 800.0, 600.0);
        let st = |id: &str| p.page.styles.as_ref().unwrap().styles[p.id(id)].clone().unwrap();
        (st("a").margin[3].or0(0.0).round(), (st("a").opacity * 100.0).round(), st("b").width.or0(0.0).round())
    };
    assert_eq!(look(&mut p, 0), (0.0, 0.0, 150.0));
    assert_eq!(look(&mut p, 250), (25.0, 25.0, 150.0));
    assert_eq!(look(&mut p, 1000), (75.0, 75.0, 150.0));
    p.page.js_eval("a.currentTime = 500000; b.cancel(); document.title = [a.playState, b.playState, document.getAnimations().length, a.effect.getComputedTiming().progress.toFixed(2), a.effect.getKeyframes()[1].opacity].join()", &mut p.net, &mut p.fonts);
    assert_eq!(p.page.dom.text_content(p.page.dom.find_tag("title").unwrap()), "running,idle,1,0.50,1");
    assert_eq!(look(&mut p, 0), (50.0, 50.0, 0.0));
    p.page.js_eval("a.finished.then(() => { document.title = 'over' }); a.finish()", &mut p.net, &mut p.fonts);
    assert_eq!(look(&mut p, 0), (0.0, 0.0, 0.0));
    assert_eq!(p.page.dom.text_content(p.page.dom.find_tag("title").unwrap()), "over");
}

/// A little web server: answers each path with its text, slowly if the path says so.
fn serve(files: &'static [(&'static str, &'static str, &'static str)]) -> Url {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = head.split(' ').nth(1).unwrap_or("/").to_string();
                if path.contains("slow") {
                    std::thread::sleep(std::time::Duration::from_millis(600));
                }
                let (status, kind, body) = files.iter().find(|f| f.0 == path.split('?').next().unwrap()).map_or(("404 Not Found", "text/plain", "none"), |f| ("200 OK", f.1, f.2));
                let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            });
        }
    });
    Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap()
}

const SITE: &[(&str, &str, &str)] = &[
    ("/", "text/html", "<!DOCTYPE html><title>-</title><script type=importmap>{\"imports\":{\"lib\":\"/lib.js\",\"kit/\":\"/kit/\"}}</script>\
        <script>var log=[];const say=x=>{log.push(x);document.title=log.join(' ')};document.addEventListener('DOMContentLoaded',()=>say('ready'));addEventListener('load',()=>say('load:'+document.getElementById('i').naturalWidth))</script>\
        <script type=module src=/main.js></script><script defer src=/defer.js onload=\"say('onload')\"></script><script nomodule>say('old')</script><script src=/none.js onerror=\"say('missing')\"></script><script>say('inline')</script>\
        <img id=i srcset='/none.svg 1w, /w20.svg 400w, /none2.svg 4000w' sizes='(min-width: 2000px) 10px, 400px' src=/none.svg><picture><source media='(min-width:99999px)' srcset=/none.svg><source type=image/avif srcset=/none.svg><source srcset='/w20.svg 2x'><img id=p src=/none.svg></picture>"),
    ("/main.js", "text/javascript", "import lib, {two} from 'lib'; import {k} from 'kit/k.js'; import data from './d.json' with {type:'json'}; say('module:'+lib+two+k+data.x+new URL(import.meta.url).pathname+import.meta.resolve('lib').slice(-6)+(this===undefined)); const m = await import('./lib.js'); say('dynamic:'+m.two); import('./bad.js').catch(e=>say(e.name))"),
    ("/lib.js", "text/javascript", "export default 1; export const two = 2;"),
    ("/kit/k.js", "text/javascript", "export {two as k} from '../lib.js'"),
    ("/d.json", "application/json", "{\"x\":7}"),
    ("/defer.js", "text/javascript", "say('defer')"),
    ("/slow.txt", "text/plain", "slow"),
    ("/fast.txt", "text/plain", "fast"),
    ("/slow.js", "text/javascript", "say('A')"),
    ("/b.js", "text/javascript", "say('B')"),
    ("/w20.svg", "image/svg+xml", "<svg xmlns='http://www.w3.org/2000/svg' width='20' height='10'><rect width='20' height='10'/></svg>"),
];

#[test]
fn scripts_modules_and_images_load_in_order() {
    let url = serve(SITE);
    let mut p = Hands::at(url);
    let title = |p: &Hands| p.page.dom.text_content(p.page.dom.find_tag("title").unwrap());
    assert_eq!(title(&p), "missing inline module:1227/main.jslib.jstrue dynamic:2 TypeError defer onload ready load:20");
    p.page.layout(&mut p.net, &mut p.fonts, 800.0, 600.0);
    let wide = |p: &Hands, id: &str| find(p.page.root.as_ref().unwrap(), &p.page.dom, id).unwrap().w;
    assert_eq!((wide(&p, "i"), wide(&p, "p")), (20.0, 10.0));
    // Requests made by a page that is up do not hold it: answers come in the order they arrive.
    let began = std::time::Instant::now();
    p.page.js_eval(
        "log=[];for(const f of ['slow','fast'])fetch('/'+f+'.txt').then(r=>r.text()).then(say);const c=new AbortController();fetch('/slow.txt',{signal:c.signal}).catch(e=>say(e.name));c.abort();\
        const x=new XMLHttpRequest();x.open('GET','/slow.txt');x.timeout=30;x.ontimeout=()=>say('timeout');x.send();\
        const i=new Image();i.onload=()=>say('img'+i.naturalWidth+i.complete);i.src='/w20.svg?slow';const j=new Image();j.onerror=()=>say('broken');j.src='/none.svg?slow';say(i.complete)",
        &mut p.net,
        &mut p.fonts,
    );
    assert!(began.elapsed().as_millis() < 500, "the page waited for the network");
    for _ in 0..200 {
        p.page.pump(&mut p.net, &mut p.fonts, 0.0, 800.0, 600.0);
        std::thread::sleep(std::time::Duration::from_millis(7));
    }
    let t = title(&p);
    let mut words: Vec<&str> = t.split(' ').collect();
    assert!(words.iter().position(|w| *w == "fast") < words.iter().position(|w| *w == "slow"), "{t}");
    words.sort();
    assert_eq!(words, ["AbortError", "broken", "false", "fast", "img20true", "slow", "timeout"]);
    // Scripts whose `async` is switched off run in the order they were added.
    p.page.js_eval("log=[];for(const f of ['slow','b']){const s=document.createElement('script');s.async=false;s.src='/'+f+'.js';document.head.append(s)}", &mut p.net, &mut p.fonts);
    for _ in 0..200 {
        p.page.pump(&mut p.net, &mut p.fonts, 0.0, 800.0, 600.0);
        std::thread::sleep(std::time::Duration::from_millis(7));
    }
    assert_eq!(title(&p), "A B");
}

#[test]
fn cookies_go_where_they_belong() {
    use crate::cookies::{for_script, header, parse_date, set, set_by_script};
    let u = |s: &str| Url::parse(s).unwrap();
    assert_eq!(parse_date("Wed, 21 Oct 2015 07:28:00 GMT"), Some(1445412480));
    assert_eq!(parse_date("Thursday, 01-Jan-70 00:00:10 GMT"), Some(10));
    assert_eq!(parse_date("Sat Feb 29 2020 23:59:59"), Some(1583020799));
    let shop = u("https://www.shop.co.uk/a/b");
    set(&shop, "all=1; Domain=shop.co.uk; Path=/; Secure; SameSite=None", false);
    set(&shop, "here=2", false);
    set(&shop, "hidden=3; HttpOnly; Path=/", false);
    set(&shop, "strict=4; SameSite=Strict; Path=/", false);
    set(&shop, "evil=5; Domain=co.uk", false);
    set(&shop, "other=6; Domain=bank.co.uk", false);
    set(&shop, "gone=7; Max-Age=0", false);
    set(&shop, "__Host-x=8; Path=/a; Secure", false);
    set_by_script(&shop, "hidden=9; Path=/");
    assert_eq!(header(&shop, false, false), "here=2; all=1; hidden=3; strict=4");
    assert_eq!(for_script(&shop), "here=2; all=1; strict=4");
    // Other pages: only what says it may, and on the way to a page also what is lax.
    assert_eq!(header(&shop, true, false), "all=1");
    assert_eq!(header(&shop, true, true), "here=2; all=1; hidden=3");
    assert_eq!(header(&u("https://pay.shop.co.uk/a/"), false, false), "all=1");
    assert_eq!(header(&u("http://www.shop.co.uk/ab"), false, false), "hidden=3; strict=4");
    assert_eq!(header(&u("https://notshop.co.uk/"), false, false), "");
    set(&shop, "here=; Expires=Thu, 01 Jan 1970 00:00:00 GMT", false);
    set(&shop, "third=1; Path=/", true);
    assert_eq!(for_script(&shop), "all=1; strict=4");
}

/// A server that answers by looking at the whole request, and speaks WebSocket at `/ws`.
pub(crate) fn talk(answer: fn(&str, &str) -> String) -> Url {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            std::thread::spawn(move || {
                let mut buf = [0u8; 8192];
                let n = stream.read(&mut buf).unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = head.split(' ').nth(1).unwrap_or("/").to_string();
                if let Some(key) = head.lines().find_map(|l| l.strip_prefix("Sec-WebSocket-Key: ")).filter(|_| path == "/ws") {
                    let accept = crate::socket::base64(ring::digest::digest(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes()).as_ref());
                    // A greeting in two parts with a ping between them, together with the handshake.
                    let _ = stream.write_all(format!("HTTP/1.1 101 Switching\r\nUpgrade: websocket\r\nSec-WebSocket-Accept: {accept}\r\nSec-WebSocket-Protocol: b\r\nSec-WebSocket-Extensions: permessage-deflate\r\n\r\n\x01\x02he").as_bytes());
                    let _ = stream.write_all(&[0x89, 0]);
                    let _ = stream.write_all(b"\x80\x03llo");
                    // Then everything comes back as it was sent, which is packed: either side looks back at the same then.
                    loop {
                        let mut h = [0u8; 2];
                        if stream.read_exact(&mut h).is_err() {
                            return;
                        }
                        let mut len = (h[1] & 0x7f) as usize;
                        if len == 126 {
                            let mut l = [0u8; 2];
                            stream.read_exact(&mut l).unwrap();
                            len = u16::from_be_bytes(l) as usize;
                        }
                        let mut mask = [0u8; 4];
                        stream.read_exact(&mut mask).unwrap();
                        let mut data = vec![0u8; len];
                        stream.read_exact(&mut data).unwrap();
                        data.iter_mut().enumerate().for_each(|(i, b)| *b ^= mask[i % 4]);
                        if h[0] & 15 == 10 {
                            continue;
                        }
                        let mut out = vec![h[0]];
                        if len > 125 {
                            out.push(126);
                            out.extend((len as u16).to_be_bytes());
                        } else {
                            out.push(len as u8);
                        }
                        out.extend(data);
                        stream.write_all(&out).unwrap();
                    }
                }
                let _ = stream.write_all(answer(&head, &path).as_bytes());
            });
        }
    });
    Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap()
}

pub(crate) fn reply(status: &str, headers: &str, body: &str) -> String {
    format!("HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
}

#[test]
fn requests_keep_to_the_rules_of_origins() {
    let _alone = crate::cookies::alone();
    fn answer(head: &str, path: &str) -> String {
        let line = |n: &str| head.lines().find_map(|l| l.split_once(": ").filter(|h| h.0.eq_ignore_ascii_case(n))).map_or("-", |h| h.1).to_string();
        match path {
            "/" => reply("200 OK", "Content-Type: text/html\r\nSet-Cookie: t=1\r\nSet-Cookie: h=2; HttpOnly\r\n", "<!DOCTYPE html><title>-</title><script>var log=[];const say=x=>{log.push(x);document.title=log.join('|')}</script><iframe id=f></iframe>"),
            "/go" => reply("302 Found", "Location: /echo\r\nSet-Cookie: r=3\r\n", ""),
            "/open" => reply("200 OK", "Access-Control-Allow-Origin: *\r\nX-Secret: s\r\nContent-Type: text/plain\r\n", &format!("open {}", line("cookie"))),
            "/asked" if head.starts_with("OPTIONS") => reply("204 No Content", &format!("Access-Control-Allow-Origin: {}\r\nAccess-Control-Allow-Methods: PUT\r\nAccess-Control-Allow-Headers: x-a\r\n", line("origin")), ""),
            "/asked" => reply("200 OK", &format!("Access-Control-Allow-Origin: {}\r\n", line("origin")), &format!("{} {}", head.split(' ').next().unwrap(), line("x-a"))),
            _ => reply("200 OK", "Content-Type: text/plain\r\n", &format!("{} {} {} {}", line("cookie"), line("origin"), line("referer").replace(|c: char| c.is_ascii_digit(), ""), line("x-b"))),
        }
    }
    let url = talk(answer);
    // Another port is another origin.
    let other = talk(answer);
    let mut p = Hands::at(url.clone());
    p.page.js_eval(
        &format!(
            "const o='{other}';const t=r=>r.text();const no=e=>e.name;document.cookie='s=4';say(document.cookie);(async()=>{{\
            say(await fetch('/go',{{headers:{{'x-b':'b',cookie:'bad'}}}}).then(t));say(await fetch('/echo',{{credentials:'omit'}}).then(t));\
            say(await fetch(o+'echo').then(t,no));const r=await fetch(o+'open');say(r.type+r.headers.get('x-secret')+await r.text());\
            say(await fetch(o+'open',{{credentials:'include'}}).then(t,no));const n=await fetch(o+'echo',{{mode:'no-cors'}});say(n.type+n.status+await n.text());\
            say(await fetch(o+'asked',{{method:'PUT',headers:{{'X-A':'1'}}}}).then(t,no));say(await fetch(o+'asked',{{method:'DELETE'}}).then(t,no));\
            say(await fetch('file:///C:/Windows/win.ini').then(t,no));document.getElementById('f').src=o;say(String(document.getElementById('f').contentDocument));\
            const w=new WebSocket(o.replace('http','ws')+'ws',['a','b']);w.binaryType='arraybuffer';w.onopen=()=>{{say('open '+w.protocol+' '+w.extensions);w.send('x'.repeat(300));w.send(new Uint8Array([1,2,250]))}};\
            w.onmessage=e=>{{say(typeof e.data==='string'?e.data.length>9?e.data.length:e.data:new Uint8Array(e.data).join());if(typeof e.data!=='string')w.close(3001,'bye')}};\
            w.onclose=e=>say(['closed',e.code,e.wasClean].join())}})()"
        ),
        &mut p.net,
        &mut p.fonts,
    );
    let title = |p: &Hands| p.page.dom.text_content(p.page.dom.find_tag("title").unwrap());
    for _ in 0..600 {
        p.page.pump(&mut p.net, &mut p.fonts, 0.0, 800.0, 600.0);
        if title(&p).contains("closed") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(
        title(&p),
        "t=1; s=4|t=1; h=2; s=4; r=3 - http://...:/ b|- - http://...:/ -|TypeError|corsnullopen -|TypeError|opaque0|PUT 1|TypeError|TypeError|null|open b permessage-deflate|hello|300|1,2,250|closed,3001,true"
    );
}

#[test]
fn canvases_draw_and_can_be_read() {
    fn answer(_: &str, path: &str) -> String {
        match path {
            "/" => reply("200 OK", "Content-Type: text/html\r\n", "<!DOCTYPE html><title>-</title><canvas id=c width=40 height=20></canvas><img id=own src='/i.svg'><img id=far><img id=shared crossorigin><script></script>"),
            _ => reply("200 OK", "Content-Type: image/svg+xml\r\nAccess-Control-Allow-Origin: *\r\n", "<svg xmlns='http://www.w3.org/2000/svg' width='4' height='4'><rect width='4' height='4' fill='#00f'/></svg>"),
        }
    }
    let url = talk(answer);
    let other = talk(answer);
    let mut p = Hands::at(url);
    p.page.js_eval(
        &format!(
            "const log=[],say=x=>{{log.push(x);document.title=log.join('|')}},c=document.getElementById('c'),x=c.getContext('2d');\
            const at=(a,b)=>Array.from(x.getImageData(a,b,1,1).data).join();const far=document.getElementById('far'),shared=document.getElementById('shared');\
            far.src='{other}i.svg';shared.src='{other}i.svg';\
            x.fillStyle='rgb(255 0 0 / 50%)';say(x.fillStyle);x.fillStyle='nonsense';x.fillRect(0,0,10,10);say(at(5,5));say(at(15,5));\
            x.save();x.fillStyle='lime';x.translate(20,0);x.scale(2,2);x.fillRect(0,0,5,5);say(at(29,9)+' '+at(30,9));x.restore();say(x.fillStyle);\
            x.beginPath();x.rect(0,10,10,10);say(x.isPointInPath(5,15)+' '+x.isPointInPath(15,15));say(x.measureText('mm').width>x.measureText('ii').width);\
            const d=x.createImageData(2,1);d.data.set([1,2,3,255,4,5,6,255]);x.putImageData(d,38,19);say(at(38,19)+' '+at(39,19));\
            say(['png','jpeg','webp'].map(t=>c.toDataURL('image/'+t).slice(0,22)).join(' '));\
            x.strokeStyle='#123';x.lineWidth=2;x.setLineDash([1,2,3]);say(x.getLineDash().join());c.width=40;say(at(5,5)+' '+x.lineWidth+x.getLineDash().length);\
            const m=new DOMMatrix().translate(5,6).rotate(90);const q=m.transformPoint({{x:1,y:0}});say(Math.round(q.x)+','+Math.round(q.y)+' '+m.inverse().multiply(m).toFloat64Array().every((v,i)=>Math.abs(v-(i%5?0:1))<1e-9));\
            (async()=>{{await Promise.all([far.decode(),shared.decode(),document.getElementById('own').decode()]);\
            x.drawImage(document.getElementById('own'),0,0);say(at(1,1));x.drawImage(shared,10,0);say(at(11,1));\
            const o=new OffscreenCanvas(8,8);const y=o.getContext('2d');y.fillStyle='#0f0';y.fillRect(0,0,4,8);const b=await createImageBitmap(await o.convertToBlob({{type:'image/jpeg',quality:1}}));x.drawImage(b,20,0);\
            const v=x.getImageData(21,1,1,1).data;say(b.width+' '+(v[0]<12&&v[1]>243&&v[2]<12));\
            x.drawImage(far,0,0);try{{at(1,1)}}catch(e){{say(e.name)}}try{{c.toDataURL()}}catch(e){{say('end '+e.name)}}}})()"
        ),
        &mut p.net,
        &mut p.fonts,
    );
    let title = |p: &Hands| p.page.dom.text_content(p.page.dom.find_tag("title").unwrap());
    for _ in 0..600 {
        p.page.pump(&mut p.net, &mut p.fonts, 0.0, 800.0, 600.0);
        if title(&p).contains("end") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(
        title(&p),
        "rgba(255, 0, 0, 0.5)|255,0,0,128|0,0,0,0|0,255,0,255 0,0,0,0|rgba(255, 0, 0, 0.5)|true false|true|1,2,3,255 4,5,6,255\
        |data:image/png;base64, data:image/jpeg;base64 data:image/webp;base64|1,2,3,1,2,3|0,0,0,0 10|5,7 true\
        |0,0,255,255|0,0,255,255|8 true|SecurityError|end SecurityError"
    );
}

#[test]
fn jpegs_come_back_as_they_went() {
    let (w, h) = (37usize, 21usize);
    let px: Vec<u8> = (0..w * h).flat_map(|i| [(i % w * 6) as u8, (i / w * 12) as u8, 128, 255]).collect();
    for (quality, most) in [(0.95, 8), (0.3, 40)] {
        let img = crate::page::decode_image(&crate::jpeg::encode(&px, w, h, quality)).unwrap();
        assert_eq!((img.w as usize, img.h as usize), (w, h));
        let worst = img.rgba.iter().zip(&px).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        assert!(worst <= most, "{quality}: {worst}");
    }
}

#[test]
fn drawings_that_refer_to_themselves_end() {
    let html = "<svg width='20' height='20'><g fill='url(#g)' clip-path='url(#c)'><defs><pattern id='g' width='4' height='4'><rect width='9' height='9' fill='url(#g)'/></pattern>\
        <clipPath id='c'><rect width='20' height='20' clip-path='url(#c)'/></clipPath><mask id='m' mask='url(#m)'><rect width='9' height='9' mask='url(#m)'/></mask>\
        <linearGradient id='l' href='#l'/></defs><rect width='9' height='9'/><rect width='9' height='9' fill='url(#l)' mask='url(#m)'/><use id='u' href='#u'/></g></svg>";
    let mut p = Hands::on(html);
    p.page.layout(&mut p.net, &mut p.fonts, 800.0, 600.0);
}

#[test]
fn nested_arrow_functions_keep_this() {
    let mut p = Hands::on("<title>-</title><script></script>");
    p.page.js_eval(
        "document.title=function(){return [(()=>()=>this.v)()(),[1].map(k=>[2].map(j=>this.v+k-j)[0])[0],(k=>{const l=()=>k(this.v);return l()})(x=>x+1),\
         function(){return (()=>()=>this.w)()()}.call({w:3})].join()}.call({v:7})",
        &mut p.net,
        &mut p.fonts,
    );
    assert_eq!(p.page.dom.text_content(p.page.dom.find_tag("title").unwrap()), "7,6,8,3");
}

#[test]
fn grids_have_named_areas_and_flexible_tracks() {
    let html = "<style>body{margin:0}.g{display:grid;width:400px;gap:10px}</style>\
        <div class=g style='grid-template:\"head head\" 20px \"nav main\" 1fr / 100px 1fr;height:100px'><p id=a style='grid-area:main;margin:0'></p><p id=b style='grid-area:head;margin:0'></p></div>\
        <div class=g style='grid-template-columns:repeat(auto-fit,minmax(90px,1fr))'><i id=c></i><i id=d></i></div>\
        <div class=g style='grid-template-columns:repeat(auto-fill,minmax(90px,1fr))'><i id=e>.</i></div>\
        <div class=g style='grid-template-columns:[full] 20px [text] 1fr [end] 20px'><i id=f style='grid-column:text/end'></i><i id=h style='grid-column:full/-1'></i></div>\
        <div class=g style='grid-template-columns:repeat(3,1fr);grid-auto-flow:dense'><i style='grid-column:span 2'>.</i><i style='grid-column:span 2'>.</i><i id=k>.</i></div><title>-</title><script></script>";
    let mut p = Hands::on(html);
    p.page.layout(&mut p.net, &mut p.fonts, 800.0, 600.0);
    p.page.js_eval(
        "document.title=[...'abcdefhk'].map(i=>{const r=document.getElementById(i).getBoundingClientRect();return [r.x,r.width].map(Math.round)}).join(' ')+' '+document.getElementById('a').offsetHeight",
        &mut p.net,
        &mut p.fonts,
    );
    assert_eq!(p.page.dom.text_content(p.page.dom.find_tag("title").unwrap()), "110,290 0,400 0,195 205,195 0,93 30,340 0,400 273,127 70");
}

#[test]
fn tables_share_borders_and_room() {
    let html = "<!doctype html><style>body{margin:0}table{border-spacing:0}td{padding:0}</style>\
        <table id=a style='border-collapse:collapse;border:4px solid'><caption style='caption-side:bottom;height:10px'></caption><tr><td id=b style='border:2px solid;height:20px;width:30px'><td id=c style='border:6px solid;width:30px'></table>\
        <table id=d style='width:300px'><col style='width:50%'><col span=2><tr><td id=e><td><td id=f></table>\
        <table style='width:300px;table-layout:fixed'><tr><td style='width:60px'><td id=g>Averyveryveryveryverylongword<td></table>\
        <table id=h style='height:100px'><thead><tr><td>.</thead><tbody id=i><tr><td style='height:0'><div id=j style='height:100%'></div></table><title>-</title><script></script>";
    let mut p = Hands::on(html);
    p.page.layout(&mut p.net, &mut p.fonts, 800.0, 600.0);
    p.page.js_eval(
        "document.title=[...'abcdefghij'].map(i=>{const r=document.getElementById(i).getBoundingClientRect();return [r.x,r.width].concat('abi'.includes(i)?[r.height]:[]).map(Math.round)}).join(' ')\
         +' '+(document.getElementById('j').offsetHeight==document.getElementById('i').offsetHeight)",
        &mut p.net,
        &mut p.fonts,
    );
    // As Edge has it.
    assert_eq!(p.page.dom.text_content(p.page.dom.find_tag("title").unwrap()), "0,76,40 2,35,24 37,36 0,300 0,150 225,75 60,120 0,4 0,4,82 0,4 true");
}

#[test]
fn frames_have_worlds_of_their_own() {
    fn answer(_: &str, path: &str) -> String {
        match path {
            "/" => reply("200 OK", "Content-Type: text/html\r\n", "<!DOCTYPE html><title>-</title><script>var log=[],shared='page',say=x=>{log.push(x);document.title=log.join('|')};onmessage=e=>say(e.data)</script><iframe id=f src='/in/a.html' onload=\"say('there')\"></iframe><script>onload=()=>{const w=f.contentWindow;say([shared,w.shared,w.Array===Array,w.document===f.contentDocument,w.parent===window,w.n].join());w.location.hash='#x'}</script>"),
            "/in/a.html" => reply("200 OK", "Content-Type: text/html\r\n", "<!DOCTYPE html><script src='b.js' defer></script><script type=module>import {n} from './m.js';window.n=n;order.push('module')</script><script>var shared='frame',order=[document.readyState];document.addEventListener('DOMContentLoaded',()=>order.push('read'));onload=()=>order.push('load');addEventListener('hashchange',()=>parent.postMessage(order+location.hash,'*'));document.write('<p>w')</script>"),
            "/in/b.js" => reply("200 OK", "Content-Type: text/javascript\r\n", "order.push('deferred '+document.querySelector('p').textContent)"),
            _ => reply("200 OK", "Content-Type: text/javascript\r\n", "export const n=7;"),
        }
    }
    let mut p = Hands::at(talk(answer));
    let title = |p: &Hands| p.page.dom.text_content(p.page.dom.find_tag("title").unwrap());
    for _ in 0..600 {
        p.page.pump(&mut p.net, &mut p.fonts, 0.0, 800.0, 600.0);
        if title(&p).contains("#x") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(title(&p), "there|page,frame,false,true,true,7|loading,deferred w,module,read,load#x");
}

#[test]
fn shadow_trees_keep_to_themselves() {
    fn answer(_: &str, _: &str) -> String {
        reply(
            "200 OK",
            "Content-Type: text/html\r\n",
            "<!DOCTYPE html><title>-</title><style>p{color:rgb(1,1,1)} x-box::part(cap){color:rgb(2,2,2)}</style>\
             <template id=t><p>x<script>window.bad=1</script></template><x-box id=h><b id=a slot=s>A</b></x-box><script>\
             customElements.define('x-box',class extends HTMLElement{constructor(){super();this.attachShadow({mode:'open'}).innerHTML=\
             '<style>:host{color:rgb(3,3,3)} ::slotted(b){color:rgb(4,4,4)} i{color:rgb(5,5,5)}</style><p id=p part=cap>P</p><i id=i>I</i><slot name=s></slot>'}});\
             const r=h.shadowRoot,q=k=>r.getElementById(k),c=e=>getComputedStyle(e).color.replace(/[^\\d,]/g,'')[0],log=[t.childNodes.length,typeof bad,c(h),c(a),c(q('p')),c(q('i')),document.querySelector('i')];\
             document.addEventListener('z',e=>log.push(e.target.id,e.composedPath()[0].id));\
             q('p').dispatchEvent(new Event('z',{bubbles:true,composed:true}));q('p').dispatchEvent(new Event('z',{bubbles:true}));\
             const s=new CSSStyleSheet();s.replaceSync('i{color:rgb(6,6,6)}');r.adoptedStyleSheets=[s];log.push(c(q('i')),a.assignedSlot.name);\
             document.title=log.join()</script>",
        )
    }
    let p = Hands::at(talk(answer));
    assert_eq!(p.page.dom.text_content(p.page.dom.find_tag("title").unwrap()), "0,undefined,3,4,2,5,,h,p,6,s");
}

#[test]
fn functions_see_what_later_scripts_declare() {
    fn answer(_: &str, _: &str) -> String {
        reply(
            "200 OK",
            "Content-Type: text/html\r\n",
            "<!DOCTYPE html><title>-</title><script>function f(){return [typeof A,typeof D,B,C()].join()}function g(){B=5;return B}</script>\
             <script>class A{};let B=1;const C=()=>'c'</script><script>document.title=[f(),g(),f()].join('|')</script>",
        )
    }
    let p = Hands::at(talk(answer));
    assert_eq!(p.page.dom.text_content(p.page.dom.find_tag("title").unwrap()), "function,undefined,1,c|5|function,undefined,5,c");
}

#[test]
fn frames_show_their_documents() {
    fn answer(_: &str, path: &str) -> String {
        let page = match path {
            "/in" => "<!DOCTYPE html><title>in</title><body style='margin:0;background:#00f'><a id=a href='/next' style='display:block;height:50px'>x</a>",
            "/next" => "<!DOCTYPE html><title>next</title><body style='margin:0;background:#0f0'>",
            _ => "<!DOCTYPE html><title>-</title><body style='margin:0'><iframe id=f src='/in' style='width:100px;height:100px;border:0;display:block'></iframe>\
                  <script>f.onload=()=>{document.title=f.contentDocument.title}</script>",
        };
        reply("200 OK", "Content-Type: text/html\r\n", page)
    }
    let mut p = Hands::at(talk(answer));
    let wait = |p: &mut Hands, title: &str| {
        let start = std::time::Instant::now();
        loop {
            p.page.pump(&mut p.net, &mut p.fonts, 0.0, 800.0, 600.0);
            let now = p.page.dom.text_content(p.page.dom.find_tag("title").unwrap());
            if now == title || start.elapsed().as_secs() > 10 {
                assert_eq!(now, title);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    wait(&mut p, "in");
    let pixel = |p: &mut Hands| {
        p.page.layout(&mut p.net, &mut p.fonts, 800.0, 600.0);
        let mut c = crate::paint::Canvas::new(800, 600);
        p.page.paint(&mut c, &mut p.fonts, 0.0, 0.0);
        (c.px[80 * 800 + 80] & 0xFF_FFFF, c.px[80 * 800 + 120] & 0xFF_FFFF)
    };
    assert_eq!(pixel(&mut p), (0x0000FF, 0xFFFFFF));
    // A link in the frame goes there in the frame.
    p.page.pointer_down(&mut p.net, &mut p.fonts, 10.0, 10.0, 1);
    p.page.pointer_up(&mut p.net, &mut p.fonts, 10.0, 10.0, 1);
    wait(&mut p, "next");
    assert_eq!(pixel(&mut p), (0x00FF00, 0xFFFFFF));
}

#[test]
fn windows_take_handlers_and_xml_takes_cdata() {
    let p = Hands::on(
        "<title>-</title><script>'use strict';var log=[];onresize=null;log.push(onload===null,'onmessage' in window);\
         const x=new Document(),c=x.createCDATASection('a<b');log.push(c.nodeType,c.nodeName,c instanceof Text,c.data);\
         try{document.createCDATASection('a')}catch(e){log.push(e.name)}onload=()=>document.title=log.join('|')</script>",
    );
    assert_eq!(p.page.dom.text_content(p.page.dom.find_tag("title").unwrap()), "true|true|4|#cdata-section|true|a<b|NotSupportedError");
}

#[test]
fn inline_styles_keep_only_what_is_understood() {
    let p = Hands::on(
        "<title>-</title><p id=p style='color:red;nonsense:1'></p><script>const s=p.style,log=[];s.color='notacolor';log.push(s.color);\
         s.width='10px';s.width='banana';log.push(s.width,'fooBar' in s,'backgroundColor' in s,s.length);s.setProperty('--x','any thing');log.push(s.getPropertyValue('--x'));\
         s.height='var(--h)';log.push(s.height);s.cssText='margin:1px;bogus:2;top:sideways';log.push(s.cssText);s.margin='';log.push(p.getAttribute('style'),s.fooBar);\
         document.title=log.join('|')</script>",
    );
    assert_eq!(p.page.dom.text_content(p.page.dom.find_tag("title").unwrap()), "red|10px|false|true|2|any thing|var(--h)|margin: 1px;||");
}

/// Run a page of checks, which gives what came out as its title, and compare it with what should.
fn page_says(html: &str, want: &str) {
    let mut p = Hands::on(html);
    let title = |p: &Hands| p.page.dom.text_content(p.page.dom.find_tag("title").unwrap());
    let start = std::time::Instant::now();
    while title(&p) == "-" && start.elapsed().as_secs() < 30 {
        p.page.pump(&mut p.net, &mut p.fonts, 0.0, 800.0, 600.0);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let got = title(&p);
    for (got, want) in got.lines().zip(want.lines()) {
        assert_eq!(got, want);
    }
    assert_eq!(got.lines().count(), want.lines().count());
}

#[test]
fn streams_and_text_and_media_do_as_the_page_says() {
    page_says(include_str!("testpages/streams.html"), include_str!("testpages/streams.txt"));
}

#[test]
fn workers_do_as_the_page_says() {
    page_says(include_str!("testpages/workers.html"), include_str!("testpages/workers.txt"));
}

#[test]
fn a_script_put_into_the_page_runs_before_what_put_it_there_goes_on() {
    let p = Hands::on(
        "<title>-</title><body><script>const log=[];window.onerror=(m,u,l,c,e)=>{log.push(e.name,m.startsWith('Uncaught'));return true};\
         const put=(t,to)=>{const s=(to||document).createElement('script');s.textContent=t;(to||document).body.append(s);return s};\
         put('log.push(1,document.currentScript!==null)');log.push(2);put('throw new TypeError(\"x\")');put('var a b');log.push(3);\
         const late=document.createElement('script');document.body.append(late);log.push(4);late.textContent='log.push(5)';log.push(6);late.textContent='log.push(0)';\
         const text=document.createElement('script');document.body.append(text);text.append('log.push(7)');log.push(8);\
         const two=document.createDocumentFragment();for(const n of [9,10]){const s=document.createElement('script');s.textContent='log.push('+n+',document.querySelectorAll(\".t\").length)';s.className='t';two.append(s)}document.body.append(two);\
         const data=document.createElement('script');data.type='application/json';data.textContent='log.push(0)';document.body.append(data);\
         const away=document.createElement('div');away.innerHTML='<script>log.push(0)<\\/script>';document.body.append(away);\
         const f=document.createElement('iframe');document.body.append(f);const w=f.contentWindow;w.onerror=(m,u,l,c,e)=>{log.push('frame',e instanceof w.Error);return true};put('null.x',w.document);log.push(11);\
         document.title=log.join(' ')</script>",
    );
    assert_eq!(
        p.page.dom.text_content(p.page.dom.find_tag("title").unwrap()),
        "1 true 2 TypeError true SyntaxError true 3 4 5 6 7 8 9 2 10 2 frame true 11"
    );
}

/// The answers are Chrome's.
#[test]
fn drawing_properties_do_as_the_page_says() {
    page_says(include_str!("testpages/svgprops.html"), include_str!("testpages/svgprops.txt"));
}

/// So are these: what ordinary properties come to.
#[test]
fn properties_come_to_what_the_page_says() {
    page_says(include_str!("testpages/cssprops.html"), include_str!("testpages/cssprops.txt"));
}

#[test]
fn text_is_set_as_the_page_wants_it() {
    let mut p = Hands::on("<script>R = (i) => document.getElementById(i).getBoundingClientRect()</script><style>body{margin:0} pre{font:16px monospace;margin:0} div{width:200px;font-size:16px} #j{text-align:justify} #l{text-align-last:justify} #r{text-align-last:right} #s{white-space:break-spaces;width:60px} #w{white-space:pre-wrap;width:60px}</style>\
        <pre>aaaa<i id=a>b</i></pre><pre style='tab-size:4'>a\t<i id=b>b</i></pre><pre style='tab-size:50px'>a\t<i id=c>b</i></pre><pre>aaaaaaaa<i id=d>b</i></pre><pre>abc\t<i id=e>b</i></pre>\
        <div id=j><i id=j1>The</i> quick brown fox jumps over the lazy <i id=j2>dog</i></div><div id=l><i>a</i> <i>b</i> <i id=l1>c</i></div><div id=r><i id=r1>a b</i></div>\
        <div id=s>a                                   b</div><div id=w>a                                   b</div>\
        <div id=h1 style='width:10px'>a&shy;b</div><div id=h2 style='width:10px;hyphens:none'>a&shy;b</div>\
        <div style='width:auto'><span id=w1 style='word-spacing:30px'>a b c</span><br><span id=w2>a b c</span></div>");
    let mut of = |js: &str| p.eval(js);
    // Tabs go to stops so many spaces apart, or so many pixels.
    assert_eq!(of("[R('a').left === R('b').left, R('c').left, R('d').left === R('e').left]"), "true,50,true");
    // Lines that are not the last fill the room there is, and the last one if it is to.
    assert_eq!(of("[R('j').height > R('l').height, Math.round(R('l1').right), Math.round(R('r1').right), R('j1').left]"), "true,200,200,0");
    // White space that takes room makes more lines; that which hangs does not.
    assert_eq!(of("[R('s').height > R('w').height, R('h1').height === 2 * R('h2').height]"), "true,true");
    assert_eq!(of("Math.round(R('w1').width - R('w2').width)"), "60");
}

#[test]
fn sizes_may_be_chosen_from_several() {
    let mut p = Hands::on("<script>0</script><style>p{margin:0}</style><div style='width:300px'><p style='width:min(100%, 600px)'></p><p style='width:min(100%, 200px)'></p><p style='width:max(50%, 200px)'></p><p style='width:clamp(100px, 50%, 120px)'></p><p style='width:min(50% + 20px, 40%)'></p><p style='width:calc(10px + 2 * min(10%, 50px) - max(1%, 2px))'></p><p style='width:min(10em, 50px)'></p></div><i id=m style='max-width:min(50%, 100px);top:calc(1px + 2 * min(5%, 3px))'></i>");
    assert_eq!(p.eval("[...document.querySelectorAll('p')].map((p) => p.getBoundingClientRect().width).join()"), "300,200,200,120,120,67,50");
    assert_eq!(p.eval("getComputedStyle(document.getElementById('m')).maxWidth"), "min(50%, 100px)");
}

#[test]
fn a_box_is_made_larger_by_its_corner() {
    let mut p = Hands::on("<script>S = (i) => { const s = getComputedStyle(document.getElementById(i)); return s.width + ' ' + s.height }</script><style>body{margin:0}</style><div id=a style='width:100px;height:100px;overflow:auto;resize:both;color:red'></div><div id=b style='width:100px;height:100px;overflow:auto;resize:horizontal;padding:5px;box-sizing:border-box'></div><div id=c style='width:100px;height:100px;resize:both'></div>");
    for (id, at, want) in [("a", 95.0, "150px 130px"), ("b", 225.0, "150px 100px"), ("c", 325.0, "100px 100px")] {
        let shape = p.page.pointer_move(&mut p.net, &mut p.fonts, 95.0, at).1;
        assert_eq!(shape == crate::css::Cursor::NwseResize, id != "c");
        p.page.pointer_down(&mut p.net, &mut p.fonts, 95.0, at, 1);
        p.page.pointer_move(&mut p.net, &mut p.fonts, 120.0, at + 10.0);
        p.page.pointer_move(&mut p.net, &mut p.fonts, 145.0, at + 30.0);
        p.page.pointer_up(&mut p.net, &mut p.fonts, 145.0, at + 30.0, 1);
        assert_eq!(p.eval(&format!("S('{id}')")), want, "{id}");
    }
    assert_eq!(p.eval("document.getElementById('a').style.color"), "red");
}

#[test]
fn a_box_may_be_as_large_as_if_it_were_empty() {
    let mut p = Hands::on("<script>R = (i) => document.getElementById(i).getBoundingClientRect()</script><style>div{float:left;clear:left} b{display:block;width:50px;height:30px}</style><div id=a style='contain:size'><b></b></div><div id=b style='contain:strict;contain-intrinsic-size:20px 10px'><b></b></div><div id=c style='contain:inline-size'><b></b></div><div id=d style='content-visibility:hidden'><b></b></div>\
        <section id=e style='clear:left;contain:layout'><b style='float:left'></b></section><section id=f style='clear:left'><b style='float:left'></b></section>");
    assert_eq!(p.eval("['a', 'b', 'c', 'd'].map((i) => R(i).width + 'x' + R(i).height).join(' ')"), "0x0 20x10 0x30 0x0");
    assert_eq!(p.eval("['e', 'f'].map((i) => R(i).height).join()"), "30,0");
}

/// And what some hundreds of pieces of JavaScript come to, right and wrong ones.
#[test]
fn the_language_comes_to_what_the_page_says() {
    page_says(include_str!("testpages/language.html"), include_str!("testpages/language.txt"));
}

#[test]
fn databases_do_as_the_page_says() {
    page_says(include_str!("testpages/idb.html"), include_str!("testpages/idb.txt"));
}

/// For a profiler: `cargo test boots -- --ignored`.
#[test]
#[ignore]
fn boots() {
    let t = std::time::Instant::now();
    for _ in 0..100 {
        let (mut net, mut fonts, mut dom) = (crate::net::Net::default(), crate::font::Fonts::new(), Dom::new());
        let mut js = crate::js::Js::new();
        js.enter(&mut dom, &mut net, &mut fonts, &url::Url::parse("http://site.example/").unwrap(), (800.0, 600.0), |js| js.boot());
    }
    println!("{:.1} ms each", t.elapsed().as_secs_f64() * 10.0);
}

#[test]
fn computed_styles_tell_all() {
    let mut p = Hands::on("<!DOCTYPE html><style>:root{--Gap: 12px ;--c:#fff}\
        #a{padding:1px 2px 3px 4px;margin:10px auto;width:200px;height:20px;box-sizing:border-box;border:2px solid red;border-radius:4px 8px;box-shadow:1px 2px 3px rgba(0,0,0,.5);transform:translateX(50%)}\
        #b{display:grid;width:420px;grid-template-columns:1fr 2fr 100px;gap:10px;grid-template-areas:\"h h h\" \"a b c\"}\
        #c{grid-column:1 / span 2;flex:1 0 auto;font:italic 700 16px/2 Arial,\"Segoe UI\"}\
        #a::before{content:\"hi\";color:lime}\
        #d{background:linear-gradient(to right,red 10%,blue),url(x.png) no-repeat 10px 50%/cover;filter:blur(2px) opacity(.5);mix-blend-mode:color-dodge;translate:10px;list-style:square inside}</style>\
        <div id=a></div><div id=b><i id=c>c</i></div><div id=d>d</div><script>1</script>");
    let mut of = |id: &str, prop: &str| p.eval(&format!("getComputedStyle(document.getElementById('{id}')).getPropertyValue('{prop}')"));
    for (id, prop, want) in [
        ("a", "padding", "1px 2px 3px 4px"),
        ("a", "margin", "10px 292px"),
        ("a", "border", "2px solid rgb(255, 0, 0)"),
        ("a", "border-radius", "4px 8px"),
        ("a", "box-shadow", "rgba(0, 0, 0, 0.5) 1px 2px 3px 0px"),
        ("a", "transform", "matrix(1, 0, 0, 1, 100, 0)"),
        ("a", "transform-origin", "100px 10px"),
        ("a", "--Gap", "12px"),
        ("a", "--gap", ""),
        ("a", "outline-style", "none"),
        ("b", "grid-template-columns", "100px 200px 100px"),
        ("b", "grid-template-areas", "\"h h h\" \"a b c\""),
        ("b", "gap", "10px"),
        ("c", "display", "block"),
        ("c", "grid-column", "1 / span 2"),
        ("c", "grid-area", "auto / 1 / auto / span 2"),
        ("c", "flex", "1 0 auto"),
        ("c", "font", "italic 700 16px / 32px Arial, \"Segoe UI\""),
        ("d", "background-image", "linear-gradient(to right, rgb(255, 0, 0) 10%, rgb(0, 0, 255)), url(\"http://site.example/dir/x.png\")"),
        ("d", "background-size", "auto, cover"),
        ("d", "filter", "blur(2px) opacity(0.5)"),
        ("d", "mix-blend-mode", "color-dodge"),
        ("d", "translate", "10px"),
        ("d", "list-style", "inside none square"),
    ] {
        assert_eq!(of(id, prop), want, "{prop} of {id}");
    }
    let more = p.eval("(() => { const b = getComputedStyle(document.getElementById('a'), '::before'), n = getComputedStyle(document.getElementById('a'), '::after'), c = getComputedStyle(document.body);\
        return [b.content, b.color, n.content, c.length > 100, [...c].includes('display'), 'gridGap' in c, c.nonsense, [...document.styleSheets].map((s) => [...s.cssRules].length)].join('|'); })()");
    assert_eq!(more, "\"hi\"|rgb(0, 255, 0)|none|true|true|true||6");
}

#[test]
fn a_style_block_keeps_shorthands_and_longhands_in_step() {
    // CSSOM, 6.6 and 6.7: a block of declarations as scripts see it.
    let mut p = Hands::on("<!DOCTYPE html><div id=a style='color: red; COLOR: /* no */ blue /* yes */ ; nonsense: 1; margin: var(--m); margin-top: 1px; background: url(\"a;b:c.png\")'></div>\
        <div id=b></div><div id=g style='display:grid;width:300px;grid-template-rows:100%'><p style='height:20px;margin:0'></p><p style='height:20px;margin:0'></p></div><script>var a = document.getElementById('a').style, b = document.getElementById('b').style;</script>");
    // Later declarations take the place of earlier ones, comments around a value go, and what is not understood is not there.
    assert_eq!(p.eval("a.cssText"), "color: blue; margin-right: ; margin-bottom: ; margin-left: ; margin-top: 1px; background: url(\"a;b:c.png\");");
    assert_eq!(p.eval("[a.color, a.marginTop, a.marginLeft, a.margin, a.length, a.item(1)].join('|')"), "blue|1px|||6|margin-right");
    // A shorthand answers for its longhands, and comes apart when one of them is changed.
    assert_eq!(p.eval("(() => { b.flex = '2 3'; return [b.flexGrow, b.flexShrink, b.flexBasis, b.length, b.item(2), b.cssText].join('|'); })()"), "2|3|0%|3|flex-basis|flex: 2 3 0%;");
    assert_eq!(p.eval("(() => { b.flexShrink = ''; return [b.flex, b.flexGrow, b.length, b.cssText].join('|'); })()"), "|2|2|flex-grow: 2; flex-basis: 0%;");
    assert_eq!(p.eval("(() => { b.flexShrink = '4'; b.marginTop = b.marginBottom = '1px'; b.marginLeft = b.marginRight = 'auto'; return [b.flex, b.margin, b.padding].join('|'); })()"), "2 4 0%|1px auto|");
    assert_eq!(p.eval("(() => { b.cssText = ''; b.flexFlow = 'wrap column'; b.flexDirection = 'row'; return b.cssText; })()"), "flex-wrap: wrap; flex-direction: row;");
    assert_eq!(p.eval("b.flexFlow"), "wrap");
    assert_eq!(p.eval("(() => { b.cssText = 'margin-top: 1px !important; margin: 2px; padding: 1px 2px; padding: 3px'; return [b.marginTop, b.marginLeft, b.paddingLeft, b.getPropertyPriority('margin-top'), b.removeProperty('padding-top'), b.length].join('|'); })()"), "1px|2px|3px|important|3px|7");
    assert_eq!(p.eval("(() => { b.cssText = 'grid-area: a / 2'; b.gridRow = '3'; return [b.gridRowStart, b.gridColumnStart, b.gridColumnEnd, b.gridArea].join('|'); })()"), "3|2|auto|3 / 2");
    assert_eq!(p.eval("(() => { b.cssText = 'margin: 1px !important'; b.setProperty('margin-left', '2px'); return [b.marginLeft, b.marginRight, b.getPropertyPriority('margin-right'), b.getPropertyPriority('margin-left')].join('|'); })()"), "2px|1px|important|");
    // What comes out of the styles: the shortest way of saying a line, and rows that are a share of a height not set.
    assert_eq!(p.eval("(() => { b.cssText = 'grid-row: span a / span 2 b; grid-auto-flow: row dense; flex: calc(-1) 1 calc(1px - 1em)'; var c = getComputedStyle(document.getElementById('b')); return [c.gridRow, c.gridAutoFlow, c.flex].join('|'); })()"), "span a / span 2 b|dense|0 1 0px");
    assert_eq!(p.eval("(() => { var g = getComputedStyle(document.getElementById('g')); return [g.gridTemplateRows, g.gridTemplate, g.height].join('|'); })()"), "40px 20px|100% / 300px|40px");
}

#[test]
fn form_controls_look_and_work_as_expected() {
    let mut p = Hands::on("<!DOCTYPE html><style>body{margin:0}*{vertical-align:top}#i{display:block;height:60px;border:0;padding:0}.c{appearance:none;width:20px;height:20px;margin:0}.c::before{content:'';display:block;width:7px;height:7px}</style>\
        <input id=i value=abc><input type=range id=r><input type=color id=c value='#ff8800'><input type=checkbox class=c id=k><select id=s><option>One</select><input type=button id=b><pre id=log></pre>\
        <script>for (const t of ['input', 'change']) document.getElementById('r').addEventListener(t, (e) => { document.getElementById('log').textContent += t + e.target.value + ' '; });\
        document.getElementById('b').value = 'Press';</script>");
    let boxed = |p: &mut Hands, id: &str| {
        p.middle(id);
        crate::layout::box_of(p.page.root.as_ref().unwrap(), p.id(id)).unwrap().clone()
    };
    // The line of a tall field stands in its middle.
    let line = &boxed(&mut p, "i").lines[0];
    assert!((line.y + line.h / 2.0 - 30.0).abs() < 1.5, "{} {}", line.y, line.h);
    // A bare checkbox is a box like any other; a list has an arrow.
    assert!(!boxed(&mut p, "k").children.is_empty());
    assert!(boxed(&mut p, "s").arrow);
    assert_eq!(p.eval("document.getElementById('b').getAttribute('value') + (document.getElementById('b').offsetWidth > 30)"), "Presstrue");
    // A slider follows the pointer and says so.
    let r = boxed(&mut p, "r");
    let y = r.y + r.h / 2.0;
    p.page.pointer_down(&mut p.net, &mut p.fonts, r.x + 1.0, y, 1);
    p.page.pointer_move(&mut p.net, &mut p.fonts, r.x + r.w - 1.0, y);
    p.page.pointer_up(&mut p.net, &mut p.fonts, r.x + r.w - 1.0, y, 1);
    assert_eq!(p.text("log"), "input0 input100 change100 ");
}

#[test]
fn has_keeps_up_with_changes() {
    let mut p = Hands::on("<!DOCTYPE html><style>#a:has(.x) i{color:rgb(1,1,1)} body:has(#m[open]) #o{color:rgb(2,2,2)} .s:has(+ .t){color:rgb(3,3,3)} #e:not(:has(b)){color:rgb(4,4,4)}\
        #l::before{content:attr(data-l)} #k:has(> u:last-child) em{color:rgb(5,5,5)}</style>\
        <div id=a><p id=p></p><i id=i>i</i></div><div id=m></div><div id=o>o</div><div id=s class=s>s</div><div id=t>t</div><div id=e><span id=w></span></div><span id=l data-l=ab></span><div id=k><u>u</u><em id=em>e</em></div><script>1</script>");
    let mut look = |js: &str| {
        p.eval(&format!("(() => {{ const $ = (i) => document.getElementById(i), c = (i) => getComputedStyle($(i)).color.replace(/^rgb\\((\\d+),.*/, '$1'); {js}; return ['i', 'o', 's', 'e', 'em'].map(c).join(' ') + ' ' + $('l').offsetWidth; }})()"))
    };
    let first = look("");
    let (colors, width) = first.rsplit_once(' ').unwrap();
    let width: f32 = width.parse().unwrap();
    assert_eq!(colors, "0 0 0 4 0");
    for (js, want) in [
        ("$('p').innerHTML = '<b><q class=x></q></b>'", "1 0 0 4 0"),
        ("$('p').firstChild.remove()", "0 0 0 4 0"),
        ("$('p').className = 'x'", "1 0 0 4 0"),
        ("$('p').className = 'y'", "0 0 0 4 0"),
        ("$('m').setAttribute('open', '')", "0 2 0 4 0"),
        ("$('m').removeAttribute('open')", "0 0 0 4 0"),
        ("$('t').className = 't'", "0 0 3 4 0"),
        ("$('o').after($('t'))", "0 0 0 4 0"),
        ("$('s').after($('t'))", "0 0 3 4 0"),
        ("$('w').append(document.createElement('b'))", "0 0 3 0 0"),
        ("$('w').textContent = ''", "0 0 3 4 0"),
        ("$('k').append($('k').firstChild)", "0 0 3 4 5"),
        ("$('k').append('text', document.createElement('s'))", "0 0 3 4 0"),
    ] {
        assert_eq!(look(js).rsplit_once(' ').unwrap().0, want, "after {js}");
    }
    // An attribute that a value is taken from still counts; one that nothing mentions does not.
    assert_eq!(look("$('l').dataset.other = 'long text'").rsplit_once(' ').unwrap().1.parse::<f32>().unwrap(), width);
    assert!(look("$('l').dataset.l = 'abababababab'").rsplit_once(' ').unwrap().1.parse::<f32>().unwrap() > width * 3.0);
    assert_eq!(p.eval("[btoa('hi\\xff'), atob(' aGn/ '), (() => { try { atob('a'); } catch (e) { return e.name; } })(), (() => { try { btoa('\\u0100'); } catch (e) { return e.name; } })()].join()"), "aGn/,hi\u{ff},InvalidCharacterError,InvalidCharacterError");
}

/// All the text of a box in the order it is read, each marker in brackets before its item's.
fn told(b: &LBox, out: &mut String) {
    if let Some(m) = &b.marker {
        out.push_str(&format!("[{m}]"));
    }
    for l in &b.lines {
        for f in &l.frags {
            match &f.kind {
                FragKind::Text { text, .. } => out.push_str(text),
                FragKind::Atomic(a) => told(a, out),
                _ => {}
            }
        }
    }
    for c in &b.children {
        out.push(' ');
        told(c, out);
    }
}

/// The lines of a page set in letters that are half as wide as they are high, 20 pixels, in boxes 80 wide.
#[test]
fn lines_end_within_words_as_in_other_browsers() {
    fn rows(b: &LBox, out: &mut Vec<String>) {
        for l in &b.lines {
            let mut s = String::new();
            for f in &l.frags {
                match &f.kind {
                    FragKind::Text { text, .. } => s.push_str(text),
                    FragKind::Atomic(a) if a.lines.is_empty() => s.push('#'),
                    FragKind::Atomic(a) => rows(a, out),
                    _ => {}
                }
            }
            out.push(s.trim().replace('\u{AD}', "~"));
        }
        b.children.iter().for_each(|c| rows(c, out));
    }
    let lines = |style: &str, html: &str| {
        let page = load(&format!("<style>@font-face {{ font-family: even; src: url({}) }} p {{ font: 20px/24px even; width: 80px; {style} }}</style><p>{html}</p>", crate::fontkit::even()));
        let mut out = Vec::new();
        rows(page.root.as_ref().unwrap(), &mut out);
        out.join("|")
    };
    // What each says was compared with Chrome, with a font of the same kind.
    for (style, html, want) in [
        ("width: 70px", "one <b style='font-weight: 400'>two</b>, three", "one|two,|three"),
        ("", "aa <b style='font-weight: 400'>bbbb</b>ccc dd", "aa|bbbbccc|dd"),
        ("", "well-known fact", "well-|known|fact"),
        ("", "aa <span style='white-space: nowrap'>bb cc dd</span> ee", "aa|bb cc dd|ee"),
        ("white-space: nowrap", "aaaa bbbb-cccc", "aaaa bbbb-cccc"),
        ("white-space: pre-wrap", "aaa  bbbb-cccc", "aaa|bbbb-|cccc"),
        ("overflow-wrap: anywhere", "ab abcdefghijkl m", "ab|abcdefgh|ijkl m"),
        ("word-wrap: break-word", "abcdefghijkl", "abcdefgh|ijkl"),
        ("word-break: break-word", "abcdefghijkl", "abcdefgh|ijkl"),
        ("word-break: break-all", "ab abcdefghijkl", "ab abcde|fghijkl"),
        ("", "abcdefghijkl m", "abcdefghijkl|m"),
        ("", "abcdef<wbr>ghi", "abcdef|ghi"),
        ("", "<nobr>abcdef<wbr>ghi</nobr>", "abcdef|ghi"),
        ("", "aaaa&shy;bbbb&shy;cc", "aaaa~|bbbb~cc"),
        ("", "aa&shy;bb", "aa~bb"),
        ("", "aa <span style='padding: 0 10px'>bbbb</span>", "aa|bbbb"),
        ("", "aaaaaa <img style='width: 20px; height: 10px'>, b", "aaaaaa|#, b"),
        ("", "aaaa(<b style='font-weight: 400'>bbbb</b>)", "aaaa(bbbb)"),
        ("width: min-content", "well-known", "well-|known"),
        ("width: min-content; overflow-wrap: anywhere", "ab", "a|b"),
        ("width: min-content; overflow-wrap: break-word", "ab", "ab"),
        ("width: min-content", "a <span style='white-space: nowrap'>b c</span>-d", "a|b c-|d"),
    ] {
        assert_eq!(lines(style, html), want, "{style} {html}");
    }
}

/// Letters are 10 wide and lines 20 high here.
#[test]
fn boxes_out_of_the_flow_start_where_they_would_have_stood() {
    let at = |style: &str, html: &str| {
        let page = load(&format!("<style>@font-face {{ font-family: even; src: url({}) }} body {{ margin: 0 }} main {{ display: block; position: relative; width: 100px; font: 20px/20px even; {style} }} i {{ font-style: normal; position: absolute }}</style><main>{html}</main>", crate::fontkit::even()));
        let b = find(page.root.as_ref().unwrap(), &page.dom, "x").unwrap();
        (b.x, b.y, b.w)
    };
    // As in Chrome. What would have been a block is below the line, unless nothing is before it.
    for (style, html, want) in [
        ("", "aa<i id=x>x</i>", (20.0, 0.0, 10.0)),
        ("", "aa<i id=x style='display: block'>x</i>", (0.0, 20.0, 10.0)),
        ("", "aa<i id=x style='display: block'>x</i>bb", (0.0, 20.0, 10.0)),
        ("", "<i id=x style='display: block'>x</i>aa", (0.0, 0.0, 10.0)),
        ("text-align: right", "aa bb<i id=x>x</i>", (100.0, 0.0, 10.0)),
        ("text-align: right", "aa<i id=x>x</i> bb", (70.0, 0.0, 10.0)),
        ("text-align: center", "aa bb<i id=x>x</i> <br>cc", (75.0, 0.0, 10.0)),
        ("text-align: center", "<i id=x>x</i>", (50.0, 0.0, 10.0)),
        ("text-align: right", "<i id=x>x</i>", (100.0, 0.0, 10.0)),
        ("direction: rtl", "aa<i id=x>x</i>", (70.0, 0.0, 10.0)),
        ("text-indent: 10px", "<i id=x>x</i>", (10.0, 0.0, 20.0)),
    ] {
        let (x, y, w) = at(style, html);
        // Its text is indented too, which is in its width.
        assert_eq!((x, y, w), want, "{style} {html}");
    }
}

#[test]
fn overflow_on_the_body_is_about_the_window() {
    for (css, cut) in [("body { overflow: hidden }", false), ("html { overflow: hidden }", false), ("html, body { overflow: hidden }", true)] {
        let page = load(&format!("<style>html, body {{ height: 10px }} {css}</style><body id=b><p>text"));
        let b = find(page.root.as_ref().unwrap(), &page.dom, "b").unwrap();
        assert_eq!(b.style.overflow != css::Overflow::Visible, cut, "{css}");
    }
}

/// A closed list is as wide as the widest of what is in it, with room for its arrow.
#[test]
fn a_list_has_room_for_each_of_its_options() {
    let page = load(&format!("<style>@font-face {{ font-family: even; src: url({}) }} select {{ font: 20px/60px even }}</style><select id=a><option>i<option>four</select><select id=b><option label=label>i</select><select id=c style='appearance: none'><option>i</select><select id=d style='width: 50px'><option>four</select><select id=e><optgroup label=group><option>i</optgroup></select>", crate::fontkit::even()));
    let wide = |id| {
        let b = find(page.root.as_ref().unwrap(), &page.dom, id).unwrap();
        (b.w + b.p[1] + b.p[3] + b.b[1] + b.b[3], b.h)
    };
    assert_eq!(["a", "b", "c", "d", "e"].map(wide), [(62.0, 20.0), (72.0, 20.0), (12.0, 20.0), (50.0, 20.0), (72.0, 20.0)]);
}

/// A word that is broken over two lines is still one word to who looks for it, or copies it.
#[test]
fn a_word_on_two_lines_is_one() {
    let (mut fonts, mut net) = (Fonts::new(), Net::default());
    let mut page = Page::from_html(&Url::parse("about:blank").unwrap(), "<p style='width: 1px'>well-known hy&shy;phen</p>", &mut net, &mut fonts, 800.0, 600.0);
    let root = page.root.as_ref().unwrap();
    assert!(root.h > 50.0);
    assert_eq!((page.seek(&mut net, &mut fonts, "well-known", 0).1, page.seek(&mut net, &mut fonts, "hyphen", 0).1), (1, 1));
    page.pick_all(&mut net, &mut fonts);
    assert_eq!(page.picked_text(&mut net, &mut fonts), "well-known hy\u{AD}phen");
}

fn tell(html: &str) -> String {
    let page = load(html);
    let mut s = String::new();
    told(page.root.as_ref().unwrap(), &mut s);
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn counters_count() {
    // A counter starts again at each reset, and one inside another is a counter of its own.
    assert_eq!(
        tell("<style>body { counter-reset: h } h2 { counter-reset: s; counter-increment: h } h2::before { content: counter(h) '. ' } \
              p::before { counter-increment: s; content: counter(h) '.' counter(s, lower-alpha) ' ' }</style>\
              <h2>A</h2><p>x</p><p>y</p><h2>B</h2><p>z</p>"),
        "1. A 1.a x 1.b y 2. B 2.a z"
    );
    assert_eq!(
        tell("<style>div { counter-reset: n } b { display: block } b::before { counter-increment: n; content: counters(n, '.') ' ' }</style>\
              <div><b>a</b><b>b<div><b>c</b><b>d</b></div></b><b>e</b></div>"),
        "1 a 2 b 2.1 c 2.2 d 3 e"
    );
    // What is not shown does not count; a counter never reset starts where it is first used.
    assert_eq!(
        tell("<style>i { counter-increment: k 2 } i::after { content: counter(k, upper-roman) } .off { display: none } u { counter-set: k 10 }</style>\
              <p><i>a</i><i class=off>b</i><i>c</i><u></u><i>d</i></p>"),
        "aIIcIVdXII"
    );
    assert_eq!(tell("<p><q>one <q>two</q></q></p>"), "\u{201C}one \u{2018}two\u{2019}\u{201D}");
    assert_eq!(tell("<style>s::before { content: open-quote } s::after { content: close-quote }</style><s>one <s>two</s></s>"), "\u{201C}one \u{2018}two\u{2019}\u{201D}");
    // The page's own marks, by depth; the last pair goes on for deeper ones, and a mark may be left out.
    assert_eq!(tell("<style>p { quotes: '<' '>' '(' ')' }</style><p><q>a <q>b <q>c</q></q></q></p>"), "<a (b (c))>");
    assert_eq!(tell("<style>q { quotes: none }</style><p><q>a</q></p>"), "a");
    assert_eq!(tell("<style>i::before { content: no-open-quote } i::after { content: no-close-quote }</style><p><i>a <q>b</q></i> <q>c</q></p>"), "a \u{2018}b\u{2019} \u{201C}c\u{201D}");
    let page = load("<style>p { quotes: '<<' '>>' }</style><p>");
    let st = page.styles.as_ref().unwrap().styles[page.dom.find_tag("p").unwrap()].clone().unwrap();
    assert_eq!(crate::computed::value(&st, "quotes", &mut || None).as_deref(), Some("\"<<\" \">>\""));
    let page = load("<p id=p style='counter-reset: a b 3; counter-increment: a'>");
    let p = page.dom.find_tag("p").unwrap();
    let st = page.styles.as_ref().unwrap().styles[p].clone().unwrap();
    let value = |prop: &str| crate::computed::value(&st, prop, &mut || None);
    assert_eq!(value("counter-reset").as_deref(), Some("a 0 b 3"));
    assert_eq!(value("counter-increment").as_deref(), Some("a 1"));
    assert_eq!(value("counter-set").as_deref(), Some("none"));
}

#[test]
fn lists_number_their_items() {
    assert_eq!(tell("<ol><li>a<li>b<ol type=a><li>c</ol><li>d</ol>"), "[1.]a [2.] b [a.]c [3.]d");
    assert_eq!(tell("<ol start=5><li>a<li value=9>b<li>c</ol>"), "[5.]a [9.]b [10.]c");
    assert_eq!(tell("<ol reversed><li>a<li>b<li>c</ol>"), "[3.]a [2.]b [1.]c");
    assert_eq!(tell("<ol style='list-style-type: lower-greek'><li>a<li>b</ol>"), "[α.]a [β.]b");
    assert_eq!(tell("<ol style='list-style-type: decimal-leading-zero'><li>a</ol>"), "[01.]a");
    // The list's counter has a name, and other elements may be items.
    assert_eq!(
        tell("<style>div { display: list-item; list-style-type: decimal } li::after { content: ' is ' counter(list-item) }</style>\
              <ol style='counter-reset: list-item 6'><li>a</li><div>b</div><li style='counter-increment: list-item 10'>c</ol>"),
        "[7.]a is 7 [8.]b [18.]c is 18"
    );
}

#[test]
fn markers_and_placeholders_have_styles() {
    let page = load(
        "<style>li::marker { color: #f00; font-size: 40px } #b::marker { content: '>' } input::placeholder { color: #00f } </style>\
         <ul><li id=a>a<li id=b>b</ul><input id=i placeholder=hint><input id=j placeholder=hint class=plain><textarea id=t placeholder=more></textarea>",
    );
    let root = page.root.as_ref().unwrap();
    let a = find(root, &page.dom, "a").unwrap();
    let ms = a.marker_style.as_ref().unwrap();
    assert_eq!((ms.color, ms.font_size), (Color::rgb(255, 0, 0), 40.0));
    assert_eq!(a.style.color, Color::rgb(0, 0, 0));
    assert_eq!(find(root, &page.dom, "b").unwrap().marker.as_deref(), Some(">"));
    let hint = |id: &str| {
        let b = find(root, &page.dom, id).unwrap();
        let mut s = String::new();
        told(b, &mut s);
        let mut color = None;
        fn first(b: &LBox, color: &mut Option<Color>) {
            for l in &b.lines {
                for f in &l.frags {
                    if matches!(f.kind, FragKind::Text { .. }) {
                        color.get_or_insert(f.style.color);
                    }
                }
            }
            b.children.iter().for_each(|c| first(c, color));
        }
        first(b, &mut color);
        (s, color.unwrap())
    };
    assert_eq!(hint("i"), ("hint".to_string(), Color::rgb(0, 0, 255)));
    assert_eq!(hint("t"), ("more".to_string(), Color::rgb(117, 117, 117)));
}

#[test]
fn event_streams_are_heard_as_they_come() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let streams = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let streams = streams.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 8192];
                let n = stream.read(&mut buf).unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]).to_string();
                let pause = || std::thread::sleep(std::time::Duration::from_millis(30));
                match head.split(' ').nth(1).unwrap_or("/") {
                    "/" => drop(stream.write_all(reply("200 OK", "Content-Type: text/html\r\n", "<!DOCTYPE html><title>-</title><script>var log=[];const say=x=>{log.push(x);document.title=log.join('|')}</script>").as_bytes())),
                    "/plain" => drop(stream.write_all(reply("200 OK", "Content-Type: text/plain\r\n", "data: x\n\n").as_bytes())),
                    // The first time in chunks, with a name, an identity and a line that ends in two ways, cut off in the middle of an event.
                    _ if streams.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 => {
                        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n");
                        for part in ["retry: 20\n\n: a comment\nid: 7\nevent: ti", "ck\ndata: one\r", "\ndata:two\n\ndata: lost", ""] {
                            let _ = write!(stream, "{:x}\r\n{part}\r\n", part.len());
                            let _ = stream.flush();
                            pause();
                        }
                    }
                    // Then plainly, with a letter that arrives in two pieces, and the stream left open.
                    _ => {
                        let last = head.lines().find_map(|l| l.strip_prefix("Last-Event-ID: ")).unwrap_or("-").to_string();
                        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\n\r\n");
                        let text = format!("data: again \u{e9} {last}\r\n\r\n").into_bytes();
                        let cut = text.iter().position(|&b| b == 0xC3).unwrap() + 1;
                        let _ = stream.write_all(&text[..cut]);
                        let _ = stream.flush();
                        pause();
                        let _ = stream.write_all(&text[cut..]);
                        std::thread::sleep(std::time::Duration::from_secs(3));
                    }
                }
            });
        }
    });
    let mut p = Hands::at(Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap());
    p.page.js_eval(
        "const es=new EventSource('/stream');say([es.readyState,es.withCredentials,EventSource.OPEN,new URL(es.url).pathname].join());es.onopen=()=>say('open'+es.readyState);\
         es.addEventListener('tick',e=>say('tick:'+e.data.replace('\\n','+')+':'+e.lastEventId));es.onerror=()=>say('error'+es.readyState);\
         es.onmessage=e=>{say(e.data+':'+e.lastEventId+':'+(e.origin===location.origin));es.close();say('state'+es.readyState);const no=new EventSource('/plain');no.onerror=()=>say('refused'+no.readyState)}",
        &mut p.net,
        &mut p.fonts,
    );
    let title = |p: &Hands| p.page.dom.text_content(p.page.dom.find_tag("title").unwrap());
    for _ in 0..600 {
        p.page.pump(&mut p.net, &mut p.fonts, 0.0, 800.0, 600.0);
        if title(&p).contains("refused") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(title(&p), "0,false,1,/stream|open1|tick:one+two:7|error0|open1|again \u{e9} 7:7:true|state2|refused2");
}

#[test]
fn media_rules_follow_the_window() {
    let mut p = Hands::on(
        "<!DOCTYPE html><title>-</title><style>#p { color: #00f } @media (max-width: 500px) { #p { color: #f00 } @media (min-height: 700px) { #p { width: 50px } } }\
         @media (min-width: 501px) { #p { width: 123px } @keyframes k { to { top: 0 } } } @media print { @keyframes never { to { top: 0 } } }</style>\
         <style media='(max-width: 450px)'>#q { color: #0f0 }</style><p id=p>x</p><p id=q>y</p>\
         <script>const m = matchMedia('(max-width: 500px)'), log = [m.matches]; m.addEventListener('change', (e) => { log.push(e.matches + '/' + m.matches + '/' + innerWidth); document.title = log.join(' '); });</script>",
    );
    let look = |p: &mut Hands, vw: f32, vh: f32| {
        p.page.pump(&mut p.net, &mut p.fonts, 0.0, vw, vh);
        p.page.layout(&mut p.net, &mut p.fonts, vw, vh);
        let b = find(p.page.root.as_ref().unwrap(), &p.page.dom, "p").unwrap();
        (b.style.color, b.w)
    };
    let q = |p: &Hands| find(p.page.root.as_ref().unwrap(), &p.page.dom, "q").unwrap().style.color;
    assert_eq!(look(&mut p, 800.0, 600.0), (Color::rgb(0, 0, 255), 123.0));
    assert_eq!(q(&p), Color::rgb(0, 0, 0));
    assert_eq!(look(&mut p, 400.0, 600.0), (Color::rgb(255, 0, 0), 384.0));
    assert_eq!(q(&p), Color::rgb(0, 255, 0));
    assert_eq!(look(&mut p, 400.0, 700.0), (Color::rgb(255, 0, 0), 50.0));
    assert_eq!(look(&mut p, 900.0, 700.0), (Color::rgb(0, 0, 255), 123.0));
    assert_eq!(p.page.dom.text_content(p.page.dom.find_tag("title").unwrap()), "false true/true/400 false/false/900");
    // What is not a style rule is settled when the sheet is read.
    let sheet = css::parse_stylesheet("@media print { @keyframes a { to { top: 0 } } p { top: 0 } } @media screen { @keyframes b { to { top: 0 } } }");
    assert_eq!(sheet.keyframes.iter().map(|k| k.0.as_str()).collect::<Vec<_>>(), ["b"]);
    assert_eq!((sheet.rules.len(), sheet.rules[0].media_holds()), (1, false));
}

#[test]
fn pictures_are_generated_content() {
    let page = load("<style>p::before { content: url(\"data:image/svg+xml,<svg xmlns='http://www.w3.org/2000/svg' width='40' height='30'></svg>\") 'x' }</style><p id=p>y</p>");
    fn pictures(b: &LBox, out: &mut Vec<(f32, f32)>) {
        if matches!(b.kind, crate::layout::Kind::Replaced(crate::layout::Replaced::Image(Some(_)))) {
            out.push((b.w, b.h));
        }
        for l in &b.lines {
            for f in &l.frags {
                if let FragKind::Atomic(a) = &f.kind {
                    pictures(a, out);
                }
            }
        }
        b.children.iter().for_each(|c| pictures(c, out));
    }
    let mut found = Vec::new();
    pictures(page.root.as_ref().unwrap(), &mut found);
    assert_eq!(found, [(40.0, 30.0)]);
    let mut s = String::new();
    told(page.root.as_ref().unwrap(), &mut s);
    assert_eq!(s.trim(), "xy");
    let st = page.styles.as_ref().unwrap().before.values().next().unwrap().clone();
    assert!(crate::computed::value(&st, "content", &mut || None).unwrap().starts_with("url(\"data:image/svg+xml,"));
}

#[test]
fn first_letters_and_first_lines_have_styles() {
    // Every piece of text with the size it is drawn at and its line, in order.
    fn pieces(b: &LBox, out: &mut Vec<(String, f32, i32)>) {
        for l in &b.lines {
            for f in &l.frags {
                match &f.kind {
                    FragKind::Text { text, .. } => out.push((text.trim().to_string(), f.style.font_size, f.y as i32)),
                    FragKind::Atomic(a) => pieces(a, out),
                    _ => {}
                }
            }
        }
        b.children.iter().for_each(|c| pieces(c, out));
    }
    let said = |html: &str| {
        let page = load(html);
        let mut out = Vec::new();
        pieces(page.root.as_ref().unwrap(), &mut out);
        out
    };
    // The letter takes the punctuation around it, and may be inside an element.
    let got = said("<style>body { margin: 0; font-size: 10px } p::first-letter { font-size: 30px; color: red }</style><p> <b>\u{201C}Once</b> upon</p>");
    assert_eq!(got.iter().map(|g| (g.0.as_str(), g.1)).collect::<Vec<_>>(), [("\u{201C}O", 30.0), ("nce", 10.0), ("upon", 10.0)]);
    // A letter that floats is a box of its own, with the lines beside it.
    let got = said("<style>body { margin: 0; font-size: 10px } p { margin: 0 } p::first-letter { float: left; font-size: 30px }</style><p>Drop</p>");
    assert!(got.contains(&("D".to_string(), 30.0, 0)) && got.iter().any(|g| g.0 == "rop" && g.1 == 10.0), "{got:?}");
    // Nothing but the first line is changed, and a word that does not fit it keeps its own size.
    let got = said("<style>body { margin: 0; font: 10px/20px monospace } div { width: 100px } div::first-line { font-size: 20px; color: red } i { font-size: 5px }</style>\
                    <div>aaaa <i>b</i> cccccc dd</div>");
    let lines: Vec<i32> = got.iter().map(|g| g.2).collect();
    assert!(lines.first() < lines.last(), "{got:?}");
    for g in &got {
        let want = match (g.0.as_str(), g.2 == lines[0]) {
            ("b", _) => 5.0,
            (_, true) => 20.0,
            (_, false) => 10.0,
        };
        assert_eq!(g.1, want, "{got:?}");
    }
    assert!(got.iter().any(|g| g.0.contains("cccccc") && g.2 > lines[0]), "{got:?}");
    // The first line of a block is the first line of the first block inside it.
    let got = said("<style>body { font-size: 10px } section::first-line { font-size: 20px }</style><section><p>one<br>two</p><p>three</p></section>");
    assert_eq!(got.iter().map(|g| (g.0.as_str(), g.1)).collect::<Vec<_>>(), [("one", 20.0), ("two", 10.0), ("three", 10.0)]);
}

#[test]
fn an_object_shows_its_document_or_else_what_is_inside_it() {
    // HTML, 4.8.7: what is inside is shown only where the address gives nothing that can be shown.
    fn answer(_: &str, path: &str) -> String {
        match path {
            "/" => reply("200 OK", "Content-Type: text/html\r\n", "<!DOCTYPE html><style>body { margin: 0 } object { display: block; width: 100px; height: 50px } p { margin: 0; height: 50px; background: #f00 }</style>\
                          <object data=/doc><p>x</p></object><object data=/none><p>x</p></object><a id=b href=/doc>b</a><a id=c href=/other>c</a>"),
            "/doc" => reply("200 OK", "Content-Type: text/html\r\n", "<!DOCTYPE html><body style='background:#0f0'>"),
            _ => reply("404 Not Found", "Content-Type: text/html\r\n", "<!DOCTYPE html><body style='background:#00f'>"),
        }
    }
    let at = talk(answer);
    let (mut net, mut fonts) = (Net::default(), Fonts::new());
    let mut page = Page::load(&at, &mut net, &mut fonts, 400.0, 300.0);
    page.layout(&mut net, &mut fonts, 400.0, 300.0);
    let mut c = crate::paint::Canvas::new(400, 300);
    page.paint(&mut c, &mut fonts, 0.0, 0.0);
    let px = |x: usize, y: usize| c.px[y * 400 + x] & 0xFF_FFFF;
    assert_eq!((px(80, 25), px(80, 75)), (0x00FF00, 0xFF0000));
    // A picture sent with word that it is not there is one for an <img>, but not for an <object>.
    fn pictures(_: &str, path: &str) -> String {
        let svg = "<svg xmlns='http://www.w3.org/2000/svg' width='100' height='50'><rect width='100' height='50' fill='#00f'/></svg>";
        match path {
            "/" => reply("200 OK", "Content-Type: text/html\r\n", "<!DOCTYPE html><style>body { margin: 0 } object, img { display: block; width: 100px; height: 50px } p { margin: 0; height: 50px; background: #f00 }</style>\
                          <object data=/there.svg><p>x</p></object><object data=/gone.svg><p>x</p></object><img src=/gone.svg>"),
            "/there.svg" => reply("200 OK", "Content-Type: image/svg+xml\r\n", svg),
            _ => reply("404 Not Found", "Content-Type: image/svg+xml\r\n", svg),
        }
    }
    let mut other = Page::load(&talk(pictures), &mut net, &mut fonts, 400.0, 300.0);
    other.layout(&mut net, &mut fonts, 400.0, 300.0);
    let mut c = crate::paint::Canvas::new(400, 300);
    other.paint(&mut c, &mut fonts, 0.0, 0.0);
    assert_eq!([25, 75, 125].map(|y: usize| c.px[y * 400 + 80] & 0xFF_FFFF), [0x0000FF, 0xFF0000, 0x0000FF]);
    // What a frame showed has been gone to.
    let page = Page::load(&at, &mut net, &mut fonts, 400.0, 300.0);
    let colour = |id: &str| {
        let n = page.dom.by_name(Dom::ROOT, id, false).unwrap();
        page.styles.as_ref().unwrap().styles[n].as_ref().unwrap().color
    };
    assert_eq!((colour("b"), colour("c")), (Color::rgb(0x55, 0x1A, 0x8B), Color::rgb(0, 0, 0xEE)));
}

#[test]
fn links_gone_to_are_visited() {
    fn answer(_: &str, path: &str) -> String {
        match path {
            "/" => reply("200 OK", "Content-Type: text/html\r\n", "<!DOCTYPE html><style>a:visited { background: #010203 } :link { background: #040506 }</style>\
                          <a id=b href=/b>b</a> <a id=c href='/c'>c</a> <a id=n>n</a><script>document.title = getComputedStyle(b).color + getComputedStyle(c).color + document.querySelectorAll(':visited').length + document.querySelectorAll(':any-link').length</script>"),
            _ => reply("200 OK", "Content-Type: text/html\r\n", "<!DOCTYPE html><p>here</p>"),
        }
    }
    let colours = |page: &Page| {
        ["b", "c", "n"].map(|id| {
            let n = page.dom.descendants(Dom::ROOT).into_iter().find(|&n| page.dom.element(n).is_some_and(|e| e.id.as_deref() == Some(id))).unwrap();
            let st = page.styles.as_ref().unwrap().styles[n].clone().unwrap();
            (st.color, st.background_color)
        })
    };
    let (blue, purple, black) = (Color::rgb(0, 0, 0xEE), Color::rgb(0x55, 0x1A, 0x8B), Color::rgb(0, 0, 0));
    let (seen, fresh) = (Color::rgb(1, 2, 3), Color::rgb(4, 5, 6));
    let one = talk(answer);
    let (mut net, mut fonts) = (Net::default(), Fonts::new());
    let page = Page::load(&one, &mut net, &mut fonts, 800.0, 600.0);
    assert_eq!(colours(&page).map(|c| c.0), [blue, blue, black]);
    assert_eq!(colours(&page).map(|c| c.1.a > 0), [true, true, false]);
    // A page of the site that has been shown is visited; scripts are told the same as the eye.
    Page::load(&one.join("/b").unwrap(), &mut net, &mut fonts, 800.0, 600.0);
    let page = Page::load(&one, &mut net, &mut fonts, 800.0, 600.0);
    assert_eq!(colours(&page), [(purple, seen), (blue, fresh), (black, Color::TRANSPARENT)]);
    assert_eq!(page.dom.text_content(page.dom.find_tag("title").unwrap()), "rgb(85, 26, 139)rgb(0, 0, 238)12");
    // Another site is not told what was seen elsewhere, only what was gone to from its own pages.
    fn other(_: &str, path: &str) -> String {
        let to = path.trim_start_matches('/');
        reply("200 OK", "Content-Type: text/html\r\n", &format!("<!DOCTYPE html><a id=b href='http://127.0.0.1:{to}/b'>b</a> <a id=c href='http://127.0.0.1:{to}/c'>c</a> <a id=n>n</a>"))
    }
    let two = talk(other).join(&one.port().unwrap().to_string()).unwrap();
    let mut net = Net::default();
    let page = Page::load(&two, &mut net, &mut fonts, 800.0, 600.0);
    assert_eq!(colours(&page).map(|c| c.0), [blue, blue, black]);
    Page::load(&one.join("/c").unwrap(), &mut net, &mut fonts, 800.0, 600.0);
    let page = Page::load(&two, &mut net, &mut fonts, 800.0, 600.0);
    assert_eq!(colours(&page).map(|c| c.0), [blue, purple, black]);
}

#[test]
fn the_wheel_is_told_to_scripts() {
    let mut p = Hands::on("<!DOCTYPE html><title>-</title><div id=a style='height:100px'>a</div><div id=b style='height:100px'>b</div>\
        <script>addEventListener('wheel', (e) => { document.title = [e.target.id, e.deltaY, e.clientX, e.isTrusted, e instanceof WheelEvent].join(' '); });\
        b.onwheel = (e) => e.preventDefault();</script>");
    let (x, y) = p.middle("a");
    // Nobody stopped it: the window may scroll.
    assert!(!p.page.wheel(&mut p.net, &mut p.fonts, x, y, 100.0));
    assert_eq!(p.page.dom.text_content(p.page.dom.find_tag("title").unwrap()), format!("a 100 {x} true true"));
    let (x, y) = p.middle("b");
    assert!(p.page.wheel(&mut p.net, &mut p.fonts, x, y, -50.0));
    assert_eq!(p.page.dom.text_content(p.page.dom.find_tag("title").unwrap()), format!("b -50 {x} true true"));
}

#[test]
fn boxes_scroll_by_the_wheel_and_by_their_bars() {
    let mut p = Hands::on("<!DOCTYPE html><title></title><style>body { margin: 0 } .s { width: 100px; height: 100px; overflow: auto } .t { height: 300px }</style>\
        <div class=s id=out><div class=s id=in style='height:80px;width:80px'><div class=t id=t></div></div><div class=t></div></div><div style='height:2000px'></div>\
        <script>for (const e of [document.getElementById('in'), out]) e.onscroll = (ev) => { document.title += e.id + e.scrollTop + (ev.isTrusted && !ev.bubbles ? ' ' : '?'); };</script>");
    let at = |p: &Hands, id: &str| p.page.dom.scrolls.get(&p.id(id)).map_or(0.0, |s| s.1);
    // The innermost box goes first, then the one around it, and then the window.
    assert!(p.page.wheel(&mut p.net, &mut p.fonts, 20.0, 20.0, 150.0));
    assert!(p.page.wheel(&mut p.net, &mut p.fonts, 20.0, 20.0, 150.0));
    assert_eq!((at(&p, "in"), at(&p, "out")), (220.0, 0.0));
    assert!(p.page.wheel(&mut p.net, &mut p.fonts, 20.0, 20.0, 30.0));
    assert_eq!((at(&p, "in"), at(&p, "out")), (220.0, 30.0));
    assert!(!p.page.wheel(&mut p.net, &mut p.fonts, 20.0, 300.0, 30.0));
    // Where it shows is where it is, also after a new layout.
    let top = |p: &Hands| find(p.page.root.as_ref().unwrap(), &p.page.dom, "t").unwrap().y;
    assert_eq!(top(&p), -250.0);
    p.page.root = None;
    p.page.layout(&mut p.net, &mut p.fonts, 800.0, 600.0);
    assert_eq!(top(&p), -250.0);
    // The handle of the outer bar: 100 of 380 pixels, on a way of 100.
    p.page.wheel(&mut p.net, &mut p.fonts, 20.0, 90.0, -30.0);
    assert_eq!(at(&p, "out"), 0.0);
    p.page.pointer_down(&mut p.net, &mut p.fonts, 95.0, 85.0, 1);
    p.page.pointer_up(&mut p.net, &mut p.fonts, 95.0, 85.0, 1);
    assert_eq!(at(&p, "out"), 90.0, "a press beside the handle goes on by a page");
    p.page.scroll_part(&mut p.net, &mut p.fonts, p.page.dom.scrolls.keys().copied().find(|&n| p.page.dom.element(n).unwrap().id.as_deref() == Some("out")).unwrap(), (0.0, 28.0));
    p.page.pointer_down(&mut p.net, &mut p.fonts, 95.0, 20.0, 1);
    p.page.pointer_move(&mut p.net, &mut p.fonts, 95.0, 1000.0);
    p.page.pointer_up(&mut p.net, &mut p.fonts, 95.0, 1000.0, 1);
    assert_eq!(at(&p, "out"), 280.0);
}

#[test]
fn lists_with_rows_are_chosen_from_in_the_page() {
    let mut p = Hands::on("<!DOCTYPE html><title></title><style>select { font-size: 20px }</style>\
        <select id=m multiple size=3 onchange='document.title += [...this.selectedOptions].map(o => o.id).join(\"\") + \" \"'><option id=a>a<option id=b>b<option id=c>c<option id=d disabled>d<option id=e>e</select>\
        <select id=s size=2><option id=x>x<option id=y>y</select><p id=o></p><script>o.id = String(s.selectedIndex)</script>");
    let title = |p: &Hands| p.page.dom.text_content(p.page.dom.find_tag("title").unwrap()).trim().to_string();
    // Nothing is chosen where nobody did, and three rows of 25 pixels show.
    let b = find(p.page.root.as_ref().unwrap(), &p.page.dom, "m").unwrap();
    assert_eq!((b.h, b.port.unwrap().size.1), (75.0, 125.0));
    let press = |p: &mut Hands, id: &str, mods: u32| {
        p.page.input.mods = mods;
        let (x, y) = p.middle(id);
        p.page.pointer_down(&mut p.net, &mut p.fonts, x, y, 1);
        p.page.pointer_up(&mut p.net, &mut p.fonts, x, y, 1);
        p.page.layout(&mut p.net, &mut p.fonts, 800.0, 600.0);
    };
    press(&mut p, "a", 0);
    press(&mut p, "c", crate::interact::CTRL);
    press(&mut p, "c", crate::interact::CTRL);
    press(&mut p, "b", 0);
    p.page.wheel(&mut p.net, &mut p.fonts, 20.0, 30.0, 100.0);
    press(&mut p, "e", crate::interact::SHIFT);
    press(&mut p, "d", 0);
    assert_eq!(title(&p), "aacabbce");
    // The keys go over what is switched off, and what they come to is brought into view.
    p.page.key(&mut p.net, &mut p.fonts, "Home", "", 0, true);
    assert_eq!((title(&p).as_str(), p.page.dom.scrolls[&p.id("m")].1), ("aacabbcea", 0.0));
    press(&mut p, "y", crate::interact::CTRL);
    assert_eq!(crate::forms::value(&p.page.dom, p.id("s")), "y");
}

/// What Chrome says of the same page.
#[test]
fn sticky_boxes_are_held_at_every_edge() {
    let p = Hands::on("<!DOCTYPE html><style>body { margin: 0; font: 16px/20px Arial } .s { width: 200px; height: 100px; overflow: auto; border: 3px solid; padding: 5px; scrollbar-width: none; position: relative } .w { height: 20px; width: 30px } .p { position: sticky }</style>\
        <div class=s><div style='height:150px'></div><div class='w p' id=a style='bottom:4px'></div><div style='height:100px'></div></div>\
        <div class=s><div style='width:500px;display:flex'><div style='width:250px;flex:none'></div><div class='w p' id=b style='right:6px'></div></div><div style='height:300px'></div></div>\
        <div class=s><div style='width:500px;height:30px;border:2px solid;padding:3px'><div class='w p' id=c style='left:6px;margin:4px'></div></div><div style='height:300px'></div></div>\
        <div class=s><div style='padding-top:140px;height:60px'><div class='w p' id=d style='bottom:0;top:0'></div></div><div style='height:300px'></div></div>\
        <div class=s><div style='height:20px'></div><div style='height:90px'><div class='w p' id=e style='top:10%;margin-bottom:5px'></div></div><div style='height:300px'></div></div>\
        <div class=s><div class=p id=f style='top:0;height:50px'><div class='w p' id=g style='top:10px;height:10px'></div></div><div style='height:400px'></div></div>\
        <p id=o></p><script>const L = [], S = [...document.querySelectorAll('.s')], E = [...document.querySelectorAll('.p')];\
        for (const at of [[0, 0], [0, 40], [60, 90], [260, 200], [400, 400]]) { for (const s of S) s.scrollTo(...at); L.push(E.map(e => { const r = e.getBoundingClientRect(), q = e.closest('.s').getBoundingClientRect(); return e.id + (r.x - q.x) + ',' + (r.y - q.y); }).join(' ')); }\
        o.id = L.join('; ')</script>");
    p.id("a8,84 b172,8 c17,17 d8,148 e8,28 f8,8 g8,18; a8,84 b172,-32 c17,-23 d8,108 e8,18 f8,8 g8,18; a8,68 b172,-82 c14,-73 d8,58 e8,3 f8,8 g8,18; \
        a8,-12 b-2,-192 c14,-183 d8,-12 e8,-107 f8,8 g8,18; a8,-12 b-42,-212 c14,-223 d8,-212 e8,-217 f8,8 g8,18");
}

/// What Chrome says of the same page.
#[test]
fn positioned_inline_boxes_move_and_place_what_is_in_them() {
    // No size here comes from a font: which there are differs from one machine to the next.
    let p = Hands::on("<!DOCTYPE html><style>body { margin: 0 } .r { position: relative } p { margin: 0; width: 200px } b { display: inline-block; height: 9px; width: 8px } i { position: absolute; width: 5px; height: 5px }</style>\
        <p><span class=r id=h style='left:10%'><b></b></span><a class=r id=i style='right:3px'><b></b><i id=j style='left:0;top:0'></i></a></p>\
        <p><span class=r id=k style='left:7px;top:4px'><b id=l></b></span><span id=u><b id=v></b></span></p>\
        <p><span class=r id=m style='padding:3px;border:2px solid'><b style='width:60px'></b><i id=n style='right:0;bottom:0'></i><b style='width:60px'></b><b style='width:60px'></b><b style='width:60px'></b></span></p>\
        <pre id=o></pre><script>const r = (e) => e.getBoundingClientRect(), all = [...m.getClientRects()], end = all[all.length - 1];\
        o.id = [r(h).x, r(i).x, r(j).x - r(i).x, r(j).y - r(i).y, r(k).x, r(l).x, r(v).x, r(k).y - r(u).y, r(l).y - r(v).y, '|', ...all.map(a => a.x + '+' + a.width), end.right - r(n).right, end.bottom - r(n).bottom].join(' ')</script>");
    p.id("20 5 0 0 7 7 8 4 4 | 0+185 0+65 2 2");
}

/// What the engine's own scripts have for the engine would let a page pass its doings off as the user's.
#[test]
fn pages_do_not_reach_the_engine() {
    let p = Hands::on("<!DOCTYPE html><p id=o></p><script>let seen = [];\
        for (let t = globalThis; t; t = Object.getPrototypeOf(t)) seen.push(...Object.getOwnPropertyNames(t).filter(k => /^__(?!proto__|defineGetter__|defineSetter__|lookupGetter__|lookupSetter__)/.test(k)));\
        o.id = 'none' + seen.join() + typeof globalThis.__input</script>");
    p.id("noneundefined");
}

/// What Chrome says of the same page: scripts find the window scrolled at once, and as far as it goes.
#[test]
fn scripts_scroll_the_window() {
    let p = Hands::on("<!DOCTYPE html><style>body { margin: 0 }</style><div style='height:1200px'></div><div style='height:800px'><div style='height:60px'></div><i id=a style='display:block;position:sticky;bottom:4px;height:20px'></i><i id=b style='display:block;position:sticky;top:10px;height:20px'></i></div>\
        <p id=o style='margin:0'></p><script>const L = []; for (const y of [0, 900, 1600, 1e9]) { scrollTo(0, y); L.push([scrollY, a.getBoundingClientRect().y, b.getBoundingClientRect().y, b.offsetTop].join(' ')); }\
        scrollBy(0, -400); scrollTo({ left: 5 }); L.push(document.documentElement.scrollTop); o.id = L.join(', ')</script>");
    p.id("0 1200 1280 1280, 900 360 380 1280, 1400 -140 10 1410, 1400 -140 10 1410, 1000");
}

/// What Chrome says of the same page.
#[test]
fn text_in_monospace_alone_is_smaller() {
    let p = Hands::on("<!DOCTYPE html><style>div{font-size:40px}.mm{font-family:monospace,monospace}.k{font-size:large}.e{font-size:.5em}</style>\
        <div><code>x</code><code class=k>x</code><code class=e>x</code></div><code>x</code><code class=mm>x</code><code class=k>x</code><code class=e>x<span style='font-family:Arial'>x</span></code>\
        <pre>x<code>x</code><b style='font-family:serif'>x</b></pre><code style='font-size:1em'>x</code><code style='font-size:1rem'>x</code><h2><code>x</code></h2><p id=o></p>\
        <script>o.id = [...document.querySelectorAll('code, span, pre, b')].map(e => parseFloat(getComputedStyle(e).fontSize)).join(' ')</script>");
    p.id("40 16 20 13 16 16 6.5 8 13 13 16 13 16 19.5");
}

#[test]
fn grids_come_out_as_in_chrome() {
    // Where Chrome puts the boxes in each of these grids, as left, top, width and height. None has
    // text in it, so that no font has a say.
    let cases = [
        // The least a track may be, with an automatic least size of what is in it (CSS Grid 2, 6.6).
        (r#"<g style="width:100px;grid:20px/auto auto"><i style="width:80px"></i><i><b style="width:70px"></b></i></g>"#, "0 0 80 20, 80 0 70 20"),
        (r#"<g style="width:50px;grid:20px/minmax(auto,30px) 1fr"><i><b style="width:60px"></b></i><i></i></g>"#, "0 0 30 20, 30 0 20 20"),
        (r#"<g style="width:50px;grid:20px/auto"><i style="overflow:hidden"><b style="width:90px"></b></i></g>"#, "0 0 50 20"),
        (r#"<g style="width:50px;grid:20px/auto"><i style="min-width:0"><b style="width:90px"></b></i></g>"#, "0 0 50 20"),
        // Tracks that grow (11.5 to 11.8).
        (r#"<g style="width:200px;grid:20px/minmax(20px,60px) minmax(10px,1fr) auto"><i></i><i></i><i><b></b></i></g>"#, "0 0 60 20, 60 0 120 20, 180 0 20 20"),
        (r#"<g style="width:200px;grid:20px/auto fit-content(40px) min-content max-content;justify-content:start"><i><b></b><b></b></i><i><b></b><b></b><b></b></i><i><b></b><b></b></i><i><b></b><b></b></i></g>"#, "0 0 40 20, 40 0 40 20, 80 0 20 20, 100 0 40 20"),
        (r#"<g style="width:300px;grid:20px/auto auto 1fr"><i style="grid-column:span 2"><b style="width:100px"></b></i><i></i></g>"#, "0 0 100 20, 100 0 200 20"),
        (r#"<g style="width:300px;grid:20px 20px/auto max-content 50px;justify-content:start"><i style="grid-column:span 2"><b style="width:100px"></b></i><i></i><i><b></b></i><i></i><i></i></g>"#, "0 0 100 20, 100 0 50 20, 0 20 60 20, 60 20 40 20, 100 20 50 20"),
        (r#"<g style="width:200px;grid:20px/.2fr .3fr"><i></i><i></i></g>"#, "0 0 40 20, 40 0 60 20"),
        (r#"<g style="display:inline-grid;grid:20px/1fr 2fr"><i><b style="width:30px"></b></i><i><b style="width:30px"></b></i></g>"#, "0 0 30 20, 30 0 60 20"),
        (r#"<g style="display:inline-grid;min-width:150px;grid:20px/1fr 2fr"><i></i><i></i></g>"#, "0 0 50 20, 50 0 100 20"),
        (r#"<g style="width:100px;grid-template-rows:repeat(2,minmax(0,.4fr))"><i style="grid-row:span 2;height:100px"></i><i></i><i></i></g>"#, "0 0 100 100, 0 64 100 8, 0 72 100 8"),
        (r#"<g style="width:100px;min-height:90px;grid-template-rows:1fr 2fr"><i></i><i></i></g>"#, "0 0 100 30, 0 30 100 60"),
        (r#"<g style="width:100px;max-height:60px;grid-template-rows:1fr 2fr"><i style="height:60px"></i><i></i></g>"#, "0 0 100 60, 0 60 100 0"),
        (r#"<g style="width:100px;height:120px;grid-template-rows:auto 30px auto"><i style="height:10px"></i><i></i><i></i></g>"#, "0 0 100 10, 0 50 100 30, 0 80 100 40"),
        // Shares of a size that is not known.
        (r#"<g style="width:100px;grid-template-rows:50% 20px"><i style="height:30px"></i><i></i></g>"#, "0 0 100 30, 0 25 100 20"),
        (r#"<g style="width:100px;gap:10%;grid-template-columns:1fr 1fr"><i style="height:20px"></i><i></i><i style="height:20px"></i></g>"#, "0 0 45 20, 55 0 45 20, 0 24 45 20"),
        (r#"<g style="display:inline-grid;grid:30px/50% 50px"><i><b style="width:60px"></b></i><i></i></g>"#, "0 0 55 30, 55 0 50 30"),
        // Repetitions made to fit.
        (r#"<g style="width:230px;gap:10px;grid:20px/repeat(auto-fill,50px)"><i></i><i style="grid-column:-2"></i></g>"#, "0 0 50 20, 180 0 50 20"),
        (r#"<g style="width:230px;gap:10px;grid:20px/repeat(auto-fit,minmax(50px,1fr))"><i></i><i></i></g>"#, "0 0 110 20, 120 0 110 20"),
        (r#"<g style="width:230px;gap:10px;grid:20px/[a] 20px repeat(auto-fill,[b] 30px [c] 10px) [d] 20px"><i style="grid-column:b 2"></i><i style="grid-column:d"></i><i style="grid-column:c -1"></i></g>"#, "90 0 30 20, 210 0 20 20, 190 30 10 0"),
        (r#"<g style="width:200px;min-height:95px;gap:5px;grid-template-rows:repeat(auto-fill,20px)"><i></i><i style="grid-row:-2"></i></g>"#, "0 0 200 20, 0 75 200 20"),
        (r#"<g style="display:inline-grid;min-width:120px;grid:20px/repeat(auto-fill,50px)"><i style="grid-column:-2"></i></g>"#, "100 0 50 20"),
        (r#"<g style="width:200px;gap:10px;justify-content:center;grid:20px/repeat(auto-fit,30px)"><i></i><i style="grid-column:4"></i></g>"#, "65 0 30 20, 105 0 30 20"),
        // Tracks nobody described, and where things go.
        (r#"<g style="width:200px;grid:10px/20px;grid-auto-columns:30px 40px;grid-auto-rows:15px 25px"><i style="grid-area:-4/-4"></i><i style="grid-area:3/3"></i><i style="grid-area:1/1"></i></g>"#, "0 0 30 15, 120 65 40 25, 70 40 20 10"),
        (r#"<g style="width:100px;grid:20px 20px/repeat(4,20px);grid-auto-rows:20px"><i style="grid-column:span 3"></i><i style="grid-column:span 2"></i><i></i><i style="order:-1"></i><i></i></g>"#, "20 0 60 20, 0 20 40 20, 40 20 20 20, 0 0 20 20, 60 20 20 20"),
        (r#"<g style="width:100px;grid:20px 20px/repeat(4,20px);grid-auto-flow:dense;grid-auto-rows:20px"><i style="grid-column:span 3"></i><i style="grid-column:span 2"></i><i></i><i></i></g>"#, "0 0 60 20, 0 20 40 20, 60 0 20 20, 40 20 20 20"),
        (r#"<g style="width:100px;grid:repeat(3,20px)/auto-flow dense 20px"><i style="grid-row:span 2"></i><i style="grid-row:span 2"></i><i></i><i style="grid-row:3"></i></g>"#, "0 0 20 40, 20 0 20 40, 0 40 20 20, 20 40 20 20"),
        (r#"<g style="width:90px;grid:'a a b' 20px 'a a c' 20px/1fr 1fr 1fr"><i style="grid-area:c"></i><i style="grid-area:a"></i><i style="grid-column:b-start;grid-row:1"></i><i style="grid-column:span a-end/b"></i></g>"#, "60 20 30 20, 0 0 60 40, 60 0 30 20, 60 40 30 0"),
        // Where an item stands in its area.
        (r#"<g style="width:100px;grid:60px/100px"><i style="justify-self:end;align-self:center"></i></g>"#, "100 30 0 0"),
        (r#"<g style="width:100px;grid:60px/100px"><i style="justify-self:left;align-self:flex-end"></i></g>"#, "0 60 0 0"),
        (r#"<g style="width:100px;grid:60px/100px;direction:rtl"><i style="justify-self:start"></i><i style="justify-self:left;grid-area:1/1"></i><i style="justify-self:self-start;direction:ltr;grid-area:1/1"></i></g>"#, "100 60 0 0, 0 0 0 60, 0 0 0 60"),
        (r#"<g style="width:40px;grid:20px/40px"><i style="justify-self:center;width:60px"></i><i style="justify-self:safe center;width:60px;grid-area:1/1"></i><i style="justify-self:unsafe end;width:60px;grid-area:1/1"></i></g>"#, "-10 20 60 0, 0 0 60 20, -20 0 60 20"),
        (r#"<g style="width:100px;grid:60px/100px"><i style="margin:auto 0 auto auto;width:20px;height:20px"></i></g>"#, "80 20 20 20"),
        (r#"<g style="width:100px;grid:60px/100px"><i style="aspect-ratio:2"></i><i style="aspect-ratio:2;align-self:stretch;grid-area:1/1"></i><i style="aspect-ratio:2;justify-self:stretch;grid-area:1/1"></i></g>"#, "0 60 100 50, 0 0 120 60, 0 0 100 50"),
        (r#"<g style="width:100px;grid:60px/100px"><canvas width=20 height=10></canvas><canvas width=20 height=10 style="justify-self:stretch;grid-area:1/1"></canvas><canvas width=20 height=10 style="place-self:stretch;grid-area:1/1"></canvas></g>"#, "0 60 20 10, 0 0 100 50, 0 0 100 60"),
        (r#"<g style="width:100px;height:100px;grid:20px 20px/20px 20px;align-content:space-between;justify-content:space-evenly"><i></i><i></i><i style="grid-column:span 2"></i></g>"#, "20 0 20 20, 60 0 20 20, 20 80 60 20"),
        (r#"<g style="width:30px;height:30px;grid:40px/40px;place-content:end"><i></i></g>"#, "-10 -10 40 40"),
        (r#"<g style="width:30px;height:30px;grid:40px/40px;place-content:safe end"><i></i></g>"#, "0 0 40 40"),
        // Baselines, the first and the last.
        (r#"<g style="width:200px;grid:auto/auto-flow 40px;align-items:baseline"><i><b style="height:30px"></b></i><i style="padding-top:15px"><b></b></i><i style="align-self:start"></i></g>"#, "0 0 40 30, 40 5 40 25, 80 0 40 0"),
        (r#"<g style="width:200px;grid:auto/auto-flow 40px;align-items:last baseline"><i><b style="height:30px"></b></i><i style="padding-bottom:15px"><b></b></i><i style="align-self:start"></i></g>"#, "0 0 40 30, 40 20 40 25, 80 0 40 0"),
        (r#"<g style="width:200px;grid:70px/auto-flow 40px;align-items:last baseline"><i style="padding-bottom:5px"><b></b></i><i style="padding-bottom:15px"><b></b></i></g>"#, "0 45 40 15, 40 45 40 25"),
        // Subgrids.
        (r#"<g style="width:200px;gap:10px;grid:20px/20px 50px 30px 40px"><g style="grid-column:2/5;grid-template-columns:subgrid"><i></i><i></i><i></i></g></g>"#, "30 0 140 20, 30 0 50 20, 90 0 30 20, 130 0 40 20"),
        (r#"<g style="width:100px;gap:10px;grid:20px 30px 40px/50px"><g style="grid-row:1/4;grid-template-rows:subgrid"><i></i><i></i><i></i></g></g>"#, "0 0 50 110, 0 0 50 20, 0 30 50 30, 0 70 50 40"),
        (r#"<g style="width:200px;gap:10px;grid:auto auto/auto auto;justify-content:start"><g style="grid-area:1/1/3/3;grid-template:subgrid/subgrid;margin:1px;border:2px solid;padding:3px"><i><b style="width:30px;height:30px"></b></i><i><b style="width:50px"></b></i><i></i><i><b style="height:20px"></b></i></g></g>"#, "1 1 100 70, 6 6 30 30, 46 6 50 30, 6 46 30 20, 46 46 50 20"),
        (r#"<g style="width:200px;gap:10px;grid:40px/50px 50px"><g style="grid-column:1/3;grid-template-columns:subgrid;gap:30px"><i></i><i></i></g></g>"#, "0 0 110 40, 0 0 40 40, 70 0 40 40"),
        (r#"<g style="width:200px;grid:40px/50px 50px"><g style="grid-column:1/3;grid-template-columns:subgrid;gap:0;column-gap:20px"><i></i><i></i></g></g>"#, "0 0 100 40, 0 0 40 40, 60 0 40 40"),
        (r#"<g style="width:200px;grid:21px 20px/[a] 20px [b] 30px [c] 40px [d]"><g style="grid-column:b/d;grid-template-columns:subgrid [x] [y] [z]"><i style="grid-column:c"></i><i style="grid-column:y/z"></i><i style="grid-column:x/d"></i></g></g>"#, "20 0 70 21, 50 0 40 7, 50 7 40 7, 20 14 70 7"),
        (r#"<g style="width:200px;grid:20px/20px 30px 40px 50px"><g style="grid-column:2/5;grid-template-columns:subgrid;padding-left:5px"><g style="grid-column:2/4;grid-template-columns:subgrid"><i></i><i></i></g></g></g>"#, "20 0 120 20, 50 0 90 20, 50 0 40 20, 90 0 50 20"),
        (r#"<g style="width:200px;grid:20px/20px 30px 40px"><g style="grid-column:1/4;grid-template-columns:subgrid;direction:rtl"><i></i><i></i></g></g>"#, "0 0 90 20, 50 0 40 20, 20 0 30 20"),
        (r#"<g style="width:200px;gap:4px;grid:auto auto/50px 50px 50px"><g style="grid-row:span 2;grid-template-rows:subgrid"><i style="height:10px"></i><i></i></g><g style="grid-row:span 2;grid-template-rows:subgrid"><i style="height:30px"></i><i></i></g><g style="grid-row:span 2;grid-template-rows:subgrid"><i></i><i style="height:25px"></i></g></g>"#, "0 0 50 59, 0 0 50 10, 0 34 50 25, 54 0 50 59, 54 0 50 30, 54 34 50 25, 108 0 50 59, 108 0 50 30, 108 34 50 25"),
        (r#"<g style="width:100px;grid:auto auto auto/50px;place-content:start"><g style="grid-row:1/4;grid-template-rows:subgrid;border-bottom:20px solid"><i style="height:10px"></i></g></g>"#, "0 0 50 30, 0 0 50 10"),
        (r#"<g style="width:200px;grid:auto/40px 40px;align-items:baseline"><i style="padding-top:20px"><b></b></i><g style="grid-template-rows:subgrid;align-items:baseline;align-self:stretch"><i><b></b></i></g></g>"#, "0 0 40 30, 40 0 40 30, 40 20 40 10"),
        // What is placed absolutely.
        (r#"<g style="position:relative;width:100px;padding:5px;grid:20px 30px/40px 50px"><a style="grid-area:2/2;inset:0"></a><a style="grid-column:2;inset:0"></a><a style="inset:3px"></a><a style="grid-column:1/2;right:0;top:0"></a><a style="grid-column:7/9;inset:0"></a></g>"#, "45 25 65 35, 45 0 65 60, 3 3 104 54, 41 0 4 4, 0 0 110 60"),
        (r#"<g style="position:relative;width:100px;padding:5px;grid:20px 30px/40px 50px"><a style="grid-area:2/2;place-self:center"></a><a style="grid-area:1/2;place-self:end"></a><a style="grid-area:2/2;inset:0;place-self:end"></a></g>"#, "75.5 40.5 4 4, 106 56 4 4, 106 56 4 4"),
        (r#"<g style="position:relative;width:100px;grid:20px 30px/40px 50px"><i style="grid-area:1/1"><a style="grid-area:2/2;inset:0"></a><a style="grid-area:2/2"></a></i></g>"#, "0 0 40 20, 40 20 60 30, 0 0 4 4"),
        (r#"<g style="position:relative;width:100px;grid:20px/40px 50px;direction:rtl"><a style="grid-column:1;inset:0"></a><a style="grid-column:1/3;inset:0;place-self:start"></a></g>"#, "0 0 100 20, 96 0 4 4"),
        (r#"<g style="position:relative;width:200px;height:100px"><a style="inset:10px;place-self:center;width:190px;height:90px"><b style="display:block;width:30px"></b></a></g>"#, "5 5 190 90"),
        (r#"<g style="position:relative;width:200px;height:100px"><a style="inset:10px;place-self:safe center;width:190px;height:90px"><b style="display:block;width:30px"></b></a></g>"#, "10 10 190 90"),
        (r#"<g style="position:relative;width:200px;height:100px"><a style="inset:10px;place-self:center;width:250px;height:120px"><b style="display:block;width:30px"></b></a></g>"#, "0 0 250 120"),
        (r#"<g style="position:relative;width:200px;height:100px"><a style="inset:10px;place-self:center;margin-left:auto"><b style="display:block;width:30px"></b></a></g>"#, "160 45 30 10"),
        (r#"<g style="position:relative;width:200px;height:100px"><a style="inset:10px;place-self:last baseline"><b style="display:block;width:30px"></b></a></g>"#, "160 80 30 10"),
        (r#"<g style="position:relative;width:200px;height:100px;direction:rtl"><a style="inset:10px;place-self:center;width:250px;height:120px"><b style="display:block;width:30px"></b></a></g>"#, "-50 0 250 120"),
        (r#"<g style="position:relative;width:200px;height:100px;direction:rtl"><a style="inset:10px;place-self:end"><b style="display:block;width:30px"></b></a></g>"#, "10 80 30 10"),
        (r#"<g style="position:relative;width:100px;height:100px;padding:5px"><a style="inset:0;width:100%;height:100%;grid-area:1/1/auto/auto"></a><a style="inset:0;width:100%;height:100%;grid-area:auto/auto/1/1"></a></g>"#, "5 5 105 105, 0 0 5 5"),
        (r#"<g style="position:relative;width:100px;height:60px;direction:rtl"><a style="inset:10px;width:30px"></a><a style="inset:10px 20px 50px 0;min-height:30px"></a></g>"#, "60 10 30 40, 0 10 80 30"),
        // Grids in other things and other things in grids.
        (r#"<div style="float:left"><g style="grid:20px/auto"><i><b style="float:left;clear:both"></b><b style="float:left;clear:both;width:30px"></b><b style="float:left"></b></i></g></div>"#, "0 0 50 20, 0 0 50 20"),
        (r#"<div style="display:flex;width:200px"><g style="flex:1;grid:20px/1fr 1fr"><i></i><i></i></g><g style="grid:20px/30px 40px"><i></i><i></i></g></div>"#, "0 0 130 20, 0 0 65 20, 65 0 65 20, 130 0 70 20, 130 0 30 20, 160 0 40 20"),
        (r#"<g style="width:200px;grid:auto/1fr 1fr"><g style="grid:20px/1fr 1fr;gap:10px"><i></i><i></i></g><i></i></g>"#, "0 0 100 20, 0 0 45 20, 55 0 45 20, 100 0 100 20"),
        (r#"<div style="display:table;width:150px"><div style="display:table-cell"><g style="grid:20px/auto auto"><i></i><i></i></g></div></div>"#, "0 0 150 20, 0 0 75 20, 75 0 75 20"),
        (r#"<div style="float:left"><g style="grid:20px/auto 30px"><i><b></b><b></b></i><i></i></g></div>"#, "0 0 70 20, 0 0 40 20, 40 0 30 20"),
        (r#"<g style="width:0;grid:auto/auto auto"><i><canvas width=10 height=10 style="height:100%"></canvas></i><i><b style="width:1px;height:50px"></b></i></g>"#, "0 0 50 50, 0 0 50 50, 50 0 1 50"),
        (r#"<g style="width:100px;aspect-ratio:4;align-content:center"><i style="height:60px"></i></g>"#, "0 0 100 60"),
    ];
    let css = "section{width:300px;height:150px;position:relative;font-size:0;line-height:0}g{display:grid}i,a{display:block}a{position:absolute;min-width:4px;min-height:4px}b{display:inline-block;width:20px;height:10px}canvas{display:block}";
    let sections: String = cases.iter().map(|c| format!("<section>{}</section>", c.0)).collect();
    let mut p = Hands::on(&format!("<!DOCTYPE html><style>body{{margin:8px}}{css}</style>{sections}<script></script>"));
    let got = p.eval(r#"[...document.querySelectorAll('section')].map(s=>{const p=s.getBoundingClientRect();return [...s.querySelectorAll('g,i,a,canvas')].slice(s.firstElementChild.tagName=='G'?1:0).map(e=>{const r=e.getBoundingClientRect();return [r.x-p.x,r.y-p.y,r.width,r.height].map(v=>Math.round(v*100)/100).join(' ')}).join(', ')}).join('\n')"#);
    let wrong: Vec<String> = got.lines().zip(&cases).filter(|(got, c)| *got != c.1).map(|(got, c)| format!("{}\n   is {got}\n  not {}", c.0, c.1)).collect();
    assert!(got.lines().count() == cases.len() && wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn grid_styles_read_as_in_chrome() {
    // What scripts read back of what they wrote, then what the styles come to once the grid is laid out.
    let mut p = Hands::on("<!DOCTYPE html><div id=b></div><div id=w style='position:relative;width:300px'></div><script>var b = document.getElementById('b'), w = document.getElementById('w');</script>");
    let got = p.eval(r##"(() => {
const said = (p, v, ...q) => { b.style.cssText = ''; b.style[p] = v; return q.map(q => b.style[q]).join(' | '); };
const out = [
 ...['none','1fr','[a] 10px [b c] repeat(2, [d] 1fr)','repeat(auto-fill, [x] 20px [y]) 1fr','repeat(auto-fill, 20px) auto','repeat(0, 1px)','minmax(1fr, 2px)','subgrid','subgrid [a] repeat(2, [b c]) []','10px [auto]','10px [span]','fit-content(20%) minmax(min-content, 1fr)','-1px'].map(v => v + ' => ' + said('gridTemplateColumns', v, 'gridTemplateColumns')),
 ...['a','1 / 3','a / a','a / b','span 2 / 3','auto / auto','2 a / span b 3','1 / 2 / 3'].map(v => v + ' => ' + said('gridRow', v, 'gridRowStart', 'gridRowEnd', 'gridRow')),
 ...['a','a / b','a / b / a','1 / 2 / 3 / 4','a / a / a / b'].map(v => v + ' => ' + said('gridArea', v, 'gridArea', 'gridColumnEnd')),
 ...['none','10px / 1fr','"a b" 20px "c d" / 1fr 2fr','[x] "a" [y] 10px [z]','"a" / repeat(2, 1fr)','auto-flow / 1fr','dense auto-flow 10px / 1fr','1fr / auto-flow dense 10px 20px','auto-flow'].map(v => v + ' => ' + said('grid', v, 'grid', 'gridTemplate', 'gridAutoFlow', 'gridAutoRows', 'gridAutoColumns')),
 ...['grid','inline-grid','grid-lanes'].map(v => 'display ' + v + ' ' + CSS.supports('display', v)),
];
const seen = (own, inner, ...q) => { w.innerHTML = `<div style="display:grid;${own}">${inner}</div>`; const c = getComputedStyle(w.firstChild); return q.map(q => c[q]).join(' | '); };
const i = '<div style="height:10px"></div>';
out.push(seen('grid-template-columns:[a] 1fr [b] repeat(2, 20px [c])', i, 'gridTemplateColumns', 'gridTemplateRows'),
 seen('grid-template-columns:repeat(auto-fill, [a] 90px [b])', i, 'gridTemplateColumns'),
 seen('grid-template-columns:repeat(auto-fit, [a] 90px [b])', i, 'gridTemplateColumns'),
 seen('grid-template-columns:10px;grid-auto-columns:20px', '<div style="grid-column:-4/4"></div>', 'gridTemplateColumns'),
 seen('grid-template-areas:"x y"', i, 'gridTemplateColumns', 'gridTemplateAreas'),
 seen('', '', 'gridTemplateColumns', 'gridTemplateRows'),
 seen('grid-template-columns:10px 20px', '<div style="display:grid;grid-column:1/3;grid-template-columns:subgrid [p] [q]"></div>', 'gridTemplateColumns') + ' > ' + getComputedStyle(w.firstChild.firstChild).gridTemplateColumns,
 seen('grid-template-columns:10% 1fr;padding:5px', i, 'gridTemplateColumns'));
return out.join('\n');
})()"##);
    let want = r#"none => none
1fr => 1fr
[a] 10px [b c] repeat(2, [d] 1fr) => [a] 10px [b c] repeat(2, [d] 1fr)
repeat(auto-fill, [x] 20px [y]) 1fr =>
repeat(auto-fill, 20px) auto =>
repeat(0, 1px) =>
minmax(1fr, 2px) =>
subgrid => subgrid
subgrid [a] repeat(2, [b c]) [] => subgrid [a] repeat(2, [b c]) []
10px [auto] =>
10px [span] =>
fit-content(20%) minmax(min-content, 1fr) => fit-content(20%) minmax(min-content, 1fr)
-1px =>
a => a | a | a
1 / 3 => 1 | 3 | 1 / 3
a / a => a | a | a
a / b => a | b | a / b
span 2 / 3 => span 2 | 3 | span 2 / 3
auto / auto => auto | auto | auto
2 a / span b 3 => 2 a | span 3 b | 2 a / span 3 b
1 / 2 / 3 =>  |  |
a => a | a
a / b => a / b | b
a / b / a => a / b | b
1 / 2 / 3 / 4 => 1 / 2 / 3 / 4 | 4
a / a / a / b => a / a / a / b | b
none => none | none | row | auto | auto
10px / 1fr => 10px / 1fr | 10px / 1fr | row | auto | auto
"a b" 20px "c d" / 1fr 2fr => "a b" 20px "c d" / 1fr 2fr | "a b" 20px "c d" / 1fr 2fr | row | auto | auto
[x] "a" [y] 10px [z] =>  |  |  |  |
"a" / repeat(2, 1fr) =>  |  |  |  |
auto-flow / 1fr => none / 1fr | none / 1fr | row | auto | auto
dense auto-flow 10px / 1fr => auto-flow dense 10px / 1fr | none / 1fr | dense | 10px | auto
1fr / auto-flow dense 10px 20px => 1fr / auto-flow dense 10px 20px | 1fr / none | column dense | auto | 10px 20px
auto-flow =>  |  |  |  |
display grid true
display inline-grid true
display grid-lanes false
[a] 260px [b] 20px [c] 20px [c] | 10px
[a] 90px [b a] 90px [b a] 90px [b]
[a] 90px [b a] 0px [b a] 0px [b]
20px 20px 10px 20px 20px
300px | none
none | none
10px 20px > subgrid [p] [q] []
29px 261px"#;
    for (got, want) in got.lines().zip(want.lines()) {
        assert_eq!(got.trim_end(), want);
    }
    assert_eq!(got.lines().count(), want.lines().count());
}

#[test]
fn tracks_change_bit_by_bit_and_scroll() {
    // Chrome's answers, as above. Lists of another make change half way.
    let mut p = Hands::on("<!DOCTYPE html><div id=w style='width:400px;display:grid'></div>\
        <div id=s style='width:100px;height:50px;overflow:hidden'><div style='display:grid;grid:40px 40px/60px 90px'><i></i></div></div>\
        <div id=t style='display:grid;width:100px;height:50px;overflow:hidden;padding:5px;grid:40px 40px/60px 90px'><i></i></div><script></script>");
    for (from, to, at, want) in [
        ("10px 1fr", "30px 1fr", 0.25, "15px 385px"),
        ("10px", "30px 20px", 0.25, "10px"),
        ("10px", "30px 20px", 0.75, "30px 20px"),
        ("[a] 10px [b] 10px", "[c] 20px [b] 30px", 0.5, "[c] 15px [b] 20px"),
        ("minmax(10px, 1fr) 10px", "minmax(30px, 200px) 50px", 0.25, "380px 20px"),
        ("repeat(2, 10px 20px)", "repeat(2, 30px 40px)", 0.5, "20px 30px 20px 30px"),
        ("repeat(2, 10px 20px)", "10px 20px 30px 40px", 0.25, "10px 20px 10px 20px"),
        ("10px", "minmax(20px, 2fr)", 0.25, "10px"),
        ("10px auto", "20px 50px", 0.5, "15px 50px"),
        ("none", "10px", 0.25, "none"),
    ] {
        let got = p.eval(&format!("(() => {{ const w = document.getElementById('w'), a = w.animate([{{ gridTemplateColumns: '{from}' }}, {{ gridTemplateColumns: '{to}' }}], {{ duration: 1000, fill: 'both' }});\
            a.pause(); a.currentTime = {at} * 1000; const now = getComputedStyle(w).gridTemplateColumns; a.cancel(); return now; }})()"));
        assert_eq!(got, want, "{from} to {to}");
    }
    // A grid that scrolls reaches as far as its tracks do, be there anything in them or not.
    assert_eq!(p.eval("['s', 't'].map((i) => { const e = document.getElementById(i); return [e.scrollWidth, e.scrollHeight].join(); }).join(' ')"), "100,80 160,90");
}

/// What Chrome says of the same page.
#[test]
fn boxes_in_a_grid_are_not_stretched_beyond_their_limits() {
    let p = Hands::on("<!DOCTYPE html><style>section { display: grid; grid-template-columns: 100px 100px } i { display: block; height: 300px }</style>\
        <section><div style='max-height: 50px; overflow: auto'><i></i></div><div style='height: 80px'></div></section>\
        <section><div style='max-height: 50%; overflow: auto'><i></i></div><div style='height: 80px'></div></section>\
        <section><div style='min-height: 90px'></div><div style='height: 80px'></div></section><p id=o></p>\
        <script>o.id = [...document.querySelectorAll('div:first-child')].map(e => e.offsetHeight).join(' ')</script>");
    p.id("50 150 90");
}

/// What Chrome says of the same page.
#[test]
fn scripts_scroll_boxes() {
    let p = Hands::on("<!DOCTYPE html><title></title><style>body { margin: 0 } .s { width: 100px; height: 50px; overflow: auto } .t { height: 200px; width: 30px } .a { position: absolute; left: 150px; top: 120px; width: 10px; height: 10px }</style>\
        <div class=s id=a><div class=t></div></div><div class=s id=b style='padding:5px;border:2px solid'><div class=t style='width:300px;margin:7px'></div></div>\
        <div class=s id=c><div class=a></div></div><div class=s id=d style='position:relative'><div class=a></div></div><div class=s id=f style='overflow:clip'><div class=t></div></div>\
        <div class=s id=j><div style='height:30px'></div><div style='height:150px'><div id=k style='position:sticky;top:4px;height:10px'></div></div><div style='height:100px'></div></div>\
        <div class=s id=n><div class=s id=m style='height:80px'><div class=t id=l></div></div></div>\
        <script>const out = [], say = (...v) => out.push(v.join(' ')), y = (e) => e.getBoundingClientRect().y;\
        for (const e of [a, b, c, d, f]) { say(e.id, e.scrollWidth, e.scrollHeight); e.scrollTop = 20; e.scrollLeft = 1000; say(e.scrollTop, e.scrollLeft); }\
        say(getComputedStyle(f).overflow); a.style.overflowX = 'hidden'; say(getComputedStyle(a).overflow); a.style.overflow = 'visible clip'; say(getComputedStyle(a).overflow, a.scrollTop); a.style.overflow = '';\
        for (const to of [20, 60, 500, 0]) { j.scrollTop = to; say(j.scrollTop, y(k) - y(j), k.offsetTop - j.offsetTop); }\
        l.scrollIntoView({ block: 'end' }); say(n.scrollTop, m.scrollTop); a.scrollTo(0, 30); a.scrollBy({ top: 5 }); say(a.scrollTop); a.style.height = '195px'; say(a.scrollTop);\
        say(document.elementFromPoint(20, 100).className, document.elementFromPoint(20, 590).localName);\
        document.title = out.join(', ');</script>");
    assert_eq!(p.page.dom.text_content(p.page.dom.find_tag("title").unwrap()),
        "a 100 200, 20 0, b 324 224, 20 214, c 100 50, 0 0, d 160 130, 20 60, f 100 200, 0 0, clip, hidden auto, visible clip 0, \
         20 10 30, 60 4 64, 230 -60 170, 0 30 30, 30 120, 35, 5, t html");
}

#[test]
fn what_is_fetched_must_be_what_was_asked_for() {
    fn answer(_: &str, path: &str) -> String {
        use ring::digest::{digest, SHA256, SHA384, SHA512};
        let sum = |kind: &str, text: &str| {
            let d = match kind {
                "sha256" => digest(&SHA256, text.as_bytes()),
                "sha384" => digest(&SHA384, text.as_bytes()),
                _ => digest(&SHA512, text.as_bytes()),
            };
            format!("{kind}-{}", crate::socket::base64(d.as_ref()))
        };
        let script = |name: &str| format!("say('{name}')");
        match path {
            "/" => {
                let (a, b, c) = (script("a"), script("b"), script("c"));
                let wrong = sum("sha256", "something else");
                reply("200 OK", "Content-Type: text/html\r\n", &format!("<!DOCTYPE html><title>-</title><script>var log=[];const say=x=>{{log.push(x);document.title=log.join(' ')}}</script>\
                    <link rel=stylesheet href=/s.css integrity='{}'><link rel=stylesheet href=/t.css integrity='{wrong}'>\
                    <script src=/a.js integrity='{}'></script>\
                    <script src=/b.js integrity='{wrong} {}'></script>\
                    <script src=/c.js integrity='{} {}' onerror=\"say('no-c')\"></script>\
                    <script src=/a.js integrity='md5-abc'></script><p id=p>x</p>\
                    <script>const s = document.createElement('script'); s.src = '/b.js'; s.integrity = '{wrong}'; s.onerror = () => {{ say('no-b');\
                      const t = document.createElement('script'); t.src = '/c.js'; t.integrity = '{}'; t.onload = () => say('yes-c'); document.head.append(t); }}; document.head.append(s);\
                      fetch('/a.js', {{ integrity: '{wrong}' }}).then(() => say('fetched'), () => fetch('/a.js', {{ integrity: '{}' }}).then((r) => say('fetch ' + r.status)));</script>",
                    sum("sha256", "#p { width: 10px }"), sum("sha384", &a), sum("sha512", &b), sum("sha256", &c), sum("sha512", "not c"), sum("sha256", &c), sum("sha384", &a)))
            }
            "/s.css" => reply("200 OK", "Content-Type: text/css\r\n", "#p { width: 10px }"),
            "/t.css" => reply("200 OK", "Content-Type: text/css\r\n", "#p { height: 10px }"),
            _ => reply("200 OK", "Content-Type: text/javascript\r\n", &script(&path[1..2])),
        }
    }
    let mut p = Hands::at(talk(answer));
    let title = |p: &Hands| p.page.dom.text_content(p.page.dom.find_tag("title").unwrap());
    for _ in 0..200 {
        p.page.pump(&mut p.net, &mut p.fonts, 0.0, 800.0, 600.0);
        if title(&p).contains("yes-c") && title(&p).contains("fetch 200") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let mut said: Vec<String> = title(&p).split(' ').map(String::from).collect();
    assert_eq!(said[..4], ["a", "b", "no-c", "a"]);
    said.drain(..4);
    said.sort();
    assert_eq!(said.join(" "), "200 c fetch no-b yes-c");
    p.page.layout(&mut p.net, &mut p.fonts, 800.0, 600.0);
    let b = find(p.page.root.as_ref().unwrap(), &p.page.dom, "p").unwrap();
    assert!(b.w == 10.0 && b.h != 10.0, "{} {}", b.w, b.h);
}

#[test]
fn custom_elements_have_internals() {
    let mut p = Hands::on("<!DOCTYPE html><title>-</title><style>my-box:state(on) { width: 77px } my-box { display: block; width: 10px }</style>\
        <form id=f action=/go><my-box id=b name=box></my-box><input name=i value=1><label id=l for=b>l</label><plain-one id=o></plain-one></form>\
        <script>var log = []; const say = (x) => { log.push(x); document.title = log.join(' '); };
        class Box extends HTMLElement {
          static formAssociated = true;
          constructor() { super(); this.own = this.attachInternals(); }
          formAssociatedCallback(f) { say('form:' + (f && f.id)); }
          formResetCallback() { say('reset'); this.own.setFormValue(null); }
          formDisabledCallback(d) { say('disabled:' + d); }
        }
        customElements.define('my-box', Box);
        customElements.define('plain-one', class extends HTMLElement { constructor() { super(); this.own = this.attachInternals(); } });
        const b = document.getElementById('b'), i = b.own, f = document.getElementById('f');
        say(i instanceof ElementInternals && i.form === f && i.labels.length === 1 && i.labels[0].id === 'l' && f.elements.length === 2 && f.elements[0] === b);
        try { b.attachInternals(); } catch (e) { say(e.name); }
        try { document.getElementById('o').own.setFormValue('x'); } catch (e) { say(e.name); }
        try { document.createElement('div').attachInternals(); } catch (e) { say(e.name); }
        say(i.shadowRoot === null && i.role === null); i.ariaLabel = 'a box'; say(i.ariaLabel);
        // What it sends: one value under its name, or a list of its own.
        i.setFormValue('v'); say(new URLSearchParams(new FormData(f)).toString());
        b.setAttribute('name', 'other'); say(new FormData(f).get('other'));
        const many = new FormData(); many.append('x', '1'); many.append('y', '2'); i.setFormValue(many); say(new URLSearchParams(new FormData(f)).toString());
        b.setAttribute('disabled', ''); say(new URLSearchParams(new FormData(f)).toString() + '/' + i.willValidate); b.removeAttribute('disabled');
        // Validity is what it says it is, and holds the form back.
        say(i.validity.valid + '/' + i.checkValidity());
        b.addEventListener('invalid', () => say('invalid'));
        try { i.setValidity({ valueMissing: true }); } catch (e) { say(e.name); }
        i.setValidity({ valueMissing: true }, 'needed'); say(i.validity.valueMissing + '/' + i.validity.valid + '/' + i.validationMessage + '/' + i.checkValidity() + '/' + f.checkValidity());
        f.addEventListener('submit', (e) => { say('submit'); e.preventDefault(); });
        f.requestSubmit(); i.setValidity({}); f.requestSubmit();
        // States show in selectors.
        say(i.states.size + '/' + b.matches(':state(on)')); i.states.add('on'); say(i.states.has('on') + '/' + b.matches(':state(on)') + '/' + [...i.states].join() + '/' + document.querySelectorAll(':state(on)').length);
        f.reset(); say(new URLSearchParams(new FormData(f)).toString());
        </script>");
    assert_eq!(
        p.page.dom.text_content(p.page.dom.find_tag("title").unwrap()),
        "form:f true NotSupportedError NotSupportedError NotSupportedError true a box box=v&i=1 v x=1&y=2&i=1 disabled:true i=1/false disabled:false true/true TypeError \
         invalid invalid true/false/needed/false/false invalid submit 0/false true/true/on/1 reset i=1"
    );
    p.page.layout(&mut p.net, &mut p.fonts, 800.0, 600.0);
    assert_eq!(find(p.page.root.as_ref().unwrap(), &p.page.dom, "b").unwrap().w, 77.0);
    // What is sent is what the element said.
    let (b, f) = (p.id("b"), p.id("f"));
    p.page.dom.internals.insert(b, vec![("k".to_string(), "v w".to_string())]);
    assert_eq!(crate::forms::entries(&p.page.dom, f, None), [("k".to_string(), "v w".to_string()), ("i".to_string(), "1".to_string())]);
}

#[test]
fn moving_pictures_move() {
    // Three frames: red all over, then a blue corner over it, then green with the rest cleared.
    let mut bytes = Vec::new();
    {
        let mut e = gif::Encoder::new(&mut bytes, 4, 4, &[255, 0, 0, 0, 0, 255, 0, 255, 0, 0, 0, 0]).unwrap();
        e.set_repeat(gif::Repeat::Infinite).unwrap();
        let frame = |w: u16, h: u16, colour: u8, delay: u16, dispose| {
            let mut f = gif::Frame::from_indexed_pixels(w, h, vec![colour; (w * h) as usize], Some(3));
            (f.delay, f.dispose) = (delay, dispose);
            f
        };
        e.write_frame(&frame(4, 4, 0, 50, gif::DisposalMethod::Keep)).unwrap();
        e.write_frame(&frame(2, 2, 1, 50, gif::DisposalMethod::Background)).unwrap();
        e.write_frame(&frame(4, 4, 3, 100, gif::DisposalMethod::Keep)).unwrap();
    }
    let img = crate::page::decode_image(&bytes).unwrap();
    let film = img.film.as_ref().unwrap();
    assert_eq!((film.frames.len(), film.plays, film.frames[2].0), (3, None, 2000.0));
    assert_eq!((&img.shown(600.0).rgba[..4], &img.shown(600.0).rgba[60..]), (&[0, 0, 255, 255][..], &[255, 0, 0, 255][..]));
    // The corner was cleared, and the last frame is all clear over it.
    assert_eq!((&img.shown(1500.0).rgba[..4], &img.shown(1500.0).rgba[60..]), (&[0u8; 4][..], &[255, 0, 0, 255][..]));
    assert_eq!((img.changes(600.0), img.changes(2100.0)), (Some(1000.0), Some(2500.0)));

    let mut p = Hands::on(&format!("<body style='margin:0'><img src='data:image/gif;base64,{}' style='width:40px;height:40px'><div style='width:40px;height:40px;background:url(data:image/gif;base64,{0})'></div>", crate::socket::base64(&bytes)));
    let pixels = |p: &mut Hands, ms: u64| {
        p.page.ahead += std::time::Duration::from_millis(ms);
        p.page.animate(&mut p.net, &mut p.fonts);
        let again = std::mem::take(&mut p.page.repaint);
        p.page.layout(&mut p.net, &mut p.fonts, 800.0, 600.0);
        let mut c = crate::paint::Canvas::new(800, 600);
        p.page.paint(&mut c, &mut p.fonts, 0.0, 0.0);
        (again, c.px[5 * 800 + 5] & 0xFF_FFFF, c.px[45 * 800 + 5] & 0xFF_FFFF, c.px[35 * 800 + 35] & 0xFF_FFFF)
    };
    assert_eq!(pixels(&mut p, 0), (true, 0xFF0000, 0xFF0000, 0xFF0000));
    assert_eq!(pixels(&mut p, 100), (false, 0xFF0000, 0xFF0000, 0xFF0000));
    assert_eq!(pixels(&mut p, 500), (true, 0x0000FF, 0x0000FF, 0xFF0000));
    // Round again to the first frame.
    assert_eq!(pixels(&mut p, 1500), (true, 0xFF0000, 0xFF0000, 0xFF0000));
}

#[test]
fn trackers_are_not_asked() {
    let at = |s: &str| Url::parse(s).unwrap();
    let tracks = |s: &str| crate::trackers::tracks(&at(s));
    assert!(tracks("https://www.google-analytics.com/analytics.js") && tracks("https://stats.g.doubleclick.net/r/collect") && tracks("https://www.facebook.com/tr?id=1"));
    assert!(!tracks("https://www.facebook.com/trending") && !tracks("https://notdoubleclick.net/") && !tracks("https://fonts.googleapis.com/css"));
    // A page of another site is refused before anything is sent; the tracker's own pages are not.
    let page = at("https://site.example/");
    assert!(crate::trackers::refused(Some(&page), &at("https://connect.facebook.net/en_US/fbevents.js")));
    assert!(!crate::trackers::refused(Some(&at("https://www.hotjar.com/")), &at("https://static.hotjar.com/c/hotjar.js")));
    assert!(!crate::trackers::refused(None, &at("https://www.hotjar.com/")));
    let mut net = Net { page: Some(page), ..Net::default() };
    assert!(net.fetch(&at("https://www.googletagmanager.com/gtm.js?id=GTM-1")).is_err_and(|e| e.contains("follows people")));
    // Scripts get the failure any unreachable host would give.
    let mut p = Hands::at(serve(&[("/", "text/html", "<title>-</title><script>var log=[],say=w=>{log.push(w);document.title=log.sort().join(' ')};\
        fetch('https://www.google-analytics.com/collect').then(()=>say('got'),e=>say(e.name));\
        var s=document.createElement('script');s.src='https://www.googletagmanager.com/gtag/js';s.onerror=()=>say('failed');s.onload=()=>say('ran');document.head.append(s)</script>")]));
    let start = std::time::Instant::now();
    let title = loop {
        p.page.pump(&mut p.net, &mut p.fonts, 0.0, 800.0, 600.0);
        let now = p.page.dom.text_content(p.page.dom.find_tag("title").unwrap());
        if now.contains(' ') || start.elapsed().as_secs() > 10 {
            break now;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    assert_eq!(title, "TypeError failed");
}

#[test]
fn content_flows_through_columns() {
    let mut p = Hands::on("<!DOCTYPE html><style>body{margin:0;font:10px/20px monospace} p{margin:0}\
        #a{width:620px;column-count:3;column-gap:10px;column-rule:2px solid red} #a div{height:30px}\
        #b{width:300px;columns:100px 5;gap:0} #b div{height:20px} #whole{height:50px!important;break-inside:avoid} #next{break-before:column}\
        #c{width:300px;height:40px;columns:2} #c div{height:40px}\
        #d{width:220px;columns:2;column-gap:20px} #d h2{column-span:all;margin:0;height:25px} #d div{height:20px}</style>\
        <div id=a><div id=a1></div><div id=a2></div><div id=a3></div><div id=a4></div><div id=a5></div><div id=a6><a id=link href='#there'>link</a></div></div>\
        <div id=b><div id=b1></div><div id=whole></div><div id=b3></div><div id=next></div></div>\
        <div id=c><div id=c1></div><div id=c2></div><div id=c3></div></div>\
        <div id=d><div id=d1></div><div id=d2></div><h2 id=h>Across</h2><div id=d3></div><div id=d4></div><div id=d5></div><div id=d6></div></div>\
        <p id=text style='width:210px;columns:2;column-gap:10px'>aaaa bbbb cccc dddd eeee ffff gggg hhhh</p><p id=after>after</p>\
        <script>var s=getComputedStyle(document.getElementById('a'));document.title=[s.columnCount,s.columnWidth,s.columnGap,s.columnRuleWidth,s.columnRuleStyle,getComputedStyle(document.body).columnGap,\
        getComputedStyle(document.getElementById('b')).columns,getComputedStyle(document.getElementById('whole')).breakInside,getComputedStyle(document.getElementById('h')).columnSpan].join('|')</script>");
    assert_eq!(p.page.title, "3|auto|10px|2px|solid|normal|100px 5|avoid|all");
    let at = |p: &Hands, id: &str| {
        let b = crate::layout::box_of(p.page.root.as_ref().unwrap(), p.id(id)).unwrap();
        (b.x, b.y, b.w, b.h)
    };
    // Three columns of 200 with gaps of 10, two boxes in each; the box is as tall as a column.
    assert_eq!([at(&p, "a1"), at(&p, "a2"), at(&p, "a3"), at(&p, "a6")], [(0.0, 0.0, 200.0, 30.0), (0.0, 30.0, 200.0, 30.0), (210.0, 0.0, 200.0, 30.0), (420.0, 30.0, 200.0, 30.0)]);
    assert_eq!(at(&p, "a"), (0.0, 0.0, 620.0, 60.0));
    let a = crate::layout::box_of(p.page.root.as_ref().unwrap(), p.id("a")).unwrap();
    assert_eq!(a.rules, [205.0, 415.0]);
    // What is in a later column is found where it is drawn.
    let (x, y) = p.middle("link");
    assert!(x > 420.0 && y > 30.0 && y < 60.0);
    let found = crate::layout::hit(p.page.root.as_ref().unwrap(), x, y, 0.0).unwrap();
    assert!(found == p.id("link") || p.page.dom.up(found) == Some(p.id("link")));
    // No more columns than fit at their least width, as short as they can be; a break is made where one is asked for.
    assert_eq!([at(&p, "b1"), at(&p, "whole"), at(&p, "b3"), at(&p, "next")], [(0.0, 60.0, 100.0, 20.0), (0.0, 80.0, 100.0, 50.0), (100.0, 60.0, 100.0, 20.0), (200.0, 60.0, 100.0, 20.0)]);
    assert_eq!(at(&p, "b").3, 70.0);
    // Columns no taller than the box: what is left over goes on to the right. The usual gap is 1em.
    assert_eq!([at(&p, "c1"), at(&p, "c2"), at(&p, "c3"), at(&p, "c")], [(0.0, 130.0, 145.0, 40.0), (155.0, 130.0, 145.0, 40.0), (310.0, 130.0, 145.0, 40.0), (0.0, 130.0, 300.0, 40.0)]);
    // A heading across all the columns, with columns before it and after.
    assert_eq!([at(&p, "d1"), at(&p, "d2"), at(&p, "h"), at(&p, "d3"), at(&p, "d5"), at(&p, "d6")], [(0.0, 170.0, 100.0, 20.0), (120.0, 170.0, 100.0, 20.0), (0.0, 190.0, 220.0, 25.0), (0.0, 215.0, 100.0, 20.0), (120.0, 215.0, 100.0, 20.0), (120.0, 235.0, 100.0, 20.0)]);
    // Lines of text go from column to column: of three, two are in the first.
    assert_eq!((at(&p, "text"), at(&p, "after").1), ((0.0, 255.0, 210.0, 40.0), 295.0));
    let mut lines = Vec::new();
    let text = crate::layout::box_of(p.page.root.as_ref().unwrap(), p.id("text")).unwrap();
    for l in &text.lines {
        lines.push((l.frags[0].x, l.y));
    }
    assert_eq!(lines, [(0.0, 255.0), (0.0, 275.0), (110.0, 255.0)]);
}

#[test]
fn text_is_found_in_the_page() {
    let mut p = Hands::on("<!DOCTYPE html><body style='margin:0;font:10px/20px monospace'><p style='margin:0;width:100px'>The quick <b>br</b>own fox jumps over the lazy dog</p>\
        <div style='height:2000px'></div><p id=far>A Brown study</p><p style='visibility:hidden'>brown, unseen</p>");
    let seek = |p: &mut Hands, text: &str, step: i32| p.page.seek(&mut p.net, &mut p.fonts, text, step);
    // Whatever its case, across the edge of an element; the far one is out of view.
    assert_eq!(seek(&mut p, "BROWN", 0), (1, 2, None));
    assert_eq!(seek(&mut p, "brown", 0), (1, 2, None));
    let (at, of, scroll) = seek(&mut p, "brown", 1);
    assert_eq!((at, of), (2, 2));
    assert!(scroll.is_some_and(|y| y > 1800.0));
    assert_eq!(seek(&mut p, "brown", 1).0, 1);
    assert_eq!(seek(&mut p, "brown", -1).0, 2);
    // Across the end of a line, where the space was left out.
    assert_eq!((seek(&mut p, "jumps over the lazy", 0).1, seek(&mut p, "quick  brown", 0).1, seek(&mut p, "brawn", 0)), (1, 0, (0, 0, None)));
    // The place is marked in the picture of the page: the first two letters are in the first line.
    seek(&mut p, "the quick", 0);
    let mut c = crate::paint::Canvas::new(800, 600);
    p.page.paint(&mut c, &mut p.fonts, 0.0, 0.0);
    let marked = |c: &crate::paint::Canvas, x: usize, y: usize| (30..36).any(|x2| c.px[y * 800 + x + x2 - 30] & 0xFF < 0x90 && c.px[y * 800 + x + x2 - 30] >> 16 & 0xFF > 0xC0);
    // Just above the letters, whose own edges have colours.
    assert!(marked(&c, 30, 5) && !marked(&c, 70, 5) && !marked(&c, 30, 25));
    seek(&mut p, "", 0);
    let mut c = crate::paint::Canvas::new(800, 600);
    p.page.paint(&mut c, &mut p.fonts, 0.0, 0.0);
    assert!(!marked(&c, 30, 5));
}

#[test]
fn text_is_picked_out_of_the_page() {
    let mut p = Hands::on("<!DOCTYPE html><body style='margin:0;font:10px/20px monospace'><p id=a style='margin:0;width:100px'>The quick <b>br</b>own fox jumps</p><p id=b style='margin:0'>Second one</p>");
    // Characters are six wide: from the middle of "quick" in the first line to "fox" in the second.
    let drag = |p: &mut Hands, from: (f32, f32), to: (f32, f32)| {
        p.page.pointer_down(&mut p.net, &mut p.fonts, from.0, from.1, 1);
        p.page.pointer_move(&mut p.net, &mut p.fonts, to.0, to.1);
        p.page.pointer_up(&mut p.net, &mut p.fonts, to.0, to.1, 1);
        p.key("c", crate::interact::CTRL);
        p.page.input.clip.clone()
    };
    assert_eq!(drag(&mut p, (36.0, 10.0), (18.0, 30.0)), "ick brown fox");
    // Backwards, and from one paragraph into the next: each box has a line of its own.
    assert_eq!(drag(&mut p, (36.0, 50.0), (24.0, 30.0)), "jumps\n\nSecond");
    // What is picked is marked where it shows.
    p.page.layout(&mut p.net, &mut p.fonts, 800.0, 600.0);
    let mut c = crate::paint::Canvas::new(800, 600);
    p.page.paint(&mut c, &mut p.fonts, 0.0, 0.0);
    let blue = |c: &crate::paint::Canvas, x: usize, y: usize| (c.px[y * 800 + x] >> 16 & 0xFF) < 0xC0 && c.px[y * 800 + x] & 0xFF > 0xE0;
    assert!(blue(&c, 2, 44) && blue(&c, 40, 24) && !blue(&c, 2, 4) && !blue(&c, 50, 44));
    // Twice for a word, though it is in two elements; three times for the paragraph; a plain press lets go.
    p.page.pointer_down(&mut p.net, &mut p.fonts, 80.0, 10.0, 2);
    p.page.pointer_up(&mut p.net, &mut p.fonts, 80.0, 10.0, 2);
    p.key("c", crate::interact::CTRL);
    assert_eq!(p.page.input.clip, "brown ");
    p.page.pointer_down(&mut p.net, &mut p.fonts, 80.0, 10.0, 3);
    p.page.pointer_up(&mut p.net, &mut p.fonts, 80.0, 10.0, 3);
    p.key("c", crate::interact::CTRL);
    assert_eq!(p.page.input.clip, "The quick brown fox jumps\n\n");
    p.page.pointer_down(&mut p.net, &mut p.fonts, 300.0, 300.0, 1);
    p.page.pointer_up(&mut p.net, &mut p.fonts, 300.0, 300.0, 1);
    assert_eq!(p.page.range(), None);
    p.key("a", crate::interact::CTRL);
    p.key("c", crate::interact::CTRL);
    assert_eq!(p.page.input.clip, "The quick brown fox jumps\n\nSecond one");
    // A press with Shift picks from the last press to this one. One on what is selected only lets go of it.
    p.page.pointer_down(&mut p.net, &mut p.fonts, 300.0, 300.0, 1);
    p.page.pointer_up(&mut p.net, &mut p.fonts, 300.0, 300.0, 1);
    p.page.pointer_down(&mut p.net, &mut p.fonts, 0.0, 10.0, 1);
    p.page.pointer_up(&mut p.net, &mut p.fonts, 0.0, 10.0, 1);
    p.page.input.mods = crate::interact::SHIFT;
    p.page.pointer_down(&mut p.net, &mut p.fonts, 54.0, 10.0, 1);
    p.page.pointer_up(&mut p.net, &mut p.fonts, 54.0, 10.0, 1);
    p.key("c", crate::interact::CTRL);
    assert_eq!(p.page.input.clip, "The quick");
}

#[test]
fn places_are_remembered() {
    use crate::places;
    let at = |s: &str| Url::parse(s).unwrap();
    for (address, title) in [("https://www.example.org/a", "A"), ("https://github.com/x", "X <b>"), ("https://github.com/x", "X"), ("https://github.com/y", "Y"), ("about:help", "Help"), ("https://gitlab.com/", "")] {
        places::visit(&at(address));
        places::name(&at(address), title);
    }
    // The latest first, a visit over again counted once, the browser's own pages left out.
    let (mut net, mut fonts) = (Net::default(), Fonts::new());
    let mut shown = |address: &str, code: &str| {
        let mut page = Page::load_live(&at(address), &mut net, &mut fonts, 800.0, 600.0);
        page.ask(code, &mut net, &mut fonts)
    };
    let links = "Array.prototype.map.call(document.querySelectorAll('.p a'),function(a){return a.getAttribute('href')+' '+a.innerHTML}).join('|')";
    assert_eq!(shown("about:history", links), "https://gitlab.com/ https://gitlab.com/|https://github.com/y Y|https://github.com/x X|https://www.example.org/a A");
    // What is typed is finished with the place gone to most that begins so.
    assert_eq!((places::complete("gi").as_deref(), places::complete("www.ex").as_deref(), places::complete("nowhere"), places::complete("g")), (Some("github.com"), Some("example.org"), None, None));
    // A mark is put on and taken off, and a title is shown as text.
    let here = at("https://github.com/y");
    assert!(!places::marked(&here) && places::mark(&here, "Y <b>") && places::marked(&here));
    assert_eq!(shown("about:bookmarks", links), "https://github.com/y Y &lt;b&gt;");
    assert!(!places::mark(&here, "Y") && !places::marked(&here) && shown("about:bookmarks", "document.querySelector('#list .none').textContent").starts_with("This folder is empty"));
    places::forget();
    assert!(shown("about:history", "document.getElementById('none').textContent").starts_with("Nowhere yet"));
    // The pages are there to go to.
    assert_eq!(Page::load_live(&at("about:history"), &mut net, &mut fonts, 800.0, 600.0).title, "History");
    assert_eq!(Page::load_live(&at("about:bookmarks"), &mut net, &mut fonts, 800.0, 600.0).title, "Bookmarks");
}

#[test]
fn the_article_is_shown_by_itself() {
    let long = "Words that say something, at some length, so that the paragraph counts for what it is, namely the text of an article.";
    let page = load(&format!("<title>The news</title><nav><p>{long} In the menu.</p><a href='/x'>Menu</a></nav><div id=wrap><div class=sidebar><p>{long} At the side.</p></div>\
        <div id=story><h2>Heading</h2><p>{long} First.</p><div class='share-buttons'><p>{long} Share this!</p></div><p>Then <a href='more.html' onclick='x()'>a link</a> &amp; <img src='/pic.png' alt='a \"picture\"' onerror='y()'>.</p>\
        <script>bad()</script><p>{long} Second.</p><p>{long} Third.</p></div></div><footer><p>{long} At the foot.</p></footer>"));
    let html = crate::reader::page(&page.dom, &Url::parse("https://news.example/2026/story.html").unwrap(), "The news").unwrap();
    for part in ["<h1>The news</h1>", "<h2>Heading</h2>", "First.</p>", "Third.</p>", "<a href=\"https://news.example/2026/more.html\">a link</a> &amp; <img src=\"https://news.example/pic.png\" alt=\"a &quot;picture&quot;\">", "From <a href=\"https://news.example/2026/story.html\">news.example</a>"] {
        assert!(html.contains(part), "{part} is not in {html}");
    }
    for part in ["In the menu", "At the side", "Share this", "At the foot", "bad()", "onclick", "onerror"] {
        assert!(!html.contains(part), "{part} is in {html}");
    }
    // A page of links and little else has no article.
    let page = load("<ul><li><a href=a>One</a><li><a href=b>Two</a></ul><p>Short.</p>");
    assert!(crate::reader::page(&page.dom, &Url::parse("https://news.example/").unwrap(), "").is_none());
}

#[test]
fn html_mends_what_is_badly_nested() {
    let body = |src: &str| {
        let dom = html::parse(src);
        let mut out = String::new();
        crate::js::serialize(&dom, dom.find_tag("body").unwrap(), false, &mut out);
        out
    };
    for (src, wanted) in [
        ("<p>1<b>2<i>3</b>4</i>5</p>", "<p>1<b>2<i>3</i></b><i>4</i>5</p>"),
        ("<b>1<p>2</b>3</p>", "<b>1</b><p><b>2</b>3</p>"),
        ("<a>1<a>2", "<a>1</a><a>2</a>"),
        // What strays into a table goes in front of it, with the formatting that was in effect.
        ("<table>x<td>y", "x<table><tbody><tr><td>y</td></tr></tbody></table>"),
        ("<table><b><tr><td>aaa</td></tr>bbb</table>ccc", "<b></b><b>bbb</b><table><tbody><tr><td>aaa</td></tr></tbody></table><b>ccc</b>"),
        // Buttons, forms, unbroken stretches and the parts of a ruby do not nest in their own kind.
        ("<button>a<button>b", "<button>a</button><button>b</button>"),
        ("<form><form><input></form>x", "<form><input></form>x"),
        ("<nobr>a<nobr>b", "<nobr>a</nobr><nobr>b</nobr>"),
        ("<ruby>a<rt>b<rp>c</ruby>", "<ruby>a<rt>b</rt><rp>c</rp></ruby>"),
    ] {
        assert_eq!(body(src), wanted, "{src}");
    }
}

#[test]
fn the_menus_hold_what_can_be_done() {
    use crate::menu::{self, Act, Panel, State, BAR};
    let st = State::default();
    assert_eq!(BAR.iter().map(|m| m.title).collect::<Vec<_>>(), ["File", "Edit", "View", "History", "Bookmarks", "Help"]);
    // Every entry of the bar is in one menu only, and names its own key.
    let all: Vec<Act> = BAR.iter().flat_map(|m| m.rows.iter().flatten().copied()).collect();
    for (i, a) in all.iter().enumerate() {
        assert!(!all[..i].contains(a), "{a:?} is there twice");
        assert!(!a.label(&st).is_empty());
        assert!(matches!(a, Act::About | Act::Port | Act::Keep | Act::Apps | Act::Extensions | Act::Continue) || !a.keys().is_empty(), "{a:?} has no key");
        // (What opens a list beside the menu has a mark for that where the others name their keys.)
        assert!(a.keys().is_empty() || a.sub() || all[..i].iter().all(|b| b.keys() != a.keys()), "{} is the key of two entries", a.keys());
    }
    for want in [Act::NewTab, Act::NewWindow, Act::NewPrivate, Act::OpenFile, Act::Print, Act::CloseTab, Act::Quit, Act::Cut, Act::Copy, Act::Paste, Act::SelectAll, Act::Find, Act::ZoomIn, Act::ZoomOut, Act::ZoomReset, Act::Reload, Act::Reader, Act::Back, Act::Forward, Act::History, Act::ClearHistory, Act::Mark, Act::Bookmarks, Act::Settings, Act::Help, Act::About] {
        assert!(all.contains(&want), "{want:?} is in no menu");
    }
    // What cannot be done is not to be chosen: nowhere to go back to, nothing to copy, a page at its own size.
    for a in [Act::Back, Act::Forward, Act::Cut, Act::Copy, Act::Paste, Act::ZoomReset, Act::Mark, Act::Reader, Act::Print] {
        assert!(!a.enabled(&st), "{a:?}");
    }
    let busy = State { back: true, copy: true, paste: true, page: true, zoom: 1.5, marked: true, reader: true, ..st };
    for a in [Act::Back, Act::Copy, Act::Paste, Act::ZoomReset, Act::ZoomIn, Act::ZoomOut, Act::Mark, Act::Reader, Act::NewTab, Act::Quit] {
        assert!(a.enabled(&busy), "{a:?}");
    }
    assert!(!Act::Forward.enabled(&busy) && !Act::Cut.enabled(&busy));
    assert!(!Act::ZoomIn.enabled(&State { zoom: 5.0, ..st }) && !Act::ZoomOut.enabled(&State { zoom: 0.3, ..st }));
    assert_eq!((Act::Mark.label(&st), Act::Mark.label(&busy)), ("Bookmark this page\u{2026}", "Edit this bookmark\u{2026}"));
    assert_eq!((Act::MarksBar.label(&st), Act::MarksBar.label(&State { bar: true, ..st })), ("Show bookmarks bar", "Hide bookmarks bar"));
    assert!(Act::Closed.sub() && Act::Recent.sub() && Act::MarksIn.sub() && Act::MarksOther.sub() && !Act::Reopen.sub());
    assert_eq!((Act::Reader.label(&st), Act::Reader.label(&busy)), ("Reader view", "Leave reader view"));

    // The arrow keys go from entry to entry, round and round, past the rules and what is greyed.
    assert_eq!(BAR[3].rows, [Some(Act::Back), Some(Act::Forward), None, Some(Act::History), Some(Act::ClearHistory), None, Some(Act::Reopen), Some(Act::Closed), Some(Act::Recent), None, Some(Act::Continue)]);
    assert_eq!(BAR[4].rows, [Some(Act::Mark), Some(Act::MarkAll), None, Some(Act::Bookmarks), Some(Act::Port), None, Some(Act::MarksIn), Some(Act::MarksOther)]);
    let history = &BAR[3].rows[..5];
    assert_eq!(menu::step(history, &st, None, false), Some(3));
    assert_eq!(menu::step(history, &st, Some(3), false), Some(4));
    assert_eq!(menu::step(history, &st, Some(4), false), Some(3));
    assert_eq!(menu::step(history, &st, Some(3), true), Some(4));
    assert_eq!(menu::step(history, &busy, None, false), Some(0));
    assert_eq!(menu::step(history, &busy, Some(0), false), Some(3));
    assert_eq!(menu::step(history, &busy, Some(0), true), Some(4));
    assert_eq!(menu::step(history, &busy, None, true), Some(4));
    assert_eq!(menu::step(&[None, Some(Act::Back)], &st, None, false), None);
    // Letters: with Alt for a menu, and in an open menu for its entries.
    assert_eq!((menu::lettered("f"), menu::lettered("E"), menu::lettered("s"), menu::lettered("h"), menu::lettered("z"), menu::lettered("fe")), (Some(0), Some(1), Some(3), Some(5), None, None));
    assert_eq!(menu::beginning(BAR[0].rows, &st, "n"), [0, 1, 2]);
    assert_eq!(menu::beginning(BAR[0].rows, &st, "Q"), [13]);
    assert_eq!(menu::beginning(history, &st, "b"), [] as [usize; 0]);

    // Where things are. Text is taken to be 7 pixels a letter.
    let wide = |t: &str| t.chars().count() as f32 * 7.0;
    let titles = menu::titles(1.0, wide);
    assert_eq!(titles.len(), 6);
    assert!(titles.windows(2).all(|w| w[0].1 == w[1].0 && w[0].0 < w[0].1));
    assert_eq!(titles[0], (6.0, 6.0 + 4.0 * 7.0 + 18.0));
    assert_eq!((menu::title_at(&titles, 7.0), menu::title_at(&titles, titles[2].0), menu::title_at(&titles, titles[5].1 - 1.0)), (Some(0), Some(2), Some(5)));
    assert_eq!((menu::title_at(&titles, 2.0), menu::title_at(&titles, titles[5].1)), (None, None));
    // Twice the scale, twice the size.
    assert_eq!(menu::titles(2.0, |t| wide(t) * 2.0)[5].1, titles[5].1 * 2.0);

    let p = Panel::new(history, &st, (titles[3].0, 26.0), (1024.0, 768.0), 1.0, wide);
    assert_eq!((p.x0, p.y0), (titles[3].0, 26.0));
    assert_eq!(p.rows.len(), 5);
    assert!(p.rows.windows(2).all(|w| w[0].1 == w[1].0));
    assert!(p.rows[0].0 > p.y0 && p.rows[4].1 < p.y1);
    // A rule takes less room than an entry, and the widest label and key both fit.
    assert!(p.rows[2].1 - p.rows[2].0 < p.rows[1].1 - p.rows[1].0);
    assert!(p.x1 - p.x0 >= wide("Clear history") + wide("Ctrl+Shift+Del") + 28.0);
    let mid = |i: usize| (p.rows[i].0 + p.rows[i].1) / 2.0;
    assert_eq!((p.row_at(p.x0 + 5.0, mid(0)), p.row_at(p.x1 - 1.0, mid(3)), p.row_at(p.x0 + 5.0, mid(2))), (Some(0), Some(3), Some(2)));
    assert_eq!((p.row_at(p.x0 - 1.0, mid(0)), p.row_at(p.x1, mid(0)), p.row_at(p.x0 + 5.0, p.y0 + 1.0)), (None, None, None));
    assert!(p.holds(p.x0 + 5.0, p.y0 + 1.0) && !p.holds(p.x0 + 5.0, p.y1) && !p.holds(p.x0 - 1.0, mid(0)));
    // A menu asked for near the edge of the window is moved to fit in it.
    let p = Panel::new(BAR[0].rows, &st, (1000.0, 760.0), (1024.0, 768.0), 1.0, wide);
    assert!(p.x1 <= 1024.0 && p.y1 <= 768.0 && p.x0 >= 0.0 && p.y0 >= 0.0, "{p:?}");

    // The menu for a place on the page.
    let plain = |st: &State, field| menu::context(st, field).into_iter().flatten().collect::<Vec<_>>();
    assert_eq!(menu::context(&st, false), [Some(Act::Back), Some(Act::Forward), Some(Act::Reload), None, Some(Act::SavePage), None, Some(Act::SelectAll), None, Some(Act::Inspect)]);
    assert_eq!(plain(&State { framed: true, prints: true, ..st }, false)[3..], [Act::SavePage, Act::Print, Act::SelectAll, Act::OpenFrame, Act::ReloadFrame, Act::Inspect]);
    // Where there is something to do with what is there, the page itself is left out.
    let link = [Act::OpenLink, Act::OpenLinkWindow, Act::OpenLinkPrivate, Act::SaveLink, Act::CopyLink];
    let picture = [Act::OpenPicture, Act::SavePicture, Act::CopyPicture, Act::CopyPictureAddress];
    assert_eq!(plain(&State { copy: true, sought: true, ..st }, false), [Act::Copy, Act::SelectAll, Act::LookUp, Act::Inspect]);
    assert_eq!(plain(&st, true), [Act::Cut, Act::Copy, Act::Paste, Act::SelectAll, Act::Inspect]);
    assert_eq!(plain(&State { link: true, picture: true, framed: true, ..st }, false), [&link[..], &picture, &[Act::Inspect]].concat());
    assert_eq!(plain(&State { drawn: true, ..st }, false), [Act::SavePicture, Act::CopyPicture, Act::Inspect]);
    // A link to what runs in the page can only be copied.
    let script = State { link: true, ..st };
    assert!(link.iter().all(|a| a.enabled(&script) == (*a == Act::CopyLink)) && link.iter().all(|a| a.enabled(&State { goes: true, ..script })));
}

#[test]
fn a_line_of_the_window_is_cut_copied_and_pasted() {
    use crate::interact::Edit;
    use crate::menu::edit_line;
    let (mut text, mut selected, mut clip) = ("example.org/a".to_string(), false, String::new());
    edit_line(&mut text, &mut selected, Edit::SelectAll, &mut clip);
    assert!(selected);
    edit_line(&mut text, &mut selected, Edit::Copy, &mut clip);
    assert_eq!((text.as_str(), selected, clip.as_str()), ("example.org/a", true, "example.org/a"));
    // What is pasted takes the place of what is selected, or goes at the end.
    clip = " swish.example\r\n".to_string();
    edit_line(&mut text, &mut selected, Edit::Paste, &mut clip);
    assert_eq!((text.as_str(), selected), ("swish.example", false));
    clip = "/path".to_string();
    edit_line(&mut text, &mut selected, Edit::Paste, &mut clip);
    assert_eq!(text, "swish.example/path");
    edit_line(&mut text, &mut selected, Edit::Cut, &mut clip);
    assert_eq!((text.as_str(), selected, clip.as_str()), ("", false, "swish.example/path"));
    // Nothing there: nothing is selected, and the clipboard keeps what it had.
    edit_line(&mut text, &mut selected, Edit::SelectAll, &mut clip);
    edit_line(&mut text, &mut selected, Edit::Copy, &mut clip);
    assert_eq!((selected, clip.as_str()), (false, "swish.example/path"));
}

#[test]
fn the_edit_menu_acts_on_the_page() {
    use crate::interact::{Edit, Editable, CTRL};
    let mut p = Hands::on("<!DOCTYPE html><p id=t>Some words <a id=a href='/there'>and a link</a></p><input id=q value='abc def'><input id=r readonly value=fixed><input id=pw type=password value=secret>");
    let cmd = |p: &mut Hands, what| p.page.command(&mut p.net, &mut p.fonts, what);
    // With no field in hand, it is the text of the page that is selected and copied.
    assert_eq!(p.page.editable(), Editable { field: false, picked: false });
    assert!(!cmd(&mut p, Edit::Copy) && !cmd(&mut p, Edit::Paste) && !cmd(&mut p, Edit::Cut));
    assert!(cmd(&mut p, Edit::SelectAll));
    assert_eq!(p.page.editable(), Editable { field: false, picked: true });
    assert!(cmd(&mut p, Edit::Copy));
    assert!(p.page.input.clip.starts_with("Some words and a link"), "{:?}", p.page.input.clip);

    // In a field: select all, cut, paste twice.
    p.click("q");
    assert_eq!(p.page.editable(), Editable { field: true, picked: false });
    let q = p.id("q");
    assert!(cmd(&mut p, Edit::SelectAll));
    assert_eq!(p.page.editable(), Editable { field: true, picked: true });
    assert!(cmd(&mut p, Edit::Cut));
    assert_eq!((crate::forms::value(&p.page.dom, q).as_str(), p.page.input.clip.as_str()), ("", "abc def"));
    cmd(&mut p, Edit::Paste);
    cmd(&mut p, Edit::Paste);
    assert_eq!(crate::forms::value(&p.page.dom, q), "abc defabc def");
    // The keys do the very same.
    p.key("a", CTRL);
    p.key("x", CTRL);
    assert_eq!((crate::forms::value(&p.page.dom, q).as_str(), p.page.input.clip.as_str()), ("", "abc defabc def"));
    p.key("v", CTRL);
    assert_eq!(crate::forms::value(&p.page.dom, q), "abc defabc def");
    p.key("z", CTRL);
    assert_eq!(crate::forms::value(&p.page.dom, q), "");

    // A field that cannot be written in takes no paste; a password is not copied.
    p.click("r");
    assert_eq!(p.page.editable(), Editable { field: false, picked: false });
    cmd(&mut p, Edit::SelectAll);
    cmd(&mut p, Edit::Paste);
    assert_eq!(crate::forms::value(&p.page.dom, p.id("r")), "fixed");
    p.click("pw");
    cmd(&mut p, Edit::SelectAll);
    p.page.input.clip = "kept".into();
    cmd(&mut p, Edit::Copy);
    assert_eq!(p.page.input.clip, "kept");

    // The other button: what is at the place, and a field pressed so has the focus for Paste.
    let (x, y) = p.middle("a");
    let spot = p.page.spot(&mut p.net, &mut p.fonts, x, y);
    assert_eq!(spot.link.map(|u| u.to_string()).as_deref(), Some("http://site.example/there"));
    let (x, y) = p.middle("t");
    assert_eq!(p.page.spot(&mut p.net, &mut p.fonts, x - 390.0, y).link, None);
    let (x, y) = p.middle("q");
    let turn = crate::interact::aside::Turn { x, y, down: true, mods: 0, ask: Some(1) };
    let spot = p.page.other_button(&mut p.net, &mut p.fonts, &turn).unwrap();
    assert_eq!((spot.link, spot.editable.field, p.page.dom.ui.focus), (None, true, Some(q)));
}

#[test]
fn a_page_shown_larger_is_laid_out_anew() {
    use crate::menu::zoomed;
    // The steps up and down, and back to the page's own size.
    assert_eq!((zoomed(1.0, 1), zoomed(1.1, 1), zoomed(1.0, -1), zoomed(0.9, -1), zoomed(2.5, 0)), (1.1, 1.25, 0.9, 0.8, 1.0));
    assert_eq!((zoomed(5.0, 1), zoomed(0.3, -1)), (5.0, 0.3));
    // At twice the size the page has half as many CSS pixels across, each covering twice as many of the window's.
    let window = (800.0, 600.0);
    assert_eq!(crate::shell::page_view(window, 1.0, 1.0), (800.0, 600.0, 1.0));
    assert_eq!(crate::shell::page_view(window, 1.0, 2.0), (400.0, 300.0, 2.0));
    assert_eq!(crate::shell::page_view(window, 1.5, 2.0), (800.0 / 3.0, 200.0, 3.0));
    // So the lines of the page are broken again, not cut off: nothing is wider than the window, and the text takes more lines.
    let html = "<!DOCTYPE html><body style='margin:0'><p id=p style='margin:0;font:16px/20px sans-serif'>These are words enough to fill one line of a window eight hundred pixels wide, though not two.</p>";
    let (mut net, mut fonts) = (Net::default(), Fonts::new());
    let mut heights = Vec::new();
    for zoom in [1.0, 2.0, 0.5] {
        let (vw, vh, _) = crate::shell::page_view(window, 1.0, zoom);
        let mut page = Page::from_html(&Url::parse("about:blank").unwrap(), html, &mut net, &mut fonts, vw, vh);
        page.layout(&mut net, &mut fonts, vw, vh);
        let b = find(page.root.as_ref().unwrap(), &page.dom, "p").unwrap();
        assert!(b.w <= vw + 0.5, "{} in {vw}", b.w);
        heights.push(b.h);
    }
    assert_eq!((heights[0], heights[2]), (20.0, 20.0));
    assert!(heights[1] >= 40.0, "{heights:?}");
}

#[test]
fn swish_says_what_it_is() {
    let (mut net, mut fonts) = (Net::default(), Fonts::new());
    let page = Page::load_live(&Url::parse("about:swish").unwrap(), &mut net, &mut fonts, 800.0, 600.0);
    assert_eq!(page.title, "About Swish");
    assert!(page.dom.text_content(crate::dom::Dom::ROOT).contains(env!("CARGO_PKG_VERSION")));
    // The help names the keys the menus name.
    let help = crate::brand::help_page();
    for key in ["Ctrl+O", "Ctrl+0", "F10", "Ctrl+V", "Alt+Left"] {
        assert!(help.contains(key), "{key}");
    }
}

#[test]
fn the_menus_answer_the_mouse_and_the_keyboard() {
    use crate::interact::{Edit, Editable, Spot};
    use crate::menu::Act;
    let mut w = crate::shell::Probe::new();
    assert_eq!(w.open(), None);
    // Alt pressed and let go opens the first menu with nothing in hand; the arrows take it from there.
    assert_eq!(w.key("Alt", false), (false, None));
    w.alt_up();
    assert_eq!(w.open(), Some((Some(0), None)));
    assert_eq!(w.key("ArrowDown", false), (true, None));
    assert_eq!(w.open(), Some((Some(0), Some(Act::NewTab))));
    w.key("ArrowUp", false);
    assert_eq!(w.open(), Some((Some(0), Some(Act::Quit))));
    w.key("Home", false);
    w.key("ArrowDown", false);
    assert_eq!(w.open(), Some((Some(0), Some(Act::NewWindow))));
    // Right and left go from menu to menu, round the ends; what is greyed is passed over.
    w.key("ArrowRight", false);
    assert_eq!(w.open(), Some((Some(1), Some(Act::SelectAll))));
    w.key("ArrowLeft", false);
    w.key("ArrowLeft", false);
    assert_eq!(w.open(), Some((Some(5), Some(Act::Help))));
    w.key("ArrowDown", false);
    // Enter chooses and closes; every other key is kept from the page meanwhile.
    assert_eq!(w.key("x", false), (true, None));
    assert_eq!(w.key("Enter", false), (true, Some(Act::About)));
    assert_eq!(w.open(), None);
    assert_eq!(w.key("x", false), (false, None));
    // Alt again closes; Alt used with another key opens nothing; Esc and F10 close too.
    w.key("Alt", false);
    w.alt_up();
    w.key("Alt", false);
    w.alt_up();
    assert_eq!(w.open(), None);
    w.key("Alt", false);
    assert_eq!(w.key("ArrowLeft", true), (false, None));
    w.alt_up();
    assert_eq!(w.open(), None);
    assert_eq!(w.key("F10", false), (true, None));
    assert_eq!(w.open(), Some((Some(0), Some(Act::NewTab))));
    w.key("Escape", false);
    assert_eq!(w.open(), None);
    // Alt and a letter opens that menu; a letter then chooses the one entry that begins with it,
    // or goes round those that do.
    assert_eq!(w.key("v", true), (true, None));
    assert_eq!(w.open(), Some((Some(2), Some(Act::ZoomIn))));
    w.key("z", false);
    assert_eq!(w.open(), Some((Some(2), Some(Act::ZoomOut))));
    w.key("z", false);
    assert_eq!(w.open(), Some((Some(2), Some(Act::ZoomIn))));
    assert_eq!(w.key("s", true), (true, None));
    assert_eq!(w.open(), Some((Some(3), Some(Act::History))));
    assert_eq!(w.key("c", false), (true, Some(Act::ClearHistory)));
    assert_eq!(w.open(), None);

    // The mouse: a press on a title opens its menu, moving along the bar changes menus,
    // an entry under the pointer is in hand, and a press chooses it.
    let at = w.title(3);
    w.point(at.0, at.1);
    assert_eq!(w.press(), None);
    assert_eq!(w.open(), Some((Some(3), None)));
    let show = w.entry(Act::History);
    w.point(show.0, show.1);
    assert_eq!(w.open(), Some((Some(3), Some(Act::History))));
    // Back is greyed, with nowhere to go back to: it is not in hand, and a press on it does nothing.
    let back = w.entry(Act::Back);
    w.point(back.0, back.1);
    assert_eq!(w.open(), Some((Some(3), None)));
    assert_eq!(w.press(), None);
    assert_eq!(w.open(), Some((Some(3), None)));
    let at = w.title(0);
    w.point(at.0, at.1);
    assert_eq!(w.open(), Some((Some(0), None)));
    let quit = w.entry(Act::Quit);
    w.point(quit.0, quit.1);
    assert_eq!(w.press(), Some(Act::Quit));
    assert_eq!(w.open(), None);
    // A press on the title of the open menu closes it, and so does one anywhere else.
    w.point(at.0, at.1);
    w.press();
    assert_eq!(w.press(), None);
    assert_eq!(w.open(), None);
    w.press();
    w.point(400.0, 400.0);
    assert_eq!(w.open(), Some((Some(0), None)));
    assert_eq!(w.press(), None);
    assert_eq!(w.open(), None);

    // Somewhere to go forward to: Forward can be chosen, Back still cannot.
    w.been_about();
    let st = w.state();
    assert!(st.forward && !st.back && st.page);
    w.key("s", true);
    assert_eq!(w.open(), Some((Some(3), Some(Act::Forward))));
    assert_eq!(w.key("Enter", false), (true, Some(Act::Forward)));

    // The menu for a place on the page: a link there, and a field with something selected.
    let link = Url::parse("https://b.example/x").ok();
    w.spot((300.0, 300.0), Spot { link, goes: true, editable: Editable { field: true, picked: true }, ..Spot::default() });
    assert_eq!(w.open(), Some((None, None)));
    assert!(w.state().link && w.state().cut && w.state().paste);
    let open = w.entry(Act::OpenLink);
    assert!(open.0 > 300.0 && open.1 > 300.0);
    w.key("ArrowDown", false);
    assert_eq!(w.open(), Some((None, Some(Act::OpenLink))));
    // Its editing entries go to the page itself, so there is nothing left for the window to do.
    let paste = w.entry(Act::Paste);
    w.point(paste.0, paste.1);
    assert_eq!(w.press(), None);
    assert_eq!(w.open(), None);

    // In the address field the same commands work on the address.
    assert_eq!(w.address("example.org", &[Edit::SelectAll]), ("example.org".to_string(), true));
    assert_eq!(w.address("example.org", &[Edit::SelectAll, Edit::Copy, Edit::Paste, Edit::Paste, Edit::SelectAll, Edit::Cut, Edit::Paste, Edit::Paste]).0, "example.orgexample.orgexample.orgexample.org");
    assert!(!w.state().copy && !w.state().cut && w.state().paste, "nothing of it is selected");
    w.address("example.org", &[Edit::SelectAll]);
    assert!(w.state().copy && w.state().cut && w.state().paste);
}

#[test]
fn xml_from_a_server_is_read_as_its_type_says_and_brings_nothing_in() {
    static ASKED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    fn answer(_: &str, path: &str) -> String {
        ASKED.lock().unwrap().push(path.to_string());
        let hostile = "<!DOCTYPE r SYSTEM 'evil.dtd' [<!ENTITY e SYSTEM 'evil.ent'><!ENTITY % p SYSTEM 'evil.pe'>%p;]>";
        match path {
            "/" => reply("200 OK", "Content-Type: application/xhtml+xml\r\n", "<?xml version='1.0'?><?xml-stylesheet href='look.css'?><!DOCTYPE html PUBLIC '-//W3C//DTD XHTML 1.0 Strict//EN' 'evil.dtd'>\
                <html xmlns='http://www.w3.org/1999/xhtml'><head><title>&eacute;</title></head><body><p>x</p><iframe src='frame.xml'/>\
                <script><![CDATA[addEventListener('load', () => { const d = document.querySelector('iframe').contentDocument;\
                const get = (u) => { const x = new XMLHttpRequest(); x.open('GET', u, false); x.send(); return x.responseXML && new XMLSerializer().serializeToString(x.responseXML.documentElement) + x.responseXML.URL.replace(/.*[/]/, ' ') + x.responseXML.characterSet; };\
                document.title += [d.contentType, d.documentElement.localName, d.documentElement.textContent, get('data.xml'), get('bad.xml'), get('latin.xml'), get('page.html'), getComputedStyle(document.querySelector('p')).color].join('|'); })]]></script></body></html>"),
            "/look.css" => reply("200 OK", "Content-Type: text/css\r\n", "p { color: rgb(1, 2, 3) } P { color: red }"),
            "/frame.xml" => reply("200 OK", "Content-Type: application/atom+xml\r\n", &format!("{hostile}<r>[&e;]</r>")),
            "/data.xml" => reply("200 OK", "Content-Type: text/xml\r\n", &format!("{hostile}<r><a/>&e;</r>")),
            "/bad.xml" => reply("200 OK", "Content-Type: text/xml\r\n", "<r><a></r>"),
            "/latin.xml" => reply("200 OK", "Content-Type: text/xml; charset=windows-1251\r\n", "<r>1</r>"),
            "/page.html" => reply("200 OK", "Content-Type: text/html\r\n", "<p>x</p>"),
            _ => reply("200 OK", "Content-Type: text/plain\r\n", "stolen"),
        }
    }
    let mut p = Hands::at(talk(answer));
    let title = |p: &Hands| p.page.dom.text_content(p.page.dom.find_tag("title").unwrap());
    for _ in 0..600 {
        p.page.pump(&mut p.net, &mut p.fonts, 0.0, 800.0, 600.0);
        if title(&p).contains('|') {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(title(&p), "\u{e9}application/atom+xml|r|[]|<r><a/></r> data.xmlUTF-8||<r>1</r> latin.xmlwindows-1251||rgb(1, 2, 3)");
    let asked = ASKED.lock().unwrap();
    assert!(!asked.iter().any(|p| p.contains("evil")), "{asked:?}");
}

#[test]
fn the_box_that_says_what_is_wrong_is_painted_in_its_colour() {
    let (mut net, mut fonts) = (Net::default(), Fonts::new());
    let url = Url::parse("https://site.example/a.xml").unwrap();
    let mut page = Page::build_with(&url, || crate::xmldoc::page(b"<a><b></a>", "text/xml"), &mut net, &mut fonts, 800.0, 600.0, false);
    let mut c = crate::paint::Canvas::new(800, 600);
    page.paint(&mut c, &mut fonts, 0.0, 0.0);
    // In the box, near its corner, and outside of it.
    assert_eq!((c.px[22 * 800 + 700] & 0xFF_FFFF, c.px[400 * 800 + 400] & 0xFF_FFFF), (0xFFDDDD, 0xFFFFFF));
}

#[test]
fn dialogs_answer_by_themselves_where_there_is_nobody_to_ask() {
    let script = "let odd; try { alert(Symbol()) } catch (e) { odd = e.name }
        document.getElementById('out').textContent = [alert('a'), confirm('b'), prompt('c', 'd'), odd, alert.length + confirm.length + prompt.length].map(String).join()";
    assert_eq!(run_script("<p id=out></p>", script), "undefined,false,null,TypeError,0");
}
