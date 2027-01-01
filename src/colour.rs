//! Glyphs in colours of their own: layers of plain colours or gradients (COLR, versions 0 and 1, with
//! the palettes of CPAL), pictures of them (CBDT and `sbix`), and drawings (SVG).

use crate::css::Color;
use crate::layout::Image;
use crate::look::{Base, Palette, PaletteRule};
use crate::vector::{cover, Along, Mask, Mat, Op, PathBuilder, Pt, Ramp, Raster, Source, Spread, Tile};
use std::rc::Rc;
use ttf_parser::colr::{ClipBox, CompositeMode, GradientExtend, Paint, Painter};
use ttf_parser::{Face, GlyphId, OutlineBuilder, RasterImageFormat, RgbaColor};

/// A glyph drawn: where its left and top edges are from its origin, in pixels, and its pixels.
pub struct Picture {
    pub left: i32,
    pub top: i32,
    pub px: Raster,
    /// Does it have some of the colour of the text in it?
    pub tinted: bool,
}

/// Above this size a glyph is drawn once at this size, and that is made larger.
pub const LARGEST: f32 = 1024.0;
/// How many paints a glyph may come to. Those of real fonts are some hundreds at most.
const PAINTS: u32 = 20_000;
/// How many pixels the layers of a glyph may have between them at one time.
const ROOM: usize = 32 << 20;

/// Does a font have glyphs in colour at all?
pub fn any(face: &Face) -> bool {
    let t = face.tables();
    t.colr.is_some() || t.cbdt.is_some() || t.sbix.is_some() || t.svg.is_some()
}

/// Which palette `font-palette` means in a font, and the colours of it that are to be other ones.
pub fn palette(face: &Face, want: &Palette, rule: Option<&PaletteRule>) -> (u16, Rc<[(u16, u32)]>) {
    let none = || Rc::from([]);
    let Some(count) = face.color_palettes().map(|n| n.get()) else { return (0, none()) };
    // Version 1 says which are for a light and for a dark ground.
    let made_for = |bit: u32| {
        let t = face.raw_face().table(CPAL)?;
        let u32_at = |at: usize| Some(u32::from_be_bytes(t.get(at..at.checked_add(4)?)?.try_into().ok()?));
        let kinds = (t.get(1) == Some(&1)).then(|| u32_at(12 + 2 * count as usize))?.filter(|at| *at != 0)? as usize;
        (0..count).find(|&i| u32_at(kinds + 4 * i as usize).is_some_and(|k| k & bit != 0))
    };
    let (light, dark) = (|| made_for(1).unwrap_or(0), || made_for(2).unwrap_or(0));
    match (want, rule) {
        (Palette::Light, _) => (light(), none()),
        (Palette::Dark, _) => (dark(), none()),
        (Palette::Named(_), Some(r)) => {
            let nth = match r.base {
                Base::Nth(n) if n < count => n,
                Base::Nth(_) => 0,
                Base::Light => light(),
                Base::Dark => dark(),
            };
            (nth, r.colours.clone())
        }
        _ => (0, none()),
    }
}
const CPAL: ttf_parser::Tag = ttf_parser::Tag::from_bytes(b"CPAL");

/// A font with other colours (0xAARRGGBB) in a palette.
pub fn repaint(data: &[u8], index: u32, palette: u16, colours: &[(u16, u32)]) -> Option<Vec<u8>> {
    let face = Face::parse(data, index).ok()?;
    let t = face.raw_face().table(CPAL)?;
    let u16_at = |at: usize| Some(u16::from_be_bytes(t.get(at..at + 2)?.try_into().ok()?) as usize);
    let records = u32::from_be_bytes(t.get(8..12)?.try_into().ok()?) as usize;
    let first = u16_at(12 + 2 * palette as usize)?;
    let start = t.as_ptr() as usize - data.as_ptr() as usize;
    let mut out = data.to_vec();
    for &(i, c) in colours.iter().filter(|c| u16_at(2).is_some_and(|n| (c.0 as usize) < n)) {
        let at = records + 4 * (first + i as usize);
        if at + 4 <= t.len() {
            // Blue comes first.
            out[start + at..start + at + 4].copy_from_slice(&c.to_le_bytes());
        }
    }
    Some(out)
}

/// Is this glyph one of them?
pub fn has(face: &Face, gid: u16) -> bool {
    let (g, t) = (GlyphId(gid), face.tables());
    t.colr.is_some_and(|c| c.contains(g)) || ((t.cbdt.is_some() || t.sbix.is_some()) && face.glyph_raster_image(g, 64).is_some()) || face.glyph_svg_image(g).is_some()
}

