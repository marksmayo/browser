//! From the outline of a letter to how much of each pixel it covers.
//!
//! What a letter of ten pixels looks like is mostly decided here: whether its outline is first fitted to
//! the rows of pixels, at which fractions of a pixel it may stand, and whether the three colours of a
//! pixel are told apart. Each system has its own way, and people are used to that of theirs, so this
//! does on each what the other browsers there do.

use crate::css::Color;
use crate::font::Glyph;
use crate::map::HashMap;
use crate::look::Place;
use skrifa::instance::{Location, Size};
use skrifa::outline::{DrawSettings, Engine, GlyphStyles, HintingInstance, HintingOptions, OutlineGlyphCollection, OutlineGlyphFormat, OutlinePen, SmoothMode, Target};
use skrifa::{FontRef, GlyphId, MetadataProvider, Tag};
use std::sync::OnceLock;

/// How letters are drawn on a system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// As FreeType does lightly: fitted to the rows by looking at the outline, and covering what it covers.
    Fitted,
    /// As DirectWrite does: fitted by the font's own instructions, and tried at six points across a pixel.
    Told,
    /// The outline as it is, in grey.
    Plain,
}

pub const WAY: Way = if cfg!(windows) {
    Way::Told
} else if cfg!(target_os = "macos") {
    Way::Plain
} else {
    Way::Fitted
};

/// Letters larger than this are drawn as any other shape is.
const LARGEST: f32 = 256.0;

/// Of letters larger than this no browser tells the colours apart: their edges are little of them.
const LARGEST_LCD: f32 = 48.0;

/// What is asked for of a glyph, besides which it is.
#[derive(Clone, Copy, Debug)]
pub struct Ask {
    pub px: f32,
    /// How far right of a whole pixel it stands.
    pub x: f32,
    /// Drawn heavier or slanted, in a face that is not so by itself.
    pub bold: bool,
    pub lean: bool,
    /// Are the three colours of a pixel told apart?
    pub lcd: bool,
}

/// What fitting the glyphs of a face takes, kept from one to the next.
#[derive(Default)]
pub struct Fitter {
    styles: Option<GlyphStyles>,
    sizes: Vec<(u32, Option<HintingInstance>)>,
    /// Outlines by size, glyph and whether they are to lean: fitting one takes longer than all the rest,
    /// and a letter is wanted at each quarter of a pixel.
    shapes: HashMap<(u32, u16, bool), Shape>,
}

/// An outline in pixels, and whether its edges are to be smoothed up and down too.
struct Shape {
    parts: Vec<Part>,
    smooth: bool,
}

#[derive(Clone, Copy)]
enum Part {
    Move(f32, f32),
    Line(f32, f32),
    Quad(f32, f32, f32, f32),
    Cubic(f32, f32, f32, f32, f32, f32),
    Close,
}

impl OutlinePen for Shape {
    fn move_to(&mut self, x: f32, y: f32) {
        self.parts.push(Part::Move(x, y));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.parts.push(Part::Line(x, y));
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.parts.push(Part::Quad(cx, cy, x, y));
    }
    fn curve_to(&mut self, cx: f32, cy: f32, dx: f32, dy: f32, x: f32, y: f32) {
        self.parts.push(Part::Cubic(cx, cy, dx, dy, x, y));
    }
    fn close(&mut self) {
        self.parts.push(Part::Close);
    }
}

impl Fitter {
    /// For how many sizes of a face that is kept.
    const SIZES: usize = 8;
    /// How many outlines of a face are kept.
    const SHAPES: usize = 1024;

