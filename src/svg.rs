//! SVG: turns an `<svg>` element (in a page, or a file used as an image) into pixels.
//! Covers what icons, logos and illustrations use: paths, basic shapes, fills, strokes and dashes,
//! gradients, patterns, clipping, masks, text, pictures, transforms, groups, `<use>` and a view box.
//! Not covered: filters, markers, text along a path.

use crate::css::{parse_color, tokenize, Color, Display};
use crate::dom::{Dom, NodeData, NodeId};
use crate::font::Fonts;
use crate::layout::Image;
use crate::style::StyleTree;
use crate::vector::{ellipse, numbers, path, stroke, Along, Cap, Join, Mat, Op, Pen, Pt, Ramp, Raster, Source, Spread, Tile};
use crate::map::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

/// A length attribute: a number, with an optional unit; percentages are of `whole`.
fn length(s: Option<&str>, whole: f32) -> Option<f32> {
    let s = s?.trim();
    let n = *numbers(s).first()?;
    Some(if s.ends_with('%') {
        n * whole / 100.0
    } else if s.ends_with("em") {
        n * 16.0
    } else if s.ends_with("pt") {
        n * 4.0 / 3.0
    } else {
        n
    })
}

fn transform(s: &str) -> Mat {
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

// ───────────────────────────── the tree ─────────────────────────────

#[derive(Clone, PartialEq)]
enum Fill {
    Color(Color),
    /// A gradient or pattern, by id.
    Server(Rc<str>),
}

/// What an element hands down to those in it.
#[derive(Clone)]
struct Paint {
    fill: Fill,
    stroke: Fill,
    evenodd: bool,
    fill_opacity: f32,
    stroke_opacity: f32,
    pen: Pen,
    families: Rc<[String]>,
    size: f32,
    weight: u16,
    italic: bool,
    /// Where text sits on its point: 0 starts there, 1 ends there.
    anchor: f32,
}

struct Cx<'a> {
    dom: &'a Dom,
    styles: Option<&'a StyleTree>,
    fonts: &'a mut Fonts,
    /// What `currentColor` means.
    color: Color,
    view: (f32, f32),
    out: Raster,
    clip: Option<Rc<Vec<u8>>>,
}

/// The id in `url(#id)`.
fn reference(v: &str) -> Option<&str> {
    let rest = v.trim().strip_prefix("url(")?;
    let inner = rest[..rest.find(')')?].trim().trim_matches(['"', '\'']);
    inner.split_once('#').map(|(_, id)| id)
}

fn color_attr(v: &str, current: Color) -> Option<Color> {
    let v = v.trim();
    if v.eq_ignore_ascii_case("none") {
        return Some(Color::TRANSPARENT);
    }
    if v.eq_ignore_ascii_case("currentcolor") {
        return Some(current);
    }
    let toks = tokenize(v);
    let t = toks.iter().find(|t| !matches!(t, crate::css::Tok::Ws))?;
    parse_color(t).map(|c| c.unwrap_or(current))
}

fn fill_attr(v: &str, current: Color) -> Option<Fill> {
    match reference(v) {
        Some(id) => Some(Fill::Server(id.into())),
        None => color_attr(v, current).map(Fill::Color),
    }
}

fn by_id(dom: &Dom, id: &str) -> Option<NodeId> {
    if id.is_empty() {
        return None;
    }
    (0..dom.nodes.len()).find(|&n| dom.element(n).is_some_and(|e| e.id.as_deref() == Some(id)))
}

/// A presentation attribute, or the same property in the element's `style` attribute.
fn own<'a>(e: &'a crate::dom::Element, name: &str) -> Option<&'a str> {
    if let Some(style) = e.attr("style") {
        for d in style.split(';') {
            if let Some((k, v)) = d.split_once(':') {
                if k.trim().eq_ignore_ascii_case(name) {
                    return Some(v.trim());
                }
            }
        }
    }
    e.attr(name)
}

fn href(e: &crate::dom::Element) -> &str {
    e.attr("href").or(e.attr("xlink:href")).unwrap_or("")
}

fn faded(c: Color, by: f32) -> Color {
    Color { a: (c.a as f32 * by).round().clamp(0.0, 255.0) as u8, ..c }
}

