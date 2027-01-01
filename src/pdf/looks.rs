//! What annotations look like (PDF 32000-1, 12.5.5). Most bring a picture of themselves; for
//! fields that were filled in, and for those and the commoner notes that bring none, one is made
//! here, as a piece of page content: to be shown, printed, and kept in the file for other readers.

use super::doc::{rect, Doc};
use super::font::Font;
use super::form::{Field, Kind, Value, Widget};
use super::object::{text, Dict, Lexer, Obj, Stream, Tok};
use crate::font::Fonts;
use crate::vector::Mat;
use std::fmt::Write;
use std::rc::Rc;

/// The most annotations of a page that are looked at.
pub const MOST: usize = 5000;
/// The sizes tried for text that is to be as large as fits; text of several lines tries only the first few.
const SIZES: [f32; 25] = [4.0, 6.0, 8.0, 9.0, 10.0, 12.0, 14.0, 18.0, 20.0, 25.0, 30.0, 35.0, 40.0, 45.0, 50.0, 55.0, 60.0, 70.0, 80.0, 90.0, 100.0, 110.0, 120.0, 130.0, 144.0];
/// How many points of lines drawn by hand are followed, and how many lines of text are set.
const MOST_POINTS: usize = 200_000;
const MOST_LINES: usize = 2000;
/// A quarter of a circle as a curve: how far its handles reach.
const ROUND: f32 = 0.5523;

/// What the looks of a page are wanted for.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum For {
    Screen,
    Paper,
    /// To read the text of: what fields hold is not of it, as the viewer has them there to be filled in.
    Text,
}

/// The looks of the annotations of a page, each with where it goes in the page's space.
pub fn shown(doc: &Doc, page: usize, want: For, mut fonts: Option<&mut Fonts>) -> Vec<(Rc<Stream>, Mat)> {
    let file = &doc.file;
    let form = doc.form();
    let mut out = Vec::new();
    let Some(info) = doc.pages.get(page) else { return out };
    let annots = file.at(&info.dict, "Annots");
    for (index, a) in annots.array().unwrap_or(&[]).iter().enumerate().take(MOST) {
        let Obj::Dict(a) = file.resolve(a) else { continue };
        let flags = file.at(&a, "F").int().unwrap_or(0);
        // Hidden; not to be looked at, or to be printed only if it says so.
        if flags & 2 != 0 || if want == For::Paper { flags & 4 == 0 } else { flags & 32 != 0 } {
            continue;
        }
        if file.at(&a, "Subtype").name() == Some("Popup") || a.get("OC").is_some_and(|oc| doc.hidden(oc)) {
            continue;
        }
        let own = match form.place(page, index) {
            Some(w) if want == For::Text && matches!(form.fields[form.widgets[w].field].kind, Kind::Text | Kind::Combo | Kind::List) => None,
            Some(w) => widget(doc, w, fonts.as_deref_mut()),
            None => brought(doc, &a, file.at(&a, "AS").name()).or_else(|| note(doc, &a, fonts.as_deref_mut())),
        };
        let Some(own) = own else { continue };
        if let Some(m) = rect(&file.at(&a, "Rect")).and_then(|r| fitted(doc, &own, r)) {
            out.push((own, m));
        }
    }
    out
}

/// The look an annotation brings, in the state it is in.
fn brought(doc: &Doc, a: &Dict, state: Option<&str>) -> Option<Rc<Stream>> {
    let looks = doc.file.at(a, "AP");
    match doc.file.at(looks.dict()?, "N") {
        Obj::Stream(s) => Some(s),
        Obj::Dict(states) => doc.file.at(&states, state?).stream().cloned(),
        _ => None,
    }
}

/// How a look is fitted to its rectangle (12.5.5, algorithm 8.1).
fn fitted(doc: &Doc, look: &Stream, r: [f32; 4]) -> Option<Mat> {
    let b = doc.file.at(&look.dict, "BBox").nums();
    if b.len() != 4 {
        return None;
    }
    let m = super::render::mat(&doc.file.at(&look.dict, "Matrix").nums()).unwrap_or(Mat::ID);
    let corners = [(b[0], b[1]), (b[2], b[1]), (b[2], b[3]), (b[0], b[3])].map(|p| m.apply(p));
    let (x0, x1) = (corners.iter().map(|p| p.0).fold(f32::MAX, f32::min), corners.iter().map(|p| p.0).fold(f32::MIN, f32::max));
    let (y0, y1) = (corners.iter().map(|p| p.1).fold(f32::MAX, f32::min), corners.iter().map(|p| p.1).fold(f32::MIN, f32::max));
    if !(x1 - x0 >= 1e-6 && y1 - y0 >= 1e-6) {
        return None;
    }
    let (kx, ky) = ((r[2] - r[0]) / (x1 - x0), (r[3] - r[1]) / (y1 - y0));
    Some(Mat { a: kx, b: 0.0, c: 0.0, d: ky, e: r[0] - x0 * kx, f: r[1] - y0 * ky })
}

