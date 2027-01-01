//! The viewer: a PDF shown as a page of the browser's own. Each page of the document is a box
//! holding a canvas that is drawn when it comes into view, under a layer of the page's text
//! (there to be selected, copied and found, not seen) and its links.

use super::doc::{Doc, Problem, Target};
use super::render::{self, Glyph};
use crate::font::Fonts;
use crate::layout::Image;
use crate::map::HashMap;
use crate::net::Resource;
use std::cell::RefCell;
use std::fmt::Write;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// CSS pixels to a point.
const PX: f32 = 96.0 / 72.0;
/// The most memory the drawn pages of a thread's documents are kept in, and the most pixels one is drawn on.
const KEPT: usize = 192 << 20;
const MOST_PIXELS: usize = 24 << 20;
/// How long, and for how many runs of text, the text of pages is read before a document is shown.
/// That of the pages after is asked for by the viewer's script, a little at a time.
const TEXT_TIME: Duration = Duration::from_secs(2);
const TEXT_RUNS: usize = if cfg!(test) { 3 } else { 40_000 };

struct Drawn {
    doc: u64,
    page: usize,
    w: usize,
    h: usize,
    img: Rc<Image>,
    used: u64,
}

#[derive(Default)]
struct Shown {
    docs: HashMap<u64, Rc<Doc>>,
    /// Documents that wait for a password.
    locked: HashMap<u64, Closed>,
    /// Documents opened for a page that is not built yet: they outlive the next clearing.
    fresh: Vec<u64>,
    /// Which page of which document each canvas element shows.
    canvases: HashMap<usize, (u64, usize)>,
    drawn: Vec<Drawn>,
    clock: u64,
}

impl Shown {
    /// A number for a document, `fresh` if it is for a page that is not built yet. No other page
    /// can guess it, and so read what is in the document.
    fn number(&mut self, fresh: bool) -> u64 {
        let mut b = [0u8; 8];
        let _ = ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut b);
        // Scripts have whole numbers to 53 bits.
        let id = u64::from_le_bytes(b) >> 11;
        if fresh {
            self.fresh.push(id);
        }
        id
    }
}

thread_local! {
    static SHOWN: RefCell<Shown> = RefCell::new(Shown::default());
}

/// A new page: the documents of the one before are let go, but not one opened for this page.
pub fn new_page() {
    SHOWN.with(|s| {
        let mut s = s.borrow_mut();
        if s.docs.is_empty() && s.locked.is_empty() {
            return;
        }
        let fresh = std::mem::take(&mut s.fresh);
        s.docs.retain(|id, _| fresh.contains(id));
        s.locked.retain(|id, _| fresh.contains(id));
        s.drawn.retain(|d| fresh.contains(&d.doc));
        s.canvases.clear();
    });
}

/// Is this a PDF to show? By its type; or, sent as bytes of no kind, by its name and how it starts.
pub fn shows(r: &Resource) -> bool {
    let ty = r.content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    match ty.as_str() {
        "application/pdf" | "application/x-pdf" => true,
        "application/octet-stream" | "binary/octet-stream" | "" => r.url.path().to_ascii_lowercase().ends_with(".pdf") && r.bytes.starts_with(b"%PDF-"),
        _ => false,
    }
}

/// Does an <object> hold a PDF, by the type it gives or by the name of what it points at?
pub fn object(ty: Option<&str>, data: Option<&str>) -> bool {
    let named = |d: &str| d.split(['?', '#']).next().unwrap_or("").to_ascii_lowercase().ends_with(".pdf");
    match ty.map(|t| t.trim().to_ascii_lowercase()) {
        Some(t) if !t.is_empty() => t == "application/pdf" || t == "application/x-pdf",
        _ => data.is_some_and(named),
    }
}

/// Which page of which document a canvas says it shows.
fn said(what: &str) -> Option<(u64, usize)> {
    let (doc, page) = what.split_once(':')?;
    Some((doc.parse().ok()?, page.parse().ok()?))
}

/// Layout tells which canvas shows which page.
pub fn place(node: usize, what: &str) {
    let Some((doc, page)) = said(what) else { return };
    SHOWN.with(|s| {
        let mut s = s.borrow_mut();
        if s.docs.contains_key(&doc) {
            s.canvases.insert(node, (doc, page));
        }
    });
}

