//! The clipboard: what is copied out of pages and pasted into them, and which pages may do so.
//!
//! The system's clipboard is only used where there is a real window (`open`): pages that are only
//! drawn, and tests, keep what they copy to themselves.

use crate::css::{Display, UserSelect, Visibility};
use crate::dom::{Dom, NodeData, NodeId};
use crate::map::HashMap;
use crate::select::{self, Range};
use crate::style::{Style, StyleTree};
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use url::Url;

/// What is on the clipboard, or is to go there. A picture is a PNG file.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Clip {
    pub text: Option<String>,
    pub html: Option<String>,
    pub png: Option<Vec<u8>>,
}

impl Clip {
    pub fn is_empty(&self) -> bool {
        *self == Clip::default()
    }
}

static REAL: AtomicBool = AtomicBool::new(false);

/// There is a window, and a user who copies and pastes.
pub fn open() {
    REAL.store(!cfg!(test), Ordering::Relaxed);
}

/// How long after the user did something a page may write to the clipboard.
const ACTING: Duration = Duration::from_secs(5);

thread_local! {
    /// What pages copied where there is no clipboard, and what was last copied here in any case.
    static OWN: RefCell<Clip> = RefCell::default();
    /// What a page put in place of what the user was copying.
    static OFFERED: RefCell<Option<Clip>> = const { RefCell::new(None) };
    /// What the user is pasting just now, which the page is told.
    static PASTED: RefCell<Option<Clip>> = const { RefCell::new(None) };
    /// When the user last did something to the page.
    static ACTED: Cell<Option<Instant>> = const { Cell::new(None) };
    /// A page would like to read the clipboard, and the user is to be asked.
    static WANTED: Cell<bool> = const { Cell::new(false) };
    /// The user lets the page that is shown read the clipboard.
    static MAY_READ: Cell<bool> = const { Cell::new(false) };
}

pub fn acted() {
    ACTED.with(|a| a.set(Some(Instant::now())));
}

/// Has the user only just done something to the page? A page in a frame of another origin is never
/// let near the clipboard by itself.
pub fn just_acted() -> bool {
    !crate::apart::framed() && ACTED.with(|a| a.get()).is_some_and(|t| t.elapsed() < ACTING)
}

/// A new page knows nothing of what the last one was allowed.
pub fn new_page() {
    (MAY_READ.with(|m| m.set(false)), WANTED.with(|w| w.set(false)), ACTED.with(|a| a.set(None)));
    OFFERED.with(|o| o.take());
}

pub fn write(c: Clip) {
    #[cfg(not(test))]
    if REAL.load(Ordering::Relaxed) {
        if let Some(png) = &c.png {
            put_picture(png);
        } else if let Ok(mut board) = arboard::Clipboard::new() {
            let _ = match (&c.html, &c.text) {
                (Some(html), text) => board.set().html(html.as_str(), text.as_deref()),
                (None, Some(text)) => board.set_text(text.as_str()),
                _ => board.clear(),
            };
        }
    }
    OWN.with(|o| *o.borrow_mut() = c);
}

/// Most programs on Windows that take pictures take a PNG; the others take the pixels, on white.
#[cfg(all(not(test), windows))]
fn put_picture(png: &[u8]) -> Option<()> {
    use clipboard_win::{formats::CF_DIB, raw, Clipboard};
    let i = crate::page::decode_image(png)?;
    let _open = Clipboard::new_attempts(10).ok()?;
    raw::empty().ok()?;
    raw::set_without_clear(raw::register_format("PNG")?.get(), png).ok()?;
    let mut dib = Vec::with_capacity(40 + i.rgba.len());
    for v in [40, i.w, i.h, 1 | 32 << 16, 0, i.rgba.len() as u32, 2835, 2835, 0, 0] {
        dib.extend_from_slice(&v.to_le_bytes());
    }
    for row in i.rgba.chunks_exact((i.w as usize * 4).max(1)).rev() {
        for p in row.chunks_exact(4) {
            let on = |v: u8| ((v as u32 * p[3] as u32 + 255 * (255 - p[3] as u32)) / 255) as u8;
            dib.extend_from_slice(&[on(p[2]), on(p[1]), on(p[0]), 255]);
        }
    }
    raw::set_without_clear(CF_DIB, &dib).ok()
}

