//! JPEG 2000 pictures (ITU-T T.800, as PDF 32000-1, 7.4.9 has them): a file, and the tiles, bands
//! and blocks it is cut into. What the bits of a block are is worked out in `jpxbits`.

use super::jpxbits::{self, Bits};

/// The most samples a picture may have, and the most groups of blocks (precincts) a tile.
const MOST: usize = 1 << 28;
const MOST_GROUPS: usize = 1 << 20;

pub struct Picture {
    pub w: usize,
    pub h: usize,
    /// How many numbers there are to a pixel, a byte each.
    pub n: usize,
    /// How many bits a number had in the file.
    pub bits: u32,
    pub data: Vec<u8>,
}

#[derive(Clone)]
struct Coding {
    groups: Vec<(u32, u32)>,
    levels: usize,
    /// Blocks are two to this wide and high.
    block: (u32, u32),
    style: u8,
    whole: bool,
}

#[derive(Clone)]
struct Quant {
    /// 0: none; 1: one step for all, halved from band to band; 2: one for each band.
    style: u8,
    guard: u32,
    steps: Vec<(u32, u32)>,
}

/// One component: its samples, and how many pixels of the picture apart they are.
struct Part {
    bits: u32,
    signed: bool,
    dx: usize,
    dy: usize,
}

/// What may be said for the whole picture or for one tile.
#[derive(Clone)]
struct Says {
    order: u8,
    layers: usize,
    mix: bool,
    coding: Vec<Option<Coding>>,
    quant: Vec<Option<Quant>>,
    /// Said for one component, and so not changed by what is said for all.
    own: Vec<(bool, bool)>,
}

/// A number of `n` bytes, the highest first.
fn be(d: &[u8], at: usize, n: usize) -> Option<usize> {
    Some(d.get(at..at.checked_add(n)?)?.iter().fold(0, |v, b| v << 8 | *b as usize))
}

impl Says {
    /// COD, COC, QCD and QCC (A.6.1 to A.6.5).
    fn hear(&mut self, marker: usize, d: &[u8], parts: usize) -> Option<()> {
        let wide = if parts > 256 { 2 } else { 1 };
        match marker {
            0xFF52 => {
                (self.order, self.layers, self.mix) = (*d.get(1)?, be(d, 2, 2)?, *d.get(4)? != 0);
                let c = coding(d[0] & 1 != 0, d.get(5..)?)?;
                self.coding.iter_mut().zip(&self.own).filter(|(_, own)| !own.0).for_each(|(slot, _)| *slot = Some(c.clone()));
            }
            0xFF53 => {
                let part = be(d, 0, wide)?;
                *self.coding.get_mut(part)? = Some(coding(d.get(wide)? & 1 != 0, d.get(wide + 1..)?)?);
                self.own[part].0 = true;
            }
            0xFF5C => {
                let q = quant(d)?;
                self.quant.iter_mut().zip(&self.own).filter(|(_, own)| !own.1).for_each(|(slot, _)| *slot = Some(q.clone()));
            }
            0xFF5D => {
                let part = be(d, 0, wide)?;
                *self.quant.get_mut(part)? = Some(quant(d.get(wide..)?)?);
                self.own[part].1 = true;
            }
            _ => {}
        }
        Some(())
    }
}

fn coding(sized: bool, d: &[u8]) -> Option<Coding> {
    let levels = *d.first()? as usize;
    let block = ((d.get(1)? & 15) as u32 + 2, (d.get(2)? & 15) as u32 + 2);
    if levels > 32 || block.0 > 10 || block.1 > 10 || block.0 + block.1 > 12 {
        return None;
    }
    let groups = (0..=levels).map(|i| if sized { d.get(5 + i).map(|b| ((b & 15) as u32, (b >> 4) as u32)) } else { Some((15, 15)) }).collect::<Option<Vec<_>>>()?;
    // Only at the lowest level may a group be a pixel wide: above it they are halved.
    if groups[1..].iter().any(|g| g.0 == 0 || g.1 == 0) {
        return None;
    }
    Some(Coding { groups, levels, block, style: *d.get(3)?, whole: *d.get(4)? == 1 })
}

fn quant(d: &[u8]) -> Option<Quant> {
    let style = d.first()? & 31;
    let steps = if style == 0 { d[1..].iter().map(|b| ((b >> 3) as u32, 0)).collect() } else { d[1..].chunks_exact(2).map(|b| ((b[0] >> 3) as u32, ((b[0] as u32 & 7) << 8) | b[1] as u32)).collect() };
    Some(Quant { style, guard: (d[0] >> 5) as u32, steps })
}

/// A tree that tells a number for each place of a grid, by the least of those under each node (B.10.2).
struct Tree {
    /// How wide each level is, and where it starts in `nodes`; the grid itself first.
    levels: Vec<(usize, usize)>,
    /// The least a number can be, and whether it is that.
    nodes: Vec<(u32, bool)>,
}

impl Tree {
    fn new(w: usize, h: usize) -> Tree {
        let (mut levels, mut size, mut all) = (Vec::new(), (w, h), 0);
        loop {
            levels.push((size.0, all));
            all += size.0 * size.1;
            if size.0 * size.1 <= 1 {
                break;
            }
            size = (size.0.div_ceil(2), size.1.div_ceil(2));
        }
        Tree { levels, nodes: vec![(0, false); all] }
    }

    /// Is the number at a place less than `than`? Reads only as much as it takes to know.
    fn less(&mut self, x: usize, y: usize, than: u32, bits: &mut Bits) -> bool {
        let (mut low, mut known) = (0, false);
        for (k, &(w, from)) in self.levels.iter().enumerate().rev() {
            let node = &mut self.nodes[from + (y >> k) * w + (x >> k)];
            node.0 = node.0.max(low);
            while node.0 < than && !node.1 {
                if bits.one() {
                    node.1 = true;
                } else {
                    node.0 += 1;
                }
            }
            (low, known) = *node;
        }
        known && low < than
    }
}

/// Passes that are told together: how many, how many there may be, and their bytes.
pub(super) struct Run {
    pub passes: usize,
    most: usize,
    pub bytes: Vec<u8>,
}

pub(super) struct Block {
    x0: usize,
    y0: usize,
    pub w: usize,
    pub h: usize,
    shown: bool,
    /// How many of the highest planes of bits are nought all over.
    pub blank: u32,
    length: u32,
    passes: usize,
    pub runs: Vec<Run>,
}

/// The blocks of one band that come together in a packet.
struct Group {
    across: usize,
    shown: Tree,
    blank: Tree,
    blocks: Vec<Block>,
}

struct Band {
    /// 0: low both ways, 1: high across, 2: high down, 3: high both ways.
    kind: usize,
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
    groups: Vec<Group>,
    /// How many planes of bits there are, and what one step is worth.
    planes: u32,
    step: f32,
}

