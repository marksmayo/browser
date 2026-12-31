//! Web fonts: `@font-face` rules, choosing the files a page needs, and fetching and unpacking them.

use crate::css::{ContentItem, Stylesheet, Tok};
use crate::dom::{Dom, NodeData};
use crate::font::Fonts;
use crate::net::Net;
use crate::style::StyleTree;
use crate::map::{HashMap, HashSet};
use std::rc::Rc;
use url::Url;

#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Url(String),
    /// A font installed on the system, by name.
    Local(String),
}

/// One `@font-face` rule.
#[derive(Clone, Debug, PartialEq)]
pub struct FontRule {
    pub family: String,
    pub sources: Vec<Source>,
    /// The weights the face covers: a single one, or the range of a variable font.
    pub weight: (u16, u16),
    pub italic: bool,
    /// The characters the face is for; empty means all.
    pub ranges: Rc<[(u32, u32)]>,
}

fn weight_of(t: &Tok) -> Option<u16> {
    match t {
        Tok::Num(n, _) => Some(n.clamp(1.0, 1000.0) as u16),
        Tok::Ident(s) if s.eq_ignore_ascii_case("normal") => Some(400),
        Tok::Ident(s) if s.eq_ignore_ascii_case("bold") => Some(700),
        _ => None,
    }
}

/// "u+0025-00ff", "u+4??" or "u+a5".
fn range_of(s: &str) -> Option<(u32, u32)> {
    let s = s.get(2..)?;
    let hex = |s: &str| u32::from_str_radix(s, 16).ok();
    if s.contains('?') {
        return Some((hex(&s.replace('?', "0"))?, hex(&s.replace('?', "f"))?));
    }
    match s.split_once('-') {
        Some((a, b)) => Some((hex(a)?, hex(b)?)),
        None => hex(s).map(|c| (c, c)),
    }
}

/// The contents of an `@font-face` rule.
pub fn parse_rule(body: &[Tok]) -> Option<FontRule> {
    let mut rule = FontRule { family: String::new(), sources: Vec::new(), weight: (400, 400), italic: false, ranges: Rc::from([]) };
    for d in body.split(|t| matches!(t, Tok::Semi)) {
        let mut toks = d.iter().filter(|t| !matches!(t, Tok::Ws));
        let (Some(Tok::Ident(name)), Some(Tok::Colon)) = (toks.next(), toks.next()) else { continue };
        let v: Vec<&Tok> = toks.collect();
        match name.to_ascii_lowercase().as_str() {
            "font-family" => {
                rule.family = v.iter().filter_map(|t| if let Tok::Str(s) | Tok::Ident(s) = t { Some(s.to_ascii_lowercase()) } else { None }).collect::<Vec<_>>().join(" ");
            }
            "src" => {
                // A later src descriptor replaces an earlier one.
                let mut sources = Vec::new();
                for part in v.split(|t| matches!(t, Tok::Comma)) {
                    let known = part[1.min(part.len())..].iter().all(|t| match t {
                        Tok::Function(f, args) if f == "format" => args.iter().all(|a| match a {
                            Tok::Str(s) | Tok::Ident(s) => {
                                let s = s.to_ascii_lowercase();
                                ["woff2", "woff", "truetype", "opentype"].contains(&s.trim_end_matches("-variations"))
                            }
                            _ => true,
                        }),
                        Tok::Function(f, args) if f == "tech" => args.iter().all(|a| !matches!(a, Tok::Ident(s) if s.starts_with("color") || s == "incremental")),
                        _ => true,
                    });
                    match part.first() {
                        Some(Tok::Url(u)) if known => sources.push(Source::Url(u.clone())),
                        Some(Tok::Function(f, args)) if f == "local" => {
                            let name = args.iter().filter_map(|t| if let Tok::Str(s) | Tok::Ident(s) = t { Some(s.to_ascii_lowercase()) } else { None }).collect::<Vec<_>>().join(" ");
                            sources.push(Source::Local(name));
                        }
                        _ => {}
                    }
                }
                rule.sources = sources;
            }
            "font-weight" => {
                if let Some(lo) = v.first().and_then(|t| weight_of(t)) {
                    let hi = v.get(1).and_then(|t| weight_of(t)).unwrap_or(lo);
                    rule.weight = (lo.min(hi), lo.max(hi));
                }
            }
            "font-style" => rule.italic = matches!(v.first(), Some(Tok::Ident(s)) if !s.eq_ignore_ascii_case("normal")),
            "unicode-range" => rule.ranges = v.iter().filter_map(|t| if let Tok::Ident(s) = t { range_of(s) } else { None }).collect(),
            _ => {}
        }
    }
    (!rule.family.is_empty() && !rule.sources.is_empty()).then_some(rule)
}

/// Unpack WOFF and WOFF2; other font files are used as they are.
fn unpack(bytes: Vec<u8>) -> Option<Vec<u8>> {
    match bytes.get(..4)? {
        b"wOF2" => wuff::decompress_woff2(&bytes).ok(),
        b"wOFF" => wuff::decompress_woff1(&bytes).ok(),
        b"OTTO" | b"true" | b"ttcf" | [0, 1, 0, 0] => Some(bytes),
        _ => None,
    }
}

