//! Transparency groups that cannot be drawn on a clear surface as if nothing else were there
//! (PDF 32000-1, 11.4): those in which each thing takes the place of the ones before it instead
//! of lying over them (knockout), and those that mix with what is on the page already (not
//! isolated). Such a group is drawn over a copy of what is behind it, and that is taken out of
//! its colours again at the end.

use crate::vector::{colours, Mask, Op, Raster, Source};
use std::rc::Rc;

/// What the surface of a group keeps beside its colours while it is drawn.
pub(super) struct Layer {
    pub knockout: bool,
    /// What was there before the group; nothing for one that is isolated.
    pub behind: Option<Rc<Vec<u8>>>,
    /// How opaque the group is at each pixel without what is behind it, and how much of the pixel
    /// any of its shapes covers. They differ where something see-through was painted.
    alpha: Vec<u8>,
    shape: Vec<u8>,
}

/// How a thing is painted: what lets it through, and how it meets what is there.
pub(super) struct How<'a> {
    pub alpha: f32,
    pub clip: Option<&'a [u8]>,
    pub soft: Option<&'a [u8]>,
    pub blend: Op,
    /// The source is see-through where it is not opaque, and not merely absent there.
    pub faint: bool,
    /// Alpha and the soft mask are part of the shape (`AIS`).
    pub shaped: bool,
}

fn byte(v: f32) -> u8 {
    (v * 255.0 + 0.5) as u8
}

impl Layer {
    pub fn new(t: &mut Raster, behind: Option<Rc<Vec<u8>>>, knockout: bool) -> Layer {
        if let Some(b) = &behind {
            t.px.copy_from_slice(b);
        }
        Layer { knockout, behind, alpha: vec![0; t.w * t.h], shape: vec![0; t.w * t.h] }
    }

    /// Paint one thing (11.4.6): where it covers a pixel, it meets what was there before the
    /// group if that is a knockout group, or else what is there now.
    pub fn paint(&mut self, t: &mut Raster, m: &Mask, src: &Source, how: &How) {
        let color = colours(src);
        for y in 0..m.h {
            for x in 0..m.w {
                let i = (m.y + y) * t.w + m.x + x;
                let through = |mask: Option<&[u8]>| mask.map_or(1.0, |k| k[i] as f32 / 255.0);
                let mut shape = m.cov[y * m.w + x] as f32 / 255.0 * through(how.clip);
                if shape == 0.0 {
                    continue;
                }
                let c = color(m.x + x, m.y + y);
                let mut opaque = 1.0;
                *(if how.shaped { &mut shape } else { &mut opaque }) *= how.alpha * through(how.soft);
                *(if how.faint { &mut opaque } else { &mut shape }) *= c[3];
                let source = shape * opaque;
                let now = &mut t.px[i * 4..i * 4 + 4];
                let under = match (&self.behind, self.knockout) {
                    (_, false) => [now[0], now[1], now[2], now[3]],
                    (Some(b), true) => [b[i * 4], b[i * 4 + 1], b[i * 4 + 2], b[i * 4 + 3]],
                    (None, true) => [0; 4],
                };
                let (ua, na) = (under[3] as f32 / 255.0, now[3] as f32 / 255.0);
                let s = [c[0] / 255.0, c[1] / 255.0, c[2] / 255.0];
                let u = [under[0] as f32 / 255.0, under[1] as f32 / 255.0, under[2] as f32 / 255.0];
                let mixed = if ua > 0.0 && how.blend != Op::SourceOver { how.blend.mix(u, s) } else { s };
                let all = (1.0 - shape) * na + (shape - source) * ua + source;
                for k in 0..3 {
                    let v = (1.0 - shape) * na * now[k] as f32 / 255.0 + (shape - source) * ua * u[k] + source * ((1.0 - ua) * s[k] + ua * mixed[k]);
                    now[k] = if all > 0.0 { byte((v / all).clamp(0.0, 1.0)) } else { 0 };
                }
                now[3] = byte(all.min(1.0));
                let (a, f) = (self.alpha[i] as f32 / 255.0, self.shape[i] as f32 / 255.0);
                self.alpha[i] = byte((1.0 - shape) * a + if self.knockout { 0.0 } else { (shape - source) * a } + source);
                self.shape[i] = byte(f + shape - f * shape);
            }
        }
    }

    /// The group by itself: its colours without what was behind it, each as opaque as the group
    /// is within its shape; and the shape.
    pub fn finish(self, px: &mut [u8]) -> Vec<u8> {
        for (i, p) in px.chunks_exact_mut(4).enumerate() {
            let (alpha, shape) = (self.alpha[i], self.shape[i]);
            if alpha == 0 || shape == 0 {
                p.fill(0);
                continue;
            }
            if let Some(b) = self.behind.as_ref().map(|b| &b[i * 4..i * 4 + 4]).filter(|b| b[3] > 0 && alpha < 255) {
                let more = b[3] as f32 / 255.0 * (255.0 / alpha as f32 - 1.0);
                for k in 0..3 {
                    p[k] = (p[k] as f32 + (p[k] as f32 - b[k] as f32) * more + 0.5).clamp(0.0, 255.0) as u8;
                }
            }
            p[3] = (alpha as u32 * 255 / shape as u32).min(255) as u8;
        }
        self.shape
    }
}
