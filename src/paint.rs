//! Software rasteriser and painter. Paints the laid-out box tree straight
//! into a pixel buffer in CSS painting order, with no intermediate display list.

use crate::css::*;
use crate::effects::{around, invert, map_rect, BgImage, BgSize, Blend, Filter, IDENTITY};
use crate::font::Fonts;
use crate::layout::*;
use crate::style::Style;

pub struct Canvas {
    pub w: usize,
    pub h: usize,
    /// 0xAARRGGBB per pixel, colours multiplied by the alpha. A page's own canvas is opaque throughout.
    pub px: Vec<u32>,
    clip: (i32, i32, i32, i32),
    /// Pixels per unit of the coordinates the drawing functions take.
    pub scale: f32,
}

/// Paint a colour over a pixel; `a` is its alpha.
#[inline]
fn blend(dst: u32, c: Color, a: u32) -> u32 {
    if a >= 255 {
        return 0xFF00_0000 | ((c.r as u32) << 16) | ((c.g as u32) << 8) | c.b as u32;
    }
    let ia = 255 - a;
    let r = ((c.r as u32) * a + ((dst >> 16) & 0xFF) * ia + 127) / 255;
    let g = ((c.g as u32) * a + ((dst >> 8) & 0xFF) * ia + 127) / 255;
    let b = ((c.b as u32) * a + (dst & 0xFF) * ia + 127) / 255;
    let o = a + ((dst >> 24) * ia + 127) / 255;
    (o << 24) | (r << 16) | (g << 8) | b
}

/// Between two pixels: `a` (of 255) of the way from `old` to `new`.
#[inline]
fn mix(old: u32, new: u32, a: u32) -> u32 {
    let a = a.min(255);
    (0..4).fold(0, |v, i| {
        let s = 24 - 8 * i;
        v << 8 | ((new >> s & 0xFF) * a + (old >> s & 0xFF) * (255 - a) + 127) / 255
    })
}

impl Canvas {
    pub fn new(w: usize, h: usize) -> Canvas {
        Canvas { w, h, px: vec![0xFFFF_FFFF; w * h], clip: (0, 0, w as i32, h as i32), scale: 1.0 }
    }
    /// A canvas with nothing on it.
    pub fn transparent(w: usize, h: usize) -> Canvas {
        Canvas { w, h, px: vec![0; w * h], clip: (0, 0, w as i32, h as i32), scale: 1.0 }
    }
    /// Its size in the units the drawing functions take.
    pub fn size(&self) -> (f32, f32) {
        (self.w as f32 / self.scale, self.h as f32 / self.scale)
    }
    /// A length snapped to whole pixels.
    pub fn snap(&self, v: f32) -> f32 {
        (v * self.scale).round() / self.scale
    }
    fn rect(&self, r: (f32, f32, f32, f32)) -> (f32, f32, f32, f32) {
        let s = self.scale;
        (r.0 * s, r.1 * s, r.2 * s, r.3 * s)
    }
    pub fn clip(&self) -> (i32, i32, i32, i32) {
        self.clip
    }
    pub fn set_clip(&mut self, x0: f32, y0: f32, x1: f32, y1: f32) -> (i32, i32, i32, i32) {
        let old = self.clip;
        let (x0, y0, x1, y1) = self.rect((x0, y0, x1, y1));
        self.clip = (
            (x0.round() as i32).max(old.0),
            (y0.round() as i32).max(old.1),
            (x1.round() as i32).min(old.2),
            (y1.round() as i32).min(old.3),
        );
        old
    }
    pub fn restore_clip(&mut self, c: (i32, i32, i32, i32)) {
        self.clip = c;
    }