/// The look of a place of a field, with what the field holds now.
pub fn widget(doc: &Doc, w: usize, fonts: Option<&mut Fonts>) -> Option<Rc<Stream>> {
    let form = doc.form();
    let w = &form.widgets[w];
    let f = &form.fields[w.field];
    let bare = || doc.file.at(&w.dict, "AP").dict().is_none_or(|a| !a.has("N"));
    match f.kind {
        Kind::Check | Kind::Radio => {
            let on = is_on(doc, w, f);
            if unmarked(doc, w) {
                return made(doc, w, f, on, fonts);
            }
            brought(doc, &w.dict, Some(if on { &w.on } else { "Off" }))
        }
        Kind::Push => brought(doc, &w.dict, file_state(doc, w).as_deref()).or_else(|| made(doc, w, f, false, fonts)),
        Kind::Signature => brought(doc, &w.dict, None),
        _ if doc.changed(w.field) || form.stale || bare() => made(doc, w, f, false, fonts),
        _ => brought(doc, &w.dict, file_state(doc, w).as_deref()).or_else(|| made(doc, w, f, false, fonts)),
    }
}

/// Does a box bring no look for when it is on, or one that does not say how large it is? Then all its looks are made.
fn unmarked(doc: &Doc, w: &Widget) -> bool {
    brought(doc, &w.dict, Some(&w.on)).is_none_or(|s| doc.file.at(&s.dict, "BBox").nums().len() != 4)
}

/// The looks of a box on and off, where it does not bring them.
pub fn marks(doc: &Doc, w: &Widget, f: &Field) -> Option<[Rc<Stream>; 2]> {
    if !unmarked(doc, w) {
        return None;
    }
    Some([made(doc, w, f, true, None)?, made(doc, w, f, false, None)?])
}

fn file_state(doc: &Doc, w: &Widget) -> Option<String> {
    doc.file.at(&w.dict, "AS").name().map(str::to_string)
}

/// Is a box or a radio button on at this place?
pub fn is_on(doc: &Doc, w: &Widget, f: &Field) -> bool {
    let Value::On(on) = doc.value(w.field) else { return false };
    f.widgets.iter().position(|&k| std::ptr::eq(&doc.form().widgets[k], w)).and_then(|i| on.get(i).copied()).unwrap_or(false)
}

/// A colour as the operators that set it: none for no colour at all.
fn colour(c: &[f32], stroke: bool) -> Option<String> {
    let op = match (c.len(), stroke) {
        (1, false) => "g",
        (1, true) => "G",
        (3, false) => "rg",
        (3, true) => "RG",
        (4, false) => "k",
        (4, true) => "K",
        _ => return None,
    };
    Some(c.iter().map(|v| format!("{} ", n(v.clamp(0.0, 1.0)))).collect::<String>() + op)
}

/// A number as content has it.
fn n(v: f32) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" || s.is_empty() { "0".into() } else { s.into() }
}

/// What the `DA` of a field or a note says: the name and size of its font, and its colour.
struct Said {
    font: String,
    size: f32,
    colour: String,
}

/// The size a `DA` gives text; nought for as large as fits.
pub fn size(da: &[u8]) -> f32 {
    said(da).size
}

fn said(da: &[u8]) -> Said {
    let mut out = Said { font: String::new(), size: 0.0, colour: "0 g".into() };
    let mut lx = Lexer::new(da, 0, false);
    let mut args: Vec<Obj> = Vec::new();
    loop {
        match lx.next() {
            Tok::End => return out,
            Tok::Obj(o) if args.len() < 16 => args.push(o),
            Tok::Obj(_) => {}
            Tok::Op(op) => {
                let nums: Vec<f32> = args.iter().filter_map(|o| o.num()).filter(|v| v.is_finite()).collect();
                match op {
                    b"Tf" => {
                        out.font = args.iter().find_map(|o| o.name()).unwrap_or("").to_string();
                        out.size = nums.last().copied().unwrap_or(0.0).abs().min(1000.0);
                    }
                    b"g" | b"rg" | b"k" => out.colour = colour(&nums, false).unwrap_or(out.colour),
                    _ => {}
                }
                args.clear();
            }
        }
    }
}

/// A character set: which of the fonts at hand shows it, its code there, and how wide it is to an em.
#[derive(Clone, Copy)]
struct Set {
    face: usize,
    code: u8,
    wide: f32,
    c: char,
}

/// The fonts a piece of text is set in: the one it asks for; a plain one; and for what neither
/// has, one made here of the outlines of the system's fonts, so that any reader can show it.
struct Case<'a> {
    fonts: Option<&'a mut Fonts>,
    faces: Vec<(String, Obj, Rc<Font>)>,
    /// The characters of the made font: what draws each, and how wide it is.
    drawn: Vec<(char, Vec<u8>, f32)>,
    rise: f32,
    drop: f32,
}

/// The faces of made fonts are numbered from here, each holding this many characters.
const MADE: usize = 8;
const HOLDS: usize = 250;

