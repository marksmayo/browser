//! SVG: turns an `<svg>` element (in a page, or a file used as an image) into pixels.
//!
//! Every element is drawn by its computed style, so that style sheets, the `style` attribute and
//! the presentation attributes all count, in that order. What is drawn where it does not stand in
//! the document (the copies `<use>` makes, the content of patterns, masks, markers and clip paths)
//! is styled again there, under the element it is drawn for (see `style::Said`).
//!
//! This file walks the tree and draws shapes, paints (gradients, patterns), clip paths, masks,
//! markers, groups and viewports. Text is laid out in `svgtext`, filters are worked out in
//! `svgfilter`, what scripts ask about shapes is answered in `svgdom`, and `smil` moves what the
//! animation elements move.

use crate::css::{Color, Display, Overflow, Visibility};
use crate::dom::{Dom, Element, NodeData, NodeId};
use crate::font::Fonts;
use crate::layout::Image;
use crate::map::HashMap;
use crate::style::{Size, Style, StyleTree};
use crate::svgcss::Touch;
use crate::vector::{corners, cover, ellipse, flatten, numbers, segments, stroke, Along, Corner, Mat, Op, Pen, Pt, Ramp, Raster, Seg, Source, Spread, Tile};
use std::hash::{Hash, Hasher};
use std::rc::Rc;

/// Left, top, width, height.
pub(crate) type Rect = (f32, f32, f32, f32);
/// Lines, each with whether it is closed.
pub(crate) type Contours = Vec<(Vec<Pt>, bool)>;

/// A length: a number with an optional unit. Percentages are of `whole`, and `em` is the font size.
pub(crate) fn length(s: Option<&str>, whole: f32, em: f32) -> Option<f32> {
    let s = s?.trim();
    let n = *numbers(s).first()?;
    let unit = s.trim_end_matches(|c: char| c.is_ascii_whitespace());
    let ends = |u: &str| unit.len() > u.len() && unit[unit.len() - u.len()..].eq_ignore_ascii_case(u);
    Some(if ends("%") {
        n * whole / 100.0
    } else if ends("rem") {
        n * 16.0
    } else if ends("em") {
        n * em
    } else if ends("ex") || ends("ch") {
        n * em * 0.5
    } else if ends("pt") {
        n * 4.0 / 3.0
    } else if ends("pc") {
        n * 16.0
    } else if ends("mm") {
        n * 96.0 / 25.4
    } else if ends("cm") {
        n * 96.0 / 2.54
    } else if ends("in") {
        n * 96.0
    } else if ends("vw") {
        n * crate::css::media_viewport().0 / 100.0
    } else if ends("vh") {
        n * crate::css::media_viewport().1 / 100.0
    } else {
        n
    })
}

/// The matrix a `transform` attribute stands for.
pub(crate) fn transform(s: &str) -> Mat {
    let mut m = Mat::ID;
    let mut rest = s;
    while let Some(open) = rest.find('(') {
        let name = rest[..open].trim().trim_start_matches(',').trim();
        let Some(close) = rest[open..].find(')') else { break };
        let v = numbers(&rest[open + 1..open + close]);
        let g = |i: usize, d: f32| v.get(i).copied().unwrap_or(d);
        let t = match name {
            "translate" => Mat { e: g(0, 0.0), f: g(1, 0.0), ..Mat::ID },
            "scale" => Mat { a: g(0, 1.0), d: g(1, g(0, 1.0)), ..Mat::ID },
            "rotate" => {
                let (sin, cos) = g(0, 0.0).to_radians().sin_cos();
                let r = Mat { a: cos, b: sin, c: -sin, d: cos, e: 0.0, f: 0.0 };
                let (cx, cy) = (g(1, 0.0), g(2, 0.0));
                Mat { e: cx, f: cy, ..Mat::ID }.then(&r).then(&Mat { e: -cx, f: -cy, ..Mat::ID })
            }
            "matrix" if v.len() >= 6 => Mat { a: v[0], b: v[1], c: v[2], d: v[3], e: v[4], f: v[5] },
            "skewX" => Mat { c: g(0, 0.0).to_radians().tan(), ..Mat::ID },
            "skewY" => Mat { b: g(0, 0.0).to_radians().tan(), ..Mat::ID },
            _ => Mat::ID,
        };
        m = m.then(&t);
        rest = &rest[open + close + 1..];
    }
    m
}

pub(crate) fn rotation(radians: f32) -> Mat {
    let (sin, cos) = radians.sin_cos();
    Mat { a: cos, b: sin, c: -sin, d: cos, e: 0.0, f: 0.0 }
}

// ───────────────────────────── the drawing under way ─────────────────────────────

/// What a walk over the tree is for.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Mode {
    Draw,
    /// Shapes are filled solid: the content of a clip path.
    Clip,
    /// Which element is at the one pixel there is?
    Hit,
    /// How far do the shapes reach?
    Bounds,
}

const COPIES: usize = 50_000;
const NOWHERE: [usize; 4] = [usize::MAX, usize::MAX, 0, 0];

pub(crate) struct Cx<'a> {
    pub dom: &'a Dom,
    pub styles: &'a StyleTree,
    pub fonts: &'a mut Fonts,
    /// The size percentages are of: that of the nearest viewport.
    pub view: (f32, f32),
    pub out: Raster,
    pub clip: Option<Rc<Vec<u8>>>,
    /// The part of `out` that has been drawn on while a group is drawn apart: left, top, right, bottom.
    pub dirty: [usize; 4],
    /// How many groups are being drawn apart.
    layers: usize,
    spare: Vec<Raster>,
    pub mode: Mode,
    /// Pixels to a CSS pixel.
    pub density: f32,
    ids: HashMap<String, Option<NodeId>>,
    /// The pictures the page has fetched for `<image>` elements.
    pub pictures: Option<&'a HashMap<NodeId, Rc<Image>>>,
    /// The `<use>` elements being drawn, outermost first: none may draw itself.
    pub using: Vec<NodeId>,
    /// What `Mode::Hit` found, and what `Mode::Bounds` did: left, top, right, bottom.
    pub hit: Option<NodeId>,
    pub bounds: Option<[f32; 4]>,
    /// The time, for what the animation elements move.
    pub now: Option<f64>,
    /// How deep in patterns, masks, markers and clip paths the drawing is: they may not go on for ever.
    nest: usize,
    /// How many more copies (of `<use>`, and of what patterns, masks, markers and clip paths hold) may be
    /// drawn: with copies of copies of copies a small file could ask for more than could ever be done.
    copies: usize,
    /// The element a script asks about, and where the walk found it.
    pub probe: Option<NodeId>,
    pub probed: Option<Probed>,
    /// The animation elements of the document by what they work on, once they have been looked for.
    pub anims: Option<Rc<HashMap<NodeId, Rc<[NodeId]>>>>,
    /// The matrix of the nearest viewport, before its view box is fitted.
    pub port: Mat,
    /// How many pixels a unit is where the element at hand stands: letters are measured by whole pixels.
    pub zoom: f32,
    /// What the line whose markers are being drawn is filled and stroked with.
    context: [Option<Source>; 2],
}

/// Where an element stands in its drawing.
#[derive(Clone)]
pub(crate) struct Probed {
    /// From its own units to the pixels of the drawing, its own transform included.
    pub m: Mat,
    /// The same for the viewport it is in.
    pub port: Mat,
    pub parent: Rc<Style>,
    pub view: (f32, f32),
}

thread_local! {
    /// Where ids were last found, by document. Each is checked before it is believed.
    static IDS: std::cell::RefCell<HashMap<(usize, String), NodeId>> = std::cell::RefCell::new(HashMap::default());
}

/// The first element with this id.
pub(crate) fn find_id(dom: &Dom, id: &str) -> Option<NodeId> {
    if id.is_empty() {
        return None;
    }
    let key = (dom as *const Dom as usize, id.to_string());
    let has = |n: NodeId| n < dom.nodes.len() && dom.element(n).is_some_and(|e| e.id.as_deref() == Some(id)) && attached(dom, n);
    if let Some(n) = IDS.with(|c| c.borrow().get(&key).copied()).filter(|&n| has(n)) {
        return Some(n);
    }
    let found = (0..dom.nodes.len()).find(|&n| has(n));
    IDS.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > 20_000 {
            c.clear();
        }
        match found {
            Some(n) => c.insert(key, n),
            None => c.remove(&key),
        };
    });
    found
}

/// Is the node part of the document (and not, say, taken out of it by a script)?
fn attached(dom: &Dom, mut n: NodeId) -> bool {
    for _ in 0..10_000 {
        match dom.nodes[n].parent {
            Some(p) => n = p,
            None => return n == Dom::ROOT || !matches!(dom.nodes[n].data, NodeData::Element(_)),
        }
    }
    false
}

pub(crate) fn is_svg(e: &Element) -> bool {
    e.ns.as_deref() == Some(crate::html::SVG_NS)
}

/// The id in a reference to something in this document: `#id`, or `url(#id)`.
pub(crate) fn local(href: &str) -> Option<&str> {
    let h = href.trim();
    let h = h.strip_prefix("url(").map_or(h, |r| r.trim_end_matches(')').trim().trim_matches(['"', '\'']));
    h.strip_prefix('#')
}

pub(crate) fn href(e: &Element) -> &str {
    e.attr("href").or(e.attr("xlink:href")).unwrap_or("")
}

