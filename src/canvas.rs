//! The canvas element's 2D drawing. A surface belongs to an element (its key is the node) or to
//! an OffscreenCanvas or ImageBitmap (keys from `LOOSE` on). `dom.js` holds the objects that
//! scripts see and hands each call over as a number or a line of text with numbers.

use crate::css::{parse_color, tokenize, Color, Len, Prop, Tok, Val};
use crate::font::Fonts;
use crate::layout::Image;
use crate::vector::{cover, dist, stroke, Along, Cap, Join, Mask, Mat, Op, PathBuilder, Pen, Pt, Ramp, Raster, Source, Spread, Tile};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

/// The first key that is not an element's.
pub const LOOSE: u64 = 1 << 40;
/// The largest side, and the most pixels, a surface may have.
const SIDE: usize = 16384;
const AREA: usize = 1 << 27;

#[derive(Clone)]
enum Ink {
    Color(Color),
    Ramp(Along, Vec<(f32, Color)>),
    Pattern(Rc<Image>, (bool, bool), Mat),
}

#[derive(Clone)]
struct State {
    m: Mat,
    /// What fills and strokes.
    ink: [Ink; 2],
    pen: Pen,
    alpha: f32,
    op: Op,
    shadow: Color,
    blur: f32,
    offset: Pt,
    smooth: bool,
    clip: Option<Rc<Vec<u8>>>,
    families: Vec<String>,
    size: f32,
    weight: u16,
    italic: bool,
    align: u8,
    baseline: u8,
    spacing: f32,
}

impl State {
    fn new() -> State {
        State {
            m: Mat::ID,
            ink: [Ink::Color(Color::BLACK), Ink::Color(Color::BLACK)],
            pen: Pen::default(),
            alpha: 1.0,
            op: Op::SourceOver,
            shadow: Color::TRANSPARENT,
            blur: 0.0,
            offset: (0.0, 0.0),
            smooth: true,
            clip: None,
            families: vec!["sans-serif".into()],
            size: 10.0,
            weight: 400,
            italic: false,
            align: 0,
            baseline: 0,
            spacing: 0.0,
        }
    }
}

struct Surface {
    out: Raster,
    st: State,
    stack: Vec<State>,
    /// The current path, in pixels.
    path: PathBuilder,
    /// Where the current part of it began.
    start: Pt,
    /// Put aside while a Path2D is drawn, with the transforms its parts were added under.
    aside: Option<(PathBuilder, Pt)>,
    nested: Vec<Mat>,
    /// Pictures of another origin are on it: scripts may not read it.
    tainted: bool,
    shown: Option<Rc<Image>>,
}

thread_local! {
    static SURFACES: RefCell<HashMap<u64, Surface>> = RefCell::new(HashMap::new());
    static CHANGED: Cell<bool> = const { Cell::new(false) };
}

/// A new page: the old one's surfaces are not needed any more.
pub fn new_page() {
    SURFACES.with(|s| s.borrow_mut().clear());
}

/// Has anything been drawn on an element since this was last asked?
pub fn take_changed() -> bool {
    CHANGED.with(|c| c.replace(false))
}

/// What a canvas shows; nothing if it was never drawn on.
pub fn image(key: u64) -> Option<Rc<Image>> {
    SURFACES.with(|s| s.borrow_mut().get_mut(&key).map(|s| s.image()))
}

pub fn readable(key: u64) -> bool {
    SURFACES.with(|s| s.borrow().get(&key).is_none_or(|s| !s.tainted))
}

fn color(s: &str) -> Option<Color> {
    let toks = tokenize(s);
    let mut it = toks.iter().filter(|t| !matches!(t, Tok::Ws));
    match (it.next(), it.next()) {
        (Some(t), None) => parse_color(t).map(|c| c.unwrap_or(Color::BLACK)),
        _ => None,
    }
}

/// A colour the way scripts read it back.
fn written(c: Color) -> String {
    if c.a == 255 {
        return format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b);
    }
    // As few digits as still say which of the 256 steps it is.
    let a = c.a as f32 / 255.0;
    let short = (a * 100.0).round() / 100.0;
    let a = if (short * 255.0).round() as u8 == c.a { short } else { (a * 1000.0).round() / 1000.0 };
    format!("rgba({}, {}, {}, {a})", c.r, c.g, c.b)
}

fn mapped(contours: &[(Vec<Pt>, bool)], m: Mat) -> Vec<Vec<Pt>> {
    contours.iter().map(|c| c.0.iter().map(|&p| m.apply(p)).collect()).collect()
}