    fn at(&mut self, way: Way, px: f32, outlines: &OutlineGlyphCollection, place: &Location) -> Option<&HintingInstance> {
        if let Some(i) = self.sizes.iter().position(|s| s.0 == px.to_bits()) {
            return self.sizes[i].1.as_ref();
        }
        let (engine, mode) = match (way, outlines.format()) {
            (Way::Plain, _) => return None,
            (Way::Told, _) => (Engine::Interpreter, SmoothMode::Lcd),
            (Way::Fitted, Some(OutlineGlyphFormat::Glyf)) => (Engine::Auto(Some(self.styles.get_or_insert_with(|| GlyphStyles::new(outlines)).clone())), SmoothMode::Light),
            (Way::Fitted, _) => (Engine::AutoFallback, SmoothMode::Light),
        };
        let target = Target::Smooth { mode, symmetric_rendering: true, preserve_linear_metrics: false };
        let made = HintingInstance::new(outlines, Size::new(px), place, HintingOptions { engine, target }).ok();
        if self.sizes.len() >= Self::SIZES {
            self.sizes.remove(0);
        }
        self.sizes.push((px.to_bits(), made));
        self.sizes.last().and_then(|s| s.1.as_ref())
    }
}

/// What a font says in its `gasp` table of text of a size: whether it is to be fitted to the pixels, and
/// whether its edges are to be smoothed up and down too. One that says nothing of it gets that if it is
/// large or has no instructions.
fn wishes(font: &FontRef, px: f32) -> (bool, bool) {
    let table = |tag: &[u8; 4]| font.table_data(Tag::new(tag)).map_or(&[][..], |d| d.as_bytes());
    let gasp = table(b"gasp");
    let word = |i: usize| gasp.get(i * 2..i * 2 + 2).map_or(0, |b| u16::from_be_bytes([b[0], b[1]]));
    let told = (0..word(1) as usize).map(|i| (word(2 + i * 2), word(3 + i * 2))).find(|r| px.round() <= r.0 as f32);
    match told {
        Some((_, flags)) if word(0) >= 1 => (flags & 4 != 0, flags & 8 != 0),
        _ => (true, px > 20.0 || [b"fpgm", b"prep"].iter().all(|t| table(t).is_empty())),
    }
}

/// The lines an outline comes down to, in units of samples across and rows down.
struct Lines {
    all: Vec<((f32, f32), (f32, f32))>,
    /// From pixels to those units: how many to the pixel, and what is added to x first.
    by: (f32, f32),
    add: f32,
    lean: f32,
    /// Heights are brought to quarters of a pixel, as Skia has them.
    snaps: bool,
    start: (f32, f32),
    at: (f32, f32),
}

impl Lines {
    fn to(&self, x: f32, y: f32) -> (f32, f32) {
        ((x + y * self.lean + self.add) * self.by.0, -y * self.by.1)
    }

    fn snap(&self, y: f32) -> f32 {
        if self.snaps { (y * 4.0 + 0.5).floor() / 4.0 } else { y }
    }

    fn line(&mut self, b: (f32, f32)) {
        let a = std::mem::replace(&mut self.at, b);
        self.all.push(((a.0, self.snap(a.1)), (b.0, self.snap(b.1))));
    }

    /// A curve in as many lines as it takes to look like one; `bend` is how far it is from a straight one.
    fn curve(&mut self, end: (f32, f32), bend: (f32, f32), of: impl Fn(f32) -> (f32, f32)) {
        let (x, y) = (bend.0.abs(), bend.1.abs());
        // In 64ths of a pixel; half a step of it is worth a bit of the number of lines.
        let far = ((x.max(y) + x.min(y) / 2.0) * 64.0 + 4.0).min(1e6) as u32 >> 3;
        let steps = 1 << ((32 - far.leading_zeros()) / 2).clamp(1, 6);
        let mut from = (self.at.0, self.snap(self.at.1));
        let mut last = self.at;
        for i in 1..=steps {
            let p = if i == steps { end } else { of(i as f32 / steps as f32) };
            let mut q = (p.0, self.snap(p.1));
            // A long piece ends on a whole row, where the curve is at that height.
            if self.snaps && i < steps && (p.1 - last.1).abs() >= 2.0 {
                let y = p.1.round();
                q = (p.0 + (p.0 - last.0) / (p.1 - last.1) * (y - p.1), y);
            }
            self.all.push((from, q));
            (from, last) = (q, p);
        }
        self.at = end;
    }