    pub fn fill_rect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, c: Color) {
        if c.a == 0 {
            return;
        }
        let (x0, y0, x1, y1) = self.rect((x0, y0, x1, y1));
        let xa = (x0.round() as i32).max(self.clip.0);
        let ya = (y0.round() as i32).max(self.clip.1);
        let xb = (x1.round() as i32).min(self.clip.2);
        let yb = (y1.round() as i32).min(self.clip.3);
        if xa >= xb || ya >= yb {
            return;
        }
        let a = c.a as u32;
        let solid = blend(0, c, 255);
        for y in ya..yb {
            let row = &mut self.px[y as usize * self.w + xa as usize..y as usize * self.w + xb as usize];
            if a == 255 {
                row.fill(solid);
            } else {
                for p in row {
                    *p = blend(*p, c, a);
                }
            }
        }
    }

    /// Fill a convex polygon with anti-aliased edges (4 sub-scanlines per row, exact horizontal coverage).
    pub fn fill_poly(&mut self, pts: &[(f32, f32)], c: Color) {
        if c.a == 0 || pts.len() < 3 {
            return;
        }
        let scaled: Vec<(f32, f32)> = pts.iter().map(|p| (p.0 * self.scale, p.1 * self.scale)).collect();
        let pts = &scaled[..];
        let ymin = pts.iter().map(|p| p.1).fold(f32::MAX, f32::min);
        let ymax = pts.iter().map(|p| p.1).fold(f32::MIN, f32::max);
        let xmin = pts.iter().map(|p| p.0).fold(f32::MAX, f32::min);
        let xmax = pts.iter().map(|p| p.0).fold(f32::MIN, f32::max);
        let ya = (ymin.floor() as i32).max(self.clip.1);
        let yb = (ymax.ceil() as i32).min(self.clip.3);
        let xa = (xmin.floor() as i32).max(self.clip.0);
        let xb = (xmax.ceil() as i32).min(self.clip.2);
        if xa >= xb || ya >= yb {
            return;
        }
        const SUB: usize = 4;
        let width = (xb - xa) as usize;
        let mut cov = vec![0f32; width];
        for y in ya..yb {
            cov.fill(0.0);
            let mut any = false;
            for s in 0..SUB {
                let yc = y as f32 + (s as f32 + 0.5) / SUB as f32;
                let (mut xl, mut xr) = (f32::MAX, f32::MIN);
                for i in 0..pts.len() {
                    let (p, q) = (pts[i], pts[(i + 1) % pts.len()]);
                    if (p.1 <= yc && q.1 > yc) || (q.1 <= yc && p.1 > yc) {
                        let x = p.0 + (yc - p.1) / (q.1 - p.1) * (q.0 - p.0);
                        xl = xl.min(x);
                        xr = xr.max(x);
                    }
                }
                if xl >= xr {
                    continue;
                }
                any = true;
                let (l, r) = ((xl - xa as f32).max(0.0), (xr - xa as f32).min(width as f32));
                if l >= r {
                    continue;
                }
                let (li, ri) = (l.floor() as usize, (r.ceil() as usize).min(width));
                for (i, cv) in cov.iter_mut().enumerate().take(ri).skip(li) {
                    let span = (r.min(i as f32 + 1.0) - l.max(i as f32)).max(0.0);
                    *cv += span / SUB as f32;
                }
            }
            if !any {
                continue;
            }
            let row = &mut self.px[y as usize * self.w + xa as usize..y as usize * self.w + xb as usize];
            for (p, &cv) in row.iter_mut().zip(&cov) {
                if cv > 0.003 {
                    *p = blend(*p, c, (cv.min(1.0) * c.a as f32 + 0.5) as u32);
                }
            }
        }
    }
    pub fn fill_circle(&mut self, cx: f32, cy: f32, r: f32, c: Color) {
        let (cx, cy, r) = (cx * self.scale, cy * self.scale, r * self.scale);
        let ya = ((cy - r).floor() as i32).max(self.clip.1);
        let yb = ((cy + r).ceil() as i32).min(self.clip.3);
        let xa = ((cx - r).floor() as i32).max(self.clip.0);
        let xb = ((cx + r).ceil() as i32).min(self.clip.2);
        for y in ya..yb {
            for x in xa..xb {
                let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
                let cov = (r - d + 0.5).clamp(0.0, 1.0);
                if cov > 0.0 {
                    let i = y as usize * self.w + x as usize;
                    self.px[i] = blend(self.px[i], c, (cov * c.a as f32) as u32);
                }
            }
        }
    }

    pub fn text(&mut self, fonts: &mut Fonts, font: usize, size: f32, x: f32, baseline: f32, text: &str, c: Color, letter_spacing: f32) {
        let (size, x, baseline, letter_spacing) = (size * self.scale, x * self.scale, baseline * self.scale, letter_spacing * self.scale);
        let mut pen = x;
        let by = baseline.round() as i32;
        if by < self.clip.1 - size as i32 * 2 || by > self.clip.3 + size as i32 * 2 {
            return;
        }
        for ch in text.chars() {
            let adv = fonts.advance(font, size, ch) + letter_spacing;
            if ch != ' ' && ch != '\u{A0}' && pen + adv + size >= self.clip.0 as f32 && pen - size < self.clip.2 as f32 {
                let g = fonts.glyph(font, size, ch);
                let gx = pen.round() as i32 + g.left;
                let gy = by + g.top;
                for row in 0..g.h as i32 {
                    let y = gy + row;
                    if y < self.clip.1 || y >= self.clip.3 {
                        continue;
                    }
                    let x0 = gx.max(self.clip.0);
                    let x1 = (gx + g.w as i32).min(self.clip.2);
                    if x0 >= x1 {
                        continue;
                    }
                    let src = &g.cov[row as usize * g.w + (x0 - gx) as usize..row as usize * g.w + (x1 - gx) as usize];
                    let dst = &mut self.px[y as usize * self.w + x0 as usize..y as usize * self.w + x1 as usize];
                    for (d, &s) in dst.iter_mut().zip(src) {
                        if s != 0 {
                            *d = blend(*d, c, (s as u32 * c.a as u32 + 127) / 255);
                        }
                    }
                }
            }
            pen += adv;
        }
    }

    /// Draw `img` scaled into the destination rectangle, tiled across `area` if requested.
    /// Fill a rectangle with rounded corners (radii: top-left, top-right, bottom-right, bottom-left).
    pub fn fill_rrect(&mut self, r: (f32, f32, f32, f32), radii: [f32; 4], c: Color) {
        if c.a == 0 || r.2 <= r.0 || r.3 <= r.1 {
            return;
        }
        if radii.iter().all(|v| *v <= 0.25) {
            return self.fill_rect(r.0, r.1, r.2, r.3, c);
        }
        let (r, radii, scale) = (self.rect(r), radii.map(|v| v * self.scale), self.scale);
        let (top, bottom) = (radii[0].max(radii[1]), radii[2].max(radii[3]));
        // The band between the corners is a plain rectangle.
        self.scale = 1.0;
        self.fill_rect(r.0, (r.1 + top).ceil(), r.2, (r.3 - bottom).floor().max((r.1 + top).ceil()), c);
        self.scale = scale;
        for (y0, y1, left, right) in [(r.1, (r.1 + top).ceil(), radii[0], radii[1]), ((r.3 - bottom).floor().max((r.1 + top).ceil()), r.3, radii[3], radii[2])] {
            let ya = (y0.floor() as i32).max(self.clip.1);
            let yb = (y1.ceil() as i32).min(self.clip.3);
            let xa = (r.0.floor() as i32).max(self.clip.0);
            let xb = (r.2.ceil() as i32).min(self.clip.2);
            let (in0, in1) = ((r.0 + left).ceil() as i32, (r.2 - right).floor() as i32);
            for y in ya..yb {
                if (y as f32) < y0.floor() || y as f32 >= y1.ceil() {
                    continue;
                }
                for x in xa..xb {
                    let cov = if x >= in0 && x < in1 && y as f32 >= r.1.ceil() && (y as f32) < r.3.floor() { 1.0 } else { rr_cov(x as f32 + 0.5, y as f32 + 0.5, r, radii) };
                    if cov > 0.003 {
                        let i = y as usize * self.w + x as usize;
                        self.px[i] = blend(self.px[i], c, (cov * c.a as f32 + 0.5) as u32);
                    }
                }
            }
        }
    }

    /// The outline between a rounded rectangle and the one inset by `widths` (top, right, bottom, left).
    pub fn stroke_rrect(&mut self, r: (f32, f32, f32, f32), radii: [f32; 4], widths: [f32; 4], colors: [Color; 4]) {
        if colors.iter().all(|c| c.a == 0) {
            return;
        }
        let (r, radii, widths) = (self.rect(r), radii.map(|v| v * self.scale), widths.map(|v| v * self.scale));
        let same = colors.iter().all(|c| *c == colors[0]);
        let inner = (r.0 + widths[3], r.1 + widths[0], r.2 - widths[1], r.3 - widths[2]);
        let inner_radii = [
            (radii[0] - widths[3].max(widths[0])).max(0.0),
            (radii[1] - widths[1].max(widths[0])).max(0.0),
            (radii[2] - widths[1].max(widths[2])).max(0.0),
            (radii[3] - widths[3].max(widths[2])).max(0.0),
        ];
        let ya = (r.1.floor() as i32).max(self.clip.1);
        let yb = (r.3.ceil() as i32).min(self.clip.3);
        let xa = (r.0.floor() as i32).max(self.clip.0);
        let xb = (r.2.ceil() as i32).min(self.clip.2);
        let reach = radii.iter().fold(0.0f32, |a, b| a.max(*b)) + widths.iter().fold(0.0f32, |a, b| a.max(*b)) + 1.0;
        for y in ya..yb {
            let fy = y as f32 + 0.5;
            let edge_row = fy < r.1 + reach || fy > r.3 - reach;
            let mut x = xa;
            while x < xb {
                let fx = x as f32 + 0.5;
                // Away from the edges nothing is drawn: skip the middle of the row.
                if !edge_row && fx > r.0 + reach && fx < r.2 - reach {
                    x = ((r.2 - reach).floor() as i32).max(x + 1);
                    continue;
                }
                let cov = rr_cov(fx, fy, r, radii) - if inner.2 > inner.0 && inner.3 > inner.1 { rr_cov(fx, fy, inner, inner_radii) } else { 0.0 };
                if cov > 0.003 {
                    // The colour changes where two sides meet, on the line from the outer to the inner corner.
                    let c = if same {
                        colors[0]
                    } else {
                        let far = |d: f32, w: f32| if w > 0.0 { d / w } else { f32::INFINITY };
                        let d = [far(fy - r.1, widths[0]), far(r.2 - fx, widths[1]), far(r.3 - fy, widths[2]), far(fx - r.0, widths[3])];
                        let round = radii.iter().any(|v| *v > widths[0].max(widths[1]).max(widths[2]).max(widths[3]));
                        let side = if round {
                            // On a wide curve the sides meet at its middle.
                            let (dx, dy) = ((fx - (r.0 + r.2) / 2.0) / (r.2 - r.0), (fy - (r.1 + r.3) / 2.0) / (r.3 - r.1));
                            if dy.abs() > dx.abs() { if dy < 0.0 { 0 } else { 2 } } else if dx > 0.0 { 1 } else { 3 }
                        } else {
                            (0..4).min_by(|a, b| d[*a].total_cmp(&d[*b])).unwrap()
                        };
                        colors[side]
                    };
                    let i = y as usize * self.w + x as usize;
                    self.px[i] = blend(self.px[i], c, (cov.min(1.0) * c.a as f32 + 0.5) as u32);
                }
                x += 1;
            }
        }
    }

    /// Remember the pixels in the corners of a rounded rectangle, to cut the corners off what is drawn next.
    pub fn save_corners(&self, r: (f32, f32, f32, f32), radii: [f32; 4]) -> Vec<(u32, u32)> {
        let (r, radii) = (self.rect(r), radii.map(|v| v * self.scale));
        let mut saved = Vec::new();
        let corners = [(r.0, r.1, radii[0]), (r.2 - radii[1], r.1, radii[1]), (r.2 - radii[2], r.3 - radii[2], radii[2]), (r.0, r.3 - radii[3], radii[3])];
        for (x0, y0, rad) in corners {
            if rad <= 0.25 {
                continue;
            }
            let xa = (x0.floor() as i32).max(self.clip.0);
            let xb = ((x0 + rad).ceil() as i32).min(self.clip.2);
            let ya = (y0.floor() as i32).max(self.clip.1);
            let yb = ((y0 + rad).ceil() as i32).min(self.clip.3);
            for y in ya..yb {
                for x in xa..xb {
                    let i = y as usize * self.w + x as usize;
                    saved.push((i as u32, self.px[i]));
                }
            }
        }
        saved
    }

    /// Put back what was outside the rounded rectangle when `save_corners` ran.
    pub fn round_corners(&mut self, saved: &[(u32, u32)], r: (f32, f32, f32, f32), radii: [f32; 4]) {
        let (r, radii) = (self.rect(r), radii.map(|v| v * self.scale));
        for &(i, old) in saved {
            let (x, y) = (i as usize % self.w, i as usize / self.w);
            let cov = rr_cov(x as f32 + 0.5, y as f32 + 0.5, r, radii);
            if cov < 0.997 {
                self.px[i as usize] = mix(old, self.px[i as usize], (cov * 255.0 + 0.5) as u32);
            }
        }
    }

    /// A copy of the pixels of a rectangle, for fading what is drawn over it.
    pub fn snapshot(&self, r: (f32, f32, f32, f32)) -> ((i32, i32, i32, i32), Vec<u32>) {
        let r = self.rect(r);
        let xa = (r.0.floor() as i32).max(self.clip.0);
        let ya = (r.1.floor() as i32).max(self.clip.1);
        let xb = (r.2.ceil() as i32).min(self.clip.2);
        let yb = (r.3.ceil() as i32).min(self.clip.3);
        let mut px = Vec::new();
        if xa < xb && ya < yb {
            px.reserve(((xb - xa) * (yb - ya)) as usize);
            for y in ya..yb {
                px.extend_from_slice(&self.px[y as usize * self.w + xa as usize..y as usize * self.w + xb as usize]);
            }
        }
        ((xa, ya, xb, yb), px)
    }

    /// Mix what was drawn since `snapshot` with what was there, at the given opacity.
    pub fn fade(&mut self, snap: &((i32, i32, i32, i32), Vec<u32>), opacity: f32) {
        let ((xa, ya, xb, yb), old) = snap;
        if old.is_empty() {
            return;
        }
        let a = (opacity.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
        let width = (xb - xa) as usize;
        for y in *ya..*yb {
            let row = &mut self.px[y as usize * self.w + *xa as usize..y as usize * self.w + *xb as usize];
            let before = &old[(y - ya) as usize * width..(y - ya + 1) as usize * width];
            for (p, &o) in row.iter_mut().zip(before) {
                if *p != o {
                    *p = mix(o, *p, a);
                }
            }
        }
    }

    /// Fill a rectangle with a gradient.
    pub fn fill_gradient(&mut self, r: (f32, f32, f32, f32), g: &Gradient) {
        let (r, s) = (self.rect(r), self.scale);
        let (w, h) = (r.2 - r.0, r.3 - r.1);
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        // Lengths in units that need a font are taken at the usual 16 pixels.
        let length_of = |l: Len, of: f32| match l {
            Len::Px(v) => v * s,
            Len::Pct(p) => p / 100.0 * of,
            Len::Em(v) | Len::Rem(v) => v * 16.0 * s,
            Len::Vw(v) => v / 100.0 * media_viewport().0 * s,
            Len::Vh(v) => v / 100.0 * media_viewport().1 * s,
            Len::Calc(i) => {
                let c = crate::cssx::calc_get(i);
                (c.px + (c.em + c.rem) * 16.0) * s + c.pct / 100.0 * of
            }
            Len::Auto => 0.0,
        };
        // The direction of the gradient line and its length across the box.
        let (dx, dy) = match g.corner {
            Some((sx, sy)) if sx != 0 && sy != 0 => {
                let n = (w * w + h * h).sqrt();
                (sx as f32 * h / n, sy as f32 * w / n)
            }
            Some((sx, sy)) => (sx as f32, sy as f32),
            None => {
                let a = g.angle.to_radians();
                (a.sin(), -a.cos())
            }
        };
        let (ax, ay) = if g.kind == GradientKind::Linear { (w / 2.0, h / 2.0) } else { (length_of(g.at.0, w), length_of(g.at.1, h)) };
        // The radii of a radial gradient.
        let (near_x, far_x) = (ax.abs().min((w - ax).abs()), ax.abs().max((w - ax).abs()));
        let (near_y, far_y) = (ay.abs().min((h - ay).abs()), ay.abs().max((h - ay).abs()));
        let (rx, ry) = match (g.reach, g.circle) {
            (Reach::ClosestSide, true) => (near_x.min(near_y), near_x.min(near_y)),
            (Reach::FarthestSide, true) => (far_x.max(far_y), far_x.max(far_y)),
            (Reach::ClosestCorner, true) => (near_x.hypot(near_y), near_x.hypot(near_y)),
            (Reach::FarthestCorner, true) => (far_x.hypot(far_y), far_x.hypot(far_y)),
            (Reach::ClosestSide, false) => (near_x, near_y),
            (Reach::FarthestSide, false) => (far_x, far_y),
            (Reach::ClosestCorner, false) => (near_x * std::f32::consts::SQRT_2, near_y * std::f32::consts::SQRT_2),
            (Reach::FarthestCorner, false) => (far_x * std::f32::consts::SQRT_2, far_y * std::f32::consts::SQRT_2),
            (Reach::Len(a, b), _) => (length_of(a, w), length_of(b, h)),
        };
        let (rx, ry) = (rx.max(0.001), ry.max(0.001));
        let length = match g.kind {
            GradientKind::Linear => (w * dx).abs() + (h * dy).abs(),
            GradientKind::Radial => rx,
            GradientKind::Conic => 360.0,
        }
        .max(0.001);
        // Stop positions as fractions; the ones left out are spread evenly between their neighbours.
        let n = g.stops.len();
        let mut at: Vec<Option<f32>> = g.stops.iter().map(|stop| stop.1.map(|l| length_of(l, length) / length)).collect();
        if at[0].is_none() {
            at[0] = Some(0.0);
        }
        if at[n - 1].is_none() {
            at[n - 1] = Some(1.0);
        }
        let mut k = 0;
        while k < n {
            if at[k].is_none() {
                let end = (k..n).find(|&j| at[j].is_some()).unwrap();
                let (a, b) = (at[k - 1].unwrap(), at[end].unwrap());
                for j in k..end {
                    at[j] = Some(a + (b - a) * (j - k + 1) as f32 / (end - k + 1) as f32);
                }
                k = end;
            }
            k += 1;
        }
        let mut pos: Vec<f32> = at.into_iter().map(|v| v.unwrap()).collect();
        for j in 1..n {
            pos[j] = pos[j].max(pos[j - 1]);
        }
        // A repeating gradient is worked out over one period, from its first stop to its last.
        let (start, period) = if g.repeating { (pos[0], (pos[n - 1] - pos[0]).max(1e-4)) } else { (0.0, 1.0) };
        if g.repeating {
            pos.iter_mut().for_each(|p| *p = (*p - start) / period);
        }
        // A table of colours along the line, mixed premultiplied.
        const STEPS: usize = 256;
        let mut table = [Color::TRANSPARENT; STEPS];
        for (i, slot) in table.iter_mut().enumerate() {
            let t = i as f32 / (STEPS - 1) as f32;
            let j = pos.iter().rposition(|p| *p <= t).unwrap_or(0);
            let (c0, c1) = (g.stops[j].0, g.stops[(j + 1).min(n - 1)].0);
            let span = pos[(j + 1).min(n - 1)] - pos[j];
            let f = if t <= pos[0] { 0.0 } else if span <= 0.0 { if j + 1 < n { 1.0 } else { 0.0 } } else { ((t - pos[j]) / span).clamp(0.0, 1.0) };
            let (a0, a1) = (c0.a as f32, c1.a as f32);
            let a = a0 + (a1 - a0) * f;
            let ch = |x: u8, y: u8| if a <= 0.0 { 0 } else { ((x as f32 * a0 * (1.0 - f) + y as f32 * a1 * f) / a).round().clamp(0.0, 255.0) as u8 };
            *slot = Color { r: ch(c0.r, c1.r), g: ch(c0.g, c1.g), b: ch(c0.b, c1.b), a: a.round() as u8 };
        }
        let xa = (r.0.round() as i32).max(self.clip.0);
        let ya = (r.1.round() as i32).max(self.clip.1);
        let xb = (r.2.round() as i32).min(self.clip.2);
        let yb = (r.3.round() as i32).min(self.clip.3);
        let (cx, cy) = (r.0 + ax, r.1 + ay);
        for y in ya..yb {
            for x in xa..xb {
                let (px, py) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                let t = match g.kind {
                    GradientKind::Linear => (px * dx + py * dy) / length + 0.5,
                    GradientKind::Radial => (px / rx).hypot(py / ry),
                    GradientKind::Conic => ((px.atan2(-py).to_degrees() - g.angle) / 360.0).rem_euclid(1.0),
                };
                let t = if g.repeating { ((t - start) / period).rem_euclid(1.0) } else { t.clamp(0.0, 1.0) };
                let c = table[(t * (STEPS - 1) as f32) as usize];
                if c.a != 0 {
                    let i = y as usize * self.w + x as usize;
                    self.px[i] = blend(self.px[i], c, c.a as u32);
                }
            }
        }
    }

    /// Fill with one colour wherever the image is opaque.
    pub fn mask_fill(&mut self, img: &Image, dx: f32, dy: f32, dw: f32, dh: f32, c: Color) {
        if img.w == 0 || img.h == 0 || dw <= 0.0 || dh <= 0.0 || c.a == 0 {
            return;
        }
        let (dx, dy, dw, dh) = self.rect((dx, dy, dw, dh));
        let img = img.for_size(dw, dh);
        let xa = (dx.floor() as i32).max(self.clip.0);
        let ya = (dy.floor() as i32).max(self.clip.1);
        let xb = ((dx + dw).ceil() as i32).min(self.clip.2);
        let yb = ((dy + dh).ceil() as i32).min(self.clip.3);
        let (sx, sy) = (img.w as f32 / dw, img.h as f32 / dh);
        let (iw, ih) = (img.w as usize, img.h as usize);
        for y in ya..yb {
            let v = (y as f32 + 0.5 - dy) * sy - 0.5;
            if v < -0.5 || v > ih as f32 - 0.5 {
                continue;
            }
            let v = v.clamp(0.0, ih as f32 - 1.0);
            let (v0, fv) = (v as usize, v.fract());
            let v1 = (v0 + 1).min(ih - 1);
            for x in xa..xb {
                let u = (x as f32 + 0.5 - dx) * sx - 0.5;
                if u < -0.5 || u > iw as f32 - 0.5 {
                    continue;
                }
                let u = u.clamp(0.0, iw as f32 - 1.0);
                let (u0, fu) = (u as usize, u.fract());
                let u1 = (u0 + 1).min(iw - 1);
                let p = |uu: usize, vv: usize| img.rgba[(vv * iw + uu) * 4 + 3] as f32;
                let a = (p(u0, v0) * (1.0 - fu) + p(u1, v0) * fu) * (1.0 - fv) + (p(u0, v1) * (1.0 - fu) + p(u1, v1) * fu) * fv;
                let a = (a * c.a as f32 / 255.0) as u32;
                if a > 0 {
                    let d = y as usize * self.w + x as usize;
                    self.px[d] = blend(self.px[d], c, a);
                }
            }
        }
    }

    /// Draw an image scaled to a rectangle, smoothly: a half-size copy close to the target size, sampled bilinearly.
    pub fn image(&mut self, img: &Image, dx: f32, dy: f32, dw: f32, dh: f32) {
        if img.w == 0 || img.h == 0 || dw <= 0.0 || dh <= 0.0 {
            return;
        }
        let (dx, dy, dw, dh) = self.rect((dx, dy, dw, dh));
        let img = img.for_size(dw, dh);
        if (img.w as f32 - dw).abs() > 0.5 || (img.h as f32 - dh).abs() > 0.5 {
            let xa = (dx.round() as i32).max(self.clip.0);
            let ya = (dy.round() as i32).max(self.clip.1);
            let xb = ((dx + dw).round() as i32).min(self.clip.2);
            let yb = ((dy + dh).round() as i32).min(self.clip.3);
            let (sx, sy) = (img.w as f32 / dw, img.h as f32 / dh);
            let (iw, ih) = (img.w as usize, img.h as usize);
            for y in ya..yb {
                let v = ((y as f32 + 0.5 - dy) * sy - 0.5).clamp(0.0, ih as f32 - 1.0);
                let (v0, fv) = (v as usize, v.fract());
                let v1 = (v0 + 1).min(ih - 1);
                for x in xa..xb {
                    let u = ((x as f32 + 0.5 - dx) * sx - 0.5).clamp(0.0, iw as f32 - 1.0);
                    let (u0, fu) = (u as usize, u.fract());
                    let u1 = (u0 + 1).min(iw - 1);
                    let p = |uu: usize, vv: usize, k: usize| img.rgba[(vv * iw + uu) * 4 + k] as f32;
                    let mix = |k: usize| (p(u0, v0, k) * (1.0 - fu) + p(u1, v0, k) * fu) * (1.0 - fv) + (p(u0, v1, k) * (1.0 - fu) + p(u1, v1, k) * fu) * fv;
                    let a = mix(3);
                    if a >= 0.5 {
                        let c = Color { r: mix(0) as u8, g: mix(1) as u8, b: mix(2) as u8, a: 255 };
                        let d = y as usize * self.w + x as usize;
                        self.px[d] = blend(self.px[d], c, a as u32);
                    }
                }
            }
            return;
        }
        let xa = (dx.round() as i32).max(self.clip.0);
        let ya = (dy.round() as i32).max(self.clip.1);
        let xb = ((dx + dw).round() as i32).min(self.clip.2);
        let yb = ((dy + dh).round() as i32).min(self.clip.3);
        let (sx, sy) = (img.w as f32 / dw, img.h as f32 / dh);
        let ox = dx.round();
        let oy = dy.round();
        for y in ya..yb {
            let v = (((y as f32 + 0.5 - oy) * sy) as usize).min(img.h as usize - 1);
            for x in xa..xb {
                let u = (((x as f32 + 0.5 - ox) * sx) as usize).min(img.w as usize - 1);
                let i = (v * img.w as usize + u) * 4;
                let a = img.rgba[i + 3] as u32;
                if a != 0 {
                    let c = Color { r: img.rgba[i], g: img.rgba[i + 1], b: img.rgba[i + 2], a: 255 };
                    let d = y as usize * self.w + x as usize;
                    self.px[d] = blend(self.px[d], c, a);
                }
            }
        }
    }
}