impl Paint {
    /// Take what the element says for itself.
    fn read(&mut self, e: &crate::dom::Element, st: Option<&crate::style::Style>, current: Color, view: (f32, f32)) {
        match st {
            Some(s) => {
                let of = |i: usize, c: Color| s.servers[i].clone().map_or(Fill::Color(c), Fill::Server);
                self.fill = of(0, s.fill);
                self.stroke = of(1, s.stroke);
                self.pen.width = s.stroke_width;
                self.evenodd = s.fill_evenodd;
                (self.families, self.size, self.weight, self.italic) = (s.font_family.clone(), s.font_size, s.font_weight, s.italic);
            }
            None => {
                if let Some(c) = own(e, "fill").and_then(|v| fill_attr(v, current)) {
                    self.fill = c;
                }
                if let Some(c) = own(e, "stroke").and_then(|v| fill_attr(v, current)) {
                    self.stroke = c;
                }
                if let Some(w) = length(own(e, "stroke-width"), view.0) {
                    self.pen.width = w;
                }
                if let Some(r) = own(e, "fill-rule") {
                    self.evenodd = r == "evenodd";
                }
                if let Some(f) = own(e, "font-family") {
                    self.families = f.split(',').map(|f| f.trim().trim_matches(['"', '\'']).to_lowercase()).collect();
                }
                if let Some(s) = length(own(e, "font-size"), self.size) {
                    self.size = s;
                }
                match own(e, "font-weight") {
                    Some("bold") => self.weight = 700,
                    Some("normal") => self.weight = 400,
                    Some(w) => self.weight = w.parse().unwrap_or(self.weight),
                    None => {}
                }
                if let Some(s) = own(e, "font-style") {
                    self.italic = s != "normal";
                }
            }
        }
        if let Some(o) = own(e, "fill-opacity").and_then(|v| length(Some(v), 1.0)) {
            self.fill_opacity = o.clamp(0.0, 1.0);
        }
        if let Some(o) = own(e, "stroke-opacity").and_then(|v| length(Some(v), 1.0)) {
            self.stroke_opacity = o.clamp(0.0, 1.0);
        }
        match own(e, "stroke-linecap") {
            Some("butt") => self.pen.cap = Cap::Butt,
            Some("round") => self.pen.cap = Cap::Round,
            Some("square") => self.pen.cap = Cap::Square,
            _ => {}
        }
        match own(e, "stroke-linejoin") {
            Some("miter") => self.pen.join = Join::Miter,
            Some("round") => self.pen.join = Join::Round,
            Some("bevel") => self.pen.join = Join::Bevel,
            _ => {}
        }
        if let Some(l) = length(own(e, "stroke-miterlimit"), 1.0) {
            self.pen.miter = l;
        }
        if let Some(d) = own(e, "stroke-dasharray") {
            let d = numbers(d);
            self.pen.dash = if d.iter().all(|&v| v >= 0.0) && d.iter().sum::<f32>() > 0.0 { d } else { Vec::new() };
        }
        if let Some(o) = length(own(e, "stroke-dashoffset"), view.0) {
            self.pen.dash_offset = o;
        }
        match own(e, "text-anchor") {
            Some("start") => self.anchor = 0.0,
            Some("middle") => self.anchor = 0.5,
            Some("end") => self.anchor = 1.0,
            _ => {}
        }
    }
}

/// The smallest rectangle around some lines: left, top, width, height.
fn bounds(contours: &[(Vec<Pt>, bool)]) -> (f32, f32, f32, f32) {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in contours.iter().flat_map(|c| &c.0) {
        (x0, y0, x1, y1) = (x0.min(p.0), y0.min(p.1), x1.max(p.0), y1.max(p.1));
    }
    if x1 < x0 { (0.0, 0.0, 0.0, 0.0) } else { (x0, y0, x1 - x0, y1 - y0) }
}