/// The picture of the page a canvas shows, at the size the canvas has on the screen: drawn now if
/// it is not at hand. Nothing for a canvas that shows no PDF.
pub fn picture(node: usize, w: f32, h: f32, scale: f32, fonts: &mut Fonts) -> Option<Rc<Image>> {
    SHOWN.with(|s| {
        let mut s = s.borrow_mut();
        let &(id, page) = s.canvases.get(&node)?;
        let (mut pw, mut ph) = ((w * scale).round().max(1.0) as usize, (h * scale).round().max(1.0) as usize);
        if pw.saturating_mul(ph) > MOST_PIXELS {
            // Larger than is drawn: drawn smaller, and stretched by whoever shows it.
            let k = (MOST_PIXELS as f32 / (pw as f32 * ph as f32)).sqrt();
            (pw, ph) = (((pw as f32 * k) as usize).max(1), ((ph as f32 * k) as usize).max(1));
        }
        s.clock += 1;
        let now = s.clock;
        if let Some(d) = s.drawn.iter_mut().find(|d| d.doc == id && d.page == page && d.w == pw && d.h == ph) {
            d.used = now;
            return Some(d.img.clone());
        }
        let doc = s.docs.get(&id)?.clone();
        let img = Rc::new(render::draw(&doc, page, pw, ph, fonts)?);
        s.drawn.retain(|d| !(d.doc == id && d.page == page));
        s.drawn.push(Drawn { doc: id, page, w: pw, h: ph, img: img.clone(), used: now });
        // The pages looked at longest ago make room.
        while s.drawn.len() > 2 && s.drawn.iter().map(|d| d.w * d.h * 4).sum::<usize>() > KEPT {
            let oldest = s.drawn.iter().enumerate().min_by_key(|d| d.1.used).map(|d| d.0).unwrap_or(0);
            s.drawn.swap_remove(oldest);
        }
        Some(img)
    })
}

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if c < ' ' || c == '\u{7F}' || c == '\u{FFFD}' || c == '\u{FEFF}' => {}
            c => out.push(c),
        }
    }
    out
}

/// What the document is called when it does not say: the last part of its address.
fn file_name(r: &Resource) -> String {
    let last = r.url.path_segments().and_then(|mut s| s.next_back()).unwrap_or("");
    let (b, mut bytes, mut i) = (last.as_bytes(), Vec::new(), 0);
    while i < b.len() {
        let hex = |k: usize| b.get(k).and_then(|c| (*c as char).to_digit(16));
        match (b[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(hi), Some(lo)) => {
                bytes.push((hi * 16 + lo) as u8);
                i += 3;
            }
            (c, ..) => {
                bytes.push(c);
                i += 1;
            }
        }
    }
    let name = String::from_utf8_lossy(&bytes).into_owned();
    if name.trim().is_empty() { "PDF".into() } else { name }
}

/// Characters that follow one another along a line, as one piece of text.
#[derive(Debug, PartialEq)]
pub struct Line {
    pub text: String,
    /// Where its baseline starts, in points from the top left of the page.
    pub at: (f32, f32),
    /// Which way it runs, as a step of length one.
    pub way: (f32, f32),
    pub long: f32,
    pub size: f32,
}

/// Put the characters of a page together into lines. A gap wider than a fifth of the letters'
/// size is a space; one wider than a letter and a half, or a step off the line, starts another.
pub fn lines(glyphs: &[Glyph]) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    for g in glyphs {
        if !(g.size > 0.3 && g.at.0.is_finite() && g.at.1.is_finite() && g.along.0.is_finite() && g.along.1.is_finite()) {
            continue;
        }
        let step = g.along.0.hypot(g.along.1);
        let way = if step > 1e-3 { (g.along.0 / step, g.along.1 / step) } else { out.last().map_or((1.0, 0.0), |l| l.way) };
        if let Some(l) = out.last_mut() {
            let (dx, dy) = (g.at.0 - l.at.0, g.at.1 - l.at.1);
            let (far, off) = (dx * l.way.0 + dy * l.way.1, (dy * l.way.0 - dx * l.way.1).abs());
            let gap = far - l.long;
            if l.way.0 * way.0 + l.way.1 * way.1 > 0.99 && (g.size / l.size - 1.0).abs() < 0.25 && off < 0.25 * l.size && gap > -0.5 * l.size && gap < 1.5 * l.size {
                if gap > 0.18 * l.size && !l.text.ends_with(' ') && !g.text.starts_with(' ') {
                    l.text.push(' ');
                }
                l.text.push_str(&g.text);
                l.long = l.long.max(far + step);
                continue;
            }
        }
        out.push(Line { text: g.text.clone(), at: g.at, way, long: step, size: g.size });
    }
    // Text drawn twice over itself (to look bold, or as a shadow) is said once.
    let mut kept: Vec<Line> = Vec::with_capacity(out.len());
    for l in out {
        let again = kept.iter().rev().take(8).any(|k| k.text == l.text && (k.at.0 - l.at.0).abs() < 0.2 * l.size && (k.at.1 - l.at.1).abs() < 0.2 * l.size);
        if !again && !l.text.trim().is_empty() {
            kept.push(l);
        }
    }
    kept
}