fn shade(c: Color, dark: bool) -> Color {
    if dark {
        Color { r: (c.r as u32 * 2 / 3) as u8, g: (c.g as u32 * 2 / 3) as u8, b: (c.b as u32 * 2 / 3) as u8, a: c.a }
    } else {
        // Lighten, keeping pure black visible.
        let f = |v: u8| (v as u32 + (255 - v as u32) / 3).min(255) as u8;
        Color { r: f(c.r), g: f(c.g), b: f(c.b), a: c.a }
    }
}

pub struct Painter<'a> {
    pub canvas: &'a mut Canvas,
    pub fonts: &'a mut Fonts,
    pub images: &'a dyn Fn(&str) -> Option<std::rc::Rc<Image>>,
    /// What the frames show, by element.
    pub frames: &'a crate::map::HashMap<crate::dom::NodeId, crate::frames::Shown>,
    /// Translation from document to canvas coordinates.
    pub ox: f32,
    pub oy: f32,
    /// Scroll offset, added back for fixed-position boxes so they stay put in the viewport.
    pub scroll: f32,
    /// The page's clock, by which moving pictures choose their frame.
    pub now: f64,
    pub in_fixed: bool,
    /// Painting a box whose clip is already in force.
    pub clipping: bool,
    /// The box whose shadows are already painted.
    pub shadowed: Option<*const LBox>,
    /// Painting inside a sticky box that scrolling has moved.
    pub in_sticky: bool,
    /// Set while the box whose opacity is being applied paints itself.
    pub fading: bool,
    /// Set while a box is painted on a canvas of its own (see `group`).
    pub grouping: bool,
    /// The root element or body, once its background is painted across the whole canvas.
    pub canvas_from: Option<*const LBox>,
    /// Painting letters as a mask for `background-clip: text`.
    pub stencil: bool,
}