impl<'a> Case<'a> {
    fn new(doc: &Doc, name: &str, fonts: Option<&'a mut Fonts>, own: &Dict) -> Case<'a> {
        let file = &doc.file;
        let mut faces = Vec::new();
        let mut line = (0.0, 0.0);
        let found = [file.at(own, "DR"), doc.form().resources.clone()].iter().find_map(|r| file.at(r.dict()?, "Font").dict()?.get(name).cloned());
        if let Some((o, font)) = found.and_then(|o| Some((o.clone(), doc.font(&o)?))) {
            let d = file.resolve(&o);
            let desc = d.dict().map(|d| file.at(d, "FontDescriptor")).unwrap_or(Obj::Null);
            let at = |k: &str| desc.dict().and_then(|d| file.at(d, k).num()).filter(|v| v.is_finite()).unwrap_or(0.0) / 1000.0;
            line = (at("Ascent"), at("Descent"));
            faces.push((name.to_string(), o, font));
        }
        let plain = Dict::default().with("Type", Obj::of("Font")).with("Subtype", Obj::of("Type1")).with("BaseFont", Obj::of("Helvetica")).with("Encoding", Obj::of("WinAnsiEncoding"));
        let font = doc.plain.get_or_init(|| Rc::new(Font::load(file, &plain))).clone();
        faces.push((if faces.is_empty() && !name.is_empty() { name.to_string() } else { "SwPlain".into() }, plain.into(), font));
        let (rise, drop) = if (0.3..2.0).contains(&line.0) && (-1.0..=0.0).contains(&line.1) { line } else { (0.75, -0.25) };
        Case { fonts, faces, drawn: Vec::new(), rise, drop }
    }

    fn set(&mut self, c: char) -> Option<Set> {
        for (face, f) in self.faces.iter().enumerate() {
            if let Some((code, wide)) = f.2.code(c) {
                return Some(Set { face, code, wide, c });
            }
        }
        let at = match self.drawn.iter().position(|d| d.0 == c) {
            Some(at) => at,
            None if self.drawn.len() < HOLDS * 4 => {
                let (proc, wide) = outline(c, self.fonts.as_deref_mut()?)?;
                self.drawn.push((c, proc, wide));
                self.drawn.len() - 1
            }
            None => return None,
        };
        Some(Set { face: MADE + at / HOLDS, code: (at % HOLDS) as u8 + 1, wide: self.drawn[at].2, c })
    }

    fn line(&mut self, s: &str) -> Vec<Set> {
        s.chars().filter_map(|c| self.set(c)).collect()
    }

    fn name(&self, face: usize) -> String {
        if face >= MADE { format!("SwMade{}", face - MADE) } else { self.faces[face].0.clone() }
    }

    /// The operators that show a line from where the pen is.
    fn show(&self, line: &[Set], size: f32, out: &mut String) {
        for run in line.chunk_by(|a, b| a.face == b.face) {
            let _ = write!(out, "/{} {} Tf <", escaped(&self.name(run[0].face)), n(size));
            for s in run {
                let _ = write!(out, "{:02X}", s.code);
            }
            out.push_str("> Tj\n");
        }
    }

    /// The fonts used, for the resources of what was set.
    fn resources(&self, out: &str) -> Obj {
        let mut fonts = Dict::default();
        for (name, o, _) in &self.faces {
            if out.contains(&format!("/{} ", escaped(name))) {
                fonts.set(name, o.clone());
            }
        }
        for (k, part) in self.drawn.chunks(HOLDS).enumerate() {
            fonts.set(&self.name(MADE + k), type3(part));
        }
        Dict::default().with("Font", fonts.into()).into()
    }
}

/// A name as content writes it, without the stroke before it.
pub fn escaped(name: &str) -> String {
    let mut out = String::new();
    for b in name.bytes() {
        if b.is_ascii_graphic() && !super::object::is_delim(b) && b != b'#' {
            out.push(b as char);
        } else {
            let _ = write!(out, "#{b:02X}");
        }
    }
    out
}

/// A character of the system's fonts as the content that draws it, in thousandths of an em.
fn outline(c: char, fonts: &mut Fonts) -> Option<(Vec<u8>, f32)> {
    let stack = fonts.resolve(&["sans-serif".to_string()], 400, false);
    let mut lines = Vec::new();
    let wide = fonts.shape(stack, 1.0, &c.to_string(), (0.0, 0.0), 0.0, 400.0, &mut lines, &mut Vec::new()) * 1000.0;
    let mut out = format!("{} 0 -1000 -1000 3000 2000 d1\n", n(wide));
    for (points, _) in &lines {
        for (i, p) in points.iter().enumerate() {
            let _ = writeln!(out, "{} {} {}", (p.0 * 1000.0).round(), (-p.1 * 1000.0).round(), if i == 0 { "m" } else { "l" });
        }
        out.push_str("h\n");
    }
    out.push_str("f");
    (wide > 0.0 || !lines.is_empty()).then(|| (out.into_bytes(), wide / 1000.0))
}

/// A Type 3 font (9.6.5) of characters drawn one by one, with what each is to someone copying them.
fn type3(part: &[(char, Vec<u8>, f32)]) -> Obj {
    let (mut procs, mut names, mut widths) = (Dict::default(), vec![Obj::Int(1)], Vec::new());
    let mut says = String::from("/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapName /SwMade def /CMapType 2 def\n1 begincodespacerange <01> <FF> endcodespacerange\n");
    for (i, (c, proc, wide)) in part.iter().enumerate() {
        let name = format!("g{i}");
        procs.set(&name, Stream::made(Dict::default(), proc.clone()));
        names.push(Obj::of(&name));
        widths.push(Obj::Real((*wide * 1000.0) as f64));
        let units: String = c.encode_utf16(&mut [0; 2]).iter().map(|u| format!("{u:04X}")).collect();
        let _ = writeln!(says, "1 beginbfchar <{:02X}> <{units}> endbfchar", i + 1);
    }
    says.push_str("endcmap end end");
    Dict::default()
        .with("Type", Obj::of("Font"))
        .with("Subtype", Obj::of("Type3"))
        .with("FontBBox", Obj::list(vec![Obj::Int(0); 4]))
        .with("FontMatrix", Obj::list([0.001, 0.0, 0.0, 0.001, 0.0, 0.0].map(Obj::Real).to_vec()))
        .with("FirstChar", Obj::Int(1))
        .with("LastChar", Obj::Int(part.len() as i64))
        .with("Widths", Obj::list(widths))
        .with("Encoding", Dict::default().with("Type", Obj::of("Encoding")).with("Differences", Obj::list(names)).into())
        .with("CharProcs", procs.into())
        .with("Resources", Dict::default().into())
        .with("ToUnicode", Stream::made(Dict::default(), says.into_bytes()))
        .into()
}

fn width(line: &[Set]) -> f32 {
    line.iter().map(|s| s.wide).sum()
}

/// Break text into lines no wider than `room` ems: at its own breaks, after spaces, and within words that fit no line.
fn broken(case: &mut Case, text: &str, room: f32) -> Vec<Vec<Set>> {
    let mut out = Vec::new();
    for hard in text.split('\n') {
        let all = case.line(hard);
        let (mut from, mut last, mut wide) = (0, 0, 0.0);
        for i in 0..all.len() {
            wide += all[i].wide;
            if all[i].c == ' ' {
                last = i + 1;
            } else if wide > room && i > from {
                let at = if last > from { last } else { i };
                out.push(all[from..at].to_vec());
                (from, last) = (at, at);
                wide = width(&all[from..=i]);
            }
            if out.len() >= MOST_LINES {
                return out;
            }
        }
        out.push(all[from..].to_vec());
    }
    out
}

/// A border (12.5.4) and what it encloses.
struct Border {
    width: f32,
    style: u8,
    dash: Vec<f32>,
}

fn border(doc: &Doc, a: &Dict) -> Border {
    let bs = doc.file.at(a, "BS");
    let old = doc.file.at(a, "Border");
    let wide = |o: Option<&Obj>| o.map(|o| doc.file.resolve(o)).and_then(|o| o.num()).filter(|v| v.is_finite()).map(|v| v.clamp(0.0, 200.0));
    match bs.dict() {
        Some(d) => Border {
            width: wide(d.get("W")).unwrap_or(1.0),
            style: doc.file.at(d, "S").name().and_then(|s| s.bytes().next()).unwrap_or(b'S'),
            dash: Some(doc.file.at(d, "D").nums()).filter(|d| !d.is_empty() && d.len() < 16).unwrap_or_else(|| vec![3.0]),
        },
        None => {
            let b = old.array().unwrap_or(&[]);
            let dash = b.get(3).map(|o| doc.file.resolve(o).nums()).filter(|d| !d.is_empty() && d.len() < 16);
            Border { width: wide(b.get(2)).unwrap_or(1.0), style: if dash.is_some() { b'D' } else { b'S' }, dash: dash.unwrap_or_default() }
        }
    }
}

fn dashes(d: &[f32]) -> String {
    format!("[{}] 0 d ", d.iter().map(|v| n(v.max(0.0))).collect::<Vec<_>>().join(" "))
}

fn ellipse(x0: f32, y0: f32, x1: f32, y1: f32) -> String {
    let (cx, cy, rx, ry) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0, (x1 - x0) / 2.0, (y1 - y0) / 2.0);
    let p = |x: f32, y: f32| format!("{} {} ", n(cx + x * rx), n(cy + y * ry));
    let mut out = p(1.0, 0.0) + "m ";
    for (a, b) in [((1.0, 0.0), (0.0, 1.0)), ((0.0, 1.0), (-1.0, 0.0)), ((-1.0, 0.0), (0.0, -1.0)), ((0.0, -1.0), (1.0, 0.0))] {
        out += &(p(a.0 + b.0 * ROUND, a.1 + b.1 * ROUND) + &p(b.0 + a.0 * ROUND, b.1 + a.1 * ROUND) + &p(b.0, b.1) + "c ");
    }
    out + "h "
}