/// Smear a mask, close to a Gaussian of this deviation.
fn soften(m: &mut [u8], w: usize, h: usize, sigma: f32) {
    let r = (sigma * 1.88 / 2.0).round() as usize;
    if r == 0 {
        return;
    }
    let mut line = vec![0u32; w.max(h)];
    for _ in 0..3 {
        for (count, len, step, jump) in [(h, w, 1, w), (w, h, w, 1)] {
            for i in 0..count {
                let at = |k: usize| i * jump + k * step;
                let mut sum = 0u32;
                for k in 0..len + r {
                    if k < len {
                        line[k] = m[at(k)] as u32;
                        sum += line[k];
                    }
                    if k > 2 * r {
                        sum -= line[k - 2 * r - 1];
                    }
                    if k >= r {
                        m[at(k - r)] = (sum / (2 * r as u32 + 1)) as u8;
                    }
                }
            }
        }
    }
}

impl Surface {
    fn new(w: usize, h: usize) -> Surface {
        let (w, h) = if w > SIDE || h > SIDE || w * h > AREA { (0, 0) } else { (w, h) };
        Surface { out: Raster::new(w, h), st: State::new(), stack: Vec::new(), path: PathBuilder::new(1.0), start: (0.0, 0.0), aside: None, nested: Vec::new(), tainted: false, shown: None }
    }

    fn image(&mut self) -> Rc<Image> {
        let (out, tainted) = (&self.out, self.tainted);
        self.shown
            .get_or_insert_with(|| {
                let mut i = Image::new(out.w as u32, out.h as u32, out.px.clone());
                i.open = !tainted;
                Rc::new(i)
            })
            .clone()
    }

    fn source(&self, which: usize) -> Option<Source> {
        Some(match &self.st.ink[which] {
            Ink::Color(c) => Source::Color(*c),
            Ink::Ramp(along, stops) => {
                let nothing = match along {
                    Along::Line(a, b) => a == b,
                    Along::Circles(a, r, b, s) => a == b && r == s,
                    Along::Turn(..) => false,
                };
                if nothing || stops.is_empty() {
                    return None;
                }
                Source::Ramp(Ramp { along: along.clone(), stops: stops.clone(), spread: Spread::Pad, back: self.st.m.inverse()? })
            }
            Ink::Pattern(img, repeat, m) => Source::Tile(Tile::new(img.clone(), self.st.m.then(m), *repeat, self.st.smooth)?),
        })
    }

    /// Put a shape, given in pixels, on the surface, with its shadow.
    fn put(&mut self, polys: &[Vec<Pt>], evenodd: bool, src: &Source) {
        let st = &self.st;
        let clip = st.clip.as_ref().map(|c| &c[..]);
        if st.shadow.a > 0 && (st.blur > 0.0 || st.offset != (0.0, 0.0)) {
            let sigma = (st.blur / 2.0).min(150.0);
            let pad = (sigma * 3.0).ceil();
            let (dx, dy) = (st.offset.0 + pad, st.offset.1 + pad);
            let moved: Vec<Vec<Pt>> = polys.iter().map(|c| c.iter().map(|p| (p.0 + dx, p.1 + dy)).collect()).collect();
            let (w, h) = (self.out.w + pad as usize * 2, self.out.h + pad as usize * 2);
            if let Some(mut m) = cover(&moved, w, h, evenodd) {
                // The shape's own transparency thins the shadow.
                match src {
                    Source::Color(c) if c.a == 255 => {}
                    Source::Color(c) => m.cov.iter_mut().for_each(|v| *v = (*v as u32 * c.a as u32 / 255) as u8),
                    _ => {
                        let mut layer = Raster::new(w, h);
                        let mut src = src.clone();
                        if let Source::Ramp(Ramp { back, .. }) | Source::Tile(Tile { back, .. }) = &mut src {
                            *back = back.then(&Mat::shift(-dx, -dy));
                        }
                        layer.apply(&m, &src, 1.0, None, Op::SourceOver);
                        for y in 0..m.h {
                            for x in 0..m.w {
                                m.cov[y * m.w + x] = layer.px[((m.y + y) * w + m.x + x) * 4 + 3];
                            }
                        }
                    }
                }
                // Room around it for the blur, then the part that is on the surface.
                let p = pad as usize;
                let (bw, bh) = (m.w + 2 * p, m.h + 2 * p);
                let mut wide = vec![0u8; bw * bh];
                for y in 0..m.h {
                    wide[(y + p) * bw + p..][..m.w].copy_from_slice(&m.cov[y * m.w..(y + 1) * m.w]);
                }
                soften(&mut wide, bw, bh, sigma);
                // Where `wide` starts on the surface.
                let (x0, y0) = (m.x as i64 - 2 * p as i64, m.y as i64 - 2 * p as i64);
                let (ax, ay) = (x0.max(0), y0.max(0));
                let (bx, by) = ((x0 + bw as i64).min(self.out.w as i64), (y0 + bh as i64).min(self.out.h as i64));
                if bx > ax && by > ay {
                    let mut cov = Vec::with_capacity(((bx - ax) * (by - ay)) as usize);
                    for y in ay..by {
                        let row = (y - y0) as usize * bw;
                        cov.extend_from_slice(&wide[row + (ax - x0) as usize..row + (bx - x0) as usize]);
                    }
                    let m = Mask { x: ax as usize, y: ay as usize, w: (bx - ax) as usize, h: (by - ay) as usize, cov };
                    self.out.apply(&m, &Source::Color(st.shadow), st.alpha, clip, st.op);
                }
            }
        }
        self.out.fill(polys, evenodd, src, st.alpha, clip, st.op);
    }

