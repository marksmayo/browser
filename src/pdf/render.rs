//! Drawing a page (PDF 32000-1, chapters 8 and 9, and the commoner parts of 11): the operators
//! of its content are gone through one by one, and what they paint is put on a surface, or what
//! they write is gathered as text, or both.

use super::color::Space;
use super::doc::Doc;
use super::file::LARGEST;
use super::font::{Font, Seg};
use super::group::{How, Layer};
use super::image::{self, Painted};
use super::looks::{self, For};
use super::object::{Dict, Lexer, Obj, Stream, Tok};
use super::shade::{self, Shading};
use crate::css::Color;
use crate::font::Fonts;
use crate::layout::Image;
use crate::map::HashMap;
use crate::vector::{self, cover, Cap, Join, Mask, Mat, Op, PathBuilder, Pen, Pt, Raster, Source, Tile};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// The most operators one page is followed through, and the longest it is worked on.
const MOST_OPS: usize = 8_000_000;
const LONGEST: Duration = Duration::from_secs(20);
/// How deep forms, glyphs and patterns may draw one another.
const DEEPEST: usize = 14;

/// A character of the page's text, where it was put: in the units the page was drawn in.
#[derive(Clone, Debug, PartialEq)]
pub struct Glyph {
    pub text: String,
    /// Where its baseline starts, and how far along it reaches.
    pub at: Pt,
    pub along: Pt,
    /// The height of its em.
    pub size: f32,
}

#[derive(Clone)]
pub(super) struct Clip {
    pub x0: usize,
    pub y0: usize,
    pub x1: usize,
    pub y1: usize,
    /// How much of each pixel of the surface is let through, where it is not all of it.
    pub mask: Option<Rc<Vec<u8>>>,
}

/// A pattern of repeated cells (8.7.3).
pub(super) struct Tiling {
    pub stream: Rc<Stream>,
    /// From the pattern's space to the surface.
    pub matrix: Mat,
    pub coloured: bool,
}

#[derive(Clone)]
pub(super) enum Paint {
    Flat([f32; 3]),
    Tiling(Rc<Tiling>, [f32; 3]),
    Shading(Rc<Shading>, Mat),
}

#[derive(Clone)]
pub(super) struct State {
    pub ctm: Mat,
    pub clip: Clip,
    fill_space: Rc<Space>,
    stroke_space: Rc<Space>,
    fill: Paint,
    stroke: Paint,
    fill_alpha: f32,
    stroke_alpha: f32,
    blend: Op,
    soft: Option<Rc<Vec<u8>>>,
    /// Alpha and the soft mask belong to the shape of things, which tells in knockout groups (11.6.4.3).
    shaped: bool,
    width: f32,
    cap: Cap,
    join: Join,
    miter: f32,
    dash: Vec<f32>,
    dash_phase: f32,
    font: Option<Rc<Font>>,
    size: f32,
    char_space: f32,
    word_space: f32,
    stretch: f32,
    leading: f32,
    rise: f32,
    mode: u8,
}

impl State {
    fn new(ctm: Mat, w: usize, h: usize) -> State {
        State {
            ctm,
            clip: Clip { x0: 0, y0: 0, x1: w, y1: h, mask: None },
            fill_space: Rc::new(Space::Gray),
            stroke_space: Rc::new(Space::Gray),
            fill: Paint::Flat([0.0; 3]),
            stroke: Paint::Flat([0.0; 3]),
            fill_alpha: 1.0,
            stroke_alpha: 1.0,
            blend: Op::SourceOver,
            soft: None,
            shaped: false,
            width: 1.0,
            cap: Cap::Butt,
            join: Join::Miter,
            miter: 10.0,
            dash: Vec::new(),
            dash_phase: 0.0,
            font: None,
            size: 0.0,
            char_space: 0.0,
            word_space: 0.0,
            stretch: 1.0,
            leading: 0.0,
            rise: 0.0,
            mode: 0,
        }
    }
}

pub(super) struct Run<'a> {
    pub doc: &'a Doc,
    /// The system's fonts, for glyphs the file does not bring; none when only text is read.
    fonts: Option<&'a mut Fonts>,
    pub target: Option<Raster>,
    /// What the surface keeps besides, if it is that of a group that needs it.
    layer: Option<Layer>,
    text: Option<Vec<Glyph>>,
    pub s: State,
    saved: Vec<State>,
    /// How many saved states belong to the content outside the form or glyph being drawn.
    floor: usize,
    /// Saves past the most there may be: their restores are counted off, not done.
    unsaved: usize,
    /// The resource dictionaries in reach, the nearest last.
    res: Vec<Obj>,
    /// The space patterns are laid out in: that of the page, or of the form being drawn.
    pub base: Mat,
    path: PathBuilder,
    start: Pt,
    /// A clip asked for (`W`, or `W*` if true), to be made once the path is painted.
    pending: Option<bool>,
    tm: Mat,
    tlm: Mat,
    text_clip: Vec<Vec<Pt>>,
    /// How many hidden layers what is being drawn lies within, and which marks opened one.
    hidden: usize,
    marks: Vec<bool>,
    ops: usize,
    deadline: Instant,
    depth: usize,
    /// Inside a glyph or pattern cell that takes its colour from outside: colour operators do nothing.
    uncoloured: bool,
    tiles: HashMap<(usize, [u32; 3]), Option<Tile>>,
    /// Which forms have things in them that mix with what is under them.
    mixing: HashMap<u32, bool>,
    pub gave_up: bool,
}

pub(super) fn mat(n: &[f32]) -> Option<Mat> {
    (n.len() >= 6 && n[..6].iter().all(|v| v.is_finite())).then(|| Mat { a: n[0], b: n[1], c: n[2], d: n[3], e: n[4], f: n[5] })
}

fn num(args: &[Obj], i: usize) -> f32 {
    args.get(i).and_then(|o| o.num()).filter(|v| v.is_finite()).unwrap_or(0.0)
}

fn colour(c: [f32; 3]) -> Color {
    Color { r: (c[0] * 255.0 + 0.5) as u8, g: (c[1] * 255.0 + 0.5) as u8, b: (c[2] * 255.0 + 0.5) as u8, a: 255 }
}

/// A contour that is a rectangle along the rows and columns of pixels: its corners.
fn upright(contours: &[Vec<Pt>]) -> Option<(f32, f32, f32, f32)> {
    let [c] = contours else { return None };
    let c = if c.len() == 5 && c[0] == c[4] { &c[..4] } else { &c[..] };
    if c.len() != 4 {
        return None;
    }
    let flat = |a: Pt, b: Pt| (a.0 - b.0).abs() < 0.02 || (a.1 - b.1).abs() < 0.02;
    if !(0..4).all(|i| flat(c[i], c[(i + 1) % 4])) || flat(c[0], c[2]) && (c[0].0 - c[2].0).abs() < 0.02 && (c[0].1 - c[2].1).abs() < 0.02 {
        return None;
    }
    let (xs, ys) = (c.iter().map(|p| p.0), c.iter().map(|p| p.1));
    Some((xs.clone().fold(f32::MAX, f32::min), ys.clone().fold(f32::MAX, f32::min), xs.fold(f32::MIN, f32::max), ys.fold(f32::MIN, f32::max)))
}