/// Coverage of the pixel centred at (x, y) by a rounded rectangle.
fn rr_cov(x: f32, y: f32, r: (f32, f32, f32, f32), radii: [f32; 4]) -> f32 {
    let (cx, cy) = ((r.0 + r.2) / 2.0, (r.1 + r.3) / 2.0);
    let rad = match (x < cx, y < cy) {
        (true, true) => radii[0],
        (false, true) => radii[1],
        (false, false) => radii[2],
        (true, false) => radii[3],
    };
    let qx = (x - cx).abs() - ((r.2 - r.0) / 2.0 - rad);
    let qy = (y - cy).abs() - ((r.3 - r.1) / 2.0 - rad);
    let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - rad;
    (0.5 - d).clamp(0.0, 1.0)
}

/// The corner radii of a box in pixels, cut down so that neighbouring corners do not overlap.
/// Filters with their lengths in pixels.
fn scaled(list: &[Filter<f32>], s: f32) -> Vec<Filter<f32>> {
    list.iter()
        .map(|f| match f {
            Filter::Blur(v) => Filter::Blur(v * s),
            Filter::Shadow(x, y, v, c) => Filter::Shadow(x * s, y * s, v * s, *c),
            f => f.clone(),
        })
        .collect()
}

/// The area a box and what is inside it may paint on.
fn ink(b: &LBox) -> (f32, f32, f32, f32) {
    let mut r = b.border_box();
    for s in b.style.box_shadow.iter().filter(|s| !s.inset) {
        let by = s.blur + s.spread;
        let bb = b.border_box();
        r = (r.0.min(bb.0 + s.x - by), r.1.min(bb.1 + s.y - by), r.2.max(bb.2 + s.x + by), r.3.max(bb.3 + s.y + by));
    }
    let mut add = |o: (f32, f32, f32, f32)| r = (r.0.min(o.0), r.1.min(o.1), r.2.max(o.2), r.3.max(o.3));
    if let Some(m) = &b.marker {
        let bb = b.border_box();
        add((bb.0 - (m.chars().count() as f32 + 2.0) * b.marker_style.as_ref().map_or(b.style.font_size, |s| s.font_size.max(b.style.font_size)), bb.1, bb.2, bb.3));
    }
    if b.style.overflow != Overflow::Visible {
        return r;
    }
    let mut inside = |c: &LBox| {
        let o = ink(c);
        add(c.matrix.as_ref().map_or(o, |m| map_rect(m, o)));
    };
    b.children.iter().for_each(&mut inside);
    for l in &b.lines {
        for f in &l.frags {
            match &f.kind {
                FragKind::Atomic(a) => inside(a),
                _ => {}
            }
        }
    }
    for l in &b.lines {
        for f in &l.frags {
            // Letters may stick out of their line a little.
            let by = f.style.font_size * 0.3;
            r = (r.0.min(f.x - by), r.1.min(f.y - by), r.2.max(f.x + f.w + by), r.3.max(f.y + f.h + by));
        }
    }
    r
}

fn radii_of(b: &LBox) -> [f32; 4] {
    let bb = b.border_box();
    let (w, h) = (bb.2 - bb.0, bb.3 - bb.1);
    let limit = w.min(h) / 2.0;
    b.style.radius.map(|r| r.or0(w).clamp(0.0, limit.max(0.0)))
}

const BG: u8 = 0;
const FLOATS: u8 = 1;
const INLINE: u8 = 2;

impl<'a> Painter<'a> {
    pub fn paint(&mut self, root: &LBox) {
        self.ctx(root, true);
    }

    fn visible(&self, y0: f32, y1: f32) -> bool {
        y1 + self.oy >= -64.0 && y0 + self.oy <= self.canvas.size().1 + 64.0
    }