impl<'a> Cx<'a> {
    pub(crate) fn new(dom: &'a Dom, styles: &'a StyleTree, fonts: &'a mut Fonts, size: (usize, usize), mode: Mode) -> Cx<'a> {
        Cx { dom, styles, fonts, view: (0.0, 0.0), out: Raster::new(size.0, size.1), clip: None, dirty: NOWHERE, layers: 0, spare: Vec::new(), mode, density: 1.0, ids: HashMap::default(), pictures: None, using: Vec::new(), hit: None, bounds: None, now: None, nest: 0, copies: COPIES, probe: None, probed: None, anims: None, port: Mat::ID, zoom: 1.0, context: [None, None] }
    }

    pub(crate) fn by_id(&mut self, id: &str) -> Option<NodeId> {
        if let Some(found) = self.ids.get(id) {
            return *found;
        }
        let found = find_id(self.dom, id);
        self.ids.insert(id.to_string(), found);
        found
    }

    /// The element with this id, if it is of this kind.
    pub(crate) fn resource(&mut self, id: &str, tag: &str) -> Option<NodeId> {
        self.by_id(id).filter(|&n| self.dom.element(n).is_some_and(|e| e.tag == tag && is_svg(e)))
    }

    fn touched(&mut self, polys: &[Vec<Pt>]) {
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for p in polys.iter().flatten() {
            (x0, y0, x1, y1) = (x0.min(p.0), y0.min(p.1), x1.max(p.0), y1.max(p.1));
        }
        if x1 >= x0 {
            let (w, h) = (self.out.w as f32, self.out.h as f32);
            self.touch([x0.floor().clamp(0.0, w) as usize, y0.floor().clamp(0.0, h) as usize, x1.ceil().clamp(0.0, w) as usize, y1.ceil().clamp(0.0, h) as usize]);
        }
    }

    pub(crate) fn touch(&mut self, r: [usize; 4]) {
        self.dirty = [self.dirty[0].min(r[0]), self.dirty[1].min(r[1]), self.dirty[2].max(r[2]), self.dirty[3].max(r[3])];
    }

    /// Fill polygons given in pixels.
    pub(crate) fn paint(&mut self, polys: &[Vec<Pt>], evenodd: bool, src: &Source, alpha: f32) {
        if self.layers > 0 {
            self.touched(polys);
        }
        self.out.fill(polys, evenodd, src, alpha, self.clip.as_ref().map(|c| &c[..]), Op::SourceOver);
    }

    /// Start drawing on a clear surface of its own. What it answers is to be handed to `end`.
    pub(crate) fn begin(&mut self) -> (Raster, [usize; 4]) {
        let (w, h) = (self.out.w, self.out.h);
        let fresh = self.spare.pop().unwrap_or_else(|| Raster::new(w, h));
        self.layers += 1;
        (std::mem::replace(&mut self.out, fresh), std::mem::replace(&mut self.dirty, NOWHERE))
    }

    /// Put what has been drawn since `begin` onto what was there before, faded by `alpha` and
    /// only as far as `through` lets it.
    pub(crate) fn end(&mut self, saved: (Raster, [usize; 4]), alpha: f32, through: Option<&[u8]>, op: Op) {
        let mut layer = std::mem::replace(&mut self.out, saved.0);
        let d = std::mem::replace(&mut self.dirty, saved.1);
        self.layers -= 1;
        if d[2] > d[0] && d[3] > d[1] {
            if self.layers > 0 {
                self.touch(d);
            }
            lay(&mut self.out, &layer, d, alpha, through, op);
            let w = layer.w;
            for y in d[1]..d[3] {
                layer.px[(y * w + d[0]) * 4..(y * w + d[2]) * 4].fill(0);
            }
        }
        if self.spare.len() < 4 {
            self.spare.push(layer);
        }
    }

    /// Draw on a clear surface and take it away: for patterns, masks and clip paths.
    fn aside<R>(&mut self, size: (usize, usize), mode: Mode, f: impl FnOnce(&mut Cx) -> R) -> (Raster, R) {
        let old = (
            std::mem::replace(&mut self.out, Raster::new(size.0, size.1)),
            self.clip.take(),
            std::mem::replace(&mut self.mode, mode),
            std::mem::replace(&mut self.dirty, NOWHERE),
            std::mem::replace(&mut self.layers, 0),
            std::mem::take(&mut self.spare),
        );
        self.nest += 1;
        let r = f(self);
        self.nest -= 1;
        (self.clip, self.mode, self.dirty, self.layers, self.spare) = (old.1, old.2, old.3, old.4, old.5);
        (std::mem::replace(&mut self.out, old.0), r)
    }
}

/// One surface put on another, within a rectangle.
fn lay(dst: &mut Raster, src: &Raster, d: [usize; 4], alpha: f32, through: Option<&[u8]>, op: Op) {
    let w = dst.w;
    if op != Op::SourceOver {
        // A blend: each pixel is a little square filled with its colour.
        for y in d[1]..d[3] {
            for x in d[0]..d[2] {
                let i = y * w + x;
                let s = &src.px[i * 4..i * 4 + 4];
                let a = s[3] as f32 / 255.0 * alpha * through.map_or(1.0, |t| t[i] as f32 / 255.0);
                if a > 0.0 {
                    let m = crate::vector::Mask { x, y, w: 1, h: 1, cov: vec![255] };
                    dst.apply(&m, &Source::Color(Color { r: s[0], g: s[1], b: s[2], a: 255 }), a, None, op);
                }
            }
        }
        return;
    }
    for y in d[1]..d[3] {
        for x in d[0]..d[2] {
            let i = y * w + x;
            let s = &src.px[i * 4..i * 4 + 4];
            if s[3] == 0 {
                continue;
            }
            let mut sa = s[3] as f32 / 255.0 * alpha;
            if let Some(t) = through {
                sa *= t[i] as f32 / 255.0;
            }
            if sa <= 0.0 {
                continue;
            }
            let o = &mut dst.px[i * 4..i * 4 + 4];
            if sa >= 0.999 {
                o.copy_from_slice(&[s[0], s[1], s[2], 255]);
                continue;
            }
            let da = o[3] as f32 / 255.0 * (1.0 - sa);
            let oa = sa + da;
            for k in 0..3 {
                o[k] = ((s[k] as f32 * sa + o[k] as f32 * da) / oa + 0.5) as u8;
            }
            o[3] = (oa * 255.0 + 0.5) as u8;
        }
    }
}

/// What two covers both let through.
fn meet(a: Option<Rc<Vec<u8>>>, b: Vec<u8>) -> Rc<Vec<u8>> {
    Rc::new(match a {
        Some(a) => a.iter().zip(&b).map(|(&x, &y)| (x as u32 * y as u32 / 255) as u8).collect(),
        None => b,
    })
}

/// How much of each pixel of the surface some polygons cover.
fn covered(cx: &Cx, polys: &[Vec<Pt>], evenodd: bool) -> Vec<u8> {
    let (w, h) = (cx.out.w, cx.out.h);
    let mut out = vec![0u8; w * h];
    if let Some(m) = cover(polys, w, h, evenodd) {
        for y in 0..m.h {
            out[(m.y + y) * w + m.x..(m.y + y) * w + m.x + m.w].copy_from_slice(&m.cov[y * m.w..(y + 1) * m.w]);
        }
    }
    out
}

fn rect_poly(r: Rect, m: &Mat) -> Vec<Pt> {
    [(r.0, r.1), (r.0 + r.2, r.1), (r.0 + r.2, r.1 + r.3), (r.0, r.1 + r.3)].map(|p| m.apply(p)).to_vec()
}

// ───────────────────────────── styles ─────────────────────────────

/// The style of an element as it is drawn under `parent`: its own where it stands, or worked out
/// again if it is a copy or stands under something that is not displayed.
pub(crate) fn style(cx: &Cx, node: NodeId, parent: &Rc<Style>, copied: bool) -> Option<Rc<Style>> {
    if !copied {
        return cx.styles.styles.get(node).cloned().flatten();
    }
    cx.styles.restyled(node, parent).map(Rc::new)
}

/// The style of an element where it stands, even where nothing is displayed, and whether what is
/// in it has to be styled again to be drawn.
pub(crate) fn standing(cx: &Cx, node: NodeId) -> (Rc<Style>, bool) {
    let got = cx.styles.styles.get(node).cloned().flatten();
    match got {
        Some(s) if s.display != Display::None => (s, false),
        got => {
            let above = cx.dom.up(node).filter(|&p| cx.dom.element(p).is_some_and(is_svg));
            let base = match above {
                Some(p) => standing(cx, p).0,
                None => got.unwrap_or_else(|| Rc::new(Style::initial())),
            };
            (cx.styles.restyled(node, &base).map(Rc::new).unwrap_or(base), true)
        }
    }
}

pub(crate) fn has_fill(st: &Style) -> bool {
    st.fill.a > 0 || st.servers[0].is_some()
}

pub(crate) fn has_stroke(st: &Style) -> bool {
    (st.stroke.a > 0 || st.servers[1].is_some()) && st.stroke_width > 0.0
}

/// The size percentages of lengths that are neither across nor down are of.
fn diagonal(view: (f32, f32)) -> f32 {
    ((view.0 * view.0 + view.1 * view.1) / 2.0).sqrt()
}

/// The transform an element gives itself.
pub(crate) fn own_matrix(cx: &mut Cx, node: NodeId, e: &Element, st: &Rc<Style>, parent: &Rc<Style>, copied: bool) -> Mat {
    // SVG Animations 2, 2.14: the motion comes on top of the element's own transform.
    let moved = crate::smil::motion(cx, node);
    if let Some(t) = crate::smil::attr(cx, node, e, "transform").filter(|t| Some(&**t) != e.attr("transform")) {
        return moved.then(&transform(&t));
    }
    // What the attribute says is part of the style.
    if st.fx.moves() {
        // Lengths and the origin are measured in the viewport, or in the shape's own box.
        let r = if st.svg_own.fill_box { bounds_of(cx, node, parent, copied).unwrap_or((0.0, 0.0, 0.0, 0.0)) } else { (0.0, 0.0, cx.view.0, cx.view.1) };
        let k = st.fx.matrix(r.2, r.3);
        let k = Mat { a: k[0], b: k[1], c: k[2], d: k[3], e: k[4], f: k[5] };
        return moved.then(&Mat::shift(r.0, r.1)).then(&k).then(&Mat::shift(-r.0, -r.1));
    }
    moved
}

/// Do the conditions an element sets (`systemLanguage` and the like) hold?
fn wanted(e: &Element) -> bool {
    if let Some(langs) = e.attr("systemLanguage") {
        if !langs.split(',').map(|l| l.trim().to_ascii_lowercase()).any(|l| l == "en" || l.starts_with("en-")) {
            return false;
        }
    }
    if e.attr("requiredFeatures").is_some_and(|f| f.trim().is_empty()) {
        return false;
    }
    match e.attr("requiredExtensions") {
        Some(x) => x.split_ascii_whitespace().all(|x| x == "http://www.w3.org/1999/xhtml"),
        None => true,
    }
}

// ───────────────────────────── gradients and patterns ─────────────────────────────

/// The gradient or pattern with this id, for a shape with these bounds drawn by `m`.
/// `None`: there is none such. `Some(None)`: there is, and it paints nothing.
fn server(cx: &mut Cx, id: &str, area: Rect, m: Mat, depth: usize) -> Option<Option<Source>> {
    let dom = cx.dom;
    // It may leave some of itself to another it refers to.
    let mut chain = Vec::new();
    let mut at = cx.by_id(id);
    while let Some(n) = at.filter(|n| !chain.contains(n) && chain.len() < 8) {
        chain.push(n);
        at = local(href(dom.element(n)?)).and_then(|id| cx.by_id(id));
    }
    let first = dom.element(*chain.first()?).filter(|e| is_svg(e))?;
    let of = |name: &str| chain.iter().find_map(|&n| dom.element(n)?.attr(name));
    let own_box = Mat::shift(area.0, area.1).then(&Mat::stretch(area.2, area.3));
    let (st, copied) = standing(cx, chain[0]);
    let em = st.font_size;
    if first.tag == "pattern" {
        let boxed = of("patternUnits") != Some("userSpaceOnUse");
        let (whole, unit) = if boxed { ((1.0, 1.0), own_box) } else { (cx.view, Mat::ID) };
        let len = |name: &str, whole: f32| length(of(name), whole, em).unwrap_or(0.0);
        let (x, y, w, h) = (len("x", whole.0), len("y", whole.1), len("width", whole.0), len("height", whole.1));
        // The tile in the shape's own units.
        let ((x, y), (w, h)) = (unit.apply((x, y)), if boxed { (w * area.2, h * area.3) } else { (w, h) });
        if !(w > 0.0 && h > 0.0) || cx.nest > 6 {
            return Some(None);
        }
        let place = m.then(&of("patternTransform").map_or(Mat::ID, transform));
        let k = place.scale();
        let (pw, ph) = ((w * k).ceil().clamp(1.0, 2048.0), (h * k).ceil().clamp(1.0, 2048.0));
        let Some(&holder) = chain.iter().find(|&&n| dom.nodes[n].children.iter().any(|&c| dom.element(c).is_some())) else { return Some(None) };
        let mut inner = Mat::stretch(pw / w, ph / h);
        let boxed_view = chain.iter().filter_map(|&n| dom.element(n)).find(|e| view_box(e).is_some());
        if let Some(e) = boxed_view {
            inner = inner.then(&view_matrix(e, w, h));
        } else if of("patternContentUnits") == Some("objectBoundingBox") {
            inner = inner.then(&Mat::stretch(area.2, area.3));
        }
        let (hst, hcopied) = if holder == chain[0] { (st, copied) } else { standing(cx, holder) };
        let (tile, _) = cx.aside((pw as usize, ph as usize), Mode::Draw, |cx| {
            for &c in &dom.nodes[holder].children {
                walk(cx, c, inner, &hst, hcopied, depth + 1);
            }
        });
        let img = Rc::new(Image::new(pw as u32, ph as u32, tile.px));
        let m = place.then(&Mat::shift(x, y)).then(&Mat::stretch(w / pw, h / ph));
        return Some(Tile::new(img, m, (true, true), true).map(Source::Tile));
    }
    if !first.tag.ends_with("Gradient") {
        return None;
    }
    let mut stops: Vec<(f32, Color)> = Vec::new();
    let Some(&holder) = chain.iter().find(|&&n| dom.nodes[n].children.iter().any(|&c| dom.tag(c) == "stop")) else { return Some(None) };
    let (hst, hcopied) = if holder == chain[0] { (st.clone(), copied) } else { standing(cx, holder) };
    for &c in &dom.nodes[holder].children {
        let Some(e) = dom.element(c).filter(|e| e.tag == "stop") else { continue };
        let Some(s) = style(cx, c, &hst, hcopied) else { continue };
        let at = crate::smil::attr(cx, c, e, "offset").and_then(|o| length(Some(&o), 1.0, em)).unwrap_or(0.0).clamp(0.0, 1.0);
        let color = s.svg_own.stop_color;
        let color = Color { a: (color.a as f32 * s.svg_own.stop_opacity).round().clamp(0.0, 255.0) as u8, ..color };
        stops.push((at.max(stops.last().map_or(0.0, |s| s.0)), color));
    }
    let boxed = of("gradientUnits") != Some("userSpaceOnUse");
    let (whole, unit) = if boxed { ((1.0, 1.0), own_box) } else { (cx.view, Mat::ID) };
    if boxed && (area.2 == 0.0 || area.3 == 0.0) {
        return Some(None);
    }
    let len = |name: &str, whole: f32, or: f32| length(of(name), whole, em).unwrap_or(or * whole);
    let along = if first.tag.starts_with("linear") {
        Along::Line((len("x1", whole.0, 0.0), len("y1", whole.1, 0.0)), (len("x2", whole.0, 1.0), len("y2", whole.1, 0.0)))
    } else {
        let mean = diagonal(whole);
        let (c, r) = ((len("cx", whole.0, 0.5), len("cy", whole.1, 0.5)), len("r", mean, 0.5));
        let mut f = (length(of("fx"), whole.0, em).unwrap_or(c.0), length(of("fy"), whole.1, em).unwrap_or(c.1));
        // The focus stays inside the circle.
        let d = crate::vector::dist(f, c);
        if d > r * 0.999 {
            f = (c.0 + (f.0 - c.0) * r * 0.999 / d, c.1 + (f.1 - c.1) * r * 0.999 / d);
        }
        Along::Circles(f, length(of("fr"), mean, em).unwrap_or(0.0), c, r)
    };
    let Some(last) = stops.last().map(|s| s.1) else { return Some(None) };
    let nothing = match along {
        Along::Line(a, b) => a == b,
        Along::Circles(.., r) => r <= 0.0,
        Along::Turn(..) => false,
    };
    if nothing || stops.len() == 1 {
        return Some(Some(Source::Color(last)));
    }
    let spread = match of("spreadMethod") {
        Some("repeat") => Spread::Repeat,
        Some("reflect") => Spread::Reflect,
        _ => Spread::Pad,
    };
    let Some(back) = m.then(&unit).then(&of("gradientTransform").map_or(Mat::ID, transform)).inverse() else { return Some(None) };
    Some(Some(Source::Ramp(Ramp { along, stops, spread, back })))
}

/// What a shape is filled or stroked with.
fn source(cx: &mut Cx, st: &Style, of_stroke: bool, area: Rect, m: Mat, depth: usize) -> Option<Source> {
    let (color, id) = if of_stroke { (st.stroke, &st.servers[1]) } else { (st.fill, &st.servers[0]) };
    if let Some(id) = id {
        if let Some(i) = crate::svgcss::CONTEXT.iter().position(|c| *c == &**id) {
            return cx.context[i].clone();
        }
        if let Some(found) = server(cx, id, area, m, depth) {
            return found;
        }
    }
    (color.a > 0).then_some(Source::Color(color))
}

// ───────────────────────────── clip paths and masks ─────────────────────────────

/// The box of the element being clipped or masked, asked for only when units are of it.
type Area<'f> = &'f mut dyn FnMut(&mut Cx) -> Option<Rect>;

/// How much of each pixel a clip path lets through, for an element drawn by `m`.
fn clip_cover(cx: &mut Cx, clip: NodeId, m: Mat, area: Area, depth: usize) -> Vec<u8> {
    let dom = cx.dom;
    let none = vec![0u8; cx.out.w * cx.out.h];
    let Some(e) = dom.element(clip) else { return none };
    if cx.nest > 6 {
        return none;
    }
    let (st, copied) = standing(cx, clip);
    let mut cm = m;
    if e.attr("clipPathUnits") == Some("objectBoundingBox") {
        let Some(b) = area(cx) else { return none };
        cm = cm.then(&Mat::shift(b.0, b.1)).then(&Mat::stretch(b.2, b.3));
    }
    if let Some(t) = e.attr("transform") {
        cm = cm.then(&transform(t));
    }
    let size = (cx.out.w, cx.out.h);
    let (got, _) = cx.aside(size, Mode::Clip, |cx| {
        for &c in &dom.nodes[clip].children {
            walk(cx, c, cm, &st, copied, depth + 1);
        }
    });
    let mut cov: Vec<u8> = got.px.chunks_exact(4).map(|p| p[3]).collect();
    // A clip path may be clipped itself.
    if let Some(next) = st.svg_own.clip_path.clone().and_then(|id| cx.resource(&id, "clipPath")).filter(|&n| n != clip) {
        cx.nest += 1;
        let more = clip_cover(cx, next, m, area, depth + 1);
        cx.nest -= 1;
        cov.iter_mut().zip(&more).for_each(|(a, &b)| *a = (*a as u32 * b as u32 / 255) as u8);
    }
    cov
}

/// How much of each pixel a mask lets through.
fn mask_cover(cx: &mut Cx, mask: NodeId, m: Mat, area: Area, depth: usize) -> Vec<u8> {
    let dom = cx.dom;
    let none = vec![0u8; cx.out.w * cx.out.h];
    let Some(e) = dom.element(mask) else { return none };
    if cx.nest > 6 {
        return none;
    }
    let (st, copied) = standing(cx, mask);
    let em = st.font_size;
    let boxed = e.attr("maskUnits") != Some("userSpaceOnUse");
    let content_boxed = e.attr("maskContentUnits") == Some("objectBoundingBox");
    let b = if boxed || content_boxed { area(cx) } else { None };
    // Where the mask is: a tenth more than the box all round, unless it says.
    let region = if boxed {
        let Some(b) = b else { return none };
        let part = |name: &str, or: f32| length(e.attr(name), 1.0, em).unwrap_or(or);
        (b.0 + part("x", -0.1) * b.2, b.1 + part("y", -0.1) * b.3, part("width", 1.2) * b.2, part("height", 1.2) * b.3)
    } else {
        let (vw, vh) = cx.view;
        let part = |name: &str, whole: f32, or: f32| length(e.attr(name), whole, em).unwrap_or(or * whole);
        (part("x", vw, -0.1), part("y", vh, -0.1), part("width", vw, 1.2), part("height", vh, 1.2))
    };
    let inner = if content_boxed {
        let Some(b) = b else { return none };
        m.then(&Mat::shift(b.0, b.1)).then(&Mat::stretch(b.2, b.3))
    } else {
        m
    };
    let within = covered(cx, &[rect_poly(region, &m)], false);
    let size = (cx.out.w, cx.out.h);
    let (got, _) = cx.aside(size, Mode::Draw, |cx| {
        cx.clip = Some(Rc::new(within));
        for &c in &dom.nodes[mask].children {
            walk(cx, c, inner, &st, copied, depth + 1);
        }
    });
    let alpha = st.svg_own.mask_alpha;
    got.px
        .chunks_exact(4)
        .map(|p| if alpha { p[3] } else { ((p[0] as u32 * 54 + p[1] as u32 * 183 + p[2] as u32 * 19) / 256 * p[3] as u32 / 255) as u8 })
        .collect()
}

// ───────────────────────────── the walk ─────────────────────────────

fn drawn_tag(tag: &str) -> bool {
    matches!(tag, "g" | "a" | "switch" | "svg" | "use" | "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon" | "text" | "image" | "foreignObject")
}

fn is_shape(tag: &str) -> bool {
    matches!(tag, "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon")
}

/// Draw an element and what is in it. `parent` is the style of what it is drawn under; `copied`
/// says its own style has to be worked out again from that.
pub(crate) fn walk(cx: &mut Cx, node: NodeId, m: Mat, parent: &Rc<Style>, copied: bool, depth: usize) {
    if depth > 40 {
        return;
    }
    if cx.nest > 0 || !cx.using.is_empty() {
        if cx.copies == 0 {
            return;
        }
        cx.copies -= 1;
    }
    let dom = cx.dom;
    let Some(e) = dom.element(node).filter(|e| is_svg(e)) else { return };
    let tag = e.tag.as_str();
    if !drawn_tag(tag) || (cx.mode == Mode::Clip && !(is_shape(tag) || matches!(tag, "text" | "use"))) {
        return;
    }
    // A script asking after one element: only what holds it is gone into.
    let probe = cx.probe;
    if probe.is_some_and(|p| p != node && !dom.holds(node, Some(p))) {
        return;
    }
    let Some(mut st) = style(cx, node, parent, copied) else { return };
    // What an animation element makes of its style just now; what is inside inherits from that.
    let mut copied = copied;
    if let Some(moved) = crate::smil::styled(cx, node, e, parent) {
        (st, copied) = (moved, true);
    }
    if st.display == Display::None || !wanted(e) {
        return;
    }
    let m = m.then(&own_matrix(cx, node, e, &st, parent, copied));
    if probe == Some(node) {
        cx.probed = Some(Probed { m, port: cx.port, parent: parent.clone(), view: cx.view });
        if tag != "svg" {
            return;
        }
    }
    if cx.mode == Mode::Bounds {
        return draw_element(cx, node, m, 1.0, &st, copied, depth);
    }
    cx.zoom = m.scale();
    let drawing = cx.mode == Mode::Draw;
    let opacity = if drawing { st.opacity.clamp(0.0, 1.0) } else { 1.0 };
    if drawing && opacity <= 0.003 {
        return;
    }
    let outer = cx.clip.clone();
    let mut area = |cx: &mut Cx| bounds_of(cx, node, parent, copied);
    if let Some(c) = st.svg_own.clip_path.clone().and_then(|id| cx.resource(&id, "clipPath")) {
        let cov = clip_cover(cx, c, m, &mut area, depth + 1);
        cx.clip = Some(meet(cx.clip.take(), cov));
    }
    if !drawing {
        draw_element(cx, node, m, 1.0, &st, copied, depth);
        cx.clip = outer;
        return;
    }
    let mask = st.mask_image.as_deref().and_then(local).map(str::to_string).and_then(|id| cx.resource(&id, "mask")).map(|k| mask_cover(cx, k, m, &mut area, depth + 1));
    let filter = crate::svgfilter::wanted(cx, &st);
    let blend = blend_op(st.fx.blend);
    let single = match tag {
        "image" => true,
        "text" => !(has_fill(&st) && has_stroke(&st)) && dom.nodes[node].children.iter().all(|&c| dom.element(c).is_none()),
        _ => is_shape(tag) && !(has_fill(&st) && has_stroke(&st)) && st.svg.markers.iter().all(|k| k.is_none()),
    };
    if mask.is_none() && filter.is_none() && blend == Op::SourceOver && (opacity >= 1.0 || single) {
        draw_element(cx, node, m, opacity, &st, copied, depth);
        cx.clip = outer;
        return;
    }
    // Drawn apart, and then put in place as a whole.
    let saved = cx.begin();
    let clip = if filter.is_some() { cx.clip.take() } else { None };
    draw_element(cx, node, m, 1.0, &st, copied, depth);
    let mut through = mask;
    if let Some(f) = filter {
        crate::svgfilter::run(cx, &f, m, &st, &mut area, depth);
        cx.clip = clip;
        // What was filtered is clipped only now.
        if let Some(c) = &cx.clip {
            through = Some(match through {
                Some(t) => t.iter().zip(c.iter()).map(|(&a, &b)| (a as u32 * b as u32 / 255) as u8).collect(),
                None => c.to_vec(),
            });
        }
    }
    cx.end(saved, opacity, through.as_deref(), blend);
    cx.clip = outer;
}

fn blend_op(b: crate::effects::Blend) -> Op {
    Op::named(&format!("{b:?}").to_lowercase().replace("colordodge", "color-dodge").replace("colorburn", "color-burn").replace("hardlight", "hard-light").replace("softlight", "soft-light")).filter(|o| *o as u8 >= Op::Multiply as u8).unwrap_or(Op::SourceOver)
}

/// A viewport: what an `<svg>` inside a drawing, a used `<symbol>` or a marker opens. Its content
/// is fitted to `size` at (x, y) and, unless it lets things overflow, cut off there.
#[allow(clippy::too_many_arguments)]
fn viewport(cx: &mut Cx, node: NodeId, m: Mat, at: Pt, size: (f32, f32), st: &Rc<Style>, copied: bool, depth: usize) {
    let dom = cx.dom;
    let Some(e) = dom.element(node) else { return };
    if !(size.0 > 0.0 && size.1 > 0.0) {
        return;
    }
    let port = std::mem::replace(&mut cx.port, m);
    let m = m.then(&Mat::shift(at.0, at.1));
    let outer = cx.clip.clone();
    if st.overflow != Overflow::Visible && cx.mode != Mode::Bounds {
        let cov = covered(cx, &[rect_poly((0.0, 0.0, size.0, size.1), &m)], false);
        cx.clip = Some(meet(cx.clip.take(), cov));
    }
    let view = std::mem::replace(&mut cx.view, view_box(e).map_or(size, |v| (v[2], v[3])));
    let inner = m.then(&view_matrix(e, size.0, size.1));
    // Asked about, it answers in the units of its content.
    if let Some(p) = cx.probed.as_mut().filter(|_| cx.probe == Some(node)) {
        (p.m, p.view) = (inner, cx.view);
    }
    for &c in &dom.nodes[node].children {
        walk(cx, c, inner, st, copied, depth + 1);
    }
    cx.view = view;
    cx.port = port;
    cx.clip = outer;
}

/// The width and height an element asks for, by its style or else its attributes.
fn asked(cx: &Cx, e: &Element, st: &Style) -> (Option<f32>, Option<f32>) {
    let (vw, vh) = cx.view;
    let one = |s: Size, name: &str, whole: f32| match s {
        Size::Auto => length(e.attr(name), whole, st.font_size),
        s => s.resolve(whole),
    };
    (one(st.width, "width", vw), one(st.height, "height", vh))
}

/// The lines of a basic shape or a path, in its own units, with its steps if it is a path.
pub(crate) fn outline(cx: &mut Cx, node: NodeId, e: &Element, st: &Style, scale: f32) -> (Contours, Option<Vec<Seg>>) {
    let (vw, vh) = cx.view;
    let em = st.font_size;
    let geom = &st.svg_own.geom;
    let attr = |cx: &mut Cx, name: &str| crate::smil::attr(cx, node, e, name);
    let _ = node;
    let len = |cx: &mut Cx, name: &str, whole: f32| {
        let i = ["cx", "cy", "r", "rx", "ry", "x", "y"].iter().position(|n| *n == name);
        match i.and_then(|i| geom[i]) {
            Some(Size::Auto) | None => attr(cx, name).and_then(|v| length(Some(&v), whole, em)),
            Some(s) => s.resolve(whole),
        }
    };
    let mut contours: Contours = Vec::new();
    match e.tag.as_str() {
        "path" => {
            let segs = match &st.svg_own.path {
                Some(d) => segments(d),
                None => segments(&attr(cx, "d").unwrap_or_default()),
            };
            return (flatten(&segs, scale), Some(segs));
        }
        "rect" => {
            let (x, y) = (len(cx, "x", vw).unwrap_or(0.0), len(cx, "y", vh).unwrap_or(0.0));
            let (w, h) = match st.width.resolve(vw).zip(st.height.resolve(vh)) {
                Some(wh) => wh,
                None => (st.width.resolve(vw).or_else(|| len(cx, "width", vw)).unwrap_or(0.0), st.height.resolve(vh).or_else(|| len(cx, "height", vh)).unwrap_or(0.0)),
            };
            if w > 0.0 && h > 0.0 {
                let (rx, ry) = (len(cx, "rx", vw).filter(|v| *v >= 0.0), len(cx, "ry", vh).filter(|v| *v >= 0.0));
                let (rx, ry) = (rx.or(ry).unwrap_or(0.0).min(w / 2.0), ry.or(rx).unwrap_or(0.0).min(h / 2.0));
                if rx > 0.0 && ry > 0.0 {
                    let segs = [
                        Seg::Move((x + rx, y)),
                        Seg::Line((x + w - rx, y)),
                        Seg::Arc(rx, ry, 0.0, false, true, (x + w, y + ry)),
                        Seg::Line((x + w, y + h - ry)),
                        Seg::Arc(rx, ry, 0.0, false, true, (x + w - rx, y + h)),
                        Seg::Line((x + rx, y + h)),
                        Seg::Arc(rx, ry, 0.0, false, true, (x, y + h - ry)),
                        Seg::Line((x, y + ry)),
                        Seg::Arc(rx, ry, 0.0, false, true, (x + rx, y)),
                        Seg::Close,
                    ];
                    contours = flatten(&segs, scale);
                } else {
                    contours.push((vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h), (x, y)], true));
                }
            }
        }
        "circle" => {
            let r = len(cx, "r", diagonal((vw, vh))).unwrap_or(0.0);
            if r > 0.0 {
                contours.push((ellipse(len(cx, "cx", vw).unwrap_or(0.0), len(cx, "cy", vh).unwrap_or(0.0), r, r, scale), true));
            }
        }
        "ellipse" => {
            let (rx, ry) = (len(cx, "rx", vw), len(cx, "ry", vh));
            let (rx, ry) = (rx.or(ry).unwrap_or(0.0), ry.or(rx).unwrap_or(0.0));
            if rx > 0.0 && ry > 0.0 {
                contours.push((ellipse(len(cx, "cx", vw).unwrap_or(0.0), len(cx, "cy", vh).unwrap_or(0.0), rx, ry, scale), true));
            }
        }
        "line" => {
            let p = |cx: &mut Cx, name: &str, whole: f32| attr(cx, name).and_then(|v| length(Some(&v), whole, em)).unwrap_or(0.0);
            let (a, b) = ((p(cx, "x1", vw), p(cx, "y1", vh)), (p(cx, "x2", vw), p(cx, "y2", vh)));
            return (vec![(vec![a, b], false)], Some(vec![Seg::Move(a), Seg::Line(b)]));
        }
        "polyline" | "polygon" => {
            let v = numbers(&attr(cx, "points").unwrap_or_default());
            let mut pts: Vec<Pt> = v.chunks_exact(2).map(|c| (c[0], c[1])).collect();
            if pts.len() > 1 {
                let closed = e.tag == "polygon";
                let mut segs: Vec<Seg> = pts.iter().enumerate().map(|(i, &p)| if i == 0 { Seg::Move(p) } else { Seg::Line(p) }).collect();
                if closed {
                    pts.push(pts[0]);
                    segs.push(Seg::Close);
                }
                return (vec![(pts, closed)], Some(segs));
            }
        }
        _ => {}
    }
    (contours, None)
}