    fn quad(&mut self, m: (f32, f32), b: (f32, f32)) {
        let a = self.at;
        let bend = ((2.0 * m.0 - a.0 - b.0) / 4.0, (2.0 * m.1 - a.1 - b.1) / 4.0);
        self.curve(b, bend, |t| {
            let s = 1.0 - t;
            (a.0 * s * s + 2.0 * m.0 * s * t + b.0 * t * t, a.1 * s * s + 2.0 * m.1 * s * t + b.1 * t * t)
        });
    }
}

impl OutlinePen for Lines {
    fn move_to(&mut self, x: f32, y: f32) {
        self.close();
        self.start = self.to(x, y);
        self.at = self.start;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.line(self.to(x, y));
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let (a, m, b) = (self.at, self.to(cx, cy), self.to(x, y));
        // In two where it turns back up or down.
        let (u, v) = (a.1 - m.1, m.1 - b.1);
        if u * v < 0.0 {
            let t = u / (u - v);
            let (p, q) = (a.0 + (m.0 - a.0) * t, m.0 + (b.0 - m.0) * t);
            let top = (p + (q - p) * t, a.1 - u * t);
            self.quad((p, top.1), top);
            self.quad((q, top.1), b);
        } else {
            self.quad(m, b);
        }
    }

    fn curve_to(&mut self, cx: f32, cy: f32, dx: f32, dy: f32, x: f32, y: f32) {
        let (a, c, d, b) = (self.at, self.to(cx, cy), self.to(dx, dy), self.to(x, y));
        let bend = |a: f32, c: f32, d: f32, b: f32| (2.0 * c - a - d).abs().max((2.0 * d - c - b).abs());
        self.curve(b, (bend(a.0, c.0, d.0, b.0), bend(a.1, c.1, d.1, b.1)), |t| {
            let s = 1.0 - t;
            let (i, j, k, l) = (s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t);
            (a.0 * i + c.0 * j + d.0 * k + b.0 * l, a.1 * i + c.1 * j + d.1 * k + b.1 * l)
        });
    }

    fn close(&mut self) {
        if self.at != self.start {
            self.line(self.start);
        }
    }
}

/// How much of each sample is covered: `w` across and `h` down.
fn covered(lines: &Lines, (x0, y0): (f32, f32), w: usize, h: usize) -> Vec<f32> {
    let mut r = ab_glyph_rasterizer::Rasterizer::new(w, h);
    let at = |p: (f32, f32)| ab_glyph_rasterizer::point(p.0 - x0, p.1 - y0);
    for l in &lines.all {
        r.draw_line(at(l.0), at(l.1));
    }
    let mut out = vec![0.0; w * h];
    r.for_each_pixel(|i, c| out[i] = c.min(1.0));
    out
}

/// Which samples are inside the outline, tried at one point in each, half way down.
fn hit(lines: &Lines, (x0, y0): (f32, f32), w: usize, h: usize) -> Vec<f32> {
    // How far into a sample the point is: what the letters of DirectWrite fit best.
    const INTO: f32 = 0.25;
    let mut turns = vec![0i16; w * h];
    for &(a, b) in &lines.all {
        let (top, end, way) = if a.1 < b.1 { (a, b, 1) } else { (b, a, -1) };
        let slope = (end.0 - top.0) / (end.1 - top.1);
        let rows = (top.1 - y0 - 0.5).ceil().max(0.0) as usize..((end.1 - y0 - 0.5).ceil().max(0.0) as usize).min(h);
        for row in rows {
            let x = top.0 + (row as f32 + 0.5 + y0 - top.1) * slope - x0;
            // Rounded up, without the call that `ceil` is.
            let past = (x - INTO).max(0.0);
            let first = past as usize + (past as usize as f32 != past) as usize;
            if first < w {
                let turn = &mut turns[row * w + first];
                *turn = turn.wrapping_add(way);
            }
        }
    }
    let mut out = vec![0.0; w * h];
    for (row, turns) in out.chunks_exact_mut(w).zip(turns.chunks_exact(w)) {
        let mut round = 0i16;
        for (v, t) in row.iter_mut().zip(turns) {
            round = round.wrapping_add(*t);
            *v = (round != 0) as u8 as f32;
        }
    }
    out
}