    /// A rectangle under the current transform, in pixels.
    fn corners(&self, x: f32, y: f32, w: f32, h: f32) -> Vec<Pt> {
        [(x, y), (x + w, y), (x + w, y + h), (x, y + h)].map(|p| self.st.m.apply(p)).to_vec()
    }

    /// The whole pixels a rectangle covers, if it covers no others in part.
    fn whole(&self, x: f32, y: f32, w: f32, h: f32) -> Option<(usize, usize, usize, usize)> {
        if self.st.m.b != 0.0 || self.st.m.c != 0.0 || self.st.clip.is_some() {
            return None;
        }
        let (a, b) = (self.st.m.apply((x, y)), self.st.m.apply((x + w, y + h)));
        let near = |v: f32| (v - v.round()).abs() < 1e-3;
        if ![a.0, a.1, b.0, b.1].into_iter().all(near) {
            return None;
        }
        let to = |v: f32, most: usize| v.round().clamp(0.0, most as f32) as usize;
        let (w, h) = (self.out.w, self.out.h);
        Some((to(a.0.min(b.0), w), to(a.1.min(b.1), h), to(a.0.max(b.0), w), to(a.1.max(b.1), h)))
    }

    /// The path so far, in pixels, each part with whether it is closed.
    fn lines(&self) -> Vec<(Vec<Pt>, bool)> {
        let mut all = self.path.contours.clone();
        if self.path.cur.len() > 1 {
            all.push((self.path.cur.clone(), false));
        }
        all
    }

    /// The outline a stroke along some lines (in pixels) has.
    fn stroked(&self, lines: Vec<(Vec<Pt>, bool)>) -> Vec<Vec<Pt>> {
        // The pen is as wide as the transform makes it, so the work is done before the transform.
        let Some(back) = self.st.m.inverse() else { return Vec::new() };
        let lines: Vec<_> = lines.into_iter().map(|(c, z)| (c.into_iter().map(|p| back.apply(p)).collect::<Vec<Pt>>(), z)).collect();
        let polys = stroke(&lines, &self.st.pen, self.st.m.scale());
        polys.into_iter().map(|c| c.into_iter().map(|p| self.st.m.apply(p)).collect()).collect()
    }

    fn close(&mut self) {
        if !self.path.cur.is_empty() {
            self.path.cur.push(self.start);
            self.path.finish(true);
            self.path.cur.push(self.start);
        }
    }

    fn point(&mut self, p: Pt) {
        if self.path.cur.is_empty() {
            self.start = p;
        }
        self.path.cur.push(p);
    }