    fn borders(&mut self, st: &Style, r: (f32, f32, f32, f32), widths: [f32; 4], edges: (bool, bool)) {
        // Snap the border box to whole pixels so straight edges stay crisp.
        let snap = |v: f32| self.canvas.snap(v);
        let (x0, y0, x1, y1) = (snap(r.0 + self.ox), snap(r.1 + self.oy), snap(r.2 + self.ox), snap(r.3 + self.oy));
        let mut w = widths.map(|v| if v > 0.0 { snap(v).max(1.0 / self.canvas.scale) } else { 0.0 });
        if !edges.0 {
            w[3] = 0.0;
        }
        if !edges.1 {
            w[1] = 0.0;
        }
        if w == [0.0; 4] {
            return;
        }
        let (ix0, iy0, ix1, iy1) = (x0 + w[3], y0 + w[0], x1 - w[1], y1 - w[2]);
        let quads = [
            [(x0, y0), (x1, y0), (ix1, iy0), (ix0, iy0)],
            [(x1, y0), (x1, y1), (ix1, iy1), (ix1, iy0)],
            [(x1, y1), (x0, y1), (ix0, iy1), (ix1, iy1)],
            [(x0, y1), (x0, y0), (ix0, iy0), (ix0, iy1)],
        ];
        let uniform = (0..4).all(|i| w[i] == 0.0 || (st.border_style[i] == BorderStyle::Solid && st.bc(i) == st.bc(0) && st.bc(i).a == 255))
            && st.border_style[0] == BorderStyle::Solid;
        for side in 0..4 {
            if w[side] <= 0.0 {
                continue;
            }
            let base = st.bc(side);
            let tl = side == 0 || side == 3;
            let style = st.border_style[side];
            let color = match style {
                BorderStyle::Inset => shade(base, tl),
                BorderStyle::Outset => shade(base, !tl),
                _ => base,
            };
            if uniform {
                // Same solid colour all round: plain rectangles, no mitres needed.
                match side {
                    0 => self.canvas.fill_rect(x0, y0, x1, iy0, color),
                    2 => self.canvas.fill_rect(x0, iy1, x1, y1, color),
                    1 => self.canvas.fill_rect(ix1, iy0, x1, iy1, color),
                    _ => self.canvas.fill_rect(x0, iy0, ix0, iy1, color),
                }
                continue;
            }
            match style {
                BorderStyle::Dotted | BorderStyle::Dashed => {
                    let horiz = side == 0 || side == 2;
                    let t = w[side];
                    let (a, b) = if horiz { (x0, x1) } else { (y0, y1) };
                    let (on, off) = if style == BorderStyle::Dotted {
                        (t, t)
                    } else {
                        // Dashes two or three times as long as they are thick, spaced so that one ends at each corner.
                        let on = if t >= 3.0 { t * 2.0 } else { t * 3.0 };
                        let gap = if t >= 3.0 { t } else { t * 2.0 };
                        let n = ((b - a - on) / (on + gap)).round().max(1.0);
                        (on, ((b - a - on) / n - on).max(1.0))
                    };
                    let mut p = a;
                    while p < b {
                        let e = (p + on).min(b);
                        match side {
                            0 => self.canvas.fill_rect(p, y0, e, iy0, color),
                            2 => self.canvas.fill_rect(p, iy1, e, y1, color),
                            1 => self.canvas.fill_rect(ix1, p, x1, e, color),
                            _ => self.canvas.fill_rect(x0, p, ix0, e, color),
                        }
                        p += on + off;
                    }
                }
                BorderStyle::Double if w[side] >= 3.0 => {
                    let q = quads[side];
                    let lerp = |a: (f32, f32), b: (f32, f32), t: f32| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
                    let third = (w[side] / 3.0).round().max(1.0) / w[side];
                    self.canvas.fill_poly(&[q[0], q[1], lerp(q[1], q[2], third), lerp(q[0], q[3], third)], color);
                    self.canvas.fill_poly(&[lerp(q[1], q[2], 1.0 - third), q[2], q[3], lerp(q[0], q[3], 1.0 - third)].map(|p| p), color);
                }
                BorderStyle::Groove | BorderStyle::Ridge => {
                    let q = quads[side];
                    let lerp = |a: (f32, f32), b: (f32, f32), t: f32| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
                    let outer_dark = (style == BorderStyle::Groove) == tl;
                    self.canvas.fill_poly(&[q[0], q[1], lerp(q[1], q[2], 0.5), lerp(q[0], q[3], 0.5)], shade(base, outer_dark));
                    self.canvas.fill_poly(&[lerp(q[0], q[3], 0.5), lerp(q[1], q[2], 0.5), q[2], q[3]], shade(base, !outer_dark));
                }
                _ => self.canvas.fill_poly(&quads[side], color),
            }
        }
    }

    fn background(&mut self, st: &Style, border: (f32, f32, f32, f32), padding: (f32, f32, f32, f32), content: (f32, f32, f32, f32)) {
        // A masked box shows its background colour only through the mask image, which is how
        // single-colour icons are drawn. The image is centred and scaled to fit.
        if let Some(url) = &st.mask_image {
            if let Some(img) = (self.images)(url) {
                let (iw, ih) = img.natural();
                let (bw, bh) = (border.2 - border.0, border.3 - border.1);
                if iw > 0.0 && ih > 0.0 && bw > 0.0 && bh > 0.0 {
                    let s = (bw / iw).min(bh / ih);
                    let (dw, dh) = (iw * s, ih * s);
                    let color = if st.background_color.a > 0 { st.background_color } else { st.color };
                    self.canvas.mask_fill(&img, border.0 + self.ox + (bw - dw) / 2.0, border.1 + self.oy + (bh - dh) / 2.0, dw, dh, color);
                }
            }
            return;
        }
        let boxes = [border, padding, content];
        let last = st.bg.images.len().max(1) - 1;
        let under = boxes[(st.bg.clips[last % st.bg.clips.len()] as usize).min(2)];
        self.canvas.fill_rect(under.0 + self.ox, under.1 + self.oy, under.2 + self.ox, under.3 + self.oy, st.background_color);
        for (k, image) in st.bg.images.iter().enumerate().rev() {
            // Where the layer shows, and the area its image is sized and placed against.
            let mut area = boxes[(st.bg.clips[k % st.bg.clips.len()] as usize).min(2)];
            let place = if st.bg.fixed { (-self.ox, -self.oy, self.canvas.size().0 - self.ox, self.canvas.size().1 - self.oy) } else { boxes[(st.bg.origins[k % st.bg.origins.len()] as usize).min(2)] };
            let (pw, ph) = (place.2 - place.0, place.3 - place.1);
            // Never paint outside the visible canvas.
            area = (area.0.max(-self.ox), area.1.max(-self.oy), area.2.min(self.canvas.size().0 - self.ox), area.3.min(self.canvas.size().1 - self.oy));
            if area.2 <= area.0 || area.3 <= area.1 || pw <= 0.0 || ph <= 0.0 {
                continue;
            }
            let img = match image {
                BgImage::None => continue,
                BgImage::Url(u) => match (self.images)(u) {
                    Some(img) => Some(img),
                    None => continue,
                },
                BgImage::Gradient(_) => None,
            };
            let natural = img.as_ref().map_or((pw, ph), |i| i.natural());
            if natural.0 <= 0.0 || natural.1 <= 0.0 {
                continue;
            }
            let ratio = natural.0 / natural.1;
            let (iw, ih) = match st.bg.sizes[k % st.bg.sizes.len()] {
                BgSize::Cover | BgSize::Contain if img.is_none() => (pw, ph),
                BgSize::Cover => { let s = (pw / natural.0).max(ph / natural.1); (natural.0 * s, natural.1 * s) }
                BgSize::Contain => { let s = (pw / natural.0).min(ph / natural.1); (natural.0 * s, natural.1 * s) }
                BgSize::Len(w, h) => match (w.resolve(pw), h.resolve(ph)) {
                    (None, None) => natural,
                    (Some(w), Some(h)) => (w, h),
                    (Some(w), None) => (w, if img.is_some() { w / ratio } else { ph }),
                    (None, Some(h)) => (if img.is_some() { h * ratio } else { pw }, h),
                },
            };
            if iw < 0.5 || ih < 0.5 {
                continue;
            }
            let (px, py) = st.bg.positions[k % st.bg.positions.len()];
            let (bx, by) = (place.0 + px.or0(pw - iw), place.1 + py.or0(ph - ih));
            let (rx, ry) = match st.bg.repeats[k % st.bg.repeats.len()] {
                BgRepeat::Repeat => (true, true),
                BgRepeat::RepeatX => (true, false),
                BgRepeat::RepeatY => (false, true),
                BgRepeat::NoRepeat => (false, false),
            };
            let old = self.canvas.set_clip(area.0 + self.ox, area.1 + self.oy, area.2 + self.ox, area.3 + self.oy);
            let x_start = if rx { bx - ((bx - area.0) / iw).ceil() * iw } else { bx };
            let y_start = if ry { by - ((by - area.1) / ih).ceil() * ih } else { by };
            let mut y = y_start;
            while y < area.3 {
                let mut x = x_start;
                while x < area.2 {
                    match (&img, image) {
                        (Some(img), _) => self.canvas.image(img.shown(self.now), x + self.ox, y + self.oy, iw, ih),
                        (None, BgImage::Gradient(g)) => self.canvas.fill_gradient((x + self.ox, y + self.oy, x + self.ox + iw, y + self.oy + ih), g),
                        _ => {}
                    }
                    if !rx {
                        break;
                    }
                    x += iw;
                }
                if !ry {
                    break;
                }
                y += ih;
            }
            self.canvas.restore_clip(old);
        }
    }