/// The gradient or pattern with this id, for a shape with these bounds drawn by `m`.
fn server(cx: &mut Cx, id: &str, area: (f32, f32, f32, f32), m: Mat, depth: usize) -> Option<Source> {
    let dom = cx.dom;
    // It may leave some of itself to another it refers to.
    let mut chain = Vec::new();
    let mut at = by_id(dom, id);
    while let Some(n) = at.filter(|n| !chain.contains(n) && chain.len() < 8) {
        chain.push(n);
        at = href(dom.element(n)?).strip_prefix('#').and_then(|id| by_id(dom, id));
    }
    let of = |name: &str| chain.iter().find_map(|&n| dom.element(n)?.attr(name));
    let own_box = Mat::shift(area.0, area.1).then(&Mat::stretch(area.2, area.3));
    let tag = dom.tag(*chain.first()?).to_ascii_lowercase();
    if tag == "pattern" {
        let boxed = of("patternUnits") != Some("userSpaceOnUse");
        let (whole, unit) = if boxed { ((1.0, 1.0), own_box) } else { (cx.view, Mat::ID) };
        let len = |name: &str, whole: f32| length(of(name), whole).unwrap_or(0.0);
        let (x, y, w, h) = (len("x", whole.0), len("y", whole.1), len("width", whole.0), len("height", whole.1));
        // The tile in the shape's own units.
        let ((x, y), (w, h)) = (unit.apply((x, y)), if boxed { (w * area.2, h * area.3) } else { (w, h) });
        if !(w > 0.0 && h > 0.0) || depth > 8 {
            return None;
        }
        let place = m.then(&of("patternTransform").map_or(Mat::ID, transform));
        let k = place.scale();
        let (pw, ph) = ((w * k).ceil().clamp(1.0, 2048.0), (h * k).ceil().clamp(1.0, 2048.0));
        let holder = *chain.iter().find(|&&n| dom.nodes[n].children.iter().any(|&c| dom.element(c).is_some()))?;
        let mut inner = Mat::stretch(pw / w, ph / h);
        let e = chain.iter().filter_map(|&n| dom.element(n)).find(|e| view_box(e).is_some());
        if let Some(e) = e {
            inner = inner.then(&view_matrix(e, w, h));
        } else if of("patternContentUnits") == Some("objectBoundingBox") {
            inner = inner.then(&Mat::stretch(area.2, area.3));
        } else {
            inner = inner.then(&Mat::shift(-x, -y));
        }
        let tile = apart(cx, holder, inner, (pw as usize, ph as usize), depth + 1);
        let img = Rc::new(Image::new(pw as u32, ph as u32, tile.px));
        let m = place.then(&Mat::shift(x, y)).then(&Mat::stretch(w / pw, h / ph));
        return Tile::new(img, m, (true, true), true).map(Source::Tile);
    }
    if !tag.ends_with("gradient") {
        return None;
    }
    let mut stops: Vec<(f32, Color)> = Vec::new();
    let holder = chain.iter().find(|&&n| dom.nodes[n].children.iter().any(|&c| dom.tag(c) == "stop"))?;
    for &c in &dom.nodes[*holder].children {
        let Some(e) = dom.element(c).filter(|e| e.tag == "stop") else { continue };
        let color = own(e, "stop-color").and_then(|v| color_attr(v, cx.color)).unwrap_or(Color::BLACK);
        let o = length(own(e, "stop-opacity"), 1.0).unwrap_or(1.0).clamp(0.0, 1.0);
        let at = length(own(e, "offset"), 1.0).unwrap_or(0.0).clamp(0.0, 1.0);
        stops.push((at.max(stops.last().map_or(0.0, |s| s.0)), faded(color, o)));
    }
    let boxed = of("gradientUnits") != Some("userSpaceOnUse");
    let (whole, unit) = if boxed { ((1.0, 1.0), own_box) } else { (cx.view, Mat::ID) };
    if boxed && (area.2 == 0.0 || area.3 == 0.0) {
        return None;
    }
    let len = |name: &str, whole: f32, or: f32| length(of(name), whole).unwrap_or(or * whole);
    let along = if tag.starts_with("linear") {
        Along::Line((len("x1", whole.0, 0.0), len("y1", whole.1, 0.0)), (len("x2", whole.0, 1.0), len("y2", whole.1, 0.0)))
    } else {
        let mean = ((whole.0 * whole.0 + whole.1 * whole.1) / 2.0).sqrt();
        let (c, r) = ((len("cx", whole.0, 0.5), len("cy", whole.1, 0.5)), len("r", mean, 0.5));
        let mut f = (length(of("fx"), whole.0).unwrap_or(c.0), length(of("fy"), whole.1).unwrap_or(c.1));
        // The focus stays inside the circle.
        let d = crate::vector::dist(f, c);
        if d > r * 0.999 {
            f = (c.0 + (f.0 - c.0) * r * 0.999 / d, c.1 + (f.1 - c.1) * r * 0.999 / d);
        }
        Along::Circles(f, length(of("fr"), mean).unwrap_or(0.0), c, r)
    };
    let last = stops.last()?.1;
    let nothing = match along {
        Along::Line(a, b) => a == b,
        Along::Circles(.., r) => r <= 0.0,
        Along::Turn(..) => false,
    };
    if nothing || stops.len() == 1 {
        return Some(Source::Color(last));
    }
    let spread = match of("spreadMethod") {
        Some("repeat") => Spread::Repeat,
        Some("reflect") => Spread::Reflect,
        _ => Spread::Pad,
    };
    let back = m.then(&unit).then(&of("gradientTransform").map_or(Mat::ID, transform)).inverse()?;
    Some(Source::Ramp(Ramp { along, stops, spread, back }))
}

/// Draw what is in an element on a surface of its own.
fn apart(cx: &mut Cx, node: NodeId, m: Mat, size: (usize, usize), depth: usize) -> Raster {
    let old = (std::mem::replace(&mut cx.out, Raster::new(size.0, size.1)), cx.clip.take(), cx.styles.take());
    let mut paint = plain();
    if let Some(e) = cx.dom.element(node) {
        paint.read(e, None, cx.color, cx.view);
    }
    for &c in &cx.dom.nodes[node].children {
        walk(cx, c, m, 1.0, &paint, true, depth + 1);
    }
    (cx.clip, cx.styles) = (old.1, old.2);
    std::mem::replace(&mut cx.out, old.0)
}

fn plain() -> Paint {
    Paint {
        fill: Fill::Color(Color::BLACK),
        stroke: Fill::Color(Color::TRANSPARENT),
        evenodd: false,
        fill_opacity: 1.0,
        stroke_opacity: 1.0,
        pen: Pen { miter: 4.0, ..Pen::default() },
        families: Rc::from(vec!["serif".to_string()]),
        size: 16.0,
        weight: 400,
        italic: false,
        anchor: 0.0,
    }
}

/// Fill and stroke lines given in the shape's own units.
fn draw_shape(cx: &mut Cx, contours: &[(Vec<Pt>, bool)], m: Mat, opacity: f32, paint: &Paint, line: bool, depth: usize) {
    let area = bounds(contours);
    let map = |polys: Vec<Vec<Pt>>| -> Vec<Vec<Pt>> { polys.into_iter().map(|c| c.into_iter().map(|p| m.apply(p)).collect()).collect() };
    let source = |cx: &mut Cx, f: &Fill| match f {
        Fill::Color(c) if c.a == 0 => None,
        Fill::Color(c) => Some(Source::Color(*c)),
        Fill::Server(id) => server(cx, id, area, m, depth),
    };
    if !line {
        if let Some(src) = source(cx, &paint.fill) {
            let polys = map(contours.iter().map(|c| c.0.clone()).collect());
            cx.out.fill(&polys, paint.evenodd, &src, opacity * paint.fill_opacity, cx.clip.as_ref().map(|c| &c[..]), Op::SourceOver);
        }
    }
    if paint.pen.width > 0.0 {
        if let Some(src) = source(cx, &paint.stroke) {
            // Hairlines are drawn a little wider and fainter instead of vanishing.
            let k = m.scale();
            let thin = (paint.pen.width * k / 0.35).min(1.0);
            let pen = Pen { width: paint.pen.width / thin.max(1e-3), ..paint.pen.clone() };
            let polys = map(stroke(contours, &pen, k));
            cx.out.fill(&polys, false, &src, opacity * paint.stroke_opacity * thin, cx.clip.as_ref().map(|c| &c[..]), Op::SourceOver);
        }
    }
}