/// For each colour of a pixel, how much of it (of 256) comes from each of the four samples of the pixel
/// before, its own and the next: what Skia spreads the colours with, so that no edge looks coloured.
const SPREAD: [[u16; 12]; 3] = [
    [0x03, 0x0b, 0x1c, 0x33, 0x40, 0x39, 0x24, 0x10, 0x05, 0x01, 0x00, 0x00],
    [0x00, 0x02, 0x08, 0x16, 0x2b, 0x3d, 0x3d, 0x2b, 0x16, 0x08, 0x02, 0x00],
    [0x00, 0x00, 0x01, 0x05, 0x10, 0x24, 0x39, 0x40, 0x33, 0x1c, 0x0b, 0x03],
];

/// A glyph of a font, as it is drawn on this system.
pub fn glyph(data: &[u8], index: u32, places: &[Place], fitter: &mut Fitter, gid: u16, ask: Ask) -> Glyph {
    drawn(WAY, data, index, places, fitter, gid, ask).unwrap_or_else(Glyph::empty)
}

/// The outline of a glyph at a size, fitted as the system does it.
fn shape(way: Way, data: &[u8], index: u32, places: &[Place], fitter: &mut Fitter, gid: u16, px: f32, lean: bool) -> Option<Shape> {
    let font = FontRef::from_index(data, index).ok()?;
    let outlines = font.outline_glyphs();
    let outline = outlines.get(GlyphId::new(gid as u32))?;
    let place = font.axes().location(places.iter().map(|p| (Tag::new(&p.0), f32::from_bits(p.1))));
    let (fits, smooth) = if way == Way::Told { wishes(&font, px) } else { (true, true) };
    let mut out = Shape { parts: Vec::new(), smooth };
    // A slanted letter has no stems to fit.
    if let Some(f) = Some(()).filter(|_| fits && !(lean && way == Way::Fitted)).and_then(|_| fitter.at(way, px, &outlines, &place)) {
        if outline.draw(DrawSettings::hinted(f, false), &mut out).is_ok() {
            return Some(out);
        }
        out.parts.clear();
    }
    outline.draw(DrawSettings::unhinted(Size::new(px), &place), &mut out).ok()?;
    Some(out)
}