/// Draw a glyph at `px` pixels to the em, with `ink` where it wants the colour of the text.
/// `lean` is how far it leans to the right for each pixel upwards.
pub fn draw(face: &Face, gid: u16, px: f32, ink: Color, palette: u16, lean: f32) -> Option<Picture> {
    let g = GlyphId(gid);
    if !(px > 0.0 && px <= LARGEST * 4.0) {
        return None;
    }
    if px > LARGEST {
        // One that is larger than the page is a picture of itself, made larger.
        let p = draw(face, gid, LARGEST, ink, palette, lean)?;
        let k = px / LARGEST;
        let (left, top) = (p.left as f32 * k, p.top as f32 * k);
        let (x0, y0) = (left.floor(), top.floor());
        let (w, h) = (p.px.w as f32 * k, p.px.h as f32 * k);
        let m = Mat::shift(left - x0, top - y0);
        let tile = Tile::new(Rc::new(Image::new(p.px.w as u32, p.px.h as u32, p.px.px)), m.then(&Mat::stretch(k, k)), (false, false), true)?;
        let mut out = Raster::new((w + left - x0).ceil() as usize, (h + top - y0).ceil() as usize);
        out.fill(&[[(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)].map(|q| m.apply(q)).to_vec()], false, &Source::Tile(tile), 1.0, None, Op::SourceOver);
        return Some(Picture { left: x0 as i32, top: y0 as i32, px: out, tinted: p.tinted });
    }
    if face.tables().colr.is_some_and(|c| c.contains(g)) {
        return layers(face, g, px, ink, palette, lean);
    }
    if let Some(d) = face.glyph_svg_image(g) {
        // It may be anywhere around its origin, so there is room on all sides, which is then cut off.
        let (left, up, size) = (px.ceil(), (px * 2.0).ceil(), (px * 3.0).ceil());
        let k = px / face.units_per_em() as f32;
        let all = crate::svg::glyph(d.data, gid, Mat { a: k, b: 0.0, c: -lean * k, d: k, e: left, f: up }, size as usize, ink)?;
        let (mut x0, mut y0, mut x1, mut y1) = (all.w, all.h, 0, 0);
        for (i, _) in all.px.chunks_exact(4).enumerate().filter(|(_, c)| c[3] != 0) {
            let (x, y) = (i % all.w, i / all.w);
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
        }
        if x1 <= x0 {
            return None;
        }
        let mut out = Raster::new(x1 - x0, y1 - y0);
        for y in y0..y1 {
            let (from, to) = ((y * all.w + x0) * 4, (y - y0) * (x1 - x0) * 4);
            let n = (x1 - x0) * 4;
            out.px[to..to + n].copy_from_slice(&all.px[from..from + n]);
        }
        return Some(Picture { left: x0 as i32 - left as i32, top: y0 as i32 - up as i32, px: out, tinted: true });
    }
    let img = face.glyph_raster_image(g, px.ceil() as u16)?;
    if img.format != RasterImageFormat::PNG || img.pixels_per_em == 0 {
        return None;
    }
    // The size is in the first part of the file: one no glyph has is not unpacked.
    let side = |at: usize| Some(u32::from_be_bytes(img.data.get(at..at + 4)?.try_into().ok()?));
    if !img.data.starts_with(&[0x89, b'P', b'N', b'G']) || side(16)? > 2048 || side(20)? > 2048 {
        return None;
    }
    let pic = crate::page::decode_image(img.data)?;
    let k = px / img.pixels_per_em as f32;
    let (x, y, w, h) = (img.x as f32 * k, -(img.y as f32 + pic.h as f32) * k, pic.w as f32 * k, pic.h as f32 * k);
    let m = Mat { a: 1.0, b: 0.0, c: -lean, d: 1.0, e: 0.0, f: 0.0 };
    let corners: Vec<Pt> = [(x, y), (x + w, y), (x + w, y + h), (x, y + h)].map(|p| m.apply(p)).to_vec();
    let area = Area::around(&corners, px)?;
    let shift = Mat::shift(-area.x0 as f32, -area.y0 as f32);
    let tile = Tile::new(Rc::new(pic), shift.then(&m).then(&Mat::shift(x, y)).then(&Mat::stretch(k, k)), (false, false), true)?;
    let mut out = Raster::new(area.w, area.h);
    out.fill(&[corners.iter().map(|&p| shift.apply(p)).collect()], false, &Source::Tile(tile), 1.0, None, Op::SourceOver);
    Some(Picture { left: area.x0, top: area.y0, px: out, tinted: false })
}

/// The whole pixels a glyph is drawn on.
struct Area {
    x0: i32,
    y0: i32,
    w: usize,
    h: usize,
}

impl Area {
    /// Around these points, and no further than a few times the size of the glyph from its origin.
    fn around(points: &[Pt], px: f32) -> Option<Area> {
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for p in points.iter().filter(|p| p.0.is_finite() && p.1.is_finite()) {
            (x0, y0, x1, y1) = (x0.min(p.0), y0.min(p.1), x1.max(p.0), y1.max(p.1));
        }
        let most = px * 3.0;
        let (x0, y0) = (x0.max(-most).floor() as i32, y0.max(-most).floor() as i32);
        let (x1, y1) = (x1.min(most).ceil() as i32, y1.min(most).ceil() as i32);
        (x1 > x0 && y1 > y0).then(|| Area { x0, y0, w: (x1 - x0) as usize, h: (y1 - y0) as usize })
    }
}

