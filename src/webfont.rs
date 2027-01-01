//! Web fonts: `@font-face` rules, choosing the files a page needs, and fetching and unpacking them.

use crate::css::{ContentItem, Stylesheet, Tok};
use crate::look::{Look, Place, ITALIC};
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
    /// The weights the face covers: a single one, or the range of a variable font. And its widths, in
    /// percent, and how far it leans, in degrees.
    pub weight: (u16, u16),
    pub width: (f32, f32),
    pub slope: (f32, f32),
    /// Of which of these the rule says nothing, so that it is for a variable font to say.
    pub open: [bool; 3],
    /// The characters the face is for; empty means all.
    pub ranges: Rc<[(u32, u32)]>,
    pub display: Display,
    /// What `font-feature-settings` in the rule turns on and off.
    pub features: Rc<[crate::look::Feature]>,
    pub places: Rc<[Place]>,
    /// `size-adjust`, and what is to be instead of the font's own ascent, descent and line gap, in ems.
    pub size: f32,
    pub over: [Option<f32>; 3],
    /// The descriptors that `FontFace` tells, as they were given, in the order of `TOLD`.
    pub(crate) said: [Option<Rc<str>>; TOLD.len()],
}

/// The descriptors that scripts can ask for, and what those are that the rule does not have.
const TOLD: [(&str, &str); 11] = [
    ("font-weight", "normal"), ("font-style", "normal"), ("font-stretch", "normal"), ("font-display", "auto"), ("unicode-range", "U+0-10FFFF"), ("font-feature-settings", "normal"),
    ("font-variation-settings", "normal"), ("size-adjust", "100%"), ("ascent-override", "normal"), ("descent-override", "normal"), ("line-gap-override", "normal"),
];

/// The words that stand for a kind of font and not for one of that name.
pub fn generic(name: &str) -> bool {
    const WORDS: [&str; 13] = ["serif", "sans-serif", "monospace", "cursive", "fantasy", "system-ui", "math", "emoji", "fangsong", "ui-serif", "ui-sans-serif", "ui-monospace", "ui-rounded"];
    WORDS.iter().any(|w| name.eq_ignore_ascii_case(w))
}

/// The name of a family. One in quotes that would mean a kind of font without them keeps them.
pub fn name_of(part: &[&Tok]) -> String {
    match part {
        [Tok::Str(s)] if generic(s) => format!("\"{s}\""),
        [Tok::Str(s)] => s.clone(),
        [Tok::Ident(s)] if generic(s) => s.to_ascii_lowercase(),
        _ if part.iter().all(|t| matches!(t, Tok::Ident(_))) => part.iter().filter_map(|t| if let Tok::Ident(s) = t { Some(s.as_str()) } else { None }).collect::<Vec<_>>().join(" "),
        _ => String::new(),
    }
}

impl FontRule {
    /// Its family and descriptors as `FontFace` tells them, with a tab after each.
    pub fn told(&self) -> String {
        let family = self.family.trim_matches('"');
        TOLD.iter().zip(&self.said).fold(format!("{family}\t"), |s, (t, said)| s + said.as_deref().unwrap_or(t.1) + "\t")
    }

    pub fn range(&self) -> String {
        self.ranges.iter().map(|&(a, b)| if a == b { format!("U+{a:X}") } else { format!("U+{a:X}-{b:X}") }).collect::<Vec<_>>().join(", ")
    }