#[cfg(all(not(test), windows))]
fn get_picture() -> Option<Vec<u8>> {
    use clipboard_win::{raw, Clipboard};
    let format = raw::register_format("PNG")?.get();
    let _open = Clipboard::new_attempts(10).ok()?;
    let mut out = Vec::new();
    raw::get_vec(format, &mut out).ok()?;
    Some(out)
}

#[cfg(all(not(test), not(windows)))]
fn put_picture(png: &[u8]) -> Option<()> {
    let i = crate::page::decode_image(png)?;
    let bytes = std::borrow::Cow::Borrowed(&i.rgba[..]);
    arboard::Clipboard::new().ok()?.set_image(arboard::ImageData { width: i.w as usize, height: i.h as usize, bytes }).ok()
}

#[cfg(all(not(test), not(windows)))]
fn get_picture() -> Option<Vec<u8>> {
    let i = arboard::Clipboard::new().ok()?.get_image().ok()?;
    png_of(i.width as u32, i.height as u32, &i.bytes)
}

/// What the user has on the clipboard, if there is one.
pub fn taken() -> Option<Clip> {
    REAL.load(Ordering::Relaxed).then(read)
}

/// What is on the clipboard now.
pub fn read() -> Clip {
    #[cfg(not(test))]
    if REAL.load(Ordering::Relaxed) {
        if let Ok(mut board) = arboard::Clipboard::new() {
            let text = board.get_text().ok();
            let html = board.get().html().ok();
            drop(board);
            let png = if text.is_none() { get_picture() } else { None };
            return Clip { text, html, png };
        }
    }
    OWN.with(|o| o.borrow().clone())
}

pub fn png_of(w: u32, h: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, w, h);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.write_header().ok()?.write_image_data(rgba).ok()?;
    Some(out)
}

/// A page put something in place of what is being copied.
pub fn offer(c: Clip) {
    OFFERED.with(|o| *o.borrow_mut() = Some(c));
}

pub fn offered() -> Option<Clip> {
    OFFERED.with(|o| o.take())
}

/// What is being pasted, for as long as the page is told of it.
pub fn pasting(c: Option<Clip>) {
    PASTED.with(|p| *p.borrow_mut() = c);
}

pub fn pasted() -> Option<Clip> {
    PASTED.with(|p| p.borrow().clone())
}

/// A page asks to read the clipboard. It may do so only after the user did something to it, and
/// only where there is a window to ask in. Answers whether the user is, or was, asked.
pub fn ask() -> bool {
    if may_read() {
        return true;
    }
    let can = just_acted() && (REAL.load(Ordering::Relaxed) || cfg!(test));
    WANTED.with(|w| w.set(w.get() || can));
    can
}

pub fn wanted() -> bool {
    WANTED.with(|w| w.take())
}

pub fn may_read() -> bool {
    !crate::apart::framed() && MAY_READ.with(|m| m.get())
}

pub fn allow(yes: bool) {
    MAY_READ.with(|m| m.set(yes));
}

/// Attributes that say what something is, not what the page does with it.
const KEPT: [&str; 21] = ["href", "src", "alt", "title", "colspan", "rowspan", "dir", "lang", "start", "type", "value", "width", "height", "datetime", "cite", "span", "reversed", "align", "valign", "abbr", "scope"];

fn escape(text: &str, quotes: bool, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if quotes => out.push_str("&quot;"),
            '\u{A0}' => out.push_str("&nbsp;"),
            c => out.push(c),
        }
    }
}

struct Write<'a> {
    dom: &'a Dom,
    styles: &'a StyleTree,
    base: &'a Url,
    texts: HashMap<NodeId, (usize, usize)>,
    things: crate::map::HashSet<NodeId>,
    out: String,
}