/// One size of a component of a tile: with the bands that make it of the size below.
struct Level {
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
    /// Its groups are two to this wide and high; and how many there are across and down.
    size: (u32, u32),
    count: (usize, usize),
    bands: Vec<Band>,
}

/// A place, halved so many times.
fn halved(v: usize, times: usize) -> usize {
    (v as u64).div_ceil(1u64 << times) as usize
}

fn level(at: [usize; 4], c: &Coding, q: &Quant, bits: u32, r: usize, budget: &mut usize) -> Option<Level> {
    let k = c.levels - r;
    let [x0, y0, x1, y1] = at.map(|v| halved(v, k));
    let size = c.groups[r];
    let count = |a: usize, b: usize, p: u32| if b > a { b.div_ceil(1 << p) - (a >> p) } else { 0 };
    let count = (count(x0, x1, size.0), count(y0, y1, size.1));
    *budget = budget.checked_sub(count.0.checked_mul(count.1)?)?;
    let mut bands = Vec::new();
    for kind in if r == 0 { 0..1 } else { 1..4 } {
        // B.5: where the band lies in its own numbers.
        let nb = if r == 0 { c.levels } else { k + 1 };
        let part = |v: usize, high: bool| if high { (v as u64).saturating_sub(1u64 << (nb - 1)).div_ceil(1u64 << nb) as usize } else { halved(v, nb) };
        let (hx, hy) = (kind & 1 == 1, kind & 2 == 2);
        let (bx0, by0, bx1, by1) = (part(at[0], hx), part(at[1], hy), part(at[2], hx), part(at[3], hy));
        // E.1: what a step is worth.
        let (eps, mu) = if q.style == 1 {
            let first = *q.steps.first()?;
            ((first.0 + nb as u32).checked_sub(c.levels as u32)?, first.1)
        } else {
            *q.steps.get(if r == 0 { 0 } else { 3 * (r - 1) + kind })?
        };
        let gain = [0, 1, 1, 2][kind];
        let step = if c.whole { 1.0 } else { 2f32.powi((bits + gain) as i32 - eps as i32) * (1.0 + mu as f32 / 2048.0) };
        // B.6 and B.7: groups, and the blocks in them.
        let half = (r > 0) as u32;
        let (gw, gh) = (size.0 - half, size.1 - half);
        let (bw, bh) = (c.block.0.min(gw), c.block.1.min(gh));
        let mut groups = Vec::with_capacity(count.0 * count.1);
        for (gy, gx) in (0..count.1).flat_map(|gy| (0..count.0).map(move |gx| (gy, gx))) {
            let (i, j) = ((x0 >> size.0) + gx, (y0 >> size.1) + gy);
            let (left, right) = ((i << gw).max(bx0), ((i + 1) << gw).min(bx1));
            let (top, low) = ((j << gh).max(by0), ((j + 1) << gh).min(by1));
            let (mut across, mut down) = (0, 0);
            let mut blocks = Vec::new();
            if right > left && low > top {
                (across, down) = (right.div_ceil(1 << bw) - (left >> bw), low.div_ceil(1 << bh) - (top >> bh));
                *budget = budget.checked_sub(across * down / 16)?;
                for (j, i) in (0..down).flat_map(|j| (0..across).map(move |i| (j + (top >> bh), i + (left >> bw)))) {
                    let (x, y) = ((i << bw).max(left), (j << bh).max(top));
                    let (w, h) = (((i + 1) << bw).min(right) - x, ((j + 1) << bh).min(low) - y);
                    blocks.push(Block { x0: x, y0: y, w, h, shown: false, blank: 0, length: 3, passes: 0, runs: Vec::new() });
                }
            }
            groups.push(Group { across, shown: Tree::new(across, down), blank: Tree::new(across, down), blocks });
        }
        bands.push(Band { kind, x0: bx0, y0: by0, x1: bx1, y1: by1, groups, planes: (q.guard + eps).saturating_sub(1), step });
    }
    Some(Level { x0, y0, x1, y1, size, count, bands })
}

/// How many passes there can be in a run of bytes that starts with this pass of the block (D.4.2, D.6).
fn together(style: u8, pass: usize) -> usize {
    match style & 5 {
        0 => usize::MAX,
        1 if pass < 10 => 10 - pass,
        1 => [2, 1, 1][(pass - 10) % 3],
        _ => 1,
    }
}

/// Read one packet (B.9, B.10): what one layer adds to the blocks of one group of one level.
fn packet(data: &[u8], at: &mut usize, level: &mut Level, group: usize, layer: usize, style: u8) -> Option<()> {
    let rest = data.get(*at..).filter(|r| !r.is_empty())?;
    if rest.starts_with(&[0xFF, 0x91]) {
        *at += 6;
    }
    let mut bits = Bits::new(data.get(*at..)?);
    let mut due: Vec<(usize, usize, usize, usize)> = Vec::new();
    if bits.one() {
        for (b, band) in level.bands.iter_mut().enumerate() {
            let g = &mut band.groups[group];
            for i in 0..g.blocks.len() {
                let (x, y) = (i % g.across, i / g.across);
                let block = &mut g.blocks[i];
                let here = if block.shown { bits.one() } else { g.shown.less(x, y, layer as u32 + 1, &mut bits) };
                if bits.over {
                    return None;
                }
                if !here {
                    continue;
                }
                if !block.shown {
                    block.shown = true;
                    while !g.blank.less(x, y, block.blank + 1, &mut bits) {
                        block.blank += 1;
                        if block.blank > 64 {
                            return None;
                        }
                    }
                }
                let mut passes = if !bits.one() {
                    1
                } else if !bits.one() {
                    2
                } else {
                    match bits.take(2) {
                        3 => match bits.take(5) {
                            31 => 37 + bits.take(7),
                            n => 6 + n,
                        },
                        n => 3 + n,
                    }
                };
                while bits.one() {
                    block.length += 1;
                    if block.length > 32 {
                        return None;
                    }
                }
                while passes > 0 {
                    if block.runs.last().is_none_or(|r| r.passes >= r.most) {
                        block.runs.push(Run { passes: 0, most: together(style, block.passes), bytes: Vec::new() });
                    }
                    let k = block.runs.len() - 1;
                    let run = &mut block.runs[k];
                    let n = passes.min(run.most - run.passes);
                    let long = bits.take(block.length + n.ilog2());
                    run.passes += n;
                    block.passes += n;
                    passes -= n;
                    due.push((b, i, k, long));
                }
            }
        }
    }
    *at += bits.end();
    if data.get(*at..).is_some_and(|r| r.starts_with(&[0xFF, 0x92])) {
        *at += 2;
    }
    for (b, i, k, long) in due {
        let from = (*at).min(data.len());
        let until = from.saturating_add(long).min(data.len());
        level.bands[b].groups[group].blocks[i].runs[k].bytes.extend_from_slice(&data[from..until]);
        *at = until;
    }
    (!bits.over).then_some(())
}