/// How the viewer looks. What is on the pages is measured in rem, sixteen CSS pixels until the
/// script makes the root's letters larger or smaller: that is the zoom.
const LOOK: &str = "<style>html{background:#525659}body{margin:0;font:13px sans-serif;color:#eee}\
#bar{position:sticky;top:0;z-index:2;background:#323639;height:36px;padding:0 14px;display:flex;gap:14px;align-items:center;white-space:nowrap}\
#bar b{flex:1 1 0;min-width:0;overflow:hidden;text-overflow:ellipsis}#bar a,.toc a{color:#9cf;text-decoration:none}\
.tools{display:none}.live .tools{display:flex;gap:4px;align-items:center}#bar>*{flex:none}\
#bar button{font:inherit;color:#eee;background:#474c50;border:0;border-radius:3px;height:24px;padding:0 9px;margin:0;white-space:nowrap}#bar button.on{background:#1a73e8}\
#size{min-width:52px}@media(max-width:560px){#bar{gap:8px;padding:0 6px}#bar b{display:none}}@media(max-width:470px){#size,#whole{display:none}}@media(max-width:330px){#bar .fits{display:none}}#number{font:inherit;width:42px;height:22px;box-sizing:border-box;padding:0 4px;text-align:right;color:#eee;background:#1e2022;border:1px solid #5f6368}\
.toc{position:relative}.toc summary{cursor:pointer}.toc ul{list-style:none;margin:0;padding:0 0 0 14px}\
.toc>ul{position:absolute;right:0;top:24px;width:340px;max-height:70vh;overflow:auto;background:#323639;padding:10px 14px;border:1px solid #1e2022}\
.toc li{margin:3px 0;overflow:hidden;text-overflow:ellipsis}\
.in{position:absolute;left:0;top:0;right:0;bottom:0;overflow:hidden}.in #all{position:absolute;left:0;top:36px;right:0;bottom:0;overflow:auto}.in b{visibility:hidden}\
.page{position:relative;margin:12px auto;background:#fff;overflow:hidden}\
.page canvas{position:absolute;left:0;top:0;width:100%;height:100%}\
.t{position:absolute;white-space:pre;color:transparent;line-height:1;cursor:text}\
.page a{position:absolute;display:block}.d{position:absolute;left:0;width:1px;height:1px}\
.say{max-width:520px;margin:15vh auto;text-align:center;font-size:15px;line-height:1.5}.say h1{font-size:20px;font-weight:600}.say a{color:#9cf}.say form{display:flex;justify-content:center;align-items:center}.say input,.say button{font:inherit;padding:3px 8px;margin:0 3px}</style>";
/// Its tools: zoom, fit and the number of the page.
const TOOLS: &str = include_str!("view.js");

/// The page that shows a PDF a tab has gone to. The document is kept for its canvases, through
/// the clearing that comes when the page is built.
pub fn page(r: &Resource, fonts: &mut Fonts) -> String {
    open(Closed::new(r, false), b"", fonts)
}

/// The same for a PDF in a frame of a page that is there already: kept until that page goes.
pub fn framed(r: &Resource, fonts: &mut Fonts) -> String {
    open(Closed::new(r, true), b"", fonts)
}