/// An outline in the space of a glyph, as lines on the surface.
pub(super) fn trace(segs: &[Seg], m: &Mat, out: &mut Vec<Vec<Pt>>) {
    let mut pb = PathBuilder::new(1.0);
    for s in segs {
        match *s {
            Seg::Move(p) => pb.move_to(m.apply(p)),
            Seg::Line(p) => pb.line_to(m.apply(p)),
            Seg::Quad(c, p) => pb.quad(m.apply(c), m.apply(p)),
            Seg::Cubic(a, b, p) => pb.cubic(m.apply(a), m.apply(b), m.apply(p)),
            Seg::Close => pb.finish(true),
        }
    }
    pb.finish(true);
    out.extend(pb.contours.into_iter().map(|c| c.0));
}

impl<'a> Run<'a> {
    pub fn new(doc: &'a Doc, fonts: Option<&'a mut Fonts>, base: Mat, target: Option<Raster>, text: bool) -> Run<'a> {
        let (w, h) = target.as_ref().map_or((0, 0), |t| (t.w, t.h));
        Run {
            doc,
            fonts,
            target,
            layer: None,
            text: text.then(Vec::new),
            s: State::new(base, w, h),
            saved: Vec::new(),
            floor: 0,
            unsaved: 0,
            res: Vec::new(),
            base,
            path: PathBuilder::new(1.0),
            start: (0.0, 0.0),
            pending: None,
            tm: Mat::ID,
            tlm: Mat::ID,
            text_clip: Vec::new(),
            hidden: 0,
            marks: Vec::new(),
            ops: 0,
            deadline: Instant::now() + LONGEST,
            depth: 0,
            uncoloured: false,
            tiles: HashMap::default(),
            mixing: HashMap::default(),
            gave_up: false,
        }
    }

    /// Something of a kind (`Font`, `XObject` …) by its name, from the nearest resources that have it.
    fn resource(&self, kind: &str, name: &str) -> Option<Obj> {
        let file = &self.doc.file;
        self.res.iter().rev().find_map(|r| file.at(r.dict()?, kind).dict()?.get(name).cloned())
    }

    fn resources_of(&self, kind: &str) -> Obj {
        let file = &self.doc.file;
        self.res.iter().rev().find_map(|r| Some(file.at(r.dict()?, kind)).filter(|o| o.dict().is_some())).unwrap_or(Obj::Null)
    }

    /// Draw a page: its content, then what its annotations look like.
    pub fn page(&mut self, index: usize, want: For) {
        let page = &self.doc.pages[index];
        let file = &self.doc.file;
        let data = match file.at(&page.dict, "Contents") {
            Obj::Stream(s) => file.stream_bytes(&s),
            Obj::Array(parts) => {
                let mut all = Vec::new();
                for p in parts.iter().take(10_000) {
                    if let (Obj::Stream(s), true) = (file.resolve(p), all.len() < LARGEST) {
                        all.extend(file.stream_bytes(&s));
                        all.push(b'\n');
                    }
                }
                all
            }
            _ => Vec::new(),
        };
        self.res.push(page.resources.clone());
        self.content(&data);
        self.saved.clear();
        self.s = State::new(self.base, self.s.clip.x1.max(self.target.as_ref().map_or(0, |t| t.w)), self.target.as_ref().map_or(0, |t| t.h));
        (self.hidden, self.unsaved) = (0, 0);
        self.marks.clear();
        self.annotations(index, want);
    }

    /// What annotations look like (12.5.5).
    fn annotations(&mut self, index: usize, want: For) {
        for (look, m) in looks::shown(self.doc, index, want, self.fonts.as_deref_mut()) {
            let outer = self.s.ctm;
            self.s.ctm = outer.then(&m);
            self.form(&look);
            self.s.ctm = outer;
        }
    }

    /// Go through a piece of content.
    pub fn content(&mut self, data: &[u8]) {
        let mut lx = Lexer::new(data, 0, false);
        let mut args: Vec<Obj> = Vec::with_capacity(8);
        loop {
            match lx.next() {
                Tok::End => break,
                Tok::Obj(o) => {
                    if args.len() < 1024 {
                        args.push(o);
                    }
                }
                Tok::Op(op) => {
                    self.ops += 1;
                    if self.ops > MOST_OPS || (self.ops % 128 == 0 && Instant::now() > self.deadline) {
                        self.gave_up = true;
                    }
                    if self.gave_up {
                        return;
                    }
                    if op == b"BI" {
                        self.inline_image(&mut lx);
                    } else {
                        self.operator(op, &args);
                    }
                    args.clear();
                }
            }
        }
    }

    fn operator(&mut self, op: &[u8], args: &[Obj]) {
        let n = |i: usize| num(args, i);
        match op {
            // 8.4.2 and 8.4.4: the graphics state.
            b"q" => {
                if self.saved.len() < 256 {
                    self.saved.push(self.s.clone());
                } else {
                    self.unsaved += 1;
                }
            }
            b"Q" => {
                if self.unsaved > 0 {
                    self.unsaved -= 1;
                } else if self.saved.len() > self.floor {
                    self.s = self.saved.pop().expect("more saved than the floor");
                }
            }
            b"cm" => {
                if let Some(m) = mat(&args.iter().map(|o| o.num().unwrap_or(f32::NAN)).collect::<Vec<_>>()) {
                    self.s.ctm = self.s.ctm.then(&m);
                }
            }
            b"w" => self.s.width = n(0).max(0.0),
            b"J" => self.s.cap = [Cap::Butt, Cap::Round, Cap::Square][(n(0) as usize).min(2)],
            b"j" => self.s.join = [Join::Miter, Join::Round, Join::Bevel][(n(0) as usize).min(2)],
            b"M" => self.s.miter = n(0).max(1.0),
            b"d" => self.set_dash(args.first().map_or(Vec::new(), |a| a.nums()), n(1)),
            b"gs" => self.ext_gstate(args.first().and_then(|o| o.name()).unwrap_or("")),
            // 8.5.2: making a path.
            b"m" => {
                self.path.scale = self.s.ctm.scale();
                self.start = (n(0), n(1));
                self.path.move_to(self.start);
            }
            b"l" => self.path.line_to((n(0), n(1))),
            b"c" => self.path.cubic((n(0), n(1)), (n(2), n(3)), (n(4), n(5))),
            b"v" => {
                let from = self.path.last();
                self.path.cubic(from, (n(0), n(1)), (n(2), n(3)));
            }
            b"y" => self.path.cubic((n(0), n(1)), (n(2), n(3)), (n(2), n(3))),
            b"h" => self.close(),
            b"re" => {
                let (x, y, w, h) = (n(0), n(1), n(2), n(3));
                self.path.scale = self.s.ctm.scale();
                self.start = (x, y);
                self.path.move_to((x, y));
                [(x + w, y), (x + w, y + h), (x, y + h)].into_iter().for_each(|p| self.path.line_to(p));
                self.close();
            }
            // 8.5.3: painting it.
            b"S" => self.paint_path(false, None, true),
            b"s" => self.paint_path(true, None, true),
            b"f" | b"F" => self.paint_path(false, Some(false), false),
            b"f*" => self.paint_path(false, Some(true), false),
            b"B" => self.paint_path(false, Some(false), true),
            b"B*" => self.paint_path(false, Some(true), true),
            b"b" => self.paint_path(true, Some(false), true),
            b"b*" => self.paint_path(true, Some(true), true),
            b"n" => self.paint_path(false, None, false),
            b"W" => self.pending = Some(false),
            b"W*" => self.pending = Some(true),
            // 8.6.8: colours.
            b"g" | b"G" => self.set_colour(op == b"G", Rc::new(Space::Gray), args),
            b"rg" | b"RG" => self.set_colour(op == b"RG", Rc::new(Space::Rgb), args),
            b"k" | b"K" => self.set_colour(op == b"K", Rc::new(Space::Cmyk), args),
            b"cs" | b"CS" => {
                let spaces = self.resources_of("ColorSpace");
                if let Some(space) = args.first().and_then(|o| Space::load(&self.doc.file, o, spaces.dict())) {
                    let first = space.initial();
                    self.set_colour(op == b"CS", space, &first.iter().map(|v| Obj::Real(*v as f64)).collect::<Vec<_>>());
                }
            }
            b"sc" | b"scn" => self.set_colour(false, self.s.fill_space.clone(), args),
            b"SC" | b"SCN" => self.set_colour(true, self.s.stroke_space.clone(), args),
            b"sh" => self.shade(args.first().and_then(|o| o.name()).unwrap_or("")),
            b"Do" => self.xobject(args.first().and_then(|o| o.name()).unwrap_or("")),
            // 9.3 and 9.4: text.
            b"BT" => (self.tm, self.tlm) = (Mat::ID, Mat::ID),
            b"ET" => {
                if !self.text_clip.is_empty() {
                    let outlines = std::mem::take(&mut self.text_clip);
                    self.clip_to(&outlines, false);
                }
            }
            b"Tc" => self.s.char_space = n(0),
            b"Tw" => self.s.word_space = n(0),
            b"Tz" => self.s.stretch = n(0) / 100.0,
            b"TL" => self.s.leading = n(0),
            b"Tr" => self.s.mode = (n(0) as u8).min(7),
            b"Ts" => self.s.rise = n(0),
            b"Tf" => {
                let name = args.first().and_then(|o| o.name()).unwrap_or("");
                self.s.font = self.resource("Font", name).and_then(|o| self.doc.font(&o));
                self.s.size = n(1);
            }
            b"Td" => self.next_line(n(0), n(1)),
            b"TD" => {
                self.s.leading = -n(1);
                self.next_line(n(0), n(1));
            }
            b"Tm" => {
                if let Some(m) = mat(&args.iter().map(|o| o.num().unwrap_or(f32::NAN)).collect::<Vec<_>>()) {
                    (self.tm, self.tlm) = (m, m);
                }
            }
            b"T*" => self.next_line(0.0, -self.s.leading),
            b"Tj" => self.show(args.first().and_then(|o| o.bytes()).unwrap_or(&[])),
            b"'" => {
                self.next_line(0.0, -self.s.leading);
                self.show(args.first().and_then(|o| o.bytes()).unwrap_or(&[]));
            }
            b"\"" => {
                (self.s.word_space, self.s.char_space) = (n(0), n(1));
                self.next_line(0.0, -self.s.leading);
                self.show(args.get(2).and_then(|o| o.bytes()).unwrap_or(&[]));
            }
            b"TJ" => {
                for item in args.first().and_then(|o| o.array()).unwrap_or(&[]) {
                    match item {
                        Obj::Str(s) => self.show(s),
                        other => {
                            let back = other.num().unwrap_or(0.0) / 1000.0 * self.s.size;
                            let upright = self.s.font.as_ref().is_some_and(|f| f.vertical);
                            self.tm = self.tm.then(&if upright { Mat::shift(0.0, -back) } else { Mat::shift(-back * self.s.stretch, 0.0) });
                        }
                    }
                }
            }
            // 14.6 and 8.11.3.2: marked content, of which only layers matter here.
            b"BMC" => self.marks.push(false),
            b"BDC" => {
                let layer = args.first().and_then(|o| o.name()) == Some("OC");
                let hidden = layer && args.get(1).and_then(|o| o.name()).and_then(|name| self.resource("Properties", name)).is_some_and(|oc| self.doc.hidden(&oc));
                self.marks.push(hidden);
                self.hidden += hidden as usize;
            }
            b"EMC" => {
                if self.marks.pop() == Some(true) {
                    self.hidden -= 1;
                }
            }
            // 9.6.5: a glyph of a Type 3 font that is a shape to be coloured from outside.
            b"d1" => self.uncoloured = true,
            _ => {}
        }
    }

    fn set_dash(&mut self, dash: Vec<f32>, phase: f32) {
        let good = !dash.is_empty() && dash.len() <= 64 && dash.iter().all(|d| d.is_finite() && *d >= 0.0) && dash.iter().sum::<f32>() > 1e-4;
        (self.s.dash, self.s.dash_phase) = (if good { dash } else { Vec::new() }, phase);
    }

    fn close(&mut self) {
        self.path.finish(true);
        self.path.cur.push(self.start);
    }

    fn next_line(&mut self, x: f32, y: f32) {
        self.tlm = self.tlm.then(&Mat::shift(x, y));
        self.tm = self.tlm;
    }

    /// 8.4.5: the graphics state parameters a dictionary sets.
    fn ext_gstate(&mut self, name: &str) {
        let doc = self.doc;
        let file = &doc.file;
        let Some(Obj::Dict(g)) = self.resource("ExtGState", name).map(|o| file.resolve(&o)) else { return };
        for (key, v) in &g.0 {
            let v = file.resolve(v);
            match &**key {
                "LW" => self.s.width = v.num().unwrap_or(1.0).max(0.0),
                "LC" => self.s.cap = [Cap::Butt, Cap::Round, Cap::Square][(v.int().unwrap_or(0).clamp(0, 2)) as usize],
                "LJ" => self.s.join = [Join::Miter, Join::Round, Join::Bevel][(v.int().unwrap_or(0).clamp(0, 2)) as usize],
                "ML" => self.s.miter = v.num().unwrap_or(10.0).max(1.0),
                "D" => {
                    if let Some([dash, phase]) = v.array() {
                        self.set_dash(file.resolve(dash).nums(), file.resolve(phase).num().unwrap_or(0.0));
                    }
                }
                "CA" => self.s.stroke_alpha = v.num().unwrap_or(1.0).clamp(0.0, 1.0),
                "ca" => self.s.fill_alpha = v.num().unwrap_or(1.0).clamp(0.0, 1.0),
                "BM" => {
                    let names: Vec<Obj> = v.array().map_or(vec![v.clone()], |a| a.to_vec());
                    self.s.blend = names.iter().find_map(|n| blend(file.resolve(n).name()?)).unwrap_or(Op::SourceOver);
                }
                "AIS" => self.s.shaped = v.bool() == Some(true),
                "SMask" => match &v {
                    Obj::Dict(d) => self.s.soft = self.soft_mask(d),
                    _ => self.s.soft = None,
                },
                "Font" => {
                    if let Some([font, size]) = v.array() {
                        self.s.font = doc.font(font);
                        self.s.size = file.resolve(size).num().unwrap_or(0.0);
                    }
                }
                _ => {}
            }
        }
    }

    /// 8.6.8: a colour in a space, or a pattern by name (8.7.3.3).
    fn set_colour(&mut self, stroking: bool, space: Rc<Space>, args: &[Obj]) {
        if self.uncoloured {
            return;
        }
        let numbers: Vec<f32> = args.iter().filter_map(|o| o.num()).collect();
        let paint = match &*space {
            Space::Pattern(under) => {
                let under = under.as_ref().map_or([0.0; 3], |u| u.rgb(&numbers));
                match args.last().and_then(|o| o.name()) {
                    Some(name) => self.pattern(name, under).unwrap_or(Paint::Flat(under)),
                    None => Paint::Flat([0.0; 3]),
                }
            }
            other => Paint::Flat(other.rgb(&if numbers.is_empty() { other.initial() } else { numbers })),
        };
        if stroking {
            (self.s.stroke_space, self.s.stroke) = (space, paint);
        } else {
            (self.s.fill_space, self.s.fill) = (space, paint);
        }
    }

    fn pattern(&mut self, name: &str, under: [f32; 3]) -> Option<Paint> {
        let doc = self.doc;
        let file = &doc.file;
        let o = file.resolve(&self.resource("Pattern", name)?);
        let d = match &o {
            Obj::Stream(s) => &s.dict,
            Obj::Dict(d) => &**d,
            _ => return None,
        };
        let m = self.base.then(&mat(&file.at(d, "Matrix").nums()).unwrap_or(Mat::ID));
        if file.at(d, "PatternType").int() == Some(2) {
            let spaces = self.resources_of("ColorSpace");
            return Some(Paint::Shading(Rc::new(Shading::load(file, &file.at(d, "Shading"), spaces.dict())?), m));
        }
        let stream = o.stream()?.clone();
        let coloured = file.at(d, "PaintType").int() != Some(2);
        Some(Paint::Tiling(Rc::new(Tiling { stream, matrix: m, coloured }), under))
    }

    /// How many pixels wide and high the surface is.
    fn size(&self) -> (usize, usize) {
        self.target.as_ref().map_or((0, 0), |t| (t.w, t.h))
    }

    /// What a paint is on the surface, for the raster to take colours from.
    fn source(&mut self, paint: &Paint) -> Option<Source> {
        match paint {
            Paint::Flat(c) => Some(Source::Color(colour(*c))),
            Paint::Shading(s, m) => s.source(m, self.size()),
            Paint::Tiling(t, c) => {
                let key = (Rc::as_ptr(&t.stream) as usize, c.map(f32::to_bits));
                if !self.tiles.contains_key(&key) {
                    let made = shade::cell(self, t, *c);
                    self.tiles.insert(key, made);
                }
                self.tiles.get(&key).cloned().flatten().map(Source::Tile)
            }
        }
    }

    /// The path made so far, as lines in its own space, leaving none.
    fn take_path(&mut self) -> Vec<(Vec<Pt>, bool)> {
        self.path.finish(false);
        std::mem::take(&mut self.path.contours)
    }

    fn on_surface(&self, lines: &[(Vec<Pt>, bool)]) -> Vec<Vec<Pt>> {
        let m = self.s.ctm;
        lines.iter().map(|(points, _)| points.iter().map(|p| m.apply(*p)).collect()).collect()
    }

    fn paint_path(&mut self, close: bool, fill: Option<bool>, stroke: bool) {
        if close {
            self.close();
        }
        let lines = self.take_path();
        let clip = self.pending.take();
        if self.target.is_none() {
            return;
        }
        if self.hidden == 0 && !lines.is_empty() {
            let pen = stroke.then(|| self.stroke_mask(&lines)).flatten();
            if let Some(evenodd) = fill {
                let shape = self.on_surface(&lines);
                let paint = self.s.fill.clone();
                self.fill_shape(&shape, evenodd, &paint, self.s.fill_alpha, pen.as_ref());
            }
            if let Some(mask) = pen {
                self.stroke_through(mask);
            }
        }
        if let Some(evenodd) = clip {
            let shape = self.on_surface(&lines);
            self.clip_to(&shape, evenodd);
        }
    }

    pub(super) fn fill_shape(&mut self, shape: &[Vec<Pt>], evenodd: bool, paint: &Paint, alpha: f32, stroked: Option<&Mask>) {
        let Some((w, h)) = self.target.as_ref().map(|t| (t.w, t.h)) else { return };
        let Some(mut mask) = cover(shape, w, h, evenodd) else { return };
        // 11.7.4.4: the line round a shape takes the place of its inside, which would show through a faint one.
        if let Some(s) = stroked.filter(|_| self.s.stroke_alpha < 0.999 || self.s.blend != Op::SourceOver || self.s.soft.is_some()) {
            for y in mask.y.max(s.y)..(mask.y + mask.h).min(s.y + s.h) {
                for x in mask.x.max(s.x)..(mask.x + mask.w).min(s.x + s.w) {
                    let v = &mut mask.cov[(y - mask.y) * mask.w + x - mask.x];
                    *v = (*v as u32 * (255 - s.cov[(y - s.y) * s.w + x - s.x] as u32) / 255) as u8;
                }
            }
        }
        if let Some(src) = self.source(paint) {
            self.paint_mask(mask, &src, alpha);
        }
    }

    /// The lines of a path made as wide as the pen (8.4.3).
    fn stroke_mask(&self, lines: &[(Vec<Pt>, bool)]) -> Option<Mask> {
        let (w, h) = self.target.as_ref().map(|t| (t.w, t.h))?;
        let m = self.s.ctm;
        let k = m.scale();
        let pen = |width: f32, by: f32| Pen { width, cap: self.s.cap, join: self.s.join, miter: self.s.miter, dash: self.s.dash.iter().map(|d| d * by).collect(), dash_offset: self.s.dash_phase * by };
        // Is the space only turned and evenly scaled? Then the pen can be scaled with it.
        let even = (m.a * m.a + m.b * m.b - m.c * m.c - m.d * m.d).abs() < 1e-3 * k * k && (m.a * m.c + m.b * m.d).abs() < 1e-3 * k * k;
        let shape = if even || self.s.width * k < 1.5 {
            // Thinner than a pixel it is fainter, down to a half; no width at all is the thinnest full line there is.
            let wide = if self.s.width == 0.0 { 1.0 } else { (self.s.width * k).max(0.5) };
            let on: Vec<(Vec<Pt>, bool)> = lines.iter().map(|(points, closed)| (points.iter().map(|p| m.apply(*p)).collect(), *closed)).collect();
            vector::stroke(&on, &pen(wide, k), 1.0)
        } else {
            vector::stroke(lines, &pen(self.s.width, 1.0), k).into_iter().map(|c| c.into_iter().map(|p| m.apply(p)).collect()).collect()
        };
        cover(&shape, w, h, false)
    }

    /// Put the paint for strokes on through a mask.
    fn stroke_through(&mut self, mask: Mask) {
        let paint = self.s.stroke.clone();
        if let Some(src) = self.source(&paint) {
            self.paint_mask(mask, &src, self.s.stroke_alpha);
        }
    }

    /// The part of a mask that the clip lets through.
    fn clipped(&self, m: Mask) -> Option<Mask> {
        let c = &self.s.clip;
        let (x0, y0, x1, y1) = (m.x.max(c.x0), m.y.max(c.y0), (m.x + m.w).min(c.x1), (m.y + m.h).min(c.y1));
        if x0 >= x1 || y0 >= y1 {
            return None;
        }
        if (x0, y0, x1 - x0, y1 - y0) == (m.x, m.y, m.w, m.h) {
            return Some(m);
        }
        let mut cov = Vec::with_capacity((x1 - x0) * (y1 - y0));
        for y in y0..y1 {
            let row = (y - m.y) * m.w + (x0 - m.x);
            cov.extend_from_slice(&m.cov[row..row + (x1 - x0)]);
        }
        Some(Mask { x: x0, y: y0, w: x1 - x0, h: y1 - y0, cov })
    }

    /// Put a source on the surface through a mask, the clip and the soft mask.
    pub(super) fn paint_mask(&mut self, mask: Mask, src: &Source, alpha: f32) {
        self.paint_source(mask, src, alpha, false);
    }

    /// The same; `faint` if the source is see-through where it is not opaque, and not merely absent there.
    fn paint_source(&mut self, mask: Mask, src: &Source, alpha: f32, faint: bool) {
        if self.hidden > 0 {
            return;
        }
        let Some(mut mask) = self.clipped(mask) else { return };
        let (clip, soft) = (self.s.clip.mask.clone(), self.s.soft.clone());
        let Some(t) = self.target.as_mut() else { return };
        if let Some(layer) = &mut self.layer {
            let how = How { alpha, clip: clip.as_ref().map(|c| &c[..]), soft: soft.as_ref().map(|s| &s[..]), blend: self.s.blend, faint, shaped: self.s.shaped };
            return layer.paint(t, &mask, src, &how);
        }
        let through = match (&clip, &soft) {
            (Some(c), Some(s)) => {
                for y in 0..mask.h {
                    let row = (mask.y + y) * t.w + mask.x;
                    for x in 0..mask.w {
                        let v = &mut mask.cov[y * mask.w + x];
                        *v = (*v as u32 * s[row + x] as u32 / 255) as u8;
                    }
                }
                Some(&c[..])
            }
            (Some(one), None) | (None, Some(one)) => Some(&one[..]),
            (None, None) => None,
        };
        t.apply(&mask, src, alpha, through, self.s.blend);
    }

    /// Keep painting within a shape as well as within the clip there is (8.5.4).
    pub(super) fn clip_to(&mut self, shape: &[Vec<Pt>], evenodd: bool) {
        let Some((w, h)) = self.target.as_ref().map(|t| (t.w, t.h)) else { return };
        let c = &mut self.s.clip;
        if let Some((x0, y0, x1, y1)) = upright(shape) {
            // To whole pixels, and never to less than one where there was something.
            let (mut l, mut t, mut r, mut b) = (x0.round().max(0.0) as usize, y0.round().max(0.0) as usize, x1.round().max(0.0) as usize, y1.round().max(0.0) as usize);
            if r == l && x1 - x0 > 0.05 {
                (l, r) = (x0.max(0.0) as usize, x0.max(0.0) as usize + 1);
            }
            if b == t && y1 - y0 > 0.05 {
                (t, b) = (y0.max(0.0) as usize, y0.max(0.0) as usize + 1);
            }
            (c.x0, c.y0, c.x1, c.y1) = (c.x0.max(l), c.y0.max(t), c.x1.min(r).max(c.x0.max(l)), c.y1.min(b).max(c.y0.max(t)));
            return;
        }
        let Some(m) = cover(shape, w, h, evenodd).and_then(|m| self.clipped(m)) else {
            let c = &mut self.s.clip;
            (c.x1, c.y1) = (c.x0, c.y0);
            return;
        };
        let mut all = vec![0u8; w * h];
        let before = self.s.clip.mask.clone();
        for y in 0..m.h {
            let row = (m.y + y) * w + m.x;
            for x in 0..m.w {
                let v = m.cov[y * m.w + x] as u32;
                all[row + x] = before.as_ref().map_or(v, |b| v * b[row + x] as u32 / 255) as u8;
            }
        }
        self.s.clip = Clip { x0: m.x, y0: m.y, x1: m.x + m.w, y1: m.y + m.h, mask: Some(Rc::new(all)) };
    }

    /// Draw on a surface of its own, with a state of its own, and hand the surface back.
    pub(super) fn aside(&mut self, w: usize, h: usize, state: State, draw: impl FnOnce(&mut Self)) -> Option<Raster> {
        if w == 0 || h == 0 || w.saturating_mul(h) > 64 << 20 || self.depth >= DEEPEST {
            return None;
        }
        let outer = (self.target.replace(Raster::new(w, h)), std::mem::replace(&mut self.s, state), std::mem::take(&mut self.saved), self.floor, self.unsaved, self.base);
        let path = (std::mem::replace(&mut self.path, PathBuilder::new(1.0)), self.pending.take(), self.tm, self.tlm, std::mem::take(&mut self.text_clip), self.hidden, std::mem::take(&mut self.marks), self.uncoloured);
        let (text, layer) = (self.text.take(), self.layer.take());
        (self.floor, self.unsaved, self.hidden) = (0, 0, 0);
        self.depth += 1;
        draw(self);
        self.depth -= 1;
        (self.text, self.layer) = (text, layer);
        (self.path, self.pending, self.tm, self.tlm, self.text_clip, self.hidden, self.marks, self.uncoloured) = path;
        let made;
        (made, self.s, self.saved, self.floor, self.unsaved, self.base) = (std::mem::replace(&mut self.target, outer.0), outer.1, outer.2, outer.3, outer.4, outer.5);
        made
    }

    pub(super) fn fresh(&self, ctm: Mat, w: usize, h: usize) -> State {
        State::new(ctm, w, h)
    }

    pub(super) fn flat(&mut self, c: [f32; 3]) {
        (self.s.fill, self.s.stroke, self.uncoloured) = (Paint::Flat(c), Paint::Flat(c), true);
    }

    /// 11.6.5.2: a mask made by drawing a group and taking how light, or how opaque, it came out.
    fn soft_mask(&mut self, d: &Dict) -> Option<Rc<Vec<u8>>> {
        let doc = self.doc;
        let file = &doc.file;
        let Obj::Stream(group) = file.at(d, "G") else { return None };
        let (w, h) = self.target.as_ref().map(|t| (t.w, t.h))?;
        let light = file.at(d, "S").name() == Some("Luminosity");
        // What lies behind the group, for lightness: black unless said (in the group's own colours).
        let behind = match file.at(d, "BC").nums() {
            c if c.len() == 1 => [c[0]; 3],
            c if c.len() == 3 => [c[0], c[1], c[2]],
            c if c.len() == 4 => super::color::cmyk(c[0], c[1], c[2], c[3]),
            _ => [0.0; 3],
        };
        let behind = (0.3 * behind[0] + 0.59 * behind[1] + 0.11 * behind[2]) * 255.0;
        let state = State::new(self.s.ctm, w, h);
        let made = self.aside(w, h, state, |run| run.form(&group))?;
        Some(Rc::new(
            made.px
                .chunks_exact(4)
                .map(|p| {
                    if !light {
                        return p[3];
                    }
                    let a = p[3] as f32 / 255.0;
                    ((0.3 * p[0] as f32 + 0.59 * p[1] as f32 + 0.11 * p[2] as f32) * a + behind * (1.0 - a) + 0.5) as u8
                })
                .collect(),
        ))
    }

    /// 8.10: a form, which is content with a space, a box and resources of its own.
    pub(super) fn form(&mut self, s: &Rc<Stream>) {
        let doc = self.doc;
        if self.depth >= DEEPEST || self.gave_up || s.dict.get("OC").is_some_and(|oc| doc.hidden(oc)) {
            return;
        }
        let file = &doc.file;
        if let Some(group) = file.at(&s.dict, "Group").dict().filter(|_| self.target.is_some() && self.hidden == 0) {
            let says = |key: &str| file.at(group, key).bool() == Some(true);
            // What is behind a group matters only to what mixes with it: without that it can be drawn as if isolated.
            let (mixes, knockout) = (self.mixes(s), says("K"));
            let seen_through = self.s.fill_alpha < 0.999 || self.s.blend != Op::SourceOver || self.s.soft.is_some();
            // Within a knockout group, a group is one thing and not as many as it holds.
            if seen_through || knockout || (mixes && says("I")) || self.layer.as_ref().is_some_and(|l| l.knockout) {
                return self.group(says("I") || !mixes, knockout, |run| run.form_content(s));
            }
        }
        self.form_content(s);
    }

    /// Is there anything in a form that may be painted in another way than over what is there?
    fn mixes(&mut self, s: &Stream) -> bool {
        if let Some(known) = self.mixing.get(&s.id.0).filter(|_| s.id.0 != 0) {
            return *known;
        }
        let file = &self.doc.file;
        let (mut seen, mut found) = (vec![s.id.0], false);
        let own = Some(file.at(&s.dict, "Resources")).filter(|r| r.dict().is_some());
        let mut left: Vec<Obj> = own.or_else(|| self.res.last().cloned()).into_iter().collect();
        while let (Some(res), false) = (left.pop(), found) {
            let Some(res) = res.dict() else { continue };
            found = file.at(res, "ExtGState").dict().is_some_and(|all| {
                all.0.iter().any(|(_, g)| file.resolve(g).dict().is_some_and(|g| g.has("BM") && !matches!(file.at(g, "BM").name(), Some("Normal" | "Compatible"))))
            });
            for (_, form) in file.at(res, "XObject").dict().map_or(&[][..], |d| &d.0[..]) {
                // Too many to go through: it is taken that there is.
                found |= seen.len() > 500;
                if let Some(form) = file.resolve(form).stream().filter(|f| !found && f.dict.has("Resources") && !seen.contains(&f.id.0)) {
                    seen.push(form.id.0);
                    left.push(file.at(&form.dict, "Resources"));
                }
            }
        }
        self.mixing.insert(s.id.0, found);
        found
    }

    /// 11.4: a group is drawn whole on a surface of its own, then put on the page as one thing.
    fn group(&mut self, isolated: bool, knockout: bool, draw: impl FnOnce(&mut Self)) {
        let Some((w, h)) = self.target.as_ref().map(|t| (t.w, t.h)) else { return };
        let mut state = self.s.clone();
        (state.fill_alpha, state.stroke_alpha, state.blend, state.soft) = (1.0, 1.0, Op::SourceOver, None);
        // The clip lets the whole through, once: not each thing in it, and then the whole again.
        state.clip.mask = None;
        let outer = self.base;
        let behind = match &self.layer {
            _ if isolated => None,
            // In a knockout group all there is lies over the same.
            Some(l) if l.knockout => l.behind.clone(),
            _ => self.target.as_ref().map(|t| Rc::new(t.px.clone())),
        };
        let layered = knockout || !isolated || self.layer.is_some();
        let mut shape = None;
        let made = self.aside(w, h, state, |run| {
            run.base = outer;
            run.layer = run.target.as_mut().filter(|_| layered).map(|t| Layer::new(t, behind, knockout));
            draw(run);
            if let (Some(l), Some(t)) = (run.layer.take(), run.target.as_mut()) {
                shape = Some(l.finish(&mut t.px));
            }
        });
        let Some(made) = made else { return };
        let c = &self.s.clip;
        let (x, y, mw, mh) = (c.x0, c.y0, c.x1.saturating_sub(c.x0), c.y1.saturating_sub(c.y0));
        let cov = match &shape {
            Some(s) => (y..y + mh).flat_map(|y| s[y * w + x..][..mw].iter().copied()).collect(),
            None => vec![255; mw * mh],
        };
        if let Some(tile) = Tile::new(Rc::new(Image::new(made.w as u32, made.h as u32, made.px)), Mat::ID, (false, false), false) {
            self.paint_source(Mask { x, y, w: mw, h: mh, cov }, &Source::Tile(tile), self.s.fill_alpha, shape.is_some());
        }
    }

    fn form_content(&mut self, s: &Rc<Stream>) {
        let doc = self.doc;
        let file = &doc.file;
        let data = file.stream_bytes(s);
        let resources = file.at(&s.dict, "Resources");
        self.saved.push(self.s.clone());
        let outer = (std::mem::replace(&mut self.floor, self.saved.len()), std::mem::replace(&mut self.unsaved, 0), self.base, self.tm, self.tlm, self.marks.len(), self.hidden);
        self.s.ctm = self.s.ctm.then(&mat(&file.at(&s.dict, "Matrix").nums()).unwrap_or(Mat::ID));
        self.base = self.s.ctm;
        if let [x0, y0, x1, y1] = file.at(&s.dict, "BBox").nums()[..] {
            let m = self.s.ctm;
            self.clip_to(&[[(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|p| m.apply(p)).to_vec()], false);
        }
        let own = resources.dict().is_some();
        if own {
            self.res.push(resources);
        }
        let path = (std::mem::replace(&mut self.path, PathBuilder::new(1.0)), self.pending.take());
        self.depth += 1;
        self.content(&data);
        self.depth -= 1;
        (self.path, self.pending) = path;
        if own {
            self.res.pop();
        }
        self.saved.truncate(self.floor);
        self.s = self.saved.pop().expect("the state saved on the way in");
        self.marks.truncate(outer.5);
        (self.floor, self.unsaved, self.base, self.tm, self.tlm, self.hidden) = (outer.0, outer.1, outer.2, outer.3, outer.4, outer.6);
    }

    fn xobject(&mut self, name: &str) {
        let doc = self.doc;
        let file = &doc.file;
        let Some(Obj::Stream(s)) = self.resource("XObject", name).map(|o| file.resolve(&o)) else { return };
        match file.at(&s.dict, "Subtype").name() {
            Some("Form") => self.form(&s),
            Some("Image") => {
                if self.target.is_none() || self.hidden > 0 || s.dict.get("OC").is_some_and(|oc| doc.hidden(oc)) {
                    return;
                }
                let spaces = self.resources_of("ColorSpace");
                let smooth = file.at(&s.dict, "Interpolate").bool() == Some(true);
                let got = image::load(doc, &s.dict, file.stream_parts(&s, LARGEST), spaces.dict(), self.drawn_size(), 0);
                self.picture(got, smooth, file.at(&s.dict, "SMask").stream().is_some());
            }
            _ => {}
        }
    }

    /// About how many pixels wide and high the unit square is on the surface.
    fn drawn_size(&self) -> (f32, f32) {
        let m = self.s.ctm;
        (m.a.hypot(m.b), m.c.hypot(m.d))
    }

    /// 8.9.7: a picture written into the content itself.
    fn inline_image(&mut self, lx: &mut Lexer) {
        let doc = self.doc;
        let file = &doc.file;
        let mut d = Dict::default();
        loop {
            match lx.next() {
                Tok::Obj(Obj::Name(key)) => match lx.next() {
                    Tok::Obj(v) => d.set(&key, v),
                    Tok::Op(b"ID") => break,
                    Tok::Op(_) => {}
                    Tok::End => return,
                },
                Tok::Op(b"ID") => break,
                Tok::End => return,
                _ => {}
            }
            if d.0.len() > 64 {
                return;
            }
        }
        let data = lx.data;
        let from = (lx.pos + 1).min(data.len());
        let spaces = self.resources_of("ColorSpace");
        // Without a filter, how long it is follows from its size; with one, it ends at an `EI` that stands alone.
        let size = |key: &str, short: &str| file.at2(&d, key, short).int().filter(|v| (1..=65535).contains(v)).map(|v| v as usize);
        let known = match (d.has("F") || d.has("Filter"), size("Width", "W"), size("Height", "H")) {
            (false, Some(w), Some(h)) => {
                let (n, bpc) = if file.at2(&d, "ImageMask", "IM").bool() == Some(true) {
                    (1, 1)
                } else {
                    (Space::load(file, &file.at2(&d, "ColorSpace", "CS"), spaces.dict()).map_or(1, |s| s.n()), file.at2(&d, "BitsPerComponent", "BPC").int().unwrap_or(8).clamp(1, 16) as usize)
                };
                Some(from + (w * n * bpc).div_ceil(8) * h).filter(|end| data.get(*end..).is_some_and(|rest| rest.iter().take(8).skip_while(|b| b.is_ascii_whitespace()).take(2).eq(b"EI")))
            }
            _ => None,
        };
        let stands_alone = |i: usize| {
            data[i..].starts_with(b"EI")
                && (i == from || data[i - 1].is_ascii_whitespace() || data[i - 1] == b'>')
                && data.get(i + 2).is_none_or(|b| b.is_ascii_whitespace())
                && data[i + 2..].iter().take(12).all(|b| b.is_ascii_graphic() || b.is_ascii_whitespace())
        };
        let Some(end) = known.or_else(|| (from..data.len().saturating_sub(1)).find(|&i| stands_alone(i))) else {
            lx.pos = data.len();
            return;
        };
        lx.pos = data[end..].iter().position(|&b| b == b'E').map_or(data.len(), |skip| end + skip + 2).min(data.len());
        if self.target.is_none() || self.hidden > 0 {
            return;
        }
        let parts = super::filter::decode(file, &d, data[from..end].to_vec(), LARGEST);
        let smooth = file.at2(&d, "Interpolate", "I").bool() == Some(true);
        let got = image::load(doc, &d, parts, spaces.dict(), self.drawn_size(), 0);
        self.picture(got, smooth, false);
    }

    /// Put a picture on the unit square of the space of the moment (8.9.4).
    /// `faint` if its alpha is how opaque it is, and not where it is.
    fn picture(&mut self, got: Option<Painted>, smooth: bool, faint: bool) {
        let Some((w, h)) = self.target.as_ref().map(|t| (t.w, t.h)) else { return };
        let ctm = self.s.ctm;
        let img = match got {
            Some(Painted::Picture(img)) => img,
            Some(Painted::Stencil(iw, ih, cov)) => {
                // A stencil lets the colour of the moment through; a pattern, by way of a mask made with it.
                let paint = self.s.fill.clone();
                let Paint::Flat(c) = paint else {
                    let state = State::new(ctm, w, h);
                    let Some(made) = self.aside(w, h, state, |run| run.picture(Some(Painted::Stencil(iw, ih, cov)), smooth, false)) else { return };
                    if let Some(src) = self.source(&paint) {
                        let cov = made.px.chunks_exact(4).map(|p| p[3]).collect();
                        self.paint_mask(Mask { x: 0, y: 0, w, h, cov }, &src, self.s.fill_alpha);
                    }
                    return;
                };
                let c = colour(c);
                Image::new(iw as u32, ih as u32, cov.iter().flat_map(|a| [c.r, c.g, c.b, *a]).collect())
            }
            None => {
                // What cannot be read is shown as a grey box, crossed.
                let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].map(|p| ctm.apply(p));
                if let Some(mask) = cover(&[corners.to_vec()], w, h, false) {
                    self.paint_mask(mask, &Source::Color(Color { r: 226, g: 226, b: 226, a: 255 }), 1.0);
                }
                let cross = [(vec![corners[0], corners[2]], false), (vec![corners[1], corners[3]], false), (corners.to_vec(), true)];
                if let Some(mask) = cover(&vector::stroke(&cross, &Pen::default(), 1.0), w, h, false) {
                    self.paint_mask(mask, &Source::Color(Color { r: 150, g: 150, b: 150, a: 255 }), 1.0);
                }
                return;
            }
        };
        let (iw, ih) = (img.w as f32, img.h as f32);
        // From the picture's pixels (y downwards) to the surface.
        let mut m = ctm.then(&Mat { a: 1.0 / iw, b: 0.0, c: 0.0, d: -1.0 / ih, e: 0.0, f: 1.0 });
        let mut corners = [(0.0, 0.0), (iw, 0.0), (iw, ih), (0.0, ih)].map(|p| m.apply(p));
        let straight = (ctm.b.abs() < 1e-3 && ctm.c.abs() < 1e-3) || (ctm.a.abs() < 1e-3 && ctm.d.abs() < 1e-3);
        if straight {
            // Its edges are put on whole pixels: pictures cut into strips then meet without a seam.
            let (x0, x1) = (corners.iter().map(|p| p.0).fold(f32::MAX, f32::min), corners.iter().map(|p| p.0).fold(f32::MIN, f32::max));
            let (y0, y1) = (corners.iter().map(|p| p.1).fold(f32::MAX, f32::min), corners.iter().map(|p| p.1).fold(f32::MIN, f32::max));
            if x1 - x0 > 1e-3 && y1 - y0 > 1e-3 {
                let (l, t) = (x0.round(), y0.round());
                let (r, b) = (x1.round().max(l + 1.0), y1.round().max(t + 1.0));
                let (kx, ky) = ((r - l) / (x1 - x0), (b - t) / (y1 - y0));
                m = Mat { a: kx, b: 0.0, c: 0.0, d: ky, e: l - x0 * kx, f: t - y0 * ky }.then(&m);
                corners = [(l, t), (r, t), (r, b), (l, b)];
            }
        }
        let Some(mask) = cover(&[corners.to_vec()], w, h, false) else { return };
        // Made larger, a picture keeps its pixels unless it asks to be smoothed; made smaller, it is always smoothed.
        let grown = m.scale() >= 2.0;
        if let Some(tile) = Tile::new(Rc::new(img), m, (false, false), smooth || !grown) {
            self.paint_source(mask, &Source::Tile(tile), self.s.fill_alpha, faint);
        }
    }

    /// 8.7.4.2: paint a shading over all that the clip lets through.
    fn shade(&mut self, name: &str) {
        if self.target.is_none() || self.hidden > 0 {
            return;
        }
        let file = &self.doc.file;
        let spaces = self.resources_of("ColorSpace");
        let Some(shading) = self.resource("Shading", name).and_then(|o| Shading::load(file, &file.resolve(&o), spaces.dict())) else { return };
        let c = &self.s.clip;
        let all = Mask { x: c.x0, y: c.y0, w: c.x1 - c.x0, h: c.y1 - c.y0, cov: vec![255; (c.x1 - c.x0) * (c.y1 - c.y0)] };
        if let Some(src) = shading.source(&self.s.ctm, self.size()) {
            self.paint_mask(all, &src, self.s.fill_alpha);
        }
    }

    /// 9.4.3: show a string in the font and at the place of the moment.
    fn show(&mut self, bytes: &[u8]) {
        let Some(font) = self.s.font.clone() else { return };
        let mut chars = Vec::new();
        font.chars(bytes, &mut chars);
        let (size, stretch, mode) = (self.s.size, self.s.stretch, self.s.mode);
        let draws = self.target.is_some() && self.hidden == 0;
        let mut outlines: Vec<Vec<Pt>> = Vec::new();
        for ch in &chars {
            self.ops += 1;
            // 9.4.4: from the glyph's em to the surface.
            let m = self.s.ctm.then(&self.tm).then(&Mat { a: size * stretch, b: 0.0, c: 0.0, d: size, e: 0.0, f: self.s.rise });
            let placed = if font.vertical { m.then(&Mat::shift(-ch.width / 2.0, -font.dw2.0)) } else { m };
            if font.type3.is_some() {
                if draws && mode != 3 {
                    self.type3_glyph(&font, ch.code, &placed);
                }
            } else if draws && mode != 3 || (mode >= 4 && self.target.is_some()) {
                if let Some(outline) = self.fonts.as_deref_mut().and_then(|fonts| font.outline(ch, fonts)) {
                    trace(&outline, &placed, &mut outlines);
                }
            }
            if let (Some(text), 0) = (&mut self.text, self.hidden) {
                let mut said = String::new();
                font.unicode(ch, &mut said);
                if !said.is_empty() {
                    let (at, end) = (placed.apply((0.0, 0.0)), placed.apply((ch.width, 0.0)));
                    text.push(Glyph { text: said, at, along: (end.0 - at.0, end.1 - at.1), size: placed.c.hypot(placed.d) });
                }
            }
            let gap = self.s.char_space + if ch.space { self.s.word_space } else { 0.0 };
            let step = if font.vertical { Mat::shift(0.0, font.dw2.1 * size + gap) } else { Mat::shift((ch.width * size + gap) * stretch, 0.0) };
            self.tm = self.tm.then(&step);
        }
        if outlines.is_empty() || self.target.is_none() {
            return;
        }
        let mut drawn = None;
        if draws && matches!(mode, 1 | 2 | 5 | 6) {
            let (w, h) = self.target.as_ref().map_or((0, 0), |t| (t.w, t.h));
            let lines: Vec<(Vec<Pt>, bool)> = outlines.iter().map(|c| (c.clone(), true)).collect();
            let pen = Pen { width: (self.s.width * self.s.ctm.scale()).max(0.6), cap: self.s.cap, join: self.s.join, miter: self.s.miter, dash: Vec::new(), dash_offset: 0.0 };
            drawn = cover(&vector::stroke(&lines, &pen, 1.0), w, h, false);
        }
        if draws && matches!(mode, 0 | 2 | 4 | 6) {
            let paint = self.s.fill.clone();
            self.fill_shape(&outlines, false, &paint, self.s.fill_alpha, drawn.as_ref());
        }
        if let Some(mask) = drawn {
            self.stroke_through(mask);
        }
        if mode >= 4 {
            self.text_clip.extend(outlines);
        }
    }

    /// 9.6.5: a glyph that is a piece of content.
    fn type3_glyph(&mut self, font: &Font, code: u32, placed: &Mat) {
        let doc = self.doc;
        let file = &doc.file;
        let (Some(t3), Obj::Stream(proc)) = (&font.type3, font.glyph_proc(file, code)) else { return };
        if self.depth >= DEEPEST {
            return;
        }
        let data = file.stream_bytes(&proc);
        self.saved.push(self.s.clone());
        let outer = (std::mem::replace(&mut self.floor, self.saved.len()), std::mem::replace(&mut self.unsaved, 0), self.tm, self.tlm, self.uncoloured, self.marks.len(), self.hidden);
        self.s.ctm = placed.then(&mat(&t3.matrix).unwrap_or(Mat::ID));
        // It is drawn in the colour text is filled with, and as a thing on its own.
        (self.s.stroke, self.s.mode, self.uncoloured) = (self.s.fill.clone(), 0, false);
        let own = t3.resources.dict().is_some();
        if own {
            self.res.push(t3.resources.clone());
        }
        let path = (std::mem::replace(&mut self.path, PathBuilder::new(1.0)), self.pending.take());
        self.depth += 1;
        self.content(&data);
        self.depth -= 1;
        (self.path, self.pending) = path;
        if own {
            self.res.pop();
        }
        self.saved.truncate(self.floor);
        self.s = self.saved.pop().expect("the state saved on the way in");
        self.marks.truncate(outer.5);
        (self.floor, self.unsaved, self.tm, self.tlm, self.uncoloured, self.hidden) = (outer.0, outer.1, outer.2, outer.3, outer.4, outer.6);
    }

    /// Run a pattern's cell or the like: content with resources, in the state there is.
    pub(super) fn piece(&mut self, s: &Rc<Stream>) {
        let file = &self.doc.file;
        let data = file.stream_bytes(s);
        let resources = file.at(&s.dict, "Resources");
        let own = resources.dict().is_some();
        if own {
            self.res.push(resources);
        }
        self.content(&data);
        if own {
            self.res.pop();
        }
    }
}