/// The packets of a tile, in the order it says (B.12).
fn packets(parts: &[Part], says: &Says, levels: &mut [Vec<Level>], corner: (usize, usize), data: &[u8]) {
    let mut pos = 0;
    let styles: Vec<u8> = says.coding.iter().map(|c| c.as_ref().map_or(0, |c| c.style)).collect();
    if says.order <= 1 {
        // Layer by layer and in each level by level, or the other way about.
        let deepest = levels.iter().map(|l| l.len()).max().unwrap_or(0);
        let by_layer = says.order == 0;
        let (outer, inner) = if by_layer { (says.layers, deepest) } else { (deepest, says.layers) };
        for (a, b) in (0..outer).flat_map(|a| (0..inner).map(move |b| (a, b))) {
            let (layer, r) = if by_layer { (a, b) } else { (b, a) };
            for (c, list) in levels.iter_mut().enumerate() {
                let Some(l) = list.get_mut(r) else { continue };
                for g in 0..l.count.0 * l.count.1 {
                    if packet(data, &mut pos, l, g, layer, styles[c]).is_none() {
                        return;
                    }
                }
            }
        }
        return;
    }
    // The other three go by place: each group comes where its corner is.
    let mut all: Vec<([usize; 5], usize, usize)> = Vec::new();
    for (c, list) in levels.iter().enumerate() {
        for (r, l) in list.iter().enumerate() {
            let k = list.len() - 1 - r;
            for g in 0..l.count.0 * l.count.1 {
                let place = |i: usize, from: usize, size: u32, d: usize, edge: usize| (((from >> size) + i) << size << k).saturating_mul(d).max(edge);
                let x = place(g % l.count.0, l.x0, l.size.0, parts[c].dx, corner.0);
                let y = place(g / l.count.0, l.y0, l.size.1, parts[c].dy, corner.1);
                let key = match says.order {
                    2 => [r, y, x, c, g],
                    3 => [y, x, c, r, g],
                    _ => [c, y, x, r, g],
                };
                all.push((key, c, r));
            }
        }
    }
    all.sort_unstable();
    for (key, c, r) in all {
        for layer in 0..says.layers {
            if packet(data, &mut pos, &mut levels[c][r], key[4], layer, styles[c]).is_none() {
                return;
            }
        }
    }
}

/// The samples of one component of a tile, up to the level asked for.
fn component(levels: &[Level], c: &Coding, upto: usize) -> Vec<f32> {
    let mut all: Vec<f32> = Vec::new();
    for (r, l) in levels.iter().enumerate().take(upto + 1) {
        let (w, h) = (l.x1 - l.x0, l.y1 - l.y0);
        let mut now = vec![0.0f32; w * h];
        for band in &l.bands {
            let (bw, bh) = (band.x1 - band.x0, band.y1 - band.y0);
            let mut own = vec![0.0f32; bw * bh];
            for b in band.groups.iter().flat_map(|g| &g.blocks) {
                let to = &mut own[(b.y0 - band.y0) * bw + b.x0 - band.x0..];
                jpxbits::block(b, band.kind, band.planes, c.style, band.step, to, bw);
            }
            if r == 0 {
                now = own;
                break;
            }
            // Laid in turn with the size below: at places that are odd there is one of the high half.
            let from = |high: bool, at: usize| if high { 1 - at % 2 } else { at % 2 };
            let (sx, sy) = (from(band.kind & 1 == 1, l.x0), from(band.kind & 2 == 2, l.y0));
            for (y, x) in (0..bh).flat_map(|y| (0..bw).map(move |x| (y, x))) {
                now[(sy + y * 2) * w + sx + x * 2] = own[y * bw + x];
            }
        }
        if r > 0 && w > 0 && h > 0 {
            let low = &levels[r - 1];
            let (lw, lh) = (low.x1 - low.x0, low.y1 - low.y0);
            for (y, x) in (0..lh).flat_map(|y| (0..lw).map(move |x| (y, x))) {
                now[(l.y0 % 2 + y * 2) * w + l.x0 % 2 + x * 2] = all[y * lw + x];
            }
            now.chunks_exact_mut(w).for_each(|row| jpxbits::join(row, l.x0 % 2, c.whole));
            let mut column = vec![0.0f32; h];
            for x in 0..w {
                column.iter_mut().zip(now[x..].iter().step_by(w)).for_each(|(c, v)| *c = *v);
                jpxbits::join(&mut column, l.y0 % 2, c.whole);
                now[x..].iter_mut().step_by(w).zip(&column).for_each(|(v, c)| *v = *c);
            }
        }
        all = now;
    }
    all
}

/// What the file says around the picture itself (Annex I).
#[derive(Default)]
struct Around {
    /// 16: red, green, blue; 17: grey; 18: a lightness and two colours; 12: inks.
    space: usize,
    /// Colours by number: how many numbers to one, and those.
    palette: Option<(usize, Vec<u8>)>,
}

/// Go through the boxes of a file: to the picture itself, taking in what is said around it.
fn unwrap<'a>(mut d: &'a [u8], around: &mut Around, inside: bool) -> Option<&'a [u8]> {
    while d.len() >= 8 {
        let (mut size, kind, mut from) = (be(d, 0, 4)?, &d[4..8], 8);
        if size == 1 {
            (size, from) = (be(d, 8, 8)?, 16);
        }
        let end = if size == 0 { d.len() } else { size.min(d.len()) };
        let body = d.get(from..end)?;
        match kind {
            b"jp2c" => return Some(body),
            b"jp2h" if !inside => {
                unwrap(body, around, true);
            }
            b"colr" if body.first() == Some(&1) && around.space == 0 => around.space = be(body, 3, 4)?,
            b"pclr" => {
                let (count, n) = (be(body, 0, 2)?, be(body, 2, 1)?);
                // Only colours of a byte to a number.
                if n > 0 && body.get(3..3 + n)?.iter().all(|b| *b == 7) {
                    around.palette = Some((n, body.get(3 + n..3 + n + count * n)?.to_vec()));
                }
            }
            _ => {}
        }
        d = &d[end..];
    }
    None
}

/// A lightness and two differences of colour as red, green and blue (G.3).
fn mixed(y: f32, b: f32, r: f32) -> (f32, f32, f32) {
    (y + 1.402 * r, y - 0.344_136 * b - 0.714_136 * r, y + 1.772 * b)
}