/// Make the look of a place of a field (12.7.3.3); `on` is for boxes and radio buttons.
fn made(doc: &Doc, w: &Widget, f: &Field, on: bool, fonts: Option<&mut Fonts>) -> Option<Rc<Stream>> {
    let (wide, high) = (w.rect[2] - w.rect[0], w.rect[3] - w.rect[1]);
    if !(wide > 0.0 && high > 0.0 && wide < 1e5 && high < 1e5) {
        return None;
    }
    let mk = doc.file.at(&w.dict, "MK");
    let mk = mk.dict().cloned().unwrap_or_default();
    // Turned a quarter, its width is the height of its box.
    let turns = (doc.file.at(&mk, "R").num().unwrap_or(0.0) / 90.0).round().rem_euclid(4.0) as u8;
    let (bw, bh) = if turns % 2 == 1 { (high, wide) } else { (wide, high) };
    let matrix = match turns {
        1 => Some([0.0, 1.0, -1.0, 0.0, wide, 0.0]),
        2 => Some([-1.0, 0.0, 0.0, -1.0, wide, high]),
        3 => Some([0.0, -1.0, 1.0, 0.0, 0.0, high]),
        _ => None,
    };
    let b = border(doc, &w.dict);
    let (back, line) = (doc.file.at(&mk, "BG").nums(), doc.file.at(&mk, "BC").nums());
    let caption = doc.file.at(&mk, "CA").bytes().map(text).unwrap_or_default();
    // Which mark says that it is on (the characters of ZapfDingbats).
    let mark = match caption.chars().next() {
        Some(c @ ('4' | 'l' | '8' | 'u' | 'n' | 'H')) => c,
        _ if f.kind == Kind::Radio => 'l',
        _ => '4',
    };
    let round = f.kind == Kind::Radio && mark == 'l';
    let mut out = String::new();
    let shape = |by: f32| if round { let r = bw.min(bh) / 2.0 - by; ellipse(bw / 2.0 - r, bh / 2.0 - r, bw / 2.0 + r, bh / 2.0 + r) } else { format!("{} {} {} {} re ", n(by), n(by), n(bw - 2.0 * by), n(bh - 2.0 * by)) };
    if let Some(c) = colour(&back, false) {
        let _ = writeln!(out, "q {c} {}f Q", shape(0.0));
    }
    if let (Some(c), true) = (colour(&line, true), b.width > 0.0) {
        let half = b.width / 2.0;
        let dash = if b.style == b'D' { dashes(&b.dash) } else { String::new() };
        if b.style == b'U' {
            let _ = writeln!(out, "q {c} {} w 0 {} m {} {} l S Q", n(b.width), n(half), n(bw), n(half));
        } else {
            let _ = writeln!(out, "q {c} {dash}{} w {}S Q", n(b.width), shape(half));
        }
        if matches!(b.style, b'B' | b'I') && !round {
            // Light from the top left on a raised one, from the bottom right on one sunk in.
            let (i, o) = (b.width, 2.0 * b.width);
            let (lit, dark) = if b.style == b'B' { ("1 g", "0.5 g") } else { ("0.5 g", "0.75 g") };
            let _ = writeln!(out, "q {lit} {} {} m {} {} l {} {} l {} {} l {} {} l {} {} l f Q", n(i), n(i), n(i), n(bh - i), n(bw - i), n(bh - i), n(bw - o), n(bh - o), n(o), n(bh - o), n(o), n(o));
            let _ = writeln!(out, "q {dark} {} {} m {} {} l {} {} l {} {} l {} {} l {} {} l f Q", n(bw - i), n(bh - i), n(bw - i), n(i), n(i), n(i), n(o), n(o), n(bw - o), n(o), n(bw - o), n(bh - o));
        }
    }
    let pad = if matches!(b.style, b'B' | b'I') { 2.0 * b.width } else { b.width };
    let (x0, y0, x1, y1) = (pad, pad, bw - pad, bh - pad);
    let says = said(&w.da);
    let mut resources = Obj::from(Dict::default());
    match f.kind {
        Kind::Check | Kind::Radio if on && x1 > x0 && y1 > y0 => {
            let _ = writeln!(out, "q {} {}f Q", says.colour, tick(mark, x0, y0, x1, y1));
        }
        Kind::Push | Kind::Text | Kind::Combo | Kind::List if x1 > x0 && y1 > y0 => {
            let mut case = Case::new(doc, &says.font, fonts, &w.dict);
            let mut body = String::new();
            let inside = (x0, y0, x1, y1);
            match (f.kind, doc.value(w.field)) {
                (Kind::Push, _) => {
                    // A button may bring only its picture, and no words (`TP` 1).
                    if doc.file.at(&mk, "TP").int() != Some(1) {
                        written(&mut case, &caption, &says, inside, 1, false, &mut body);
                    }
                }
                (Kind::List, Value::Picked(on)) => listed(doc, &mut case, w, f, &on, &says, inside, &mut body),
                (_, Value::Text(t)) => match f.comb() {
                    Some(cells) => {
                        // Its cells are parted by lines like those around it.
                        if let (Some(c), true) = (colour(&line, true), b.width > 0.0 && matches!(b.style, b'S' | b'D')) {
                            let dash = if b.style == b'D' { dashes(&b.dash) } else { String::new() };
                            let _ = write!(body, "q {c} {dash}{} w ", n(b.width));
                            for i in 1..cells.min(MOST_LINES) {
                                let x = n(x0 + (x1 - x0) * i as f32 / cells as f32);
                                let _ = write!(body, "{x} {} m {x} {} l ", n(y0), n(y1));
                            }
                            body.push_str("S Q\n");
                        }
                        combed(&mut case, &t, cells, &says, inside, &mut body);
                    }
                    None => {
                        let t = if f.secret() { "*".repeat(t.chars().count()) } else if f.kind == Kind::Combo { f.shown(&t).to_string() } else { t };
                        written(&mut case, &t, &says, inside, w.align, f.multiline(), &mut body);
                    }
                },
                _ => {}
            }
            resources = case.resources(&body);
            let _ = writeln!(out, "/Tx BMC\nq {} {} {} {} re W n\n{body}Q\nEMC", n(x0), n(y0), n(x1 - x0), n(y1 - y0));
        }
        _ => {}
    }
    Some(piece([0.0, 0.0, bw, bh], matrix, resources, out))
}