    fn arc(&mut self, c: Pt, r: Pt, turn: f32, a0: f64, a1: f64, back: bool) {
        use std::f64::consts::TAU;
        let mut sweep = a1 - a0;
        if !back && sweep >= TAU || back && -sweep >= TAU {
            sweep = if back { -TAU } else { TAU };
        } else {
            sweep = sweep.rem_euclid(TAU);
            if back && sweep != 0.0 {
                sweep -= TAU;
            }
        }
        let m = self.st.m.then(&Mat::shift(c.0, c.1));
        let (sin, cos) = turn.sin_cos();
        let n = crate::vector::steps(r.0.max(r.1) * m.scale(), sweep as f32);
        for i in 0..=n {
            let (s, k) = (a0 + sweep * i as f64 / n as f64).sin_cos();
            let (x, y) = (r.0 * k as f32, r.1 * s as f32);
            self.point(m.apply((x * cos - y * sin, x * sin + y * cos)));
            if sweep == 0.0 {
                break;
            }
        }
    }

    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32) {
        let mut c = self.corners(x, y, w, h);
        self.path.finish(false);
        self.start = c[0];
        c.push(c[0]);
        self.path.contours.push((c, true));
        self.path.cur.push(self.start);
    }

    /// A rectangle with rounded corners: radii clockwise from the top left.
    fn round_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: &[f64]) {
        let mut r: Vec<Pt> = r.chunks(2).map(|c| (c[0] as f32, c[1] as f32)).collect();
        r.resize(4, (0.0, 0.0));
        let (sx, sy) = (w.signum(), h.signum());
        let (aw, ah) = (w.abs(), h.abs());
        let fit = [aw / (r[0].0 + r[1].0), ah / (r[1].1 + r[2].1), aw / (r[2].0 + r[3].0), ah / (r[3].1 + r[0].1)].into_iter().filter(|v| v.is_finite()).fold(1.0, f32::min);
        r.iter_mut().for_each(|r| *r = (r.0 * fit, r.1 * fit));
        self.path.finish(false);
        let m = self.st.m;
        let mut pts = Vec::new();
        for (i, r) in r.iter().enumerate() {
            let c = match i {
                0 => (r.0, r.1),
                1 => (aw - r.0, r.1),
                2 => (aw - r.0, ah - r.1),
                _ => (r.0, ah - r.1),
            };
            let n = if r.0 > 0.0 && r.1 > 0.0 { crate::vector::steps(r.0.max(r.1) * m.scale(), 1.6) } else { 0 };
            for k in 0..=n {
                let a = std::f32::consts::FRAC_PI_2 * (i as f32 + 2.0 + if n > 0 { k as f32 / n as f32 } else { 0.0 });
                let q = if n > 0 { (c.0 + r.0 * a.cos(), c.1 + r.1 * a.sin()) } else { c };
                pts.push(m.apply((x + q.0 * sx, y + q.1 * sy)));
            }
        }
        self.start = pts[0];
        pts.push(pts[0]);
        self.path.contours.push((pts, true));
        self.path.cur.push(self.start);
    }

    fn picture(&mut self, img: Rc<Image>, n: &[f64]) {
        let k = img.density;
        let whole = img.natural();
        let g = |i: usize| n[i] as f32;
        // Shorter forms leave out the part to take, then the size to draw it at.
        let (mut s, mut d) = match n.len() {
            0..=3 => ((0.0, 0.0, whole.0, whole.1), (g(0), g(1), whole.0, whole.1)),
            4..=7 => ((0.0, 0.0, whole.0, whole.1), (g(0), g(1), g(2), g(3))),
            _ => ((g(0), g(1), g(2), g(3)), (g(4), g(5), g(6), g(7))),
        };
        for r in [&mut s, &mut d] {
            if r.2 < 0.0 {
                (r.0, r.2) = (r.0 + r.2, -r.2);
            }
            if r.3 < 0.0 {
                (r.1, r.3) = (r.1 + r.3, -r.3);
            }
        }
        if s.2 == 0.0 || s.3 == 0.0 || d.2 == 0.0 || d.3 == 0.0 {
            return;
        }
        // Only what is in the picture is drawn.
        let (sx, sy) = (d.2 / s.2, d.3 / s.3);
        let part = (s.0.max(0.0), s.1.max(0.0), (s.0 + s.2).min(whole.0), (s.1 + s.3).min(whole.1));
        if part.2 <= part.0 || part.3 <= part.1 {
            return;
        }
        let corners = self.corners(d.0 + (part.0 - s.0) * sx, d.1 + (part.1 - s.1) * sy, (part.2 - part.0) * sx, (part.3 - part.1) * sy);
        let m = self.st.m.then(&Mat::shift(d.0, d.1)).then(&Mat::stretch(sx, sy)).then(&Mat::shift(-s.0, -s.1)).then(&Mat::stretch(1.0 / k, 1.0 / k));
        self.tainted |= !img.open;
        if let Some(mut t) = Tile::new(img, m, (false, false), self.st.smooth) {
            t.part = (part.0 * k, part.1 * k, part.2 * k, part.3 * k);
            self.put(&[corners], false, &Source::Tile(t));
        }
    }

    /// The outlines of a line of text around (0, 0), as its alignment has it, and how wide it is.
    fn letters(&self, fonts: &mut Fonts, text: &str) -> (Vec<(Vec<Pt>, bool)>, f32, f32, (f32, f32)) {
        let st = &self.st;
        let text: String = text.chars().map(|c| if c.is_ascii_whitespace() { ' ' } else { c }).collect();
        let stack = fonts.resolve(&st.families, st.weight, st.italic);
        let face = fonts.face(stack);
        let (up, down) = (face.ascent * st.size, face.descent * st.size);
        let drop = match st.baseline {
            1 => up,
            2 => up * 0.8,
            3 => (up - down) / 2.0,
            4 | 5 => -down,
            _ => 0.0,
        };
        let mut out = Vec::new();
        let w = fonts.shape(stack, st.size, &text, (0.0, drop), st.spacing, st.m.scale(), &mut out);
        let left = match st.align {
            1 => w,
            2 => w / 2.0,
            _ => 0.0,
        };
        out.iter_mut().flat_map(|c| &mut c.0).for_each(|p| p.0 -= left);
        (out, w, left, (up - drop, down + drop))
    }
}

