//! Web fonts: `@font-face` rules, choosing the files a page needs, and fetching and unpacking them.

use crate::css::{ContentItem, Stylesheet, Tok};
use crate::dom::{Dom, NodeData};
use crate::font::Fonts;
use crate::net::Net;
use crate::style::StyleTree;
use crate::map::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};
use url::Url;

#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Url(String),
    /// A font installed on the system, by name.
    Local(String),
}

/// `font-display`: what is shown while a font is on its way (CSS Fonts 4, 4.9).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Display {
    #[default]
    Auto,
    Block,
    Swap,
    Fallback,
    Optional,
}

impl Display {
    const NAMES: [(&'static str, Display); 5] = [("auto", Display::Auto), ("block", Display::Block), ("swap", Display::Swap), ("fallback", Display::Fallback), ("optional", Display::Optional)];

    pub fn name(self) -> &'static str {
        Display::NAMES.iter().find(|n| n.1 == self).map_or("auto", |n| n.0)
    }

    /// How long the text is not seen while its font is awaited, and after how long the font is no longer wanted.
    pub fn periods(self) -> (Duration, Option<Duration>) {
        let ms = Duration::from_millis;
        match self {
            Display::Auto | Display::Block => (ms(3000), None),
            Display::Swap => (ms(0), None),
            Display::Fallback => (ms(100), Some(ms(3100))),
            Display::Optional => (ms(100), Some(ms(100))),
        }
    }
}

/// How far a face has got.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stage {
    Unloaded,
    Loading,
    Loaded,
    Failed,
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
    pub display: Display,
    /// What `font-feature-settings` in the rule turns on and off.
    pub features: Rc<[crate::look::Feature]>,
}

impl FontRule {
    /// Its descriptors as `FontFace` tells them.
    pub fn weights(&self) -> String {
        match self.weight {
            (400, 400) => "normal".to_string(),
            (700, 700) => "bold".to_string(),
            (a, b) if a == b => a.to_string(),
            (a, b) => format!("{a} {b}"),
        }
    }

    pub fn range(&self) -> String {
        if self.ranges.is_empty() {
            return "U+0-10FFFF".to_string();
        }
        self.ranges.iter().map(|&(a, b)| if a == b { format!("U+{a:X}") } else { format!("U+{a:X}-{b:X}") }).collect::<Vec<_>>().join(", ")
    }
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
    let mut rule = FontRule { family: String::new(), sources: Vec::new(), weight: (400, 400), italic: false, ranges: Rc::from([]), display: Display::Auto, features: Rc::from([]) };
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
                        Tok::Function(f, args) if f == "tech" => args.iter().all(|a| !matches!(a, Tok::Ident(s) if s.eq_ignore_ascii_case("color-svg") || s.eq_ignore_ascii_case("palettes") || s.eq_ignore_ascii_case("incremental"))),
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
            "font-display" => {
                if let [Tok::Ident(w)] = v[..] {
                    if let Some(d) = Display::NAMES.iter().find(|n| w.eq_ignore_ascii_case(n.0)) {
                        rule.display = d.1;
                    }
                }
            }
            "font-feature-settings" => {
                let v: Vec<Tok> = v.into_iter().cloned().collect();
                rule.features = crate::look::settings(&v).unwrap_or_else(|| rule.features.clone());
            }
            "unicode-range" => rule.ranges = v.iter().filter_map(|t| if let Tok::Ident(s) = t { range_of(s) } else { None }).collect(),
            _ => {}
        }
    }
    (!rule.family.is_empty() && !rule.sources.is_empty()).then_some(rule)
}

/// Unpack WOFF and WOFF2; other font files are used as they are.
pub fn unpack(bytes: Vec<u8>) -> Option<Vec<u8>> {
    match bytes.get(..4)? {
        b"wOF2" => wuff::decompress_woff2(&bytes).ok(),
        b"wOFF" => wuff::decompress_woff1(&bytes).ok(),
        b"OTTO" | b"true" | b"ttcf" | [0, 1, 0, 0] => Some(bytes),
        _ => None,
    }
}