#[allow(clippy::too_many_arguments)]
fn draw_element(cx: &mut Cx, node: NodeId, m: Mat, alpha: f32, st: &Rc<Style>, copied: bool, depth: usize) {
    let dom = cx.dom;
    let Some(e) = dom.element(node) else { return };
    let tag = e.tag.as_str();
    let (vw, vh) = cx.view;
    let em = st.font_size;
    let len = |name: &str, whole: f32| length(e.attr(name), whole, em).unwrap_or(0.0);
    let scale = m.scale();
    match tag {
        "g" | "a" => {
            for &c in &dom.nodes[node].children {
                walk(cx, c, m, st, copied, depth + 1);
            }
        }
        "switch" => {
            // The first child whose conditions hold, and no other.
            let first = dom.nodes[node].children.iter().copied().find(|&c| dom.element(c).is_some_and(|ce| is_svg(ce) && drawn_tag(&ce.tag) && wanted(ce)));
            if let Some(c) = first {
                walk(cx, c, m, st, copied, depth + 1);
            }
        }
        "svg" => {
            let (w, h) = asked(cx, e, st);
            viewport(cx, node, m, (len("x", vw), len("y", vh)), (w.unwrap_or(vw), h.unwrap_or(vh)), st, copied, depth);
        }
        "use" => {
            let Some(target) = local(href(e)).map(str::to_string).and_then(|id| cx.by_id(&id)) else { return };
            // Nothing may be used inside itself.
            if cx.using.contains(&node) || dom.holds(target, Some(node)) || cx.using.len() > 20 {
                return;
            }
            let Some(te) = dom.element(target).filter(|te| is_svg(te)) else { return };
            let m = m.then(&Mat::shift(len("x", vw), len("y", vh)));
            cx.using.push(node);
            // The copy is a child of the use element: it inherits from there, not from where it is defined.
            if te.tag == "symbol" || te.tag == "svg" {
                if let Some(ts) = style(cx, target, st, true).filter(|s| s.display != Display::None || te.tag == "symbol") {
                    // Without a size of its own, a symbol fills the drawing.
                    let own = if te.tag == "svg" { asked(cx, te, &ts) } else { (None, None) };
                    let w = length(e.attr("width"), vw, em).or(own.0).unwrap_or(vw);
                    let h = length(e.attr("height"), vh, em).or(own.1).unwrap_or(vh);
                    let at = if te.tag == "svg" { (length(te.attr("x"), vw, em).unwrap_or(0.0), length(te.attr("y"), vh, em).unwrap_or(0.0)) } else { (0.0, 0.0) };
                    viewport(cx, target, m, at, (w, h), &ts, true, depth + 1);
                }
            } else {
                walk(cx, target, m, st, true, depth + 1);
            }
            cx.using.pop();
        }
        "text" => {
            let laid = crate::svgtext::layout(cx, node, st, copied, if cx.mode == Mode::Bounds { cx.zoom } else { scale });
            let area = laid.bounds();
            for r in &laid.runs {
                match cx.mode {
                    Mode::Hit | Mode::Bounds => draw_shape(cx, r.node, &r.cells, None, m, 1.0, &r.style, false, area, depth),
                    // The outlines of letters are filled by the plain rule, whatever shapes are.
                    _ if r.style.fill_evenodd => draw_shape(cx, r.node, &r.contours, None, m, alpha * r.alpha, &Style { fill_evenodd: false, ..(*r.style).clone() }, false, area, depth),
                    _ => draw_shape(cx, r.node, &r.contours, None, m, alpha * r.alpha, &r.style, false, area, depth),
                }
                for (p, to) in &r.pics {
                    if !matches!(cx.mode, Mode::Draw | Mode::Clip) || r.style.visibility != Visibility::Visible {
                        break;
                    }
                    let Some((img, own)) = cx.fonts.pic(p, scale, r.style.color) else { continue };
                    let (w, h) = (img.w as f32, img.h as f32);
                    let at = m.then(to).then(&own);
                    if let Some(t) = Tile::new(img, at, (false, false), true) {
                        let whole = [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)].map(|p| at.apply(p)).to_vec();
                        cx.paint(&[whole], false, &Source::Tile(t), alpha * r.alpha * r.style.svg.fill_opacity);
                    }
                }
            }
        }
        "image" => draw_image(cx, node, e, m, alpha, st),
        "foreignObject" => {
            let (w, h) = asked(cx, e, st);
            let r = (len("x", vw), len("y", vh), w.unwrap_or(0.0), h.unwrap_or(0.0));
            if r.2 > 0.0 && r.3 > 0.0 {
                match cx.mode {
                    Mode::Draw => crate::svgdom::foreign(cx, node, r, m, alpha, st),
                    Mode::Clip => {}
                    _ => draw_shape(cx, node, &vec![(vec![(r.0, r.1), (r.0 + r.2, r.1), (r.0 + r.2, r.1 + r.3), (r.0, r.1 + r.3), (r.0, r.1)], true)], None, m, 1.0, &Style { fill: Color::BLACK, ..(**st).clone() }, false, None, depth),
                }
            }
        }
        _ => {
            let (contours, segs) = outline(cx, node, e, st, scale);
            if !contours.is_empty() {
                let marked = cx.mode == Mode::Draw && st.svg.markers.iter().any(|k| k.is_some());
                let marks = segs.filter(|_| marked).map(|s| corners(&s));
                draw_shape(cx, node, &contours, marks.as_deref(), m, alpha, st, tag == "line", None, depth);
            }
        }
    }
}

fn draw_image(cx: &mut Cx, node: NodeId, e: &Element, m: Mat, alpha: f32, st: &Rc<Style>) {
    let (vw, vh) = cx.view;
    let em = st.font_size;
    let (x, y) = (length(e.attr("x"), vw, em).unwrap_or(0.0), length(e.attr("y"), vh, em).unwrap_or(0.0));
    let (w, h) = asked(cx, e, st);
    if cx.mode != Mode::Draw {
        // What is not painted is still there to be touched and measured, as its rectangle.
        if let (Some(w), Some(h), true) = (w, h, cx.mode != Mode::Clip) {
            let r = vec![(vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h), (x, y)], true)];
            draw_shape(cx, node, &r, None, m, 1.0, &Style { fill: Color::BLACK, ..(**st).clone() }, false, None, 0);
        }
        return;
    }
    if st.visibility != Visibility::Visible {
        return;
    }
    // Pictures inside the drawing itself, or ones the page has fetched for it.
    let src = href(e).trim();
    let img = if src.starts_with("data:") {
        url::Url::parse(src).ok().and_then(|u| crate::net::Net::default().fetch(&u).ok()).and_then(|r| crate::page::decode_image(&r.bytes)).map(Rc::new)
    } else {
        cx.pictures.and_then(|p| p.get(&node).cloned())
    };
    let Some(img) = img else { return };
    let (iw, ih) = img.natural();
    if !(iw > 0.0 && ih > 0.0) {
        return;
    }
    let (w, h) = match (w, h) {
        (Some(w), Some(h)) => (w, h),
        (Some(w), None) => (w, w * ih / iw),
        (None, Some(h)) => (h * iw / ih, h),
        (None, None) => (iw, ih),
    };
    let fit = fitted(e.attr("preserveAspectRatio").unwrap_or(""), (0.0, 0.0, iw, ih), w, h);
    // From the picture's own pixels to the surface.
    let at = m.then(&Mat::shift(x, y)).then(&fit).then(&Mat::stretch(iw / img.w as f32, ih / img.h as f32));
    if let Some(t) = Tile::new(img.clone(), at, (false, false), true) {
        let whole = [(0.0, 0.0), (img.w as f32, 0.0), (img.w as f32, img.h as f32), (0.0, img.h as f32)].map(|p| at.apply(p)).to_vec();
        // What does not fit in its place is left out.
        let outer = cx.clip.clone();
        if fit.a * iw > w + 0.01 || fit.d * ih > h + 0.01 {
            let cov = covered(cx, &[rect_poly((x, y, w, h), &m)], false);
            cx.clip = Some(meet(cx.clip.take(), cov));
        }
        cx.paint(&[whole], false, &Source::Tile(t), alpha);
        cx.clip = outer;
    }
}

/// The pen a style strokes with.
pub(crate) fn pen(cx: &Cx, st: &Style) -> Pen {
    let whole = diagonal(cx.view);
    let dash: Vec<f32> = st.svg.dash.iter().map(|d| d.resolve(whole).unwrap_or(0.0).max(0.0)).collect();
    Pen {
        width: st.stroke_width,
        cap: st.svg.cap,
        join: st.svg.join,
        miter: st.svg.miter,
        dash: if dash.iter().sum::<f32>() > 0.0 { dash } else { Vec::new() },
        dash_offset: st.svg.dash_offset.resolve(whole).unwrap_or(0.0),
    }
}

/// The smallest rectangle around some lines.
pub(crate) fn bounds(contours: &[(Vec<Pt>, bool)]) -> Rect {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in contours.iter().flat_map(|c| &c.0) {
        (x0, y0, x1, y1) = (x0.min(p.0), y0.min(p.1), x1.max(p.0), y1.max(p.1));
    }
    if x1 < x0 { (0.0, 0.0, 0.0, 0.0) } else { (x0, y0, x1 - x0, y1 - y0) }
}