/// Try a password on a document that asked for one: the viewer's page, or the one that asks again.
pub fn unlock(id: u64, password: &str, fonts: &mut Fonts) -> Option<String> {
    let mut file = SHOWN.with(|s| s.borrow_mut().locked.remove(&id))?;
    // The page that shows it is there by now.
    (file.fresh, file.tried) = (false, true);
    // Newer files take passwords in UTF-8, older ones a byte to a character.
    let narrow: Option<Vec<u8>> = password.chars().map(|c| u8::try_from(c as u32).ok()).collect();
    let password = narrow.filter(|n| n.len() != password.len() && Doc::open_with(file.bytes.clone(), n).is_ok()).unwrap_or_else(|| password.as_bytes().to_vec());
    Some(open(file, &password, fonts))
}

/// A document not opened yet.
struct Closed {
    bytes: Vec<u8>,
    name: String,
    /// The link that keeps the file, if there is a use for one.
    save: String,
    framed: bool,
    fresh: bool,
    /// A password was tried already.
    tried: bool,
}

impl Closed {
    fn new(r: &Resource, framed: bool) -> Closed {
        let name = file_name(r);
        // What was fetched can be kept as it came; a file on the disk is there already.
        let from = match r.url.scheme() {
            "http" | "https" | "blob" => esc(r.url.as_str()),
            "data" => "#".into(),
            _ => String::new(),
        };
        let save = if from.is_empty() { from } else { format!("<a href=\"{from}\" download=\"{}\">Save</a>", esc(&name)) };
        Closed { bytes: r.bytes.clone(), name, save, framed, fresh: !framed, tried: false }
    }
}

fn open(file: Closed, password: &[u8], fonts: &mut Fonts) -> String {
    let (name, save) = (esc(&file.name), file.save.clone());
    let sorry = |title: &str, more: &str| format!("<!DOCTYPE html><meta charset=utf-8><title>{name}</title>{LOOK}<div class=say><h1>{title}</h1>{more}<p>{save}</p></div>");
    let doc = match Doc::open_with(file.bytes.clone(), password) {
        Ok(doc) => Rc::new(doc),
        Err(Problem::Locked) => {
            return SHOWN.with(|s| {
                let id = s.borrow_mut().number(file.fresh);
                let why = if file.tried { "That password does not open it." } else { "It opens only with a password." };
                // The form is seen to where scripts run, and they run only on a page that has one.
                let html = sorry("This PDF is locked", &format!("<p>{why}</p><form data-swish-pdf={id}><input type=password autofocus aria-label=Password><button>Open</button></form><script>document.querySelector('input').focus()</script>"));
                s.borrow_mut().locked.insert(id, file);
                html
            });
        }
        Err(Problem::Broken(why)) => return sorry("This PDF cannot be shown", &format!("<p>The file could not be read: {}.</p>", esc(&why))),
    };
    let id = SHOWN.with(|s| {
        let mut s = s.borrow_mut();
        let id = s.number(file.fresh);
        s.docs.insert(id, doc.clone());
        id
    });
    write_page(&doc, id, &file, fonts)
}

/// CSS pixels as the rem the pages are measured in.
fn rem(px: f32) -> String {
    let v = format!("{:.4}", px / 16.0);
    format!("{}rem", v.trim_end_matches('0').trim_end_matches('.'))
}

/// The text of a page, each line of it over where it is drawn. How many there are.
fn words(doc: &Doc, page: usize, fonts: &mut Fonts, html: &mut String) -> usize {
    let stack = fonts.resolve(&["sans-serif".to_string()], 400, false);
    let face = fonts.face(stack);
    let (rise, drop) = (face.ascent, face.descent);
    let lines = lines(&render::text(doc, page));
    for l in &lines {
        let size = l.size * PX;
        let n = l.text.chars().count().max(1) as f32;
        let natural = fonts.measure(stack, size, &l.text);
        let spacing = ((l.long * PX - natural) / n).clamp(-0.5 * size, 4.0 * size);
        // The line box is as high as the letters' size, with the baseline this far down it.
        let down = size * (0.5 + (rise - drop) / 2.0);
        let (x, y) = (l.at.0 * PX, l.at.1 * PX - down);
        let _ = write!(html, "<div class=t style=\"left:{};top:{};font-size:{};letter-spacing:{}", rem(x), rem(y), rem(size), rem(spacing));
        if l.way.0 < 0.999 {
            let _ = write!(html, ";transform-origin:0 {};transform:rotate({:.2}deg)", rem(down), l.way.1.atan2(l.way.0).to_degrees());
        }
        let _ = write!(html, "\">{}</div>", esc(&l.text));
    }
    lines.len()
}