/// A piece of content as a form (8.10).
fn piece(bbox: [f32; 4], matrix: Option<[f32; 6]>, resources: Obj, out: String) -> Rc<Stream> {
    let mut d = Dict::default().with("Type", Obj::of("XObject")).with("Subtype", Obj::of("Form")).with("FormType", Obj::Int(1)).with("BBox", Obj::numbers(&bbox)).with("Resources", resources);
    if let Some(m) = matrix {
        d.set("Matrix", Obj::numbers(&m));
    }
    Stream::made(d, out.into_bytes()).stream().cloned().expect("a stream just made")
}

/// The mark of a box that is on, drawn: a tick, a disc, a cross, a diamond, a square or a star.
fn tick(mark: char, x0: f32, y0: f32, x1: f32, y1: f32) -> String {
    let (cx, cy, side) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0, (x1 - x0).min(y1 - y0));
    let points = |p: &[(f32, f32)]| p.iter().enumerate().map(|(i, p)| format!("{} {} {} ", n(cx + p.0 * side), n(cy + p.1 * side), if i == 0 { "m" } else { "l" })).collect::<String>() + "h ";
    match mark {
        'l' => ellipse(cx - side / 4.0, cy - side / 4.0, cx + side / 4.0, cy + side / 4.0),
        '8' => points(&[(-0.4, -0.32), (-0.08, 0.0), (-0.4, 0.32), (-0.32, 0.4), (0.0, 0.08), (0.32, 0.4), (0.4, 0.32), (0.08, 0.0), (0.4, -0.32), (0.32, -0.4), (0.0, -0.08), (-0.32, -0.4)]),
        'u' => points(&[(-0.4, 0.0), (0.0, 0.4), (0.4, 0.0), (0.0, -0.4)]),
        'n' => points(&[(-0.35, -0.35), (-0.35, 0.35), (0.35, 0.35), (0.35, -0.35)]),
        'H' => {
            let at = |i: usize| {
                let (a, r) = (std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0, if i % 2 == 0 { 0.45 } else { 0.18 });
                (a.cos() * r, a.sin() * r)
            };
            points(&(0..10).map(at).collect::<Vec<_>>())
        }
        _ => points(&[(-0.38, 0.02), (-0.27, 0.11), (-0.11, -0.13), (0.32, 0.4), (0.38, 0.34), (-0.09, -0.36)]),
    }
}