/// Carry out something that takes only numbers. Answers a number where there is one to give.
pub fn op(key: u64, code: u32, n: &[f64]) -> Option<f64> {
    if code == 0 {
        let (w, h) = (n[0].max(0.0) as usize, n[1].max(0.0) as usize);
        SURFACES.with(|s| s.borrow_mut().insert(key, Surface::new(w, h)));
        CHANGED.with(|c| c.set(true));
        return None;
    }
    if code == 1 {
        SURFACES.with(|s| s.borrow_mut().remove(&key));
        return None;
    }
    SURFACES.with(|s| {
        let mut s = s.borrow_mut();
        let s = s.get_mut(&key)?;
        // Calls with numbers that are none do nothing.
        if n.iter().any(|v| !v.is_finite()) {
            return None;
        }
        let g = |i: usize| n.get(i).copied().unwrap_or(0.0) as f32;
        let m = s.st.m;
        match code {
            2 => s.stack.push(s.st.clone()),
            3 => {
                if let Some(st) = s.stack.pop() {
                    s.st = st;
                }
            }
            4 => s.st.m = Mat { a: g(0), b: g(1), c: g(2), d: g(3), e: g(4), f: g(5) },
            5 => s.st.m = m.then(&Mat { a: g(0), b: g(1), c: g(2), d: g(3), e: g(4), f: g(5) }),
            7 => s.st.alpha = g(0),
            8 => s.st.pen.width = g(0),
            9 => s.st.pen.miter = g(0),
            10 => s.st.pen.dash_offset = g(0),
            11 => s.st.smooth = g(0) != 0.0,
            12 => s.st.blur = g(0),
            13 => s.st.offset.0 = g(0),
            14 => s.st.offset.1 = g(0),
            15 => {
                s.st.pen.dash = n.iter().map(|&v| v as f32).collect();
                if s.st.pen.dash.iter().sum::<f32>() <= 0.0 {
                    s.st.pen.dash.clear();
                }
            }
            20 => s.path = PathBuilder::new(1.0),
            21 => {
                s.start = m.apply((g(0), g(1)));
                s.path.move_to(s.start);
            }
            22 => s.point(m.apply((g(0), g(1)))),
            23 | 24 => {
                let first = m.apply((g(0), g(1)));
                if s.path.cur.is_empty() {
                    s.point(first);
                }
                if code == 23 {
                    s.path.quad(first, m.apply((g(2), g(3))));
                } else {
                    s.path.cubic(first, m.apply((g(2), g(3))), m.apply((g(4), g(5))));
                }
            }
            25 => s.arc((g(0), g(1)), (g(2), g(2)), 0.0, n[3], n[4], g(5) != 0.0),
            26 => {
                let (p1, p2, r) = ((g(0), g(1)), (g(2), g(3)), g(4));
                let p0 = m.inverse().filter(|_| !s.path.cur.is_empty()).map_or(p1, |b| b.apply(s.path.last()));
                let (u, v) = ((p0.0 - p1.0, p0.1 - p1.1), (p2.0 - p1.0, p2.1 - p1.1));
                let (lu, lv) = (dist(p0, p1), dist(p2, p1));
                let cross = u.0 * v.1 - u.1 * v.0;
                if s.path.cur.is_empty() || lu == 0.0 || lv == 0.0 || r == 0.0 || (cross / (lu * lv)).abs() < 1e-6 {
                    s.point(m.apply(p1));
                    return None;
                }
                let (u, v) = ((u.0 / lu, u.1 / lu), (v.0 / lv, v.1 / lv));
                let half = (u.0 * v.0 + u.1 * v.1).clamp(-1.0, 1.0).acos() / 2.0;
                let (along, out) = (r / half.tan(), r / half.sin());
                let mid = (u.0 + v.0, u.1 + v.1);
                let l = mid.0.hypot(mid.1);
                let c = (p1.0 + mid.0 / l * out, p1.1 + mid.1 / l * out);
                let (a, b) = ((p1.0 + u.0 * along, p1.1 + u.1 * along), (p1.0 + v.0 * along, p1.1 + v.1 * along));
                let angle = |p: Pt| ((p.1 - c.1) as f64).atan2((p.0 - c.0) as f64);
                s.arc(c, (r, r), 0.0, angle(a), angle(b), cross > 0.0);
            }
            27 => s.arc((g(0), g(1)), (g(2), g(3)), g(4), n[5], n[6], g(7) != 0.0),
            28 => s.rect(g(0), g(1), g(2), g(3)),
            29 => s.close(),
            30 => s.round_rect(g(0), g(1), g(2), g(3), &n[4..]),
            // A Path2D takes the place of the current path for a while.
            31 => {
                s.aside = Some((std::mem::replace(&mut s.path, PathBuilder::new(1.0)), s.start));
            }
            32 => {
                if let Some((p, at)) = s.aside.take() {
                    (s.path, s.start) = (p, at);
                }
            }
            33 => {
                s.nested.push(m);
                s.st.m = m.then(&Mat { a: g(0), b: g(1), c: g(2), d: g(3), e: g(4), f: g(5) });
                s.path.finish(false);
            }
            34 => {
                if let Some(m) = s.nested.pop() {
                    s.st.m = m;
                }
            }
            40 | 41 | 45 | 46 | 47 => {
                s.shown = None;
                if key < LOOSE {
                    CHANGED.with(|c| c.set(true));
                }
                if matches!(code, 45 | 47) {
                    let plain = code == 47 || (s.st.op == Op::SourceOver && s.st.shadow.a == 0 && s.st.alpha == 1.0);
                    let c = match s.st.ink[0] {
                        _ if code == 47 => Some([0; 4]),
                        Ink::Color(c) if c.a == 255 => Some([c.r, c.g, c.b, 255]),
                        _ => None,
                    };
                    if let (true, Some(c), Some((x0, y0, x1, y1))) = (plain, c, s.whole(g(0), g(1), g(2), g(3))) {
                        for y in y0..y1 {
                            let row = y * s.out.w;
                            s.out.px[(row + x0) * 4..(row + x1) * 4].chunks_exact_mut(4).for_each(|p| p.copy_from_slice(&c));
                        }
                        return None;
                    }
                    let polys = [s.corners(g(0), g(1), g(2), g(3))];
                    if code == 47 {
                        let clip = s.st.clip.clone();
                        s.out.fill(&polys, false, &Source::Color(Color::BLACK), 1.0, clip.as_ref().map(|c| &c[..]), Op::DestinationOut);
                    } else if let Some(src) = s.source(0) {
                        s.put(&polys, false, &src);
                    }
                    return None;
                }
                let (polys, which) = match code {
                    40 => (s.lines().into_iter().map(|l| l.0).collect(), 0),
                    41 => (s.stroked(s.lines()), 1),
                    _ => {
                        let mut c = s.corners(g(0), g(1), g(2), g(3));
                        c.push(c[0]);
                        (s.stroked(vec![(c, true)]), 1)
                    }
                };
                if let Some(src) = s.source(which) {
                    s.put(&polys, code == 40 && g(0) != 0.0, &src);
                }
            }
            42 => {
                let polys: Vec<_> = s.lines().into_iter().map(|l| l.0).collect();
                let mut clip = vec![0u8; s.out.w * s.out.h];
                if let Some(c) = cover(&polys, s.out.w, s.out.h, g(0) != 0.0) {
                    for y in 0..c.h {
                        let row = (c.y + y) * s.out.w + c.x;
                        clip[row..row + c.w].copy_from_slice(&c.cov[y * c.w..(y + 1) * c.w]);
                    }
                }
                if let Some(old) = &s.st.clip {
                    clip.iter_mut().zip(old.iter()).for_each(|(a, &b)| *a = (*a as u32 * b as u32 / 255) as u8);
                }
                s.st.clip = Some(Rc::new(clip));
            }
            43 | 44 => {
                let polys = if code == 43 { s.lines().into_iter().map(|l| l.0).collect() } else { s.stroked(s.lines()) };
                return Some(inside(&polys, (g(0), g(1)), g(2) != 0.0) as u8 as f64);
            }
            48 => {
                let (w, h) = (s.out.w, s.out.h);
                *s = Surface::new(w, h);
                CHANGED.with(|c| c.set(true));
            }
            _ => {}
        }
        None
    })
}