fn layers(face: &Face, g: GlyphId, px: f32, ink: Color, palette: u16, lean: f32) -> Option<Picture> {
    let colr = face.tables().colr?;
    if !colr.is_simple() && weight(face, g)? > PAINTS {
        return None;
    }
    let k = px / face.units_per_em() as f32;
    let start = Mat { a: k, b: 0.0, c: lean * k, d: -k, e: 0.0, f: 0.0 };
    let fore = RgbaColor::new(ink.r, ink.g, ink.b, ink.a);
    let palette = palette.min(face.color_palettes()?.get() - 1);
    // Once to see how large it is and once to draw it.
    let mut size = Painting::new(face, start, palette, None);
    colr.paint(g, palette, &mut size, face.variation_coordinates(), fore)?;
    let area = Area::around(&size.seen, px)?;
    let shift = Mat::shift(-area.x0 as f32, -area.y0 as f32);
    let mut p = Painting::new(face, shift.then(&start), palette, Some((area.w, area.h)));
    colr.paint(g, palette, &mut p, face.variation_coordinates(), fore)?;
    // A font that stops in the middle leaves layers open.
    while p.layers.len() > 1 {
        p.pop_layer();
    }
    let px = p.layers.pop()?.0?;
    // Whether the ink is in it shows when it is drawn with another.
    Some(Picture { left: area.x0, top: area.y0, px, tinted: tinted(face, g) })
}

/// Does a glyph of COLR use the colour of the text? It is asked to paint without being drawn.
fn tinted(face: &Face, g: GlyphId) -> bool {
    struct Look(bool);
    const MARK: RgbaColor = RgbaColor { red: 1, green: 254, blue: 3, alpha: 255 };
    impl Look {
        fn at(&mut self, c: RgbaColor) {
            self.0 |= (c.red, c.green, c.blue) == (MARK.red, MARK.green, MARK.blue);
        }
    }
    impl<'a> Painter<'a> for Look {
        fn paint(&mut self, p: Paint<'a>) {
            match p {
                Paint::Solid(c) => self.at(c),
                Paint::LinearGradient(g) => g.stops(0, &[]).for_each(|s| self.at(s.color)),
                Paint::RadialGradient(g) => g.stops(0, &[]).for_each(|s| self.at(s.color)),
                Paint::SweepGradient(g) => g.stops(0, &[]).for_each(|s| self.at(s.color)),
            }
        }
        fn outline_glyph(&mut self, _: GlyphId) {}
        fn push_clip(&mut self) {}
        fn push_clip_box(&mut self, _: ClipBox) {}
        fn pop_clip(&mut self) {}
        fn push_layer(&mut self, _: CompositeMode) {}
        fn pop_layer(&mut self) {}
        fn push_transform(&mut self, _: ttf_parser::Transform) {}
        fn pop_transform(&mut self) {}
    }
    let mut look = Look(false);
    if let Some(c) = face.tables().colr {
        c.paint(g, 0, &mut look, &[], MARK);
    }
    look.0
}