/// Fill and stroke lines given in the shape's own units. `marks` are the corners of a path that
/// may carry markers; `area` is the box gradients are measured in, if not the lines' own.
#[allow(clippy::too_many_arguments)]
fn draw_shape(cx: &mut Cx, node: NodeId, contours: &Contours, marks: Option<&[Corner]>, m: Mat, alpha: f32, st: &Style, line: bool, area: Option<Rect>, depth: usize) {
    let map = |polys: Vec<Vec<Pt>>| -> Vec<Vec<Pt>> { polys.into_iter().map(|c| c.into_iter().map(|p| m.apply(p)).collect()).collect() };
    let filled = || map(contours.iter().map(|c| c.0.clone()).collect());
    let seen = st.visibility == Visibility::Visible;
    match cx.mode {
        Mode::Bounds => {
            let b = bounds(contours);
            if !contours.is_empty() {
                let pts = rect_poly(b, &m);
                let mut r = cx.bounds.unwrap_or([f32::MAX, f32::MAX, f32::MIN, f32::MIN]);
                for p in pts {
                    r = [r[0].min(p.0), r[1].min(p.1), r[2].max(p.0), r[3].max(p.1)];
                }
                cx.bounds = Some(r);
            }
            return;
        }
        Mode::Clip => {
            if seen {
                cx.paint(&filled(), st.svg.clip_evenodd, &Source::Color(Color::BLACK), 1.0);
            }
            return;
        }
        Mode::Hit => {
            if !st.pointer_events || !(seen || st.svg.touch_hidden) {
                return;
            }
            let touch = st.svg.touch;
            let inside = !line && match touch {
                Touch::Painted => has_fill(st),
                Touch::Fill | Touch::All => true,
                Touch::Stroke => false,
            };
            let edge = st.stroke_width > 0.0 && match touch {
                Touch::Painted => has_stroke(st),
                Touch::Stroke | Touch::All => true,
                Touch::Fill => false,
            };
            let at = |cx: &Cx, polys: &[Vec<Pt>], evenodd: bool| cover(polys, 1, 1, evenodd).is_some_and(|k| k.cov[0] >= 128) && cx.clip.as_ref().is_none_or(|c| c[0] >= 128);
            if (inside && at(cx, &filled(), st.fill_evenodd)) || (edge && at(cx, &map(stroke(contours, &pen(cx, st), m.scale())), false)) {
                cx.hit = Some(cx.using.first().copied().unwrap_or(node));
            }
            return;
        }
        Mode::Draw => {}
    }
    if !seen {
        return;
    }
    let area = area.unwrap_or_else(|| bounds(contours));
    for part in st.svg.order {
        match part {
            0 if !line => {
                if let Some(src) = source(cx, st, false, area, m, depth) {
                    cx.paint(&filled(), st.fill_evenodd, &src, alpha * st.svg.fill_opacity);
                }
            }
            1 if st.stroke_width > 0.0 => {
                let Some(src) = source(cx, st, true, area, m, depth) else { continue };
                let pen = pen(cx, st);
                if st.svg_own.non_scaling {
                    // The pen is as wide on the screen as it says, whatever the shape is scaled by.
                    let there: Contours = contours.iter().map(|(c, z)| (c.iter().map(|p| m.apply(*p)).collect(), *z)).collect();
                    let k = cx.density;
                    let pen = Pen { width: pen.width * k, dash: pen.dash.iter().map(|d| d * k).collect(), dash_offset: pen.dash_offset * k, ..pen };
                    cx.paint(&stroke(&there, &pen, 1.0), false, &src, alpha * st.svg.stroke_opacity);
                    continue;
                }
                // Hairlines are drawn a little wider and fainter instead of vanishing.
                let k = m.scale();
                let thin = (pen.width * k / 0.35).min(1.0);
                let pen = Pen { width: pen.width / thin.max(1e-3), ..pen };
                cx.paint(&map(stroke(contours, &pen, k)), false, &src, alpha * st.svg.stroke_opacity * thin);
            }
            2 => {
                if let Some(marks) = marks {
                    let paints = [source(cx, st, false, area, m, depth), source(cx, st, true, area, m, depth)];
                    let outer = std::mem::replace(&mut cx.context, paints);
                    draw_markers(cx, marks, m, st, depth);
                    cx.context = outer;
                }
            }
            _ => {}
        }
    }
}

/// The markers a line carries at its corners.
fn draw_markers(cx: &mut Cx, marks: &[Corner], m: Mat, st: &Style, depth: usize) {
    let dom = cx.dom;
    if marks.is_empty() || cx.nest > 6 {
        return;
    }
    for (which, id) in st.svg.markers.iter().enumerate() {
        let Some(marker) = id.clone().and_then(|id| cx.resource(&id, "marker")) else { continue };
        let Some(e) = dom.element(marker) else { continue };
        let (mst, copied) = standing(cx, marker);
        let em = mst.font_size;
        let len = |name: &str, or: f32| length(e.attr(name), 1.0, em).unwrap_or(or);
        let (mw, mh) = (len("markerWidth", 3.0), len("markerHeight", 3.0));
        if !(mw > 0.0 && mh > 0.0) {
            continue;
        }
        let by_stroke = e.attr("markerUnits") != Some("userSpaceOnUse");
        let k = if by_stroke { st.stroke_width } else { 1.0 };
        let fit = view_matrix(e, mw, mh);
        // The point of the marker that is put on the corner, in the marker's own units and then in the viewport's.
        let boxed = view_box(e);
        let side = |name: &str, keys: [&str; 3], lo: f32, size: f32| match e.attr(name).map(str::trim) {
            Some(v) if v == keys[0] => lo,
            Some(v) if v == keys[1] => lo + size / 2.0,
            Some(v) if v == keys[2] => lo + size,
            v => length(v, size, em).unwrap_or(0.0),
        };
        let (bx, by, bw, bh) = boxed.map_or((0.0, 0.0, mw, mh), |v| (v[0], v[1], v[2], v[3]));
        let pin = fit.apply((side("refX", ["left", "center", "right"], bx, bw), side("refY", ["top", "center", "bottom"], by, bh)));
        let orient = e.attr("orient").map(str::trim).unwrap_or("0");
        let last = marks.len() - 1;
        for (i, c) in marks.iter().enumerate() {
            let here = match which {
                0 => i == 0,
                1 => i != 0 && i != last,
                _ => i == last,
            };
            if !here {
                continue;
            }
            let angle = match orient {
                "auto" => c.angle(),
                "auto-start-reverse" => c.angle() + if which == 0 { std::f32::consts::PI } else { 0.0 },
                a => numbers(a).first().copied().unwrap_or(0.0).to_radians(),
            };
            let at = m.then(&Mat::shift(c.at.0, c.at.1)).then(&rotation(angle)).then(&Mat::stretch(k, k)).then(&Mat::shift(-pin.0, -pin.1));
            let outer = cx.clip.clone();
            if mst.overflow != Overflow::Visible {
                let cov = covered(cx, &[rect_poly((0.0, 0.0, mw, mh), &at)], false);
                cx.clip = Some(meet(cx.clip.take(), cov));
            }
            let view = std::mem::replace(&mut cx.view, boxed.map_or((mw, mh), |v| (v[2], v[3])));
            let inner = at.then(&fit);
            cx.nest += 1;
            for &child in &dom.nodes[marker].children {
                walk(cx, child, inner, &mst, copied, depth + 1);
            }
            cx.nest -= 1;
            cx.view = view;
            cx.clip = outer;
        }
    }
}

// ───────────────────────────── viewports and sizes ─────────────────────────────

/// The view box of an `<svg>`, `<symbol>`, `<marker>` or `<pattern>`, if it has a usable one.
pub(crate) fn view_box(e: &Element) -> Option<[f32; 4]> {
    let v = numbers(e.attr("viewBox").or(e.attr("viewbox"))?);
    (v.len() == 4 && v[2] > 0.0 && v[3] > 0.0).then(|| [v[0], v[1], v[2], v[3]])
}

/// Maps a box onto a `w` by `h` area, as a `preserveAspectRatio` value says.
pub(crate) fn fitted(par: &str, b: Rect, w: f32, h: f32) -> Mat {
    let par = if par.trim().is_empty() { "xMidYMid meet" } else { par.trim() };
    let (mut sx, mut sy) = (w / b.2, h / b.3);
    if !par.starts_with("none") {
        let s = if par.contains("slice") { sx.max(sy) } else { sx.min(sy) };
        sx = s;
        sy = s;
    }
    let ax = if par.contains("xMin") { 0.0 } else if par.contains("xMax") { 1.0 } else { 0.5 };
    let ay = if par.contains("YMin") { 0.0 } else if par.contains("YMax") { 1.0 } else { 0.5 };
    Mat { a: sx, b: 0.0, c: 0.0, d: sy, e: (w - b.2 * sx) * ax - b.0 * sx, f: (h - b.3 * sy) * ay - b.1 * sy }
}

/// Maps the element's view box onto a `w` by `h` area, as `preserveAspectRatio` says.
pub(crate) fn view_matrix(e: &Element, w: f32, h: f32) -> Mat {
    let Some([x, y, vw, vh]) = view_box(e) else { return Mat::ID };
    if w <= 0.0 || h <= 0.0 {
        return Mat { e: -x, f: -y, ..Mat::ID };
    }
    fitted(e.attr("preserveAspectRatio").or(e.attr("preserveaspectratio")).unwrap_or(""), (x, y, vw, vh), w, h)
}

/// The size of a drawing in a room of this size, which it fills where it does not say otherwise.
pub fn size_in(e: &Element, vw: f32, vh: f32) -> (f32, f32) {
    let side = |name: &str, room: f32| match e.attr(name).map(str::trim) {
        Some(v) if v.ends_with('%') => v.trim_end_matches('%').trim().parse::<f32>().map_or(room, |p| room * p / 100.0),
        Some(v) => length(Some(v), 0.0, 16.0).filter(|v| *v > 0.0).unwrap_or(room),
        None => room,
    };
    (side("width", vw), side("height", vh))
}

/// The size the element asks for in CSS pixels: its `width` and `height`, else its view box.
pub fn natural_size(e: &Element) -> (f32, f32) {
    let vb = view_box(e);
    let abs = |name: &str| e.attr(name).filter(|v| !v.trim().ends_with('%')).and_then(|v| length(Some(v), 0.0, 16.0)).filter(|v| *v > 0.0);
    match (abs("width"), abs("height"), vb) {
        (Some(w), Some(h), _) => (w, h),
        (Some(w), None, Some(v)) => (w, w * v[3] / v[2]),
        (None, Some(h), Some(v)) => (h * v[2] / v[3], h),
        (None, None, Some(v)) => (v[2], v[3]),
        (Some(w), None, None) => (w, 150.0),
        (None, Some(h), None) => (300.0, h),
        (None, None, None) => (300.0, 150.0),
    }
}

/// Has it neither a view box nor both a width and a height? It fits any box then, without a shape of its own to keep.
pub fn shapeless(e: &Element) -> bool {
    let said = |name: &str| e.attr(name).is_some_and(|v| !v.trim().ends_with('%') && length(Some(v), 0.0, 16.0).is_some());
    view_box(e).is_none() && !(said("width") && said("height"))
}

/// The box of an element's shapes in its own units, whatever strokes, clips and masks them.
pub(crate) fn bounds_of(cx: &mut Cx, node: NodeId, parent: &Rc<Style>, copied: bool) -> Option<Rect> {
    let Some(st) = style(cx, node, parent, copied) else { return None };
    let old = (std::mem::replace(&mut cx.mode, Mode::Bounds), cx.bounds.take(), cx.clip.take());
    draw_element(cx, node, Mat::ID, 1.0, &st, copied, 20);
    let got = cx.bounds.take();
    (cx.mode, cx.bounds, cx.clip) = old;
    got.map(|b| (b[0], b[1], b[2] - b[0], b[3] - b[1]))
}

/// The style of the `<svg>` element a drawing starts from, and the matrix and view it gives its content.
pub(crate) fn root(cx: &mut Cx, node: NodeId, w: f32, h: f32, density: f32) -> Option<(Rc<Style>, Mat)> {
    let e = cx.dom.element(node)?;
    let st = cx.styles.styles.get(node).cloned().flatten().unwrap_or_else(|| Rc::new(Style::initial()));
    cx.view = view_box(e).map(|v| (v[2], v[3])).unwrap_or((w, h));
    cx.density = density;
    cx.port = Mat::stretch(density, density);
    Some((st, cx.port.then(&view_matrix(e, w, h))))
}

#[allow(clippy::too_many_arguments)]
fn draw(dom: &Dom, styles: &StyleTree, fonts: &mut Fonts, node: NodeId, w: f32, h: f32, density: f32, pictures: Option<&HashMap<NodeId, Rc<Image>>>, now: Option<f64>) -> Option<Image> {
    let (pw, ph) = ((w * density).ceil().clamp(1.0, 4096.0) as usize, (h * density).ceil().clamp(1.0, 4096.0) as usize);
    let mut cx = Cx::new(dom, styles, fonts, (pw, ph), Mode::Draw);
    cx.pictures = pictures;
    cx.now = now;
    let (st, m) = root(&mut cx, node, w, h, density)?;
    for &c in &dom.nodes[node].children {
        walk(&mut cx, c, m, &st, false, 0);
    }
    let mut img = Image::new(pw as u32, ph as u32, cx.out.px);
    img.density = density;
    Some(img)
}

// ───────────────────────────── drawings kept ─────────────────────────────

thread_local! {
    static CACHE: std::cell::RefCell<HashMap<u64, Rc<Image>>> = std::cell::RefCell::new(HashMap::default());
}

/// Feeds what is written to it into a hash.
struct HashWriter<'h, H: Hasher>(&'h mut H);

impl<H: Hasher> std::fmt::Write for HashWriter<'_, H> {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.0.write(s.as_bytes());
        Ok(())
    }
}

/// What of a style a drawing depends on.
fn hash_style(st: &Style, h: &mut impl Hasher) {
    use std::fmt::Write;
    let c = |c: Color| u32::from_le_bytes([c.r, c.g, c.b, c.a]);
    (c(st.fill), c(st.stroke), c(st.color), &st.servers, st.stroke_width.to_bits(), st.fill_evenodd, st.opacity.to_bits()).hash(h);
    (st.display == Display::None, st.visibility == Visibility::Visible, st.overflow == Overflow::Visible, &st.mask_image, st.text_decoration).hash(h);
    (&st.font_family, st.font_size.to_bits(), st.font_weight, st.italic, st.letter_spacing.to_bits(), st.word_spacing.to_bits(), st.white_space as u8).hash(h);
    let _ = write!(HashWriter(h), "{:?}{:?}", st.width, st.height);
    if st.fx.moves() || st.fx.grouped() {
        let _ = write!(HashWriter(h), "{:?}", st.fx);
    }
    // These are the same for nearly every element: only what differs is gone through.
    if !Rc::ptr_eq(&st.svg, &crate::svgcss::Drawn::initial()) {
        let _ = write!(HashWriter(h), "{:?}", st.svg);
    }
    if !Rc::ptr_eq(&st.svg_own, &crate::svgcss::Own::initial()) {
        let _ = write!(HashWriter(h), "{:?}", st.svg_own);
    }
}

thread_local! {
    /// The hashes of sets of custom properties, each kept for as long as its set is.
    static VARS: std::cell::RefCell<Vec<(std::rc::Weak<crate::cssx::Vars>, u64)>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn hash_vars(vars: &Rc<crate::cssx::Vars>) -> u64 {
    if vars.is_empty() {
        return 0;
    }
    VARS.with(|c| {
        let mut c = c.borrow_mut();
        if let Some(found) = c.iter().find(|(w, _)| w.strong_count() > 0 && std::ptr::eq(w.as_ptr(), Rc::as_ptr(vars))) {
            return found.1;
        }
        // Each property by itself, so that the order they are kept in does not count.
        let mut all = 0u64;
        for (k, v) in vars.iter() {
            use std::fmt::Write;
            let mut h = std::collections::hash_map::DefaultHasher::new();
            let _ = write!(HashWriter(&mut h), "{k}{v:?}");
            all ^= h.finish();
        }
        c.retain(|(w, _)| w.strong_count() > 0);
        if c.len() > 32 {
            c.remove(0);
        }
        c.push((Rc::downgrade(vars), all));
        all
    })
}

struct Sign<'a> {
    dom: &'a Dom,
    styles: &'a StyleTree,
    pictures: Option<&'a HashMap<NodeId, Rc<Image>>>,
    h: std::collections::hash_map::DefaultHasher,
    budget: usize,
    seen: Vec<NodeId>,
    /// Does anything move by itself (the animation elements)?
    moving: bool,
}

impl Sign<'_> {
    fn node(&mut self, node: NodeId) {
        if self.budget == 0 {
            return;
        }
        self.budget -= 1;
        let dom = self.dom;
        let Some(e) = dom.element(node) else {
            if let NodeData::Text(t) = &dom.nodes[node].data {
                t.hash(&mut self.h);
            }
            return;
        };
        e.tag.hash(&mut self.h);
        e.attrs.hash(&mut self.h);
        if let Some(Some(st)) = self.styles.styles.get(node) {
            hash_style(st, &mut self.h);
        }
        if matches!(e.tag.as_str(), "animate" | "animateTransform" | "animateMotion" | "set") {
            self.moving = true;
        }
        if e.tag == "image" {
            if let Some(p) = self.pictures.and_then(|p| p.get(&node)) {
                (p.w, p.h, Rc::as_ptr(p) as usize).hash(&mut self.h);
            }
        }
        // What else it draws with may live elsewhere in the document.
        let said = self.styles.said.get(&node).cloned();
        let mut refs: Vec<&str> = local(href(e)).into_iter().collect();
        if let Some(s) = &said {
            s.stamp.hash(&mut self.h);
            refs.extend(s.refs());
        }
        for id in refs {
            if let Some(t) = find_id(dom, id) {
                if !self.seen.contains(&t) {
                    self.seen.push(t);
                    self.node(t);
                }
            }
        }
        for &c in &dom.nodes[node].children {
            self.node(c);
        }
    }
}

/// Does anything in the drawing move by itself, by an animation element?
pub fn moves(dom: &Dom, node: NodeId) -> bool {
    dom.descendants(node).into_iter().any(|n| matches!(dom.tag(n), "animate" | "animateTransform" | "animateMotion" | "set"))
}