/// A stretch of text in one style.
struct Run {
    contours: Vec<(Vec<Pt>, bool)>,
    /// Glyphs in colours of their own.
    pics: Vec<crate::font::Pic>,
    paint: Paint,
    opacity: f32,
}

/// Where the next letter goes, while text is laid out.
struct Line {
    at: Pt,
    /// Where the text that is anchored together starts, and its first run.
    start: (f32, usize),
    anchor: f32,
    /// Whether a space now would be one too many.
    spaced: bool,
    runs: Vec<Run>,
}

impl Line {
    /// Move the text since the last fixed point to where its anchor wants it.
    fn settle(&mut self) {
        let by = (self.at.0 - self.start.0) * self.anchor;
        for r in &mut self.runs[self.start.1..] {
            r.contours.iter_mut().flat_map(|c| &mut c.0).for_each(|p| p.0 -= by);
            r.pics.iter_mut().for_each(|p| p.at.0 -= by);
        }
        self.start = (self.at.0, self.runs.len());
    }
}

fn text(cx: &mut Cx, node: NodeId, scale: f32, paint: &Paint, opacity: f32, line: &mut Line, depth: usize) {
    let dom = cx.dom;
    let Some(e) = dom.element(node) else { return };
    if depth > 24 {
        return;
    }
    let (vw, vh) = cx.view;
    let first = |name: &str, whole: f32| length(e.attr(name), whole);
    if e.attr("x").is_some() || e.attr("y").is_some() {
        line.settle();
        line.at = (first("x", vw).unwrap_or(line.at.0), first("y", vh).unwrap_or(line.at.1));
        line.start.0 = line.at.0;
        line.anchor = paint.anchor;
    }
    line.at.0 += first("dx", vw).unwrap_or(0.0);
    line.at.1 += first("dy", vh).unwrap_or(0.0);
    let stack = cx.fonts.resolve(&paint.families, paint.weight, paint.italic);
    let face = cx.fonts.face(stack);
    let drop = match own(e, "dominant-baseline").or(own(e, "alignment-baseline")) {
        Some("middle") => 0.25,
        Some("central") => (face.ascent - face.descent) / 2.0,
        Some("hanging" | "text-before-edge" | "text-top") => face.ascent * 0.8,
        _ => 0.0,
    } * paint.size;
    let spacing = length(own(e, "letter-spacing"), 0.0).unwrap_or(0.0);
    for &c in &dom.nodes[node].children {
        match &dom.nodes[c].data {
            NodeData::Text(t) => {
                let mut words = String::new();
                for ch in t.chars() {
                    if ch.is_ascii_whitespace() {
                        if !line.spaced {
                            words.push(' ');
                        }
                        line.spaced = true;
                    } else {
                        words.push(ch);
                        line.spaced = false;
                    }
                }
                let (mut contours, mut pics) = (Vec::new(), Vec::new());
                line.at.0 += cx.fonts.shape(stack, paint.size, &words, (line.at.0, line.at.1 + drop), spacing, scale, &mut contours, &mut pics);
                line.runs.push(Run { contours, pics, paint: paint.clone(), opacity });
            }
            NodeData::Element(ce) if matches!(ce.tag.as_str(), "tspan" | "a" | "textPath" | "textpath") => {
                let st = cx.styles.and_then(|s| s.styles.get(c).cloned().flatten());
                if st.as_ref().is_some_and(|s| s.display == Display::None) {
                    continue;
                }
                let mut inner = paint.clone();
                inner.read(ce, st.as_deref(), st.as_ref().map_or(cx.color, |s| s.color), cx.view);
                let o = length(own(ce, "opacity"), 1.0).unwrap_or(1.0).clamp(0.0, 1.0);
                text(cx, c, scale, &inner, opacity * o, line, depth + 1);
            }
            _ => {}
        }
    }
}