    /// Background, borders and replaced content of one box.
    fn decor(&mut self, b: &LBox) {
        let st = &b.style;
        let bb = b.frame();
        if !self.visible(bb.1, bb.3) || st.visibility != Visibility::Visible {
            return;
        }
        let radii = radii_of(b);
        let rounded = radii.iter().any(|r| *r > 0.25);
        let on_canvas = (bb.0 + self.ox, bb.1 + self.oy, bb.2 + self.ox, bb.3 + self.oy);
        // The root wrapper and the canvas-propagated background are painted separately.
        if b.node == Some(usize::MAX) {
            let shows = |b: &&LBox| b.style.background_color.a > 0 || !b.style.bg.images.is_empty();
            let html = b.children.first();
            let from = html.filter(shows).or_else(|| html.and_then(|h| h.children.iter().find(|c| c.node.is_some())).filter(shows));
            self.canvas_from = from.map(|b| b as *const LBox);
            if let (Some(from), Some(html)) = (from.filter(|f| !f.style.bg.images.is_empty() && f.style.bg.clips[0] != 3), html) {
                let (w, h) = self.canvas.size();
                // Its colour is there already.
                let mut st = (*from.style).clone();
                st.background_color.a = 0;
                // The margins of what is in the root element do not push the root itself down.
                let r = html.border_box();
                let place = (r.0, r.1.min(b.y + html.style.margin[0].or0(b.w)), r.2, r.3);
                self.background(&st, (-self.ox, -self.oy, w - self.ox, h - self.oy), place, place);
            }
        } else {
            let painted = (st.background_color.a > 0 || !st.bg.images.is_empty() || st.mask_image.is_some()) && self.canvas_from != Some(b as *const LBox);
            if !self.shadowed.is_some_and(|p| std::ptr::eq(p, b)) {
                self.shadows(b);
            }
            let saved = if rounded && painted { Some(self.canvas.save_corners(on_canvas, radii)) } else { None };
            let content = (b.x, b.y, b.x + b.w, b.y + b.h);
            if painted && st.bg.clips[0] == 3 {
                self.text_background(b, content);
            } else if painted {
                let padding = if b.table.is_some() { (bb.0 + b.b[3], bb.1 + b.b[0], bb.2 - b.b[1], bb.3 - b.b[2]) } else { b.padding_box() };
                self.background(st, bb, padding, content);
            }
            if let Some(saved) = &saved {
                self.canvas.round_corners(saved, on_canvas, radii);
            }
            let solid = (0..4).all(|i| b.b[i] == 0.0 || matches!(st.border_style[i], BorderStyle::Solid | BorderStyle::None | BorderStyle::Hidden));
            if rounded && solid {
                let widths: [f32; 4] = std::array::from_fn(|i| if matches!(st.border_style[i], BorderStyle::Solid) { b.b[i] } else { 0.0 });
                if widths.iter().any(|w| *w > 0.0) {
                    let first = (0..4).find(|&i| widths[i] > 0.0).unwrap();
                    self.canvas.stroke_rrect(on_canvas, radii, widths, std::array::from_fn(|i| st.bc(if widths[i] > 0.0 { i } else { first })));
                }
            } else {
                self.borders(st, bb, b.b, (true, true));
            }
        }
        // The lines between columns, down the middle of each gap.
        let (rw, rs, rc) = st.column_rule;
        if !b.rules.is_empty() && rw > 0.0 && !matches!(rs, BorderStyle::None | BorderStyle::Hidden) {
            let color = rc.unwrap_or(st.color);
            // Dots and dashes are as long as the line is wide, or three times that.
            let piece = match rs {
                BorderStyle::Dotted => rw,
                BorderStyle::Dashed => rw * 3.0,
                _ => b.h.max(rw),
            };
            for x in &b.rules {
                let (x0, mut y, end) = (x - rw / 2.0 + self.ox, b.y + self.oy, b.y + self.oy + b.h);
                while y < end {
                    self.canvas.fill_rect(x0, y, x0 + rw, (y + piece).min(end), color);
                    y += piece * 2.0;
                }
            }
        }
        let (ow, os, oc, off) = st.outline;
        if ow > 0.0 && !matches!(os, BorderStyle::None | BorderStyle::Hidden) {
            let by = off + ow;
            let r = (on_canvas.0 - by, on_canvas.1 - by, on_canvas.2 + by, on_canvas.3 + by);
            self.canvas.stroke_rrect(r, radii.map(|v| if v > 0.0 { (v + by).max(0.0) } else { 0.0 }), [ow; 4], [oc.unwrap_or(st.color); 4]);
        }
        if let Some(f) = &b.field {
            let old = self.canvas.set_clip(on_canvas.0 + b.b[3], on_canvas.1 + b.b[0], on_canvas.2 - b.b[1], on_canvas.3 - b.b[2]);
            for r in &f.selected {
                self.canvas.fill_rect(r.0 + self.ox, r.1 + self.oy, r.2 + self.ox, r.3 + self.oy, Color::rgb(173, 206, 250));
            }
            if f.selected.is_empty() {
                let x = self.canvas.snap(f.caret.0 + self.ox);
                self.canvas.fill_rect(x, f.caret.1 + self.oy, x + 1.0, f.caret.1 + f.caret.2 + self.oy, st.color);
            }
            self.canvas.restore_clip(old);
        }
        // Content is cut to the inner edge of a rounded border.
        let inside = (on_canvas.0 + b.b[3], on_canvas.1 + b.b[0], on_canvas.2 - b.b[1], on_canvas.3 - b.b[2]);
        let edge = b.b.iter().copied().fold(0.0, f32::max);
        let inner = radii.map(|r| (r - edge).max(0.0));
        match &b.kind {
            Kind::Replaced(Replaced::Image(Some(_)) | Replaced::Canvas(..)) => {
                let drawn;
                let img = match &b.kind {
                    Kind::Replaced(Replaced::Image(Some(i))) => i,
                    Kind::Replaced(Replaced::Canvas(n, ..)) => match crate::canvas::image(*n as u64) {
                        Some(i) => {
                            drawn = i;
                            &drawn
                        }
                        None => return,
                    },
                    _ => return,
                };
                // object-fit: where the image goes inside the content box; what falls outside is clipped.
                let (bw, bh, (iw, ih)) = (b.w, b.h, img.natural());
                let scale = match st.object_fit {
                    ObjectFit::Fill => None,
                    ObjectFit::Cover => Some((bw / iw).max(bh / ih)),
                    ObjectFit::Contain => Some((bw / iw).min(bh / ih)),
                    ObjectFit::None => Some(1.0),
                    ObjectFit::ScaleDown => Some((bw / iw).min(bh / ih).min(1.0)),
                };
                let (dw, dh) = scale.map_or((bw, bh), |s| (iw * s, ih * s));
                let (x, y) = (b.x + self.ox + (bw - dw) / 2.0, b.y + self.oy + (bh - dh) / 2.0);
                let content = (b.x + self.ox, b.y + self.oy, b.x + self.ox + bw, b.y + self.oy + bh);
                let saved = if rounded { Some(self.canvas.save_corners(inside, inner)) } else { None };
                let old = self.canvas.set_clip(content.0, content.1, content.2, content.3);
                self.canvas.image(img.shown(self.now), x, y, dw, dh);
                self.canvas.restore_clip(old);
                if let Some(saved) = &saved {
                    self.canvas.round_corners(saved, inside, inner);
                }
            }
            Kind::Replaced(Replaced::Empty) => {
                let Some(f) = b.node.and_then(|n| self.frames.get(&n)) else { return };
                let saved = if rounded { Some(self.canvas.save_corners(inside, inner)) } else { None };
                let (x, y) = (b.x + self.ox, b.y + self.oy);
                let old = self.canvas.set_clip(x, y, x + b.w, y + b.h);
                self.canvas.fill_rect(x, y, x + b.w, y + b.h, f.bg);
                // A document of its own, scrolled on its own.
                let from = self.canvas_from;
                let outer = (self.ox, self.oy, self.scroll, self.in_fixed, self.clipping, self.in_sticky, self.fading, self.grouping);
                (self.ox, self.oy, self.scroll) = (x, y - f.scroll, f.scroll);
                (self.in_fixed, self.clipping, self.in_sticky, self.fading, self.grouping) = (false, false, false, false, false);
                self.paint(&f.root);
                self.canvas_from = from;
                (self.ox, self.oy, self.scroll, self.in_fixed, self.clipping, self.in_sticky, self.fading, self.grouping) = outer;
                self.canvas.restore_clip(old);
                if let Some(saved) = &saved {
                    self.canvas.round_corners(saved, inside, inner);
                }
            }
            Kind::Replaced(Replaced::Checkbox(on)) => {
                let (x, y) = (b.x + self.ox, b.y + self.oy);
                self.canvas.fill_rect(x, y, x + b.w, y + b.h, Color::rgb(118, 118, 118));
                self.canvas.fill_rect(x + 1.0, y + 1.0, x + b.w - 1.0, y + b.h - 1.0, if *on { Color::rgb(0, 117, 255) } else { Color::WHITE });
                if *on {
                    self.canvas.fill_poly(&[(x + 3.0, y + 6.5), (x + 5.5, y + 9.0), (x + 5.5, y + 11.0), (x + 2.0, y + 7.5)], Color::WHITE);
                    self.canvas.fill_poly(&[(x + 5.5, y + 9.0), (x + 10.0, y + 3.0), (x + 11.0, y + 4.0), (x + 5.5, y + 11.0)], Color::WHITE);
                }
            }
            Kind::Replaced(Replaced::Radio(on)) => {
                let (cx, cy, r) = (b.x + self.ox + b.w / 2.0, b.y + self.oy + b.h / 2.0, b.w / 2.0);
                self.canvas.fill_circle(cx, cy, r, if *on { Color::rgb(0, 117, 255) } else { Color::rgb(118, 118, 118) });
                self.canvas.fill_circle(cx, cy, r - 1.0, Color::WHITE);
                if *on {
                    self.canvas.fill_circle(cx, cy, r - 3.0, Color::rgb(0, 117, 255));
                }
            }
            Kind::Replaced(Replaced::Range(at)) => {
                let (x, y) = (b.x + self.ox, b.y + self.oy + b.h / 2.0);
                let r = (b.h / 2.0).min(8.0);
                let thumb = x + r + (b.w - 2.0 * r).max(0.0) * at;
                let blue = Color::rgb(0, 117, 255);
                for (from, to, c) in [(x, x + b.w, Color::rgb(178, 178, 178)), (x + 0.5, x + b.w - 0.5, Color::rgb(239, 239, 239)), (x, thumb, blue)] {
                    let half = if c == Color::rgb(239, 239, 239) { 2.5 } else { 3.0 };
                    self.canvas.fill_circle(from + half, y, half, c);
                    self.canvas.fill_circle((to - half).max(from + half), y, half, c);
                    self.canvas.fill_rect(from + half, y - half, (to - half).max(from + half), y + half, c);
                }
                self.canvas.fill_circle(thumb, y, r, blue);
            }
            Kind::Replaced(Replaced::Color(c)) => {
                let (x, y) = (b.x + self.ox, b.y + self.oy);
                self.canvas.fill_rect(x, y, x + b.w, y + b.h, Color::rgb(118, 118, 118));
                self.canvas.fill_rect(x + 1.0, y + 1.0, x + b.w - 1.0, y + b.h - 1.0, *c);
            }
            _ => {}
        }
        if b.arrow {
            let (x, y) = (b.x + b.w + self.ox + b.p[1] - crate::layout::ARROW / 2.0, b.y + self.oy + b.h / 2.0);
            let c = st.color;
            // Two strokes that meet below.
            for d in [-1.0, 1.0] {
                self.canvas.fill_poly(&[(x + 4.0 * d, y - 2.5), (x + 5.0 * d, y - 1.5), (x, y + 3.5), (x, y + 1.5)], c);
            }
        }
        if let Some(m) = &b.marker {
            if let Some(baseline) = first_baseline(b) {
                let ms = b.marker_style.as_deref().unwrap_or(st);
                let font = self.fonts.resolve(&ms.font_family, ms.font_weight, ms.italic);
                let w = self.fonts.measure(font, ms.font_size, m);
                let gap = st.font_size * 0.4;
                self.canvas.text(self.fonts, font, ms.font_size, b.x + self.ox - w - gap, baseline + self.oy, m, ms.color, 0.0);
            }
        }
    }