    /// Take in one descriptor. False if it is not one, or its value means nothing.
    fn set(&mut self, name: &str, v: &[&Tok]) -> bool {
        let pct = |t: &Tok| if let Tok::Pct(p) = t { (*p >= 0.0).then_some(p / 100.0) } else { None };
        let word = |w: &str| matches!(v, [Tok::Ident(s)] if s.eq_ignore_ascii_case(w));
        let of = |n: f32| if n == 0.0 { 0.0 } else { n };
        let said = match name {
            "font-weight" if word("auto") => {
                (self.weight, self.open[0]) = ((400, 400), true);
                "auto".to_string()
            }
            "font-weight" => {
                let (Some(list), 1..=2) = (v.iter().map(|t| weight_of(t)).collect::<Option<Vec<u16>>>(), v.len()) else { return false };
                let (a, b) = (list[0], list[list.len() - 1]);
                (self.weight, self.open[0]) = ((a.min(b), a.max(b)), false);
                v.iter().zip(&list).map(|(t, n)| if let Tok::Ident(w) = t { w.to_ascii_lowercase() } else { n.to_string() }).collect::<Vec<_>>().join(" ")
            }
            "font-stretch" | "font-width" if word("auto") => {
                (self.width, self.open[1]) = ((100.0, 100.0), true);
                "auto".to_string()
            }
            "font-stretch" | "font-width" => {
                let (Some(list), 1..=2) = (v.iter().map(|t| crate::look::width(t, false).map(|w| w as f32 / 100.0)).collect::<Option<Vec<f32>>>(), v.len()) else { return false };
                if v.len() == 2 && v.iter().any(|t| matches!(t, Tok::Ident(_))) {
                    return false;
                }
                let (a, b) = (list[0], list[list.len() - 1]);
                (self.width, self.open[1]) = ((a.min(b), a.max(b)), false);
                v.iter().zip(&list).map(|(t, n)| if let Tok::Ident(w) = t { w.to_ascii_lowercase() } else { format!("{n}%") }).collect::<Vec<_>>().join(" ")
            }
            "font-style" => {
                let Some(Tok::Ident(w)) = v.first() else { return false };
                let angles = v[1..].iter().map(|t| crate::look::angle(t).map(|a| a as f32 / 100.0)).collect::<Option<Vec<f32>>>();
                let (slope, open) = match (w.to_ascii_lowercase().as_str(), angles.as_deref()) {
                    ("auto", Some([])) => ((0.0, 0.0), true),
                    ("normal", Some([])) => ((0.0, 0.0), false),
                    ("italic" | "oblique", Some([])) => ((ITALIC, ITALIC), false),
                    ("oblique", Some([a])) => ((*a, *a), false),
                    ("oblique", Some([a, b])) => ((a.min(*b), a.max(*b)), false),
                    _ => return false,
                };
                (self.slope, self.open[2]) = (slope, open);
                angles.unwrap_or_default().iter().fold(w.to_ascii_lowercase(), |s, a| format!("{s} {}deg", of(*a)))
            }
            "font-display" => {
                let Some(d) = Display::NAMES.iter().find(|n| word(n.0)) else { return false };
                self.display = d.1;
                d.0.to_string()
            }
            "unicode-range" => {
                let list = v.split(|t| matches!(t, Tok::Comma)).map(|part| if let [Tok::Ident(s)] = part { range_of(s) } else { None }).collect::<Option<Vec<_>>>();
                let Some(list) = list.filter(|l| l.iter().all(|r| r.0 <= r.1 && r.1 <= 0x10FFFF)) else { return false };
                self.ranges = list.into();
                if self.ranges[..] == [(0, 0x10FFFF)] {
                    self.ranges = Rc::from([]);
                    TOLD[4].1.to_string()
                } else {
                    self.range()
                }
            }
            "font-feature-settings" | "font-variation-settings" => {
                let v: Vec<Tok> = v.iter().map(|t| (*t).clone()).collect();
                if name == "font-feature-settings" {
                    let Some(f) = crate::look::settings(&v) else { return false };
                    self.features = f;
                    crate::look::settings_written(&self.features)
                } else {
                    let Some(p) = crate::look::places(&v) else { return false };
                    self.places = p;
                    crate::look::places_written(&self.places)
                }
            }
            "size-adjust" => {
                let [t] = v else { return false };
                let Some(p) = pct(t) else { return false };
                self.size = p;
                format!("{}%", p * 100.0)
            }
            "ascent-override" | "descent-override" | "line-gap-override" => {
                let i = ["ascent-override", "descent-override", "line-gap-override"].iter().position(|n| *n == name).unwrap_or(0);
                let [t] = v else { return false };
                let p = pct(t);
                if p.is_none() && !word("normal") {
                    return false;
                }
                self.over[i] = p;
                p.map_or("normal".to_string(), |p| format!("{}%", p * 100.0))
            }
            _ => return false,
        };
        let name = if name == "font-width" { "font-stretch" } else { name };
        if let Some(i) = TOLD.iter().position(|t| t.0 == name) {
            self.said[i] = Some(said.into());
        }
        true
    }
}