/// Fonts that are fetched while the page goes on, and how they come back.
pub struct Coming {
    tx: Sender<(String, Option<Vec<u8>>)>,
    rx: Receiver<(String, Option<Vec<u8>>)>,
    /// The addresses that have not answered yet.
    pub out: HashSet<String>,
}

impl Default for Coming {
    fn default() -> Coming {
        let (tx, rx) = std::sync::mpsc::channel();
        Coming { tx, rx, out: HashSet::default() }
    }
}

impl Coming {
    /// What has arrived.
    pub fn arrived(&mut self) -> Vec<(String, Option<Vec<u8>>)> {
        let got: Vec<_> = self.rx.try_iter().collect();
        for g in &got {
            self.out.remove(&g.0);
        }
        got
    }
}

/// Fetch one font file and unpack it.
fn fetch(net: &mut Net, u: &Url) -> Option<Vec<u8>> {
    let t = Instant::now();
    let file = net.fetch_for("font", u).ok().filter(|r| r.status == 200 || !matches!(u.scheme(), "http" | "https"));
    let fetched = t.elapsed().as_millis();
    let data = file.and_then(|r| unpack(r.bytes));
    if std::env::var_os("BROWSER_TRACE").is_some() {
        eprintln!("[trace] font: {fetched} ms to fetch, {} ms to unpack: {u}", t.elapsed().as_millis() - fetched);
    }
    data
}

fn allowed(u: &Url) -> bool {
    u.scheme() == "data" && !crate::csp::any() || crate::csp::font(u)
}

/// Have a face loaded while the page goes on: what lies on this machine at once, the rest when it comes.
pub fn start(fonts: &mut Fonts, net: &mut Net, i: usize) {
    for n in 0.. {
        match fonts.web_source(i, n) {
            None => return fonts.provide(i, None),
            Some(Source::Local(name)) => {
                if fonts.provide_local(i, &name) {
                    return;
                }
            }
            Some(Source::Url(u)) => {
                match (fonts.web_known(&u), Url::parse(&u).ok().filter(allowed)) {
                    (Some(true), _) => return fonts.provide(i, Some(u)),
                    (Some(false), _) | (None, None) => continue,
                    (None, Some(url)) if matches!(url.scheme(), "http" | "https") => {
                        fonts.await_web(i);
                        if fonts.coming.out.insert(u.clone()) {
                            let (tx, page, again, refer, client) = (fonts.coming.tx.clone(), net.page.clone(), net.again, net.refer, crate::service::here());
                            std::thread::spawn(move || {
                                let mut net = Net { page, again, refer, client, ..Net::default() };
                                let _ = tx.send((u, fetch(&mut net, &url)));
                            });
                        }
                        return;
                    }
                    (None, Some(url)) => {
                        let data = fetch(net, &url);
                        let good = data.is_some();
                        fonts.remember(u.clone(), data);
                        if good && fonts.web_known(&u) == Some(true) {
                            return fonts.provide(i, Some(u));
                        }
                    }
                }
            }
        }
    }
}

/// Load a face that a script has made, or see how far it has got.
pub fn load(fonts: &mut Fonts, net: &mut Net, rule: FontRule) -> Stage {
    // It is among the page's faces for this only.
    let i = fonts.lend(rule);
    if fonts.patient {
        settle(fonts, net, vec![i]);
    } else {
        start(fonts, net, i);
    }
    fonts.give_back()
}

/// Take in the fonts that have arrived. Answers whether any did, so that the page is to be laid out
/// again, and whether text that was not shown is to be seen from now on.
pub fn news(fonts: &mut Fonts) -> (bool, bool) {
    let got = fonts.coming.arrived();
    let came = !got.is_empty();
    for (u, data) in got {
        fonts.remember(u, data);
    }
    (came, fonts.unveil())
}