/// Draw an `<svg>` element of a page at `w` by `h` CSS pixels. The picture is kept, and reused
/// for as long as the element, what it refers to and the styles of its shapes stay the same.
pub fn render_node(dom: &Dom, styles: &StyleTree, fonts: &mut Fonts, node: NodeId, w: f32, h: f32, pictures: &HashMap<NodeId, Rc<Image>>) -> Option<Rc<Image>> {
    if !(w > 0.0 && h > 0.0) {
        return None;
    }
    let mut sign = Sign { dom, styles, pictures: Some(pictures), h: Default::default(), budget: 20_000, seen: vec![node], moving: false };
    (w.to_bits(), h.to_bits()).hash(&mut sign.h);
    if let Some(Some(st)) = styles.styles.get(node) {
        hash_vars(&st.vars).hash(&mut sign.h);
    }
    sign.node(node);
    let now = sign.moving.then(crate::smil::now);
    if let Some(t) = now {
        // What moves is drawn afresh for every moment.
        ((t * 1000.0) as i64).hash(&mut sign.h);
    }
    let key = sign.h.finish();
    if let Some(img) = CACHE.with(|c| c.borrow().get(&key).cloned()) {
        return Some(img);
    }
    let density = if w.max(h) <= 1024.0 { 2.0 } else { 1.0 };
    let mut img = draw(dom, styles, fonts, node, w, h, density, Some(pictures), now)?;
    img.inline_svg = true;
    img.shapeless = dom.element(node).is_some_and(shapeless);
    let img = Rc::new(img);
    if now.is_none() {
        CACHE.with(|c| {
            let mut c = c.borrow_mut();
            if c.len() > 4000 {
                c.clear();
            }
            c.insert(key, img.clone());
        });
    }
    Some(img)
}

/// Draw again the drawings of a page whose boxes came out another size than they were drawn for:
/// those sized by percentages or by one side only, which only the layout can settle. Each is then
/// sharp at its size, and fitted into it as its `preserveAspectRatio` says.
pub fn fit(b: &mut crate::layout::LBox, dom: &Dom, styles: &StyleTree, fonts: &mut Fonts, pictures: &HashMap<NodeId, Rc<Image>>) {
    use crate::layout::{FragKind, Kind, Replaced};
    if let Kind::Replaced(r) = &mut b.kind {
        if let (Replaced::Image(Some(img)), Some(n)) = (r, b.node) {
            let (w, h) = img.natural();
            if img.inline_svg && ((w - b.w).abs() > 0.5 || (h - b.h).abs() > 0.5) && dom.nodes.get(n).is_some_and(|_| dom.element(n).is_some_and(|e| e.tag == "svg" && is_svg(e))) {
                if let Some(again) = render_node(dom, styles, fonts, n, b.w, b.h, pictures) {
                    *img = again;
                }
            }
        }
        return;
    }
    for c in &mut b.children {
        fit(c, dom, styles, fonts, pictures);
    }
    for f in b.lines.iter_mut().flat_map(|l| &mut l.frags) {
        if let FragKind::Atomic(a) = &mut f.kind {
            fit(a, dom, styles, fonts, pictures);
        }
    }
}

/// Does this file look like an SVG document?
pub fn sniff(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(2048)];
    let text = String::from_utf8_lossy(head);
    let t = text.trim_start_matches('\u{feff}').trim_start();
    (t.starts_with("<?xml") || t.starts_with("<svg") || t.starts_with("<!--") || t.starts_with("<!DOCTYPE svg")) && text.contains("<svg")
}

/// The style sheets a document holds itself.
fn own_sheets(dom: &Dom) -> Vec<Rc<crate::css::Stylesheet>> {
    dom.descendants(Dom::ROOT).into_iter().filter(|&n| dom.tag(n) == "style").map(|n| Rc::new(crate::css::parse_stylesheet(&dom.text_content(n)))).collect()
}

thread_local!(static FONTS: std::cell::RefCell<Fonts> = std::cell::RefCell::new(Fonts::new()));

/// Draw a glyph out of a document in a font, on a square of `size` pixels; `m` says how large and where.
pub fn glyph(doc: &[u8], gid: u16, m: Mat, size: usize, ink: Color) -> Option<Raster> {
    // Often all glyphs are in one document, so the last one is kept.
    thread_local!(static LAST: std::cell::RefCell<Option<(u64, Rc<(Dom, StyleTree)>)>> = const { std::cell::RefCell::new(None) });
    let mut h = std::collections::hash_map::DefaultHasher::new();
    doc.hash(&mut h);
    let key = h.finish();
    let kept = match LAST.with(|l| l.borrow().as_ref().filter(|l| l.0 == key).map(|l| l.1.clone())) {
        Some(d) => d,
        None => {
            let mut bytes = Vec::new();
            if doc.starts_with(&[0x1F, 0x8B]) {
                std::io::Read::read_to_end(&mut std::io::Read::take(flate2::read::GzDecoder::new(doc), 16 << 20), &mut bytes).ok()?;
            } else {
                bytes.extend(doc);
            }
            let text = String::from_utf8_lossy(&bytes);
            let dom = crate::html::parse(&text[text.find("<svg")?..]);
            let styles = crate::style::Engine::new(&own_sheets(&dom), 1000.0, 1000.0).compute_all(&dom, Dom::ROOT);
            let d = Rc::new((dom, styles));
            LAST.with(|l| *l.borrow_mut() = Some((key, d.clone())));
            d
        }
    };
    let (dom, styles) = &*kept;
    let node = find_id(dom, &format!("glyph{gid}"))?;
    let em = size as f32;
    FONTS.with(|f| {
        let fonts = &mut *f.try_borrow_mut().ok()?;
        let mut cx = Cx::new(dom, styles, fonts, (size, size), Mode::Draw);
        cx.view = (em, em);
        // It stands by itself, in the colour of the text.
        let mut st = Style::initial();
        st.color = ink;
        walk(&mut cx, node, m, &Rc::new(st), true, 0);
        Some(cx.out)
    })
}

/// The moment a drawing used as a picture is shown at: it stands still, and late enough that what
/// its animation elements bring in once and leave there is there.
const STILL: f64 = 86_400.0;

/// Draw an SVG file at its own size, for use as an image. Nothing in it is run or fetched.
pub fn render_file(bytes: &[u8]) -> Option<Image> {
    let text = String::from_utf8_lossy(bytes);
    let start = text.find("<svg")?;
    let dom = crate::html::parse(&text[start..]);
    let node = dom.find_tag("svg")?;
    let (w, h) = natural_size(dom.element(node)?);
    let density = if w.max(h) <= 256.0 { 4.0 } else if w.max(h) <= 1024.0 { 2.0 } else { 1.0 };
    // Its own style sheets count, and no others.
    let styles = crate::style::Engine::new(&own_sheets(&dom), w, h).compute_all(&dom, Dom::ROOT);
    // A picture may hold another one, which then draws with fonts of its own.
    let mut img = FONTS.with(|f| match f.try_borrow_mut() {
        Ok(mut fonts) => draw(&dom, &styles, &mut fonts, node, w, h, density, None, Some(STILL)),
        Err(_) => draw(&dom, &styles, &mut Fonts::new(), node, w, h, density, None, Some(STILL)),
    })?;
    img.shapeless = dom.element(node).is_some_and(shapeless);
    Some(img)
}

#[cfg(test)]
mod tests {
    use crate::paint::shots::*;

    #[test]
    fn copies_of_copies_come_to_an_end() {
        let more = |of: &str| (1..13).map(|i| format!("<g id=a{i}>{}</g>", of.replace('#', &format!("#a{}", i - 1)).repeat(10))).collect::<String>();
        let s = draw(&format!("<rect width=50 height=50 fill=red /><defs><g id=a0><rect width=5 height=5 /></g>{}</defs><use href='#a12'/><rect y=60 width=50 height=50 fill=lime />", more("<use href='#'/>")));
        // What is no copy is drawn all the same.
        s.is(&[(40, 40, RED), (20, 80, LIME)]);
    }

    fn page(html: &str) -> Shot {
        shot(html)
    }

    /// A drawing 200 by 200 at the corner of the page.
    fn draw(body: &str) -> Shot {
        page(&format!("<svg width=200 height=200>{body}</svg>"))
    }

    #[test]
    fn basic_shapes_are_filled() {
        let s = draw("<rect x=10 y=20 width=50 height=30 fill='#f00'/><circle cx=100 cy=100 r=20 fill='#00f'/><ellipse cx=150 cy=40 rx=40 ry=10 fill='#0f0'/>");
        s.is(&[(12, 22, RED), (58, 48, RED), (5, 30, WHITE), (65, 30, WHITE), (30, 15, WHITE), (30, 55, WHITE)]);
        s.is(&[(100, 100, BLUE), (100, 82, BLUE), (118, 100, BLUE), (116, 116, WHITE), (100, 123, WHITE)]);
        s.is(&[(150, 40, LIME), (185, 40, LIME), (150, 48, LIME), (150, 53, WHITE), (185, 48, WHITE)]);
        // Black unless told otherwise; "none" is no fill.
        draw("<rect width=50 height=50 />").is(&[(25, 25, BLACK)]);
        draw("<rect width=50 height=50 fill=none />").is(&[(25, 25, WHITE)]);
        // Rounded rectangles: one radius given serves for both.
        let s = draw("<rect width=100 height=100 rx=50 fill='#f00'/>");
        s.is(&[(3, 3, WHITE), (96, 96, WHITE), (50, 50, RED), (50, 2, RED)]);
        // A shape with no size is not drawn.
        let s = draw("<rect width=0 height=50 fill='#f00' stroke='#f00'/><circle cx=100 cy=100 r=0 fill='#f00'/>");
        assert_eq!((0..200).map(|y| s.count(y, 0, 400, RED)).sum::<usize>(), 0);
    }

    #[test]
    fn lines_and_polygons_join_their_points() {
        let s = draw("<line x1=0 y1=150 x2=200 y2=150 stroke='#0f0' stroke-width=10 /><polygon points='150,10 190,10 190,50' fill='#f00'/><polyline points='10,10 60,10 60,60' fill='#00f'/>");
        s.is(&[(100, 147, LIME), (100, 153, LIME), (100, 143, WHITE), (100, 157, WHITE)]);
        s.is(&[(185, 15, RED), (155, 45, WHITE), (175, 30, RED)]);
        // A polyline is filled as though closed.
        s.is(&[(55, 15, BLUE), (15, 55, WHITE)]);
        // A line has no inside: without a stroke there is nothing.
        let s = draw("<line x1=0 y1=50 x2=200 y2=50 fill='#f00' />");
        assert_eq!(s.count(50, 0, 400, WHITE), 400);
        // Points may be separated by spaces, commas or both.
        draw("<polygon points='0 0, 100 0 100,100' fill='#f00'/>").is(&[(90, 10, RED), (10, 90, WHITE)]);
    }

    #[test]
    fn paths_follow_their_commands() {
        // Absolute and relative straight lines.
        draw("<path d='M10 10 H60 V60 H10 Z' fill='#f00'/>").is(&[(35, 35, RED), (5, 35, WHITE), (65, 35, WHITE)]);
        draw("<path d='m10 10 h50 v50 h-50 z' fill='#f00'/>").is(&[(35, 35, RED), (65, 35, WHITE)]);
        draw("<path d='M10,10L60,10 60,60z' fill='#f00'/>").is(&[(50, 20, RED), (20, 50, WHITE)]);
        // After a move, further pairs are lines; numbers may run together.
        draw("<path d='M10 10 60 10 60 60' fill='#f00'/>").is(&[(50, 20, RED), (20, 50, WHITE)]);
        draw("<path d='M10-10l50 0 0 50-50 0z' transform='translate(0 20)' fill='#f00'/>").is(&[(35, 35, RED), (35, 65, WHITE)]);
        draw("<path d='M.5.5l99 0 0 99z' fill='#f00'/>").is(&[(90, 10, RED), (10, 90, WHITE)]);
        // An arc: a quarter of a disc of radius 50 about (100, 100).
        let s = draw("<path d='M100 100 L150 100 A50 50 0 0 1 100 150 Z' fill='#f00'/>");
        s.is(&[(120, 120, RED), (130, 130, RED), (140, 140, WHITE), (90, 120, WHITE), (120, 90, WHITE)]);
        // The large-arc flag takes the long way round; the sweep flag chooses the side.
        let s = draw("<path d='M100 50 A50 50 0 1 1 50 100 L100 100 Z' fill='#f00'/>");
        s.is(&[(130, 130, RED), (130, 70, RED), (70, 130, RED), (70, 70, WHITE)]);
        let s = draw("<path d='M50 100 A50 50 0 0 0 150 100 Z' fill='#f00'/>");
        s.is(&[(100, 130, RED), (100, 70, WHITE)]);
        let s = draw("<path d='M50 100 A50 50 0 0 1 150 100 Z' fill='#f00'/>");
        s.is(&[(100, 70, RED), (100, 130, WHITE)]);
        // Curves: a cubic that bulges to (about) y = 75 in the middle, and a quadratic to y = 50.
        let s = draw("<path d='M0 0 C0 100 200 100 200 0 Z' fill='#f00'/>");
        s.is(&[(100, 70, RED), (100, 80, WHITE), (10, 5, RED)]);
        let s = draw("<path d='M0 0 Q100 100 200 0 Z' fill='#f00'/>");
        s.is(&[(100, 45, RED), (100, 55, WHITE)]);
        // The smooth forms mirror the last control point.
        let s = draw("<path d='M0 100 Q50 0 100 100 T200 100 Z' fill='#f00'/>");
        s.is(&[(50, 60, RED), (150, 140, RED), (50, 140, WHITE), (150, 60, WHITE)]);
        let s = draw("<path d='M0 100 C0 50 50 0 100 100 S200 150 200 100 Z' fill='#f00'/>");
        s.is(&[(40, 80, RED), (160, 120, RED), (40, 120, WHITE), (160, 80, WHITE)]);
        // A path with a mistake is drawn up to the mistake.
        draw("<path d='M10 10 H60 V60 H10 Z M100 100 L150 oops' fill='#f00'/>").is(&[(35, 35, RED)]);
        // Each closed part is its own outline.
        draw("<path d='M0 0h40v40h-40z M100 100h40v40h-40z' fill='#f00'/>").is(&[(20, 20, RED), (120, 120, RED), (70, 70, WHITE)]);
    }

    #[test]
    fn the_fill_rule_decides_what_is_inside() {
        // Two squares wound the same way: all inside by the default rule, a hole by even-odd.
        let d = "M0 0h90v90h-90z M30 30h30v30h-30z";
        draw(&format!("<path d='{d}' fill='#f00'/>")).is(&[(45, 45, RED), (10, 10, RED)]);
        draw(&format!("<path d='{d}' fill='#f00' fill-rule='evenodd'/>")).is(&[(45, 45, WHITE), (10, 10, RED)]);
        // Wound opposite ways there is a hole either way.
        draw("<path d='M0 0h90v90h-90z M30 30v30h30v-30z' fill='#f00'/>").is(&[(45, 45, WHITE), (10, 10, RED)]);
    }

    #[test]
    fn strokes_straddle_the_outline() {
        let s = draw("<rect x=50 y=50 width=100 height=100 fill='#00f' stroke='#f00' stroke-width=10 />");
        s.is(&[(47, 100, RED), (53, 100, RED), (43, 100, WHITE), (57, 100, BLUE), (100, 100, BLUE), (153, 100, RED)]);
        // One unit wide unless said.
        let s = draw("<line x1=0 y1=50.5 x2=200 y2=50.5 stroke='#f00'/>");
        s.is(&[(100, 50, RED), (100, 48, WHITE), (100, 52, WHITE)]);
        // Dashes: ten on, ten off.
        let s = draw("<line x1=0 y1=50 x2=200 y2=50 stroke='#f00' stroke-width=10 stroke-dasharray='10' />");
        s.is(&[(5, 50, RED), (15, 50, WHITE), (25, 50, RED), (35, 50, WHITE), (185, 50, RED), (195, 50, WHITE)]);
        let s = draw("<line x1=0 y1=50 x2=200 y2=50 stroke='#f00' stroke-width=10 stroke-dasharray='10 30' stroke-dashoffset=5 />");
        s.is(&[(2, 50, RED), (8, 50, WHITE), (30, 50, WHITE), (38, 50, RED), (48, 50, WHITE)]);
        // Caps lengthen the ends by half the width; butt ends do not.
        let ends = |cap: &str| draw(&format!("<line x1=50 y1=50 x2=150 y2=50 stroke='#f00' stroke-width=20 stroke-linecap='{cap}' />"));
        ends("butt").is(&[(52, 50, RED), (47, 50, WHITE), (153, 50, WHITE)]);
        ends("square").is(&[(42, 42, RED), (158, 58, RED), (38, 50, WHITE)]);
        ends("round").is(&[(42, 50, RED), (158, 50, RED), (41, 41, WHITE), (38, 50, WHITE)]);
        // Joins: a mitre reaches the corner, a bevel cuts it off, a round one is between.
        let corner = |join: &str| draw(&format!("<polyline points='50,150 50,50 150,50' fill='none' stroke='#f00' stroke-width=20 stroke-linejoin='{join}' />"));
        corner("miter").is(&[(41, 41, RED), (50, 50, RED)]);
        corner("bevel").is(&[(41, 41, WHITE), (47, 47, RED)]);
        corner("round").is(&[(41, 41, WHITE), (44, 44, RED)]);
    }