/// What a descriptor of a `FontFace` is told as once it has been given this value, if it can have it.
pub fn descriptor(name: &str, value: &str) -> Option<String> {
    let mut rule = FontRule::default();
    let mut toks = crate::css::tokenize(value);
    if name == "unicode-range" {
        // Only inside a rule are such ranges read as what they are.
        rule = parse_rule(&crate::css::tokenize(&format!("font-family: x; src: local(x); unicode-range: {value}")))?;
        toks.clear();
    }
    let i = TOLD.iter().position(|t| t.0 == name)?;
    let ok = toks.is_empty() || rule.set(name, &toks.iter().filter(|t| !matches!(t, Tok::Ws)).collect::<Vec<_>>());
    rule.said[i].as_deref().filter(|_| ok).map(String::from)
}

impl Default for FontRule {
    fn default() -> FontRule {
        FontRule {
            family: String::new(),
            sources: Vec::new(),
            weight: (400, 400),
            width: (100.0, 100.0),
            slope: (0.0, 0.0),
            open: [true; 3],
            ranges: Rc::from([]),
            display: Display::Auto,
            features: Rc::from([]),
            places: Rc::from([]),
            size: 1.0,
            over: [None; 3],
            said: Default::default(),
        }
    }
}

fn weight_of(t: &Tok) -> Option<u16> {
    match t {
        Tok::Num(n, _) if (1.0..=1000.0).contains(n) => Some(*n as u16),
        Tok::Ident(s) if s.eq_ignore_ascii_case("normal") => Some(400),
        Tok::Ident(s) if s.eq_ignore_ascii_case("bold") => Some(700),
        _ => None,
    }
}