/// Make the web fonts the styled document uses available to layout. Only faces whose characters
/// appear in text set in their family are fetched, several at a time.
pub fn ensure(fonts: &mut Fonts, net: &mut Net, sheets: &[Rc<Stylesheet>], styles: &StyleTree, dom: &Dom) {
    if sheets.iter().all(|s| s.fonts.is_empty()) {
        fonts.set_web(Vec::new());
        return;
    }
    fonts.set_web(sheets.iter().flat_map(|s| s.fonts.iter().cloned()).collect());

    // The characters set in each combination of family list, weight and slant.
    let mut used: HashMap<(usize, u16, bool), (Rc<[String]>, HashSet<char>)> = HashMap::default();
    let mut add = |st: &crate::style::Style, texts: &mut dyn Iterator<Item = &str>| {
        let key = (Rc::as_ptr(&st.font_family) as *const u8 as usize, st.font_weight, st.italic);
        let (_, set) = used.entry(key).or_insert_with(|| (st.font_family.clone(), HashSet::default()));
        for text in texts {
            for c in text.chars().filter(|c| !c.is_ascii()) {
                if set.insert(c) {
                    set.extend(c.to_uppercase().chain(c.to_lowercase()));
                }
            }
        }
    };
    for (n, st) in styles.styles.iter().enumerate() {
        let Some(st) = st else { continue };
        if st.display == crate::css::Display::None {
            continue;
        }
        let kids = dom.nodes[n].children.iter().filter_map(|&c| if let NodeData::Text(t) = &dom.nodes[c].data { Some(t.as_str()) } else { None });
        let mut texts = kids.filter(|t| !t.trim().is_empty()).peekable();
        let field = dom.element(n).filter(|e| matches!(e.tag.as_str(), "input" | "textarea" | "select"));
        if texts.peek().is_some() || field.is_some() || st.display == crate::css::Display::ListItem {
            let extra = field.map(|e| [e.attr("value").unwrap_or(""), e.attr("placeholder").unwrap_or("")]).unwrap_or_default();
            add(st, &mut texts.chain(extra));
        }
    }
    for (n, st) in styles.before.iter().chain(&styles.after) {
        let Some(items) = &st.content else { continue };
        let mut texts = items.iter().filter_map(|i| match i {
            ContentItem::Str(s) => Some(s.as_str()),
            ContentItem::Attr(a) => dom.element(*n).and_then(|e| e.attr(a)),
            ContentItem::Counter(..) | ContentItem::Counters(..) => Some("0123456789"),
            ContentItem::Quote(..) => Some("\u{201C}\u{201D}\u{2018}\u{2019}"),
            ContentItem::Image(_) => None,
        });
        add(st, &mut texts);
    }

    let mut wanted: Vec<usize> = Vec::new();
    for ((_, weight, italic), (families, chars)) in &used {
        fonts.web_needed(families, *weight, *italic, chars, &mut wanted);
    }
    wanted.sort_unstable();
    wanted.dedup();
    // Try each face's sources in turn: round by round, so a page's fonts arrive together.
    let mut round = 0;
    while !wanted.is_empty() {
        let mut remote: Vec<(usize, Url)> = Vec::new();
        wanted.retain(|&i| {
            match fonts.web_source(i, round) {
                None => {
                    fonts.provide(i, None);
                    return false;
                }
                Some(Source::Local(name)) => return !fonts.provide_local(i, &name),
                Some(Source::Url(u)) => {
                    if let Some(done) = fonts.web_known(&u) {
                        if done {
                            fonts.provide(i, Some(u));
                        }
                        return !done;
                    }
                    if let Ok(url) = Url::parse(&u) {
                        if !remote.iter().any(|(_, r)| *r == url) {
                            remote.push((i, url));
                        }
                    }
                }
            }
            true
        });
        let mut got: Vec<(String, Option<Vec<u8>>)> = Vec::new();
        let (web, near): (Vec<_>, Vec<_>) = remote.into_iter().map(|(_, u)| u).filter(|u| u.scheme() == "data" && !crate::csp::any() || crate::csp::font(u)).partition(|u| matches!(u.scheme(), "http" | "https"));
        for u in near {
            got.push((u.to_string(), net.fetch(&u).ok().and_then(|r| unpack(r.bytes))));
        }
        if !web.is_empty() {
            let queue = std::sync::Mutex::new(web.into_iter());
            let done = std::sync::Mutex::new(Vec::new());
            let (page, again) = (net.page.clone(), net.again);
            std::thread::scope(|scope| {
                for _ in 0..6 {
                    scope.spawn(|| {
                        // Text should not wait long for a font: after this the next family is used.
                        let mut net = Net { page: page.clone(), again, patience: Some(std::time::Duration::from_secs(4)), ..Net::default() };
                        loop {
                            let Some(u) = queue.lock().unwrap().next() else { break };
                            let t = std::time::Instant::now();
                            let file = net.fetch(&u).ok().filter(|r| r.status == 200);
                            let fetched = t.elapsed().as_millis();
                            let data = file.and_then(|r| unpack(r.bytes));
                            if std::env::var_os("BROWSER_TRACE").is_some() {
                                eprintln!("[trace] font: {fetched} ms to fetch, {} ms to unpack: {u}", t.elapsed().as_millis() - fetched);
                            }
                            done.lock().unwrap().push((u.to_string(), data));
                        }
                    });
                }
            });
            got.extend(done.into_inner().unwrap());
        }
        for (u, data) in got {
            fonts.remember(u, data);
        }
        wanted.retain(|&i| match fonts.web_source(i, round) {
            Some(Source::Url(u)) => {
                let ok = fonts.web_known(&u) == Some(true);
                if ok {
                    fonts.provide(i, Some(u));
                }
                !ok
            }
            _ => true,
        });
        round += 1;
    }
}