fn inside(polys: &[Vec<Pt>], p: Pt, evenodd: bool) -> bool {
    let mut wind = 0;
    for c in polys {
        for i in 0..c.len() {
            let (a, b) = (c[i], c[(i + 1) % c.len()]);
            let side = (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0);
            // The outline itself counts as inside.
            if side.abs() < 1e-3 && p.0 >= a.0.min(b.0) - 1e-3 && p.0 <= a.0.max(b.0) + 1e-3 && p.1 >= a.1.min(b.1) - 1e-3 && p.1 <= a.1.max(b.1) + 1e-3 {
                return true;
            }
            if (a.1 <= p.1) != (b.1 <= p.1) && (side > 0.0) == (b.1 > a.1) {
                wind += if b.1 > a.1 { 1 } else { -1 };
            }
        }
    }
    if evenodd { wind % 2 != 0 } else { wind != 0 }
}

/// Carry out something said in words, with numbers. Answers what scripts read back, or nothing if
/// it makes no sense.
pub fn say(key: u64, code: u32, text: &str, n: &[f64], fonts: &mut Fonts) -> Option<String> {
    SURFACES.with(|s| {
        let mut s = s.borrow_mut();
        let s = s.get_mut(&key)?;
        let g = |i: usize| n.get(i).copied().unwrap_or(0.0) as f32;
        let place = |names: &[&str]| names.iter().position(|&x| x == text);
        match code {
            0 | 1 => {
                let c = color(text)?;
                s.st.ink[code as usize] = Ink::Color(c);
                return Some(written(c));
            }
            2 => {
                s.st.shadow = color(text)?;
                return Some(written(s.st.shadow));
            }
            3 => s.st.pen.cap = [Cap::Butt, Cap::Round, Cap::Square][place(&["butt", "round", "square"])?],
            4 => s.st.pen.join = [Join::Miter, Join::Round, Join::Bevel][place(&["miter", "round", "bevel"])?],
            5 => s.st.op = Op::named(text)?,
            6 => {
                let mut found = Vec::new();
                if !crate::css::parse_declaration("font", &tokenize(text), &mut found) {
                    return None;
                }
                let mut st = s.st.clone();
                (st.weight, st.italic) = (400, false);
                for (p, v) in found {
                    match (p, v) {
                        (Prop::FontSize, Val::FontSize(crate::css::FontSize::Len(l))) => {
                            st.size = match l {
                                Len::Px(v) => v,
                                Len::Em(v) | Len::Rem(v) => v * 16.0,
                                Len::Pct(v) => v * 0.16,
                                _ => 16.0,
                            }
                        }
                        (Prop::FontWeight, Val::FontWeight(w)) => {
                            st.weight = match w {
                                crate::css::FontWeight::Abs(w) => w,
                                crate::css::FontWeight::Bolder => 700,
                                crate::css::FontWeight::Lighter => 300,
                            }
                        }
                        (Prop::FontStyle, Val::Bool(b)) => st.italic = b,
                        (Prop::FontFamily, Val::Families(f)) => st.families = f.to_vec(),
                        (_, Val::Inherit | Val::Initial) => return None,
                        _ => {}
                    }
                }
                s.st = st;
                let st = &s.st;
                let names: Vec<String> = st.families.iter().map(|f| if f.contains(' ') { format!("\"{f}\"") } else { f.clone() }).collect();
                let weight = match st.weight {
                    400 => String::new(),
                    700 => "bold ".into(),
                    w => format!("{w} "),
                };
                return Some(format!("{}{weight}{}px {}", if st.italic { "italic " } else { "" }, st.size, names.join(", ")));
            }
            // Text runs from left to right.
            7 => s.st.align = [0, 1, 2, 0, 1][place(&["left", "right", "center", "start", "end"])?],
            8 => s.st.baseline = place(&["alphabetic", "top", "hanging", "middle", "ideographic", "bottom"])? as u8,
            9 => {
                let m = s.st.m;
                s.path.finish(false);
                for (c, closed) in crate::vector::path(text, m.scale()) {
                    let c: Vec<Pt> = c.into_iter().map(|p| m.apply(p)).collect();
                    s.start = c[0];
                    s.path.contours.push((c, closed));
                }
            }
            // n: which ink, the kind, then its numbers. text: "position colour" on lines.
            10 => {
                let along = match n.get(1).map(|k| *k as u32)? {
                    0 => Along::Line((g(2), g(3)), (g(4), g(5))),
                    1 => Along::Circles((g(2), g(3)), g(4), (g(5), g(6)), g(7)),
                    _ => Along::Turn((g(3), g(4)), g(2)),
                };
                let mut stops: Vec<(f32, Color)> = text.lines().filter_map(|l| l.split_once(' ')).filter_map(|(p, c)| Some((p.parse().ok()?, color(c)?))).collect();
                stops.sort_by(|a, b| a.0.total_cmp(&b.0));
                s.st.ink[n[0] as usize & 1] = Ink::Ramp(along, stops);
            }
            12..=14 => {
                let (mut lines, w, left, (up, down)) = s.letters(fonts, text);
                if code == 14 {
                    let (mut x0, mut y0, mut x1, mut y1) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
                    for (i, p) in lines.iter().flat_map(|c| &c.0).enumerate() {
                        if i == 0 {
                            (x0, y0, x1, y1) = (p.0, p.1, p.0, p.1);
                        }
                        (x0, y0, x1, y1) = (x0.min(p.0), y0.min(p.1), x1.max(p.0), y1.max(p.1));
                    }
                    let _ = left;
                    return Some(format!("[{w},{},{x1},{},{y1},{up},{down}]", -x0, -y0));
                }
                if n[..2].iter().any(|v| !v.is_finite()) || n.get(2).is_some_and(|m| *m <= 0.0) {
                    return Some(String::new());
                }
                let squeeze = n.get(2).map_or(1.0, |&m| if (w as f64) > m { m as f32 / w } else { 1.0 });
                let at = Mat::shift(g(0), g(1)).then(&Mat::stretch(squeeze, 1.0));
                lines.iter_mut().flat_map(|c| &mut c.0).for_each(|p| *p = at.apply(*p));
                let which = (code - 12) as usize;
                let polys = if which == 0 {
                    mapped(&lines, s.st.m)
                } else {
                    let m = s.st.m;
                    s.stroked(mapped(&lines, m).into_iter().map(|c| (c, true)).collect())
                };
                if let Some(src) = s.source(which) {
                    s.shown = None;
                    if key < LOOSE {
                        CHANGED.with(|c| c.set(true));
                    }
                    s.put(&polys, false, &src);
                }
            }
            15 => {
                let m = s.st.m;
                return Some(format!("[{},{},{},{},{},{}]", m.a, m.b, m.c, m.d, m.e, m.f));
            }
            17 => s.st.spacing = text.trim_end_matches("px").parse().ok()?,
            _ => return None,
        }
        Some(text.to_string())
    })
}

