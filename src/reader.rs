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