    /// Paint a box and everything in it on a canvas of its own, then transform, filter and blend the result.
    fn group(&mut self, b: &LBox, real: bool) {
        let fx = b.style.fx.clone();
        // From here on in pixels: the matrix moves by pixels, and so do filters.
        let s = self.canvas.scale;
        let mut m = b.matrix.as_ref().map_or(IDENTITY, |m| around(m, self.ox, self.oy));
        (m[4], m[5]) = (m[4] * s, m[5] * s);
        let filters = scaled(&fx.filter, s);
        // How far a filter spreads what is painted.
        let spread = filters.iter().fold(0.0f32, |s, f| match f {
            Filter::Blur(v) => s + v * 3.0,
            Filter::Shadow(x, y, v, _) => s + x.abs().max(y.abs()) + v * 3.0,
            _ => s,
        });
        let r = ink(b);
        let r = ((r.0 + self.ox) * s - spread, (r.1 + self.oy) * s - spread, (r.2 + self.ox) * s + spread, (r.3 + self.oy) * s + spread);
        // Only the part that ends up on the canvas is needed.
        let clip = self.canvas.clip();
        let Some(inv) = invert(&m) else { return };
        let seen = map_rect(&inv, (clip.0 as f32 - 1.0, clip.1 as f32 - 1.0, clip.2 as f32 + 1.0, clip.3 as f32 + 1.0));
        let (x0, y0) = (r.0.max(seen.0 - spread).floor(), r.1.max(seen.1 - spread).floor());
        let (x1, y1) = (r.2.min(seen.2 + spread).ceil(), r.3.min(seen.3 + spread).ceil());
        if x1 <= x0 || y1 <= y0 || (x1 - x0) * (y1 - y0) > 64e6 {
            return;
        }
        let mut pic = Canvas::transparent((x1 - x0) as usize, (y1 - y0) as usize);
        pic.scale = s;
        std::mem::swap(self.canvas, &mut pic);
        let (ox, oy) = (self.ox, self.oy);
        self.ox -= x0 / s;
        self.oy -= y0 / s;
        // The opacity goes on at the end.
        let (fading, clipping) = (std::mem::replace(&mut self.fading, true), std::mem::replace(&mut self.clipping, false));
        self.grouping = true;
        self.ctx(b, real);
        self.grouping = false;
        (self.fading, self.clipping) = (fading, clipping);
        if let Some(g) = &fx.mask {
            let bb = b.border_box();
            let mut mask = Canvas::transparent(self.canvas.w, self.canvas.h);
            mask.scale = s;
            mask.fill_gradient((bb.0 + self.ox, bb.1 + self.oy, bb.2 + self.ox, bb.3 + self.oy), g);
            for (p, k) in self.canvas.px.iter_mut().zip(&mask.px) {
                *p = mix(0, *p, k >> 24);
            }
        }
        (self.ox, self.oy) = (ox, oy);
        std::mem::swap(self.canvas, &mut pic);
        let (w, h) = (pic.w, pic.h);
        crate::effects::filter(&mut pic.px, w, h, &filters);
        crate::effects::composite(self.canvas, &pic, (x0, y0), &m, b.style.opacity, fx.blend);
    }

    /// Filter what is already painted behind a box.
    fn backdrop(&mut self, r: (f32, f32, f32, f32), radii: [f32; 4], list: &[Filter<f32>]) {
        let ((xa, ya, xb, yb), mut px) = self.canvas.snapshot(r);
        if px.is_empty() {
            return;
        }
        let w = (xb - xa) as usize;
        crate::effects::filter(&mut px, w, (yb - ya) as usize, &scaled(list, self.canvas.scale));
        let (r, radii) = (self.canvas.rect(r), radii.map(|v| v * self.canvas.scale));
        for y in ya..yb {
            for x in xa..xb {
                let cov = rr_cov(x as f32 + 0.5, y as f32 + 0.5, r, radii);
                let d = &mut self.canvas.px[y as usize * self.canvas.w + x as usize];
                *d = mix(*d, px[(y - ya) as usize * w + (x - xa) as usize], (cov * 255.0 + 0.5) as u32);
            }
        }
    }

    /// `background-clip: text`: the background shows only through the box's text.
    fn text_background(&mut self, b: &LBox, content: (f32, f32, f32, f32)) {
        let bb = b.border_box();
        let clip = self.canvas.clip();
        let s = self.canvas.scale;
        let (x0, y0) = (((bb.0 + self.ox) * s).floor().max(clip.0 as f32), ((bb.1 + self.oy) * s).floor().max(clip.1 as f32));
        let (x1, y1) = (((bb.2 + self.ox) * s).ceil().min(clip.2 as f32), ((bb.3 + self.oy) * s).ceil().min(clip.3 as f32));
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let (ox, oy) = (self.ox, self.oy);
        let mut pic = Canvas::transparent((x1 - x0) as usize, (y1 - y0) as usize);
        let mut mask = Canvas::transparent(pic.w, pic.h);
        (pic.scale, mask.scale) = (s, s);
        self.ox -= x0 / s;
        self.oy -= y0 / s;
        std::mem::swap(self.canvas, &mut pic);
        self.background(&b.style, bb, b.padding_box(), content);
        std::mem::swap(self.canvas, &mut pic);
        std::mem::swap(self.canvas, &mut mask);
        let was = std::mem::replace(&mut self.stencil, true);
        self.layer(b, INLINE);
        self.stencil = was;
        std::mem::swap(self.canvas, &mut mask);
        (self.ox, self.oy) = (ox, oy);
        for (p, k) in pic.px.iter_mut().zip(&mask.px) {
            *p = mix(0, *p, k >> 24);
        }
        crate::effects::composite(self.canvas, &pic, (x0, y0), &IDENTITY, 1.0, Blend::Normal);
    }

    fn clip_for(&mut self, b: &LBox) -> Option<(i32, i32, i32, i32)> {
        if b.style.overflow == Overflow::Visible || b.node == Some(usize::MAX) {
            return None;
        }
        let pb = b.padding_box();
        Some(self.canvas.set_clip(pb.0 + self.ox, pb.1 + self.oy, pb.2 + self.ox, pb.3 + self.oy))
    }