/// Draw a picture on a surface.
pub fn draw(key: u64, img: Rc<Image>, n: &[f64]) {
    if n.iter().any(|v| !v.is_finite()) || n.len() < 2 {
        return;
    }
    SURFACES.with(|s| {
        if let Some(s) = s.borrow_mut().get_mut(&key) {
            s.shown = None;
            s.picture(img, n);
        }
    });
    if key < LOOSE {
        CHANGED.with(|c| c.set(true));
    }
}

/// Fill or stroke with a picture from now on. `m` is the pattern's own transform.
pub fn pattern(key: u64, which: usize, img: Rc<Image>, repeat: (bool, bool), m: &[f64]) {
    SURFACES.with(|s| {
        if let Some(s) = s.borrow_mut().get_mut(&key) {
            let g = |i: usize| m.get(i).copied().unwrap_or([1.0, 0.0, 0.0, 1.0, 0.0, 0.0][i]) as f32;
            let k = 1.0 / img.density;
            // Reading is over as soon as it could have been used.
            s.tainted |= !img.open;
            s.st.ink[which & 1] = Ink::Pattern(img, repeat, Mat { a: g(0), b: g(1), c: g(2), d: g(3), e: g(4), f: g(5) }.then(&Mat::stretch(k, k)));
        }
    });
}

