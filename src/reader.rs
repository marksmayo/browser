//! Reader mode: the article of a page, by itself, set to be read.
use crate::dom::{Dom, NodeData, NodeId};
use url::Url;

/// Parts of a page that are around an article, not of it.
const AROUND: &[&str] = &["nav", "aside", "footer", "form", "script", "style", "noscript", "iframe", "button", "input", "select", "textarea", "svg", "canvas", "template", "dialog", "menu"];
/// Words in a class or an id that say the same.
const NOT_IT: &[&str] = &["comment", "share", "social", "related", "sidebar", "promo", "advert", "newsletter", "subscribe", "cookie", "popup", "breadcrumb", "pagination", "footer", "menu", "toolbar", "banner"];
/// What an article is made of: these are kept as they are, and other elements only for what is in them.
const KEPT: &[&str] = &[
    "p", "h1", "h2", "h3", "h4", "h5", "h6", "ul", "ol", "li", "dl", "dt", "dd", "blockquote", "pre", "code", "em", "strong", "b", "i", "u", "s", "a", "img", "figure", "figcaption", "br", "hr",
    "table", "thead", "tbody", "tfoot", "tr", "td", "th", "caption", "sub", "sup", "q", "cite", "abbr", "mark", "small", "kbd", "samp", "var", "time", "picture",
];

fn around(dom: &Dom, n: NodeId) -> bool {
    let Some(e) = dom.element(n) else { return false };
    if AROUND.contains(&e.tag.as_str()) || e.attr("hidden").is_some() || e.attr("aria-hidden") == Some("true") {
        return true;
    }
    // The page's own frame may be named anything: only what is inside it is judged by its name.
    let names = format!("{} {}", e.classes.join(" "), e.id.as_deref().unwrap_or("")).to_ascii_lowercase();
    !matches!(e.tag.as_str(), "body" | "html" | "main" | "article") && NOT_IT.iter().any(|w| names.contains(w))
}

/// The element that holds the article: the one whose paragraphs say most.
fn article(dom: &Dom) -> Option<NodeId> {
    let mut scores: crate::map::HashMap<NodeId, f32> = Default::default();
    'each: for n in dom.descendants(Dom::ROOT) {
        if !matches!(dom.tag(n), "p" | "pre" | "blockquote") {
            continue;
        }
        let mut up = dom.nodes[n].parent;
        while let Some(u) = up {
            if around(dom, u) {
                continue 'each;
            }
            up = dom.nodes[u].parent;
        }
        let text = dom.text_content(n);
        let len = text.trim().chars().count();
        if len < 25 {
            continue;
        }
        let score = 1.0 + text.matches(',').count() as f32 + (len as f32 / 100.0).min(3.0);
        // A paragraph speaks for what holds it, and half as loudly for what holds that.
        let mut share = score;
        let mut up = dom.nodes[n].parent;
        for _ in 0..3 {
            let Some(u) = up.filter(|&u| dom.element(u).is_some()) else { break };
            *scores.entry(u).or_default() += share;
            share /= 2.0;
            up = dom.nodes[u].parent;
        }
    }
    // An element marked as the article is taken at its word, if it says enough.
    let marked = |n: &NodeId| matches!(dom.tag(*n), "article" | "main");
    let best = |only_marked: bool| scores.iter().filter(|(n, _)| !only_marked || marked(n)).max_by(|a, b| a.1.total_cmp(b.1).then(b.0.cmp(a.0))).map(|(n, s)| (*n, *s));
    let (top, score) = best(false)?;
    if score < 8.0 {
        return None;
    }
    Some(best(true).filter(|m| m.1 >= score * 0.6).map_or(top, |m| m.0))
}

fn esc(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
}

fn write(dom: &Dom, n: NodeId, base: &Url, out: &mut String) {
    match &dom.nodes[n].data {
        NodeData::Text(t) => esc(t, out),
        NodeData::Element(e) => {
            if around(dom, n) {
                return;
            }
            let tag = e.tag.as_str();
            let kept = KEPT.contains(&tag);
            if kept {
                out.push('<');
                out.push_str(tag);
                let wanted: &[&str] = match tag {
                    "a" => &["href"],
                    "img" => &["src", "alt", "width", "height", "srcset", "sizes"],
                    "td" | "th" => &["colspan", "rowspan"],
                    "ol" => &["start", "reversed", "type"],
                    "time" => &["datetime"],
                    _ => &[],
                };
                for name in wanted {
                    let Some(v) = e.attr(name) else { continue };
                    // Addresses are made whole, since the page no longer stands where it did.
                    let whole = if matches!(*name, "href" | "src") { base.join(v.trim()).map(|u| u.to_string()).unwrap_or_default() } else { v.to_string() };
                    if *name == "href" && !matches!(whole.split(':').next(), Some("http" | "https" | "mailto" | "file")) {
                        continue;
                    }
                    out.push_str(&format!(" {name}=\""));
                    esc(&whole, out);
                    out.push('"');
                }
                out.push('>');
            }
            if matches!(tag, "img" | "br" | "hr") {
                return;
            }
            for &c in &dom.nodes[n].children {
                write(dom, c, base, out);
            }
            if kept {
                out.push_str(&format!("</{tag}>"));
            } else if matches!(tag, "div" | "section" | "header" | "address") {
                // What was a box of its own still parts what is before it from what is after.
                out.push_str("<br>");
            }
        }
        _ => {}
    }
}