/// Can a file be used of which this is said, after its address? `format()` names one kind of file and
/// `tech()` what is needed to show it, in this order (CSS Fonts 4, 4.3.1).
fn usable(said: &[&Tok]) -> bool {
    let format = |args: &[Tok]| match &args.iter().filter(|t| !matches!(t, Tok::Ws)).collect::<Vec<_>>()[..] {
        [Tok::Ident(s)] => FORMATS.contains(&s.to_ascii_lowercase().as_str()),
        [Tok::Str(s)] => FORMATS.contains(&s.to_ascii_lowercase().trim_end_matches("-variations")),
        _ => false,
    };
    let tech = |args: &[Tok]| args.split(|t| matches!(t, Tok::Comma)).all(|part| matches!(&part.iter().filter(|t| !matches!(t, Tok::Ws)).collect::<Vec<_>>()[..], [Tok::Ident(s)] if TECHS.contains(&s.to_ascii_lowercase().as_str())));
    match said {
        [] => true,
        [Tok::Function(f, args)] if f == "format" => format(args),
        [Tok::Function(f, args)] if f == "tech" => tech(args),
        [Tok::Function(f, a), Tok::Function(t, b)] if f == "format" && t == "tech" => format(a) && tech(b),
        _ => false,
    }
}
pub const FORMATS: [&str; 5] = ["woff2", "woff", "truetype", "opentype", "collection"];
pub const TECHS: [&str; 9] = ["color-svg", "variations", "palettes", "color-colrv0", "color-colrv1", "color-sbix", "color-cbdt", "features-opentype", "features-aat"];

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
    let mut rule = FontRule::default();
    for d in body.split(|t| matches!(t, Tok::Semi)) {
        let mut toks = d.iter().filter(|t| !matches!(t, Tok::Ws));
        let (Some(Tok::Ident(name)), Some(Tok::Colon)) = (toks.next(), toks.next()) else { continue };
        let v: Vec<&Tok> = toks.collect();
        match name.to_ascii_lowercase().as_str() {
            // A word for a kind of font is no name.
            "font-family" => rule.family = Some(name_of(&v)).filter(|n| !generic(n)).unwrap_or_default(),
            "src" => {
                let mut sources = Vec::new();
                for part in v.split(|t| matches!(t, Tok::Comma)) {
                    match part {
                        [Tok::Url(u), said @ ..] if usable(said) => sources.push(Source::Url(u.clone())),
                        [Tok::Function(f, args), said @ ..] if f == "url" && usable(said) => {
                            if let [Tok::Str(u)] = &args[..] {
                                sources.push(Source::Url(u.clone()));
                            }
                        }
                        [Tok::Function(f, args)] if f == "local" => {
                            let name = args.iter().filter_map(|t| if let Tok::Str(s) | Tok::Ident(s) = t { Some(s.to_ascii_lowercase()) } else { None }).collect::<Vec<_>>().join(" ");
                            sources.push(Source::Local(name));
                        }
                        _ => {}
                    }
                }
                // A later src descriptor replaces an earlier one, if there is anything in it that can be used.
                if !sources.is_empty() {
                    rule.sources = sources;
                }
            }
            name => _ = rule.set(name, &v),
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
                            std::thread::spawn(crate::halt::carried(false, move || {
                                let mut net = Net { page, again, refer, client, ..Net::default() };
                                let _ = tx.send((u, fetch(&mut net, &url)));
                            }));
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

/// The fonts that are on their way are not waited for any longer: text is set without them.
pub fn stop(fonts: &mut Fonts) {
    let _ = news(fonts);
    for u in std::mem::take(&mut fonts.coming.out) {
        fonts.remember(u, None);
    }
}

/// Make the web fonts the styled document uses available to layout. Only faces whose characters
/// appear in text set in their family are fetched, several at a time.
pub fn ensure(fonts: &mut Fonts, net: &mut Net, sheets: &[Rc<Stylesheet>], styles: &StyleTree, dom: &Dom) {
    let (palettes, values) = (sheets.iter().flat_map(|s| s.palettes.iter().cloned()), sheets.iter().flat_map(|s| s.values.iter().cloned()));
    fonts.set_values(palettes.collect(), values.collect());
    if sheets.iter().all(|s| s.fonts.is_empty()) && fonts.added.is_empty() {
        fonts.set_web(Vec::new());
        return;
    }
    let scripts = fonts.added.clone();
    fonts.set_web(sheets.iter().flat_map(|s| s.fonts.iter().cloned()).chain(scripts).collect());

    // The characters set in each combination of family list, weight, slant and look.
    let mut used: HashMap<(usize, u16, bool, usize), (Rc<[String]>, Rc<Look>, HashSet<char>)> = HashMap::default();
    let mut add = |st: &crate::style::Style, texts: &mut dyn Iterator<Item = &str>| {
        let key = (Rc::as_ptr(&st.font_family) as *const u8 as usize, st.font_weight, st.italic, Rc::as_ptr(&st.look) as usize);
        let (_, _, set) = used.entry(key).or_insert_with(|| (st.font_family.clone(), st.look.clone(), HashSet::default()));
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
    for ((_, weight, italic, _), (families, look, chars)) in &used {
        fonts.web_needed(families, *weight, *italic, look, chars, &mut wanted);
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
            (r.weight, r.slope == (ITALIC, ITALIC))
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
        assert_eq!(r.family, "Fira Sans");
        assert_eq!(r.sources, ["a.woff2", "a.woff", "a.ttf", "a.otf"].map(|u| Source::Url(u.into())));
        assert_eq!(rule("font-family: Fira   Sans; src: url(a.ttf)").unwrap().family, "Fira Sans");
        // Kinds of file that cannot be read are passed over, so that the next is tried.
        let r = rule("font-family: f; src: url(a.eot) format('embedded-opentype'), url(a.svg) format(svg), url(v.woff2) format('woff2-variations'), url(c.woff2) format(woff2) tech(color-COLRv1), url(s.woff2) tech(incremental), url(t.woff2) format(woff2) tech(variations), local(Some Font), local('Other')").unwrap();
        assert_eq!(r.sources, [Source::Url("v.woff2".into()), Source::Url("c.woff2".into()), Source::Url("t.woff2".into()), Source::Local("some font".into()), Source::Local("other".into())]);
        // The last src is the one that counts.
        assert_eq!(rule("font-family: f; src: url(old.ttf); src: url(new.ttf)").unwrap().sources, [Source::Url("new.ttf".into())]);
        // Without a family or without a usable file there is no face.
        assert_eq!(rule("src: url(a.ttf)"), None);
        assert_eq!(rule("font-family: f"), None);
        assert_eq!(rule("font-family: f; src: url(a.eot) format('embedded-opentype')"), None);
    }

    /// The answers of Chrome 159.
    #[test]
    fn what_can_be_used_of_a_source_is_told_by_its_format_and_what_it_needs() {
        let ok = |said: &str| rule(&format!("font-family: f; src: url(a) {said}")).is_some();
        for said in ["", "format(woff2)", "format('woff')", "format('TrueType')", "format(opentype)", "format(collection)", "format('truetype-variations')", "tech(variations)", "tech(palettes, color-COLRv0)",
            "format(woff2) tech(features-opentype)", "tech(features-aat)", "tech(color-sbix)", "tech(color-cbdt)"] {
            assert!(ok(said), "{said}");
        }
        for said in ["format()", "format(woff2, woff)", "format('nonsense')", "format(woff2-variations)", "tech('variations')", "tech(nonsense)", "tech(variations, nonsense)", "tech(incremental)", "tech(features-graphite)",
            "tech(variations) format(woff2)", "format(woff2) more", "more"] {
            assert!(!ok(said), "{said}");
        }
        // One that has nothing in it that can be used leaves the one before as it was.
        let of = |src: &str| rule(&format!("font-family: f; {src}")).unwrap().sources;
        assert_eq!(of("src: url(a); src: url(b) format(nonsense)"), [Source::Url("a".into())]);
        assert_eq!(of("src: nonsense, url(b)"), [Source::Url("b".into())]);
    }

    /// The answers of Chrome 159: a value that means nothing is as if it were not there.
    #[test]
    fn descriptors_are_told_as_they_were_given() {
        let said = |name: &str, value: &str| descriptor(name, value);
        for (name, value, told) in [("font-weight", "900 100", "900 100"), ("font-weight", "auto", "auto"), ("font-weight", "Bold", "bold"), ("font-stretch", "200% 50%", "200% 50%"), ("font-stretch", "condensed", "condensed"),
            ("font-style", "oblique 20deg 0deg", "oblique 20deg 0deg"), ("font-style", "italic", "italic"), ("font-feature-settings", "'smcp' 1", "\"smcp\""), ("font-variation-settings", "'wght' 300", "\"wght\" 300"),
            ("size-adjust", "50%", "50%"), ("line-gap-override", "20%", "20%"), ("ascent-override", "normal", "normal"), ("font-display", "Swap", "swap"), ("unicode-range", "u+0-ff", "U+0-FF")] {
            assert_eq!(said(name, value).as_deref(), Some(told), "{name}: {value}");
        }
        for (name, value) in [("size-adjust", "-5%"), ("size-adjust", "50"), ("ascent-override", "-10%"), ("ascent-override", "3"), ("ascent-override", "10% 20%"), ("font-weight", "bolder"), ("font-weight", "0"),
            ("font-weight", "foo"), ("font-stretch", "ultra-condensed expanded"), ("font-style", "oblique 5deg 95deg"), ("unicode-range", "U+41, foo"), ("font-display", "maybe")] {
            assert_eq!(said(name, value), None, "{name}: {value}");
        }
    }

    #[test]
    fn a_family_called_like_a_kind_of_font_keeps_its_quotes() {
        assert_eq!(rule("font-family: \"serif\"; src: url(a)").unwrap().family, "\"serif\"");
        assert_eq!(rule("font-family: serif; src: url(a)"), None, "that is no name");
        assert_eq!(rule("font-family: \"My Font\"; src: url(a)").unwrap().family, "My Font");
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
