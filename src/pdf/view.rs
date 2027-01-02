//! The viewer: a PDF shown as a page of the browser's own. Each page of the document is a box
//! holding a canvas that is drawn when it comes into view, under a layer of the page's text
//! (there to be selected, copied and found, not seen), its links and the fields of its form.
//!
//! The page runs as the site the file came from, so what is in the file never becomes markup, and
//! only a page that knows a document's number, which is not to be guessed, can ask about it.

use super::doc::{Doc, Problem, Target};
use super::form::{Kind, Press, Value};
use super::looks::For;
use super::render::{self, Glyph};
use super::save;
use crate::font::Fonts;
use crate::layout::Image;
use crate::map::HashMap;
use crate::net::Resource;
use crate::print::{self, Pages};
use serde_json::json;
use std::cell::RefCell;
use std::fmt::Write;
use std::rc::Rc;
use std::time::{Duration, Instant};
use url::Url;

/// CSS pixels to a point.
const PX: f32 = 96.0 / 72.0;
/// The most memory the drawn pages of a thread's documents are kept in, and the most pixels one is drawn on.
const KEPT: usize = 192 << 20;
const MOST_PIXELS: usize = 24 << 20;
/// How long, and for how many runs of text, the text of pages is read before a document is shown.
/// That of the pages after is asked for by the viewer's script, a little at a time.
const TEXT_TIME: Duration = Duration::from_secs(2);
const TEXT_RUNS: usize = if cfg!(test) { 3 } else { 40_000 };

/// A page of a document as a canvas shows it.
#[derive(Clone, Copy, PartialEq)]
struct Shows {
    doc: u64,
    page: usize,
    want: For,
    grey: bool,
}

struct Drawn {
    what: Shows,
    w: usize,
    h: usize,
    img: Rc<Image>,
    used: u64,
}

/// A document that is shown, and what it takes to open it again elsewhere.
#[derive(Clone)]
struct Open {
    doc: Rc<Doc>,
    name: Rc<str>,
    url: Url,
    password: Rc<Vec<u8>>,
}