impl Write<'_> {
    fn style(&self, n: NodeId) -> Option<&Style> {
        self.styles.styles.get(n)?.as_deref()
    }

    /// Is a text seen, and one that can be selected?
    fn shows(&self, n: NodeId) -> bool {
        self.dom.shown_in(n).and_then(|p| self.style(p)).is_some_and(|s| s.display != Display::None && s.visibility == Visibility::Visible && s.user_select != UserSelect::None)
    }

    /// Is there anything selected in here?
    fn holds(&self, n: NodeId) -> bool {
        self.texts.contains_key(&n) && self.shows(n) || self.things.contains(&n) || self.dom.shown(n).iter().any(|&c| self.holds(c))
    }

    /// The tag of an element, with what its looks owe to the page's sheets rather than to itself.
    fn open(&mut self, n: NodeId, around: Option<&Style>) {
        let dom = self.dom;
        let Some(e) = dom.element(n) else { return };
        self.out.push('<');
        self.out.push_str(&e.tag);
        for (k, v) in &e.attrs {
            if !KEPT.contains(&k.as_str()) {
                continue;
            }
            let full = matches!(k.as_str(), "href" | "src" | "cite").then(|| self.base.join(v.trim()).ok()).flatten();
            // An address that is a script goes nowhere.
            if full.as_ref().is_some_and(|u| u.scheme() == "javascript") {
                continue;
            }
            self.out.push_str(&format!(" {k}=\""));
            escape(full.as_ref().map_or(v.as_str(), |u| u.as_str()), true, &mut self.out);
            self.out.push('"');
        }
        let mut looks = String::new();
        if let Some(st) = self.style(n) {
            let hue = |c: crate::css::Color| if c.a == 255 { format!("rgb({}, {}, {})", c.r, c.g, c.b) } else { format!("rgba({}, {}, {}, {:.3})", c.r, c.g, c.b, c.a as f32 / 255.0) };
            let own = |tags: &[&str]| tags.contains(&e.tag.as_str());
            if around.map_or(st.color != crate::css::Color::BLACK, |a| a.color != st.color) && !own(&["a"]) {
                looks.push_str(&format!("color: {}; ", hue(st.color)));
            }
            if st.background_color.a > 0 && !own(&["mark"]) {
                looks.push_str(&format!("background-color: {}; ", hue(st.background_color)));
            }
            if around.map_or(400, |a| a.font_weight) != st.font_weight && !own(&["b", "strong", "th", "h1", "h2", "h3", "h4", "h5", "h6"]) {
                looks.push_str(&format!("font-weight: {}; ", st.font_weight));
            }
            if around.is_some_and(|a| a.italic) != st.italic && !own(&["i", "em", "cite", "var", "dfn", "address"]) {
                looks.push_str(if st.italic { "font-style: italic; " } else { "font-style: normal; " });
            }
            if around.map_or(0, |a| a.text_decoration) != st.text_decoration && !own(&["u", "ins", "s", "del", "strike", "a"]) {
                let lines: Vec<&str> = [(1, "underline"), (2, "overline"), (4, "line-through")].into_iter().filter(|l| st.text_decoration & l.0 != 0).map(|l| l.1).collect();
                if !lines.is_empty() {
                    looks.push_str(&format!("text-decoration: {}; ", lines.join(" ")));
                }
            }
            if matches!(st.white_space, crate::css::WhiteSpace::Pre | crate::css::WhiteSpace::PreWrap) && !own(&["pre", "textarea"]) && around.is_none_or(|a| a.white_space != st.white_space) {
                looks.push_str("white-space: pre-wrap; ");
            }
        }
        if !looks.is_empty() {
            self.out.push_str(&format!(" style=\"{}\"", looks.trim_end()));
        }
        self.out.push('>');
    }

    fn node(&mut self, n: NodeId) {
        let dom = self.dom;
        match &dom.nodes[n].data {
            NodeData::Text(t) => {
                let Some(&(a, z)) = self.texts.get(&n) else { return };
                if !self.shows(n) {
                    return;
                }
                let units: Vec<u16> = t.encode_utf16().collect();
                let z = z.min(units.len());
                escape(&String::from_utf16_lossy(&units[a.min(z)..z]), false, &mut self.out);
            }
            NodeData::Element(e) => {
                if self.style(n).is_none_or(|s| s.display == Display::None) || matches!(e.tag.as_str(), "script" | "style" | "template" | "noscript" | "iframe" | "object" | "embed" | "input" | "select" | "textarea" | "video" | "audio") {
                    return;
                }
                if e.ns.is_some() {
                    return;
                }
                if matches!(e.tag.as_str(), "br" | "img" | "hr" | "wbr") {
                    if e.tag != "img" || self.things.contains(&n) && self.style(n).is_some_and(|s| s.user_select != UserSelect::None) {
                        self.open(n, dom.shown_in(n).and_then(|p| self.styles.styles.get(p)?.as_deref()));
                    }
                    return;
                }
                if !self.holds(n) && !matches!(e.tag.as_str(), "td" | "th") {
                    return;
                }
                // Parts that only hold others, or are of the page's own making, say nothing by themselves.
                let plain = matches!(e.tag.as_str(), "html" | "body" | "slot" | "form") || e.tag.contains('-');
                if !plain {
                    self.open(n, dom.shown_in(n).and_then(|p| self.styles.styles.get(p)?.as_deref()));
                }
                for &c in dom.shown(n).iter() {
                    self.node(c);
                }
                if !plain {
                    self.out.push_str(&format!("</{}>", e.tag));
                }
            }
            NodeData::Document => dom.shown(n).iter().for_each(|&c| self.node(c)),
            _ => {}
        }
    }
}