    #[test]
    fn groups_pass_on_paint_and_transforms() {
        // Fill and stroke are inherited; the nearest wins.
        let s = draw("<g fill='#f00' stroke='#00f' stroke-width=4><rect width=50 height=50 /><rect x=100 width=50 height=50 fill='#0f0'/></g>");
        s.is(&[(25, 25, RED), (125, 25, LIME), (50, 25, BLUE), (150, 25, BLUE)]);
        // Style rules and the style attribute beat the plain attribute.
        let s = page("<style>.x { fill: #0f0 }</style><svg width=200 height=200><rect class=x width=50 height=50 fill='#f00'/><rect x=100 width=50 height=50 fill='#f00' style='fill:#00f'/></svg>");
        s.is(&[(25, 25, LIME), (125, 25, BLUE)]);
        // currentColor is the text colour.
        page("<svg width=200 height=200 style='color:#0f0'><rect width=50 height=50 fill=currentColor /></svg>").is(&[(25, 25, LIME)]);
        // Transforms, in the order written, each in the axes the one before has set.
        draw("<rect width=20 height=20 fill='#f00' transform='translate(100,50)'/>").is(&[(110, 60, RED), (10, 10, WHITE)]);
        draw("<rect width=20 height=20 fill='#f00' transform='translate(100)'/>").is(&[(110, 10, RED)]);
        draw("<rect width=20 height=20 fill='#f00' transform='scale(2)'/>").is(&[(35, 35, RED), (45, 45, WHITE)]);
        draw("<rect width=20 height=20 fill='#f00' transform='scale(5,2)'/>").is(&[(95, 35, RED), (95, 45, WHITE)]);
        draw("<rect width=100 height=20 fill='#f00' transform='rotate(90)' x=20 y=-60 />").is(&[(50, 30, RED), (50, 110, RED), (30, 30, WHITE), (70, 30, WHITE)]);
        draw("<rect x=100 y=90 width=80 height=20 fill='#f00' transform='rotate(90 100 100)'/>").is(&[(100, 170, RED), (170, 100, WHITE)]);
        draw("<rect width=20 height=20 fill='#f00' transform='translate(100,0) scale(2)'/>").is(&[(135, 35, RED), (95, 10, WHITE)]);
        draw("<rect width=20 height=20 fill='#f00' transform='scale(2) translate(50,0)'/>").is(&[(135, 35, RED), (95, 10, WHITE), (60, 10, WHITE)]);
        draw("<rect width=20 height=20 fill='#f00' transform='matrix(1 0 0 1 100 50)'/>").is(&[(110, 60, RED)]);
        draw("<rect width=50 height=50 fill='#f00' transform='skewX(45)'/>").is(&[(10, 2, RED), (10, 45, WHITE), (90, 45, RED)]);
        // Nested groups multiply.
        draw("<g transform='translate(100,0)'><g transform='scale(2)'><rect width=20 height=20 fill='#f00'/></g></g>").is(&[(135, 35, RED), (95, 10, WHITE)]);
        // See-through: of the shape, of its fill alone, and of a group as a whole.
        draw("<rect width=50 height=50 opacity='.5'/>").near(2, &[(25, 25, (128, 128, 128))]);
        draw("<rect width=50 height=50 fill-opacity='.5' stroke='#f00' stroke-width=10 />").near(2, &[(25, 25, (128, 128, 128)), (50, 25, RED)]);
        draw("<rect width=50 height=50 fill='#00f' stroke='#000' stroke-width=10 stroke-opacity='.5'/>").near(2, &[(53, 25, (128, 128, 128)), (47, 25, (0, 0, 128))]);
        // What is not to be shown.
        draw("<rect width=50 height=50 display=none /><rect x=100 width=50 height=50 visibility=hidden /><defs><rect y=100 width=50 height=50 /></defs>").is(&[(25, 25, WHITE), (125, 25, WHITE), (25, 125, WHITE)]);
    }

    #[test]
    fn the_view_box_is_fitted_to_the_drawing() {
        let fit = |attrs: &str, body: &str| page(&format!("<svg {attrs}>{body}</svg>"));
        // Ten units across a hundred pixels.
        let s = fit("width=100 height=100 viewBox='0 0 10 10'", "<rect width=5 height=5 fill='#f00'/>");
        s.is(&[(45, 45, RED), (55, 45, WHITE), (45, 55, WHITE)]);
        // The origin of the box may be elsewhere.
        let s = fit("width=100 height=100 viewBox='10 10 10 10'", "<rect x=15 y=15 width=5 height=5 fill='#f00'/>");
        s.is(&[(55, 55, RED), (45, 45, WHITE)]);
        // A box of another shape is scaled evenly and centred...
        let s = fit("width=200 height=100 viewBox='0 0 10 10'", "<rect width=10 height=10 fill='#f00'/>");
        s.is(&[(25, 50, WHITE), (55, 5, RED), (145, 95, RED), (175, 50, WHITE)]);
        // ...or put to one side, or stretched, or made to cover.
        let s = fit("width=200 height=100 viewBox='0 0 10 10' preserveAspectRatio='xMinYMid'", "<rect width=10 height=10 fill='#f00'/>");
        s.is(&[(5, 50, RED), (95, 50, RED), (105, 50, WHITE)]);
        let s = fit("width=200 height=100 viewBox='0 0 10 10' preserveAspectRatio='xMaxYMid meet'", "<rect width=10 height=10 fill='#f00'/>");
        s.is(&[(95, 50, WHITE), (105, 50, RED), (195, 50, RED)]);
        let s = fit("width=200 height=100 viewBox='0 0 10 10' preserveAspectRatio='none'", "<rect width=5 height=5 fill='#f00'/>");
        s.is(&[(95, 45, RED), (105, 45, WHITE), (95, 55, WHITE)]);
        let s = fit("width=200 height=100 viewBox='0 0 10 10' preserveAspectRatio='xMidYMid slice'", "<rect width=10 height=5 fill='#f00'/>");
        s.is(&[(5, 45, RED), (195, 45, RED), (100, 55, WHITE)]);
        // What falls outside the drawing is cut off.
        let s = fit("width=100 height=100", "<rect width=300 height=50 fill='#f00'/>");
        s.is(&[(95, 25, RED), (105, 25, WHITE)]);
        // Percentages are of the drawing's size.
        let s = fit("width=200 height=100", "<rect width='50%' height='50%' fill='#f00'/>");
        s.is(&[(95, 45, RED), (105, 45, WHITE), (95, 55, WHITE)]);
        // With a view box and one dimension, the other follows the proportions.
        let s = page("<svg width=100 viewBox='0 0 10 20'><rect width=10 height=20 fill='#f00'/></svg><div style='width:50px;height:50px;background:#00f'></div>");
        s.is(&[(50, 195, RED), (25, 225, BLUE)]);
    }

    #[test]
    fn gradients_and_patterns_paint_shapes() {
        // Across the shape's own box by default.
        let s = draw("<defs><linearGradient id=g><stop offset=0 stop-color='#f00'/><stop offset=1 stop-color='#00f'/></linearGradient></defs><rect x=50 width=100 height=50 fill='url(#g)'/>");
        s.near(8, &[(51, 25, RED), (148, 25, BLUE), (100, 25, (128, 0, 128))]);
        s.is(&[(40, 25, WHITE)]);
        // Downwards, with stops in percent and a see-through stop.
        let s = draw("<linearGradient id=g x1=0 y1=0 x2=0 y2=1><stop offset='50%' stop-color='#f00'/><stop offset='50%' stop-color='#00f' stop-opacity='.5'/></linearGradient><rect width=100 height=100 fill='url(#g)'/>");
        s.is(&[(50, 40, RED), (10, 45, RED)]);
        s.near(2, &[(50, 60, (128, 128, 255))]);
        // In the drawing's own units.
        let s = draw("<linearGradient id=g gradientUnits=userSpaceOnUse x1=0 x2=200><stop offset='.5' stop-color='#f00'/><stop offset='.5' stop-color='#00f'/></linearGradient><rect width=200 height=20 fill='url(#g)'/><rect y=50 width=90 height=20 fill='url(#g)'/>");
        s.is(&[(95, 10, RED), (105, 10, BLUE), (85, 60, RED), (5, 60, RED)]);
        // Round.
        let s = draw("<radialGradient id=g><stop offset='.5' stop-color='#f00'/><stop offset='.5' stop-color='#00f'/></radialGradient><rect width=100 height=100 fill='url(#g)'/>");
        s.is(&[(50, 50, RED), (70, 50, RED), (80, 50, BLUE), (50, 80, BLUE), (5, 5, BLUE)]);
        // One gradient may take its stops from another.
        let s = draw("<linearGradient id=a><stop offset='.5' stop-color='#f00'/><stop offset='.5' stop-color='#00f'/></linearGradient><linearGradient id=g href='#a' x2=0 y2=1 /><rect width=100 height=100 fill='url(#g)'/>");
        s.is(&[(90, 40, RED), (10, 60, BLUE)]);
        // A pattern is a tile.
        let s = draw("<pattern id=p width=20 height=20 patternUnits=userSpaceOnUse><rect width=10 height=10 fill='#f00'/></pattern><rect width=100 height=100 fill='url(#p)'/>");
        s.is(&[(5, 5, RED), (15, 5, WHITE), (25, 5, RED), (5, 15, WHITE), (85, 85, RED), (95, 95, WHITE)]);
    }

    #[test]
    fn parts_are_used_again_and_clipped() {
        // A copy placed elsewhere, by either spelling of the reference.
        let s = draw("<defs><rect id=r width=20 height=20 fill='#f00'/></defs><use href='#r' x=50 y=10 /><use xlink:href='#r' x=100 y=40 />");
        s.is(&[(60, 20, RED), (110, 50, RED), (10, 10, WHITE), (110, 20, WHITE)]);
        // A symbol is drawn only when used, fitted to the size asked.
        let s = draw("<symbol id=s viewBox='0 0 10 10'><rect width=5 height=10 fill='#f00'/></symbol><use href='#s' x=100 y=0 width=100 height=100 />");
        s.is(&[(125, 50, RED), (175, 50, WHITE), (25, 50, WHITE)]);
        // A clip path keeps what is inside it.
        let s = draw("<clipPath id=c><circle cx=50 cy=50 r=50 /></clipPath><rect width=100 height=100 fill='#f00' clip-path='url(#c)'/>");
        s.is(&[(50, 50, RED), (3, 3, WHITE), (96, 96, WHITE), (50, 3, RED)]);
        // A mask shows through by its lightness: white all, black none, a grey of 0.737 that much.
        let s = draw("<mask id=m><rect width=50 height=100 fill='#fff'/><rect x=50 width=50 height=100 fill='#000'/><rect x=100 width=50 height=100 fill='#bcbcbc'/></mask><rect width=200 height=100 mask='url(#m)'/>");
        s.is(&[(25, 50, BLACK), (75, 50, WHITE), (175, 50, WHITE)]);
        s.near(3, &[(125, 50, (67, 67, 67))]);
        // A drawing inside a drawing has its own corner.
        let s = draw("<svg x=100 y=50 width=50 height=50><rect width=200 height=200 fill='#f00'/></svg>");
        s.is(&[(125, 75, RED), (95, 75, WHITE), (125, 45, WHITE)]);
        // A link is a group.
        draw("<a href='#'><rect width=50 height=50 fill='#f00'/></a>").is(&[(25, 25, RED)]);
    }

    #[test]
    fn drawings_serve_as_pictures() {
        let file = |svg: &str| super::render_file(svg.as_bytes());
        // The picture may be drawn finer than its size; its density says by how much.
        let img = file("<svg xmlns='http://www.w3.org/2000/svg' width='20' height='10'><rect width='10' height='10' fill='#f00'/></svg>").unwrap();
        assert_eq!((img.w as f32 / img.density, img.h as f32 / img.density), (20.0, 10.0));
        let at = |x: f32, y: f32| { let i = 4 * ((y * img.density) as usize * img.w as usize + (x * img.density) as usize); img.rgba[i..i + 4].to_vec() };
        assert_eq!((at(5.0, 5.0), at(15.0, 5.0)), (vec![255, 0, 0, 255], vec![0, 0, 0, 0]));
        // Without a size, the view box gives one.
        let img = file("<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 30 40'/>").unwrap();
        assert_eq!((img.w as f32 / img.density, img.h as f32 / img.density), (30.0, 40.0));
        // What is not a drawing is not a picture.
        assert!(file("<html xmlns='http://www.w3.org/1999/xhtml'/>").is_none());
        assert!(file("not xml at all").is_none());
        // As a picture in a page, scaled to the size asked.
        let s = page("<img style='display:block' width=100 height=100 src=\"data:image/svg+xml,<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 20 20'><rect width='10' height='10' fill='blue'/></svg>\">");
        s.is(&[(40, 40, BLUE), (60, 40, WHITE), (40, 60, WHITE)]);
    }

    #[test]
    fn text_is_drawn_at_its_baseline() {
        let inked = |s: &Shot, x0: usize, y0: usize, x1: usize, y1: usize| (y0..y1).any(|y| (x0..x1).any(|x| s.px(x, y) != WHITE));
        let s = draw("<text x=20 y=100 font-size=40 fill='#f00'>HH</text>");
        // The letters stand on the line y = 100 and begin at x = 20.
        assert!(inked(&s, 20, 60, 100, 100));
        assert!(!inked(&s, 0, 0, 18, 200) && !inked(&s, 0, 104, 200, 200) && !inked(&s, 0, 0, 200, 55));
        assert!((60..100).any(|y| s.count(y, 0, 400, RED) > 0));
        // Anchored at its middle or its end, the text is moved left.
        let s = draw("<text x=100 y=100 font-size=40 text-anchor=end>HH</text>");
        assert!(inked(&s, 40, 60, 100, 100) && !inked(&s, 102, 0, 200, 200));
        let s = draw("<text x=100 y=100 font-size=40 text-anchor=middle>HH</text>");
        assert!(inked(&s, 60, 60, 100, 100) && inked(&s, 100, 60, 140, 100));
    }

    #[test]
    fn what_is_used_inherits_from_where_it_is_used() {
        // SVG 2, 5.6: the copy is a child of the use element, and properties are inherited from there.
        let s = draw("<defs><rect id=r width=20 height=20 /></defs><use href='#r' x=50 y=10 fill='#f00'/><use href='#r' x=100 y=10 fill='#00f'/>");
        s.is(&[(60, 20, RED), (110, 20, BLUE)]);
    }

    #[test]
    fn a_see_through_group_is_faded_as_a_whole() {
        // CSS Color 4, 4: the group is painted whole and then faded, so where its children overlap it is no darker.
        draw("<g opacity='.5'><rect width=60 height=60 /><rect x=30 y=30 width=60 height=60 /></g>").near(2, &[(45, 45, (128, 128, 128)), (10, 10, (128, 128, 128))]);
    }

    #[test]
    fn a_paint_that_refers_to_nothing_falls_back() {
        // SVG 2, 13.2: url() with a fallback colour uses the fallback when the reference is not valid, and without one paints nothing.
        draw("<rect width=50 height=50 fill='url(#nothing) #0f0'/>").is(&[(25, 25, LIME)]);
        draw("<rect width=50 height=50 fill='url(#nothing)'/>").is(&[(25, 25, WHITE)]);
    }

    #[test]
    fn a_clip_path_may_be_in_units_of_the_shape() {
        // CSS Masking 1, 5.1: with clipPathUnits=objectBoundingBox, lengths in the clip path are fractions of the clipped shape's box.
        let s = draw("<clipPath id=c clipPathUnits=objectBoundingBox><rect width='.5' height=1 /></clipPath><rect x=100 width=100 height=100 fill='#f00' clip-path='url(#c)'/>");
        s.is(&[(125, 50, RED), (175, 50, WHITE)]);
    }

    #[test]
    fn an_inner_drawing_clips_to_its_size() {
        // SVG 2, 8.2: an inner svg element makes a new viewport, and what overflows it is hidden by default.
        let s = draw("<svg x=100 y=50 width=50 height=50><rect width=200 height=200 fill='#f00'/></svg>");
        s.is(&[(125, 75, RED), (155, 75, WHITE), (125, 105, WHITE)]);
    }

    #[test]
    fn numbers_in_paths_may_have_exponents() {
        // SVG 2, 9.3.9: the grammar of path data takes numbers such as 1e1 and 9E+1, and needs no separator before a sign or a point.
        let s = draw("<path d='M1e1,1e1 H9E+1 V500e-1 H100e-1Z' fill='#f00'/>");
        assert_eq!(s.bounds(RED), Some((10, 10, 80, 40)));
        let s = draw("<path d='M10-5.5.5-5 l0 15.5 80,0 0-10z' fill='#f00' transform='translate(0 20)'/>");
        assert!(s.bounds(RED).is_some_and(|b| b.0 <= 11 && b.2 >= 78), "{:?}", s.bounds(RED));
        let s = draw("<polygon points='1e1,1e1 9e1,1e1 9e1,5e1 1e1,5e1' fill='#00f'/>");
        assert_eq!(s.bounds(BLUE), Some((10, 10, 80, 40)));
        // An e that begins no exponent ends the number: here it is not a command, and the path stops before it.
        let s = draw("<path d='M10,10 H90 V50 H10 Z e' fill='#f00'/>");
        assert_eq!(s.bounds(RED), Some((10, 10, 80, 40)));
    }

    #[test]
    fn pictures_are_drawn_inside_drawings() {
        // SVG 2, 12.5: an image is fitted into its width and height as preserveAspectRatio says. Here a picture
        // 20 by 10, red on its left half and blue on its right, in a place 100 square at (50, 50).
        let picture = "data:image/svg+xml,<svg xmlns='http://www.w3.org/2000/svg' width='20' height='10'><rect width='10' height='10' fill='red'/><rect x='10' width='10' height='10' fill='blue'/></svg>";
        let fitted = |how: &str| draw(&format!("<image href=\"{picture}\" x=50 y=50 width=100 height=100 {how}/>"));
        // Whole and in the middle: 100 by 50, halfway down.
        for how in ["", "preserveAspectRatio='xMidYMid meet'"] {
            let s = fitted(how);
            s.is(&[(52, 77, RED), (97, 122, RED), (103, 77, BLUE), (147, 122, BLUE), (100, 60, WHITE), (100, 140, WHITE), (40, 100, WHITE), (160, 100, WHITE)]);
        }
        // Stretched to fill.
        fitted("preserveAspectRatio='none'").is(&[(52, 52, RED), (97, 147, RED), (103, 52, BLUE), (147, 147, BLUE), (100, 40, WHITE), (100, 160, WHITE)]);
        // Filling its place, with what does not fit left out: here the red half and the blue are each cut to 50 wide.
        fitted("preserveAspectRatio='xMidYMid slice'").is(&[(52, 52, RED), (97, 147, RED), (103, 52, BLUE), (147, 147, BLUE)]);
        // A picture elsewhere is not fetched from inside a drawing, and one that is no picture draws nothing.
        let s = draw("<image href='data:text/plain,nothing' width=100 height=100 /><rect x=150 y=150 width=10 height=10 fill='#0f0'/>");
        assert_eq!(s.bounds(LIME), Some((150, 150, 10, 10)));
        assert!(!s.inked(0, 0, 140, 140));
    }

