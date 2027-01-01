//! Text in a drawing: `<text>` with its `<tspan>`s and `<textPath>`s. Every character is given
//! its place (SVG 2, 11.5): the lists in `x`, `y`, `dx`, `dy` and `rotate` are dealt out to the
//! characters, what is anchored together is moved as a whole, and text on a path follows it.

use crate::css::{Display, WhiteSpace};
use crate::dom::{NodeData, NodeId};
use crate::style::{Size, Style};
use crate::svg::{href, is_svg, length, local, outline, style, transform, Contours, Cx, Rect};
use crate::svgcss::Baseline;
use crate::vector::{flatten, point_at, segments, Mat, Pt};
use std::rc::Rc;

/// A character where it has been put.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Placed {
    /// Where its baseline starts.
    pub at: Pt,
    pub advance: f32,
    /// The same without the space `textLength` puts after it.
    pub own: f32,
    /// How it is turned, in radians.
    pub angle: f32,
    /// Not drawn: it fell off the end of its path.
    pub hidden: bool,
    /// How far its cell reaches above and below the baseline.
    pub up: f32,
    pub down: f32,
}

/// The letters of one element, as outlines.
pub(crate) struct Run {
    pub contours: Contours,
    /// The cell of each letter: what the pointer touches and what the text's box is made of.
    pub cells: Contours,
    /// Glyphs in colours of their own, each with where it is put.
    pub pics: Vec<(crate::font::Pic, Mat)>,
    pub style: Rc<Style>,
    pub node: NodeId,
    pub alpha: f32,
    /// Which of the text's characters these are: from one up to another.
    pub range: (usize, usize),
}

pub(crate) struct Laid {
    pub runs: Vec<Run>,
    pub chars: Vec<Placed>,
}

impl Laid {
    /// The box around every letter's cell.
    pub fn bounds(&self) -> Option<Rect> {
        let cells: Vec<&(Vec<Pt>, bool)> = self.runs.iter().flat_map(|r| &r.cells).collect();
        if cells.is_empty() {
            return None;
        }
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for p in cells.iter().flat_map(|c| &c.0) {
            (x0, y0, x1, y1) = (x0.min(p.0), y0.min(p.1), x1.max(p.0), y1.max(p.1));
        }
        Some((x0, y0, x1 - x0, y1 - y0))
    }
}

/// An element of the text with the characters it holds.
struct Span {
    node: NodeId,
    style: Rc<Style>,
    range: (usize, usize),
    /// The `<textPath>` it is or is in, as an index into the spans.
    path: Option<usize>,
    /// How far its baseline is moved down.
    drop: f32,
    alpha: f32,
    /// White space is kept as written.
    keep: bool,
    stack: usize,
    /// The reach of its font above and below the baseline, in pixels.
    up: f32,
    down: f32,
}

#[allow(clippy::too_many_arguments)]
fn gather(cx: &mut Cx, me: usize, copied: bool, spans: &mut Vec<Span>, chars: &mut Vec<(char, usize)>, spaced: &mut bool, scale: f32, depth: usize) {
    let dom = cx.dom;
    let node = spans[me].node;
    for &c in &dom.nodes[node].children {
        match &dom.nodes[c].data {
            NodeData::Text(t) => {
                for ch in crate::layout::transform(t, spans[me].style.text_transform).chars() {
                    if matches!(ch, ' ' | '\t' | '\n' | '\r' | '\x0c') {
                        if spans[me].keep {
                            chars.push((' ', me));
                        } else if !*spaced {
                            chars.push((' ', me));
                            *spaced = true;
                        }
                    } else {
                        chars.push((ch, me));
                        *spaced = false;
                    }
                }
            }
            NodeData::Element(e) if is_svg(e) && matches!(e.tag.as_str(), "tspan" | "a" | "textPath") && depth < 24 => {
                let parent = spans[me].style.clone();
                let Some(st) = style(cx, c, &parent, copied).filter(|s| s.display != Display::None) else { continue };
                let on_path = e.tag == "textPath";
                let span = span(cx, c, st, Some(&spans[me]), on_path.then_some(spans.len()).or(spans[me].path), chars.len(), scale);
                spans.push(span);
                let i = spans.len() - 1;
                gather(cx, i, copied, spans, chars, spaced, scale, depth + 1);
                spans[i].range.1 = chars.len();
            }
            _ => {}
        }
    }
}