fn walk(cx: &mut Cx, node: NodeId, m: Mat, opacity: f32, inherited: &Paint, via_use: bool, depth: usize) {
    if depth > 24 {
        return;
    }
    let dom = cx.dom;
    let Some(e) = dom.element(node) else { return };
    let tag = e.tag.as_str();
    if !matches!(tag, "g" | "a" | "switch" | "svg" | "use" | "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon" | "text" | "image") && !(via_use && tag == "symbol") {
        return;
    }
    // The computed style, unless the element sits in a part of the page that is not displayed.
    let st = cx.styles.and_then(|s| s.styles.get(node).cloned().flatten()).filter(|s| s.display != Display::None);
    if st.is_none() && !via_use && cx.styles.is_some() {
        return;
    }
    if own(e, "display").is_some_and(|d| d == "none") || own(e, "visibility").is_some_and(|d| d == "hidden") {
        return;
    }
    let mut paint = inherited.clone();
    let current = st.as_ref().map(|s| s.color).unwrap_or(cx.color);
    paint.read(e, st.as_deref(), current, cx.view);
    let own_opacity = match &st {
        Some(s) => s.opacity,
        None => own(e, "opacity").and_then(|v| length(Some(v), 1.0)).unwrap_or(1.0),
    };
    let opacity = opacity * own_opacity.clamp(0.0, 1.0);
    if opacity <= 0.003 {
        return;
    }
    let m = match e.attr("transform") {
        Some(t) => m.then(&transform(t)),
        None => m,
    };
    // Clips and masks: what they let through is worked out on a surface of its own.
    let outer = cx.clip.clone();
    for name in ["clip-path", "mask"] {
        let Some(t) = own(e, name).and_then(reference).and_then(|id| by_id(dom, id)) else { continue };
        let Some(te) = dom.element(t) else { continue };
        let within = te.attr("transform").map_or(m, |t| m.then(&transform(t)));
        let got = apart(cx, t, within, (cx.out.w, cx.out.h), depth + 1);
        let through = got.px.chunks_exact(4).map(|p| {
            if name == "mask" && own(te, "mask-type") != Some("alpha") {
                ((p[0] as u32 * 54 + p[1] as u32 * 183 + p[2] as u32 * 19) / 256 * p[3] as u32 / 255) as u8
            } else {
                p[3]
            }
        });
        cx.clip = Some(Rc::new(match &cx.clip {
            Some(c) => through.zip(c.iter()).map(|(a, &b)| (a as u32 * b as u32 / 255) as u8).collect(),
            None => through.collect(),
        }));
    }
    draw_element(cx, node, m, opacity, &paint, current, via_use, depth);
    cx.clip = outer;
}

#[allow(clippy::too_many_arguments)]
fn draw_element(cx: &mut Cx, node: NodeId, m: Mat, opacity: f32, paint: &Paint, current: Color, via_use: bool, depth: usize) {
    let dom = cx.dom;
    let Some(e) = dom.element(node) else { return };
    let tag = e.tag.as_str();
    let (vw, vh) = cx.view;
    let len = |name: &str, whole: f32| length(e.attr(name), whole).unwrap_or(0.0);
    let scale = m.scale();
    let mut contours: Vec<(Vec<Pt>, bool)> = Vec::new();
    match tag {
        "g" | "a" | "switch" | "symbol" => {
            for &c in &dom.nodes[node].children {
                walk(cx, c, m, opacity, paint, via_use, depth + 1);
            }
            return;
        }
        "svg" => {
            // A nested drawing: placed at (x, y), with its own view box.
            let inner = view_matrix(e, length(e.attr("width"), vw).unwrap_or(vw), length(e.attr("height"), vh).unwrap_or(vh));
            let m = m.then(&Mat::shift(len("x", vw), len("y", vh))).then(&inner);
            for &c in &dom.nodes[node].children {
                walk(cx, c, m, opacity, paint, via_use, depth + 1);
            }
            return;
        }
        "use" => {
            let Some(target) = by_id(dom, href(e).trim_start_matches('#')) else { return };
            let mut m = m.then(&Mat::shift(len("x", vw), len("y", vh)));
            if let Some(te) = dom.element(target) {
                if te.tag == "symbol" || te.tag == "svg" {
                    // Without a size of its own, the symbol fills the drawing.
                    let w = length(e.attr("width"), vw).unwrap_or(vw);
                    let h = length(e.attr("height"), vh).unwrap_or(vh);
                    m = m.then(&view_matrix(te, w, h));
                }
            }
            // The referenced content inherits from the <use>, not from where it is defined.
            let saved = cx.color;
            cx.color = current;
            let hidden = cx.styles.is_some_and(|s| s.styles.get(target).cloned().flatten().is_none_or(|s| s.display == Display::None));
            if hidden {
                let styles = cx.styles.take();
                walk(cx, target, m, opacity, paint, true, depth + 1);
                cx.styles = styles;
            } else {
                walk(cx, target, m, opacity, paint, true, depth + 1);
            }
            cx.color = saved;
            return;
        }
        "text" => {
            let mut line = Line { at: (0.0, 0.0), start: (0.0, 0), anchor: paint.anchor, spaced: true, runs: Vec::new() };
            text(cx, node, scale, paint, opacity, &mut line, 0);
            line.settle();
            for r in &line.runs {
                draw_shape(cx, &r.contours, m, r.opacity, &Paint { evenodd: false, ..r.paint.clone() }, false, depth);
                for p in &r.pics {
                    let Some((img, to)) = cx.fonts.pic(p, scale, cx.color) else { continue };
                    let (w, h) = (img.w as f32, img.h as f32);
                    let at = m.then(&to);
                    if let Some(t) = Tile::new(img, at, (false, false), true) {
                        let corners = [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)].map(|p| at.apply(p)).to_vec();
                        cx.out.fill(&[corners], false, &Source::Tile(t), r.opacity * r.paint.fill_opacity, cx.clip.as_ref().map(|c| &c[..]), Op::SourceOver);
                    }
                }
            }
            return;
        }
        "image" => {
            // Pictures inside the drawing itself; ones elsewhere are not fetched.
            let src = href(e).trim();
            let Some(img) = src.starts_with("data:").then(|| url::Url::parse(src).ok()).flatten().and_then(|u| crate::net::Net::default().fetch(&u).ok()).and_then(|r| crate::page::decode_image(&r.bytes)) else { return };
            let (iw, ih) = (img.w as f32, img.h as f32);
            let w = length(e.attr("width"), vw).unwrap_or(iw);
            let h = length(e.attr("height"), vh).unwrap_or(ih);
            let (mut sx, mut sy) = (w / iw, h / ih);
            let par = e.attr("preserveAspectRatio").or(e.attr("preserveaspectratio")).unwrap_or("");
            if !par.trim().starts_with("none") {
                sx = if par.contains("slice") { sx.max(sy) } else { sx.min(sy) };
                sy = sx;
            }
            let at = m.then(&Mat::shift(len("x", vw) + (w - iw * sx) / 2.0, len("y", vh) + (h - ih * sy) / 2.0)).then(&Mat::stretch(sx, sy));
            if let Some(t) = Tile::new(Rc::new(img), at, (false, false), true) {
                let corners = [(0.0, 0.0), (iw, 0.0), (iw, ih), (0.0, ih)].map(|p| at.apply(p)).to_vec();
                cx.out.fill(&[corners], false, &Source::Tile(t), opacity, cx.clip.as_ref().map(|c| &c[..]), Op::SourceOver);
            }
            return;
        }
        "path" => contours = path(e.attr("d").unwrap_or(""), scale),
        "rect" => {
            let (x, y, w, h) = (len("x", vw), len("y", vh), len("width", vw), len("height", vh));
            if w > 0.0 && h > 0.0 {
                let rx = length(e.attr("rx"), vw).or(length(e.attr("ry"), vh)).unwrap_or(0.0).min(w / 2.0);
                let ry = length(e.attr("ry"), vh).or(length(e.attr("rx"), vw)).unwrap_or(0.0).min(h / 2.0);
                if rx > 0.0 && ry > 0.0 {
                    let d = format!(
                        "M{} {}H{}A{rx} {ry} 0 0 1 {} {}V{}A{rx} {ry} 0 0 1 {} {}H{}A{rx} {ry} 0 0 1 {} {}V{}A{rx} {ry} 0 0 1 {} {}Z",
                        x + rx, y, x + w - rx, x + w, y + ry, y + h - ry, x + w - rx, y + h, x + rx, x, y + h - ry, y + ry, x + rx, y
                    );
                    contours = path(&d, scale);
                } else {
                    contours.push((vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h), (x, y)], true));
                }
            }
        }
        "circle" => {
            let r = len("r", vw);
            if r > 0.0 {
                contours.push((ellipse(len("cx", vw), len("cy", vh), r, r, scale), true));
            }
        }
        "ellipse" => {
            let (rx, ry) = (len("rx", vw), len("ry", vh));
            if rx > 0.0 && ry > 0.0 {
                contours.push((ellipse(len("cx", vw), len("cy", vh), rx, ry, scale), true));
            }
        }
        "line" => contours.push((vec![(len("x1", vw), len("y1", vh)), (len("x2", vw), len("y2", vh))], false)),
        "polyline" | "polygon" => {
            let v = numbers(e.attr("points").unwrap_or(""));
            let mut pts: Vec<Pt> = v.chunks_exact(2).map(|c| (c[0], c[1])).collect();
            if pts.len() > 1 {
                let closed = tag == "polygon";
                if closed {
                    pts.push(pts[0]);
                }
                contours.push((pts, closed));
            }
        }
        _ => return,
    }
    if !contours.is_empty() {
        draw_shape(cx, &contours, m, opacity, paint, tag == "line", depth);
    }
}

