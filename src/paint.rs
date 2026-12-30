//! Software rasteriser and painter. Paints the laid-out box tree straight
//! into a pixel buffer in CSS painting order, with no intermediate display list.

use crate::css::*;
use crate::font::Fonts;
use crate::layout::*;
use crate::style::Style;

pub struct Canvas {
    pub w: usize,
    pub h: usize,
    /// 0x00RRGGBB per pixel.
    pub px: Vec<u32>,
    clip: (i32, i32, i32, i32),
}

#[inline]
fn blend(dst: u32, c: Color, a: u32) -> u32 {
    if a >= 255 {
        return ((c.r as u32) << 16) | ((c.g as u32) << 8) | c.b as u32;
    }
    let ia = 255 - a;
    let r = ((c.r as u32) * a + ((dst >> 16) & 0xFF) * ia + 127) / 255;
    let g = ((c.g as u32) * a + ((dst >> 8) & 0xFF) * ia + 127) / 255;
    let b = ((c.b as u32) * a + (dst & 0xFF) * ia + 127) / 255;
    (r << 16) | (g << 8) | b
}

impl Canvas {
    pub fn new(w: usize, h: usize) -> Canvas {
        Canvas { w, h, px: vec![0x00FF_FFFF; w * h], clip: (0, 0, w as i32, h as i32) }
    }
    pub fn clear(&mut self, c: Color) {
        let v = blend(0x00FF_FFFF, c, c.a as u32);
        self.px.fill(v);
    }
    pub fn set_clip(&mut self, x0: f32, y0: f32, x1: f32, y1: f32) -> (i32, i32, i32, i32) {
        let old = self.clip;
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
    pub fn image(&mut self, img: &Image, dx: f32, dy: f32, dw: f32, dh: f32) {
        if img.w == 0 || img.h == 0 || dw <= 0.0 || dh <= 0.0 {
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
    /// Translation from document to canvas coordinates.
    pub ox: f32,
    pub oy: f32,
    /// Scroll offset, added back for fixed-position boxes so they stay put in the viewport.
    pub scroll: f32,
    pub in_fixed: bool,
}

const BG: u8 = 0;
const FLOATS: u8 = 1;
const INLINE: u8 = 2;

impl<'a> Painter<'a> {
    pub fn paint(&mut self, root: &LBox) {
        self.ctx(root, true);
    }

    fn visible(&self, y0: f32, y1: f32) -> bool {
        y1 + self.oy >= -64.0 && y0 + self.oy <= self.canvas.h as f32 + 64.0
    }

    fn borders(&mut self, st: &Style, r: (f32, f32, f32, f32), widths: [f32; 4], edges: (bool, bool)) {
        // Snap the border box to whole pixels so straight edges stay crisp.
        let (x0, y0, x1, y1) = ((r.0 + self.ox).round(), (r.1 + self.oy).round(), (r.2 + self.ox).round(), (r.3 + self.oy).round());
        let mut w = widths.map(|v| if v > 0.0 { v.round().max(1.0) } else { 0.0 });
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
                    let (on, off) = if style == BorderStyle::Dotted { (t, t) } else { (t * 3.0, t * 3.0) };
                    let (a, b) = if horiz { (x0, x1) } else { (y0, y1) };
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

    fn background(&mut self, st: &Style, border: (f32, f32, f32, f32), padding: (f32, f32, f32, f32)) {
        self.canvas.fill_rect(border.0 + self.ox, border.1 + self.oy, border.2 + self.ox, border.3 + self.oy, st.background_color);
        let Some(url) = &st.background_image else { return };
        let Some(img) = (self.images)(url) else { return };
        let (iw, ih) = (img.w as f32, img.h as f32);
        if iw <= 0.0 || ih <= 0.0 {
            return;
        }
        let (pw, ph) = (padding.2 - padding.0, padding.3 - padding.1);
        let (mut area, mut origin) = (border, (padding.0, padding.1));
        let mut extent = (pw, ph);
        if st.background_fixed {
            origin = (-self.ox, -self.oy);
            extent = (self.canvas.w as f32, self.canvas.h as f32);
        }
        let pos = |s: crate::style::Size, room: f32| match s {
            crate::style::Size::Pct(p) => room * p / 100.0,
            crate::style::Size::Px(v) => v,
            crate::style::Size::Calc(v, p) => v + room * p / 100.0,
            _ => 0.0,
        };
        let bx = origin.0 + pos(st.background_position.0, extent.0 - iw);
        let by = origin.1 + pos(st.background_position.1, extent.1 - ih);
        let (rx, ry) = match st.background_repeat {
            BgRepeat::Repeat => (true, true),
            BgRepeat::RepeatX => (true, false),
            BgRepeat::RepeatY => (false, true),
            BgRepeat::NoRepeat => (false, false),
        };
        // Never paint outside the visible canvas.
        area.1 = area.1.max(-self.oy);
        area.3 = area.3.min(-self.oy + self.canvas.h as f32);
        let old = self.canvas.set_clip(area.0 + self.ox, area.1 + self.oy, area.2 + self.ox, area.3 + self.oy);
        let x_start = if rx { bx - ((bx - area.0) / iw).ceil() * iw } else { bx };
        let y_start = if ry { by - ((by - area.1) / ih).ceil() * ih } else { by };
        let mut y = y_start;
        while y < area.3 {
            let mut x = x_start;
            while x < area.2 {
                self.canvas.image(&img, x + self.ox, y + self.oy, iw, ih);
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

    /// Background, borders and replaced content of one box.
    fn decor(&mut self, b: &LBox) {
        let st = &b.style;
        let bb = b.border_box();
        if !self.visible(bb.1, bb.3) || st.visibility != Visibility::Visible {
            return;
        }
        // The root wrapper and the canvas-propagated background are painted separately.
        if b.node != Some(usize::MAX) {
            self.background(st, bb, b.padding_box());
            self.borders(st, bb, b.b, (true, true));
        }
        match &b.kind {
            Kind::Replaced(Replaced::Image(Some(img))) => self.canvas.image(img, b.x + self.ox, b.y + self.oy, b.w, b.h),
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
            _ => {}
        }
        if let Some(m) = &b.marker {
            if let Some(baseline) = first_baseline(b) {
                let font = self.fonts.resolve(&st.font_family, st.font_weight, st.italic);
                let w = self.fonts.measure(font, st.font_size, m);
                let gap = st.font_size * 0.4;
                self.canvas.text(self.fonts, font, st.font_size, b.x - b.p[3] - b.b[3] + self.ox - w - gap + b.p[3] + b.b[3], baseline + self.oy, m, st.color, 0.0);
            }
        }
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
            if c.style.is_positioned() {
                out.push(c);
            } else {
                self.collect_positioned(c, out);
            }
        }
        for l in &b.lines {
            for f in &l.frags {
                if let FragKind::Atomic(a) = &f.kind {
                    if a.style.is_positioned() {
                        out.push(a);
                    } else {
                        self.collect_positioned(a, out);
                    }
                }
            }
        }
    }

    /// Paint a box and its descendants as one layer. `real` is true for
    /// positioned boxes and the root, which also own positioned descendants.
    fn ctx(&mut self, b: &LBox, real: bool) {
        if b.style.position == Position::Fixed && !self.in_fixed {
            self.in_fixed = true;
            self.oy += self.scroll;
            self.ctx(b, real);
            self.oy -= self.scroll;
            self.in_fixed = false;
            return;
        }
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
    }

    fn layer(&mut self, b: &LBox, phase: u8) {
        for c in &b.children {
            if c.style.is_positioned() {
                continue;
            }
            if c.style.float != Float::None {
                if phase == FLOATS {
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
                        self.canvas.text(self.fonts, *font, st.font_size, f.x + self.ox, baseline + self.oy, text, st.color, st.letter_spacing);
                        if st.text_decoration != 0 {
                            let t = (st.font_size / 16.0).round().max(1.0);
                            let (x0, x1) = (f.x + self.ox, f.x + f.w + self.ox);
                            if st.text_decoration & 1 != 0 {
                                let y = (baseline + self.oy + t.max(st.font_size * 0.1)).round();
                                self.canvas.fill_rect(x0, y, x1, y + t, st.color);
                            }
                            if st.text_decoration & 2 != 0 {
                                let y = (f.y + self.oy).round();
                                self.canvas.fill_rect(x0, y, x1, y + t, st.color);
                            }
                            if st.text_decoration & 4 != 0 {
                                let y = (baseline + self.oy - st.font_size * 0.28).round();
                                self.canvas.fill_rect(x0, y, x1, y + t, st.color);
                            }
                        }
                    }
                    FragKind::Atomic(a) => {
                        if !a.style.is_positioned() {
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