fn drawn(way: Way, data: &[u8], index: u32, places: &[Place], fitter: &mut Fitter, gid: u16, ask: Ask) -> Option<Glyph> {
    let px = ask.px;
    if !(px > 0.0 && px < 16384.0) {
        return None;
    }
    let way = if px > LARGEST { Way::Plain } else { way };
    let key = (px.to_bits(), gid, ask.lean);
    if !fitter.shapes.contains_key(&key) {
        let made = shape(way, data, index, places, fitter, gid, px, ask.lean)?;
        if fitter.shapes.len() >= Fitter::SHAPES {
            fitter.shapes.clear();
        }
        fitter.shapes.insert(key, made);
    }
    let Shape { parts, smooth } = &fitter.shapes[&key];
    let smooth = *smooth;
    let lcd = ask.lcd && way != Way::Plain && px <= LARGEST_LCD;
    // Are samples tried at a point, or is it found how much of each is covered?
    let tried = way == Way::Told && (lcd || !smooth);
    // How many samples there are across a pixel, and how many rows down.
    let (across, down) = match way {
        _ if tried => (6, if smooth { 5 } else { 1 }),
        _ if px > LARGEST => (1, 1),
        _ => (4, 1),
    };
    // Skia makes letters heavier by less of their size the larger they are.
    let extra = if ask.bold { px * (1.0 / 24.0 + ((px - 9.0) / 27.0).clamp(0.0, 1.0) * (1.0 / 32.0 - 1.0 / 24.0)) } else { 0.0 };
    let mut lines = Lines {
        all: Vec::with_capacity(64),
        by: (across as f32, down as f32),
        add: ask.x - extra / 2.0,
        lean: if ask.lean { 0.25 } else { 0.0 },
        snaps: way == Way::Fitted,
        start: (0.0, 0.0),
        at: (0.0, 0.0),
    };
    for part in parts {
        match *part {
            Part::Move(x, y) => lines.move_to(x, y),
            Part::Line(x, y) => lines.line_to(x, y),
            Part::Quad(cx, cy, x, y) => lines.quad_to(cx, cy, x, y),
            Part::Cubic(cx, cy, dx, dy, x, y) => lines.curve_to(cx, cy, dx, dy, x, y),
            Part::Close => lines.close(),
        }
    }
    lines.close();
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in lines.all.iter().flat_map(|l| [l.0, l.1]) {
        (x0, y0, x1, y1) = (x0.min(p.0), y0.min(p.1), x1.max(p.0), y1.max(p.1));
    }
    if !(x1 > x0 && y1 > y0) {
        return None;
    }
    // The colours of a pixel reach into the next.
    let margin = if lcd { 1.0 } else { 0.0 };
    let (sx, sy) = (across as f32, down as f32);
    let (left, top) = ((x0 / sx).floor() - margin, (y0 / sy).floor());
    let (w, h) = (((x1 / sx + extra).ceil() + margin - left) as usize, ((y1 / sy).ceil() - top) as usize);
    if w.saturating_mul(h) > 1 << 26 {
        return None;
    }
    let wide = w * across;
    let cover = if tried { hit } else { covered };
    let mut dots = cover(&lines, (left * sx, top * sy), wide, h * down);
    if ask.bold {
        // Each stroke that much wider: a sample has the most of those before it, and a part of one more.
        let (more, part) = ((extra * sx) as usize, (extra * sx).fract());
        for row in dots.chunks_exact_mut(wide) {
            for x in (0..wide).rev() {
                let far = if x > more { row[x - more - 1] * part } else { 0.0 };
                row[x] = row[x.saturating_sub(more)..=x].iter().fold(far, |a, b| a.max(*b));
            }
        }
    }
    let mut cov = vec![0u8; w * h * if lcd { 3 } else { 1 }];
    // The samples of a row of pixels, with a pixel of nothing on both sides.
    let mut line = vec![0.0f32; wide + 2 * across];
    // For each of those, all before it together.
    let mut sums = vec![0.0f32; line.len() + 1];
    for y in 0..h {
        line.fill(0.0);
        for row in dots[y * down * wide..(y + 1) * down * wide].chunks_exact(wide) {
            for (l, d) in line[across..].iter_mut().zip(row) {
                *l += d;
            }
        }
        for i in 0..line.len() {
            sums[i + 1] = sums[i] + line[i];
        }
        for x in 0..w {
            let sum = |from: usize, n: usize| sums[x * across + from + n] - sums[x * across + from];
            let near = &line[x * across..(x + 3) * across];
            if !lcd {
                cov[y * w + x] = (sum(across, across) / (sx * sy) * 255.0 + 0.5) as u8;
                continue;
            }
            for k in 0..3 {
                // For the one a pixel's width about the middle of the colour, for the other as `SPREAD` has it.
                let of = if way == Way::Told {
                    sum(4 + k * 2, 6) * 255.0 / (6.0 * sy) + 0.01
                } else {
                    near.iter().zip(&SPREAD[k]).map(|(d, &s)| (d * 255.0).round() * s as f32).sum::<f32>() / 256.0
                };
                cov[(y * w + x) * 3 + k] = of.min(255.0) as u8;
            }
        }
    }
    Some(Glyph { w, h, left: left as i32, top: top as i32, cov, lcd, px: Vec::new() })
}