    #[test]
    fn parts_of_a_text_have_paint_of_their_own() {
        let s = draw("<text x=10 y=100 font-size=40 fill='#00f'>HH<tspan fill='#f00'>HH</tspan>HH</text>");
        let (red, blue) = (s.bounds(RED).expect("the part"), s.bounds(BLUE).expect("the rest"));
        // The part in the middle is red, with blue on both sides of it, all on one line.
        assert!(blue.0 < red.0 && red.0 + red.2 < blue.0 + blue.2 && red.1 == blue.1 && red.3 == blue.3, "{red:?} {blue:?}");
        let third = blue.2 / 3;
        assert!(red.2 > third - 12 && red.2 < third + 12, "{red:?} {blue:?}");
        // A part that is not displayed takes no room.
        let s = draw("<text x=10 y=100 font-size=40 fill='#00f'>HH<tspan fill='#f00' style='display:none'>HH</tspan>HH</text>");
        assert_eq!(s.bounds(RED), None);
        assert!(s.bounds(BLUE).unwrap().2 < blue.2 - third / 2);
        // A see-through part is fainter than the rest.
        let s = draw("<text x=10 y=100 font-size=40 fill='#00f'>HH<tspan opacity='.5'>HH</tspan></text>");
        assert!((60..100).any(|y| (0..200).any(|x| { let p = s.px(x, y); p.2 == 255 && p.0 > 100 && p.0 < 150 && p.0 == p.1 })));
    }

    #[test]
    fn style_sheets_paint_shapes() {
        // SVG 2, 6.6: presentation attributes are author rules of no weight, so any style rule beats them, and the style attribute beats both.
        let s = page("<style>.a{fill:#f00} rect.b{fill:#0f0;stroke:#00f;stroke-width:10px} #c{fill:currentColor} svg{color:#0ff}</style><svg width=200 height=200><rect class=a width=50 height=50 fill='#00f'/><rect class=b x=100 y=20 width=60 height=60 fill='#f00'/><rect id=c y=100 width=50 height=50 /><rect x=100 y=120 width=50 height=50 fill='#f00' style='fill:#ff0'/></svg>");
        s.is(&[(25, 25, RED), (130, 50, LIME), (97, 50, BLUE), (163, 50, BLUE), (25, 125, CYAN), (125, 145, YELLOW)]);
        // Custom properties and the colour of the page reach into the drawing by inheritance.
        let s = page("<style>body{--ink:#f00; color:#00f} g{fill:var(--ink)} .t{stroke:currentColor;stroke-width:8px;fill:none}</style><svg width=200 height=200><g><rect width=50 height=50/></g><rect class=t x=100 y=20 width=60 height=60/></svg>");
        s.is(&[(25, 25, RED), (100, 50, BLUE), (130, 50, WHITE)]);
        // A paint server named in a style sheet, with stops coloured by one.
        let s = page("<style>.g{fill:url(#g)} stop{stop-color:#0f0}</style><svg width=200 height=200><linearGradient id=g><stop offset=0 /><stop offset=1 /></linearGradient><rect class=g width=50 height=50 fill='#f00'/></svg>");
        s.is(&[(25, 25, LIME)]);
    }

    #[test]
    fn style_decides_how_shapes_are_stroked_and_shown() {
        // SVG 2, 13.5: the stroke properties are properties like any other.
        let s = draw("<line x1=0 y1=50 x2=200 y2=50 stroke='#f00' style='stroke-width:10px;stroke-dasharray:20px 20px'/><line x1=0 y1=100 x2=200 y2=100 stroke='#f00' style='stroke-width:10px;stroke-dasharray:20;stroke-dashoffset:20'/>");
        s.is(&[(10, 50, RED), (30, 50, WHITE), (50, 50, RED), (10, 100, WHITE), (30, 100, RED)]);
        let s = draw("<line x1=50 y1=50 x2=150 y2=50 stroke='#f00' stroke-width=10 style='stroke-linecap:square'/><line x1=50 y1=100 x2=150 y2=100 stroke='#f00' stroke-width=10 />");
        s.is(&[(47, 50, RED), (153, 50, RED), (47, 100, WHITE)]);
        draw("<rect width=50 height=50 style='fill-opacity:.5'/><rect x=100 width=50 height=50 fill=none stroke='#000' stroke-width=20 style='stroke-opacity:.5'/>").near(2, &[(25, 25, (128, 128, 128)), (100, 25, (128, 128, 128)), (125, 25, WHITE)]);
        // What is not displayed is not drawn; what is hidden may hold something that is not.
        let s = draw("<rect width=50 height=50 fill='#f00' style='display:none'/><g style='visibility:hidden'><rect x=100 width=50 height=50 fill='#f00'/><rect x=100 y=100 width=50 height=50 fill='#00f' style='visibility:visible'/></g>");
        s.is(&[(25, 25, WHITE), (125, 25, WHITE), (125, 125, BLUE)]);
        // CSS Transforms 1, 6: a transform in a style rule moves a shape, about the corner of the drawing.
        let s = draw("<rect width=50 height=50 fill='#f00' style='transform:translate(100px,50px)'/><rect x=10 y=60 width=20 height=20 fill='#00f' style='transform:scale(2)'/>");
        s.is(&[(125, 75, RED), (10, 10, WHITE)]);
        assert_eq!(s.bounds(BLUE), Some((20, 120, 40, 40)));
        // And one in a style rule takes the place of the attribute.
        draw("<rect width=50 height=50 fill='#f00' transform='translate(150 150)' style='transform:translate(100px,0)'/>").is(&[(125, 25, RED), (175, 175, WHITE)]);
    }

    #[test]
    fn paths_and_the_colours_of_markers_come_from_elsewhere() {
        // SVG 2, 9.3.2: the path may be given by a style sheet, over the attribute.
        let s = page("<style>.p{d:path('M0 0H50V50H0z');fill:#f00}</style><svg width=200 height=200><path class=p d='M100 100h50v50h-50z' /></svg>");
        assert_eq!(s.bounds(RED), Some((0, 0, 50, 50)));
        // 13.6: a marker may take the paint of the line that carries it.
        let s = draw("<marker id=m markerWidth=20 markerHeight=20 markerUnits=userSpaceOnUse><rect width=20 height=20 fill=context-stroke /></marker><path d='M50 50H150' stroke='#f00' marker-start='url(#m)' /><path d='M50 100H150' stroke='#00f' marker-start='url(#m)' />");
        s.is(&[(60, 60, RED), (60, 110, BLUE)]);
        // CSS Transforms 1, 6: the transform attribute is a property like the others, which a style sheet may take away.
        let s = page("<style>.n{transform:none}</style><svg width=200 height=200 style='display:block'><rect class=n width=20 height=20 fill='#f00' transform='translate(50 0)'/><rect width=20 height=20 fill='#00f' transform='translate(50 50)'/></svg>");
        s.is(&[(10, 10, RED), (60, 10, WHITE), (60, 60, BLUE)]);
        // A class on the drawing colours what says currentColor in the sheet (the tag icons of GitHub).
        let s = page("<style>.octicon{fill:currentColor}.green{color:#0f0}</style><div class=green><svg class=octicon width=20 height=20 style='display:block'><path d='M0 0h20v20H0z'/></svg></div>");
        s.is(&[(10, 10, LIME)]);
    }

    #[test]
    fn copies_of_hidden_parts_follow_the_style_sheet() {
        // SVG 2, 5.6: the copy is styled as the original is by the page's rules, and inherits from the use element.
        let s = page("<style>.dot{fill:#f00} use.b{fill:#00f}</style><svg style='display:none'><defs><symbol id=s viewBox='0 0 10 10'><rect class=dot width=10 height=5 /><rect y=5 width=10 height=5 /></symbol></defs></svg><svg width=200 height=200><use class=b href='#s' width=100 height=100/></svg>");
        s.is(&[(50, 25, RED), (50, 75, BLUE), (150, 50, WHITE)]);
    }

    #[test]
    fn symbols_are_fitted_where_they_are_used() {
        // SVG 2, 5.5: a symbol is drawn only when used, and then fills the width and height of the use by its viewBox.
        let s = draw("<symbol id=s viewBox='0 0 10 10'><rect width=10 height=10 fill='#f00'/></symbol><use href='#s' x=50 y=50 width=100 height=100/>");
        assert_eq!(s.bounds(RED), Some((50, 50, 100, 100)));
        let s = draw("<symbol id=s viewBox='0 0 10 10'><rect width=30 height=10 fill='#f00'/></symbol><use xlink:href='#s' x=50 y=50 width=50 height=50/>");
        assert_eq!(s.bounds(RED), Some((50, 50, 50, 50)));
        // SVG 2, 5.9: of the children of a switch, the first whose tests pass is drawn and no other.
        let s = draw("<switch><rect width=50 height=50 fill='#f00' systemLanguage='xx'/><rect width=50 height=50 fill='#0f0'/><rect width=50 height=50 fill='#00f'/></switch>");
        s.is(&[(25, 25, LIME)]);
        // SVG 2, 8.9: how an inner drawing is fitted when its shape is not that of its view box.
        let inner = |how: &str| draw(&format!("<svg width=200 height=100 viewBox='0 0 10 10' preserveAspectRatio='{how}'><rect width=10 height=10 fill='#f00'/></svg>")).bounds(RED);
        assert_eq!(inner("xMinYMid meet"), Some((0, 0, 100, 100)));
        assert_eq!(inner("xMidYMid"), Some((50, 0, 100, 100)));
        assert_eq!(inner("xMaxYMax"), Some((100, 0, 100, 100)));
        assert_eq!(inner("xMidYMid slice"), Some((0, 0, 200, 100)));
        assert_eq!(inner("none"), Some((0, 0, 200, 100)));
    }

    #[test]
    fn markers_sit_on_the_corners_of_a_line() {
        // SVG 2, 13.7: a marker is drawn at the first, the middle and the last vertices, its reference point on the vertex.
        let s = draw("<marker id=m markerWidth=10 markerHeight=10 refX=5 refY=5 markerUnits=userSpaceOnUse><rect width=10 height=10 fill='#f00'/></marker><polyline points='20,20 100,20 100,100' fill=none stroke='#00f' stroke-width=2 marker-start='url(#m)' marker-mid='url(#m)' marker-end='url(#m)'/>");
        s.is(&[(17, 17, RED), (23, 23, RED), (97, 17, RED), (103, 23, RED), (97, 97, RED), (103, 103, RED), (60, 20, BLUE), (27, 27, WHITE), (60, 60, WHITE)]);
        // By default its units are the width of the stroke.
        let s = draw("<marker id=m markerWidth=3 markerHeight=3 refX=0 refY=1.5><rect width=3 height=3 fill='#f00'/></marker><line x1=20 y1=50 x2=100 y2=50 stroke-width=4 stroke='#00f' marker-end='url(#m)'/>");
        assert_eq!(s.bounds(RED), Some((100, 44, 12, 12)));
        // orient=auto turns it the way the line goes: here downwards.
        let down = |orient: &str| draw(&format!("<marker id=m markerWidth=10 markerHeight=2 refX=0 refY=1 markerUnits=userSpaceOnUse {orient}><rect width=10 height=2 fill='#f00'/></marker><line x1=50 y1=20 x2=50 y2=100 stroke='#00f' marker-end='url(#m)'/>")).bounds(RED);
        assert_eq!(down(""), Some((50, 99, 10, 2)));
        assert_eq!(down("orient=auto"), Some((49, 100, 2, 10)));
        assert_eq!(down("orient=180"), Some((40, 99, 10, 2)));
        // Its view box is fitted to its size, and what overflows that is cut off.
        let s = draw("<marker id=m viewBox='0 0 2 2' markerWidth=20 markerHeight=20 refX=1 refY=1 markerUnits=userSpaceOnUse><rect width=8 height=2 fill='#f00'/></marker><path d='M100,100 h1' stroke='#00f' marker-start='url(#m)'/>");
        assert_eq!(s.bounds(RED), Some((90, 90, 20, 20)));
        // The marker property in a style sheet sets all three.
        let s = page("<style>path{marker:url(#m)}</style><svg width=200 height=200><marker id=m markerWidth=10 markerHeight=10 refX=5 refY=5 markerUnits=userSpaceOnUse><rect width=10 height=10 fill='#f00'/></marker><path d='M20,20 H100 V100' fill=none /></svg>");
        s.is(&[(20, 20, RED), (100, 20, RED), (100, 100, RED)]);
    }

    #[test]
    fn text_is_anchored_and_placed_by_lists() {
        // SVG 2, 11.10.1: text-anchor says which end of the text sits on its position.
        let one = |how: &str| draw(&format!("<text x=100 y=100 font-size=40 fill='#f00' {how}>HHH</text>")).bounds(RED).expect("text");
        let (start, mid, end) = (one(""), one("text-anchor=middle"), one("style='text-anchor:end'"));
        assert!((100..110).contains(&start.0), "{start:?}");
        assert!((90..=100).contains(&(end.0 + end.2)), "{end:?}");
        assert!((96..=104).contains(&(mid.0 + mid.2 / 2)), "{mid:?}");
        // SVG 2, 11.5: lists of x and y place character by character; dx and dy move the pen.
        let b = draw("<text x='10 150' y=50 font-size=30 fill='#f00'>HH</text>").bounds(RED).unwrap();
        assert!(b.0 >= 10 && b.0 < 16 && b.0 + b.2 > 165, "{b:?}");
        let b = draw("<text x=10 y=50 font-size=30 fill='#f00'>H<tspan dy=60>H</tspan></text>").bounds(RED).unwrap();
        assert!(b.3 > 75 && b.3 < 90, "{b:?}");
        // Lines of text, as they are commonly made: each tspan back at the left, one step down.
        let b = draw("<text x=10 y=40 font-size=30 fill='#f00'><tspan x=10 dy=0>HH</tspan><tspan x=10 dy=50>HH</tspan></text>").bounds(RED).unwrap();
        let a = draw("<text x=10 y=40 font-size=30 fill='#f00'>HH</text>").bounds(RED).unwrap();
        assert!(b.2 == a.2 && b.3 == a.3 + 50, "{a:?} {b:?}");
        // rotate turns each letter about its own place: one turned a quarter hangs below the baseline.
        let b = draw("<text x=100 y=100 font-size=40 fill='#f00' rotate=90>H</text>").bounds(RED).unwrap();
        assert!(b.1 >= 100 && b.0 >= 99, "{b:?}");
        // textLength spreads the text to a length.
        let b = draw("<text x=10 y=50 font-size=20 fill='#f00' textLength=180>HHH</text>").bounds(RED).unwrap();
        assert!(b.2 > 150 && b.2 <= 182, "{b:?}");
        let b = draw("<text x=10 y=50 font-size=20 fill='#f00' textLength=180 lengthAdjust=spacingAndGlyphs>HHH</text>").bounds(RED).unwrap();
        assert!(b.2 > 155 && b.2 <= 182, "{b:?}");
    }

    #[test]
    fn text_sits_on_the_line_it_is_told_to() {
        // CSS Inline 3, 4.2 (dominant-baseline): which line of the letters lies on the position given.
        let one = |how: &str| draw(&format!("<text x=10 y=100 font-size=40 fill='#f00' {how}>H</text>")).bounds(RED).expect("text");
        let (plain, hanging, middle, central) = (one(""), one("dominant-baseline=hanging"), one("dominant-baseline=middle"), one("style='dominant-baseline:central'"));
        assert!(plain.1 + plain.3 <= 101 && plain.1 + plain.3 >= 98, "{plain:?}");
        assert!((95..=108).contains(&hanging.1), "{hanging:?}");
        assert!(middle.1 > plain.1 + 5 && middle.1 < hanging.1, "{middle:?}");
        assert!((93..=107).contains(&(central.1 + central.3 / 2)), "{central:?}");
        // baseline-shift raises a part of the text.
        let s = draw("<text x=10 y=100 font-size=40 fill='#00f'>H<tspan fill='#f00' baseline-shift=super>H</tspan></text>");
        assert!(s.bounds(RED).unwrap().1 + 5 < s.bounds(BLUE).unwrap().1);
    }

    #[test]
    fn text_follows_a_path() {
        // SVG 2, 11.8: the letters of a textPath stand along the path, each turned as the path runs.
        let b = draw("<defs><path id=p d='M100,20 V200'/></defs><text font-size=30 fill='#f00'><textPath href='#p'>HHH</textPath></text>").bounds(RED).unwrap();
        assert!(b.3 > 50 && b.2 < 35 && b.1 >= 20 && b.1 < 28 && b.0 >= 100, "{b:?}");
        let b = draw("<defs><path id=p d='M100,20 V200'/></defs><text font-size=30 fill='#f00'><textPath xlink:href='#p' startOffset=50>HHH</textPath></text>").bounds(RED).unwrap();
        assert!(b.1 >= 70 && b.1 < 78, "{b:?}");
        // A share of the path's length; and what falls off the end of the path is not drawn.
        let b = draw("<defs><path id=p d='M20,100 H120'/></defs><text font-size=30 fill='#f00'><textPath href='#p' startOffset='50%'>HHHHHHHH</textPath></text>").bounds(RED).unwrap();
        assert!(b.0 >= 70 && b.0 < 78 && b.0 + b.2 <= 121, "{b:?}");
        // Round a circle the letters end up on every side.
        let b = draw("<defs><path id=p d='M100,40 a60,60 0 1 1 -1,0'/></defs><text font-size=20 fill='#f00'><textPath href='#p'>HHHHHHHHHHHHHHHHHHHHHHHHHHHHHHHH</textPath></text>").bounds(RED).unwrap();
        assert!(b.2 > 130 && b.3 > 130, "{b:?}");
    }