fn span(cx: &mut Cx, node: NodeId, st: Rc<Style>, parent: Option<&Span>, path: Option<usize>, at: usize, scale: f32) -> Span {
    let e = cx.dom.element(node);
    let stack = cx.fonts.resolve_as(&st.font_family, st.font_weight, st.italic, &st.look, st.letter_spacing != 0.0, st.font_size);
    let face = cx.fonts.face(stack);
    let (ascent, descent, size) = (face.ascent, face.descent, st.font_size);
    // The reach is in whole pixels, as they are drawn.
    let whole = |v: f32| (v * size * scale).round() / scale;
    // The line of the letters that sits on the text's position.
    let line = if st.svg_own.alignment != Baseline::Auto { st.svg_own.alignment } else { st.svg.baseline };
    let mut drop = size * match line {
        Baseline::Auto | Baseline::Alphabetic => 0.0,
        Baseline::Middle => 0.25,
        Baseline::Central => (ascent - descent) / 2.0,
        Baseline::Hanging => ascent * 0.8,
        Baseline::Top => ascent,
        Baseline::Bottom | Baseline::Ideographic => -descent,
        Baseline::Mathematical => ascent * 0.5,
    };
    // Raised or lowered against the element around it.
    drop += match st.svg_own.shift {
        (1, _) => size * 0.2,
        (2, _) => -size * 0.33,
        (_, Size::Px(v)) => -v,
        (_, Size::Pct(p)) => -size * p / 100.0,
        _ => 0.0,
    };
    let keep = match e.and_then(|e| e.attr("xml:space")) {
        Some(v) => v == "preserve",
        None => matches!(st.white_space, WhiteSpace::Pre | WhiteSpace::PreWrap) || (st.white_space == WhiteSpace::Normal && parent.is_some_and(|p| p.keep)),
    };
    Span { node, range: (at, at), path, drop: drop + parent.map_or(0.0, |p| p.drop_shift()), alpha: parent.map_or(1.0, |p| p.alpha * st.opacity.clamp(0.0, 1.0)), keep, stack, up: whole(ascent), down: whole(descent), style: st }
}

impl Span {
    /// What of its drop is handed down: a shift carries on into what is inside, a choice of line does not.
    fn drop_shift(&self) -> f32 {
        let size = self.style.font_size;
        match self.style.svg_own.shift {
            (1, _) => size * 0.2,
            (2, _) => -size * 0.33,
            (_, Size::Px(v)) => -v,
            (_, Size::Pct(p)) => -size * p / 100.0,
            _ => 0.0,
        }
    }
}

/// The numbers of a list of lengths.
fn list(v: Option<&str>, whole: f32, em: f32) -> Vec<f32> {
    v.map_or(Vec::new(), |v| v.split(|c: char| c == ',' || c.is_ascii_whitespace()).filter(|t| !t.is_empty()).filter_map(|t| length(Some(t), whole, em)).collect())
}

/// The line a `<textPath>` follows, in the units of the text.
fn path_of(cx: &mut Cx, node: NodeId, scale: f32) -> Contours {
    let dom = cx.dom;
    let Some(e) = dom.element(node) else { return Vec::new() };
    if let Some(d) = e.attr("path") {
        return flatten(&segments(d), scale.max(1.0) * 2.0);
    }
    let Some(target) = local(href(e)).map(str::to_string).and_then(|id| cx.by_id(&id)) else { return Vec::new() };
    let Some(te) = dom.element(target).filter(|te| is_svg(te)) else { return Vec::new() };
    let st = crate::svg::standing(cx, target).0;
    let mut contours = outline(cx, target, te, &st, scale.max(1.0) * 2.0).0;
    if let Some(t) = te.attr("transform") {
        let m = transform(t);
        contours.iter_mut().flat_map(|c| &mut c.0).for_each(|p| *p = m.apply(*p));
    }
    contours
}