/// Read a picture, made about as small as it is `want`ed: whole levels of the wavelet are left out.
pub fn decode(data: &[u8], want: (f32, f32)) -> Option<Picture> {
    let mut around = Around::default();
    let d = if data.starts_with(&[0xFF, 0x4F]) { data } else { unwrap(data, &mut around, false)? };
    // A.5.1: the size comes first of all.
    if be(d, 0, 4)? != 0xFF4F_FF51 {
        return None;
    }
    let v = |i: usize| be(d, 8 + i * 4, 4);
    let (x1, y1, x0, y0, tw, th, tx, ty, n) = (v(0)?, v(1)?, v(2)?, v(3)?, v(4)?, v(5)?, v(6)?, v(7)?, be(d, 40, 2)?);
    let parts: Vec<Part> = d.get(42..42 + n * 3)?.chunks_exact(3).map(|s| Part { bits: (s[0] & 127) as u32 + 1, signed: s[0] & 128 != 0, dx: s[1] as usize, dy: s[2] as usize }).collect();
    let (w, h) = (x1.checked_sub(x0)?, y1.checked_sub(y0)?);
    let misplaced = |a: usize, t: usize, size: usize| t > a || a - t >= size;
    if w == 0 || h == 0 || n == 0 || n > 64 || misplaced(x0, tx, tw) || misplaced(y0, ty, th) || parts.iter().any(|p| p.dx == 0 || p.dy == 0 || p.bits > 24) {
        return None;
    }
    w.checked_mul(h)?.checked_mul(n).filter(|all| *all <= MOST)?;
    let (across, down) = ((x1 - tx).div_ceil(tw), (y1 - ty).div_ceil(th));
    across.checked_mul(down).filter(|t| *t <= 65535)?;
    let mut says = Says { order: 0, layers: 1, mix: false, coding: vec![None; n], quant: vec![None; n], own: vec![(false, false); n] };
    // The main header, then each part of a tile: what is said of it, and its bytes.
    let mut tiles: Vec<Option<(Says, Vec<u8>)>> = (0..across * down).map(|_| None).collect();
    let segment = |at: usize| be(d, at + 2, 2).and_then(|long| d.get(at + 4..at + 2 + long));
    let mut at = 4 + be(d, 4, 2)?;
    while let Some(marker) = be(d, at, 2).filter(|m| *m != 0xFFD9) {
        let Some(body) = segment(at) else { break };
        if marker != 0xFF90 {
            says.hear(marker, body, n)?;
            at += 4 + body.len();
            continue;
        }
        let (number, long) = (be(body, 0, 2)?, be(body, 2, 4)?);
        let end = if long == 0 { d.len() } else { (at + long).min(d.len()) };
        at += 4 + body.len();
        let tile = tiles.get_mut(number)?.get_or_insert_with(|| {
            let mut own = says.clone();
            own.own.fill((false, false));
            (own, Vec::new())
        });
        while let Some(marker) = be(d, at, 2).filter(|m| *m != 0xFF93) {
            let body = segment(at)?;
            tile.0.hear(marker, body, n)?;
            at += 4 + body.len();
        }
        tile.1.extend_from_slice(d.get(at + 2..end).unwrap_or(&[]));
        at = end.max(at + 2);
    }
    // How many levels can be left out, and how large each component is then.
    let least = tiles.iter().flatten().flat_map(|t| &t.0.coding).map(|c| c.as_ref().map_or(0, |c| c.levels)).min()?;
    let less = ((w as f32 / want.0.max(1.0)).min(h as f32 / want.1.max(1.0)).max(1.0).log2() as usize).min(least);
    let sizes: Vec<[usize; 4]> = parts.iter().map(|p| [halved(x0.div_ceil(p.dx), less), halved(y0.div_ceil(p.dy), less), halved(x1.div_ceil(p.dx), less), halved(y1.div_ceil(p.dy), less)]).collect();
    let mut planes: Vec<Vec<u8>> = sizes.iter().map(|s| vec![0; (s[2] - s[0]) * (s[3] - s[1])]).collect();
    for (t, tile) in tiles.iter().enumerate() {
        let Some((says, data)) = tile else { continue };
        let (i, j) = (t % across, t / across);
        let area = [(tx + i * tw).max(x0), (ty + j * th).max(y0), (tx + (i + 1) * tw).min(x1), (ty + (j + 1) * th).min(y1)];
        let mut budget = MOST_GROUPS;
        let mut levels: Vec<Vec<Level>> = Vec::new();
        for (i, p) in parts.iter().enumerate() {
            let (c, q) = (says.coding[i].as_ref()?, says.quant[i].as_ref()?);
            let own = [area[0].div_ceil(p.dx), area[1].div_ceil(p.dy), area[2].div_ceil(p.dx), area[3].div_ceil(p.dy)];
            levels.push((0..=c.levels).map(|r| level(own, c, q, p.bits, r, &mut budget)).collect::<Option<Vec<_>>>()?);
        }
        packets(&parts, says, &mut levels, (area[0], area[1]), data);
        let mut made: Vec<Vec<f32>> = levels.iter().zip(&says.coding).map(|(l, c)| c.as_ref().map_or(Vec::new(), |c| component(l, c, c.levels - less))).collect();
        // The first three may be told as a lightness and two differences (Annex G).
        if let ([a, b, c, ..], true) = (&mut made[..], says.mix) {
            let whole = says.coding[0].as_ref().is_some_and(|c| c.whole);
            for ((a, b), c) in a.iter_mut().zip(b).zip(c) {
                (*a, *b, *c) = if whole {
                    let g = *a - ((*b + *c) / 4.0).floor();
                    (*c + g, g, *b + g)
                } else {
                    mixed(*a, *b, *c)
                };
            }
        }
        for (i, samples) in made.iter().enumerate() {
            let (p, s, l) = (&parts[i], sizes[i], &levels[i][levels[i].len() - 1 - less]);
            let lift = if p.signed { 0.0 } else { (1u32 << (p.bits - 1)) as f32 };
            // Numbers that stand for colours are kept as they are.
            let scale = if around.palette.is_some() { 1.0 } else { 255.0 / ((1u32 << p.bits) - 1) as f32 };
            for (y, row) in samples.chunks_exact((l.x1 - l.x0).max(1)).enumerate() {
                let to = (l.y0 - s[1] + y) * (s[2] - s[0]) + l.x0 - s[0];
                planes[i][to..to + row.len()].iter_mut().zip(row).for_each(|(o, v)| *o = ((v + lift) * scale).round().clamp(0.0, 255.0) as u8);
            }
        }
    }
    // Which of the components are the colour: what is over is how opaque a pixel is.
    let n = match (around.space, n) {
        (16 | 18, 3..) | (_, 3) => 3,
        (17, _) | (_, 1 | 2) => 1,
        _ => 4,
    };
    let (w, h) = (halved(x1, less) - halved(x0, less), halved(y1, less) - halved(y0, less));
    let mut data = vec![0u8; w * h * n];
    for i in 0..n {
        let (p, s) = (&parts[i], sizes[i]);
        let (pw, ph) = (s[2] - s[0], s[3] - s[1]);
        if pw == 0 || ph == 0 {
            continue;
        }
        for (y, x) in (0..h).flat_map(|y| (0..w).map(move |x| (y, x))) {
            data[(y * w + x) * n + i] = planes[i][(y / p.dy).min(ph - 1) * pw + (x / p.dx).min(pw - 1)];
        }
    }
    if around.space == 18 && n == 3 {
        for p in data.chunks_exact_mut(3) {
            let (r, g, b) = mixed(p[0] as f32, p[1] as f32 - 128.0, p[2] as f32 - 128.0);
            p.copy_from_slice(&[r, g, b].map(|v| v.round().clamp(0.0, 255.0) as u8));
        }
    }
    if let (Some((of, colours)), 1) = (&around.palette, n) {
        let n = if *of >= 3 { 3 } else { 1 };
        let data = data.iter().flat_map(|v| (0..n).map(move |k| colours.get(*v as usize * of + k).copied().unwrap_or(0))).collect();
        return Some(Picture { w, h, n, bits: 8, data });
    }
    Some(Picture { w, h, n, bits: parts[0].bits, data })
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 41;
    const H: usize = 29;
    /// Pictures of 41 by 29 packed by another program (OpenJPEG), and how far off a sample may be.
    #[rustfmt::skip]
    const PICTURES: &[(&str, &str, u8)] = &[
        ("plain", "0000000c6a5020200d0a870a00000014667479706a703220000000006a7032200000002d6a70326800000016696864720000001d000000290003070700000000000f636f6c72010000000000100000030b6a703263ff4fff51002f0000000000290000001d0000000000000000000000290000001d00000000000000000003070101070101070101ff52000c00000001000404040001ff5c00104040484850484850484850484850ff640025000143726561746564206279204f70656e4a5045472076657273696f6e20322e352e34ff90000a0000000002870001ff93df80380926ad194fff7fdf802806b5541e6fc7d40c07c04cf5c07fc3ea0300113d7fa3ed04000b3b77e4c3ea069f8044fcc24004c309f41aa701a34cab7fd1b773124984c0a0b9fc0f9f80a1f50180038261df98d4fc06e7e63816fe7a3f072fba5d8ae976cf9e8e5a7d8e27e3ae8d812bd092de102136e8539d1412c592655ee4341fd1ef70db103a35e45e9fac2f16da3e6cb59e0d14ac229589f6a0c4773533c0cf76b23775f606cf1d8080cfc13a7e08b0fb4f4016a435780576628047fe115d130c8d944f73fbaa421f4c0bc81d328402fb8cff6c5612c445f6a87414ca70ea8f5a4b629bd2c42cf9bba269d338b5ebfd429d4d071ed8b172294539dbb5f99e50fe201bfa6ecacb320212092b60ef44c86927607eadfe8dfb377f79d1f9367a7fc43245b93c5bba1144716ad5dbf3c5988f813926851dc0b66ab52d489535a046f6c1052b430f16859a980c209d298faead81b83503cc7725783f695bd8be7069f8dfb6b92ab232ec98392a7cf20a9d653d7044873304b23dcdfd52e4619915187e825f8080cfc1b67e0a90fb49c081a31bc24220e14fbc77a190a195e33052b6325a23ebc7892e31fd9b98a692d6fa2e3a1477d878301461c5217e561ab27a5bf220921b69b86dbfc69d80000001846c81432541eb756cf2fa14fec1dfff7fff7f3ffbff7248dc6ce93fbfa14079e922939ce772c4d0b29365ff7f24b7324d81c8b55e66f3c46202bedfe02eab07e853a8121d1b56d2971998238ebf22ee178546ed5377e9c8b51f1f2e78059934502c8c953fab0a71fe2d41ad8049de444ef2227790604c7c6980fd784fd7874c8f1f9fe77f60a6881e3e38db362151a3340ab186970dd164d68d8806121053a0484bf0ff700c241fffd9", 0),
        ("tiles", "0000000c6a5020200d0a870a00000014667479706a703220000000006a7032200000002d6a70326800000016696864720000001d000000290003070700000000000f636f6c72010000000000100000051a6a703263ff4fff51002f0000000000290000001d0000000000000000000000100000001000000000000000000003070101070101070101ff52000c00000001000204040001ff5c000a4040484850484850ff640025000143726561746564206279204f70656e4a5045472076657273696f6e20322e352e34ff90000a0000000000e80001ff93df806011622c75f085313fe36c8cbbdf80601281175037bce9af0370aadfdf80980c967607a8b59af4b912d1cb3166a14dbd269fc0f90200221877bfa0f9c200037fdd51cfc046fcc463f00f16aaf26dd3550b9ec074591a82316a291f1f00c695723180b562afcd61fa2969c17f199d6fb6605f8ba4913d9b473f4071c07c220036a1843fa07c81003da6345fdf990cfc05a3f00e5eff7de0396e5254ca6ec0117ade19b151df414d3d7f85235a4838422c3c5df15824b7f71b2423680af4036e556e8026d8775cd2d9af7f3949aca085affce9ba8d7ae21bbfff90000a0001000000e30001ff93c7d4121160478669d61c3edfdf80601281175037bce9af0370aadfdf809813b319ff7dc9bcd53f1670c6710883e4eed45fc0f90200221877bfa0f9c200037fdd51df9895f9884fcc482022a19eea716611a7f4af7f714c76d5210904102173819728179c61d93af83b293824d39c547662b498425e05a599a650a483cdc07c220036a1843fa07c81003da6345fcfc0767e02b0fb4340403a74c6f00c59868d9d19a8556d4d92dbfad00ca52d3a55da8c52284f1a8468ce5d16ecabf41bc096326f86c73edcc862931a8322ee03d83a1fc7ba3fec6bff90000a0002000000a70001ff93cfb42814004a3814a3f5f2c87fdf8050127545fe2b9676f5b857df807011004055acdb78fac2bbb09975fb80a0f9c200037af48fc7da137e61b1f804001100466e30df0f83a900530b7a6e7dc6b01a070691bf006c62765e149a9b80a07c80c02e4212cfc0567e01f0fb42402bb67083d49904a0b41cdddafdce0247ff508e9ba31f964e922cdf2274ea97fd09dae80f1a7ee2eff6e497e4afff90000a0003000000ce0001ff93df806011622c75f085313fe36c8cbbcfb41c08e175a1b71257df809009e648b91baa841b31b1f74797929dd48f93c0f90200221877bf80cfc0427e0210fb4300189290b25fc80ced9285a540bd39497b18a405435d38505e4eee7cb0fa660abf123df915eeda82b1517a5807c07c2200369dbd7f80df9904fc05e3f00c3940fa1ecd4d5889d9a43bcad3ff4458740df47fce8ca933b5a7bc5cf217c2a922dd373c0de0c63dbeb1309c6d110c1047ad63d3be077f3768a7344ade2fbbc023676bff90000a0004000000ca0001ff93c7d4121160478669d61c3edfcfb41c08e175a1b71257df8098142a269a7eb2855a81056760bb5f7a45f6f17fc0f90200221877bf80df9894fc03e3f00f23a9fb2a3c75d886bb4491265e09792bdac30bea9bd3d6fa2fb8eca31c0e70517f0c4d1aea1b0cd8f768aba95c97fe9fc07c2200369dbd7f80cfc0727e02b0fb43001a8322dd9c5c261ed03a68a7aefc581e65ed0d4fe64c4c23b4fa333f18a9b3dab2b8512270fe4c3f8906c732fce44c4e3f18a23a24838730362c0deb7fff90000a0005000000920001ff93cfb42814004a3814a3f5f2c87fcfb41808e154d31dd7df8070117b57ce868e9f54cbbc6e2ab53f8080cfc02a7e0190fb41c009948243182f2211b07f0ac3d4d9425acec80db9ff7f0ac307e961e0bf8080cfc0527e01b0fb42401a7edf184f25f22386d23ad4b18441ddb02e2f5f1dbc0739f0086ae8c91d686593189ff73fe91a673e1fffd9", 0),
        ("groups", "0000000c6a5020200d0a870a00000014667479706a703220000000006a7032200000002d6a70326800000016696864720000001d000000290003070700000000000f636f6c7201000000000010000004516a703263ff4fff51002f0000000000290000001d0000000000000000000000290000001d00000000000000000003070101070101070101ff52000f01020001000201010001223344ff5c000a4040484850484850ff640025000143726561746564206279204f70656e4a5045472076657273696f6e20322e352e34ff90000a0000000003d00001ff93df806011622c75f085313fe2b0870fdf80301281174dfb51df80a00c967853efc638df91ca1f22cc438b185a3e056fc7d4101160478669d63427df80301281174dfb51df809013c7b4bf60211bc18c810bce159ddc40db1fcfb42814004a3814a3f5f2c87fdf8030127545edc08fdf8060110e3ce1416e4a152c854f0bdf806011622c75f085313fe2b0870fcfb41c08e175a1b71257df8090117a154ed3e9fc7750e58e495c42825c6103c7d4101160478669d63427cfb41c08e175a1b71257df8088142a29ff38d87194ff858454f8cd39272fcfb42814004a3814a3f5f2c87fcfb41808e154d31dd7df8070117b57ce8690bfa26a87252d64f78080cfc04e7e01d0fb43c016aaf275f4db732c38f92d4e5c6290680d527f201c4d0eb231e57e83b069b2171d16859a9b80ab072bb3c3418a76173f8080cfc04e3ed0f87da1c00f4a4d0640b4405b0ef5e2f00808159ebc715d0ed01054114a1b89ab1e086659a03f0ed172b3b7ac8d84ec070e638d418080c7da133f00c87da100110e471e0ecacae5bf0c205058bd9a4ad43980665f0c1e941eb0a517938080cfc04a7e01f0fb434017dc692683a22c288c678501c1a1601f14df18a0eeb775dfb4f388cf24b8ae29c0123e332cd67580c82207247a5f8080cfc04e7e01f0fb4380142a200328a1e433b5ba1a3aa1c4633eccfb5f0be9440171da03e4f8dcf2ff619aaf0be8cb423a6b777cabc4611cbddf8080cfc0267e0190fb41c00994824269bb3a66070ac3d4d9425acec80db9ff7f0ac307e961e0bf8080cfc0767e02d0fb4340455b7087337e37943802c59776bebd92dcd9b00ca52e1925db57b99f8f24b7f71b22d4e62a91d29d67dff000cba9e52990248f1f9fe79f59dd3bbc39160a0b5f8080cfc0767e0270fb4340403a74c6f00c59868d9d19a8556d4d92dbfad00ca52d3a55da8c52284f00a1f8462aa83b5338db879f5710179b5a2b031a8322ee03d83a1fc7ba3fec6b8080cfc0567e01f0fb42402bb67083d49904a0b41cdddafdce0247ff508e9ba31f964e922cdf2274ea97fd09dae80f1a7ee2eff6e497e4af8080cfc0727e02b0fb43001f9fe75b49ff6606fe5df905e064437148606a7f5b33b2807bea008f22dd373c0f8e1bd8a51f050872801986ec85a7c4c51dc11d73bf539b9025fdca4f8080cfc0727e0270fb43001a8322dd9c5c261ed03a68a7aefc581e65ed0d4fe64c4c23b4fa333f070500cfda8fea41a9ce93bcc1c40b6e96fe8018a23a24838730362c0deb7f8080cfc0527e01b0fb42401a7edf184f25f22386d23ad4b18441ddb02e2f5f1dbc0739f0086ae8c91d686593189ff73fe91a673e1fffd9", 0),
        ("by place", "0000000c6a5020200d0a870a00000014667479706a703220000000006a7032200000002d6a70326800000016696864720000001d000000290003070700000000000f636f6c72010000000000100000049a6a703263ff4fff51002f0000000000290000001d0000000000000000000000290000001d00000000000000000003070101070101070101ff52000c00030001000100020001ff5c00074040484850ff640025000143726561746564206279204f70656e4a5045472076657273696f6e20322e352e34ff90000a00000000041f0001ff93fbfe0557da479fa83bf50e77f6927ed070116b07a8c0d2b75ac125cc5615651e02c07e15b75ef60b803c4eb7d6d2e95acb0d86c361b0d5fa0bad2f114f8a31535efa501f97f0530a52382e1bf6bab84eb7cad6586c361b0d86afd05d697f116b07c1fc3b63b2359635beab2f1cf30f1925d6b34569f223fb45e5e55d780dde6f9be6f9bdec19347f14005c87ddb6358ca39370bd8d632933721af41ee93adf4c2bc95be6f9be6f9bdec193471427e29978484780fbfe033fc067fe033fc067ff4067f80580128b36fe559eec10fde495da7ee9b94d3016cb2d9947faff7f128b36fe559eec10fde495da7ee9b94d3016cb2d9947faff7f128b36fe559eec10fde495da7ee9b94d3016cb2d9947faff7f128b36fe559eec10fde495da7ee9b94d3016cb2d9947faff7f128b36fe559eec10fde495da7ee9b94d3016cb2d9947faff7f122a21224e27d1f051ff7f80fbfe087fc10ffe083fc0ff7fc1067d41a02206a2f09f5386642a3ad9ba664ffbb810eed251f838089923b48cd6932c6efa8973d4f7a7d402b2015a8aa806a6003ae221e20b2d7e8af718629982d49960bad702df13d4f24e715fb6858f75eca0ff0450b7a887486461d7a4d088855856d50a5ad37f6ecfb86f1b488770e12f90f8f1ae16180d36a856aea66b697ba51896b41dd7c5544213cde7b9317b547771fe73adf4fdd630faeb375e8940833723687227da0f7a19708a3327ab2c8cb7464d9f037f844d750c938a1810a5f1a6a34036a3243fad847f17c571e9d70d261ae5caafaac632b39eb52c563c9d46797555cea43e4956e85a31081da969103c23556818f0e9a498bb790b9cf0e824745f86cef33676da871ce6719b131d6a7e20d7cc007dcb3d564b5b5d59ce95616bfc75514b0a4b2d6c863a3d56768d22a7b4ea3f4867c2730514351b06130ef5cb4232861610d2c0383f114ada152725b254c730a33b7ff9ff00a7f021ff4053f811ff781179ff00bff013ff404ff8097ff0129f503787fb427f686ffb427f6877fed0f030d77756b020ec0681c7a0193d75edbd9aadcbdf269574bfb296080e9c61b9dfbafdd3c91d21b04ec0246505d57ee980d8be18daeb2bb6775582a670f3fbe9300563daf4c8707dcccf269570870c2f4277cb8e1cbe4608279bba9d21d83af80919417df690804e1ce029343f2bb67080afd8b50666776f05e20d9f11d1d21c0c2f0123282fbed21009c39c05268724ce7546990faee87f8e2eef57eb81ab51466c0c6c66df013cf317fe8edb1a31220b0380d5b57f5a3cda00a599d10ff412124525d173b9bd037bddf7571a752c7d9c0f93e298bf6cdd241c350c3f281f99918df4af58eb7d87d8737e00cc47f88f04176ff0ff581fb06fcda07259d49b00f3a124c3e280a02e893590431a8f6fccf04f21fe3700d8b5b09530095182a0522726dd1a7ee2ed2aea852d8f075cab651fdfffd9", 0),
        ("by part", "0000000c6a5020200d0a870a00000014667479706a703220000000006a7032200000002d6a70326800000016696864720000001d000000290003070700000000000f636f6c7201000000000010000002f76a703263ff4fff51002f0000000000290000001d0000000000000000000000290000001d00000000000000000003070101070101070101ff52000c00040001000304040001ff5c000d4040484850484850484850ff640025000143726561746564206279204f70656e4a5045472076657273696f6e20322e352e34ff90000a0000000002760001ff93df8068116535313bd6cf90861658dc01808080df80501289f6af5cc4fedd1767a1f501800382618080df80c810b79fc3f57c0c0da22842f77a5902f5f817f557353224c087df98d4fc06e7e63816fe7a3f072fba5d8ae976cf9e8e5a7d8e27e3ae8d812bd092de102136e8539d1412c592655ee4341fd1ef70db103a35e45e9fac2f16da3e6cb59e0d14ac229589f6a0c4773533c0cf76b23775f606cf1dcfc13a7e08b0fb4f4016a435780576628047fe115d130c8d944f73fbaa421f4c0bc81d328402fb8cff6c5612c445f6a87414ca70ea8f5a4b629bd2c42cf9bba269d338b5ebfd429d4d071ed8b172294539dbb5f99e50fe201bfa6ecacb320212092b60ef44c86927607eadfe8dfb377f79d1f9367a7fc43245b93c5bba1144716ad5dbf3c5988f813926851dc0b66ab52d489535a046f6c1052b430f16859a980c209d298faead81b83503cc7725783f695bd8be7069f8dfb6b92ab232ec98392a7cf20a9d653d7044873304b23dcdfd52e4619915187e825fcfc1b67e0a90fb49c081a31bc24220e14fbc77a190a195e33052b6325a23ebc7892e31fd9b98a692d6fa2e3a1477d878301461c5217e561ab27a5bf220921b69b86dbfc69d80000001846c81432541eb756cf2fa14fec1dfff7fff7f3ffbff7248dc6ce93fbfa14079e922939ce772c4d0b29365ff7f24b7324d81c8b55e66f3c46202bedfe02eab07e853a8121d1b56d2971998238ebf22ee178546ed5377e9c8b51f1f2e78059934502c8c953fab0a71fe2d41ad8049de444ef2227790604c7c6980fd784fd7874c8f1f9fe77f60a6881e3e38db362151a3340ab186970dd164d68d8806121053a0484bf0ff700c241fffd9", 0),
        ("RLCP", "0000000c6a5020200d0a870a00000014667479706a703220000000006a7032200000002d6a70326800000016696864720000001d000000290003070700000000000f636f6c7201000000000010000003496a703263ff4fff51002f0000000000290000001d0000000000000000000000290000001d00000000000000000003070101070101070101ff52000c00010003000404040001ff5c00104040484850484850484850484850ff640025000143726561746564206279204f70656e4a5045472076657273696f6e20322e352e34ff90000a0000000002c50001ff93df60280926ad194fdf484006b5541ec7c01807c04cf040ff7ffc00806ffc60c0f5c07fc0c0c0c220113da3e00c0b3b77c3839f1059f10504c30901a34cab7f124984c0a0fd00407fbe6020e4fcc0fe707f5020f41aa7d1b773b9fc0f9fc000a000c104008080df18e9f10e9f10d016fe7a3f072fba5d8ae976cf9e8e102136e8539d1412c592655ee43416da3e6cb59e0d14ac229589f680a1f48300038261fd233e71bf50785a7d8e27e3ae8d812bd092de1fd1ef70db103a35e45e9fac2fa0c4773533c0cf76b23775f606cf1d80a000c104008080ce559e5c16a435780576628047fe115d130c8d944f73fbaa42201bfa6ecacb320212092b60ef44c86927607eadfe8dfb8080fd839fa8ba1f61e81f4c0bc81d328402fb8cff6c5612c445f6a87414ca70ea8f5a4b629bd2c42cf9bba269d338b5ebfd429d4d071ed8b172294539dbb5f99e50fe377f79d1f9367a7fc43245b93c5bba1144716ad5dbf3c5988f813926851dc0b66ab52d489535a046f6c1052b430f16859a980c209d298faead81b83503cc7725783f695bd8be7069f8dfb6b92ab232ec98392a7cf20a9d653d7044873304b23dcdfd52e4619915187e825f8080c082008080ced54ed18081a31bc24220e14fbc77a190a195e33052b6325a23ebc7892e31fd9b98a692d6fa2e3a1477d87830146124b7324d81c8b55e66f3c46202bedfe02eab07e853a8121d1b56d2971998238ebf22ee8080fd643fac630fb09cc5217e561ab27a5bf220921b69b86dbfc69d80000001846c81432541eb756cf2fa14fec1dfff7fff7f3ffbff7248dc6ce93fbfa14079e922939ce772c4d0b29365ff7f178546ed5377e9c8b51f1f2e78059934502c8c953fab0a71fe2d41ad8049de444ef2227790604c7c6980fd784fd7874c8f1f9fe77f60a6881e3e38db362151a3340ab186970dd164d68d8806121053a0484bf0ff700c241f8080c08100ffd9", 0),
        ("grey", "ff4fff5100290000000000290000001d0000000000000000000000290000001d00000000000000000001070101ff52000c00000001000004040001ff5c00044040ff640025000143726561746564206279204f70656e4a5045472076657273696f6e20322e352e34ff90000a00000000019e0001ff93cfb7630011504daf7c7fb18548229bb7fbcda9b2a5b03aa32ac825ab5fdac1052d9dbb01e97335bbd0daaf928da4dba26276e5f9230319fcf458c3bee8b866be2e8738cf3f5d119ab4d92033c41e1380000000000c00c8d87d882532a6a9104a654d522094ca9a6fcabac33fd619feb0cff5867fac33fd619feb0cff3b49e80085a522a6a9104a654d522094ca9aa44120811746a67468445d1a99d1a111746a67468445d1a99d1dcd453042d2915354882532a6a9104a654d5220a7ac8d947d348772d21dcb48772d21dcb48772d21dcb5b7ef4fd104a654d522094ca9aa44129953548820fb6e3ecb68ba09bff40e540000000000600646c3ec412995354882532a6a9104a654d37e55d619feb0cff2c33fd619feb0cff2c33fd619feed27a00216948a9aa4412995354882532a6a910482045d1a99d1a111746a67468445d1a99d1a111746a674773514c10b4a454d522094ca9aa44129953548829eb23651f4d21dcb48772d21dcb48772d21dcb48772d6dfbd3f4412995354882532a6a9104a654d522083edb8fb2da2e826ff7fffd9", 0),
        ("lossy", "0000000c6a5020200d0a870a00000014667479706a703220000000006a7032200000002d6a70326800000016696864720000001d000000290003070700000000000f636f6c7201000000000010000004ac6a703263ff4fff51002f0000000000290000001d0000000000000000000000290000001d00000000000000000003070101070101070101ff52000c00000001000404040000ff5c001d426f206f006f006ee067506750676850055005504757d357d35762ff640025000143726561746564206279204f70656e4a5045472076657273696f6e20322e352e34ff90000a00000000041b0001ff93c7f01408f237c3c7ef8b9db1bfc7f010069b4af6de15a0c7c1f904000805eb02b0d62413c1f9040011444175d325305fa0fc81c00b3997ad928a66c1f904c3f50987ea1411df525cd4b5e1813f04fce5eddd1a45446712440d7289da89d4d427c01f186014121677fd9fa07d81c003822ae1d8a60261a0fbc785f84fcfe0721f90fc7ea3a0174cc4284d7d1db7b59f9ec7a8da5f45216a4d01be7a868d7064ee8d102137efcd109a879fe4ad435cc079b8b39264862e385f898e847a6149e61f16da3e98821828a2777b481e58c3bde9f8d240c977b9024b2ad2bf2a9bc03e014014175b3f5fa01f00a0153e1489f1c7deb11f7a843ec3d017b107450d6a58b526cdb9a580866aeb0f63adc202b4f97e46e2e90f66004a1ccd44f84e6cd3c0310d56ebaa19247f372ae7f5e11cc1fa69a5a8b2bff7d8bd953a96691c7f22d3aa71282077a2abb0fad3e1b787119a29bf0c1fe9d51646fa5fce836bb23c855943624b738be9be981608b7a73e91b8c7565472cd5f27e9d6ec310363c35cb57d10cce8bd33518070921a5f94a412498849c99601bbfb651a51cbf89900476e462725fe486e796a4a86a46fc95278e733c92222f74a69728586028e582546295cdf16ba7106bbb15ad47df7b60d2ff37472622963d2f0a7bfa8068134cc07c00940141996302fa00e18153ec22d2aa8c7df7047df5dc3ec7b81a31bc24220e14fbc77a190a195e33052b6325a23ebc7892e31fd9b98a692d6fa2e3a1477d87830141f516f835924eb57777d35c5c0d593d2df910490db4dc36a5ddc1c774b9d500e375503544f8942a2bf35c3a7fa69cb842a012c02039c541329cdcc6bbacc178be2425f2662f518ec8c006f341816d4ea7e814f9a27db3706ee8b3409a30f8a5806b873d72aaf2977b0fdfa804d414f73bad8af6ff1b3c02311804a897042b3313980eb606f3e8413198957732e2943e8f978f1c6d9923ca41ad10dee8eaf7f78d12f0202b8d6c5d6f7dc0c3939472728e453a6ad2ca5c124b7324d81c8b55e66f3c46202bedfe02eab07e853a8121d1b56d2971998238ebf22e37a808ddaa6efd3916a319580518c6801571a050950a5529c54d074bfcf51534527a4e35e47779ddecc4c1bf7dda6b4c258f2e31c50815302f0ae508f34fdeea78291f64a9a5d2cb2360999b9c289a97fa8afc163ba5f408003073c8d5ba1a32e7bf0619e57fd981f9981f999850118b13803ec0e376ab7258fdb4206e32ecbe22c7fe62bb5091c9a130d8f4f29604960495ffc2a4eead96b1f9fe77f60a6881e3e38db362151a3340ab1869a2ae5774d1d1bf343c262cf838bf1975261a1bf6c190e31c34e44f444f6e3f37ad02df067efa7039df15b695c26553ddc872a789defd7986dd72f5bc5d2bfaccbd415bfdd7f559591ba189be08eaacdc8fa127b1730143d4d8d9d1e345f30c5e51de3a038ab589fffd9", 3),
    ];

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len() / 2).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap()).collect()
    }

    fn sample(x: usize, y: usize, i: usize) -> u8 {
        [x as u8 * 6, y as u8 * 8, if (x / 5 + y / 7) % 2 == 1 { 230 } else { 20 }][i]
    }

    #[test]
    fn pictures_are_unpacked_as_they_were_packed() {
        // T.800: every order of packets, tiles, groups, layers, and both wavelets.
        for (name, data, off) in PICTURES {
            let p = decode(&unhex(data), (1000.0, 1000.0)).unwrap_or_else(|| panic!("{name} is not read"));
            assert_eq!((p.w, p.h, p.n), (W, H, if *name == "grey" { 1 } else { 3 }), "{name}");
            for (k, v) in p.data.iter().enumerate() {
                let (x, y, i) = (k / p.n % W, k / p.n / W, if p.n == 1 { 2 } else { k % 3 });
                assert!(v.abs_diff(sample(x, y, i)) <= *off, "{name}: {v} at ({x}, {y}), not {}", sample(x, y, i));
            }
        }
        // Wanted small, it is read small.
        let p = decode(&unhex(PICTURES[0].1), (10.0, 7.0)).unwrap();
        assert_eq!((p.w, p.h), (11, 8));
        assert!(p.data[(4 * 11 + 5) * 3].abs_diff(120) < 12 && p.data[(4 * 11 + 5) * 3 + 1].abs_diff(128) < 12);
    }

    #[test]
    fn damaged_pictures_end() {
        for (_, data, _) in PICTURES {
            let data = unhex(data);
            for i in (0..data.len()).step_by(5) {
                decode(&data[..i], (1000.0, 1000.0));
                let mut bad = data.clone();
                bad[i] ^= 0x55;
                decode(&bad, (1000.0, 1000.0));
            }
        }
    }
}