/// The view box of an `<svg>` or `<symbol>`, if it has a usable one.
fn view_box(e: &crate::dom::Element) -> Option<[f32; 4]> {
    let v = numbers(e.attr("viewBox").or(e.attr("viewbox"))?);
    (v.len() == 4 && v[2] > 0.0 && v[3] > 0.0).then(|| [v[0], v[1], v[2], v[3]])
}

/// Maps the element's view box onto a `w` by `h` area, as `preserveAspectRatio` says.
fn view_matrix(e: &crate::dom::Element, w: f32, h: f32) -> Mat {
    let Some([x, y, vw, vh]) = view_box(e) else { return Mat::ID };
    if w <= 0.0 || h <= 0.0 {
        return Mat { e: -x, f: -y, ..Mat::ID };
    }
    let par = e.attr("preserveAspectRatio").or(e.attr("preserveaspectratio")).unwrap_or("xMidYMid meet");
    let (mut sx, mut sy) = (w / vw, h / vh);
    if !par.trim().starts_with("none") {
        let s = if par.contains("slice") { sx.max(sy) } else { sx.min(sy) };
        sx = s;
        sy = s;
    }
    let ax = if par.contains("xMin") { 0.0 } else if par.contains("xMax") { 1.0 } else { 0.5 };
    let ay = if par.contains("YMin") { 0.0 } else if par.contains("YMax") { 1.0 } else { 0.5 };
    Mat { a: sx, b: 0.0, c: 0.0, d: sy, e: (w - vw * sx) * ax - x * sx, f: (h - vh * sy) * ay - y * sy }
}

/// The size the element asks for in CSS pixels: its `width` and `height`, else its view box.
/// The size of a drawing in a room of this size, which it fills where it does not say otherwise.
pub fn size_in(e: &crate::dom::Element, vw: f32, vh: f32) -> (f32, f32) {
    let side = |name: &str, room: f32| match e.attr(name).map(str::trim) {
        Some(v) if v.ends_with('%') => v.trim_end_matches('%').trim().parse::<f32>().map_or(room, |p| room * p / 100.0),
        Some(v) => length(Some(v), 0.0).filter(|v| *v > 0.0).unwrap_or(room),
        None => room,
    };
    (side("width", vw), side("height", vh))
}

