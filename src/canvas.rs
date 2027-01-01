//! The canvas element's 2D drawing. A surface belongs to an element (its key is the node) or to
//! an OffscreenCanvas or ImageBitmap (keys from `LOOSE` on). `dom.js` holds the objects that
//! scripts see and hands each call over as a number or a line of text with numbers.

use crate::css::{parse_color, tokenize, Color, Len, Prop, Tok, Val};
use crate::font::Fonts;
use crate::layout::Image;
use crate::vector::{cover, dist, stroke, Along, Cap, Join, Mask, Mat, Op, PathBuilder, Pen, Pt, Ramp, Raster, Source, Spread, Tile};
use std::cell::{Cell, RefCell};
use crate::map::HashMap;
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
    look: Rc<crate::look::Look>,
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
            look: Rc::default(),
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
    static SURFACES: RefCell<HashMap<u64, Surface>> = RefCell::new(HashMap::default());
    static CHANGED: Cell<bool> = const { Cell::new(false) };
}

/// A new page: the old one's surfaces are not needed any more.
pub fn new_page() {
    SURFACES.with(|s| s.borrow_mut().clear());
}

/// Something else that scripts did shows in the window: it is to be painted again.
pub fn changed() {
    CHANGED.with(|c| c.set(true));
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
    fn letters(&self, fonts: &mut Fonts, text: &str) -> (Vec<(Vec<Pt>, bool)>, Vec<crate::font::Pic>, f32, f32, (f32, f32)) {
        let st = &self.st;
        let text: String = text.chars().map(|c| if c.is_ascii_whitespace() { ' ' } else { c }).collect();
        let stack = fonts.resolve_as(&st.families, st.weight, st.italic, &st.look, st.spacing != 0.0, st.size);
        let face = fonts.face(stack);
        let (up, down) = (face.ascent * st.size, face.descent * st.size);
        let drop = match st.baseline {
            1 => up,
            2 => up * 0.8,
            3 => (up - down) / 2.0,
            4 | 5 => -down,
            _ => 0.0,
        };
        let (mut out, mut pics) = (Vec::new(), Vec::new());
        let w = fonts.shape(stack, st.size, &text, (0.0, drop), st.spacing, st.m.scale(), &mut out, &mut pics);
        let left = match st.align {
            1 => w,
            2 => w / 2.0,
            _ => 0.0,
        };
        out.iter_mut().flat_map(|c| &mut c.0).for_each(|p| p.0 -= left);
        pics.iter_mut().for_each(|p| p.at.0 -= left);
        (out, pics, w, left, (up - drop, down + drop))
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
                (st.weight, st.italic, st.look) = (400, false, Rc::default());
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
                        (Prop::FontStyle | Prop::FontStretch, Val::Look(part)) => crate::look::Look::set(&mut st.look, &mut st.italic, &part),
                        (Prop::FontVariantCaps, Val::Words(w)) if w != 0 => Rc::make_mut(&mut st.look).sets[1] = w,
                        (Prop::FontFamily, Val::Families(f)) => st.families = f.to_vec(),
                        (_, Val::Inherit | Val::Initial) => return None,
                        _ => {}
                    }
                }
                s.st = st;
                let st = &s.st;
                let names: Vec<String> = st.families.iter().map(|f| crate::computed::family(f)).collect();
                let weight = match st.weight {
                    400 => String::new(),
                    700 => "bold ".into(),
                    w => format!("{w} "),
                };
                let caps = if st.look.sets[1] == 1 { "small-caps " } else { "" };
                let style = Some(st.look.style_written(st.italic)).filter(|s| s != "normal").map(|s| s + " ").unwrap_or_default();
                let wide = crate::look::width_word(st.look.wider + 10000).filter(|w| *w != "normal").map(|w| format!("{w} ")).unwrap_or_default();
                return Some(format!("{style}{caps}{weight}{wide}{}px {}", st.size, names.join(", ")));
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
                let (mut lines, pics, w, left, (up, down)) = s.letters(fonts, text);
                if code == 14 {
                    let (mut x0, mut y0, mut x1, mut y1) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
                    let boxes = pics.iter().filter_map(|p| fonts.pic(p, 1.0, Color::BLACK)).flat_map(|(i, m)| [(0.0, 0.0), (i.w as f32, i.h as f32)].map(|p| m.apply(p)));
                    let ends: Vec<Pt> = boxes.collect();
                    for (i, p) in lines.iter().flat_map(|c| &c.0).chain(&ends).enumerate() {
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
                    // Glyphs in colours of their own are drawn as they are, whether filled or stroked.
                    let ink = if let Source::Color(c) = src { c } else { Color::BLACK };
                    for p in &pics {
                        let m = s.st.m.then(&at);
                        let Some((img, to)) = fonts.pic(p, m.scale(), ink) else { continue };
                        let (w, h, m) = (img.w as f32, img.h as f32, m.then(&to));
                        if let Some(t) = Tile::new(img, m, (false, false), true) {
                            s.put(&[[(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)].map(|p| m.apply(p)).to_vec()], false, &Source::Tile(t));
                        }
                    }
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

#[cfg(test)]
mod tests {
    /// Runs a drawing script on a canvas 100 by 100, whose context is `x`, and gives back what it found wrong.
    /// `is(x, y, [r, g, b, a], slack)` checks a pixel, `same(got, want)` a value, `throws(name, f)` an exception.
    fn faults(script: &str) -> String {
        let mut dom = crate::html::parse("<canvas id=c width=100 height=100></canvas><p id=out></p>");
        let mut net = crate::net::Net::default();
        let url = url::Url::parse("about:blank").unwrap();
        let mut js = crate::js::Js::new();
        let code = format!(
            "var c = document.getElementById('c'), x = c.getContext('2d'), log = [];
            function is(a, b, want, slack) {{ var d = x.getImageData(a, b, 1, 1).data; for (var i = 0; i < 4; i++) if (Math.abs(d[i] - want[i]) > (slack || 0)) {{ log.push('(' + a + ',' + b + ') is ' + Array.from(d) + ' not ' + want); return; }} }}
            function same(got, want) {{ if (String(got) !== String(want)) log.push(got + ' not ' + want); }}
            function throws(name, f) {{ try {{ f(); log.push('no ' + name); }} catch (e) {{ if (e.name !== name) log.push(e.name + ' not ' + name); }} }}
            var RED = [255, 0, 0, 255], BLUE = [0, 0, 255, 255], LIME = [0, 255, 0, 255], NONE = [0, 0, 0, 0], BLACK = [0, 0, 0, 255];
            try {{ {script} }} catch (e) {{ log.push('threw ' + e); }}
            document.getElementById('out').textContent = log.join('; ');"
        );
        js.enter(&mut dom, &mut net, &mut crate::font::Fonts::new(), &url, (800.0, 600.0), |js| {
            js.boot();
            js.exec(&code, "test");
            js.settle(1000.0);
        });
        let out = dom.descendants(crate::dom::Dom::ROOT).into_iter().find(|&n| dom.element(n).is_some_and(|e| e.id.as_deref() == Some("out"))).unwrap();
        dom.text_content(out)
    }

    #[test]
    fn rectangles_are_filled_outlined_and_cleared() {
        assert_eq!(faults("
            is(5, 5, NONE);
            x.fillRect(10, 10, 50, 50); is(20, 20, BLACK); is(5, 20, NONE); is(65, 20, NONE);
            x.fillStyle = '#f00'; x.fillRect(10, 10, 50, 50); is(20, 20, RED);
            x.clearRect(20, 20, 10, 10); is(25, 25, NONE); is(35, 25, RED);
            x.strokeStyle = '#00f'; x.lineWidth = 4; x.strokeRect(70, 70, 20, 20);
            is(70, 80, BLUE); is(71, 80, BLUE); is(80, 80, NONE); is(66, 80, NONE); is(80, 91, BLUE);
            // Negative sizes run the other way; a rectangle with no area is nothing.
            x.fillRect(100, 0, -20, 5); is(90, 2, RED);
            x.fillRect(0, 95, 0, 5); is(0, 97, NONE);
        "), "");
    }

    #[test]
    fn the_drawing_state_begins_as_the_standard_says() {
        assert_eq!(faults("
            same(x.fillStyle, '#000000'); same(x.strokeStyle, '#000000'); same(x.globalAlpha, 1); same(x.lineWidth, 1);
            same(x.lineCap, 'butt'); same(x.lineJoin, 'miter'); same(x.miterLimit, 10); same(x.lineDashOffset, 0);
            same(x.globalCompositeOperation, 'source-over'); same(x.font, '10px sans-serif');
            same(x.textAlign, 'start'); same(x.textBaseline, 'alphabetic'); same(x.shadowBlur, 0); same(x.shadowColor, 'rgba(0, 0, 0, 0)');
            same(x.imageSmoothingEnabled, true); same(x.canvas, c); same(c.width + 'x' + c.height, '100x100');
            // Colours read back in their shortest standard form.
            x.fillStyle = 'red'; same(x.fillStyle, '#ff0000');
            x.fillStyle = 'RGB(0, 128, 0)'; same(x.fillStyle, '#008000');
            x.fillStyle = 'rgba(0, 0, 255, 0.25)'; same(x.fillStyle, 'rgba(0, 0, 255, 0.25)');
            x.fillStyle = 'transparent'; same(x.fillStyle, 'rgba(0, 0, 0, 0)');
            // Values that make no sense are ignored.
            x.fillStyle = '#f00'; x.fillStyle = 'no such colour'; same(x.fillStyle, '#ff0000');
            x.globalAlpha = 0.5; x.globalAlpha = 2; x.globalAlpha = -1; x.globalAlpha = NaN; same(x.globalAlpha, 0.5);
            x.lineWidth = 5; x.lineWidth = 0; x.lineWidth = -3; x.lineWidth = Infinity; same(x.lineWidth, 5);
            x.lineCap = 'round'; x.lineCap = 'pointed'; same(x.lineCap, 'round');
            x.lineJoin = 'bevel'; x.lineJoin = 'sharp'; same(x.lineJoin, 'bevel');
            x.miterLimit = 4; x.miterLimit = 0; x.miterLimit = -1; same(x.miterLimit, 4);
            x.globalCompositeOperation = 'xor'; x.globalCompositeOperation = 'nonsense'; same(x.globalCompositeOperation, 'xor');
            x.textAlign = 'center'; x.textAlign = 'middle'; same(x.textAlign, 'center');
            x.textBaseline = 'middle'; x.textBaseline = 'center'; same(x.textBaseline, 'middle');
            x.font = 'bold 20px serif'; x.font = 'nonsense'; same(x.font, 'bold 20px serif');
            x.setLineDash([2, 3]); x.setLineDash([1, -1]); same(x.getLineDash(), '2,3');
            // An odd number of dashes is doubled.
            x.setLineDash([1, 2, 3]); same(x.getLineDash(), '1,2,3,1,2,3');
        "), "");
    }

    #[test]
    fn save_and_restore_keep_the_state_but_not_the_path() {
        assert_eq!(faults("
            x.fillStyle = '#f00'; x.globalAlpha = 0.5; x.lineWidth = 3; x.setLineDash([4, 4]); x.translate(10, 0);
            x.save();
            x.fillStyle = '#00f'; x.globalAlpha = 1; x.lineWidth = 7; x.setLineDash([]); x.translate(50, 0); x.globalCompositeOperation = 'copy';
            x.save(); x.fillStyle = '#0f0'; x.restore(); same(x.fillStyle, '#0000ff');
            x.restore();
            same(x.fillStyle, '#ff0000'); same(x.globalAlpha, 0.5); same(x.lineWidth, 3); same(x.getLineDash(), '4,4'); same(x.globalCompositeOperation, 'source-over');
            same(x.getTransform().e, 10);
            // Restoring more than was saved does nothing.
            x.restore(); x.restore(); same(x.fillStyle, '#ff0000');
            // The path is not part of the state.
            x.resetTransform(); x.globalAlpha = 1;
            x.save(); x.beginPath(); x.rect(0, 0, 20, 20); x.restore(); x.fill(); is(10, 10, RED);
            // Changing the size of the canvas wipes it and begins again.
            c.width = 100; is(10, 10, NONE); same(x.fillStyle, '#000000'); same(x.getTransform().e, 0);
        "), "");
    }

    #[test]
    fn paths_are_built_from_lines_and_curves() {
        assert_eq!(faults("
            x.fillStyle = '#f00';
            x.beginPath(); x.moveTo(10, 10); x.lineTo(60, 10); x.lineTo(60, 60); x.fill();
            is(50, 20, RED); is(20, 50, NONE);
            // A path is filled as though closed, and beginPath forgets it.
            x.clearRect(0, 0, 100, 100); x.beginPath(); x.rect(70, 70, 20, 20); x.fill(); is(80, 80, RED); is(50, 20, NONE);
            // Circles: a whole one, then the half below its centre (clockwise from 0 to pi), then the half above.
            x.clearRect(0, 0, 100, 100); x.beginPath(); x.arc(50, 50, 30, 0, 2 * Math.PI); x.fill();
            is(50, 50, RED); is(50, 22, RED); is(78, 50, RED); is(73, 73, NONE); is(27, 27, NONE);
            x.clearRect(0, 0, 100, 100); x.beginPath(); x.arc(50, 50, 30, 0, Math.PI); x.fill(); is(50, 65, RED); is(50, 35, NONE);
            x.clearRect(0, 0, 100, 100); x.beginPath(); x.arc(50, 50, 30, 0, Math.PI, true); x.fill(); is(50, 35, RED); is(50, 65, NONE);
            throws('IndexSizeError', function () { x.arc(0, 0, -1, 0, 1); });
            // An arc is joined to what came before by a line.
            x.clearRect(0, 0, 100, 100); x.beginPath(); x.moveTo(0, 0); x.arc(50, 50, 30, 0, Math.PI / 2); x.fill(); is(40, 30, RED); is(60, 60, RED);
            x.clearRect(0, 0, 100, 100); x.beginPath(); x.ellipse(50, 50, 40, 10, 0, 0, 2 * Math.PI); x.fill();
            is(15, 50, RED); is(85, 50, RED); is(50, 42, RED); is(50, 65, NONE); is(85, 58, NONE);
            // Turned a quarter, the long axis is upright.
            x.clearRect(0, 0, 100, 100); x.beginPath(); x.ellipse(50, 50, 40, 10, Math.PI / 2, 0, 2 * Math.PI); x.fill(); is(50, 15, RED); is(15, 50, NONE);
            // Curves.
            x.clearRect(0, 0, 100, 100); x.beginPath(); x.moveTo(0, 0); x.quadraticCurveTo(50, 100, 100, 0); x.fill(); is(50, 45, RED); is(50, 55, NONE);
            x.clearRect(0, 0, 100, 100); x.beginPath(); x.moveTo(0, 0); x.bezierCurveTo(0, 100, 100, 100, 100, 0); x.fill(); is(50, 70, RED); is(50, 80, NONE);
            // arcTo rounds a corner: from (0,0) towards (100,0) and on towards (100,100), with radius 50.
            x.clearRect(0, 0, 100, 100); x.beginPath(); x.moveTo(0, 0); x.arcTo(100, 0, 100, 100, 50); x.lineTo(100, 100); x.lineTo(0, 100); x.fill();
            is(50, 50, RED); is(75, 15, RED); is(95, 5, NONE); is(90, 2, NONE); is(98, 60, RED);
            x.clearRect(0, 0, 100, 100); x.beginPath(); x.roundRect(10, 10, 80, 80, 40); x.fill(); is(50, 50, RED); is(13, 13, NONE); is(50, 12, RED);
            x.clearRect(0, 0, 100, 100); x.beginPath(); x.roundRect(10, 10, 80, 80, [0, 40, 0, 0]); x.fill(); is(12, 12, RED); is(87, 13, NONE); is(87, 87, RED);
            // closePath goes back to the start of the part, and the next part starts there.
            x.clearRect(0, 0, 100, 100); x.strokeStyle = '#00f'; x.lineWidth = 6; x.beginPath(); x.moveTo(10, 10); x.lineTo(90, 10); x.lineTo(90, 90); x.closePath(); x.lineTo(10, 90); x.stroke();
            is(50, 50, BLUE); is(10, 50, BLUE); is(50, 10, BLUE); is(50, 90, NONE);
        "), "");
    }

    #[test]
    fn fills_follow_the_winding_rule_asked_for() {
        assert_eq!(faults("
            x.fillStyle = '#f00';
            var both = function () { x.clearRect(0, 0, 100, 100); x.beginPath(); x.rect(0, 0, 90, 90); x.rect(30, 30, 30, 30); };
            both(); x.fill(); is(45, 45, RED);
            both(); x.fill('nonzero'); is(45, 45, RED);
            both(); x.fill('evenodd'); is(45, 45, NONE); is(10, 10, RED);
            both(); same(x.isPointInPath(45, 45), true); same(x.isPointInPath(45, 45, 'evenodd'), false); same(x.isPointInPath(95, 95), false);
            // A point on the edge is in the path.
            same(x.isPointInPath(0, 0), true); same(x.isPointInPath(90, 45), true);
            // Points are given in canvas pixels whatever the transform is now.
            x.beginPath(); x.translate(50, 50); x.rect(0, 0, 10, 10); same(x.isPointInPath(55, 55), true); same(x.isPointInPath(5, 5), false); x.resetTransform();
            x.lineWidth = 10; x.beginPath(); x.moveTo(10, 50); x.lineTo(90, 50);
            same(x.isPointInStroke(50, 53), true); same(x.isPointInStroke(50, 57), false); same(x.isPointInPath(50, 53), false);
            // A path kept as an object.
            var p = new Path2D(); p.rect(0, 0, 20, 20); var q = new Path2D('M40 0h20v20h-20z'); var r = new Path2D(p); r.addPath(q);
            x.clearRect(0, 0, 100, 100); x.beginPath(); x.fill(r); is(10, 10, RED); is(50, 10, RED); is(30, 10, NONE);
            same(x.isPointInPath(q, 50, 10), true); same(x.isPointInPath(q, 10, 10), false);
        "), "");
    }

    #[test]
    fn transforms_apply_to_what_is_drawn_after_them() {
        assert_eq!(faults("
            x.fillStyle = '#f00';
            x.translate(50, 20); x.fillRect(0, 0, 10, 10); is(55, 25, RED); is(5, 5, NONE);
            x.resetTransform(); x.clearRect(0, 0, 100, 100);
            x.scale(2, 3); x.fillRect(10, 10, 10, 10); is(30, 50, RED); is(15, 15, NONE); is(45, 50, NONE); is(30, 65, NONE);
            x.resetTransform(); x.clearRect(0, 0, 100, 100);
            // A quarter turn clockwise takes the x axis to point down.
            x.translate(50, 50); x.rotate(Math.PI / 2); x.fillRect(0, -5, 40, 10); is(50, 80, RED); is(80, 50, NONE);
            x.resetTransform(); x.clearRect(0, 0, 100, 100);
            // Each new transform is in the axes of those before.
            x.translate(50, 0); x.scale(2, 2); x.translate(10, 0); x.fillRect(0, 0, 5, 5); is(75, 5, RED); is(65, 5, NONE);
            same([x.getTransform().a, x.getTransform().d, x.getTransform().e, x.getTransform().f], '2,2,70,0');
            x.setTransform(1, 0, 0, 1, 5, 6); same([x.getTransform().e, x.getTransform().f], '5,6');
            x.transform(1, 0, 0, 1, 10, 10); same([x.getTransform().e, x.getTransform().f], '15,16');
            x.setTransform(new DOMMatrix([2, 0, 0, 2, 0, 0])); same(x.getTransform().a, 2);
            x.setTransform(); same(x.getTransform().isIdentity, true);
            // Points go into the path where the transform of the moment puts them.
            x.clearRect(0, 0, 100, 100); x.beginPath(); x.translate(50, 0); x.rect(0, 0, 10, 10); x.resetTransform(); x.rect(0, 50, 10, 10); x.fill();
            is(55, 5, RED); is(5, 55, RED); is(5, 5, NONE);
            // A scale that flattens everything draws nothing, and numbers that are not finite are ignored.
            x.clearRect(0, 0, 100, 100); x.save(); x.scale(0, 1); x.fillRect(0, 0, 100, 100); x.restore(); is(50, 50, NONE);
            x.translate(Infinity, 0); x.rotate(NaN); x.scale(NaN, 1); same(x.getTransform().isIdentity, true);
            // Strokes are scaled with the rest.
            x.strokeStyle = '#00f'; x.scale(1, 10); x.beginPath(); x.moveTo(0, 5); x.lineTo(100, 5); x.stroke(); is(50, 46, BLUE); is(50, 54, BLUE); is(50, 58, NONE);
        "), "");
    }

    #[test]
    fn see_through_paint_is_laid_over_what_is_there() {
        assert_eq!(faults("
            x.globalAlpha = 0.5; x.fillRect(0, 0, 50, 50); is(25, 25, [0, 0, 0, 128], 1);
            // Twice half is three quarters.
            x.fillRect(0, 0, 50, 50); is(25, 25, [0, 0, 0, 191], 2);
            x.globalAlpha = 1; x.fillStyle = 'rgba(255, 0, 0, 0.5)'; x.fillRect(50, 0, 50, 50); is(75, 25, [255, 0, 0, 128], 1);
            // Over something solid the result is solid and mixed.
            x.fillStyle = '#00f'; x.fillRect(0, 50, 50, 50); x.fillStyle = 'rgba(255, 0, 0, 0.5)'; x.fillRect(0, 50, 50, 50); is(25, 75, [128, 0, 128, 255], 1);
            // The two multiply.
            x.clearRect(0, 0, 100, 100); x.globalAlpha = 0.5; x.fillRect(0, 0, 50, 50); is(25, 25, [255, 0, 0, 64], 1);
            x.globalAlpha = 0; x.fillStyle = '#000'; x.fillRect(50, 50, 50, 50); is(75, 75, NONE);
        "), "");
    }

    #[test]
    fn compositing_inside_the_shape() {
        // A red half on the left, then a blue half on the right overlapping it in the middle.
        assert_eq!(faults("
            var mix = function (op) { x.globalCompositeOperation = 'source-over'; x.clearRect(0, 0, 100, 100); x.fillStyle = '#f00'; x.fillRect(0, 0, 60, 100);
                x.globalCompositeOperation = op; same(x.globalCompositeOperation, op); x.fillStyle = '#00f'; x.fillRect(40, 0, 60, 100); };
            mix('source-over'); is(20, 50, RED); is(50, 50, BLUE); is(80, 50, BLUE);
            mix('destination-over'); is(20, 50, RED); is(50, 50, RED); is(80, 50, BLUE);
            mix('destination-out'); is(20, 50, RED); is(50, 50, NONE); is(80, 50, NONE);
            mix('xor'); is(20, 50, RED); is(50, 50, NONE); is(80, 50, BLUE);
            mix('lighter'); is(20, 50, RED); is(50, 50, [255, 0, 255, 255]); is(80, 50, BLUE);
            mix('source-atop'); is(20, 50, RED); is(50, 50, BLUE); is(80, 50, NONE);
            mix('multiply'); is(20, 50, RED); is(50, 50, BLACK); is(80, 50, BLUE);
            mix('screen'); is(50, 50, [255, 0, 255, 255]); is(80, 50, BLUE);
            mix('difference'); is(50, 50, [255, 0, 255, 255]);
            mix('darken'); is(50, 50, BLACK);
            mix('lighten'); is(50, 50, [255, 0, 255, 255]);
        "), "");
    }

    #[test]
    fn compositing_beyond_the_shape() {
        // These modes also change what lies outside the shape drawn: there the source is transparent.
        assert_eq!(faults("
            var mix = function (op) { x.globalCompositeOperation = 'source-over'; x.clearRect(0, 0, 100, 100); x.fillStyle = '#f00'; x.fillRect(0, 0, 60, 100);
                x.globalCompositeOperation = op; x.fillStyle = '#00f'; x.fillRect(40, 0, 60, 100); };
            mix('source-in'); is(20, 50, NONE); is(50, 50, BLUE); is(80, 50, NONE);
            mix('source-out'); is(20, 50, NONE); is(50, 50, NONE); is(80, 50, BLUE);
            mix('destination-in'); is(20, 50, NONE); is(50, 50, RED); is(80, 50, NONE);
            mix('destination-atop'); is(20, 50, NONE); is(50, 50, RED); is(80, 50, BLUE);
            mix('copy'); is(20, 50, NONE); is(50, 50, BLUE); is(80, 50, BLUE);
        "), "");
    }

    #[test]
    fn gradients_and_patterns_are_paints() {
        assert_eq!(faults("
            var g = x.createLinearGradient(0, 0, 100, 0); g.addColorStop(0, '#f00'); g.addColorStop(1, '#00f');
            x.fillStyle = g; same(x.fillStyle, g); x.fillRect(0, 0, 100, 100);
            is(1, 50, RED, 6); is(98, 50, BLUE, 6); is(50, 10, [128, 0, 128, 255], 6); is(50, 90, [128, 0, 128, 255], 6);
            // The gradient is placed in the canvas, not in the shape: a shape elsewhere shows that part of it.
            x.clearRect(0, 0, 100, 100); x.fillRect(90, 0, 10, 10); is(95, 5, BLUE, 18);
            // Stops at the same place make an edge, and the later one wins beyond it.
            g = x.createLinearGradient(0, 0, 0, 100); g.addColorStop(0.5, '#f00'); g.addColorStop(0.5, '#00f');
            x.fillStyle = g; x.fillRect(0, 0, 100, 100); is(50, 40, RED); is(50, 60, BLUE); is(5, 2, RED); is(95, 98, BLUE);
            throws('IndexSizeError', function () { g.addColorStop(2, '#000'); });
            throws('IndexSizeError', function () { g.addColorStop(-0.1, '#000'); });
            throws('SyntaxError', function () { g.addColorStop(0.5, 'no such colour'); });
            // A gradient from a point to itself paints nothing.
            x.clearRect(0, 0, 100, 100); g = x.createLinearGradient(50, 50, 50, 50); g.addColorStop(0, '#f00'); x.fillStyle = g; x.fillRect(0, 0, 100, 100); is(50, 50, NONE);
            // Round: from the centre out to radius 50.
            g = x.createRadialGradient(50, 50, 0, 50, 50, 50); g.addColorStop(0.5, '#f00'); g.addColorStop(0.5, '#00f');
            x.fillStyle = g; x.fillRect(0, 0, 100, 100); is(50, 50, RED); is(70, 50, RED); is(50, 30, RED); is(80, 50, BLUE); is(5, 5, BLUE);
            throws('IndexSizeError', function () { x.createRadialGradient(0, 0, -1, 0, 0, 1); });
            // Conic: from the angle given, clockwise from the x axis.
            g = x.createConicGradient(0, 50, 50); g.addColorStop(0.25, '#f00'); g.addColorStop(0.25, '#00f');
            x.fillStyle = g; x.fillRect(0, 0, 100, 100); is(75, 75, RED); is(25, 75, BLUE); is(25, 25, BLUE); is(75, 25, BLUE);
            // Strokes take them too.
            g = x.createLinearGradient(0, 0, 100, 0); g.addColorStop(0.5, '#f00'); g.addColorStop(0.5, '#00f');
            x.clearRect(0, 0, 100, 100); x.strokeStyle = g; x.lineWidth = 10; x.beginPath(); x.moveTo(0, 50); x.lineTo(100, 50); x.stroke(); is(25, 50, RED); is(75, 50, BLUE);
            // A pattern tiles another canvas.
            var t = document.createElement('canvas'); t.width = 20; t.height = 20; var y = t.getContext('2d'); y.fillStyle = '#f00'; y.fillRect(0, 0, 10, 10);
            x.clearRect(0, 0, 100, 100); x.fillStyle = x.createPattern(t, 'repeat'); x.fillRect(0, 0, 100, 100);
            is(5, 5, RED); is(15, 5, NONE); is(25, 5, RED); is(5, 15, NONE); is(85, 85, RED);
            x.clearRect(0, 0, 100, 100); x.fillStyle = x.createPattern(t, 'repeat-x'); x.fillRect(0, 0, 100, 100); is(45, 5, RED); is(5, 25, NONE);
            x.clearRect(0, 0, 100, 100); x.fillStyle = x.createPattern(t, 'no-repeat'); x.fillRect(0, 0, 100, 100); is(5, 5, RED); is(25, 5, NONE); is(5, 25, NONE);
            // An empty repetition means repeat.
            x.clearRect(0, 0, 100, 100); x.fillStyle = x.createPattern(t, ''); x.fillRect(0, 0, 100, 100); is(85, 85, RED);
            throws('SyntaxError', function () { x.createPattern(t, 'sideways'); });
        "), "");
    }

    #[test]
    fn clipping_limits_what_is_drawn() {
        assert_eq!(faults("
            x.fillStyle = '#f00';
            x.save(); x.beginPath(); x.rect(0, 0, 50, 100); x.clip(); x.fillRect(0, 0, 100, 100); is(25, 50, RED); is(75, 50, NONE);
            // A second clip narrows the first.
            x.beginPath(); x.rect(0, 0, 100, 50); x.clip(); x.fillStyle = '#00f'; x.fillRect(0, 0, 100, 100); is(25, 25, BLUE); is(25, 75, RED); is(75, 25, NONE);
            // Clearing is clipped as well.
            x.clearRect(0, 0, 100, 100); is(25, 25, NONE); is(25, 75, RED);
            // Restoring takes the clip away.
            x.restore(); x.fillStyle = '#0f0'; x.fillRect(0, 0, 100, 100); is(75, 75, LIME);
            // A round clip, and the even-odd rule.
            x.clearRect(0, 0, 100, 100); x.save(); x.beginPath(); x.arc(50, 50, 40, 0, 7); x.clip(); x.fillRect(0, 0, 100, 100); x.restore(); is(50, 50, LIME); is(14, 14, NONE); is(50, 12, LIME);
            x.clearRect(0, 0, 100, 100); x.save(); x.beginPath(); x.rect(0, 0, 90, 90); x.rect(30, 30, 30, 30); x.clip('evenodd'); x.fillRect(0, 0, 100, 100); x.restore(); is(45, 45, NONE); is(10, 10, LIME);
            // Pixels put straight in are not clipped.
            x.save(); x.beginPath(); x.rect(0, 0, 10, 10); x.clip(); var d = x.createImageData(1, 1); d.data.set([1, 2, 3, 255]); x.putImageData(d, 95, 95); x.restore(); is(95, 95, [1, 2, 3, 255]);
        "), "");
    }

    #[test]
    fn lines_have_width_ends_corners_and_dashes() {
        assert_eq!(faults("
            x.strokeStyle = '#f00';
            var line = function () { x.clearRect(0, 0, 100, 100); x.beginPath(); x.moveTo(20, 50); x.lineTo(80, 50); x.stroke(); };
            x.lineWidth = 10; line(); is(50, 46, RED); is(50, 54, RED); is(50, 43, NONE); is(50, 57, NONE); is(22, 50, RED); is(17, 50, NONE); is(83, 50, NONE);
            x.lineCap = 'square'; line(); is(17, 46, RED); is(15, 45, RED); is(83, 54, RED); is(13, 50, NONE);
            x.lineCap = 'round'; line(); is(17, 50, RED); is(15, 45, NONE); is(13, 50, NONE);
            x.lineCap = 'butt';
            // A line one pixel wide along a pixel boundary covers half of each row beside it.
            x.lineWidth = 1; line(); is(50, 49, [255, 0, 0, 128], 2); is(50, 50, [255, 0, 0, 128], 2); is(50, 48, NONE);
            // Corners.
            var corner = function (join) { x.clearRect(0, 0, 100, 100); x.lineJoin = join; x.lineWidth = 20; x.beginPath(); x.moveTo(30, 90); x.lineTo(30, 30); x.lineTo(90, 30); x.stroke(); };
            corner('miter'); is(21, 21, RED); is(30, 30, RED);
            corner('bevel'); is(21, 21, NONE); is(27, 27, RED);
            corner('round'); is(21, 21, NONE); is(24, 24, RED);
            // A mitre longer than the limit allows is bevelled: a right angle needs a limit of at least the square root of two.
            x.miterLimit = 1.4; corner('miter'); is(21, 21, NONE);
            x.miterLimit = 1.5; corner('miter'); is(21, 21, RED);
            // Dashes.
            x.lineJoin = 'miter'; x.miterLimit = 10; x.lineWidth = 10; x.setLineDash([10, 10]);
            x.clearRect(0, 0, 100, 100); x.beginPath(); x.moveTo(0, 50); x.lineTo(100, 50); x.stroke();
            is(5, 50, RED); is(15, 50, NONE); is(25, 50, RED); is(35, 50, NONE); is(85, 50, RED); is(95, 50, NONE);
            x.lineDashOffset = 10; x.clearRect(0, 0, 100, 100); x.stroke(); is(5, 50, NONE); is(15, 50, RED); is(25, 50, NONE);
            x.lineDashOffset = 0; x.setLineDash([]); x.clearRect(0, 0, 100, 100); x.stroke(); is(15, 50, RED);
            // A path of a single point has no line to draw.
            x.clearRect(0, 0, 100, 100); x.beginPath(); x.moveTo(50, 50); x.stroke(); is(50, 50, NONE);
        "), "");
    }

    #[test]
    fn pixels_can_be_read_and_written() {
        assert_eq!(faults("
            var d = x.createImageData(3, 2); same([d.width, d.height, d.data.length], '3,2,24'); same(Array.from(d.data).every(function (v) { return v === 0; }), true);
            same(d.data instanceof Uint8ClampedArray, true);
            var e = x.createImageData(d); same([e.width, e.height], '3,2');
            // Negative sizes count the same; nothing at all is an error.
            same([x.createImageData(-3, 2).width, x.createImageData(-3, 2).height], '3,2');
            throws('IndexSizeError', function () { x.createImageData(0, 2); });
            throws('IndexSizeError', function () { x.getImageData(0, 0, 0, 1); });
            var n = new ImageData(2, 2); same(n.data.length, 16);
            n = new ImageData(new Uint8ClampedArray(8), 2); same([n.width, n.height], '2,1');
            throws('InvalidStateError', function () { new ImageData(new Uint8ClampedArray(7), 2); });
            // Pixels are written as they are: no transform, no alpha, no blending with what was there.
            x.fillStyle = '#f00'; x.fillRect(0, 0, 100, 100); x.translate(50, 50); x.globalAlpha = 0.5; x.globalCompositeOperation = 'destination-over';
            d.data.set([10, 20, 30, 255, 40, 50, 60, 255, 0, 0, 0, 0]); x.putImageData(d, 1, 1);
            is(1, 1, [10, 20, 30, 255]); is(2, 1, [40, 50, 60, 255]); is(3, 1, NONE); is(1, 2, NONE); is(4, 1, RED); is(51, 51, RED);
            x.resetTransform(); x.globalAlpha = 1; x.globalCompositeOperation = 'source-over';
            // Only the part named is written.
            var big = x.createImageData(10, 10); for (var i = 0; i < 400; i += 4) { big.data[i + 1] = 255; big.data[i + 3] = 255; }
            x.putImageData(big, 20, 20, 2, 2, 3, 3); is(22, 22, LIME); is(24, 24, LIME); is(21, 21, RED); is(25, 25, RED);
            // Reading: rows from the top, four bytes a pixel, transparent black beyond the edges.
            var r = x.getImageData(21, 22, 2, 1); same(Array.from(r.data), '255,0,0,255,0,255,0,255');
            r = x.getImageData(99, 99, 2, 2); same(Array.from(r.data), '255,0,0,255,0,0,0,0,0,0,0,0,0,0,0,0');
            r = x.getImageData(-1, 0, 2, 1); same(Array.from(r.data), '0,0,0,0,255,0,0,255');
            // A negative size reads the rectangle on the other side of the point.
            r = x.getImageData(23, 23, -2, -1); same([r.width, r.height], '2,1'); same(Array.from(r.data), '255,0,0,255,0,255,0,255');
            // What is read is a copy, and colours that are not premultiplied come back as they went in when solid.
            r.data[0] = 0; is(21, 22, RED);
            x.clearRect(0, 0, 100, 100); x.fillStyle = 'rgb(1, 2, 3)'; x.fillRect(0, 0, 1, 1); is(0, 0, [1, 2, 3, 255]);
        "), "");
    }

    #[test]
    fn canvases_are_drawn_into_one_another() {
        assert_eq!(faults("
            var t = document.createElement('canvas'); same([t.width, t.height], '300,150');
            t.width = 20; t.height = 10; var y = t.getContext('2d'); y.fillStyle = '#f00'; y.fillRect(0, 0, 10, 10); y.fillStyle = '#00f'; y.fillRect(10, 0, 10, 10);
            same(t.getContext('2d'), y); same(t.getContext('no such thing'), null);
            x.drawImage(t, 30, 40); is(35, 45, RED); is(45, 45, BLUE); is(55, 45, NONE); is(35, 55, NONE); is(25, 45, NONE);
            // Stretched to a size.
            x.clearRect(0, 0, 100, 100); x.imageSmoothingEnabled = false; x.drawImage(t, 0, 0, 100, 100); is(45, 95, RED); is(55, 5, BLUE);
            // A part of it, to a place and size.
            x.clearRect(0, 0, 100, 100); x.drawImage(t, 10, 0, 10, 10, 50, 50, 20, 20); is(55, 55, BLUE); is(65, 65, BLUE); is(45, 55, NONE); is(75, 55, NONE);
            // Under the transform, and with the alpha of the moment.
            x.clearRect(0, 0, 100, 100); x.save(); x.translate(50, 0); x.scale(2, 2); x.globalAlpha = 0.5; x.drawImage(t, 0, 0); x.restore();
            is(60, 10, [255, 0, 0, 128], 1); is(80, 10, [0, 0, 255, 128], 1); is(40, 10, NONE);
            // A canvas may be drawn into itself.
            x.clearRect(0, 0, 100, 100); x.fillStyle = '#0f0'; x.fillRect(0, 0, 10, 10); x.drawImage(c, 50, 50); is(55, 55, LIME);
            // A canvas with no area cannot be drawn.
            var none = document.createElement('canvas'); none.width = 0; throws('InvalidStateError', function () { x.drawImage(none, 0, 0); });
            same(c.toDataURL().slice(0, 22), 'data:image/png;base64,'); same(none.toDataURL(), 'data:,');
        "), "");
    }

    #[test]
    fn text_is_drawn_from_its_anchor() {
        assert_eq!(faults("
            var ink = function (x0, y0, x1, y1) { var d = x.getImageData(x0, y0, x1 - x0, y1 - y0).data; for (var i = 3; i < d.length; i += 4) if (d[i]) return true; return false; };
            x.font = '30px sans-serif'; same(x.font, '30px sans-serif');
            var w = x.measureText('HH').width; same(w > 20 && w < 70, true); same(x.measureText('').width, 0);
            same(Math.abs(x.measureText('HHHH').width - 2 * w) < 1, true);
            // From the left, standing on the line.
            x.fillText('HH', 10, 50); same(ink(10, 25, 10 + w, 50), true); same(ink(0, 0, 9, 100), false); same(ink(0, 53, 100, 100), false); same(ink(0, 0, 100, 20), false);
            x.clearRect(0, 0, 100, 100); x.textAlign = 'right'; x.fillText('HH', 90, 50); same(ink(90 - w, 25, 90, 50), true); same(ink(92, 0, 100, 100), false);
            x.clearRect(0, 0, 100, 100); x.textAlign = 'center'; x.fillText('HH', 50, 50); same(ink(50 - w / 2, 25, 50, 50), true); same(ink(50, 25, 50 + w / 2, 50), true); same(ink(0, 0, 48 - w / 2, 100), false);
            // Hanging from the line rather than standing on it.
            x.clearRect(0, 0, 100, 100); x.textAlign = 'left'; x.textBaseline = 'top'; x.fillText('HH', 10, 50); same(ink(10, 50, 100, 80), true); same(ink(0, 0, 100, 47), false);
            x.clearRect(0, 0, 100, 100); x.textBaseline = 'middle'; x.fillText('HH', 10, 50); same(ink(10, 35, 100, 50), true); same(ink(10, 50, 100, 65), true);
            // In the fill colour; outlined text in the stroke colour.
            x.clearRect(0, 0, 100, 100); x.textBaseline = 'alphabetic'; x.fillStyle = '#f00'; x.fillText('HH', 10, 50);
            var d = x.getImageData(0, 0, 100, 100).data, red = 0; for (var i = 0; i < d.length; i += 4) if (d[i] === 255 && d[i + 1] === 0 && d[i + 2] === 0 && d[i + 3] === 255) red++; same(red > 50, true);
            x.clearRect(0, 0, 100, 100); x.strokeStyle = '#00f'; x.strokeText('HH', 10, 50); same(ink(10, 25, 60, 52), true);
            // Squeezed into a width.
            x.clearRect(0, 0, 100, 100); x.fillText('HHHH', 0, 50, 30); same(ink(0, 25, 30, 50), true); same(ink(33, 0, 100, 100), false);
        "), "");
    }

    #[test]
    fn shadows_follow_the_shape() {
        assert_eq!(faults("
            x.fillStyle = '#f00'; x.shadowColor = '#00f'; same(x.shadowColor, '#0000ff'); x.shadowOffsetX = 30; x.shadowOffsetY = 10;
            x.fillRect(10, 10, 20, 20); is(20, 20, RED); is(45, 25, BLUE); is(55, 35, BLUE); is(65, 25, NONE); is(45, 45, NONE);
            // The shadow is not moved by the transform, though the shape is.
            x.clearRect(0, 0, 100, 100); x.save(); x.scale(2, 2); x.fillRect(5, 5, 10, 10); x.restore(); is(20, 20, RED); is(55, 35, BLUE); is(75, 35, NONE);
            // Without a colour or an offset there is none.
            x.clearRect(0, 0, 100, 100); x.shadowColor = 'transparent'; x.fillRect(10, 10, 20, 20); is(45, 25, NONE);
            // Blurred, it fades.
            x.clearRect(0, 0, 100, 100); x.shadowColor = '#00f'; x.shadowOffsetX = 50; x.shadowOffsetY = 0; x.shadowBlur = 10; x.fillRect(10, 40, 20, 20);
            var edge = x.getImageData(58, 50, 1, 1).data[3], out = x.getImageData(54, 50, 1, 1).data[3], mid = x.getImageData(70, 50, 1, 1).data[3];
            same(out > 0 && out < edge && edge < mid, true);
        "), "");
    }

    #[test]
    fn colours_are_blended_by_the_formulas_of_the_standard() {
        // Compositing and Blending 1, 10: an opaque (51, 153, 204) drawn over an opaque (204, 102, 51), which are
        // (0.2, 0.6, 0.8) over (0.8, 0.4, 0.2). Each result below is worked from the formula for its mode.
        assert_eq!(faults("
            var mix = function (op, under, over) { x.globalCompositeOperation = 'source-over'; x.fillStyle = under || 'rgb(204, 102, 51)'; x.fillRect(0, 0, 100, 100);
                x.globalCompositeOperation = op; same(x.globalCompositeOperation, op); x.fillStyle = over || 'rgb(51, 153, 204)'; x.fillRect(0, 0, 50, 100); };
            var kept = [204, 102, 51, 255];
            mix('multiply'); is(25, 50, [41, 61, 41, 255], 2); is(75, 50, kept);
            mix('screen'); is(25, 50, [214, 194, 214, 255], 2);
            mix('overlay'); is(25, 50, [173, 122, 82, 255], 2);
            mix('darken'); is(25, 50, [51, 102, 51, 255], 2);
            mix('lighten'); is(25, 50, [204, 153, 204, 255], 2); is(75, 50, kept);
            mix('color-dodge'); is(25, 50, [255, 255, 255, 255], 2);
            mix('color-dodge', 'rgb(51, 102, 0)', 'rgb(0, 51, 255)'); is(25, 50, [51, 128, 0, 255], 2);
            mix('color-burn'); is(25, 50, [0, 0, 0, 255], 2);
            mix('color-burn', 'rgb(204, 153, 255)', 'rgb(255, 204, 0)'); is(25, 50, [204, 128, 255, 255], 2);
            mix('hard-light'); is(25, 50, [82, 133, 173, 255], 2);
            mix('soft-light'); is(25, 50, [180, 114, 89, 255], 2);
            mix('difference'); is(25, 50, [153, 51, 153, 255], 2);
            mix('exclusion'); is(25, 50, [173, 133, 173, 255], 2); is(75, 50, kept);
            // Those that take the colour apart: its hue, how strong it is, and how light.
            mix('hue'); is(25, 50, [50, 152, 203, 255], 2);
            mix('saturation'); is(25, 50, [204, 102, 51, 255], 2);
            mix('saturation', 'rgb(204, 102, 51)', 'rgb(128, 128, 128)'); is(25, 50, [127, 127, 127, 255], 2);
            mix('color'); is(25, 50, [50, 152, 203, 255], 2);
            mix('color', '#f00', '#808080'); is(25, 50, [77, 77, 77, 255], 2);
            mix('luminosity'); is(25, 50, [205, 103, 52, 255], 2);
            // A colour cannot be lighter than white nor darker than black, and is brought back in keeping its hue.
            mix('luminosity', '#f00', '#fff'); is(25, 50, [255, 255, 255, 255], 2);
            mix('luminosity', '#f00', '#000'); is(25, 50, [0, 0, 0, 255], 2);
            mix('hue', 'rgb(204, 102, 51)', '#808080'); is(25, 50, [127, 127, 127, 255], 2);
            // Where there was nothing underneath, what is drawn is seen as it is.
            x.globalCompositeOperation = 'source-over'; x.clearRect(0, 0, 100, 100); x.globalCompositeOperation = 'multiply'; x.fillStyle = 'rgb(51, 153, 204)'; x.fillRect(0, 0, 50, 100);
            is(25, 50, [51, 153, 204, 255], 1); is(75, 50, NONE);
        "), "");
    }

    #[test]
    fn a_line_of_no_length_has_its_caps() {
        // HTML, 4.12.5.1.11 'trace a path': a subpath whose line has no length still gets the caps of the pen.
        assert_eq!(faults("
            var point = function (cap) { x.clearRect(0, 0, 100, 100); x.lineWidth = 20; x.lineCap = cap; x.strokeStyle = '#f00'; x.beginPath(); x.moveTo(50, 50); x.lineTo(50, 50); x.stroke(); };
            point('round'); is(50, 50, RED); is(57, 50, RED); is(50, 43, RED); is(58, 58, NONE); is(62, 50, NONE);
            point('square'); is(50, 50, RED); is(58, 58, RED); is(42, 42, RED); is(62, 50, NONE); is(50, 38, NONE);
            point('butt'); is(50, 50, NONE); is(55, 50, NONE);
            // A point alone, with no line from it, is no subpath to be stroked.
            x.clearRect(0, 0, 100, 100); x.lineCap = 'round'; x.beginPath(); x.moveTo(50, 50); x.stroke(); is(50, 50, NONE);
        "), "");
    }
}
