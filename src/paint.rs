//! Software rasteriser and painter. Paints the laid-out box tree straight
//! into a pixel buffer in CSS painting order, with no intermediate display list.

use crate::css::*;
use crate::effects::{around, invert, map_rect, BgImage, BgSize, Blend, Filter, IDENTITY};
use crate::font::Fonts;
use crate::layout::*;
use crate::style::{Deco, Style};

pub struct Canvas {
    pub w: usize,
    pub h: usize,
    /// 0xAARRGGBB per pixel, colours multiplied by the alpha. A page's own canvas is opaque throughout.
    pub px: Vec<u32>,
    clip: (i32, i32, i32, i32),
    /// Pixels per unit of the coordinates the drawing functions take.
    pub scale: f32,
    /// Are letters drawn with the colours of a pixel apart? Not where what is behind them is not known yet.
    lcd: bool,
    /// What is behind the page that is painted here shows where it has nothing.
    pub clear: bool,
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

/// Paint a colour over opaque pixels, as much of its blue, green and red as `cov` says, in 32nds.
fn blend_apart(dst: &mut [u32], c: Color, cov: &[u8]) {
    let through = c.a as u32 + 1;
    for (d, m) in dst.iter_mut().zip(cov.as_chunks::<4>().0) {
        let m = u32::from_le_bytes(*m);
        if m == 0 {
            continue;
        }
        let part = |s: u8, at: u32| {
            let m = (m >> at & 0xFF) * through >> 8;
            ((*d >> at & 0xFF) * (32 - m) + s as u32 * m >> 5) << at
        };
        *d = *d & 0xFF00_0000 | part(c.r, 16) | part(c.g, 8) | part(c.b, 0);
    }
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
        Canvas { w, h, px: vec![0xFFFF_FFFF; w * h], clip: (0, 0, w as i32, h as i32), scale: 1.0, lcd: true, clear: false }
    }
    /// A canvas with nothing on it.
    pub fn transparent(w: usize, h: usize) -> Canvas {
        Canvas { w, h, px: vec![0; w * h], clip: (0, 0, w as i32, h as i32), scale: 1.0, lcd: false, clear: false }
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
        self.write(fonts, font, size, (x, baseline), text, c, letter_spacing, false);
    }

    /// A line of dots or dashes, one at each end and the gaps between them alike.
    fn dashes(&mut self, x0: f32, x1: f32, y: f32, t: f32, dots: bool, c: Color) {
        let (on, off) = if dots { (t, t) } else if t >= 3.0 { (t * 2.0, t) } else { (t * 3.0, t * 2.0) };
        let long = x1 - x0;
        // As many as fit best: a gap less than there are dashes.
        let n = ((long + off) / (on + off)).floor().max(1.0);
        let gap = |n: f32| if n > 1.0 { (long - n * on) / (n - 1.0) } else { off };
        let (few, many) = (gap(n), gap(n + 1.0));
        let gap = if many <= 0.0 || (few - off).abs() < (many - off).abs() { few } else { many };
        let mut x = x0;
        while x < x1 - 0.01 {
            if dots && t >= 3.0 {
                self.fill_circle(x + t / 2.0, y + t / 2.0, t / 2.0, c);
            } else {
                let (a, z) = (x.max(x0), (x + on).min(x1));
                self.fill_poly(&[(a, y), (z, y), (z, y + t), (a, y + t)], c);
            }
            x += on + gap;
        }
    }

    /// The same along a box with round corners, whose line has its middle there.
    fn dashes_around(&mut self, r: Rect, radii: &Radii, t: f32, dots: bool, c: Color) {
        use std::f32::consts::{FRAC_PI_2, PI};
        let middles = [(r.0 + radii[0].0, r.1 + radii[0].1), (r.2 - radii[1].0, r.1 + radii[1].1), (r.2 - radii[2].0, r.3 - radii[2].1), (r.0 + radii[3].0, r.3 - radii[3].1)];
        let mut path: Vec<(f32, f32)> = Vec::new();
        for (i, (m, by)) in middles.iter().zip(radii).enumerate() {
            let steps = if by.0 > 0.0 && by.1 > 0.0 { 16 } else { 0 };
            path.extend((0..=steps).map(|k| PI + FRAC_PI_2 * (i as f32 + k as f32 / 16.0)).map(|a| (m.0 + by.0 * a.cos(), m.1 + by.1 * a.sin())));
        }
        path.push(path[0]);
        let mut far = vec![0.0f32];
        for l in path.windows(2) {
            far.push(far[far.len() - 1] + (l[1].0 - l[0].0).hypot(l[1].1 - l[0].1));
        }
        let long = far[far.len() - 1];
        let (on, off) = if dots { (t, t) } else if t >= 3.0 { (t * 2.0, t) } else { (t * 3.0, t * 2.0) };
        let n = (long / (on + off)).round().max(1.0);
        // A place on the line, and the way across it there.
        let at = |d: f32| {
            let i = far.partition_point(|f| *f <= d).clamp(1, path.len() - 1);
            let (a, b, one) = (path[i - 1], path[i], (far[i] - far[i - 1]).max(1e-6));
            let u = (d - far[i - 1]) / one;
            ((a.0 + (b.0 - a.0) * u, a.1 + (b.1 - a.1) * u), ((a.1 - b.1) / one * t / 2.0, (b.0 - a.0) / one * t / 2.0))
        };
        for k in 0..n as usize {
            let from = k as f32 * long / n;
            if dots {
                let (p, _) = at(from);
                self.fill_circle(p.0, p.1, t / 2.0, c);
                continue;
            }
            let (mut one, mut other) = (Vec::new(), Vec::new());
            for s in 0..=8 {
                let (p, across) = at((from + on * s as f32 / 8.0).min(long));
                one.push((p.0 - across.0, p.1 - across.1));
                other.push((p.0 + across.0, p.1 + across.1));
            }
            one.extend(other.into_iter().rev());
            self.fill_poly(&one, c);
        }
    }

    /// A wavy line around a height.
    fn wave(&mut self, x0: f32, x1: f32, y: f32, t: f32, c: Color) {
        let s = self.scale;
        // Half a wave of a curve whose two handles are both in the middle of it, one above and one below.
        let (step, by) = (0.5 + (2.0 * t + 0.5).round(), bend(t));
        const PARTS: usize = 24;
        let curve: Vec<(f32, f32)> = (0..=PARTS).map(|i| {
            let u = i as f32 / PARTS as f32;
            let v = 1.0 - u;
            ((3.0 * v * v * u * step + 3.0 * v * u * u * step + 2.0 * u * u * u * step) * s, 3.0 * v * u * (v - u) * by * s)
        }).collect();
        let (long, half) = (2.0 * step * s, t * s / 2.0);
        let (x0, x1, y) = (x0 * s, x1 * s, y * s);
        let high = 0.29 * by * s + half + 1.0;
        for py in ((y - high).floor() as i32).max(self.clip.1)..((y + high).ceil() as i32).min(self.clip.3) {
            for px in (x0.round() as i32).max(self.clip.0)..(x1.round() as i32).min(self.clip.2) {
                let (x, y) = ((px as f32 + 0.5 - x0).rem_euclid(long), py as f32 + 0.5 - y);
                let mut near = f32::MAX;
                for l in curve.windows(2) {
                    for shift in [-long, 0.0, long] {
                        let (a, b) = ((l[0].0 + shift, l[0].1), (l[1].0 + shift, l[1].1));
                        if a.0 > x + half + 1.5 || b.0 < x - half - 1.5 {
                            continue;
                        }
                        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                        let k = (((x - a.0) * dx + (y - a.1) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0.0, 1.0);
                        near = near.min((x - a.0 - k * dx).hypot(y - a.1 - k * dy));
                    }
                }
                let a = ((half + 0.5 - near).clamp(0.0, 1.0) * c.a as f32 + 0.5) as u32;
                if a > 0 {
                    let i = py as usize * self.w + px as usize;
                    self.px[i] = blend(self.px[i], c, a);
                }
            }
        }
    }

    /// Draw a line of text. `flat`: glyphs in colours of their own are drawn in that of the text, like the others.
    #[allow(clippy::too_many_arguments)]
    fn write(&mut self, fonts: &mut Fonts, font: usize, size: f32, (x, baseline): (f32, f32), text: &str, c: Color, letter_spacing: f32, flat: bool) {
        // Text that cannot be seen (the text over the pages of a PDF, for one) needs no glyphs made.
        if c.a == 0 {
            return;
        }
        let (size, x, baseline, letter_spacing) = (size * self.scale, x * self.scale, baseline * self.scale, letter_spacing * self.scale);
        let mut pen = x;
        let by = baseline.round() as i32;
        if fonts.hidden(font) || by < self.clip.1 - size as i32 * 2 || by > self.clip.3 + size as i32 * 2 {
            return;
        }
        let mut steps = std::mem::take(&mut fonts.line);
        fonts.steps(font, text, &mut steps);
        // On pixels so small that single ones are not seen, colours need not be told apart.
        let lcd = self.lcd && self.scale < 1.5;
        let ink = crate::raster::ink(c);
        for (i, s) in steps.iter().enumerate() {
            // The space between letters comes after all that belongs to one.
            let adv = s.adv * size + if steps.get(i + 1).is_none_or(|n| n.chars > 0) { letter_spacing } else { 0.0 };
            if !s.space && pen + adv + size >= self.clip.0 as f32 && pen - size < self.clip.2 as f32 {
                let by_steps = s.moved(size);
                let (gx, g) = fonts.glyph_at(s, size, c, pen + by_steps.0, lcd);
                let gx = gx + g.left;
                let gy = by + by_steps.1.round() as i32 + g.top;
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
                    let part = row as usize * g.w + (x0 - gx) as usize..row as usize * g.w + (x1 - gx) as usize;
                    let dst = &mut self.px[y as usize * self.w + x0 as usize..y as usize * self.w + x1 as usize];
                    if !g.px.is_empty() && !flat {
                        // In its own colours, as see-through as the text is.
                        for (d, &p) in dst.iter_mut().zip(&g.px[part]) {
                            let a = (p >> 24) * c.a as u32;
                            if a != 0 {
                                *d = blend(*d, Color { r: (p >> 16) as u8, g: (p >> 8) as u8, b: p as u8, a: 255 }, (a + 127) / 255);
                            }
                        }
                        continue;
                    }
                    if g.lcd {
                        blend_apart(dst, c, &g.cov[part.start * 4..part.end * 4]);
                        continue;
                    }
                    for (d, &s) in dst.iter_mut().zip(&g.cov[part]) {
                        if s != 0 {
                            let s = ink.map_or(s, |t| t[s as usize]);
                            *d = blend(*d, c, (s as u32 * c.a as u32 + 127) / 255);
                        }
                    }
                }
            }
            pen += adv;
        }
        fonts.line = steps;
    }