pub fn natural_size(e: &crate::dom::Element) -> (f32, f32) {
    let vb = view_box(e);
    let abs = |name: &str| e.attr(name).filter(|v| !v.trim().ends_with('%')).and_then(|v| length(Some(v), 0.0)).filter(|v| *v > 0.0);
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

#[allow(clippy::too_many_arguments)]
fn draw(dom: &Dom, styles: Option<&StyleTree>, fonts: &mut Fonts, node: NodeId, w: f32, h: f32, density: f32, color: Color) -> Option<Image> {
    let e = dom.element(node)?;
    let (pw, ph) = ((w * density).ceil().clamp(1.0, 4096.0) as usize, (h * density).ceil().clamp(1.0, 4096.0) as usize);
    let view = view_box(e).map(|v| (v[2], v[3])).unwrap_or((w, h));
    let mut cx = Cx { dom, styles, fonts, color, view, out: Raster::new(pw, ph), clip: None };
    let m = Mat::stretch(density, density).then(&view_matrix(e, w, h));
    let st = styles.and_then(|s| s.styles.get(node).cloned().flatten());
    let mut paint = plain();
    paint.read(e, st.as_deref(), color, view);
    for &c in &dom.nodes[node].children {
        walk(&mut cx, c, m, 1.0, &paint, false, 0);
    }
    let mut img = Image::new(pw as u32, ph as u32, cx.out.px);
    img.density = density;
    img.inline_svg = styles.is_some();
    Some(img)
}

thread_local! {
    static CACHE: std::cell::RefCell<HashMap<u64, Rc<Image>>> = std::cell::RefCell::new(HashMap::default());
}

fn signature(dom: &Dom, styles: &StyleTree, node: NodeId, h: &mut std::collections::hash_map::DefaultHasher, budget: &mut usize, seen: &mut Vec<NodeId>) {
    if *budget == 0 {
        return;
    }
    *budget -= 1;
    let Some(e) = dom.element(node) else {
        if let NodeData::Text(t) = &dom.nodes[node].data {
            t.hash(h);
        }
        return;
    };
    e.tag.hash(h);
    e.attrs.hash(h);
    if let Some(Some(st)) = styles.styles.get(node) {
        (st.fill.r, st.fill.g, st.fill.b, st.fill.a, st.stroke.r, st.stroke.g, st.stroke.b, st.stroke.a, st.color.r, st.color.g, st.color.b).hash(h);
        (st.stroke_width.to_bits(), st.opacity.to_bits(), st.display == Display::None, &st.servers).hash(h);
        if matches!(e.tag.as_str(), "text" | "tspan") {
            (&st.font_family, st.font_size.to_bits(), st.font_weight, st.italic).hash(h);
        }
        for id in st.servers.iter().flatten() {
            if let Some(t) = by_id(dom, id) {
                if !seen.contains(&t) {
                    seen.push(t);
                    signature(dom, styles, t, h, budget, seen);
                }
            }
        }
    }
    // What else it draws with may live elsewhere in the document.
    let link = Some(href(e)).filter(|l| l.starts_with('#')).map(|l| &l[1..]);
    for id in ["clip-path", "mask"].into_iter().filter_map(|n| own(e, n).and_then(reference)).chain(link) {
        if let Some(t) = by_id(dom, id) {
            if !seen.contains(&t) {
                    seen.push(t);
                    signature(dom, styles, t, h, budget, seen);
                }
        }
    }
    for &c in &dom.nodes[node].children {
        signature(dom, styles, c, h, budget, seen);
    }
}

/// Draw an `<svg>` element of a page at `w` by `h` CSS pixels. The picture is kept, and reused
/// for as long as the element and the styles of its shapes stay the same.
pub fn render_node(dom: &Dom, styles: &StyleTree, fonts: &mut Fonts, node: NodeId, w: f32, h: f32) -> Option<Rc<Image>> {
    if !(w > 0.0 && h > 0.0) {
        return None;
    }
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (w.to_bits(), h.to_bits()).hash(&mut hasher);
    let mut budget = 20_000;
    signature(dom, styles, node, &mut hasher, &mut budget, &mut vec![node]);
    let key = hasher.finish();
    if let Some(img) = CACHE.with(|c| c.borrow().get(&key).cloned()) {
        return Some(img);
    }
    let color = styles.styles.get(node).cloned().flatten().map(|s| s.color).unwrap_or(Color::BLACK);
    let density = if w.max(h) <= 1024.0 { 2.0 } else { 1.0 };
    let img = Rc::new(draw(dom, Some(styles), fonts, node, w, h, density, color)?);
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > 4000 {
            c.clear();
        }
        c.insert(key, img.clone());
    });
    Some(img)
}

/// Does this file look like an SVG document?
pub fn sniff(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(2048)];
    let text = String::from_utf8_lossy(head);
    let t = text.trim_start_matches('\u{feff}').trim_start();
    (t.starts_with("<?xml") || t.starts_with("<svg") || t.starts_with("<!--") || t.starts_with("<!DOCTYPE svg")) && text.contains("<svg")
}

thread_local!(static FONTS: std::cell::RefCell<Fonts> = std::cell::RefCell::new(Fonts::new()));