/// The selection as HTML, to be pasted where its looks matter: without scripts and what is hidden,
/// and with addresses that hold elsewhere.
pub fn html(dom: &Dom, styles: &StyleTree, base: &Url, r: &Range) -> String {
    let (from, to) = r.ends(dom);
    let (from, to) = (select::settle(dom, styles, from, false), select::settle(dom, styles, to, true));
    if select::order(dom, from, to) != std::cmp::Ordering::Less {
        return String::new();
    }
    let all = select::spans(dom, from, to);
    let mut w = Write { dom, styles, base, texts: all.texts, things: all.things, out: String::new() };
    let mut top = select::common(dom, from.node, to.node).unwrap_or(Dom::ROOT);
    // What makes the text what it is comes along: a link, bold type, the list that an item is in.
    let mut up = Some(top);
    while let Some(n) = up {
        up = dom.shown_in(n);
        if matches!(dom.tag(n), "a" | "b" | "strong" | "i" | "em" | "u" | "s" | "code" | "pre" | "sub" | "sup" | "mark" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "blockquote" | "ul" | "ol" | "table" | "tbody" | "thead" | "tr" | "li" | "td" | "th" | "span" | "font" | "small" | "big") {
            top = n;
        }
    }
    // One item or cell by itself does not bring its list or table.
    while matches!(dom.tag(top), "ul" | "ol" | "table" | "tbody" | "thead" | "tr" | "li" | "td" | "th") {
        let some: Vec<NodeId> = dom.shown(top).iter().copied().filter(|&c| w.holds(c)).collect();
        let [one] = some[..] else { break };
        top = one;
    }
    w.node(top);
    w.out
}

#[cfg(test)]
mod tests {
    use crate::interact::tests::Hands;

    fn html(page: &str) -> String {
        let mut p = Hands::still(page);
        p.key("a", crate::interact::CTRL);
        p.key("c", crate::interact::CTRL);
        super::OWN.with(|o| o.borrow().html.clone()).unwrap_or_default()
    }

    #[test]
    fn what_is_copied_as_html_is_clean_and_whole() {
        let got = html("<base href='https://a.example/x/'><p class=q onclick='f()' style='color:red'>One <b>two</b><script>1</script><i style='display:none'>no</i> <a href='y.html' onmouseover=f()>l&lt;k</a><a href='javascript:f()'>j</a></p><p style='user-select:none'>none</p><img src=p.png alt='\"q\"'><p>end");
        assert_eq!(got, "<p style=\"color: rgb(255, 0, 0);\">One <b>two</b> <a href=\"https://a.example/x/y.html\">l&lt;k</a><a>j</a></p><img src=\"https://a.example/x/p.png\" alt=\"&quot;q&quot;\"><p>end</p>");
    }
}