/// 11.3.5: the blend modes, by name.
fn blend(name: &str) -> Option<Op> {
    Some(match name {
        "Normal" | "Compatible" => Op::SourceOver,
        "Multiply" => Op::Multiply,
        "Screen" => Op::Screen,
        "Overlay" => Op::Overlay,
        "Darken" => Op::Darken,
        "Lighten" => Op::Lighten,
        "ColorDodge" => Op::ColorDodge,
        "ColorBurn" => Op::ColorBurn,
        "HardLight" => Op::HardLight,
        "SoftLight" => Op::SoftLight,
        "Difference" => Op::Difference,
        "Exclusion" => Op::Exclusion,
        "Hue" => Op::Hue,
        "Saturation" => Op::Saturation,
        "Color" => Op::Color,
        "Luminosity" => Op::Luminosity,
        _ => return None,
    })
}

/// The most pixels a page is drawn on.
const MOST_PIXELS: usize = 48 << 20;

/// A page as a picture `w` pixels wide and `h` high.
pub fn draw(doc: &Doc, index: usize, w: usize, h: usize, fonts: &mut Fonts) -> Option<Image> {
    draw_for(doc, index, w, h, For::Screen, fonts)
}

/// The same as it is on paper, or as it is on the screen: a note may be for one of them only.
pub fn draw_for(doc: &Doc, index: usize, w: usize, h: usize, want: For, fonts: &mut Fonts) -> Option<Image> {
    let page = doc.pages.get(index)?;
    if w == 0 || h == 0 || w.saturating_mul(h) > MOST_PIXELS {
        return None;
    }
    let mut surface = Raster::new(w, h);
    surface.px.fill(255);
    let mut run = Run::new(doc, Some(fonts), page.matrix(w as f32 / page.size().0.max(1e-3)), Some(surface), false);
    run.page(index, want);
    let done = run.target.take()?;
    Some(Image::new(w as u32, h as u32, done.px))
}

/// The characters of a page, placed in points from its top left corner as it is shown.
pub fn text(doc: &Doc, index: usize) -> Vec<Glyph> {
    let Some(page) = doc.pages.get(index) else { return Vec::new() };
    let mut run = Run::new(doc, None, page.matrix(1.0), None, true);
    run.page(index, For::Text);
    run.text.take().unwrap_or_default()
}