/// From where to where a glyph as it is in the font is between two heights below the baseline.
pub fn crossing(data: &[u8], index: u32, places: &[Place], gid: u16, px: f32, lean: bool, (top, end): (f32, f32)) -> Option<(f32, f32)> {
    let font = FontRef::from_index(data, index).ok()?;
    let place = font.axes().location(places.iter().map(|p| (Tag::new(&p.0), f32::from_bits(p.1))));
    let mut lines = Lines { all: Vec::new(), by: (1.0, 1.0), add: 0.0, lean: if lean { 0.25 } else { 0.0 }, snaps: false, start: (0.0, 0.0), at: (0.0, 0.0) };
    font.outline_glyphs().get(GlyphId::new(gid as u32))?.draw(DrawSettings::unhinted(Size::new(px), &place), &mut lines).ok()?;
    lines.close();
    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
    for &(a, b) in &lines.all {
        let (a, b) = if a.1 <= b.1 { (a, b) } else { (b, a) };
        if b.1 < top || a.1 > end {
            continue;
        }
        let at = |y: f32| if b.1 > a.1 { a.0 + (b.0 - a.0) * (y - a.1) / (b.1 - a.1) } else { a.0 };
        for x in if b.1 > a.1 { [at(a.1.max(top)), at(b.1.min(end))] } else { [a.0, b.0] } {
            (lo, hi) = (lo.min(x), hi.max(x));
        }
    }
    (lo <= hi).then_some((lo, hi))
}

/// What becomes of how much a letter covers, by how light its colour is: thin dark strokes would look
/// too thin, and light ones too heavy, if colours were mixed as the numbers for them are.
fn tables() -> &'static [[u8; 256]; 8] {
    static TABLES: OnceLock<[[u8; 256]; 8]> = OnceLock::new();
    TABLES.get_or_init(|| {
        // How much dark strokes are helped, and the power that leads from a number to light; none: as sRGB has it.
        let (contrast, power) = if WAY == Way::Told { (1.0, None) } else { (0.2, Some(1.1875)) };
        std::array::from_fn(|level| table(level, contrast, power))
    })
}

fn table(level: usize, contrast: f32, power: Option<f32>) -> [u8; 256] {
    let light = |v: f32| match power {
        Some(p) => v.powf(p),
        None if v <= 0.04045 => v / 12.92,
        None => ((v + 0.055) / 1.055).powf(2.4),
    };
    let number = |v: f32| match power {
        Some(p) => v.powf(1.0 / p),
        None if v <= 0.003_130_8 => v * 12.92,
        None => 1.055 * v.powf(1.0 / 2.4) - 0.055,
    };
    let ink = (level << 5 | level << 2 | level >> 1) as f32 / 255.0;
    let paper = 1.0 - ink;
    let (li, lp) = (light(ink), light(paper));
    std::array::from_fn(|i| {
        let raw = i as f32 / 255.0;
        let a = raw + (1.0 - raw) * contrast * lp * raw;
        let a = if (ink - paper).abs() < 1.0 / 256.0 { a } else { (number(li * a + (1.0 - a) * lp) - paper) / (ink - paper) };
        (a * 255.0 + 0.5) as u8
    })
}

/// How strong the colours of an ink are, which is all of it that matters to the edges of its letters.
pub fn strength(c: Color) -> u32 {
    (c.r as u32 >> 5) << 6 | (c.g as u32 >> 5) << 3 | c.b as u32 >> 5
}