    fn collect_positioned<'b>(&self, b: &'b LBox, out: &mut Vec<&'b LBox>) {
        for c in &b.children {
            if c.style.layered() {
                out.push(c);
            } else {
                self.collect_positioned(c, out);
            }
        }
        for l in &b.lines {
            for f in &l.frags {
                if let FragKind::Atomic(a) = &f.kind {
                    if a.style.layered() {
                        out.push(a);
                    } else {
                        self.collect_positioned(a, out);
                    }
                }
            }
        }
    }

    /// The shadows a box casts outside itself.
    fn shadows(&mut self, b: &LBox) {
        let st = &b.style;
        let bb = b.frame();
        let radii = radii_of(b);
        let on_canvas = (bb.0 + self.ox, bb.1 + self.oy, bb.2 + self.ox, bb.3 + self.oy);
        // Shadows are drawn under boxes that hide them; a see-through box would show its own shadow.
        if st.background_color.a > 200 || st.bg.has_gradient() {
            for sh in st.box_shadow.iter().rev().filter(|s| !s.inset && s.color.a > 0) {
                let grow = |r: (f32, f32, f32, f32), by: f32| (r.0 - by, r.1 - by, r.2 + by, r.3 + by);
                let base = grow((on_canvas.0 + sh.x, on_canvas.1 + sh.y, on_canvas.2 + sh.x, on_canvas.3 + sh.y), sh.spread);
                if sh.blur < 1.0 {
                    self.canvas.fill_rrect(base, radii.map(|r| (r + sh.spread).max(0.0)), sh.color);
                    continue;
                }
                // A blur is built from layers that step outwards and fade.
                let steps = (sh.blur / 1.5).clamp(3.0, 12.0) as usize;
                let alpha = (sh.color.a as f32 / steps as f32 * 1.15).clamp(1.0, 255.0) as u8;
                for k in 0..steps {
                    let by = sh.blur / 2.0 - sh.blur * k as f32 / (steps - 1) as f32;
                    let r = grow(base, by);
                    if r.2 > r.0 && r.3 > r.1 {
                        self.canvas.fill_rrect(r, radii.map(|v| (v + sh.spread + by).max(0.0)), Color { a: alpha, ..sh.color });
                    }
                }
            }
        }
    }

    /// Paint a box and its descendants as one layer. `real` is true for
    /// positioned boxes and the root, which also own positioned descendants.
    fn ctx(&mut self, b: &LBox, real: bool) {
        // Sticky and fixed boxes are moved first, then transformed in place.
        if b.style.position == Position::Fixed && !self.in_fixed {
            self.in_fixed = true;
            self.oy += self.scroll;
            self.ctx(b, real);
            self.oy -= self.scroll;
            self.in_fixed = false;
            return;
        }
        if let (Some((top, limit)), false, false) = (b.stick, self.in_sticky, self.in_fixed) {
            // A sticky box is held below the top of the viewport, but not past the end of its parent.
            let bb = b.border_box();
            let dy = (self.scroll + top).min(limit - (bb.3 - bb.1)) - bb.1;
            if dy > 0.0 {
                self.in_sticky = true;
                self.oy += dy;
                self.ctx(b, real);
                self.oy -= dy;
                self.in_sticky = false;
                return;
            }
        }
        let grouping = std::mem::replace(&mut self.grouping, false);
        if (b.matrix.as_ref().is_some_and(|m| **m != IDENTITY) || b.style.fx.grouped()) && !grouping {
            self.group(b, real);
            return;
        }
        if let (Some((rect, e)), false) = (b.style.clip, self.clipping) {
            // clip applies to absolutely positioned boxes only; clip-path to any.
            if !rect || b.style.is_abs() {
                let bb = b.border_box();
                let (w, h) = (bb.2 - bb.0, bb.3 - bb.1);
                let edge = |s: crate::style::Size, of: f32, auto: f32| if s.is_auto() { auto } else { s.or0(of) };
                let (x0, y0, x1, y1) = if rect {
                    (bb.0 + edge(e[3], w, 0.0), bb.1 + edge(e[0], h, 0.0), bb.0 + edge(e[1], w, w), bb.1 + edge(e[2], h, h))
                } else {
                    (bb.0 + e[3].or0(w), bb.1 + e[0].or0(h), bb.2 - e[1].or0(w), bb.3 - e[2].or0(h))
                };
                if x1 <= x0 || y1 <= y0 {
                    return;
                }
                let old = self.canvas.set_clip(x0 + self.ox, y0 + self.oy, x1 + self.ox, y1 + self.oy);
                self.clipping = true;
                self.ctx(b, real);
                self.clipping = false;
                self.canvas.restore_clip(old);
                return;
            }
        }
        // A faded box is painted as usual, then mixed with what was under it.
        if b.style.opacity < 0.999 && !self.fading {
            if b.style.opacity <= 0.003 {
                return;
            }
            let bb = ink(b);
            let snap = self.canvas.snapshot((bb.0 + self.ox, bb.1 + self.oy, bb.2 + self.ox, bb.3 + self.oy));
            self.fading = true;
            self.ctx(b, real);
            self.fading = false;
            self.canvas.fade(&snap, b.style.opacity);
            return;
        }
        let was_fading = std::mem::replace(&mut self.fading, false);
        // A rounded box that clips: its corners are cut off everything painted inside it.
        let radii = radii_of(b);
        let bb = b.border_box();
        let on_canvas = (bb.0 + self.ox, bb.1 + self.oy, bb.2 + self.ox, bb.3 + self.oy);
        if b.style.overflow != Overflow::Visible && radii.iter().any(|r| *r > 0.25) && !b.style.box_shadow.is_empty() && b.node != Some(usize::MAX) && self.visible(bb.1 - 200.0, bb.3 + 200.0) {
            // The shadow goes down before the corners are set aside, or cutting them would cut it too.
            self.shadows(b);
            self.shadowed = Some(b as *const LBox);
        }
        if !b.style.fx.backdrop.is_empty() {
            self.backdrop(on_canvas, radii, &b.style.fx.backdrop);
        }
        let corners = if b.style.overflow != Overflow::Visible && radii.iter().any(|r| *r > 0.25) && self.visible(bb.1, bb.3) {
            Some(self.canvas.save_corners(on_canvas, radii))
        } else {
            None
        };
        self.decor(b);
        let clip = self.clip_for(b);
        let mut positioned = Vec::new();
        if real {
            self.collect_positioned(b, &mut positioned);
            positioned.sort_by_key(|p| p.style.z_index.unwrap_or(0));
            for p in positioned.iter().filter(|p| p.style.z_index.unwrap_or(0) < 0) {
                self.ctx(p, true);
            }
        }
        self.layer(b, BG);
        self.layer(b, FLOATS);
        self.layer(b, INLINE);
        if let Some(c) = clip {
            self.canvas.restore_clip(c);
        }
        // Positioned descendants escape this box's overflow clip only if it is not their containing block;
        // approximating: clip applies when this box itself is positioned.
        let clip2 = if b.style.is_positioned() { self.clip_for(b) } else { None };
        for p in positioned.iter().filter(|p| p.style.z_index.unwrap_or(0) >= 0) {
            self.ctx(p, true);
        }
        if let Some(c) = clip2 {
            self.canvas.restore_clip(c);
        }
        if let Some(saved) = &corners {
            self.canvas.round_corners(saved, on_canvas, radii);
        }
        self.fading = was_fading;
    }

    /// The borders between the cells of a table with `border-collapse: collapse`.
    fn shared_borders(&mut self, b: &LBox) {
        let Some((table, edges)) = b.table.as_ref().and_then(|t| Some((t, t.edges.as_ref()?))) else { return };
        if b.style.visibility != Visibility::Visible {
            return;
        }
        let (x, y) = (b.x, b.y + table.above);
        for (r, e, upright) in edges.pieces() {
            let r = (r.0 + x, r.1 + y, r.2 + x, r.3 + y);
            if !self.visible(r.1, r.3) {
                continue;
            }
            let snap = |v: f32| self.canvas.snap(v);
            let (x0, y0) = (snap(r.0 + self.ox), snap(r.1 + self.oy));
            let thick = snap(e.w).max(1.0 / self.canvas.scale);
            let (x1, y1) = if upright { (x0 + thick, snap(r.3 + self.oy)) } else { (snap(r.2 + self.ox), y0 + thick) };
            if e.style == BorderStyle::Solid {
                self.canvas.fill_rect(x0, y0, x1, y1, e.color);
                continue;
            }
            let style = match e.style {
                BorderStyle::Inset => BorderStyle::Ridge,
                BorderStyle::Outset => BorderStyle::Groove,
                s => s,
            };
            let st = Style { border_style: [style; 4], border_color: [Some(e.color); 4], ..(*b.style).clone() };
            let widths = if upright { [0.0, 0.0, 0.0, e.w] } else { [e.w, 0.0, 0.0, 0.0] };
            self.borders(&st, (x0 - self.ox, y0 - self.oy, x1 - self.ox, y1 - self.oy), widths, (true, true));
        }
    }

    fn layer(&mut self, b: &LBox, phase: u8) {
        for c in &b.children {
            if c.style.layered() {
                continue;
            }
            if c.style.float != Float::None {
                if phase == FLOATS {
                    self.ctx(c, false);
                }
                continue;
            }
            // A see-through box is painted whole, in one go, so that it can be faded as a unit.
            // So is a box that clips to rounded corners, which are cut out of everything painted inside it.
            let rounded_clip = c.style.overflow != Overflow::Visible && radii_of(c).iter().any(|r| *r > 0.25);
            if c.style.clip.is_some() || rounded_clip {
                if phase == INLINE {
                    self.ctx(c, false);
                }
                continue;
            }
            if phase == BG {
                self.decor(c);
            }
            let clip = self.clip_for(c);
            self.layer(c, phase);
            if let Some(cl) = clip {
                self.canvas.restore_clip(cl);
            }
        }
        if phase == BG {
            self.shared_borders(b);
        }
        if phase != INLINE {
            return;
        }
        for l in &b.lines {
            if !self.visible(l.y - 200.0, l.y + l.h + 200.0) {
                continue;
            }
            for f in &l.frags {
                let st = &f.style;
                match &f.kind {
                    FragKind::Box { left, right } => {
                        if st.visibility != Visibility::Visible {
                            continue;
                        }
                        let r = (f.x, f.y, f.x + f.w, f.y + f.h);
                        self.canvas.fill_rect(r.0 + self.ox, r.1 + self.oy, r.2 + self.ox, r.3 + self.oy, st.background_color);
                        let widths = [st.bw(0), st.bw(1), st.bw(2), st.bw(3)];
                        self.borders(st, r, widths, (*left, *right));
                    }
                    FragKind::Text { text, font } => {
                        if st.visibility != Visibility::Visible {
                            continue;
                        }
                        let face = self.fonts.face(*font);
                        let asc = (face.ascent * st.font_size).round();
                        let baseline = f.y + asc;
                        let color = if self.stencil { Color::BLACK } else { st.color };
                        self.canvas.text(self.fonts, *font, st.font_size, f.x + self.ox, baseline + self.oy, text, color, st.letter_spacing);
                        if st.text_decoration != 0 {
                            let t = self.canvas.snap(st.font_size / 16.0).max(1.0);
                            let (x0, x1) = (f.x + self.ox, f.x + f.w + self.ox);
                            if st.text_decoration & 1 != 0 {
                                let y = self.canvas.snap(baseline + self.oy + t.max(st.font_size * 0.1));
                                self.canvas.fill_rect(x0, y, x1, y + t, st.color);
                            }
                            if st.text_decoration & 2 != 0 {
                                let y = self.canvas.snap(f.y + self.oy);
                                self.canvas.fill_rect(x0, y, x1, y + t, st.color);
                            }
                            if st.text_decoration & 4 != 0 {
                                let y = self.canvas.snap(baseline + self.oy - st.font_size * 0.28);
                                self.canvas.fill_rect(x0, y, x1, y + t, st.color);
                            }
                        }
                    }
                    FragKind::Atomic(a) => {
                        if !a.style.layered() {
                            self.ctx(a, false);
                        }
                    }
                }
            }
        }
    }
}

fn first_baseline(b: &LBox) -> Option<f32> {
    if let Some(l) = b.lines.first() {
        return Some(l.baseline);
    }
    b.children.iter().filter(|c| c.style.float == Float::None && !c.style.is_abs()).find_map(first_baseline)
}