const LOOK: &str = "<style>html{background:#f8f7f3}body{margin:0 auto;max-width:680px;padding:48px 24px 96px;font:19px/1.65 Georgia,'Times New Roman',serif;color:#22242c}\
h1{font:bold 34px/1.2 sans-serif;margin:0 0 10px;letter-spacing:-0.5px}h2,h3,h4,h5,h6{font-family:sans-serif;line-height:1.3;margin:1.6em 0 0.5em}\
.from{font:13px sans-serif;color:#7c7d84;margin:0 0 34px;padding-bottom:18px;border-bottom:1px solid #dddad2}.from a{color:inherit}\
p{margin:0 0 1.1em}a{color:#c2410c}img{max-width:100%;height:auto;border-radius:6px}figure{margin:1.6em 0}figcaption{font:13px sans-serif;color:#7c7d84;margin-top:6px}\
blockquote{margin:1.4em 0;padding-left:18px;border-left:3px solid #ff6b35;color:#55565e}pre{font:14px/1.5 monospace;background:#ebe9e3;padding:14px;border-radius:8px;white-space:pre-wrap}\
code{font-family:monospace;font-size:0.9em}table{border-collapse:collapse;font:15px sans-serif;margin:1.4em 0}td,th{border:1px solid #dddad2;padding:6px 10px}hr{border:0;border-top:1px solid #dddad2;margin:2em 0}</style>";