/// Text in a box, in one line halfway up it or in several from its top; `align` is 0 for the left, 1 for the middle, 2 for the right.
fn written(case: &mut Case, t: &str, says: &Said, (x0, y0, x1, y1): (f32, f32, f32, f32), align: i64, many: bool, out: &mut String) {
    if t.is_empty() {
        return;
    }
    let (wide, high, em) = (x1 - x0, y1 - y0, case.rise - case.drop);
    let (size, lines) = if many {
        let fits = |case: &mut Case, size: f32| {
            let lines = broken(case, t, wide / size);
            (lines.len() as f32 * em * size <= high, lines)
        };
        match says.size {
            s if s > 0.0 => (s, fits(case, s).1),
            _ => SIZES[..6].iter().rev().map(|&s| (s, fits(case, s))).find(|(s, f)| f.0 || *s == SIZES[0]).map(|(s, f)| (s, f.1)).expect("the smallest size is taken"),
        }
    } else {
        let line = case.line(t);
        let wider = width(&line);
        let size = if says.size > 0.0 { says.size } else { SIZES.iter().rev().copied().find(|s| s * em <= high && s * wider <= wide).unwrap_or(SIZES[0]) };
        (size, vec![line])
    };
    let mut y = if many { y1 } else { (y0 + y1 + em * size) / 2.0 } - case.rise * size;
    let _ = writeln!(out, "BT\n{}", says.colour);
    for line in &lines {
        // What is below the box is not seen, and need not be written.
        if y + case.rise * size < y0 {
            break;
        }
        let free = wide - width(line) * size;
        let x = x0 + match align {
            1 => free / 2.0,
            2 => free,
            _ => 0.0,
        };
        // A line longer than the box shows its beginning.
        let _ = writeln!(out, "1 0 0 1 {} {} Tm", n(x.max(x0)), n(y));
        case.show(line, size, out);
        y -= em * size;
    }
    out.push_str("ET\n");
}

/// Text with a cell for each of its characters (12.7.4.3).
fn combed(case: &mut Case, t: &str, cells: usize, says: &Said, (x0, y0, x1, y1): (f32, f32, f32, f32), out: &mut String) {
    let (cell, em) = ((x1 - x0) / cells as f32, case.rise - case.drop);
    let line = case.line(t);
    let widest = line.iter().map(|s| s.wide).fold(0.0, f32::max);
    let size = if says.size > 0.0 { says.size } else { SIZES.iter().rev().copied().find(|s| s * em <= y1 - y0 && s * widest <= cell).unwrap_or(SIZES[0]) };
    let y = (y0 + y1 + em * size) / 2.0 - case.rise * size;
    let _ = writeln!(out, "BT\n{}", says.colour);
    for (i, s) in line.iter().enumerate().take(cells) {
        let _ = writeln!(out, "1 0 0 1 {} {} Tm", n(x0 + cell * i as f32 + (cell - s.wide * size) / 2.0), n(y));
        case.show(&[*s], size, out);
    }
    out.push_str("ET\n");
}

/// The options of a list box, those chosen on a ground of their own (12.7.4.4).
#[allow(clippy::too_many_arguments)]
fn listed(doc: &Doc, case: &mut Case, w: &Widget, f: &Field, on: &[usize], says: &Said, (x0, y0, x1, y1): (f32, f32, f32, f32), out: &mut String) {
    let size = if says.size > 0.0 { says.size } else { 12.0 };
    let em = (case.rise - case.drop) * size;
    let fit = (((y1 - y0) / em) as usize).max(1);
    // It is scrolled to where the file says, or as far as it takes to see the first that is chosen.
    let said = doc.file.at(&w.dict, "TI").int().and_then(|t| usize::try_from(t).ok()).unwrap_or(0).min(f.options.len().saturating_sub(1));
    let top = match on.first() {
        Some(&first) if first < said || first >= said + fit => first.min(f.options.len().saturating_sub(fit)),
        _ => said,
    };
    let mut y = y1;
    for (i, o) in f.options.iter().enumerate().skip(top) {
        if y <= y0 {
            break;
        }
        let chosen = on.contains(&i);
        if chosen {
            let _ = writeln!(out, "q 0 0.2 0.443 rg {} {} {} {} re f Q", n(x0), n(y - em), n(x1 - x0), n(em));
        }
        let line = case.line(&o.1);
        let _ = writeln!(out, "BT\n{}\n1 0 0 1 {} {} Tm", if chosen { "1 g" } else { &says.colour }, n(x0), n(y - case.rise * size));
        case.show(&line, size, out);
        out.push_str("ET\n");
        y -= em;
    }
}