/// The links of a page; `mark` says the address of what one leads to.
fn links(doc: &Doc, page: usize, mark: &mut dyn FnMut(&Target) -> String, html: &mut String) {
    for link in doc.links(page) {
        let [x0, y0, x1, y1] = link.rect.map(|v| v * PX);
        let _ = write!(html, "<a href=\"{}\" style=\"left:{};top:{};width:{};height:{}\"></a>", mark(&link.target), rem(x0), rem(y0), rem(x1 - x0), rem(y1 - y0));
    }
}

/// The text and the links of the page a canvas shows, for a page that was shown without them.
pub fn late(what: &str, fonts: &mut Fonts) -> Option<String> {
    let (id, page) = said(what)?;
    let doc = SHOWN.with(|s| s.borrow().docs.get(&id).cloned())?;
    let mut html = String::new();
    words(&doc, page, fonts, &mut html);
    // No marks are made any more: these lead to the top of a page.
    let mut mark = |t: &Target| match t {
        Target::Uri(u) => esc(u),
        Target::Page(p, _) => format!("#p{}", p + 1),
    };
    links(&doc, page, &mut mark, &mut html);
    Some(html)
}

fn write_page(doc: &Doc, id: u64, file: &Closed, fonts: &mut Fonts) -> String {
    let title = doc.title.clone().unwrap_or_else(|| file.name.clone());
    let count = doc.pages.len();
    let mut html = String::with_capacity(count * 256 + 4096);
    let _ = write!(
        html,
        "<!DOCTYPE html><html><head><meta charset=utf-8><title>{0}</title>{LOOK}</head><body{1}><div id=bar><b>{0}</b>\
         <span class=tools><input id=number value=1 inputmode=numeric autocomplete=off aria-label=Page></span><span>{2}{count}{3}</span>\
         <span class=tools><button id=less title=\"Zoom out\">\u{2212}</button><button id=size title=\"Actual size\">100%</button><button id=more title=\"Zoom in\">+</button></span>\
         <span class=\"tools fits\"><button id=wide>Fit width</button><button id=whole>Fit page</button></span>",
        esc(&title),
        if file.framed { " class=in" } else { "" },
        "/ ",
        if count == 1 { " page" } else { " pages" },
    );
    // Places within pages that links and the outline lead to: each gets a mark to go to.
    let mut marks: Vec<Vec<(usize, f32)>> = vec![Vec::new(); count];
    let mut made = 0usize;
    let mut mark = |target: &Target| -> String {
        match target {
            Target::Uri(u) => esc(u),
            Target::Page(p, down) => {
                let down = down.unwrap_or(0.0);
                if let Some((k, _)) = marks[*p].iter().find(|m| m.1 == down) {
                    return format!("#d{k}");
                }
                marks[*p].push((made, down));
                made += 1;
                format!("#d{}", made - 1)
            }
        }
    };
    let outline = doc.outline();
    if !outline.is_empty() {
        html.push_str("<details class=toc><summary>Contents</summary><ul>");
        let mut depth = 0;
        for e in &outline {
            while depth < e.depth {
                html.push_str("<ul>");
                depth += 1;
            }
            while depth > e.depth {
                html.push_str("</ul>");
                depth -= 1;
            }
            match &e.target {
                Some(t) => {
                    let _ = write!(html, "<li><a href=\"{}\">{}</a>", mark(t), esc(&e.title));
                }
                None => {
                    let _ = write!(html, "<li>{}", esc(&e.title));
                }
            }
        }
        (0..=depth).for_each(|_| html.push_str("</ul>"));
        html.push_str("</details>");
    }
    let _ = write!(html, "{}</div><div id=all>", file.save);
    // The text of the pages, for as long and as much as is reasonable to read before showing anything.
    let started = Instant::now();
    let mut runs = 0usize;
    let mut bodies: Vec<String> = Vec::with_capacity(count);
    let mut late = Vec::new();
    for i in 0..count {
        let mut body = String::new();
        if runs < TEXT_RUNS && started.elapsed() < TEXT_TIME {
            runs += words(doc, i, fonts, &mut body);
            links(doc, i, &mut mark, &mut body);
        } else {
            late.push(i);
        }
        bodies.push(body);
    }
    for (i, body) in bodies.iter().enumerate() {
        let (w, h) = doc.pages[i].size();
        let (w, h) = ((w * PX).round().max(1.0), (h * PX).round().max(1.0));
        let _ = write!(html, "<div class=page id=p{}{} style=\"width:{};height:{}\"><canvas data-swish-pdf=\"{id}:{i}\" width={w} height={h}></canvas>", i + 1, if late.contains(&i) { " data-late" } else { "" }, rem(w), rem(h));
        for (k, down) in &marks[i] {
            // A little above the place itself, so that the bar at the top does not cover it.
            let _ = write!(html, "<span class=d id=d{k} style=\"top:calc({} - 44px)\"></span>", rem(down * PX));
        }
        html.push_str(body);
        html.push_str("</div>");
    }
    let _ = write!(html, "</div><script>{TOOLS}</script></body></html>");
    html
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glyph(text: &str, x: f32, y: f32, w: f32) -> Glyph {
        Glyph { text: text.into(), at: (x, y), along: (w, 0.0), size: 10.0 }
    }

    #[test]
    fn characters_are_put_together_into_lines() {
        let mut all = Vec::new();
        // "Hello world" with no space written: the gap between the words says it.
        let mut x = 100.0;
        for c in "Hello".chars() {
            all.push(glyph(&c.to_string(), x, 50.0, 5.0));
            x += 5.0;
        }
        x += 3.0;
        for c in "world".chars() {
            all.push(glyph(&c.to_string(), x, 50.0, 5.0));
            x += 5.0;
        }
        // Far to the right on the same line: another column. Lower down: another line.
        all.push(glyph("X", 300.0, 50.0, 5.0));
        all.push(glyph("n", 100.0, 62.0, 5.0));
        all.push(glyph("e", 105.0, 62.0, 5.0));
        // Raised and small: not of the line.
        all.push(Glyph { text: "2".into(), at: (110.0, 58.0), along: (3.0, 0.0), size: 6.0 });
        // The same text over itself is said once.
        all.push(glyph("n", 100.1, 62.0, 5.0));
        all.push(glyph("e", 105.1, 62.0, 5.0));
        let got: Vec<(String, f32, f32, f32)> = lines(&all).into_iter().map(|l| (l.text, l.at.0, l.at.1, l.long)).collect();
        assert_eq!(got, [("Hello world".into(), 100.0, 50.0, 53.0), ("X".into(), 300.0, 50.0, 5.0), ("ne".into(), 100.0, 62.0, 10.0), ("2".into(), 110.0, 58.0, 3.0)]);
        // Text that runs up the page keeps its way.
        let up = [Glyph { text: "a".into(), at: (10.0, 100.0), along: (0.0, -5.0), size: 10.0 }, Glyph { text: "b".into(), at: (10.0, 95.0), along: (0.0, -5.0), size: 10.0 }];
        assert_eq!(lines(&up), [Line { text: "ab".into(), at: (10.0, 100.0), way: (0.0, -1.0), long: 10.0, size: 10.0 }]);
    }

    #[test]
    fn what_is_a_pdf_is_told_by_type_or_by_name_and_start() {
        let res = |url: &str, ty: &str, bytes: &[u8]| Resource { bytes: bytes.to_vec(), content_type: ty.into(), url: url::Url::parse(url).unwrap(), status: 200, headers: Vec::new() };
        assert!(shows(&res("https://example.test/a", "application/pdf", b"")));
        assert!(shows(&res("https://example.test/a", "Application/PDF; qs=0.1", b"")));
        assert!(shows(&res("https://example.test/a.PDF?x=1", "application/octet-stream", b"%PDF-1.4\n")));
        assert!(shows(&res("file:///c:/docs/a.pdf", "", b"%PDF-1.7")));
        assert!(!shows(&res("https://example.test/a.pdf", "application/octet-stream", b"MZ")));
        assert!(!shows(&res("https://example.test/a.bin", "application/octet-stream", b"%PDF-1.4")));
        assert!(!shows(&res("https://example.test/a.pdf", "text/html", b"%PDF-1.4")));
    }
}