#[derive(Default)]
struct Shown {
    docs: HashMap<u64, Open>,
    /// Documents that wait for a password.
    locked: HashMap<u64, Closed>,
    /// Documents opened for a page that is not built yet: they outlive the next clearing.
    fresh: Vec<u64>,
    /// Which page of which document each canvas element shows.
    canvases: HashMap<usize, Shows>,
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
        s.drawn.retain(|d| fresh.contains(&d.what.doc));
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

/// Which page of which document a canvas says it shows;
/// and, after another colon, whether as it is on paper, in colour or in grey.
fn said(what: &str) -> Option<Shows> {
    let mut parts = what.split(':');
    let (doc, page) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
    let paper = parts.next();
    Some(Shows { doc, page, want: if paper.is_some() { For::Paper } else { For::Screen }, grey: paper == Some("grey") })
}

/// Layout tells which canvas shows which page.
pub fn place(node: usize, what: &str) {
    let Some(what) = said(what) else { return };
    SHOWN.with(|s| {
        let mut s = s.borrow_mut();
        if s.docs.contains_key(&what.doc) {
            s.canvases.insert(node, what);
        }
    });
}

/// The picture of the page a canvas shows, at the size the canvas has on the screen: drawn now if
/// it is not at hand. Nothing for a canvas that shows no PDF.
pub fn picture(node: usize, w: f32, h: f32, scale: f32, fonts: &mut Fonts) -> Option<Rc<Image>> {
    SHOWN.with(|s| {
        let mut s = s.borrow_mut();
        let &what = s.canvases.get(&node)?;
        let (mut pw, mut ph) = ((w * scale).round().max(1.0) as usize, (h * scale).round().max(1.0) as usize);
        if pw.saturating_mul(ph) > MOST_PIXELS {
            // Larger than is drawn: drawn smaller, and stretched by whoever shows it.
            let k = (MOST_PIXELS as f32 / (pw as f32 * ph as f32)).sqrt();
            (pw, ph) = (((pw as f32 * k) as usize).max(1), ((ph as f32 * k) as usize).max(1));
        }
        s.clock += 1;
        let now = s.clock;
        if let Some(d) = s.drawn.iter_mut().find(|d| d.what == what && d.w == pw && d.h == ph) {
            d.used = now;
            return Some(d.img.clone());
        }
        let doc = s.docs.get(&what.doc)?.doc.clone();
        let mut img = render::draw_for(&doc, what.page, pw, ph, what.want, fonts)?;
        if what.grey {
            print::bleach(&mut img);
        }
        let img = Rc::new(img);
        s.drawn.retain(|d| d.what != what);
        s.drawn.push(Drawn { what, w: pw, h: ph, img: img.clone(), used: now });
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
.page{position:relative;margin:12px auto;background:#fff;overflow:hidden}\
.page canvas{position:absolute;left:0;top:0;width:100%;height:100%}\
.t{position:absolute;white-space:pre;color:transparent;line-height:1;cursor:text}\
.page a{position:absolute;display:block}.d{position:absolute;left:0;width:1px;height:1px}\
.f{position:absolute;box-sizing:border-box;margin:0;border:0;border-radius:0;padding:0 1px;appearance:none;background:rgba(120,160,255,.22);color:transparent;font-family:sans-serif;overflow:hidden;resize:none}\
.f:hover{background:rgba(120,160,255,.32)}.f:focus{outline:2px solid #1a73e8;outline-offset:0}.f.must{box-shadow:inset 0 0 0 1px #d93025}\
.f.x:focus{background:#fff;color:#000}.f.l{background:#fff;color:#000;overflow:auto;border:1px solid #777}.f.l:hover{background:#fff}.f.still:not(.l){background:none}.f.p{cursor:pointer;background:none}.f.p:hover{background:rgba(120,160,255,.2)}\
.more{position:absolute;box-sizing:border-box;margin:0;border:0;padding:0;width:14px;background:#dde5f8;color:#333;font-size:9px}\
.opts{position:absolute;z-index:1;max-height:200px;overflow:auto;background:#fff;color:#000;border:1px solid #777}.opts div{padding:2px 6px;cursor:pointer;white-space:nowrap}.opts div:hover{background:#d2e3fc}\
#note{position:fixed;left:0;right:0;bottom:24px;text-align:center;z-index:5}#note span{display:inline-block;max-width:80%;background:#202124;color:#fff;padding:10px 16px;border-radius:4px;box-shadow:0 2px 8px #0008}\
#pick{position:absolute;right:12px;top:34px;background:#323639;border:1px solid #1e2022;padding:6px;box-shadow:0 2px 8px #0008}#pick button{display:block;width:100%;text-align:left;margin:3px 0}\
.say{max-width:520px;margin:15vh auto;text-align:center;font-size:15px;line-height:1.5}.say h1{font-size:20px;font-weight:600}.say a{color:#9cf}.say form{display:flex;justify-content:center;align-items:center}.say input,.say button{font:inherit;padding:3px 8px;margin:0 3px}</style>";
/// Its tools: zoom, fit and the number of the page.
const TOOLS: &str = include_str!("view.js");

/// The page that shows a PDF a tab has gone to. The document is kept for its canvases, through
/// the clearing that comes when the page is built.
pub fn page(r: &Resource, fonts: &mut Fonts) -> String {
    open(Closed::new(r), b"", fonts)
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
    /// The link that keeps the file as it came.
    save: String,
    url: Url,
    fresh: bool,
    /// A password was tried already.
    tried: bool,
}

impl Closed {
    fn new(r: &Resource) -> Closed {
        let name = file_name(r);
        let from = match r.url.scheme() {
            "http" | "https" | "blob" => esc(r.url.as_str()),
            "data" => "#".into(),
            _ => String::new(),
        };
        // A file on the disk is there already: there is something to keep once it was filled in.
        let save = if from.is_empty() { "<a href=\"#\" id=keep hidden>Save</a>".into() } else { format!("<a href=\"{from}\" download=\"{}\">Save</a>", esc(&name)) };
        Closed { bytes: r.bytes.clone(), name, save, url: r.url.clone(), fresh: true, tried: false }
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
    if doc.foreign() {
        return sorry(
            "This form needs another program",
            "<p>It is an XFA form, whose pages are made by the program that opens it. Swish cannot show it or fill it in.</p><p>Programs that know such forms, such as Adobe Acrobat Reader, can open the file.</p>",
        );
    }
    let id = SHOWN.with(|s| {
        let mut s = s.borrow_mut();
        let id = s.number(file.fresh);
        s.docs.insert(id, Open { doc: doc.clone(), name: file.name.as_str().into(), url: file.url.clone(), password: Rc::new(password.to_vec()) });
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

/// How the fields of a page are to be filled in: a control of the page over each, clear as glass
/// until it is used, for what it holds is drawn on the canvas under it.
fn controls(doc: &Doc, page: usize, html: &mut String) {
    let form = doc.form();
    let to = doc.pages[page].matrix(1.0);
    let many = |t: &str| t.split('\n').map(esc).collect::<Vec<_>>().join("&#10;");
    for k in form.order(doc, page) {
        let w = &form.widgets[k];
        let f = &form.fields[w.field];
        // Hidden, or not to be seen on a screen.
        if w.flags & (2 | 32) != 0 || f.kind == Kind::Signature || w.dict.get("OC").is_some_and(|oc| doc.hidden(oc)) {
            continue;
        }
        let corners = [(w.rect[0], w.rect[1]), (w.rect[2], w.rect[3])].map(|p| to.apply(p));
        let (x, y) = (corners[0].0.min(corners[1].0) * PX, corners[0].1.min(corners[1].1) * PX);
        let (wide, high) = ((corners[0].0 - corners[1].0).abs() * PX, (corners[0].1 - corners[1].1).abs() * PX);
        if !(wide > 0.5 && high > 0.5 && x.is_finite() && y.is_finite()) {
            continue;
        }
        let open = doc.open_to(w.field);
        let size = match super::looks::size(&w.da) {
            s if s > 0.0 => s * PX,
            _ if f.multiline() || f.kind == Kind::List => 12.0 * PX,
            _ => (high * 0.75).clamp(5.0, 144.0),
        };
        let class = |own: &str| format!("f {own}{}{}", if open { "" } else { " still" }, if f.required() && open { " must" } else { "" });
        let mut style = format!("left:{};top:{};width:{};height:{};font-size:{}", rem(x), rem(y), rem(wide), rem(high), rem(size));
        if f.kind != Kind::List {
            style += match w.align {
                1 => ";text-align:center",
                2 => ";text-align:right",
                _ => "",
            };
        }
        let label = if f.tip.is_empty() { &f.name } else { &f.tip };
        let all = format!(" data-w={k} aria-label=\"{0}\" title=\"{0}\"{1}", esc(label), if f.required() { " aria-required=true" } else { "" });
        let stop = if open { "" } else { " disabled" };
        match (f.kind, doc.value(w.field)) {
            (Kind::Text, Value::Text(t)) => {
                let still = if open { "" } else { " readonly tabindex=-1" };
                let most = f.max.map(|m| format!(" maxlength={m}")).unwrap_or_default();
                if let Some(cells) = f.comb() {
                    // Each letter in the middle of its cell.
                    let (cell, letter) = (wide / cells as f32, size * 0.6);
                    let _ = write!(style, ";font-family:monospace;text-align:left;padding:0 0 0 {};letter-spacing:{}", rem(((cell - letter) / 2.0).max(0.0)), rem(cell - letter));
                }
                if f.multiline() {
                    let _ = write!(html, "<textarea class=\"{}\" style=\"{style}\"{all}{most}{still}>\n{}</textarea>", class("x"), many(&t));
                } else {
                    let _ = write!(html, "<input type={} autocomplete=off class=\"{}\" style=\"{style}\"{all}{most}{still} value=\"{}\">", if f.secret() { "password" } else { "text" }, class("x"), esc(&t));
                }
            }
            (Kind::Combo, Value::Text(t)) if f.typed() => {
                let _ = write!(html, "<input type=text autocomplete=off class=\"{}\" style=\"{style}\"{all}{stop} value=\"{}\">", class("x"), esc(f.shown(&t)));
                if open {
                    let _ = write!(html, "<button type=button class=more tabindex=-1 data-more={k} aria-label=Options style=\"left:calc({} - 14px);top:{};height:{}\">\u{25BE}</button>", rem(x + wide), rem(y), rem(high));
                }
            }
            (Kind::Combo, Value::Text(t)) => {
                let _ = write!(html, "<select class=\"{}\" style=\"{style}\"{all}{stop}>", class("x"));
                let at = f.options.iter().position(|o| o.0 == t);
                if at.is_none() {
                    let _ = write!(html, "<option value=-1 selected>{}</option>", esc(&t));
                }
                for (i, o) in f.options.iter().enumerate() {
                    let _ = write!(html, "<option value={i}{}>{}</option>", if at == Some(i) { " selected" } else { "" }, esc(&o.1));
                }
                html.push_str("</select>");
            }
            (Kind::List, Value::Picked(on)) => {
                let _ = write!(html, "<select size=2{} class=\"{}\" style=\"{style}\"{all}{stop}>", if f.many() { " multiple" } else { "" }, class("l"));
                for (i, o) in f.options.iter().enumerate() {
                    let _ = write!(html, "<option value={i}{}>{}</option>", if on.contains(&i) { " selected" } else { "" }, esc(&o.1));
                }
                html.push_str("</select>");
            }
            (Kind::Check | Kind::Radio, _) => {
                let on = super::looks::is_on(doc, w, f);
                let _ = write!(html, "<input type=checkbox autocomplete=off class=\"{}\" style=\"{style}\"{all}{stop}{}{}>", class("c"), if f.kind == Kind::Radio { " role=radio" } else { "" }, if on { " checked" } else { "" });
            }
            (Kind::Push, _) if doc.press(k) != Press::Nothing => {
                let _ = write!(html, "<button type=button class=\"f p\" style=\"{style}\"{all}></button>");
            }
            _ => {}
        }
    }
}

/// The pages of a document that is printed, opened once more on the thread that prints it.
pub(super) struct Paper {
    pub(super) doc: Doc,
    pub(super) fonts: Fonts,
}

impl Pages for Paper {
    fn count(&self) -> usize {
        self.doc.pages.len()
    }
    fn size(&self, page: usize) -> (f32, f32) {
        self.doc.pages[page].size()
    }
    fn draw(&mut self, page: usize, w: usize, h: usize) -> Option<Image> {
        render::draw_for(&self.doc, page, w, h, For::Paper, &mut self.fonts)
    }
    fn pdf(&mut self, pages: &[usize]) -> Result<Vec<u8>, String> {
        save::pages(&self.doc, pages, &mut self.fonts)
    }
}

/// Is the page of this thread a PDF that may be printed?
pub fn prints() -> bool {
    SHOWN.with(|s| s.borrow().docs.values().any(|o| o.doc.allows(Doc::PRINT)))
}

/// What a field holds, for the controls that show it.
fn holds(doc: &Doc, k: usize) -> serde_json::Value {
    let form = doc.form();
    let (w, f) = (&form.widgets[k], &form.fields[form.widgets[k].field]);
    match doc.value(w.field) {
        Value::Text(t) if f.typed() => json!(f.shown(&t)),
        // By its place in the list, as the options of the control have it.
        Value::Text(t) if f.kind == Kind::Combo => json!(f.options.iter().position(|o| o.0 == t).map_or(-1, |i| i as i64)),
        Value::Text(t) => json!(t),
        Value::On(_) => json!(super::looks::is_on(doc, w, f)),
        Value::Picked(p) => json!(p),
    }
}

/// The viewer's page asks about the document of one of its canvases, or has something done with
/// it. Both are JSON. Answers also whether the pages have to be drawn anew; and nothing at all to
/// whoever names a document that is not shown by this page.
pub fn ask(what: &str, want: &str, fonts: &mut Fonts) -> Option<(String, bool)> {
    let Shows { doc: id, page, .. } = said(what)?;
    let Open { doc, name, url, password } = SHOWN.with(|s| s.borrow().docs.get(&id).cloned())?;
    let want: serde_json::Value = serde_json::from_str(want).ok()?;
    let form = doc.form();
    let widget = want["w"].as_u64().map(|w| w as usize).filter(|w| *w < form.widgets.len());
    let wrong = |why: &str| Some((json!({ "error": why }).to_string(), false));
    // Which fields hold something else now.
    let mut changed: Vec<usize> = Vec::new();
    let mut more = json!({});
    match want["do"].as_str()? {
        // The text, links and fields of the page, for one that was shown without them.
        "text" => {
            doc.pages.get(page)?;
            let mut html = String::new();
            words(&doc, page, fonts, &mut html);
            // No marks are made any more: these lead to the top of a page.
            let mut mark = |t: &Target| match t {
                Target::Uri(u) => esc(u),
                Target::Page(p, _) => format!("#p{}", p + 1),
            };
            links(&doc, page, &mut mark, &mut html);
            controls(&doc, page, &mut html);
            return Some((json!({ "html": html }).to_string(), false));
        }
        "write" => {
            let f = form.widgets[widget?].field;
            let t = want["text"].as_str()?;
            // What is chosen or typed in a combo box is what is shown for an option, if it is one.
            let t = form.fields[f].options.iter().find(|o| form.fields[f].typed() && o.1 == t).map_or(t, |o| &o.0);
            changed.extend(doc.write(f, t).then_some(f));
        }
        "pick" => {
            let f = form.widgets[widget?].field;
            let picked: Vec<usize> = want["picked"].as_array()?.iter().filter_map(|p| Some(p.as_u64()? as usize)).collect();
            let done = match form.fields[f].kind {
                Kind::Combo => picked.first().and_then(|&p| form.fields[f].options.get(p)).is_some_and(|o| doc.write(f, &o.0)),
                _ => doc.pick(f, picked),
            };
            changed.extend(done.then_some(f));
        }
        "tick" => changed.extend(doc.tick(widget?).then_some(form.widgets[widget?].field)),
        "options" => {
            let all: Vec<&str> = form.fields[form.widgets[widget?].field].options.iter().map(|o| o.1.as_str()).collect();
            more = json!({ "options": all });
        }
        "press" => match doc.press(widget?) {
            Press::Reset(fields) => changed = doc.reset(&fields),
            Press::Go(Target::Page(p, _)) => more = json!({ "page": p }),
            Press::Go(Target::Uri(u)) => more = json!({ "go": u }),
            Press::Viewer(name) => more = json!({ "viewer": name }),
            Press::Send => more = json!({ "send": true }),
            Press::Nothing => {}
        },
        // Files are written only when the user has just asked for it.
        "save" if !crate::apart::lately() => return wrong("Press Save to keep the file"),
        "save" => {
            let file = if want["filled"] == true { save::filled(&doc, fonts) } else { Ok(doc.file.data.to_vec()) };
            let name = if name.to_ascii_lowercase().ends_with(".pdf") { name.to_string() } else { format!("{name}.pdf") };
            return match file.and_then(|f| crate::downloads::save(&name, &f, &url)) {
                Ok(k) => Some((json!({ "kept": k.name }).to_string(), false)),
                Err(e) => wrong(&format!("Not kept: {e}")),
            };
        }
        "print" | "printers" | "about" | "chosen" | "place" | "progress" | "stop" if !doc.allows(Doc::PRINT) => return wrong("This PDF may not be printed"),
        "print" | "printers" | "about" | "chosen" | "place" | "progress" | "stop" => {
            let size = |p: usize| doc.pages[p].size();
            let title = doc.title.clone().unwrap_or_else(|| name.to_string());
            let make = || -> print::Make {
                let (bytes, password, edits) = (doc.file.data.to_vec(), password.to_vec(), doc.edits());
                Box::new(move || {
                    let doc = Doc::open_with(bytes, &password).map_err(|_| "The file cannot be read again".to_string())?;
                    doc.refill(edits);
                    Ok(Box::new(Paper { doc, fonts: Fonts::new() }))
                })
            };
            return Some((print::ask(&want, &title, &url, doc.pages.len(), &size, crate::apart::lately(), make).to_string(), false));
        }
        _ => return None,
    }
    let places: Vec<usize> = changed.iter().flat_map(|&f| form.fields[f].widgets.iter().copied()).collect();
    SHOWN.with(|s| s.borrow_mut().drawn.retain(|d| d.what.doc != id || !places.iter().any(|&w| form.widgets[w].page == d.what.page)));
    // One that did not take what it was given shows again what it holds.
    let tell: serde_json::Map<String, serde_json::Value> = places.iter().copied().chain(widget).map(|w| (w.to_string(), holds(&doc, w))).collect();
    more["holds"] = tell.into();
    more["filled"] = json!(!doc.edits().is_empty());
    Some((more.to_string(), !places.is_empty()))
}

fn write_page(doc: &Doc, id: u64, file: &Closed, fonts: &mut Fonts) -> String {
    let title = doc.title.clone().unwrap_or_else(|| file.name.clone());
    let count = doc.pages.len();
    let mut html = String::with_capacity(count * 256 + 4096);
    let _ = write!(
        html,
        "<!DOCTYPE html><html><head><meta charset=utf-8><title>{0}</title>{LOOK}</head><body><div id=bar><b>{0}</b>\
         <span class=tools><input id=number value=1 inputmode=numeric autocomplete=off aria-label=Page></span><span>{1}{count}{2}</span>\
         <span class=tools><button id=less title=\"Zoom out\">\u{2212}</button><button id=size title=\"Actual size\">100%</button><button id=more title=\"Zoom in\">+</button></span>\
         <span class=\"tools fits\"><button id=wide>Fit width</button><button id=whole>Fit page</button></span>",
        esc(&title),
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
    // What the script of the page works, which is why it is not there without it.
    let print = if doc.allows(Doc::PRINT) { "<span class=tools><button id=print title=\"Print (Ctrl+P)\">Print</button></span>" } else { "" };
    let _ = write!(html, "{print}{}</div><div id=all>", file.save);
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
            controls(doc, i, &mut body);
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
    let _ = write!(html, "</div><script>{}\n{TOOLS}</script></body></html>", print::PANEL);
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