/// Give every character of a `<text>` element its place and its outline.
pub(crate) fn layout(cx: &mut Cx, node: NodeId, st: &Rc<Style>, copied: bool, scale: f32) -> Laid {
    let dom = cx.dom;
    let (vw, vh) = cx.view;
    let mut spans = vec![span(cx, node, st.clone(), None, None, 0, scale)];
    let mut chars: Vec<(char, usize)> = Vec::new();
    let mut spaced = true;
    gather(cx, 0, copied, &mut spans, &mut chars, &mut spaced, scale, 0);
    // A space at the very end goes, as one at the start did.
    if chars.last().is_some_and(|c| c.0 == ' ' && !spans[c.1].keep) {
        chars.pop();
    }
    let n = chars.len();
    spans[0].range = (0, n);
    for s in &mut spans {
        s.range = (s.range.0.min(n), s.range.1.min(n));
    }
    // What the elements say of where their characters go: an inner element's word counts over an outer one's.
    let (mut xs, mut ys) = (vec![None; n], vec![None; n]);
    let (mut dxs, mut dys, mut turns) = (vec![0.0f32; n], vec![0.0f32; n], vec![0.0f32; n]);
    for s in &spans {
        let Some(e) = dom.element(s.node) else { continue };
        let em = s.style.font_size;
        let (from, to) = s.range;
        let deal = |name: &str, whole: f32, f: &mut dyn FnMut(usize, f32)| {
            for (j, v) in list(e.attr(name), whole, em).into_iter().enumerate().take_while(|(j, _)| from + j < to) {
                f(from + j, v);
            }
        };
        if e.tag != "textPath" {
            deal("x", vw, &mut |i, v| xs[i] = Some(v));
            deal("y", vh, &mut |i, v| ys[i] = Some(v));
        }
        deal("dx", vw, &mut |i, v| dxs[i] = v);
        deal("dy", vh, &mut |i, v| dys[i] = v);
        let turn = crate::vector::numbers(e.attr("rotate").unwrap_or(""));
        if let Some(&last) = turn.last() {
            for i in from..to {
                turns[i] = turn.get(i - from).copied().unwrap_or(last).to_radians();
            }
        }
    }
    // How far each character moves the pen, and how much its outline is stretched to fit a length asked for.
    // Letters are measured with their neighbours in the same element, which they may be drawn close to or joined with.
    let mut natural: Vec<f32> = Vec::with_capacity(n);
    while natural.len() < n {
        let (from, s) = (natural.len(), &spans[chars[natural.len()].1]);
        let text: String = chars[from..].iter().take_while(|c| c.1 == chars[from].1).map(|c| c.0).collect();
        let count = text.chars().count();
        natural.extend(cx.fonts.widths(s.stack, s.style.font_size, s.style.letter_spacing, &text));
        natural.resize(from + count, 0.0);
    }
    let mut advance: Vec<f32> = chars.iter().zip(&natural).map(|(&(ch, s), w)| w + if ch == ' ' { spans[s].style.word_spacing } else { 0.0 }).collect();
    let mut stretch = vec![1.0f32; n];
    let mut gaps = vec![0.0f32; n];
    for s in &spans {
        let Some(e) = dom.element(s.node) else { continue };
        let (from, to) = s.range;
        let Some(want) = length(e.attr("textLength"), vw, s.style.font_size).filter(|w| *w > 0.0 && to > from) else { continue };
        let natural: f32 = advance[from..to].iter().sum();
        if natural <= 0.0 {
            continue;
        }
        if e.attr("lengthAdjust") == Some("spacingAndGlyphs") {
            for i in from..to {
                stretch[i] *= want / natural;
                advance[i] *= want / natural;
            }
        } else if to - from > 1 {
            let more = (want - natural) / (to - from - 1) as f32;
            advance[from..to - 1].iter_mut().for_each(|a| *a += more);
            gaps[from..to - 1].iter_mut().for_each(|a| *a += more);
        }
    }
    let mut placed: Vec<Placed> = chars.iter().enumerate().map(|(i, &(_, s))| Placed { at: (0.0, 0.0), advance: advance[i], own: advance[i] - gaps[i], angle: turns[i], hidden: false, up: spans[s].up, down: spans[s].down }).collect();
    // Move what is anchored together to where its anchor wants it.
    let settle = |placed: &mut [Placed], from: usize, to: usize| {
        if from < to {
            let by = (placed[to - 1].at.0 + placed[to - 1].advance - placed[from].at.0) * spans[chars[from].1].style.svg.anchor as f32 / 2.0;
            placed[from..to].iter_mut().for_each(|p| p.at.0 -= by);
        }
    };
    let mut pen = (0.0f32, 0.0f32);
    let (mut chunk, mut i) = (0, 0);
    while i < n {
        if let Some(pi) = spans[chars[i].1].path {
            settle(&mut placed, chunk, i);
            let (from, to) = (i, spans[pi].range.1.max(i + 1));
            let line = path_of(cx, spans[pi].node, scale);
            let total = crate::vector::length(&line);
            let ps = &spans[pi];
            let start = dom.element(ps.node).and_then(|e| length(e.attr("startOffset"), total, ps.style.font_size)).unwrap_or(0.0);
            let sum: f32 = advance[from..to].iter().sum();
            // Where the text was told to begin counts along the path.
            let mut off = start + xs[from].unwrap_or(0.0) - sum * ps.style.svg.anchor as f32 / 2.0;
            let mut across = 0.0;
            for k in from..to {
                off += dxs[k];
                across += dys[k];
                let mid = off + advance[k] / 2.0;
                match point_at(&line, mid).filter(|_| total > 0.0 && mid >= 0.0 && mid <= total) {
                    Some((p, angle)) => {
                        let (sin, cos) = angle.sin_cos();
                        placed[k].at = (p.0 - cos * advance[k] / 2.0 - sin * across, p.1 - sin * advance[k] / 2.0 + cos * across);
                        placed[k].angle += angle;
                    }
                    None => placed[k].hidden = true,
                }
                off += advance[k];
            }
            // The text after the path goes on from where the path ends.
            if let Some((end, _)) = point_at(&line, total) {
                pen = end;
            }
            (i, chunk) = (to, to);
            continue;
        }
        if xs[i].is_some() || ys[i].is_some() {
            settle(&mut placed, chunk, i);
            chunk = i;
        }
        pen = (xs[i].unwrap_or(pen.0) + dxs[i], ys[i].unwrap_or(pen.1) + dys[i]);
        placed[i].at = pen;
        pen.0 += advance[i];
        i += 1;
    }
    settle(&mut placed, chunk, n);
    // The outlines, element by element.
    let mut runs: Vec<Run> = Vec::new();
    let mut last = usize::MAX;
    // What is already drawn, with a character before it.
    let mut done = 0;
    for (i, p) in placed.iter().enumerate() {
        let s = &spans[chars[i].1];
        if chars[i].1 != last {
            runs.push(Run { contours: Vec::new(), cells: Vec::new(), pics: Vec::new(), style: s.style.clone(), node: s.node, alpha: s.alpha, range: (i, i) });
            last = chars[i].1;
        }
        let run = runs.last_mut().expect("a run was begun");
        run.range.1 = i + 1;
        if p.hidden {
            continue;
        }
        let (sin, cos) = p.angle.sin_cos();
        let put = |q: Pt| (p.at.0 + q.0 * cos - q.1 * sin, p.at.1 + q.0 * sin + q.1 * cos);
        run.cells.push((vec![put((0.0, s.drop - p.up)), put((p.advance, s.drop - p.up)), put((p.advance, s.drop + p.down)), put((0.0, s.drop + p.down)), put((0.0, s.drop - p.up))], true));
        if i < done {
            continue;
        }
        // Letters that stand as they would in a line are drawn as one; those of one emoji always are.
        let plain = p.angle == 0.0 && stretch[i] == 1.0;
        let mut end = i + 1;
        while end < n && chars[end].1 == chars[i].1 && !placed[end].hidden {
            let (a, b) = (&placed[end - 1], &placed[end]);
            let on = plain && b.angle == 0.0 && b.at.1 == a.at.1 && (b.at.0 - a.at.0 - natural[end - 1]).abs() < 0.01;
            if !on && natural[end] != 0.0 {
                break;
            }
            end += 1;
        }
        done = end;
        let text: String = chars[i..end].iter().map(|c| c.0).collect();
        let (size, spacing) = (s.style.font_size, s.style.letter_spacing);
        let mut pics = Vec::new();
        if plain {
            cx.fonts.shape(s.stack, size, &text, (p.at.0, p.at.1 + s.drop), spacing, scale, &mut run.contours, &mut pics);
            run.pics.extend(pics.into_iter().map(|g| (g, Mat::ID)));
        } else {
            let mut glyph = Vec::new();
            cx.fonts.shape(s.stack, size, &text, (0.0, 0.0), spacing, scale, &mut glyph, &mut pics);
            run.contours.extend(glyph.into_iter().map(|(c, z)| (c.into_iter().map(|q| put((q.0 * stretch[i], q.1 + s.drop))).collect(), z)));
            let turned = Mat::shift(p.at.0, p.at.1).then(&crate::svg::rotation(p.angle)).then(&Mat::shift(0.0, s.drop)).then(&Mat::stretch(stretch[i], 1.0));
            run.pics.extend(pics.into_iter().map(|g| (g, turned)));
        }
    }
    // Lines under, over and through the text of each element that asks for them.
    for run in &mut runs {
        let (from, at) = run.range;
        let deco = run.style.text_decoration;
        if deco == 0 || from == at || placed[from..at].iter().any(|p| p.hidden || p.angle != 0.0) {
            continue;
        }
        let s = &spans[chars[from].1];
        let (size, thick) = (run.style.font_size, (run.style.font_size / 16.0).max(0.5));
        let mut bar = |y: f32| {
            // A line for every stretch that stays on one baseline.
            let mut k = from;
            while k < at {
                let mut end = k + 1;
                while end < at && placed[end].at.1 == placed[k].at.1 && (placed[end].at.0 - placed[end - 1].at.0 - placed[end - 1].advance).abs() < 0.01 {
                    end += 1;
                }
                let (x0, x1, y) = (placed[k].at.0, placed[end - 1].at.0 + placed[end - 1].advance, placed[k].at.1 + s.drop + y);
                run.contours.push((vec![(x0, y), (x1, y), (x1, y + thick), (x0, y + thick), (x0, y)], true));
                k = end;
            }
        };
        if deco & 1 != 0 {
            bar(size * 0.1);
        }
        if deco & 2 != 0 {
            bar(-s.up);
        }
        if deco & 4 != 0 {
            bar(-size * 0.3);
        }
    }
    Laid { runs, chars: placed }
}