/// Draw a glyph out of a document in a font, on a square of `size` pixels; `m` says how large and where.
pub fn glyph(doc: &[u8], gid: u16, m: Mat, size: usize, ink: Color) -> Option<Raster> {
    // Often all glyphs are in one document, so the last one is kept.
    thread_local!(static LAST: std::cell::RefCell<Option<(u64, Rc<Dom>)>> = const { std::cell::RefCell::new(None) });
    let mut h = std::collections::hash_map::DefaultHasher::new();
    doc.hash(&mut h);
    let key = h.finish();
    let dom = match LAST.with(|l| l.borrow().as_ref().filter(|l| l.0 == key).map(|l| l.1.clone())) {
        Some(d) => d,
        None => {
            let mut bytes = Vec::new();
            if doc.starts_with(&[0x1F, 0x8B]) {
                std::io::Read::read_to_end(&mut std::io::Read::take(flate2::read::GzDecoder::new(doc), 16 << 20), &mut bytes).ok()?;
            } else {
                bytes.extend(doc);
            }
            let text = String::from_utf8_lossy(&bytes);
            let d = Rc::new(crate::html::parse(&text[text.find("<svg")?..]));
            LAST.with(|l| *l.borrow_mut() = Some((key, d.clone())));
            d
        }
    };
    let node = by_id(&dom, &format!("glyph{gid}"))?;
    let em = size as f32;
    FONTS.with(|f| {
        let fonts = &mut *f.try_borrow_mut().ok()?;
        let mut cx = Cx { dom: &dom, styles: None, fonts, color: ink, view: (em, em), out: Raster::new(size, size), clip: None };
        walk(&mut cx, node, m, 1.0, &plain(), false, 0);
        Some(cx.out)
    })
}

/// Draw an SVG file at its own size, for use as an image.
pub fn render_file(bytes: &[u8]) -> Option<Image> {
    let text = String::from_utf8_lossy(bytes);
    let start = text.find("<svg")?;
    let dom = crate::html::parse(&text[start..]);
    let node = dom.find_tag("svg")?;
    let (w, h) = natural_size(dom.element(node)?);
    let density = if w.max(h) <= 256.0 { 4.0 } else if w.max(h) <= 1024.0 { 2.0 } else { 1.0 };
    // Its own style sheets count; without any, attributes say it all.
    let sheets: Vec<_> = dom.descendants(Dom::ROOT).into_iter().filter(|&n| dom.tag(n) == "style").map(|n| Rc::new(crate::css::parse_stylesheet(&dom.text_content(n)))).collect();
    let styles = (!sheets.is_empty()).then(|| crate::style::Engine::new(&sheets, w, h).compute_all(&dom, Dom::ROOT));
    // A picture may hold another one, which then draws with fonts of its own.
    let mut img = FONTS.with(|f| match f.try_borrow_mut() {
        Ok(mut fonts) => draw(&dom, styles.as_ref(), &mut fonts, node, w, h, density, Color::BLACK),
        Err(_) => draw(&dom, styles.as_ref(), &mut Fonts::new(), node, w, h, density, Color::BLACK),
    })?;
    img.inline_svg = false;
    Some(img)
}

#[cfg(test)]
mod tests {
    use crate::paint::shots::*;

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
    #[ignore = "what is used does not take its paint from the use element: see the report"]
    fn what_is_used_inherits_from_where_it_is_used() {
        // SVG 2, 5.6: the copy is a child of the use element, and properties are inherited from there.
        let s = draw("<defs><rect id=r width=20 height=20 /></defs><use href='#r' x=50 y=10 fill='#f00'/><use href='#r' x=100 y=10 fill='#00f'/>");
        s.is(&[(60, 20, RED), (110, 20, BLUE)]);
    }

    #[test]
    #[ignore = "a group's opacity is given to each child by itself: see the report"]
    fn a_see_through_group_is_faded_as_a_whole() {
        // CSS Color 4, 4: the group is painted whole and then faded, so where its children overlap it is no darker.
        draw("<g opacity='.5'><rect width=60 height=60 /><rect x=30 y=30 width=60 height=60 /></g>").near(2, &[(45, 45, (128, 128, 128)), (10, 10, (128, 128, 128))]);
    }

    #[test]
    #[ignore = "a paint that refers to nothing is black: see the report"]
    fn a_paint_that_refers_to_nothing_falls_back() {
        // SVG 2, 13.2: url() with a fallback colour uses the fallback when the reference is not valid, and without one paints nothing.
        draw("<rect width=50 height=50 fill='url(#nothing) #0f0'/>").is(&[(25, 25, LIME)]);
        draw("<rect width=50 height=50 fill='url(#nothing)'/>").is(&[(25, 25, WHITE)]);
    }

    #[test]
    #[ignore = "clipPathUnits is not read: see the report"]
    fn a_clip_path_may_be_in_units_of_the_shape() {
        // CSS Masking 1, 5.1: with clipPathUnits=objectBoundingBox, lengths in the clip path are fractions of the clipped shape's box.
        let s = draw("<clipPath id=c clipPathUnits=objectBoundingBox><rect width='.5' height=1 /></clipPath><rect x=100 width=100 height=100 fill='#f00' clip-path='url(#c)'/>");
        s.is(&[(125, 50, RED), (175, 50, WHITE)]);
    }

    #[test]
    #[ignore = "a drawing inside a drawing does not clip to its size: see the report"]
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
}