/// A page that shows only the article of this one, or nothing if it has none to speak of.
pub fn page(dom: &Dom, base: &Url, title: &str) -> Option<String> {
    let article = article(dom)?;
    let mut body = String::new();
    for &c in &dom.nodes[article].children {
        write(dom, c, base, &mut body);
    }
    let mut head = String::new();
    esc(title, &mut head);
    // The article's own heading is not said twice.
    let heading = if body.contains("<h1") { String::new() } else { format!("<h1>{head}</h1>") };
    let mut from = String::new();
    esc(base.as_str(), &mut from);
    let host = base.host_str().unwrap_or("this page");
    Some(format!("<!DOCTYPE html><meta charset=utf-8><title>{head}</title>{LOOK}{heading}<p class=from>From <a href=\"{from}\">{host}</a></p>{body}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: &str = "This is a sentence of the article, which goes on for a while, and then goes on some more so that it says enough to count.";

    fn read(html: &str) -> Option<String> {
        let dom = crate::html::parse(html);
        // Only what comes after the heading and the line that says where it is from.
        page(&dom, &Url::parse("http://site.test/dir/page.html").unwrap(), "A <Title> & more").map(|p| p.split_once("</p>").unwrap().1.to_string())
    }

    #[test]
    fn a_page_that_says_little_has_no_article() {
        assert_eq!(read(""), None);
        assert_eq!(read("<p>Short.</p><p>Also short.</p>"), None);
        assert_eq!(read(&format!("<p>{P}</p>")), None);
        // Nor is what stands around an article one, however much it says.
        assert_eq!(read(&format!("<nav><p>{P}</p><p>{P}</p><p>{P}</p></nav>")), None);
        assert_eq!(read(&format!("<div class='Comments-list'><p>{P}</p><p>{P}</p><p>{P}</p></div>")), None);
        assert_eq!(read(&format!("<div hidden><p>{P}</p><p>{P}</p><p>{P}</p></div>")), None);
        assert!(read(&format!("<div><p>{P}</p><p>{P}</p><p>{P}</p></div>")).is_some());
        // The page's own frame may be called anything.
        assert!(read(&format!("<body class='menu-open has-sidebar'><p>{P}</p><p>{P}</p><p>{P}</p>")).is_some());
    }

    #[test]
    fn the_article_is_kept_and_what_is_around_it_is_not() {
        let got = read(&format!(
            "<body><nav><a href=/>Home</a></nav><div id=content><h2>Heading</h2><p>{P}</p><aside>Aside</aside><p>{P}</p><div class=share-buttons>Share</div>\
             <p aria-hidden=true>Unseen</p><script>var script;</script><style>.style{{}}</style><form><input value=field></form><button>Press</button><p>{P}</p><ul><li>Item</ul></div><footer>Footer</footer>"
        ))
        .unwrap();
        assert_eq!(got, format!("<h2>Heading</h2><p>{P}</p><p>{P}</p><p>{P}</p><ul><li>Item</li></ul>"));
    }

    #[test]
    fn what_is_kept_is_kept_plainly() {
        let got = read(&format!(
            "<article><p>{P}</p><p>{P}</p><p>{P}</p>\
             <p class=lead style='color:red' onclick='x()' id=p1>a &lt; b &amp; \"c\"</p>\
             <p><a href='next.html#part' target=_blank onclick='x()'>rel</a><a href='//other.test/x'>scheme</a><a href='javascript:alert(1)'>js</a><a href='mailto:a@b.test'>mail</a><a name=anchor>none</a><a href='data:text/html,x'>data</a></p>\
             <img src='pic.png' alt='A \"pic\"' width=10 height=20 class=c onerror='x()'><span>span <font>font</font></span><div>div</div><section>section</section>\
             <table><tr><td colspan=2 bgcolor=red>cell</table><ol start=3 reversed class=c><li value=7>li</ol><time datetime=2026-12-31 class=c>today</time><br><hr></article>"
        ))
        .unwrap();
        let rest = got.strip_prefix(&format!("<p>{P}</p><p>{P}</p><p>{P}</p>")).unwrap();
        assert_eq!(
            rest,
            "<p>a &lt; b &amp; &quot;c&quot;</p>\
             <p><a href=\"http://site.test/dir/next.html#part\">rel</a><a href=\"http://other.test/x\">scheme</a><a>js</a><a href=\"mailto:a@b.test\">mail</a><a>none</a><a>data</a></p>\
             <img src=\"http://site.test/dir/pic.png\" alt=\"A &quot;pic&quot;\" width=\"10\" height=\"20\">span fontdiv<br>section<br>\
             <table><tbody><tr><td colspan=\"2\">cell</td></tr></tbody></table><ol start=\"3\" reversed=\"\"><li>li</li></ol><time datetime=\"2026-12-31\">today</time><br><hr>"
        );
    }

    #[test]
    fn the_page_is_headed_by_its_title_once() {
        let dom = crate::html::parse(&format!("<main><p>{P}</p><p>{P}</p><p>{P}</p></main>"));
        let base = Url::parse("https://www.site.test/a?b=1&c=2").unwrap();
        let page_ = page(&dom, &base, "A <Title> & more").unwrap();
        assert!(page_.starts_with("<!DOCTYPE html><meta charset=utf-8><title>A &lt;Title> &amp; more</title>"));
        assert!(page_.contains("<h1>A &lt;Title> &amp; more</h1><p class=from>From <a href=\"https://www.site.test/a?b=1&amp;c=2\">www.site.test</a></p><p>"));
        // An article with a heading of its own is not given another.
        let dom = crate::html::parse(&format!("<main><h1>Its own</h1><p>{P}</p><p>{P}</p><p>{P}</p></main>"));
        let page_ = page(&dom, &base, "Title").unwrap();
        assert_eq!(page_.matches("<h1").count(), 1);
        assert!(page_.contains("<h1>Its own</h1>"));
        // What it shows is itself a page that reads back the same.
        let again = crate::html::parse(&page_);
        assert_eq!(again.descendants(Dom::ROOT).into_iter().filter(|&n| again.tag(n) == "p").count(), 4);
    }

    #[test]
    fn the_element_marked_as_the_article_is_taken_at_its_word() {
        // The inner box says most, but the main element around it says nearly as much and more besides.
        let got = read(&format!("<main><div><p>{P}</p><p>{P}</p><p>{P}</p></div><p>Last, {P}</p></main>")).unwrap();
        assert!(got.ends_with(&format!("<p>Last, {P}</p>")), "{got}");
        // An article that says little beside the rest of the page is not it.
        let got = read(&format!("<article><p>{P}</p></article><div><p>{P}</p><p>{P}</p><p>{P}</p><p>Last, {P}</p></div>")).unwrap();
        assert!(got.ends_with(&format!("<p>Last, {P}</p>")) && got.matches("<p>").count() == 4, "{got}");
    }
}