/// The pixels of a rectangle; those outside the surface are transparent.
pub fn read(key: u64, x: i64, y: i64, w: usize, h: usize) -> Vec<u8> {
    let mut out = vec![0u8; w * h * 4];
    SURFACES.with(|s| {
        if let Some(s) = s.borrow().get(&key) {
            let (sw, sh) = (s.out.w as i64, s.out.h as i64);
            let (a, b) = (x.clamp(0, sw), (x + w as i64).clamp(0, sw));
            for r in 0..h as i64 {
                if y + r < 0 || y + r >= sh || b <= a {
                    continue;
                }
                let from = (((y + r) * sw + a) * 4) as usize;
                let len = ((b - a) * 4) as usize;
                let to = ((r * w as i64 + a - x) * 4) as usize;
                out[to..to + len].copy_from_slice(&s.out.px[from..from + len]);
            }
        }
    });
    out
}

/// Put pixels of a picture `w` wide at (x, y), of which only the part `dirty` (left, top, right, bottom).
pub fn write(key: u64, data: &[u8], w: usize, x: i64, y: i64, dirty: (i64, i64, i64, i64)) {
    SURFACES.with(|s| {
        if let Some(s) = s.borrow_mut().get_mut(&key) {
            s.shown = None;
            let (sw, sh) = (s.out.w as i64, s.out.h as i64);
            let h = if w == 0 { 0 } else { (data.len() / 4 / w) as i64 };
            let (x0, x1) = (dirty.0.max(0).max(-x), dirty.2.min(w as i64).min(sw - x));
            for r in dirty.1.max(0).max(-y)..dirty.3.min(h).min(sh - y) {
                if x1 > x0 {
                    let from = ((r * w as i64 + x0) * 4) as usize;
                    let to = (((y + r) * sw + x + x0) * 4) as usize;
                    let len = ((x1 - x0) * 4) as usize;
                    s.out.px[to..to + len].copy_from_slice(&data[from..from + len]);
                }
            }
        }
    });
    if key < LOOSE {
        CHANGED.with(|c| c.set(true));
    }
}

/// The surface as a file, and what kind of file it became.
pub fn encode(key: u64, kind: &str, quality: f64) -> Option<(&'static str, Vec<u8>)> {
    let img = image(key).filter(|i| i.w > 0 && i.h > 0)?;
    let mut out = Vec::new();
    match kind {
        "image/jpeg" => {
            let q = if (0.0..=1.0).contains(&quality) { quality } else { 0.92 };
            Some(("image/jpeg", crate::jpeg::encode(&img.rgba, img.w as usize, img.h as usize, q as f32)))
        }
        "image/webp" => {
            image_webp::WebPEncoder::new(&mut out).encode(&img.rgba, img.w, img.h, image_webp::ColorType::Rgba8).ok()?;
            Some(("image/webp", out))
        }
        _ => {
            let mut enc = png::Encoder::new(&mut out, img.w, img.h);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.set_compression(png::Compression::Fast);
            let mut w = enc.write_header().ok()?;
            w.write_image_data(&img.rgba).ok()?;
            w.finish().ok()?;
            Some(("image/png", out))
        }
    }
}