    #[test]
    fn filters_flood_move_and_blur() {
        // Filter Effects 1, 8: the filter works in a region a tenth larger all round than the box of what it is on.
        let s = draw("<filter id=f><feFlood flood-color='#0f0'/></filter><rect x=50 y=50 width=100 height=100 fill='#f00' filter='url(#f)'/>");
        s.near(1, &[(100, 100, LIME), (42, 42, LIME), (157, 157, LIME), (37, 100, WHITE), (100, 163, WHITE)]);
        // In the units of the drawing, and on a group; outside the region nothing is left of the group.
        let s = draw("<filter id=f filterUnits=userSpaceOnUse x=0 y=0 width=100 height=200><feFlood flood-color='#0f0' flood-opacity='.5'/></filter><g filter='url(#f)'><rect x=50 width=100 height=50 fill='#f00'/></g>");
        s.near(2, &[(10, 150, (128, 255, 128)), (120, 25, WHITE)]);
        // A primitive may fill only a part of the region.
        let s = draw("<filter id=f><feFlood x=50 y=50 width=20 height=20 flood-color='#0f0'/></filter><rect x=40 y=40 width=100 height=100 fill='#f00' filter='url(#f)'/>");
        assert_eq!(s.bounds(LIME), Some((50, 50, 20, 20)));
        s.is(&[(100, 100, WHITE)]);
        // 15.20: feOffset moves the picture.
        let s = draw("<filter id=f x=0 y=0 width=2 height=2><feOffset dx=30 dy=20 /></filter><rect x=20 y=20 width=50 height=50 fill='#f00' filter='url(#f)'/>");
        assert_eq!(s.bounds(RED), Some((50, 40, 50, 50)));
        let s = draw("<filter id=f x=0 y=0 width=2 height=2 primitiveUnits=objectBoundingBox><feOffset dx='.5' dy=0 /></filter><rect x=20 y=20 width=50 height=50 fill='#f00' filter='url(#f)'/>");
        assert_eq!(s.bounds(RED), Some((45, 20, 50, 50)));
        // 15.17: feGaussianBlur spreads it, across and down or one way only.
        let s = draw("<filter id=f x=-1 y=-1 width=3 height=3><feGaussianBlur stdDeviation=5 /></filter><rect x=80 y=80 width=40 height=40 fill='#00f' filter='url(#f)'/>");
        s.near(3, &[(100, 100, BLUE), (55, 100, WHITE)]);
        for (x, y) in [(74, 100), (100, 74), (126, 100), (100, 126)] {
            let p = s.px(x, y);
            assert!(p.2 == 255 && p.0 > 190 && p.0 < 245 && p.0 == p.1, "{p:?}");
        }
        let s = draw("<filter id=f x=-1 y=-1 width=3 height=3><feGaussianBlur stdDeviation='5 0'/></filter><rect x=80 y=80 width=40 height=40 fill='#00f' filter='url(#f)'/>");
        assert!(s.px(74, 100).0 < 245);
        s.is(&[(100, 74, WHITE), (100, 82, BLUE)]);
    }

    #[test]
    fn filters_change_colours() {
        // Filter Effects 1, 15.10: feColorMatrix; and 5: colours are reckoned in linear light unless the filter says otherwise.
        let on = |f: &str| draw(&format!("<filter id=f {f}</filter><rect width=100 height=100 fill='#f00' filter='url(#f)'/>"));
        on("><feColorMatrix values='0 0 0 0 0  1 0 0 0 0  0 0 0 0 0  0 0 0 1 0'/>").near(1, &[(50, 50, LIME)]);
        on("><feColorMatrix type=saturate values=0 />").near(3, &[(50, 50, (127, 127, 127))]);
        on("color-interpolation-filters=sRGB><feColorMatrix type=saturate values=0 />").near(2, &[(50, 50, (54, 54, 54))]);
        on("><feColorMatrix type=hueRotate values=120 />").near(3, &[(50, 50, (0, 178, 0))]);
        // 15.11: feComponentTransfer.
        on("><feComponentTransfer><feFuncR type=linear slope=0 /><feFuncG type=linear slope=0 intercept=1 /></feComponentTransfer>").near(1, &[(50, 50, LIME)]);
        on("><feComponentTransfer><feFuncR type=table tableValues='1 0'/><feFuncB type=discrete tableValues='1 1'/></feComponentTransfer>").near(1, &[(50, 50, BLUE)]);
        // 15.12 and 15.8: feComposite and feBlend take two pictures.
        let s = on("><feFlood flood-color='#0f0' result=a /><feComposite in=a in2=SourceAlpha operator=in />");
        s.near(1, &[(50, 50, LIME), (104, 50, WHITE)]);
        let s = on("><feFlood flood-color='#0f0' result=a /><feComposite in=a in2=SourceGraphic operator=out />");
        s.near(1, &[(50, 50, WHITE), (104, 50, LIME)]);
        let s = on("><feFlood flood-color='#0f0' flood-opacity='.5' result=a /><feComposite in=SourceGraphic in2=a operator=arithmetic k2=1 k3=1 />");
        s.near(2, &[(50, 50, (255, 188, 0)), (104, 50, (128, 255, 128))]);
        let s = draw("<filter id=f><feFlood flood-color='#ff0' result=y /><feBlend in=SourceGraphic in2=y mode=multiply /></filter><rect width=100 height=100 fill='#0ff' filter='url(#f)'/>");
        s.near(1, &[(50, 50, LIME), (104, 50, YELLOW)]);
    }

    #[test]
    fn filters_make_shadows_and_change_shapes() {
        // Filter Effects 1, 15.19: feMerge lays pictures one on another; with an offset copy of the alpha that is a shadow.
        let s = draw("<filter id=f x='-.5' y='-.5' width=2 height=2><feGaussianBlur in=SourceAlpha stdDeviation=0 /><feOffset dx=20 dy=20 result=o /><feMerge><feMergeNode in=o /><feMergeNode in=SourceGraphic /></feMerge></filter><rect x=50 y=50 width=50 height=50 fill='#f00' filter='url(#f)'/>");
        s.near(1, &[(60, 60, RED), (95, 95, RED), (110, 110, BLACK), (110, 60, WHITE), (125, 125, WHITE)]);
        // 15.16: feDropShadow does that in one.
        let s = draw("<filter id=f x='-.5' y='-.5' width=2 height=2><feDropShadow dx=20 dy=20 stdDeviation=0 flood-color='#00f'/></filter><rect x=50 y=50 width=50 height=50 fill='#f00' filter='url(#f)'/>");
        s.near(1, &[(60, 60, RED), (110, 110, BLUE), (110, 60, WHITE)]);
        // CSS filter functions work on a shape too.
        let s = draw("<rect x=50 y=50 width=50 height=50 fill='#f00' style='filter:drop-shadow(20px 20px 0 #00f)'/>");
        s.near(1, &[(60, 60, RED), (110, 110, BLUE), (110, 60, WHITE)]);
        // 15.21: feMorphology thickens or thins.
        let thick = draw("<filter id=f x='-.5' y='-.5' width=2 height=2><feMorphology operator=dilate radius=5 /></filter><rect x=50 y=50 width=50 height=50 fill='#f00' filter='url(#f)'/>");
        assert_eq!(thick.bounds(RED), Some((45, 45, 60, 60)));
        let thin = draw("<filter id=f><feMorphology radius='5 10'/></filter><rect x=50 y=50 width=50 height=50 fill='#f00' filter='url(#f)'/>");
        assert_eq!(thin.bounds(RED), Some((55, 60, 40, 30)));
        // 15.13: feDisplacementMap moves each pixel by what a second picture says: here all of them, 20 left and 20 down.
        let s = draw("<filter id=f x=-1 y=-1 width=3 height=3><feFlood flood-color='#f00' result=m /><feDisplacementMap in=SourceGraphic in2=m scale=40 xChannelSelector=R yChannelSelector=G /></filter><rect x=50 y=50 width=50 height=50 fill='#00f' filter='url(#f)'/>");
        assert_eq!(s.bounds(BLUE), Some((30, 70, 50, 50)));
        // 15.9: a kernel with one in the middle leaves the picture as it was.
        let s = draw("<filter id=f><feConvolveMatrix order=3 kernelMatrix='0 0 0 0 1 0 0 0 0'/></filter><rect x=50 y=50 width=50 height=50 fill='#f00' filter='url(#f)'/>");
        assert_eq!(s.bounds(RED), Some((50, 50, 50, 50)));
    }

    #[test]
    fn filters_make_noise_and_light() {
        // Filter Effects 1, 15.29: feTurbulence fills the region with noise, the same every time.
        let noise = || draw("<filter id=f><feTurbulence type=fractalNoise baseFrequency='.05' numOctaves=2 /></filter><rect x=20 y=20 width=100 height=100 filter='url(#f)'/>");
        let (a, b) = (noise(), noise());
        let seen: std::collections::HashSet<_> = (20..120).step_by(7).map(|x| a.px(x, 60)).collect();
        assert!(seen.len() > 5, "{seen:?}");
        assert!((20..120).step_by(7).all(|x| a.px(x, 60) == b.px(x, 60)));
        a.is(&[(140, 60, WHITE)]);
        // 15.14: light from straight above on a flat surface lights it evenly, in the colour of the light.
        let s = draw("<filter id=f><feDiffuseLighting lighting-color='#0f0'><feDistantLight elevation=90 /></feDiffuseLighting></filter><rect x=50 y=50 width=50 height=50 filter='url(#f)'/>");
        s.near(2, &[(75, 75, LIME)]);
        // 15.28: feTile repeats a part of a picture over the region.
        let s = draw("<filter id=f x=0 y=0 width=1 height=1><feFlood x=0 y=0 width=10 height=20 flood-color='#f00'/><feOffset x=0 y=0 width=20 height=20 /><feTile /></filter><rect width=100 height=100 fill='#00f' filter='url(#f)'/>");
        s.near(1, &[(5, 5, RED), (15, 5, WHITE), (25, 50, RED), (35, 50, WHITE), (85, 95, RED), (95, 95, WHITE)]);
    }

    #[test]
    fn gradients_are_turned_spread_and_handed_on() {
        // SVG 2, 13.3: gradientTransform turns the gradient: here from across to down.
        let s = draw("<linearGradient id=g gradientTransform='rotate(90)'><stop offset=0 stop-color='#f00'/><stop offset=1 stop-color='#00f'/></linearGradient><rect width=100 height=100 fill='url(#g)'/>");
        s.near(12, &[(50, 2, RED), (50, 97, BLUE)]);
        assert!(s.px(3, 50).0.abs_diff(s.px(96, 50).0) < 6);
        // spreadMethod says what lies beyond its ends.
        let s = draw("<linearGradient id=g x2='.25' spreadMethod=reflect><stop offset=0 stop-color='#f00'/><stop offset=1 stop-color='#00f'/></linearGradient><rect width=200 height=100 fill='url(#g)'/>");
        s.near(16, &[(1, 50, RED), (49, 50, BLUE), (99, 50, RED), (149, 50, BLUE)]);
        let s = draw("<linearGradient id=g x2='.25' spreadMethod=repeat><stop offset=0 stop-color='#f00'/><stop offset=1 stop-color='#00f'/></linearGradient><rect width=200 height=100 fill='url(#g)'/>");
        s.near(16, &[(1, 50, RED), (48, 50, BLUE), (52, 50, RED), (98, 50, BLUE)]);
        // gradientUnits=userSpaceOnUse: its ends are places in the drawing, not shares of the shape.
        let s = draw("<linearGradient id=g gradientUnits=userSpaceOnUse x1=0 x2=200><stop offset=0 stop-color='#f00'/><stop offset=1 stop-color='#00f'/></linearGradient><rect x=100 width=100 height=100 fill='url(#g)'/>");
        s.near(8, &[(101, 50, (127, 0, 128)), (198, 50, BLUE)]);
        // A gradient takes the stops and settings it lacks from the one it refers to.
        let s = draw("<linearGradient id=a x2=0 y2=1><stop offset=0 stop-color='#0f0'/><stop offset='.5' stop-color='#0f0'/><stop offset='.5' stop-color='#00f'/></linearGradient><linearGradient id=b href='#a'/><radialGradient id=c xlink:href='#b'/><rect width=100 height=100 fill='url(#b)'/><rect x=100 width=10 height=10 fill='url(#c)'/>");
        s.is(&[(50, 25, LIME), (10, 75, BLUE), (90, 75, BLUE)]);
        s.near(40, &[(105, 5, LIME)]);
        // A stop may be partly see-through.
        draw("<linearGradient id=g><stop offset=0 stop-color='#000' stop-opacity='.5'/><stop offset=1 stop-color='#000' style='stop-opacity:.5'/></linearGradient><rect width=100 height=100 fill='url(#g)'/>").near(2, &[(50, 50, (128, 128, 128))]);
    }

    #[test]
    fn patterns_and_masks_have_units() {
        // SVG 2, 13.4: patternTransform moves the tiles.
        let s = draw("<pattern id=p width=20 height=20 patternUnits=userSpaceOnUse patternTransform='translate(10 0)'><rect width=10 height=20 fill='#f00'/></pattern><rect width=200 height=100 fill='url(#p)'/>");
        s.is(&[(15, 50, RED), (25, 50, WHITE), (5, 50, WHITE), (35, 50, RED)]);
        // patternContentUnits=objectBoundingBox: what is in the tile is measured in shares of the shape.
        let s = draw("<pattern id=p width='.5' height='.5' patternContentUnits=objectBoundingBox><rect width='.25' height='.5' fill='#f00'/></pattern><rect width=100 height=100 fill='url(#p)'/>");
        s.is(&[(10, 10, RED), (35, 10, WHITE), (60, 10, RED), (85, 60, WHITE)]);
        // CSS Masking 1, 7.1: a mask shows by its brightness, or by its alpha alone if mask-type says so.
        let masked = |how: &str| draw(&format!("<mask id=m {how}><rect width=50 height=100 fill='#000'/><rect x=50 width=50 height=100 fill='#fff'/></mask><rect width=200 height=100 fill='#f00' mask='url(#m)'/>"));
        masked("").is(&[(25, 50, WHITE), (75, 50, RED), (150, 50, WHITE)]);
        masked("mask-type=alpha").is(&[(25, 50, RED), (75, 50, RED), (150, 50, WHITE)]);
        masked("style='mask-type:alpha'").is(&[(25, 50, RED)]);
        // maskContentUnits=objectBoundingBox, and the mask's own region.
        let s = draw("<mask id=m maskContentUnits=objectBoundingBox><rect width='.5' height=1 fill='#fff'/></mask><rect x=100 width=100 height=100 fill='#f00' mask='url(#m)'/>");
        s.is(&[(125, 50, RED), (175, 50, WHITE)]);
        let s = draw("<mask id=m x=0 y=0 width='.5' height=1><rect width=200 height=200 fill='#fff'/></mask><rect width=100 height=100 fill='#f00' mask='url(#m)'/>");
        s.is(&[(25, 50, RED), (75, 50, WHITE)]);
    }

    #[test]
    fn strokes_have_corners_order_and_units() {
        // SVG 2, 13.5.6: a corner sharper than stroke-miterlimit allows is cut off.
        let tip = |how: &str| draw(&format!("<path d='M20,100 L100,20 L180,100' fill=none stroke='#f00' stroke-width=20 {how} />")).bounds(RED).unwrap().1;
        let tips = [tip(""), tip("stroke-miterlimit=1"), tip("stroke-linejoin=bevel"), tip("style='stroke-miterlimit:1'")];
        assert!(tips[0] <= 9 && tips[1..].iter().all(|t| (12..=14).contains(t)), "{tips:?}");
        assert!((9..=11).contains(&tip("stroke-linejoin=round")));
        // 13.9: paint-order may put the stroke under the fill.
        draw("<rect x=50 y=50 width=100 height=100 fill='#f00' stroke='#00f' stroke-width=20 />").is(&[(55, 100, BLUE), (45, 100, BLUE), (100, 100, RED)]);
        draw("<rect x=50 y=50 width=100 height=100 fill='#f00' stroke='#00f' stroke-width=20 paint-order=stroke />").is(&[(55, 100, RED), (45, 100, BLUE)]);
        draw("<rect x=50 y=50 width=100 height=100 fill='#f00' stroke='#00f' stroke-width=20 style='paint-order:stroke fill'/>").is(&[(55, 100, RED), (45, 100, BLUE)]);
        // 13.10: with vector-effect=non-scaling-stroke the stroke keeps its width however the shape is scaled.
        let s = draw("<g transform='scale(10)'><line x1=0 y1=5 x2=20 y2=5 stroke='#f00' stroke-width=2 vector-effect=non-scaling-stroke /></g>");
        assert_eq!(s.bounds(RED), Some((0, 49, 200, 2)));
        // CSS Values: lengths have units, and percentages are of the drawing's size.
        let s = draw("<rect width='50%' height='10mm' fill='#f00'/><rect y=100 width='2em' height='1in' font-size=20 fill='#00f'/>");
        assert!(matches!(s.bounds(RED), Some((0, 0, 100, 37 | 38))), "{:?}", s.bounds(RED));
        assert_eq!(s.bounds(BLUE), Some((0, 100, 40, 96)));
    }
}