// ───────────────────────────── notes ─────────────────────────────

/// The look of a note that brings none (12.5.6): lines, shapes, marks over text, and text.
fn note(doc: &Doc, a: &Dict, fonts: Option<&mut Fonts>) -> Option<Rc<Stream>> {
    let file = &doc.file;
    let kind = file.at(a, "Subtype");
    let kind = kind.name()?;
    let r = rect(&file.at(a, "Rect"))?;
    let numbers = |key: &str| -> Vec<f32> { file.at(a, key).array().unwrap_or(&[]).iter().take(MOST_POINTS).map(|o| file.resolve(o).num().unwrap_or(f32::NAN)).collect() };
    let c = numbers("C");
    let b = border(doc, a);
    let wide = b.width;
    let pen = |default: Option<&str>| {
        let c = colour(&c, true).or(default.map(str::to_string))?;
        (wide > 0.0).then(|| format!("{c} {} w {}", n(wide), if b.style == b'D' { dashes(&b.dash) } else { String::new() }))
    };
    let inner = colour(&numbers("IC"), false);
    let path = |p: &[f32], close: bool| {
        let mut out = String::new();
        for (i, p) in p.chunks_exact(2).filter(|p| p[0].is_finite() && p[1].is_finite()).enumerate() {
            let _ = write!(out, "{} {} {} ", n(p[0]), n(p[1]), if i == 0 { "m" } else { "l" });
        }
        out + if close { "h " } else { "" }
    };
    // Which operator paints a shape that may have an inside, an edge, or both.
    let paint = |edge: &Option<String>| match (&inner, edge) {
        (Some(_), Some(_)) => "B",
        (Some(_), None) => "f",
        (None, Some(_)) => "S",
        (None, None) => "n",
    };
    let (mut resources, mut out) = (Dict::default(), String::new());
    match kind {
        "Highlight" | "Underline" | "StrikeOut" | "Squiggly" => {
            let mut quads: Vec<[f32; 8]> = numbers("QuadPoints").chunks_exact(8).filter(|q| q.iter().all(|v| v.is_finite())).map(|q| std::array::from_fn(|i| q[i])).collect();
            if quads.is_empty() {
                quads.push([r[0], r[3], r[2], r[3], r[0], r[1], r[2], r[1]]);
            }
            let ink = colour(&c, kind != "Highlight").unwrap_or_else(|| if kind == "Highlight" { "1 1 0 rg" } else { "0 G" }.into());
            let _ = write!(out, "{ink} 1 w ");
            for [x1, y1, x2, y2, x3, y3, x4, y4] in quads {
                // The top edge from the first to the second corner, the bottom one from the third to the fourth.
                match kind {
                    "Highlight" => out += &(path(&[x1, y1, x2, y2, x4, y4, x3, y3], true) + "f\n"),
                    "Underline" => out += &(path(&[x3, y3 + 1.0, x4, y4 + 1.0], false) + "S\n"),
                    "StrikeOut" => out += &(path(&[(x1 + x3) / 2.0, (y1 + y3) / 2.0, (x2 + x4) / 2.0, (y2 + y4) / 2.0], false) + "S\n"),
                    _ => {
                        let steps = (((x4 - x3).hypot(y4 - y3) / 2.0) as usize).clamp(1, 2000);
                        let zigzag: Vec<f32> = (0..=steps).flat_map(|i| { let t = i as f32 / steps as f32; [x3 + (x4 - x3) * t, y3 + (y4 - y3) * t + if i % 2 == 0 { 0.5 } else { 2.5 }] }).collect();
                        out += &(path(&zigzag, false) + "S\n");
                    }
                }
            }
        }
        "Square" | "Circle" => {
            let edge = pen(Some("0 G").filter(|_| inner.is_none()));
            let d = Some(numbers("RD")).filter(|d| d.len() == 4 && d.iter().all(|v| v.is_finite() && *v >= 0.0)).unwrap_or_else(|| vec![0.0; 4]);
            let half = if edge.is_some() { wide / 2.0 } else { 0.0 };
            let (x0, y0, x1, y1) = (r[0] + d[0] + half, r[1] + d[1] + half, r[2] - d[2] - half, r[3] - d[3] - half);
            if x1 <= x0 || y1 <= y0 {
                return None;
            }
            let shape = if kind == "Circle" { ellipse(x0, y0, x1, y1) } else { format!("{} {} {} {} re ", n(x0), n(y0), n(x1 - x0), n(y1 - y0)) };
            let _ = write!(out, "{} {} {shape}{}", inner.as_deref().unwrap_or(""), edge.as_deref().unwrap_or(""), paint(&edge));
        }
        "Line" | "PolyLine" | "Polygon" => {
            let p = numbers(if kind == "Line" { "L" } else { "Vertices" });
            if p.len() < 4 || p.iter().any(|v| !v.is_finite()) {
                return None;
            }
            let edge = pen(Some("0 G"));
            let closed = kind == "Polygon";
            let _ = write!(out, "{} {} {}{}\n", inner.as_deref().unwrap_or(""), edge.as_deref().unwrap_or(""), path(&p, closed), if closed { paint(&edge) } else { "S" });
            let ends = file.at(a, "LE");
            let last = p.len() / 2 * 2;
            if let (Some(ends), Some(_), false) = (ends.array(), &edge, closed) {
                for (end, tip, from) in [(ends.first(), (p[0], p[1]), (p[2], p[3])), (ends.get(1), (p[last - 2], p[last - 1]), (p[last - 4], p[last - 3]))] {
                    out += &ending(end.and_then(|o| o.name()).unwrap_or("None"), tip, from, wide, inner.is_some());
                }
            }
        }
        "Ink" => {
            let lines = file.at(a, "InkList");
            let _ = write!(out, "{} 1 J 1 j ", pen(Some("0 G"))?);
            let mut left = MOST_POINTS;
            for l in lines.array()? {
                let p: Vec<f32> = file.resolve(l).array().unwrap_or(&[]).iter().take(left).map(|o| file.resolve(o).num().unwrap_or(f32::NAN)).collect();
                left -= p.len();
                // A single point is a dot.
                let p = if p.len() == 2 { [p[0], p[1], p[0], p[1]].to_vec() } else { p };
                out += &(path(&p, false) + "S\n");
            }
        }
        "FreeText" => {
            let says = said(file.at(a, "DA").bytes().unwrap_or(b""));
            let (x0, y0, x1, y1) = (r[0], r[1], r[2], r[3]);
            let back = colour(&c, false);
            let edge = (wide > 0.0 && a.has("BS")).then(|| format!("{} {} w ", says.colour.replace("rg", "RG").replace('g', "G").replace('k', "K"), n(wide)));
            let op = match (&back, &edge) { (Some(_), Some(_)) => "B", (Some(_), None) => "f", (None, Some(_)) => "S", _ => "n" };
            let h = wide / 2.0;
            let _ = writeln!(out, "q {} {} {} {} {} {} re {op} Q", back.unwrap_or_default(), edge.unwrap_or_default(), n(x0 + h), n(y0 + h), n((x1 - x0 - wide).max(0.0)), n((y1 - y0 - wide).max(0.0)));
            let mut case = Case::new(doc, &says.font, fonts, a);
            let mut body = String::new();
            let t = file.at(a, "Contents").bytes().map(text).unwrap_or_default().replace("\r\n", "\n").replace('\r', "\n");
            let t: String = t.chars().take(MOST_POINTS).collect();
            if x1 - x0 > 2.0 * wide && y1 - y0 > 2.0 * wide {
                let says = Said { size: if says.size > 0.0 { says.size } else { 12.0 }, ..says };
                written(&mut case, &t, &says, (x0 + wide, y0 + wide, x1 - wide, y1 - wide), file.at(a, "Q").int().unwrap_or(0), true, &mut body);
            }
            if let Obj::Dict(d) = case.resources(&body) {
                resources = (*d).clone();
            }
            out += &body;
        }
        _ => return None,
    }
    // How much of what is under it shows through; a highlighter's ink darkens the paper and leaves the text.
    let alpha = file.at(a, "CA").num().filter(|v| v.is_finite()).unwrap_or(1.0).clamp(0.0, 1.0);
    if alpha < 1.0 || kind == "Highlight" {
        let mut g = Dict::default().with("Type", Obj::of("ExtGState")).with("ca", Obj::Real(alpha as f64)).with("CA", Obj::Real(alpha as f64));
        if kind == "Highlight" {
            g.set("BM", Obj::of("Multiply"));
        }
        resources.set("ExtGState", Dict::default().with("SwGs", g.into()).into());
        out.insert_str(0, "/SwGs gs ");
    }
    Some(piece(r, None, resources.into(), out))
}