    /// Fill a rectangle with rounded corners (radii: top-left, top-right, bottom-right, bottom-left).
    pub fn fill_rrect(&mut self, r: (f32, f32, f32, f32), radii: Radii, c: Color) {
        if c.a == 0 || r.2 <= r.0 || r.3 <= r.1 {
            return;
        }
        if !round(&radii) {
            return self.fill_rect(r.0, r.1, r.2, r.3, c);
        }
        let (r, radii, scale) = (self.rect(r), grown(radii, |v| v * self.scale), self.scale);
        let (top, bottom) = (radii[0].1.max(radii[1].1), radii[2].1.max(radii[3].1));
        let (left, right) = (radii[0].0.max(radii[3].0), radii[1].0.max(radii[2].0));
        // The band between the corners is a plain rectangle.
        self.scale = 1.0;
        self.fill_rect(r.0, (r.1 + top).ceil(), r.2, (r.3 - bottom).floor().max((r.1 + top).ceil()), c);
        self.scale = scale;
        for (y0, y1) in [(r.1, (r.1 + top).ceil()), ((r.3 - bottom).floor().max((r.1 + top).ceil()), r.3)] {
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
                    let cov = if x >= in0 && x < in1 && y as f32 >= r.1.ceil() && (y as f32) < r.3.floor() { 1.0 } else { rr_cov(x as f32 + 0.5, y as f32 + 0.5, r, &radii) };
                    if cov > 0.003 {
                        let i = y as usize * self.w + x as usize;
                        self.px[i] = blend(self.px[i], c, (cov * c.a as f32 + 0.5) as u32);
                    }
                }
            }
        }
    }

    /// The pixels of a rectangle, to be put back with `restore_rect` after something was painted over them.
    pub fn save_rect(&self, r: (f32, f32, f32, f32)) -> (usize, usize, usize, Vec<u32>) {
        let at = |v: f32, most: usize| ((v * self.scale).round().max(0.0) as usize).min(most);
        let (x0, y0, x1, y1) = (at(r.0, self.w), at(r.1, self.h), at(r.2, self.w), at(r.3, self.h));
        let mut px = Vec::with_capacity((x1 - x0.min(x1)) * (y1 - y0.min(y1)));
        for y in y0..y1 {
            px.extend_from_slice(&self.px[y * self.w + x0..y * self.w + x1.max(x0)]);
        }
        (x0, y0, x1.max(x0) - x0, px)
    }

    pub fn restore_rect(&mut self, saved: &(usize, usize, usize, Vec<u32>)) {
        let (x0, y0, w, px) = saved;
        if *w == 0 {
            return;
        }
        for (row, line) in px.chunks(*w).enumerate() {
            let at = (y0 + row) * self.w + x0;
            self.px[at..at + w].copy_from_slice(line);
        }
    }

    /// The outline between a rounded rectangle and the one inset by `widths` (top, right, bottom, left).
    pub fn stroke_rrect(&mut self, r: (f32, f32, f32, f32), radii: Radii, widths: [f32; 4], colors: [Color; 4]) {
        if colors.iter().all(|c| c.a == 0) {
            return;
        }
        let (r, radii, widths) = (self.rect(r), grown(radii, |v| v * self.scale), widths.map(|v| v * self.scale));
        let same = colors.iter().all(|c| *c == colors[0]);
        let inner = (r.0 + widths[3], r.1 + widths[0], r.2 - widths[1], r.3 - widths[2]);
        let inner_radii = within(radii, widths);
        let ya = (r.1.floor() as i32).max(self.clip.1);
        let yb = (r.3.ceil() as i32).min(self.clip.3);
        let xa = (r.0.floor() as i32).max(self.clip.0);
        let xb = (r.2.ceil() as i32).min(self.clip.2);
        let reach = radii.iter().fold(0.0f32, |a, b| a.max(b.0).max(b.1)) + widths.iter().fold(0.0f32, |a, b| a.max(*b)) + 1.0;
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
                let cov = rr_cov(fx, fy, r, &radii) - if inner.2 > inner.0 && inner.3 > inner.1 { rr_cov(fx, fy, inner, &inner_radii) } else { 0.0 };
                if cov > 0.003 {
                    // The colour changes where two sides meet, on the line from the outer to the inner corner.
                    let c = if same {
                        colors[0]
                    } else {
                        let far = |d: f32, w: f32| if w > 0.0 { d / w } else { f32::INFINITY };
                        let d = [far(fy - r.1, widths[0]), far(r.2 - fx, widths[1]), far(r.3 - fy, widths[2]), far(fx - r.0, widths[3])];
                        let round = radii.iter().any(|v| v.0.min(v.1) > widths[0].max(widths[1]).max(widths[2]).max(widths[3]));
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
    pub fn save_corners(&self, r: (f32, f32, f32, f32), radii: Radii) -> Vec<(u32, u32)> {
        let (r, radii) = (self.rect(r), grown(radii, |v| v * self.scale));
        let mut saved = Vec::new();
        let corners = [(r.0, r.1, radii[0]), (r.2 - radii[1].0, r.1, radii[1]), (r.2 - radii[2].0, r.3 - radii[2].1, radii[2]), (r.0, r.3 - radii[3].1, radii[3])];
        let mut done: Vec<(i32, i32, i32, i32)> = Vec::with_capacity(4);
        for (x0, y0, rad) in corners {
            if rad.0 <= 0.25 || rad.1 <= 0.25 {
                continue;
            }
            let xa = (x0.floor() as i32).max(self.clip.0);
            let xb = ((x0 + rad.0).ceil() as i32).min(self.clip.2);
            let ya = (y0.floor() as i32).max(self.clip.1);
            let yb = ((y0 + rad.1).ceil() as i32).min(self.clip.3);
            let before = done.clone();
            done.push((xa, ya, xb, yb));
            for y in ya..yb {
                for x in xa..xb {
                    // Opposite corners may reach past each other.
                    if before.iter().any(|b| x >= b.0 && x < b.2 && y >= b.1 && y < b.3) {
                        continue;
                    }
                    let i = y as usize * self.w + x as usize;
                    saved.push((i as u32, self.px[i]));
                }
            }
        }
        saved
    }

    /// Put back what was outside the rounded rectangle when `save_corners` ran.
    pub fn round_corners(&mut self, saved: &[(u32, u32)], r: (f32, f32, f32, f32), radii: Radii) {
        let (r, radii) = (self.rect(r), grown(radii, |v| v * self.scale));
        for &(i, old) in saved {
            let (x, y) = (i as usize % self.w, i as usize / self.w);
            let cov = rr_cov(x as f32 + 0.5, y as f32 + 0.5, r, &radii);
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
                c.come_to(&|c| (c.px + (c.em + c.rem) * 16.0) * s + c.pct / 100.0 * of)
            }
            Len::Auto | Len::Min | Len::Max | Len::Fit | Len::Content => 0.0,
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

    /// Draw an image scaled to a rectangle with its pixels as they are, each a square of its own.
    fn blocky(&mut self, img: &Image, dx: f32, dy: f32, dw: f32, dh: f32) {
        if img.w == 0 || img.h == 0 || dw <= 0.0 || dh <= 0.0 {
            return;
        }
        let (dx, dy, dw, dh) = self.rect((dx, dy, dw, dh));
        let (xa, ya) = ((dx.round() as i32).max(self.clip.0), (dy.round() as i32).max(self.clip.1));
        let (xb, yb) = (((dx + dw).round() as i32).min(self.clip.2), ((dy + dh).round() as i32).min(self.clip.3));
        let at = |v: i32, from: f32, by: f32, n: u32| (((v as f32 + 0.5 - from) / by * n as f32).max(0.0) as usize).min(n as usize - 1);
        for y in ya..yb {
            let v = at(y, dy, dh, img.h);
            for x in xa..xb {
                let i = (v * img.w as usize + at(x, dx, dw, img.w)) * 4;
                let d = y as usize * self.w + x as usize;
                self.px[d] = blend(self.px[d], Color { r: img.rgba[i], g: img.rgba[i + 1], b: img.rgba[i + 2], a: 255 }, img.rgba[i + 3] as u32);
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

/// How far the handles of a wave of this thickness are from its middle.
fn bend(t: f32) -> f32 {
    0.5 + (3.0 * t + 0.5).round()
}

fn st_skips(st: &Style) -> bool {
    st.word(Prop::SkipInk) != "none"
}

/// Could any letter of a text reach a line? Most reach none that is under the baseline.
fn may_cross(text: &str, st: &Style, under: bool) -> bool {
    !under || st.italic || text.bytes().any(|b| b >= 0x80 || b"gjpqyQJ,;()[]{}|/\\@$_&%#~".contains(&b))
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

/// `scrollbar-color`: of the handle, and of what it runs in.
fn st_bars(st: &Style) -> Option<(Color, Color)> {
    let mut words = crate::css::tokenize(st.word(Prop::ScrollbarColor));
    words.retain(|t| !matches!(t, crate::css::Tok::Ws));
    let [a, b] = &words[..] else { return None };
    let color = |t| crate::css::parse_color(t).map(|c| c.unwrap_or(st.color));
    Some((color(a)?, color(b)?))
}

/// The colours of form controls drawn by the browser.
struct Look {
    accent: Color,
    /// What is drawn on the accent, so that it can be told from it.
    ink: Color,
    edge: Color,
    field: Color,
    rim: Color,
    track: Color,
}

impl Look {
    fn of(st: &Style) -> Look {
        let dark = st.dark();
        let accent = st.tint(Prop::AccentColor).unwrap_or(if dark { Color::rgb(153, 200, 255) } else { Color::rgb(0, 117, 255) });
        let light = 0.299 * accent.r as f32 + 0.587 * accent.g as f32 + 0.114 * accent.b as f32 > 150.0;
        let field = if dark { Color::rgb(59, 59, 59) } else { Color::WHITE };
        Look {
            accent,
            ink: if light { Color::rgb(59, 59, 59) } else { Color::WHITE },
            edge: if dark { Color::rgb(133, 133, 133) } else { Color::rgb(118, 118, 118) },
            field,
            rim: if dark { Color::rgb(133, 133, 133) } else { Color::rgb(178, 178, 178) },
            track: if dark { field } else { Color::rgb(239, 239, 239) },
        }
    }
}

pub struct Painter<'a> {
    pub canvas: &'a mut Canvas,
    pub fonts: &'a mut Fonts,
    pub images: &'a dyn Fn(&str) -> Option<std::rc::Rc<Image>>,
    /// Whether an element is the body of an HTML document, whose background goes to the canvas.
    pub is_body: &'a dyn Fn(crate::dom::NodeId) -> bool,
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
    /// Set while the box whose opacity is being applied paints itself.
    pub fading: bool,
    /// Set while a box is painted on a canvas of its own (see `group`).
    pub grouping: bool,
    /// The root element or body, once its background is painted across the whole canvas.
    pub canvas_from: Option<*const LBox>,
    /// Painting letters as a mask for `background-clip: text`.
    pub stencil: bool,
    /// What is selected, and what was found.
    pub marks: &'a crate::select::Marks,
}

/// The radii of the corners of a box, each across and down: top left, top right, bottom right, bottom left.
pub type Radii = [(f32, f32); 4];

fn grown(radii: Radii, f: impl Fn(f32) -> f32) -> Radii {
    radii.map(|(x, y)| (f(x), f(y)))
}

fn round(radii: &Radii) -> bool {
    radii.iter().any(|r| r.0 > 0.25 && r.1 > 0.25)
}

/// What is left of the radii inside a border as wide as this on each side.
fn within(radii: Radii, w: [f32; 4]) -> Radii {
    let left = |(x, y): (f32, f32), by: (f32, f32)| ((x - by.0).max(0.0), (y - by.1).max(0.0));
    [left(radii[0], (w[3], w[0])), left(radii[1], (w[1], w[0])), left(radii[2], (w[1], w[2])), left(radii[3], (w[3], w[2]))]
}

/// Coverage of the pixel centred at (x, y) by a rounded rectangle.
fn rr_cov(x: f32, y: f32, r: (f32, f32, f32, f32), radii: &Radii) -> f32 {
    let (left, top, right, bottom) = (x - r.0, y - r.1, r.2 - x, r.3 - y);
    let mut d = -left.min(top).min(right).min(bottom);
    for ((rx, ry), h, v) in [(radii[0], left, top), (radii[1], right, top), (radii[2], right, bottom), (radii[3], left, bottom)] {
        if h < rx && v < ry {
            // How far from the ellipse, near enough where it is near: exactly so for a circle.
            let (a, b) = ((rx - h) / rx, (ry - v) / ry);
            let k = a.hypot(b);
            d = d.max((k - 1.0) * k / (a / rx).hypot(b / ry).max(1e-6));
        }
    }
    (0.5 - d).clamp(0.0, 1.0)
}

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
    if b.style.clips() && b.style.overflow_x != Overflow::Visible && b.style.overflow_y != Overflow::Visible {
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
            let by = f.style.font_size * 0.3 + f.style.text_shadow.iter().map(|(s, _)| s.x.abs().max(s.y.abs()) + s.blur * 1.5).fold(0.0, f32::max);
            r = (r.0.min(f.x - by), r.1.min(f.y - by), r.2.max(f.x + f.w + by), r.3.max(f.y + f.h + by));
        }
    }
    r
}

/// The corner radii of a box in pixels, cut down so that neighbouring corners do not overlap (Backgrounds 3, 5.5).
fn radii_of(b: &LBox) -> Radii {
    let st = &b.style;
    if st.radius_down.is_none() && st.radius == [crate::style::Size::Px(0.0); 4] {
        return [(0.0, 0.0); 4];
    }
    let bb = b.border_box();
    let (w, h) = ((bb.2 - bb.0).max(0.0), (bb.3 - bb.1).max(0.0));
    let r: Radii = std::array::from_fn(|i| {
        let (x, y) = st.corner(i);
        let (x, y) = (x.or0(w).max(0.0), y.or0(h).max(0.0));
        if x == 0.0 || y == 0.0 { (0.0, 0.0) } else { (x, y) }
    });
    let sides = [(w, r[0].0 + r[1].0), (h, r[1].1 + r[2].1), (w, r[2].0 + r[3].0), (h, r[3].1 + r[0].1)];
    let fit = sides.iter().filter(|s| s.1 > s.0).map(|s| s.0 / s.1).fold(1.0, f32::min);
    grown(r, |v| v * fit)
}

const BG: u8 = 0;
const FLOATS: u8 = 1;
const INLINE: u8 = 2;

impl<'a> Painter<'a> {
    pub fn paint(&mut self, root: &LBox) {
        self.ctx(root, true);
    }

    /// Draw a picture as the box would have pictures drawn.
    fn picture(&mut self, st: &Style, img: &Image, x: f32, y: f32, w: f32, h: f32) {
        if matches!(st.word(Prop::ImageRendering), "pixelated" | "crisp-edges") && !img.shapeless {
            self.canvas.blocky(img, x, y, w, h);
        } else {
            self.canvas.image(img, x, y, w, h);
        }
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
        // Sides of one colour that see nothing of each other need no seam between them.
        let plain = |i: usize| w[i] > 0.0 && st.border_style[i] == BorderStyle::Solid;
        let joins = |i: usize, j: usize| plain(i) && plain(j) && st.bc(i) == st.bc(j);
        let uniform = (0..4).all(|i| w[i] == 0.0 || (0..4).all(|j| w[j] == 0.0 || joins(i, j)));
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
                _ => {
                    // Each has the whole of a corner it shares with one like it.
                    let mut q = quads[side];
                    let own = |p: (f32, f32), c: (f32, f32)| if side % 2 == 0 { (c.0, p.1) } else { (p.0, c.1) };
                    if base.a == 255 && joins(side, (side + 3) % 4) {
                        q[3] = own(q[3], q[0]);
                    }
                    if base.a == 255 && joins(side, (side + 1) % 4) {
                        q[2] = own(q[2], q[1]);
                    }
                    self.canvas.fill_poly(&q, color)
                }
            }
        }
    }

    /// Borders of one style that is not solid, around corners.
    fn round_borders(&mut self, st: &Style, r: Rect, radii: Radii, w: [f32; 4]) {
        let colors: [Color; 4] = std::array::from_fn(|i| st.bc(i));
        // Where the line lies that so much of the border's width is outside of.
        let inside = |part: f32| {
            let by = w.map(|v| v * part);
            ((r.0 + by[3], r.1 + by[0], r.2 - by[1], r.3 - by[2]), within(radii, by))
        };
        let carved = |inwards: bool| std::array::from_fn(|i| shade(colors[i], inwards == (i == 0 || i == 3)));
        match st.border_style[0] {
            BorderStyle::Dotted | BorderStyle::Dashed if w.iter().all(|v| *v == w[0]) && colors.iter().all(|c| *c == colors[0]) => {
                let (r, radii) = inside(0.5);
                self.canvas.dashes_around(r, &radii, w[0], st.border_style[0] == BorderStyle::Dotted, colors[0]);
            }
            BorderStyle::Double if w.iter().any(|v| *v >= 3.0) => {
                let third = w.map(|v| v / 3.0);
                self.canvas.stroke_rrect(r, radii, third, colors);
                let (r, radii) = inside(2.0 / 3.0);
                self.canvas.stroke_rrect(r, radii, third, colors);
            }
            s @ (BorderStyle::Groove | BorderStyle::Ridge) => {
                let half = w.map(|v| v / 2.0);
                self.canvas.stroke_rrect(r, radii, half, carved(s == BorderStyle::Groove));
                let (r, radii) = inside(0.5);
                self.canvas.stroke_rrect(r, radii, half, carved(s == BorderStyle::Ridge));
            }
            s @ (BorderStyle::Inset | BorderStyle::Outset) => self.canvas.stroke_rrect(r, radii, w, carved(s == BorderStyle::Inset)),
            _ => self.canvas.stroke_rrect(r, radii, w, colors),
        }
    }

    /// `port` is how far the box is scrolled, for what is scrolled along with what is in it.
    fn background(&mut self, st: &Style, border: (f32, f32, f32, f32), padding: (f32, f32, f32, f32), content: (f32, f32, f32, f32), port: Option<&crate::scroll::Port>) {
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
        let modes = match st.word(Prop::BackgroundBlend) {
            "" => Vec::new(),
            all => all.split(", ").filter_map(crate::effects::parse_blend).collect(),
        };
        if !modes.is_empty() && st.bg.images.iter().any(|i| *i != BgImage::None) {
            return self.blended(st, boxes, under, port, &modes);
        }
        self.canvas.fill_rect(under.0 + self.ox, under.1 + self.oy, under.2 + self.ox, under.3 + self.oy, st.background_color);
        for k in (0..st.bg.images.len()).rev() {
            self.bg_layer(st, k, boxes, port);
        }
    }

    /// The layers of a background each blended with those under it, and with nothing behind the box.
    fn blended(&mut self, st: &Style, boxes: [Rect; 3], under: Rect, port: Option<&crate::scroll::Port>, modes: &[Blend]) {
        let (clip, s) = (self.canvas.clip(), self.canvas.scale);
        let r = self.canvas.rect((boxes[0].0 + self.ox, boxes[0].1 + self.oy, boxes[0].2 + self.ox, boxes[0].3 + self.oy));
        let (x0, y0) = (r.0.floor().max(clip.0 as f32), r.1.floor().max(clip.1 as f32));
        let (x1, y1) = (r.2.ceil().min(clip.2 as f32), r.3.ceil().min(clip.3 as f32));
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let blank = || {
            let mut c = Canvas::transparent((x1 - x0) as usize, (y1 - y0) as usize);
            c.scale = s;
            c
        };
        let (ox, oy) = (self.ox, self.oy);
        (self.ox, self.oy) = (ox - x0 / s, oy - y0 / s);
        let mut all = blank();
        all.fill_rect(under.0 + self.ox, under.1 + self.oy, under.2 + self.ox, under.3 + self.oy, st.background_color);
        for k in (0..st.bg.images.len()).rev() {
            let mut one = blank();
            std::mem::swap(self.canvas, &mut one);
            self.bg_layer(st, k, boxes, port);
            std::mem::swap(self.canvas, &mut one);
            crate::effects::composite(&mut all, &one, (0.0, 0.0), &IDENTITY, 1.0, modes[k % modes.len()]);
        }
        (self.ox, self.oy) = (ox, oy);
        crate::effects::composite(self.canvas, &all, (x0, y0), &IDENTITY, 1.0, Blend::Normal);
    }

    /// One picture of a background, over and over if need be.
    fn bg_layer(&mut self, st: &Style, k: usize, boxes: [Rect; 3], port: Option<&crate::scroll::Port>) {
        let image = &st.bg.images[k];
            // Where the layer shows, and the area its image is sized and placed against.
            let mut area = boxes[(st.bg.clips[k % st.bg.clips.len()] as usize).min(2)];
            let mut place = boxes[(st.bg.origins[k % st.bg.origins.len()] as usize).min(2)];
            match (st.bg.attach[k % st.bg.attach.len()], port) {
                (1, _) => place = (-self.ox, -self.oy, self.canvas.size().0 - self.ox, self.canvas.size().1 - self.oy),
                // It lies on what is scrolled, and is as large as that.
                (2, Some(p)) => {
                    let (own, inside) = ((boxes[1].2 - boxes[1].0, boxes[1].3 - boxes[1].1), boxes[1]);
                    place = (place.0 - p.at.0, place.1 - p.at.1, place.2 - p.at.0 + p.size.0 - own.0, place.3 - p.at.1 + p.size.1 - own.1);
                    area = (area.0.max(inside.0), area.1.max(inside.1), area.2.min(inside.2), area.3.min(inside.3));
                }
                _ => {}
            }
            let (pw, ph) = (place.2 - place.0, place.3 - place.1);
            // Never paint outside the visible canvas.
            area = (area.0.max(-self.ox), area.1.max(-self.oy), area.2.min(self.canvas.size().0 - self.ox), area.3.min(self.canvas.size().1 - self.oy));
            // An image has a size of its own even where the area it is placed against has none.
            if area.2 <= area.0 || area.3 <= area.1 {
                return;
            }
            let img = match image {
                BgImage::None => return,
                BgImage::Url(u) => match (self.images)(u) {
                    Some(img) => Some(img),
                    None => return,
                },
                BgImage::Gradient(_) => None,
            };
            let natural = img.as_ref().map_or((pw, ph), |i| i.natural());
            if natural.0 <= 0.0 || natural.1 <= 0.0 {
                return;
            }
            let ratio = natural.0 / natural.1;
            let size = st.bg.sizes[k % st.bg.sizes.len()];
            let (mut iw, mut ih) = match size {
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
                return;
            }
            let (rx, ry) = st.bg.repeats[k % st.bg.repeats.len()];
            // A whole number of them, made larger or smaller for it; a length left open goes along (Backgrounds 3, 3.4).
            let whole = |all: f32, one: f32| all / (all / one).round().max(1.0);
            let open = |size: BgSize<crate::style::Size>| if let BgSize::Len(w, h) = size { (w.is_auto(), h.is_auto()) } else { (false, false) };
            let (was_w, was_h) = (iw, ih);
            if rx == Tile::Round && pw > 0.0 {
                iw = whole(pw, iw);
                if open(size).1 && ry != Tile::Round && img.is_some() {
                    ih = was_h * iw / was_w;
                }
            }
            if ry == Tile::Round && ph > 0.0 {
                ih = whole(ph, ih);
                if open(size).0 && rx != Tile::Round && img.is_some() {
                    iw = was_w * ih / was_h;
                }
            }
            let (px, py) = st.bg.positions[k % st.bg.positions.len()];
            // Along one direction: where one of them is, and how far it is from that to the next, if there is one.
            let along = |tile: Tile, from: f32, room: f32, one: f32, at: crate::style::Size| match tile {
                Tile::No => (from + at.or0(room - one), None),
                Tile::Space => match (room / one + 0.001).floor() {
                    n if n >= 2.0 => (from, Some(one + (room - n * one) / (n - 1.0))),
                    _ => (from + at.or0(room - one), None),
                },
                _ => (from + at.or0(room - one), Some(one)),
            };
            let ((bx, step_x), (by, step_y)) = (along(rx, place.0, pw, iw, px), along(ry, place.1, ph, ih, py));
            let old = self.canvas.set_clip(area.0 + self.ox, area.1 + self.oy, area.2 + self.ox, area.3 + self.oy);
            let first = |at: f32, step: Option<f32>, from: f32| step.map_or(at, |s| at - ((at - from) / s).ceil() * s);
            let mut y = first(by, step_y, area.1);
            while y < area.3 {
                let mut x = first(bx, step_x, area.0);
                while x < area.2 {
                    match (&img, image) {
                        (Some(img), _) => self.picture(st, &img.shown(self.now), x + self.ox, y + self.oy, iw, ih),
                        (None, BgImage::Gradient(g)) => self.canvas.fill_gradient((x + self.ox, y + self.oy, x + self.ox + iw, y + self.oy + ih), g),
                        _ => {}
                    }
                    let Some(s) = step_x else { break };
                    x += s;
                }
                let Some(s) = step_y else { break };
                y += s;
            }
            self.canvas.restore_clip(old);
    }

    /// Background, borders and replaced content of one box.
    fn decor(&mut self, b: &LBox) {
        let st = &b.style;
        let bb = b.frame();
        if !self.visible(bb.1, bb.3) || st.visibility != Visibility::Visible {
            return;
        }
        let radii = radii_of(b);
        let rounded = round(&radii);
        let on_canvas = (bb.0 + self.ox, bb.1 + self.oy, bb.2 + self.ox, bb.3 + self.oy);
        // The root wrapper and the canvas-propagated background are painted separately.
        if b.node == Some(usize::MAX) {
            let shows = |b: &&LBox| b.style.background_color.a > 0 || !b.style.bg.images.is_empty();
            let html = b.children.first();
            let from = html.filter(shows).or_else(|| html.and_then(|h| h.children.iter().find(|c| c.node.is_some_and(self.is_body))).filter(shows));
            self.canvas_from = from.map(|b| b as *const LBox);
            if let (Some(from), Some(html)) = (from.filter(|f| !f.style.bg.images.is_empty() && f.style.bg.clips[0] != 3), html) {
                let (w, h) = self.canvas.size();
                // Its colour is there already.
                let mut st = (*from.style).clone();
                st.background_color.a = 0;
                let place = html.border_box();
                self.background(&st, (-self.ox, -self.oy, w - self.ox, h - self.oy), place, place, None);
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
                self.background(st, bb, padding, content, b.port.as_ref());
            }
            if let Some(saved) = &saved {
                self.canvas.round_corners(saved, on_canvas, radii);
            }
            self.inset_shadows(b);
            let solid = (0..4).all(|i| b.b[i] == 0.0 || matches!(st.border_style[i], BorderStyle::Solid | BorderStyle::None | BorderStyle::Hidden));
            if rounded && solid {
                let widths: [f32; 4] = std::array::from_fn(|i| if matches!(st.border_style[i], BorderStyle::Solid) { b.b[i] } else { 0.0 });
                if widths.iter().any(|w| *w > 0.0) {
                    let first = (0..4).find(|&i| widths[i] > 0.0).unwrap();
                    self.canvas.stroke_rrect(on_canvas, radii, widths, std::array::from_fn(|i| st.bc(if widths[i] > 0.0 { i } else { first })));
                }
            } else if rounded && (1..4).all(|i| st.border_style[i] == st.border_style[0]) {
                self.round_borders(st, on_canvas, radii, b.b);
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
            self.canvas.stroke_rrect(r, grown(radii, |v| if v > 0.0 { (v + by).max(0.0) } else { 0.0 }), [ow; 4], [oc.unwrap_or(st.color); 4]);
        }
        if let Some(f) = &b.field {
            let old = self.canvas.set_clip(on_canvas.0 + b.b[3], on_canvas.1 + b.b[0], on_canvas.2 - b.b[1], on_canvas.3 - b.b[2]);
            for r in &f.selected {
                self.canvas.fill_rect(r.0 + self.ox, r.1 + self.oy, r.2 + self.ox, r.3 + self.oy, Color::rgb(173, 206, 250));
            }
            if f.selected.is_empty() && !f.bare {
                let x = self.canvas.snap(f.caret.0 + self.ox);
                crate::caret::draw(self.canvas, (x, f.caret.1 + self.oy, x + 1.0, f.caret.1 + f.caret.2 + self.oy), st.tint(Prop::CaretColor).unwrap_or(st.color));
            }
            crate::ime::mark(self.canvas, f, (self.ox, self.oy), st.color);
            self.canvas.restore_clip(old);
        }
        self.edit_caret(b as *const LBox as *const (), st);
        // Content is cut to the inner edge of a rounded border.
        let inside = (on_canvas.0 + b.b[3], on_canvas.1 + b.b[0], on_canvas.2 - b.b[1], on_canvas.3 - b.b[2]);
        let inner = within(radii, b.b);
        let look = Look::of(st);
        match &b.kind {
            Kind::Replaced(Replaced::Image(Some(_)) | Replaced::Canvas(..)) => {
                let drawn;
                let img = match &b.kind {
                    Kind::Replaced(Replaced::Image(Some(i))) => i,
                    // A canvas of the PDF viewer has its page drawn at the size it has on the screen.
                    Kind::Replaced(Replaced::Canvas(n, ..)) => match crate::pdf::view::picture(*n, b.w, b.h, self.canvas.scale, self.fonts).or_else(|| crate::canvas::image(*n as u64)) {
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
                let (x, y) = match st.said(Prop::ObjectPosition) {
                    Some(crate::rare::R::Pair(x, y)) => (b.x + self.ox + x.or0(bw - dw), b.y + self.oy + y.or0(bh - dh)),
                    _ => (b.x + self.ox + (bw - dw) / 2.0, b.y + self.oy + (bh - dh) / 2.0),
                };
                let content = (b.x + self.ox, b.y + self.oy, b.x + self.ox + bw, b.y + self.oy + bh);
                let saved = if rounded { Some(self.canvas.save_corners(inside, inner)) } else { None };
                let old = self.canvas.set_clip(content.0, content.1, content.2, content.3);
                self.picture(st, &img.shown(self.now), x, y, dw, dh);
                self.canvas.restore_clip(old);
                if let Some(saved) = &saved {
                    self.canvas.round_corners(saved, inside, inner);
                }
                if self.marks.things.contains(&(b as *const LBox)) {
                    let back = st.selection.as_ref().and_then(|s| s.background).unwrap_or(Color { r: 0, g: 110, b: 230, a: 80 });
                    self.canvas.fill_rect(content.0, content.1, content.2, content.3, Color { a: back.a.min(128), ..back });
                }
            }
            Kind::Replaced(Replaced::Empty) => {
                let Some(f) = b.node.and_then(|n| self.frames.get(&n)) else {
                    // A frame of another origin shows the picture that its own page last painted.
                    if let Some(img) = b.node.and_then(crate::apart::picture) {
                        let saved = if rounded { Some(self.canvas.save_corners(inside, inner)) } else { None };
                        let (x, y) = (b.x + self.ox, b.y + self.oy);
                        let old = self.canvas.set_clip(x, y, x + b.w, y + b.h);
                        // Its own room, not stretched to another: a picture painted for the room it had a moment ago.
                        let s = self.canvas.scale;
                        self.canvas.image(&img, x, y, img.w as f32 / s, img.h as f32 / s);
                        if let Some(caret) = b.node.and_then(crate::apart::caret) {
                            crate::caret::inside(self.canvas, x, y, &caret);
                        }
                        if let Some(r) = b.node.and_then(crate::apart::typing_at) {
                            crate::ime::inside(self.canvas, x, y, r);
                        }
                        self.canvas.restore_clip(old);
                        if let Some(saved) = &saved {
                            self.canvas.round_corners(saved, inside, inner);
                        }
                    }
                    return;
                };
                let saved = if rounded { Some(self.canvas.save_corners(inside, inner)) } else { None };
                let (x, y) = (b.x + self.ox, b.y + self.oy);
                let old = self.canvas.set_clip(x, y, x + b.w, y + b.h);
                self.canvas.fill_rect(x, y, x + b.w, y + b.h, f.bg);
                // A document of its own, scrolled on its own.
                let from = self.canvas_from;
                let outer = (self.ox, self.oy, self.scroll, self.in_fixed, self.clipping, self.fading, self.grouping);
                (self.ox, self.oy, self.scroll) = (x, y - f.scroll, f.scroll);
                (self.in_fixed, self.clipping, self.fading, self.grouping) = (false, false, false, false);
                self.paint(&f.root);
                self.canvas_from = from;
                (self.ox, self.oy, self.scroll, self.in_fixed, self.clipping, self.fading, self.grouping) = outer;
                if let Some((_, r)) = f.bar() {
                    self.canvas.fill_rect(x + r.0 + 2.0, y + r.1 + 2.0, x + r.2 - 2.0, y + r.3 - 2.0, Color { r: 128, g: 128, b: 128, a: 150 });
                }
                self.canvas.restore_clip(old);
                if let Some(saved) = &saved {
                    self.canvas.round_corners(saved, inside, inner);
                }
            }
            Kind::Replaced(Replaced::Checkbox(on)) => {
                // A square in the middle of its box, which may have been stretched.
                let side = b.w.min(b.h);
                let (x, y) = (b.x + self.ox + (b.w - side) / 2.0, b.y + self.oy + (b.h - side) / 2.0);
                self.canvas.fill_rect(x, y, x + side, y + side, if *on { look.accent } else { look.edge });
                self.canvas.fill_rect(x + 1.0, y + 1.0, x + side - 1.0, y + side - 1.0, if *on { look.accent } else { look.field });
                if *on {
                    let tick = |points: [(f32, f32); 4]| points.map(|(dx, dy)| (x + dx * side / 13.0, y + dy * side / 13.0));
                    self.canvas.fill_poly(&tick([(3.0, 6.5), (5.5, 9.0), (5.5, 11.0), (2.0, 7.5)]), look.ink);
                    self.canvas.fill_poly(&tick([(5.5, 9.0), (10.0, 3.0), (11.0, 4.0), (5.5, 11.0)]), look.ink);
                }
            }
            Kind::Replaced(Replaced::Radio(on)) => {
                // Its box is on whole pixels, as a square one's is, so that all are equally round.
                let (x, y) = (self.canvas.snap(b.x + self.ox), self.canvas.snap(b.y + self.oy));
                let (cx, cy, r) = (x + b.w / 2.0, y + b.h / 2.0, b.w.min(b.h) / 2.0);
                self.canvas.fill_circle(cx, cy, r, if *on { look.accent } else { look.edge });
                self.canvas.fill_circle(cx, cy, r - 1.0, look.field);
                if *on {
                    self.canvas.fill_circle(cx, cy, r - 3.0, look.accent);
                }
            }
            Kind::Replaced(Replaced::Range(at, marks)) => {
                let (x, y) = (b.x + self.ox, b.y + self.oy + b.h / 2.0);
                let r = (b.h / 2.0).min(8.0);
                let room = (b.w - 2.0 * r).max(0.0);
                let thumb = x + r + room * at;
                for m in marks {
                    let x = self.canvas.snap(x + r + room * m);
                    self.canvas.fill_rect(x, y + r - 1.0, x + 1.0, y + r + 4.0, look.edge);
                }
                for (from, to, c, half) in [(x, x + b.w, look.rim, 3.0), (x + 0.5, x + b.w - 0.5, look.track, 2.5), (x, thumb, look.accent, 3.0)] {
                    self.canvas.fill_circle(from + half, y, half, c);
                    self.canvas.fill_circle((to - half).max(from + half), y, half, c);
                    self.canvas.fill_rect(from + half, y - half, (to - half).max(from + half), y + half, c);
                }
                self.canvas.fill_circle(thumb, y, r, look.accent);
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
        if let Some(o) = b.opener {
            let (x, y) = (b.x + b.w + self.ox - crate::layout::OPENER / 2.0, b.y + self.oy + b.h / 2.0);
            if o.ring {
                self.canvas.stroke_rrect((x - 9.0, y - 9.0, x + 9.0, y + 9.0), [(3.0, 3.0); 4], [1.5; 4], [Color::rgb(26, 115, 232); 4]);
            }
            crate::pickers::paint_opener(self.canvas, o.calendar, x, y, st.color);
        }
        if let Some(m) = &b.marker {
            if let Some(baseline) = first_baseline(b) {
                let ms = b.marker_style.as_deref().unwrap_or(st);
                let font = self.fonts.resolve_as(&ms.font_family, ms.font_weight, ms.italic, &ms.look, false, ms.font_size);
                let w = self.fonts.measure(font, ms.font_size, m);
                // A string stands right against the text.
                let gap = if st.word(Prop::ListMark).starts_with('"') { 0.0 } else { st.font_size * 0.4 };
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
    fn backdrop(&mut self, r: (f32, f32, f32, f32), radii: Radii, list: &[Filter<f32>]) {
        let ((xa, ya, xb, yb), mut px) = self.canvas.snapshot(r);
        if px.is_empty() {
            return;
        }
        let w = (xb - xa) as usize;
        crate::effects::filter(&mut px, w, (yb - ya) as usize, &scaled(list, self.canvas.scale));
        let (r, radii) = (self.canvas.rect(r), grown(radii, |v| v * self.canvas.scale));
        for y in ya..yb {
            for x in xa..xb {
                let cov = rr_cov(x as f32 + 0.5, y as f32 + 0.5, r, &radii);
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
        self.background(&b.style, bb, b.padding_box(), content, b.port.as_ref());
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
        clip_box(b).map(|r| self.cut_to(r))
    }

    fn cut_to(&mut self, r: (f32, f32, f32, f32)) -> (i32, i32, i32, i32) {
        self.canvas.set_clip(r.0 + self.ox, r.1 + self.oy, r.2 + self.ox, r.3 + self.oy)
    }

    /// Paint a layer that is in the box `b`, where `cut` is what the boxes between leave of it.
    fn layer_in(&mut self, b: &LBox, p: &LBox, cut: Option<(f32, f32, f32, f32)>) {
        let old = self.canvas.clip();
        if cuts(b, p) {
            self.clip_for(b);
        }
        if let Some(r) = cut {
            self.cut_to(r);
        }
        self.ctx(p, true);
        self.canvas.restore_clip(old);
    }

    /// The bars of a box that can be scrolled, over what is in it.
    fn bars(&mut self, b: &LBox) {
        for (whole, r) in crate::scroll::bars(b).into_iter().flatten() {
            let by = if b.style.thin_bars { 3.5 } else { 2.0 };
            let (x0, y0, x1, y1) = (r.0 + self.ox + by, r.1 + self.oy + by, r.2 + self.ox - by, r.3 + self.oy - by);
            // What the page wants of the handle and of what it runs in.
            let said = st_bars(&b.style);
            if let Some((_, track)) = said {
                self.canvas.fill_rect(whole.0 + self.ox, whole.1 + self.oy, whole.2 + self.ox, whole.3 + self.oy, track);
            }
            self.canvas.fill_rect(x0, y0, x1, y1, said.map_or(Color { r: 128, g: 128, b: 128, a: 150 }, |s| s.0));
        }
        // The corner that the box is made larger and smaller by.
        if let Some(r) = crate::scroll::grip(b) {
            let (x, y) = (r.2 + self.ox - 2.0, r.3 + self.oy - 2.0);
            for d in [5.0, 10.0] {
                self.canvas.fill_poly(&[(x - d - 1.0, y), (x - d, y), (x, y - d), (x, y - d - 1.0)], Color { r: 128, g: 128, b: 128, a: 200 });
            }
        }
    }


    /// A piece of text with the lines under, over and through it, in its own colours or all in one.
    fn letters(&mut self, f: &Frag, text: &str, font: usize, one: Option<Color>) {
        let st = &f.style;
        let ascent = (self.fonts.face(font).ascent * st.font_size).round();
        let baseline = f.y + ascent;
        let fill = st.tint(Prop::TextFillColor).unwrap_or(st.color);
        let color = one.unwrap_or(if self.stencil { Color::BLACK } else { fill });
        // The line has the colour of the box that asked for it, not of the text it is under.
        let lines = st.decos.as_deref().map_or(&[][..], |d| d);
        for d in lines {
            self.line(f, text, font, d, 3, ascent, one);
        }
        if text != "\t" {
            self.canvas.write(self.fonts, font, st.font_size, (f.x + self.ox, baseline + self.oy), text, color, st.letter_spacing, one.is_some() || self.stencil);
            if let Some(crate::rare::R::Len(w)) = st.said(Prop::TextStrokeWidth) {
                let c = one.unwrap_or(st.tint(Prop::TextStrokeColor).unwrap_or(st.color));
                self.outline(f, text, font, baseline, w.or0(0.0), c);
            }
        }
        for d in lines {
            self.line(f, text, font, d, 4, ascent, one);
        }
    }

    /// Lines along a piece of text: of those that one box asks for, the ones in `which`.
    #[allow(clippy::too_many_arguments)]
    fn line(&mut self, f: &Frag, text: &str, font: usize, d: &Deco, which: u8, ascent: f32, one: Option<Color>) {
        let bits = d.lines & which;
        if bits == 0 || f.w <= 0.0 {
            return;
        }
        let s = self.canvas.scale;
        // In whole pixels of the screen: a thickness left to the browser is rounded down.
        // Where the line goes is reckoned from what it was before that.
        let thick = if d.auto { d.thick * s } else { (d.thick * s).round() }.max(1.0);
        let t = thick.floor() / s;
        let clear = thick.min(13.0) / s;
        let color = one.unwrap_or(if self.stencil { Color::BLACK } else { d.color });
        let (x0, x1) = (f.x + self.ox, f.x + f.w + self.ox);
        let (top, baseline) = (f.y + self.oy, f.y + ascent + self.oy);
        // Where each begins, and which way from there the second of two lines lies, or a wave.
        let gap = match d.offset {
            Some(by) => by,
            None => (thick / 2.0).ceil() / s,
        };
        let under = if d.under { top + f.h + d.offset.unwrap_or(0.0) } else { baseline + gap };
        for (bit, y, way) in [(1, under, 1.0), (2, top - t, -1.0), (4, top + ascent * 2.0 / 3.0 - thick / s / 2.0, 0.0)] {
            if bits & bit == 0 {
                continue;
            }
            let (at, y) = (y - baseline, self.canvas.snap(y));
            let wave = d.style == Stroke::Wavy;
            let high = match d.style {
                Stroke::Double => (y.min(y + way * (t + 1.0)) - if way == 0.0 { (t + 1.0) / 2.0 } else { 0.0 }, 2.0 * t + 1.0),
                Stroke::Wavy => (y + t / 2.0 + way * (t + 1.0) - t / 2.0 - 0.29 * bend(t) - 1.0, t + 0.58 * bend(t) + 2.0),
                _ => (y, t),
            };
            // Ink in its way parts a line under or over text (Text Decoration 4, 2.8).
            let skip = bit != 4 && st_skips(&f.style) && !text.chars().any(|c| ('\u{2E80}'..'\u{D7FF}').contains(&c)) && may_cross(text, &f.style, bit == 1 && high.0 > baseline);
            let holes = if skip {
                // Half a pixel at each side of the line does not count.
                let from = at + high.0 - y + 0.5 / s;
                let tall = if d.style == Stroke::Solid { thick / s } else { high.1 };
                self.fonts.dips(font, f.style.font_size, f.style.letter_spacing, text, (from, from + (tall - 1.0 / s).max(0.0)))
            } else {
                Vec::new()
            };
            let old = self.canvas.clip();
            let mut from = x0;
            for (a, z) in holes.into_iter().map(|(a, z)| (x0 + a - clear, x0 + z + clear)).chain([(x1, x1)]) {
                if a > from {
                    if d.style != Stroke::Solid && (from > x0 || a < x1) {
                        self.canvas.set_clip(from, high.0 - 1.0, a, high.0 + high.1 + 1.0);
                    }
                    match d.style {
                        Stroke::Solid => self.canvas.fill_rect(from, y, a.min(x1), y + t, color),
                        Stroke::Double => {
                            self.canvas.fill_rect(x0, high.0, x1, high.0 + t, color);
                            self.canvas.fill_rect(x0, high.0 + t + 1.0, x1, high.0 + 2.0 * t + 1.0, color);
                        }
                        Stroke::Dotted | Stroke::Dashed => self.canvas.dashes(x0, x1, y, t, d.style == Stroke::Dotted, color),
                        _ => {}
                    }
                    if wave {
                        self.canvas.wave(x0, x1, y + t / 2.0 + way * (t + 1.0), t, color);
                    }
                    self.canvas.restore_clip(old);
                }
                from = from.max(z);
            }
        }
    }

    /// The edges of letters drawn with a pen, whose middle goes along them.
    fn outline(&mut self, f: &Frag, text: &str, font: usize, baseline: f32, wide: f32, c: Color) {
        let s = self.canvas.scale;
        let (half, clip, st) = (wide * s / 2.0, self.canvas.clip(), &f.style);
        let out = st.font_size * 0.3 * s + half + 1.0;
        let x0 = ((f.x + self.ox) * s - out).floor().max(clip.0 as f32 - out.ceil());
        let y0 = ((f.y + self.oy) * s - out).floor().max(clip.1 as f32 - out.ceil());
        let x1 = ((f.x + f.w + self.ox) * s + out).ceil().min(clip.2 as f32 + out.ceil());
        let y1 = ((f.y + f.h + self.oy) * s + out).ceil().min(clip.3 as f32 + out.ceil());
        if wide <= 0.0 || x1 <= x0 || y1 <= y0 {
            return;
        }
        // A thin line needs a closer look than one pixel at a time.
        let q = if half < 2.5 { 4 } else if half < 6.0 { 2 } else { 1 };
        let half = half * q as f32;
        let mut mask = Canvas::transparent((x1 - x0) as usize * q, (y1 - y0) as usize * q);
        mask.scale = s * q as f32;
        mask.write(self.fonts, font, st.font_size, (f.x + self.ox - x0 / s, baseline + self.oy - y0 / s), text, Color::BLACK, st.letter_spacing, true);
        let (w, h) = (mask.w as i32, mask.h as i32);
        let reach = (half + 0.5).ceil() as i32;
        // How much of each place the pen leaves dark, by how far it is from it.
        let pen: Vec<(i32, i32, f32)> = (-reach..=reach).flat_map(|y| (-reach..=reach).map(move |x| (x, y))).map(|(x, y)| (x, y, (half + 0.5 - (x as f32).hypot(y as f32)).clamp(0.0, 1.0))).filter(|p| p.2 > 0.0).collect();
        let at = |x: i32, y: i32| if x < 0 || y < 0 || x >= w || y >= h { 0.0 } else { (mask.px[(y * w + x) as usize] >> 24) as f32 / 255.0 };
        let inked = |x: i32, y: i32| {
            let here = at(x, y);
            let (mut most, mut least) = (here, here);
            for &(dx, dy, k) in &pen {
                let v = at(x + dx, y + dy);
                most = most.max(v * k);
                least = least.min(1.0 - (1.0 - v) * k);
            }
            most - least
        };
        let q = q as i32;
        for y in 0..h / q {
            for x in 0..w / q {
                let (px, py) = (x + x0 as i32, y + y0 as i32);
                if px < clip.0 || px >= clip.2 || py < clip.1 || py >= clip.3 {
                    continue;
                }
                let sum: f32 = (0..q * q).map(|i| inked(x * q + i % q, y * q + i / q)).sum();
                let a = (sum / (q * q) as f32 * c.a as f32 + 0.5) as u32;
                if a > 0 {
                    let p = &mut self.canvas.px[py as usize * self.canvas.w + px as usize];
                    *p = blend(*p, c, a);
                }
            }
        }
    }

    /// The caret in what is edited, if it stands at this piece of the layout.
    fn edit_caret(&mut self, at: *const (), st: &Style) {
        let Some(((x, top, bottom), _)) = self.marks.caret.filter(|c| c.1.0 == at && !self.stencil) else { return };
        let x = self.canvas.snap(x + self.ox);
        crate::caret::draw(self.canvas, (x, top + self.oy, x + 1.0, bottom + self.oy), st.tint(Prop::CaretColor).unwrap_or(st.color));
        crate::ime::at(self.canvas, (x, top + self.oy, x + 1.0, bottom + self.oy));
    }

    /// A piece of text of which something is selected or was found: that has a colour of its own behind
    /// it, and for selected text the page may say more of how it looks (`::selection`).
    fn marked(&mut self, f: &Frag, text: &str, font: usize, marks: &[crate::select::Mark]) {
        use crate::select::How;
        let st = &f.style;
        // Left to right, the stretches whose letters look otherwise, each with its style.
        let mut parts: Vec<(f32, f32, Option<std::rc::Rc<Style>>)> = vec![(f32::MIN, f32::MAX, None)];
        for m in marks.iter().filter(|m| !m.how.line()) {
            let (x0, x1) = crate::select::extent(f, m, self.fonts);
            let said = st.selection.as_deref().filter(|_| m.how == How::Selected);
            let back = match (m.how, said) {
                (How::Found, _) => Color::rgb(255, 255, 0),
                (How::InHand, _) => Color::rgb(255, 150, 50),
                (_, Some(s)) if s.background.is_some() || s.color.is_some() => s.background.unwrap_or(Color { r: 0, g: 0, b: 0, a: 0 }),
                _ => Color { r: 0, g: 110, b: 230, a: 80 },
            };
            self.canvas.fill_rect(x0 + self.ox, f.y + self.oy, x1 + self.ox, f.y + f.h + self.oy, back);
            let mut own = (**st).clone();
            if m.how != How::Selected {
                (own.color, own.text_shadow) = (Color::BLACK, Default::default());
            } else if let Some(s) = said {
                own.color = s.color.unwrap_or(own.color);
                // Shadows that the page asks for nowhere but on the selection, or that go with other colours.
                own.text_shadow = s.shadow.clone().unwrap_or_default();
                if let Some((lines, colour)) = s.decoration {
                    let mut all = own.decos.as_deref().cloned().unwrap_or_default();
                    all.iter_mut().for_each(|d| d.color = colour.unwrap_or(d.color));
                    all.push(Deco { lines, color: colour.unwrap_or(own.color), style: Stroke::Solid, thick: own.font_size / 10.0, auto: true, offset: None, under: false });
                    own.decos = Some(std::rc::Rc::new(all));
                } else if let (Some(c), Some(decos)) = (s.color, &mut own.decos) {
                    std::rc::Rc::make_mut(decos).iter_mut().for_each(|d| d.color = c);
                }
            } else {
                continue;
            }
            // What was found goes over what is selected.
            let own = std::rc::Rc::new(own);
            let mut next = Vec::with_capacity(parts.len() + 2);
            for (a, z, look) in parts {
                if z <= x0 || a >= x1 {
                    next.push((a, z, look));
                    continue;
                }
                if a < x0 {
                    next.push((a, x0, look.clone()));
                }
                next.push((a.max(x0), z.min(x1), Some(own.clone())));
                if z > x1 {
                    next.push((x1, z, look));
                }
            }
            parts = next;
        }
        let (wide, old) = (self.canvas.size().0, self.canvas.clip());
        let many = parts.len() > 1;
        for (a, z, look) in parts {
            if many {
                let z = if z == f32::MAX { wide } else { z + self.ox };
                self.canvas.set_clip(if a == f32::MIN { 0.0 } else { a + self.ox }, 0.0, z, self.canvas.size().1);
            }
            let piece = look.map(|style| {
                let mut piece = f.clone();
                piece.style = style;
                piece
            });
            let f = piece.as_ref().unwrap_or(f);
            for (s, own) in f.style.text_shadow.iter().rev() {
                self.text_shadow(f, text, font, s, if *own { f.style.color } else { s.color });
            }
            self.letters(f, text, font, None);
            self.canvas.restore_clip(old);
        }
        let under = f.y + self.oy + (self.fonts.face(font).ascent * f.style.font_size).round();
        for m in marks.iter().filter(|m| m.how == How::Misspelt) {
            let (x0, x1) = crate::select::extent(f, m, self.fonts);
            self.canvas.wave(x0 + self.ox, x1 + self.ox, under + 2.5, 1.0, Color::rgb(225, 25, 25));
        }
        for m in marks.iter().filter(|m| matches!(m.how, How::Composed | How::Converted)) {
            let (x0, x1) = crate::select::extent(f, m, self.fonts);
            crate::ime::under(self.canvas, (x0 + self.ox, f.y + self.oy, x1 + self.ox, f.y + f.h + self.oy), m.how == How::Converted, st.color);
        }
    }

    /// One shadow of a piece of text (CSS Text Decoration 3, 4).
    fn text_shadow(&mut self, f: &Frag, text: &str, font: usize, sh: &crate::style::ShadowC, color: Color) {
        if color.a == 0 {
            return;
        }
        let (ox, oy) = (self.ox, self.oy);
        (self.ox, self.oy) = (ox + sh.x, oy + sh.y);
        let s = self.canvas.scale;
        if sh.blur * s < 1.0 {
            self.letters(f, text, font, Some(color));
        } else {
            // Drawn apart, blurred, and laid over: as much of it as can reach what is seen.
            let clip = self.canvas.clip();
            let (reach, out) = (sh.blur * 1.5 * s + 1.0, f.style.font_size * 0.5 * s);
            let x0 = ((f.x + self.ox) * s - out - reach).max(clip.0 as f32 - reach).floor();
            let y0 = ((f.y + self.oy) * s - out - reach).max(clip.1 as f32 - reach).floor();
            let x1 = ((f.x + f.w + self.ox) * s + out + reach).min(clip.2 as f32 + reach).ceil();
            let y1 = ((f.y + f.h + self.oy) * s + out + reach).min(clip.3 as f32 + reach).ceil();
            if x1 > x0 && y1 > y0 {
                let mut pic = Canvas::transparent((x1 - x0) as usize, (y1 - y0) as usize);
                pic.scale = s;
                (self.ox, self.oy) = (self.ox - x0 / s, self.oy - y0 / s);
                std::mem::swap(self.canvas, &mut pic);
                self.letters(f, text, font, Some(color));
                std::mem::swap(self.canvas, &mut pic);
                // The blur radius is twice the standard deviation.
                let (w, h) = (pic.w, pic.h);
                crate::effects::blur(&mut pic.px, w, h, sh.blur * s / 2.0);
                crate::effects::composite(self.canvas, &pic, (x0, y0), &IDENTITY, 1.0, Blend::Normal);
            }
        }
        (self.ox, self.oy) = (ox, oy);
    }

    /// The shadows a box casts outside itself.
    fn shadows(&mut self, b: &LBox) {
        let st = &b.style;
        let bb = b.frame();
        let radii = radii_of(b);
        let on_canvas = (bb.0 + self.ox, bb.1 + self.oy, bb.2 + self.ox, bb.3 + self.oy);
        if !st.box_shadow.iter().any(|s| !s.inset && s.color.a > 0) {
            return;
        }
        // A shadow lies outside the box only: what a see-through box would show of its own is put back as it was.
        let under = (!(st.background_color.a > 200 || st.bg.has_gradient())).then(|| self.canvas.save_rect(on_canvas));
        {
            for sh in st.box_shadow.iter().rev().filter(|s| !s.inset && s.color.a > 0) {
                let grow = |r: (f32, f32, f32, f32), by: f32| (r.0 - by, r.1 - by, r.2 + by, r.3 + by);
                let base = grow((on_canvas.0 + sh.x, on_canvas.1 + sh.y, on_canvas.2 + sh.x, on_canvas.3 + sh.y), sh.spread);
                if sh.blur < 1.0 {
                    self.canvas.fill_rrect(base, grown(radii, |r| if r > 0.0 { (r + sh.spread).max(0.0) } else { 0.0 }), sh.color);
                    continue;
                }
                // A blur is built from layers that step outwards and fade.
                let steps = (sh.blur / 1.5).clamp(3.0, 12.0) as usize;
                let alpha = (sh.color.a as f32 / steps as f32 * 1.15).clamp(1.0, 255.0) as u8;
                for k in 0..steps {
                    let by = sh.blur / 2.0 - sh.blur * k as f32 / (steps - 1) as f32;
                    let r = grow(base, by);
                    if r.2 > r.0 && r.3 > r.1 {
                        self.canvas.fill_rrect(r, grown(radii, |v| (v + sh.spread + by).max(0.0)), Color { a: alpha, ..sh.color });
                    }
                }
            }
        }
        if let Some(under) = &under {
            self.canvas.restore_rect(under);
        }
    }

    /// The shadows a box casts inside itself: over its background, within the padding edge.
    fn inset_shadows(&mut self, b: &LBox) {
        let st = &b.style;
        if !st.box_shadow.iter().any(|s| s.inset && s.color.a > 0) {
            return;
        }
        let pb = b.padding_box();
        let r = (pb.0 + self.ox, pb.1 + self.oy, pb.2 + self.ox, pb.3 + self.oy);
        let radii = within(radii_of(b), b.b);
        for sh in st.box_shadow.iter().rev().filter(|s| s.inset && s.color.a > 0) {
            // The shadow is what an opening, moved by the offset and narrowed by the spread, leaves covered.
            let widths = [sh.spread + sh.y, sh.spread - sh.x, sh.spread - sh.y, sh.spread + sh.x];
            if sh.blur < 1.0 {
                self.canvas.stroke_rrect(r, radii, widths.map(|w| w.max(0.0)), [sh.color; 4]);
                continue;
            }
            let steps = (sh.blur / 1.5).clamp(3.0, 12.0) as usize;
            let alpha = (sh.color.a as f32 / steps as f32 * 1.15).clamp(1.0, 255.0) as u8;
            for k in 0..steps {
                let by = sh.blur / 2.0 - sh.blur * k as f32 / (steps - 1) as f32;
                let w = widths.map(|w| (w + by).max(0.0));
                if w.iter().any(|w| *w > 0.0) {
                    self.canvas.stroke_rrect(r, radii, w, [Color { a: alpha, ..sh.color }; 4]);
                }
            }
        }
    }

    /// Paint a box and its descendants as one layer. `real` is true for
    /// positioned boxes and the root, which also own positioned descendants.
    fn ctx(&mut self, b: &LBox, real: bool) {
        // Fixed boxes are moved first, then transformed in place.
        if b.style.position == Position::Fixed && !self.in_fixed {
            self.in_fixed = true;
            self.oy += self.scroll;
            self.ctx(b, real);
            self.oy -= self.scroll;
            self.in_fixed = false;
            return;
        }
        // What is placed in the window is placed in this box instead, and goes where it goes.
        if b.style.contains_fixed() && !self.in_fixed {
            self.in_fixed = true;
            self.ctx(b, real);
            self.in_fixed = false;
            return;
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
            let lcd = std::mem::replace(&mut self.canvas.lcd, false);
            self.ctx(b, real);
            self.canvas.lcd = lcd;
            self.fading = false;
            self.canvas.fade(&snap, b.style.opacity);
            return;
        }
        let was_fading = std::mem::replace(&mut self.fading, false);
        // A rounded box that clips: its corners are cut off everything painted inside it.
        let radii = radii_of(b);
        let bb = b.border_box();
        let on_canvas = (bb.0 + self.ox, bb.1 + self.oy, bb.2 + self.ox, bb.3 + self.oy);
        if b.style.clips() && round(&radii) && !b.style.box_shadow.is_empty() && b.node != Some(usize::MAX) && self.visible(bb.1 - 200.0, bb.3 + 200.0) {
            // The shadow goes down before the corners are set aside, or cutting them would cut it too.
            self.shadows(b);
            self.shadowed = Some(b as *const LBox);
        }
        if !b.style.fx.backdrop.is_empty() {
            self.backdrop(on_canvas, radii, &b.style.fx.backdrop);
        }
        let corners = if b.style.clips() && round(&radii) && self.visible(bb.1, bb.3) {
            Some(self.canvas.save_corners(on_canvas, radii))
        } else {
            None
        };
        self.decor(b);
        let positioned = if real { layers(b) } else { Vec::new() };
        let under = positioned.partition_point(|p| p.0.style.z_index.unwrap_or(0) < 0);
        for (p, cut) in &positioned[..under] {
            self.layer_in(b, p, *cut);
        }
        let clip = self.clip_for(b);
        self.layer(b, BG);
        self.layer(b, FLOATS);
        self.layer(b, INLINE);
        if let Some(c) = clip {
            self.canvas.restore_clip(c);
        }
        for (p, cut) in &positioned[under..] {
            self.layer_in(b, p, *cut);
        }
        self.bars(b);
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
        if b.style.veils() {
            return;
        }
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
            let rounded_clip = c.style.clips() && round(&radii_of(c));
            // Flexbox 1, 4.3: flex and grid items are painted whole too, one after the other.
            // And one that scrolls, with its bars over what is in it.
            if c.style.clip.is_some() || rounded_clip || c.item() || crate::scroll::by_hand(c) != (false, false) || crate::scroll::grip(c).is_some() {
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
                        self.edit_caret(f as *const Frag as *const (), st);
                        let hyphened = text.strip_suffix(crate::layout::SOFT).map(|t| format!("{t}{}", st.hyphen()));
                        let text = hyphened.as_ref().unwrap_or(text);
                        let marks = self.marks;
                        if let Some(marks) = marks.texts.get(&(f as *const Frag)).filter(|_| !self.stencil) {
                            self.marked(f, text, *font, marks);
                            continue;
                        }
                        if !self.stencil {
                            // The first shadow is the topmost, and all are under the text.
                            for (s, own) in st.text_shadow.iter().rev() {
                                self.text_shadow(f, text, *font, s, if *own { st.color } else { s.color });
                            }
                        }
                        self.letters(f, text, *font, None);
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

/// Pages painted for tests, and looked at pixel by pixel.
#[cfg(test)]
pub(crate) mod shots {
    use super::Canvas;
    use crate::font::Fonts;
    use crate::net::Net;
    use crate::page::Page;

    pub type Rgb = (u8, u8, u8);
    pub const RED: Rgb = (255, 0, 0);
    pub const LIME: Rgb = (0, 255, 0);
    pub const BLUE: Rgb = (0, 0, 255);
    pub const YELLOW: Rgb = (255, 255, 0);
    pub const WHITE: Rgb = (255, 255, 255);
    pub const BLACK: Rgb = (0, 0, 0);
    pub const CYAN: Rgb = (0, 255, 255);

    /// A page as it is painted in a window 400 by 300.
    pub struct Shot(pub Canvas);

    /// The page scrolled down by `scroll`. Its margins are taken off, and the class `a` places a box absolutely.
    pub fn scrolled(html: &str, scroll: f32) -> Shot {
        let mut fonts = Fonts::new();
        let mut net = Net::default();
        let url = url::Url::parse("about:blank").unwrap();
        let src = format!("<!doctype html><style>html, body {{ margin: 0 }} .a {{ position: absolute }} svg {{ display: block }}</style>{html}");
        let mut page = Page::from_html(&url, &src, &mut net, &mut fonts, 400.0, 300.0);
        page.layout(&mut net, &mut fonts, 400.0, 300.0);
        let mut c = Canvas::new(400, 300);
        page.paint(&mut c, &mut fonts, 0.0, scroll);
        Shot(c)
    }

    pub fn shot(html: &str) -> Shot {
        scrolled(html, 0.0)
    }

    impl Shot {
        pub fn px(&self, x: usize, y: usize) -> Rgb {
            let p = self.0.px[y * self.0.w + x];
            ((p >> 16) as u8, (p >> 8) as u8, p as u8)
        }
        /// Every listed pixel is the colour named, give or take `slack` in each channel.
        #[track_caller]
        pub fn near(&self, slack: u8, want: &[(usize, usize, Rgb)]) {
            for &(x, y, c) in want {
                let got = self.px(x, y);
                let ok = got.0.abs_diff(c.0) <= slack && got.1.abs_diff(c.1) <= slack && got.2.abs_diff(c.2) <= slack;
                assert!(ok, "at ({x}, {y}): {got:?}, not {c:?}");
            }
        }
        #[track_caller]
        pub fn is(&self, want: &[(usize, usize, Rgb)]) {
            self.near(0, want);
        }
        /// How many pixels of a row, from `x0` up to `x1`, are of a colour.
        pub fn count(&self, y: usize, x0: usize, x1: usize, c: Rgb) -> usize {
            (x0..x1).filter(|&x| self.px(x, y) == c).count()
        }
        /// Whether any pixel of a rectangle is other than white.
        pub fn inked(&self, x0: usize, y0: usize, x1: usize, y1: usize) -> bool {
            (y0..y1).any(|y| (x0..x1).any(|x| self.px(x, y) != WHITE))
        }
        /// The smallest rectangle holding every pixel of a colour: left, top, width, height.
        pub fn bounds(&self, c: Rgb) -> Option<(usize, usize, usize, usize)> {
            let mut b: Option<(usize, usize, usize, usize)> = None;
            for y in 0..self.0.h {
                for x in 0..self.0.w {
                    if self.px(x, y) == c {
                        b = Some(b.map_or((x, y, x, y), |b| (b.0.min(x), b.1.min(y), b.2.max(x), b.3.max(y))));
                    }
                }
            }
            b.map(|b| (b.0, b.1, b.2 - b.0 + 1, b.3 - b.1 + 1))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::shots::*;

    /// A red square ten pixels a side, as a picture.
    const DOT: &str = "url(\"data:image/svg+xml,<svg xmlns='http://www.w3.org/2000/svg' width='10' height='10'><rect width='10' height='10' fill='red'/></svg>\")";

    /// A box placed at (x, y) of a size, with more style.
    fn at(x: i32, y: i32, w: i32, h: i32, style: &str) -> String {
        format!("<div class=a style='left:{x}px;top:{y}px;width:{w}px;height:{h}px;{style}'></div>")
    }

    #[test]
    fn boxes_that_scroll_cut_off_what_they_place_and_nothing_else() {
        // A box moved from where the flow put it is cut; one that is placed by the page is not.
        let s = shot("<style>body { margin: 0 }</style><div style='width:50px;height:50px;overflow:hidden'><div style='position:relative;width:100px;height:100px;background:#f00'></div><div style='position:absolute;left:60px;top:10px;width:20px;height:20px;background:#00f'></div></div>");
        assert_eq!((s.bounds(RED), s.bounds(BLUE)), (Some((0, 0, 50, 50)), Some((60, 10, 20, 20))));
        // In one direction only.
        let s = shot("<style>body { margin: 0 }</style><div style='width:50px;height:50px;overflow-x:clip'><div style='width:100px;height:100px;background:#f00'></div></div>");
        assert_eq!(s.bounds(RED), Some((0, 0, 50, 100)));
        // Scrolled, with a bar at the side.
        let s = shot("<style>body { margin: 0 }</style><div id=a style='width:50px;height:50px;overflow:auto'><div style='height:40px;background:#f00'></div><div style='height:100px;background:#00f'></div></div><script>a.scrollTop = 30</script>");
        s.is(&[(10, 5, RED), (10, 20, BLUE), (45, 5, RED), (45, 45, BLUE)]);
        assert_ne!(s.px(45, 25), BLUE);
    }

    #[test]
    fn backgrounds_and_borders_fill_their_boxes() {
        // The content box is 100 square; the border lies outside it and the margin outside that.
        let s = shot("<div style='width:100px;height:100px;background:#00f;border:10px solid #f00;margin:20px'></div>");
        s.is(&[(25, 25, RED), (80, 80, BLUE), (10, 10, WHITE), (135, 80, RED), (145, 80, WHITE), (80, 135, RED), (80, 145, WHITE)]);
        // With border-box sizing the border is inside the width.
        let s = shot("<div style='box-sizing:border-box;width:100px;height:100px;background:#00f;border:10px solid #f00'></div>");
        s.is(&[(95, 50, RED), (105, 50, WHITE), (50, 50, BLUE)]);
        // Each side has its colour, and the corners are shared along the diagonal.
        let s = shot(&at(0, 0, 60, 60, "border:20px solid;border-color:#f00 #0f0 #00f #ff0"));
        s.is(&[(50, 10, RED), (90, 50, LIME), (50, 90, BLUE), (10, 50, YELLOW), (16, 4, RED), (4, 16, YELLOW), (96, 84, LIME), (84, 96, BLUE), (50, 50, WHITE)]);
        // A border without a style is not there at all, and takes no room.
        let s = shot("<div style='width:50px;height:50px;border:10px none #f00;background:#00f'></div><div style='width:50px;height:50px;background:#0f0'></div>");
        s.is(&[(5, 5, BLUE), (55, 25, WHITE), (25, 55, LIME)]);
        // The border's colour is the text's unless another is given.
        let s = shot(&at(0, 0, 50, 50, "color:#0f0;border:10px solid"));
        s.is(&[(5, 30, LIME)]);
    }

    #[test]
    fn border_styles_are_drawn_as_named() {
        // A double border is two lines with the background showing between them.
        let s = shot(&at(0, 0, 100, 100, "border:9px double #f00;background:#00f"));
        s.is(&[(1, 50, RED), (4, 50, BLUE), (7, 50, RED), (50, 50, BLUE)]);
        // Dashes and dots leave gaps, through which the background is seen.
        for style in ["dashed", "dotted"] {
            let s = shot(&at(0, 0, 200, 100, &format!("border:6px {style} #f00;background:#00f")));
            let red = s.count(3, 20, 200, RED);
            assert!(red > 30 && red < 150, "{style}: {red}");
            assert!(s.count(3, 20, 200, BLUE) > 20, "{style}");
        }
        // A hidden border is as none.
        let s = shot(&at(0, 0, 50, 50, "border:10px hidden #f00"));
        assert!(!s.inked(0, 0, 80, 80));
    }

    #[test]
    fn rounded_corners_cut_the_box_and_what_it_clips() {
        let s = shot(&at(0, 0, 100, 100, "background:#00f;border-radius:50%"));
        s.is(&[(2, 2, WHITE), (97, 2, WHITE), (2, 97, WHITE), (97, 97, WHITE), (50, 50, BLUE), (50, 2, BLUE), (2, 50, BLUE), (20, 20, BLUE), (10, 10, WHITE)]);
        // One corner alone.
        let s = shot(&at(0, 0, 100, 100, "background:#00f;border-top-left-radius:40px"));
        s.is(&[(3, 3, WHITE), (96, 3, BLUE), (3, 96, BLUE), (96, 96, BLUE)]);
        // Radii too large for the box are scaled down together, so a wide box ends in half circles.
        let s = shot(&at(0, 0, 200, 100, "background:#00f;border-radius:1000px"));
        s.is(&[(3, 3, WHITE), (50, 3, BLUE), (100, 3, BLUE), (3, 50, BLUE), (12, 12, WHITE), (20, 20, BLUE)]);
        // The border follows the curve.
        let s = shot(&at(0, 0, 80, 80, "border:10px solid #f00;background:#00f;border-radius:50px"));
        s.is(&[(3, 3, WHITE), (50, 4, RED), (4, 50, RED), (50, 50, BLUE), (18, 18, RED)]);
        // What overflows a rounded box that hides its overflow is cut along the curve.
        let s = shot(&format!("<div class=a style='left:0;top:0;width:100px;height:100px;border-radius:50px;overflow:hidden'>{}</div>", at(0, 0, 100, 100, "background:#f00")));
        s.is(&[(4, 4, WHITE), (95, 95, WHITE), (50, 50, RED), (50, 3, RED)]);
    }

    #[test]
    fn corners_may_be_longer_than_they_are_high() {
        let s = shot(&at(0, 0, 100, 40, "background:#00f;border-radius:50px / 10px"));
        s.is(&[(2, 2, WHITE), (20, 4, BLUE), (0, 20, BLUE), (97, 37, WHITE)]);
        // One corner may take a whole side.
        let s = shot(&at(0, 0, 100, 100, "background:#00f;border-radius:100% 0 0 0"));
        s.is(&[(20, 20, WHITE), (40, 40, BLUE), (98, 98, BLUE), (98, 1, BLUE)]);
        // And two that are opposite may reach past each other, of a border and of what is clipped too.
        let s = shot(&at(0, 0, 100, 100, "overflow:hidden;border:5px solid #f00;background:#00f;border-radius:100% 0"));
        s.is(&[(20, 20, WHITE), (90, 90, WHITE), (55, 55, BLUE), (107, 2, RED), (2, 107, RED)]);
        let s = shot(&at(20, 20, 50, 50, "background:#00f;box-shadow:0 0 0 10px #f00"));
        s.is(&[(11, 11, RED), (78, 78, RED), (8, 40, WHITE), (40, 40, BLUE)]);
    }

    #[test]
    fn borders_of_every_style_go_around_corners() {
        for style in ["dashed", "dotted", "double", "groove", "ridge", "inset", "outset"] {
            let s = shot(&at(0, 0, 80, 80, &format!("border:10px {style} #f00;border-radius:50px")));
            assert!(!s.inked(0, 0, 9, 9), "{style}");
            assert!(s.inked(14, 14, 24, 24) && s.inked(0, 45, 10, 60) && !s.inked(30, 30, 70, 70), "{style}");
        }
        let s = shot(&at(0, 0, 80, 80, "border:10px dashed #f00;border-radius:50px"));
        let red = (0..100).filter(|&i| s.px(5, i) == RED).count();
        assert!(red > 5 && (0..100).any(|i| s.px(5, i) == WHITE && (30..70).contains(&i)), "{red}");
    }

    /// A picture four pixels wide and two high.
    const DOTS: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAQAAAACCAYAAAB/qH1jAAAAHklEQVR4nAXBAQEAAAiAIIc1rGH9I6iiUUunhJHFeQZXEsFY3TSEAAAAAElFTkSuQmCC";

    #[test]
    fn pictures_stand_where_they_are_put_and_keep_their_pixels() {
        let s = shot(&format!("<img src='{DOTS}' style='display:block;width:100px;height:60px;object-fit:none;object-position:right 10px bottom 0'><img src='{DOTS}' style='display:block;width:100px;height:60px;image-rendering:pixelated'>"));
        s.is(&[(84, 59, WHITE), (87, 59, (255, 255, 60)), (90, 59, WHITE), (50, 30, WHITE), (24, 62, BLACK), (26, 62, (255, 0, 60)), (26, 119, (255, 255, 60)), (74, 89, (0, 0, 120))]);
        let s = shot(&at(0, 0, 80, 40, &format!("background:url({DOTS}) 0 0 / 40px 20px;image-rendering:pixelated")));
        s.is(&[(9, 9, BLACK), (11, 9, (255, 0, 60)), (51, 29, (255, 0, 60))]);
    }

    #[test]
    fn backgrounds_are_spaced_rounded_and_blended() {
        let red = "background:linear-gradient(#f00,#f00) #fff;background-size:30px 30px;";
        let s = shot(&at(0, 0, 100, 100, &format!("{red}background-repeat:space")));
        s.is(&[(29, 1, RED), (32, 1, WHITE), (36, 1, RED), (64, 1, RED), (67, 1, WHITE), (71, 1, RED), (1, 32, WHITE), (99, 99, RED)]);
        // Room for one is room for no space.
        let s = shot(&at(0, 0, 50, 50, &format!("{red}background-repeat:space;background-position:right bottom")));
        s.is(&[(10, 10, WHITE), (30, 30, RED), (49, 49, RED)]);
        let s = shot(&at(0, 0, 100, 50, "background:linear-gradient(90deg,#f00 50%,#00f 50%);background-size:40px 50px;background-repeat:round"));
        s.is(&[(10, 5, RED), (20, 5, BLUE), (45, 5, RED), (60, 5, BLUE), (90, 5, BLUE)]);
        let s = shot(&at(0, 0, 50, 50, "background:linear-gradient(#ff0,#ff0) #0ff;background-blend-mode:multiply"));
        s.is(&[(25, 25, LIME), (60, 25, WHITE)]);
        // From the other edge.
        let s = shot(&at(0, 0, 100, 100, &format!("{red}background-repeat:no-repeat;background-position:right 10px bottom 20px")));
        s.is(&[(59, 60, WHITE), (61, 51, RED), (89, 79, RED), (91, 79, WHITE), (89, 81, WHITE)]);
    }

    #[test]
    fn a_background_may_go_with_what_is_scrolled() {
        let of = |how: &str| shot(&format!("<div id=b style='width:100px;height:100px;overflow:auto;scrollbar-width:none;background:linear-gradient(#f00 50%,#00f 50%) {how}'><div style='height:400px'></div></div><script>document.getElementById('b').scrollTop = 250</script>"));
        of("local").is(&[(50, 10, BLUE), (50, 90, BLUE)]);
        of("scroll").is(&[(50, 10, RED), (50, 90, BLUE)]);
    }

    /// The red rows of a column.
    fn rows(s: &super::shots::Shot, x: usize) -> Vec<usize> {
        (0..300).filter(|&y| s.px(x, y).0 > 200 && s.px(x, y).1 < 100).collect()
    }

    #[test]
    fn lines_under_text_have_a_style_of_their_own() {
        let of = |how: &str, text: &str| shot(&format!("<div style='font-size:50px;color:#00f;margin-top:40px;white-space:pre'><u style='text-decoration:underline #f00 {how}'>{text}</u></div>"));
        let blank = "&nbsp;".repeat(12);
        let solid = rows(&of("10px", &blank), 60);
        assert_eq!((solid.len(), solid[9] - solid[0]), (10, 9));
        let double = rows(&of("10px double", &blank), 60);
        assert_eq!((double.len(), double[0], double[10] - double[9]), (20, solid[0], 2), "a pixel between the two");
        // Dashes twice as long as they are thick, and dots, with gaps that fill the line evenly.
        let s = of("10px dashed", &blank);
        let red = (0..100).filter(|&x| s.px(x, solid[5]) == RED).count();
        assert!((55..75).contains(&red), "{red}");
        let s = of("10px dotted", &blank);
        assert!(s.px(1, solid[0]) != RED && s.px(5, solid[5]) == RED, "dots are round");
        let s = of("4px wavy", &blank);
        let tops: std::collections::BTreeSet<_> = (10..60).map(|x| rows(&s, x)[0]).collect();
        assert!(tops.len() > 4, "{tops:?}");
        // Further down, and under everything.
        let low = rows(&of("10px;text-underline-offset:30px", &blank), 60);
        assert!(low[0] > solid[0] + 15);
        assert!(rows(&of("10px;text-underline-position:under", &blank), 60)[0] > solid[0]);
        // Letters that reach under the line part it, unless they are not to.
        let red = |s: &super::shots::Shot| (0..300).filter(|&x| s.px(x, solid[1]) == RED).count();
        let (parted, whole) = (of("3px;text-underline-offset:8px", "gjpqy"), of("3px;text-underline-offset:8px;text-decoration-skip-ink:none", "gjpqy"));
        let count = |s: &super::shots::Shot| (0..300).filter(|&x| !rows(s, x).is_empty()).count();
        assert!(count(&parted) + 10 < count(&whole), "{} {}", count(&parted), count(&whole));
        assert!(red(&of("10px", &blank)) > 50);
    }

    #[test]
    fn lines_go_through_boxes_in_the_text_but_not_into_those_that_stand_alone() {
        let page = |how: &str| shot(&format!("<div style='font-size:50px;color:#f00;text-decoration:line-through 5px'><b style='color:#00f;{how}'>&nbsp;&nbsp;&nbsp;&nbsp;</b></div>"));
        assert_eq!(rows(&page(""), 20).len(), 5);
        assert!(rows(&page("display:inline-block"), 20).is_empty());
        // Each box around the text has its own line, the inner one over the outer.
        let s = shot("<div style='font-size:50px;text-decoration:underline #00f 9px'><u style='text-decoration:underline #f00 3px;text-underline-offset:0'>&nbsp;&nbsp;&nbsp;</u></div>");
        assert!(!rows(&s, 20).is_empty() && (0..100).any(|y| s.px(20, y) == BLUE));
    }

    #[test]
    fn letters_may_be_outlined_and_filled_apart_from_their_colour() {
        let count = |s: &super::shots::Shot, c| (0..100).map(|y| s.count(y, 0, 200, c)).sum::<usize>();
        let s = shot("<div style='font:bold 80px sans-serif;color:#00f;-webkit-text-fill-color:#f00'>HH</div>");
        assert!(count(&s, RED) > 500 && count(&s, BLUE) == 0);
        let s = shot("<div style='font:bold 80px sans-serif;-webkit-text-fill-color:transparent;-webkit-text-stroke:3px #f00'>HH</div>");
        let edge = count(&s, RED);
        let full = count(&shot("<div style='font:bold 80px sans-serif;color:#f00'>HH</div>"), RED);
        assert!(edge > 200 && edge < full, "{edge} {full}");
    }

    #[test]
    fn a_dark_page_is_dark_throughout() {
        let s = shot("<style>:root{color-scheme:dark}</style><input type=checkbox checked style='display:block;margin:0;width:30px;height:30px'><input type=checkbox style='display:block;margin:0;width:30px;height:30px'>");
        s.is(&[(200, 200, (18, 18, 18)), (2, 2, (153, 200, 255)), (15, 45, (59, 59, 59))]);
        // One that can be both is light, as the browser is.
        let s = shot("<style>:root{color-scheme:light dark}</style><input type=checkbox checked style='display:block;margin:0;width:30px;height:30px;accent-color:#f00'>");
        s.is(&[(200, 200, WHITE), (2, 2, RED)]);
    }

    #[test]
    fn a_box_may_hold_what_is_in_it() {
        let of = |how: &str| shot(&format!("<div style='margin:50px;width:100px;height:100px;{how}'><div style='width:150px;height:20px;background:#00f'></div><i style='position:fixed;right:0;bottom:0;width:20px;height:20px;background:#f00'></i></div>"));
        of("").is(&[(190, 60, BLUE), (395, 295, RED), (145, 145, WHITE)]);
        of("contain:paint").is(&[(140, 60, BLUE), (190, 60, WHITE), (395, 295, WHITE), (145, 145, RED)]);
        of("will-change:transform").is(&[(190, 60, BLUE), (395, 295, WHITE), (145, 145, RED)]);
        of("content-visibility:hidden").is(&[(60, 60, WHITE), (145, 145, WHITE)]);
        // A layer of its own keeps what is under everything over its background.
        let under = |how: &str| shot(&format!("<div style='width:50px;height:50px;background:#f00;{how}'><div style='position:relative;z-index:-1;height:20px;background:#00f'></div></div>"));
        under("").is(&[(10, 10, RED)]);
        under("isolation:isolate").is(&[(10, 10, BLUE)]);
        under("will-change:opacity").is(&[(10, 10, BLUE)]);
        under("contain:layout").is(&[(10, 10, BLUE)]);
        // Scrolled, a fixed box in one that holds it goes with the page.
        let s = scrolled("<div style='transform:rotate(360deg);contain:paint;height:100px;width:100px;margin-top:100px'><i style='position:fixed;left:0;top:0;width:20px;height:20px;background:#f00'></i></div><div style='height:1000px'>", 50.0);
        s.is(&[(10, 60, RED), (10, 40, WHITE), (10, 110, WHITE)]);
    }

    #[test]
    fn see_through_colours_and_groups_blend() {
        let s = shot(&at(0, 0, 50, 50, "background:#000;opacity:.5"));
        s.near(1, &[(25, 25, (128, 128, 128))]);
        let s = shot(&format!("{}{}", at(0, 0, 50, 50, "background:#00f"), at(0, 0, 50, 50, "background:rgba(255,0,0,.5)")));
        s.near(1, &[(25, 25, (128, 0, 128))]);
        // A see-through element is painted whole and then faded: where its children overlap it is no darker.
        let s = shot(&format!("<div class=a style='left:0;top:0;opacity:.5'>{}{}</div>", at(0, 0, 60, 60, "background:#000"), at(30, 30, 60, 60, "background:#000")));
        s.near(1, &[(10, 10, (128, 128, 128)), (45, 45, (128, 128, 128)), (80, 80, (128, 128, 128))]);
        // Nothing is seen of what is wholly see-through, and transparent is no colour at all.
        let s = shot(&format!("{}{}", at(0, 0, 50, 50, "background:#f00;opacity:0"), at(60, 0, 50, 50, "background:transparent")));
        assert!(!s.inked(0, 0, 120, 60));
    }

    #[test]
    fn boxes_are_painted_in_stacking_order() {
        // Of two placed boxes the later is on top, unless z-index says otherwise.
        let s = shot(&format!("{}{}", at(0, 0, 60, 60, "background:#f00"), at(30, 30, 60, 60, "background:#00f")));
        s.is(&[(45, 45, BLUE), (10, 10, RED)]);
        let s = shot(&format!("{}{}", at(0, 0, 60, 60, "background:#f00;z-index:1"), at(30, 30, 60, 60, "background:#00f")));
        s.is(&[(45, 45, RED), (80, 80, BLUE)]);
        // A negative z-index is behind what is in the flow, but in front of the page's own background.
        let s = shot(&format!("<body style='background:#ff0'>{}<div style='width:50px;height:50px;background:#00f'></div>", at(0, 0, 100, 100, "background:#f00;z-index:-1")));
        s.is(&[(25, 25, BLUE), (75, 75, RED), (150, 150, YELLOW)]);
        // A placed box is in front of a later one that is in the flow; a float is in front of blocks' backgrounds.
        let s = shot("<div style='position:relative;width:100px;height:100px;background:#f00'></div><div style='margin-top:-50px;width:100px;height:100px;background:#00f'></div>");
        s.is(&[(50, 75, RED), (50, 125, BLUE)]);
        let s = shot("<div style='float:left;width:50px;height:50px;background:#f00'></div><div style='width:100px;height:100px;background:#00f'></div>");
        s.is(&[(25, 25, RED), (75, 25, BLUE)]);
        // A z-index counts only within its stacking context: 999 inside a context of 1 is below a context of 2.
        let s = shot(&format!("<div class=a style='left:0;top:0;z-index:1'>{}</div>{}", at(0, 0, 60, 60, "background:#f00;z-index:999"), at(30, 30, 60, 60, "background:#00f;z-index:2")));
        s.is(&[(45, 45, BLUE)]);
        // Opacity makes a stacking context too.
        let s = shot(&format!("<div class=a style='left:0;top:0;opacity:.99'>{}</div>{}", at(0, 0, 60, 60, "background:#f00;z-index:999"), at(30, 30, 60, 60, "background:#00f;z-index:2")));
        s.is(&[(45, 45, BLUE)]);
    }

    #[test]
    fn overflow_and_clip_paths_cut_what_is_painted() {
        let s = shot("<div style='width:50px;height:50px;overflow:hidden'><div style='width:100px;height:100px;background:#f00'></div></div>");
        s.is(&[(25, 25, RED), (75, 25, WHITE), (25, 75, WHITE)]);
        // Without it the child is painted outside its parent.
        let s = shot("<div style='width:50px;height:50px'><div style='width:100px;height:100px;background:#f00'></div></div>");
        s.is(&[(75, 75, RED)]);
        // A placed child whose containing block is outside the clipping box is not clipped by it.
        let s = shot(&format!("<div style='width:50px;height:50px;overflow:hidden'>{}</div>", at(0, 0, 100, 100, "background:#f00")));
        s.is(&[(75, 75, RED)]);
        let s = shot(&format!("<div style='position:relative;width:50px;height:50px;overflow:hidden'>{}</div>", at(0, 0, 100, 100, "background:#f00")));
        s.is(&[(25, 25, RED), (75, 75, WHITE)]);
        // clip-path: inset() cuts in from each side.
        let s = shot(&at(0, 0, 100, 100, "background:#f00;clip-path:inset(10px 20px 30px 40px)"));
        s.is(&[(50, 5, WHITE), (50, 15, RED), (35, 50, WHITE), (45, 50, RED), (75, 50, RED), (85, 50, WHITE), (50, 65, RED), (50, 75, WHITE)]);
    }

    #[test]
    fn what_is_hidden_is_not_painted() {
        // visibility: hidden keeps the room but paints nothing; a child may be made visible again.
        let s = shot("<div style='visibility:hidden;width:100px;height:50px;background:#f00'><div style='visibility:visible;width:20px;height:20px;background:#00f'></div></div><div style='width:50px;height:50px;background:#0f0'></div>");
        s.is(&[(60, 25, WHITE), (10, 10, BLUE), (25, 75, LIME)]);
        // display: none takes no room either.
        let s = shot("<div style='display:none;width:100px;height:50px;background:#f00'></div><div style='width:50px;height:50px;background:#0f0'></div>");
        s.is(&[(25, 25, LIME), (75, 25, WHITE)]);
        let s = shot("<div hidden style='width:100px;height:50px;background:#f00'></div><div style='width:50px;height:50px;background:#0f0'></div>");
        s.is(&[(25, 25, LIME)]);
    }

    #[test]
    fn transforms_move_turn_and_scale() {
        let red = |x: i32, y: i32, w: i32, h: i32, style: &str| shot(&at(x, y, w, h, &format!("background:#f00;{style}")));
        red(0, 0, 50, 50, "transform:translate(100px,50px)").is(&[(125, 75, RED), (25, 25, WHITE)]);
        // A percentage is of the box's own size.
        red(0, 0, 50, 20, "transform:translate(100%,200%)").is(&[(75, 50, RED), (25, 10, WHITE), (75, 30, WHITE)]);
        red(0, 0, 50, 50, "transform:translateX(100px)").is(&[(125, 25, RED)]);
        red(0, 0, 50, 50, "transform:matrix(1,0,0,1,30,60)").is(&[(40, 70, RED), (20, 20, WHITE)]);
        // Turning is about the middle of the box.
        let s = red(100, 100, 100, 20, "transform:rotate(90deg)");
        s.is(&[(150, 70, RED), (150, 150, RED), (110, 110, WHITE), (190, 110, WHITE)]);
        let s = red(100, 100, 50, 50, "transform:scale(2)");
        s.is(&[(80, 80, RED), (170, 170, RED), (70, 70, WHITE), (180, 180, WHITE)]);
        let s = red(100, 100, 50, 50, "transform:scale(2);transform-origin:0 0");
        s.is(&[(190, 190, RED), (95, 95, WHITE), (205, 205, WHITE)]);
        let s = red(100, 100, 50, 50, "transform:scale(2,1);transform-origin:right bottom");
        s.is(&[(60, 125, RED), (45, 125, WHITE), (125, 95, WHITE), (155, 125, WHITE)]);
        // The properties of their own do the same.
        red(0, 0, 50, 50, "translate:100px 50px").is(&[(125, 75, RED), (25, 25, WHITE)]);
        red(100, 100, 100, 20, "rotate:90deg").is(&[(150, 70, RED), (110, 110, WHITE)]);
        red(100, 100, 50, 50, "scale:2").is(&[(80, 80, RED), (70, 70, WHITE)]);
        // A list of functions is applied from the right: the last named is done first, in the axes the earlier have set.
        red(100, 100, 20, 20, "transform:rotate(90deg) translate(100px,0)").is(&[(110, 210, RED), (210, 110, WHITE)]);
        red(100, 100, 20, 20, "transform:translate(100px,0) rotate(90deg)").is(&[(210, 110, RED), (110, 210, WHITE)]);
        red(0, 0, 20, 20, "transform:scale(2) translate(50px,0)").is(&[(110, 10, RED), (60, 10, WHITE)]);
        // A transform moves what is painted, not what is laid out around it.
        let s = shot("<div style='width:50px;height:50px;background:#f00;transform:translate(200px,100px)'></div><div style='width:50px;height:50px;background:#00f'></div>");
        s.is(&[(225, 125, RED), (25, 75, BLUE), (25, 25, WHITE)]);
        // Children are carried along.
        let s = shot(&format!("<div class=a style='left:0;top:0;width:50px;height:50px;transform:translate(100px,0)'>{}</div>", at(10, 10, 10, 10, "background:#f00")));
        s.is(&[(115, 15, RED), (15, 15, WHITE)]);
        // A skew leans the box: its top edge stays, its bottom edge shifts.
        let s = red(100, 100, 100, 100, "transform:skewX(45deg);transform-origin:0 0");
        s.is(&[(110, 102, RED), (104, 190, WHITE), (250, 190, RED)]);
    }

    #[test]
    fn straight_gradients_run_where_they_are_told() {
        let grad = |g: &str| shot(&at(0, 0, 200, 100, &format!("background:{g}")));
        let s = grad("linear-gradient(to right, #f00, #00f)");
        s.near(6, &[(1, 50, RED), (198, 50, BLUE), (100, 50, (128, 0, 128)), (50, 10, (191, 0, 64)), (50, 90, (191, 0, 64))]);
        // By default downwards.
        let s = grad("linear-gradient(#f00, #00f)");
        s.near(6, &[(100, 1, RED), (100, 98, BLUE), (10, 50, (128, 0, 128)), (190, 50, (128, 0, 128))]);
        // Angles turn clockwise from "to top".
        grad("linear-gradient(0deg, #f00, #00f)").near(6, &[(100, 98, RED), (100, 1, BLUE)]);
        grad("linear-gradient(90deg, #f00, #00f)").near(6, &[(1, 50, RED), (198, 50, BLUE)]);
        grad("linear-gradient(0.25turn, #f00, #00f)").near(6, &[(1, 50, RED), (198, 50, BLUE)]);
        grad("linear-gradient(to left, #f00, #00f)").near(6, &[(198, 50, RED), (1, 50, BLUE)]);
        // To a corner: the two far corners are the end colours and the other diagonal is half way.
        let s = grad("linear-gradient(to bottom right, #f00, #00f)");
        s.near(8, &[(1, 1, RED), (198, 98, BLUE), (198, 1, (128, 0, 128)), (1, 98, (128, 0, 128))]);
        // Stops at the same place make an edge; before the first and after the last the colour holds.
        let s = grad("linear-gradient(to right, #f00 50%, #00f 50%)");
        s.is(&[(95, 50, RED), (105, 50, BLUE), (2, 50, RED), (197, 50, BLUE)]);
        let s = grad("linear-gradient(to right, #f00 20px, #00f 20px, #00f 40px, #0f0 40px)");
        s.is(&[(15, 50, RED), (25, 50, BLUE), (35, 50, BLUE), (45, 50, LIME), (190, 50, LIME)]);
        // A stop with two places is two stops; one without a place is half way between its neighbours.
        grad("linear-gradient(to right, #f00 0 25%, #00f 25% 100%)").is(&[(45, 50, RED), (55, 50, BLUE)]);
        grad("linear-gradient(to right, #f00, #00f, #f00)").near(6, &[(100, 50, BLUE), (1, 50, RED), (198, 50, RED), (50, 50, (128, 0, 128))]);
        // A place before the one in front of it is moved up to it.
        grad("linear-gradient(to right, #f00 60%, #00f 30%)").is(&[(110, 50, RED), (125, 50, BLUE)]);
        // Repeating.
        let s = grad("repeating-linear-gradient(to right, #f00 0 10px, #00f 10px 20px)");
        s.is(&[(5, 5, RED), (15, 5, BLUE), (25, 5, RED), (35, 5, BLUE), (185, 5, RED), (195, 5, BLUE)]);
        // Several layers: the first named is on top, the colour is at the bottom.
        let s = grad("linear-gradient(to right, #f00 50%, transparent 50%), linear-gradient(#0f0 50%, transparent 50%), #00f");
        s.is(&[(50, 25, RED), (50, 75, RED), (150, 25, LIME), (150, 75, BLUE)]);
        // Fading to transparent does not go through black.
        let s = grad("linear-gradient(to right, #f00, transparent)");
        let (r, g, b) = s.px(100, 50);
        assert!(r == 255 && g.abs_diff(128) <= 6 && b.abs_diff(128) <= 6, "{:?}", (r, g, b));
    }

    #[test]
    fn round_gradients_run_from_their_centre() {
        let grad = |g: &str| shot(&at(0, 0, 200, 100, &format!("background:{g}")));
        let s = grad("radial-gradient(circle, #f00 0 20px, #00f 20px)");
        s.is(&[(100, 50, RED), (115, 50, RED), (100, 65, RED), (125, 50, BLUE), (100, 75, BLUE), (116, 66, BLUE), (5, 5, BLUE)]);
        // Otherwise an ellipse reaching the farthest corner: red in the middle, blue at the corners,
        // and as far along the wide axis as along the narrow one in proportion.
        let s = grad("radial-gradient(#f00, #00f)");
        s.near(10, &[(100, 50, RED), (1, 1, BLUE), (198, 98, BLUE)]);
        let (across, down) = (s.px(150, 50), s.px(100, 75));
        assert!(across.0.abs_diff(down.0) <= 8 && across.2.abs_diff(down.2) <= 8, "{across:?} {down:?}");
        // Placed elsewhere, and of a named size.
        let s = grad("radial-gradient(circle at 0 0, #f00 0 30px, #00f 30px)");
        s.is(&[(10, 10, RED), (25, 5, RED), (25, 25, BLUE), (100, 50, BLUE)]);
        let s = grad("radial-gradient(circle closest-side at 50px 50px, #f00 0 50%, #00f 50%)");
        s.is(&[(50, 50, RED), (70, 50, RED), (80, 50, BLUE), (50, 80, BLUE)]);
        let s = grad("radial-gradient(40px 20px at center, #f00 0 100%, #00f 100%)");
        s.is(&[(100, 50, RED), (135, 50, RED), (145, 50, BLUE), (100, 65, RED), (100, 75, BLUE)]);
        let s = grad("repeating-radial-gradient(circle, #f00 0 10px, #00f 10px 20px)");
        s.is(&[(100, 50, RED), (115, 50, BLUE), (125, 50, RED), (100, 85, BLUE)]);
        // A conic gradient starts upwards and turns clockwise.
        let s = grad("conic-gradient(#f00 0 25%, #0f0 0 50%, #00f 0 75%, #ff0 0)");
        s.is(&[(150, 25, RED), (150, 75, LIME), (50, 75, BLUE), (50, 25, YELLOW)]);
        let s = grad("conic-gradient(from 90deg at 50px 50px, #f00 0 50%, #00f 0)");
        s.is(&[(50, 80, RED), (150, 90, RED), (50, 20, BLUE), (150, 10, BLUE)]);
        let s = grad("conic-gradient(#f00 0 90deg, #00f 0)");
        s.is(&[(150, 25, RED), (150, 75, BLUE), (50, 25, BLUE)]);
    }

    #[test]
    fn shadows_and_outlines_lie_outside_the_box() {
        let s = shot(&at(50, 50, 50, 50, "background:#00f;box-shadow:30px 0 0 0 #f00"));
        s.is(&[(75, 75, BLUE), (110, 75, RED), (125, 75, RED), (135, 75, WHITE), (110, 45, WHITE), (45, 75, WHITE)]);
        // Spread grows it on every side; a negative spread shrinks it.
        let s = shot(&at(50, 50, 50, 50, "background:#00f;box-shadow:0 0 0 10px #f00"));
        s.is(&[(45, 75, RED), (35, 75, WHITE), (75, 105, RED), (75, 115, WHITE), (75, 75, BLUE)]);
        let s = shot(&at(50, 50, 50, 50, "background:#00f;box-shadow:0 40px 0 -10px #f00"));
        s.is(&[(75, 125, RED), (55, 125, WHITE), (75, 135, WHITE)]);
        // A blurred shadow fades with distance.
        let s = shot(&at(50, 50, 50, 50, "background:#00f;box-shadow:0 0 10px 0 #000"));
        let (near, far) = (s.px(49, 75).0, s.px(46, 75).0);
        assert!(near < far && near > 0, "{near} {far}");
        s.is(&[(20, 75, WHITE), (75, 75, BLUE)]);
        // Several shadows: the first is on top.
        let s = shot(&at(50, 50, 50, 50, "background:#00f;box-shadow:0 0 0 5px #f00, 0 0 0 10px #0f0"));
        s.is(&[(47, 75, RED), (42, 75, LIME), (37, 75, WHITE)]);
        // An outline is drawn outside the border and moves nothing.
        let s = shot("<div style='margin:20px;width:50px;height:50px;background:#00f;outline:5px solid #f00'></div><div style='margin:20px;width:50px;height:50px;background:#0f0'></div>");
        s.is(&[(17, 45, RED), (13, 45, WHITE), (22, 45, BLUE), (45, 72, RED), (45, 100, LIME), (45, 85, WHITE)]);
        let s = shot(&at(50, 50, 50, 50, "background:#00f;outline:5px solid #f00;outline-offset:5px"));
        s.is(&[(47, 75, WHITE), (42, 75, RED), (38, 75, WHITE)]);
    }

    #[test]
    fn filters_change_the_colours() {
        let f = |color: &str, filter: &str| shot(&at(0, 0, 50, 50, &format!("background:{color};filter:{filter}"))).px(25, 25);
        #[track_caller]
        fn like(got: Rgb, want: Rgb) {
            assert!(got.0.abs_diff(want.0) <= 2 && got.1.abs_diff(want.1) <= 2 && got.2.abs_diff(want.2) <= 2, "{got:?}, not {want:?}");
        }
        like(f("#f00", "invert(1)"), CYAN);
        like(f("#f00", "invert(100%)"), CYAN);
        like(f("#f00", "invert(.5)"), (128, 128, 128));
        like(f("#f00", "grayscale(1)"), (54, 54, 54));
        like(f("#0f0", "grayscale(1)"), (182, 182, 182));
        like(f("#fff", "brightness(.5)"), (128, 128, 128));
        like(f("#404040", "brightness(2)"), (128, 128, 128));
        like(f("#f00", "contrast(0)"), (128, 128, 128));
        like(f("#404040", "contrast(2)"), (0, 0, 0));
        like(f("#fff", "sepia(1)"), (255, 255, 239));
        like(f("#00f", "saturate(0)"), (18, 18, 18));
        like(f("#f00", "hue-rotate(180deg)"), (0, 109, 109));
        like(f("#f00", "hue-rotate(360deg)"), RED);
        like(f("#000", "opacity(.5)"), (128, 128, 128));
        // One after another, left to right.
        like(f("#f00", "invert(1) grayscale(1)"), (201, 201, 201));
        like(f("#f00", "grayscale(1) invert(1)"), (201, 201, 201));
        like(f("#fff", "brightness(.5) invert(1)"), (127, 127, 127));
        // Left out, an amount is all of it.
        like(f("#f00", "invert()"), CYAN);
        like(f("#f00", "none"), RED);
        // A blur spreads the edge and leaves the middle of a large box alone.
        let s = shot(&at(50, 50, 100, 100, "background:#000;filter:blur(5px)"));
        s.is(&[(100, 100, BLACK), (20, 100, WHITE)]);
        let (inside, outside) = (s.px(53, 100).0, s.px(47, 100).0);
        assert!(inside > 0 && inside < outside && outside < 255, "{inside} {outside}");
        // A filter takes the children with the element.
        let s = shot(&format!("<div class=a style='left:0;top:0;width:50px;height:50px;filter:invert(1)'>{}</div>", at(10, 10, 10, 10, "background:#f00")));
        like(s.px(15, 15), CYAN);
    }

    #[test]
    fn blend_modes_mix_with_what_is_behind() {
        let mix = |behind: &str, over: &str, mode: &str| shot(&format!("{}{}", at(0, 0, 50, 50, &format!("background:{behind}")), at(0, 0, 50, 50, &format!("background:{over};mix-blend-mode:{mode}")))).px(25, 25);
        #[track_caller]
        fn like(got: Rgb, want: Rgb) {
            assert!(got.0.abs_diff(want.0) <= 2 && got.1.abs_diff(want.1) <= 2 && got.2.abs_diff(want.2) <= 2, "{got:?}, not {want:?}");
        }
        like(mix("#ff0", "#808080", "normal"), (128, 128, 128));
        like(mix("#ff0", "#808080", "multiply"), (128, 128, 0));
        like(mix("#00f", "#808080", "screen"), (128, 128, 255));
        like(mix("#f00", "#808080", "overlay"), RED);
        like(mix("#808080", "#f00", "hard-light"), RED);
        like(mix("#0f0", "#f00", "darken"), BLACK);
        like(mix("#0f0", "#f00", "lighten"), YELLOW);
        like(mix("#f00", "#fff", "difference"), CYAN);
        like(mix("#f00", "#fff", "exclusion"), CYAN);
        like(mix("#404040", "#808080", "color-dodge"), (129, 129, 129));
        like(mix("#c0c0c0", "#808080", "color-burn"), (129, 129, 129));
        like(mix("#800000", "#008000", "plus-lighter"), (128, 128, 0));
        // Half see-through, the blend is half applied.
        let s = shot(&format!("{}{}", at(0, 0, 50, 50, "background:#ff0"), at(0, 0, 50, 50, "background:#000;mix-blend-mode:multiply;opacity:.5")));
        like(s.px(25, 25), (128, 128, 0));
    }

    #[test]
    fn background_pictures_are_placed_sized_and_repeated() {
        let bg = |w: i32, h: i32, style: &str| shot(&format!("<style>#b {{ background: #00f {DOT}; {style} }}</style><div id=b class=a style='left:0;top:0;width:{w}px;height:{h}px'></div>"));
        // Tiled over the whole box by default.
        bg(100, 100, "").is(&[(5, 5, RED), (50, 50, RED), (95, 95, RED), (105, 50, WHITE)]);
        let s = bg(100, 100, "background-repeat:no-repeat");
        s.is(&[(5, 5, RED), (15, 5, BLUE), (5, 15, BLUE)]);
        bg(100, 100, "background-repeat:repeat-x").is(&[(95, 5, RED), (5, 15, BLUE)]);
        bg(100, 100, "background-repeat:repeat-y").is(&[(5, 95, RED), (15, 5, BLUE)]);
        let s = bg(100, 100, "background-repeat:no-repeat;background-position:20px 30px");
        s.is(&[(25, 35, RED), (15, 35, BLUE), (35, 35, BLUE), (25, 25, BLUE), (25, 45, BLUE)]);
        // A percentage lines up that point of the picture with that point of the box.
        bg(100, 100, "background-repeat:no-repeat;background-position:right bottom").is(&[(95, 95, RED), (85, 95, BLUE), (95, 85, BLUE)]);
        bg(100, 100, "background-repeat:no-repeat;background-position:center").is(&[(50, 50, RED), (42, 50, BLUE), (58, 50, BLUE)]);
        bg(100, 100, "background-repeat:no-repeat;background-position:50% 100%").is(&[(50, 95, RED), (50, 85, BLUE)]);
        bg(100, 100, "background-repeat:no-repeat;background-position:right 20px top 10px").is(&[(75, 15, RED), (85, 15, BLUE), (75, 5, BLUE)]);
        // Sizes.
        bg(100, 100, "background-repeat:no-repeat;background-size:50px 30px").is(&[(45, 25, RED), (55, 25, BLUE), (45, 35, BLUE)]);
        bg(100, 100, "background-repeat:no-repeat;background-size:40px").is(&[(35, 35, RED), (45, 35, BLUE), (35, 45, BLUE)]);
        bg(100, 100, "background-repeat:no-repeat;background-size:50% 100%").is(&[(45, 95, RED), (55, 95, BLUE)]);
        bg(200, 100, "background-repeat:no-repeat;background-size:contain").is(&[(95, 95, RED), (105, 50, BLUE)]);
        bg(200, 100, "background-repeat:no-repeat;background-size:cover").is(&[(5, 5, RED), (195, 95, RED)]);
        // In the shorthand, the size follows the position after a slash.
        let s = shot(&format!("<style>#b {{ background: {DOT} 10px 20px / 30px 40px no-repeat #00f }}</style>{}", "<div id=b class=a style='left:0;top:0;width:100px;height:100px'></div>"));
        s.is(&[(15, 25, RED), (35, 55, RED), (5, 25, BLUE), (45, 25, BLUE), (15, 65, BLUE), (15, 15, BLUE)]);
        // Places are measured from the padding edge unless background-origin says otherwise.
        let edge = "border:10px solid transparent;padding:10px;background-repeat:no-repeat;background-color:transparent";
        bg(60, 60, edge).is(&[(15, 15, RED), (5, 5, WHITE), (25, 25, WHITE)]);
        bg(60, 60, &format!("{edge};background-origin:content-box")).is(&[(25, 25, RED), (15, 15, WHITE)]);
        bg(60, 60, &format!("{edge};background-origin:border-box")).is(&[(5, 5, RED), (15, 15, WHITE)]);
        // A picture as an element is drawn at the size asked.
        let s = shot(&format!("<img style='display:block' width=50 height=30 src=\"{}\">", &DOT[5..DOT.len() - 2]));
        s.is(&[(45, 25, RED), (55, 25, WHITE), (45, 35, WHITE)]);
    }

    #[test]
    fn backgrounds_are_clipped_to_the_box_named() {
        let b = |style: &str| shot(&at(0, 0, 40, 40, &format!("border:10px solid transparent;padding:10px;background-color:#f00;{style}")));
        // Under the border too, unless told otherwise.
        b("").is(&[(5, 5, RED), (15, 15, RED), (40, 40, RED), (85, 40, WHITE)]);
        b("background-clip:padding-box").is(&[(5, 5, WHITE), (15, 15, RED), (40, 40, RED)]);
        b("background-clip:content-box").is(&[(5, 5, WHITE), (15, 15, WHITE), (25, 25, RED), (40, 40, RED)]);
        // The page's background covers the whole window, whether set on the root or on the body.
        shot("<body style='background:#f00'><p>x").is(&[(390, 290, RED), (5, 5, RED)]);
        shot("<html style='background:#00f'><body style='background:#f00;height:50px'>").is(&[(390, 290, BLUE), (5, 5, RED), (5, 60, BLUE)]);
    }

    #[test]
    fn scrolling_moves_all_but_what_is_fixed() {
        let html = "<div style='height:100px'></div><div style='width:50px;height:50px;background:#f00'></div><div style='height:1000px'></div>\
            <div style='position:fixed;left:200px;top:10px;width:50px;height:50px;background:#00f'></div>";
        scrolled(html, 0.0).is(&[(25, 125, RED), (25, 25, WHITE), (225, 35, BLUE)]);
        scrolled(html, 100.0).is(&[(25, 25, RED), (25, 125, WHITE), (225, 35, BLUE)]);
        // A sticky box scrolls until it reaches its place and then stays there.
        let html = "<div style='height:100px'></div><div style='position:sticky;top:10px;width:50px;height:50px;background:#f00'></div><div style='height:1000px'></div>";
        scrolled(html, 0.0).is(&[(25, 125, RED)]);
        scrolled(html, 50.0).is(&[(25, 75, RED), (25, 125, WHITE)]);
        scrolled(html, 300.0).is(&[(25, 35, RED), (25, 5, WHITE), (25, 65, WHITE)]);
    }

    #[test]
    fn text_is_painted_in_its_colour_with_its_lines() {
        let reddish = |s: &Shot, x0: usize, y0: usize, x1: usize, y1: usize| (y0..y1).flat_map(|y| (x0..x1).map(move |x| (x, y))).filter(|&(x, y)| matches!(s.px(x, y), (r, g, b) if r > 200 && g < 60 && b < 60)).count();
        /// The longest unbroken run of red in any row.
        fn run(s: &Shot) -> usize {
            (0..100).map(|y| (0..400).fold((0, 0), |(best, cur), x| if s.px(x, y) == RED { (best.max(cur + 1), cur + 1) } else { (best, 0) }).0).max().unwrap()
        }
        let line = |style: &str| shot(&format!("<div style='font:40px sans-serif;color:#f00;{style}'>HHHHHH</div>"));
        let s = line("");
        assert!(reddish(&s, 0, 0, 200, 60) > 200);
        assert!(!s.inked(0, 70, 400, 300));
        assert!(run(&s) < 60, "{}", run(&s));
        assert_eq!(reddish(&line("color:#00f"), 0, 0, 400, 60), 0);
        assert_eq!(reddish(&line("visibility:hidden"), 0, 0, 400, 60), 0);
        // A line under, over or through the text runs the whole width of it.
        for deco in ["underline", "overline", "line-through"] {
            let s = line(&format!("padding-top:10px;text-decoration:{deco}"));
            assert!(run(&s) > 100, "{deco}: {}", run(&s));
        }
        // Aligned to the right, the ink is at the right.
        let s = line("text-align:right");
        assert!(!s.inked(0, 0, 150, 60) && s.inked(300, 0, 400, 60));
        let s = line("text-align:center");
        assert!(!s.inked(0, 0, 80, 60) && !s.inked(320, 0, 400, 60) && s.inked(150, 0, 250, 60));
        // List items have their markers in the gutter; none when the list says so.
        let s = shot("<ul style='margin:0;font:20px sans-serif'><li>HH</ul>");
        assert!(s.inked(0, 0, 38, 30) && s.inked(40, 0, 80, 30));
        let s = shot("<ul style='margin:0;font:20px sans-serif;list-style:none'><li>HH</ul>");
        assert!(!s.inked(0, 0, 38, 30) && s.inked(40, 0, 80, 30));
        let s = shot("<ol style='margin:0;font:20px sans-serif'><li>HH</ol>");
        assert!(s.inked(0, 0, 38, 30));
    }

    #[test]
    fn table_borders_are_shared_when_collapsed() {
        let table = |style: &str| shot(&format!("<table style='border-spacing:0;{style}'><tr><td style='border:4px solid #f00;width:50px;height:50px;padding:0'></td><td style='border:4px solid #f00;width:50px;height:50px;padding:0'></td></table>"));
        // Apart, each cell has its own borders: four lines across a row of two cells.
        assert_eq!(table("").count(30, 0, 400, RED), 16);
        // Collapsed, neighbours share one: three lines.
        assert_eq!(table("border-collapse:collapse").count(30, 0, 400, RED), 12);
        // Spacing between cells shows the table's background, and lies around the outside too.
        let s = shot("<table style='border-spacing:10px;background:#00f'><tr><td style='background:#f00;width:50px;height:50px;padding:0'></td><td style='background:#f00;width:50px;height:50px;padding:0'></td></table>");
        s.is(&[(5, 30, BLUE), (30, 30, RED), (65, 30, BLUE), (90, 30, RED), (125, 30, BLUE), (135, 30, WHITE), (30, 5, BLUE), (30, 65, BLUE)]);
    }

    #[test]
    #[ignore = "hue, saturation, color and luminosity are painted as normal: see the report"]
    fn blends_that_keep_hue_or_lightness() {
        // Compositing and Blending 1, section 10.2: the non-separable modes.
        let mix = |behind: &str, over: &str, mode: &str| shot(&format!("{}{}", at(0, 0, 50, 50, &format!("background:{behind}")), at(0, 0, 50, 50, &format!("background:{over};mix-blend-mode:{mode}"))));
        mix("#f00", "#000", "luminosity").near(2, &[(25, 25, BLACK)]);
        mix("#f00", "#808080", "color").near(2, &[(25, 25, (77, 77, 77))]);
        mix("#f00", "#808080", "saturation").near(2, &[(25, 25, (77, 77, 77))]);
        mix("#808080", "#f00", "hue").near(2, &[(25, 25, (128, 128, 128))]);
    }

    #[test]
    #[ignore = "a placed box with z-index: auto is painted as a stacking context: see the report"]
    fn a_placed_box_without_a_z_index_makes_no_stacking_context() {
        // CSS 2.2, 9.9.1 and appendix E: with z-index: auto the box makes no stacking context,
        // so its child of z-index 999 takes part in the outer context and is above the box of z-index 2.
        let s = shot(&format!("<div class=a style='left:0;top:0'>{}</div>{}", at(0, 0, 60, 60, "background:#f00;z-index:999"), at(30, 30, 60, 60, "background:#00f;z-index:2")));
        s.is(&[(45, 45, RED)]);
    }

    #[test]
    fn see_through_boxes_cast_shadows() {
        // Backgrounds 3, 6.1.1: the shadow is drawn outside the border edge only, whatever the box's background.
        let s = shot(&at(50, 50, 50, 50, "box-shadow:0 0 0 10px #f00"));
        s.is(&[(75, 75, WHITE), (45, 75, RED)]);
    }

    #[test]
    fn a_line_under_text_has_the_colour_of_the_box_that_asked() {
        // CSS 2.2, 16.3.1: the colour of the decoration stays that of the decorating box, whatever the colour of its descendants.
        let s = shot("<div style='font:40px sans-serif;color:#f00;text-decoration:underline'><span style='color:#00f'>HHHHHH</span></div>");
        assert!((0..100).any(|y| s.count(y, 0, 400, RED) > 100));
    }

    /// Text in a font whose letters are squares, half an em wide with a twentieth of one free on either side.
    fn squares(style: &str, text: &str) -> Shot {
        shot(&format!("<style>@font-face {{ font-family: even; src: url({}) }}</style><div style='font:10px/20px even;{style}'>{text}</div>", crate::fontkit::even()))
    }

    #[test]
    fn the_colours_of_a_pixel_are_apart_only_over_what_is_known() {
        use crate::raster::{WAY, Way};
        let coloured = |s: &Shot| (0..20).any(|y| (0..40).any(|x| { let p = s.px(x, y); p.0 != p.1 || p.1 != p.2 }));
        assert_eq!(coloured(&squares("", "aaa")), WAY != Way::Plain);
        // What is faded, or painted on a canvas of its own, is mixed with what is behind it only later.
        for style in ["opacity:.99", "transform:rotate(5deg);transform-origin:0 0", "filter:blur(0)"] {
            let s = squares(style, "aaa");
            assert!(s.inked(0, 0, 40, 20) && !coloured(&s), "{style}");
        }
        // The middle of a stroke has just the colour asked for.
        let s = squares("color:#00f", "a");
        assert_eq!(s.px(2, 10), BLUE);
    }

    #[test]
    fn the_colours_of_pixels_are_mixed_each_by_its_own_part() {
        use super::{Color, blend_apart};
        let (c, paper) = (Color { r: 255, g: 0, b: 64, a: 255 }, 0xFF10_2030);
        let cov: Vec<u8> = (0..6).flat_map(|i| [32, i * 5, 0, 0]).collect();
        let mut px = vec![paper; 6];
        blend_apart(&mut px, c, &cov);
        for (i, p) in px.iter().enumerate() {
            assert_eq!(*p, 0xFF10_0040 | (0x20 * (32 - i as u32 * 5) >> 5) << 8, "{i}");
        }
        blend_apart(&mut px, Color { a: 127, ..c }, &[0, 0, 32, 0].repeat(6));
        assert_eq!(px[0] >> 16, 0xFF87, "half see-through");
    }

    #[test]
    fn letters_stand_at_quarters_of_a_pixel() {
        // The first is where the line starts, the second half a pixel further than a whole one.
        let s = squares("font-size:11px;color:#000", "aa");
        let light = |x: usize| { let p = s.px(x, 10); p.0 as u32 + p.1 as u32 + p.2 as u32 };
        assert_ne!((light(0), light(4)), (light(5), light(9)));
        assert_ne!((light(0), light(4)), (light(6), light(10)));
    }

    #[test]
    fn the_line_under_text_is_where_other_browsers_have_it() {
        // A tenth of the size thick, and half of that, or a pixel, below the baseline, which is 16 of 20 down.
        let s = squares("font-size:20px;line-height:20px;color:#f00;text-decoration:underline", "<span style=color:#00f>aa</span>");
        assert_eq!(s.bounds(RED), Some((0, 17, 20, 2)));
        let s = squares("font-size:16px;line-height:16px;color:#f00;text-decoration:underline", "<span style=color:#00f>aa</span>");
        assert_eq!(s.bounds(RED).map(|b| (b.1, b.3)), Some((14, 1)));
    }

    #[test]
    fn sides_of_a_border_in_one_colour_have_no_seam() {
        let all = |s: &Shot, x0: usize, y0: usize, x1: usize, y1: usize| (y0..y1).all(|y| s.count(y, x0, x1, BLACK) == x1 - x0);
        // Two sides of a box of nothing, over another colour.
        let s = shot(&at(0, 0, 60, 60, "background:#ff0;border:solid #000;border-width:0 20px 20px 0"));
        assert!(all(&s, 60, 0, 80, 80) && all(&s, 0, 60, 80, 80));
        // Where one side is of another colour, the others still meet without one.
        let s = shot(&at(0, 0, 60, 60, "background:#ff0;border:20px solid #000;border-bottom-color:#f00"));
        assert!(all(&s, 0, 0, 100, 20) && all(&s, 0, 20, 20, 80) && all(&s, 80, 20, 100, 80));
        s.is(&[(50, 90, RED), (2, 90, BLACK), (97, 90, BLACK), (18, 97, RED)]);
    }

    #[test]
    fn margins_in_the_root_element_stay_in_it() {
        // CSS 2.2, 8.3.1: margins of the root element's box do not collapse.
        let s = shot("<style>html { margin: 20px 0 0; border-top: 0; background: #ff0 } body { margin: 40px 0 0 } p { margin: 0; height: 10px; background: #f00 }</style><p></p>");
        assert_eq!(s.bounds(RED), Some((0, 60, 400, 10)));
    }

    #[test]
    fn inset_shadows_lie_inside_the_box() {
        // Backgrounds 3, 6.1.2: an inner shadow is drawn inside the padding edge, over the background.
        let s = shot(&at(50, 50, 50, 50, "background:#00f;box-shadow:inset 0 0 0 10px #f00"));
        s.is(&[(55, 75, RED), (75, 75, BLUE), (45, 75, WHITE)]);
        let s = shot(&at(50, 50, 50, 50, "background:#00f;box-shadow:inset 20px 0 0 0 #f00"));
        s.is(&[(60, 75, RED), (80, 75, BLUE), (95, 75, BLUE)]);
    }

    #[test]
    fn form_controls_are_drawn_as_what_they_are() {
        let (edge, on) = ((118, 118, 118), (0, 117, 255));
        // A box to tick: white inside its edge, and filled with a white tick in it once ticked.
        let s = shot("<input type=checkbox style='display:block;margin:0'>");
        s.is(&[(0, 0, edge), (2, 2, WHITE), (6, 6, WHITE)]);
        let s = shot("<input type=checkbox checked style='display:block;margin:0'>");
        s.is(&[(0, 0, on), (2, 2, on), (10, 10, on)]);
        assert!(s.count(8, 1, 12, on) < 11, "its tick");
        // A radio button is round, with a dot in it when it is the one chosen.
        let s = shot("<input type=radio style='display:block;margin:0'>");
        s.is(&[(0, 0, WHITE), (6, 6, WHITE)]);
        assert!(s.count(6, 0, 3, WHITE) < 3, "its ring");
        let s = shot("<input type=radio checked style='display:block;margin:0'>");
        s.is(&[(0, 0, WHITE), (6, 6, on)]);
        // A slider: its thumb a quarter of the way along, and the track filled as far as the thumb.
        let s = shot("<input type=range value=25 style='display:block;margin:0;width:200px;height:16px'>");
        s.is(&[(54, 8, on), (54, 2, on), (20, 8, on), (20, 2, WHITE), (150, 8, (239, 239, 239)), (150, 2, WHITE), (70, 8, (239, 239, 239))]);
        let s = shot("<input type=range min=10 max=20 value=20 style='display:block;margin:0;width:200px;height:16px'>");
        s.is(&[(192, 8, on), (150, 8, on)]);
        // The colour a colour control holds is shown in it.
        let s = shot("<input type=color value='#00ff00' style='display:block;margin:0'>");
        s.is(&[(0, 0, edge), (5, 5, LIME)]);
        // A list that drops down has an arrow at its right, in the colour of its text.
        let s = shot("<select style='display:block;margin:0;width:100px;color:#f00'></select>");
        let arrow = s.bounds(RED).expect("an arrow");
        assert!(arrow.0 > 75 && arrow.0 + arrow.2 <= 100 && arrow.2 >= 6 && arrow.3 >= 3, "{arrow:?}");
    }

    #[test]
    fn round_gradients_reach_as_far_as_they_are_told() {
        // Red inside the shape, blue outside it, in a box 200 by 100 with the centre at (30, 50).
        let round = |shape: &str| shot(&at(0, 0, 200, 100, &format!("background:radial-gradient({shape} at 30px 50px, #f00 100%, #00f 100%)")));
        // A circle to the nearest side: 30 across to the left edge.
        round("circle closest-side").is(&[(30, 50, RED), (30, 24, RED), (30, 16, BLUE), (56, 50, RED), (64, 50, BLUE)]);
        // To the farthest side: 170 to the right edge.
        round("circle farthest-side").is(&[(195, 50, RED), (198, 98, BLUE), (198, 2, BLUE)]);
        // To the nearest corner, which is 58.3 away; and to the farthest, which holds the whole box.
        round("circle closest-corner").is(&[(84, 50, RED), (92, 50, BLUE), (2, 2, RED), (30, 99, RED)]);
        round("circle farthest-corner").is(&[(198, 98, RED), (198, 2, RED)]);
        round("circle").is(&[(198, 98, RED)]);
        // An ellipse touches the nearest sides in each direction: 30 across and 50 up and down.
        round("ellipse closest-side").is(&[(30, 4, RED), (56, 50, RED), (64, 50, BLUE), (50, 90, BLUE), (50, 80, RED)]);
        round("ellipse farthest-side").is(&[(195, 50, RED), (30, 4, RED), (170, 90, BLUE)]);
        // Through a corner, an ellipse of the same shape as the one that touches the sides.
        round("ellipse closest-corner").is(&[(2, 2, RED), (70, 50, RED), (76, 50, BLUE)]);
        round("farthest-corner").is(&[(198, 50, RED), (198, 2, RED), (198, 98, RED)]);
        // Radii given outright, about the middle of the box.
        let s = shot(&at(0, 0, 200, 100, "background:radial-gradient(40px 20px at 50% 50%, #f00 100%, #00f 100%)"));
        s.is(&[(136, 50, RED), (144, 50, BLUE), (100, 66, RED), (100, 74, BLUE)]);
        let s = shot(&at(0, 0, 200, 100, "background:radial-gradient(circle 40px at right 50px top 50px, #f00 100%, #00f 100%)"));
        s.is(&[(150, 50, RED), (150, 14, RED), (150, 6, BLUE), (106, 50, BLUE), (186, 50, RED)]);
    }

    #[test]
    fn gradients_go_to_corners_turn_and_repeat() {
        // Towards a corner, the half-way line runs through the two other corners.
        let s = shot(&at(0, 0, 200, 100, "background:linear-gradient(to top right, #f00 50%, #00f 50%)"));
        s.is(&[(20, 60, RED), (100, 70, RED), (100, 30, BLUE), (180, 40, BLUE), (10, 95, RED), (190, 5, BLUE), (40, 30, RED), (160, 70, BLUE)]);
        let s = shot(&at(0, 0, 200, 100, "background:linear-gradient(to bottom left, #f00 50%, #00f 50%)"));
        s.is(&[(20, 60, BLUE), (180, 40, RED)]);
        // A quarter of a turn, begun pointing right and going clockwise: the lower right quarter.
        let s = shot(&at(0, 0, 100, 100, "background:conic-gradient(from 90deg, #f00 25%, #00f 25%)"));
        s.is(&[(75, 75, RED), (25, 75, BLUE), (75, 25, BLUE), (25, 25, BLUE)]);
        let s = shot(&at(0, 0, 100, 100, "background:conic-gradient(at 25% 25%, #f00 90deg, #00f 90deg)"));
        s.is(&[(60, 10, RED), (60, 60, BLUE), (10, 10, BLUE), (30, 5, RED), (90, 20, RED)]);
        // Stripes that begin again every twenty pixels.
        let s = shot(&at(0, 0, 200, 50, "background:repeating-linear-gradient(to right, #f00, #f00 10px, #00f 10px, #00f 20px)"));
        s.is(&[(5, 25, RED), (15, 25, BLUE), (25, 25, RED), (35, 25, BLUE), (185, 25, RED), (195, 25, BLUE)]);
        let s = shot(&at(0, 0, 200, 100, "background:repeating-radial-gradient(circle at 100px 50px, #f00, #f00 10px, #00f 10px, #00f 20px)"));
        s.is(&[(100, 50, RED), (115, 50, BLUE), (125, 50, RED), (135, 50, BLUE), (100, 75, RED)]);
    }

    #[test]
    fn what_is_behind_a_box_is_filtered_through_it() {
        let s = shot(&format!("{}{}", at(0, 0, 100, 100, "background:#00f"), at(25, 25, 50, 50, "backdrop-filter:invert(1)")));
        s.is(&[(50, 50, YELLOW), (27, 27, YELLOW), (10, 10, BLUE), (80, 50, BLUE)]);
        // Only inside the box's rounded edge.
        let s = shot(&format!("{}{}", at(0, 0, 100, 100, "background:#00f"), at(25, 25, 50, 50, "backdrop-filter:invert(1);border-radius:25px")));
        s.is(&[(50, 50, YELLOW), (27, 27, BLUE), (72, 72, BLUE), (50, 27, YELLOW)]);
        // Blurred, an edge behind it is neither one colour nor the other; beside the box it stays sharp.
        let s = shot(&format!("{}{}{}", at(0, 0, 50, 100, "background:#f00"), at(50, 0, 50, 100, "background:#00f"), at(25, 25, 50, 50, "backdrop-filter:blur(8px)")));
        let (r, _, b) = s.px(50, 50);
        assert!(r > 60 && b > 60, "{r} {b}");
        s.is(&[(49, 10, RED), (50, 10, BLUE), (49, 90, RED), (50, 90, BLUE)]);
    }

    #[test]
    fn a_background_may_show_only_through_the_letters() {
        let s = shot("<div style='font:bold 60px sans-serif;background:#f00;-webkit-background-clip:text;background-clip:text;color:transparent'>HHHH</div>");
        let (red, white) = (s.count(35, 0, 400, RED), s.count(35, 0, 400, WHITE));
        assert!(red > 20 && white > 200, "{red} red and {white} white in a row through the letters");
        let b = s.bounds(RED).unwrap();
        assert!(b.2 < 300 && b.3 < 60, "nothing of it outside them: {b:?}");
    }

    #[test]
    fn a_mask_lets_the_colour_through_where_its_picture_is_solid() {
        const DISC: &str = "url(\"data:image/svg+xml,<svg xmlns='http://www.w3.org/2000/svg' width='10' height='10'><circle cx='5' cy='5' r='5'/></svg>\")";
        let s = shot(&format!("<style>.m {{ mask-image: {DISC} }}</style><div class='a m' style='left:0;top:0;width:40px;height:40px;background-color:#00f'></div>"));
        s.is(&[(20, 20, BLUE), (20, 3, BLUE), (2, 2, WHITE), (37, 37, WHITE)]);
        // The picture is made as large as fits and put in the middle; with no background colour it is the text's.
        let s = shot(&format!("<style>.m {{ mask-image: {DISC} }}</style><div class='a m' style='left:0;top:0;width:80px;height:40px;color:#f00'></div>"));
        s.is(&[(40, 20, RED), (24, 20, RED), (56, 20, RED), (10, 20, WHITE), (70, 20, WHITE), (22, 2, WHITE)]);
    }

    #[test]
    fn borders_that_look_carved_are_darker_on_one_side() {
        let light = |c: Rgb| c.0 as u32 + c.1 as u32 + c.2 as u32;
        let sides = |style: &str| {
            let s = shot(&at(0, 0, 80, 80, &format!("border:10px {style} #969696")));
            // The outer and the inner half of the left side, and of the right.
            [s.px(2, 50), s.px(7, 50), s.px(97, 50), s.px(92, 50), s.px(50, 2), s.px(50, 97)].map(light)
        };
        // Pressed in: dark above and to the left. Standing out: the other way round.
        let [left, left_in, right, right_in, top, bottom] = sides("inset");
        assert!(left == left_in && right == right_in && left == top && right == bottom && left < right, "inset");
        let [left, _, right, _, top, bottom] = sides("outset");
        assert!(left == top && right == bottom && left > right, "outset");
        // A groove is pressed in on its outer half and stands out on its inner; a ridge is the reverse.
        let [left, left_in, right, right_in, ..] = sides("groove");
        assert!(left < left_in && right > right_in && left == right_in, "groove");
        let [left, left_in, right, right_in, ..] = sides("ridge");
        assert!(left > left_in && right < right_in && left == right_in, "ridge");
    }

    #[test]
    fn a_picture_is_fitted_into_its_box_as_asked() {
        // A red square of ten pixels in a box 100 by 50.
        let src = DOT.trim_start_matches("url(\"").trim_end_matches("\")");
        let fit = |how: &str| shot(&format!("<img src=\"{src}\" style='display:block;width:100px;height:50px;object-fit:{how}'>"));
        fit("fill").is(&[(2, 2, RED), (97, 47, RED), (50, 25, RED)]);
        // Whole, and as large as will fit: 50 square in the middle.
        fit("contain").is(&[(50, 25, RED), (27, 2, RED), (72, 47, RED), (22, 25, WHITE), (78, 25, WHITE)]);
        // Covering the box, with what does not fit cut away.
        fit("cover").is(&[(2, 2, RED), (97, 47, RED)]);
        let s = fit("cover");
        assert!(!s.inked(0, 50, 400, 300), "none of it is seen outside its box");
        // Its own size, in the middle.
        fit("none").is(&[(50, 25, RED), (46, 21, RED), (54, 29, RED), (42, 25, WHITE), (58, 25, WHITE), (50, 17, WHITE)]);
        // Made smaller if it must be, but never larger.
        fit("scale-down").is(&[(50, 25, RED), (42, 25, WHITE), (58, 25, WHITE)]);
        let small = shot(&format!("<img src=\"{src}\" style='display:block;width:8px;height:4px;object-fit:scale-down'>"));
        small.is(&[(4, 2, RED), (1, 2, WHITE), (6, 2, WHITE)]);
    }

    #[test]
    fn the_background_of_the_body_covers_the_whole_window() {
        // CSS Backgrounds 3, 2.11.2: with none on the root element, the body's background is the canvas's.
        let s = shot("<body style='background:linear-gradient(to right, #f00 50%, #00f 50%);height:10px'>");
        s.is(&[(10, 5, RED), (390, 5, BLUE), (10, 290, RED), (390, 290, BLUE), (190, 150, RED), (210, 150, BLUE)]);
        let s = shot(&format!("<style>body {{ background: {DOT} no-repeat 20px 30px #00f; height: 10px }}</style><body>"));
        s.is(&[(25, 35, RED), (5, 5, BLUE), (35, 35, BLUE), (300, 250, BLUE)]);
        // Also where neither it nor the root has any height to place the image against.
        let s = shot(&format!("<style>body {{ margin: 0; height: 0; background: {DOT} no-repeat 20px 30px #00f }}</style><body>"));
        s.is(&[(25, 35, RED), (5, 5, BLUE), (35, 35, BLUE), (300, 250, BLUE)]);
    }

    #[test]
    fn text_casts_its_shadows_under_itself() {
        // CSS Text Decoration 3, 4. The letters are hidden by being see-through; what is left is their shadows.
        let count = |css: &str, c: (u8, u8, u8), rows: std::ops::Range<usize>| {
            let s = shot(&format!("<body style='margin:0;font:40px monospace;{css}'>MMMM"));
            rows.flat_map(|y| (0..200).map(move |x| (x, y))).filter(|&(x, y)| s.px(x, y) == c).count()
        };
        let red = (255, 0, 0);
        assert_eq!(count("color:transparent", red, 0..300), 0);
        let near = count("color:transparent;text-shadow:0 0 #f00", red, 0..60);
        assert!(near > 100, "{near}");
        // Moved down whole, and nothing left where it was.
        assert_eq!(count("color:transparent;text-shadow:0 100px #f00", red, 100..160), near);
        assert_eq!(count("color:transparent;text-shadow:0 100px #f00", red, 0..60), 0);
        // The text is over its shadow, and the first shadow is over the second.
        assert_eq!(count("color:#00f;text-shadow:0 0 #f00", red, 0..60), 0);
        assert_eq!(count("color:transparent;text-shadow:0 0 #0f0, 0 0 #f00", red, 0..60), 0);
        // Without a colour it has that of the text, also where the text is of a box inside.
        let s = |inner: &str| shot(&format!("<body style='margin:0;font:40px monospace;color:#00f;text-shadow:0 100px'><span style='{inner}'>MMMM</span>"));
        let has = |s: &Shot, c: (u8, u8, u8)| (100..160).any(|y| (0..200).any(|x| s.px(x, y) == c));
        assert!(has(&s(""), (0, 0, 255)) && has(&s("color:#f00"), red) && !has(&s("color:#f00"), (0, 0, 255)));
        // Blurred it is fainter and reaches further.
        let soft = shot("<body style='margin:0;font:40px monospace;color:transparent;text-shadow:0 100px 12px #f00'>MMMM");
        assert!(!has(&soft, red));
        assert!((100..160).any(|y| { let p = soft.px(50, y); p.0 == 255 && p.1 < 230 }));
    }

    /// A page's text in a font whose A is a red square with the colour of the text on its left, and whose B is plain.
    fn coloured(css: &str, body: &str) -> Shot {
        use crate::fontkit::{colr0, cpal, font};
        let data = font(&['A', 'B', ' '], 1, |g| if g == 4 { 500 } else { 1000 }, &[(b"CPAL", cpal(&[[255, 0, 0, 255]])), (b"COLR", colr0(1, &[(1, 0), (4, 0xFFFF)]))]);
        shot(&format!("<style>@font-face {{ font-family: made; src: url(data:font/ttf;base64,{}) }} body {{ margin: 0; font: 40px/40px made; color: #00f }} {css}</style>{body}", crate::socket::base64(&data)))
    }

    #[test]
    fn letters_in_colour_keep_it_where_the_text_is_not_only_a_shape() {
        // Upwards from 4 to 32, from 2 to 38; the left part is to 18.
        let s = coloured("", "<div>AB</div>");
        s.is(&[(10, 20, BLUE), (30, 20, RED), (60, 20, BLUE), (1, 20, WHITE)]);
        // As see-through as the text is, and not there at all if that is.
        let s = coloured("div { color: rgb(0 0 255 / 0.5) }", "<div>A</div>");
        s.near(2, &[(10, 20, (127, 127, 255)), (30, 20, (255, 127, 127))]);
        coloured("div { color: transparent }", "<div>A</div>").is(&[(10, 20, WHITE), (30, 20, WHITE)]);
        // A shadow is all of one colour, and so is what shows of a background.
        let s = coloured("div { text-shadow: 0 50px #0f0 }", "<div>A</div>");
        s.is(&[(30, 20, RED), (10, 70, LIME), (30, 70, LIME)]);
        let s = coloured("div { background: #0f0; background-clip: text; color: transparent }", "<div>A</div>");
        s.is(&[(10, 20, LIME), (30, 20, LIME), (1, 20, WHITE)]);
        // In a drawing and on a canvas they are the same, whether filled or stroked.
        let s = coloured("", "<svg width=100 height=100 style='display: block'><text x=0 y=32 fill=blue>A</text><text x=50 y=32 fill=none stroke=lime>A</text></svg>");
        s.near(2, &[(30, 20, RED), (80, 20, RED)]);
        let s = coloured("", "<canvas id=c width=100 height=100 style='display: block'></canvas><p style='position: absolute; top: 200px'>A</p><script>document.body.offsetWidth; const x = c.getContext('2d'); x.font = '40px made'; x.fillStyle = 'blue'; x.fillText('A', 0, 32)</script>");
        s.near(2, &[(10, 20, BLUE), (30, 20, RED)]);
    }
}