/// Make the web fonts the styled document uses available to layout. Only faces whose characters
/// appear in text set in their family are fetched, several at a time.
pub fn ensure(fonts: &mut Fonts, net: &mut Net, sheets: &[Rc<Stylesheet>], styles: &StyleTree, dom: &Dom) {
    if sheets.iter().all(|s| s.fonts.is_empty()) && fonts.added.is_empty() {
        fonts.set_web(Vec::new());
        return;
    }
    let scripts = fonts.added.clone();
    fonts.set_web(sheets.iter().flat_map(|s| s.fonts.iter().cloned()).chain(scripts).collect());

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
    if !fonts.patient {
        return wanted.into_iter().for_each(|i| start(fonts, net, i));
    }
    settle(fonts, net, wanted);
}

/// Load faces and wait for them: what is drawn once is drawn with its fonts.
pub fn settle(fonts: &mut Fonts, net: &mut Net, mut wanted: Vec<usize>) {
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
        let (web, near): (Vec<_>, Vec<_>) = remote.into_iter().map(|(_, u)| u).filter(allowed).partition(|u| matches!(u.scheme(), "http" | "https"));
        for u in near {
            got.push((u.to_string(), fetch(net, &u)));
        }
        if !web.is_empty() {
            let queue = std::sync::Mutex::new(web.into_iter());
            let done = std::sync::Mutex::new(Vec::new());
            let (page, again, client) = (net.page.clone(), net.again, crate::service::here());
            std::thread::scope(|scope| {
                for _ in 0..6 {
                    scope.spawn(|| {
                        // Text should not wait long for a font: after this the next family is used.
                        let mut net = Net { page: page.clone(), again, client, patience: Some(std::time::Duration::from_secs(4)), ..Net::default() };
                        loop {
                            let Some(u) = queue.lock().unwrap().next() else { break };
                            let data = fetch(&mut net, &u);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(css: &str) -> Option<FontRule> {
        crate::css::parse_stylesheet(&format!("@font-face {{ {css} }}")).fonts.into_iter().next()
    }

    #[test]
    fn ranges_of_characters_are_read_in_their_three_forms() {
        assert_eq!(range_of("u+a5"), Some((0xA5, 0xA5)));
        assert_eq!(range_of("U+0025-00FF"), Some((0x25, 0xFF)));
        assert_eq!(range_of("u+4??"), Some((0x400, 0x4FF)));
        assert_eq!(range_of("U+??"), Some((0, 0xFF)));
        assert_eq!(range_of("u+1F600-1F64F"), Some((0x1F600, 0x1F64F)));
        assert_eq!(range_of("u+xyz"), None);
        assert_eq!(range_of("u+12-zz"), None);
        assert_eq!(range_of("u"), None);
        let r = rule("font-family: f; src: url(f.woff2); unicode-range: U+0-7F, U+3??, U+2014").unwrap();
        assert_eq!(&r.ranges[..], [(0, 0x7F), (0x300, 0x3FF), (0x2014, 0x2014)]);
        assert!(rule("font-family: f; src: url(f.woff2)").unwrap().ranges.is_empty(), "every character");
    }

    #[test]
    fn a_face_says_which_weights_and_slant_it_is() {
        let of = |css: &str| {
            let r = rule(&format!("font-family: f; src: url(f.woff2); {css}")).unwrap();
            (r.weight, r.italic)
        };
        assert_eq!(of(""), ((400, 400), false));
        assert_eq!(of("font-weight: bold; font-style: italic"), ((700, 700), true));
        assert_eq!(of("font-weight: normal; font-style: normal"), ((400, 400), false));
        assert_eq!(of("font-weight: 350"), ((350, 350), false));
        assert_eq!(of("font-weight: 200 800; font-style: oblique"), ((200, 800), true));
        assert_eq!(of("font-weight: 800 200"), ((200, 800), false), "either way round");
        assert_eq!(of("FONT-WEIGHT: BOLD; Font-Style: Italic"), ((700, 700), true));
        // Words that only mean something next to another weight are not for a face to say.
        assert_eq!(of("font-weight: bolder"), ((400, 400), false));
    }

    #[test]
    fn a_face_says_what_is_shown_while_it_is_awaited() {
        let of = |css: &str| rule(&format!("font-family: f; src: url(f.woff2); {css}")).unwrap().display;
        assert_eq!(of(""), Display::Auto);
        for (word, d) in Display::NAMES {
            assert_eq!((of(&format!("font-display: {word}")), d.name()), (d, word));
        }
        assert_eq!(of("font-display: SWAP"), Display::Swap);
        assert_eq!(of("font-display: swap; font-display: nonsense"), Display::Swap, "what is not understood changes nothing");
    }

    #[test]
    fn a_face_names_its_family_and_where_its_files_are() {
        let r = rule("font-family: \"Fira Sans\"; src: url(a.woff2) format(\"woff2\"), url(a.woff) format(\"woff\"), url(a.ttf) format(\"truetype\"), url(a.otf) format(opentype)").unwrap();
        assert_eq!(r.family, "fira sans");
        assert_eq!(r.sources, ["a.woff2", "a.woff", "a.ttf", "a.otf"].map(|u| Source::Url(u.into())));
        assert_eq!(rule("font-family: Fira   Sans; src: url(a.ttf)").unwrap().family, "fira sans");
        // Kinds of file that cannot be read are passed over, so that the next is tried.
        let r = rule("font-family: f; src: url(a.eot) format('embedded-opentype'), url(a.svg) format(svg), url(v.woff2) format('woff2-variations'), url(c.woff2) format(woff2) tech(color-COLRv1), url(s.woff2) tech(color-SVG), url(t.woff2) format(woff2) tech(variations), local(Some Font), local('Other')").unwrap();
        assert_eq!(r.sources, [Source::Url("v.woff2".into()), Source::Url("c.woff2".into()), Source::Url("t.woff2".into()), Source::Local("some font".into()), Source::Local("other".into())]);
        // The last src is the one that counts.
        assert_eq!(rule("font-family: f; src: url(old.ttf); src: url(new.ttf)").unwrap().sources, [Source::Url("new.ttf".into())]);
        // Without a family or without a usable file there is no face.
        assert_eq!(rule("src: url(a.ttf)"), None);
        assert_eq!(rule("font-family: f"), None);
        assert_eq!(rule("font-family: f; src: url(a.eot) format('embedded-opentype')"), None);
    }

    #[test]
    fn files_are_known_by_how_they_begin() {
        let plain = |start: &[u8]| [start, &[0u8; 20][..]].concat();
        for start in [&b"OTTO"[..], b"true", b"ttcf", &[0, 1, 0, 0]] {
            assert_eq!(unpack(plain(start)), Some(plain(start)), "{start:?} is used as it is");
        }
        assert_eq!(unpack(b"<!DOCTYPE html><title>Not found</title>".to_vec()), None);
        assert_eq!(unpack(b"wO".to_vec()), None);
        assert_eq!(unpack(Vec::new()), None);
        // Packed files that are not what they say come to nothing.
        assert_eq!(unpack(plain(b"wOF2")), None);
        assert_eq!(unpack(plain(b"wOFF")), None);
    }

    /// A folder with a page in it and copies of a font of this machine's, and the address of each.
    fn site(name: &str, html: &str, fonts: &[&str]) -> (Url, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("swish-webfont-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let font = crate::font::tests::a_font_file();
        for f in fonts {
            std::fs::copy(&font, dir.join(f)).unwrap();
        }
        std::fs::write(dir.join("junk.ttf"), "<!DOCTYPE html><title>Not found</title>").unwrap();
        std::fs::write(dir.join("index.html"), html).unwrap();
        (Url::from_file_path(dir.join("index.html")).unwrap(), dir)
    }

    #[test]
    fn a_page_fetches_the_fonts_its_text_is_set_in_and_no_others() {
        let html = "<!DOCTYPE html><style>\
            @font-face { font-family: mine; src: url(missing.ttf), url(junk.ttf), url(mine.ttf), url(spare.ttf) }\
            @font-face { font-family: greek; src: url(greek.ttf); unicode-range: U+370-3FF }\
            @font-face { font-family: cyrillic; src: url(cyrillic.ttf); unicode-range: U+400-4FF }\
            @font-face { font-family: unused; src: url(unused.ttf) }\
            @font-face { font-family: hidden; src: url(hidden.ttf) }\
            @font-face { font-family: marks; src: url(marks.ttf); unicode-range: U+2018-201D }\
            @font-face { font-family: field; src: url(field.ttf); unicode-range: U+3A9 }\
            @font-face { font-family: bold; font-weight: 700; src: url(bold.ttf) }\
            @font-face { font-family: bold; font-weight: 400; src: url(regular.ttf) }\
            @font-face { font-family: near; src: local(No Such Font Anywhere), local(Arial), local(Liberation Sans), local(DejaVu Sans), local(Helvetica), url(near.ttf) }\
            q::before { font-family: marks }\
            </style>\
            <p style='font-family: mine, serif'>Hello</p>\
            <p style='font-family: greek, serif'>\u{3b1}\u{3b2}</p>\
            <p style='font-family: cyrillic, serif'>plain</p>\
            <p style='font-family: hidden; display: none'>unseen</p>\
            <p><q>said</q></p>\
            <input style='font-family: field' placeholder='\u{3a9}'>\
            <p style='font-family: bold'>regular</p>\
            <p style='font-family: near'>local</p>";
        let files = ["mine.ttf", "spare.ttf", "greek.ttf", "cyrillic.ttf", "unused.ttf", "hidden.ttf", "marks.ttf", "field.ttf", "bold.ttf", "regular.ttf", "near.ttf"];
        let (url, dir) = site("page", html, &files);
        let (mut net, mut fonts) = (Net::default(), Fonts::new());
        let page = crate::page::Page::build(&url, html, &mut net, &mut fonts, 800.0, 600.0, false);
        let known = |file: &str| fonts.web_known(url.join(file).unwrap().as_str());
        // The files of a face are tried in the order they are written, as far as the first that can be used.
        assert_eq!([known("missing.ttf"), known("junk.ttf"), known("mine.ttf"), known("spare.ttf")], [Some(false), Some(false), Some(true), None]);
        assert_eq!(known("greek.ttf"), Some(true));
        assert_eq!(known("cyrillic.ttf"), None, "no letter of the text is one of its");
        assert_eq!(known("unused.ttf"), None);
        assert_eq!(known("hidden.ttf"), None, "what is not shown needs no font");
        assert_eq!(known("marks.ttf"), Some(true), "the quotation marks that are made up are text as well");
        assert_eq!(known("field.ttf"), Some(true), "and so is what a field says should be typed in it");
        assert_eq!([known("regular.ttf"), known("bold.ttf")], [Some(true), None], "only the weight that is used");
        assert_eq!(known("near.ttf"), None, "a font the machine has is not fetched");
        drop(page);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn text_in_a_font_that_came_is_set_in_it() {
        // The same text in a fixed-pitch system font, and in a web font that is this machine's serif.
        let html = "<!DOCTYPE html><style>@font-face { font-family: mine; src: url(mine.ttf) } @font-face { font-family: lost; src: url(lost.ttf) }\
            span { font-size: 20px }</style>\
            <span id=a style='font-family: mine, monospace'>Will it fit</span><br>\
            <span id=b style='font-family: serif'>Will it fit</span><br>\
            <span id=c style='font-family: lost, monospace'>Will it fit</span><br>\
            <span id=d style='font-family: monospace'>Will it fit</span>";
        let (url, dir) = site("text", html, &["mine.ttf"]);
        let (mut net, mut fonts) = (Net::default(), Fonts::new());
        let page = crate::page::Page::build(&url, html, &mut net, &mut fonts, 800.0, 600.0, false);
        let wide = |id: &str| {
            let n = page.dom.descendants(Dom::ROOT).into_iter().find(|&n| page.dom.element(n).is_some_and(|e| e.id.as_deref() == Some(id))).unwrap();
            crate::layout::rect_of(page.root.as_ref().unwrap(), &page.dom, n).unwrap()[0].2
        };
        assert!(wide("a") > 50.0);
        assert_eq!(wide("a"), wide("b"));
        assert_eq!(wide("c"), wide("d"), "a font that did not come leaves the text to the next family");
        assert!(wide("a") != wide("d"));
        std::fs::remove_dir_all(dir).ok();
    }
}