/// The end of a line (12.5.6.7, table 176): arrows, and shapes around its last point.
fn ending(kind: &str, tip: (f32, f32), from: (f32, f32), wide: f32, filled: bool) -> String {
    let (dx, dy) = (from.0 - tip.0, from.1 - tip.1);
    let long = dx.hypot(dy);
    if long < 1e-3 {
        return String::new();
    }
    let (ux, uy) = (dx / long, dy / long);
    let reach = (wide * 9.0).clamp(3.0, 60.0);
    // A point so far back along the line, and so far to its side.
    let at = |back: f32, side: f32| format!("{} {} ", n(tip.0 + (ux * back - uy * side) * reach), n(tip.1 + (uy * back + ux * side) * reach));
    let whole = if filled { "B\n" } else { "S\n" };
    match kind {
        "OpenArrow" => format!("{}m {}l {}l S\n", at(0.87, 0.5), at(0.0, 0.0), at(0.87, -0.5)),
        "ClosedArrow" => format!("{}m {}l {}l h {whole}", at(0.87, 0.5), at(0.0, 0.0), at(0.87, -0.5)),
        "ROpenArrow" => format!("{}m {}l {}l S\n", at(-0.87, 0.5), at(0.0, 0.0), at(-0.87, -0.5)),
        "RClosedArrow" => format!("{}m {}l {}l h {whole}", at(-0.87, 0.5), at(0.0, 0.0), at(-0.87, -0.5)),
        "Butt" => format!("{}m {}l S\n", at(0.0, 0.5), at(0.0, -0.5)),
        "Square" => format!("{}m {}l {}l {}l h {whole}", at(-0.3, 0.3), at(0.3, 0.3), at(0.3, -0.3), at(-0.3, -0.3)),
        "Diamond" => format!("{}m {}l {}l {}l h {whole}", at(-0.4, 0.0), at(0.0, 0.4), at(0.4, 0.0), at(0.0, -0.4)),
        "Circle" => ellipse(tip.0 - 0.3 * reach, tip.1 - 0.3 * reach, tip.0 + 0.3 * reach, tip.1 + 0.3 * reach) + whole,
        _ => String::new(),
    }
}