/// How many paints a glyph of COLR version 1 comes to. The parts of a paint may be shared, so a small
/// file can ask for more of them than there is time for; each is counted once here, whoever uses it.
fn weight(face: &Face, g: GlyphId) -> Option<u32> {
    let data = face.raw_face().table(ttf_parser::Tag::from_bytes(b"COLR"))?;
    let u16_at = |at: usize| Some(u16::from_be_bytes(data.get(at..at.checked_add(2)?)?.try_into().ok()?));
    let u32_at = |at: usize| Some(u32::from_be_bytes(data.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize);
    let u24_at = |at: usize| Some(u32_at(at)? >> 8);
    let (bases, layers) = (u32_at(14)?, u32_at(18)?);
    let count = u32_at(bases)?;
    let base = |g: u16| -> Option<usize> {
        let (mut lo, mut hi) = (0, count);
        while lo < hi {
            let mid = (lo + hi) / 2;
            let at = bases + 4 + mid * 6;
            match u16_at(at)?.cmp(&g) {
                std::cmp::Ordering::Equal => return Some(bases + u32_at(at + 2)?),
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
            }
        }
        None
    };
    // Paints that others are waiting for have no weight yet: one that comes back to them is a circle.
    let mut known: crate::map::HashMap<usize, Option<u32>> = Default::default();
    // A glyph of version 0 in such a font has only its layers.
    let Some(top) = base(g.0) else { return Some(1) };
    let mut stack: Vec<(usize, Vec<usize>, u32)> = Vec::new();
    let parts = |at: usize| -> Vec<usize> {
        let part = |field: usize| u24_at(at + field).map(|o| at + o);
        match data.get(at) {
            Some(1) if layers != 0 => {
                let (Some(&n), Some(first)) = (data.get(at + 1), u32_at(at + 2)) else { return Vec::new() };
                (0..n as usize).filter_map(|i| Some(layers + u32_at(layers.checked_add(4)?.checked_add(first.checked_add(i)?.checked_mul(4)?)?)?)).collect()
            }
            Some(10 | 12..=31) => part(1).into_iter().collect(),
            Some(11) => u16_at(at + 1).and_then(base).into_iter().collect(),
            Some(32) => [part(1), part(5)].into_iter().flatten().collect(),
            _ => Vec::new(),
        }
    };
    stack.push((top, parts(top), 1));
    known.insert(top, None);
    loop {
        let (at, rest, sum) = stack.last_mut()?;
        let Some(next) = rest.pop() else {
            let (at, sum) = (*at, *sum);
            known.insert(at, Some(sum));
            stack.pop();
            match stack.last_mut() {
                Some(s) => s.2 = s.2.saturating_add(sum),
                None => return Some(sum),
            }
            continue;
        };
        match known.get(&next) {
            Some(w) => *sum = sum.saturating_add(w.unwrap_or(0)),
            None => {
                if stack.len() > 100 || known.len() > PAINTS as usize {
                    return Some(u32::MAX);
                }
                known.insert(next, None);
                stack.push((next, parts(next), 1));
            }
        }
    }
}

struct Painting<'a, 'b> {
    face: &'b Face<'a>,
    mats: Vec<Mat>,
    palette: u16,
    /// The size of the picture; without one, only how far it reaches is found.
    size: Option<(usize, usize)>,
    /// The corners of what is drawn.
    seen: Vec<Pt>,
    outline: Option<Vec<Vec<Pt>>>,
    clips: Vec<Clip>,
    /// The layers being drawn, and how each is put on the one below. One there was no room for has none.
    layers: Vec<(Option<Raster>, CompositeMode)>,
}

/// What is let through: all of it, nothing, or some.
enum Clip {
    None,
    Some(Mask),
}

impl<'a, 'b> Painting<'a, 'b> {
    fn new(face: &'b Face<'a>, start: Mat, palette: u16, size: Option<(usize, usize)>) -> Self {
        let first = size.map(|(w, h)| Raster::new(w, h));
        Painting { face, mats: vec![start], palette, size, seen: Vec::new(), outline: None, clips: Vec::new(), layers: vec![(first, CompositeMode::SourceOver)] }
    }

    fn mat(&self) -> Mat {
        self.mats.last().copied().unwrap_or(Mat::ID)
    }

    /// Let through only what is inside these outlines, of what is let through already.
    fn cut(&mut self, contours: Vec<Vec<Pt>>) {
        let Some((w, h)) = self.size else {
            // The outermost cut says how far the glyph can reach.
            if self.clips.is_empty() {
                self.seen.extend(contours.iter().flatten());
            }
            return self.clips.push(Clip::None);
        };
        let mut new = cover(&contours, w, h, false);
        if let (Some(m), Some(Clip::Some(old))) = (&mut new, self.clips.last()) {
            for y in 0..m.h {
                for x in 0..m.w {
                    let (ax, ay) = (m.x + x, m.y + y);
                    let through = if ax >= old.x && ay >= old.y && ax < old.x + old.w && ay < old.y + old.h { old.cov[(ay - old.y) * old.w + ax - old.x] } else { 0 };
                    let c = &mut m.cov[y * m.w + x];
                    *c = ((*c as u32 * through as u32 + 127) / 255) as u8;
                }
            }
        }
        let shut = matches!(self.clips.last(), Some(Clip::None));
        self.clips.push(match new {
            Some(m) if !shut => Clip::Some(m),
            _ => Clip::None,
        });
    }

    fn source(&self, p: Paint<'a>) -> Option<Source> {
        let back = self.mat().inverse()?;
        let coords = self.face.variation_coordinates();
        let spread = |e: GradientExtend| match e {
            GradientExtend::Pad => Spread::Pad,
            GradientExtend::Repeat => Spread::Repeat,
            GradientExtend::Reflect => Spread::Reflect,
        };
        let sorted = |stops: &mut dyn Iterator<Item = ttf_parser::colr::ColorStop>| {
            let mut s: Vec<(f32, Color)> = stops.filter(|s| s.stop_offset.is_finite()).map(|s| (s.stop_offset, color(s.color))).collect();
            s.sort_by(|a, b| a.0.total_cmp(&b.0));
            s
        };
        // Where the line starts and ends is where its first and last colours are.
        fn fit(stops: &mut [(f32, Color)]) -> Option<(f32, f32)> {
            let (a, b) = (stops.first()?.0, stops.last()?.0);
            if b > a {
                stops.iter_mut().for_each(|s| s.0 = (s.0 - a) / (b - a));
            } else {
                stops.iter_mut().for_each(|s| s.0 = 0.0);
            }
            Some((a, b))
        }
        let between = |a: f32, b: f32, t: f32| a + (b - a) * t;
        Some(match p {
            Paint::Solid(c) => Source::Color(color(c)),
            Paint::LinearGradient(g) => {
                let mut stops = sorted(&mut g.stops(self.palette, coords));
                let (a, b) = fit(&mut stops)?;
                let (p0, p1, p2) = ((g.x0, g.y0), (g.x1, g.y1), (g.x2, g.y2));
                // The colours run at a right angle to the line from the first point to the third.
                let n = (p2.1 - p0.1, p0.0 - p2.0);
                let nn = n.0 * n.0 + n.1 * n.1;
                let d = (p1.0 - p0.0, p1.1 - p0.1);
                let along = if nn > 0.0 { (d.0 * n.0 + d.1 * n.1) / nn } else { return None };
                let end = (p0.0 + n.0 * along, p0.1 + n.1 * along);
                let at = |t: f32| (between(p0.0, end.0, t), between(p0.1, end.1, t));
                if along == 0.0 {
                    return None;
                }
                let (from, to) = if b > a { (at(a), at(b)) } else { (at(a), at(a + 1e-3)) };
                Source::Ramp(Ramp { along: Along::Line(from, to), stops, spread: if b > a { spread(g.extend) } else { Spread::Pad }, back })
            }
            Paint::RadialGradient(g) => {
                let mut stops = sorted(&mut g.stops(self.palette, coords));
                let (a, b) = fit(&mut stops)?;
                let at = |t: f32| ((between(g.x0, g.x1, t), between(g.y0, g.y1, t)), between(g.r0, g.r1, t));
                let ((c0, r0), (c1, r1)) = if b > a { (at(a), at(b)) } else { (at(a), at(a + 1e-3)) };
                Source::Ramp(Ramp { along: Along::Circles(c0, r0, c1, r1), stops, spread: if b > a { spread(g.extend) } else { Spread::Pad }, back })
            }
            Paint::SweepGradient(g) => {
                let mut stops = sorted(&mut g.stops(self.palette, coords));
                let (a, b) = fit(&mut stops)?;
                // Parts of a turn, against the clock from the right. They are kept as half turns less one.
                let at = |t: f32| (between(g.start_angle, g.end_angle, t) + 1.0) / 2.0;
                let (from, to) = (at(a), at(b));
                Source::Ramp(Ramp { along: Along::Turn((g.center_x, g.center_y), 0.0), stops: turn(&stops, from, to, spread(g.extend)), spread: Spread::Pad, back })
            }
        })
    }
}

/// The colours of a gradient that goes round from `from` to `to`, in parts of a turn, for the whole of one turn.
fn turn(stops: &[(f32, Color)], from: f32, to: f32, spread: Spread) -> Vec<(f32, Color)> {
    let (mut stops, mut from, mut to) = (stops.to_vec(), from, to);
    if from > to {
        // The other way round.
        (from, to) = (to, from);
        stops = stops.iter().rev().map(|s| (1.0 - s.0, s.1)).collect();
    }
    let wide = to - from;
    if spread == Spread::Pad || wide < 1.0 / 256.0 {
        return stops.iter().map(|s| (from + s.0 * wide, s.1)).collect();
    }
    let (first, last) = ((-from / wide).floor() as i32, ((1.0 - from) / wide).ceil() as i32);
    let mut out = Vec::new();
    for n in first..last {
        let at = |t: f32| from + (n as f32 + t) * wide;
        if spread == Spread::Reflect && n.rem_euclid(2) == 1 {
            out.extend(stops.iter().rev().map(|s| (at(1.0 - s.0), s.1)));
        } else {
            out.extend(stops.iter().map(|s| (at(s.0), s.1)));
        }
    }
    out
}

fn color(c: RgbaColor) -> Color {
    Color { r: c.red, g: c.green, b: c.blue, a: c.alpha }
}

fn op(m: CompositeMode) -> Op {
    use CompositeMode as C;
    match m {
        C::SourceOver | C::Clear | C::Destination => Op::SourceOver,
        C::Source => Op::Copy,
        C::DestinationOver => Op::DestinationOver,
        C::SourceIn => Op::SourceIn,
        C::DestinationIn => Op::DestinationIn,
        C::SourceOut => Op::SourceOut,
        C::DestinationOut => Op::DestinationOut,
        C::SourceAtop => Op::SourceAtop,
        C::DestinationAtop => Op::DestinationAtop,
        C::Xor => Op::Xor,
        C::Plus => Op::Lighter,
        C::Screen => Op::Screen,
        C::Overlay => Op::Overlay,
        C::Darken => Op::Darken,
        C::Lighten => Op::Lighten,
        C::ColorDodge => Op::ColorDodge,
        C::ColorBurn => Op::ColorBurn,
        C::HardLight => Op::HardLight,
        C::SoftLight => Op::SoftLight,
        C::Difference => Op::Difference,
        C::Exclusion => Op::Exclusion,
        C::Multiply => Op::Multiply,
        C::Hue => Op::Hue,
        C::Saturation => Op::Saturation,
        C::Color => Op::Color,
        C::Luminosity => Op::Luminosity,
    }
}

impl<'a> Painter<'a> for Painting<'a, '_> {
    fn outline_glyph(&mut self, g: GlyphId) {
        let m = self.mat();
        let mut pen = Outline { m, pb: PathBuilder::new(1.0) };
        self.face.outline_glyph(g, &mut pen);
        pen.pb.finish(true);
        self.outline = Some(pen.pb.contours.into_iter().map(|c| c.0).collect());
    }

    fn push_clip(&mut self) {
        let o = self.outline.take().unwrap_or_default();
        self.cut(o);
    }

    fn push_clip_box(&mut self, b: ClipBox) {
        let m = self.mat();
        self.cut(vec![[(b.x_min, b.y_min), (b.x_max, b.y_min), (b.x_max, b.y_max), (b.x_min, b.y_max)].map(|p| m.apply(p)).to_vec()]);
    }

    fn pop_clip(&mut self) {
        self.clips.pop();
    }

    fn paint(&mut self, p: Paint<'a>) {
        let outline = self.outline.take();
        let Some((w, h)) = self.size else {
            // A glyph of version 0 is painted whole, not through a cut.
            if self.clips.is_empty() {
                self.seen.extend(outline.iter().flatten().flatten());
            }
            return;
        };
        let Some(src) = self.source(p) else { return };
        let Some(out) = self.layers.iter_mut().rev().find_map(|l| l.0.as_mut()) else { return };
        match (outline, self.clips.last()) {
            (Some(o), None) => out.fill(&o, false, &src, 1.0, None, Op::SourceOver),
            (_, Some(Clip::Some(m))) => out.apply(m, &src, 1.0, None, Op::SourceOver),
            (_, Some(Clip::None)) => {}
            (None, None) => out.apply(&Mask { x: 0, y: 0, w, h, cov: vec![255; w * h] }, &src, 1.0, None, Op::SourceOver),
        }
    }

    fn push_layer(&mut self, mode: CompositeMode) {
        let new = self.size.filter(|(w, h)| (self.layers.len() + 1) * w * h <= ROOM).map(|(w, h)| Raster::new(w, h));
        self.layers.push((new, mode));
    }

    fn pop_layer(&mut self) {
        if self.layers.len() < 2 {
            return;
        }
        let Some((Some(top), mode)) = self.layers.pop() else { return };
        let Some(under) = self.layers.iter_mut().rev().find_map(|l| l.0.as_mut()) else { return };
        match mode {
            CompositeMode::Destination => {}
            CompositeMode::Clear => under.px.fill(0),
            _ => {
                let (w, h) = (top.w, top.h);
                let img = Rc::new(Image::new(w as u32, h as u32, top.px));
                let Some(tile) = Tile::new(img, Mat::ID, (false, false), false) else { return };
                under.apply(&Mask { x: 0, y: 0, w, h, cov: vec![255; w * h] }, &Source::Tile(tile), 1.0, None, op(mode));
            }
        }
    }

    fn push_transform(&mut self, t: ttf_parser::Transform) {
        let m = self.mat().then(&Mat { a: t.a, b: t.b, c: t.c, d: t.d, e: t.e, f: t.f });
        self.mats.push(m);
    }

    fn pop_transform(&mut self) {
        if self.mats.len() > 1 {
            self.mats.pop();
        }
    }
}

struct Outline {
    m: Mat,
    pb: PathBuilder,
}

impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.pb.move_to(self.m.apply((x, y)));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.pb.line_to(self.m.apply((x, y)));
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.pb.quad(self.m.apply((x1, y1)), self.m.apply((x, y)));
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.pb.cubic(self.m.apply((x1, y1)), self.m.apply((x2, y2)), self.m.apply((x, y)));
    }
    fn close(&mut self) {
        self.pb.finish(true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fontkit::{colr0, colr1, cpal, font, w, W};

    const RED: [u8; 4] = [255, 0, 0, 255];
    const GREEN: [u8; 4] = [0, 255, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];
    const INK: Color = Color { r: 9, g: 8, b: 7, a: 255 };

    /// Glyph 1 is a square from 50 to 950, glyph 2 one from 50 to 450; both 700 high.
    fn made(tables: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
        font(&['A'], 1, |g| if g == 2 { 500 } else { 1000 }, tables)
    }

    fn pic(data: &[u8], px: f32) -> Option<Picture> {
        let f = Face::parse(data, 0).unwrap();
        draw(&f, 1, px, INK, 0, 0.0)
    }

    /// The colour at a place given in units of the font.
    fn at(p: &Picture, px: f32, x: f32, y: f32) -> [u8; 4] {
        let (x, y) = ((x * px / 1000.0).floor() as i32 - p.left, (-y * px / 1000.0).floor() as i32 - p.top);
        if x < 0 || y < 0 || x as usize >= p.px.w || y as usize >= p.px.h {
            return [0; 4];
        }
        let i = (y as usize * p.px.w + x as usize) * 4;
        p.px.px[i..i + 4].try_into().unwrap()
    }

    #[test]
    fn layers_are_drawn_over_each_other_in_the_colours_of_the_palette() {
        let data = made(&[(b"CPAL", cpal(&[RED, BLUE])), (b"COLR", colr0(1, &[(1, 1), (2, 0xFFFF)]))]);
        let f = Face::parse(&data, 0).unwrap();
        assert!(any(&f) && has(&f, 1) && !has(&f, 2));
        let p = pic(&data, 100.0).unwrap();
        assert_eq!((p.left, p.top, p.px.w, p.px.h), (5, -70, 90, 70));
        assert_eq!(at(&p, 100.0, 700.0, 300.0), BLUE);
        assert_eq!(at(&p, 100.0, 200.0, 300.0), [9, 8, 7, 255], "the colour of the text");
        assert!(p.tinted);
        let plain = made(&[(b"CPAL", cpal(&[RED])), (b"COLR", colr0(1, &[(1, 0)]))]);
        assert!(!pic(&plain, 100.0).unwrap().tinted);
        assert!(!any(&Face::parse(&made(&[]), 0).unwrap()));
    }

    /// A glyph filled with the paint that follows.
    fn glyph(g: i32, paint: W) -> W {
        w().b(&[10]).b24(6).h(&[g]).b(&paint.0)
    }
    fn solid(colour: i32) -> W {
        w().b(&[2]).h(&[colour, 0x4000])
    }
    fn stops(extend: u8, list: &[(f32, i32)]) -> W {
        list.iter().fold(w().b(&[extend]).h(&[list.len() as i32]), |t, s| t.h(&[(s.0 * 16384.0) as i32, s.1, 0x4000]))
    }
    fn whole(paint: W) -> Vec<u8> {
        made(&[(b"CPAL", cpal(&[RED, GREEN, BLUE])), (b"COLR", colr1(1, &paint.0))])
    }

    #[test]
    fn gradients_run_along_lines_circles_and_turns() {
        let near = |c: [u8; 4], want: [u8; 4]| assert!(c.iter().zip(want).all(|(a, b)| a.abs_diff(b) < 24), "{c:?}, not {want:?}");
        // From the left edge to the right one; the third point makes the lines of one colour upright.
        let line = whole(glyph(1, w().b(&[4]).b24(16).h(&[0, 0, 1000, 0, 0, 1000]).b(&stops(0, &[(0.0, 0), (1.0, 2)]).0)));
        let p = pic(&line, 100.0).unwrap();
        near(at(&p, 100.0, 60.0, 300.0), RED);
        near(at(&p, 100.0, 500.0, 300.0), [127, 0, 127, 255]);
        near(at(&p, 100.0, 940.0, 300.0), BLUE);
        // The same again and again, and there and back.
        for (extend, want) in [(1, RED), (2, BLUE)] {
            let p = pic(&whole(glyph(1, w().b(&[4]).b24(16).h(&[0, 0, 500, 0, 0, 1000]).b(&stops(extend, &[(0.0, 0), (1.0, 2)]).0))), 100.0).unwrap();
            near(at(&p, 100.0, 520.0, 300.0), want);
        }
        let round = whole(glyph(1, w().b(&[6]).b24(16).h(&[500, 350, 0, 500, 350, 300]).b(&stops(0, &[(0.0, 1), (1.0, 2)]).0)));
        let p = pic(&round, 100.0).unwrap();
        near(at(&p, 100.0, 505.0, 350.0), GREEN);
        near(at(&p, 100.0, 100.0, 350.0), BLUE);
        // A whole turn against the clock from the right: a quarter of the way is up.
        let turn = whole(glyph(1, w().b(&[8]).b24(12).h(&[500, 350, -0x4000, 0x4000]).b(&stops(0, &[(0.0, 0), (0.25, 1), (0.5, 2), (1.0, 0)]).0)));
        let p = pic(&turn, 200.0).unwrap();
        near(at(&p, 200.0, 502.0, 690.0), GREEN);
        near(at(&p, 200.0, 60.0, 352.0), BLUE);
    }

    #[test]
    fn paints_are_moved_and_put_together() {
        // The narrow glyph, moved 400 to the right.
        let moved = whole(w().b(&[14]).b24(8).h(&[400, 0]).b(&glyph(2, solid(1)).0));
        let p = pic(&moved, 100.0).unwrap();
        assert_eq!((at(&p, 100.0, 100.0, 300.0), at(&p, 100.0, 600.0, 300.0)), ([0; 4], GREEN));
        // Red where the narrow one is, cut out of the wide one in blue and laid over it.
        let both = |mode: u8| {
            let first = glyph(2, solid(0));
            whole(w().b(&[32]).b24(8).b(&[mode]).b24(8 + first.0.len() as u32).b(&first.0).b(&glyph(1, solid(2)).0))
        };
        let look = |mode: u8| pic(&both(mode), 100.0).map(|p| (at(&p, 100.0, 200.0, 300.0), at(&p, 100.0, 700.0, 300.0))).unwrap();
        assert_eq!(look(3), (RED, BLUE), "over");
        assert_eq!(look(5), (RED, [0; 4]), "in");
        assert_eq!(look(7), ([0; 4], [0; 4]), "out");
        assert_eq!(look(8), ([0; 4], BLUE), "what is under, out");
    }

    #[test]
    fn a_paint_of_very_many_paints_is_not_drawn() {
        // Each of forty is made of two of the next.
        let mut bomb = w();
        for _ in 0..40 {
            bomb = bomb.b(&[32]).b24(8).b(&[3]).b24(8);
        }
        let data = whole(bomb.b(&glyph(1, solid(0)).0));
        assert!(weight(&Face::parse(&data, 0).unwrap(), GlyphId(1)).unwrap() > PAINTS);
        assert!(pic(&data, 20.0).is_none());
        // And one that is made of itself comes to nothing.
        let circle = whole(w().b(&[11]).h(&[1]));
        assert!(pic(&circle, 20.0).is_none());
    }

    fn png(c: [u8; 4], side: u32) -> Vec<u8> {
        let mut out = Vec::new();
        let mut e = png::Encoder::new(&mut out, side, side);
        e.set_color(png::ColorType::Rgba);
        let mut e = e.write_header().unwrap();
        e.write_image_data(&c.repeat((side * side) as usize)).unwrap();
        e.finish().unwrap();
        out
    }

    /// Three glyphs, of which the second has a picture 20 pixels to the em.
    fn pictured() -> [Vec<u8>; 2] {
        let p = png(GREEN, 20);
        let n = p.len() as u32;
        let sbix = w().h(&[1, 1]).l(&[1, 12]).h(&[20, 72]).l(&[20, 20, 28 + n, 28 + n]).h(&[0, -4]).b(b"png ").b(&p).0;
        // CBLC: one size, one stretch of glyphs, one offset for each; CBDT: metrics, length and picture.
        let cblc = w().h(&[3, 0]).l(&[1, 56, 24, 1, 0]).b(&[0; 24]).h(&[1, 1]).b(&[20, 20, 32, 1]).h(&[1, 1]).l(&[8]).h(&[1, 17]).l(&[4, 0, 9 + n]).0;
        let cbdt = w().h(&[3, 0]).b(&[20, 20, 0, 16, 20]).l(&[n]).b(&p).0;
        [made(&[(b"sbix", sbix)]), made(&[(b"CBLC", cblc), (b"CBDT", cbdt)])]
    }

    #[test]
    fn pictures_of_glyphs_are_drawn_at_the_size_asked_for() {
        for data in pictured() {
            let f = Face::parse(&data, 0).unwrap();
            assert!(has(&f, 1) && !has(&f, 2));
            let p = pic(&data, 40.0).unwrap();
            assert_eq!((p.left, p.top, p.px.w, p.px.h, p.tinted), (0, -32, 40, 40, false));
            assert_eq!(p.px.px[(20 * 40 + 20) * 4..][..4], GREEN);
        }
    }

    #[test]
    fn a_damaged_font_draws_something_or_nothing_but_does_not_upset() {
        let layered = glyph(1, w().b(&[4]).b24(16).h(&[0, 0, 500, 0, 0, 1000]).b(&stops(1, &[(0.0, 0), (1.0, 2)]).0));
        let first = w().b(&[12]).b24(7).b24(7 + layered.0.len() as u32).b(&layered.0).h(&[1, 0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 0]);
        let mut fonts = vec![
            made(&[(b"CPAL", cpal(&[RED, BLUE])), (b"COLR", colr0(1, &[(1, 1), (2, 0)]))]),
            whole(w().b(&[32]).b24(8).b(&[5]).b24(8 + first.0.len() as u32).b(&first.0).b(&glyph(2, solid(1)).0)),
        ];
        fonts.extend(pictured());
        for good in fonts {
            let try_it = |data: &[u8]| {
                if let Ok(f) = Face::parse(data, 0) {
                    let _ = (has(&f, 1), draw(&f, 1, 12.0, INK, 0, 0.0), draw(&f, 2, 12.0, INK, 3, 0.25));
                }
            };
            for i in 0..good.len() {
                try_it(&good[..i]);
                for v in [0x00, 0x7F, 0x80, 0xFF] {
                    let mut bad = good.clone();
                    bad[i] = v;
                    try_it(&bad);
                }
            }
        }
    }
}