/// Make the letter ready for an ink. That is done once, for the letter and the strength of the ink, so
/// that to paint it takes no more than mixing.
pub fn inked(mut g: Glyph, c: Color) -> Glyph {
    if g.lcd {
        // In steps of a 32nd, as Skia keeps them.
        let table = |v: u8| tables()[v as usize >> 5].map(|m| (m >> 3) + (m >> 7));
        let (r, green, b) = (table(c.r), table(c.g), table(c.b));
        g.cov = g.cov.as_chunks::<3>().0.iter().flat_map(|m| [b[m[2] as usize], green[m[1] as usize], r[m[0] as usize], 0]).collect();
    }
    g
}

/// The table for grey text in `c`, on the system that has one for it.
pub fn ink(c: Color) -> Option<&'static [u8; 256]> {
    let light = (c.r as u32 * 54 + c.g as u32 * 183 + c.b as u32 * 19) >> 8;
    (WAY == Way::Told).then(|| &tables()[light as usize >> 5])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fontkit::{font, w};

    /// The letter of a font of squares, which has half an em of room and is seven tenths of one high.
    fn square(way: Way, tables: &[(&[u8; 4], Vec<u8>)], ask: Ask) -> Glyph {
        let chars: Vec<char> = (' '..='~').collect();
        drawn(way, &font(&chars, 0, |_| 500, tables), 0, &[], &mut Fitter::default(), 41, ask).expect("a glyph")
    }

    const ASK: Ask = Ask { px: 10.0, x: 0.0, bold: false, lean: false, lcd: false };

    #[test]
    fn a_letter_covers_what_its_outline_does() {
        // From half a pixel to four and a half, and seven up from the baseline.
        for way in [Way::Fitted, Way::Told, Way::Plain] {
            let g = square(way, &[], ASK);
            assert_eq!((g.w, g.h, g.left, g.top, g.lcd), (5, 7, 0, -7, false), "{way:?}");
            for row in g.cov.chunks(5) {
                assert_eq!(row[1..4], [255; 3], "{way:?}");
                assert!(row[0].abs_diff(128) <= 1 && row[4].abs_diff(128) <= 1, "{way:?}: {row:?}");
            }
        }
    }

    #[test]
    fn a_letter_stands_at_a_part_of_a_pixel() {
        let g = square(Way::Plain, &[], Ask { x: 0.25, ..ASK });
        assert!(g.cov[0].abs_diff(64) <= 1 && g.cov[4].abs_diff(191) <= 1, "{:?}", &g.cov[..5]);
        let g = square(Way::Plain, &[], Ask { x: 0.5, ..ASK });
        assert_eq!((g.w, g.left, g.cov[0]), (4, 1, 255), "just on the pixels");
    }

    #[test]
    fn the_colours_of_a_pixel_are_told_apart() {
        for way in [Way::Fitted, Way::Told] {
            let g = square(way, &[], Ask { lcd: true, ..ASK });
            assert!(g.lcd && g.cov.len() == g.w * g.h * 3 && (g.w, g.left) == (7, -1), "{way:?}");
            let row: Vec<u8> = g.cov[..21].to_vec();
            // The left edge is in the middle of a pixel: blue is mostly inside, red mostly not.
            assert!(row[3] < row[4] && row[4] < row[5], "{way:?}: {row:?}");
            assert!(row[15] > row[16] && row[16] > row[17], "{way:?}: {row:?}");
            assert!(row[9..12].iter().all(|&v| v >= 254), "{way:?}: {row:?}");
            // All of it is there, whichever colour has it; Skia's numbers come to a little more.
            let sum = row.iter().map(|&v| v as u32).sum::<u32>();
            assert!(sum.abs_diff(4 * 3 * 255) < 100, "{way:?}: {sum}");
        }
    }

    #[test]
    fn letters_are_fitted_to_the_rows_lightly() {
        // 7.28 rows high as it is.
        let ask = Ask { px: 10.4, ..ASK };
        let plain = square(Way::Plain, &[], ask);
        assert!(plain.h == 8 && plain.cov[2] < 100, "{:?}", plain.cov);
        let fitted = square(Way::Fitted, &[], ask);
        assert!((fitted.h, fitted.cov[2]) == (7, 255), "{:?}", fitted.cov);
        assert_eq!(fitted.w, plain.w, "but not across");
    }

    #[test]
    fn large_letters_are_shapes_like_any() {
        let g = square(WAY, &[], Ask { px: 300.0, lcd: true, ..ASK });
        assert_eq!((g.lcd, g.h, g.cov.len()), (false, 210, g.w * g.h));
        // Well before that their colours are not told apart any more.
        let lcd = |px: f32| square(Way::Told, &[], Ask { px, lcd: true, ..ASK }).lcd;
        assert_eq!((lcd(48.0), lcd(49.0)), (true, false));
    }

    #[test]
    fn a_letter_is_made_ready_for_its_ink() {
        let c = |v: u8| Color { r: v, g: 0, b: 255, a: 255 };
        let g = square(Way::Told, &[], Ask { lcd: true, ..ASK });
        let (n, ready) = (g.w * g.h, inked(g, c(0)));
        assert_eq!(ready.cov.len(), n * 4);
        // Nothing beside the letter, and all of the colour in its middle.
        assert_eq!((&ready.cov[..4], &ready.cov[12..16]), (&[0; 4][..], &[32, 32, 32, 0][..]));
        assert_eq!((strength(c(0)), strength(c(31)), strength(c(255))), (7, 7, 7 << 6 | 7));
    }

    #[test]
    fn a_letter_made_heavier_grows_to_both_sides() {
        let (thin, thick) = (square(Way::Plain, &[], Ask { px: 24.0, ..ASK }), square(Way::Plain, &[], Ask { px: 24.0, bold: true, ..ASK }));
        let ink = |g: &Glyph| g.cov[..g.w].iter().map(|&c| c as u32).sum::<u32>();
        // 0.86 of a pixel more of stem, in a row that is covered for four fifths.
        assert!((ink(&thick) - ink(&thin)).abs_diff(176) <= 20, "{} and {}", ink(&thin), ink(&thick));
        assert_eq!(thick.h, thin.h);
    }

    #[test]
    fn a_font_says_at_which_sizes_it_is_smoothed() {
        let gasp = w().h(&[1, 3, 8, 10, 16, 5, 0xFFFF, 15]).0;
        let of = |tables: &[(&[u8; 4], Vec<u8>)], px: f32| wishes(&FontRef::new(&font(&['a'], 0, |_| 500, tables)).unwrap(), px);
        let with: &[(&[u8; 4], Vec<u8>)] = &[(b"gasp", gasp)];
        assert_eq!([8.0, 9.0, 16.4, 17.0].map(|px| of(with, px)), [(false, true), (true, false), (true, false), (true, true)]);
        // Without the table it goes by the size, for fonts that have instructions.
        assert_eq!(of(&[], 12.0), (true, true));
        let told: &[(&[u8; 4], Vec<u8>)] = &[(b"prep", vec![0xB0, 0])];
        assert_eq!([20.0, 20.5].map(|px| of(told, px).1), [false, true]);
    }

    #[test]
    fn where_a_glyph_crosses_a_line_is_known() {
        let data = font(&['a'], 0, |_| 500, &[]);
        let at = |band| crossing(&data, 0, &[], 1, 10.0, false, band);
        assert_eq!(at((-5.0, -4.0)), Some((0.5, 4.5)));
        assert_eq!((at((1.0, 2.0)), at((-9.0, -8.0))), (None, None));
    }

    #[test]
    fn dark_letters_are_helped_and_light_ones_are_not() {
        for (contrast, power) in [(1.0, None), (0.2, Some(1.1875))] {
            let (black, white) = (table(0, contrast, power), table(7, contrast, power));
            for t in [&black, &white] {
                assert_eq!((t[0], t[255]), (0, 255));
                assert!(t.windows(2).all(|p| p[0] <= p[1]), "never less for more");
            }
            assert!(white[128] > black[128], "light spreads: {} and {}", white[128], black[128]);
        }
    }
}
