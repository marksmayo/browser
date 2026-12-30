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
use std::collections::HashMap;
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
                let mut contours = Vec::new();
                line.at.0 += cx.fonts.shape(stack, paint.size, &words, (line.at.0, line.at.1 + drop), spacing, scale, &mut contours);
                line.runs.push(Run { contours, paint: paint.clone(), opacity });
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
    static CACHE: std::cell::RefCell<HashMap<u64, Rc<Image>>> = std::cell::RefCell::new(HashMap::new());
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
    thread_local!(static FONTS: std::cell::RefCell<Fonts> = std::cell::RefCell::new(Fonts::new()));
    // A picture may hold another one, which then draws with fonts of its own.
    let mut img = FONTS.with(|f| match f.try_borrow_mut() {
        Ok(mut fonts) => draw(&dom, styles.as_ref(), &mut fonts, node, w, h, density, Color::BLACK),
        Err(_) => draw(&dom, styles.as_ref(), &mut Fonts::new(), node, w, h, density, Color::BLACK),
    })?;
    img.inline_svg = false;
    Some(img)
}
